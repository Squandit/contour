//! Purple course overprint on top of a rendered map.

use contour_map::course::{ControlKind, Course, Event};
use contour_map::{Cmyk, MapStandard, Point};
use tiny_skia as sk;

use crate::View;

/// The course overprint purple, as printed.
pub const COURSE_PURPLE: Cmyk = Cmyk::new(0.35, 0.85, 0.0, 0.0);

/// Overprint sizes in paper mm.
pub(crate) struct Sizes {
    pub(crate) circle: f64,
    pub(crate) finish_inner: f64,
    pub(crate) finish_outer: f64,
    pub(crate) triangle: f64,
    pub(crate) line: f64,
    pub(crate) number: f64,
    pub(crate) boundary: f64,
}

impl Sizes {
    pub(crate) fn for_standard(standard: MapStandard) -> Self {
        match standard {
            MapStandard::Isom2017 => Sizes {
                circle: 5.0,
                finish_inner: 5.0,
                finish_outer: 7.0,
                triangle: 7.0,
                line: 0.35,
                number: 4.0,
                boundary: 0.7,
            },
            MapStandard::Issprom2019 => Sizes {
                circle: 6.0,
                finish_inner: 5.0,
                finish_outer: 7.0,
                triangle: 7.0,
                line: 0.35,
                number: 4.0,
                boundary: 0.7,
            },
        }
    }
}

/// Draws one course over the map.
pub fn draw_course(
    pixmap: &mut sk::Pixmap,
    view: &View,
    event: &Event,
    course: &Course,
    standard: MapStandard,
) {
    let size = Sizes::for_standard(standard);
    let [r, g, b] = COURSE_PURPLE.to_srgb();
    let mut paint = sk::Paint::default();
    paint.set_color_rgba8(r, g, b, 230);
    paint.anti_alias = true;
    let stroke = |mm: f64| sk::Stroke {
        width: (mm * view.pixels_per_mm) as f32,
        line_cap: sk::LineCap::Round,
        line_join: sk::LineJoin::Round,
        ..sk::Stroke::default()
    };
    let line = stroke(size.line);
    let draw = |pixmap: &mut sk::Pixmap, pts: &[Point], st: &sk::Stroke, close: bool| {
        if let Some(path) = crate::polyline_path(view, pts, close) {
            pixmap.stroke_path(&path, &paint, st, sk::Transform::identity(), None);
        }
    };

    for (_, boundary) in event.boundaries_on(Some(&course.name)) {
        draw(pixmap, boundary, &stroke(size.boundary), false);
    }

    // Map issue points aren't part of the run; drop them.
    let run: Vec<_> = course
        .controls
        .iter()
        .filter(|cc| event.controls[cc.control].kind != ControlKind::MapIssue)
        .collect();
    let stops: Vec<_> = run.iter().map(|cc| &event.controls[cc.control]).collect();
    let indices: Vec<usize> = run.iter().map(|cc| cc.control).collect();

    // How far each leg line stays away from a control's centre.
    let clearance = |kind: ControlKind| match kind {
        ControlKind::Start => size.triangle / 3f64.sqrt() + 0.3,
        ControlKind::Finish => size.finish_outer / 2.0 + 0.3,
        _ => size.circle / 2.0 + 0.3,
    };

    for (n, w) in indices.windows(2).enumerate() {
        let (a, b) = (stops[n], stops[n + 1]);
        let mut pts = vec![a.position];
        pts.extend_from_slice(event.leg_bends(w[0], w[1]));
        pts.push(b.position);
        let len: f64 = pts.windows(2).map(|s| s[0].distance(s[1])).sum();
        let (ca, cb) = (clearance(a.kind), clearance(b.kind));
        if len > ca + cb + 0.5 {
            let pl = crate::polyline::Polyline::new(pts);
            draw(pixmap, &pl.cut(ca, len - cb), &line, false);
        }
    }

    let mut number = 0;
    for (i, c) in stops.iter().enumerate() {
        match c.kind {
            ControlKind::Start => {
                let toward = stops.get(i + 1).map_or(0.0, |next| {
                    let d = next.position - c.position;
                    d.y.atan2(d.x)
                });
                let r = size.triangle / 3f64.sqrt();
                let tri: Vec<Point> = (0..3)
                    .map(|k| {
                        c.position
                            + Point::new(r, 0.0)
                                .rotated(toward + f64::from(k) * crate::FULL_TURN / 3.0)
                    })
                    .collect();
                draw(pixmap, &tri, &line, true);
            }
            ControlKind::Finish => {
                for d in [size.finish_inner, size.finish_outer] {
                    circle(pixmap, view, c.position, d / 2.0, &paint, &line);
                }
            }
            _ => {
                number += 1;
                circle(pixmap, view, c.position, size.circle / 2.0, &paint, &line);
                // Purple Pen stores where the number's centre goes.
                let offset = run[i]
                    .number_offset
                    .unwrap_or(Point::new(size.circle * 0.8, size.circle * 0.7));
                let unit = size.number / 6.0;
                let digits = number.to_string().len() as f64;
                let half = Point::new((digits * 5.5 - 1.5) * unit / 2.0, 3.0 * unit);
                draw_number(
                    pixmap,
                    view,
                    number,
                    c.position + offset - half,
                    size.number,
                    &paint,
                );
            }
        }
    }
}

fn circle(
    pixmap: &mut sk::Pixmap,
    view: &View,
    center: Point,
    radius: f64,
    paint: &sk::Paint,
    st: &sk::Stroke,
) {
    let (x, y) = view.to_px(center);
    if let Some(path) = sk::PathBuilder::from_circle(x, y, (radius * view.pixels_per_mm) as f32) {
        pixmap.stroke_path(&path, paint, st, sk::Transform::identity(), None);
    }
}

/// Digit outlines on a 4 by 6 grid, y up.
pub(crate) const DIGITS: [&[&[(f64, f64)]]; 10] = [
    &[&[
        (1., 0.),
        (3., 0.),
        (4., 1.),
        (4., 5.),
        (3., 6.),
        (1., 6.),
        (0., 5.),
        (0., 1.),
        (1., 0.),
    ]],
    &[&[(1., 5.), (2., 6.), (2., 0.)], &[(1., 0.), (3., 0.)]],
    &[&[
        (0., 5.),
        (1., 6.),
        (3., 6.),
        (4., 5.),
        (4., 4.),
        (0., 0.),
        (4., 0.),
    ]],
    &[
        &[
            (0., 5.),
            (1., 6.),
            (3., 6.),
            (4., 5.),
            (4., 4.),
            (3., 3.),
            (1.5, 3.),
        ],
        &[(3., 3.), (4., 2.), (4., 1.), (3., 0.), (1., 0.), (0., 1.)],
    ],
    &[&[(3., 0.), (3., 6.), (0., 2.), (4., 2.)]],
    &[&[
        (4., 6.),
        (0., 6.),
        (0., 3.5),
        (3., 3.5),
        (4., 2.5),
        (4., 1.),
        (3., 0.),
        (1., 0.),
        (0., 1.),
    ]],
    &[&[
        (3.5, 6.),
        (1., 6.),
        (0., 5.),
        (0., 1.),
        (1., 0.),
        (3., 0.),
        (4., 1.),
        (4., 2.5),
        (3., 3.5),
        (0., 3.5),
    ]],
    &[&[(0., 6.), (4., 6.), (1.5, 0.)]],
    &[&[
        (1., 3.),
        (0., 4.),
        (0., 5.),
        (1., 6.),
        (3., 6.),
        (4., 5.),
        (4., 4.),
        (3., 3.),
        (1., 3.),
        (0., 2.),
        (0., 1.),
        (1., 0.),
        (3., 0.),
        (4., 1.),
        (4., 2.),
        (3., 3.),
    ]],
    &[&[
        (0.5, 0.),
        (3., 0.),
        (4., 1.),
        (4., 5.),
        (3., 6.),
        (1., 6.),
        (0., 5.),
        (0., 3.5),
        (1., 2.5),
        (4., 2.5),
    ]],
];

/// Draws a number with its bottom-left corner at `at`, `height` mm tall.
fn draw_number(
    pixmap: &mut sk::Pixmap,
    view: &View,
    n: u32,
    at: Point,
    height: f64,
    paint: &sk::Paint,
) {
    let unit = height / 6.0;
    let st = sk::Stroke {
        width: (unit * 0.9 * view.pixels_per_mm) as f32,
        line_cap: sk::LineCap::Round,
        line_join: sk::LineJoin::Round,
        ..sk::Stroke::default()
    };
    let mut paths = Vec::new();
    let mut x = at.x;
    for ch in n.to_string().chars() {
        let d = ch.to_digit(10).unwrap_or(0) as usize;
        for stroke in DIGITS[d] {
            let pts: Vec<Point> = stroke
                .iter()
                .map(|&(dx, dy)| Point::new(x + dx * unit, at.y + dy * unit))
                .collect();
            paths.extend(crate::polyline_path(view, &pts, false));
        }
        x += unit * 5.5;
    }
    // A thin white halo first, so numbers stay readable over busy map detail.
    let mut white = sk::Paint::default();
    white.set_color_rgba8(255, 255, 255, 255);
    white.anti_alias = true;
    let halo = sk::Stroke {
        width: st.width + (0.25 * view.pixels_per_mm) as f32,
        ..st.clone()
    };
    for path in &paths {
        pixmap.stroke_path(path, &white, &halo, sk::Transform::identity(), None);
    }
    for path in &paths {
        pixmap.stroke_path(path, paint, &st, sk::Transform::identity(), None);
    }
}
