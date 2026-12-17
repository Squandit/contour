//! Trees and undergrowth scattered over the vegetation areas of a map.
//!
//! A bush map draws forest by what is *not* there: white is runnable forest
//! (ISOM 405), and green areas (406 to 410, and 411 on sprint maps) are denser. Open land, water,
//! paths and buildings are drawn on top. So the generator starts from
//! "everything inside the map is white forest", paints the vegetation
//! symbols over it with the same rasteriser the ground rasters use
//! ([`contour_terrain::bake`]), keeps trees off anything that must stay
//! clear, and scatters trees per vegetation class.
//!
//! # Placement
//!
//! Every layer of every class (tall trees, young trees, bushes) is a
//! Matern type II hard-core scatter. Candidates are Poisson: each cell of a
//! hashed lattice holds a hashed number of candidates at hashed positions,
//! so the lattice itself never shows (a jittered grid, which this replaced,
//! read as rows from the first-person view). A candidate is dropped if a
//! neighbour within the hard-core radius has a higher hashed priority, which
//! gives a minimum spacing without regular spacing. A slow noise field then
//! thins the survivors into big patches, small clumps and open gaps, so
//! density swings far either side of the table's average. Species run in
//! stands with small groves of one species inside, and heights follow patches
//! of one age with a few suppressed small trees among the tall ones. Because
//! each candidate depends only on its cell and its eight neighbours, chunks
//! can be generated independently and in parallel, and the result does not
//! depend on the chunking or the thread count. Same map, same seed, same
//! forest.
//!
//! The output is cut into square chunks (64 m by default) in ground space,
//! each with its instances grouped by [`ForestKind`], ready for instanced
//! drawing and per-chunk culling.
//!
//! Orchards (413) and vineyards (414) are different: they are planted in
//! rows, so they are laid out per map object along the object's longest
//! edge.
//!
//! Sprint maps (ISSprOM) have open land as their background, so only
//! explicit vegetation symbols grow trees there. The densities are tuned for
//! bush maps; sprint hedges (406) would need their own numbers.
//!
//! # Using it in the game
//!
//! Build once after the heights and the control positions are known, with
//! the flags in [`ForestConfig::keep_clear`] (a few metres each). Then
//! [`crate::bake_forest`] merges each chunk into one tree mesh and one
//! undergrowth mesh (instance transforms baked into the vertices), so the
//! game spawns about two entities per chunk, with the piece's `min`/`max`
//! as its culling box. Hide chunks beyond the view distance. If the flags
//! move later, [`Forest::remove_near`] trims the trees without rebuilding
//! (re-bake afterwards). [`ForestKind::trunk_radius`] gives the radius for
//! collision.

use std::collections::BTreeMap;
use std::f64::consts::TAU;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use contour_map::{Geometry, Map, MapStandard, Point, Symbol, SymbolCode, SymbolKind};
use contour_terrain::{Grid, SymbolEffect, bake};

use crate::build::Instance;
use crate::mesh::to_world;

/// What a scattered instance is. The game draws one shared model (or a few
/// LODs) per kind and places copies with the instance transform.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ForestKind {
    /// Tall conifer. `scale` is the height in metres.
    Conifer,
    /// Tall broadleaf tree. `scale` is the height.
    Broadleaf,
    /// Young tree, thicket stem or small tree (about 2 to 7 m).
    YoungTree,
    /// Low bush or brambles. `scale` is the height (0.4 to 3 m).
    Undergrowth,
    /// Orchard tree, in rows.
    FruitTree,
    /// Vine plant, in rows (about 1 m).
    Vine,
}

impl ForestKind {
    pub const COUNT: usize = 6;
    pub const ALL: [ForestKind; Self::COUNT] = [
        ForestKind::Conifer,
        ForestKind::Broadleaf,
        ForestKind::YoungTree,
        ForestKind::Undergrowth,
        ForestKind::FruitTree,
        ForestKind::Vine,
    ];

    pub fn index(self) -> usize {
        self as usize
    }

    pub fn name(self) -> &'static str {
        match self {
            ForestKind::Conifer => "conifer",
            ForestKind::Broadleaf => "broadleaf",
            ForestKind::YoungTree => "young tree",
            ForestKind::Undergrowth => "undergrowth",
            ForestKind::FruitTree => "fruit tree",
            ForestKind::Vine => "vine",
        }
    }

    /// Whether this kind is a trunk a runner would bump into (as opposed to
    /// low undergrowth that only slows and hides).
    pub fn is_trunk(self) -> bool {
        matches!(
            self,
            ForestKind::Conifer
                | ForestKind::Broadleaf
                | ForestKind::YoungTree
                | ForestKind::FruitTree
        )
    }

    /// Radius of the trunk on the ground for an instance of this `scale`
    /// (height), in metres. Zero for undergrowth and vines.
    pub fn trunk_radius(self, scale: f32) -> f32 {
        match self {
            ForestKind::Conifer | ForestKind::Broadleaf => (0.05 + 0.011 * scale).min(0.4),
            ForestKind::YoungTree => (0.03 + 0.012 * scale).min(0.12),
            ForestKind::FruitTree => 0.15,
            ForestKind::Undergrowth | ForestKind::Vine => 0.0,
        }
    }
}

/// The vegetation a piece of ground carries, from the ISOM 4xx symbols.
/// The `u8` value is what the mask raster stores (0 means "keep clear").
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
pub enum VegClass {
    /// Nothing drawn: white forest on a bush map. Same trees as 405.
    Unmapped = 1,
    /// 401 Open land.
    Open,
    /// 402 Open land with scattered trees.
    OpenScattered,
    /// 403 Rough open land.
    Rough,
    /// 404 Rough open land with scattered trees.
    RoughScattered,
    /// 405 Forest, easy running (white).
    White,
    /// 406 Vegetation, slow running.
    SlowRun,
    /// 407 Vegetation, slow running, good visibility (low undergrowth).
    SlowRunGood,
    /// 408 Vegetation, walk.
    Walk,
    /// 409 Vegetation, walk, good visibility (low undergrowth).
    WalkGood,
    /// 410 Vegetation, fight.
    Fight,
    /// 411 Impassable vegetation. A sprint symbol (ISSprOM 2019-2); ISOM
    /// 2017-2 has no such symbol.
    Impassable,
    /// 412 Cultivated land.
    Cultivated,
    /// 413 Orchard.
    Orchard,
    /// 414 Vineyard.
    Vineyard,
}

impl VegClass {
    pub const ALL: [VegClass; 15] = [
        VegClass::Unmapped,
        VegClass::Open,
        VegClass::OpenScattered,
        VegClass::Rough,
        VegClass::RoughScattered,
        VegClass::White,
        VegClass::SlowRun,
        VegClass::SlowRunGood,
        VegClass::Walk,
        VegClass::WalkGood,
        VegClass::Fight,
        VegClass::Impassable,
        VegClass::Cultivated,
        VegClass::Orchard,
        VegClass::Vineyard,
    ];

    /// The class of an area symbol with this major code, if it is a
    /// vegetation symbol (401 to 414) of the standard. Impassable vegetation
    /// (411) is a sprint symbol only; 410 is fight vegetation in both.
    pub fn from_code(standard: MapStandard, major: u32) -> Option<VegClass> {
        Some(match major {
            401 => VegClass::Open,
            402 => VegClass::OpenScattered,
            403 => VegClass::Rough,
            404 => VegClass::RoughScattered,
            405 => VegClass::White,
            406 => VegClass::SlowRun,
            407 => VegClass::SlowRunGood,
            408 => VegClass::Walk,
            409 => VegClass::WalkGood,
            410 => VegClass::Fight,
            411 if standard == MapStandard::Issprom2019 => VegClass::Impassable,
            412 => VegClass::Cultivated,
            413 => VegClass::Orchard,
            414 => VegClass::Vineyard,
            _ => return None,
        })
    }

    /// The ISOM symbol number, or 0 for ground nothing is drawn on.
    pub fn code(self) -> u32 {
        match self {
            VegClass::Unmapped => 0,
            VegClass::Open => 401,
            VegClass::OpenScattered => 402,
            VegClass::Rough => 403,
            VegClass::RoughScattered => 404,
            VegClass::White => 405,
            VegClass::SlowRun => 406,
            VegClass::SlowRunGood => 407,
            VegClass::Walk => 408,
            VegClass::WalkGood => 409,
            VegClass::Fight => 410,
            VegClass::Impassable => 411,
            VegClass::Cultivated => 412,
            VegClass::Orchard => 413,
            VegClass::Vineyard => 414,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            VegClass::Unmapped => "white (nothing drawn)",
            VegClass::Open => "open land",
            VegClass::OpenScattered => "open, scattered trees",
            VegClass::Rough => "rough open land",
            VegClass::RoughScattered => "rough open, scattered trees",
            VegClass::White => "forest",
            VegClass::SlowRun => "slow running",
            VegClass::SlowRunGood => "slow running, good visibility",
            VegClass::Walk => "walk",
            VegClass::WalkGood => "walk, good visibility",
            VegClass::Fight => "fight",
            VegClass::Impassable => "impassable",
            VegClass::Cultivated => "cultivated land",
            VegClass::Orchard => "orchard",
            VegClass::Vineyard => "vineyard",
        }
    }

    /// The layers scattered over this class. Densities are per square
    /// metre of free ground. The numbers to tune are all here.
    fn layers(self) -> &'static [Layer] {
        match self {
            VegClass::Unmapped | VegClass::White => WHITE,
            VegClass::OpenScattered => OPEN_SCATTERED,
            VegClass::RoughScattered => ROUGH_SCATTERED,
            VegClass::SlowRun => SLOW_RUN,
            VegClass::SlowRunGood => SLOW_RUN_GOOD,
            VegClass::Walk => WALK,
            VegClass::WalkGood => WALK_GOOD,
            VegClass::Fight => FIGHT,
            VegClass::Impassable => IMPASSABLE,
            VegClass::Open
            | VegClass::Rough
            | VegClass::Cultivated
            | VegClass::Orchard
            | VegClass::Vineyard => &[],
        }
    }

    /// Target trunks per square metre (tall and young trees, and orchard
    /// trees), before the config's density scale.
    pub fn trunk_density(self) -> f32 {
        let layers: f32 = self
            .layers()
            .iter()
            .filter(|l| l.role != Role::Bush)
            .map(|l| l.density)
            .sum();
        layers + self.rows().map_or(0.0, |r| r.density(true))
    }

    /// Target undergrowth bushes (or vines) per square metre.
    pub fn undergrowth_density(self) -> f32 {
        let layers: f32 = self
            .layers()
            .iter()
            .filter(|l| l.role == Role::Bush)
            .map(|l| l.density)
            .sum();
        layers + self.rows().map_or(0.0, |r| r.density(false))
    }

    fn rows(self) -> Option<Rows> {
        match self {
            // Fruit trees 5 m apart in rows 6 m apart.
            VegClass::Orchard => Some(Rows {
                kind: ForestKind::FruitTree,
                along: 5.0,
                across: 6.0,
                height: (3.5, 5.0),
            }),
            // Vines 1.5 m apart in rows 2.5 m apart.
            VegClass::Vineyard => Some(Rows {
                kind: ForestKind::Vine,
                along: 1.5,
                across: 2.5,
                height: (0.9, 1.3),
            }),
            _ => None,
        }
    }
}

/// What a scattered layer grows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Role {
    /// Mature trees, conifer or broadleaf by stand.
    Tall,
    /// Young trees and thicket stems.
    Young,
    /// Undergrowth.
    Bush,
}

#[derive(Clone, Copy, Debug)]
struct Layer {
    role: Role,
    /// Per square metre of free ground.
    density: f32,
    /// Height range in metres.
    height: (f32, f32),
}

// The tuning table. `layer(role, one_per_m2, lowest, highest)`: one plant per
// that many square metres, with heights in metres.

const fn layer(role: Role, one_per_m2: f32, lo: f32, hi: f32) -> Layer {
    Layer {
        role,
        density: 1.0 / one_per_m2,
        height: (lo, hi),
    }
}

/// Runnable forest: one tall tree per 26 m2 (about 5 m apart) with young
/// trees among them, open floor.
const WHITE: &[Layer] = &[
    layer(Role::Tall, 26.0, 14.0, 26.0),
    layer(Role::Young, 160.0, 2.0, 7.0),
];
const OPEN_SCATTERED: &[Layer] = &[layer(Role::Tall, 250.0, 8.0, 18.0)];
const ROUGH_SCATTERED: &[Layer] = &[
    layer(Role::Tall, 300.0, 8.0, 18.0),
    layer(Role::Bush, 120.0, 0.8, 2.0),
];
const SLOW_RUN: &[Layer] = &[
    layer(Role::Tall, 32.0, 14.0, 26.0),
    layer(Role::Young, 10.0, 2.0, 7.0),
    layer(Role::Bush, 7.0, 0.8, 1.8),
];
/// Undergrowth variants: fewer trunks, lots of low bushes.
const SLOW_RUN_GOOD: &[Layer] = &[
    layer(Role::Tall, 26.0, 14.0, 26.0),
    layer(Role::Young, 57.0, 2.0, 6.0),
    layer(Role::Bush, 6.5, 0.4, 1.0),
];
const WALK: &[Layer] = &[
    layer(Role::Tall, 39.0, 14.0, 26.0),
    layer(Role::Young, 5.0, 2.0, 6.0),
    layer(Role::Bush, 4.3, 1.0, 2.0),
];
const WALK_GOOD: &[Layer] = &[
    layer(Role::Tall, 29.0, 14.0, 26.0),
    layer(Role::Young, 36.0, 2.0, 6.0),
    layer(Role::Bush, 3.2, 0.4, 1.0),
];
const FIGHT: &[Layer] = &[
    layer(Role::Tall, 64.0, 14.0, 24.0),
    layer(Role::Young, 2.5, 2.0, 5.0),
    layer(Role::Bush, 2.1, 1.0, 2.5),
];
const IMPASSABLE: &[Layer] = &[
    layer(Role::Young, 1.8, 2.0, 5.0),
    layer(Role::Bush, 1.4, 1.5, 3.0),
];

/// Plants in rows, orchard and vineyard.
#[derive(Clone, Copy, Debug)]
struct Rows {
    kind: ForestKind,
    /// Spacing along a row.
    along: f64,
    /// Spacing between rows.
    across: f64,
    height: (f32, f32),
}

impl Rows {
    fn density(&self, trunks: bool) -> f32 {
        if trunks == self.kind.is_trunk() {
            (1.0 / (self.along * self.across)) as f32
        } else {
            0.0
        }
    }
}

/// Trees must stay this far (metres) from the edge of anything in
/// [`clearing`]. Applied by growing the cleared cells of the mask.
pub const DEFAULT_CLEARANCE_M: f64 = 1.0;

/// How far from the middle of a symbol the ground must stay free of trees,
/// as a width (lines) or radius (points) in metres, or 0 for the whole
/// area. `None` when trees may grow there. The width is the ground width of
/// the thing itself; the clearance around it comes on top.
///
/// Numbers follow the standard: a trench is 215 in ISOM 2017-2 (107 in
/// sprint maps), the roads and tracks 502 to 504 and the crossable
/// watercourse 304 exist only in ISOM, and ruined walls and fences (514,
/// 517) and ruins (523) too. The step or edge of a sprint paved area
/// (501.1, 501.2) and the bounding line of an ISOM one are not ways.
fn clearing(standard: MapStandard, code: SymbolCode, kind: &SymbolKind) -> Option<f32> {
    let major = code.major;
    let isom = standard == MapStandard::Isom2017;
    match kind {
        SymbolKind::Area(_) => match major {
            // Boulders, sand and bare rock, water, open marsh, paved
            // ground, buildings and canopies, and ruins (ISOM).
            206 | 213 | 214 | 301 | 302 | 307 | 308 | 501 | 521 | 522 => Some(0.0),
            523 if isom => Some(0.0),
            _ => None,
        },
        SymbolKind::Line(_) => Some(match major {
            // Cliffs, trench.
            201 | 202 => 1.0,
            215 if isom => 1.0,
            // Streams, narrow marsh.
            304 if isom => 1.5,
            305 => 0.7,
            309 => 2.0,
            // Roads and paths. A ride or linear trace is cut through the
            // forest.
            501 if !isom && !matches!(code.minor, 1 | 2) => 1.5,
            505 => 1.5,
            502 if isom => 8.0,
            503 if isom => 5.0,
            504 if isom => 3.0,
            506 => 1.0,
            507 => 0.8,
            508 => 2.0,
            509 => 3.0,
            // Power lines are cut as a corridor.
            510 => 6.0,
            511 => 10.0,
            // Walls and fences.
            513 | 515 => 0.4,
            514 if isom => 0.4,
            516 | 518 => 0.2,
            517 if isom => 0.2,
            528 | 529 => 0.5,
            _ => return None,
        }),
        SymbolKind::Point(_) => Some(match major {
            203 => 1.5,
            204 => 0.8,
            205 => 1.3,
            206 => 2.5,
            207 => 1.5,
            208 => 2.0,
            311 => 0.8,
            312 | 313 => 0.5,
            // Prominent trees and bushes already exist as instances.
            417 => 1.8,
            418 | 419 => 1.2,
            524 => 2.0,
            526 | 530 => 0.7,
            // Picnic table, 1.8 by 1.5 m.
            531 => 1.2,
            527 => 0.8,
            544 => 0.3,
            // Any other man-made or rock point: a small solid object.
            200..=299 | 500..=599 => 1.0,
            _ => return None,
        }),
        SymbolKind::Text(_) | SymbolKind::Unsupported => None,
    }
}

/// What the mask raster does with a symbol: vegetation areas set the class,
/// clearings only mark their cells as blocked (so draw order between a
/// building and a green area underneath it can't matter).
fn symbol_effect(standard: MapStandard, sym: &Symbol) -> Option<SymbolEffect> {
    if sym.hidden {
        return None;
    }
    let major = sym.code.major;
    let base = SymbolEffect {
        speed: 1.0,
        ground: 0,
        visibility: 1.0,
        dsq: false,
        blocking: false,
        width_m: 0.0,
        clear_height_m: 0.0,
    };
    if matches!(sym.kind, SymbolKind::Area(_))
        && let Some(class) = VegClass::from_code(standard, major)
    {
        return Some(SymbolEffect {
            ground: class as u8,
            ..base
        });
    }
    clearing(standard, sym.code, &sym.kind).map(|width_m| SymbolEffect {
        blocking: true,
        width_m,
        ..base
    })
}

/// A spot to keep clear of trees, in ground metres. Control flags go here
/// once they are placed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KeepClear {
    pub centre: Point,
    pub radius: f64,
}

/// Settings for [`build_forest_with`].
#[derive(Clone, Debug, PartialEq)]
pub struct ForestConfig {
    /// Seeds every random choice. The same map and seed give the same forest.
    pub seed: u64,
    /// Chunks are squares this many metres across, on a lattice anchored at
    /// the ground origin.
    pub chunk_m: f64,
    /// Multiplies every density (1.0 is as tabled; 0.5 halves the trees,
    /// for a weaker machine). Spacing grows by its square root.
    pub density_scale: f32,
    /// Share of tall trees that are conifers, before the stand-to-stand
    /// variation.
    pub conifer_share: f32,
    /// Grow undergrowth bushes. Off leaves only trunks.
    pub undergrowth: bool,
    /// Grow vines in vineyards.
    pub vineyards: bool,
    /// Metres kept free of trees around paths, water, buildings, cliffs and
    /// boulders, beyond the thing itself.
    pub clearance_m: f64,
    /// Cell size in metres of the raster that says where each class is.
    /// Smaller is more exact at edges and costs more time and memory.
    pub mask_cell_m: f64,
    /// Places to keep free of trees.
    pub keep_clear: Vec<KeepClear>,
    /// Worker threads, or 0 for one per core.
    pub threads: usize,
}

impl Default for ForestConfig {
    fn default() -> Self {
        ForestConfig {
            seed: 0x0c07_0412,
            chunk_m: 64.0,
            density_scale: 1.0,
            conifer_share: 0.5,
            undergrowth: true,
            vineyards: true,
            clearance_m: DEFAULT_CLEARANCE_M,
            mask_cell_m: 1.0,
            keep_clear: Vec::new(),
            threads: 0,
        }
    }
}

impl ForestConfig {
    /// Keeps `radius` metres around each point free of trees.
    pub fn with_keep_clear(mut self, centres: &[Point], radius: f64) -> Self {
        self.keep_clear
            .extend(centres.iter().map(|&centre| KeepClear { centre, radius }));
        self
    }
}

/// One chunk of forest: a square of ground with its instances. Positions
/// are world coordinates, like the rest of the world.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Chunk {
    /// Chunk column: the chunk covers ground east from `x * chunk_m`.
    pub x: i32,
    /// Chunk row: the chunk covers ground north from `y * chunk_m`.
    pub y: i32,
    /// Bounding box of the instances, with their heights, in world
    /// coordinates, for culling.
    pub min: [f32; 3],
    pub max: [f32; 3],
    /// Instances by kind, indexed by [`ForestKind::index`]. `scale` is the
    /// height in metres; the model is one unit tall.
    pub instances: [Vec<Instance>; ForestKind::COUNT],
}

impl Chunk {
    /// The instances of one kind.
    pub fn get(&self, kind: ForestKind) -> &[Instance] {
        &self.instances[kind.index()]
    }

    /// Every instance in the chunk with its kind.
    pub fn iter(&self) -> impl Iterator<Item = (ForestKind, &Instance)> {
        ForestKind::ALL
            .into_iter()
            .flat_map(|k| self.get(k).iter().map(move |i| (k, i)))
    }

    pub fn len(&self) -> usize {
        self.instances.iter().map(Vec::len).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.instances.iter().all(Vec::is_empty)
    }

    fn fit_bounds(&mut self) {
        let mut lo = [f32::INFINITY; 3];
        let mut hi = [f32::NEG_INFINITY; 3];
        for (_, i) in self.iter() {
            for a in 0..3 {
                lo[a] = lo[a].min(i.position[a]);
                hi[a] = hi[a].max(i.position[a]);
            }
            hi[1] = hi[1].max(i.position[1] + i.scale);
        }
        if lo[0].is_finite() {
            self.min = lo;
            self.max = hi;
        }
    }
}

/// What one class got, for checking densities.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClassStats {
    pub class: VegClass,
    /// Ground in square metres that is this class and free of trees'
    /// exclusions (paths, water, buildings and so on, with their clearance).
    pub free_area_m2: f64,
    /// Instances grown on it, by kind.
    pub counts: [usize; ForestKind::COUNT],
}

impl ClassStats {
    pub fn trunks(&self) -> usize {
        ForestKind::ALL
            .iter()
            .filter(|k| k.is_trunk())
            .map(|k| self.counts[k.index()])
            .sum()
    }

    pub fn undergrowth(&self) -> usize {
        self.counts[ForestKind::Undergrowth.index()] + self.counts[ForestKind::Vine.index()]
    }

    /// Trunks per square metre of free ground.
    pub fn trunk_density(&self) -> f64 {
        if self.free_area_m2 > 0.0 {
            self.trunks() as f64 / self.free_area_m2
        } else {
            0.0
        }
    }

    pub fn undergrowth_density(&self) -> f64 {
        if self.free_area_m2 > 0.0 {
            self.undergrowth() as f64 / self.free_area_m2
        } else {
            0.0
        }
    }
}

/// How the forest came out, and how long each step took.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ForestStats {
    /// Every class that covers any ground, in [`VegClass::ALL`] order.
    pub classes: Vec<ClassStats>,
    /// Cells in the class mask.
    pub mask_cells: usize,
    /// Baking the mask: symbols painted, clearances grown.
    pub mask_time: Duration,
    /// Scattering all chunks, on all threads.
    pub scatter_time: Duration,
    pub threads: usize,
    /// Instances removed by [`Forest::remove_near`] so far.
    pub removed: usize,
}

/// The forest of a map: instances in chunks.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Forest {
    pub chunk_m: f64,
    /// Chunks that have at least one instance, row by row from the
    /// south-west (sorted by `y`, then `x`).
    pub chunks: Vec<Chunk>,
    pub stats: ForestStats,
}

impl Forest {
    /// The chunk at a chunk coordinate, if it has any instances.
    pub fn chunk(&self, x: i32, y: i32) -> Option<&Chunk> {
        let i = self
            .chunks
            .binary_search_by_key(&(y, x), |c| (c.y, c.x))
            .ok()?;
        Some(&self.chunks[i])
    }

    /// The chunk coordinate of a ground position.
    pub fn chunk_of(&self, ground: Point) -> (i32, i32) {
        chunk_of(ground, self.chunk_m)
    }

    /// Instances of one kind over the whole forest.
    pub fn count(&self, kind: ForestKind) -> usize {
        self.chunks.iter().map(|c| c.get(kind).len()).sum()
    }

    pub fn total(&self) -> usize {
        self.chunks.iter().map(Chunk::len).sum()
    }

    /// Removes every instance within `radius` metres (ground) of any of
    /// `centres`. For when flags are placed after the forest was built.
    /// Returns how many were removed. Chunk bounds are left as they were.
    pub fn remove_near(&mut self, centres: &[Point], radius: f64) -> usize {
        let r2 = radius * radius;
        let mut removed = 0;
        for chunk in &mut self.chunks {
            let (x0, y0) = (
                f64::from(chunk.x) * self.chunk_m - radius,
                f64::from(chunk.y) * self.chunk_m - radius,
            );
            let (x1, y1) = (
                x0 + self.chunk_m + 2.0 * radius,
                y0 + self.chunk_m + 2.0 * radius,
            );
            let near: Vec<&Point> = centres
                .iter()
                .filter(|c| c.x >= x0 && c.x <= x1 && c.y >= y0 && c.y <= y1)
                .collect();
            if near.is_empty() {
                continue;
            }
            for list in &mut chunk.instances {
                let before = list.len();
                list.retain(|i| {
                    let (gx, gy) = (f64::from(i.position[0]), -f64::from(i.position[2]));
                    near.iter()
                        .all(|c| (c.x - gx).powi(2) + (c.y - gy).powi(2) > r2)
                });
                removed += before - list.len();
            }
        }
        self.stats.removed += removed;
        removed
    }
}

fn chunk_of(p: Point, chunk_m: f64) -> (i32, i32) {
    (
        (p.x / chunk_m).floor() as i32,
        (p.y / chunk_m).floor() as i32,
    )
}

/// Builds the forest with the default settings.
pub fn build_forest(map: &Map, heights: &Grid<f32>, standard: MapStandard) -> Forest {
    build_forest_with(map, heights, standard, &ForestConfig::default())
}

/// Builds the forest: trees and undergrowth over the vegetation areas of
/// `map`, standing on `heights`. Covers the area of the height grid.
pub fn build_forest_with(
    map: &Map,
    heights: &Grid<f32>,
    standard: MapStandard,
    config: &ForestConfig,
) -> Forest {
    let cfg = Settings::new(config);
    let mut forest = Forest {
        chunk_m: cfg.chunk_m,
        ..Forest::default()
    };
    if heights.width == 0 || heights.height == 0 {
        return forest;
    }

    let t = Instant::now();
    let mask = Mask::bake(map, heights, standard, &cfg);
    forest.stats.mask_time = t.elapsed();
    forest.stats.mask_cells = mask.class.len();

    let t = Instant::now();
    let gen_ = Generator {
        mask: &mask,
        heights,
        cfg: &cfg,
        standard,
    };
    let (chunks, counts) = gen_.run(map);
    forest.stats.scatter_time = t.elapsed();
    forest.stats.threads = cfg.threads_for(chunks.len());
    forest.chunks = chunks;

    let area = mask.free_area();
    forest.stats.classes = VegClass::ALL
        .iter()
        .zip(area.iter().zip(&counts))
        .filter(|(_, (a, c))| **a > 0.0 || c.iter().any(|&n| n > 0))
        .map(|(&class, (&free_area_m2, &counts))| ClassStats {
            class,
            free_area_m2,
            counts,
        })
        .collect();
    forest
}

/// The config with its numbers made safe to use.
pub(crate) struct Settings {
    seed: u64,
    chunk_m: f64,
    density: f64,
    conifer_share: f64,
    undergrowth: bool,
    vineyards: bool,
    clearance_m: f64,
    mask_cell_m: f64,
    keep_clear: Vec<KeepClear>,
    threads: usize,
}

impl Settings {
    pub(crate) fn new(c: &ForestConfig) -> Self {
        let finite = |v: f64, lo: f64, hi: f64, fallback: f64| {
            if v.is_finite() {
                v.clamp(lo, hi)
            } else {
                fallback
            }
        };
        Settings {
            seed: c.seed,
            chunk_m: finite(c.chunk_m, 8.0, 4096.0, 64.0),
            density: finite(f64::from(c.density_scale), 0.01, 20.0, 1.0),
            conifer_share: finite(f64::from(c.conifer_share), 0.0, 1.0, 0.5),
            undergrowth: c.undergrowth,
            vineyards: c.vineyards,
            clearance_m: finite(c.clearance_m, 0.0, 10.0, DEFAULT_CLEARANCE_M),
            mask_cell_m: finite(c.mask_cell_m, 0.25, 16.0, 1.0),
            keep_clear: c
                .keep_clear
                .iter()
                .copied()
                .filter(|k| k.centre.x.is_finite() && k.centre.y.is_finite() && k.radius > 0.0)
                .collect(),
            threads: c.threads,
        }
    }

    fn threads_for(&self, jobs: usize) -> usize {
        let wanted = if self.threads == 0 {
            std::thread::available_parallelism().map_or(1, |n| n.get())
        } else {
            self.threads
        };
        wanted.clamp(1, jobs.max(1))
    }
}

/// Which class grows where: one byte per cell, 0 for ground that must stay
/// free of trees.
pub(crate) struct Mask {
    origin: Point,
    cell: f64,
    w: usize,
    h: usize,
    class: Vec<u8>,
}

impl Mask {
    pub(crate) fn bake(
        map: &Map,
        heights: &Grid<f32>,
        standard: MapStandard,
        cfg: &Settings,
    ) -> Mask {
        let cell = cfg.mask_cell_m;
        let span_x = (heights.width - 1) as f64 * heights.cell;
        let span_y = (heights.height - 1) as f64 * heights.cell;
        let w = (span_x / cell).ceil() as usize + 1;
        let h = (span_y / cell).ceil() as usize + 1;
        let like = Grid::new(heights.origin, cell, w, h, ());

        // White is forest on a bush map and open ground on a sprint map.
        let background = match standard {
            MapStandard::Isom2017 => VegClass::Unmapped,
            MapStandard::Issprom2019 => VegClass::Open,
        };
        let unmapped = SymbolEffect {
            speed: 1.0,
            ground: background as u8,
            visibility: 1.0,
            dsq: false,
            blocking: false,
            width_m: 0.0,
            clear_height_m: 0.0,
        };
        let effects: Vec<Option<SymbolEffect>> = map
            .symbols
            .iter()
            .map(|s| symbol_effect(standard, s))
            .collect();
        let r = bake(map, &like, unmapped, &|id| {
            effects.get(id.0 as usize).copied().flatten()
        });

        let mut blocked = r.blocked.data;
        let grow = (cfg.clearance_m / cell).round() as usize;
        grow_flags(&mut blocked, w, h, grow.min(4));
        let class = r
            .ground
            .data
            .iter()
            .zip(&blocked)
            .map(|(&g, &b)| if b { 0 } else { g })
            .collect();
        Mask {
            origin: heights.origin,
            cell,
            w,
            h,
            class,
        }
    }

    /// The class at a ground position, 0 if it must stay free or is off
    /// the map.
    pub(crate) fn at(&self, p: Point) -> u8 {
        let fx = ((p.x - self.origin.x) / self.cell).round();
        let fy = ((p.y - self.origin.y) / self.cell).round();
        if fx < 0.0 || fy < 0.0 || fx >= self.w as f64 || fy >= self.h as f64 {
            return 0;
        }
        self.class[fy as usize * self.w + fx as usize]
    }

    /// Free ground per class in square metres, in [`VegClass::ALL`] order.
    fn free_area(&self) -> [f64; VegClass::ALL.len()] {
        let mut cells = [0usize; VegClass::ALL.len()];
        for &c in &self.class {
            if let Some(slot) = usize::from(c).checked_sub(1).and_then(|i| cells.get_mut(i)) {
                *slot += 1;
            }
        }
        cells.map(|n| n as f64 * self.cell * self.cell)
    }

    /// Bit mask of the classes present in cells within `[x0, x1] x [y0, y1]`.
    pub(crate) fn classes_in(&self, x0: f64, y0: f64, x1: f64, y1: f64) -> u32 {
        let lo = |v: f64, o: f64, n: usize| {
            (((v - o) / self.cell).floor().max(0.0) as usize).min(n.saturating_sub(1))
        };
        let hi = |v: f64, o: f64, n: usize| {
            (((v - o) / self.cell).ceil().max(0.0) as usize).min(n.saturating_sub(1))
        };
        let (cx0, cx1) = (lo(x0, self.origin.x, self.w), hi(x1, self.origin.x, self.w));
        let (cy0, cy1) = (lo(y0, self.origin.y, self.h), hi(y1, self.origin.y, self.h));
        let mut bits = 0u32;
        for y in cy0..=cy1 {
            for &c in &self.class[y * self.w + cx0..=y * self.w + cx1] {
                bits |= 1 << c;
            }
        }
        bits
    }

    /// Ground rectangle the mask covers, as cell edges.
    pub(crate) fn extent(&self) -> (f64, f64, f64, f64) {
        (
            self.origin.x - self.cell / 2.0,
            self.origin.y - self.cell / 2.0,
            self.origin.x + (self.w as f64 - 0.5) * self.cell,
            self.origin.y + (self.h as f64 - 0.5) * self.cell,
        )
    }
}

/// Spreads set flags `r` cells in every direction (a square).
fn grow_flags(flags: &mut [bool], w: usize, h: usize, r: usize) {
    if r == 0 || w == 0 || h == 0 {
        return;
    }
    let src = flags.to_vec();
    for y in 0..h {
        for x in 0..w {
            let (a, b) = (x.saturating_sub(r), (x + r).min(w - 1));
            flags[y * w + x] = src[y * w + a..=y * w + b].iter().any(|&f| f);
        }
    }
    let src = flags.to_vec();
    for y in 0..h {
        let (a, b) = (y.saturating_sub(r), (y + r).min(h - 1));
        for x in 0..w {
            flags[y * w + x] = (a..=b).any(|yy| src[yy * w + x]);
        }
    }
}

// --- randomness -----------------------------------------------------------

pub(crate) fn splitmix(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

/// A number in 0..1 from a hash.
pub(crate) fn unit(h: u64) -> f64 {
    (h >> 11) as f64 / (1u64 << 53) as f64
}

pub(crate) fn lattice_key(ix: i64, iy: i64) -> u64 {
    (ix as u32 as u64) << 32 | iy as u32 as u64
}

/// Smooth value noise in 0..1 with features about `wavelength` metres wide.
pub(crate) fn value_noise(seed: u64, p: Point, wavelength: f64) -> f64 {
    let (fx, fy) = (p.x / wavelength, p.y / wavelength);
    let (ix, iy) = (fx.floor(), fy.floor());
    let smooth = |t: f64| t * t * (3.0 - 2.0 * t);
    let (tx, ty) = (smooth(fx - ix), smooth(fy - iy));
    let (ix, iy) = (ix as i64, iy as i64);
    let corner = |dx: i64, dy: i64| unit(splitmix(seed ^ splitmix(lattice_key(ix + dx, iy + dy))));
    let a = corner(0, 0) * (1.0 - tx) + corner(1, 0) * tx;
    let b = corner(0, 1) * (1.0 - tx) + corner(1, 1) * tx;
    a * (1.0 - ty) + b * ty
}

/// How much of the laid-down candidates stay at `p`, 0 to 1: a slow field of
/// big patches plus smaller clumps and gaps.
fn density_field(seed: u64, p: Point) -> f64 {
    let big = value_noise(seed ^ 0x7ac1, p, PATCH_WAVELENGTH_M) - 0.5;
    let small = value_noise(seed ^ 0xc1a9, p, CLUMP_WAVELENGTH_M) - 0.5;
    (FIELD_BASE + FIELD_GAIN * (0.55 * big + 0.45 * small)).clamp(FIELD_FLOOR, 1.0)
}

// --- scattering -----------------------------------------------------------

/// Expected number of candidates within the hard-core radius of a point
/// (Matern type II thinning). Higher packs trees more evenly; lower is
/// closer to random points. The radius follows from this and the density.
const CANDIDATES_PER_DISC: f64 = 1.6;
/// Most candidates one cell can hold (the Poisson tail beyond is dropped).
const MAX_PER_CELL: usize = 4;
/// Size in metres of the big patches of dense and thin forest.
const PATCH_WAVELENGTH_M: f64 = 46.0;
/// Size in metres of the small clumps and gaps.
const CLUMP_WAVELENGTH_M: f64 = 13.0;
/// Density factor of the noise field: `FIELD_BASE + FIELD_GAIN * f` clamped
/// to `FIELD_FLOOR..=1`, with `f` about -0.35 to 0.35. The densest ground
/// keeps every candidate and the gaps keep almost none.
const FIELD_BASE: f64 = 0.62;
const FIELD_GAIN: f64 = 2.4;
const FIELD_FLOOR: f64 = 0.04;
/// The average of the density factor over the forest. Candidates are laid
/// down this much denser than the target to make up for the thinning.
/// Measured on flat synthetic maps (see `density_follows_the_table`).
const FIELD_MEAN: f64 = 0.60;
/// Size of a stand of one species in metres.
const STAND_WAVELENGTH_M: f64 = 120.0;
/// Size of a grove of one species within a stand, in metres.
const GROVE_WAVELENGTH_M: f64 = 17.0;
/// Size of a patch of one age, in metres. Young patches are short, old
/// ones tall.
const AGE_WAVELENGTH_M: f64 = 32.0;
/// Share of tall trees that are still small (a suppressed understorey
/// tree), and how short they are as a share of the layer's lowest height.
const SUPPRESSED_SHARE: f64 = 0.09;
const SUPPRESSED_HEIGHT: (f64, f64) = (0.45, 0.85);
/// Conifers are this much taller than the layer's height range, broadleaf
/// trees this much shorter.
const CONIFER_TALLER: f32 = 1.1;
const BROADLEAF_SHORTER: f32 = 0.9;

struct Cand {
    p: Point,
    /// Higher wins a spacing conflict.
    prio: u32,
    /// More hash for thinning and the instance's own traits.
    h: u64,
}

struct Generator<'a> {
    mask: &'a Mask,
    heights: &'a Grid<f32>,
    cfg: &'a Settings,
    standard: MapStandard,
}

type Counts = [[usize; ForestKind::COUNT]; VegClass::ALL.len()];

impl Generator<'_> {
    fn run(&self, map: &Map) -> (Vec<Chunk>, Counts) {
        let c = self.cfg.chunk_m;
        let (ex0, ey0, ex1, ey1) = self.mask.extent();
        let (cx0, cy0) = chunk_of(Point::new(ex0, ey0), c);
        let (cx1, cy1) = chunk_of(Point::new(ex1, ey1), c);
        let jobs: Vec<(i32, i32)> = (cy0..=cy1)
            .flat_map(|y| (cx0..=cx1).map(move |x| (x, y)))
            .collect();
        let threads = self.cfg.threads_for(jobs.len());
        let next = AtomicUsize::new(0);
        let work = || {
            let mut done = Vec::new();
            let mut counts: Counts = Default::default();
            loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some(&(x, y)) = jobs.get(i) else { break };
                let chunk = self.chunk(x, y, &mut counts);
                if !chunk.is_empty() {
                    done.push(chunk);
                }
            }
            (done, counts)
        };
        let parts: Vec<(Vec<Chunk>, Counts)> = if threads <= 1 {
            vec![work()]
        } else {
            std::thread::scope(|s| {
                let handles: Vec<_> = (0..threads).map(|_| s.spawn(work)).collect();
                handles
                    .into_iter()
                    .map(|h| h.join().expect("a forest worker panicked"))
                    .collect()
            })
        };

        let mut counts: Counts = Default::default();
        let mut by_pos: BTreeMap<(i32, i32), Chunk> = BTreeMap::new();
        for (chunks, part) in parts {
            for (total, row) in counts.iter_mut().zip(part) {
                for (t, n) in total.iter_mut().zip(row) {
                    *t += n;
                }
            }
            for chunk in chunks {
                by_pos.insert((chunk.y, chunk.x), chunk);
            }
        }
        self.rows(map, &mut by_pos, &mut counts);
        let mut chunks: Vec<Chunk> = by_pos.into_values().collect();
        for chunk in &mut chunks {
            chunk.fit_bounds();
        }
        (chunks, counts)
    }

    /// Scatters every layer of every class present in one chunk.
    fn chunk(&self, cx: i32, cy: i32, counts: &mut Counts) -> Chunk {
        let c = self.cfg.chunk_m;
        let (x0, y0) = (f64::from(cx) * c, f64::from(cy) * c);
        let (x1, y1) = (x0 + c, y0 + c);
        let mut chunk = Chunk {
            x: cx,
            y: cy,
            ..Chunk::default()
        };
        let present = self.mask.classes_in(x0, y0, x1, y1);
        let keep: Vec<KeepClear> = self
            .cfg
            .keep_clear
            .iter()
            .copied()
            .filter(|k| {
                k.centre.x >= x0 - k.radius
                    && k.centre.x <= x1 + k.radius
                    && k.centre.y >= y0 - k.radius
                    && k.centre.y <= y1 + k.radius
            })
            .collect();
        for class in VegClass::ALL {
            if present & (1 << class as u8) == 0 {
                continue;
            }
            for (li, layer) in class.layers().iter().enumerate() {
                if layer.role == Role::Bush && !self.cfg.undergrowth {
                    continue;
                }
                let salt = (class as u64) << 8 | li as u64;
                self.scatter(
                    class,
                    salt,
                    layer,
                    (x0, y0, x1, y1),
                    &keep,
                    &mut chunk,
                    counts,
                );
            }
        }
        chunk
    }

    /// Scatters one layer over a chunk.
    ///
    /// This is a Matern type II hard-core process, so no trees stand
    /// closer than a minimum and there is no lattice at all: candidates are
    /// a Poisson scatter (each cell of a hashed lattice holds a hashed
    /// count at hashed positions, so the lattice never shows), and a
    /// candidate is dropped if a neighbour within the radius has a higher
    /// hashed priority. Then a slow noise field thins what is left into
    /// patches, clumps and gaps. Each candidate depends only on its own
    /// cell and its neighbours', so chunks and threads change nothing.
    #[allow(clippy::too_many_arguments)]
    fn scatter(
        &self,
        class: VegClass,
        salt: u64,
        layer: &Layer,
        (x0, y0, x1, y1): (f64, f64, f64, f64),
        keep: &[KeepClear],
        chunk: &mut Chunk,
        counts: &mut Counts,
    ) {
        let seed = splitmix(self.cfg.seed ^ splitmix(salt));
        let density = f64::from(layer.density) * self.cfg.density;
        // Retained density of the hard-core process is (1 - e^-k) / (pi r^2),
        // so this radius gives `density` before thinning by the field.
        let k = CANDIDATES_PER_DISC;
        let r2 = (1.0 - (-k).exp()) / (std::f64::consts::PI * density / FIELD_MEAN);
        let r = r2.sqrt();
        // One cell per radius: a candidate's rivals are in its 3x3 cells.
        let per_cell = k / std::f64::consts::PI;
        let mut cumulative = [0.0f64; MAX_PER_CELL];
        let mut term = (-per_cell).exp();
        let mut sum = 0.0;
        for (n, c) in cumulative.iter_mut().enumerate() {
            sum += term;
            *c = sum;
            term *= per_cell / (n + 1) as f64;
        }
        let id = class as u8;
        let cell_cands = |ix: i64, iy: i64, out: &mut [Cand; MAX_PER_CELL]| -> usize {
            let h = splitmix(seed ^ splitmix(lattice_key(ix, iy)));
            let u = unit(h);
            let n = cumulative
                .iter()
                .position(|&c| u < c)
                .unwrap_or(MAX_PER_CELL);
            for (j, slot) in out.iter_mut().enumerate().take(n) {
                let hj = splitmix(h ^ (j as u64 + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15));
                let hy = splitmix(hj);
                let hp = splitmix(hy);
                *slot = Cand {
                    p: Point::new((ix as f64 + unit(hj)) * r, (iy as f64 + unit(hy)) * r),
                    prio: (hp >> 32) as u32,
                    h: splitmix(hp),
                };
            }
            n
        };
        let blank = || Cand {
            p: Point::new(0.0, 0.0),
            prio: 0,
            h: 0,
        };

        let eps = 1e-9;
        let (ix0, ix1) = ((x0 / r).floor() as i64, ((x1 - eps) / r).floor() as i64);
        let (iy0, iy1) = ((y0 / r).floor() as i64, ((y1 - eps) / r).floor() as i64);
        let mut mine: [Cand; MAX_PER_CELL] = std::array::from_fn(|_| blank());
        let mut rivals: [Cand; MAX_PER_CELL] = std::array::from_fn(|_| blank());
        for iy in iy0..=iy1 {
            for ix in ix0..=ix1 {
                let n_mine = cell_cands(ix, iy, &mut mine);
                for c in &mine[..n_mine] {
                    if c.p.x < x0 || c.p.x >= x1 || c.p.y < y0 || c.p.y >= y1 {
                        continue;
                    }
                    if self.mask.at(c.p) != id || near_any(keep, c.p) {
                        continue;
                    }
                    if unit(splitmix(c.h ^ 0x7417)) >= density_field(seed, c.p) {
                        continue;
                    }
                    let mut beaten = false;
                    'rivals: for dy in -1..=1 {
                        for dx in -1..=1 {
                            let n_rivals = cell_cands(ix + dx, iy + dy, &mut rivals);
                            for n in &rivals[..n_rivals] {
                                if n.h == c.h {
                                    continue;
                                }
                                let d2 = (n.p.x - c.p.x).powi(2) + (n.p.y - c.p.y).powi(2);
                                if d2 < r2
                                    && (n.prio, n.h) > (c.prio, c.h)
                                    && self.mask.at(n.p) == id
                                {
                                    beaten = true;
                                    break 'rivals;
                                }
                            }
                        }
                    }
                    if beaten {
                        continue;
                    }
                    let (kind, scale, rotation) = self.traits(layer, c);
                    chunk.instances[kind.index()].push(self.instance(c.p, scale, rotation));
                    counts[usize::from(id) - 1][kind.index()] += 1;
                }
            }
        }
    }

    /// Kind, height and rotation of a candidate that grows.
    fn traits(&self, layer: &Layer, c: &Cand) -> (ForestKind, f32, f32) {
        let a = unit(splitmix(c.h ^ 1));
        let spin = unit(splitmix(c.h ^ 3)) * TAU;
        let seed = self.cfg.seed;
        // Patches of one age: young ground grows short plants, old ground
        // tall ones, and within a patch every height still varies.
        let age = value_noise(seed ^ 0xa6e5, c.p, AGE_WAVELENGTH_M);
        let age = (0.5 + 2.0 * (age - 0.5)).clamp(0.0, 1.0);
        let t = 0.55 * age + 0.45 * a;
        let mut height = f64::from(layer.height.0) + f64::from(layer.height.1 - layer.height.0) * t;
        let (kind, factor) = match layer.role {
            Role::Tall => {
                // Species run in stands of a few hundred metres, with small
                // groves of one species inside them.
                let stand = value_noise(seed ^ 0x57a2d, c.p, STAND_WAVELENGTH_M);
                let grove = value_noise(seed ^ 0x6a0e, c.p, GROVE_WAVELENGTH_M);
                let p_conifer =
                    (self.cfg.conifer_share + 1.6 * (stand - 0.5) + 2.6 * (grove - 0.5))
                        .clamp(0.0, 1.0);
                // A few tall-tree sites hold a small tree that never got
                // up to the canopy.
                if unit(splitmix(c.h ^ 5)) < SUPPRESSED_SHARE {
                    let s = SUPPRESSED_HEIGHT.0
                        + (SUPPRESSED_HEIGHT.1 - SUPPRESSED_HEIGHT.0) * unit(splitmix(c.h ^ 6));
                    height = f64::from(layer.height.0) * s;
                }
                if unit(splitmix(c.h ^ 4)) < p_conifer {
                    (ForestKind::Conifer, CONIFER_TALLER)
                } else {
                    (ForestKind::Broadleaf, BROADLEAF_SHORTER)
                }
            }
            Role::Young => (ForestKind::YoungTree, 1.0),
            Role::Bush => (ForestKind::Undergrowth, 1.0),
        };
        (kind, height as f32 * factor, spin as f32)
    }

    fn instance(&self, p: Point, scale: f32, rotation_y: f32) -> Instance {
        let h = f64::from(self.heights.sample(p));
        Instance {
            position: to_world(p, if h.is_finite() { h } else { 0.0 }),
            scale,
            rotation_y,
        }
    }

    /// Lays out orchards and vineyards, in rows along their longest edge,
    /// into the chunks.
    fn rows(&self, map: &Map, chunks: &mut BTreeMap<(i32, i32), Chunk>, counts: &mut Counts) {
        /// Stops a huge or degenerate area from running away.
        const MAX_PLANTS: f64 = 20_000_000.0;
        let k = map.metres_per_mm();
        let tol = 0.1 / k.max(1e-9);
        for obj in &map.objects {
            let sym = map.symbol(obj.symbol);
            let (Geometry::Path(path), SymbolKind::Area(_)) = (&obj.geometry, &sym.kind) else {
                continue;
            };
            let Some(class) =
                VegClass::from_code(self.standard, sym.code.major).filter(|_| !sym.hidden)
            else {
                continue;
            };
            let Some(rows) = class.rows() else { continue };
            if rows.kind == ForestKind::Vine && !self.cfg.vineyards {
                continue;
            }
            let rings: Vec<Vec<Point>> = path
                .subpaths
                .iter()
                .map(|sp| {
                    sp.flatten(tol)
                        .into_iter()
                        .map(|p| p * k)
                        .collect::<Vec<_>>()
                })
                .filter(|r| r.len() >= 3)
                .collect();
            let Some(angle) = longest_edge_angle(&rings) else {
                continue;
            };
            let (sin, cos) = angle.sin_cos();
            // Rotate so rows run along u.
            let to_uv = |p: Point| (p.x * cos + p.y * sin, -p.x * sin + p.y * cos);
            let (mut u0, mut u1, mut v0, mut v1) = (
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::INFINITY,
                f64::NEG_INFINITY,
            );
            for &p in rings.iter().flatten() {
                let (u, v) = to_uv(p);
                u0 = u0.min(u);
                u1 = u1.max(u);
                v0 = v0.min(v);
                v1 = v1.max(v);
            }
            let (along, across) = (
                rows.along / self.cfg.density.sqrt(),
                rows.across / self.cfg.density.sqrt(),
            );
            if ((u1 - u0) / along) * ((v1 - v0) / across) > MAX_PLANTS {
                continue;
            }
            let seed = splitmix(self.cfg.seed ^ splitmix(0x0c4a_2d00 | class as u64));
            let id = class as u8;
            let (j0, j1) = ((v0 / across).ceil() as i64, (v1 / across).floor() as i64);
            let (i0, i1) = ((u0 / along).ceil() as i64, (u1 / along).floor() as i64);
            for j in j0..=j1 {
                for i in i0..=i1 {
                    let h = splitmix(seed ^ splitmix(lattice_key(i, j)));
                    let (ju, jv) = (unit(h) - 0.5, unit(splitmix(h)) - 0.5);
                    let (u, v) = (
                        (i as f64 + 0.2 * ju) * along,
                        (j as f64 + 0.2 * jv) * across,
                    );
                    let p = Point::new(u * cos - v * sin, u * sin + v * cos);
                    if !inside(&rings, p)
                        || self.mask.at(p) != id
                        || near_any(&self.cfg.keep_clear, p)
                    {
                        continue;
                    }
                    let t = unit(splitmix(h ^ 7)) as f32;
                    let scale = rows.height.0 + (rows.height.1 - rows.height.0) * t;
                    let spin = (unit(splitmix(h ^ 9)) * TAU) as f32;
                    let inst = self.instance(p, scale, spin);
                    let (cx, cy) = chunk_of(p, self.cfg.chunk_m);
                    let chunk = chunks.entry((cy, cx)).or_insert_with(|| Chunk {
                        x: cx,
                        y: cy,
                        ..Chunk::default()
                    });
                    chunk.instances[rows.kind.index()].push(inst);
                    counts[usize::from(id) - 1][rows.kind.index()] += 1;
                }
            }
        }
    }
}

fn near_any(list: &[KeepClear], p: Point) -> bool {
    list.iter()
        .any(|k| (k.centre.x - p.x).powi(2) + (k.centre.y - p.y).powi(2) <= k.radius * k.radius)
}

/// Direction in radians of the longest edge of the rings.
fn longest_edge_angle(rings: &[Vec<Point>]) -> Option<f64> {
    let mut best: Option<(f64, f64)> = None;
    for ring in rings {
        for (i, &a) in ring.iter().enumerate() {
            let b = ring[(i + 1) % ring.len()];
            let len = a.distance(b);
            if len > best.map_or(0.0, |(l, _)| l) {
                best = Some((len, (b.y - a.y).atan2(b.x - a.x)));
            }
        }
    }
    best.map(|(_, angle)| angle)
}

/// Even-odd point in polygon test over several rings.
fn inside(rings: &[Vec<Point>], p: Point) -> bool {
    let mut inside = false;
    for ring in rings {
        for (i, &a) in ring.iter().enumerate() {
            let b = ring[(i + 1) % ring.len()];
            if (a.y <= p.y) != (b.y <= p.y) {
                let x = a.x + (p.y - a.y) * (b.x - a.x) / (b.y - a.y);
                if p.x < x {
                    inside = !inside;
                }
            }
        }
    }
    inside
}

#[cfg(test)]
mod tests {
    use super::*;
    use contour_map::geometry::{Segment, SubPath};
    use contour_map::symbol::{AreaSymbol, PointSymbol};
    use contour_map::{MapObject, Path, SymbolCode, SymbolId};

    const BUSH: MapStandard = MapStandard::Isom2017;
    const SPRINT: MapStandard = MapStandard::Issprom2019;

    fn area() -> SymbolKind {
        SymbolKind::Area(AreaSymbol::default())
    }
    fn line() -> SymbolKind {
        SymbolKind::Line(Box::default())
    }
    fn point() -> SymbolKind {
        SymbolKind::Point(PointSymbol::default())
    }

    fn path(points: &[(f64, f64)], closed: bool) -> Path {
        let mut sp = SubPath::new(Point::new(points[0].0, points[0].1));
        for &(x, y) in &points[1..] {
            sp.segments.push(Segment::Line(Point::new(x, y)));
        }
        sp.closed = closed;
        Path { subpaths: vec![sp] }
    }

    fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Geometry {
        Geometry::Path(path(&[(x0, y0), (x1, y0), (x1, y1), (x0, y1)], true))
    }

    fn polyline(points: &[(f64, f64)]) -> Geometry {
        Geometry::Path(path(points, false))
    }

    /// A map at 1:1000, so paper mm are ground metres. `objects` index
    /// into `symbols`.
    fn map(symbols: Vec<(u32, SymbolKind)>, objects: Vec<(u32, Geometry)>) -> Map {
        Map {
            scale: 1000.0,
            colors: Vec::new(),
            symbols: symbols
                .into_iter()
                .map(|(major, kind)| Symbol {
                    code: SymbolCode::new(major, 0),
                    name: String::new(),
                    hidden: false,
                    kind,
                })
                .collect(),
            objects: objects
                .into_iter()
                .map(|(s, geometry)| MapObject {
                    symbol: SymbolId(s),
                    geometry,
                    angle: 0.0,
                })
                .collect(),
        }
    }

    /// Ground from -half to +half metres in both directions, flat.
    fn flat(half: i32) -> Grid<f32> {
        let n = (2 * half + 1) as usize;
        Grid::new(
            Point::new(-f64::from(half), -f64::from(half)),
            1.0,
            n,
            n,
            3.0,
        )
    }

    fn ground(i: &Instance) -> Point {
        Point::new(f64::from(i.position[0]), -f64::from(i.position[2]))
    }

    fn all(f: &Forest) -> Vec<(ForestKind, Instance)> {
        f.chunks
            .iter()
            .flat_map(|c| c.iter().map(|(k, i)| (k, *i)))
            .collect()
    }

    fn trunks(f: &Forest) -> usize {
        ForestKind::ALL
            .iter()
            .filter(|k| k.is_trunk())
            .map(|&k| f.count(k))
            .sum()
    }

    /// One 200 m square of a vegetation symbol in the middle of 300 m of
    /// ground.
    fn square_of(code: u32) -> Map {
        map(
            vec![(code, area())],
            vec![(0, rect(-100.0, -100.0, 100.0, 100.0))],
        )
    }

    fn stats_of(f: &Forest, class: VegClass) -> ClassStats {
        *f.stats
            .classes
            .iter()
            .find(|c| c.class == class)
            .unwrap_or_else(|| panic!("no ground of class {class:?}"))
    }

    fn dist_to_segment(p: Point, a: Point, b: Point) -> f64 {
        let ab = b - a;
        let t = (((p.x - a.x) * ab.x + (p.y - a.y) * ab.y) / (ab.x * ab.x + ab.y * ab.y))
            .clamp(0.0, 1.0);
        p.distance(a + ab * t)
    }

    #[test]
    fn density_follows_the_table_for_every_symbol() {
        for class in VegClass::ALL {
            let code = class.code();
            if code == 0 {
                continue;
            }
            // Sparse classes need more ground to average out their patches.
            let half = if class.trunk_density() < 0.01 {
                400.0
            } else {
                150.0
            };
            let m = map(
                vec![(code, area())],
                vec![(0, rect(-half, -half, half, half))],
            );
            // Impassable vegetation (411) is a sprint symbol.
            let standard = if class == VegClass::Impassable {
                SPRINT
            } else {
                BUSH
            };
            let f = build_forest(&m, &flat(half as i32 + 50), standard);
            let s = stats_of(&f, class);
            assert!(s.free_area_m2 > 4.0 * half * half * 0.97, "{class:?}");
            for (name, got, want) in [
                ("trunks", s.trunk_density(), class.trunk_density()),
                (
                    "undergrowth",
                    s.undergrowth_density(),
                    class.undergrowth_density(),
                ),
            ] {
                if want == 0.0 {
                    assert_eq!(got, 0.0, "{class:?} {name}");
                } else {
                    assert!(
                        // The density field makes patches 40 m across, so
                        // the test square holds only a few dozen of them.
                        (got / f64::from(want) - 1.0).abs() < 0.2,
                        "{class:?} {name}: {got} against {want}"
                    );
                }
            }
        }
    }

    #[test]
    fn white_background_is_forest_at_the_white_forest_density() {
        // A map with no vegetation symbols at all: everything is white.
        let m = map(vec![], vec![]);
        let f = build_forest(&m, &flat(150), BUSH);
        let s = stats_of(&f, VegClass::Unmapped);
        let per_tree = 1.0 / s.trunk_density();
        assert!((19.0..=26.0).contains(&per_tree), "{per_tree} m2 per tree");
        assert_eq!(s.undergrowth(), 0);
        // Tall trees dominate and have a believable height.
        let tall = f.count(ForestKind::Conifer) + f.count(ForestKind::Broadleaf);
        assert!(tall as f64 > 0.8 * trunks(&f) as f64);
        for (k, i) in all(&f) {
            if matches!(k, ForestKind::Conifer | ForestKind::Broadleaf) {
                // Suppressed small trees stand among the canopy.
                assert!((5.0..=29.0).contains(&i.scale), "{}", i.scale);
            }
        }
        // The same white area under a drawn 405 is the same forest.
        let drawn = build_forest(&square_of(405), &flat(150), BUSH);
        let d = stats_of(&drawn, VegClass::White);
        assert!((d.trunk_density() / s.trunk_density() - 1.0).abs() < 0.15);
        // The area outside the drawn 405 is still white.
        assert!(stats_of(&drawn, VegClass::Unmapped).free_area_m2 > 40_000.0);
    }

    #[test]
    fn sprint_background_is_open() {
        let bare = build_forest(&map(vec![], vec![]), &flat(100), SPRINT);
        assert_eq!(bare.total(), 0);
        // Scattered trees still grow where the map draws them.
        let scattered = build_forest(&square_of(402), &flat(150), SPRINT);
        assert!(
            scattered.count(ForestKind::Conifer) + scattered.count(ForestKind::Broadleaf) > 100
        );
        let outside = all(&scattered)
            .iter()
            .filter(|(_, i)| {
                let g = ground(i);
                g.x.abs() > 100.6 || g.y.abs() > 100.6
            })
            .count();
        assert_eq!(outside, 0);
    }

    /// The vegetation classes sit on the 4xx numbers of the standard they
    /// belong to: 410 is fight vegetation in both, and 411 (impassable) is
    /// a sprint symbol that ISOM 2017-2 no longer has.
    #[test]
    fn vegetation_classes_are_the_standards_numbers() {
        use contour_map::standard::official_name;
        let table = [
            (401, "Open land", VegClass::Open),
            (
                402,
                "Open land with scattered trees",
                VegClass::OpenScattered,
            ),
            (403, "Rough open land", VegClass::Rough),
            (
                404,
                "Rough open land with scattered trees",
                VegClass::RoughScattered,
            ),
            (405, "Forest", VegClass::White),
            (406, "Vegetation: slow running", VegClass::SlowRun),
            (
                407,
                "Vegetation: slow running, good visibility",
                VegClass::SlowRunGood,
            ),
            (408, "Vegetation: walk", VegClass::Walk),
            (409, "Vegetation: walk, good visibility", VegClass::WalkGood),
            (410, "Vegetation: fight", VegClass::Fight),
            (412, "Cultivated land", VegClass::Cultivated),
            (413, "Orchard", VegClass::Orchard),
            (414, "Vineyard or similar", VegClass::Vineyard),
        ];
        for standard in [BUSH, SPRINT] {
            for (major, name, class) in table {
                assert_eq!(
                    official_name(standard, major),
                    Some(name),
                    "{standard:?} {major}"
                );
                assert_eq!(VegClass::from_code(standard, major), Some(class));
                assert_eq!(class.code(), major);
            }
        }
        assert_eq!(official_name(SPRINT, 411), Some("Impassable vegetation"));
        assert_eq!(VegClass::from_code(SPRINT, 411), Some(VegClass::Impassable));
        assert_eq!(VegClass::Impassable.code(), 411);
        assert_eq!(official_name(BUSH, 411), None);
        assert_eq!(VegClass::from_code(BUSH, 411), None);
        // Nothing outside the vegetation numbers.
        for standard in [BUSH, SPRINT] {
            for major in (0..1000).filter(|m| !(401..=414).contains(m)) {
                assert_eq!(VegClass::from_code(standard, major), None, "{major}");
            }
        }
    }

    /// Everything that keeps trees away is a symbol of its standard, or a
    /// club or unknown point in the rock and man-made ranges.
    #[test]
    fn clearings_are_on_the_standards_numbers() {
        use contour_map::standard::is_official;
        for standard in [BUSH, SPRINT] {
            for major in 0..1000 {
                for minor in [0, 1, 2] {
                    for kind in [area(), line()] {
                        let code = SymbolCode::new(major, minor);
                        if clearing(standard, code, &kind).is_some() {
                            assert!(
                                is_official(standard, major),
                                "{standard:?} {major} clears trees but isn't one of its symbols"
                            );
                        }
                    }
                    // Points: the named ones are official, the rest are the
                    // catch-all for solid objects (club symbols and the like).
                    let code = SymbolCode::new(major, minor);
                    if clearing(standard, code, &point()).is_some() && !is_official(standard, major)
                    {
                        assert!(
                            (200..=299).contains(&major) || (500..=599).contains(&major),
                            "{standard:?} {major}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn clearings_follow_the_standard_that_has_the_symbol() {
        let width = |standard, major, minor, kind: SymbolKind| {
            clearing(standard, SymbolCode::new(major, minor), &kind)
        };
        // Roads, tracks, trench, crossable watercourse and ruins: ISOM only.
        for major in [215, 304, 502, 503, 504, 514, 517] {
            assert!(width(BUSH, major, 0, line()).is_some(), "{major}");
            assert!(width(SPRINT, major, 0, line()).is_none(), "{major}");
        }
        assert!(width(BUSH, 523, 0, area()).is_some());
        assert!(width(SPRINT, 523, 0, area()).is_none());
        // Paths, and the sprint paved-area footprint lines, but not the
        // step or edge of a paved area, nor an ISOM bounding line.
        assert!(width(BUSH, 505, 0, line()).is_some());
        assert!(width(SPRINT, 501, 10, line()).is_some());
        assert!(width(SPRINT, 501, 1, line()).is_none());
        assert!(width(SPRINT, 501, 2, line()).is_none());
        assert!(width(BUSH, 501, 2, line()).is_none());
        // Cliffs, walls and fences are in both.
        for major in [201, 202, 513, 515, 516, 518] {
            assert!(width(BUSH, major, 0, line()).is_some(), "{major}");
            assert!(width(SPRINT, major, 0, line()).is_some(), "{major}");
        }
    }

    #[test]
    fn denser_symbols_have_more_trunks_and_bushes() {
        let density = |code| {
            // Impassable vegetation (411) is a sprint symbol; the rest are
            // the same in both standards.
            let standard = if code == 411 { SPRINT } else { BUSH };
            let f = build_forest(&square_of(code), &flat(150), standard);
            let s = stats_of(&f, VegClass::from_code(standard, code).unwrap());
            (s.trunk_density(), s.undergrowth_density())
        };
        let (white, _) = density(405);
        let (slow, slow_bush) = density(406);
        let (walk, walk_bush) = density(408);
        let (fight, fight_bush) = density(410);
        let (imp, imp_bush) = density(411);
        assert!(white < slow && slow < walk && walk < fight && fight < imp);
        assert!(slow_bush < walk_bush && walk_bush < fight_bush && fight_bush < imp_bush);
        // The good-visibility variants keep fewer trunks and grow low bushes.
        let (slow_good, slow_good_bush) = density(407);
        let (walk_good, walk_good_bush) = density(409);
        assert!(slow_good < slow && walk_good < walk);
        assert!(slow_good_bush >= slow_bush && walk_good_bush >= walk_bush);
        let low = |code: u32| {
            let f = build_forest(&square_of(code), &flat(150), BUSH);
            let bushes: Vec<f32> = all(&f)
                .iter()
                .filter(|(k, _)| *k == ForestKind::Undergrowth)
                .map(|(_, i)| i.scale)
                .collect();
            bushes.iter().sum::<f32>() / bushes.len() as f32
        };
        assert!(low(407) < low(406) && low(409) < low(408));
    }

    #[test]
    fn open_land_grows_no_trees_and_rough_scattered_has_a_few_bushes() {
        for code in [401, 403, 412] {
            let f = build_forest(&square_of(code), &flat(150), BUSH);
            let inside = all(&f)
                .iter()
                .filter(|(_, i)| ground(i).x.abs() < 98.0 && ground(i).y.abs() < 98.0)
                .count();
            assert_eq!(inside, 0, "{code}");
        }
        let f = build_forest(&square_of(404), &flat(150), BUSH);
        let s = stats_of(&f, VegClass::RoughScattered);
        assert!(s.counts[ForestKind::Undergrowth.index()] > 100);
        assert!(s.trunks() > 50 && s.trunk_density() < 0.01);
    }

    #[test]
    fn same_map_same_forest() {
        let m = map(
            vec![(406, area()), (505, line())],
            vec![
                (0, rect(-60.0, -60.0, 80.0, 70.0)),
                (1, polyline(&[(-100.0, -20.0), (100.0, 30.0)])),
            ],
        );
        let g = flat(100);
        let a = build_forest(&m, &g, BUSH);
        let b = build_forest(&m, &g, BUSH);
        assert!(a.total() > 1000);
        assert_eq!(a.chunks, b.chunks);
        // Thread count changes nothing.
        let one = build_forest_with(
            &m,
            &g,
            BUSH,
            &ForestConfig {
                threads: 1,
                ..ForestConfig::default()
            },
        );
        let many = build_forest_with(
            &m,
            &g,
            BUSH,
            &ForestConfig {
                threads: 5,
                ..ForestConfig::default()
            },
        );
        assert_eq!(one.chunks, many.chunks);
        assert_eq!(one.chunks, a.chunks);
        // Another seed grows a different forest of the same density.
        let other = build_forest_with(
            &m,
            &g,
            BUSH,
            &ForestConfig {
                seed: 99,
                ..ForestConfig::default()
            },
        );
        assert_ne!(other.chunks, a.chunks);
        let ratio = other.total() as f64 / a.total() as f64;
        assert!((0.95..1.05).contains(&ratio), "{ratio}");
    }

    #[test]
    fn chunking_does_not_change_the_trees() {
        let m = square_of(408);
        let g = flat(120);
        let sorted = |chunk_m| {
            let f = build_forest_with(
                &m,
                &g,
                BUSH,
                &ForestConfig {
                    chunk_m,
                    ..ForestConfig::default()
                },
            );
            let mut v: Vec<_> = all(&f)
                .iter()
                .map(|(k, i)| (*k as u8, i.position.map(f32::to_bits), i.scale.to_bits()))
                .collect();
            v.sort_unstable();
            v
        };
        assert_eq!(sorted(64.0), sorted(40.0));
    }

    #[test]
    fn nothing_grows_on_paths_water_buildings_cliffs_or_boulders() {
        let m = map(
            vec![
                (505, line()),
                (301, area()),
                (521, area()),
                (201, line()),
                (204, point()),
                (515, line()),
                (503, line()),
                (406, area()),
            ],
            vec![
                // The green is drawn after the building and the water, so
                // draw order must not matter.
                (2, rect(-30.0, -30.0, -10.0, -10.0)),
                (1, rect(10.0, 10.0, 40.0, 30.0)),
                (7, rect(-80.0, -80.0, 80.0, 0.0)),
                (0, polyline(&[(-90.0, 5.0), (0.0, 20.0), (90.0, 5.0)])),
                (3, polyline(&[(-90.0, 50.0), (90.0, 60.0)])),
                (5, polyline(&[(-50.0, -90.0), (-50.0, 90.0)])),
                (6, polyline(&[(60.0, -90.0), (60.0, 90.0)])),
                (4, Geometry::Point(Point::new(0.0, -50.0))),
                (4, Geometry::Point(Point::new(20.0, -60.0))),
                (4, Geometry::Point(Point::new(-70.0, 70.0))),
            ],
        );
        let f = build_forest(&m, &flat(100), BUSH);
        assert!(f.total() > 2500, "{}", f.total());
        let seg = |a: (f64, f64), b: (f64, f64)| (Point::new(a.0, a.1), Point::new(b.0, b.1));
        // Lines with the half width their symbol is given, and no tree may
        // be nearer than that.
        let lines = [
            (seg((-90.0, 5.0), (0.0, 20.0)), 0.75),
            (seg((0.0, 20.0), (90.0, 5.0)), 0.75),
            (seg((-90.0, 50.0), (90.0, 60.0)), 0.5),
            (seg((-50.0, -90.0), (-50.0, 90.0)), 0.2),
            (seg((60.0, -90.0), (60.0, 90.0)), 2.5),
        ];
        let boulders = [(0.0, -50.0), (20.0, -60.0), (-70.0, 70.0)];
        let inside = |p: Point, x0: f64, y0: f64, x1: f64, y1: f64| {
            p.x >= x0 && p.x <= x1 && p.y >= y0 && p.y <= y1
        };
        let mut near_a_path = 0;
        for (kind, i) in all(&f) {
            let p = ground(&i);
            for ((a, b), half) in lines {
                let d = dist_to_segment(p, a, b);
                assert!(d >= half, "{kind:?} at {p:?} is {d} m from a line");
                if kind.is_trunk() && d < half + 4.0 {
                    near_a_path += 1;
                }
            }
            assert!(!inside(p, -30.0, -30.0, -10.0, -10.0), "building");
            assert!(!inside(p, 10.0, 10.0, 40.0, 30.0), "water");
            for (bx, by) in boulders {
                assert!(p.distance(Point::new(bx, by)) >= 0.8, "boulder");
            }
        }
        // The clearing is not just everything being empty: trees come right
        // up to the edge of what they avoid, on both sides.
        assert!(near_a_path > 50, "{near_a_path}");
        let beside = |x0: f64, y0: f64, x1: f64, y1: f64| {
            all(&f)
                .iter()
                .filter(|(k, i)| k.is_trunk() && inside(ground(i), x0, y0, x1, y1))
                .count()
        };
        assert!(beside(-34.0, -34.0, -6.0, -6.0) > 0);
        assert!(beside(6.0, 6.0, 44.0, 34.0) > 0);
    }

    #[test]
    fn a_path_cuts_a_corridor_through_green() {
        // Dense vegetation with a path across: the strip is free of trees
        // and the gap is about the path plus clearance either side.
        let m = map(
            vec![(408, area()), (505, line())],
            vec![
                (0, rect(-100.0, -100.0, 100.0, 100.0)),
                (1, polyline(&[(-100.0, 0.0), (100.0, 0.0)])),
            ],
        );
        let f = build_forest(&m, &flat(100), BUSH);
        let mut nearest = f64::INFINITY;
        for (_, i) in all(&f) {
            nearest = nearest.min(ground(&i).y.abs());
        }
        assert!(nearest >= 0.75, "{nearest}");
        assert!(nearest < 3.5, "{nearest}");
    }

    #[test]
    fn trees_keep_their_spacing() {
        let f = build_forest(&square_of(405), &flat(150), BUSH);
        let pts: Vec<Point> = all(&f)
            .iter()
            .filter(|(k, _)| matches!(k, ForestKind::Conifer | ForestKind::Broadleaf))
            .map(|(_, i)| ground(i))
            .filter(|p| p.x.abs() < 98.0 && p.y.abs() < 98.0)
            .collect();
        // Cell hash lookup of nearest neighbour.
        let mut grid: std::collections::HashMap<(i32, i32), Vec<Point>> = Default::default();
        for &p in &pts {
            grid.entry(((p.x / 5.0).floor() as i32, (p.y / 5.0).floor() as i32))
                .or_default()
                .push(p);
        }
        let mut nearest = Vec::new();
        for &p in &pts {
            let (cx, cy) = ((p.x / 5.0).floor() as i32, (p.y / 5.0).floor() as i32);
            let mut best = f64::INFINITY;
            for dy in -2..=2 {
                for dx in -2..=2 {
                    for q in grid.get(&(cx + dx, cy + dy)).into_iter().flatten() {
                        if *q != p {
                            best = best.min(p.distance(*q));
                        }
                    }
                }
            }
            nearest.push(best);
        }
        let min = nearest.iter().copied().fold(f64::INFINITY, f64::min);
        let mean = nearest.iter().sum::<f64>() / nearest.len() as f64;
        // Tall trees average about 5 m apart, with clumps. The hard core
        // keeps them from sitting on top of each other, and the clumps and
        // gaps are not so big that trees stand alone.
        assert!(min > 1.8, "closest pair {min} m");
        assert!((2.5..4.5).contains(&mean), "mean nearest neighbour {mean}");
        let sparse = nearest.iter().filter(|&&d| d > 9.0).count();
        assert!(sparse * 50 < nearest.len(), "{sparse} lonely trees");
    }

    /// Directions between pairs of nearby points, as the strength of the
    /// angular harmonics of the direction (mod 180 degrees). A lattice or
    /// rows show up as a strong 2nd, 4th, 6th... harmonic; random points
    /// give about 1/sqrt(pairs).
    fn direction_harmonics(pts: &[Point], lo: f64, hi: f64) -> (usize, Vec<f64>) {
        let cell = hi;
        let mut grid: std::collections::HashMap<(i32, i32), Vec<Point>> = Default::default();
        for &p in pts {
            grid.entry(((p.x / cell).floor() as i32, (p.y / cell).floor() as i32))
                .or_default()
                .push(p);
        }
        let ks = [2.0, 4.0, 6.0, 8.0, 12.0, 16.0];
        let mut sums = vec![(0.0f64, 0.0f64); ks.len()];
        let mut pairs = 0usize;
        for &p in pts {
            let (cx, cy) = ((p.x / cell).floor() as i32, (p.y / cell).floor() as i32);
            for dy in -1..=1 {
                for dx in -1..=1 {
                    for q in grid.get(&(cx + dx, cy + dy)).into_iter().flatten() {
                        let d = p.distance(*q);
                        if d < lo || d > hi {
                            continue;
                        }
                        let a = (q.y - p.y).atan2(q.x - p.x);
                        pairs += 1;
                        for (s, k) in sums.iter_mut().zip(ks) {
                            s.0 += (k * a).cos();
                            s.1 += (k * a).sin();
                        }
                    }
                }
            }
        }
        let n = pairs.max(1) as f64;
        (pairs, sums.iter().map(|s| s.0.hypot(s.1) / n).collect())
    }

    /// How evenly points are spread: the variance over the mean of the
    /// number in each `size` metre square of a block `half` metres either
    /// side of the origin. Random points give 1, a grid or evenly spaced
    /// blue noise well under 1, and a real forest, with its clumps and
    /// gaps, over 1.
    fn fano(pts: &[Point], size: f64, half: f64) -> f64 {
        let n = (2.0 * half / size) as usize;
        let mut counts = vec![0.0f64; n * n];
        for p in pts {
            let (x, y) = ((p.x + half) / size, (p.y + half) / size);
            if x >= 0.0 && y >= 0.0 && (x as usize) < n && (y as usize) < n {
                counts[y as usize * n + x as usize] += 1.0;
            }
        }
        let mean = counts.iter().sum::<f64>() / counts.len() as f64;
        let var = counts.iter().map(|c| (c - mean).powi(2)).sum::<f64>() / counts.len() as f64;
        var / mean
    }

    #[test]
    fn trees_are_not_laid_out_like_a_grid() {
        // The first version scattered a jittered grid anchored at the origin.
        // Its trees were so evenly spaced that the forest read as a grid:
        // far fewer trees in a window than chance (variance well under the
        // mean) and no clumps or gaps. A natural forest is at least as
        // uneven as random points.
        for code in [405, 408] {
            let f = build_forest(&square_of(code), &flat(150), BUSH);
            let pts: Vec<Point> = all(&f)
                .iter()
                .filter(|(k, _)| k.is_trunk())
                .map(|(_, i)| ground(i))
                .filter(|p| p.x.abs() < 98.0 && p.y.abs() < 98.0)
                .collect();
            // The grid scored about 0.6, 0.5 and 0.8 at these sizes.
            for (size, least) in [(6.0, 0.8), (12.0, 1.1), (24.0, 1.5)] {
                let ratio = fano(&pts, size, 96.0);
                assert!(ratio > least, "{code}: variance/mean {ratio} at {size} m");
            }
            // And no direction is favoured by the pairs of trees 3 to 12 m
            // apart, which is what rows would do. Random directions put each
            // angular harmonic near 1/sqrt(pairs).
            let (pairs, h) = direction_harmonics(&pts, 3.0, 12.0);
            assert!(pairs > 8_000, "{pairs}");
            let limit = 12.0 / (pairs as f64).sqrt();
            for (k, v) in [2, 4, 6, 8, 12, 16].iter().zip(&h) {
                assert!(*v < limit, "{code}: harmonic {k} is {v}, limit {limit}");
            }
        }
    }

    #[test]
    fn chunks_hold_what_lies_in_them() {
        let m = map(
            vec![(406, area())],
            vec![(0, rect(-120.0, -120.0, 130.0, 100.0))],
        );
        // An off-centre grid so chunk coordinates are negative and positive.
        let g = Grid::new(Point::new(-133.0, -97.0), 1.0, 281, 241, 5.0f32);
        let f = build_forest(&m, &g, BUSH);
        assert_eq!(f.chunk_m, 64.0);
        assert!(f.chunks.len() >= 12);
        assert!(
            f.chunks
                .windows(2)
                .all(|w| (w[0].y, w[0].x) < (w[1].y, w[1].x))
        );
        for c in &f.chunks {
            assert!(!c.is_empty());
            for (kind, i) in c.iter() {
                let p = ground(i);
                assert_eq!(f.chunk_of(p), (c.x, c.y), "{kind:?} at {p:?}");
                for a in 0..3 {
                    assert!(c.min[a] <= i.position[a] && i.position[a] <= c.max[a]);
                }
                assert!(c.max[1] >= i.position[1] + i.scale - 1e-4);
            }
            assert!(std::ptr::eq(f.chunk(c.x, c.y).unwrap(), c));
            // World box: x east, z is minus north.
            let (x0, x1) = (f64::from(c.x) * 64.0, f64::from(c.x + 1) * 64.0);
            assert!(f64::from(c.min[0]) >= x0 && f64::from(c.max[0]) < x1);
            let (z0, z1) = (-f64::from(c.y + 1) * 64.0, -f64::from(c.y) * 64.0);
            assert!(f64::from(c.min[2]) > z0 && f64::from(c.max[2]) <= z1);
        }
        assert!(f.chunk(40, 40).is_none());
        let total: usize = f.chunks.iter().map(Chunk::len).sum();
        assert_eq!(total, f.total());
        let counted: usize = f
            .stats
            .classes
            .iter()
            .map(|c| c.counts.iter().sum::<usize>())
            .sum();
        assert_eq!(total, counted);
    }

    #[test]
    fn instances_stand_on_the_ground() {
        let mut g = flat(100);
        for y in 0..g.height {
            for x in 0..g.width {
                let p = g.position(x, y);
                g.set(x, y, (p.x * 0.3 + p.y * 0.1) as f32);
            }
        }
        let f = build_forest(&square_of(406), &g, BUSH);
        assert!(f.total() > 1000);
        for (_, i) in all(&f) {
            let want = g.sample(ground(&i));
            assert!((i.position[1] - want).abs() < 1e-4);
            assert!(i.scale.is_finite() && i.scale > 0.0);
            assert!((0.0..std::f32::consts::TAU).contains(&i.rotation_y));
        }
    }

    #[test]
    fn keep_clear_spots_stay_free() {
        let m = square_of(405);
        let g = flat(100);
        let spots = [
            Point::new(0.0, 0.0),
            Point::new(-40.5, 33.0),
            Point::new(63.9, -64.1),
        ];
        let plain = build_forest(&m, &g, BUSH);
        let near = |f: &Forest| {
            all(f)
                .iter()
                .filter(|(_, i)| spots.iter().any(|s| s.distance(ground(i)) <= 12.0))
                .count()
        };
        assert!(near(&plain) > 25);

        let cleared = build_forest_with(
            &m,
            &g,
            BUSH,
            &ForestConfig::default().with_keep_clear(&spots, 12.0),
        );
        assert_eq!(near(&cleared), 0);
        // Only those discs were touched: elsewhere it is the same forest.
        let a = all(&plain).len();
        let b = all(&cleared).len();
        assert!(a > b && a - b < 3 * 30 * 2);

        // Removing afterwards gives the same result.
        let mut after = plain.clone();
        let removed = after.remove_near(&spots, 12.0);
        assert_eq!(near(&after), 0);
        assert_eq!(removed, a - all(&after).len());
        assert_eq!(after.stats.removed, removed);
        let strip = |f: &Forest| {
            let mut v: Vec<_> = all(f)
                .iter()
                .map(|(k, i)| (*k as u8, i.position.map(f32::to_bits)))
                .collect();
            v.sort_unstable();
            v
        };
        assert_eq!(strip(&after), strip(&cleared));
    }

    #[test]
    fn orchards_and_vineyards_are_in_rows() {
        // A tilted rectangle, 100 m along its long edge at 30 degrees.
        let (sin, cos) = 30f64.to_radians().sin_cos();
        let corner = |u: f64, v: f64| (u * cos - v * sin, u * sin + v * cos);
        let ring = [
            corner(-50.0, -30.0),
            corner(50.0, -30.0),
            corner(50.0, 30.0),
            corner(-50.0, 30.0),
        ];
        let m = map(
            vec![(413, area()), (414, area())],
            vec![(0, Geometry::Path(path(&ring, true)))],
        );
        let g = flat(100);
        let f = build_forest(&m, &g, BUSH);
        let fruit: Vec<Point> = all(&f)
            .iter()
            .filter(|(k, _)| *k == ForestKind::FruitTree)
            .map(|(_, i)| ground(i))
            .collect();
        // 100 x 60 m at one tree per 5 x 6 m.
        assert!((170..=230).contains(&fruit.len()), "{}", fruit.len());
        for p in &fruit {
            let (u, v) = (p.x * cos + p.y * sin, -p.x * sin + p.y * cos);
            assert!(u.abs() <= 50.0 && v.abs() <= 30.0, "outside the orchard");
            // On a row (6 m apart, small wobble) and spaced 5 m along it.
            assert!((v - (v / 6.0).round() * 6.0).abs() < 0.7, "{v}");
            assert!((u - (u / 5.0).round() * 5.0).abs() < 0.6, "{u}");
        }

        let vineyard = map(
            vec![(414, area())],
            vec![(0, Geometry::Path(path(&ring, true)))],
        );
        let f = build_forest(&vineyard, &g, BUSH);
        let vines = f.count(ForestKind::Vine);
        assert!((1400..=1700).contains(&vines), "{vines}");
        let low = all(&f)
            .iter()
            .filter(|(k, _)| *k == ForestKind::Vine)
            .all(|(_, i)| i.scale < 1.5);
        assert!(low);
        let off = build_forest_with(
            &vineyard,
            &g,
            BUSH,
            &ForestConfig {
                vineyards: false,
                ..ForestConfig::default()
            },
        );
        assert_eq!(off.count(ForestKind::Vine), 0);
    }

    #[test]
    fn orchard_rows_stay_off_paths() {
        let m = map(
            vec![(413, area()), (505, line())],
            vec![
                (0, rect(-50.0, -50.0, 50.0, 50.0)),
                (1, polyline(&[(-60.0, 0.0), (60.0, 0.0)])),
            ],
        );
        let f = build_forest(&m, &flat(80), BUSH);
        assert!(f.count(ForestKind::FruitTree) > 150);
        for (kind, i) in all(&f) {
            if kind == ForestKind::FruitTree {
                assert!(ground(&i).y.abs() >= 0.75);
            }
        }
    }

    #[test]
    fn undergrowth_can_be_switched_off() {
        let f = build_forest_with(
            &square_of(410),
            &flat(150),
            BUSH,
            &ForestConfig {
                undergrowth: false,
                ..ForestConfig::default()
            },
        );
        assert_eq!(f.count(ForestKind::Undergrowth), 0);
        assert!(trunks(&f) > 5000);
    }

    #[test]
    fn density_scale_and_conifer_share_apply() {
        let m = square_of(405);
        let g = flat(150);
        let base = build_forest(&m, &g, BUSH);
        let half = build_forest_with(
            &m,
            &g,
            BUSH,
            &ForestConfig {
                density_scale: 0.5,
                ..ForestConfig::default()
            },
        );
        let ratio = trunks(&half) as f64 / trunks(&base) as f64;
        assert!((0.44..0.56).contains(&ratio), "{ratio}");
        let share = |conifer_share| {
            let f = build_forest_with(
                &m,
                &g,
                BUSH,
                &ForestConfig {
                    conifer_share,
                    ..ForestConfig::default()
                },
            );
            f.count(ForestKind::Conifer) as f64 / trunks(&f) as f64
        };
        let (low, mid, high) = (share(0.1), share(0.5), share(0.9));
        assert!(low < mid && mid < high, "{low} {mid} {high}");
        assert!((0.3..0.7).contains(&mid), "{mid}");
    }

    #[test]
    fn hidden_symbols_and_odd_input_are_harmless() {
        let mut m = square_of(410);
        m.symbols[0].hidden = true;
        let f = build_forest(&m, &flat(50), BUSH);
        // A hidden fight symbol isn't drawn, so the ground is white.
        assert!(
            f.stats
                .classes
                .iter()
                .all(|c| c.class == VegClass::Unmapped)
        );

        let empty = Grid::new(Point::default(), 1.0, 0, 0, 0.0f32);
        assert_eq!(build_forest(&m, &empty, BUSH).total(), 0);
        assert_eq!(build_forest(&Map::default(), &flat(40), BUSH).chunk_m, 64.0);
        let weird = ForestConfig {
            chunk_m: f64::NAN,
            density_scale: f32::INFINITY,
            mask_cell_m: -3.0,
            clearance_m: f64::NAN,
            keep_clear: vec![KeepClear {
                centre: Point::new(f64::NAN, 0.0),
                radius: 3.0,
            }],
            ..ForestConfig::default()
        };
        let f = build_forest_with(&Map::default(), &flat(40), BUSH, &weird);
        assert!(f.total() > 0);
    }

    #[test]
    fn one_tree_height_per_kind_fits_its_model() {
        let f = build_forest(&square_of(410), &flat(100), BUSH);
        for (kind, i) in all(&f) {
            match kind {
                ForestKind::Undergrowth => assert!((0.3..=3.1).contains(&i.scale)),
                ForestKind::YoungTree => assert!((2.0..=7.1).contains(&i.scale)),
                ForestKind::Conifer | ForestKind::Broadleaf => {
                    assert!((5.0..=27.0).contains(&i.scale));
                }
                _ => {}
            }
            let r = kind.trunk_radius(i.scale);
            assert_eq!(r > 0.0, kind.is_trunk());
        }
    }
}
