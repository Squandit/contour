//! The land beyond the edge of the map, so the world doesn't stop at a cliff.
//!
//! The runner is held inside the map by the edge wall, but the eye still
//! sees past it. This module makes generated ground out to about 1.2 km
//! (the game's haze is thick by 900 m), and trees on the nearer part of it.
//! It is all made up, never drawn from the map, and it is deterministic:
//! the same map and seed give the same land.
//!
//! # Heights
//!
//! [`Surface`] is one continuous height function. Inside the height grid it
//! is the grid itself. Outside, it starts from the grid's edge heights
//! carried outward (with the edge slope fading out over 20 m, so there is no
//! crease at the seam) and blends into smooth multi-octave Perlin noise
//! around the map's mean level over 150 m or more. The noise is gentle for
//! sprint maps (a few metres) and rolling for bush maps (about a third of
//! the map's own relief).
//!
//! # Mesh
//!
//! Rings of regular grids around the height grid, coarser the further out:
//! the first ring uses the spacing of the map's own terrain mesh (see
//! [`crate::terrain::terrain_lattice_step`]), and each ring after it doubles
//! that, up to 32 m. Every ring is cut into four bands (north, south, west,
//! east) and the bands into tiles of about 256 m for culling.
//!
//! No cracks, by construction:
//!
//! * All grid lines sit on one lattice anchored at the height grid's origin,
//!   and every ring boundary is a multiple of the next ring's spacing.
//! * The first ring's inner edge has exactly the vertices of the map terrain
//!   mesh's edge, at the grid's own heights.
//! * Where a fine ring meets a coarser one, the fine ring's boundary vertices
//!   that the coarse ring doesn't have are put on the straight line between
//!   their coarse neighbours, so the two surfaces share every edge.
//!
//! Ground colours are per vertex, in the style of the game's natural ground
//! (grass and forest floor with patches), fading into the colour of the
//! map's own edge ground when the caller supplies one.
//!
//! # Trees
//!
//! On forest maps the trees come from [`build_forest_with`] on four strips
//! beside the map, as if every metre were white forest, thinned with
//! distance and by clearings (the same clearings that colour the ground
//! lighter). On sprint maps a few trees and groves are scattered by this
//! module. Either way the result is a [`Forest`] (in 128 m chunks), so
//! the game bakes and hides it the same way as the map's forest.
//!
//! # Town
//!
//! Given the map itself ([`build_surroundings_for`]), a sprint map's
//! surroundings are a made-up town instead of open land: streets, buildings
//! and parks (see [`crate::town`]), whose trees replace the scattered ones
//! above and join the same [`Forest`].

use std::collections::BTreeMap;
use std::f64::consts::TAU;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use contour_map::{Map, MapStandard, Point, Rect};
use contour_terrain::Grid;

use crate::build::Instance;
use crate::forest_mesh::ColoredMesh;
use crate::mesh::{normalize_or, to_world};
use crate::town::{Town, TownConfig, build_town};
use crate::vegetation::{Chunk, Forest, ForestConfig, ForestKind, build_forest_with};

/// Gives the colour (sRGB, 0 to 255) of the map's own ground at a point, or
/// `None` where it is not natural ground.
pub type EdgeColour<'a> = &'a (dyn Fn(Point) -> Option<[f32; 3]> + Sync);

/// What the land beyond the map is like.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Setting {
    /// Forest floor, rolling hills, white forest (bush maps).
    Forest,
    /// Lawn and rough grass, gentle ground, a few trees (sprint maps).
    Open,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SurroundingsConfig {
    /// Seeds the heights, colours and trees. See [`seed_for`].
    pub seed: u64,
    pub setting: Setting,
    /// How far beyond the height grid the ground goes, in metres.
    pub reach_m: f64,
    /// How far beyond it trees go, in metres. The game hides trees beyond
    /// 250 m from the camera, so there is no use in much more.
    pub tree_reach_m: f64,
    /// Ground tiles are about this long, in metres.
    pub tile_m: f64,
    /// The coarsest ring spacing in metres.
    pub max_spacing_m: f64,
    /// Worker threads for the ground and the trees, or 0 for one per core.
    pub threads: usize,
}

impl SurroundingsConfig {
    pub fn new(standard: MapStandard, seed: u64) -> Self {
        SurroundingsConfig {
            seed,
            setting: match standard {
                MapStandard::Isom2017 => Setting::Forest,
                MapStandard::Issprom2019 => Setting::Open,
            },
            reach_m: 1200.0,
            tree_reach_m: 260.0,
            tile_m: 256.0,
            max_spacing_m: 32.0,
            threads: 0,
        }
    }
}

/// A seed from the map's name and the shape of its height grid.
pub fn seed_for(name: &str, heights: &Grid<f32>) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    let mut eat = |v: u64| {
        h ^= v;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    };
    for b in name.bytes() {
        eat(u64::from(b));
    }
    eat(heights.width as u64);
    eat(heights.height as u64);
    eat(heights.cell.to_bits());
    splitmix(h)
}

/// One tile of generated ground.
#[derive(Clone, Debug, PartialEq)]
pub struct GroundTile {
    /// Box around the tile in world coordinates, for culling.
    pub min: [f32; 3],
    pub max: [f32; 3],
    /// Vertex colours are linear RGBA.
    pub mesh: ColoredMesh,
}

/// One ring of ground.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RingInfo {
    /// Distance between vertices in metres.
    pub spacing_m: f64,
    /// How far from the height grid the ring ends, in metres (at least).
    pub outer_m: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SurroundingsStats {
    pub rings: Vec<RingInfo>,
    pub tiles: usize,
    pub vertices: usize,
    pub triangles: usize,
    pub trees: usize,
    /// Height of the noise the ground blends into, in metres.
    pub amplitude_m: f64,
    pub ground_time: Duration,
    pub tree_time: Duration,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Surroundings {
    pub ground: Vec<GroundTile>,
    /// Trees, in chunks like the map's forest. `None` when there are none.
    pub forest: Option<Forest>,
    /// Streets and buildings, on sprint maps built with
    /// [`build_surroundings_for`]. The town's trees are in `forest`.
    pub town: Option<Town>,
    pub stats: SurroundingsStats,
}

/// Builds the land around a height grid.
///
/// `lattice_step` is the step the map's terrain mesh took over the grid
/// ([`crate::terrain::terrain_lattice_step`]), so the first ring joins it
/// exactly. `edge_colour` gives the colour (sRGB, 0 to 255) of the map's
/// ground at a point on the grid, or `None` where it is not natural (paving,
/// water, buildings); the nearest 70 m of ground fades from it into the
/// natural colours.
pub fn build_surroundings(
    heights: &Grid<f32>,
    lattice_step: usize,
    config: &SurroundingsConfig,
    edge_colour: EdgeColour,
) -> Surroundings {
    build_surroundings_in(None, heights, lattice_step, config, edge_colour)
}

/// Like [`build_surroundings`], but with the map, so that a sprint map
/// (setting [`Setting::Open`]) gets a town that follows the map's own
/// streets and buildings. Bush maps are the same as without the map.
pub fn build_surroundings_for(
    map: &Map,
    heights: &Grid<f32>,
    lattice_step: usize,
    config: &SurroundingsConfig,
    edge_colour: EdgeColour,
) -> Surroundings {
    build_surroundings_in(Some(map), heights, lattice_step, config, edge_colour)
}

fn build_surroundings_in(
    map: Option<&Map>,
    heights: &Grid<f32>,
    lattice_step: usize,
    config: &SurroundingsConfig,
    edge_colour: EdgeColour,
) -> Surroundings {
    if heights.width < 2 || heights.height < 2 || !heights.cell.is_finite() || heights.cell <= 0.0 {
        return Surroundings::default();
    }
    let surface = Surface::new(heights, config.setting, config.seed);
    let t = Instant::now();
    let spacing = heights.cell * lattice_step.max(1) as f64;
    let plan = Plan::new(&surface, spacing, config);
    let ground = plan.build_ground(&surface, config, edge_colour);
    let mut out = Surroundings {
        stats: SurroundingsStats {
            rings: plan
                .levels
                .iter()
                .map(|l| RingInfo {
                    spacing_m: l.spacing,
                    outer_m: l.reach,
                })
                .collect(),
            tiles: ground.len(),
            vertices: ground.iter().map(|g| g.mesh.vertex_count()).sum(),
            triangles: ground.iter().map(|g| g.mesh.triangle_count()).sum(),
            amplitude_m: surface.amp,
            ground_time: t.elapsed(),
            ..SurroundingsStats::default()
        },
        ground,
        forest: None,
        town: None,
    };

    let t = Instant::now();
    let mut town = match (config.setting, map) {
        (Setting::Open, Some(map)) => {
            let town_config =
                TownConfig::new(config.seed ^ 0x70e4, config.reach_m, config.tree_reach_m);
            Some(build_town(map, &surface, &town_config, &|d| {
                plan.spacing_at(d)
            }))
        }
        _ => None,
    };
    let forest = match (config.setting, town.as_mut()) {
        (Setting::Forest, _) => forest_trees(&surface, config),
        // The town plants its own trees.
        (Setting::Open, Some(town)) => gather(&surface, std::mem::take(&mut town.trees)),
        (Setting::Open, None) => open_trees(&surface, config),
    };
    out.town = town;
    out.stats.tree_time = t.elapsed();
    if forest.total() > 0 {
        out.stats.trees = forest.total();
        out.forest = Some(forest);
    }
    out
}

// --- heights ---------------------------------------------------------------

/// How far, in metres, the map's edge slope carries on outward before it
/// fades out.
const SLOPE_FADE_M: f64 = 20.0;
/// The steepest edge slope that is carried on outward.
const MAX_EDGE_SLOPE: f64 = 0.3;
/// How far in from the edge the slope is measured, in metres.
const SLOPE_PROBE_M: f64 = 6.0;
/// The shortest distance over which the edge heights blend into the noise.
const BLEND_MIN_M: f64 = 150.0;
/// The longest, however far the edge is from the mean level.
const BLEND_MAX_M: f64 = 500.0;

/// The height of the ground everywhere: the grid inside it, made-up land
/// outside.
pub struct Surface<'a> {
    grid: &'a Grid<f32>,
    ground: Rect,
    seed: u64,
    /// The level the far land wanders around: the mean of the grid's edge.
    level: f64,
    /// About the most the noise reaches, in metres.
    amp: f64,
    wavelength: f64,
    octaves: u32,
}

impl<'a> Surface<'a> {
    pub fn new(grid: &'a Grid<f32>, setting: Setting, seed: u64) -> Self {
        let ground = Rect {
            min: grid.origin,
            max: grid.position(grid.width - 1, grid.height - 1),
        };
        let (lo, hi) = grid.min_max();
        let relief = if lo.is_finite() && hi.is_finite() {
            f64::from(hi - lo)
        } else {
            0.0
        };
        let (amp, wavelength, octaves) = match setting {
            Setting::Forest => ((0.35 * relief).clamp(2.0, 40.0), 640.0, 6),
            Setting::Open => ((0.3 * relief).clamp(2.0, 5.0), 420.0, 5),
        };
        let mut sum = 0.0;
        let mut n = 0.0;
        let mut edge = |x: usize, y: usize| {
            let h = *grid.get(x, y);
            if h.is_finite() {
                sum += f64::from(h);
                n += 1.0;
            }
        };
        for x in 0..grid.width {
            edge(x, 0);
            edge(x, grid.height - 1);
        }
        for y in 1..grid.height - 1 {
            edge(0, y);
            edge(grid.width - 1, y);
        }
        let level = if n > 0.0 { sum / n } else { 0.0 };
        Surface {
            grid,
            ground,
            seed,
            level,
            amp,
            wavelength,
            octaves,
        }
    }

    /// The rectangle the height grid covers.
    pub fn ground(&self) -> Rect {
        self.ground
    }

    /// About the most the made-up land rises or falls from its mean level.
    pub fn amplitude(&self) -> f64 {
        self.amp
    }

    /// Distance from `p` to the height grid's rectangle; 0 inside.
    pub fn distance(&self, p: Point) -> f64 {
        let g = &self.ground;
        let dx = (g.min.x - p.x).max(p.x - g.max.x).max(0.0);
        let dy = (g.min.y - p.y).max(p.y - g.max.y).max(0.0);
        dx.hypot(dy)
    }

    fn sample(&self, p: Point) -> f64 {
        let h = f64::from(self.grid.sample(p));
        if h.is_finite() { h } else { self.level }
    }

    /// Height of the ground at `p`, in metres.
    pub fn height(&self, p: Point) -> f64 {
        let g = &self.ground;
        let q = Point::new(p.x.clamp(g.min.x, g.max.x), p.y.clamp(g.min.y, g.max.y));
        let (dx, dy) = (p.x - q.x, p.y - q.y);
        let edge = self.sample(q);
        if dx == 0.0 && dy == 0.0 {
            return edge;
        }
        // The edge carried outward, its slope fading out.
        let fade = |d: f64| SLOPE_FADE_M * (1.0 - (-d / SLOPE_FADE_M).exp());
        let mut carried = edge;
        if dx != 0.0 {
            carried += self.outward_slope(q, dx.signum(), 0.0) * fade(dx.abs());
        }
        if dy != 0.0 {
            carried += self.outward_slope(q, 0.0, dy.signum()) * fade(dy.abs());
        }
        // Then blended into the noise, over longer the further apart the two are.
        let blend = (BLEND_MIN_M + 4.0 * (carried - self.level).abs()).min(BLEND_MAX_M);
        let s = smoothstep(self.distance(p) / blend);
        let far = self.level + self.noise(p);
        carried + (far - carried) * s
    }

    /// Slope at the edge point `q` in the direction pointing out of the map
    /// (`ux`, `uy` is a unit step along an axis), limited.
    fn outward_slope(&self, q: Point, ux: f64, uy: f64) -> f64 {
        let inner = Point::new(q.x - ux * SLOPE_PROBE_M, q.y - uy * SLOPE_PROBE_M);
        ((self.sample(q) - self.sample(inner)) / SLOPE_PROBE_M)
            .clamp(-MAX_EDGE_SLOPE, MAX_EDGE_SLOPE)
    }

    fn noise(&self, p: Point) -> f64 {
        self.amp * fbm(self.seed, p, self.wavelength, self.octaves, 0.45)
    }

    /// 0 to 1: how much a spot is a clearing rather than forest. Slow
    /// patches a few hundred metres across.
    pub fn openness(&self, p: Point) -> f64 {
        smoothstep_between(0.12, 0.50, fbm(self.seed ^ 0x0be4, p, 260.0, 2, 0.5))
    }
}

// --- noise -----------------------------------------------------------------

pub(crate) fn splitmix(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

/// A hash to 0..1.
pub(crate) fn unit(h: u64) -> f64 {
    (h >> 11) as f64 / (1u64 << 53) as f64
}

pub(crate) fn lattice_hash(seed: u64, ix: i64, iy: i64) -> u64 {
    splitmix(
        seed ^ splitmix(
            (ix as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15)
                ^ (iy as u64).wrapping_mul(0xc2b2_ae3d_27d4_eb4f),
        ),
    )
}

fn smoothstep(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn smoothstep_between(lo: f64, hi: f64, v: f64) -> f64 {
    smoothstep((v - lo) / (hi - lo))
}

/// Perlin gradient noise, about -1 to 1, zero on the lattice, with one cell
/// per unit.
fn perlin(seed: u64, x: f64, y: f64) -> f64 {
    let (fx, fy) = (x.floor(), y.floor());
    let (ix, iy) = (fx as i64, fy as i64);
    let (tx, ty) = (x - fx, y - fy);
    let corner = |cx: i64, cy: i64, dx: f64, dy: f64| {
        let a = unit(lattice_hash(seed, cx, cy)) * TAU;
        a.cos() * dx + a.sin() * dy
    };
    let fade = |t: f64| t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let (u, v) = (fade(tx), fade(ty));
    let n00 = corner(ix, iy, tx, ty);
    let n10 = corner(ix + 1, iy, tx - 1.0, ty);
    let n01 = corner(ix, iy + 1, tx, ty - 1.0);
    let n11 = corner(ix + 1, iy + 1, tx - 1.0, ty - 1.0);
    let top = n00 + (n10 - n00) * u;
    let bottom = n01 + (n11 - n01) * u;
    (top + (bottom - top) * v) * std::f64::consts::SQRT_2
}

/// Fractal noise: `octaves` layers of Perlin noise, the first with the given
/// wavelength in metres, each next half as long and `persistence` times as
/// tall. About -1 to 1.
fn fbm(seed: u64, p: Point, wavelength: f64, octaves: u32, persistence: f64) -> f64 {
    let (mut wl, mut amp, mut sum, mut norm) = (wavelength, 1.0, 0.0, 0.0);
    for i in 0..octaves {
        let s = splitmix(seed ^ (u64::from(i) + 1).wrapping_mul(0x9e37_79b9));
        // Each octave is shifted so they don't all line up at the origin.
        let shift = f64::from(i) * 17.31;
        sum += amp * perlin(s, p.x / wl + shift, p.y / wl - shift * 0.73);
        norm += amp;
        amp *= persistence;
        wl *= 0.5;
    }
    if norm > 0.0 { sum / norm } else { 0.0 }
}

// --- colours ---------------------------------------------------------------

/// The ground colours, sRGB 0 to 255, as in the game's natural ground.
const FOREST_FLOOR: [f64; 3] = [88.0, 94.0, 56.0];
const DARK_GREEN: [f64; 3] = [58.0, 86.0, 46.0];
const LAWN: [f64; 3] = [96.0, 140.0, 64.0];
const ROUGH_GRASS: [f64; 3] = [150.0, 150.0, 88.0];
/// How far the map's own edge colour reaches into the surroundings.
const EDGE_FADE_M: f64 = 70.0;

fn mix3(a: [f64; 3], b: [f64; 3], t: f64) -> [f64; 3] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

pub(crate) fn srgb_to_linear(v: f64) -> f32 {
    let c = (v / 255.0).clamp(0.0, 1.0);
    (if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }) as f32
}

/// The colour of the ground at `p`, linear RGBA.
fn ground_colour(
    surface: &Surface,
    setting: Setting,
    p: Point,
    edge_colour: EdgeColour,
) -> [f32; 4] {
    let seed = surface.seed;
    let broad = fbm(seed ^ 0xc010, p, 90.0, 3, 0.5);
    let mid = fbm(seed ^ 0xc0de, p, 28.0, 2, 0.5);
    let mut rgb = match setting {
        Setting::Forest => {
            let mut c = mix3(
                FOREST_FLOOR,
                DARK_GREEN,
                smoothstep_between(0.05, 0.4, broad),
            );
            // Clearings are grassy.
            c = mix3(c, ROUGH_GRASS, surface.openness(p) * 0.8);
            c
        }
        Setting::Open => {
            let mut c = mix3(LAWN, ROUGH_GRASS, smoothstep_between(0.1, 0.5, -broad));
            c = mix3(c, DARK_GREEN, smoothstep_between(0.2, 0.55, broad) * 0.6);
            c
        }
    };
    // The map's own ground at the edge fades into the made-up colours.
    let d = surface.distance(p);
    if d < EDGE_FADE_M {
        let g = surface.ground;
        let q = Point::new(p.x.clamp(g.min.x, g.max.x), p.y.clamp(g.min.y, g.max.y));
        if let Some(edge) = edge_colour(q) {
            let edge = [f64::from(edge[0]), f64::from(edge[1]), f64::from(edge[2])];
            rgb = mix3(rgb, edge, 1.0 - smoothstep(d / EDGE_FADE_M));
        }
    }
    // Detail finer than the mesh would only alias, so it fades with distance.
    let fine = 1.0 - smoothstep_between(60.0, 250.0, d);
    let coarse = 1.0 - 0.6 * smoothstep_between(300.0, 900.0, d);
    let light = 1.0 + 0.16 * mid * fine + 0.10 * broad * coarse;
    [
        srgb_to_linear(rgb[0] * light),
        srgb_to_linear(rgb[1] * light),
        srgb_to_linear(rgb[2] * light),
        1.0,
    ]
}

// --- the rings ---------------------------------------------------------------

/// Distances closer than this are the same place, in metres.
const EPS: f64 = 1e-6;
/// The first ring is this many cells wide, the others twice that or so.
const FIRST_RING_CELLS: f64 = 12.0;
const RING_CELLS: f64 = 16.0;
/// Tiles are at least this many cells long, so coarse rings aren't cut
/// into hundreds of tiny ones.
const COARSE_TILE_CELLS: f64 = 64.0;
/// The most rings, whatever the numbers.
const MAX_RINGS: usize = 24;

struct Level {
    spacing: f64,
    /// The rectangle this ring ends at; a corner is on the lattice of the
    /// next ring.
    outer: Rect,
    /// Distance from the height grid to `outer`, at least.
    reach: f64,
}

struct Plan {
    origin: Point,
    levels: Vec<Level>,
    ground: Rect,
}

impl Plan {
    fn new(surface: &Surface, first_spacing: f64, config: &SurroundingsConfig) -> Plan {
        let ground = surface.ground;
        let origin = surface.grid.origin;
        let max_spacing = config.max_spacing_m.max(first_spacing);
        let reach = config.reach_m.max(first_spacing * 2.0);

        // Spacings and how far out each ring goes.
        let mut spacings = Vec::new();
        let mut ends = Vec::new();
        let (mut s, mut done) = (first_spacing, 0.0f64);
        while done < reach - EPS && spacings.len() < MAX_RINGS {
            let cells = if spacings.is_empty() {
                FIRST_RING_CELLS
            } else {
                RING_CELLS
            };
            let mut w = (cells * s).min(reach - done);
            if reach - done - w < 2.0 * s {
                w = reach - done;
            }
            // Always thicker than a cell, so no ring has nothing in it.
            let end = (done + w).max(ends.last().copied().unwrap_or(0.0) + s);
            spacings.push(s);
            ends.push(end);
            done = end;
            if s * 2.0 <= max_spacing {
                s *= 2.0;
            }
        }

        // Rectangles, with corners on the next ring's lattice.
        let mut levels = Vec::new();
        for (k, (&spacing, &end)) in spacings.iter().zip(&ends).enumerate() {
            let next = spacings.get(k + 1).copied().unwrap_or(spacing);
            let steps = |d: f64| (d / next).ceil();
            let min_off = steps(end) * next;
            let max_x = origin.x + steps(ground.max.x - origin.x + end) * next;
            let max_y = origin.y + steps(ground.max.y - origin.y + end) * next;
            levels.push(Level {
                spacing,
                outer: Rect {
                    min: Point::new(origin.x - min_off, origin.y - min_off),
                    max: Point::new(max_x, max_y),
                },
                reach: end,
            });
        }
        Plan {
            origin,
            levels,
            ground,
        }
    }

    /// Spacing of the ground mesh at `d` metres from the height grid.
    fn spacing_at(&self, d: f64) -> f64 {
        self.levels
            .iter()
            .find(|l| l.reach >= d)
            .or(self.levels.last())
            .map_or(1.0, |l| l.spacing)
    }

    /// The four bands of ring `k`: north, south, west and east, each as
    /// its rectangle and the extra grid lines (beyond the lattice) that run
    /// through it from the inner rectangle's corners.
    fn bands(&self, k: usize) -> [(Rect, Vec<f64>); 4] {
        let inner = if k == 0 {
            self.ground
        } else {
            self.levels[k - 1].outer
        };
        let outer = self.levels[k].outer;
        let rect = |x0: f64, y0: f64, x1: f64, y1: f64| Rect {
            min: Point::new(x0, y0),
            max: Point::new(x1, y1),
        };
        let columns = vec![inner.min.x, inner.max.x];
        [
            (
                rect(outer.min.x, inner.max.y, outer.max.x, outer.max.y),
                columns.clone(),
            ),
            (
                rect(outer.min.x, outer.min.y, outer.max.x, inner.min.y),
                columns,
            ),
            (
                rect(outer.min.x, inner.min.y, inner.min.x, inner.max.y),
                Vec::new(),
            ),
            (
                rect(inner.max.x, inner.min.y, outer.max.x, inner.max.y),
                Vec::new(),
            ),
        ]
    }

    /// Positions along one axis of a band: its ends, every multiple of
    /// `spacing` from `origin` between them, and the extras.
    fn lines(lo: f64, hi: f64, origin: f64, spacing: f64, extras: &[f64]) -> Vec<f64> {
        let mut v = vec![lo];
        let mut m = ((lo - origin) / spacing).floor() as i64;
        loop {
            m += 1;
            let x = origin + m as f64 * spacing;
            if x >= hi - EPS {
                break;
            }
            if x > lo + EPS {
                v.push(x);
            }
        }
        for &e in extras {
            if e > lo + EPS && e < hi - EPS {
                v.push(e);
            }
        }
        v.push(hi);
        v.sort_by(f64::total_cmp);
        v.dedup_by(|a, b| (*a - *b).abs() < EPS);
        v
    }

    /// Cuts a list of lines into runs about `tile` metres long. Neighbouring
    /// runs share their end line.
    fn cut(lines: &[f64], tile: f64) -> Vec<&[f64]> {
        let mut runs = Vec::new();
        let mut a = 0;
        while a + 1 < lines.len() {
            let mut b = a + 1;
            while b + 1 < lines.len() && lines[b + 1] - lines[a] <= tile {
                b += 1;
            }
            runs.push(&lines[a..=b]);
            a = b;
        }
        runs
    }

    fn build_ground(
        &self,
        surface: &Surface,
        config: &SurroundingsConfig,
        edge_colour: EdgeColour,
    ) -> Vec<GroundTile> {
        struct Job<'a> {
            level: usize,
            xs: &'a [f64],
            ys: &'a [f64],
        }
        let tile = config.tile_m.max(8.0);
        // Line lists live here so jobs can borrow them.
        let mut lists: Vec<(usize, Vec<f64>, Vec<f64>)> = Vec::new();
        for (k, level) in self.levels.iter().enumerate() {
            for (rect, extras) in self.bands(k) {
                if rect.width() <= EPS || rect.height() <= EPS {
                    continue;
                }
                let xs = Self::lines(
                    rect.min.x,
                    rect.max.x,
                    self.origin.x,
                    level.spacing,
                    &extras,
                );
                let ys = Self::lines(rect.min.y, rect.max.y, self.origin.y, level.spacing, &[]);
                lists.push((k, xs, ys));
            }
        }
        let mut jobs = Vec::new();
        for (k, xs, ys) in &lists {
            // Coarse rings have fewer vertices per metre, so bigger tiles.
            let tile = tile.max(COARSE_TILE_CELLS * self.levels[*k].spacing);
            for ys in Self::cut(ys, tile) {
                for xs in Self::cut(xs, tile) {
                    jobs.push(Job { level: *k, xs, ys });
                }
            }
        }

        let threads = if config.threads == 0 {
            std::thread::available_parallelism().map_or(1, |n| n.get())
        } else {
            config.threads
        }
        .clamp(1, jobs.len().max(1));
        let next = AtomicUsize::new(0);
        let setting = config.setting;
        let mut done: Vec<(usize, GroundTile)> = std::thread::scope(|scope| {
            let handles: Vec<_> = (0..threads)
                .map(|_| {
                    scope.spawn(|| {
                        let mut mine = Vec::new();
                        loop {
                            let i = next.fetch_add(1, Ordering::Relaxed);
                            let Some(job) = jobs.get(i) else { break };
                            let mesh =
                                self.tile(surface, setting, job.level, job.xs, job.ys, edge_colour);
                            mine.push((i, mesh));
                        }
                        mine
                    })
                })
                .collect();
            handles
                .into_iter()
                .flat_map(|h| h.join().expect("a surroundings thread panicked"))
                .collect()
        });
        done.sort_by_key(|(i, _)| *i);
        done.into_iter().map(|(_, t)| t).collect()
    }

    /// The height of the mesh at a vertex of ring `k`. On the outer edge of
    /// a ring that has a coarser one outside it, vertices the coarse ring
    /// doesn't have sit on the line between the two it does.
    fn mesh_height(&self, surface: &Surface, k: usize, x: f64, y: f64) -> f64 {
        let at = |x: f64, y: f64| surface.height(Point::new(x, y));
        if let Some(next) = self.levels.get(k + 1) {
            let o = self.levels[k].outer;
            let on_x_side = x == o.min.x || x == o.max.x;
            let on_y_side = y == o.min.y || y == o.max.y;
            if on_x_side != on_y_side {
                let (u, origin) = if on_x_side {
                    (y, self.origin.y)
                } else {
                    (x, self.origin.x)
                };
                let s = next.spacing;
                let m = ((u - origin) / s).floor();
                let (u0, u1) = (origin + m * s, origin + (m + 1.0) * s);
                let value = |u: f64| if on_x_side { at(x, u) } else { at(u, y) };
                return if (u - u0).abs() < EPS {
                    value(u0)
                } else if (u1 - u).abs() < EPS {
                    value(u1)
                } else {
                    let t = (u - u0) / s;
                    value(u0) + (value(u1) - value(u0)) * t
                };
            }
        }
        at(x, y)
    }

    fn tile(
        &self,
        surface: &Surface,
        setting: Setting,
        k: usize,
        xs: &[f64],
        ys: &[f64],
        edge_colour: EdgeColour,
    ) -> GroundTile {
        let step = self.levels[k].spacing.max(1.0);
        let slope = |x: f64, y: f64| {
            let h = |dx: f64, dy: f64| surface.height(Point::new(x + dx, y + dy));
            (
                (h(step, 0.0) - h(-step, 0.0)) / (2.0 * step),
                (h(0.0, step) - h(0.0, -step)) / (2.0 * step),
            )
        };
        let (w, h) = (xs.len(), ys.len());
        let mut mesh = ColoredMesh::default();
        mesh.positions.reserve(w * h);
        mesh.normals.reserve(w * h);
        mesh.colors.reserve(w * h);
        let (mut lo, mut hi) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
        for &y in ys {
            for &x in xs {
                let height = self.mesh_height(surface, k, x, y);
                let pos = to_world(Point::new(x, y), height);
                let (gx, gy) = slope(x, y);
                mesh.positions.push(pos);
                mesh.normals
                    .push(normalize_or([-gx as f32, 1.0, gy as f32], [0.0, 1.0, 0.0]));
                mesh.colors.push(ground_colour(
                    surface,
                    setting,
                    Point::new(x, y),
                    edge_colour,
                ));
                for a in 0..3 {
                    lo[a] = lo[a].min(pos[a]);
                    hi[a] = hi[a].max(pos[a]);
                }
            }
        }
        mesh.indices.reserve((w - 1) * (h - 1) * 6);
        let index = |i: usize, j: usize| (j * w + i) as u32;
        for j in 0..h - 1 {
            for i in 0..w - 1 {
                let (a, b, c, d) = (
                    index(i, j),
                    index(i + 1, j),
                    index(i + 1, j + 1),
                    index(i, j + 1),
                );
                // Rows run north, so both are counter-clockwise from above.
                // The diagonal alternates so the cells don't all lean one way.
                if (i + j) % 2 == 0 {
                    mesh.indices.extend_from_slice(&[a, b, c, a, c, d]);
                } else {
                    mesh.indices.extend_from_slice(&[a, b, d, b, c, d]);
                }
            }
        }
        GroundTile {
            min: lo,
            max: hi,
            mesh,
        }
    }
}

// --- trees -------------------------------------------------------------------

/// Trees are all there out to this far, in metres, then thin out.
const FULL_TREES_M: f64 = 25.0;
/// Forest density on the strips, against the table for white forest.
const STRIP_DENSITY: f32 = 0.6;
/// Ground cell of the heights the forest generator stands trees on.
const STRIP_CELL_M: f64 = 4.0;
/// Trunks stand this deep in the ground, so none float on a coarse mesh.
const SINK_M: f64 = 0.2;
const CHUNK_M: f64 = 128.0;

/// Whether a tree at `p` survives thinning with distance and, on forest
/// maps, clearings. A hash of the place decides, so it is the same each time.
fn tree_survives(surface: &Surface, config: &SurroundingsConfig, p: Point, base: f64) -> bool {
    let d = surface.distance(p);
    if d <= 0.0 || d > config.tree_reach_m {
        return false;
    }
    let far = 1.0 - smoothstep_between(FULL_TREES_M, config.tree_reach_m, d);
    let open = match config.setting {
        Setting::Forest => surface.openness(p),
        Setting::Open => 0.0,
    };
    let keep = base * far * (1.0 - 0.85 * open);
    let h = lattice_hash(
        surface.seed ^ 0x7ee5,
        (p.x * 16.0).round() as i64,
        (p.y * 16.0).round() as i64,
    );
    unit(h) < keep
}

/// Puts the trees into 128 m chunks, standing them on the surface.
fn gather(surface: &Surface, trees: impl IntoIterator<Item = (ForestKind, Instance)>) -> Forest {
    let mut by_pos: BTreeMap<(i32, i32), Chunk> = BTreeMap::new();
    for (kind, mut inst) in trees {
        let p = Point::new(f64::from(inst.position[0]), -f64::from(inst.position[2]));
        inst.position[1] = (surface.height(p) - SINK_M) as f32;
        let (cx, cy) = (
            (p.x / CHUNK_M).floor() as i32,
            (p.y / CHUNK_M).floor() as i32,
        );
        let chunk = by_pos.entry((cy, cx)).or_insert_with(|| Chunk {
            x: cx,
            y: cy,
            ..Chunk::default()
        });
        chunk.instances[kind.index()].push(inst);
    }
    let mut chunks: Vec<Chunk> = by_pos.into_values().collect();
    for chunk in &mut chunks {
        let (mut lo, mut hi) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
        for (_, i) in chunk.iter() {
            for a in 0..3 {
                lo[a] = lo[a].min(i.position[a]);
                hi[a] = hi[a].max(i.position[a]);
            }
            hi[1] = hi[1].max(i.position[1] + i.scale);
        }
        chunk.min = lo;
        chunk.max = hi;
    }
    Forest {
        chunk_m: CHUNK_M,
        chunks,
        ..Forest::default()
    }
}

/// White forest on four strips beside the map, from the vegetation
/// generator, thinned.
fn forest_trees(surface: &Surface, config: &SurroundingsConfig) -> Forest {
    let g = surface.ground;
    let t = config.tree_reach_m;
    let strip = |x0: f64, y0: f64, x1: f64, y1: f64| Rect {
        min: Point::new(x0, y0),
        max: Point::new(x1, y1),
    };
    let strips = [
        strip(g.min.x - t, g.max.y, g.max.x + t, g.max.y + t),
        strip(g.min.x - t, g.min.y - t, g.max.x + t, g.min.y),
        strip(g.min.x - t, g.min.y, g.min.x, g.max.y),
        strip(g.max.x, g.min.y, g.max.x + t, g.max.y),
    ];
    // No map objects: nothing is drawn, so it is all white forest.
    let map = Map {
        scale: 10_000.0,
        ..Map::default()
    };
    let forest_config = ForestConfig {
        seed: config.seed ^ 0x57e1,
        chunk_m: CHUNK_M,
        density_scale: STRIP_DENSITY,
        undergrowth: false,
        vineyards: false,
        mask_cell_m: 2.0,
        threads: config.threads,
        ..ForestConfig::default()
    };
    let mut trees = Vec::new();
    for r in strips {
        if r.width() <= 0.0 || r.height() <= 0.0 {
            continue;
        }
        let w = (r.width() / STRIP_CELL_M).ceil() as usize + 1;
        let h = (r.height() / STRIP_CELL_M).ceil() as usize + 1;
        let mut heights = Grid::new(r.min, STRIP_CELL_M, w, h, 0.0f32);
        for y in 0..h {
            for x in 0..w {
                heights.set(x, y, surface.height(heights.position(x, y)) as f32);
            }
        }
        let grown = build_forest_with(&map, &heights, MapStandard::Isom2017, &forest_config);
        for chunk in &grown.chunks {
            for (kind, inst) in chunk.iter() {
                let p = Point::new(f64::from(inst.position[0]), -f64::from(inst.position[2]));
                if tree_survives(surface, config, p, 1.0) {
                    trees.push((kind, *inst));
                }
            }
        }
    }
    gather(surface, trees)
}

/// A few trees and groves on open land.
fn open_trees(surface: &Surface, config: &SurroundingsConfig) -> Forest {
    const CELL_M: f64 = 24.0;
    let g = surface.ground;
    let t = config.tree_reach_m;
    let (ix0, ix1) = (
        ((g.min.x - t) / CELL_M).floor() as i64,
        ((g.max.x + t) / CELL_M).ceil() as i64,
    );
    let (iy0, iy1) = (
        ((g.min.y - t) / CELL_M).floor() as i64,
        ((g.max.y + t) / CELL_M).ceil() as i64,
    );
    let seed = config.seed ^ 0x09e4;
    let mut trees = Vec::new();
    for iy in iy0..=iy1 {
        for ix in ix0..=ix1 {
            let h = lattice_hash(seed, ix, iy);
            let p = Point::new(
                (ix as f64 + 0.5 + (unit(h) - 0.5) * 0.9) * CELL_M,
                (iy as f64 + 0.5 + (unit(splitmix(h)) - 0.5) * 0.9) * CELL_M,
            );
            // Mostly single trees, with groves where a slow noise is high.
            let grove = smoothstep_between(0.12, 0.45, fbm(seed ^ 0x6407, p, 150.0, 2, 0.5));
            if !tree_survives(surface, config, p, 0.10 + 0.75 * grove) {
                continue;
            }
            let pick = unit(splitmix(h ^ 1));
            let size = unit(splitmix(h ^ 2)) as f32;
            let (kind, height) = if pick < 0.65 {
                (ForestKind::Broadleaf, 8.0 + 7.0 * size)
            } else if pick < 0.85 {
                (ForestKind::Conifer, 10.0 + 8.0 * size)
            } else {
                (ForestKind::YoungTree, 3.0 + 3.0 * size)
            };
            trees.push((
                kind,
                Instance {
                    position: to_world(p, 0.0),
                    scale: height,
                    rotation_y: (unit(splitmix(h ^ 3)) * TAU) as f32,
                },
            ));
        }
    }
    gather(surface, trees)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    /// A grid of rolling hills, `w` by `h` cells of 1 m.
    fn hills(w: usize, h: usize, top: f32) -> Grid<f32> {
        let mut g = Grid::new(Point::new(100.0, -50.0), 1.0, w, h, 0.0f32);
        for y in 0..h {
            for x in 0..w {
                let (fx, fy) = (x as f32 / w as f32, y as f32 / h as f32);
                g.set(
                    x,
                    y,
                    top * (0.5 + 0.5 * (fx * 6.0).sin() * (fy * 4.0 + 1.0).cos()),
                );
            }
        }
        g
    }

    fn none(_: Point) -> Option<[f32; 3]> {
        None
    }

    fn small_config(setting: Setting) -> SurroundingsConfig {
        SurroundingsConfig {
            seed: 7,
            setting,
            reach_m: 400.0,
            tree_reach_m: 150.0,
            tile_m: 64.0,
            max_spacing_m: 32.0,
            threads: 2,
        }
    }

    #[test]
    fn noise_is_deterministic_and_bounded() {
        let p = Point::new(123.4, -77.7);
        assert_eq!(fbm(1, p, 100.0, 5, 0.5), fbm(1, p, 100.0, 5, 0.5));
        assert_ne!(fbm(1, p, 100.0, 5, 0.5), fbm(2, p, 100.0, 5, 0.5));
        let mut lo: f64 = 0.0;
        let mut hi: f64 = 0.0;
        for i in 0..4000 {
            let q = Point::new(f64::from(i) * 7.31, f64::from(i % 97) * 11.9);
            let v = fbm(9, q, 80.0, 5, 0.5);
            lo = lo.min(v);
            hi = hi.max(v);
        }
        assert!(lo >= -1.0 && hi <= 1.0, "{lo} {hi}");
        assert!(hi > 0.3 && lo < -0.3, "{lo} {hi}");
    }

    #[test]
    fn seed_depends_on_the_map() {
        let g = hills(30, 20, 5.0);
        assert_eq!(seed_for("a", &g), seed_for("a", &g));
        assert_ne!(seed_for("a", &g), seed_for("b", &g));
        assert_ne!(seed_for("a", &g), seed_for("a", &hills(31, 20, 5.0)));
    }

    #[test]
    fn surface_continues_the_edge_without_a_cliff() {
        let g = hills(80, 60, 30.0);
        let s = Surface::new(&g, Setting::Forest, 3);
        let r = s.ground();
        // Right at the edge it is the grid; a metre out it is within a
        // gentle slope of it, all the way round.
        let mut worst: f64 = 0.0;
        for i in 0..=100 {
            let t = f64::from(i) / 100.0;
            let along_x = r.min.x + t * r.width();
            let along_y = r.min.y + t * r.height();
            for (inside, out, step) in [
                (
                    Point::new(along_x, r.max.y),
                    Point::new(along_x, r.max.y + 1.0),
                    1.0,
                ),
                (
                    Point::new(along_x, r.min.y),
                    Point::new(along_x, r.min.y - 1.0),
                    1.0,
                ),
                (
                    Point::new(r.min.x, along_y),
                    Point::new(r.min.x - 1.0, along_y),
                    1.0,
                ),
                (
                    Point::new(r.max.x, along_y),
                    Point::new(r.max.x + 1.0, along_y),
                    1.0,
                ),
            ] {
                assert!((s.height(inside) - f64::from(g.sample(inside))).abs() < 1e-9);
                worst = worst.max((s.height(out) - s.height(inside)).abs() / step);
            }
        }
        assert!(worst <= MAX_EDGE_SLOPE + 0.05, "slope {worst}");
        // The corner is continuous too.
        let corner = r.max;
        let off = Point::new(corner.x + 0.5, corner.y + 0.5);
        assert!((s.height(off) - s.height(corner)).abs() < 0.5);
    }

    #[test]
    fn far_land_wanders_around_the_mean_with_a_suitable_amplitude() {
        // Flat sprint map: gentle.
        let flat = hills(60, 40, 6.0);
        let s = Surface::new(&flat, Setting::Open, 5);
        assert!((2.0..=5.0).contains(&s.amplitude()), "{}", s.amplitude());
        // Bush map with big relief: rolling, matching it.
        let big = hills(60, 40, 85.0);
        let b = Surface::new(&big, Setting::Forest, 5);
        assert!(b.amplitude() > 15.0 && b.amplitude() <= 40.0);

        let mut far_lo = f64::INFINITY;
        let mut far_hi = f64::NEG_INFINITY;
        let mut worst_slope: f64 = 0.0;
        for i in 0..200 {
            let p = Point::new(2000.0 + f64::from(i) * 13.0, 300.0 + f64::from(i) * 7.0);
            let h = b.height(p);
            far_lo = far_lo.min(h);
            far_hi = far_hi.max(h);
            let q = Point::new(p.x + 3.0, p.y);
            worst_slope = worst_slope.max((b.height(q) - h).abs() / 3.0);
        }
        assert!(far_hi - far_lo > 5.0, "too flat: {}", far_hi - far_lo);
        assert!(far_hi - far_lo < 2.0 * b.amplitude() + 1.0);
        assert!(worst_slope < 0.5, "too steep: {worst_slope}");
        // The sprint map's far land stays within a few metres.
        let mut lo = f64::INFINITY;
        let mut hi = f64::NEG_INFINITY;
        for i in 0..200 {
            let h = s.height(Point::new(2000.0 + f64::from(i) * 13.0, 300.0));
            lo = lo.min(h);
            hi = hi.max(h);
        }
        assert!(hi - lo < 12.0, "{}", hi - lo);
    }

    /// Welds vertices by position and checks the mesh is a watertight
    /// surface except on its inner and outer boundary: every edge is used
    /// by two triangles, or by one when it lies on the map's rectangle or
    /// the outermost rectangle.
    fn check_watertight(g: &Grid<f32>, step: usize, config: &SurroundingsConfig) -> Surroundings {
        let out = build_surroundings(g, step, config, &none);
        assert!(!out.ground.is_empty());
        let surface = Surface::new(g, config.setting, config.seed);
        let ground = surface.ground();
        let key = |p: [f32; 3]| {
            (
                (f64::from(p[0]) * 1000.0).round() as i64,
                (f64::from(-p[2]) * 1000.0).round() as i64,
            )
        };
        type Key = (i64, i64);
        type Use = (u32, [f32; 3], [f32; 3]);
        let mut edges: HashMap<(Key, Key), Use> = HashMap::new();
        let mut heights_at: HashMap<(i64, i64), f32> = HashMap::new();
        let mut outer = Rect::empty();
        for tile in &out.ground {
            let m = &tile.mesh;
            assert_eq!(m.positions.len(), m.normals.len());
            assert_eq!(m.positions.len(), m.colors.len());
            for tri in m.indices.as_chunks::<3>().0 {
                // Faces point up.
                let p = |i: u32| m.positions[i as usize];
                let (a, b, c) = (p(tri[0]), p(tri[1]), p(tri[2]));
                let ux = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
                let vx = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
                let ny = ux[2] * vx[0] - ux[0] * vx[2];
                assert!(ny > 0.0, "face points down: {a:?} {b:?} {c:?}");
                for (u, v) in [(a, b), (b, c), (c, a)] {
                    let (ku, kv) = (key(u), key(v));
                    let k = if ku < kv { (ku, kv) } else { (kv, ku) };
                    edges.entry(k).or_insert((0, u, v)).0 += 1;
                }
            }
            for v in &m.positions {
                outer.include(Point::new(f64::from(v[0]), f64::from(-v[2])));
                let old = heights_at.insert(key(*v), v[1]);
                if let Some(old) = old {
                    assert!((old - v[1]).abs() < 1e-4, "same place, two heights");
                }
            }
        }
        let on = |v: [f32; 3], r: &Rect| {
            let (x, y) = (f64::from(v[0]), f64::from(-v[2]));
            let near = |a: f64, b: f64| (a - b).abs() < 2e-3;
            let inside_x = x >= r.min.x - 2e-3 && x <= r.max.x + 2e-3;
            let inside_y = y >= r.min.y - 2e-3 && y <= r.max.y + 2e-3;
            (inside_x && (near(y, r.min.y) || near(y, r.max.y)))
                || (inside_y && (near(x, r.min.x) || near(x, r.max.x)))
        };
        // Every edge is shared by two triangles, except on the map's
        // rectangle, the outermost one, and where a fine ring meets a coarse
        // one: there the fine edges must lie exactly along the coarse edge
        // and add up to its length.
        let mut seams: Vec<([f32; 3], [f32; 3])> = Vec::new();
        for (n, u, v) in edges.values() {
            match n {
                2 => {}
                1 => {
                    if (on(*u, &ground) && on(*v, &ground)) || (on(*u, &outer) && on(*v, &outer)) {
                        continue;
                    }
                    seams.push((*u, *v));
                }
                n => panic!("edge used {n} times"),
            }
        }
        let length = |u: [f32; 3], v: [f32; 3]| f64::from((u[0] - v[0]).hypot(u[2] - v[2]));
        // Distance in 3D from a point to a segment.
        let from_segment = |p: [f32; 3], a: [f32; 3], b: [f32; 3]| {
            let ab = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
            let ap = [p[0] - a[0], p[1] - a[1], p[2] - a[2]];
            let len2 = ab[0] * ab[0] + ab[1] * ab[1] + ab[2] * ab[2];
            let t = ((ap[0] * ab[0] + ap[1] * ab[1] + ap[2] * ab[2]) / len2).clamp(0.0, 1.0);
            let q = [a[0] + ab[0] * t, a[1] + ab[1] * t, a[2] + ab[2] * t];
            ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2) + (p[2] - q[2]).powi(2)).sqrt()
        };
        let mut matched = vec![false; seams.len()];
        for (i, &(a, b)) in seams.iter().enumerate() {
            let mut covered = 0.0;
            for (j, &(u, v)) in seams.iter().enumerate() {
                if j != i
                    && length(u, v) < length(a, b) - 1e-3
                    && from_segment(u, a, b) < 2e-3
                    && from_segment(v, a, b) < 2e-3
                {
                    covered += length(u, v);
                    matched[i] = true;
                    matched[j] = true;
                }
            }
            if covered > 0.0 {
                assert!(
                    (covered - length(a, b)).abs() < 2e-3,
                    "coarse edge {a:?} to {b:?} is covered {covered} of {} m",
                    length(a, b)
                );
            }
        }
        assert!(
            matched.iter().all(|&m| m),
            "open edge in the middle: {:?}",
            seams
                .iter()
                .zip(&matched)
                .find(|(_, m)| !**m)
                .map(|(s, _)| s)
        );
        // The inner edge has the map mesh's vertices at the grid's heights.
        let s = g.cell * step as f64;
        let mut x = g.origin.x;
        let mut found = 0;
        while x <= ground.max.x + 1e-9 {
            let k = key(to_world(Point::new(x, ground.max.y), 0.0));
            let h = heights_at
                .get(&k)
                .expect("a vertex on the map's north edge");
            let want = g.sample(Point::new(x, ground.max.y));
            assert!((h - want).abs() < 1e-3, "{h} vs {want}");
            found += 1;
            x += s;
        }
        assert!(found > 2);
        out
    }

    #[test]
    fn no_cracks_with_a_full_resolution_map() {
        let g = hills(70, 50, 12.0);
        let out = check_watertight(&g, 1, &small_config(Setting::Forest));
        // Rings double in spacing.
        let sp: Vec<f64> = out.stats.rings.iter().map(|r| r.spacing_m).collect();
        assert_eq!(sp[0], 1.0);
        assert!(sp.windows(2).all(|w| w[1] >= w[0]));
        assert_eq!(*sp.last().unwrap(), 16.0);
    }

    #[test]
    fn no_cracks_with_a_subsampled_map_and_odd_sizes() {
        // 71 x 52 cells at 1.5 m with every 3rd line: the last cell is partial.
        let mut g = hills(71, 52, 25.0);
        g.cell = 1.5;
        let out = check_watertight(&g, 3, &small_config(Setting::Open));
        assert_eq!(out.stats.rings[0].spacing_m, 4.5);
    }

    #[test]
    fn no_cracks_when_reach_is_short_or_odd() {
        let g = hills(33, 21, 4.0);
        for reach in [30.0, 77.7, 130.0, 1000.0] {
            let mut c = small_config(Setting::Open);
            c.reach_m = reach;
            check_watertight(&g, 1, &c);
        }
    }

    #[test]
    fn counts_stay_modest_and_tiles_are_small() {
        let g = hills(560, 360, 6.0);
        let mut c = SurroundingsConfig::new(MapStandard::Issprom2019, 1);
        c.threads = 2;
        let out = build_surroundings(&g, 1, &c, &none);
        assert!(out.stats.vertices < 150_000, "{}", out.stats.vertices);
        assert!(out.stats.tiles < 150, "{}", out.stats.tiles);
        for t in &out.ground {
            assert!(t.mesh.vertex_count() <= 5000, "{}", t.mesh.vertex_count());
        }
    }

    #[test]
    fn deterministic() {
        let g = hills(60, 40, 10.0);
        let c = small_config(Setting::Forest);
        let a = build_surroundings(&g, 1, &c, &none);
        let b = build_surroundings(&g, 1, &c, &none);
        assert_eq!(a.ground, b.ground);
        assert_eq!(a.forest, b.forest);
        let mut d = c.clone();
        d.seed = 8;
        assert_ne!(build_surroundings(&g, 1, &d, &none).ground, a.ground);
    }

    #[test]
    fn colours_are_natural_and_fade_from_the_edge() {
        let g = hills(60, 40, 10.0);
        let c = small_config(Setting::Open);
        // The map's edge is rose-coloured; the surroundings start rose and
        // turn green.
        let rose = |_: Point| Some([200.0, 90.0, 120.0]);
        let out = build_surroundings(&g, 1, &c, &rose);
        let surface = Surface::new(&g, Setting::Open, c.seed);
        let mut near = Vec::new();
        let mut far = Vec::new();
        for tile in &out.ground {
            for (p, col) in tile.mesh.positions.iter().zip(&tile.mesh.colors) {
                let d = surface.distance(Point::new(f64::from(p[0]), f64::from(-p[2])));
                if d < 1.0 {
                    near.push(*col);
                } else if d > EDGE_FADE_M + 10.0 {
                    far.push(*col);
                }
            }
        }
        assert!(!near.is_empty() && !far.is_empty());
        assert!(near.iter().all(|c| c[0] > c[1]), "rose at the edge");
        // Far away: green or yellow-green, never red-dominant or blue.
        assert!(far.iter().all(|c| c[1] >= c[0] * 0.95 && c[1] > c[2]));
        assert!(far.iter().all(|c| c[3] == 1.0));
        let first = far[0];
        assert!(far.iter().any(|c| *c != first), "some variation");
    }

    #[test]
    fn forest_maps_get_thinning_trees_outside_the_map_only() {
        let g = hills(120, 100, 30.0);
        let c = small_config(Setting::Forest);
        let out = build_surroundings(&g, 1, &c, &none);
        let forest = out.forest.expect("a forest");
        let surface = Surface::new(&g, Setting::Forest, c.seed);
        // Count by distance bands of 30 m.
        let mut bands = [0usize; 5];
        for chunk in &forest.chunks {
            for (kind, i) in chunk.iter() {
                assert!(kind.is_trunk());
                let p = Point::new(f64::from(i.position[0]), -f64::from(i.position[2]));
                let d = surface.distance(p);
                assert!(d > 0.0 && d <= c.tree_reach_m, "tree at {d}");
                // Standing on the ground, a little sunk.
                let ground = surface.height(p);
                assert!((f64::from(i.position[1]) - (ground - SINK_M)).abs() < 1e-3);
                assert!(
                    i.position[1] >= chunk.min[1] && i.position[1] + i.scale <= chunk.max[1] + 1e-3
                );
                let b = (d / 30.0) as usize;
                if b < bands.len() {
                    bands[b] += 1;
                }
            }
        }
        assert!(out.stats.trees == forest.total() && forest.total() > 200);
        // The same area per band grows with distance, so a thinning forest
        // is clearly sparser per square metre far out.
        let area = |lo: f64, hi: f64| {
            let (w, h) = (g.width as f64 - 1.0, g.height as f64 - 1.0);
            let around = |d: f64| (w + 2.0 * d) * (h + 2.0 * d);
            around(hi) - around(lo)
        };
        let density = |b: usize| bands[b] as f64 / area(b as f64 * 30.0, (b + 1) as f64 * 30.0);
        assert!(density(0) > 1.5 * density(3), "{bands:?}");
        assert!(density(4) < density(0) / 4.0, "{bands:?}");
        // Chunks are unique and sorted like the map forest's.
        let keys: Vec<_> = forest.chunks.iter().map(|c| (c.y, c.x)).collect();
        assert!(keys.windows(2).all(|w| w[0] < w[1]));
    }

    #[test]
    fn sprint_maps_get_only_a_few_trees() {
        let g = hills(120, 100, 5.0);
        let forest_cfg = small_config(Setting::Forest);
        let open_cfg = small_config(Setting::Open);
        let bush = build_surroundings(&g, 1, &forest_cfg, &none);
        let sprint = build_surroundings(&g, 1, &open_cfg, &none);
        assert!(sprint.stats.trees > 5);
        assert!(sprint.stats.trees * 5 < bush.stats.trees);
        let forest = sprint.forest.unwrap();
        let surface = Surface::new(&g, Setting::Open, open_cfg.seed);
        for chunk in &forest.chunks {
            for (_, i) in chunk.iter() {
                let p = Point::new(f64::from(i.position[0]), -f64::from(i.position[2]));
                let d = surface.distance(p);
                assert!(d > 0.0 && d <= open_cfg.tree_reach_m);
            }
        }
    }

    #[test]
    fn tiny_or_empty_grids_are_left_alone() {
        let g = Grid::new(Point::default(), 1.0, 1, 5, 0.0f32);
        let out = build_surroundings(&g, 1, &small_config(Setting::Forest), &none);
        assert!(out.ground.is_empty() && out.forest.is_none());
    }
}
