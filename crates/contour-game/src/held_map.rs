//! The printed course map the runner holds up (right mouse button).
//!
//! It is a quad in front of the camera that rises from below while the
//! button is held. The map is always set to north: the quad turns about its
//! own normal as the runner turns, so north on the paper keeps pointing at
//! real north. There is no you-are-here marker. It is held to the right of
//! centre, with the description holder (see `descriptions.rs`) beside it on
//! the left.

use bevy::camera::visibility::RenderLayers;
use bevy::input::mouse::{AccumulatedMouseScroll, MouseScrollUnit};
use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use contour_render::{RenderOptions, View, draw_course, render_map};

use crate::loaded::Loaded;
use crate::loading::PaperTexture;
use crate::race_ui::Countdown;
use crate::runner::{GameSet, HELD_LAYER, Hands, Player, RunSetup, WorldCamera};
use crate::textures::mipmapped_image;
use crate::{Game, Screen};

/// Length of the long side of the paper, in metres.
const PAPER_LONG_SIDE_M: f32 = 0.32;
/// Biggest side of the map texture, in pixels.
const MAX_PIXELS: f64 = 4096.0;
/// The most pixels per paper mm.
const MAX_PIXELS_PER_MM: f64 = 14.0;
/// Closest and furthest the map can be held, and where it starts.
const MIN_DISTANCE: f32 = 0.16;
const MAX_DISTANCE: f32 = 0.6;
const START_DISTANCE: f32 = 0.32;
/// Seconds to raise and to lower the map.
const RAISE_S: f32 = 0.25;
const LOWER_S: f32 = 0.2;
/// The top of the paper leans away from you by this much, in radians.
pub const TILT: f32 = 0.3;
/// Vertical position of the paper centre, as a fraction of its distance,
/// when held up and when put away below the screen.
const UP_Y: f32 = -0.12;
const DOWN_Y: f32 = -1.35;
/// How far right of the view's centre line the paper is held, as a
/// fraction of its distance, to leave room for the description holder on
/// the left forearm.
const RIGHT_SHIFT: f32 = 0.34;
/// Zoom factor per mouse wheel notch (closer is bigger).
const ZOOM_STEP: f32 = 0.88;
/// How much of the way the paper drifts to bring the runner's part of the
/// map in front of the eyes, and how slowly (seconds). Only part of the way
/// and slowly, so it helps when zoomed in without ever pinning where you
/// are.
const FOLLOW_SHARE: f32 = 0.5;
const FOLLOW_S: f32 = 1.5;

/// How far up the map is (0 down, 1 up), how far from the eyes, and the
/// spot on the paper the grip has drifted towards (metres from the paper's
/// centre, x east, y north), like a runner moving their grip along the map.
#[derive(Resource)]
pub struct HeldMap {
    pub amount: f32,
    pub distance: f32,
    grip: Vec2,
    /// Paper size in metres, and the print area it shows in paper mm.
    size: Vec2,
    area_centre: Vec2,
    area_size: Vec2,
}

impl HeldMap {
    /// The raise eased in and out, 0 to 1.
    pub fn eased(&self) -> f32 {
        self.amount * self.amount * (3.0 - 2.0 * self.amount)
    }

    /// Centre of the paper relative to the camera.
    pub fn centre(&self) -> Vec3 {
        self.centre_at(self.eased())
    }

    /// Centre of the paper relative to the camera when the map is `eased`
    /// of the way up (0 down, 1 up), at the current distance.
    pub fn centre_at(&self, eased: f32) -> Vec3 {
        let y = DOWN_Y + (UP_Y - DOWN_Y) * eased;
        Vec3::new(
            RIGHT_SHIFT * self.distance,
            y * self.distance,
            -self.distance,
        )
    }
}

#[derive(Component)]
pub struct PaperMap;

/// The two sides of the paper: the printed map, and the blank back that
/// shows while the map is held face down (before the start).
#[derive(Resource)]
pub struct PaperSides {
    pub front: Handle<StandardMaterial>,
    pub back: Handle<StandardMaterial>,
}

/// Plain paper, a little darker than the printed side.
const PAPER_BACK: Color = Color::srgb(0.9, 0.89, 0.85);

pub struct HeldMapPlugin;

impl Default for HeldMap {
    fn default() -> Self {
        HeldMap {
            amount: 0.0,
            distance: START_DISTANCE,
            grip: Vec2::ZERO,
            size: Vec2::ONE,
            area_centre: Vec2::ZERO,
            area_size: Vec2::ONE,
        }
    }
}

impl Plugin for HeldMapPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<HeldMap>()
            .add_systems(OnEnter(Screen::Running), spawn_paper.in_set(RunSetup::Rest))
            .add_systems(
                Update,
                hold_paper
                    .in_set(GameSet::View)
                    .run_if(in_state(Screen::Running)),
            );
    }
}

/// The course print area with the course on it, for the paper. Drawn while
/// loading, off the main thread.
pub fn paper_image(game: &Loaded) -> Image {
    let area = game.course.print_area;
    let longest = area.width().max(area.height());
    let view = View {
        area,
        pixels_per_mm: (MAX_PIXELS / longest).min(MAX_PIXELS_PER_MM),
    };
    let mut pixmap = render_map(&game.map, &view, &RenderOptions::without_course_symbols());
    draw_course(
        &mut pixmap,
        &view,
        &game.event,
        &game.event.courses[game.course.index],
        game.standard,
    );
    let (w, h) = (pixmap.width(), pixmap.height());
    mipmapped_image(pixmap.take(), w, h)
}

/// Puts the course map on a quad, a child of the camera, held down out of
/// sight to begin with.
fn spawn_paper(
    mut commands: Commands,
    game: Res<Game>,
    paper: Res<PaperTexture>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    camera: Single<Entity, With<WorldCamera>>,
) {
    let texture = paper.0.clone();
    let area = game.course.print_area;
    let mut held = HeldMap::default();
    let aspect = (area.width() / area.height()) as f32;
    let size = if aspect >= 1.0 {
        Vec2::new(PAPER_LONG_SIDE_M, PAPER_LONG_SIDE_M / aspect)
    } else {
        Vec2::new(PAPER_LONG_SIDE_M * aspect, PAPER_LONG_SIDE_M)
    };
    held.size = size;
    held.area_centre = Vec2::new(
        ((area.min.x + area.max.x) / 2.0) as f32,
        ((area.min.y + area.max.y) / 2.0) as f32,
    );
    held.area_size = Vec2::new(area.width() as f32, area.height() as f32);
    commands.insert_resource(held);
    let front = materials.add(StandardMaterial {
        base_color_texture: Some(texture),
        unlit: true,
        double_sided: true,
        cull_mode: None,
        ..default()
    });
    let back = materials.add(StandardMaterial {
        base_color: PAPER_BACK,
        unlit: true,
        double_sided: true,
        cull_mode: None,
        ..default()
    });
    commands.insert_resource(PaperSides {
        front: front.clone(),
        back,
    });
    commands.spawn((
        PaperMap,
        Mesh3d(meshes.add(Rectangle::new(size.x, size.y))),
        MeshMaterial3d(front),
        Transform::from_xyz(0.0, DOWN_Y * START_DISTANCE, -START_DISTANCE),
        Visibility::Hidden,
        RenderLayers::layer(HELD_LAYER),
        NotShadowCaster,
        ChildOf(*camera),
    ));
}

/// Raises and lowers the paper, zooms it with the wheel, and keeps north up.
#[allow(clippy::too_many_arguments)] // Bevy systems take their data as parameters.
pub fn hold_paper(
    time: Res<Time>,
    game: Res<Game>,
    hands: Res<Hands>,
    scroll: Res<AccumulatedMouseScroll>,
    player: Res<Player>,
    countdown: Res<Countdown>,
    sides: Res<PaperSides>,
    mut held: ResMut<HeldMap>,
    paper: Single<
        (
            &mut Transform,
            &mut Visibility,
            &mut MeshMaterial3d<StandardMaterial>,
        ),
        With<PaperMap>,
    >,
) {
    let dt = time.delta_secs();
    held.amount = if hands.reading_map {
        (held.amount + dt / RAISE_S).min(1.0)
    } else {
        (held.amount - dt / LOWER_S).max(0.0)
    };
    if hands.reading_map {
        let notches = match scroll.unit {
            MouseScrollUnit::Line => scroll.delta.y,
            MouseScrollUnit::Pixel => scroll.delta.y / 40.0,
        };
        held.distance = (held.distance * ZOOM_STEP.powf(notches)).clamp(MIN_DISTANCE, MAX_DISTANCE);
    }

    // The grip drifts slowly part of the way towards where the runner is on
    // the paper. It's tracked on the paper itself, not on screen, so turning
    // just swings the map round the grip instead of throwing it about.
    let mm = Vec2::new(
        (player.pos.x / game.k) as f32,
        (player.pos.y / game.k) as f32,
    );
    let on_paper = (mm - held.area_centre) / held.area_size * held.size;
    let target = on_paper * FOLLOW_SHARE;
    held.grip = held.grip + (target - held.grip) * (1.0 - (-dt / FOLLOW_S).exp());
    let slide = -Vec2::from_angle(player.heading).rotate(held.grip);

    let (mut transform, mut visibility, mut material) = paper.into_inner();
    // Face down, so only the back of the paper shows, until the start.
    let side = if countdown.map_face_down() {
        &sides.back
    } else {
        &sides.front
    };
    if material.0 != *side {
        material.0 = side.clone();
    }
    transform.translation = held.centre() + Quat::from_rotation_x(-TILT) * slide.extend(0.0);
    // Turn about the paper's own normal first, then lean it back. Facing
    // east, north must appear on the left, which is a counter-clockwise
    // turn of the paper seen from the eyes: a positive turn about +Z.
    transform.rotation = Quat::from_rotation_x(-TILT) * Quat::from_rotation_z(player.heading);
    *visibility = if held.amount > 0.001 {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    };
}
