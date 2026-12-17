//! The description symbols, drawn as vector shapes of our own on a unit
//! cell: the centre is (0, 0), x runs right and y up, and the box edge is
//! at 0.5. The pictograms follow the IOF International Specification for
//! Control Descriptions 2018, redrawn by eye from its tables: the same
//! proportions, stroke weight and dot size as the printed symbols, in our
//! own line work.
//!
//! Symbols are looked up by Purple Pen's `iof-2004-ref` (see `refs.rs`),
//! which keeps the 2004 numbers: the 2018 spec calls canopy 5.21, stairway
//! 5.22 and out of bounds area 5.23, Purple Pen says 5.23, 5.24 and 5.25.

use std::f32::consts::{FRAC_1_SQRT_2, PI, TAU};

use super::canvas::Canvas;
use super::refs::{Dir, split_ref};

type P = (f32, f32);

/// One piece of a symbol.
#[derive(Clone, Debug)]
pub(super) enum Shape {
    Line(Vec<P>),
    Loop(Vec<P>),
    Fill(Vec<P>),
    Dot(P, f32),
    Ring(P, f32),
    /// The strokes that follow are this many times the usual width.
    Weight(f32),
}

/// Stroke width of symbol lines, as a share of the cell (the spec's
/// pictograms are about 5.5 hundredths of the box).
pub(super) const LINE: f32 = 0.057;
/// Column G is drawn a little lighter than the feature symbols.
const G_WEIGHT: f32 = 0.8;
const G_DOT: f32 = 0.055;
const SQRT_HALF: f32 = FRAC_1_SQRT_2;

fn turn_by(p: P, angle: f32) -> P {
    let (s, c) = angle.sin_cos();
    (p.0 * c - p.1 * s, p.0 * s + p.1 * c)
}

fn rotated(shapes: Vec<Shape>, angle: f32) -> Vec<Shape> {
    let turn = |p: P| turn_by(p, angle);
    shapes
        .into_iter()
        .map(|sh| match sh {
            Shape::Line(v) => Shape::Line(v.into_iter().map(turn).collect()),
            Shape::Loop(v) => Shape::Loop(v.into_iter().map(turn).collect()),
            Shape::Fill(v) => Shape::Fill(v.into_iter().map(turn).collect()),
            Shape::Dot(p, r) => Shape::Dot(turn(p), r),
            Shape::Ring(p, r) => Shape::Ring(turn(p), r),
            Shape::Weight(w) => Shape::Weight(w),
        })
        .collect()
}

fn ellipse(cx: f32, cy: f32, rx: f32, ry: f32) -> Vec<P> {
    (0..32)
        .map(|i| {
            let t = TAU * i as f32 / 32.0;
            (cx + rx * t.cos(), cy + ry * t.sin())
        })
        .collect()
}

/// An arc of a circle from `from` to `to` degrees (counter-clockwise from
/// east; `to` may be smaller than `from` to go the other way round).
fn arc(c: P, r: f32, from: f32, to: f32) -> Vec<P> {
    let steps = ((to - from).abs() / 8.0).ceil().max(2.0) as usize;
    (0..=steps)
        .map(|i| {
            let a = (from + (to - from) * i as f32 / steps as f32).to_radians();
            (c.0 + r * a.cos(), c.1 + r * a.sin())
        })
        .collect()
}

/// A smooth curve through `pts` (Catmull-Rom).
fn spline(pts: &[P]) -> Vec<P> {
    let n = pts.len();
    if n < 3 {
        return pts.to_vec();
    }
    let at = |i: isize| pts[i.clamp(0, n as isize - 1) as usize];
    let mut out = Vec::new();
    for i in 0..n - 1 {
        let (p0, p1, p2, p3) = (
            at(i as isize - 1),
            at(i as isize),
            at(i as isize + 1),
            at(i as isize + 2),
        );
        for k in 0..8 {
            let t = k as f32 / 8.0;
            let (t2, t3) = (t * t, t * t * t);
            let f = |a: f32, b: f32, c: f32, d: f32| {
                0.5 * (2.0 * b
                    + (-a + c) * t
                    + (2.0 * a - 5.0 * b + 4.0 * c - d) * t2
                    + (-a + 3.0 * b - 3.0 * c + d) * t3)
            };
            out.push((f(p0.0, p1.0, p2.0, p3.0), f(p0.1, p1.1, p2.1, p3.1)));
        }
    }
    out.push(pts[n - 1]);
    out
}

/// A wavy line from `a` to `b` with `cycles` waves of height `amp`.
fn wave(a: P, b: P, amp: f32, cycles: f32) -> Vec<P> {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len = dx.hypot(dy).max(1e-6);
    let (nx, ny) = (-dy / len, dx / len);
    let steps = (cycles * 12.0).ceil().max(8.0) as usize;
    (0..=steps)
        .map(|i| {
            let t = i as f32 / steps as f32;
            let off = amp * (TAU * cycles * t).sin();
            (a.0 + dx * t + nx * off, a.1 + dy * t + ny * off)
        })
        .collect()
}

fn lerp(a: P, b: P, t: f32) -> P {
    (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
}

fn add(a: P, b: P) -> P {
    (a.0 + b.0, a.1 + b.1)
}

fn scale(a: P, k: f32) -> P {
    (a.0 * k, a.1 * k)
}

/// Dashes along a line, as (start, end) shares of its length.
fn dashes(a: P, b: P, spans: &[(f32, f32)]) -> Vec<Shape> {
    spans
        .iter()
        .map(|&(s, e)| Shape::Line(vec![lerp(a, b, s), lerp(a, b, e)]))
        .collect()
}

fn line(pts: &[P]) -> Shape {
    Shape::Line(pts.to_vec())
}

fn dot(x: f32, y: f32, r: f32) -> Shape {
    Shape::Dot((x, y), r)
}

/// An upright filled triangle with its base centred on (`cx`, `cy`).
fn triangle(cx: f32, cy: f32, w: f32, h: f32) -> Shape {
    Shape::Fill(vec![
        (cx - w / 2.0, cy - h / 2.0),
        (cx + w / 2.0, cy - h / 2.0),
        (cx, cy + h / 2.0),
    ])
}

fn square(half: f32) -> Vec<P> {
    vec![(-half, -half), (half, -half), (half, half), (-half, half)]
}

fn moved(shapes: Vec<Shape>, dx: f32, dy: f32) -> Vec<Shape> {
    let by = |p: P| (p.0 + dx, p.1 + dy);
    shapes
        .into_iter()
        .map(|sh| match sh {
            Shape::Line(v) => Shape::Line(v.into_iter().map(by).collect()),
            Shape::Loop(v) => Shape::Loop(v.into_iter().map(by).collect()),
            Shape::Fill(v) => Shape::Fill(v.into_iter().map(by).collect()),
            Shape::Dot(p, r) => Shape::Dot(by(p), r),
            Shape::Ring(p, r) => Shape::Ring(by(p), r),
            Shape::Weight(w) => Shape::Weight(w),
        })
        .collect()
}

/// The same shapes mirrored left to right.
fn mirror_x(shapes: &[Shape]) -> Vec<Shape> {
    let flip = |p: &P| (-p.0, p.1);
    shapes
        .iter()
        .map(|sh| match sh {
            Shape::Line(v) => Shape::Line(v.iter().map(flip).collect()),
            Shape::Loop(v) => Shape::Loop(v.iter().map(flip).collect()),
            Shape::Fill(v) => Shape::Fill(v.iter().map(flip).collect()),
            Shape::Dot(p, r) => Shape::Dot(flip(p), *r),
            Shape::Ring(p, r) => Shape::Ring(flip(p), *r),
            Shape::Weight(w) => Shape::Weight(*w),
        })
        .collect()
}

/// A saltire.
fn cross(r: f32) -> Vec<Shape> {
    vec![line(&[(-r, r), (r, -r)]), line(&[(r, r), (-r, -r)])]
}

/// Diagonal lines (rising to the right when `rising`) at the given
/// offsets, clipped to the square of half-side `h`.
fn hatch(rising: bool, offsets: &[f32], h: f32) -> Vec<Shape> {
    offsets
        .iter()
        .filter_map(|&o| {
            // x - y = o (rising) or x + y = o; both stay in the square
            // for the same span of x.
            let (x0, x1) = ((-h).max(o - h), h.min(o + h));
            if x1 - x0 < 0.02 {
                return None;
            }
            Some(if rising {
                line(&[(x0, x0 - o), (x1, x1 - o)])
            } else {
                line(&[(x0, o - x0), (x1, o - x1)])
            })
        })
        .collect()
}

/// A little "u" with its open end up: ends `0.1` above the arc's centre.
fn cup(cx: f32, cy: f32, r: f32) -> Shape {
    let mut v = vec![(cx - r, cy + 0.1)];
    v.extend(arc((cx, cy), r, 180.0, 360.0));
    v.push((cx + r, cy + 0.1));
    Shape::Line(v)
}

/// The outline of five overlapping round petals of radius `r`, their
/// centres `d` from `c`, one of them straight up.
fn flower(c: P, r: f32, d: f32) -> Vec<P> {
    (0..120)
        .map(|i| {
            let a = TAU * i as f32 / 120.0;
            let (s, co) = a.sin_cos();
            // How far a ray from the middle runs inside the union of the
            // petal circles.
            let reach = (0..5)
                .filter_map(|k| {
                    let pa = PI / 2.0 + TAU * k as f32 / 5.0;
                    let delta = a - pa;
                    let across = d * delta.sin();
                    (across.abs() <= r).then(|| d * delta.cos() + (r * r - across * across).sqrt())
                })
                .fold(0.0, f32::max);
            (c.0 + reach * co, c.1 + reach * s)
        })
        .collect()
}

/// A run of `n` round humps between x0 and x1, resting on `y`, `h` high:
/// the water wave of the lake, pond and well symbols.
fn arches(x0: f32, x1: f32, y: f32, h: f32, n: usize) -> Vec<P> {
    let w = (x1 - x0) / n as f32;
    let mut v = Vec::new();
    for k in 0..n {
        for i in 0..=10 {
            let t = PI * i as f32 / 10.0;
            let x = x0 + w * (k as f32 + 0.5) - 0.5 * w * t.cos();
            if k > 0 && i == 0 {
                continue;
            }
            v.push((x, y + h * t.sin()));
        }
    }
    v
}

/// The three horizontal strokes of the marsh symbols' outline, wide in the
/// middle.
fn marsh_lines(rows: &[(f32, f32)]) -> Vec<Shape> {
    rows.iter()
        .map(|&(y, half)| line(&[(-half, y), (half, y)]))
        .collect()
}

/// A tree in outline: a triangle for a prominent tree, two tiers for a
/// needle leaved one.
fn tree_outline(tiers: bool) -> Vec<Shape> {
    let mut v = Vec::new();
    if tiers {
        v.push(Shape::Loop(vec![(0.0, 0.36), (-0.15, 0.08), (0.15, 0.08)]));
        v.push(Shape::Loop(vec![(0.0, 0.2), (-0.22, -0.12), (0.22, -0.12)]));
        v.push(line(&[(0.0, -0.12), (0.0, -0.32)]));
    } else {
        v.push(Shape::Loop(vec![
            (0.0, 0.37),
            (-0.19, -0.12),
            (0.19, -0.12),
        ]));
        v.push(line(&[(0.0, -0.12), (0.0, -0.29)]));
    }
    v
}

/// Column G shapes: lighter lines, drawn pointing east and then turned.
fn lighter(mut shapes: Vec<Shape>) -> Vec<Shape> {
    shapes.insert(0, Shape::Weight(G_WEIGHT));
    shapes
}

/// A point symbol's shapes for `iof_ref`, or `None` if we don't draw it.
pub(super) fn shapes(iof_ref: &str) -> Option<Vec<Shape>> {
    let (base, dir) = split_ref(iof_ref);
    let angle = |default: Dir| dir.unwrap_or(default).angle();
    let toward = |canonical: Vec<Shape>, default: Dir| rotated(canonical, angle(default));
    Some(match base {
        // Column C: which of several similar features.
        "0.1" | "0.2" => {
            let arrow = vec![
                line(&[(-0.33, 0.0), (0.34, 0.0)]),
                line(&[(0.18, 0.14), (0.34, 0.0), (0.18, -0.14)]),
            ];
            toward(arrow, if base == "0.1" { Dir::N } else { Dir::SE })
        }
        "0.3" => vec![
            line(&[(-0.31, 0.18), (0.31, 0.18)]),
            dot(0.0, 0.18, 0.09),
            line(&[(-0.31, -0.18), (0.31, -0.18)]),
        ],
        "0.4" => vec![
            line(&[(-0.31, 0.18), (0.31, 0.18)]),
            line(&[(-0.31, -0.18), (0.31, -0.18)]),
            dot(0.0, -0.18, 0.09),
        ],
        "0.5" => vec![
            line(&[(-0.24, 0.3), (-0.24, -0.3)]),
            line(&[(0.24, 0.3), (0.24, -0.3)]),
            line(&[(0.0, 0.15), (0.0, -0.15)]),
            dot(0.0, 0.0, 0.09),
        ],

        // Land forms.
        "1.1" => vec![
            line(&spline(&[
                (-0.3, 0.33),
                (-0.27, 0.1),
                (-0.27, -0.1),
                (-0.3, -0.32),
            ])),
            line(&spline(&[
                (-0.2, 0.33),
                (-0.12, 0.24),
                (0.03, 0.2),
                (0.2, 0.2),
                (0.26, 0.12),
                (0.26, -0.08),
                (0.2, -0.16),
                (0.05, -0.18),
                (-0.1, -0.22),
                (-0.19, -0.31),
            ])),
        ],
        "1.2" => vec![
            line(&spline(&[
                (-0.32, 0.34),
                (-0.29, 0.1),
                (-0.29, -0.1),
                (-0.32, -0.34),
            ])),
            line(&spline(&[
                (-0.19, 0.34),
                (-0.19, 0.22),
                (-0.12, 0.1),
                (0.0, 0.07),
                (0.25, 0.07),
                (0.35, 0.02),
                (0.33, -0.05),
                (0.2, -0.08),
                (0.0, -0.09),
                (-0.12, -0.12),
                (-0.19, -0.22),
                (-0.19, -0.34),
            ])),
        ],
        "1.3" => vec![line(&spline(&[
            (-0.34, -0.31),
            (-0.24, -0.28),
            (-0.19, -0.15),
            (-0.17, 0.0),
            (-0.14, 0.2),
            (-0.07, 0.32),
            (0.0, 0.35),
            (0.07, 0.32),
            (0.14, 0.2),
            (0.17, 0.0),
            (0.19, -0.15),
            (0.24, -0.28),
            (0.34, -0.31),
        ]))],
        "1.4" => {
            let mut v = vec![line(&spline(&[
                (-0.35, 0.07),
                (-0.2, 0.0),
                (0.0, -0.03),
                (0.2, 0.0),
                (0.35, 0.07),
            ]))];
            for (x, dx) in [(-0.25, -0.02), (-0.085, 0.0), (0.085, 0.0), (0.25, 0.02)] {
                v.push(line(&[(x, -0.01), (x + dx, -0.15)]));
            }
            moved(v, 0.0, 0.04)
        }
        "1.5" => {
            let c = (0.0, 0.02);
            let mut v = vec![line(&arc(c, 0.34, 232.0, -52.0))];
            for a in [192.0_f32, 128.0, 52.0, -12.0] {
                let (s, co) = a.to_radians().sin_cos();
                v.push(line(&[
                    (c.0 + 0.34 * co, c.1 + 0.34 * s),
                    (c.0 + 0.17 * co, c.1 + 0.17 * s),
                ]));
            }
            v
        }
        "1.6" => {
            let mut v = vec![line(&[(-0.36, 0.0), (0.36, 0.0)])];
            for x in [-0.23, -0.08, 0.08, 0.23] {
                v.push(line(&[(x, 0.13), (x, -0.13)]));
            }
            v
        }
        "1.7" => vec![line(&[(-0.19, -0.31), (0.0, 0.37), (0.19, -0.31)])],
        "1.8" => {
            let d = (SQRT_HALF, -SQRT_HALF);
            let n = (SQRT_HALF, SQRT_HALF);
            let mut v = Vec::new();
            for s in [-1.0, 1.0] {
                let o = scale(n, 0.09 * s);
                v.push(line(&[add(o, scale(d, -0.29)), add(o, scale(d, 0.29))]));
            }
            for k in [-0.15, 0.0, 0.15] {
                v.push(dot(d.0 * k, d.1 * k, 0.035));
            }
            v
        }
        "1.9" => vec![Shape::Loop(ellipse(0.0, 0.0, 0.34, 0.2))],
        "1.10" => vec![dot(0.0, 0.0, 0.18)],
        "1.11" => {
            let left = vec![line(&spline(&[
                (-0.22, 0.3),
                (-0.14, 0.18),
                (-0.11, 0.0),
                (-0.14, -0.18),
                (-0.22, -0.3),
            ]))];
            let mut v = mirror_x(&left);
            v.extend(left);
            v
        }
        "1.12" => vec![
            Shape::Loop(ellipse(0.0, 0.0, 0.34, 0.2)),
            line(&[(-0.29, 0.0), (-0.14, 0.0)]),
            line(&[(0.29, 0.0), (0.14, 0.0)]),
        ],
        "1.13" => moved(
            vec![Shape::Line(arc((0.0, 0.0), 0.25, 140.0, 400.0))],
            0.0,
            0.04,
        ),
        "1.14" => vec![line(&[(-0.26, 0.25), (0.0, -0.23), (0.26, 0.25)])],
        "1.15" => vec![
            cup(-0.21, 0.13, 0.085),
            cup(0.21, 0.13, 0.085),
            cup(0.0, -0.17, 0.085),
        ],
        "1.16" => vec![
            line(&[(-0.35, 0.0), (0.35, 0.0)]),
            line(&[(0.0, -0.35), (0.0, 0.35)]),
            line(&[(-0.21, 0.21), (0.21, -0.21)]),
            line(&[(-0.21, -0.21), (0.21, 0.21)]),
        ],

        // Rock and boulders.
        "2.1" => {
            let mut v = vec![line(&[
                (-0.34, -0.1),
                (-0.34, 0.1),
                (0.34, 0.1),
                (0.34, -0.1),
            ])];
            for x in [-0.115, 0.115] {
                v.push(line(&[(x, 0.1), (x, -0.1)]));
            }
            v
        }
        "2.2" => vec![Shape::Fill(vec![
            (-0.17, -0.33),
            (0.17, -0.33),
            (0.07, -0.02),
            (0.0, 0.38),
            (-0.07, -0.02),
        ])],
        "2.3" => vec![
            line(&spline(&[
                (-0.13, 0.33),
                (-0.02, 0.2),
                (0.02, 0.0),
                (-0.02, -0.2),
                (-0.13, -0.33),
            ])),
            line(&spline(&[(-0.3, 0.0), (0.0, 0.05), (0.26, 0.15)])),
            line(&spline(&[(-0.3, 0.0), (0.0, -0.05), (0.26, -0.15)])),
        ],
        "2.4" => vec![Shape::Fill(vec![
            (-0.29, -0.25),
            (0.29, -0.25),
            (0.0, 0.25),
        ])],
        "2.5" => {
            let mut v = vec![triangle(0.0, 0.0, 0.25, 0.22)];
            for (x, y) in [(-0.22, 0.21), (0.22, 0.21), (-0.22, -0.21), (0.22, -0.21)] {
                v.push(triangle(x, y, 0.25, 0.22));
            }
            v
        }
        "2.6" => vec![
            Shape::Fill(vec![(-0.36, -0.14), (-0.14, 0.26), (0.06, -0.14)]),
            Shape::Fill(vec![(-0.12, -0.24), (0.14, 0.15), (0.33, -0.24)]),
        ],
        "2.7" => (0..25)
            .map(|i| {
                let (x, y) = ((i % 5) as f32 - 2.0, (i / 5) as f32 - 2.0);
                dot(x * 0.145, y * 0.145, 0.038)
            })
            .collect(),
        "2.8" => (0..8)
            .map(|i| {
                // The straight spokes run a little longer than the diagonals.
                let reach = if i % 2 == 0 { 0.36 } else { 0.28 };
                let a = i as f32 * PI / 4.0;
                let (s, c) = a.sin_cos();
                line(&[(0.12 * c, 0.12 * s), (reach * c, reach * s)])
            })
            .collect(),
        "2.9" => {
            let right = vec![line(&[
                (0.24, 0.34),
                (0.1, 0.34),
                (0.1, -0.34),
                (0.24, -0.34),
            ])];
            let mut v = mirror_x(&right);
            v.extend(right);
            v
        }
        "2.10" => vec![line(&[
            (-0.37, 0.26),
            (-0.2, 0.26),
            (-0.2, -0.26),
            (0.2, -0.26),
            (0.2, 0.26),
            (0.37, 0.26),
        ])],

        // Water and marsh.
        "3.1" => vec![
            Shape::Loop(ellipse(0.0, 0.0, 0.35, 0.21)),
            line(&arches(-0.19, 0.19, -0.07, 0.14, 2)),
        ],
        "3.2" | "3.3" | "3.11" => {
            let mut v = vec![line(&arches(-0.3, 0.3, 0.26, 0.08, 3))];
            match base {
                "3.2" => {
                    let mut u = vec![(-0.2, 0.08)];
                    u.extend(arc((0.0, -0.06), 0.2, 180.0, 360.0));
                    u.push((0.2, 0.08));
                    v.push(Shape::Line(u));
                }
                "3.3" => v.push(line(&[(-0.18, 0.08), (0.0, -0.28), (0.18, 0.08)])),
                _ => v.push(Shape::Loop(vec![
                    (-0.25, 0.06),
                    (0.25, 0.06),
                    (0.25, -0.28),
                    (-0.25, -0.28),
                ])),
            }
            v
        }
        "3.4" => vec![line(&wave((-0.32, 0.32), (0.32, -0.32), 0.115, 2.5))],
        "3.5" => {
            let d = (SQRT_HALF, -SQRT_HALF);
            let n = (SQRT_HALF, SQRT_HALF);
            let mut v = Vec::new();
            for s in [-1.0, 1.0] {
                let o = scale(n, 0.17 * s);
                v.extend(dashes(
                    add(o, scale(d, -0.31)),
                    add(o, scale(d, 0.31)),
                    &[(0.0, 0.26), (0.37, 0.63), (0.74, 1.0)],
                ));
            }
            v.push(line(&wave(scale(d, -0.3), scale(d, 0.3), 0.07, 2.5)));
            v
        }
        "3.6" => (0..5)
            .map(|i| {
                let p = lerp((-0.24, 0.24), (0.24, -0.24), i as f32 / 4.0);
                dot(p.0, p.1, 0.032 + 0.004 * i as f32)
            })
            .collect(),
        "3.7" => marsh_lines(&[
            (0.29, 0.16),
            (0.145, 0.23),
            (0.0, 0.31),
            (-0.145, 0.23),
            (-0.29, 0.16),
        ]),
        "3.8" => {
            let mut v = marsh_lines(&[(0.3, 0.33), (-0.3, 0.33)]);
            for (y, gap) in [(0.15, 0.17), (0.0, 0.24), (-0.15, 0.17)] {
                v.push(line(&[(-0.33, y), (-gap, y)]));
                v.push(line(&[(gap, y), (0.33, y)]));
            }
            v
        }
        "3.9" => vec![
            Shape::Ring((0.0, 0.12), 0.2),
            line(&arches(-0.2, 0.2, -0.3, 0.075, 2)),
        ],
        "3.10" => vec![
            // The hook at the head of the spring, then the water running
            // away from it.
            line(&arc((-0.17, 0.13), 0.16, 25.0, 255.0)),
            line(&spline(&[
                (-0.22, 0.12),
                (-0.1, 0.05),
                (0.04, -0.02),
                (0.12, -0.08),
                (0.1, -0.18),
                (0.2, -0.24),
                (0.28, -0.2),
                (0.27, -0.3),
                (0.21, -0.35),
            ])),
        ],

        // Vegetation.
        "4.1" => vec![Shape::Loop(vec![
            (0.0, 0.33),
            (0.33, 0.0),
            (0.0, -0.33),
            (-0.33, 0.0),
        ])],
        "4.2" => {
            let corners = [(0.0, 0.31), (0.31, 0.0), (0.0, -0.31), (-0.31, 0.0)];
            let mut v = Vec::new();
            for i in 0..4 {
                let (a, b) = (corners[i], corners[(i + 1) % 4]);
                for k in 0..3 {
                    let p = lerp(a, b, k as f32 / 3.0);
                    v.push(dot(p.0, p.1, 0.04));
                }
            }
            v
        }
        "4.3" => vec![Shape::Loop(vec![
            (0.0, 0.31),
            (-0.3, 0.0),
            (0.0, -0.29),
            (0.31, 0.05),
            (0.0, 0.05),
        ])],
        "4.4" => (0..12)
            .map(|i| {
                let a = TAU * i as f32 / 12.0;
                dot(0.31 * a.cos(), 0.31 * a.sin(), 0.038)
            })
            .collect(),
        "4.5" => {
            let offsets = [-0.3, -0.1, 0.1, 0.3];
            let mut v = vec![Shape::Weight(0.85)];
            v.extend(hatch(true, &offsets, 0.33));
            v.extend(hatch(false, &offsets, 0.33));
            v
        }
        "4.6" => {
            let (a, b): (P, P) = ((-0.36, -0.3), (0.36, 0.34));
            let rings = [0.17, 0.5, 0.84];
            let mut v = Vec::new();
            let mut from = 0.0;
            for t in rings {
                let r = 0.085 / (b.0 - a.0).hypot(b.1 - a.1);
                v.push(line(&[lerp(a, b, from), lerp(a, b, t - r)]));
                v.push(Shape::Ring(lerp(a, b, t), 0.075));
                from = t + r;
            }
            v.push(line(&[lerp(a, b, from), b]));
            v
        }
        "4.7" => {
            let mut v = Vec::new();
            for k in 0..5 {
                let t = k as f32 / 4.0;
                let p = lerp((-0.26, 0.3), (0.27, 0.02), t);
                v.push(dot(p.0, p.1, 0.038));
            }
            for k in 0..4 {
                let t = k as f32 / 4.0;
                let p = lerp((-0.26, -0.28), (0.27, 0.0), t);
                v.push(dot(p.0, p.1, 0.038));
            }
            v
        }
        "4.8" => vec![
            Shape::Loop(vec![
                (-0.3, -0.12),
                (-0.12, 0.36),
                (0.0, 0.05),
                (0.12, 0.36),
                (0.3, -0.12),
            ]),
            line(&[(-0.12, -0.12), (-0.12, -0.3)]),
            line(&[(0.12, -0.12), (0.12, -0.3)]),
        ],
        "4.9" => tree_outline(false),
        "4.10" => {
            let mut v = vec![Shape::Ring((0.0, 0.0), 0.31)];
            v.extend(cross(0.31 * SQRT_HALF));
            v
        }

        // Man-made features.
        "5.1" => vec![line(&[(-0.35, -0.34), (0.35, 0.36)])],
        "5.2" => dashes(
            (-0.35, -0.34),
            (0.35, 0.36),
            &[(0.0, 0.27), (0.37, 0.63), (0.73, 1.0)],
        ),
        "5.3" => {
            // Three rows of dots along the diagonal, the middle one
            // staggered.
            let d = (SQRT_HALF, SQRT_HALF);
            let n = (-SQRT_HALF, SQRT_HALF);
            let mut v = Vec::new();
            for (off, alongs) in [
                (-0.13_f32, [-0.27, -0.09, 0.09, 0.27].as_slice()),
                (0.0, [-0.18, 0.0, 0.18].as_slice()),
                (0.13, [-0.27, -0.09, 0.09, 0.27].as_slice()),
            ] {
                for &along in alongs {
                    let p = add(scale(d, along), scale(n, off));
                    v.push(dot(p.0, p.1, 0.038));
                }
            }
            v
        }
        "5.4" => vec![
            line(&[
                (-0.36, -0.1),
                (-0.2, -0.1),
                (0.1, 0.2),
                (0.14, 0.26),
                (0.14, 0.37),
            ]),
            line(&[
                (-0.08, -0.37),
                (-0.08, -0.22),
                (0.2, 0.06),
                (0.28, 0.12),
                (0.37, 0.12),
            ]),
        ],
        "5.5" => {
            let mut v = vec![line(&[(-0.34, -0.33), (0.36, 0.37)])];
            for t in [0.2, 0.5, 0.8] {
                let c = lerp((-0.34, -0.33), (0.36, 0.37), t);
                v.push(line(&[
                    (c.0 - 0.085, c.1 + 0.085),
                    (c.0 + 0.085, c.1 - 0.085),
                ]));
            }
            v
        }
        "5.6" => {
            let (a, b): (P, P) = ((-0.33, -0.33), (0.35, 0.35));
            let mut v = vec![
                line(&[a, b]),
                Shape::Ring((0.0, 0.0), 0.18),
                line(&[(-0.12, 0.12), (0.12, -0.12)]),
            ];
            for t in [0.5 - 0.27, 0.5 + 0.27] {
                let c = lerp(a, b, t);
                v.push(line(&[(c.0 - 0.08, c.1 + 0.08), (c.0 + 0.08, c.1 - 0.08)]));
            }
            v
        }
        "5.7" => vec![
            line(&[(-0.34, 0.14), (0.34, 0.14)]),
            line(&[(-0.34, -0.14), (0.34, -0.14)]),
            line(&[(-0.1, 0.34), (0.0, 0.14), (0.1, 0.34)]),
            line(&[(-0.1, -0.34), (0.0, -0.14), (0.1, -0.34)]),
        ],
        "5.8" => {
            let (a, b) = ((-0.36, -0.33), (0.37, 0.34));
            let at = |t| lerp(a, b, t);
            vec![
                line(&[a, b]),
                dot(at(0.1).0, at(0.1).1, 0.085),
                dot(at(0.5).0, at(0.5).1, 0.095),
                dot(at(0.88).0, at(0.88).1, 0.09),
            ]
        }
        "5.9" => {
            let mut v = vec![line(&[
                (-0.28, -0.33),
                (-0.28, -0.14),
                (0.16, 0.3),
                (0.16, 0.14),
            ])];
            for x in [-0.12, 0.02] {
                v.push(line(&[(x, x + 0.14), (x, x - 0.05)]));
            }
            v
        }
        "5.10" => vec![
            line(&[(-0.28, 0.0), (-0.1, 0.0)]),
            line(&[(-0.1, 0.34), (-0.1, -0.34)]),
            line(&[(0.1, 0.34), (0.1, -0.34)]),
            line(&[(0.1, 0.0), (0.28, 0.0)]),
        ],
        "5.11" => vec![Shape::Fill(square(0.29))],
        "5.12" => {
            let mut v = vec![Shape::Loop(square(0.29)), Shape::Weight(0.75)];
            v.extend(hatch(true, &[-0.28, -0.04, 0.2], 0.29));
            v
        }
        "5.13" => {
            let mut v = Vec::new();
            for (sx, sy) in [(1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)] {
                v.push(line(&[
                    (sx * 0.11, sy * 0.28),
                    (sx * 0.28, sy * 0.28),
                    (sx * 0.28, sy * 0.11),
                ]));
            }
            v
        }
        "5.14" => {
            let (a, b): (P, P) = ((-0.32, -0.2), (0.32, 0.34));
            let mut v = vec![line(&[a, b])];
            for t in [0.36, 0.76] {
                let p = lerp(a, b, t);
                v.push(line(&[
                    (p.0 - 0.19, p.1 - 0.02),
                    p,
                    (p.0 - 0.02, p.1 - 0.19),
                ]));
            }
            v
        }
        "5.15" => vec![
            line(&[(-0.29, 0.3), (0.29, 0.3)]),
            line(&[(0.0, 0.3), (0.0, -0.3)]),
        ],
        "5.16" => vec![line(&[(-0.15, -0.3), (-0.15, 0.3), (0.15, 0.3)])],
        "5.17" => vec![Shape::Ring((0.0, 0.0), 0.28), dot(0.0, 0.0, 0.1)],
        "5.18" => vec![
            line(&[(0.0, -0.3), (0.0, 0.37)]),
            line(&[(-0.14, 0.23), (0.0, 0.37), (0.14, 0.23)]),
            line(&[(-0.17, -0.31), (0.17, -0.31)]),
        ],
        "5.19" => vec![
            Shape::Ring((0.0, 0.0), 0.33),
            Shape::Loop(vec![(0.0, 0.33), (-0.28, -0.17), (0.28, -0.17)]),
        ],
        "5.20" => vec![
            line(&[(-0.17, -0.28), (0.0, 0.38), (0.17, -0.28)]),
            line(&[(-0.28, -0.28), (0.28, -0.28)]),
        ],
        // Canopy (2018 spec 5.21).
        "5.23" => vec![
            line(&[(-0.32, 0.29), (0.32, 0.29)]),
            line(&[(-0.21, 0.29), (-0.21, -0.3)]),
            line(&[(0.21, 0.29), (0.21, -0.3)]),
        ],
        // Stairway (2018 spec 5.22).
        "5.24" => vec![line(&[
            (-0.33, -0.22),
            (-0.165, -0.22),
            (-0.165, -0.08),
            (0.0, -0.08),
            (0.0, 0.06),
            (0.165, 0.06),
            (0.165, 0.2),
            (0.33, 0.2),
        ])],
        // Out of bounds area, usually a flower bed (2018 spec 5.23).
        "5.25" => vec![
            Shape::Loop(square(0.31)),
            Shape::Weight(0.7),
            Shape::Loop(flower((0.0, 0.0), 0.075, 0.115)),
            dot(0.0, 0.0, 0.045),
        ],

        // Special items: whatever the course setter says they mean.
        "6.1" => cross(0.27),
        "6.2" => vec![Shape::Ring((0.0, 0.0), 0.28)],

        // Column E: appearance.
        "8.1" => vec![line(&spline(&[
            (-0.35, -0.04),
            (-0.18, 0.04),
            (0.0, 0.065),
            (0.18, 0.04),
            (0.35, -0.04),
        ]))],
        "8.2" => vec![line(&spline(&[
            (-0.35, 0.04),
            (-0.18, -0.04),
            (0.0, -0.065),
            (0.18, -0.04),
            (0.35, 0.04),
        ]))],
        "8.3" => vec![line(&spline(&[
            (-0.3, 0.35),
            (-0.2, 0.34),
            (-0.14, 0.2),
            (-0.12, 0.0),
            (-0.1, -0.2),
            (-0.05, -0.3),
            (0.0, -0.32),
            (0.05, -0.3),
            (0.1, -0.2),
            (0.12, 0.0),
            (0.14, 0.2),
            (0.2, 0.34),
            (0.3, 0.35),
        ]))],
        "8.4" => {
            let mut v = Vec::new();
            for k in [-0.195, -0.065, 0.065, 0.195] {
                v.push(line(&[(k, 0.3), (k, -0.3)]));
                v.push(line(&[(-0.3, k), (0.3, k)]));
            }
            v
        }
        "8.5" => {
            let mut v = Vec::new();
            for i in 0..4 {
                let t = -0.3 + 0.2 * i as f32;
                v.push(dot(t, 0.3, 0.035));
                v.push(dot(t, -0.3, 0.035));
                if i > 0 && i < 3 {
                    v.push(dot(-0.3, t, 0.035));
                    v.push(dot(0.3, t, 0.035));
                }
            }
            v
        }
        "8.6" => vec![
            triangle(-0.22, 0.1, 0.25, 0.22),
            triangle(0.22, 0.1, 0.25, 0.22),
            triangle(0.0, -0.16, 0.25, 0.22),
        ],
        "8.7" => vec![
            line(&[(-0.17, 0.14), (0.17, 0.14)]),
            line(&[(-0.17, 0.0), (0.17, 0.0)]),
            line(&[(-0.17, -0.14), (0.17, -0.14)]),
        ],
        "8.8" => {
            // A fixed, jittered scatter of fine dots.
            let mut v = Vec::new();
            let mut seed = 7_u32;
            let mut next = || {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (seed >> 8) as f32 / (1u32 << 24) as f32
            };
            for i in 0..64 {
                let (cx, cy) = ((i % 8) as f32 - 3.5, (i / 8) as f32 - 3.5);
                v.push(dot(
                    (cx + (next() - 0.5) * 0.9) * 0.085,
                    (cy + (next() - 0.5) * 0.9) * 0.085,
                    0.024,
                ));
            }
            v
        }
        "8.9" => tree_outline(true),
        "8.10" => vec![
            Shape::Weight(0.85),
            Shape::Loop(flower((0.0, 0.07), 0.115, 0.15)),
            line(&[(0.0, -0.09), (0.02, -0.34)]),
        ],
        "8.11" => vec![
            line(&spline(&[
                (-0.3, -0.3),
                (-0.3, 0.1),
                (-0.22, 0.28),
                (-0.05, 0.31),
                (0.1, 0.2),
                (0.3, -0.12),
            ])),
            line(&[(0.1, -0.12), (0.3, -0.12), (0.3, 0.08)]),
        ],

        // Column F: combinations and the bend.
        "10.1" => cross(0.33),
        "10.2" => vec![
            line(&[(-0.27, -0.33), (0.27, 0.33)]),
            line(&[(-0.27, 0.33), (0.0, 0.0)]),
        ],
        "11.7" => vec![line(&[(0.17, 0.31), (-0.18, 0.0), (0.17, -0.31)])],

        // Column G: where the flag is. Drawn pointing east, then turned.
        "11.1" => toward(
            lighter(vec![Shape::Ring((-0.09, 0.0), 0.28), dot(0.34, 0.0, G_DOT)]),
            Dir::N,
        ),
        "11.2" => toward(
            lighter(vec![
                Shape::Ring((-0.06, 0.0), 0.28),
                line(&[(0.1, 0.0), (0.3, 0.0)]),
            ]),
            Dir::N,
        ),
        "11.3" => toward(
            lighter(vec![Shape::Ring((0.0, 0.0), 0.29), dot(0.16, 0.0, G_DOT)]),
            Dir::N,
        ),
        "11.4" => toward(
            lighter(vec![
                line(&[(-0.17, 0.35), (0.17, 0.0), (-0.17, -0.35)]),
                dot(-0.03, 0.0, G_DOT),
            ]),
            Dir::N,
        ),
        "11.5" => toward(
            lighter(vec![
                line(&[(-0.3, 0.3), (0.0, 0.0), (-0.3, -0.3)]),
                dot(0.2, 0.0, G_DOT),
            ]),
            Dir::N,
        ),
        "11.6" => toward(
            lighter(moved(
                vec![
                    line(&[(-0.22, 0.17), (0.22, 0.0), (-0.22, -0.17)]),
                    dot(0.39, 0.0, G_DOT),
                ],
                -0.11,
                0.0,
            )),
            Dir::N,
        ),
        "11.8" => toward(
            lighter(vec![
                line(&[(-0.34, 0.0), (0.34, 0.0)]),
                line(&[(0.34, 0.13), (0.34, -0.13)]),
            ]),
            Dir::N,
        ),
        "11.9" => lighter(vec![
            line(&[(-0.15, 0.29), (-0.15, -0.29)]),
            line(&[(0.15, 0.29), (0.15, -0.29)]),
            dot(0.0, 0.24, G_DOT),
        ]),
        "11.10" => lighter(vec![
            line(&[(-0.15, 0.29), (-0.15, -0.29)]),
            line(&[(0.15, 0.29), (0.15, -0.29)]),
            dot(0.0, -0.24, G_DOT),
        ]),
        "11.11" => lighter(vec![
            line(&[(-0.15, -0.3), (-0.15, 0.08), (0.15, 0.08), (0.15, -0.3)]),
            dot(0.0, 0.26, G_DOT),
        ]),
        "11.12" => lighter(vec![
            line(&[(-0.25, -0.02), (-0.25, 0.14), (0.25, 0.14), (0.25, -0.02)]),
            dot(0.0, -0.12, G_DOT),
        ]),
        "11.13" => lighter(vec![
            line(&[(-0.15, 0.3), (-0.15, -0.28), (0.17, -0.28)]),
            dot(0.02, -0.14, G_DOT),
        ]),
        "11.14" => {
            // The ring sits on the opposite side to the little "L", which
            // always stands upright.
            let a = angle(Dir::NE);
            let d = (a.cos(), a.sin());
            let ring = scale(d, -0.17);
            let l = scale(d, 0.34);
            vec![
                Shape::Weight(G_WEIGHT),
                Shape::Ring(ring, 0.23),
                line(&[
                    (l.0 - 0.045, l.1 + 0.08),
                    (l.0 - 0.045, l.1 - 0.07),
                    (l.0 + 0.055, l.1 - 0.07),
                ]),
            ]
        }
        "11.15" => lighter(vec![
            line(&[(-0.31, 0.19), (0.31, 0.19)]),
            line(&[(-0.31, -0.19), (0.31, -0.19)]),
            dot(0.0, 0.0, G_DOT),
        ]),

        // Column H: other information.
        "12.1" => vec![Shape::Fill(vec![
            (-0.1, 0.3),
            (0.1, 0.3),
            (0.1, 0.1),
            (0.3, 0.1),
            (0.3, -0.1),
            (0.1, -0.1),
            (0.1, -0.3),
            (-0.1, -0.3),
            (-0.1, -0.1),
            (-0.3, -0.1),
            (-0.3, 0.1),
            (-0.1, 0.1),
        ])],
        "12.2" => vec![
            Shape::Loop(ellipse(0.0, 0.32, 0.27, 0.05)),
            line(&[(-0.27, 0.32), (-0.19, -0.3), (0.19, -0.3), (0.27, 0.32)]),
        ],
        "12.4" => vec![
            dot(0.0, 0.31, 0.07),
            line(&[(0.0, 0.22), (0.0, -0.02)]),
            line(&[(-0.21, 0.04), (0.0, 0.17), (0.21, 0.04)]),
            line(&[(-0.17, -0.35), (0.0, -0.02), (0.17, -0.35)]),
        ],
        _ => return None,
    })
}

/// Whether we draw a symbol for this ref (rather than showing its code).
pub fn is_known(iof_ref: &str) -> bool {
    shapes(iof_ref).is_some() || line_shapes(iof_ref).is_some()
}

/// How a whole-line symbol begins, at the left.
#[derive(Clone, Copy, PartialEq)]
enum Start {
    /// The control circle, the line leaving it as a stub and dashes.
    Circle,
    /// The control circle, then a funnel opening towards it.
    Funnel,
    /// The control circle, then a "<" opening away from it.
    Wedge,
    /// No circle: the dashes begin at the left edge.
    Bare,
}

/// What fills the middle of a whole-line symbol.
#[derive(Clone, Copy, PartialEq)]
enum Middle {
    /// The distance, in text, between dashes.
    Text,
    /// Two curves pinching together: a mandatory crossing point.
    Crossing,
    /// Two lines with flared ends: a mandatory passage.
    Passage,
}

/// What the arrow at the right points at.
#[derive(Clone, Copy, PartialEq)]
enum Goal {
    Nothing,
    Control,
    StartTriangle,
    Finish,
}

/// Stroke width of the whole-line symbols, against the box symbols.
const LINE_SYMBOL_WEIGHT: f32 = 0.8;

/// The whole-line symbols (Purple Pen's 13.1 to 13.6 and 14.1 to 14.3; the
/// 2018 specification's 14.1 to 16.3) as shapes across the eight boxes of a
/// row: x runs from -4 to 4 in boxes, y is up, centred on the row. The
/// distance, when the symbol has one, is written at the middle by the sheet.
/// Measured off the specification's figures: the circles are 0.72 of a box
/// across, the dashes about half a box long, and the arrow's head 0.4 long
/// and 0.64 across.
pub(super) fn line_shapes(iof_ref: &str) -> Option<Vec<Shape>> {
    let (base, _) = split_ref(iof_ref);
    let (start, middle, goal) = match base {
        "13.6" => (Start::Bare, Middle::Text, Goal::StartTriangle),
        "13.1" => (Start::Circle, Middle::Text, Goal::Nothing),
        "13.2" => (Start::Circle, Middle::Text, Goal::Control),
        "13.3" => (Start::Wedge, Middle::Crossing, Goal::Control),
        "13.4" => (Start::Wedge, Middle::Passage, Goal::Control),
        "13.5" => (Start::Circle, Middle::Text, Goal::StartTriangle),
        "14.1" => (Start::Circle, Middle::Text, Goal::Finish),
        "14.2" => (Start::Funnel, Middle::Text, Goal::Finish),
        "14.3" => (Start::Wedge, Middle::Text, Goal::Finish),
        _ => return None,
    };
    // Taped routes are drawn as dashes with an arrow; the others have just
    // the wedges at the controls.
    let taped = !matches!(base, "13.3" | "13.4" | "14.3");
    let dash = |a: f32, b: f32| line(&[(a, 0.0), (b, 0.0)]);
    let mut v = vec![Shape::Weight(LINE_SYMBOL_WEIGHT)];
    let circle_edge = -3.15;
    if start != Start::Bare {
        v.push(Shape::Ring((-3.5, 0.0), 0.36));
    }
    match start {
        Start::Circle => {
            v.extend([
                dash(circle_edge, -2.57),
                dash(-2.34, -1.8),
                dash(-1.58, -1.17),
            ]);
        }
        Start::Funnel => {
            v.push(line(&[(-2.74, 0.3), (-2.4, 0.0), (-2.74, -0.3)]));
            v.extend([dash(-2.4, -1.95), dash(-1.7, -1.17)]);
        }
        Start::Wedge => {
            v.push(line(&[(-2.74, 0.32), (circle_edge, 0.0), (-2.74, -0.32)]));
        }
        Start::Bare => {
            v.extend([dash(-3.44, -2.85), dash(-2.63, -2.03), dash(-1.9, -1.5)]);
        }
    }
    match middle {
        Middle::Text => {}
        Middle::Crossing => {
            for s in [1.0, -1.0] {
                v.push(line(&spline(&[
                    (-0.83, 0.34 * s),
                    (-0.4, 0.14 * s),
                    (0.0, 0.09 * s),
                    (0.4, 0.14 * s),
                    (0.83, 0.34 * s),
                ])));
            }
        }
        Middle::Passage => {
            for s in [1.0, -1.0] {
                v.push(line(&[
                    (-1.73, 0.3 * s),
                    (-1.45, 0.09 * s),
                    (1.45, 0.09 * s),
                    (1.73, 0.3 * s),
                ]));
            }
        }
    }
    if taped {
        v.extend([dash(1.14, 1.63), dash(1.87, 2.4), dash(2.55, 3.13)]);
    }
    // The open arrowhead.
    v.push(line(&[(2.73, 0.32), (3.13, 0.0), (2.73, -0.32)]));
    match goal {
        Goal::Nothing => {}
        Goal::Control => v.push(Shape::Ring((3.52, 0.0), 0.36)),
        Goal::Finish => {
            v.push(Shape::Ring((3.52, 0.0), 0.36));
            v.push(Shape::Ring((3.52, 0.0), 0.24));
        }
        Goal::StartTriangle => v.push(Shape::Loop(vec![
            (3.26, -0.25),
            (3.84, -0.25),
            (3.55, 0.28),
        ])),
    }
    Some(v)
}

/// Draws shapes in the cell whose centre is `centre` and side is `cell`.
pub(super) fn draw_shapes(canvas: &mut Canvas, shapes: &[Shape], centre: P, cell: f32) {
    let at = |p: &P| (centre.0 + p.0 * cell, centre.1 - p.1 * cell);
    let mut weight = 1.0;
    let width = |weight: f32| (LINE * cell * weight).max(1.0);
    for sh in shapes {
        match sh {
            Shape::Weight(w) => weight = *w,
            Shape::Line(v) => {
                canvas.line(&v.iter().map(at).collect::<Vec<_>>(), width(weight), false)
            }
            Shape::Loop(v) => {
                canvas.line(&v.iter().map(at).collect::<Vec<_>>(), width(weight), true)
            }
            Shape::Fill(v) => canvas.fill(&v.iter().map(at).collect::<Vec<_>>()),
            Shape::Dot(p, r) => canvas.disc(at(p), r * cell),
            Shape::Ring(p, r) => canvas.ring(at(p), r * cell, width(weight)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrows_turn_with_their_direction() {
        let Some(Shape::Line(north)) = shapes("0.1N").map(|v| v[0].clone()) else {
            panic!("no arrow");
        };
        // The shaft of a north arrow runs along y.
        assert!(north[0].0.abs() < 1e-5 && north[0].1.abs() > 0.2);
        let Some(Shape::Line(east)) = shapes("0.1E").map(|v| v[0].clone()) else {
            panic!("no arrow");
        };
        assert!(east[0].1.abs() < 1e-5 && east[0].0.abs() > 0.2);
    }

    #[test]
    fn every_table_entry_has_a_symbol() {
        use super::super::refs::{Column, TABLE};
        for (code, spec, column, name) in TABLE {
            assert!(is_known(code), "{code} ({spec}, {name}) has no symbol");
            // Whole-line symbols are drawn across the row, the rest in a box.
            assert_eq!(
                line_shapes(code).is_some(),
                *column == Column::Line,
                "{code} ({spec}, {name})"
            );
        }
    }

    #[test]
    fn line_symbols_stay_inside_the_row() {
        for code in [
            "13.1", "13.2", "13.3", "13.4", "13.5", "13.6", "14.1", "14.2", "14.3",
        ] {
            let shapes = line_shapes(code).expect(code);
            for sh in &shapes {
                let pts: Vec<P> = match sh {
                    Shape::Line(v) | Shape::Loop(v) | Shape::Fill(v) => v.clone(),
                    Shape::Dot(p, r) | Shape::Ring(p, r) => {
                        vec![(p.0 - r, p.1 - r), (p.0 + r, p.1 + r)]
                    }
                    Shape::Weight(_) => Vec::new(),
                };
                for (x, y) in pts {
                    assert!(
                        x.abs() <= 4.0 && y.abs() <= 0.5,
                        "{code} reaches ({x}, {y})"
                    );
                }
            }
        }
    }

    #[test]
    fn hatch_stays_in_the_square() {
        for rising in [true, false] {
            for s in hatch(rising, &[-0.36, -0.12, 0.0, 0.12, 0.36], 0.3) {
                let Shape::Line(v) = s else { panic!() };
                for (x, y) in v {
                    assert!(x.abs() <= 0.3001 && y.abs() <= 0.3001, "{x} {y}");
                }
            }
        }
    }

    #[test]
    fn symbols_fit_in_their_box() {
        // Every shape's points stay inside the cell, so symbols never run
        // into their neighbours' boxes.
        for (code, ..) in super::super::refs::TABLE {
            let Some(shapes) = shapes(code) else {
                continue;
            };
            for sh in &shapes {
                let pts: Vec<P> = match sh {
                    Shape::Line(v) | Shape::Loop(v) | Shape::Fill(v) => v.clone(),
                    Shape::Dot(p, r) | Shape::Ring(p, r) => {
                        vec![(p.0 - r, p.1 - r), (p.0 + r, p.1 + r)]
                    }
                    Shape::Weight(_) => Vec::new(),
                };
                for (x, y) in pts {
                    assert!(
                        x.abs() <= 0.5 && y.abs() <= 0.5,
                        "{code} reaches ({x}, {y})"
                    );
                }
            }
        }
    }
}
