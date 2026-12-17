//! A made-up town for the land beyond a sprint map's edge, so the world
//! looks like it goes on: streets, houses, flats, a few parks, trees.
//!
//! It is all invented, never drawn from the map, and deterministic: the same
//! map and seed give the same town. Two things come from the map (see
//! [`crate::town_map`]): which way its buildings and streets run near the
//! edge, which the street grid follows, and where its own roads and paths
//! meet the edge, which carry on outward as streets.
//!
//! # The plan
//!
//! * A ring road runs round the height grid, [`RING_OUTER_M`] wide in all
//!   (a pavement, a road, a pavement), so nothing in the town touches or
//!   hides the map's edge. Buildings keep [`BUILD_CLEAR_M`] from the grid.
//! * A street grid, turned to the map's own direction, with blocks of about
//!   60 to 120 m. Every fifth street or so is a main street, wider and tree
//!   lined. Streets stop at the ring road.
//! * Each block is one of: houses (a ring of lots, 1 to 2 storeys, pitched
//!   or flat roofs, front fences and hedges), flats (3 to 5 storeys, as a
//!   perimeter or as slabs; more likely further out), a school or shop
//!   (a big low box and a car park), or a park (lawn, paths, trees).
//!
//! # Cost
//!
//! Everything is merged into one mesh per 128 m chunk and layer, with a
//! colour per vertex. Detail falls with distance from the map's edge:
//!
//! * within [`TownConfig::detail_m`]: windows, front fences and hedges,
//!   rooftop boxes, garden and street trees (trees come out as
//!   [`crate::Forest`] instances, so the game bakes and hides them like the
//!   rest);
//! * out to [`TownConfig::building_m`]: every building, roofs and all;
//! * beyond: a block is four bars, roughly the houses' height.
//!
//! The layers ([`TownLayer`]) have view distances so the game can hide
//! chunks far from the camera, like the forest.
//!
//! Nothing here has collision. The runner stays inside the map.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use contour_map::{Map, Point, Rect};

use crate::build::Instance;
use crate::forest_mesh::ColoredMesh;
use crate::mesh::to_world;
use crate::surroundings::{Surface, lattice_hash, splitmix, srgb_to_linear, unit};
use crate::town_map::{Exit, read_layout};
use crate::vegetation::ForestKind;

/// Buildings, fences and trees keep this far from the height grid, in
/// metres.
pub const BUILD_CLEAR_M: f64 = 15.0;
/// The ring road's pavement, road and pavement run from the grid out to
/// this far.
pub const RING_OUTER_M: f64 = 11.6;
const RING_WALK_IN: (f64, f64) = (0.6, 2.4);
const RING_ROAD: (f64, f64) = (2.4, 9.6);
const RING_WALK_OUT: (f64, f64) = (9.6, RING_OUTER_M);
/// Pavements are drawn on streets this close to the map or nearer, in
/// metres; further out a street is one grey strip.
const WALK_M: f64 = 380.0;
/// Chunks of buildings and roads are hidden beyond this far from the
/// camera, in metres (the haze is thick by 900).
pub const TOWN_VIEW_M: f32 = 1100.0;
/// Chunks of detail (windows, fences) are hidden beyond this.
pub const DETAIL_VIEW_M: f32 = 320.0;

/// What a piece of the town is, for hiding by distance.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum TownLayer {
    /// Streets, paths, car parks and lawns.
    Roads,
    /// Walls and roofs.
    Buildings,
    /// Windows, fences, hedges and rooftop boxes. Small, so hidden sooner.
    Detail,
}

impl TownLayer {
    /// The distance from the camera beyond which the game hides a chunk of
    /// this layer, in metres.
    pub fn view_m(self) -> f32 {
        match self {
            TownLayer::Roads | TownLayer::Buildings => TOWN_VIEW_M,
            TownLayer::Detail => DETAIL_VIEW_M,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TownConfig {
    pub seed: u64,
    /// How far beyond the height grid the town goes, in metres.
    pub reach_m: f64,
    /// How far beyond the grid trees go, in metres.
    pub tree_reach_m: f64,
    /// Chunks are this big, in metres.
    pub chunk_m: f64,
    /// Windows, fences and the like are made out to this far, in metres.
    pub detail_m: f64,
    /// Every building is made out to this far; beyond it blocks are bars.
    pub building_m: f64,
}

impl TownConfig {
    pub fn new(seed: u64, reach_m: f64, tree_reach_m: f64) -> Self {
        TownConfig {
            seed,
            reach_m,
            tree_reach_m,
            chunk_m: 128.0,
            detail_m: 200.0,
            building_m: 620.0,
        }
    }
}

/// One layer of one chunk, as a single mesh.
#[derive(Clone, Debug, PartialEq)]
pub struct TownPiece {
    /// Chunk column and row: the chunk covers ground east and north from
    /// `x * chunk_m`, `y * chunk_m`.
    pub x: i32,
    pub y: i32,
    pub layer: TownLayer,
    /// Box around the mesh in world coordinates, for culling.
    pub min: [f32; 3],
    pub max: [f32; 3],
    /// Vertex colours are linear RGBA.
    pub mesh: ColoredMesh,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TownStats {
    /// Which way the streets run, in degrees counter-clockwise from east.
    pub angle_deg: f64,
    /// How firmly the map's own lines agree on that direction, 0 to 1.
    pub agreement: f64,
    /// Roads and paths of the map that carry on outward.
    pub exits: usize,
    pub blocks: usize,
    pub house_blocks: usize,
    pub flat_blocks: usize,
    pub civic_blocks: usize,
    pub parks: usize,
    /// Buildings, counting each box (wings and rooftop boxes too) once.
    pub buildings: usize,
    /// Tall ones (eaves 8 m or more up, so 3 or more storeys).
    pub tall: usize,
    /// Length of streets and paths in metres.
    pub street_m: f64,
    pub trees: usize,
    pub pieces: usize,
    pub vertices: usize,
    pub triangles: usize,
    /// Triangles by layer.
    pub layer_triangles: [usize; 3],
    pub time: Duration,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Town {
    pub pieces: Vec<TownPiece>,
    /// Street, garden and park trees, standing at height 0 for the caller
    /// to put on the ground.
    pub trees: Vec<(ForestKind, Instance)>,
    pub stats: TownStats,
}

// --- small tools ---------------------------------------------------------------

fn dot(a: Point, b: Point) -> f64 {
    a.x * b.x + a.y * b.y
}

fn perp(a: Point) -> Point {
    Point::new(-a.y, a.x)
}

fn seg_distance(p: Point, a: Point, b: Point) -> f64 {
    let d = b - a;
    let len2 = dot(d, d);
    let t = if len2 > 0.0 {
        (dot(p - a, d) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    p.distance(a + d * t)
}

/// The part of the segment `a` to `b`, as `t` from 0 to 1, inside `r`.
fn clip_segment(a: Point, b: Point, r: &Rect) -> Option<(f64, f64)> {
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    let d = b - a;
    for (p, q) in [
        (-d.x, a.x - r.min.x),
        (d.x, r.max.x - a.x),
        (-d.y, a.y - r.min.y),
        (d.y, r.max.y - a.y),
    ] {
        if p == 0.0 {
            if q < 0.0 {
                return None;
            }
        } else {
            let t = q / p;
            if p < 0.0 {
                if t > t1 {
                    return None;
                }
                t0 = t0.max(t);
            } else {
                if t < t0 {
                    return None;
                }
                t1 = t1.min(t);
            }
        }
    }
    (t1 > t0).then_some((t0, t1))
}

/// A small random stream.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Rng(splitmix(seed))
    }

    fn next(&mut self) -> f64 {
        self.0 = splitmix(self.0);
        unit(self.0)
    }

    fn range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.next()
    }

    fn chance(&mut self, p: f64) -> bool {
        self.next() < p
    }

    fn pick<T: Copy>(&mut self, xs: &[T]) -> T {
        xs[((self.next() * xs.len() as f64) as usize).min(xs.len() - 1)]
    }
}

/// Colours, sRGB 0 to 255.
type Rgb = [f64; 3];

const ASPHALT: Rgb = [66.0, 68.0, 72.0];
const PAVEMENT: Rgb = [172.0, 170.0, 162.0];
const FAR_STREET: Rgb = [104.0, 105.0, 106.0];
const PATH: Rgb = [178.0, 174.0, 166.0];
const CAR_PARK: Rgb = [86.0, 88.0, 90.0];
const LAWN: Rgb = [104.0, 150.0, 66.0];
const WINDOW: Rgb = [48.0, 62.0, 80.0];
const HEDGE: Rgb = [52.0, 98.0, 44.0];
const FENCE: Rgb = [226.0, 222.0, 212.0];
const FENCE_WOOD: Rgb = [128.0, 96.0, 62.0];
const LOW_WALL: Rgb = [150.0, 90.0, 70.0];
const HOUSE_WALLS: &[Rgb] = &[
    [158.0, 84.0, 62.0],
    [172.0, 100.0, 72.0],
    [140.0, 76.0, 58.0],
    [120.0, 68.0, 54.0],
    [224.0, 214.0, 190.0],
    [212.0, 200.0, 168.0],
    [205.0, 210.0, 200.0],
    [232.0, 228.0, 220.0],
    [214.0, 190.0, 160.0],
    [170.0, 176.0, 180.0],
];
const HOUSE_ROOFS: &[Rgb] = &[
    [150.0, 70.0, 48.0],
    [160.0, 80.0, 56.0],
    [70.0, 74.0, 82.0],
    [88.0, 64.0, 56.0],
    [112.0, 114.0, 118.0],
    [60.0, 66.0, 70.0],
];
const FLAT_WALLS: &[Rgb] = &[
    [150.0, 82.0, 64.0],
    [128.0, 74.0, 60.0],
    [176.0, 150.0, 110.0],
    [226.0, 222.0, 214.0],
    [196.0, 198.0, 194.0],
    [150.0, 152.0, 150.0],
    [170.0, 168.0, 162.0],
    [210.0, 200.0, 180.0],
];
const FLAT_ROOFS: &[Rgb] = &[
    [96.0, 96.0, 100.0],
    [130.0, 128.0, 124.0],
    [170.0, 170.0, 168.0],
];
const CIVIC_WALLS: &[Rgb] = &[
    [200.0, 196.0, 188.0],
    [165.0, 170.0, 175.0],
    [140.0, 76.0, 58.0],
    [230.0, 228.0, 222.0],
];

fn col(rgb: Rgb, shade: f64) -> [f32; 4] {
    [
        srgb_to_linear(rgb[0] * shade),
        srgb_to_linear(rgb[1] * shade),
        srgb_to_linear(rgb[2] * shade),
        1.0,
    ]
}

type V3 = [f32; 3];

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn dot3(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn unit3(v: V3) -> Option<V3> {
    let l = dot3(v, v).sqrt();
    (l > 1e-6).then(|| [v[0] / l, v[1] / l, v[2] / l])
}

/// A flat triangle, turned to face away from `inside`.
fn push_tri(m: &mut ColoredMesh, p: [V3; 3], colour: [f32; 4], inside: V3) {
    let Some(mut n) = unit3(cross(sub(p[1], p[0]), sub(p[2], p[0]))) else {
        return;
    };
    let centre = [
        (p[0][0] + p[1][0] + p[2][0]) / 3.0,
        (p[0][1] + p[1][1] + p[2][1]) / 3.0,
        (p[0][2] + p[1][2] + p[2][2]) / 3.0,
    ];
    let flip = dot3(n, sub(centre, inside)) < 0.0;
    if flip {
        n = [-n[0], -n[1], -n[2]];
    }
    let first = m.positions.len() as u32;
    let order = if flip { [0, 2, 1] } else { [0, 1, 2] };
    for i in order {
        m.positions.push(p[i]);
        m.normals.push(n);
        m.colors.push(colour);
    }
    m.indices.extend_from_slice(&[first, first + 1, first + 2]);
}

/// A flat quad (corners in order round it), turned to face away from
/// `inside`.
fn push_quad(m: &mut ColoredMesh, p: [V3; 4], colour: [f32; 4], inside: V3) {
    let n = cross(sub(p[2], p[0]), sub(p[3], p[1]));
    let Some(mut n) = unit3(n) else {
        return;
    };
    let centre = [
        (p[0][0] + p[1][0] + p[2][0] + p[3][0]) / 4.0,
        (p[0][1] + p[1][1] + p[2][1] + p[3][1]) / 4.0,
        (p[0][2] + p[1][2] + p[2][2] + p[3][2]) / 4.0,
    ];
    let flip = dot3(n, sub(centre, inside)) < 0.0;
    if flip {
        n = [-n[0], -n[1], -n[2]];
    }
    let first = m.positions.len() as u32;
    let order = if flip { [0, 3, 2, 1] } else { [0, 1, 2, 3] };
    for i in order {
        m.positions.push(p[i]);
        m.normals.push(n);
        m.colors.push(colour);
    }
    m.indices
        .extend_from_slice(&[first, first + 1, first + 2, first, first + 2, first + 3]);
}

/// A grid of points, `rows` by columns, as flat-lit triangles facing up.
fn push_grid(m: &mut ColoredMesh, rows: &[Vec<V3>], colour: [f32; 4]) {
    let (r, c) = (rows.len(), rows.first().map_or(0, Vec::len));
    if r < 2 || c < 2 || rows.iter().any(|row| row.len() != c) {
        return;
    }
    // Which way round the first cell winds decides for all of them.
    let probe = cross(sub(rows[1][0], rows[0][0]), sub(rows[1][1], rows[0][0]));
    let up_wound = probe[1] >= 0.0;
    let first = m.positions.len() as u32;
    for row in rows {
        for p in row {
            m.positions.push(*p);
            m.normals.push([0.0, 1.0, 0.0]);
            m.colors.push(colour);
        }
    }
    let at = |i: usize, j: usize| first + (i * c + j) as u32;
    for i in 0..r - 1 {
        for j in 0..c - 1 {
            let (a, b, cc, d) = (at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1));
            if up_wound {
                m.indices.extend_from_slice(&[a, b, cc, a, cc, d]);
            } else {
                m.indices.extend_from_slice(&[a, cc, b, a, d, cc]);
            }
        }
    }
}

/// Meshes by chunk and layer.
struct Sink {
    chunk_m: f64,
    parts: BTreeMap<(i32, i32, TownLayer), ColoredMesh>,
}

impl Sink {
    fn mesh(&mut self, at: Point, layer: TownLayer) -> &mut ColoredMesh {
        let key = (
            (at.y / self.chunk_m).floor() as i32,
            (at.x / self.chunk_m).floor() as i32,
            layer,
        );
        self.parts.entry(key).or_default()
    }
}

/// Ground metres to and from the town's own axes: `u` along the direction
/// of the streets, `v` at right angles.
#[derive(Clone, Copy)]
struct Frame {
    o: Point,
    eu: Point,
    ev: Point,
}

impl Frame {
    fn new(o: Point, angle: f64) -> Self {
        let (s, c) = angle.sin_cos();
        Frame {
            o,
            eu: Point::new(c, s),
            ev: Point::new(-s, c),
        }
    }

    fn at(&self, u: f64, v: f64) -> Point {
        self.o + self.eu * u + self.ev * v
    }

    fn uv(&self, p: Point) -> (f64, f64) {
        let d = p - self.o;
        (dot(d, self.eu), dot(d, self.ev))
    }
}

/// One street running across the grid.
#[derive(Clone, Copy, Debug)]
struct Line {
    pos: f64,
    /// Half the width of the road.
    half: f64,
    /// Width of each pavement.
    walk: f64,
    main: bool,
    trees: bool,
}

impl Line {
    /// Distance from the middle to the edge of the pavement.
    fn reach(&self) -> f64 {
        self.half + self.walk
    }
}

/// Streets across the grid from `lo` to `hi`: wider and tree lined every
/// fifth or so, and 72 to 128 m apart.
fn make_lines(seed: u64, lo: f64, hi: f64) -> Vec<Line> {
    let mut rng = Rng::new(seed);
    let mut pos = lo - rng.range(20.0, 100.0);
    let mut lines = Vec::new();
    while pos < hi + 130.0 {
        let main = rng.chance(0.2);
        lines.push(if main {
            Line {
                pos,
                half: 5.0,
                walk: 2.4,
                main,
                trees: true,
            }
        } else {
            Line {
                pos,
                half: 3.4,
                walk: 2.0,
                main,
                trees: rng.chance(0.45),
            }
        });
        pos += rng.range(72.0, 128.0);
    }
    lines
}

/// Whether `w` lies in a crossing street (or just by it).
fn near_cross(cross: &[Line], w: f64, margin: f64) -> bool {
    let i = cross.partition_point(|l| l.pos < w);
    [i.checked_sub(1), Some(i)]
        .into_iter()
        .flatten()
        .filter_map(|k| cross.get(k))
        .any(|l| (l.pos - w).abs() < l.reach() + margin)
}

/// A strip of a road or path: where it goes and how it is drawn.
#[derive(Clone, Copy, PartialEq)]
enum Surfacing {
    /// A street with pavements.
    Street,
    /// A paved path.
    Path,
}

/// A stretch of road or path kept clear of buildings.
#[derive(Clone, Copy)]
struct Corridor {
    a: Point,
    b: Point,
    half: f64,
}

#[derive(Clone, Copy)]
enum Roof {
    Flat,
    /// Ridge along the box's own long axis, rising this far.
    Gable(f64),
    Hip(f64),
}

/// A box with a roof, for walls, bars, hedges and rooftop boxes.
#[derive(Clone, Copy)]
struct Box3 {
    c: Point,
    /// Unit vector along the ridge.
    ax: Point,
    /// Half the length along `ax`, and half the width across it.
    hl: f64,
    hw: f64,
    /// Height of the eaves above the highest ground under the box.
    wall_h: f64,
    roof: Roof,
    wall: [f32; 4],
    top: [f32; 4],
    /// Stands on this height instead of the ground (rooftop boxes).
    base: Option<f64>,
    /// Storeys of windows to draw, and how tall a storey is.
    windows: u32,
    storey: f64,
    /// A lift or stair box on a flat roof.
    roof_box: bool,
}

struct Ctx<'a> {
    surface: &'a Surface<'a>,
    cfg: &'a TownConfig,
    spacing_at: &'a dyn Fn(f64) -> f64,
    frame: Frame,
    /// No buildings inside this.
    nobuild: Rect,
    corridors: Vec<Corridor>,
    sink: Sink,
    trees: Vec<(ForestKind, Instance)>,
    stats: TownStats,
}

/// Builds the town beyond a sprint map's edge.
///
/// `surface` is the made-up ground the town stands on. `spacing_at` gives
/// the spacing of the ground mesh at a distance from the grid, so roads can
/// float just above a coarse mesh without sinking into it.
pub fn build_town(
    map: &Map,
    surface: &Surface,
    config: &TownConfig,
    spacing_at: &dyn Fn(f64) -> f64,
) -> Town {
    let started = Instant::now();
    let g = surface.ground();
    if g.is_empty() || g.width() <= 0.0 || g.height() <= 0.0 {
        return Town::default();
    }
    let layout = read_layout(map, g);
    let centre = Point::new((g.min.x + g.max.x) / 2.0, (g.min.y + g.max.y) / 2.0);
    let frame = Frame::new(centre, layout.angle);
    let area = g.grown(config.reach_m);

    let mut ctx = Ctx {
        surface,
        cfg: config,
        spacing_at,
        frame,
        nobuild: g.grown(BUILD_CLEAR_M),
        corridors: Vec::new(),
        sink: Sink {
            chunk_m: config.chunk_m.max(32.0),
            parts: BTreeMap::new(),
        },
        trees: Vec::new(),
        stats: TownStats {
            angle_deg: layout.angle.to_degrees(),
            agreement: layout.agreement,
            exits: layout.exits.len(),
            ..TownStats::default()
        },
    };

    // The extent of the area in the town's own axes.
    let (mut ulo, mut uhi, mut vlo, mut vhi) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
    for p in [
        area.min,
        area.max,
        Point::new(area.min.x, area.max.y),
        Point::new(area.max.x, area.min.y),
    ] {
        let (u, v) = frame.uv(p);
        ulo = ulo.min(u);
        uhi = uhi.max(u);
        vlo = vlo.min(v);
        vhi = vhi.max(v);
    }
    let ulines = make_lines(config.seed ^ 0x5e11, ulo, uhi);
    let vlines = make_lines(config.seed ^ 0x5e12, vlo, vhi);

    ctx.ring_road();
    for exit in &layout.exits {
        ctx.exit_road(exit, &ulines, &vlines);
    }
    // Streets: lines of constant u run along v and the other way round.
    for line in &ulines {
        for pair in vlines.windows(2) {
            ctx.street(
                line,
                &vlines,
                (line.pos, pair[0].pos),
                (line.pos, pair[1].pos),
                true,
            );
        }
    }
    for line in &vlines {
        for pair in ulines.windows(2) {
            ctx.street(
                line,
                &ulines,
                (pair[0].pos, line.pos),
                (pair[1].pos, line.pos),
                false,
            );
        }
    }
    for (i, uw) in ulines.windows(2).enumerate() {
        for (j, vw) in vlines.windows(2).enumerate() {
            let (u0, u1) = (uw[0].pos + uw[0].reach(), uw[1].pos - uw[1].reach());
            let (v0, v1) = (vw[0].pos + vw[0].reach(), vw[1].pos - vw[1].reach());
            ctx.block(i as i64, j as i64, (u0, u1), (v0, v1));
        }
    }
    ctx.finish(started)
}

impl Ctx<'_> {
    fn finish(mut self, started: Instant) -> Town {
        let mut pieces = Vec::new();
        for ((y, x, layer), mesh) in std::mem::take(&mut self.sink.parts) {
            let Some((min, max)) = mesh.bounds() else {
                continue;
            };
            self.stats.vertices += mesh.vertex_count();
            self.stats.triangles += mesh.triangle_count();
            self.stats.layer_triangles[layer as usize] += mesh.triangle_count();
            pieces.push(TownPiece {
                x,
                y,
                layer,
                min,
                max,
                mesh,
            });
        }
        self.stats.pieces = pieces.len();
        self.stats.trees = self.trees.len();
        self.stats.time = started.elapsed();
        Town {
            pieces,
            trees: self.trees,
            stats: self.stats,
        }
    }

    // --- places that are taken ------------------------------------------------

    /// Whether `p` is in the clear space round the map or in a road that
    /// leaves it, allowing `margin` metres round whatever stands there.
    fn blocked(&self, p: Point, margin: f64) -> bool {
        self.nobuild.grown(margin).contains(p)
            || self
                .corridors
                .iter()
                .any(|c| seg_distance(p, c.a, c.b) < c.half + 4.0 + margin)
    }

    /// How far a road floats above the ground there, so it doesn't sink into
    /// a coarse mesh between its own vertices.
    fn lift(&self, d: f64) -> f64 {
        0.05 + 0.004 * (self.spacing_at)(d.max(0.0))
    }

    fn surface_pt(&self, p: Point, extra: f64) -> V3 {
        let d = self.surface.distance(p);
        to_world(p, self.surface.height(p) + self.lift(d) + extra)
    }

    // --- roads ------------------------------------------------------------------

    /// Points along `a` to `b`, spaced to the ground mesh there.
    fn along(&self, a: Point, b: Point) -> Vec<f64> {
        let len = a.distance(b);
        let mut ts = vec![0.0];
        let mut t = 0.0;
        while t < len {
            let p = a.lerp(b, t / len);
            let step = (self.spacing_at)(self.surface.distance(p)).clamp(6.0, 16.0);
            t += step;
            if len - t < 2.0 {
                break;
            }
            ts.push(t);
        }
        ts.push(len);
        ts
    }

    /// A strip between two offsets either side of the line `a` to `b`.
    fn strip(&mut self, a: Point, b: Point, offsets: (f64, f64), extra: f64, colour: [f32; 4]) {
        let len = a.distance(b);
        if len < 0.5 {
            return;
        }
        let dir = (b - a) * (1.0 / len);
        let side = perp(dir);
        let ts = self.along(a, b);
        let mut left = Vec::with_capacity(ts.len());
        let mut right = Vec::with_capacity(ts.len());
        for &t in &ts {
            let c = a + dir * t;
            left.push(self.surface_pt(c + side * offsets.0, extra));
            right.push(self.surface_pt(c + side * offsets.1, extra));
        }
        let mid = a.lerp(b, 0.5);
        push_grid(
            self.sink.mesh(mid, TownLayer::Roads),
            &[left, right],
            colour,
        );
    }

    /// A road or path from `a` to `b`, `half` metres either side of the line
    /// and with a pavement `walk` metres wide either side of that.
    fn road(&mut self, a: Point, b: Point, half: f64, walk: f64, shade: f64, kind: Surfacing) {
        let mid = a.lerp(b, 0.5);
        self.stats.street_m += a.distance(b);
        let d = self.surface.distance(mid);
        match kind {
            Surfacing::Path => self.strip(a, b, (-half, half), 0.02, col(PATH, shade)),
            Surfacing::Street if d < WALK_M && walk > 0.0 => {
                self.strip(a, b, (-half - walk, -half), 0.0, col(PAVEMENT, shade));
                self.strip(a, b, (half, half + walk), 0.0, col(PAVEMENT, shade));
                self.strip(a, b, (-half, half), 0.04, col(ASPHALT, shade));
            }
            Surfacing::Street => {
                let w = half + walk * 0.4;
                self.strip(a, b, (-w, w), 0.02, col(FAR_STREET, shade));
            }
        }
    }

    /// The road all the way round the height grid.
    fn ring_road(&mut self) {
        let g = self.surface.ground();
        // A pavement, the road, a pavement: (offsets from the grid, how far
        // it floats above the others, colour).
        let bands: [((f64, f64), f64, Rgb); 3] = [
            (RING_WALK_IN, 0.0, PAVEMENT),
            (RING_ROAD, 0.04, ASPHALT),
            (RING_WALK_OUT, 0.0, PAVEMENT),
        ];
        // The grid's corners, going round counter-clockwise, and which way
        // each points out.
        let corners = [
            (Point::new(g.min.x, g.min.y), (-1.0, -1.0)),
            (Point::new(g.max.x, g.min.y), (1.0, -1.0)),
            (Point::new(g.max.x, g.max.y), (1.0, 1.0)),
            (Point::new(g.min.x, g.max.y), (-1.0, 1.0)),
        ];
        for ((near, far), extra, rgb) in bands {
            // Four trapezoids, mitred at the corners.
            for k in 0..4 {
                let ((p0, (dx0, dy0)), (p1, (dx1, dy1))) = (corners[k], corners[(k + 1) % 4]);
                let at = |p: Point, d: (f64, f64), o: f64| Point::new(p.x + d.0 * o, p.y + d.1 * o);
                let (i0, i1) = (at(p0, (dx0, dy0), near), at(p1, (dx1, dy1), near));
                let (o0, o1) = (at(p0, (dx0, dy0), far), at(p1, (dx1, dy1), far));
                let n = (i0.distance(i1) / 8.0).ceil().max(1.0) as usize;
                let mut inner = Vec::with_capacity(n + 1);
                let mut outer = Vec::with_capacity(n + 1);
                for step in 0..=n {
                    let t = step as f64 / n as f64;
                    inner.push(self.surface_pt(i0.lerp(i1, t), extra));
                    outer.push(self.surface_pt(o0.lerp(o1, t), extra));
                }
                let mid = i0.lerp(i1, 0.5);
                push_grid(
                    self.sink.mesh(mid, TownLayer::Roads),
                    &[inner, outer],
                    col(rgb, 1.0),
                );
            }
        }
        self.stats.street_m += 2.0 * (g.width() + g.height());
    }

    /// A road or path of the map carried on outward until it meets a street
    /// of the grid.
    fn exit_road(&mut self, exit: &Exit, ulines: &[Line], vlines: &[Line]) {
        const MIN_M: f64 = 24.0;
        const MAX_M: f64 = 320.0;
        let f = self.frame;
        let mut end = MAX_M;
        // Where the ray from the edge first meets a street, past the ring.
        for (lines, axis, o) in [
            (ulines, f.eu, dot(exit.at - f.o, f.eu)),
            (vlines, f.ev, dot(exit.at - f.o, f.ev)),
        ] {
            let along = dot(exit.out, axis);
            if along.abs() < 1e-6 {
                continue;
            }
            for l in lines {
                let t = (l.pos - o) / along;
                // Stop at the near pavement edge of the street.
                let t = t - l.reach() / along.abs();
                if t >= MIN_M && t < end {
                    end = t;
                }
            }
        }
        let a = exit.at + exit.out * 0.2;
        let b = exit.at + exit.out * end;
        let (half, walk, kind) = if exit.road {
            (exit.width.clamp(5.0, 12.0) / 2.0, 1.8, Surfacing::Street)
        } else {
            (exit.width.clamp(2.0, 4.0) / 2.0, 0.0, Surfacing::Path)
        };
        self.road(a, b, half, walk, 1.0, kind);
        self.corridors.push(Corridor {
            a,
            b,
            half: half + walk,
        });
    }

    /// One stretch of a street between two crossing streets, cut where it
    /// meets the ring road or the edge of the town, with its trees.
    fn street(
        &mut self,
        line: &Line,
        cross: &[Line],
        a_uv: (f64, f64),
        b_uv: (f64, f64),
        along_v: bool,
    ) {
        let f = self.frame;
        let (a, b) = (f.at(a_uv.0, a_uv.1), f.at(b_uv.0, b_uv.1));
        let g = self.surface.ground();
        let area = g.grown(self.cfg.reach_m - 6.0);
        let Some((a0, a1)) = clip_segment(a, b, &area) else {
            return;
        };
        let mut pieces = vec![(a0, a1)];
        if let Some((r0, r1)) = clip_segment(a, b, &g.grown(RING_OUTER_M)) {
            pieces = pieces
                .into_iter()
                .flat_map(|(s, e)| {
                    if r1 <= s || r0 >= e {
                        vec![(s, e)]
                    } else {
                        let mut v = Vec::new();
                        if r0 > s {
                            v.push((s, r0));
                        }
                        if r1 < e {
                            v.push((r1, e));
                        }
                        v
                    }
                })
                .collect();
        }
        let total = a.distance(b);
        for (s, e) in pieces {
            if (e - s) * total < 3.0 {
                continue;
            }
            let (pa, pb) = (a.lerp(b, s), a.lerp(b, e));
            let h = lattice_hash(
                self.cfg.seed ^ 0x57ee,
                (pa.x * 8.0) as i64,
                (pa.y * 8.0) as i64,
            );
            let shade = 0.95 + 0.1 * unit(h);
            self.road(pa, pb, line.half, line.walk, shade, Surfacing::Street);
            if line.trees {
                self.street_trees(line, cross, pa, pb, along_v, h);
            }
        }
    }

    fn street_trees(
        &mut self,
        line: &Line,
        cross: &[Line],
        pa: Point,
        pb: Point,
        along_v: bool,
        h: u64,
    ) {
        let len = pa.distance(pb);
        if len < 12.0 || self.surface.distance(pa.lerp(pb, 0.5)) > self.cfg.tree_reach_m + len / 2.0
        {
            return;
        }
        let dir = (pb - pa) * (1.0 / len);
        let side = perp(dir);
        let spacing = if line.main { 17.0 } else { 23.0 };
        let off = line.half + line.walk * 0.5;
        let mut rng = Rng::new(h);
        let mut t = rng.range(3.0, spacing);
        let mut left = rng.chance(0.5);
        while t < len - 3.0 {
            let c = pa + dir * t;
            let w = {
                let (u, v) = self.frame.uv(c);
                if along_v { v } else { u }
            };
            if !near_cross(cross, w, 3.0) {
                for sign in [1.0, -1.0] {
                    // Main streets have trees either side, the rest on
                    // alternate sides.
                    if !line.main && (sign > 0.0) != left {
                        continue;
                    }
                    let p = c + side * (off * sign);
                    let height = rng.range(7.0, 11.0);
                    let rot = rng.range(0.0, std::f64::consts::TAU);
                    self.add_tree(p, ForestKind::Broadleaf, height, rot);
                }
                left = !left;
            }
            t += spacing * rng.range(0.85, 1.15);
        }
    }

    fn add_tree(&mut self, p: Point, kind: ForestKind, height: f64, rotation: f64) {
        if self.surface.distance(p) > self.cfg.tree_reach_m || self.blocked(p, 1.0) {
            return;
        }
        self.trees.push((
            kind,
            Instance {
                position: to_world(p, 0.0),
                scale: height as f32,
                rotation_y: rotation as f32,
            },
        ));
    }

    // --- buildings ----------------------------------------------------------------

    /// Emits a building: a box and its roof, and its windows if asked.
    fn emit(&mut self, b: &Box3) {
        self.emit_in(b, TownLayer::Buildings);
    }

    /// Emits a box and its roof into `layer`, and its windows if asked.
    /// Only boxes in the buildings layer count as buildings.
    fn emit_in(&mut self, b: &Box3, layer: TownLayer) {
        let surface = self.surface;
        let ay = perp(b.ax);
        let pt = |s: f64, t: f64| b.c + b.ax * s + ay * t;
        // Corners counter-clockwise seen from above.
        let corners = [
            pt(-b.hl, -b.hw),
            pt(b.hl, -b.hw),
            pt(b.hl, b.hw),
            pt(-b.hl, b.hw),
        ];
        let (lo, hi) = match b.base {
            Some(h) => (h, h),
            None => {
                let hs = corners.map(|p| surface.height(p));
                (
                    hs.iter().copied().fold(f64::MAX, f64::min) - 0.4,
                    hs.iter().copied().fold(f64::MIN, f64::max),
                )
            }
        };
        let eave = hi + b.wall_h;
        let rise = match b.roof {
            Roof::Flat => 0.0,
            Roof::Gable(r) | Roof::Hip(r) => r,
        };
        let top = eave + rise;
        let wp = |s: f64, t: f64, h: f64| to_world(pt(s, t), h);
        let inside = wp(0.0, 0.0, (lo + eave) / 2.0);
        let (hl, hw) = (b.hl, b.hw);
        let m = self.sink.mesh(b.c, layer);
        // Walls.
        for i in 0..4 {
            let (p, q) = (corners[i], corners[(i + 1) % 4]);
            push_quad(
                m,
                [
                    to_world(p, lo),
                    to_world(q, lo),
                    to_world(q, eave),
                    to_world(p, eave),
                ],
                b.wall,
                inside,
            );
        }
        // Roof.
        match b.roof {
            Roof::Flat => push_quad(
                m,
                [
                    wp(-hl, -hw, eave),
                    wp(hl, -hw, eave),
                    wp(hl, hw, eave),
                    wp(-hl, hw, eave),
                ],
                b.top,
                inside,
            ),
            Roof::Gable(_) => {
                push_quad(
                    m,
                    [
                        wp(-hl, -hw, eave),
                        wp(hl, -hw, eave),
                        wp(hl, 0.0, top),
                        wp(-hl, 0.0, top),
                    ],
                    b.top,
                    inside,
                );
                push_quad(
                    m,
                    [
                        wp(hl, hw, eave),
                        wp(-hl, hw, eave),
                        wp(-hl, 0.0, top),
                        wp(hl, 0.0, top),
                    ],
                    b.top,
                    inside,
                );
                // The gable ends are wall.
                for s in [-hl, hl] {
                    push_tri(
                        m,
                        [wp(s, -hw, eave), wp(s, hw, eave), wp(s, 0.0, top)],
                        b.wall,
                        inside,
                    );
                }
            }
            Roof::Hip(_) => {
                let r = (hl - hw).max(0.0);
                push_quad(
                    m,
                    [
                        wp(-hl, -hw, eave),
                        wp(hl, -hw, eave),
                        wp(r, 0.0, top),
                        wp(-r, 0.0, top),
                    ],
                    b.top,
                    inside,
                );
                push_quad(
                    m,
                    [
                        wp(hl, hw, eave),
                        wp(-hl, hw, eave),
                        wp(-r, 0.0, top),
                        wp(r, 0.0, top),
                    ],
                    b.top,
                    inside,
                );
                push_tri(
                    m,
                    [wp(hl, -hw, eave), wp(hl, hw, eave), wp(r, 0.0, top)],
                    b.top,
                    inside,
                );
                push_tri(
                    m,
                    [wp(-hl, hw, eave), wp(-hl, -hw, eave), wp(-r, 0.0, top)],
                    b.top,
                    inside,
                );
            }
        }
        if layer == TownLayer::Buildings {
            self.stats.buildings += 1;
            if b.wall_h >= 8.0 {
                self.stats.tall += 1;
            }
        }
        // Windows: a dark band a storey at a time, a hair off the wall.
        if b.windows > 0 {
            let dm = self.sink.mesh(b.c, TownLayer::Detail);
            for i in 0..4 {
                let (p, q) = (corners[i], corners[(i + 1) % 4]);
                let len = p.distance(q);
                if len < 4.0 {
                    continue;
                }
                let dir = (q - p) * (1.0 / len);
                // Counter-clockwise, so outside is to the right.
                let out = Point::new(dir.y, -dir.x) * 0.05;
                let (p, q) = (p + dir * 0.9 + out, q - dir * 0.9 + out);
                for s in 0..b.windows {
                    let z0 = hi + 0.45 + f64::from(s) * b.storey + 0.85;
                    let z1 = z0 + 1.25;
                    if z1 > eave - 0.2 {
                        break;
                    }
                    push_quad(
                        dm,
                        [
                            to_world(p, z0),
                            to_world(q, z0),
                            to_world(q, z1),
                            to_world(p, z1),
                        ],
                        col(WINDOW, 1.0),
                        inside,
                    );
                }
            }
        }
        if b.roof_box {
            let small = Box3 {
                c: b.c + b.ax * (b.hl * 0.25) + ay * (b.hw * 0.2),
                ax: b.ax,
                hl: 1.6,
                hw: 1.4,
                wall_h: 2.5,
                roof: Roof::Flat,
                wall: b.top,
                top: b.top,
                base: Some(eave),
                windows: 0,
                storey: 0.0,
                roof_box: false,
            };
            self.emit_in(&small, TownLayer::Detail);
        }
    }

    /// A low bar of hedge, wall or fence along `a` to `b`.
    fn bar(&mut self, a: Point, b: Point, half: f64, height: f64, wall: Rgb, top: Rgb) {
        let len = a.distance(b);
        if len < 0.5 {
            return;
        }
        let ax = (b - a) * (1.0 / len);
        let bx = Box3 {
            c: a.lerp(b, 0.5),
            ax,
            hl: len / 2.0,
            hw: half,
            wall_h: height,
            roof: Roof::Flat,
            wall: col(wall, 1.0),
            top: col(top, 1.0),
            base: None,
            windows: 0,
            storey: 0.0,
            roof_box: false,
        };
        self.emit_in(&bx, TownLayer::Detail);
    }

    /// A thin fence of palings, which is the same from either side.
    fn fence(&mut self, a: Point, b: Point, height: f64, rgb: Rgb) {
        let len = a.distance(b);
        if len < 0.5 {
            return;
        }
        let n = (len / 6.0).ceil().max(1.0) as usize;
        let colour = col(rgb, 1.0);
        for k in 0..n {
            let p = a.lerp(b, k as f64 / n as f64);
            let q = a.lerp(b, (k + 1) as f64 / n as f64);
            let (hp, hq) = (self.surface.height(p), self.surface.height(q));
            let quad = [
                to_world(p, hp - 0.1),
                to_world(q, hq - 0.1),
                to_world(q, hq + height),
                to_world(p, hp + height),
            ];
            let mid = a.lerp(b, 0.5);
            let m = self.sink.mesh(mid, TownLayer::Detail);
            // Either side: one facing each way.
            let beside = Point::new(-(q - p).y, (q - p).x);
            for sign in [1.0, -1.0] {
                let inside = to_world(p.lerp(q, 0.5) - beside * sign, hp + height / 2.0);
                push_quad(m, quad, colour, inside);
            }
        }
    }

    fn pick_shade(rng: &mut Rng) -> f64 {
        0.92 + 0.16 * rng.next()
    }

    /// Wall and roof colours.
    fn palette(rng: &mut Rng, walls: &[Rgb], roofs: &[Rgb]) -> ([f32; 4], [f32; 4]) {
        let shade = Self::pick_shade(rng);
        (
            col(rng.pick(walls), shade),
            col(rng.pick(roofs), Self::pick_shade(rng)),
        )
    }

    // --- blocks -----------------------------------------------------------------

    /// Fills the block between two pairs of streets, `u` and `v` being the
    /// ranges it covers in the town's own axes.
    fn block(&mut self, i: i64, j: i64, u: (f64, f64), v: (f64, f64)) {
        let (bu, bv) = (u.1 - u.0, v.1 - v.0);
        if bu < 30.0 || bv < 30.0 {
            return;
        }
        let f = self.frame;
        let centre = f.at((u.0 + u.1) / 2.0, (v.0 + v.1) / 2.0);
        let d = self.surface.distance(centre);
        // The ground is a square round the map, so the town is too.
        let g = self.surface.ground();
        let square = (g.min.x - centre.x)
            .max(centre.x - g.max.x)
            .max(g.min.y - centre.y)
            .max(centre.y - g.max.y);
        if square > self.cfg.reach_m - 40.0 {
            return;
        }
        // Whole blocks inside the clear zone have nothing in them.
        if self.nobuild.contains(centre)
            && self.nobuild.contains(f.at(u.0, v.0))
            && self.nobuild.contains(f.at(u.1, v.1))
            && self.nobuild.contains(f.at(u.0, v.1))
            && self.nobuild.contains(f.at(u.1, v.0))
        {
            return;
        }
        let mut rng = Rng::new(lattice_hash(self.cfg.seed ^ 0xb10c, i, j));
        let tier = if d < self.cfg.detail_m {
            0
        } else if d < self.cfg.building_m {
            1
        } else {
            2
        };
        // Flats get likelier and parks and civic buildings stay rare with
        // distance from the map.
        let far = ((d - 150.0) / 650.0).clamp(0.0, 1.0);
        let r = rng.next();
        let p_park = 0.07;
        let p_civic = 0.05;
        let p_flats = 0.07 + 0.38 * far;
        self.stats.blocks += 1;
        // Lawns and car parks are laid whole, so only where nothing of the
        // block is in the clear space round the map.
        let clear = self.block_clear(u, v);
        if r < p_park && bu >= 55.0 && bv >= 55.0 && clear {
            self.stats.parks += 1;
            self.park(&mut rng, u, v, tier);
        } else if r < p_park + p_civic && bu >= 70.0 && bv >= 60.0 && clear {
            self.stats.civic_blocks += 1;
            self.civic(&mut rng, u, v, tier);
        } else if r < p_park + p_civic + p_flats {
            self.stats.flat_blocks += 1;
            self.flats(&mut rng, u, v, tier, far);
        } else {
            self.stats.house_blocks += 1;
            if tier >= 2 {
                self.house_bars(&mut rng, u, v);
            } else {
                self.houses(&mut rng, u, v, tier);
            }
        }
    }

    /// Whether no part of the block is in the clear space round the map.
    fn block_clear(&self, u: (f64, f64), v: (f64, f64)) -> bool {
        let f = self.frame;
        let zone = self.nobuild.grown(2.0);
        let nu = ((u.1 - u.0) / 6.0).ceil().max(1.0) as usize;
        let nv = ((v.1 - v.0) / 6.0).ceil().max(1.0) as usize;
        for a in 0..=nu {
            for b in 0..=nv {
                let p = f.at(
                    u.0 + (u.1 - u.0) * a as f64 / nu as f64,
                    v.0 + (v.1 - v.0) * b as f64 / nv as f64,
                );
                if zone.contains(p) {
                    return false;
                }
            }
        }
        // The zone's corners poking into the block between samples.
        [
            zone.min,
            zone.max,
            Point::new(zone.min.x, zone.max.y),
            Point::new(zone.max.x, zone.min.y),
        ]
        .into_iter()
        .all(|c| {
            let (cu, cv) = f.uv(c);
            !(cu > u.0 && cu < u.1 && cv > v.0 && cv < v.1)
        })
    }

    /// A rectangle in the town's axes as a lawn or paving laid on the
    /// ground.
    fn patch(&mut self, u: (f64, f64), v: (f64, f64), step: f64, extra: f64, colour: [f32; 4]) {
        let f = self.frame;
        let nu = ((u.1 - u.0) / step).ceil().max(1.0) as usize;
        let nv = ((v.1 - v.0) / step).ceil().max(1.0) as usize;
        let mut rows = Vec::with_capacity(nv + 1);
        for b in 0..=nv {
            let vv = v.0 + (v.1 - v.0) * b as f64 / nv as f64;
            let mut row = Vec::with_capacity(nu + 1);
            for a in 0..=nu {
                let uu = u.0 + (u.1 - u.0) * a as f64 / nu as f64;
                row.push(self.surface_pt(f.at(uu, vv), extra));
            }
            rows.push(row);
        }
        let mid = f.at((u.0 + u.1) / 2.0, (v.0 + v.1) / 2.0);
        push_grid(self.sink.mesh(mid, TownLayer::Roads), &rows, colour);
    }

    fn park(&mut self, rng: &mut Rng, u: (f64, f64), v: (f64, f64), tier: u8) {
        let f = self.frame;
        let shade = Self::pick_shade(rng);
        // Lawn, a little in from the pavement.
        self.patch(u, v, 20.0, 0.02, col(LAWN, shade));
        if tier >= 2 {
            return;
        }
        // Paths corner to corner, or one across.
        let corners = [
            (f.at(u.0, v.0), f.at(u.1, v.1)),
            (f.at(u.0, v.1), f.at(u.1, v.0)),
        ];
        let paths = if rng.chance(0.5) { 2 } else { 1 };
        for (a, b) in corners.into_iter().take(paths) {
            self.road(a, b, 1.4, 0.0, 1.0, Surfacing::Path);
        }
        // Trees, in loose groups.
        let n = rng.range(10.0, 26.0) as usize;
        for _ in 0..n {
            let p = f.at(
                rng.range(u.0 + 3.0, u.1 - 3.0),
                rng.range(v.0 + 3.0, v.1 - 3.0),
            );
            let kind = if rng.chance(0.75) {
                ForestKind::Broadleaf
            } else {
                ForestKind::Conifer
            };
            let height = rng.range(7.0, 14.0);
            let rot = rng.range(0.0, std::f64::consts::TAU);
            self.add_tree(p, kind, height, rot);
        }
    }

    /// A big low building with a car park, like a school or a shop.
    fn civic(&mut self, rng: &mut Rng, u: (f64, f64), v: (f64, f64), tier: u8) {
        let f = self.frame;
        let (bu, bv) = (u.1 - u.0, v.1 - v.0);
        let mid = ((u.0 + u.1) / 2.0, (v.0 + v.1) / 2.0);
        // A car park over a part of the block, the building on the rest.
        let split = rng.range(0.4, 0.6);
        let along_u = bu >= bv;
        let (main_range, park_range) = if along_u {
            (
                (u.0 + 4.0, u.0 + bu * split - 2.0),
                (u.0 + bu * split, u.1 - 3.0),
            )
        } else {
            (
                (v.0 + 4.0, v.0 + bv * split - 2.0),
                (v.0 + bv * split, v.1 - 3.0),
            )
        };
        let (pu, pv) = if along_u {
            (park_range, (v.0 + 3.0, v.1 - 3.0))
        } else {
            ((u.0 + 3.0, u.1 - 3.0), park_range)
        };
        if tier < 2 {
            self.patch(pu, pv, 16.0, 0.03, col(CAR_PARK, 1.0));
        }
        let (walls, shade) = (CIVIC_WALLS, Self::pick_shade(rng));
        let wall = col(rng.pick(walls), shade);
        let top = col(rng.pick(FLAT_ROOFS), 1.0);
        let floors = if rng.chance(0.4) { 2.0 } else { 1.0 };
        let (len, wid) = (
            (main_range.1 - main_range.0).min(70.0),
            (if along_u { bv } else { bu } - 20.0).clamp(14.0, 34.0),
        );
        let c = if along_u {
            f.at((main_range.0 + main_range.1) / 2.0, mid.1)
        } else {
            f.at(mid.0, (main_range.0 + main_range.1) / 2.0)
        };
        if self.blocked(c, len / 2.0 + 6.0) {
            return;
        }
        let ax = if along_u { f.eu } else { f.ev };
        let b = Box3 {
            c,
            ax,
            hl: len / 2.0,
            hw: wid / 2.0,
            wall_h: floors * 3.6 + 0.6,
            roof: Roof::Flat,
            wall,
            top,
            base: None,
            windows: if tier == 0 { floors as u32 } else { 0 },
            storey: 3.6,
            roof_box: tier == 0 && rng.chance(0.5),
        };
        self.emit(&b);
        // A second, smaller wing.
        if len > 40.0 && rng.chance(0.6) {
            let wing = Box3 {
                c: c + perp(ax) * (wid / 2.0 + 5.0) - ax * (len * 0.15),
                hl: len * 0.22,
                hw: 6.0,
                wall_h: 3.6,
                windows: if tier == 0 { 1 } else { 0 },
                roof_box: false,
                ..b
            };
            if !self.blocked(wing.c, 12.0) {
                self.emit(&wing);
            }
        }
    }

    /// Lengths that add up to `len`, each about `target` to 1.5 times that.
    fn split(len: f64, target: f64, rng: &mut Rng) -> Vec<f64> {
        let n = ((len / (target * rng.range(0.9, 1.25))).round() as usize).max(1);
        (0..=n).map(|k| len * k as f64 / n as f64).collect()
    }

    /// Houses on lots round the block.
    fn houses(&mut self, rng: &mut Rng, u: (f64, f64), v: (f64, f64), tier: u8) {
        let f = self.frame;
        let (bu, bv) = (u.1 - u.0, v.1 - v.0);
        let terrace = rng.chance(0.2);
        let depth = rng.range(24.0, 32.0).min(bu.min(bv) / 2.0 - 0.5);
        // Sometimes a footpath cuts through the block between two lots.
        let gap = (bu >= 80.0 && rng.chance(0.22)).then(|| rng.range(0.3, 0.7) * bu);
        let gap = gap.filter(|g| {
            let pu = u.0 + g;
            [v.0 - 0.5, (v.0 + v.1) / 2.0, v.1 + 0.5]
                .into_iter()
                .all(|pv| !self.blocked(f.at(pu, pv), 2.0))
        });
        if let Some(g) = gap {
            let pu = u.0 + g;
            self.road(
                f.at(pu, v.0 - 0.5),
                f.at(pu, v.1 + 0.5),
                1.4,
                0.0,
                1.0,
                Surfacing::Path,
            );
        }
        // (frontage origin, along, towards the street, length, gap)
        let rows: [(Point, Point, Point, f64, Option<f64>); 4] = [
            (f.at(u.0, v.0), f.eu, f.ev * -1.0, bu, gap),
            (f.at(u.0, v.1), f.eu, f.ev, bu, gap),
            (
                f.at(u.0, v.0 + depth),
                f.ev,
                f.eu * -1.0,
                bv - 2.0 * depth,
                None,
            ),
            (f.at(u.1, v.0 + depth), f.ev, f.eu, bv - 2.0 * depth, None),
        ];
        for (origin, along, out, len, gap) in rows {
            if len < 8.0 {
                continue;
            }
            let ranges = match gap {
                Some(g) => vec![(0.0, g - 1.8), (g + 1.8, len)],
                None => vec![(0.0, len)],
            };
            for (lo, hi) in ranges {
                if hi - lo < 7.0 {
                    continue;
                }
                if terrace {
                    self.terrace_rows(rng, origin, along, out, (lo, hi), tier);
                    continue;
                }
                let cuts = Self::split(hi - lo, 12.5, rng);
                for w in cuts.windows(2) {
                    let (a, b) = (lo + w[0], lo + w[1]);
                    let mid_front = origin + along * ((a + b) / 2.0);
                    self.house(rng, mid_front, along, out, b - a, depth, tier);
                }
            }
        }
    }

    /// One house on a lot: `mid_front` is the middle of the frontage on the
    /// street, `out` points to the street and `along` runs along it.
    #[allow(clippy::too_many_arguments)]
    fn house(
        &mut self,
        rng: &mut Rng,
        mid_front: Point,
        along: Point,
        out: Point,
        w: f64,
        depth: f64,
        tier: u8,
    ) {
        let setback = rng.range(4.5, 8.0).min(depth * 0.35);
        let dh = rng.range(8.0, 11.5).min(depth - setback - 3.0);
        if dh < 5.0 || w < 6.0 {
            return;
        }
        let wh = (w - 2.0 * rng.range(1.6, 3.2))
            .clamp(6.0, 14.0)
            .min(w - 1.5);
        let shift = rng.range(-1.0, 1.0) * ((w - wh) / 2.0 - 0.8).max(0.0);
        let c = mid_front - out * (setback + dh / 2.0) + along * shift;
        if self.blocked(c, 9.0) {
            return;
        }
        let floors = if rng.chance(0.5) { 2u32 } else { 1u32 };
        let ridge_along = rng.chance(0.55);
        let (ax, hl, hw) = if ridge_along {
            (along, wh / 2.0, dh / 2.0)
        } else {
            (out, dh / 2.0, wh / 2.0)
        };
        let r = rng.next();
        let pitch = rng.range(27.0f64, 38.0).to_radians().tan();
        let rise = (hw * pitch).min(3.4);
        let roof = if r < 0.12 {
            Roof::Flat
        } else if r < 0.35 {
            Roof::Hip(rise)
        } else {
            Roof::Gable(rise)
        };
        let (wall, top) = Self::palette(rng, HOUSE_WALLS, HOUSE_ROOFS);
        let detail = tier == 0;
        let house = Box3 {
            c,
            ax,
            hl,
            hw,
            wall_h: f64::from(floors) * 2.8 + 0.45,
            roof,
            wall,
            top: if matches!(roof, Roof::Flat) {
                col(rng.pick(FLAT_ROOFS), 1.0)
            } else {
                top
            },
            base: None,
            windows: if detail { floors } else { 0 },
            storey: 2.8,
            roof_box: false,
        };
        self.emit(&house);
        let mut back = setback + dh;
        if !detail {
            return;
        }
        // A lower wing at the back, a little narrower, set in from the side
        // so its wall isn't flush with the house's.
        if rng.chance(0.35) && back + 5.0 < depth - 1.0 {
            let ww = rng.range(4.0, 6.0).min(wh - 2.0);
            let wd = rng.range(4.0, 6.0).min(depth - back - 1.5);
            if ww > 2.5 && wd > 2.5 {
                let side =
                    ((wh - ww) / 2.0 - 0.6).max(0.0) * if rng.chance(0.5) { 1.0 } else { -1.0 };
                let wc = c - out * (dh / 2.0 + wd / 2.0 - 1.0) + along * side;
                let wing = Box3 {
                    c: wc,
                    ax: along,
                    hl: ww / 2.0,
                    hw: wd / 2.0,
                    wall_h: 2.8 + 0.45,
                    roof: Roof::Flat,
                    top: col(rng.pick(FLAT_ROOFS), 1.0),
                    windows: 1,
                    roof_box: false,
                    ..house
                };
                self.emit(&wing);
                back += wd - 1.0;
            }
        }
        // Front fence or hedge on the street edge, with a gap for the gate.
        let half = w / 2.0 - 0.1;
        let kind = rng.next();
        if kind < 0.85 {
            let gate = rng.range(-half * 0.6, half * 0.6);
            let gate_w = rng.range(1.2, 3.2);
            for (lo, hi) in [(-half, gate - gate_w / 2.0), (gate + gate_w / 2.0, half)] {
                if hi - lo < 0.8 {
                    continue;
                }
                let (a, b) = (
                    mid_front - out * 0.3 + along * lo,
                    mid_front - out * 0.3 + along * hi,
                );
                if kind < 0.35 {
                    self.bar(a, b, 0.35, 1.0, HEDGE, HEDGE);
                } else if kind < 0.65 {
                    self.fence(a, b, 0.95, FENCE);
                } else if kind < 0.75 {
                    self.fence(a, b, 1.1, FENCE_WOOD);
                } else {
                    self.bar(a, b, 0.14, 0.8, LOW_WALL, LOW_WALL);
                }
            }
        }
        // A garden tree at the back, or at the front corner.
        if rng.chance(0.55) {
            let kind = match rng.next() {
                x if x < 0.5 => (ForestKind::Broadleaf, rng.range(5.0, 9.0)),
                x if x < 0.65 => (ForestKind::Conifer, rng.range(6.0, 10.0)),
                _ => (ForestKind::YoungTree, rng.range(3.0, 5.0)),
            };
            let p = if depth * 0.9 > back + 2.0 {
                mid_front - out * rng.range(back + 1.5, depth * 0.9)
                    + along * rng.range(-w * 0.3, w * 0.3)
            } else {
                mid_front - out * 2.2
                    + along * (w / 2.0 - 1.8) * if rng.chance(0.5) { 1.0 } else { -1.0 }
            };
            let rot = rng.range(0.0, std::f64::consts::TAU);
            self.add_tree(p, kind.0, kind.1, rot);
        }
    }

    /// Rows of terraced houses along a stretch of frontage: long two-storey
    /// boxes with a gable roof along the street, a few metres apart.
    fn terrace_rows(
        &mut self,
        rng: &mut Rng,
        origin: Point,
        along: Point,
        out: Point,
        (lo, hi): (f64, f64),
        tier: u8,
    ) {
        let depth = 9.5;
        let setback = rng.range(3.5, 5.0);
        let (wall, top) = Self::palette(rng, &HOUSE_WALLS[..5], HOUSE_ROOFS);
        let rise = (depth / 2.0 * 0.6f64).min(3.4);
        let mut at = lo;
        while hi - at > 10.0 {
            let len = rng.range(20.0, 38.0).min(hi - at);
            let mid_front = origin + along * (at + len / 2.0);
            let c = mid_front - out * (setback + depth / 2.0);
            if !self.blocked(c, len / 2.0 + 4.0) {
                self.emit(&Box3 {
                    c,
                    ax: along,
                    hl: len / 2.0,
                    hw: depth / 2.0,
                    wall_h: 2.0 * 2.8 + 0.45,
                    roof: Roof::Gable(rise),
                    wall,
                    top,
                    base: None,
                    windows: if tier == 0 { 2 } else { 0 },
                    storey: 2.8,
                    roof_box: false,
                });
                if tier == 0 {
                    let (a, b) = (
                        mid_front - out * 0.3 - along * (len / 2.0),
                        mid_front - out * 0.3 + along * (len / 2.0),
                    );
                    self.bar(a, b, 0.14, 0.8, LOW_WALL, LOW_WALL);
                }
            }
            at += len + rng.range(3.0, 5.0);
        }
    }

    /// Far from the map a block of houses is four rows of boxes with
    /// pitched roofs, in pieces with gaps between.
    fn house_bars(&mut self, rng: &mut Rng, u: (f64, f64), v: (f64, f64)) {
        let f = self.frame;
        let depth = 10.0;
        let rise = (depth / 2.0 * 0.62f64).min(3.4);
        // (a point on the row's line, along, length)
        let rows = [
            (f.at(u.0 + 3.0, v.0 + 6.0), f.eu, u.1 - u.0 - 6.0),
            (f.at(u.0 + 3.0, v.1 - 6.0), f.eu, u.1 - u.0 - 6.0),
            (f.at(u.0 + 6.0, v.0 + 12.0), f.ev, v.1 - v.0 - 24.0),
            (f.at(u.1 - 6.0, v.0 + 12.0), f.ev, v.1 - v.0 - 24.0),
        ];
        for (start, along, len) in rows {
            let mut at = 0.0;
            while len - at > 8.0 {
                let piece = rng.range(16.0, 40.0).min(len - at);
                let c = start + along * (at + piece / 2.0);
                at += piece + rng.range(3.0, 6.0);
                if self.blocked(c, piece / 2.0 + 6.0) {
                    continue;
                }
                let (wall, top) = Self::palette(rng, HOUSE_WALLS, HOUSE_ROOFS);
                let floors = if rng.chance(0.5) { 2.0 } else { 1.0 };
                self.emit(&Box3 {
                    c,
                    ax: along,
                    hl: piece / 2.0,
                    hw: depth / 2.0,
                    wall_h: floors * 2.8 + 0.45,
                    roof: Roof::Gable(rise),
                    wall,
                    top,
                    base: None,
                    windows: 0,
                    storey: 2.8,
                    roof_box: false,
                });
            }
        }
    }

    /// Flats: bars round the block, or slabs across it.
    fn flats(&mut self, rng: &mut Rng, u: (f64, f64), v: (f64, f64), tier: u8, far: f64) {
        let f = self.frame;
        let (bu, bv) = (u.1 - u.0, v.1 - v.0);
        let floors = (3.0 + (rng.next() + far * 0.6) * 2.2)
            .floor()
            .clamp(3.0, 5.0) as u32;
        let storey = 3.0;
        let depth = rng.range(12.0, 15.0).min(bu.min(bv) / 2.0 - 3.0);
        let (wall_rgb, shade) = (FLAT_WALLS, Self::pick_shade(rng));
        let flat_roof = rng.chance(0.75);
        let base_wall = col(rng.pick(wall_rgb), shade);
        let top_flat = col(rng.pick(FLAT_ROOFS), 1.0);
        let roof_col = col(rng.pick(HOUSE_ROOFS), 1.0);
        let mid = ((u.0 + u.1) / 2.0, (v.0 + v.1) / 2.0);
        let mut bars: Vec<(Point, Point, f64, f64)> = Vec::new();
        if rng.chance(0.65) || bu.min(bv) < 70.0 {
            // Round the block, in a few lengths with gaps between.
            let sides = [
                (f.eu, v.0 + 3.0 + depth / 2.0, true, u.0 + 3.0, u.1 - 3.0),
                (f.eu, v.1 - 3.0 - depth / 2.0, true, u.0 + 3.0, u.1 - 3.0),
                (
                    f.ev,
                    u.0 + 3.0 + depth / 2.0,
                    false,
                    v.0 + 3.0 + depth,
                    v.1 - 3.0 - depth,
                ),
                (
                    f.ev,
                    u.1 - 3.0 - depth / 2.0,
                    false,
                    v.0 + 3.0 + depth,
                    v.1 - 3.0 - depth,
                ),
            ];
            for (ax, across, along_u, lo, hi) in sides {
                let mut at = lo;
                while hi - at > 12.0 {
                    let len = rng.range(26.0, 60.0).min(hi - at);
                    let mid_along = at + len / 2.0;
                    let c = if along_u {
                        f.at(mid_along, across)
                    } else {
                        f.at(across, mid_along)
                    };
                    bars.push((c, ax, len / 2.0, depth / 2.0));
                    at += len + rng.range(5.0, 9.0);
                }
            }
        } else {
            // Slabs side by side across the long way.
            let along_u = bu >= bv;
            let (long, short) = if along_u { (bu, bv) } else { (bv, bu) };
            let n = ((short / 38.0).floor() as usize).clamp(1, 3);
            for k in 0..n {
                let across = (k as f64 + 0.5) / n as f64 * short;
                let len = (long - 16.0) * rng.range(0.6, 0.95);
                let off = rng.range(-1.0, 1.0) * (long - 16.0 - len) / 2.0;
                let c = if along_u {
                    f.at(mid.0 + off, v.0 + across)
                } else {
                    f.at(u.0 + across, mid.1 + off)
                };
                bars.push((
                    c,
                    if along_u { f.eu } else { f.ev },
                    len / 2.0,
                    (depth - 1.0) / 2.0,
                ));
            }
        }
        let mut placed = Vec::new();
        for (c, ax, hl, hw) in bars {
            if hl < 4.0 || self.blocked(c, hl + 6.0) {
                continue;
            }
            placed.push((c, ax, hl, hw));
            let storeys = (floors as i64 + if rng.chance(0.3) { -1 } else { 0 }).max(3) as u32;
            let roof = if flat_roof {
                Roof::Flat
            } else if rng.chance(0.5) {
                Roof::Hip((hw * 0.35).min(2.5))
            } else {
                Roof::Gable((hw * 0.35).min(2.5))
            };
            let wall = if rng.chance(0.2) {
                col(rng.pick(wall_rgb), shade)
            } else {
                base_wall
            };
            self.emit(&Box3 {
                c,
                ax,
                hl,
                hw,
                wall_h: f64::from(storeys) * storey + 0.5,
                roof,
                wall,
                top: if flat_roof { top_flat } else { roof_col },
                base: None,
                windows: if tier == 0 { storeys } else { 0 },
                storey,
                roof_box: tier == 0 && flat_roof && rng.chance(0.4),
            });
        }
        // A tree or two on the lawns between the bars.
        if tier == 0 {
            let spots = rng.range(2.0, 6.0) as usize;
            for _ in 0..spots {
                let p = f.at(
                    rng.range(u.0 + 8.0, u.1 - 8.0),
                    rng.range(v.0 + 8.0, v.1 - 8.0),
                );
                let in_a_bar = placed.iter().any(|(c, ax, hl, hw)| {
                    let d = p - *c;
                    dot(d, *ax).abs() < hl + 3.0 && dot(d, perp(*ax)).abs() < hw + 3.0
                });
                if !in_a_bar {
                    let rot = rng.range(0.0, std::f64::consts::TAU);
                    let height = rng.range(6.0, 10.0);
                    self.add_tree(p, ForestKind::Broadleaf, height, rot);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::surroundings::Setting;
    use contour_terrain::Grid;

    fn flat(w: usize, h: usize) -> Grid<f32> {
        let mut g = Grid::new(Point::new(0.0, 0.0), 2.0, w, h, 0.0f32);
        for y in 0..h {
            for x in 0..w {
                g.set(x, y, 2.0 + 0.01 * x as f32);
            }
        }
        g
    }

    fn spacing(d: f64) -> f64 {
        if d < 60.0 {
            2.0
        } else if d < 250.0 {
            8.0
        } else {
            32.0
        }
    }

    fn town_for(map: &Map, grid: &Grid<f32>, reach: f64) -> (Town, TownConfig) {
        let surface = Surface::new(grid, Setting::Open, 11);
        let mut config = TownConfig::new(99, reach, 120.0);
        config.detail_m = 120.0;
        config.building_m = 300.0;
        (build_town(map, &surface, &config, &spacing), config)
    }

    fn all_positions(town: &Town, layers: &[TownLayer]) -> Vec<V3> {
        town.pieces
            .iter()
            .filter(|p| layers.contains(&p.layer))
            .flat_map(|p| p.mesh.positions.iter().copied())
            .collect()
    }

    fn square_map() -> Map {
        Map {
            scale: 1000.0,
            ..Map::default()
        }
    }

    #[test]
    fn the_town_is_deterministic_and_has_everything() {
        let grid = flat(150, 100);
        let (a, _) = town_for(&square_map(), &grid, 500.0);
        let (b, _) = town_for(&square_map(), &grid, 500.0);
        assert_eq!(a.pieces, b.pieces);
        assert_eq!(a.trees, b.trees);
        let s = &a.stats;
        assert!(s.blocks > 20, "{s:?}");
        assert!(s.buildings > 200, "{s:?}");
        assert!(s.house_blocks > 0 && s.flat_blocks > 0, "{s:?}");
        assert!(s.tall > 0, "{s:?}");
        assert!(s.street_m > 5000.0, "{s:?}");
        assert!(s.trees > 100, "{s:?}");
        assert!(a.pieces.iter().any(|p| p.layer == TownLayer::Roads));
        assert!(a.pieces.iter().any(|p| p.layer == TownLayer::Buildings));
        assert!(a.pieces.iter().any(|p| p.layer == TownLayer::Detail));
        // A different seed is a different town.
        let surface = Surface::new(&grid, Setting::Open, 11);
        let mut other = TownConfig::new(100, 500.0, 120.0);
        other.detail_m = 120.0;
        other.building_m = 300.0;
        let c = build_town(&square_map(), &surface, &other, &spacing);
        assert_ne!(a.pieces, c.pieces);
    }

    #[test]
    fn nothing_but_the_ring_road_comes_near_the_edge() {
        let grid = flat(150, 100);
        let surface = Surface::new(&grid, Setting::Open, 11);
        let (town, _) = town_for(&square_map(), &grid, 500.0);
        let ground = surface.ground();
        let outside = |p: &V3| {
            let q = Point::new(f64::from(p[0]), -f64::from(p[2]));
            surface.distance(q)
        };
        // Buildings, fences and windows keep their distance.
        let solid = all_positions(&town, &[TownLayer::Buildings, TownLayer::Detail]);
        assert!(!solid.is_empty());
        let nearest = solid.iter().map(&outside).fold(f64::MAX, f64::min);
        assert!(nearest >= BUILD_CLEAR_M - 0.5, "nearest {nearest}");
        // Roads start at the edge's pavement and never inside the map.
        let flat_things = all_positions(&town, &[TownLayer::Roads]);
        let nearest = flat_things.iter().map(&outside).fold(f64::MAX, f64::min);
        assert!(nearest >= 0.15, "road {nearest} m from the map");
        // The ring road is all the way round: sample points on it.
        for t in [0.1, 0.5, 0.9] {
            for p in [
                Point::new(ground.min.x + t * ground.width(), ground.max.y + 6.0),
                Point::new(ground.min.x + t * ground.width(), ground.min.y - 6.0),
                Point::new(ground.min.x - 6.0, ground.min.y + t * ground.height()),
                Point::new(ground.max.x + 6.0, ground.min.y + t * ground.height()),
            ] {
                let covered = town
                    .pieces
                    .iter()
                    .filter(|c| c.layer == TownLayer::Roads)
                    .any(|c| {
                        c.min[0] <= p.x as f32
                            && c.max[0] >= p.x as f32
                            && c.min[2] <= -p.y as f32
                            && c.max[2] >= -p.y as f32
                    });
                assert!(covered, "no ring road at {p:?}");
            }
        }
    }

    #[test]
    fn faces_point_the_way_their_normals_say() {
        let grid = flat(150, 100);
        let (town, _) = town_for(&square_map(), &grid, 400.0);
        for piece in &town.pieces {
            let m = &piece.mesh;
            assert_eq!(m.positions.len(), m.normals.len());
            assert_eq!(m.positions.len(), m.colors.len());
            for tri in m.indices.as_chunks::<3>().0 {
                let p = [0, 1, 2].map(|k| m.positions[tri[k] as usize]);
                let n = cross(sub(p[1], p[0]), sub(p[2], p[0]));
                let stored = m.normals[tri[0] as usize];
                // Squashed triangles (the ends of a hip roof) have no side.
                if dot3(n, n) < 1e-8 {
                    continue;
                }
                assert!(
                    dot3(n, stored) > 0.0,
                    "{:?} triangle {p:?} winds against its normal {stored:?}",
                    piece.layer
                );
            }
            // Roads and lawns face up.
            if piece.layer == TownLayer::Roads {
                assert!(m.normals.iter().all(|n| n[1] > 0.99));
            }
            assert!(m.indices.iter().all(|&i| (i as usize) < m.positions.len()));
        }
    }

    #[test]
    fn a_house_faces_outwards_on_every_side() {
        let grid = flat(150, 100);
        let surface = Surface::new(&grid, Setting::Open, 11);
        let config = TownConfig::new(1, 300.0, 100.0);
        let mut ctx = Ctx {
            surface: &surface,
            cfg: &config,
            spacing_at: &spacing,
            frame: Frame::new(Point::new(0.0, 0.0), 0.0),
            nobuild: surface.ground().grown(BUILD_CLEAR_M),
            corridors: Vec::new(),
            sink: Sink {
                chunk_m: 1000.0,
                parts: BTreeMap::new(),
            },
            trees: Vec::new(),
            stats: TownStats::default(),
        };
        for roof in [Roof::Flat, Roof::Gable(2.5), Roof::Hip(2.5)] {
            ctx.sink.parts.clear();
            let c = Point::new(400.0, 300.0);
            ctx.emit(&Box3 {
                c,
                ax: Point::new(0.6, 0.8),
                hl: 7.0,
                hw: 4.5,
                wall_h: 6.0,
                roof,
                wall: col(HOUSE_WALLS[0], 1.0),
                top: col(HOUSE_ROOFS[0], 1.0),
                base: None,
                windows: 2,
                storey: 2.8,
                roof_box: false,
            });
            let centre = to_world(c, ctx.surface.height(c) + 3.0);
            for mesh in ctx.sink.parts.values() {
                for tri in mesh.indices.as_chunks::<3>().0 {
                    let p = [0, 1, 2].map(|k| mesh.positions[tri[k] as usize]);
                    let mid = [
                        (p[0][0] + p[1][0] + p[2][0]) / 3.0,
                        (p[0][1] + p[1][1] + p[2][1]) / 3.0,
                        (p[0][2] + p[1][2] + p[2][2]) / 3.0,
                    ];
                    let n = mesh.normals[tri[0] as usize];
                    assert!(dot3(n, sub(mid, centre)) > 0.0, "{mid:?} faces in");
                }
            }
        }
    }

    #[test]
    fn streets_run_the_way_the_maps_buildings_do() {
        use contour_map::symbol::AreaSymbol;
        use contour_map::{
            Geometry, MapObject, Path, Segment, SubPath, Symbol, SymbolCode, SymbolId, SymbolKind,
        };
        let mut map = Map {
            scale: 1000.0,
            symbols: vec![Symbol {
                code: SymbolCode::new(521, 0),
                name: String::new(),
                hidden: false,
                kind: SymbolKind::Area(AreaSymbol::default()),
            }],
            ..Map::default()
        };
        let turn = 20.0f64.to_radians();
        for i in 0..8 {
            let c = Point::new(40.0 + 30.0 * f64::from(i), 80.0);
            let corners = [(-8.0, -5.0), (8.0, -5.0), (8.0, 5.0), (-8.0, 5.0)]
                .map(|(x, y)| Point::new(x, y).rotated(turn) + c);
            let mut sp = SubPath::new(corners[0]);
            for p in &corners[1..] {
                sp.segments.push(Segment::Line(*p));
            }
            sp.closed = true;
            map.objects.push(MapObject {
                symbol: SymbolId(0),
                geometry: Geometry::Path(Path { subpaths: vec![sp] }),
                angle: 0.0,
            });
        }
        let grid = flat(150, 100);
        let (town, _) = town_for(&map, &grid, 400.0);
        assert!(
            (town.stats.angle_deg - 20.0).abs() < 1.0,
            "{:?}",
            town.stats
        );
        // The houses are turned with them: most walls run along 20 degrees
        // (or at right angles to it), none at the grid's own.
        let (mut along, mut other) = (0usize, 0usize);
        for piece in town
            .pieces
            .iter()
            .filter(|p| p.layer == TownLayer::Buildings)
        {
            let m = &piece.mesh;
            for tri in m.indices.as_chunks::<3>().0 {
                let n = m.normals[tri[0] as usize];
                if n[1].abs() > 0.5 {
                    continue;
                }
                // Wall normal as a direction on the ground, mod 90 degrees.
                let a = f64::from(-n[2]).atan2(f64::from(n[0])).to_degrees();
                let off = (a - 20.0).rem_euclid(90.0);
                if !(3.0..=87.0).contains(&off) {
                    along += 1;
                } else {
                    other += 1;
                }
            }
        }
        assert!(along > 20 * other.max(1), "{along} along, {other} not");
        // Turned streets still keep clear of the map's edge.
        let surface = Surface::new(&grid, Setting::Open, 11);
        let nearest = |layers: &[TownLayer]| {
            all_positions(&town, layers)
                .iter()
                .map(|p| surface.distance(Point::new(f64::from(p[0]), -f64::from(p[2]))))
                .fold(f64::MAX, f64::min)
        };
        assert!(nearest(&[TownLayer::Buildings, TownLayer::Detail]) >= BUILD_CLEAR_M - 0.5);
        assert!(nearest(&[TownLayer::Roads]) >= 0.15);
    }

    #[test]
    fn streets_turn_with_the_map_and_its_roads_carry_on() {
        use contour_map::symbol::AreaSymbol;
        use contour_map::{
            Geometry, MapObject, Path, Segment, SubPath, Symbol, SymbolCode, SymbolId, SymbolKind,
        };
        // A street leaving the south edge at x = 150 m.
        let mut map = Map {
            scale: 1000.0,
            symbols: vec![Symbol {
                code: SymbolCode::new(501, 0),
                name: String::new(),
                hidden: false,
                kind: SymbolKind::Area(AreaSymbol::default()),
            }],
            ..Map::default()
        };
        let mut sp = SubPath::new(Point::new(145.0, 40.0));
        for p in [(155.0, 40.0), (155.0, -10.0), (145.0, -10.0)] {
            sp.segments.push(Segment::Line(Point::new(p.0, p.1)));
        }
        sp.closed = true;
        map.objects.push(MapObject {
            symbol: SymbolId(0),
            geometry: Geometry::Path(Path { subpaths: vec![sp] }),
            angle: 0.0,
        });
        let grid = flat(150, 100);
        let (with_exit, _) = town_for(&map, &grid, 500.0);
        assert_eq!(with_exit.stats.exits, 1);
        // Nothing but road stands on the exit.
        let solid = all_positions(&with_exit, &[TownLayer::Buildings, TownLayer::Detail]);
        let in_the_way = solid.iter().any(|p| {
            let (x, y) = (f64::from(p[0]), -f64::from(p[2]));
            (x - 150.0).abs() < 5.0 && y < -2.0 && y > -60.0
        });
        assert!(!in_the_way);
        // And the road is drawn over it.
        let drawn = all_positions(&with_exit, &[TownLayer::Roads])
            .iter()
            .any(|p| {
                (f64::from(p[0]) - 150.0).abs() < 7.0
                    && (20.0..40.0).contains(&f64::from(-p[2]).abs())
            });
        assert!(drawn);
    }

    #[test]
    fn detail_falls_away_with_distance() {
        let grid = flat(150, 100);
        let surface = Surface::new(&grid, Setting::Open, 11);
        let (town, config) = town_for(&square_map(), &grid, 700.0);
        let far = |layer| {
            all_positions(&town, &[layer])
                .iter()
                .map(|p| surface.distance(Point::new(f64::from(p[0]), -f64::from(p[2]))))
                .fold(0.0f64, f64::max)
        };
        // Windows and fences stop near the detail distance (a block can
        // start a little before it and run on past).
        let detail = far(TownLayer::Detail);
        assert!(detail < config.detail_m + 140.0, "detail out to {detail}");
        // Buildings and roads carry on to the reach.
        assert!(far(TownLayer::Buildings) > 550.0);
        assert!(far(TownLayer::Roads) > 600.0);
        // Trees stop at their own reach.
        for (_, t) in &town.trees {
            let d = surface.distance(Point::new(
                f64::from(t.position[0]),
                -f64::from(t.position[2]),
            ));
            assert!(d <= config.tree_reach_m + 1e-3);
        }
    }

    #[test]
    fn it_is_cheap_enough() {
        let grid = flat(270, 170);
        let (town, _) = town_for(&square_map(), &grid, 1200.0);
        let s = &town.stats;
        let surface = Surface::new(&grid, Setting::Open, 11);
        for layer in [TownLayer::Roads, TownLayer::Buildings, TownLayer::Detail] {
            let far = all_positions(&town, &[layer])
                .iter()
                .map(|p| surface.distance(Point::new(f64::from(p[0]), -f64::from(p[2]))))
                .fold(0.0f64, f64::max);
            if layer == TownLayer::Buildings {
                // The town fills the square the ground does, corners too.
                assert!(far > 1250.0, "buildings only out to {far}");
            }
        }
        assert!(s.triangles < 600_000, "{s:?}");
        assert!(s.pieces < 4000, "{s:?}");
        // Meshes fit in 32-bit indices with room to spare.
        assert!(town.pieces.iter().all(|p| p.mesh.vertex_count() < 400_000));
    }
}
