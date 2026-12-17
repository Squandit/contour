//! A sharper map when the setter is zoomed in.
//!
//! The whole map is drawn once to one texture (`setter`), at most 10
//! pixels to the millimetre, which looks soft when zoomed right in. Here
//! the part in view is drawn again at the resolution the screen can show,
//! on another thread, and laid over the whole-map picture. It is drawn a
//! little beyond what is in view, so small pans don't need a new picture,
//! and only once the view has been still for a moment, so zooming and
//! dragging stay smooth. Until the new picture is ready the old one (or
//! the whole-map picture) stays up.

use bevy::camera::visibility::RenderLayers;
use bevy::prelude::*;
use bevy::tasks::futures::check_ready;
use bevy::tasks::{AsyncComputeTaskPool, Task};
use bevy::window::PrimaryWindow;
use contour_map::{Point, Rect};
use contour_render::{RenderOptions, View, render_map};

use crate::SetterPage;
use crate::setter::{MAP_LAYER, MapView, Session, hole};
use crate::textures::mipmapped_image;

/// How long the view has to be still before the picture is drawn again.
const SETTLE_S: f32 = 0.25;
/// How far beyond the view the picture reaches, as a part of the view's
/// longer side.
const MARGIN: f64 = 0.25;
/// Longest side of the picture, in pixels, and the most pixels to the
/// millimetre worth drawing.
const MAX_SIDE_PX: f64 = 4096.0;
const MAX_PPM: f64 = 40.0;
/// The picture is only worth drawing when the screen can show this many
/// times the whole-map picture's resolution.
const WORTH_IT: f64 = 1.15;
/// A picture this much finer than needed, or this much coarser, still
/// does.
const ENOUGH: f64 = 0.9;

/// The finer picture of the part in view.
#[derive(Resource, Default)]
pub struct Detail {
    shown: Option<Shown>,
    job: Option<Task<(Image, Rect, f64)>>,
    /// The view as of the last frame, and for how long it hasn't changed.
    seen: Option<(Vec2, f32)>,
    still_for: f32,
}

/// What the picture on the sprite covers (paper mm) and how fine it is.
struct Shown {
    area: Rect,
    ppm: f64,
}

#[derive(Component)]
pub struct DetailSprite;

fn covers(outer: &Rect, inner: &Rect) -> bool {
    outer.min.x <= inner.min.x
        && outer.min.y <= inner.min.y
        && outer.max.x >= inner.max.x
        && outer.max.y >= inner.max.y
}

/// What to draw for the view: the area, and pixels to the millimetre.
/// `None` when it is already as fine as the whole-map picture.
fn plan(visible: &Rect, needed_ppm: f64) -> (Rect, f64) {
    let longest = visible.width().max(visible.height()).max(1e-6);
    let wide = visible.grown(MARGIN * longest);
    if wide.width().max(wide.height()) * needed_ppm <= MAX_SIDE_PX {
        return (wide, needed_ppm);
    }
    // Without the margin, and if need be a little coarser.
    (*visible, needed_ppm.min(MAX_SIDE_PX / longest))
}

/// Starts drawing the part in view when the screen needs finer detail
/// than it has, and puts a finished picture on the sprite.
#[allow(clippy::too_many_arguments)] // Bevy systems take their data as parameters.
pub fn refresh_detail(
    mut commands: Commands,
    time: Res<Time>,
    window: Single<&Window, With<PrimaryWindow>>,
    ui_scale: Res<UiScale>,
    view: Res<MapView>,
    session: Res<Session>,
    mut detail: ResMut<Detail>,
    mut images: ResMut<Assets<Image>>,
    mut sprite: Query<(&mut Sprite, &mut Transform, &mut Visibility), With<DetailSprite>>,
) {
    if !view.fitted || view.base_ppm <= 0.0 {
        return;
    }
    let (_, size) = hole(&window, ui_scale.0);
    let half = size * view.mm_per_px / 2.0;
    let visible = Rect {
        min: Point::new(
            f64::from(view.center.x - half.x),
            f64::from(view.center.y - half.y),
        ),
        max: Point::new(
            f64::from(view.center.x + half.x),
            f64::from(view.center.y + half.y),
        ),
    };
    let needed = (f64::from(window.scale_factor()) / f64::from(view.mm_per_px)).min(MAX_PPM);
    let worth_it = needed > view.base_ppm * WORTH_IT;

    // A finished picture goes on the sprite.
    if let Some(job) = detail.job.as_mut()
        && let Some((image, area, ppm)) = check_ready(job)
    {
        detail.job = None;
        let centre = Vec3::new(
            ((area.min.x + area.max.x) / 2.0) as f32,
            ((area.min.y + area.max.y) / 2.0) as f32,
            -9.0,
        );
        let extent = Vec2::new(area.width() as f32, area.height() as f32);
        match sprite.single_mut() {
            Ok((mut s, mut t, _)) => {
                s.image = images.add(image);
                s.custom_size = Some(extent);
                t.translation = centre;
            }
            Err(_) => {
                commands.spawn((
                    DetailSprite,
                    Sprite {
                        image: images.add(image),
                        custom_size: Some(extent),
                        ..default()
                    },
                    Transform::from_translation(centre),
                    RenderLayers::layer(MAP_LAYER),
                    DespawnOnExit(SetterPage::Edit),
                ));
            }
        }
        detail.shown = Some(Shown { area, ppm });
    }

    // Shown only while the screen is finer than the whole-map picture.
    if let Ok((_, _, mut visibility)) = sprite.single_mut() {
        let want = if worth_it && detail.shown.is_some() {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
        if *visibility != want {
            *visibility = want;
        }
    }

    if !worth_it {
        detail.still_for = 0.0;
        return;
    }
    let good_enough = detail
        .shown
        .as_ref()
        .is_some_and(|s| covers(&s.area, &visible) && s.ppm >= needed * ENOUGH);
    if good_enough || detail.job.is_some() {
        detail.still_for = 0.0;
        return;
    }

    // Wait for the view to be still for a moment.
    let now = (view.center, view.mm_per_px);
    if detail.seen != Some(now) {
        detail.seen = Some(now);
        detail.still_for = 0.0;
        return;
    }
    detail.still_for += time.delta_secs();
    if detail.still_for < SETTLE_S {
        return;
    }
    detail.still_for = 0.0;

    let (area, ppm) = plan(&visible, needed);
    let map = session.map.clone();
    detail.job = Some(AsyncComputeTaskPool::get().spawn(async move {
        let v = View {
            area,
            pixels_per_mm: ppm,
        };
        let pixmap = render_map(&map, &v, &RenderOptions::without_course_symbols());
        let (w, h) = (pixmap.width(), pixmap.height());
        // The picture's own extent: its top left is the area's.
        let covered = Rect {
            min: Point::new(area.min.x, area.max.y - f64::from(h) / ppm),
            max: Point::new(area.min.x + f64::from(w) / ppm, area.max.y),
        };
        (mipmapped_image(pixmap.take(), w, h), covered, ppm)
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Rect {
        Rect {
            min: Point::new(x0, y0),
            max: Point::new(x1, y1),
        }
    }

    #[test]
    fn the_picture_reaches_beyond_the_view() {
        let visible = rect(0.0, 0.0, 100.0, 60.0);
        let (area, ppm) = plan(&visible, 20.0);
        assert_eq!(ppm, 20.0);
        assert!(covers(&area, &visible));
        assert!(area.width() > visible.width());
        assert!(area.width().max(area.height()) * ppm <= MAX_SIDE_PX);
    }

    #[test]
    fn a_huge_view_loses_its_margin_and_then_some_detail() {
        // 4000 px across at 20 per mm is 200 mm: the margin has to go.
        let visible = rect(0.0, 0.0, 200.0, 100.0);
        let (area, ppm) = plan(&visible, 20.0);
        assert_eq!(area, visible);
        assert_eq!(ppm, 20.0);
        // 8000 px across: coarser than asked.
        let (area, ppm) = plan(&rect(0.0, 0.0, 400.0, 100.0), 20.0);
        assert_eq!(area.width(), 400.0);
        assert!((ppm - MAX_SIDE_PX / 400.0).abs() < 1e-9);
    }

    #[test]
    fn covering_means_all_of_it() {
        let outer = rect(0.0, 0.0, 10.0, 10.0);
        assert!(covers(&outer, &rect(1.0, 1.0, 9.0, 9.0)));
        assert!(covers(&outer, &outer));
        assert!(!covers(&outer, &rect(-1.0, 1.0, 9.0, 9.0)));
        assert!(!covers(&outer, &rect(1.0, 1.0, 9.0, 11.0)));
    }
}
