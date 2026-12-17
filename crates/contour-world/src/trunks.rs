//! Collision with forest trunks, with no Bevy in it.
//!
//! A bush map like Puit de Laven has hundreds of thousands of trees, far
//! too many to push into [`contour_terrain::Obstacles`] as capsules. A
//! [`TrunkIndex`] keeps only the trunked kinds (conifers, broadleaves, young
//! trees and fruit trees; undergrowth and vines are not solid) as flat
//! `x, y, radius` records sorted into a uniform grid, and answers the same
//! question as [`contour_terrain::Obstacles::move_runner`]: where does a
//! runner end up moving a circle from here to there, stopping at trunks and
//! sliding round them.
//!
//! Build it once the forest is final (after [`Forest::remove_near`], if that
//! is used): the index is a copy and does not follow later changes.
//!
//! Ground coordinates, as everywhere outside the meshes: east, north, in
//! metres. An instance at world position `(x, h, z)` stands at ground
//! `(x, -z)`.

use contour_map::Point;

use crate::vegetation::{Forest, ForestKind};

/// Width of a grid cell in metres, unless the forest is so big that the
/// grid would be huge (see [`MAX_CELLS`]).
const CELL_M: f64 = 2.0;
/// Most grid cells before the cells are made wider. A cell is four bytes.
const MAX_CELLS: usize = 4_000_000;
/// How far a runner stops short of a trunk, in metres, so that it is left
/// clear of the trunk instead of exactly touching it.
const SKIN: f64 = 1e-4;
/// How many times a move may bend round trunks before it stops.
const PASSES: usize = 4;

/// One trunk: its centre on the ground and its radius, in metres.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Trunk {
    x: f32,
    y: f32,
    r: f32,
}

/// Every solid trunk of a forest in a uniform grid.
#[derive(Clone, Debug, Default)]
pub struct TrunkIndex {
    /// South-west corner of the grid.
    origin: Point,
    cell_m: f64,
    cols: usize,
    rows: usize,
    /// `starts[c]..starts[c + 1]` is the range of `trunks` in cell `c`
    /// (row by row from the south-west). One longer than the cell count, or
    /// empty for an empty index.
    starts: Vec<u32>,
    trunks: Vec<Trunk>,
    /// The widest trunk, so a query knows how far to look.
    max_radius: f32,
}

impl TrunkIndex {
    /// Indexes the trunked kinds of `forest`.
    pub fn build(forest: &Forest) -> TrunkIndex {
        let mut all: Vec<Trunk> = Vec::new();
        for chunk in &forest.chunks {
            for kind in ForestKind::ALL.into_iter().filter(|k| k.is_trunk()) {
                for i in chunk.get(kind) {
                    let r = kind.trunk_radius(i.scale);
                    if r > 0.0 {
                        all.push(Trunk {
                            x: i.position[0],
                            y: -i.position[2],
                            r,
                        });
                    }
                }
            }
        }
        TrunkIndex::from_trunks(all)
    }

    /// Indexes circles given as ground `(east, north, radius)`. For tests
    /// and tools that have no [`Forest`].
    pub fn from_circles(circles: &[(f64, f64, f64)]) -> TrunkIndex {
        let all = circles
            .iter()
            .filter(|c| c.2 > 0.0)
            .map(|&(x, y, r)| Trunk {
                x: x as f32,
                y: y as f32,
                r: r as f32,
            })
            .collect();
        TrunkIndex::from_trunks(all)
    }

    fn from_trunks(all: Vec<Trunk>) -> TrunkIndex {
        if all.is_empty() {
            return TrunkIndex::default();
        }
        let (mut lo, mut hi) = ([f32::INFINITY; 2], [f32::NEG_INFINITY; 2]);
        let mut max_radius = 0.0f32;
        for t in &all {
            lo = [lo[0].min(t.x), lo[1].min(t.y)];
            hi = [hi[0].max(t.x), hi[1].max(t.y)];
            max_radius = max_radius.max(t.r);
        }
        let origin = Point::new(f64::from(lo[0]), f64::from(lo[1]));
        let (w, h) = (f64::from(hi[0] - lo[0]), f64::from(hi[1] - lo[1]));
        let mut cell_m = CELL_M;
        let size = |cell_m: f64| {
            (
                (w / cell_m).floor() as usize + 1,
                (h / cell_m).floor() as usize + 1,
            )
        };
        let (mut cols, mut rows) = size(cell_m);
        while cols * rows > MAX_CELLS {
            cell_m *= 2.0;
            (cols, rows) = size(cell_m);
        }

        let cell_of = |t: &Trunk| {
            let cx = (((f64::from(t.x) - origin.x) / cell_m) as usize).min(cols - 1);
            let cy = (((f64::from(t.y) - origin.y) / cell_m) as usize).min(rows - 1);
            cy * cols + cx
        };
        // Counting sort into cells.
        let mut starts = vec![0u32; cols * rows + 1];
        for t in &all {
            starts[cell_of(t) + 1] += 1;
        }
        for c in 0..cols * rows {
            starts[c + 1] += starts[c];
        }
        let mut next = starts.clone();
        let mut trunks = vec![
            Trunk {
                x: 0.0,
                y: 0.0,
                r: 0.0
            };
            all.len()
        ];
        for t in &all {
            let c = cell_of(t);
            trunks[next[c] as usize] = *t;
            next[c] += 1;
        }
        TrunkIndex {
            origin,
            cell_m,
            cols,
            rows,
            starts,
            trunks,
            max_radius,
        }
    }

    /// How many trunks are indexed.
    pub fn len(&self) -> usize {
        self.trunks.len()
    }

    pub fn is_empty(&self) -> bool {
        self.trunks.is_empty()
    }

    /// Heap memory used by the index, in bytes.
    pub fn memory_bytes(&self) -> usize {
        self.trunks.len() * size_of::<Trunk>() + self.starts.len() * size_of::<u32>()
    }

    /// Calls `f` with every trunk whose grid cell touches `reach` (a box
    /// in ground metres): a superset of the trunks that touch it.
    fn for_each_near(&self, min: Point, max: Point, mut f: impl FnMut(&Trunk)) {
        if self.trunks.is_empty() {
            return;
        }
        let cell = |v: f64, o: f64, n: usize| {
            let c = ((v - o) / self.cell_m).floor();
            if c < 0.0 { 0 } else { (c as usize).min(n - 1) }
        };
        // A box wholly outside the grid has no neighbours.
        let far = Point::new(
            self.origin.x + self.cols as f64 * self.cell_m,
            self.origin.y + self.rows as f64 * self.cell_m,
        );
        if max.x < self.origin.x || max.y < self.origin.y || min.x >= far.x || min.y >= far.y {
            return;
        }
        let (c0, c1) = (
            cell(min.x, self.origin.x, self.cols),
            cell(max.x, self.origin.x, self.cols),
        );
        let (r0, r1) = (
            cell(min.y, self.origin.y, self.rows),
            cell(max.y, self.origin.y, self.rows),
        );
        for row in r0..=r1 {
            // Cells of a row are consecutive, so one range covers them.
            let a = self.starts[row * self.cols + c0] as usize;
            let b = self.starts[row * self.cols + c1 + 1] as usize;
            self.trunks[a..b].iter().for_each(&mut f);
        }
    }

    /// Whether a runner circle at `p` of `radius` overlaps a trunk.
    pub fn is_blocked(&self, p: Point, radius: f64) -> bool {
        let reach = radius.max(0.0) + f64::from(self.max_radius);
        let mut hit = false;
        self.for_each_near(
            Point::new(p.x - reach, p.y - reach),
            Point::new(p.x + reach, p.y + reach),
            |t| {
                let rr = radius + f64::from(t.r);
                let (dx, dy) = (p.x - f64::from(t.x), p.y - f64::from(t.y));
                hit |= dx * dx + dy * dy < rr * rr;
            },
        );
        hit
    }

    /// Where a runner circle of `radius` ends up moving from `from` towards
    /// `to`: it stops at the first trunk in the way and slides along it with
    /// what is left of the move, bending round further trunks. A runner that
    /// already overlaps a trunk can still move away from it or along it.
    pub fn move_runner(&self, from: Point, to: Point, radius: f64) -> Point {
        if self.trunks.is_empty() {
            return to;
        }
        let radius = radius.max(0.0);
        let total = to - from;
        let reach = total.length() + radius + f64::from(self.max_radius) + SKIN;
        let mut near: Vec<(Point, f64)> = Vec::new();
        self.for_each_near(
            Point::new(from.x.min(to.x) - reach, from.y.min(to.y) - reach),
            Point::new(from.x.max(to.x) + reach, from.y.max(to.y) + reach),
            |t| {
                near.push((Point::new(f64::from(t.x), f64::from(t.y)), f64::from(t.r)));
            },
        );
        if near.is_empty() {
            return to;
        }

        let mut p = from;
        let mut rest = total;
        let mut normals: Vec<Point> = Vec::with_capacity(PASSES);
        for _ in 0..PASSES {
            let len = rest.length();
            if len < 1e-12 {
                break;
            }
            let mut first: Option<(f64, Point)> = None;
            for &(c, r) in &near {
                if let Some((t, n)) = sweep(p, rest, c, r + radius)
                    && first.is_none_or(|(ft, _)| t < ft)
                {
                    first = Some((t, n));
                }
            }
            let Some((t, n)) = first else {
                return p + rest;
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
        p
    }
}

/// Earliest contact of a point moving from `p` by `d` (t in 0..=1) with the
/// circle at `c` of radius `r`, and the outward normal there. A point that
/// already touches or is inside the circle has a contact at t = 0 when
/// moving inwards and none otherwise.
fn sweep(p: Point, d: Point, c: Point, r: f64) -> Option<(f64, Point)> {
    let m = p - c;
    let dd = dot(d, d);
    let mm = dot(m, m) - r * r;
    if mm <= 0.0 {
        let dist = m.length();
        let n = if dist > 1e-12 {
            m * (1.0 / dist)
        } else {
            d * (-1.0 / dd.sqrt())
        };
        return (dot(d, n) < -1e-12 * dd.sqrt()).then_some((0.0, n));
    }
    let md = dot(m, d);
    if md >= 0.0 {
        return None;
    }
    let disc = md * md - dd * mm;
    if disc < 0.0 {
        return None;
    }
    let t = (-md - disc.sqrt()) / dd;
    if !(0.0..=1.0).contains(&t) {
        return None;
    }
    let hit = m + d * t;
    let hl = hit.length();
    let n = if hl > 1e-12 {
        hit * (1.0 / hl)
    } else {
        d * (-1.0 / dd.sqrt())
    };
    Some((t, n))
}

fn dot(a: Point, b: Point) -> f64 {
    a.x * b.x + a.y * b.y
}

#[cfg(test)]
mod tests {
    use super::*;

    const R: f64 = 0.3;

    fn p(x: f64, y: f64) -> Point {
        Point::new(x, y)
    }

    #[test]
    fn empty_index_lets_everything_through() {
        let idx = TrunkIndex::default();
        assert!(idx.is_empty());
        assert_eq!(idx.move_runner(p(0.0, 0.0), p(5.0, 5.0), R), p(5.0, 5.0));
        assert!(!idx.is_blocked(p(0.0, 0.0), R));
    }

    #[test]
    fn cannot_walk_through_a_trunk() {
        let idx = TrunkIndex::from_circles(&[(0.0, 5.0, 0.2)]);
        // Straight at the trunk, in steps of any size.
        for step in [0.05, 0.5, 3.0, 20.0] {
            let mut at = p(0.0, 0.0);
            for _ in 0..(40.0 / step) as usize {
                at = idx.move_runner(at, at + p(0.0, step), R);
                assert!(!idx.is_blocked(at, R - 1e-3), "inside the trunk at {at:?}");
            }
            assert!(at.y < 5.0, "went through with step {step}: {at:?}");
            assert!(at.y > 5.0 - 0.2 - R - 0.01, "stopped too early: {at:?}");
        }
    }

    #[test]
    fn a_fast_move_cannot_skip_over_a_thin_trunk() {
        let idx = TrunkIndex::from_circles(&[(3.0, 0.0, 0.03)]);
        let at = idx.move_runner(p(0.0, 0.0), p(10.0, 0.0), R);
        assert!(at.x < 3.0, "{at:?}");
    }

    #[test]
    fn slides_round_a_trunk() {
        let idx = TrunkIndex::from_circles(&[(0.0, 5.0, 0.2)]);
        // Heading a bit to the right of the trunk's centre: the runner
        // keeps going north past it instead of stopping dead.
        let mut at = p(0.1, 0.0);
        for _ in 0..200 {
            at = idx.move_runner(at, at + p(0.0, 0.1), R);
        }
        assert!(at.y > 9.0, "stuck behind the trunk: {at:?}");
        assert!(at.x > 0.1, "pushed sideways round it: {at:?}");
        // Moving diagonally into the trunk slides along it.
        let near = p(0.0, 5.0 - 0.2 - R - 0.001);
        let after = idx.move_runner(near, near + p(1.0, 1.0), R);
        assert!(after.x > near.x + 0.1, "no slide: {after:?}");
        assert!(!idx.is_blocked(after, R - 1e-3));
    }

    #[test]
    fn starting_inside_a_trunk_you_can_move_away() {
        let idx = TrunkIndex::from_circles(&[(0.0, 0.0, 0.3)]);
        let start = p(0.1, 0.0);
        assert!(idx.is_blocked(start, R));
        let out = idx.move_runner(start, p(2.0, 0.0), R);
        assert_eq!(out, p(2.0, 0.0));
        // And moving further in does nothing.
        let stay = idx.move_runner(start, p(0.0, 0.0), R);
        assert!((stay - start).length() < 1e-9, "{stay:?}");
    }

    /// Trunks every 1.2 m on a square grid leave gaps of 1.2 m between
    /// their middles: 0.6 m wide for a 0.3 m radius runner minus the trunk
    /// radius. A runner aimed at a gap gets through; one aimed at a trunk
    /// slides to one side of it and gets through as well.
    #[test]
    fn a_thicket_is_passable_where_there_are_gaps() {
        let mut circles = Vec::new();
        for i in -20..=20 {
            for j in 5..=40 {
                circles.push((f64::from(i) * 1.2, f64::from(j) * 1.2, 0.1));
            }
        }
        let idx = TrunkIndex::from_circles(&circles);
        // Aimed at the middle of a gap (x = 0.6).
        let mut at = p(0.6, 0.0);
        for _ in 0..1000 {
            at = idx.move_runner(at, at + p(0.0, 0.05), R);
        }
        assert!(at.y > 45.0, "stopped in the gap at {at:?}");
        // Aimed straight at a trunk (x = 0): slides off and carries on,
        // though it needs the rest of the way to find a gap.
        let mut at = p(0.0, 0.0);
        for _ in 0..1000 {
            at = idx.move_runner(at, at + p(0.02, 0.05), R);
        }
        assert!(at.y > 20.0, "never got through: {at:?}");
        assert!(!idx.is_blocked(at, R - 1e-3));
    }

    /// Trunks closer than the runner is wide stop it.
    #[test]
    fn a_gap_narrower_than_the_runner_is_closed() {
        // 0.5 m between the trunk surfaces, 0.6 m wide runner.
        let idx = TrunkIndex::from_circles(&[(-0.35, 5.0, 0.1), (0.35, 5.0, 0.1)]);
        let mut at = p(0.0, 0.0);
        for _ in 0..200 {
            at = idx.move_runner(at, at + p(0.0, 0.1), R);
        }
        assert!(at.y < 5.0, "squeezed through a closed gap: {at:?}");
    }

    #[test]
    fn works_far_from_the_origin_and_with_negative_coordinates() {
        let idx = TrunkIndex::from_circles(&[(-1200.0, -3400.5, 0.2), (800.0, 90.0, 0.2)]);
        let at = idx.move_runner(p(-1200.0, -3410.0), p(-1200.0, -3390.0), R);
        assert!(at.y < -3400.5, "{at:?}");
        let free = idx.move_runner(p(-5000.0, 0.0), p(-4999.0, 0.0), R);
        assert_eq!(free, p(-4999.0, 0.0));
    }

    #[test]
    fn only_trunked_kinds_are_indexed() {
        use crate::build::Instance;
        use crate::vegetation::Chunk;
        let at = |x: f32, y: f32| Instance {
            position: [x, 0.0, -y],
            scale: 10.0,
            rotation_y: 0.0,
        };
        let mut chunk = Chunk::default();
        chunk.instances[ForestKind::Conifer.index()].push(at(1.0, 2.0));
        chunk.instances[ForestKind::Undergrowth.index()].push(at(3.0, 4.0));
        chunk.instances[ForestKind::Vine.index()].push(at(5.0, 6.0));
        chunk.instances[ForestKind::FruitTree.index()].push(at(7.0, 8.0));
        let forest = Forest {
            chunk_m: 64.0,
            chunks: vec![chunk],
            ..Forest::default()
        };
        let idx = TrunkIndex::build(&forest);
        assert_eq!(idx.len(), 2);
        // The conifer stands at ground (1, 2), not (1, -2).
        assert!(idx.is_blocked(p(1.0, 2.0), 0.0));
        assert!(!idx.is_blocked(p(1.0, -2.0), 0.0));
        assert!(!idx.is_blocked(p(3.0, 4.0), 0.0));
        assert!(idx.is_blocked(p(7.0, 8.0), 0.0));
    }

    /// Puit de Laven has about 650 000 instances, roughly one in three a
    /// trunk, over a few hundred hectares. A step must cost microseconds,
    /// since the game takes one per frame and tests run unoptimised too.
    #[test]
    fn queries_are_fast_at_puit_de_laven_density() {
        let mut state = 0x9E3779B97F4A7C15u64;
        let mut rnd = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 11) as f64 / (1u64 << 53) as f64
        };
        // 220 000 trunks in 1 km x 1 km: 0.22 per square metre, about twice
        // as dense as a dark green area gets.
        let circles: Vec<(f64, f64, f64)> = (0..220_000)
            .map(|_| (rnd() * 1000.0, rnd() * 1000.0, 0.05 + rnd() * 0.3))
            .collect();
        let started = std::time::Instant::now();
        let idx = TrunkIndex::from_circles(&circles);
        let build = started.elapsed();

        let steps = 20_000;
        let started = std::time::Instant::now();
        let mut at = p(500.0, 500.0);
        let mut heading = 0.0f64;
        for _ in 0..steps {
            heading += (rnd() - 0.5) * 0.4;
            let d = p(heading.sin(), heading.cos()) * 0.06;
            let next = idx.move_runner(at, at + d, R);
            at = if (0.0..1000.0).contains(&next.x) && (0.0..1000.0).contains(&next.y) {
                next
            } else {
                p(500.0, 500.0)
            };
        }
        let per_step = started.elapsed() / steps;
        eprintln!(
            "{} trunks: built in {build:?}, {} KB, {per_step:?} per step",
            idx.len(),
            idx.memory_bytes() / 1024
        );
        // Very generous: even unoptimised this is a few microseconds.
        assert!(
            per_step < std::time::Duration::from_micros(200),
            "{per_step:?} per step"
        );
    }
}
