//! Stairways (532 on sprint maps) that really climb.
//!
//! Contours don't carry the climb of a stairway. On the sprint test map almost
//! every flight sits on a step the 1 m contours smooth away (often a
//! retaining wall with a contour drawn along it): the solved ground differs
//! by less than 0.15 m between the two ends of 33 of its 35 flights. So the
//! climb is put in here, in three steps:
//!
//! 1. [`find_stairways`] reads each stairway line and decides which end is
//!    the top and how far it climbs (rules below).
//! 2. [`level_stairways`] writes the flight into the height grid as a
//!    ramp from the bottom to the top, with flat landings at both ends,
//!    blended back into the solved ground over a few metres. The terrain
//!    mesh, the runner's feet, walls and everything else built on the grid
//!    then agree with the stairs.
//! 3. [`stairs_mesh_on`] builds the steps on that ramp: treads, risers,
//!    sides. Treads the 1 m grid would bury (it rounds off the ends of
//!    short flights) are raised until they and a little of their riser show.
//!
//! A stairway drawn as a bent or curved line is a flight per straight
//! piece, and one drawn as an area runs along its long axis.
//!
//! [`level_and_build`] does all three and builds the rest of the world on
//! the levelled ground. Between steps 1 and 2 a caller can change any
//! stairway (flip it, set its rise), which is where a per-object fix from
//! the map's settings file will go.
//!
//! Which end is the top:
//!
//! - **Contours.** If the solved ground just beyond one end is at least
//!   [`DIRECTION_MIN_M`] higher than just beyond the other, that end is up.
//! - **Building.** Otherwise, if exactly one end leads into a building
//!   (521), that end is up: entrance steps climb to the floor.
//! - **Continues.** Otherwise, if one end meets the end of a flight that
//!   was decided (within [`JOIN_M`], at an angle, like an L-shaped stair
//!   turning at a landing), it carries on from that flight: up from its
//!   top or down from its bottom, sharing the landing's height.
//! - **Guessed.** Otherwise the slightly higher end, and on dead flat
//!   ground the end the line was drawn from is the bottom. The map can't
//!   say; flip it by hand.
//!
//! How far it climbs: the solved ground's own rise when that is bigger,
//! else one riser for every tread that fits in the run, but no more than
//! [`Sizes::stair_max_rise`] (one contour interval on a 1 m sprint map;
//! a flight that climbed more would cross more contours). The flight is
//! centred on the ground's height at its middle, so the ground near the top
//! is raised by half the rise and near the bottom lowered by half.

use contour_map::{Geometry, Map, MapStandard, Point, SymbolKind};
use contour_terrain::Grid;

use crate::build::{World, build_world_with};
use crate::features::{Feature, Sizes};
use crate::mesh::{MeshData, to_world};

/// Ground this much higher past one end than past the other decides
/// which end is the top.
pub const DIRECTION_MIN_M: f64 = 0.1;
/// Flights whose ends are this close meet at a landing.
pub const JOIN_M: f64 = 1.5;
/// Flights meeting at a landing turn by at least this much; closer to
/// parallel they're side by side, not one after the other.
const JOIN_MAX_COS: f64 = 0.7;
/// Where the ground past each end is sampled, in metres from the end.
const APPROACH_M: [f64; 4] = [0.0, 1.0, 2.0, 3.0];
/// A point this far past an end inside a building means the flight leads
/// into it.
const BUILDING_PROBE_M: f64 = 0.8;
/// The levelled ground goes back to the solved ground over this distance
/// around a flight.
const BLEND_M: f64 = 5.0;
/// Where flights' surroundings overlap, the ground follows the nearer one,
/// switching over this distance.
const NEAREST_FADE_M: f64 = 0.2;
/// Treads stand at least this far above the ground at their middle.
const CLEAR_M: f64 = 0.04;
/// And at least this far above the ground just in front of their riser,
/// measured this far in front of it.
const SEEN_RISER_M: f64 = 0.08;
const FRONT_M: f64 = 0.03;
/// Sides and the first riser reach this far below the bottom of the flight.
const SINK_M: f64 = 0.4;
/// Width of a flight when its symbol doesn't say.
const DEFAULT_WIDTH_M: f64 = 1.5;
/// Narrowest flight built.
const MIN_WIDTH_M: f64 = 0.8;
/// Shortest flight built.
const MIN_RUN_M: f64 = 0.3;
/// Curves are flattened to within this many metres.
const FLATTEN_M: f64 = 0.1;
/// A drawn stairway bends into separate flights where it strays further
/// than this from a straight line.
const STRAIGHT_M: f64 = 0.3;

/// What decided which end of a flight is the top.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StairClue {
    /// The solved ground rises that way.
    Contours,
    /// The top leads into a building.
    Building,
    /// Carries on from a decided flight it meets at a landing.
    Continues,
    /// Nothing on the map says; a guess to correct by hand.
    Guessed,
}

/// One straight flight of stairs, in ground metres.
#[derive(Clone, Debug, PartialEq)]
pub struct Stairway {
    /// Index of the map object it came from.
    pub object: usize,
    /// Middle of the bottom step's front edge.
    pub bottom: Point,
    /// Middle of the top step's back edge.
    pub top: Point,
    pub width: f64,
    pub bottom_height: f64,
    pub top_height: f64,
    pub clue: StairClue,
}

impl Stairway {
    /// Horizontal length of the flight.
    pub fn run(&self) -> f64 {
        self.bottom.distance(self.top)
    }

    /// How far the flight climbs.
    pub fn rise(&self) -> f64 {
        self.top_height - self.bottom_height
    }

    /// Turns the flight round, keeping its heights.
    pub fn flip(&mut self) {
        std::mem::swap(&mut self.bottom, &mut self.top);
    }

    /// Sets the climb, keeping the middle height.
    pub fn set_rise(&mut self, rise: f64) {
        let mid = (self.bottom_height + self.top_height) / 2.0;
        self.bottom_height = mid - rise / 2.0;
        self.top_height = mid + rise / 2.0;
    }

    /// Number of steps for a riser height.
    pub fn steps(&self, riser: f64) -> usize {
        if riser <= 0.0 {
            return 1;
        }
        ((self.rise() / riser).round() as usize).max(1)
    }

    /// Unit vector from bottom to top, and the unit vector to its left.
    fn frame(&self) -> (Point, Point) {
        let d = self.top - self.bottom;
        let len = d.length().max(1e-9);
        let along = d * (1.0 / len);
        (along, Point::new(-along.y, along.x))
    }

    /// How far a ground point is outside the flight's footprint (0 on it).
    pub fn outside(&self, p: Point) -> f64 {
        self.ramp(p).1
    }

    /// Height of the ramp (the line through the step nosings' feet) at a
    /// ground point, and how far the point is outside the flight's
    /// footprint.
    fn ramp(&self, p: Point) -> (f64, f64) {
        let (along, left) = self.frame();
        let rel = p - self.bottom;
        let s = rel.x * along.x + rel.y * along.y;
        let u = rel.x * left.x + rel.y * left.y;
        let run = self.run().max(1e-9);
        let t = (s / run).clamp(0.0, 1.0);
        let height = self.bottom_height + self.rise() * t;
        let ds = (-s).max(s - run).max(0.0);
        let du = (u.abs() - self.width / 2.0).max(0.0);
        (height, ds.hypot(du))
    }
}

/// Every stairway line on a map, with the end that is up and its climb
/// worked out from the solved (not yet levelled) ground.
pub fn find_stairways(
    map: &Map,
    heights: &Grid<f32>,
    standard: MapStandard,
    sizes: &Sizes,
) -> Vec<Stairway> {
    let k = map.metres_per_mm();
    let tolerance_mm = FLATTEN_M / k.max(1e-9);
    let feature = |id: usize| {
        let s = map.symbols.get(id)?;
        if s.hidden {
            None
        } else {
            sizes.classify(standard, s.code, &s.kind)
        }
    };
    let mut buildings: Vec<Vec<Point>> = Vec::new();
    for obj in &map.objects {
        if let (Some(Feature::Building { .. }), Geometry::Path(path)) =
            (feature(obj.symbol.0 as usize), &obj.geometry)
        {
            for sp in &path.subpaths {
                buildings.push(sp.flatten(tolerance_mm).iter().map(|&p| p * k).collect());
            }
        }
    }
    let in_building = |p: Point| buildings.iter().filter(|r| inside(r, p)).count() % 2 == 1;
    let ground = |p: Point| ground_at(heights, p);

    let mut out = Vec::new();
    for (index, obj) in map.objects.iter().enumerate() {
        let symbol = obj.symbol.0 as usize;
        if feature(symbol) != Some(Feature::Stairs) {
            continue;
        }
        let Geometry::Path(path) = &obj.geometry else {
            continue;
        };
        let mut flights: Vec<(Point, Point, f64)> = Vec::new();
        match &map.symbols[symbol].kind {
            SymbolKind::Line(line) => {
                // The double line's width between its borders is the
                // stairway's width (the sprint map's "Stairway, 1.8 m" is 0.9 mm at
                // 1:2000).
                let width_mm = line
                    .double
                    .map(|d| d.width)
                    .or(line.main.map(|m| m.width))
                    .unwrap_or(0.0);
                let width = if width_mm > 0.0 {
                    (width_mm * k).max(MIN_WIDTH_M)
                } else {
                    DEFAULT_WIDTH_M
                };
                for sp in &path.subpaths {
                    let points: Vec<Point> =
                        sp.flatten(tolerance_mm).iter().map(|&p| p * k).collect();
                    // A bent or curved line is a run of straight flights.
                    for w in straight_pieces(&points).windows(2) {
                        flights.push((w[0], w[1], width));
                    }
                }
            }
            // An area is a flight drawn as its outline: it runs along the
            // long axis of the smallest rectangle round it.
            SymbolKind::Area(_) => {
                for sp in &path.subpaths {
                    let ring: Vec<Point> =
                        sp.flatten(tolerance_mm).iter().map(|&p| p * k).collect();
                    if let Some((a, b, width)) = long_axis(&ring) {
                        flights.push((a, b, width.max(MIN_WIDTH_M)));
                    }
                }
            }
            _ => continue,
        }
        for (a, b, width) in flights {
            if !(a.x.is_finite() && a.y.is_finite() && b.x.is_finite() && b.y.is_finite())
                || a.distance(b) < MIN_RUN_M
            {
                continue;
            }
            out.push(stairway(index, a, b, width, &ground, &in_building, sizes));
        }
    }
    join_guessed(&mut out);
    out
}

/// The corners of a polyline that matter: the points left after dropping
/// every vertex within [`STRAIGHT_M`] of the line between its neighbours
/// (Douglas-Peucker). A straight stairway is its two ends; a curve drawn
/// with many vertices comes out as a few straight flights.
fn straight_pieces(points: &[Point]) -> Vec<Point> {
    let finite: Vec<Point> = points
        .iter()
        .copied()
        .filter(|p| p.x.is_finite() && p.y.is_finite())
        .collect();
    if finite.len() < 3 {
        return finite;
    }
    let mut keep = vec![false; finite.len()];
    keep[0] = true;
    keep[finite.len() - 1] = true;
    let mut todo = vec![(0, finite.len() - 1)];
    while let Some((a, b)) = todo.pop() {
        let far = (a + 1..b)
            .map(|i| (i, segment_distance(finite[i], finite[a], finite[b])))
            .max_by(|x, y| x.1.total_cmp(&y.1));
        if let Some((i, d)) = far
            && d > STRAIGHT_M
        {
            keep[i] = true;
            todo.push((a, i));
            todo.push((i, b));
        }
    }
    finite
        .into_iter()
        .zip(keep)
        .filter_map(|(p, k)| k.then_some(p))
        .collect()
}

fn segment_distance(p: Point, a: Point, b: Point) -> f64 {
    let ab = b - a;
    let len2 = ab.x * ab.x + ab.y * ab.y;
    let t = if len2 > 0.0 {
        (((p.x - a.x) * ab.x + (p.y - a.y) * ab.y) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    p.distance(a + ab * t)
}

/// The middle line along the long side of the smallest rectangle round a
/// ring, with the rectangle's short side as its width.
fn long_axis(ring: &[Point]) -> Option<(Point, Point, f64)> {
    let ring: Vec<Point> = ring
        .iter()
        .copied()
        .filter(|p| p.x.is_finite() && p.y.is_finite())
        .collect();
    if ring.len() < 3 {
        return None;
    }
    let mut best: Option<(f64, Point, Point, f64)> = None;
    for (i, &a) in ring.iter().enumerate() {
        let d = ring[(i + 1) % ring.len()] - a;
        let len = d.length();
        if len < 1e-9 {
            continue;
        }
        let u = d * (1.0 / len);
        let v = Point::new(-u.y, u.x);
        let (mut u0, mut u1, mut v0, mut v1) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
        for &p in &ring {
            let (pu, pv) = (p.x * u.x + p.y * u.y, p.x * v.x + p.y * v.y);
            u0 = u0.min(pu);
            u1 = u1.max(pu);
            v0 = v0.min(pv);
            v1 = v1.max(pv);
        }
        let area = (u1 - u0) * (v1 - v0);
        if best.is_none_or(|b| area < b.0) {
            let at = |pu: f64, pv: f64| u * pu + v * pv;
            let (vm, um) = ((v0 + v1) / 2.0, (u0 + u1) / 2.0);
            // Along u when that is the long side, else along v.
            let (p, q, width) = if u1 - u0 >= v1 - v0 {
                (at(u0, vm), at(u1, vm), v1 - v0)
            } else {
                (at(um, v0), at(um, v1), u1 - u0)
            };
            best = Some((area, p, q, width));
        }
    }
    best.map(|(_, p, q, w)| (p, q, w))
}

/// Turns each guessed flight that meets a decided one at a landing so it
/// carries on from it, and moves it to the landing's height.
fn join_guessed(stairs: &mut [Stairway]) {
    for i in 0..stairs.len() {
        if stairs[i].clue != StairClue::Guessed {
            continue;
        }
        let (along, _) = stairs[i].frame();
        let mut best: Option<(f64, Point, f64, bool)> = None;
        for (j, other) in stairs.iter().enumerate() {
            if j == i || matches!(other.clue, StairClue::Guessed | StairClue::Continues) {
                continue;
            }
            let (other_along, _) = other.frame();
            if (along.x * other_along.x + along.y * other_along.y).abs() > JOIN_MAX_COS {
                continue;
            }
            for mine in [stairs[i].bottom, stairs[i].top] {
                for (theirs, height, at_top) in [
                    (other.top, other.top_height, true),
                    (other.bottom, other.bottom_height, false),
                ] {
                    let gap = mine.distance(theirs);
                    if gap < JOIN_M && best.is_none_or(|b| gap < b.0) {
                        best = Some((gap, mine, height, at_top));
                    }
                }
            }
        }
        let Some((_, end, height, at_their_top)) = best else {
            continue;
        };
        let s = &mut stairs[i];
        // Up from their top: our end there is our bottom. Down from their
        // bottom: our end there is our top.
        if (end == s.bottom) != at_their_top {
            s.flip();
        }
        let shift = if at_their_top {
            height - s.bottom_height
        } else {
            height - s.top_height
        };
        s.bottom_height += shift;
        s.top_height += shift;
        s.clue = StairClue::Continues;
    }
}

/// Works out one flight drawn from `a` to `b`.
fn stairway(
    object: usize,
    a: Point,
    b: Point,
    width: f64,
    ground: &dyn Fn(Point) -> f64,
    in_building: &dyn Fn(Point) -> bool,
    sizes: &Sizes,
) -> Stairway {
    let run = a.distance(b);
    let dir = (b - a) * (1.0 / run);
    let approach = |end: Point, out: Point| {
        APPROACH_M
            .iter()
            .map(|&d| ground(end + out * d))
            .sum::<f64>()
            / APPROACH_M.len() as f64
    };
    let lift = approach(b, dir) - approach(a, dir * -1.0);
    let (a_house, b_house) = (
        in_building(a - dir * BUILDING_PROBE_M),
        in_building(b + dir * BUILDING_PROBE_M),
    );
    let (b_up, clue) = if lift.abs() >= DIRECTION_MIN_M {
        (lift > 0.0, StairClue::Contours)
    } else if a_house != b_house {
        (b_house, StairClue::Building)
    } else {
        // Drawn from the bottom unless the ground leans the other way.
        (lift >= 0.0, StairClue::Guessed)
    };
    let (bottom, top) = if b_up { (a, b) } else { (b, a) };
    let (h_bottom, h_top) = (ground(bottom), ground(top));
    let riser = f64::from(sizes.stair_riser).max(0.01);
    let going = f64::from(sizes.stair_going).max(0.05);
    let from_steps = (run / going * riser).min(f64::from(sizes.stair_max_rise));
    let rise = (h_top - h_bottom).max(from_steps).max(riser);
    let mid = (h_bottom + h_top) / 2.0;
    Stairway {
        object,
        bottom,
        top,
        width,
        bottom_height: mid - rise / 2.0,
        top_height: mid + rise / 2.0,
        clue,
    }
}

/// Writes each flight into the height grid: the ramp under it, flat
/// landings past its ends, blended back to the ground around it. Where
/// flights are close, each cell follows the flight it is nearest to.
pub fn level_stairways(heights: &mut Grid<f32>, stairs: &[Stairway]) {
    if stairs.is_empty() || heights.width == 0 || heights.height == 0 {
        return;
    }
    // Cells within a cell's diagonal of the footprint keep the exact ramp,
    // so the bilinear sample is exact anywhere on the treads, whichever way
    // the flight runs across the grid.
    let inner = heights.cell * 1.5;
    let reach = inner + BLEND_M;
    let n = heights.data.len();
    let mut weight_sum = vec![0.0f64; n];
    let mut target_sum = vec![0.0f64; n];
    let mut strongest = vec![0.0f64; n];
    for stair in stairs {
        let half = stair.width / 2.0 + reach;
        let (lo, hi) = (
            Point::new(
                stair.bottom.x.min(stair.top.x) - half,
                stair.bottom.y.min(stair.top.y) - half,
            ),
            Point::new(
                stair.bottom.x.max(stair.top.x) + half,
                stair.bottom.y.max(stair.top.y) + half,
            ),
        );
        let (x0, y0) = heights.cell_coords(lo);
        let (x1, y1) = heights.cell_coords(hi);
        let clamp_x = |v: f64| v.clamp(0.0, (heights.width - 1) as f64) as usize;
        let clamp_y = |v: f64| v.clamp(0.0, (heights.height - 1) as f64) as usize;
        for y in clamp_y(y0.floor())..=clamp_y(y1.ceil()) {
            for x in clamp_x(x0.floor())..=clamp_x(x1.ceil()) {
                let (target, outside) = stair.ramp(heights.position(x, y));
                if outside >= reach {
                    continue;
                }
                let w = if outside <= inner {
                    1.0
                } else {
                    smoothstep(1.0 - (outside - inner) / BLEND_M)
                };
                let i = y * heights.width + x;
                // The nearest flight wins where two overlap, fading over a
                // few centimetres so there's no seam where they meet.
                let near = (-outside / NEAREST_FADE_M).exp();
                weight_sum[i] += near;
                target_sum[i] += near * target;
                strongest[i] = strongest[i].max(w);
            }
        }
    }
    for i in 0..n {
        if strongest[i] <= 0.0 || weight_sum[i] <= 0.0 {
            continue;
        }
        let target = target_sum[i] / weight_sum[i];
        let old = f64::from(heights.data[i]);
        if !old.is_finite() {
            continue;
        }
        heights.data[i] = (old + (target - old) * strongest[i]) as f32;
    }
}

fn smoothstep(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Steps for every flight: a tread and a riser per step, both sides, and
/// a back face below the top landing. UVs are in metres.
pub fn stairs_mesh(stairs: &[Stairway], sizes: &Sizes) -> MeshData {
    let mut mesh = MeshData::new();
    for stair in stairs {
        flight(&mut mesh, stair, f64::from(sizes.stair_riser), None);
    }
    mesh
}

/// [`stairs_mesh`] for flights levelled into `heights`. A short or steep
/// flight has its ends rounded off by the grid, which can leave the first
/// tread or two at or below the ground it was built to stand on. Those
/// treads are raised until they clear the ground by [`CLEAR_M`] at their
/// middle and show [`SEEN_RISER_M`] of riser, so every step can be seen.
pub fn stairs_mesh_on(stairs: &[Stairway], sizes: &Sizes, heights: &Grid<f32>) -> MeshData {
    let mut mesh = MeshData::new();
    for stair in stairs {
        flight(
            &mut mesh,
            stair,
            f64::from(sizes.stair_riser),
            Some(heights),
        );
    }
    mesh
}

fn flight(mesh: &mut MeshData, stair: &Stairway, riser: f64, ground: Option<&Grid<f32>>) {
    let run = stair.run();
    if run < 1e-6 || stair.width <= 0.0 || stair.rise() <= 0.0 {
        return;
    }
    let (along, left) = stair.frame();
    let half = stair.width / 2.0;
    let at = |s: f64, u: f64| stair.bottom + along * s + left * u;
    let steps = stair.steps(riser);
    let (rise, tread) = (stair.rise() / steps as f64, run / steps as f64);
    let base = stair.bottom_height - SINK_M;
    let w = stair.width as f32;
    // Height of each tread: the even climb, or higher where the ground
    // would cover it.
    let tops: Vec<f64> = (0..steps)
        .map(|i| {
            let even = stair.bottom_height + (i + 1) as f64 * rise;
            let Some(g) = ground else {
                return even;
            };
            let highest = |s: f64| {
                [-0.5, 0.0, 0.5]
                    .iter()
                    .map(|f| surface_at(g, at(s, f * stair.width)))
                    .fold(f64::MIN, f64::max)
            };
            // Clear of the ground at the middle of the tread, and with
            // some of the riser showing in front of it.
            even.max(highest((i as f64 + 0.5) * tread) + CLEAR_M)
                .max(highest(i as f64 * tread - FRONT_M) + SEEN_RISER_M)
        })
        .collect();
    for i in 0..steps {
        let (s0, s1) = (i as f64 * tread, (i + 1) as f64 * tread);
        let top = tops[i];
        let riser_foot = if i == 0 { base } else { tops[i - 1] };
        // Riser, facing down the flight.
        wall(mesh, at(s0, half), at(s0, -half), riser_foot, top);
        // Tread, facing up.
        let (t0, t1) = (s0 as f32, s1 as f32);
        mesh.push_quad(
            [
                to_world(at(s0, -half), top),
                to_world(at(s1, -half), top),
                to_world(at(s1, half), top),
                to_world(at(s0, half), top),
            ],
            [[t0, w], [t1, w], [t1, 0.0], [t0, 0.0]],
        );
        // Sides, facing out.
        wall(mesh, at(s1, half), at(s0, half), base, top);
        wall(mesh, at(s0, -half), at(s1, -half), base, top);
    }
    // Back, facing up the flight, for where the ground falls away.
    let last = tops.last().copied().unwrap_or(stair.top_height);
    wall(
        mesh,
        at(run, -half),
        at(run, half),
        base,
        stair.top_height.max(last),
    );
}

/// A vertical quad from `a` to `b`, facing to the right of that direction.
fn wall(mesh: &mut MeshData, a: Point, b: Point, bottom: f64, top: f64) {
    let u = a.distance(b) as f32;
    mesh.push_quad(
        [
            to_world(a, bottom),
            to_world(b, bottom),
            to_world(b, top),
            to_world(a, top),
        ],
        [
            [0.0, -bottom as f32],
            [u, -bottom as f32],
            [u, -top as f32],
            [0.0, -top as f32],
        ],
    );
}

/// Levels the map's stairways into `heights`, then builds the world on
/// that ground, stairs included. Use the levelled grid for the terrain
/// mesh and the runner too, so they agree with the steps.
pub fn level_and_build(map: &Map, heights: &mut Grid<f32>, standard: MapStandard) -> World {
    level_and_build_with(map, heights, standard, &Sizes::DEFAULT)
}

/// [`level_and_build`] with the given feature sizes.
pub fn level_and_build_with(
    map: &Map,
    heights: &mut Grid<f32>,
    standard: MapStandard,
    sizes: &Sizes,
) -> World {
    let stairs = find_stairways(map, heights, standard, sizes);
    level_stairways(heights, &stairs);
    let mut world = build_world_with(map, heights, standard, sizes);
    world.stairs = stairs_mesh_on(&stairs, sizes, heights);
    world.flights = stairs;
    world
}

/// Height of the terrain mesh at a point: [`crate::terrain_mesh`] splits
/// each grid square along its south-west to north-east diagonal, which is
/// not the bilinear surface [`Grid::sample`] gives. Never NaN.
fn surface_at(heights: &Grid<f32>, p: Point) -> f64 {
    if heights.width < 2 || heights.height < 2 {
        return ground_at(heights, p);
    }
    let (fx, fy) = heights.cell_coords(p);
    let fx = fx.clamp(0.0, (heights.width - 1) as f64);
    let fy = fy.clamp(0.0, (heights.height - 1) as f64);
    let x0 = (fx.floor() as usize).min(heights.width - 2);
    let y0 = (fy.floor() as usize).min(heights.height - 2);
    let (tx, ty) = (fx - x0 as f64, fy - y0 as f64);
    let h = |dx: usize, dy: usize| f64::from(*heights.get(x0 + dx, y0 + dy));
    let v = if tx >= ty {
        h(0, 0) + tx * (h(1, 0) - h(0, 0)) + ty * (h(1, 1) - h(1, 0))
    } else {
        h(0, 0) + tx * (h(1, 1) - h(0, 1)) + ty * (h(0, 1) - h(0, 0))
    };
    if v.is_finite() { v } else { 0.0 }
}

/// Ground height, never NaN.
fn ground_at(heights: &Grid<f32>, p: Point) -> f64 {
    if heights.width == 0 || heights.height == 0 {
        return 0.0;
    }
    let h = f64::from(heights.sample(p));
    if h.is_finite() { h } else { 0.0 }
}

/// Even-odd point in ring test.
fn inside(ring: &[Point], p: Point) -> bool {
    let mut odd = false;
    let n = ring.len();
    for i in 0..n {
        let (a, b) = (ring[i], ring[(i + 1) % n]);
        if (a.y > p.y) != (b.y > p.y) && p.x < a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x) {
            odd = !odd;
        }
    }
    odd
}

#[cfg(test)]
mod tests {
    use super::*;
    use contour_map::geometry::{Segment, SubPath};
    use contour_map::symbol::{AreaSymbol, DoubleLine, DoubleMode, LineSymbol};
    use contour_map::{MapObject, Path, Symbol, SymbolCode, SymbolId};

    fn grid(f: impl Fn(Point) -> f64) -> Grid<f32> {
        let mut g = Grid::new(Point::new(-30.0, -30.0), 1.0, 61, 61, 0.0f32);
        for y in 0..g.height {
            for x in 0..g.width {
                let h = f(g.position(x, y));
                g.set(x, y, h as f32);
            }
        }
        g
    }

    fn path(points: &[(f64, f64)], closed: bool) -> Path {
        let mut sp = SubPath::new(Point::new(points[0].0, points[0].1));
        for &(x, y) in &points[1..] {
            sp.segments.push(Segment::Line(Point::new(x, y)));
        }
        sp.closed = closed;
        Path { subpaths: vec![sp] }
    }

    /// A 1:1000 map (1 mm is 1 m) with a 2 m wide stairway from `a` to `b`,
    /// and optionally a building.
    fn map(a: (f64, f64), b: (f64, f64), building: Option<&[(f64, f64)]>) -> Map {
        let mut m = map_of(&[], building);
        m.objects.insert(
            0,
            MapObject {
                symbol: SymbolId(0),
                geometry: Geometry::Path(path(&[a, b], false)),
                angle: 0.0,
            },
        );
        m
    }

    /// Several stairways and optionally a building.
    type Flight = ((f64, f64), (f64, f64));

    fn map_of(stairs: &[Flight], building: Option<&[(f64, f64)]>) -> Map {
        let stair_symbol = LineSymbol {
            double: Some(DoubleLine {
                mode: DoubleMode::Continuous,
                width: 2.0,
                fill: None,
                left: None,
                right: None,
                dash_length: 0.0,
                gap: 0.0,
            }),
            ..LineSymbol::default()
        };
        let symbol = |major, kind| Symbol {
            code: SymbolCode::new(major, 0),
            name: String::new(),
            hidden: false,
            kind,
        };
        let mut objects: Vec<MapObject> = stairs
            .iter()
            .map(|&(a, b)| MapObject {
                symbol: SymbolId(0),
                geometry: Geometry::Path(path(&[a, b], false)),
                angle: 0.0,
            })
            .collect();
        if let Some(outline) = building {
            objects.push(MapObject {
                symbol: SymbolId(1),
                geometry: Geometry::Path(path(outline, true)),
                angle: 0.0,
            });
        }
        Map {
            scale: 1000.0,
            colors: Vec::new(),
            symbols: vec![
                symbol(532, SymbolKind::Line(Box::new(stair_symbol))),
                symbol(521, SymbolKind::Area(AreaSymbol::default())),
            ],
            objects,
        }
    }

    const SPRINT: MapStandard = MapStandard::Issprom2019;

    fn find(m: &Map, g: &Grid<f32>) -> Vec<Stairway> {
        find_stairways(m, g, SPRINT, &Sizes::DEFAULT)
    }

    #[test]
    fn the_higher_end_is_the_top_whichever_way_it_was_drawn() {
        // Ground rising north, 0.1 m per metre.
        let g = grid(|p| p.y * 0.1);
        for (a, b) in [((0.0, 0.0), (0.0, 1.0)), ((0.0, 1.0), (0.0, 0.0))] {
            let s = &find(&map(a, b, None), &g)[0];
            assert_eq!(s.clue, StairClue::Contours);
            assert_eq!(s.top, Point::new(0.0, 1.0));
            assert!((s.width - 2.0).abs() < 1e-9);
            // 1 m of run fits 3.3 treads of 0.30 m: 0.57 m up, centred on
            // the ground at the middle (0.05 m).
            assert!((s.rise() - 0.17 / 0.30).abs() < 1e-6, "rise {}", s.rise());
            assert!(((s.bottom_height + s.top_height) / 2.0 - 0.05).abs() < 1e-4);
        }
        // A long flight on a slope steeper than the steps keeps the slope,
        // and the rise is capped at one interval when the ground is flat.
        let steep = grid(|p| p.y * 0.8);
        let s = &find(&map((0.0, 0.0), (0.0, 4.0), None), &steep)[0];
        assert!((s.rise() - 3.2).abs() < 1e-3);
        let flat = grid(|_| 2.0);
        let s = &find(&map((0.0, 0.0), (0.0, 8.0), None), &flat)[0];
        assert!((s.rise() - 1.0).abs() < 1e-9);
    }

    #[test]
    fn on_flat_ground_steps_climb_into_a_building() {
        let g = grid(|_| 3.0);
        let house: &[(f64, f64)] = &[(-5.0, 4.0), (5.0, 4.0), (5.0, 10.0), (-5.0, 10.0)];
        for (a, b) in [((0.0, 1.0), (0.0, 3.5)), ((0.0, 3.5), (0.0, 1.0))] {
            let s = &find(&map(a, b, Some(house)), &g)[0];
            assert_eq!(s.clue, StairClue::Building);
            assert_eq!(s.top, Point::new(0.0, 3.5));
        }
        // Nothing to go by: drawn from the bottom, and marked as a guess.
        let s = &find(&map((0.0, 3.5), (0.0, 1.0), None), &g)[0];
        assert_eq!(s.clue, StairClue::Guessed);
        assert_eq!(s.bottom, Point::new(0.0, 3.5));
        // Forest maps have no stairways.
        let none = find_stairways(
            &map(a0(), b0(), None),
            &g,
            MapStandard::Isom2017,
            &Sizes::DEFAULT,
        );
        assert!(none.is_empty());
    }

    #[test]
    fn a_guessed_flight_carries_on_from_the_one_it_meets() {
        let g = grid(|_| 3.0);
        let house: &[(f64, f64)] = &[(-5.0, 4.0), (5.0, 4.0), (5.0, 10.0), (-5.0, 10.0)];
        // Steps up north into the house, and a second flight meeting their
        // foot from the west at a landing, drawn towards the landing.
        let m = map_of(
            &[((0.0, 1.0), (0.0, 3.5)), ((-3.5, 0.3), (-0.8, 0.3))],
            Some(house),
        );
        let stairs = find(&m, &g);
        let (up, side) = (&stairs[0], &stairs[1]);
        assert_eq!(up.clue, StairClue::Building);
        assert_eq!(side.clue, StairClue::Continues);
        // Down from the landing at the first flight's foot.
        assert_eq!(side.top, Point::new(-0.8, 0.3));
        assert!((side.top_height - up.bottom_height).abs() < 1e-9);
        assert!(side.rise() > 0.5);
        // Side by side flights aren't joined.
        let m = map_of(
            &[((0.0, 1.0), (0.0, 3.5)), ((-1.2, 1.0), (-1.2, 3.0))],
            Some(house),
        );
        let stairs = find(&m, &g);
        assert_eq!(stairs[1].clue, StairClue::Guessed);
    }

    fn a0() -> (f64, f64) {
        (0.0, 0.0)
    }
    fn b0() -> (f64, f64) {
        (0.0, 3.0)
    }

    #[test]
    fn flip_and_rise_can_be_corrected() {
        let g = grid(|_| 0.0);
        let mut s = find(&map(a0(), b0(), None), &g)[0].clone();
        let before = s.clone();
        s.flip();
        assert_eq!(s.top, before.bottom);
        assert!((s.rise() - before.rise()).abs() < 1e-12);
        s.set_rise(2.0);
        assert!((s.rise() - 2.0).abs() < 1e-12);
        assert!((s.top_height + s.bottom_height).abs() < 1e-12);
    }

    #[test]
    fn levelling_works_on_the_diagonal() {
        let mut g = grid(|p| 5.0 - p.x * 0.02);
        let stairs = find(&map((0.3, 0.2), (2.66, 2.5), None), &g);
        level_stairways(&mut g, &stairs);
        let s = &stairs[0];
        // Exact in the middle of the flight; towards the ends the grid
        // rounds off the corner between ramp and landing by a few
        // centimetres.
        for (t, close) in [(0.25, 0.05), (0.5, 1e-3), (0.75, 0.05)] {
            let h = f64::from(g.sample(s.bottom.lerp(s.top, t)));
            assert!((h - (s.bottom_height + s.rise() * t)).abs() < close);
        }
        let (b, t) = (g.sample(s.bottom), g.sample(s.top));
        assert!(
            (f64::from(b) - s.bottom_height).abs() < 0.1
                && (f64::from(t) - s.top_height).abs() < 0.1,
            "{b} {t} {s:?}"
        );
    }

    #[test]
    fn levelling_puts_the_climb_in_the_ground() {
        let mut g = grid(|_| 5.0);
        let stairs = find(&map(a0(), b0(), None), &g);
        let s = &stairs[0];
        assert!((s.rise() - 1.0).abs() < 1e-9);
        level_stairways(&mut g, &stairs);
        let at = |x: f64, y: f64| f64::from(g.sample(Point::new(x, y)));
        // Feet follow the ramp all the way up, across the whole width.
        for i in 0..=10 {
            let t = f64::from(i) / 10.0;
            let want = 4.5 + t;
            for x in [-0.9, 0.0, 0.9] {
                assert!(
                    (at(x, 3.0 * t) - want).abs() < 1e-4,
                    "at {t}: {}",
                    at(x, 3.0 * t)
                );
            }
        }
        // Landings, then back to the solved ground well away.
        assert!((at(0.0, 3.8) - 5.5).abs() < 1e-4);
        assert!((at(0.0, -0.8) - 4.5).abs() < 1e-4);
        assert_eq!(at(0.0, 12.0), 5.0);
        assert_eq!(at(10.0, 1.5), 5.0);
        // Gentle in between.
        let between = at(0.0, 6.0);
        assert!(between > 5.0 && between < 5.5);
    }

    #[test]
    fn steps_have_treads_risers_and_sides() {
        let g = grid(|_| 0.0);
        let stairs = find(&map(a0(), b0(), None), &g);
        let s = &stairs[0];
        let mesh = stairs_mesh(&stairs, &Sizes::DEFAULT);
        assert!(mesh.is_valid());
        // 1 m at 0.17 m a step is 6 steps of four quads, plus the back.
        let steps = s.steps(0.17);
        assert_eq!(steps, 6);
        assert_eq!(mesh.triangle_count(), (steps * 4 + 1) * 2);
        let (lo, hi) = mesh.bounds().unwrap();
        assert!((hi[1] - 0.5).abs() < 1e-5, "top {}", hi[1]);
        assert!((lo[1] - (-0.5 - SINK_M as f32)).abs() < 1e-5);
        // Footprint: x within the width, world z from 0 down to -3 (north).
        assert!(lo[0] >= -1.0 - 1e-5 && hi[0] <= 1.0 + 1e-5);
        assert!(lo[2] >= -3.0 - 1e-5 && hi[2] <= 1e-5);
        // Treads face up, risers face down the flight (south, +z in the
        // world), sides face out, the back faces up the flight.
        let n = &mesh.normals;
        let count = |want: [f32; 3]| {
            n.iter()
                .filter(|v| (0..3).all(|i| (v[i] - want[i]).abs() < 1e-4))
                .count()
                / 4
        };
        assert_eq!(count([0.0, 1.0, 0.0]), steps);
        assert_eq!(count([0.0, 0.0, 1.0]), steps);
        assert_eq!(count([0.0, 0.0, -1.0]), 1);
        assert_eq!(count([1.0, 0.0, 0.0]), steps);
        assert_eq!(count([-1.0, 0.0, 0.0]), steps);
        // Every tread sits on or above the ramp the runner walks on.
        for (p, n) in mesh.positions.iter().zip(n) {
            if n[1] > 0.99 {
                let north = -f64::from(p[2]);
                assert!(f64::from(p[1]) >= -0.5 + north / 3.0 - 1e-5);
            }
        }
    }

    fn lines_map(lines: &[&[(f64, f64)]]) -> Map {
        let mut m = map_of(&[], None);
        for pts in lines {
            m.objects.push(MapObject {
                symbol: SymbolId(0),
                geometry: Geometry::Path(path(pts, false)),
                angle: 0.0,
            });
        }
        m
    }

    #[test]
    fn a_bent_stairway_is_a_flight_per_straight_piece() {
        let g = grid(|_| 0.0);
        // An L: three metres north, then four east.
        let bent = find(&lines_map(&[&[(0.0, 0.0), (0.0, 3.0), (4.0, 3.0)]]), &g);
        assert_eq!(bent.len(), 2);
        assert!(bent.iter().all(|s| s.object == 0));
        let mut runs: Vec<f64> = bent.iter().map(Stairway::run).collect();
        runs.sort_by(f64::total_cmp);
        assert!((runs[0] - 3.0).abs() < 1e-9 && (runs[1] - 4.0).abs() < 1e-9);
        // Wobble within 30 cm is one straight flight from end to end.
        let wobbly = find(
            &lines_map(&[&[(0.0, 0.0), (0.1, 2.0), (-0.1, 4.0), (0.0, 6.0)]]),
            &g,
        );
        assert_eq!(wobbly.len(), 1);
        assert!((wobbly[0].run() - 6.0).abs() < 1e-9);
        // A quarter circle drawn with many points stays a few flights.
        let arc: Vec<(f64, f64)> = (0..=40)
            .map(|i| {
                let a = f64::from(i) / 40.0 * std::f64::consts::FRAC_PI_2;
                (6.0 * a.cos(), 6.0 * a.sin())
            })
            .collect();
        let curved = find(&lines_map(&[&arc]), &g);
        assert!((2..=8).contains(&curved.len()), "{}", curved.len());
        // Specks too short to climb are left out; the long piece stays.
        let speck = find(&lines_map(&[&[(0.0, 0.0), (0.0, 0.1)]]), &g);
        assert!(speck.is_empty());
    }

    #[test]
    fn an_area_stairway_runs_along_its_long_axis() {
        let g = grid(|_| 0.0);
        let mut m = lines_map(&[]);
        m.symbols[0].kind = SymbolKind::Area(AreaSymbol::default());
        // A 6 m by 2 m rectangle turned 30 degrees.
        let (s, c) = 30f64.to_radians().sin_cos();
        let corner = |x: f64, y: f64| (x * c - y * s + 5.0, x * s + y * c + 2.0);
        let ring = [
            corner(0.0, 0.0),
            corner(6.0, 0.0),
            corner(6.0, 2.0),
            corner(0.0, 2.0),
        ];
        m.objects.push(MapObject {
            symbol: SymbolId(0),
            geometry: Geometry::Path(path(&ring, true)),
            angle: 0.0,
        });
        let stairs = find(&m, &g);
        assert_eq!(stairs.len(), 1);
        let st = &stairs[0];
        assert!((st.run() - 6.0).abs() < 1e-9, "run {}", st.run());
        assert!((st.width - 2.0).abs() < 1e-9, "width {}", st.width);
        let d = st.top - st.bottom;
        assert!((d.y.atan2(d.x).to_degrees().rem_euclid(180.0) - 30.0).abs() < 1e-6);
        let middle = st.bottom.lerp(st.top, 0.5);
        let want = corner(3.0, 1.0);
        assert!(middle.distance(Point::new(want.0, want.1)) < 1e-9);
    }

    #[test]
    fn short_flights_keep_every_step_above_the_ground() {
        use crate::terrain::terrain_mesh;
        use contour_map::Rect;
        // Short flights, the kind the 1 m grid rounds the ends off.
        for run in [0.4, 0.8, 1.1, 1.5, 2.0] {
            let mut g = grid(|_| 3.0);
            let m = map((0.3, -0.2), (0.3, -0.2 + run), None);
            let stairs = find(&m, &g);
            level_stairways(&mut g, &stairs);
            let mesh = stairs_mesh_on(&stairs, &Sizes::DEFAULT, &g);
            let area = Rect {
                min: g.position(0, 0),
                max: g.position(g.width - 1, g.height - 1),
            };
            let terrain = terrain_mesh(&g, area, 100_000);
            let st = &stairs[0];
            let n = st.steps(0.17);
            let tread = st.run() / n as f64;
            for i in 0..n {
                let mid = st.bottom.lerp(st.top, (i as f64 + 0.5) * tread / st.run());
                let seen = mesh.top_at(mid).unwrap() - terrain.top_at(mid).unwrap();
                assert!(seen >= 0.02, "run {run}: tread {i} of {n} shows {seen}");
                let front = st.bottom.lerp(st.top, (i as f64 * tread - 0.03) / st.run());
                let on = st.bottom.lerp(st.top, (i as f64 * tread + 0.03) / st.run());
                let riser = mesh.top_at(on).unwrap() - terrain.top_at(front).unwrap();
                assert!(riser >= 0.07, "run {run}: riser {i} of {n} shows {riser}");
            }
        }
    }

    #[test]
    fn on_stairs_finds_the_flights() {
        let mut g = grid(|_| 0.0);
        let world = level_and_build(&map(a0(), b0(), None), &mut g, SPRINT);
        assert_eq!(world.flights.len(), 1);
        // On the flight (2 m wide, 3 m long, from (0, 0) to (0, 3)).
        assert!(world.on_stairs(Point::new(0.0, 1.5), 0.0));
        assert!(world.on_stairs(Point::new(0.9, 0.1), 0.0));
        // Beside it, and past the ends, only with a margin.
        assert!(!world.on_stairs(Point::new(1.2, 1.5), 0.0));
        assert!(world.on_stairs(Point::new(1.2, 1.5), 0.3));
        assert!(!world.on_stairs(Point::new(0.0, 3.5), 0.3));
        assert!(!world.on_stairs(Point::new(10.0, 10.0), 0.3));
        // No flights, never on stairs.
        assert!(!World::default().on_stairs(Point::new(0.0, 1.5), 5.0));
    }

    #[test]
    fn level_and_build_fills_the_stairs() {
        let mut g = grid(|_| 0.0);
        let m = map(a0(), b0(), None);
        let world = level_and_build(&m, &mut g, SPRINT);
        assert!(!world.stairs.is_empty());
        assert!(world.stairs.is_valid());
        assert!(g.sample(Point::new(0.0, 3.0)) > 0.4);
        // No stairways, nothing changes.
        let mut flat = grid(|_| 1.0);
        let before = flat.clone();
        let world = level_and_build(&Map::default(), &mut flat, SPRINT);
        assert!(world.stairs.is_empty());
        assert_eq!(flat, before);
    }
}
