//! Red and white tape on posts for uncrossable boundaries.
//!
//! Two things mark an uncrossable boundary: the lines the course setter
//! draws in the course file, and the map's own course overprint line symbol
//! (707 in ISOM 2017-2, 708 in ISSprOM 2019-2). Both become the same thing in
//! the world: thin posts every few metres and at every corner and end, with
//! a narrow strip of tape hung between them. The tape follows the ground,
//! and alternates red and white in short stripes.
//!
//! The result is three meshes so the game can give each its own material:
//! posts, red tape and white tape. The tape is a single flat strip, so draw
//! it double-sided.

use contour_map::{Geometry, Map, MapStandard, Point, SymbolCode, SymbolKind};
use contour_terrain::Grid;

use crate::mesh::{MeshData, to_world};

/// Curves in map lines are flattened to within this many metres.
const FLATTEN_M: f64 = 0.1;
/// A map line is the same line as a course boundary when all of it lies
/// within this many metres of that boundary.
const DUPLICATE_M: f64 = 0.5;

/// How the tape and its posts are built, in metres.
#[derive(Clone, Debug, PartialEq)]
pub struct TapeSizes {
    /// Posts stand at most this far apart along a line.
    pub post_spacing: f64,
    pub post_height: f64,
    /// Width of the square posts.
    pub post_width: f64,
    /// Posts reach this far below the ground, so slopes leave no gap.
    pub post_sink: f64,
    /// Height of the top edge of the tape above the ground.
    pub tape_height: f64,
    /// Height of the strip of tape.
    pub tape_width: f64,
    /// Length of one red or white stripe along the tape.
    pub stripe: f64,
}

impl TapeSizes {
    pub const DEFAULT: TapeSizes = TapeSizes {
        post_spacing: 4.0,
        post_height: 1.0,
        post_width: 0.05,
        post_sink: 0.1,
        tape_height: 0.9,
        tape_width: 0.05,
        stripe: 0.5,
    };
}

impl Default for TapeSizes {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Everything built for the tape. All positions are world coordinates.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tape {
    pub posts: MeshData,
    /// Red stripes of tape. UVs are in metres along the tape and up it.
    pub red: MeshData,
    /// White stripes of tape, in between the red ones.
    pub white: MeshData,
    pub post_count: usize,
    /// Total length of the lines the tape follows.
    pub length_m: f64,
}

impl Tape {
    pub fn is_empty(&self) -> bool {
        self.posts.is_empty() && self.red.is_empty() && self.white.is_empty()
    }
}

/// True for the map line symbol that means an uncrossable boundary:
/// 708 (out-of-bounds boundary) in both ISOM 2017-2 and ISSprOM 2019-2. 707
/// is a marked route in both (in ISOM 2000 it was the boundary, and 708 a
/// crossing point). The standard is kept as an argument for callers.
pub fn is_boundary_symbol(_standard: MapStandard, code: SymbolCode, kind: &SymbolKind) -> bool {
    code.major == 708 && matches!(kind, SymbolKind::Line(_))
}

/// Builds the tape for the course file's `boundaries` plus every boundary
/// line drawn in the map, skipping map lines that repeat a course boundary.
/// Boundaries are in paper mm; the map's scale turns them into metres.
pub fn build_tape(
    map: &Map,
    heights: &Grid<f32>,
    standard: MapStandard,
    boundaries: &[Vec<Point>],
) -> Tape {
    let k = map.metres_per_mm();
    let to_ground = |line: &[Point]| -> Vec<Point> { line.iter().map(|&p| p * k).collect() };
    let mut lines: Vec<Vec<Point>> = boundaries.iter().map(|l| to_ground(l)).collect();

    let tolerance_mm = FLATTEN_M / k.max(1e-9);
    let from_course = lines.len();
    for obj in &map.objects {
        let sym = map.symbol(obj.symbol);
        if sym.hidden || !is_boundary_symbol(standard, sym.code, &sym.kind) {
            continue;
        }
        let Geometry::Path(path) = &obj.geometry else {
            continue;
        };
        for sp in &path.subpaths {
            let line = to_ground(&sp.flatten(tolerance_mm));
            if !lines[..from_course].iter().any(|b| near_line(&line, b)) {
                lines.push(line);
            }
        }
    }
    build_tape_from_lines(&lines, heights, &TapeSizes::DEFAULT)
}

/// Builds tape along polylines given in ground metres (y north).
pub fn build_tape_from_lines(lines: &[Vec<Point>], heights: &Grid<f32>, sizes: &TapeSizes) -> Tape {
    let mut tape = Tape::default();
    for raw in lines {
        let line = clean(raw);
        if line.len() < 2 {
            continue;
        }
        tape.length_m += line.windows(2).map(|w| w[0].distance(w[1])).sum::<f64>();
        posts(&mut tape, &line, heights, sizes);
        stripes(&mut tape, &line, heights, sizes);
    }
    tape
}

/// Drops repeated and non-finite points.
fn clean(raw: &[Point]) -> Vec<Point> {
    let mut out: Vec<Point> = Vec::with_capacity(raw.len());
    for &p in raw {
        if !(p.x.is_finite() && p.y.is_finite()) {
            continue;
        }
        if out.last().is_none_or(|l| l.distance(p) > 1e-3) {
            out.push(p);
        }
    }
    out
}

/// Ground height, never NaN.
fn ground_at(heights: &Grid<f32>, p: Point) -> f64 {
    if heights.width == 0 || heights.height == 0 {
        return 0.0;
    }
    let h = f64::from(heights.sample(p));
    if h.is_finite() { h } else { 0.0 }
}

/// Posts at every vertex, and between them so none are further apart than
/// the spacing.
fn posts(tape: &mut Tape, line: &[Point], heights: &Grid<f32>, sizes: &TapeSizes) {
    let mut at = vec![line[0]];
    for w in line.windows(2) {
        let n = (w[0].distance(w[1]) / sizes.post_spacing).ceil().max(1.0) as usize;
        for i in 1..=n {
            at.push(w[0].lerp(w[1], i as f64 / n as f64));
        }
    }
    let mut last: Option<Point> = None;
    for &p in &at {
        // A point very close to the last post would just crowd it.
        if last.is_some_and(|l| l.distance(p) < 0.5) {
            continue;
        }
        last = Some(p);
        post(&mut tape.posts, p, heights, sizes);
        tape.post_count += 1;
    }
}

/// One square post: four sides and a top.
fn post(mesh: &mut MeshData, p: Point, heights: &Grid<f32>, sizes: &TapeSizes) {
    let half = sizes.post_width / 2.0;
    let ground = ground_at(heights, p);
    let (bottom, top) = (ground - sizes.post_sink, ground + sizes.post_height);
    let c = [
        p + Point::new(-half, -half),
        p + Point::new(half, -half),
        p + Point::new(half, half),
        p + Point::new(-half, half),
    ];
    let w = sizes.post_width as f32;
    let h = (top - bottom) as f32;
    for s in 0..4 {
        let (a, b) = (c[s], c[(s + 1) % 4]);
        mesh.push_quad(
            [
                to_world(a, bottom),
                to_world(b, bottom),
                to_world(b, top),
                to_world(a, top),
            ],
            [[0.0, h], [w, h], [w, 0.0], [0.0, 0.0]],
        );
    }
    mesh.push_quad(
        [
            to_world(c[0], top),
            to_world(c[1], top),
            to_world(c[2], top),
            to_world(c[3], top),
        ],
        [[0.0, 0.0], [w, 0.0], [w, w], [0.0, w]],
    );
}

/// The tape: stripes of `sizes.stripe` metres, alternating red and white
/// along the whole line, each as a quad whose ends sit at the ground height
/// there. Stripes also break at every vertex so the tape bends round
/// corners, and a stripe is cut short at a ground sample so a long one
/// still follows a slope.
fn stripes(tape: &mut Tape, line: &[Point], heights: &Grid<f32>, sizes: &TapeSizes) {
    let stripe = sizes.stripe.max(0.05);
    let mut along = 0.0; // arc length at the start of the current segment
    for w in line.windows(2) {
        let len = w[0].distance(w[1]);
        // Break points along the segment, in metres from its start: every
        // stripe boundary, and nothing further apart than a stripe.
        let first = (along / stripe).floor() as i64 + 1;
        let mut cuts = vec![0.0];
        let mut n = first;
        while n as f64 * stripe < along + len - 1e-9 {
            cuts.push(n as f64 * stripe - along);
            n += 1;
        }
        cuts.push(len);
        for pair in cuts.windows(2) {
            let (s0, s1) = (pair[0], pair[1]);
            if s1 - s0 < 1e-6 {
                continue;
            }
            let mid = along + (s0 + s1) / 2.0;
            let mesh = if (mid / stripe).floor() as i64 % 2 == 0 {
                &mut tape.red
            } else {
                &mut tape.white
            };
            let (a, b) = (w[0].lerp(w[1], s0 / len), w[0].lerp(w[1], s1 / len));
            let top = |p: Point| ground_at(heights, p) + sizes.tape_height;
            let (ta, tb) = (top(a), top(b));
            let drop = sizes.tape_width;
            let (u0, u1) = ((along + s0) as f32, (along + s1) as f32);
            mesh.push_quad(
                [
                    to_world(a, ta - drop),
                    to_world(b, tb - drop),
                    to_world(b, tb),
                    to_world(a, ta),
                ],
                [[u0, drop as f32], [u1, drop as f32], [u1, 0.0], [u0, 0.0]],
            );
        }
        along += len;
    }
}

/// True when every point of `line` is within [`DUPLICATE_M`] of `other`.
fn near_line(line: &[Point], other: &[Point]) -> bool {
    !line.is_empty()
        && line
            .iter()
            .all(|&p| distance_to_polyline(p, other) <= DUPLICATE_M)
}

fn distance_to_polyline(p: Point, line: &[Point]) -> f64 {
    if line.len() == 1 {
        return p.distance(line[0]);
    }
    line.windows(2)
        .map(|w| {
            let d = w[1] - w[0];
            let len2 = d.x * d.x + d.y * d.y;
            let t = if len2 > 1e-12 {
                (((p.x - w[0].x) * d.x + (p.y - w[0].y) * d.y) / len2).clamp(0.0, 1.0)
            } else {
                0.0
            };
            p.distance(w[0].lerp(w[1], t))
        })
        .fold(f64::INFINITY, f64::min)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(h: f32) -> Grid<f32> {
        Grid::new(Point::new(-5.0, -5.0), 1.0, 60, 60, h)
    }

    fn sloped() -> Grid<f32> {
        // Rises 0.5 m per metre going east, and is 0 m at x = 0.
        let mut g = flat(0.0);
        for y in 0..g.height {
            for x in 0..g.width {
                g.set(x, y, (x as f32 - 5.0) * 0.5);
            }
        }
        g
    }

    fn line(points: &[(f64, f64)]) -> Vec<Point> {
        points.iter().map(|&(x, y)| Point::new(x, y)).collect()
    }

    #[test]
    fn posts_at_ends_corners_and_every_few_metres() {
        // 10 m east, then 6 m north: ends and a corner, plus extra posts
        // so none are more than 4 m apart (3 spans, then 2).
        let lines = [line(&[(0.0, 0.0), (10.0, 0.0), (10.0, 6.0)])];
        let tape = build_tape_from_lines(&lines, &flat(0.0), &TapeSizes::DEFAULT);
        assert_eq!(tape.post_count, 1 + 3 + 2);
        assert!((tape.length_m - 16.0).abs() < 1e-9);
        // Each post is 4 sides and a top.
        assert_eq!(tape.posts.triangle_count(), tape.post_count * 5 * 2);
        for m in [&tape.posts, &tape.red, &tape.white] {
            assert!(m.is_valid());
        }
        // Posts reach 1 m above the ground and a little below.
        let (lo, hi) = tape.posts.bounds().unwrap();
        assert!((hi[1] - 1.0).abs() < 1e-6);
        assert!(lo[1] < 0.0);
    }

    #[test]
    fn tape_alternates_red_and_white_stripes() {
        let lines = [line(&[(0.0, 0.0), (10.0, 0.0)])];
        let tape = build_tape_from_lines(&lines, &flat(0.0), &TapeSizes::DEFAULT);
        // 20 stripes of 0.5 m, red first.
        assert_eq!(tape.red.triangle_count(), 10 * 2);
        assert_eq!(tape.white.triangle_count(), 10 * 2);
        let (lo, hi) = tape.red.bounds().unwrap();
        assert!((lo[0] - 0.0).abs() < 1e-6 && (hi[0] - 9.5).abs() < 1e-6);
        let (lo, hi) = tape.white.bounds().unwrap();
        assert!((lo[0] - 0.5).abs() < 1e-6 && (hi[0] - 10.0).abs() < 1e-6);
        // The strip hangs between 0.85 and 0.9 m.
        let (lo, hi) = tape.red.bounds().unwrap();
        assert!((lo[1] - 0.85).abs() < 1e-6 && (hi[1] - 0.9).abs() < 1e-6);
    }

    #[test]
    fn stripes_continue_round_corners() {
        // 0.75 m east then north: the stripe that starts at 0.5 m is white,
        // bends at the corner, and the next one (1.0 m) is red again.
        let lines = [line(&[(0.0, 0.0), (0.75, 0.0), (0.75, 2.0)])];
        let tape = build_tape_from_lines(&lines, &flat(0.0), &TapeSizes::DEFAULT);
        // Pieces: 0-0.5 red, 0.5-0.75 white, 0.75-1.0 white, 1.0-1.5 red,
        // 1.5-2.0 white, 2.0-2.5 red, 2.5-2.75 white.
        assert_eq!(tape.red.triangle_count() / 2, 3);
        assert_eq!(tape.white.triangle_count() / 2, 4);
    }

    #[test]
    fn tape_follows_a_slope() {
        let lines = [line(&[(0.0, 0.0), (10.0, 0.0)])];
        let tape = build_tape_from_lines(&lines, &sloped(), &TapeSizes::DEFAULT);
        // Every vertex sits 0.85 to 0.9 m above the ground under it, not on
        // one straight line.
        let grid = sloped();
        for mesh in [&tape.red, &tape.white] {
            for p in &mesh.positions {
                let ground = f64::from(grid.sample(Point::new(f64::from(p[0]), -f64::from(p[2]))));
                let above = f64::from(p[1]) - ground;
                assert!((0.85 - 1e-4..=0.9 + 1e-4).contains(&above), "{above}");
            }
        }
        // Posts are 1 m above the ground at their foot.
        let (_, hi) = tape.posts.bounds().unwrap();
        assert!((hi[1] - 6.0).abs() < 1e-5);
    }

    #[test]
    fn tape_faces_are_valid_and_world_oriented() {
        // North on the map is -Z in the world.
        let lines = [line(&[(0.0, 0.0), (0.0, 2.0)])];
        let tape = build_tape_from_lines(&lines, &flat(0.0), &TapeSizes::DEFAULT);
        let (lo, hi) = tape.red.bounds().unwrap();
        assert!(lo[2] < -1.4 && hi[2] <= 0.0);
        assert!(tape.red.normals.iter().all(|n| n[0].abs() > 0.99));
    }

    #[test]
    fn degenerate_lines_build_nothing() {
        let lines = [
            vec![],
            line(&[(1.0, 1.0)]),
            line(&[(1.0, 1.0), (1.0, 1.0)]),
            line(&[(f64::NAN, 0.0), (1.0, 1.0)]),
        ];
        let tape = build_tape_from_lines(&lines, &flat(0.0), &TapeSizes::DEFAULT);
        assert!(tape.is_empty());
        assert_eq!(tape.post_count, 0);
        // No height grid at all still works.
        let empty = Grid::new(Point::new(0.0, 0.0), 1.0, 0, 0, 0.0f32);
        let tape = build_tape_from_lines(
            &[line(&[(0.0, 0.0), (3.0, 0.0)])],
            &empty,
            &TapeSizes::DEFAULT,
        );
        assert!(!tape.is_empty() && tape.posts.is_valid());
    }

    #[test]
    fn duplicate_detection() {
        let course = line(&[(0.0, 0.0), (10.0, 0.0)]);
        assert!(near_line(&line(&[(1.0, 0.2), (9.0, -0.3)]), &course));
        assert!(!near_line(&line(&[(1.0, 2.0), (9.0, 2.0)]), &course));
        assert!(!near_line(&[], &course));
    }

    #[test]
    fn the_out_of_bounds_boundary_is_708_in_both_standards() {
        use contour_map::standard::official_name;
        let kind = SymbolKind::Line(Box::default());
        for standard in [MapStandard::Isom2017, MapStandard::Issprom2019] {
            assert_eq!(
                official_name(standard, 708),
                Some("Out-of-bounds boundary"),
                "{standard:?}"
            );
            assert_eq!(official_name(standard, 707), Some("Marked route"));
            assert!(is_boundary_symbol(standard, SymbolCode::new(708, 0), &kind));
            // The marked route and the crossing point are not boundaries.
            assert!(!is_boundary_symbol(
                standard,
                SymbolCode::new(707, 0),
                &kind
            ));
            assert!(!is_boundary_symbol(
                standard,
                SymbolCode::new(710, 0),
                &kind
            ));
            assert!(!is_boundary_symbol(
                standard,
                SymbolCode::new(708, 0),
                &SymbolKind::Unsupported
            ));
        }
    }
}
