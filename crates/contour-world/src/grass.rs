//! Grass and plants scattered over open land, rough open land and the
//! forest floor.
//!
//! Meadow grass is a clump of real blades: thin tapered strips (two segments
//! and a point, bent a little), darker at the root and lighter at the tip,
//! with the colour in the vertices. Everything else is a plant made of
//! alpha-cutout cards (see [`crate::plants`]): bilberry shrubs, ferns,
//! saplings, sedge tufts and, on raised beds, garden ground cover. The
//! pictures are CC0 scans put together by `scripts/prepare_plant_textures.py`.
//!
//! Where it grows follows the same class raster the forest uses (see
//! [`crate::vegetation`]): open land (401), open land with scattered trees
//! (402), rough open land (403) and rough open with scattered trees (404),
//! and, on a sprint map, the open ground that is the background of the map.
//! Paved ground, buildings, water, paths and the like stay clear, so there is
//! no grass on a pavement. Rough open land is about four times as dense as
//! plain open land, taller, and mixes in low shrubs, tufts, ferns and the odd
//! sapling.
//!
//! A map has far too many clumps to keep as meshes, so the scatter is stored
//! as plain instances in small chunks (16 m by default), and the game bakes
//! the mesh of a chunk with [`bake_grass_chunk`] only while it is within about
//! 40 m of the camera ([`GRASS_VIEW_M`]), dropping it again when the camera
//! moves on. Baking a chunk takes microseconds.
//!
//! **Forest floor.** Under the trees (white forest and the greens, 405 to
//! 410) the ground gets undergrowth, in four kinds: shade tufts, ferns,
//! bilberry-like shrubs (the carpet) and saplings. White forest is a patchy
//! carpet with gaps of bare leaf litter; each green is denser and taller than
//! the one before, and 410 (fight) is a wall of shrubs and saplings (see
//! [`floor_of`]). Ferns gather in groves and the shrubs like damp ground, from
//! slow noise fields seeded by the map's seed. Nothing has collision; plants
//! only look the part (visibility and running are set by the map's symbols).
//! Bare gaps come from a third, faster noise field.
//!
//! **Raised beds.** [`plant_beds`] plants the top of each sprint raised bed
//! (olive green) with garden ground cover, low shrubs, tufts and ferns.
//!
//! Same map, same seed, same grass, whatever the thread count.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use contour_map::{Map, MapStandard, Point};
use contour_terrain::Grid;

use crate::mesh::{MeshData, to_world};
use crate::vegetation::{
    ForestConfig, Mask, Settings, VegClass, lattice_key, splitmix, unit, value_noise,
};

/// The game draws grass within this many metres of the camera.
pub const GRASS_VIEW_M: f32 = 40.0;
/// Clumps shrink to nothing over the last this many metres of that.
pub const GRASS_FADE_M: f32 = 14.0;
/// Number of kinds of clump.
pub const GRASS_KINDS: usize = 6;

/// Clumps per square metre of open land, and of rough open land, at the
/// average of the patchy density field.
const OPEN_PER_M2: f64 = 0.08;
const ROUGH_PER_M2: f64 = 0.3;
/// The most any spot can have; candidates are laid at this density and
/// thinned to the wanted one.
const MAX_PER_M2: f64 = 8.0;
/// Size of a patch of grass in the density field, in metres.
const PATCH_M: f64 = 7.0;
/// Clumps sink this far into the ground, so the terrain mesh's coarser
/// surface can't lift their feet into the air.
const SINK_M: f32 = 0.04;
/// Size in metres of the damp patches (shrubs like them), fern groves and
/// the bare gaps of the floor.
const MOIST_M: f64 = 10.0;
const FERN_M: f64 = 16.0;
const GAP_M: f64 = 3.2;

/// Clumps per square metre on a raised bed, at the average of its patchy
/// density, and what they are: garden ground cover, low shrubs, tufts, ferns.
const BED_PER_M2: f64 = 3.0;
const BED_MIX: [(ClumpKind, f64); 4] = [
    (ClumpKind::Garden, 0.42),
    (ClumpKind::Shrub, 0.22),
    (ClumpKind::Tuft, 0.24),
    (ClumpKind::Fern, 0.12),
];

/// Settings for [`build_grass`].
#[derive(Clone, Debug, PartialEq)]
pub struct GrassConfig {
    pub seed: u64,
    /// Chunks are squares this many metres across.
    pub chunk_m: f64,
    /// Multiplies the density (1.0 as tabled).
    pub density_scale: f32,
    /// Metres kept free of grass beside paths, paving and the like.
    pub clearance_m: f64,
    /// Cell size in metres of the raster that says where each class is.
    pub mask_cell_m: f64,
    /// Worker threads, or 0 for one per core.
    pub threads: usize,
}

impl Default for GrassConfig {
    fn default() -> Self {
        GrassConfig {
            seed: 0x6a55_c10b,
            chunk_m: 16.0,
            density_scale: 1.0,
            clearance_m: 0.5,
            mask_cell_m: 1.0,
            threads: 0,
        }
    }
}

/// What a clump is. The kind picks its shape and its cells of the atlas.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ClumpKind {
    /// Meadow grass on open land (vertex-coloured blades).
    #[default]
    Grass,
    /// A tuft of sedge or tall grass (cards of scanned blades).
    Tuft,
    /// A fan of arching scanned fronds.
    Fern,
    /// A bilberry-like shrub: arched cards of leafy sprig, some with berries.
    Shrub,
    /// A sapling: crossed cards of broadleaf sprig.
    Sapling,
    /// Garden ground cover with flowers (raised beds).
    Garden,
}

impl ClumpKind {
    pub const ALL: [ClumpKind; GRASS_KINDS] = [
        ClumpKind::Grass,
        ClumpKind::Tuft,
        ClumpKind::Fern,
        ClumpKind::Shrub,
        ClumpKind::Sapling,
        ClumpKind::Garden,
    ];

    /// The kinds of the forest floor, in the order of [`Floor::mix`].
    pub const FLOOR: [ClumpKind; 4] = [
        ClumpKind::Tuft,
        ClumpKind::Fern,
        ClumpKind::Shrub,
        ClumpKind::Sapling,
    ];

    pub fn name(self) -> &'static str {
        match self {
            ClumpKind::Grass => "grass",
            ClumpKind::Tuft => "tuft",
            ClumpKind::Fern => "fern",
            ClumpKind::Shrub => "shrub",
            ClumpKind::Sapling => "sapling",
            ClumpKind::Garden => "garden",
        }
    }

    /// Index into [`ClumpKind::ALL`].
    pub fn index(self) -> usize {
        self as usize
    }
}

/// One clump of grass or one plant.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Clump {
    pub kind: ClumpKind,
    /// World position of its foot.
    pub position: [f32; 3],
    /// Height and width, in metres.
    pub height: f32,
    pub width: f32,
    /// Turn about the vertical, in radians (as [`crate::Instance`]).
    pub rotation_y: f32,
    /// Brightness, 0.8 to 1.2.
    pub shade: f32,
    /// 0 for fresh green to 1 for dry and yellow.
    pub dry: f32,
}

/// The clumps of one square of ground.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GrassChunk {
    /// Chunk column and row: the chunk covers ground east and north from
    /// `x * chunk_m`, `y * chunk_m`.
    pub x: i32,
    pub y: i32,
    /// Box around the clumps (feet and tops) in world coordinates, for
    /// culling.
    pub min: [f32; 3],
    pub max: [f32; 3],
    pub clumps: Vec<Clump>,
}

/// What scattering cost, and what there is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GrassStats {
    pub chunks: usize,
    pub clumps: usize,
    /// Clumps by kind, in [`ClumpKind::ALL`] order.
    pub kinds: [usize; GRASS_KINDS],
    pub time: Duration,
}

/// Where a chunk of plants is: enough to decide whether it is near the
/// camera and to cull it, without making the plants.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ChunkInfo {
    pub x: i32,
    pub y: i32,
    /// Box around the clumps (feet and tops) in world coordinates.
    pub min: [f32; 3],
    pub max: [f32; 3],
}

/// What grows where on the land: the class raster and the numbers the
/// scatter is a pure function of.
struct Scatter {
    mask: Mask,
    seed: u64,
    density: f64,
}

/// All the grass of a map.
///
/// Millions of plants are too many to keep, and every one of them is a pure
/// function of the map, the seed and its chunk, so the scatter is not stored:
/// [`build_grass`] makes every chunk once to find where there are plants and
/// how many, and the game asks for a chunk with [`Grass::chunk`] (a fraction
/// of a millisecond) when the camera comes near. Only the raised beds' plants
/// ([`plant_beds`]) are kept.
#[derive(Clone, Default)]
pub struct Grass {
    pub chunk_m: f64,
    /// Chunks with at least one clump, sorted by row then column.
    pub chunks: Vec<ChunkInfo>,
    pub stats: GrassStats,
    scatter: Option<Arc<Scatter>>,
    /// Plants of the raised beds, by chunk, sorted by row then column.
    extra: Vec<GrassChunk>,
    /// Clumps of the scatter by kind (the stats add the beds').
    scattered: [usize; GRASS_KINDS],
}

impl std::fmt::Debug for Grass {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Grass")
            .field("chunk_m", &self.chunk_m)
            .field("chunks", &self.chunks.len())
            .field("stats", &self.stats)
            .finish()
    }
}

impl Grass {
    /// Where the chunk at a chunk coordinate is, if it has any plants.
    pub fn info(&self, x: i32, y: i32) -> Option<&ChunkInfo> {
        let i = self
            .chunks
            .binary_search_by_key(&(y, x), |c| (c.y, c.x))
            .ok()?;
        Some(&self.chunks[i])
    }

    /// The plants of the chunk at a chunk coordinate, standing on `heights`
    /// (the grid the grass was built on), or `None` if there are none. The
    /// same call gives the same plants.
    pub fn chunk(&self, x: i32, y: i32, heights: &Grid<f32>) -> Option<GrassChunk> {
        let mut clumps = Vec::new();
        if let Some(s) = &self.scatter {
            clumps = grow_clumps(&s.mask, heights, s.seed, self.chunk_m, s.density, x, y);
        }
        if let Ok(i) = self.extra.binary_search_by_key(&(y, x), |c| (c.y, c.x)) {
            clumps.extend_from_slice(&self.extra[i].clumps);
        }
        chunk_of(x, y, clumps)
    }

    /// Every chunk, made one after the other (for tests and statistics; the
    /// game asks for the few near the camera).
    pub fn all_chunks(&self, heights: &Grid<f32>) -> Vec<GrassChunk> {
        self.chunks
            .iter()
            .filter_map(|c| self.chunk(c.x, c.y, heights))
            .collect()
    }

    pub fn total(&self) -> usize {
        self.stats.clumps
    }

    /// Counts the chunks, clumps and kinds again (after beds are planted).
    fn recount(&mut self) {
        let mut kinds = self.scattered;
        for c in self.extra.iter().flat_map(|c| &c.clumps) {
            kinds[c.kind.index()] += 1;
        }
        self.stats.chunks = self.chunks.len();
        self.stats.clumps = kinds.iter().sum();
        self.stats.kinds = kinds;
    }
}

/// Bit set of the classes grass or forest floor grows on, for
/// [`Mask::classes_in`].
fn grass_bits() -> u32 {
    [
        VegClass::Open,
        VegClass::OpenScattered,
        VegClass::Rough,
        VegClass::RoughScattered,
        VegClass::Unmapped,
        VegClass::White,
        VegClass::SlowRun,
        VegClass::SlowRunGood,
        VegClass::Walk,
        VegClass::WalkGood,
        VegClass::Fight,
    ]
    .iter()
    .fold(0, |bits, &c| bits | 1 << (c as u8))
}

/// What the floor of one forest class gets.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Floor {
    /// Clumps per square metre at the average of the patchy density field
    /// (before the bare gaps take theirs).
    pub per_m2: f64,
    /// Share of shade tufts, ferns, shrubs and saplings, before the damp
    /// and fern fields shift them (sums to 1).
    pub mix: [f64; 4],
    /// Shortest and tallest shrub in metres (saplings are a little taller,
    /// tufts and ferns scale with it).
    pub shrub_m: (f64, f64),
    /// How much of the ground is bare gaps, 0 (none) to 1 (mostly).
    pub gaps: f64,
}

/// The forest floor of a vegetation class, or `None` where it has none
/// (open land has grass instead). White forest is a patchy carpet of
/// bilberry with bare leaf litter between; each green is denser and, from
/// 408, taller; 410 (fight) is the fullest. The "good visibility" greens are
/// lower.
/// **Draft: tell me what looks too bare or too busy.**
pub fn floor_of(class: u8) -> Option<Floor> {
    let is = |c: VegClass| class == c as u8;
    let floor = |per_m2, mix, shrub_m, gaps| Floor {
        per_m2,
        mix,
        shrub_m,
        gaps,
    };
    Some(if is(VegClass::Unmapped) || is(VegClass::White) {
        floor(2.0, [0.20, 0.10, 0.62, 0.08], (0.25, 0.50), 0.55)
    } else if is(VegClass::SlowRunGood) {
        floor(2.4, [0.22, 0.10, 0.60, 0.08], (0.20, 0.38), 0.40)
    } else if is(VegClass::SlowRun) {
        floor(3.2, [0.14, 0.08, 0.64, 0.14], (0.28, 0.55), 0.30)
    } else if is(VegClass::WalkGood) {
        floor(3.6, [0.18, 0.08, 0.64, 0.10], (0.25, 0.50), 0.25)
    } else if is(VegClass::Walk) {
        floor(4.6, [0.08, 0.08, 0.62, 0.22], (0.40, 0.80), 0.15)
    } else if is(VegClass::Fight) {
        floor(6.0, [0.04, 0.08, 0.54, 0.34], (0.50, 0.90), 0.05)
    } else {
        return None;
    })
}

/// Scatters grass over the open land of `map`, standing on `heights`.
pub fn build_grass(
    map: &Map,
    heights: &Grid<f32>,
    standard: MapStandard,
    config: &GrassConfig,
) -> Grass {
    let started = Instant::now();
    let chunk_m = if config.chunk_m.is_finite() {
        config.chunk_m.clamp(4.0, 256.0)
    } else {
        16.0
    };
    let mut grass = Grass {
        chunk_m,
        ..Grass::default()
    };
    if heights.width == 0 || heights.height == 0 {
        return grass;
    }
    let density = if config.density_scale.is_finite() {
        f64::from(config.density_scale).clamp(0.0, 20.0)
    } else {
        1.0
    };
    if density <= 0.0 {
        return grass;
    }
    let forest_like = ForestConfig {
        clearance_m: config.clearance_m,
        mask_cell_m: config.mask_cell_m,
        ..ForestConfig::default()
    };
    let mask = Mask::bake(map, heights, standard, &Settings::new(&forest_like));

    // The chunks the mask covers.
    let (x0, y0, x1, y1) = mask.extent();
    let (cx0, cx1) = ((x0 / chunk_m).floor() as i32, (x1 / chunk_m).floor() as i32);
    let (cy0, cy1) = ((y0 / chunk_m).floor() as i32, (y1 / chunk_m).floor() as i32);
    let columns = (cx1 - cx0 + 1).max(0) as usize;
    let jobs = columns * (cy1 - cy0 + 1).max(0) as usize;

    let wanted = if config.threads == 0 {
        std::thread::available_parallelism().map_or(1, |n| n.get())
    } else {
        config.threads
    };
    let workers = wanted.clamp(1, jobs.max(1));
    let next = AtomicUsize::new(0);
    let seed = config.seed;
    // Every chunk is made once to find where the plants are and how many
    // there are of each kind; the plants themselves are thrown away.
    let found: Vec<(ChunkInfo, [usize; GRASS_KINDS])> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..workers)
            .map(|_| {
                scope.spawn(|| {
                    let mut done = Vec::new();
                    loop {
                        let job = next.fetch_add(1, Ordering::Relaxed);
                        if job >= jobs {
                            break;
                        }
                        let cx = cx0 + (job % columns) as i32;
                        let cy = cy0 + (job / columns) as i32;
                        let clumps = grow_clumps(&mask, heights, seed, chunk_m, density, cx, cy);
                        if let Some(chunk) = chunk_of(cx, cy, clumps) {
                            let mut kinds = [0; GRASS_KINDS];
                            for c in &chunk.clumps {
                                kinds[c.kind.index()] += 1;
                            }
                            done.push((
                                ChunkInfo {
                                    x: cx,
                                    y: cy,
                                    min: chunk.min,
                                    max: chunk.max,
                                },
                                kinds,
                            ));
                        }
                    }
                    done
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|h| h.join().expect("a grass thread panicked"))
            .collect()
    });
    let mut found = found;
    found.sort_by_key(|(c, _)| (c.y, c.x));
    for (_, kinds) in &found {
        for (total, n) in grass.scattered.iter_mut().zip(kinds) {
            *total += n;
        }
    }
    grass.chunks = found.into_iter().map(|(c, _)| c).collect();
    grass.scatter = Some(Arc::new(Scatter {
        mask,
        seed,
        density,
    }));
    grass.recount();
    grass.stats.time = started.elapsed();
    grass
}

/// Where a candidate is, and so what grows there.
enum Spot {
    Open,
    Rough,
    Floor(Floor),
}

/// The clumps of the chunk at `cx`, `cy`: the same ones every time.
fn grow_clumps(
    mask: &Mask,
    heights: &Grid<f32>,
    seed: u64,
    chunk_m: f64,
    density: f64,
    cx: i32,
    cy: i32,
) -> Vec<Clump> {
    let (x0, y0) = (f64::from(cx) * chunk_m, f64::from(cy) * chunk_m);
    if mask.classes_in(x0, y0, x0 + chunk_m, y0 + chunk_m) & grass_bits() == 0 {
        return Vec::new();
    }
    let key = splitmix(seed ^ splitmix(lattice_key(i64::from(cx), i64::from(cy))));
    let candidates = (chunk_m * chunk_m * MAX_PER_M2 * density.max(1.0)).ceil() as u64;
    let mut clumps = Vec::new();
    for i in 0..candidates {
        let h = splitmix(key ^ i.wrapping_mul(0x9e37_79b9_7f4a_7c15));
        let p = Point::new(x0 + unit(h) * chunk_m, y0 + unit(splitmix(h)) * chunk_m);
        let class = mask.at(p);
        let (per_m2, spot) = match class {
            c if c == VegClass::Open as u8 || c == VegClass::OpenScattered as u8 => {
                (OPEN_PER_M2, Spot::Open)
            }
            c if c == VegClass::Rough as u8 || c == VegClass::RoughScattered as u8 => {
                (ROUGH_PER_M2, Spot::Rough)
            }
            c => match floor_of(c) {
                Some(f) => (f.per_m2, Spot::Floor(f)),
                None => continue,
            },
        };
        // Patches: the field is 0.35 to 1.65 around 1, so some ground is
        // thin and some thick; the floor also has bare gaps.
        let mut field = 0.35 + 1.3 * value_noise(seed ^ 0x91c3, p, PATCH_M);
        if let Spot::Floor(f) = &spot
            && f.gaps > 0.0
        {
            let lo = f.gaps * 0.8;
            let t = ((value_noise(seed ^ 0x6a7f, p, GAP_M) - lo) / 0.18).clamp(0.0, 1.0);
            field *= t * t * (3.0 - 2.0 * t);
        }
        let keep = per_m2 * density / (MAX_PER_M2 * density.max(1.0)) * field;
        let h2 = splitmix(h ^ 0x5bd1_e995);
        if unit(h2) >= keep {
            continue;
        }
        let h3 = splitmix(h2);
        let u = [
            unit(h3),
            unit(splitmix(h3)),
            unit(splitmix(h3 ^ 3)),
            unit(splitmix(h3 ^ 5)),
            unit(splitmix(h3 ^ 7)),
        ];
        let ground = heights.sample(p);
        let position = to_world(p, f64::from(ground - SINK_M));
        let clump = match spot {
            Spot::Floor(floor) => floor_clump(seed, p, &floor, u, position),
            Spot::Open => grass_clump(position, false, u),
            Spot::Rough => rough_clump(position, u),
        };
        clumps.push(clump);
    }
    clumps
}

/// A chunk holding `clumps`, with its box, or `None` if there are none.
fn chunk_of(x: i32, y: i32, clumps: Vec<Clump>) -> Option<GrassChunk> {
    if clumps.is_empty() {
        return None;
    }
    let mut lo = [f32::INFINITY; 3];
    let mut hi = [f32::NEG_INFINITY; 3];
    for c in &clumps {
        let (cl, ch) = c.extent();
        for a in 0..3 {
            lo[a] = lo[a].min(cl[a]);
            hi[a] = hi[a].max(ch[a]);
        }
    }
    Some(GrassChunk {
        x,
        y,
        min: lo,
        max: hi,
        clumps,
    })
}

fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

/// A clump of meadow grass (a little taller and drier on rough ground).
fn grass_clump(position: [f32; 3], rough: bool, u: [f64; 5]) -> Clump {
    let (height, width) = if rough {
        (0.35 + 0.4 * u[0], 0.5 + 0.4 * u[1])
    } else {
        (0.14 + 0.2 * u[0], 0.3 + 0.25 * u[1])
    };
    // Rough ground is drier on average, with a little spread.
    let dry = ((if rough { 0.45 } else { 0.1 }) + 0.5 * (u[3] - 0.5)).clamp(0.0, 1.0);
    Clump {
        kind: ClumpKind::Grass,
        position,
        height: height as f32,
        width: width as f32,
        rotation_y: (u[2] * std::f64::consts::TAU) as f32,
        shade: (0.8 + 0.4 * u[4]) as f32,
        dry: dry as f32,
    }
}

/// Rough open land: mostly tall grass, with tufts, low shrubs, ferns and the
/// odd sapling among it.
fn rough_clump(position: [f32; 3], u: [f64; 5]) -> Clump {
    // Choose by a number that the other draws don't use.
    let pick = unit(splitmix((u[0] * 1e9) as u64 ^ (u[1] * 1e9) as u64));
    let kind = if pick < 0.60 {
        return grass_clump(position, true, u);
    } else if pick < 0.76 {
        ClumpKind::Tuft
    } else if pick < 0.88 {
        ClumpKind::Shrub
    } else if pick < 0.94 {
        ClumpKind::Fern
    } else {
        ClumpKind::Sapling
    };
    plant(kind, position, u, (0.2, 0.45), true)
}

/// A plant of `kind` at `position` from five random numbers. `shrub_m` is the
/// range of shrub heights; the others scale with it. `dry_ok` lets tufts be dry.
fn plant(
    kind: ClumpKind,
    position: [f32; 3],
    u: [f64; 5],
    shrub_m: (f64, f64),
    dry_ok: bool,
) -> Clump {
    let tall = (shrub_m.1 / 0.4).clamp(0.8, 2.0);
    let (height, width) = match kind {
        ClumpKind::Shrub => {
            let h = lerp(shrub_m.0, shrub_m.1, u[0]);
            (h, h * (1.0 + 0.5 * u[1]) + 0.12)
        }
        ClumpKind::Sapling => {
            let h = lerp(shrub_m.0 * 1.2 + 0.05, shrub_m.1 * 1.1 + 0.05, u[0]);
            (h, h * 0.8)
        }
        ClumpKind::Tuft => (
            (0.16 + 0.2 * u[0]) * tall,
            (0.28 + 0.2 * u[1]) * tall.sqrt(),
        ),
        ClumpKind::Fern => (
            (0.24 + 0.2 * u[0]) * tall.sqrt(),
            (0.45 + 0.3 * u[1]) * tall.sqrt(),
        ),
        ClumpKind::Garden => (0.14 + 0.14 * u[0], 0.35 + 0.25 * u[1]),
        ClumpKind::Grass => (0.2, 0.3),
    };
    let shade = match kind {
        ClumpKind::Tuft | ClumpKind::Fern => 0.8 + 0.35 * u[4],
        _ => 0.85 + 0.3 * u[4],
    };
    let dry = match kind {
        ClumpKind::Tuft if dry_ok => 0.2 + 0.6 * u[3],
        ClumpKind::Tuft => 0.1 + 0.3 * u[3],
        _ => 0.15 * u[3],
    };
    Clump {
        kind,
        position,
        height: height as f32,
        width: width as f32,
        rotation_y: (u[2] * std::f64::consts::TAU) as f32,
        shade: shade as f32,
        dry: dry as f32,
    }
}

/// One plant of the forest floor at `p`, of a kind chosen from the class's
/// mix, bent by the damp and fern fields. `u` are five random numbers.
fn floor_clump(seed: u64, p: Point, floor: &Floor, u: [f64; 5], position: [f32; 3]) -> Clump {
    let moist = value_noise(seed ^ 0x77e3, p, MOIST_M);
    let fern_field = value_noise(seed ^ 0x2f1d, p, FERN_M);
    let m = &floor.mix;
    // Tufts like it drier, shrubs a little damp, ferns grow in groves.
    let w = [
        m[0] * (1.3 - 0.6 * moist),
        m[1] * (3.0 * fern_field * fern_field),
        m[2] * (0.6 + 0.8 * moist),
        m[3],
    ];
    let mut pick = u[3] * w.iter().sum::<f64>();
    let mut kind = ClumpKind::Shrub;
    for (k, weight) in ClumpKind::FLOOR.iter().zip(w) {
        if pick < weight {
            kind = *k;
            break;
        }
        pick -= weight;
    }
    // `u[3]` chose the kind; give the rest of the plant its own draw.
    let u = [u[0], u[1], u[2], unit(splitmix((u[3] * 1e9) as u64)), u[4]];
    plant(kind, position, u, floor.shrub_m, false)
}

/// Plants the tops of raised beds (the `tops` mesh of the world: flat
/// triangles at the height of the bed) with garden ground cover, low shrubs,
/// tufts and ferns, into `grass`. The same beds and seed give the same
/// plants.
pub fn plant_beds(grass: &mut Grass, tops: &MeshData, seed: u64) {
    if tops.indices.is_empty() || grass.chunk_m <= 0.0 {
        return;
    }
    let m = grass.chunk_m;
    let mut added: std::collections::BTreeMap<(i32, i32), Vec<Clump>> = Default::default();
    for (n, t) in tops.indices.as_chunks::<3>().0.iter().enumerate() {
        let [a, b, c] = [t[0], t[1], t[2]].map(|i| tops.positions[i as usize]);
        let area = ((b[0] - a[0]) * (c[2] - a[2]) - (c[0] - a[0]) * (b[2] - a[2])).abs() / 2.0;
        let key = splitmix(seed ^ 0x6be0 ^ splitmix(n as u64));
        let wanted = f64::from(area) * BED_PER_M2;
        let count = wanted.floor() as u64 + u64::from(unit(key) < wanted.fract());
        for i in 0..count {
            let h = splitmix(key ^ (i + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15));
            let (mut r1, mut r2) = (unit(h), unit(splitmix(h)));
            if r1 + r2 > 1.0 {
                (r1, r2) = (1.0 - r1, 1.0 - r2);
            }
            let (r1, r2) = (r1 as f32, r2 as f32);
            let pos = [0, 1, 2].map(|k| a[k] + (b[k] - a[k]) * r1 + (c[k] - a[k]) * r2);
            let ground = Point::new(f64::from(pos[0]), -f64::from(pos[2]));
            // A patchy bed, with gaps of bare mulch.
            let field = 0.3 + 1.4 * value_noise(seed ^ 0x5eb3, ground, 2.6);
            let h2 = splitmix(h ^ 0x5bd1_e995);
            if unit(h2) >= (field / 1.7).clamp(0.0, 1.0) {
                continue;
            }
            let h3 = splitmix(h2);
            let u = [
                unit(h3),
                unit(splitmix(h3)),
                unit(splitmix(h3 ^ 3)),
                unit(splitmix(h3 ^ 5)),
                unit(splitmix(h3 ^ 7)),
            ];
            let mut pick = unit(splitmix(h3 ^ 11)) * BED_MIX.iter().map(|b| b.1).sum::<f64>();
            let mut kind = ClumpKind::Garden;
            for (k, w) in BED_MIX {
                if pick < w {
                    kind = k;
                    break;
                }
                pick -= w;
            }
            let at = [pos[0], pos[1] - 0.02, pos[2]];
            added
                .entry((
                    (f64::from(pos[0]) / m).floor() as i32,
                    (-f64::from(pos[2]) / m).floor() as i32,
                ))
                .or_default()
                .push(plant(kind, at, u, (0.22, 0.45), false));
        }
    }
    for ((x, y), clumps) in added {
        let Some(chunk) = chunk_of(x, y, clumps) else {
            continue;
        };
        // The beds' chunk joins the scatter's, if it has one, in its box.
        let info = ChunkInfo {
            x,
            y,
            min: chunk.min,
            max: chunk.max,
        };
        match grass.chunks.binary_search_by_key(&(y, x), |c| (c.y, c.x)) {
            Ok(i) => {
                let old = grass.chunks[i];
                grass.chunks[i] = ChunkInfo {
                    min: [0, 1, 2].map(|a| old.min[a].min(info.min[a])),
                    max: [0, 1, 2].map(|a| old.max[a].max(info.max[a])),
                    ..old
                };
            }
            Err(i) => grass.chunks.insert(i, info),
        }
        match grass.extra.binary_search_by_key(&(y, x), |c| (c.y, c.x)) {
            Ok(i) => {
                let mut all = std::mem::take(&mut grass.extra[i].clumps);
                all.extend(chunk.clumps);
                if let Some(merged) = chunk_of(x, y, all) {
                    grass.extra[i] = merged;
                }
            }
            Err(i) => grass.extra.insert(i, chunk),
        }
    }
    grass.recount();
}

impl Clump {
    /// Box around the clump in world coordinates, as (min, max). Cards lean
    /// out up to about a card's length, and a card is as tall as 1.2 times
    /// the clump.
    fn extent(&self) -> ([f32; 3], [f32; 3]) {
        let [x, y, z] = self.position;
        let r = self.width * 0.6 + self.height * 1.1;
        ([x - r, y, z - r], [x + r, y + self.height * 1.4, z + r])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plants::{ATLAS_PX, CELLS, GrassMesh, GrassView, bake_grass_chunk};
    use contour_map::geometry::{Segment, SubPath};
    use contour_map::symbol::AreaSymbol;
    use contour_map::{Geometry, MapObject, Path, Symbol, SymbolCode, SymbolId, SymbolKind};

    const BUSH: MapStandard = MapStandard::Isom2017;
    const SPRINT: MapStandard = MapStandard::Issprom2019;

    fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Geometry {
        let mut sp = SubPath::new(Point::new(x0, y0));
        for (x, y) in [(x1, y0), (x1, y1), (x0, y1)] {
            sp.segments.push(Segment::Line(Point::new(x, y)));
        }
        sp.closed = true;
        Geometry::Path(Path { subpaths: vec![sp] })
    }

    /// A map at 1:1000 (paper mm are ground metres), with `objects`
    /// indexing into `symbols`.
    fn map(symbols: Vec<u32>, objects: Vec<(u32, Geometry)>) -> Map {
        Map {
            scale: 1000.0,
            colors: Vec::new(),
            symbols: symbols
                .into_iter()
                .map(|major| Symbol {
                    code: SymbolCode::new(major, 0),
                    name: String::new(),
                    hidden: false,
                    kind: SymbolKind::Area(AreaSymbol::default()),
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

    fn square_of(code: u32) -> Map {
        map(vec![code], vec![(0, rect(-100.0, -100.0, 100.0, 100.0))])
    }

    /// The clumps inside the 200 m square that `square_of` draws (the rest
    /// of the test ground is the map's white).
    fn inside(g: &Grass) -> Vec<Clump> {
        all(g)
            .into_iter()
            .flat_map(|c| c.clumps)
            .filter(|c| c.position[0].abs() <= 99.0 && c.position[2].abs() <= 99.0)
            .collect()
    }

    /// Every chunk of a grass made on flat ground (the tests' heights are
    /// flat, and the plants are the same wherever a flat ground ends).
    fn all(g: &Grass) -> Vec<GrassChunk> {
        g.all_chunks(&flat(10))
    }

    fn per_m2(g: &Grass, area: f64) -> f64 {
        inside(g).len() as f64 / area
    }

    fn grow(code: u32) -> Grass {
        build_grass(&square_of(code), &flat(150), BUSH, &GrassConfig::default())
    }

    #[test]
    fn rough_open_is_denser_and_taller_than_open() {
        let h = flat(150);
        let open = build_grass(&square_of(401), &h, BUSH, &GrassConfig::default());
        let rough = build_grass(&square_of(403), &h, BUSH, &GrassConfig::default());
        let (o, r) = (per_m2(&open, 40_000.0), per_m2(&rough, 40_000.0));
        assert!((0.04..0.13).contains(&o), "open {o}");
        assert!((0.15..0.45).contains(&r), "rough {r}");
        assert!(r > 2.5 * o);
        let mean_h = |g: &Grass| {
            let all = inside(g);
            all.iter().map(|c| c.height).sum::<f32>() / all.len() as f32
        };
        assert!(mean_h(&rough) > 1.5 * mean_h(&open));
    }

    #[test]
    fn open_land_is_grass_and_rough_land_mixes_in_plants() {
        for code in [401, 402] {
            let g = grow(code);
            let all = inside(&g);
            assert!(all.len() > 500, "{code}");
            assert!(all.iter().all(|c| c.kind == ClumpKind::Grass), "{code}");
        }
        for code in [403, 404] {
            let g = grow(code);
            let all = inside(&g);
            assert!(all.len() > 500, "{code}");
            let grass = all.iter().filter(|c| c.kind == ClumpKind::Grass).count();
            assert!(grass * 2 > all.len(), "{code}: most is still grass");
            for k in [
                ClumpKind::Tuft,
                ClumpKind::Shrub,
                ClumpKind::Fern,
                ClumpKind::Sapling,
            ] {
                assert!(g.stats.kinds[k.index()] > 20, "{code} {}", k.name());
            }
            // Beds are for the sprint maps.
            assert_eq!(g.stats.kinds[ClumpKind::Garden.index()], 0);
        }
        for code in [412, 413] {
            assert!(inside(&grow(code)).is_empty(), "{code}");
        }
        // Rough open land stays inside its square.
        let g = grow(403);
        for c in all(&g).iter().flat_map(|c| &c.clumps) {
            if c.kind == ClumpKind::Grass {
                assert!(c.position[0].abs() <= 101.0 && c.position[2].abs() <= 101.0);
            }
        }
    }

    #[test]
    fn the_greens_get_denser_and_taller_and_white_forest_has_gaps() {
        let stats = |code| {
            let g = grow(code);
            let all = inside(&g);
            let tall = all.iter().map(|c| c.height).fold(0.0, f32::max);
            (per_m2(&g, 40_000.0), tall)
        };
        let (white, slow, walk, fight) = (stats(405), stats(406), stats(408), stats(410));
        assert!(
            white.0 < slow.0 && slow.0 < walk.0 && walk.0 < fight.0,
            "{white:?} {slow:?} {walk:?} {fight:?}"
        );
        assert!((0.8..2.4).contains(&white.0), "white {white:?}");
        assert!(fight.0 > 4.0, "fight {fight:?}");
        // Taller as it gets denser, and 408 is allowed up to 0.8 m.
        assert!(
            white.1 < 0.65 && slow.1 < walk.1 && walk.1 < fight.1,
            "{white:?} {slow:?} {walk:?} {fight:?}"
        );
        assert!(walk.1 <= 1.0 && fight.1 <= 1.1, "{walk:?} {fight:?}");
        // Good visibility is lower than its plain sibling.
        assert!(stats(407).1 <= slow.1 + 1e-3 && stats(409).1 <= walk.1 + 1e-3);
        assert!(stats(407).0 > white.0 && stats(409).0 > slow.0);
        // Open land has grass, not a floor; impassable has neither.
        assert!(floor_of(VegClass::Open as u8).is_none());
        assert!(floor_of(VegClass::Impassable as u8).is_none());

        // White forest has bare gaps: some 2 m squares hold nothing.
        let g = grow(405);
        let mut cells = std::collections::HashSet::new();
        for c in inside(&g) {
            cells.insert((
                (c.position[0] / 2.0).floor() as i32,
                (c.position[2] / 2.0).floor() as i32,
            ));
        }
        let total = 100 * 100;
        assert!(
            cells.len() < total * 85 / 100,
            "{} of {total} squares planted",
            cells.len()
        );
        assert!(cells.len() > total / 3);
    }

    #[test]
    fn forest_floor_has_four_kinds_and_no_flat_patches() {
        let g = grow(405);
        for k in ClumpKind::FLOOR {
            let n = g.stats.kinds[k.index()];
            assert!(n > 200, "{} {n}", k.name());
        }
        assert_eq!(g.stats.kinds[ClumpKind::Grass.index()], 0);
        assert_eq!(g.stats.kinds[ClumpKind::Garden.index()], 0);
        assert_eq!(g.stats.kinds.iter().sum::<usize>(), g.total());
        // Shrubs are the carpet.
        let shrubs = g.stats.kinds[ClumpKind::Shrub.index()];
        assert!(shrubs * 2 > g.total(), "{shrubs} of {}", g.total());
        for c in all(&g).iter().flat_map(|c| &c.clumps) {
            assert!(
                c.height > 0.0 && c.height <= 0.6,
                "{:?} is {} m",
                c.kind,
                c.height
            );
            assert!(c.width <= 1.2);
        }
        // The same map twice is the same floor.
        assert_eq!(all(&g), all(&grow(405)));
    }

    #[test]
    fn sprint_background_is_grass_but_paving_and_buildings_are_not() {
        let h = flat(100);
        let bare = map(vec![], vec![]);
        let g = build_grass(&bare, &h, SPRINT, &GrassConfig::default());
        assert!(per_m2(&g, 40_000.0) > 0.04);
        // A paved square (501) and a building (521) in the middle.
        let m = map(
            vec![501, 521],
            vec![
                (0, rect(-30.0, -30.0, 0.0, 30.0)),
                (1, rect(10.0, -30.0, 30.0, 30.0)),
            ],
        );
        let g = build_grass(&m, &h, SPRINT, &GrassConfig::default());
        for c in all(&g).iter().flat_map(|c| &c.clumps) {
            let (x, n) = (c.position[0], -c.position[2]);
            let in_paving = (-30.0..=0.0).contains(&x) && (-30.0..=30.0).contains(&n);
            let in_building = (10.0..=30.0).contains(&x) && (-30.0..=30.0).contains(&n);
            assert!(!in_paving && !in_building, "grass at {x}, {n}");
        }
        assert!(g.total() > 1000);
    }

    #[test]
    fn plants_stand_on_the_ground_and_chunks_hold_their_clumps() {
        let mut h = flat(150);
        for y in 0..h.height {
            for x in 0..h.width {
                let e = h.position(x, y).x;
                h.set(x, y, (3.0 + 0.05 * e) as f32);
            }
        }
        for code in [403, 408] {
            let g = build_grass(&square_of(code), &h, BUSH, &GrassConfig::default());
            assert!(g.stats.chunks == g.chunks.len() && g.stats.clumps == g.total());
            let made = g.all_chunks(&h);
            assert_eq!(made.len(), g.chunks.len());
            for (chunk, info) in made.iter().zip(&g.chunks) {
                assert_eq!(
                    (chunk.x, chunk.y, chunk.min, chunk.max),
                    (info.x, info.y, info.min, info.max)
                );
            }
            let m = 16.0;
            for chunk in &made {
                assert!(!chunk.clumps.is_empty());
                for c in &chunk.clumps {
                    // The test ground ends at 150 m and the heights clamp there.
                    if c.position[0].abs() > 148.0 || c.position[2].abs() > 148.0 {
                        continue;
                    }
                    let east = f64::from(c.position[0]);
                    let north = -f64::from(c.position[2]);
                    assert!(
                        east >= f64::from(chunk.x) * m - 1e-3 && east <= f64::from(chunk.x + 1) * m
                    );
                    assert!(
                        north >= f64::from(chunk.y) * m - 1e-3
                            && north <= f64::from(chunk.y + 1) * m
                    );
                    // Within a few centimetres of the surface.
                    let surface = 3.0 + 0.05 * east as f32;
                    assert!(
                        (c.position[1] - (surface - SINK_M)).abs() < 0.01,
                        "{c:?} {surface}"
                    );
                    for a in 0..3 {
                        assert!(
                            c.position[a] >= chunk.min[a] - 1e-4
                                && c.position[a] <= chunk.max[a] + 1e-4
                        );
                    }
                    assert!(chunk.max[1] >= c.position[1] + c.height - 1e-4);
                }
                assert!(g.info(chunk.x, chunk.y).is_some());
            }
            assert!(g.info(999, 999).is_none() && g.chunk(999, 999, &h).is_none());
        }
    }

    #[test]
    fn the_same_map_gives_the_same_grass_on_any_number_of_threads() {
        let h = flat(120);
        let m = square_of(403);
        let with = |threads, seed| {
            build_grass(
                &m,
                &h,
                BUSH,
                &GrassConfig {
                    threads,
                    seed,
                    ..GrassConfig::default()
                },
            )
        };
        let seed = GrassConfig::default().seed;
        assert_eq!(all(&with(1, seed)), all(&with(4, seed)));
        assert_ne!(all(&with(1, seed)), all(&with(1, 1)));
    }

    #[test]
    fn density_scale_zero_means_none() {
        let g = build_grass(
            &square_of(403),
            &flat(60),
            BUSH,
            &GrassConfig {
                density_scale: 0.0,
                ..GrassConfig::default()
            },
        );
        assert_eq!(g.total(), 0);
    }

    fn one(kind: ClumpKind, height: f32, width: f32) -> GrassChunk {
        GrassChunk {
            x: 0,
            y: 0,
            min: [0.0; 3],
            max: [1.0; 3],
            clumps: vec![Clump {
                kind,
                position: [5.0, 2.0, -3.0],
                height,
                width,
                rotation_y: 0.7,
                shade: 1.0,
                dry: 0.0,
            }],
        }
    }

    fn check_mesh(m: &GrassMesh) {
        assert_eq!(m.normals.len(), m.positions.len());
        assert_eq!(m.colors.len(), m.positions.len());
        assert_eq!(m.uvs.len(), m.positions.len());
        assert!(m.indices.len().is_multiple_of(3));
        assert!(m.indices.iter().all(|&i| (i as usize) < m.positions.len()));
        // Every uv is inside the atlas, inside one of its cells.
        for uv in &m.uvs {
            let (x, y) = (uv[0] * ATLAS_PX, uv[1] * ATLAS_PX);
            assert!(
                CELLS
                    .iter()
                    .any(|&(cx, cy, w, h)| x >= cx && x <= cx + w && y >= cy && y <= cy + h),
                "{uv:?}"
            );
        }
        // No degenerate (zero area) triangles.
        let sub = |a: [f32; 3], b: [f32; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
        for t in m.indices.chunks(3) {
            let a = m.positions[t[0] as usize];
            let u = sub(m.positions[t[1] as usize], a);
            let v = sub(m.positions[t[2] as usize], a);
            let cross = [
                u[1] * v[2] - u[2] * v[1],
                u[2] * v[0] - u[0] * v[2],
                u[0] * v[1] - u[1] * v[0],
            ];
            assert!(cross.iter().map(|x| x * x).sum::<f32>() > 1e-14, "{t:?}");
        }
    }

    #[test]
    fn a_grass_clump_is_tapered_blades_in_vertex_colour() {
        let chunk = one(ClumpKind::Grass, 0.5, 0.6);
        let m = bake_grass_chunk(&chunk, None);
        check_mesh(&m);
        // 0.6 m wide is 10 blades of 5 vertices and 3 triangles.
        assert_eq!((m.vertex_count(), m.triangle_count()), (50, 30));
        // Blades sample the solid white cell (the last two columns of the
        // table are the white block's x range).
        assert!(m.uvs.iter().all(|uv| uv == &m.uvs[0]));
        let (wx, wy, ww, wh) = CELLS[17];
        let (x, y) = (m.uvs[0][0] * ATLAS_PX, m.uvs[0][1] * ATLAS_PX);
        assert!(x > wx && x < wx + ww && y > wy && y < wy + wh);
        // Feet on the ground, no blade taller than the clump.
        let (lo, hi) = m
            .positions
            .iter()
            .fold((f32::MAX, f32::MIN), |(l, h), p| (l.min(p[1]), h.max(p[1])));
        assert!((lo - 2.0).abs() < 1e-5, "{lo}");
        assert!(hi > 2.3 && hi <= 2.0 + 0.5 * 1.15 + 1e-4, "{hi}");
        // Everything stays near the clump.
        for p in &m.positions {
            assert!((p[0] - 5.0).abs() < 0.6 && (p[2] + 3.0).abs() < 0.6);
        }
        // Darker at the root than the tip (vertex 4 is the first tip);
        // dry grass is yellower.
        let green = |i: usize| m.colors[i][1];
        assert!(green(0) < green(4) && green(2) < green(4));
        let dry = bake_grass_chunk(
            &GrassChunk {
                clumps: vec![Clump {
                    dry: 1.0,
                    ..chunk.clumps[0]
                }],
                ..chunk.clone()
            },
            None,
        );
        assert!(dry.colors[4][0] / dry.colors[4][1] > m.colors[4][0] / m.colors[4][1]);
        // Same clump, same blades.
        assert_eq!(m, bake_grass_chunk(&chunk, None));
    }

    #[test]
    fn plants_shrink_to_nothing_at_the_edge_and_are_simpler_far_off() {
        for kind in ClumpKind::ALL {
            let chunk = one(kind, 0.5, 0.6);
            let at = |d: f32| {
                let view = GrassView {
                    eye: [5.0 - d, 1.7, -3.0],
                };
                bake_grass_chunk(&chunk, Some(&view))
            };
            let tallest =
                |m: &GrassMesh| m.positions.iter().map(|p| p[1] - 2.0).fold(0.0, f32::max);
            let (near, mid, far, edge, gone) =
                (at(5.0), at(18.0), at(30.0), at(38.0), at(GRASS_VIEW_M));
            for m in [&near, &mid, &far, &edge] {
                check_mesh(m);
            }
            let n = kind.name();
            // Fewer triangles farther off.
            assert!(mid.triangle_count() > 0, "{n}");
            assert!(mid.triangle_count() <= near.triangle_count(), "{n}");
            assert!(far.triangle_count() < near.triangle_count(), "{n}");
            assert!(far.triangle_count() > 0, "{n}");
            // Full height until the fade starts, then it shrinks smoothly.
            assert!((tallest(&mid) - tallest(&near)).abs() < 0.2, "{n}");
            assert!(tallest(&far) < tallest(&mid), "{n}");
            assert!(tallest(&edge) < 0.5 * tallest(&far), "{n}");
            assert!(tallest(&edge) > 0.0, "{n}");
            // Gone at the edge.
            assert_eq!(gone.triangle_count(), 0, "{n}");
            // And smooth: a step of a metre never changes the height much.
            let mut last = tallest(&at(24.0));
            for i in 1..=16 {
                let t = tallest(&at(24.0 + i as f32));
                assert!((last - t).abs() < 0.25, "{n} {i}: {last} to {t}");
                last = t;
            }
        }
    }

    #[test]
    fn plants_are_textured_cards_inside_their_box_and_darker_at_the_root() {
        for kind in [
            ClumpKind::Tuft,
            ClumpKind::Fern,
            ClumpKind::Shrub,
            ClumpKind::Sapling,
            ClumpKind::Garden,
        ] {
            for (height, width) in [(0.2, 0.4), (0.45, 0.6), (0.8, 0.9)] {
                let chunk = one(kind, height, width);
                let m = bake_grass_chunk(&chunk, None);
                check_mesh(&m);
                let n = kind.name();
                assert!(m.triangle_count() >= 4, "{n}");
                let (lo, hi) = chunk.clumps[0].extent();
                for p in &m.positions {
                    for a in 0..3 {
                        assert!(
                            p[a] >= lo[a] - 1e-4 && p[a] <= hi[a] + 1e-4,
                            "{n} {height}: {p:?} outside {lo:?} {hi:?}"
                        );
                    }
                }
                // Standing on the ground, not under it.
                assert!(m.positions.iter().all(|p| p[1] >= 2.0 - 1e-5), "{n}");
                // Darkest at the root.
                let dark = m.colors.iter().map(|c| c[1]).fold(f32::MAX, f32::min);
                let light = m.colors.iter().map(|c| c[1]).fold(0.0, f32::max);
                assert!(dark < 0.5 * light, "{n}: {dark} {light}");
                // Normals mostly up, and the same bake twice is the same.
                assert!(m.normals.iter().all(|n| n[1] > 0.85));
                assert_eq!(m, bake_grass_chunk(&chunk, None));
            }
        }
        // A frond doesn't pick a cell of another kind.
        let fern = bake_grass_chunk(&one(ClumpKind::Fern, 0.4, 0.6), None);
        for uv in &fern.uvs {
            let y = uv[1] * ATLAS_PX;
            let x = uv[0] * ATLAS_PX;
            assert!(y > 1536.0 && x < 960.0, "{uv:?}");
        }
        // Dry tufts use the dry cells.
        let mut dry = one(ClumpKind::Tuft, 0.4, 0.5);
        dry.clumps[0].dry = 0.9;
        let m = bake_grass_chunk(&dry, None);
        assert!(
            m.uvs
                .iter()
                .all(|uv| uv[1] * ATLAS_PX > 1536.0 && uv[0] * ATLAS_PX > 1088.0)
        );
    }

    #[test]
    fn raised_beds_are_planted_on_their_tops() {
        // A flat 10 by 10 m top at 1.2 m.
        let top = MeshData {
            positions: vec![
                [0.0, 1.2, 0.0],
                [10.0, 1.2, 0.0],
                [10.0, 1.2, -10.0],
                [0.0, 1.2, -10.0],
            ],
            normals: vec![[0.0, 1.0, 0.0]; 4],
            uvs: vec![[0.0; 2]; 4],
            colors: Vec::new(),
            indices: vec![0, 1, 2, 0, 2, 3],
        };
        let mut g = Grass {
            chunk_m: 16.0,
            ..Grass::default()
        };
        plant_beds(&mut g, &top, 7);
        let n = g.total();
        // 100 m2 at 3 a square metre, thinned by the patchy field.
        assert!((100..330).contains(&n), "{n}");
        assert_eq!(g.stats.clumps, n);
        for c in all(&g).iter().flat_map(|c| &c.clumps) {
            assert!(c.position[0] >= 0.0 && c.position[0] <= 10.0, "{c:?}");
            assert!(c.position[2] <= 0.0 && c.position[2] >= -10.0, "{c:?}");
            assert!((c.position[1] - 1.18).abs() < 1e-4);
            assert!(c.height <= 0.5);
            assert_ne!(c.kind, ClumpKind::Grass);
        }
        assert!(g.stats.kinds[ClumpKind::Garden.index()] > 10);
        assert!(g.stats.kinds[ClumpKind::Tuft.index()] > 3);
        // The same beds and seed, the same plants; no beds, no plants.
        let mut again = Grass {
            chunk_m: 16.0,
            ..Grass::default()
        };
        plant_beds(&mut again, &top, 7);
        assert_eq!(all(&g), all(&again));
        let mut none = Grass {
            chunk_m: 16.0,
            ..Grass::default()
        };
        plant_beds(&mut none, &MeshData::default(), 7);
        assert_eq!(none.total(), 0);
        // Added to a chunk that is already there, it keeps what it had.
        let mut both = grow_small();
        let before = both.total();
        plant_beds(&mut both, &top, 7);
        assert_eq!(both.total(), before + n);
        let chunk_ys: Vec<_> = both.chunks.iter().map(|c| (c.y, c.x)).collect();
        assert!(
            chunk_ys.windows(2).all(|w| w[0] < w[1]),
            "sorted and unique"
        );
    }

    fn grow_small() -> Grass {
        let h = flat(30);
        build_grass(&square_of(403), &h, BUSH, &GrassConfig::default())
    }
}
