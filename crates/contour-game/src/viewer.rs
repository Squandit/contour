//! The 2D map viewer, started with `--viewer`: the map as a texture you can
//! pan and zoom, with courses.
//!
//! Controls: drag with the left mouse button or use WASD/arrows to pan,
//! scroll to zoom, number keys 1-9 to pick a course, 0 to hide it.
//!
//! World units are ground metres.

use bevy::asset::RenderAssetUsages;
use bevy::input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll, MouseScrollUnit};
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use bevy::window::PrimaryWindow;
use contour_map::{Event, Map, MapStandard};
use contour_render::{RenderOptions, View, draw_course, render_map};

use crate::loaded::Args;
use crate::screenshot::{AutoScreenshot, auto_screenshot};

/// Biggest texture side we ask the GPU for.
const MAX_TEXTURE: f64 = 8192.0;

/// Runs the viewer until the window closes.
pub fn run(args: &Args) -> AppExit {
    let loaded = match LoadedMap::load(args) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("error: {e}");
            return AppExit::error();
        }
    };

    App::new()
        .add_plugins(DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: "contour viewer".into(),
                ..default()
            }),
            ..default()
        }))
        .insert_resource(ClearColor(Color::srgb(0.18, 0.18, 0.2)))
        .insert_resource(loaded)
        .insert_resource(AutoScreenshot::from_env())
        .add_systems(Startup, setup)
        .add_systems(Update, (pan_and_zoom, pick_course, auto_screenshot))
        .run()
}

#[derive(Resource)]
struct LoadedMap {
    map: Map,
    event: Option<Event>,
    view: View,
    course: Option<usize>,
    image: Handle<Image>,
}

impl LoadedMap {
    fn load(args: &Args) -> Result<Self, String> {
        let (map_path, courses) = args.files();
        let map = contour_formats::read_map(&map_path)
            .map_err(|e| format!("{}: {e}", map_path.display()))?;
        let event = courses
            .as_ref()
            .map(|p| contour_formats::read_event(p).map_err(|e| format!("{}: {e}", p.display())))
            .transpose()?;
        let course = match (&event, &args.course) {
            (Some(ev), Some(name)) => Some(
                ev.courses
                    .iter()
                    .position(|c| c.name.eq_ignore_ascii_case(name))
                    .ok_or_else(|| format!("no course called {name}"))?,
            ),
            (Some(ev), None) if !ev.courses.is_empty() => Some(0),
            _ => None,
        };
        // Show the whole terrain plus whatever the course print area covers.
        let mut area = map.terrain_bounds();
        if let Some(pa) = event.as_ref().and_then(|e| e.print_area) {
            area.union(&pa);
        }
        let area = area.grown(5.0);
        let longest = area.width().max(area.height());
        let pixels_per_mm = (MAX_TEXTURE / longest).min(12.0);
        Ok(LoadedMap {
            map,
            event,
            view: View {
                area,
                pixels_per_mm,
            },
            course,
            image: Handle::default(),
        })
    }

    fn render(&self) -> Image {
        let mut pixmap = render_map(
            &self.map,
            &self.view,
            &RenderOptions::without_course_symbols(),
        );
        if let (Some(event), Some(i)) = (&self.event, self.course)
            && let Some(course) = event.courses.get(i)
        {
            let standard = event
                .standard
                .unwrap_or_else(|| MapStandard::guess_from_scale(self.map.scale));
            draw_course(&mut pixmap, &self.view, event, course, standard);
        }
        let (w, h) = (pixmap.width(), pixmap.height());
        Image::new(
            Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            pixmap.take(),
            TextureFormat::Rgba8UnormSrgb,
            RenderAssetUsages::default(),
        )
    }

    /// Size of the drawn area in ground metres.
    fn size_m(&self) -> Vec2 {
        let k = self.map.metres_per_mm();
        Vec2::new(
            (self.view.area.width() * k) as f32,
            (self.view.area.height() * k) as f32,
        )
    }

    fn centre_m(&self) -> Vec2 {
        let k = self.map.metres_per_mm();
        let a = &self.view.area;
        Vec2::new(
            ((a.min.x + a.max.x) / 2.0 * k) as f32,
            ((a.min.y + a.max.y) / 2.0 * k) as f32,
        )
    }

    fn describe_course(&self) {
        let course = self
            .event
            .as_ref()
            .zip(self.course)
            .and_then(|(ev, i)| ev.courses.get(i).map(|c| (i, c)));
        match course {
            Some((i, c)) => info!(
                "course {}: {} ({} controls)",
                i + 1,
                c.name,
                c.controls.len()
            ),
            None => info!("no course shown"),
        }
    }
}

#[derive(Component)]
struct MapSprite;

fn setup(
    mut commands: Commands,
    mut images: ResMut<Assets<Image>>,
    mut loaded: ResMut<LoadedMap>,
    window: Single<&Window, With<PrimaryWindow>>,
) {
    let image = images.add(loaded.render());
    loaded.image = image.clone();
    let size = loaded.size_m();
    let centre = loaded.centre_m();
    commands.spawn((
        MapSprite,
        Sprite {
            image,
            custom_size: Some(size),
            ..default()
        },
        Transform::from_translation(centre.extend(0.0)),
    ));

    let fit = (size.x / window.width()).max(size.y / window.height()) * 1.05;
    commands.spawn((
        Camera2d,
        Projection::Orthographic(OrthographicProjection {
            scale: fit,
            ..OrthographicProjection::default_2d()
        }),
        Transform::from_translation(centre.extend(10.0)),
    ));
    loaded.describe_course();
}

fn pan_and_zoom(
    keys: Res<ButtonInput<KeyCode>>,
    buttons: Res<ButtonInput<MouseButton>>,
    motion: Res<AccumulatedMouseMotion>,
    scroll: Res<AccumulatedMouseScroll>,
    time: Res<Time>,
    window: Single<&Window, With<PrimaryWindow>>,
    camera: Single<(&Camera, &GlobalTransform, &mut Transform, &mut Projection)>,
) {
    let (camera, global, mut transform, mut projection) = camera.into_inner();
    let Projection::Orthographic(ortho) = projection.as_mut() else {
        return;
    };

    // Drag to pan. Screen y grows downwards, world y upwards.
    if buttons.pressed(MouseButton::Left) {
        transform.translation.x -= motion.delta.x * ortho.scale;
        transform.translation.y += motion.delta.y * ortho.scale;
    }

    let mut dir = Vec2::ZERO;
    for (key, d) in [
        (KeyCode::KeyW, Vec2::Y),
        (KeyCode::ArrowUp, Vec2::Y),
        (KeyCode::KeyS, Vec2::NEG_Y),
        (KeyCode::ArrowDown, Vec2::NEG_Y),
        (KeyCode::KeyA, Vec2::NEG_X),
        (KeyCode::ArrowLeft, Vec2::NEG_X),
        (KeyCode::KeyD, Vec2::X),
        (KeyCode::ArrowRight, Vec2::X),
    ] {
        if keys.pressed(key) {
            dir += d;
        }
    }
    if dir != Vec2::ZERO {
        let step = dir.normalize() * 600.0 * ortho.scale * time.delta_secs();
        transform.translation += step.extend(0.0);
    }

    // Zoom around the cursor, so the point under it stays put.
    let notches = match scroll.unit {
        MouseScrollUnit::Line => scroll.delta.y,
        MouseScrollUnit::Pixel => scroll.delta.y / 40.0,
    };
    if notches != 0.0 {
        let before = window
            .cursor_position()
            .and_then(|c| camera.viewport_to_world_2d(global, c).ok());
        let factor = 0.85f32.powf(notches);
        ortho.scale = (ortho.scale * factor).clamp(0.005, 50.0);
        if let Some(world) = before {
            let cam = transform.translation.truncate();
            let new_cam = world + (cam - world) * factor;
            transform.translation.x = new_cam.x;
            transform.translation.y = new_cam.y;
        }
    }
}

fn pick_course(
    keys: Res<ButtonInput<KeyCode>>,
    mut loaded: ResMut<LoadedMap>,
    mut images: ResMut<Assets<Image>>,
) {
    const DIGITS: [KeyCode; 10] = [
        KeyCode::Digit0,
        KeyCode::Digit1,
        KeyCode::Digit2,
        KeyCode::Digit3,
        KeyCode::Digit4,
        KeyCode::Digit5,
        KeyCode::Digit6,
        KeyCode::Digit7,
        KeyCode::Digit8,
        KeyCode::Digit9,
    ];
    let Some(n) = DIGITS.iter().position(|k| keys.just_pressed(*k)) else {
        return;
    };
    let count = loaded.event.as_ref().map_or(0, |e| e.courses.len());
    let wanted = (n > 0 && n <= count).then(|| n - 1);
    if wanted == loaded.course {
        return;
    }
    loaded.course = wanted;
    let image = loaded.render();
    let handle = loaded.image.clone();
    let _ = images.insert(&handle, image);
    loaded.describe_course();
}
