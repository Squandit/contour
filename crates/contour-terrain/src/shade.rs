//! A picture of the solved heights, for checking them by eye: a colour
//! ramp from low to high under hillshading, with the contour lines on top.
//!
//! The picture covers the whole height grid, north up, so a ground position
//! (metres) maps to a pixel with [`Shaded::to_px`].

use contour_map::{Point, Rect};
use tiny_skia as sk;

use crate::grid::Grid;
use crate::heights::{ContourKind, ContourLine};

/// How to draw the heights.
#[derive(Clone, Copy, Debug)]
pub struct ShadeOptions {
    /// Output pixels per ground metre.
    pub pixels_per_metre: f64,
    /// Colour by height (green low, brown high). Off is grey hillshade only.
    pub ramp: bool,
    /// Makes slopes look steeper than they are, so gentle ones show.
    pub exaggeration: f32,
}

impl ShadeOptions {
    /// A picture no bigger than `max_side` pixels on its longest side, at
    /// most 8 pixels to the metre.
    pub fn fit(grid: &Grid<f32>, max_side: u32) -> Self {
        let longest = (grid.width.max(grid.height) as f64 * grid.cell).max(1.0);
        ShadeOptions {
            pixels_per_metre: (f64::from(max_side) / longest).clamp(0.05, 8.0),
            ramp: true,
            exaggeration: 3.0,
        }
    }
}

/// A shaded picture of a height grid.
pub struct Shaded {
    /// Opaque RGBA, top row first.
    pub pixmap: sk::Pixmap,
    /// The ground it shows, in metres: the grid's cells, edge to edge.
    pub area: Rect,
    pub pixels_per_metre: f64,
}

impl Shaded {
    /// Ground metres to pixel coordinates (y down).
    pub fn to_px(&self, p: Point) -> (f32, f32) {
        (
            ((p.x - self.area.min.x) * self.pixels_per_metre) as f32,
            ((self.area.max.y - p.y) * self.pixels_per_metre) as f32,
        )
    }

    /// Draws contour lines over the picture. Lines the solver couldn't give
    /// a height to (`heights` is `None`) are red: they're the ones to fix.
    pub fn draw_contours(&mut self, lines: &[ContourLine], heights: &[Option<f64>]) {
        let ppm = self.pixels_per_metre as f32;
        let scale = ppm.clamp(0.5, 2.0);
        for (line, height) in lines.iter().zip(heights) {
            if line.points.len() < 2 {
                continue;
            }
            let mut builder = sk::PathBuilder::new();
            for (i, p) in line.points.iter().enumerate() {
                let (x, y) = self.to_px(*p);
                if i == 0 {
                    builder.move_to(x, y);
                } else {
                    builder.line_to(x, y);
                }
            }
            if line.closed {
                builder.close();
            }
            let Some(path) = builder.finish() else {
                continue;
            };
            let (colour, width) = match (height, line.kind) {
                (None, _) => ((200, 30, 30, 230), 1.4),
                (Some(_), ContourKind::Index) => ((70, 35, 10, 235), 1.5),
                (Some(_), ContourKind::Normal) => ((110, 60, 25, 220), 0.9),
                (Some(_), ContourKind::Form) => ((110, 60, 25, 130), 0.7),
            };
            let mut paint = sk::Paint::default();
            paint.set_color_rgba8(colour.0, colour.1, colour.2, colour.3);
            paint.anti_alias = true;
            let stroke = sk::Stroke {
                width: width * scale,
                line_cap: sk::LineCap::Round,
                line_join: sk::LineJoin::Round,
                ..sk::Stroke::default()
            };
            self.pixmap
                .stroke_path(&path, &paint, &stroke, sk::Transform::identity(), None);
        }
    }
}

/// Draws the grid: colour ramp (if asked for) times hillshading with the
/// light from the north-west.
pub fn shade(grid: &Grid<f32>, options: &ShadeOptions) -> Shaded {
    let ppm = options.pixels_per_metre;
    let area = Rect {
        min: Point::new(
            grid.origin.x - grid.cell / 2.0,
            grid.origin.y - grid.cell / 2.0,
        ),
        max: Point::new(
            grid.origin.x + (grid.width as f64 - 0.5) * grid.cell,
            grid.origin.y + (grid.height as f64 - 0.5) * grid.cell,
        ),
    };
    let w = ((area.width() * ppm).round() as u32).max(1);
    let h = ((area.height() * ppm).round() as u32).max(1);
    let mut pixmap = sk::Pixmap::new(w, h).expect("size is not zero");
    let (lo, hi) = grid.min_max();
    let range = (hi - lo).max(1e-3);
    // Light from the north-west, 45 degrees up.
    let (alt, az) = (45f64.to_radians(), 315f64.to_radians());
    let light = (
        (alt.cos() * az.sin()) as f32,
        (alt.cos() * az.cos()) as f32,
        alt.sin() as f32,
    );
    let step = (grid.cell * 0.5).max(0.25);
    let data = pixmap.data_mut();
    for py in 0..h {
        let y = area.max.y - (f64::from(py) + 0.5) / ppm;
        for px in 0..w {
            let x = area.min.x + (f64::from(px) + 0.5) / ppm;
            let at = |dx: f64, dy: f64| grid.sample(Point::new(x + dx, y + dy));
            let z = at(0.0, 0.0);
            let dzdx =
                (at(step, 0.0) - at(-step, 0.0)) / (2.0 * step as f32) * options.exaggeration;
            let dzdy =
                (at(0.0, step) - at(0.0, -step)) / (2.0 * step as f32) * options.exaggeration;
            // Surface normal, and how squarely the light hits it compared
            // with flat ground.
            let norm = (dzdx * dzdx + dzdy * dzdy + 1.0).sqrt();
            let lit = (-dzdx * light.0 - dzdy * light.1 + light.2) / norm / light.2;
            let shade = (0.3 + 0.7 * lit).clamp(0.25, 1.2);
            let base = if options.ramp {
                ramp((z - lo) / range)
            } else {
                [225.0, 225.0, 220.0]
            };
            let i = (py * w + px) as usize * 4;
            for c in 0..3 {
                data[i + c] = (base[c] * shade).clamp(0.0, 255.0) as u8;
            }
            data[i + 3] = 255;
        }
    }
    Shaded {
        pixmap,
        area,
        pixels_per_metre: ppm,
    }
}

/// Low ground to high: pale green, yellow, tan, brown.
fn ramp(t: f32) -> [f32; 3] {
    const STOPS: [[f32; 3]; 4] = [
        [176.0, 207.0, 160.0],
        [232.0, 226.0, 160.0],
        [214.0, 172.0, 110.0],
        [160.0, 112.0, 80.0],
    ];
    let t = t.clamp(0.0, 1.0) * (STOPS.len() - 1) as f32;
    let i = (t.floor() as usize).min(STOPS.len() - 2);
    let f = t - i as f32;
    [
        STOPS[i][0] + (STOPS[i + 1][0] - STOPS[i][0]) * f,
        STOPS[i][1] + (STOPS[i + 1][1] - STOPS[i][1]) * f,
        STOPS[i][2] + (STOPS[i + 1][2] - STOPS[i][2]) * f,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A ramp rising to the east, 1 m cells.
    fn slope() -> Grid<f32> {
        let mut g = Grid::new(Point::new(10.0, 20.0), 1.0, 20, 10, 0.0f32);
        for y in 0..10 {
            for x in 0..20 {
                g.set(x, y, x as f32);
            }
        }
        g
    }

    fn pixel(s: &Shaded, p: Point) -> [u8; 4] {
        let (x, y) = s.to_px(p);
        let i = (y as u32 * s.pixmap.width() + x as u32) as usize * 4;
        s.pixmap.data()[i..i + 4].try_into().unwrap()
    }

    #[test]
    fn covers_the_grid_edge_to_edge_and_maps_north_up() {
        let s = shade(
            &slope(),
            &ShadeOptions {
                pixels_per_metre: 4.0,
                ramp: true,
                exaggeration: 0.0,
            },
        );
        assert_eq!(s.pixmap.width(), 80);
        assert_eq!(s.pixmap.height(), 40);
        // The north-west corner of the area is the top left pixel.
        assert_eq!(s.to_px(Point::new(9.5, 29.5)), (0.0, 0.0));
        // Low ground to the west is greener than the high ground east.
        let west = pixel(&s, Point::new(10.5, 25.0));
        let east = pixel(&s, Point::new(28.5, 25.0));
        assert!(west[1] > east[1], "{west:?} {east:?}");
        assert_eq!(west[3], 255);
    }

    #[test]
    fn slopes_facing_the_light_are_brighter() {
        let mut g = slope();
        let options = ShadeOptions {
            pixels_per_metre: 2.0,
            ramp: false,
            exaggeration: 1.0,
        };
        // Rising to the east faces west, towards the light.
        let facing = pixel(&shade(&g, &options), Point::new(20.0, 25.0));
        for y in 0..10 {
            for x in 0..20 {
                g.set(x, y, (19 - x) as f32);
            }
        }
        let away = pixel(&shade(&g, &options), Point::new(20.0, 25.0));
        assert!(facing[0] > away[0], "{facing:?} {away:?}");
    }

    #[test]
    fn contours_are_drawn_over_the_picture() {
        let g = slope();
        let mut s = shade(
            &g,
            &ShadeOptions {
                pixels_per_metre: 4.0,
                ramp: true,
                exaggeration: 0.0,
            },
        );
        let before = pixel(&s, Point::new(20.0, 25.0));
        let line = ContourLine {
            points: vec![Point::new(20.0, 21.0), Point::new(20.0, 29.0)],
            kind: ContourKind::Index,
            closed: false,
        };
        s.draw_contours(&[line], &[Some(10.0)]);
        let after = pixel(&s, Point::new(20.0, 25.0));
        assert_ne!(before, after);
        assert!(after[0] < before[0]);
    }
}
