//! What blocks or disqualifies the runner, as 2D shapes in ground metres.
//!
//! The runner is a circle. Blocking shapes are building and other blocking
//! area outlines, blocking lines with a width, and blocking points as
//! circles. DSQ lines and DSQ areas only report; they never stop you.
//! Symbol meanings come from the caller as a [`SymbolEffect`] per symbol.
//!
//! Low obstacles such as passable walls and fences have a height. They stop
//! a runner whose feet are below it and let one through whose feet are
//! above it (see [`Obstacles::move_runner_at`]). Everything else is solid at
//! any height.

use std::collections::HashMap;

use contour_map::{Map, Point, Rect, SymbolId};

use crate::clip;
use crate::rasters::{FeatureKind, SymbolEffect, features, point_in_rings};

/// One straight piece of a line, with half its width on each side.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wall {
    pub a: Point,
    pub b: Point,
    pub half_width: f64,
}

/// A round obstacle such as a tree trunk or boulder.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Circle {
    pub centre: Point,
    pub radius: f64,
}

/// A wall or fence the runner can jump over: it blocks like any wall, but
/// not a runner whose feet are above `height`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LowWall {
    pub wall: Wall,
    /// Metres above the ground.
    pub height: f32,
}

/// A filled area: closed rings (the first point is not repeated), filled
/// with the even-odd rule so holes work.
#[derive(Clone, Debug, PartialEq)]
pub struct Area {
    pub rings: Vec<Vec<Point>>,
    pub bounds: Rect,
}

impl Area {
    fn new(rings: Vec<Vec<Point>>) -> Self {
        let mut bounds = Rect::empty();
        for p in rings.iter().flatten() {
            bounds.include(*p);
        }
        Area { rings, bounds }
    }

    /// Even-odd containment.
    pub fn contains(&self, p: Point) -> bool {
        self.bounds.contains(p) && point_in_rings(&self.rings, p)
    }

    /// Distance from `p` to the nearest edge of any ring.
    pub fn distance_to_outline(&self, p: Point) -> f64 {
        self.rings
            .iter()
            .filter(|r| !r.is_empty())
            .flat_map(|r| r.iter().zip(r.iter().cycle().skip(1)))
            .map(|(&a, &b)| distance_to_segment(p, a, b))
            .fold(f64::INFINITY, f64::min)
    }
}

/// Everything that blocks or disqualifies the runner, with spatial indexes
/// for quick queries.
#[derive(Clone, Debug)]
pub struct Obstacles {
    blocking_areas: Vec<Area>,
    blocking_lines: Vec<Wall>,
    blocking_points: Vec<Circle>,
    low_walls: Vec<LowWall>,
    dsq_lines: Vec<Wall>,
    dsq_areas: Vec<Area>,
    /// Every blocking shape as a capsule: area outline edges (radius 0),
    /// line pieces no longer than a bin, and points (a == b).
    capsules: Vec<Wall>,
    /// How high each capsule stands, parallel to `capsules`: infinite for
    /// solid shapes, the wall's height for a low wall.
    capsule_heights: Vec<f32>,
    capsule_bins: Bins,
    blocking_area_bins: Bins,
    dsq_line_bins: Bins,
    dsq_area_bins: Bins,
}

/// Bin size for the spatial indexes, in metres.
const BIN: f64 = 4.0;
/// Most bins in one index; bins grow beyond `BIN` for huge maps.
const MAX_BINS: f64 = 4.0e6;
/// Distance kept from an obstacle after a collision, in metres.
const SKIN: f64 = 1e-4;
/// Overlap allowed before a position counts as blocked, in metres.
const TOUCH: f64 = 1e-6;
/// Collide-and-slide passes per move.
const PASSES: usize = 4;

/// Collects the obstacles from a map, in ground metres. Hidden symbols are
/// skipped, and so are symbols for which `effect` returns `None`.
///
/// - Areas with `blocking` become blocking areas: their outlines block
///   movement and their insides count as blocked.
/// - Lines with `blocking` become walls `width_m` wide.
/// - Points with `blocking` become circles of radius `width_m`.
/// - Lines with `dsq` become DSQ lines (whether or not they also block).
/// - Areas with `dsq` become DSQ areas.
///
/// Area symbols with a border line symbol get the border's effect along
/// their outline, like a line.
pub fn obstacles(map: &Map, effect: &dyn Fn(SymbolId) -> Option<SymbolEffect>) -> Obstacles {
    obstacles_with(map, effect, &|_| Vec::new())
}

/// [`obstacles`], with ground cut out of DSQ areas.
///
/// `cut` gives, for a symbol, the areas (each a list of even-odd rings, in
/// ground metres) to take out of every DSQ area drawn with that symbol, so
/// the runner can cross where the map draws a path or stairway over an
/// out-of-bounds area. It is asked once per symbol.
///
/// Lines and points whose effect is `blocking` with a `clear_height_m` above
/// zero become low walls instead of solid ones.
pub fn obstacles_with(
    map: &Map,
    effect: &dyn Fn(SymbolId) -> Option<SymbolEffect>,
    cut: &dyn Fn(SymbolId) -> Vec<Vec<Vec<Point>>>,
) -> Obstacles {
    let mut blocking_areas = Vec::new();
    let mut blocking_lines = Vec::new();
    let mut blocking_points = Vec::new();
    let mut low_walls = Vec::new();
    let mut dsq_lines = Vec::new();
    let mut dsq_areas = Vec::new();
    let mut cuts: HashMap<SymbolId, Vec<Vec<Vec<Point>>>> = HashMap::new();
    for f in features(map, effect) {
        let e = f.effect;
        let low = e.blocking && e.clear_height_m > 0.0;
        match f.kind {
            FeatureKind::Area => {
                if e.blocking {
                    blocking_areas.push(Area::new(f.parts.clone()));
                }
                if e.dsq {
                    let cutters = cuts.entry(f.symbol).or_insert_with(|| cut(f.symbol));
                    if cutters.is_empty() {
                        dsq_areas.push(Area::new(f.parts));
                    } else {
                        let rings = clip::difference(&f.parts, cutters);
                        if !rings.is_empty() {
                            dsq_areas.push(Area::new(rings));
                        }
                    }
                }
            }
            FeatureKind::Line => {
                let half_width = f64::from(e.width_m).max(0.0) / 2.0;
                for part in &f.parts {
                    for w in part.windows(2) {
                        let wall = Wall {
                            a: w[0],
                            b: w[1],
                            half_width,
                        };
                        if low {
                            low_walls.push(LowWall {
                                wall,
                                height: e.clear_height_m,
                            });
                        } else if e.blocking {
                            blocking_lines.push(wall);
                        }
                        if e.dsq {
                            dsq_lines.push(wall);
                        }
                    }
                }
            }
            FeatureKind::Point => {
                if e.blocking {
                    let radius = f64::from(e.width_m).max(0.0);
                    let centre = f.parts[0][0];
                    if low {
                        low_walls.push(LowWall {
                            wall: Wall {
                                a: centre,
                                b: centre,
                                half_width: radius,
                            },
                            height: e.clear_height_m,
                        });
                    } else {
                        blocking_points.push(Circle { centre, radius });
                    }
                }
            }
        }
    }
    Obstacles::build(
        blocking_areas,
        blocking_lines,
        blocking_points,
        low_walls,
        dsq_lines,
        dsq_areas,
    )
}

impl Obstacles {
    /// Builds the indexes over a set of shapes. Use [`obstacles`] to get
    /// them from a map.
    pub fn new(
        blocking_areas: Vec<Area>,
        blocking_lines: Vec<Wall>,
        blocking_points: Vec<Circle>,
        dsq_lines: Vec<Wall>,
        dsq_areas: Vec<Area>,
    ) -> Self {
        Self::build(
            blocking_areas,
            blocking_lines,
            blocking_points,
            Vec::new(),
            dsq_lines,
            dsq_areas,
        )
    }

    /// The same obstacles with extra DSQ lines and areas added. Low walls
    /// and everything else carry over.
    pub fn with_dsq(&self, extra_lines: Vec<Wall>, extra_areas: Vec<Area>) -> Self {
        let mut dsq_lines = self.dsq_lines.clone();
        dsq_lines.extend(extra_lines);
        let mut dsq_areas = self.dsq_areas.clone();
        dsq_areas.extend(extra_areas);
        Self::build(
            self.blocking_areas.clone(),
            self.blocking_lines.clone(),
            self.blocking_points.clone(),
            self.low_walls.clone(),
            dsq_lines,
            dsq_areas,
        )
    }

    fn build(
        blocking_areas: Vec<Area>,
        blocking_lines: Vec<Wall>,
        blocking_points: Vec<Circle>,
        low_walls: Vec<LowWall>,
        dsq_lines: Vec<Wall>,
        dsq_areas: Vec<Area>,
    ) -> Self {
        let mut all = Rect::empty();
        // Every shape with how high it stands.
        let mut shapes: Vec<(Wall, f32)> = Vec::new();
        for area in &blocking_areas {
            for ring in &area.rings {
                for (i, &a) in ring.iter().enumerate() {
                    let b = ring[(i + 1) % ring.len()];
                    shapes.push((
                        Wall {
                            a,
                            b,
                            half_width: 0.0,
                        },
                        f32::INFINITY,
                    ));
                }
            }
        }
        shapes.extend(blocking_lines.iter().map(|&w| (w, f32::INFINITY)));
        shapes.extend(blocking_points.iter().map(|c| {
            (
                Wall {
                    a: c.centre,
                    b: c.centre,
                    half_width: c.radius,
                },
                f32::INFINITY,
            )
        }));
        shapes.extend(low_walls.iter().map(|l| (l.wall, l.height)));
        let (capsules, capsule_heights): (Vec<Wall>, Vec<f32>) = shapes
            .into_iter()
            .flat_map(|(w, h)| split(w).into_iter().map(move |piece| (piece, h)))
            .unzip();
        let capsule_boxes: Vec<Rect> = capsules.iter().map(wall_bounds).collect();
        let area_boxes = |areas: &[Area]| areas.iter().map(|a| a.bounds).collect::<Vec<_>>();
        let blocking_area_boxes = area_boxes(&blocking_areas);
        let dsq_area_boxes = area_boxes(&dsq_areas);
        let dsq_line_boxes: Vec<Rect> = dsq_lines
            .iter()
            .map(|w| {
                wall_bounds(&Wall {
                    half_width: 0.0,
                    ..*w
                })
            })
            .collect();
        for b in capsule_boxes
            .iter()
            .chain(&blocking_area_boxes)
            .chain(&dsq_area_boxes)
            .chain(&dsq_line_boxes)
        {
            all.union(b);
        }
        let all = all.grown(1.0);
        Obstacles {
            capsule_bins: Bins::build(&all, &capsule_boxes),
            blocking_area_bins: Bins::build(&all, &blocking_area_boxes),
            dsq_line_bins: Bins::build(&all, &dsq_line_boxes),
            dsq_area_bins: Bins::build(&all, &dsq_area_boxes),
            capsules,
            capsule_heights,
            blocking_areas,
            blocking_lines,
            blocking_points,
            low_walls,
            dsq_lines,
            dsq_areas,
        }
    }

    /// Blocking areas such as buildings.
    pub fn blocking_areas(&self) -> &[Area] {
        &self.blocking_areas
    }

    /// Straight pieces of blocking lines such as impassable walls.
    pub fn blocking_lines(&self) -> &[Wall] {
        &self.blocking_lines
    }

    /// Blocking points such as tree trunks.
    pub fn blocking_points(&self) -> &[Circle] {
        &self.blocking_points
    }

    /// Walls and fences the runner can jump over.
    pub fn low_walls(&self) -> &[LowWall] {
        &self.low_walls
    }

    /// Straight pieces of lines that disqualify when crossed.
    pub fn dsq_lines(&self) -> &[Wall] {
        &self.dsq_lines
    }

    /// Areas that disqualify when entered.
    pub fn dsq_areas(&self) -> &[Area] {
        &self.dsq_areas
    }

    /// True if a runner of `radius` centred at `p` overlaps a blocking
    /// shape by more than a micrometre: within a wall's or tree's reach, or
    /// anywhere inside a blocking area. Just touching is not blocked.
    pub fn is_blocked(&self, p: Point, radius: f64) -> bool {
        self.is_blocked_at(p, radius, 0.0)
    }

    /// [`Obstacles::is_blocked`] for a runner whose feet are `feet` metres
    /// above the ground: low walls that high or lower don't count. Solid
    /// shapes always do.
    pub fn is_blocked_at(&self, p: Point, radius: f64, feet: f32) -> bool {
        let reach = Rect { min: p, max: p }.grown(radius);
        let mut near = Vec::new();
        self.capsule_bins.query(&reach, &mut near);
        let touching = near.iter().any(|&i| {
            let c = &self.capsules[i as usize];
            self.capsule_heights[i as usize] > feet
                && distance_to_segment(p, c.a, c.b) < c.half_width + radius - TOUCH
        });
        touching || self.inside_any(&self.blocking_areas, &self.blocking_area_bins, p)
    }

    /// How high the thing a runner at `p` could stand on is: the tallest low
    /// wall under the runner's circle that is no higher than `feet` (the
    /// runner's feet before this move), or 0 if there is none. A runner
    /// over a wall whose feet come down to its top lands on it.
    pub fn support_height(&self, p: Point, radius: f64, feet: f32) -> f32 {
        let reach = Rect { min: p, max: p }.grown(radius);
        let mut near = Vec::new();
        self.capsule_bins.query(&reach, &mut near);
        near.iter()
            .filter_map(|&i| {
                let h = self.capsule_heights[i as usize];
                let c = &self.capsules[i as usize];
                (h.is_finite()
                    && h <= feet
                    && distance_to_segment(p, c.a, c.b) < c.half_width + radius - TOUCH)
                    .then_some(h)
            })
            .fold(0.0, f32::max)
    }

    /// True if the runner's centre at `p` is inside a DSQ area (even-odd,
    /// so holes are allowed ground). A centre exactly on the outline counts
    /// as inside on left and bottom edges and outside on right and top
    /// edges, the same rule the rasters use for cell centres.
    pub fn in_dsq_area(&self, p: Point) -> bool {
        self.inside_any(&self.dsq_areas, &self.dsq_area_bins, p)
    }

    /// True if the runner's centre at `p` is inside a DSQ area and at least
    /// `margin` metres from its outline. Brushing an edge or cutting a
    /// corner is not a DSQ in a real race, so the game judges with this.
    pub fn deep_in_dsq_area(&self, p: Point, margin: f64) -> bool {
        self.dsq_area_bins.at(p).iter().any(|&i| {
            let area = &self.dsq_areas[i as usize];
            area.contains(p) && area.distance_to_outline(p) >= margin
        })
    }

    /// True if moving the runner's centre in a straight line from `from` to
    /// `to` crosses the centre line of a DSQ line. Width is ignored.
    ///
    /// A point exactly on a line counts as being on its left side, so a
    /// step that lands on a line and a step that leaves it are judged
    /// together: crossing over counts once and stepping back counts never.
    pub fn crosses_dsq_line(&self, from: Point, to: Point) -> bool {
        if from == to {
            return false;
        }
        let mut reach = Rect::empty();
        reach.include(from);
        reach.include(to);
        let mut near = Vec::new();
        self.dsq_line_bins.query(&reach, &mut near);
        near.iter().any(|&i| {
            let w = &self.dsq_lines[i as usize];
            let left = |p: Point| cross(w.b - w.a, p - w.a) >= 0.0;
            if w.a == w.b || left(from) == left(to) {
                return false;
            }
            // The line's ends must straddle (or touch) the move.
            let d = to - from;
            cross(d, w.a - from) * cross(d, w.b - from) <= 0.0
        })
    }

    /// Moves a runner of `radius` from `from` towards `to` and returns
    /// where it ends up.
    ///
    /// The move is swept, so it can't tunnel through thin walls however
    /// long the step. On hitting something the runner stops a hair short
    /// (0.1 mm) and slides along it with the rest of the move: the part of
    /// the leftover motion into the obstacle is removed and the rest goes
    /// on. This repeats up to four times per call so it can slide off one
    /// wall into the next. In a corner where sliding along the second
    /// surface would push back into the first (a crease), the runner stops.
    /// Convex corners and posts are round (every shape is a capsule), so
    /// the runner slides around them smoothly.
    ///
    /// Shapes the runner already overlaps at `from` only stop motion that
    /// goes further into them, so a runner that starts overlapping can step
    /// out. A runner that starts inside a blocking area can move about
    /// inside it but not out across its outline.
    ///
    /// If `from` is not blocked (see [`Obstacles::is_blocked`]), the result
    /// is never blocked either: as a last guard, a result that would be is
    /// replaced by `from`.
    pub fn move_runner(&self, from: Point, to: Point, radius: f64) -> Point {
        self.move_runner_at(from, to, radius, 0.0)
    }

    /// [`Obstacles::move_runner`] for a runner whose feet are `feet` metres
    /// above the ground. Low walls and fences that high or lower don't stop
    /// it, so a jump clears a passable wall as long as the feet stay above
    /// its top for the whole way across (the wall's thickness plus the
    /// runner's radius on each side). Solid shapes block at any height.
    pub fn move_runner_at(&self, from: Point, to: Point, radius: f64, feet: f32) -> Point {
        let radius = radius.max(0.0);
        let start_blocked = self.is_blocked_at(from, radius, feet);
        let total = to - from;
        let reach = Rect {
            min: from,
            max: from,
        }
        .grown(total.length() + radius + SKIN);
        let mut near = Vec::new();
        self.capsule_bins.query(&reach, &mut near);
        near.retain(|&i| self.capsule_heights[i as usize] > feet);

        let mut p = from;
        let mut rest = total;
        let mut normals: Vec<Point> = Vec::with_capacity(PASSES);
        for _ in 0..PASSES {
            let len = rest.length();
            if len < 1e-12 {
                break;
            }
            let mut first: Option<(f64, Point)> = None;
            for &i in &near {
                let c = &self.capsules[i as usize];
                if let Some((t, n)) = sweep(p, rest, c.a, c.b, c.half_width + radius)
                    && first.is_none_or(|(ft, _)| t < ft)
                {
                    first = Some((t, n));
                }
            }
            let Some((t, n)) = first else {
                p = p + rest;
                break;
            };
            let travel = (t * len - SKIN).max(0.0);
            p = p + rest * (travel / len);
            let left = rest * (1.0 - travel / len);
            let slide = left - n * dot(left, n);
            if normals.iter().any(|&m| dot(slide, m) < -1e-12) {
                break;
            }
            normals.push(n);
            rest = slide;
        }
        if !start_blocked && self.is_blocked_at(p, radius, feet) {
            return from;
        }
        p
    }

    fn inside_any(&self, areas: &[Area], bins: &Bins, p: Point) -> bool {
        bins.at(p).iter().any(|&i| areas[i as usize].contains(p))
    }
}

/// Earliest contact of a point moving from `p` by `d` (t in 0..=1) with
/// the capsule round `a`-`b` of radius `r`, and the outward surface normal
/// there. If `p` already touches or overlaps the capsule, it's a contact at
/// t = 0 when moving inwards and no contact otherwise.
fn sweep(p: Point, d: Point, a: Point, b: Point, r: f64) -> Option<(f64, Point)> {
    let q = closest_on_segment(p, a, b);
    let off = p - q;
    let dist = off.length();
    if dist <= r {
        let n = if dist > 1e-12 {
            off * (1.0 / dist)
        } else if a != b {
            let e = b - a;
            let n = Point::new(-e.y, e.x) * (1.0 / e.length());
            if dot(n, d) > 0.0 { n * -1.0 } else { n }
        } else {
            d * (-1.0 / d.length())
        };
        return (dot(d, n) < -1e-12 * d.length()).then_some((0.0, n));
    }

    let mut best: Option<(f64, Point)> = None;
    let mut consider = |t: f64, n: Point| {
        if (0.0..=1.0).contains(&t) && best.is_none_or(|(bt, _)| t < bt) {
            best = Some((t, n));
        }
    };
    // The straight sides.
    let e = b - a;
    let el = e.length();
    if el > 0.0 {
        let n = Point::new(-e.y, e.x) * (1.0 / el);
        let h0 = dot(n, p - a);
        let hv = dot(n, d);
        let (t, side) = if h0 > r && hv < 0.0 {
            ((h0 - r) / -hv, n)
        } else if h0 < -r && hv > 0.0 {
            ((-r - h0) / hv, n * -1.0)
        } else {
            (f64::INFINITY, n)
        };
        if t.is_finite() {
            let s = dot(p + d * t - a, e) / (el * el);
            if (0.0..=1.0).contains(&s) {
                consider(t, side);
            }
        }
    }
    // The round ends.
    for c in [a, b] {
        let m = p - c;
        let md = dot(m, d);
        let dd = dot(d, d);
        let mm = dot(m, m) - r * r;
        if mm > 0.0 && md < 0.0 {
            let disc = md * md - dd * mm;
            if disc >= 0.0 {
                let t = (-md - disc.sqrt()) / dd;
                let hit = p + d * t - c;
                let hl = hit.length();
                let n = if hl > 1e-12 {
                    hit * (1.0 / hl)
                } else {
                    d * (-1.0 / d.length())
                };
                consider(t, n);
            }
        }
    }
    best
}

fn dot(a: Point, b: Point) -> f64 {
    a.x * b.x + a.y * b.y
}

fn cross(a: Point, b: Point) -> f64 {
    a.x * b.y - a.y * b.x
}

fn closest_on_segment(p: Point, a: Point, b: Point) -> Point {
    let e = b - a;
    let ee = dot(e, e);
    if ee == 0.0 {
        return a;
    }
    let t = (dot(p - a, e) / ee).clamp(0.0, 1.0);
    a + e * t
}

fn distance_to_segment(p: Point, a: Point, b: Point) -> f64 {
    p.distance(closest_on_segment(p, a, b))
}

fn wall_bounds(w: &Wall) -> Rect {
    let mut r = Rect::empty();
    r.include(w.a);
    r.include(w.b);
    r.grown(w.half_width)
}

/// Splits a capsule into pieces no longer than a bin, so each sits in only
/// a few bins. The pieces cover exactly the same ground.
fn split(w: Wall) -> Vec<Wall> {
    let n = (w.a.distance(w.b) / BIN).ceil().max(1.0) as usize;
    (0..n)
        .map(|i| Wall {
            a: w.a.lerp(w.b, i as f64 / n as f64),
            b: w.a.lerp(w.b, (i + 1) as f64 / n as f64),
            half_width: w.half_width,
        })
        .collect()
}

/// A uniform grid of bins over the obstacles, each listing the shapes whose
/// bounding box touches it. Stored compactly: one offset per bin into one
/// list of shape indices.
#[derive(Clone, Debug)]
struct Bins {
    origin: Point,
    cell: f64,
    w: usize,
    h: usize,
    starts: Vec<u32>,
    items: Vec<u32>,
}

impl Bins {
    fn build(all: &Rect, boxes: &[Rect]) -> Bins {
        let mut bins = Bins {
            origin: all.min,
            cell: BIN,
            w: 0,
            h: 0,
            starts: vec![0],
            items: Vec::new(),
        };
        if boxes.is_empty() || all.is_empty() {
            return bins;
        }
        let area = all.width().max(BIN) * all.height().max(BIN);
        bins.cell = BIN.max((area / MAX_BINS).sqrt());
        bins.w = (all.width() / bins.cell).floor() as usize + 1;
        bins.h = (all.height() / bins.cell).floor() as usize + 1;
        let mut counts = vec![0u32; bins.w * bins.h + 1];
        for b in boxes {
            if let Some((x0, x1, y0, y1)) = bins.range(b) {
                for y in y0..=y1 {
                    for x in x0..=x1 {
                        counts[y * bins.w + x + 1] += 1;
                    }
                }
            }
        }
        for i in 1..counts.len() {
            counts[i] += counts[i - 1];
        }
        let mut fill = counts.clone();
        bins.items = vec![0; *counts.last().unwrap_or(&0) as usize];
        for (i, b) in boxes.iter().enumerate() {
            if let Some((x0, x1, y0, y1)) = bins.range(b) {
                for y in y0..=y1 {
                    for x in x0..=x1 {
                        let slot = &mut fill[y * bins.w + x];
                        bins.items[*slot as usize] = i as u32;
                        *slot += 1;
                    }
                }
            }
        }
        bins.starts = counts;
        bins
    }

    /// Inclusive bin ranges covered by a box, or None if it misses the grid.
    fn range(&self, r: &Rect) -> Option<(usize, usize, usize, usize)> {
        if self.w == 0 || r.is_empty() {
            return None;
        }
        let to = |v: f64, o: f64, n: usize| ((v - o) / self.cell).floor().clamp(-1.0, n as f64);
        let (x0, x1) = (
            to(r.min.x, self.origin.x, self.w),
            to(r.max.x, self.origin.x, self.w),
        );
        let (y0, y1) = (
            to(r.min.y, self.origin.y, self.h),
            to(r.max.y, self.origin.y, self.h),
        );
        if x1 < 0.0 || y1 < 0.0 || x0 >= self.w as f64 || y0 >= self.h as f64 {
            return None;
        }
        let clamp = |v: f64, n: usize| v.clamp(0.0, (n - 1) as f64) as usize;
        Some((
            clamp(x0, self.w),
            clamp(x1, self.w),
            clamp(y0, self.h),
            clamp(y1, self.h),
        ))
    }

    /// Shapes in the bin containing `p`.
    fn at(&self, p: Point) -> &[u32] {
        match self.range(&Rect { min: p, max: p }) {
            Some((x, _, y, _)) => {
                let i = y * self.w + x;
                &self.items[self.starts[i] as usize..self.starts[i + 1] as usize]
            }
            None => &[],
        }
    }

    /// Shapes in any bin touching `r`, each once, appended to `out`.
    fn query(&self, r: &Rect, out: &mut Vec<u32>) {
        let Some((x0, x1, y0, y1)) = self.range(r) else {
            return;
        };
        let from = out.len();
        for y in y0..=y1 {
            let row = y * self.w;
            out.extend_from_slice(
                &self.items[self.starts[row + x0] as usize..self.starts[row + x1 + 1] as usize],
            );
        }
        out[from..].sort_unstable();
        let mut keep = from;
        for i in from..out.len() {
            if i == from || out[i] != out[keep - 1] {
                out[keep] = out[i];
                keep += 1;
            }
        }
        out.truncate(keep);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::air::Air;
    use crate::rasters::tests::{OPEN, add, path, polyline, rect, test_map};
    use contour_map::Geometry;

    fn p(x: f64, y: f64) -> Point {
        Point::new(x, y)
    }

    /// Symbol 0 area: blocking. 1 area: DSQ. 2 line: blocking + DSQ wall
    /// 0.3 m wide. 3 point: blocking, radius 0.5. 4 line: DSQ only. 5 line:
    /// low wall 0.5 m high. 6 area: DSQ.
    fn fx(id: SymbolId) -> Option<SymbolEffect> {
        let e = match id.0 {
            0 => SymbolEffect {
                blocking: true,
                ..OPEN
            },
            1 => SymbolEffect { dsq: true, ..OPEN },
            2 => SymbolEffect {
                blocking: true,
                dsq: true,
                width_m: 0.3,
                ..OPEN
            },
            3 => SymbolEffect {
                blocking: true,
                width_m: 0.5,
                ..OPEN
            },
            4 => SymbolEffect { dsq: true, ..OPEN },
            // A passable wall: blocks below 0.5 m, 0.3 m thick.
            5 => SymbolEffect {
                blocking: true,
                width_m: 0.3,
                clear_height_m: 0.5,
                ..OPEN
            },
            // An out-of-bounds area that something can be cut out of.
            6 => SymbolEffect { dsq: true, ..OPEN },
            _ => return None,
        };
        Some(e)
    }

    fn wall_at_x(x: f64) -> Obstacles {
        let mut map = test_map();
        add(
            &mut map,
            2,
            path(vec![polyline(&[(x, -50.0), (x, 50.0)], false)]),
        );
        obstacles(&map, &fx)
    }

    #[test]
    fn wall_stops_runner() {
        let obs = wall_at_x(10.0);
        let end = obs.move_runner(p(9.0, 0.0), p(11.0, 0.0), 0.3);
        // Wall face at 10 - 0.15, runner radius 0.3.
        assert!((end.x - 9.55).abs() < 1e-3, "{end:?}");
        assert!(!obs.is_blocked(end, 0.3));
        assert!(obs.is_blocked(p(9.6, 0.0), 0.3));
        assert!(!obs.crosses_dsq_line(p(9.0, 0.0), end));
    }

    #[test]
    fn long_steps_do_not_tunnel() {
        let obs = wall_at_x(10.0);
        for step in [0.5, 1.0, 5.0, 100.0] {
            let end = obs.move_runner(p(9.0, 3.0), p(9.0 + step, 3.0), 0.0);
            assert!(end.x < 10.0, "step {step} ended at {end:?}");
        }
    }

    #[test]
    fn slides_along_walls() {
        let obs = wall_at_x(10.0);
        let end = obs.move_runner(p(9.0, 0.0), p(11.0, 2.0), 0.3);
        assert!((end.x - 9.55).abs() < 1e-3, "{end:?}");
        assert!(end.y > 1.9, "slid along the wall: {end:?}");
    }

    #[test]
    fn stops_in_concave_corners() {
        // Inside a closed square of walls, push into the corner.
        let mut map = test_map();
        add(
            &mut map,
            2,
            path(vec![polyline(
                &[(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)],
                true,
            )]),
        );
        let obs = obstacles(&map, &fx);
        let mut pos = p(5.0, 5.0);
        for _ in 0..50 {
            pos = obs.move_runner(pos, pos + p(0.9, 0.7), 0.4);
            assert!(!obs.is_blocked(pos, 0.4));
        }
        let corner = 10.0 - 0.15 - 0.4;
        assert!((pos.x - corner).abs() < 1e-3 && (pos.y - corner).abs() < 1e-3);
    }

    #[test]
    fn slides_round_trees() {
        let mut map = test_map();
        add(&mut map, 3, Geometry::Point(p(5.0, 0.1)));
        let obs = obstacles(&map, &fx);
        let mut pos = p(0.0, 0.0);
        for _ in 0..20 {
            pos = obs.move_runner(pos, pos + p(0.5, 0.0), 0.3);
            assert!(!obs.is_blocked(pos, 0.3));
        }
        assert!(pos.x > 8.0, "got round the tree: {pos:?}");
    }

    #[test]
    fn buildings_block_and_holes_are_dsq_free() {
        let mut map = test_map();
        add(&mut map, 0, path(vec![rect(0.0, 0.0, 10.0, 10.0)]));
        add(
            &mut map,
            1,
            path(vec![
                rect(20.0, 0.0, 40.0, 20.0),
                rect(25.0, 5.0, 35.0, 15.0),
            ]),
        );
        let obs = obstacles(&map, &fx);
        assert!(obs.is_blocked(p(5.0, 5.0), 0.0), "inside the building");
        assert!(obs.is_blocked(p(-0.2, 5.0), 0.3), "touching its wall");
        assert!(!obs.is_blocked(p(-0.4, 5.0), 0.3));
        let end = obs.move_runner(p(-2.0, 5.0), p(3.0, 5.0), 0.3);
        assert!(end.x < -0.29, "{end:?}");
        assert!(obs.in_dsq_area(p(22.0, 10.0)));
        assert!(!obs.in_dsq_area(p(30.0, 10.0)), "hole");
        assert!(!obs.in_dsq_area(p(50.0, 10.0)));
        assert!(obs.deep_in_dsq_area(p(22.0, 10.0), 0.5));
        assert!(!obs.deep_in_dsq_area(p(20.3, 10.0), 0.5), "near the edge");
        assert!(!obs.deep_in_dsq_area(p(24.8, 10.0), 0.5), "near the hole");
        assert!(!obs.deep_in_dsq_area(p(30.0, 10.0), 0.5), "hole");
        // DSQ areas don't block.
        assert_eq!(
            obs.move_runner(p(15.0, 10.0), p(22.0, 10.0), 0.3),
            p(22.0, 10.0)
        );
    }

    #[test]
    fn dsq_line_crossings() {
        let mut map = test_map();
        add(
            &mut map,
            4,
            path(vec![polyline(
                &[(0.0, 0.0), (10.0, 0.0), (20.0, 5.0)],
                false,
            )]),
        );
        let obs = obstacles(&map, &fx);
        assert!(obs.crosses_dsq_line(p(5.0, -1.0), p(5.0, 1.0)));
        assert!(!obs.crosses_dsq_line(p(5.0, 1.0), p(6.0, 2.0)));
        assert!(
            !obs.crosses_dsq_line(p(-1.0, -1.0), p(-1.0, 1.0)),
            "past the end"
        );
        // Through the shared vertex.
        assert!(obs.crosses_dsq_line(p(10.0, -1.0), p(10.0, 1.0)));
        // Landing on the line then stepping off counts once overall.
        let on = p(5.0, 0.0);
        let a = obs.crosses_dsq_line(p(5.0, -1.0), on);
        let b = obs.crosses_dsq_line(on, p(5.0, 1.0));
        assert!(a != b);
        let c = obs.crosses_dsq_line(on, p(5.0, -1.0));
        assert!(a == c, "stepping back undoes the landing");
        // Not blocking.
        assert_eq!(obs.move_runner(p(5.0, -1.0), p(5.0, 1.0), 0.3), p(5.0, 1.0));
    }

    #[test]
    fn escapes_when_starting_overlapped() {
        let obs = wall_at_x(10.0);
        let start = p(9.9, 0.0);
        assert!(obs.is_blocked(start, 0.3));
        let out = obs.move_runner(start, p(9.0, 0.0), 0.3);
        assert_eq!(out, p(9.0, 0.0));
        let deeper = obs.move_runner(start, p(10.5, 0.0), 0.3);
        assert_eq!(deeper, start);
    }

    fn low_wall_at_x(x: f64) -> Obstacles {
        let mut map = test_map();
        add(
            &mut map,
            5,
            path(vec![polyline(&[(x, -50.0), (x, 50.0)], false)]),
        );
        obstacles(&map, &fx)
    }

    #[test]
    fn a_low_wall_stops_feet_below_its_top_only() {
        let obs = low_wall_at_x(10.0);
        assert_eq!(obs.low_walls().len(), 1);
        assert!(obs.blocking_lines().is_empty(), "it is not a solid wall");
        // On foot, and with the feet not yet at its top: blocked.
        for feet in [0.0, 0.2, 0.49] {
            let end = obs.move_runner_at(p(9.0, 0.0), p(11.0, 0.0), 0.3, feet);
            assert!((end.x - 9.55).abs() < 1e-3, "feet {feet}: {end:?}");
        }
        assert_eq!(
            obs.move_runner(p(9.0, 0.0), p(11.0, 0.0), 0.3),
            obs.move_runner_at(p(9.0, 0.0), p(11.0, 0.0), 0.3, 0.0)
        );
        // Feet at or above its top: through.
        for feet in [0.5, 0.6] {
            let end = obs.move_runner_at(p(9.0, 0.0), p(11.0, 0.0), 0.3, feet);
            assert_eq!(end, p(11.0, 0.0), "feet {feet}");
        }
        assert!(obs.is_blocked(p(10.0, 0.0), 0.3));
        assert!(obs.is_blocked_at(p(10.0, 0.0), 0.3, 0.4));
        assert!(!obs.is_blocked_at(p(10.0, 0.0), 0.3, 0.5));
    }

    #[test]
    fn solid_walls_and_buildings_cannot_be_jumped_at_any_height() {
        let obs = wall_at_x(10.0);
        for feet in [0.0, 0.6, 3.0, 100.0] {
            let end = obs.move_runner_at(p(9.0, 0.0), p(11.0, 0.0), 0.3, feet);
            assert!((end.x - 9.55).abs() < 1e-3, "feet {feet}: {end:?}");
        }
        let mut map = test_map();
        add(&mut map, 0, path(vec![rect(0.0, 0.0, 10.0, 10.0)]));
        let obs = obstacles(&map, &fx);
        assert!(obs.is_blocked_at(p(5.0, 5.0), 0.0, 50.0));
        let end = obs.move_runner_at(p(-2.0, 5.0), p(3.0, 5.0), 0.3, 50.0);
        assert!(end.x < -0.29, "{end:?}");
    }

    #[test]
    fn a_low_wall_holds_up_feet_that_land_on_it() {
        let obs = low_wall_at_x(10.0);
        let over = p(10.0, 0.0);
        assert_eq!(obs.support_height(over, 0.3, 0.6), 0.5);
        assert_eq!(obs.support_height(over, 0.3, 0.5), 0.5);
        assert_eq!(obs.support_height(over, 0.3, 0.4), 0.0, "below its top");
        assert_eq!(
            obs.support_height(p(5.0, 0.0), 0.3, 0.6),
            0.0,
            "not over it"
        );
        // Solid walls never hold feet up: you can't get over them.
        let solid = wall_at_x(10.0);
        assert_eq!(solid.support_height(over, 0.3, 3.0), 0.0);
    }

    /// Runs at a wall at 4.2 m/s along y = 0 from x = 5, jumping when the
    /// runner reaches `jump_at`, and returns where it is after `secs`.
    fn run_at_wall(obs: &Obstacles, jump_at: Option<f64>, secs: f32) -> (Point, Air) {
        let dt = 1.0 / 60.0;
        let (mut pos, mut air) = (p(5.0, 0.0), Air::default());
        let mut jumped = false;
        for _ in 0..(secs / dt) as usize {
            let jump = !jumped && jump_at.is_some_and(|x| pos.x >= x);
            jumped |= jump;
            let feet = air.height;
            let wanted = pos + p(4.2 * f64::from(dt), 0.0);
            let next = obs.move_runner_at(pos, wanted, 0.3, feet);
            let floor = obs.support_height(next, 0.3, feet);
            air.step(0.0, 0.0, pos.distance(next) as f32, floor, jump, dt);
            pos = next;
        }
        (pos, air)
    }

    #[test]
    fn a_runner_jumps_a_low_wall_but_cannot_run_through_it() {
        let obs = low_wall_at_x(10.0);
        // On foot: stopped at the wall however long it pushes.
        let (pos, air) = run_at_wall(&obs, None, 5.0);
        assert!((pos.x - 9.55).abs() < 1e-3, "{pos:?}");
        assert_eq!(air, Air::default());
        // Jumping at the right moment clears it and lands on the far side.
        let (pos, air) = run_at_wall(&obs, Some(8.5), 3.0);
        assert!(pos.x > 15.0, "cleared the wall: {pos:?}");
        assert_eq!(air, Air::default());
        // Jumping far too early lands short of it and is stopped.
        let (pos, _) = run_at_wall(&obs, Some(5.0), 5.0);
        assert!((pos.x - 9.55).abs() < 1e-3, "{pos:?}");
        // A jump at a high wall is stopped in mid-air.
        let solid = wall_at_x(10.0);
        let (pos, _) = run_at_wall(&solid, Some(8.5), 3.0);
        assert!((pos.x - 9.55).abs() < 1e-3, "{pos:?}");
    }

    #[test]
    fn jumping_from_right_against_a_low_wall_hops_up_onto_it() {
        let obs = low_wall_at_x(10.0);
        // Pressed against the wall, jump and keep pushing: the feet rise past
        // its top, the runner moves over it and comes down on top, then walks
        // off the far side.
        let (pos, _) = run_at_wall(&obs, Some(9.5), 1.5);
        assert!(pos.x > 9.7, "got up onto it: {pos:?}");
        let (pos, air) = run_at_wall(&obs, Some(9.5), 4.0);
        assert!(pos.x > 15.0, "and off the other side: {pos:?}");
        assert_eq!(air, Air::default());
    }

    fn rect_ring(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<Point> {
        vec![p(x0, y0), p(x1, y0), p(x1, y1), p(x0, y1)]
    }

    #[test]
    fn cut_ground_is_not_dsq_and_other_areas_are() {
        let mut map = test_map();
        add(&mut map, 6, path(vec![rect(20.0, 0.0, 40.0, 20.0)]));
        add(&mut map, 1, path(vec![rect(60.0, 0.0, 80.0, 20.0)]));
        // A 4 m wide passage through the middle of everything drawn with
        // symbol 6 (and nothing for symbol 1, drawn the same way).
        let passage = vec![rect_ring(28.0, -5.0, 32.0, 25.0)];
        let cut = |id: SymbolId| {
            if id.0 == 6 {
                vec![passage.clone()]
            } else {
                Vec::new()
            }
        };
        let obs = obstacles_with(&map, &fx, &cut);
        assert!(obs.in_dsq_area(p(22.0, 10.0)));
        assert!(obs.in_dsq_area(p(38.0, 10.0)));
        assert!(!obs.in_dsq_area(p(30.0, 10.0)), "the passage");
        assert!(obs.deep_in_dsq_area(p(22.0, 10.0), 0.5));
        assert!(
            !obs.deep_in_dsq_area(p(29.0, 10.0), 0.5),
            "inside the passage"
        );
        assert!(!obs.deep_in_dsq_area(p(27.8, 10.0), 0.5), "beside its edge");
        // The other symbol is untouched.
        assert!(obs.in_dsq_area(p(70.0, 10.0)));
        // Walking along the passage never enters the area.
        assert!(!obs.deep_in_dsq_area(p(30.0, 2.0), 0.5));
        // The whole area cut away leaves nothing.
        let all = |id: SymbolId| {
            if id.0 == 6 {
                vec![vec![rect_ring(0.0, -5.0, 50.0, 25.0)]]
            } else {
                Vec::new()
            }
        };
        let obs = obstacles_with(&map, &fx, &all);
        assert!(obs.dsq_areas().iter().all(|a| !a.contains(p(30.0, 10.0))));
        assert_eq!(obs.dsq_areas().len(), 1);
    }

    #[test]
    fn extra_dsq_keeps_low_walls() {
        let obs = low_wall_at_x(10.0);
        let extra = obs.with_dsq(
            vec![Wall {
                a: p(0.0, -5.0),
                b: p(0.0, 5.0),
                half_width: 0.0,
            }],
            Vec::new(),
        );
        assert_eq!(extra.low_walls(), obs.low_walls());
        assert_eq!(extra.dsq_lines().len(), 1);
        let end = extra.move_runner_at(p(9.0, 0.0), p(11.0, 0.0), 0.3, 0.6);
        assert_eq!(end, p(11.0, 0.0));
        let end = extra.move_runner(p(9.0, 0.0), p(11.0, 0.0), 0.3);
        assert!((end.x - 9.55).abs() < 1e-3);
    }

    #[test]
    fn empty_map_is_free() {
        let obs = obstacles(&test_map(), &fx);
        assert_eq!(obs.move_runner(p(0.0, 0.0), p(3.0, 4.0), 0.3), p(3.0, 4.0));
        assert!(!obs.is_blocked(p(0.0, 0.0), 1.0));
        assert!(!obs.in_dsq_area(p(0.0, 0.0)));
    }
}
