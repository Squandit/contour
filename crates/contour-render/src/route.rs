//! The runner's route drawn over the map, like a GPS trace.

use contour_map::Point;
use tiny_skia as sk;

use crate::View;

/// Line width in paper mm.
const ROUTE_WIDTH_MM: f64 = 0.35;
/// Route colour (#e00000).
const ROUTE_RGB: [u8; 3] = [0xe0, 0x00, 0x00];

/// Draws a route (paper mm, y north) as a red line with round joins on top
/// of whatever is in the pixmap. Fewer than two points draw nothing.
pub fn draw_route(pixmap: &mut sk::Pixmap, view: &View, points_mm: &[Point]) {
    if points_mm.len() < 2 {
        return;
    }
    let Some(path) = crate::polyline_path(view, points_mm, false) else {
        return;
    };
    let mut paint = sk::Paint::default();
    paint.set_color_rgba8(ROUTE_RGB[0], ROUTE_RGB[1], ROUTE_RGB[2], 255);
    paint.anti_alias = true;
    let stroke = sk::Stroke {
        width: (ROUTE_WIDTH_MM * view.pixels_per_mm) as f32,
        line_cap: sk::LineCap::Round,
        line_join: sk::LineJoin::Round,
        ..sk::Stroke::default()
    };
    pixmap.stroke_path(&path, &paint, &stroke, sk::Transform::identity(), None);
}

#[cfg(test)]
mod tests {
    use contour_map::Rect;

    use super::*;

    #[test]
    fn draws_along_the_path_only() {
        let view = View {
            area: Rect {
                min: Point::new(0.0, 0.0),
                max: Point::new(50.0, 50.0),
            },
            pixels_per_mm: 10.0,
        };
        let (w, h) = view.size();
        let mut pixmap = sk::Pixmap::new(w, h).unwrap();
        pixmap.fill(sk::Color::WHITE);
        let white = pixmap.data().to_vec();

        // Along the middle of the sheet, left to right, then up.
        draw_route(
            &mut pixmap,
            &view,
            &[
                Point::new(10.0, 25.0),
                Point::new(40.0, 25.0),
                Point::new(40.0, 40.0),
            ],
        );
        assert_ne!(white, pixmap.data());

        let at = |x: u32, y: u32| {
            let p = pixmap.pixel(x, y).unwrap();
            (p.red(), p.green(), p.blue())
        };
        // y = 25 mm is pixel row 250; x = 25 mm is column 250.
        assert_eq!(at(250, 250), (0xe0, 0, 0));
        assert_eq!(at(400, 150), (0xe0, 0, 0));
        // Off the path, and beyond its ends, it is still white.
        assert_eq!(at(250, 300), (255, 255, 255));
        assert_eq!(at(250, 100), (255, 255, 255));
        assert_eq!(at(50, 250), (255, 255, 255));
        assert_eq!(at(450, 250), (255, 255, 255));

        // Every changed pixel lies within a line width of the path.
        let near = (ROUTE_WIDTH_MM * view.pixels_per_mm / 2.0).ceil() as i64 + 1;
        for (i, (a, b)) in white.chunks(4).zip(pixmap.data().chunks(4)).enumerate() {
            if a == b {
                continue;
            }
            let (x, y) = ((i as u32 % w) as i64, (i as u32 / w) as i64);
            let on_first = (100 - near..=400 + near).contains(&x) && (y - 250).abs() <= near;
            let on_second = (x - 400).abs() <= near && (100 - near..=250 + near).contains(&y);
            assert!(on_first || on_second, "stray pixel at {x},{y}");
        }
    }

    #[test]
    fn short_routes_draw_nothing() {
        let view = View {
            area: Rect {
                min: Point::new(0.0, 0.0),
                max: Point::new(10.0, 10.0),
            },
            pixels_per_mm: 5.0,
        };
        let (w, h) = view.size();
        let mut pixmap = sk::Pixmap::new(w, h).unwrap();
        pixmap.fill(sk::Color::WHITE);
        let white = pixmap.data().to_vec();
        draw_route(&mut pixmap, &view, &[]);
        draw_route(&mut pixmap, &view, &[Point::new(5.0, 5.0)]);
        assert_eq!(white, pixmap.data());
    }
}
