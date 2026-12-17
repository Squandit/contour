//! Meshes for the forest, one merged mesh per chunk, layer and material.
//!
//! Drawing 650 000 trees as 650 000 entities would drown any engine, so the
//! instance transforms are baked into the vertices instead. A chunk's trees
//! (conifers, broadleaves, young trees, fruit trees) become one set of
//! meshes, and its undergrowth (bushes, vines) another, so the game can hide
//! the undergrowth sooner than the trees. Within a layer there is one mesh
//! per [`ForestMaterial`]: one for each kind of bark, one for conifer
//! foliage, one for broadleaf foliage, and a plain vertex-colour one.
//!
//! # Two levels of detail
//!
//! [`bake_forest`] makes the far version of every chunk, once, when the map
//! loads. It is cheap: a tall tree is a textured five-sided trunk and about
//! twenty crossed or folded leaf cards. [`bake_chunk_near`] makes the near
//! version of one chunk, on demand, for the chunks around the camera (the
//! game swaps it in for the far one): ten-sided trunks with root flare and
//! bark that follows the bow, dead stubs and limbs as real geometry, and
//! hundreds of small leaf cards or tiers of needle sprays. Both are built
//! from the same per-tree numbers (hashed from the position), so a tree
//! has the same shape, lean, colour and bark offset at both levels and the
//! swap is a change of detail, not of tree.
//!
//! The far version of young trees and bushes (the bulk of a bush map, about
//! 840 000 of 900 000 plants at Puit de Laven) stays the old vertex-colour
//! blob: they are small, and the budget is for the tall trees.
//!
//! # Foliage
//!
//! Crowns are cut-out cards (alpha mask in the game) textured from
//! `foliage_conifer.png` (sprays of needles) and `foliage_broadleaf.png`
//! (clusters of leaf scans), see [`crate::tree_atlas`]. Conifers have tiers
//! of drooping, folded spray cards round the trunk; broadleaf trees have
//! cards scattered through a few ellipsoids that give the crown its shape.
//! Vertex colours darken the inside and underside of a crown and lighten
//! its rim and top; the texture's mean colour is divided out, so a tree's
//! colour is still its model colour times a per-tree tint.
//!
//! # Trunks
//!
//! Trunks use a tiling bark texture (one tile is 1.2 m), wrapped round the
//! trunk a whole number of times and offset per tree. Trunk radius comes
//! from [`ForestKind::trunk_radius`], so what is drawn is what a collision
//! test would use (the root flare reaches a little past it at the ground).
//!
//! | kind | shapes |
//! |---|---|
//! | conifer | layered spruce, slender fir, pine with a high crown, broad spruce |
//! | broadleaf | clumped oak, spreading, tall oval, slender birch with pale bark |
//! | young tree | round, sapling cone, thin sapling |
//! | fruit tree | round, flat |
//! | undergrowth, vine | one bush shape |
//!
//! Engine-free, like the rest of this crate: the game turns a
//! [`ColoredMesh`] into its own mesh type.

use std::f32::consts::{PI, TAU};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use crate::build::Instance;
use crate::tree_atlas::{
    BARK_BIRCH_MEAN, BARK_OAK_MEAN, BARK_PINE_MEAN, BARK_SPRUCE_MEAN, BARK_TILE_M, BROADLEAF_ATLAS,
    BROADLEAF_MEAN, CONIFER_ATLAS, CONIFER_MEAN, Cell, FIR_BRANCHES, FIR_SPRAYS, LeafFamily,
    PINE_BRANCH, PINE_SPRAYS,
};
use crate::vegetation::{Chunk, Forest, ForestKind};

/// Which of a chunk's two sets of meshes a piece is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ForestLayer {
    /// Conifers, broadleaves, young trees and fruit trees.
    Trees,
    /// Undergrowth and vines: only worth drawing close up.
    Low,
}

impl ForestLayer {
    pub fn of(kind: ForestKind) -> ForestLayer {
        match kind {
            ForestKind::Undergrowth | ForestKind::Vine => ForestLayer::Low,
            _ => ForestLayer::Trees,
        }
    }
}

/// What a piece is drawn with: the game keeps one material for each.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ForestMaterial {
    /// Vertex colour only, no texture.
    Plain,
    /// `bark_spruce.png`, opaque, tiling.
    BarkSpruce,
    /// `bark_pine.png`.
    BarkPine,
    /// `bark_oak.png`.
    BarkOak,
    /// `bark_birch.png`.
    BarkBirch,
    /// `foliage_conifer.png`, alpha mask.
    Conifer,
    /// `foliage_broadleaf.png`, alpha mask.
    Broadleaf,
}

impl ForestMaterial {
    pub const COUNT: usize = 7;
    pub const ALL: [ForestMaterial; Self::COUNT] = [
        ForestMaterial::Plain,
        ForestMaterial::BarkSpruce,
        ForestMaterial::BarkPine,
        ForestMaterial::BarkOak,
        ForestMaterial::BarkBirch,
        ForestMaterial::Conifer,
        ForestMaterial::Broadleaf,
    ];

    pub fn index(self) -> usize {
        self as usize
    }

    /// Whether meshes of this material carry UV coordinates.
    pub fn textured(self) -> bool {
        self != ForestMaterial::Plain
    }

    /// Whether this is one of the four bark materials (which have normal
    /// maps, `<texture>_normal.png`, and so need tangents).
    pub fn bark(self) -> bool {
        matches!(
            self,
            ForestMaterial::BarkSpruce
                | ForestMaterial::BarkPine
                | ForestMaterial::BarkOak
                | ForestMaterial::BarkBirch
        )
    }

    /// Whether the texture is cut out (alpha mask) rather than opaque.
    pub fn cutout(self) -> bool {
        matches!(self, ForestMaterial::Conifer | ForestMaterial::Broadleaf)
    }

    /// File name of the texture in the game's `assets/textures/`, if any.
    pub fn texture(self) -> Option<&'static str> {
        match self {
            ForestMaterial::Plain => None,
            ForestMaterial::BarkSpruce => Some("bark_spruce.png"),
            ForestMaterial::BarkPine => Some("bark_pine.png"),
            ForestMaterial::BarkOak => Some("bark_oak.png"),
            ForestMaterial::BarkBirch => Some("bark_birch.png"),
            ForestMaterial::Conifer => Some("foliage_conifer.png"),
            ForestMaterial::Broadleaf => Some("foliage_broadleaf.png"),
        }
    }

    fn mean(self) -> [f32; 3] {
        match self {
            ForestMaterial::Plain => [1.0; 3],
            ForestMaterial::BarkSpruce => BARK_SPRUCE_MEAN,
            ForestMaterial::BarkPine => BARK_PINE_MEAN,
            ForestMaterial::BarkOak => BARK_OAK_MEAN,
            ForestMaterial::BarkBirch => BARK_BIRCH_MEAN,
            ForestMaterial::Conifer => CONIFER_MEAN,
            ForestMaterial::Broadleaf => BROADLEAF_MEAN,
        }
    }
}

/// An indexed triangle list with a colour per vertex (linear RGBA) and, for
/// textured materials, a UV per vertex. Triangles are counter-clockwise seen
/// from outside, like [`crate::MeshData`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ColoredMesh {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub colors: Vec<[f32; 4]>,
    /// One per vertex, or empty for a mesh with no texture.
    pub uvs: Vec<[f32; 2]>,
    pub indices: Vec<u32>,
}

impl ColoredMesh {
    pub fn vertex_count(&self) -> usize {
        self.positions.len()
    }

    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }

    pub fn is_empty(&self) -> bool {
        self.indices.is_empty()
    }

    /// The box around the vertices, or `None` for an empty mesh.
    pub fn bounds(&self) -> Option<([f32; 3], [f32; 3])> {
        let first = *self.positions.first()?;
        let (mut lo, mut hi) = (first, first);
        for p in &self.positions {
            for a in 0..3 {
                lo[a] = lo[a].min(p[a]);
                hi[a] = hi[a].max(p[a]);
            }
        }
        Some((lo, hi))
    }

    fn push(&mut self, p: [f32; 3], n: [f32; 3], c: [f32; 3], uv: Option<[f32; 2]>) -> u32 {
        self.positions.push(p);
        self.normals.push(normalised(n));
        self.colors.push([c[0], c[1], c[2], 1.0]);
        if let Some(uv) = uv {
            self.uvs.push(uv);
        }
        (self.positions.len() - 1) as u32
    }

    /// Adds a triangle wound so that its face looks the way `toward` points.
    fn tri_toward(&mut self, a: u32, b: u32, c: u32, toward: [f32; 3]) {
        let p = |i: u32| self.positions[i as usize];
        let n = cross(sub(p(b), p(a)), sub(p(c), p(a)));
        if dot(n, toward) >= 0.0 {
            self.indices.extend_from_slice(&[a, b, c]);
        } else {
            self.indices.extend_from_slice(&[a, c, b]);
        }
    }
}

/// One layer and material of one chunk, ready to draw as a single entity.
#[derive(Clone, Debug, PartialEq)]
pub struct ForestPiece {
    /// Chunk column and row, as in [`Chunk`].
    pub x: i32,
    pub y: i32,
    pub layer: ForestLayer,
    pub material: ForestMaterial,
    /// Box around the mesh in world coordinates, for culling.
    pub min: [f32; 3],
    pub max: [f32; 3],
    pub mesh: ColoredMesh,
}

/// What baking cost.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BakeStats {
    pub pieces: usize,
    pub vertices: usize,
    pub triangles: usize,
    pub time: Duration,
    pub threads: usize,
}

/// A forest turned into meshes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ForestMeshes {
    pub pieces: Vec<ForestPiece>,
    pub stats: BakeStats,
}

/// How much detail to build.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lod {
    /// Cheap, for the whole forest at once.
    Far,
    /// Rich, for the trees around the camera.
    Near,
}

type V3 = [f32; 3];

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn scale(a: V3, k: f32) -> V3 {
    [a[0] * k, a[1] * k, a[2] * k]
}

fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn normalised(v: V3) -> V3 {
    let l = dot(v, v).sqrt();
    if l > 1e-9 {
        [v[0] / l, v[1] / l, v[2] / l]
    } else {
        [0.0, 1.0, 0.0]
    }
}

fn linear(c: V3) -> V3 {
    c.map(|v| v.powf(2.2))
}

fn mul3(a: V3, b: V3) -> V3 {
    [a[0] * b[0], a[1] * b[1], a[2] * b[2]]
}

fn div3(a: V3, b: V3) -> V3 {
    [a[0] / b[0], a[1] / b[1], a[2] / b[2]]
}

/// A small random number generator, seeded from a tree's hash, so the same
/// tree always grows the same way.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Rng {
        Rng(mix(seed) | 1)
    }

    /// 0 up to (not including) 1.
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        ((self.0 >> 40) as f32) / 16_777_216.0
    }

    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.next()
    }

    fn below(&mut self, n: usize) -> usize {
        ((self.next() * n as f32) as usize).min(n.saturating_sub(1))
    }

    /// A direction, evenly spread over the sphere.
    fn direction(&mut self) -> V3 {
        loop {
            let v = [
                self.range(-1.0, 1.0),
                self.range(-1.0, 1.0),
                self.range(-1.0, 1.0),
            ];
            let l = dot(v, v);
            if l > 0.05 && l <= 1.0 {
                return scale(v, 1.0 / l.sqrt());
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Models: what shapes of tree there are.
// ---------------------------------------------------------------------------

/// What grows out of the trunk below the crown.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Branches {
    None,
    /// Short dead twigs on the clear trunk (conifers).
    Stubs,
    /// One or two low, live limbs (broadleaf).
    Limbs,
}

/// Which sprays a conifer's branch cards use.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Spray {
    Fir,
    Pine,
    /// The small twig tips, for saplings.
    Sapling,
}

/// A conifer's crown: tiers of branches along the trunk.
#[derive(Clone)]
struct Tiers {
    /// Widest the crown gets, in units of the tree's width.
    rmax: f32,
    /// Height of the crown's foot, in units of the tree's height.
    base: f32,
    /// How far the tips of the lowest branches hang below their roots, as a
    /// share of branch length. Negative for branches that point up.
    droop: f32,
    /// How fast the crown narrows towards the top (radius goes with
    /// `(1 - t)^p`).
    p: f32,
    spray: Spray,
    /// Distance between tiers close up, in metres.
    spacing_m: f32,
    /// Where the far version's tiers are, as a share of the crown's height.
    far_tiers: &'static [f32],
}

/// A broadleaf crown: leaf cards inside ellipsoids.
#[derive(Clone)]
struct Clumps {
    /// Centre (x, y, z) and radii (sideways, up) in units of the tree's
    /// height; the sideways ones follow the tree's width.
    envelopes: Vec<[f32; 5]>,
    family: LeafFamily,
}

#[derive(Clone)]
enum Foliage {
    Tiers(Tiers),
    Clumps(Clumps),
}

/// One shape of tree, with the trunk and colours that go with it. The
/// trunk and crown are made per tree, since their bend, lean and where the
/// crown starts differ from tree to tree.
struct Model {
    /// How often this shape turns up among its kind (relative).
    weight: u32,
    /// Crown colour (linear).
    crown: V3,
    /// Bark colour of the plain, untextured trunk (linear).
    bark: V3,
    /// Bark texture, and how bright it is against its mean.
    bark_material: ForestMaterial,
    bark_gain: f32,
    foliage: Foliage,
    /// The far version is a flat blob (`verts`, `tris`) instead of cards.
    blob_far: bool,
    verts: Vec<BlobVertex>,
    tris: Vec<[u32; 3]>,
    /// Widest the crown may get sideways, in metres, or infinity.
    crown_limit_m: f32,
    /// Sides of the far trunk; 0 for plants with no trunk.
    trunk_sides: usize,
    /// Sides of the near trunk.
    near_sides: usize,
    /// Rings, a bend and a flare instead of a bare taper.
    detailed_trunk: bool,
    /// Where the trunk ends inside the crown, in units of the height.
    trunk_top: f32,
    /// Lowest the crown may start, in metres, so a runner passes under it.
    /// Zero leaves the crown where the shape puts it.
    clear_m: f32,
    radius_mul: f32,
    lean_mul: f32,
    branches: Branches,
    /// Height where the crown starts, in units of the height.
    crown_base: f32,
}

#[derive(Clone, Copy)]
struct BlobVertex {
    pos: V3,
    normal: V3,
    /// How bright this vertex is against the crown's colour.
    shade: f32,
}

const BARK: V3 = [0.32, 0.21, 0.12];

/// A cone of crown: where it stands, its corners, size and height range.
#[derive(Clone, Copy)]
struct ConeSpec {
    sides: usize,
    radius: f32,
    base: f32,
    top: f32,
    /// How far the corners are turned, in sides.
    phase: f32,
}

impl Model {
    /// A model with no crown yet. `crown` and `bark` are sRGB.
    fn new(weight: u32, crown: V3, bark: V3, foliage: Foliage) -> Model {
        Model {
            weight,
            crown: linear(crown),
            bark: linear(bark),
            bark_material: ForestMaterial::BarkOak,
            bark_gain: 0.8,
            foliage,
            blob_far: false,
            verts: Vec::new(),
            tris: Vec::new(),
            crown_limit_m: f32::INFINITY,
            trunk_sides: 3,
            near_sides: 5,
            detailed_trunk: false,
            trunk_top: 0.7,
            clear_m: 0.0,
            radius_mul: 1.0,
            lean_mul: 1.0,
            branches: Branches::None,
            crown_base: 0.0,
        }
    }

    /// A tall tree: five-sided bent trunk, crown clear of head height.
    fn mature(mut self, trunk_top: f32, branches: Branches) -> Model {
        self.trunk_sides = 5;
        self.near_sides = 10;
        self.detailed_trunk = true;
        self.trunk_top = trunk_top;
        self.clear_m = 2.8;
        self.branches = branches;
        self
    }

    fn bark(mut self, material: ForestMaterial, gain: f32) -> Model {
        self.bark_material = material;
        self.bark_gain = gain;
        self
    }

    /// Plants with no trunk (bushes, vines).
    fn low(mut self) -> Model {
        self.trunk_sides = 0;
        self.near_sides = 0;
        self.crown_limit_m = 1.3;
        self
    }

    /// Notes where the crown starts, once all its parts are in.
    fn finish(mut self) -> Model {
        self.crown_base = match &self.foliage {
            Foliage::Tiers(t) => t.base,
            Foliage::Clumps(c) => c
                .envelopes
                .iter()
                .map(|e| e[1] - e[4])
                .fold(f32::INFINITY, f32::min),
        }
        .max(0.0);
        self
    }

    fn vert(&mut self, pos: V3, normal: V3, shade: f32) -> u32 {
        self.verts.push(BlobVertex {
            pos,
            normal: normalised(normal),
            shade,
        });
        (self.verts.len() - 1) as u32
    }

    /// Adds a blob triangle, wound to face away from `inside` (a point
    /// inside the convex solid the triangle belongs to).
    fn tri(&mut self, a: u32, b: u32, c: u32, inside: V3) {
        let p = |i: u32| self.verts[i as usize].pos;
        let n = cross(sub(p(b), p(a)), sub(p(c), p(a)));
        let centroid = scale(add(add(p(a), p(b)), p(c)), 1.0 / 3.0);
        if dot(n, sub(centroid, inside)) >= 0.0 {
            self.tris.push([a, b, c]);
        } else {
            self.tris.push([a, c, b]);
        }
    }

    /// A blob cone standing on the tree's axis, from a ring at `base` up to
    /// an apex at `top`. Open underneath.
    fn cone(&mut self, spec: ConeSpec) {
        let ConeSpec {
            sides,
            radius,
            base,
            top,
            phase,
        } = spec;
        let inside = [0.0, (base + top) / 2.0, 0.0];
        let slope = radius / (top - base);
        let apex = self.vert([0.0, top, 0.0], [0.0, 1.0, 0.0], 1.05);
        let ring: Vec<u32> = (0..sides)
            .map(|i| {
                let a = TAU * (i as f32 + phase) / sides as f32;
                let (s, c) = a.sin_cos();
                self.vert([c * radius, base, s * radius], [c, slope, s], 0.7)
            })
            .collect();
        for i in 0..sides {
            self.tri(apex, ring[i], ring[(i + 1) % sides], inside);
        }
    }

    /// A blob bipyramid with `sides` corners around its middle, squashed to
    /// radii `r` (sideways) and `ry` (up), centred at (`cx`, `cy`, `cz`).
    fn diamond(&mut self, [cx, cy, cz]: V3, sides: usize, r: f32, ry: f32) {
        let inside = [cx, cy, cz];
        let radii = [r, ry, r];
        let n = |p: V3| {
            [
                p[0] / (radii[0] * radii[0]),
                p[1] / (radii[1] * radii[1]),
                p[2] / (radii[2] * radii[2]),
            ]
        };
        let top = self.vert([cx, cy + ry, cz], [0.0, 1.0, 0.0], 1.08);
        let bottom = self.vert([cx, cy - ry, cz], [0.0, -1.0, 0.0], 0.65);
        let ring: Vec<u32> = (0..sides)
            .map(|i| {
                let a = TAU * i as f32 / sides as f32;
                let (s, c) = a.sin_cos();
                self.vert([cx + c * r, cy, cz + s * r], n([c * r, 0.0, s * r]), 0.9)
            })
            .collect();
        for i in 0..sides {
            self.tri(top, ring[i], ring[(i + 1) % sides], inside);
            self.tri(bottom, ring[i], ring[(i + 1) % sides], inside);
        }
    }

    /// The shapes of one kind. Every crown ends at height 1.
    fn for_kind(kind: ForestKind) -> Vec<Model> {
        let cone = |sides, radius, base, top, phase| ConeSpec {
            sides,
            radius,
            base,
            top,
            phase,
        };
        let tiers = |rmax, base, droop, p, spray, spacing_m, far_tiers| {
            Foliage::Tiers(Tiers {
                rmax,
                base,
                droop,
                p,
                spray,
                spacing_m,
                far_tiers,
            })
        };
        let clumps = |envelopes: &[[f32; 5]], family| {
            Foliage::Clumps(Clumps {
                envelopes: envelopes.to_vec(),
                family,
            })
        };
        let shapes = match kind {
            // Layered tiers, a slender fir, a pine's bare trunk with a high
            // crown, and a broad old spruce.
            ForestKind::Conifer => {
                use ForestMaterial::{BarkPine, BarkSpruce};
                const THREE: &[f32] = &[0.08, 0.27, 0.46, 0.65, 0.84];
                const TWO: &[f32] = &[0.2, 0.62];
                let spruce = Model::new(
                    4,
                    [0.09, 0.26, 0.13],
                    BARK,
                    tiers(0.17, 0.17, 0.35, 0.9, Spray::Fir, 1.0, THREE),
                )
                .mature(0.85, Branches::Stubs)
                .bark(BarkSpruce, 0.8);
                let fir = Model::new(
                    3,
                    [0.07, 0.23, 0.14],
                    [0.27, 0.19, 0.13],
                    tiers(0.11, 0.14, 0.12, 1.0, Spray::Fir, 0.9, THREE),
                )
                .mature(0.85, Branches::Stubs)
                .bark(BarkSpruce, 0.65);
                let pine = Model::new(
                    2,
                    [0.16, 0.30, 0.12],
                    [0.42, 0.24, 0.13],
                    tiers(0.14, 0.62, -0.1, 0.6, Spray::Pine, 1.3, TWO),
                )
                .mature(0.92, Branches::Stubs)
                .bark(BarkPine, 1.0);
                let wide = Model::new(
                    2,
                    [0.11, 0.28, 0.12],
                    BARK,
                    tiers(0.21, 0.2, 0.4, 0.8, Spray::Fir, 1.1, THREE),
                )
                .mature(0.8, Branches::Stubs)
                .bark(BarkSpruce, 0.8);
                vec![spruce, fir, pine, wide]
            }
            // Clumped round crowns, a spreading one, a tall oval one and a
            // slender birch with pale bark.
            ForestKind::Broadleaf => {
                use ForestMaterial::{BarkBirch, BarkOak};
                let oak = Model::new(
                    4,
                    [0.20, 0.42, 0.14],
                    BARK,
                    clumps(
                        &[
                            [0.0, 0.77, 0.0, 0.26, 0.26],
                            [0.14, 0.62, 0.06, 0.17, 0.14],
                            [-0.12, 0.8, -0.08, 0.17, 0.14],
                        ],
                        LeafFamily::Oak,
                    ),
                )
                .mature(0.8, Branches::Limbs)
                .bark(BarkOak, 0.7);
                let spreading = Model::new(
                    3,
                    [0.17, 0.38, 0.12],
                    [0.36, 0.26, 0.16],
                    clumps(
                        &[
                            [0.0, 0.7, 0.0, 0.3, 0.12],
                            [0.2, 0.55, 0.1, 0.17, 0.1],
                            [-0.05, 0.86, -0.04, 0.2, 0.14],
                        ],
                        LeafFamily::Beech,
                    ),
                )
                .mature(0.75, Branches::Limbs)
                .bark(BarkOak, 0.85);
                let oval = Model::new(
                    2,
                    [0.24, 0.45, 0.15],
                    BARK,
                    clumps(
                        &[[0.0, 0.62, 0.0, 0.2, 0.27], [0.08, 0.82, 0.03, 0.14, 0.18]],
                        LeafFamily::Beech,
                    ),
                )
                .mature(0.8, Branches::Limbs)
                .bark(BarkOak, 0.7);
                let mut birch = Model::new(
                    3,
                    [0.34, 0.50, 0.17],
                    [0.80, 0.78, 0.72],
                    clumps(
                        &[
                            [0.0, 0.5, 0.0, 0.11, 0.17],
                            [0.03, 0.68, 0.01, 0.11, 0.17],
                            [-0.02, 0.83, -0.02, 0.09, 0.17],
                        ],
                        LeafFamily::Birch,
                    ),
                )
                .mature(0.8, Branches::Stubs)
                .bark(BarkBirch, 1.0);
                birch.radius_mul = 0.7;
                birch.lean_mul = 1.5;
                vec![oak, spreading, oval, birch]
            }
            ForestKind::YoungTree => {
                use ForestMaterial::{BarkBirch, BarkOak, BarkSpruce};
                const SAPLING: &[f32] = &[0.2, 0.55];
                let mut round = Model::new(
                    3,
                    [0.24, 0.44, 0.18],
                    BARK,
                    clumps(&[[0.0, 0.68, 0.0, 0.3, 0.32]], LeafFamily::Hazel),
                )
                .bark(BarkOak, 0.7);
                round.blob_far = true;
                round.diamond([0.0, 0.68, 0.0], 4, 0.3, 0.32);
                let mut sapling = Model::new(
                    2,
                    [0.12, 0.30, 0.16],
                    BARK,
                    tiers(0.22, 0.25, 0.2, 1.0, Spray::Sapling, 0.45, SAPLING),
                )
                .bark(BarkSpruce, 0.8);
                sapling.blob_far = true;
                sapling.cone(cone(5, 0.22, 0.25, 1.0, 0.0));
                let mut thin = Model::new(
                    2,
                    [0.30, 0.48, 0.18],
                    [0.55, 0.50, 0.42],
                    clumps(&[[0.0, 0.76, 0.0, 0.17, 0.24]], LeafFamily::Birch),
                )
                .bark(BarkBirch, 1.0);
                thin.blob_far = true;
                thin.diamond([0.0, 0.76, 0.0], 5, 0.17, 0.24);
                vec![round, sapling, thin]
            }
            ForestKind::FruitTree => {
                let mut round = Model::new(
                    2,
                    [0.34, 0.50, 0.17],
                    BARK,
                    clumps(&[[0.0, 0.7, 0.0, 0.34, 0.3]], LeafFamily::Beech),
                )
                .bark(ForestMaterial::BarkOak, 0.7);
                round.clear_m = 1.8;
                round.near_sides = 8;
                round.trunk_sides = 5;
                let mut flat = Model::new(
                    1,
                    [0.30, 0.47, 0.16],
                    BARK,
                    clumps(&[[0.0, 0.68, 0.0, 0.36, 0.3]], LeafFamily::Beech),
                )
                .bark(ForestMaterial::BarkOak, 0.7);
                flat.clear_m = 1.8;
                flat.near_sides = 8;
                flat.trunk_sides = 5;
                vec![round, flat]
            }
            ForestKind::Undergrowth => {
                let mut m = Model::new(
                    1,
                    [0.20, 0.36, 0.13],
                    BARK,
                    clumps(&[[0.0, 0.45, 0.0, 0.6, 0.55]], LeafFamily::Hazel),
                )
                .low();
                m.blob_far = true;
                m.diamond([0.0, 0.45, 0.0], 4, 0.6, 0.55);
                vec![m]
            }
            ForestKind::Vine => {
                let mut m = Model::new(
                    1,
                    [0.30, 0.46, 0.15],
                    BARK,
                    clumps(&[[0.0, 0.45, 0.0, 0.6, 0.55]], LeafFamily::Beech),
                )
                .low();
                m.blob_far = true;
                m.diamond([0.0, 0.45, 0.0], 4, 0.6, 0.55);
                vec![m]
            }
        };
        shapes.into_iter().map(Model::finish).collect()
    }
}

/// All the models, built once.
struct Models {
    by_kind: [Vec<Model>; ForestKind::COUNT],
}

/// The meshes of one layer, by material.
type Parts = [ColoredMesh; ForestMaterial::COUNT];

impl Models {
    fn new() -> Self {
        Models {
            by_kind: ForestKind::ALL.map(Model::for_kind),
        }
    }

    /// Picks one of the kind's shapes for the instance.
    fn pick(&self, kind: ForestKind, inst: &Instance) -> &Model {
        let variants = &self.by_kind[kind.index()];
        let h2 = mix(instance_hash(inst));
        let total: u32 = variants.iter().map(|m| m.weight).sum();
        let mut pick = (unit16(h2) * total as f32) as u32;
        for m in variants {
            if pick < m.weight {
                return m;
            }
            pick -= m.weight;
        }
        &variants[0]
    }

    /// Picks a shape for the instance and appends it.
    #[cfg(test)]
    fn emit(&self, kind: ForestKind, inst: &Instance, lod: Lod, out: &mut Parts) {
        self.emit_thinned(kind, inst, lod, 1.0, out);
    }

    /// Like [`Models::emit`], with `density` of the usual number of cards
    /// close up (see [`near_density`]).
    fn emit_thinned(
        &self,
        kind: ForestKind,
        inst: &Instance,
        lod: Lod,
        density: f32,
        out: &mut Parts,
    ) {
        emit_model_thinned(self.pick(kind, inst), kind, inst, lod, density, out);
    }
}

// ---------------------------------------------------------------------------
// One tree.
// ---------------------------------------------------------------------------

/// Where a tree stands: its foot, its turn and its lean.
#[derive(Clone, Copy)]
struct Frame {
    origin: V3,
    sin: f32,
    cos: f32,
    lean: [f32; 2],
}

impl Frame {
    /// A point in the tree's own coordinates (y up from the foot) in the
    /// world. The same turn as Bevy's `Quat::from_rotation_y`. The lean
    /// shears the tree sideways in proportion to the height above its foot,
    /// which stays where it stands.
    fn place(&self, [x, y, z]: V3) -> V3 {
        [
            self.origin[0] + x * self.cos + z * self.sin + self.lean[0] * y,
            self.origin[1] + y,
            self.origin[2] - x * self.sin + z * self.cos + self.lean[1] * y,
        ]
    }

    fn turn(&self, n: V3) -> V3 {
        [
            n[0] * self.cos + n[2] * self.sin,
            n[1],
            -n[0] * self.sin + n[2] * self.cos,
        ]
    }
}

/// Everything about one tree that both levels of detail agree on.
struct Tree<'a> {
    m: &'a Model,
    h: f32,
    width: f32,
    frame: Frame,
    /// Trunk radius at the foot, in metres.
    radius: f32,
    /// Height of the crown's foot, in metres.
    base_m: f32,
    lifted: bool,
    /// Where the trunk ends, in metres.
    top: f32,
    /// The tree's leaf colour (linear), and its bark brightness by channel.
    leaf: V3,
    bark_tint: V3,
    bow_m: f32,
    bow_dir: (f32, f32),
    /// Bark texture offset, so no two trunks repeat each other.
    uv_off: [f32; 2],
    seed: u64,
    /// Share of the usual number of leaf cards or branches close up; 1 for
    /// a chunk with room to spare (see [`near_density`]).
    density: f32,
}

impl<'a> Tree<'a> {
    fn new(m: &'a Model, kind: ForestKind, inst: &Instance) -> Tree<'a> {
        let h = inst.scale;
        let hash = instance_hash(inst);
        let h2 = mix(hash);
        let radius = (kind.trunk_radius(h) * 1.2 * m.radius_mul).max(0.02);
        let tint = tint_of(hash);
        let (lean_x, lean_z) = {
            let (x, z) = lean_of(kind, hash);
            (x * m.lean_mul, z * m.lean_mul)
        };
        // Crowns differ in width too, so no two trees look cut from one die.
        let spread = match kind {
            ForestKind::Undergrowth | ForestKind::Vine => 1.0,
            _ => 0.85 + 0.3 * unit16(hash >> 32),
        };
        let width = (h * spread).min(m.crown_limit_m);
        let (sin, cos) = inst.rotation_y.sin_cos();
        let frame = Frame {
            origin: inst.position,
            sin,
            cos,
            lean: [lean_x, lean_z],
        };

        // Colours: bark and leaves each get their own brightness and tilt
        // of hue, so a stand is not one flat green.
        let bark_bright = 0.75 + 0.5 * unit16(h2 >> 16);
        let warm = unit16(h2 >> 32) * 2.0 - 1.0;
        let bark_tint = [
            bark_bright * (1.0 + 0.12 * warm),
            bark_bright,
            bark_bright * (1.0 - 0.12 * warm),
        ];
        let hue = unit16(h2 >> 40) * 2.0 - 1.0;
        let leaf = [
            m.crown[0] * tint * (1.0 + 0.2 * hue),
            m.crown[1] * tint * (1.0 + 0.04 * hue),
            m.crown[2] * tint * (1.0 - 0.25 * hue),
        ];

        // Where the crown starts. A tall tree's crown is lifted to clear
        // head height, the shape above it stretched to fit.
        let own_base = m.crown_base * h;
        let clear = m.clear_m.min(0.5 * h);
        let lifted = m.clear_m > 0.0 && own_base < clear;
        let base_m = if lifted { clear } else { own_base };
        let mut tree = Tree {
            m,
            h,
            width,
            frame,
            radius,
            base_m,
            lifted,
            top: 0.0,
            leaf,
            bark_tint,
            bow_m: if m.detailed_trunk {
                (0.2 + 0.8 * unit16(h2 >> 8)) * 0.01 * h
            } else {
                0.0
            },
            bow_dir: (unit16(h2 >> 24) * TAU).sin_cos(),
            uv_off: [unit16(h2 >> 4), unit16(h2 >> 12)],
            seed: h2,
            density: 1.0,
        };
        tree.top = tree.crown_y(m.trunk_top);
        tree
    }

    /// Height in metres of a height in the model's units.
    fn crown_y(&self, y: f32) -> f32 {
        if self.lifted {
            self.base_m
                + (y - self.m.crown_base) / (1.0 - self.m.crown_base) * (self.h - self.base_m)
        } else {
            y * self.h
        }
    }

    /// How much taller than the model's units a crown shape is stretched.
    fn stretch(&self) -> f32 {
        if self.lifted {
            (self.h - self.base_m) / (self.h * (1.0 - self.m.crown_base))
        } else {
            1.0
        }
    }

    /// The trunk's radius at height `y` (without the root flare), the same
    /// profile [`emit_trunk`] uses.
    fn trunk_radius_at(&self, y: f32) -> f32 {
        let share = if y <= self.base_m {
            1.0 - 0.5 * y / self.base_m.max(0.1)
        } else {
            0.5 - 0.35 * ((y - self.base_m) / (self.top - self.base_m).max(0.1)).min(1.0)
        };
        self.radius * share
    }

    /// A slight bow in the trunk, biggest halfway to the crown.
    fn bow(&self, y: f32) -> (f32, f32) {
        if self.base_m <= 0.0 || self.bow_m <= 0.0 {
            return (0.0, 0.0);
        }
        let f = (y / self.base_m).clamp(0.0, 1.0);
        let k = 4.0 * f * (1.0 - f) * self.bow_m;
        (k * self.bow_dir.1, k * self.bow_dir.0)
    }

    fn push(&self, out: &mut ColoredMesh, p: V3, n: V3, colour: V3, uv: Option<[f32; 2]>) -> u32 {
        out.push(self.frame.place(p), self.frame.turn(n), colour, uv)
    }

    /// Vertex colour for foliage of the given brightness: the tree's leaf
    /// colour with the texture's own mean divided out.
    fn foliage_colour(&self, material: ForestMaterial, shade: f32) -> V3 {
        scale(div3(self.leaf, material.mean()), shade)
    }

    /// Vertex colour for bark.
    fn bark_colour(&self, textured: bool, shade: f32) -> V3 {
        if textured {
            scale(self.bark_tint, self.m.bark_gain * shade)
        } else {
            scale(mul3(self.m.bark, self.bark_tint), shade)
        }
    }
}

/// Appends one tree of shape `m` at `inst`: its trunk, the branches on the
/// clear trunk, and the crown.
fn emit_model(m: &Model, kind: ForestKind, inst: &Instance, lod: Lod, out: &mut Parts) {
    emit_model_thinned(m, kind, inst, lod, 1.0, out);
}

fn emit_model_thinned(
    m: &Model,
    kind: ForestKind,
    inst: &Instance,
    lod: Lod,
    density: f32,
    out: &mut Parts,
) {
    let mut tree = Tree::new(m, kind, inst);
    tree.density = density;
    let blob = lod == Lod::Far && m.blob_far;
    if m.trunk_sides > 0 {
        if blob {
            emit_plain_trunk(&tree, &mut out[ForestMaterial::Plain.index()]);
        } else {
            emit_trunk(&tree, lod, &mut out[m.bark_material.index()]);
            emit_branches(&tree, lod, &mut out[m.bark_material.index()]);
        }
    }
    if blob {
        emit_blob(&tree, &mut out[ForestMaterial::Plain.index()]);
        return;
    }
    // Real branches only on tall trees close up.
    let near = lod == Lod::Near && m.detailed_trunk;
    match &m.foliage {
        Foliage::Tiers(spec) => {
            let material = ForestMaterial::Conifer;
            let mut branches = Vec::new();
            emit_tiers(&tree, lod, spec, &mut branches, &mut out[material.index()]);
            if near {
                let bark = &mut out[m.bark_material.index()];
                for b in &branches {
                    let limb = Limb {
                        pts: b.pts.to_vec(),
                        radii: vec![b.girth, 0.6 * b.girth],
                        sides: 3,
                    };
                    emit_limb(&tree, &limb, bark, 0.5);
                }
            }
        }
        Foliage::Clumps(spec) => {
            let material = ForestMaterial::Broadleaf;
            let skeleton = if near {
                crown_skeleton(&tree, spec)
            } else {
                Skeleton::default()
            };
            let bark = &mut out[m.bark_material.index()];
            for b in &skeleton.branches {
                emit_limb(&tree, b, bark, 1.0);
            }
            emit_clumps(&tree, lod, spec, &skeleton, &mut out[material.index()]);
        }
    }
}

/// The old flat blob crown, for far young trees and bushes.
fn emit_blob(t: &Tree, out: &mut ColoredMesh) {
    let base = out.positions.len() as u32;
    for v in &t.m.verts {
        let colour = scale(t.leaf, v.shade);
        t.push(
            out,
            [v.pos[0] * t.width, t.crown_y(v.pos[1]), v.pos[2] * t.width],
            v.normal,
            colour,
            None,
        );
    }
    for tri in &t.m.tris {
        out.indices
            .extend_from_slice(&[base + tri[0], base + tri[1], base + tri[2]]);
    }
}

/// The old trunk: sides round one ring and an apex, flat colour.
fn emit_plain_trunk(t: &Tree, out: &mut ColoredMesh) {
    let sides = t.m.trunk_sides;
    let colour = t.bark_colour(false, 1.0);
    let first = out.positions.len() as u32;
    for j in 0..sides {
        let (sa, ca) = (TAU * j as f32 / sides as f32).sin_cos();
        t.push(
            out,
            [ca * t.radius, 0.0, sa * t.radius],
            normalised([ca, 0.25, sa]),
            colour,
            None,
        );
    }
    let apex = t.push(out, [0.0, t.top, 0.0], [0.0, 1.0, 0.0], colour, None);
    for j in 0..sides {
        out.indices
            .extend_from_slice(&[first + j as u32, apex, first + ((j + 1) % sides) as u32]);
    }
}

/// The trunk of a tree with bark: rings joined by quads, with a bow, and
/// near, a root flare. The tiling bark texture goes round the trunk a whole
/// number of times and up it at a fixed scale.
fn emit_trunk(t: &Tree, lod: Lod, out: &mut ColoredMesh) {
    let m = t.m;
    let near = lod == Lod::Near;
    let sides = if near { m.near_sides } else { m.trunk_sides };
    let top = t.top;
    // The ring heights.
    let mut ys: Vec<f32> = Vec::new();
    if m.detailed_trunk {
        if near {
            ys.extend_from_slice(&[0.0, 0.12, 0.3, 0.6]);
            let mut y = 1.1;
            while y < t.base_m - 0.5 {
                ys.push(y);
                y += 1.1;
            }
            ys.push(t.base_m);
            ys.push(t.base_m + (top - t.base_m) * 0.5);
        } else {
            ys.extend_from_slice(&[0.0, 0.5 * t.base_m, t.base_m]);
        }
    } else if near {
        ys.extend_from_slice(&[0.0, 0.12 * top, 0.5 * top]);
    } else {
        ys.push(0.0);
    }
    ys.retain(|&y| y < top - 0.05);
    // Radius as a share of the foot's.
    let taper = |y: f32| {
        if m.detailed_trunk {
            if y <= t.base_m {
                1.0 - 0.5 * y / t.base_m.max(0.1)
            } else {
                0.5 - 0.35 * ((y - t.base_m) / (top - t.base_m).max(0.1))
            }
        } else {
            (1.0 - 0.85 * y / top.max(0.1)).max(0.12)
        }
    };
    // Bark goes round the trunk a whole number of times; a thin trunk wraps
    // the tile once and the tile shrinks to fit, so the bark isn't stretched.
    let circumference = TAU * t.radius * 0.8;
    let wraps = (circumference / BARK_TILE_M).round().max(1.0);
    let tile_m = circumference / wraps;
    let flare_phase = unit16(t.seed >> 20) * TAU;
    let ring_len = sides + 1;
    let first = out.positions.len() as u32;
    for &y in &ys {
        let (ox, oz) = t.bow(y);
        let shade = if near {
            0.62 + 0.38 * (y / 1.6).min(1.0)
        } else if y == 0.0 {
            0.7
        } else {
            1.0
        };
        let mut colour = t.bark_colour(true, shade);
        if near {
            // Moss creeping up the foot: green, and a little darker.
            let moss = (1.0 - y / 0.7).clamp(0.0, 1.0) * 0.55;
            colour = [
                colour[0] * (1.0 - 0.4 * moss),
                colour[1] * (1.0 + 0.1 * moss),
                colour[2] * (1.0 - 0.65 * moss),
            ];
        }
        for j in 0..=sides {
            let a = TAU * j as f32 / sides as f32;
            let (sa, ca) = a.sin_cos();
            let mut r = t.radius * taper(y);
            if near && m.detailed_trunk {
                let lobe = 0.5 + 0.5 * (3.0 * (a - flare_phase)).cos();
                r *= 1.0 + 0.55 * (-y / 0.28).exp() * (0.3 + 0.7 * lobe);
            }
            t.push(
                out,
                [ca * r + ox, y, sa * r + oz],
                normalised([ca, 0.25, sa]),
                colour,
                Some([
                    wraps * j as f32 / sides as f32 + t.uv_off[0],
                    y / tile_m + t.uv_off[1],
                ]),
            );
        }
    }
    let colour = t.bark_colour(true, 0.95);
    let (ox, oz) = t.bow(top);
    let apex = t.push(
        out,
        [ox, top, oz],
        [0.0, 1.0, 0.0],
        colour,
        Some([0.5 + t.uv_off[0], top / tile_m + t.uv_off[1]]),
    );
    let ring = |r: usize, j: usize| first + (r * ring_len + j) as u32;
    for r in 0..ys.len().saturating_sub(1) {
        for j in 0..sides {
            let (a, b) = (ring(r, j), ring(r, j + 1));
            let (c, d) = (ring(r + 1, j + 1), ring(r + 1, j));
            out.indices.extend_from_slice(&[a, c, b, a, d, c]);
        }
    }
    let last = ys.len() - 1;
    for j in 0..sides {
        out.indices
            .extend_from_slice(&[ring(last, j), apex, ring(last, j + 1)]);
    }
}

/// Branches on the clear trunk: a few flat blades far away, real stubs and
/// limbs close up.
fn emit_branches(t: &Tree, lod: Lod, out: &mut ColoredMesh) {
    let m = t.m;
    // Tall broadleaves have real limbs further up (`crown_skeleton`) instead.
    if m.branches == Branches::None
        || t.base_m <= 2.6
        || (m.branches == Branches::Limbs && m.detailed_trunk)
    {
        return;
    }
    let near = lod == Lod::Near;
    let h2 = t.seed;
    let count = match (m.branches, near) {
        (Branches::Stubs, false) => 2 + (h2 >> 48) as usize % 3,
        (Branches::Stubs, true) => 7 + (h2 >> 48) as usize % 5,
        _ => 1 + (h2 >> 50) as usize % 2,
    };
    for k in 0..count {
        let bh = mix(h2 ^ (k as u64 + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15));
        let a = unit16(bh) * TAU;
        let (y, len, rise, wide) = match m.branches {
            Branches::Stubs => {
                let lo = 1.8;
                let hi = t.base_m - 0.5;
                let y = lo + (hi - lo) * (k as f32 + unit16(bh >> 16)) / count as f32;
                (y, 0.05 + 0.1 * unit16(bh >> 32), -0.3, 0.05)
            }
            _ => {
                let y = (t.base_m * (0.5 + 0.35 * unit16(bh >> 16))).max(1.8);
                (y, 1.0 + 1.0 * unit16(bh >> 32), 0.5, 0.12)
            }
        };
        let rr = t.radius * (1.0 - 0.5 * y / t.base_m);
        let (ox, oz) = t.bow(y);
        let dir = (a.cos(), a.sin());
        let colour = t.bark_colour(true, 0.85);
        if near {
            // A tapered tube of the branch's length, rising or hanging.
            let sides = 5;
            let girth = if m.branches == Branches::Stubs {
                0.035
            } else {
                0.06
            };
            let mid = [ox + dir.0 * (rr * 0.6), y, oz + dir.1 * (rr * 0.6)];
            let tip = [
                ox + dir.0 * (rr + len),
                y + rise * len,
                oz + dir.1 * (rr + len),
            ];
            tube(t, out, mid, tip, girth, sides, colour);
        } else {
            let half = (wide / (2.0 * rr)).min(0.9);
            let local = |ang: f32, dist: f32, dy: f32| {
                let (sa, ca) = ang.sin_cos();
                [ca * dist + ox, y + dy, sa * dist + oz]
            };
            let p0 = local(a - half, rr, 0.0);
            let p1 = local(a + half, rr, 0.0);
            let tip = local(a, rr + len, rise);
            let up = [0.0, 1.0, 0.0];
            let i0 = t.push(out, p0, up, colour, Some([0.0, y / BARK_TILE_M]));
            let i1 = t.push(out, p1, up, colour, Some([0.3, y / BARK_TILE_M]));
            let i2 = t.push(out, tip, up, colour, Some([0.15, y / BARK_TILE_M + 0.3]));
            out.tri_toward(i0, i1, i2, t.frame.turn(up));
        }
    }
}

/// A tapered tube from `from` to `to` (tree coordinates) that ends in a
/// point, with bark texture along it.
fn tube(t: &Tree, out: &mut ColoredMesh, from: V3, to: V3, girth: f32, sides: usize, colour: V3) {
    let axis = normalised(sub(to, from));
    let helper = if axis[1].abs() > 0.9 {
        [1.0, 0.0, 0.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let u = normalised(cross(axis, helper));
    let v = cross(axis, u);
    let len = dot(sub(to, from), axis);
    let first = out.positions.len() as u32;
    let mut radials = Vec::with_capacity(sides + 1);
    for j in 0..=sides {
        let a = TAU * j as f32 / sides as f32;
        let (sa, ca) = a.sin_cos();
        let radial = add(scale(u, ca), scale(v, sa));
        radials.push(radial);
        t.push(
            out,
            add(from, scale(radial, girth)),
            radial,
            colour,
            Some([j as f32 / sides as f32, t.uv_off[1] + from[1] / BARK_TILE_M]),
        );
    }
    let tip = t.push(
        out,
        to,
        axis,
        colour,
        Some([0.5, t.uv_off[1] + (from[1] + len) / BARK_TILE_M]),
    );
    for (j, radial) in radials.iter().take(sides).enumerate() {
        let toward = t.frame.turn(*radial);
        out.tri_toward(first + j as u32, first + j as u32 + 1, tip, toward);
    }
}

// ---------------------------------------------------------------------------
// Foliage cards.
// ---------------------------------------------------------------------------

/// A bark tube from the trunk out along a conifer branch, in tree
/// coordinates.
struct BranchSeg {
    pts: [V3; 3],
    girth: f32,
}

/// A spray card seen as a folded sheet: a ridge along the branch, the two
/// halves hanging down to either side, and `segs` rows along its length.
struct Tent {
    /// The branch's root, in tree coordinates.
    origin: V3,
    /// The branch's direction round the trunk, in radians.
    angle: f32,
    len: f32,
    width: f32,
    /// How far the tip hangs below the root, as a share of the length.
    droop: f32,
    segs: usize,
    /// How steeply the two halves hang from the ridge, in radians.
    fold: f32,
    cell: Cell,
    /// Mirror the texture.
    flip: bool,
}

impl Tent {
    /// Adds the card. `shade` gives the brightness of a point.
    fn emit(
        &self,
        t: &Tree,
        material: ForestMaterial,
        atlas: (u32, u32),
        out: &mut ColoredMesh,
        floor: f32,
        shade: &dyn Fn(V3) -> f32,
    ) {
        let dir = [self.angle.cos(), 0.0, self.angle.sin()];
        let side = [-self.angle.sin(), 0.0, self.angle.cos()];
        let (fs, fc) = self.fold.sin_cos();
        let hint = normalised([0.45 * dir[0], 0.7, 0.45 * dir[2]]);
        // A flat card has two columns of vertices, a folded one three.
        let cols: &[(f32, f32)] = if self.fold > 0.0 {
            &[(-1.0, 0.0), (0.0, 0.5), (1.0, 1.0)]
        } else {
            &[(-1.0, 0.0), (1.0, 1.0)]
        };
        let nc = cols.len();
        let first = out.positions.len() as u32;
        for k in 0..=self.segs {
            let s = k as f32 / self.segs as f32;
            let ridge = [
                self.origin[0] + dir[0] * self.len * s,
                self.origin[1] - self.droop * self.len * s.powf(1.6),
                self.origin[2] + dir[2] * self.len * s,
            ];
            for &(c, fx) in cols {
                let mut p = if c == 0.0 {
                    ridge
                } else {
                    let half = 0.5 * self.width * c;
                    add(
                        add(ridge, scale(side, half * fc)),
                        [0.0, -half.abs() * fs, 0.0],
                    )
                };
                p[1] = p[1].clamp(floor, t.h);
                let fx = if self.flip { 1.0 - fx } else { fx };
                let colour = t.foliage_colour(material, shade(p));
                t.push(out, p, hint, colour, Some(self.cell.uv(atlas, fx, 1.0 - s)));
            }
        }
        let toward = t.frame.turn(hint);
        for k in 0..self.segs {
            let row = |r: usize, c: usize| first + (r * nc + c) as u32;
            for c in 0..nc - 1 {
                let (a, b) = (row(k, c), row(k, c + 1));
                let (cc, d) = (row(k + 1, c + 1), row(k + 1, c));
                out.tri_toward(a, b, cc, toward);
                out.tri_toward(a, cc, d, toward);
            }
        }
    }
}

/// A conifer's crown: tiers of drooping spray cards. Far, three or so tiers
/// of fuller branch cards; near, a tier every metre or so of single sprays
/// (the lowest ones fuller), and a leader at the top.
///
/// Near, every branch is also reported in `branches` (a bark tube along its
/// ridge, for the caller to draw), and the inner half of each branch gets a
/// short fuller spray of its own so the crown is thick close to the trunk.
fn emit_tiers(
    t: &Tree,
    lod: Lod,
    spec: &Tiers,
    branches: &mut Vec<BranchSeg>,
    out: &mut ColoredMesh,
) {
    let material = ForestMaterial::Conifer;
    let atlas = CONIFER_ATLAS;
    let near = lod == Lod::Near;
    let mut rng = Rng::new(t.seed ^ 0x7131);
    let crown_len = (t.h - t.base_m).max(0.5);
    let floor = (t.base_m - 0.25).max(0.0);
    let ts: Vec<f32> = if near {
        let n = ((crown_len * t.density.sqrt() / spec.spacing_m).round() as usize).clamp(3, 16);
        (0..n).map(|k| (k as f32 + 0.5) / n as f32).collect()
    } else {
        spec.far_tiers.to_vec()
    };
    let reach = spec.rmax * t.width;
    for (w, &frac) in ts.iter().enumerate() {
        let y_unit = spec.base + frac * (1.0 - spec.base);
        let y = t.crown_y(y_unit).max(t.base_m + 0.5);
        let r_m = reach * (1.0 - frac).powf(spec.p);
        let nb = if near {
            (((2.6 * r_m + 2.0) * t.density.sqrt()).round() as usize).clamp(3, 9)
        } else if w + 2 >= ts.len() && ts.len() > 2 {
            5
        } else {
            7
        };
        let phase = rng.range(0.0, TAU);
        for i in 0..nb {
            let angle = phase + TAU * (i as f32 + rng.range(-0.25, 0.25)) / nb as f32;
            let len = (r_m * rng.range(0.9, 1.2) * if near { 1.0 } else { 1.2 } + 0.45).max(0.6);
            let low = frac < 0.4;
            let cell = match spec.spray {
                Spray::Fir => {
                    if !near || (low && rng.next() < 0.5) {
                        FIR_BRANCHES[rng.below(FIR_BRANCHES.len())]
                    } else {
                        FIR_SPRAYS[rng.below(4)]
                    }
                }
                Spray::Pine => {
                    if !near || rng.next() < 0.4 {
                        PINE_BRANCH
                    } else {
                        PINE_SPRAYS[rng.below(PINE_SPRAYS.len())]
                    }
                }
                Spray::Sapling => FIR_SPRAYS[3 + rng.below(3)],
            };
            let width = len * cell.aspect() * 1.05;
            let tent = Tent {
                origin: [0.0, y, 0.0],
                angle,
                len,
                width,
                droop: if near {
                    spec.droop * (1.0 - 0.5 * frac) * rng.range(0.8, 1.2)
                } else if spec.spray == Spray::Pine {
                    0.25
                } else {
                    // Far away the cards hang steeply, to fill the gaps
                    // between the few tiers.
                    (0.55 + spec.droop) * rng.range(0.85, 1.15)
                },
                segs: if near { 2 } else { 1 },
                fold: if near { 0.45 } else { 0.0 },
                cell,
                flip: rng.next() < 0.5,
            };
            let shade = |p: V3| {
                let horizontal = (p[0] * p[0] + p[2] * p[2]).sqrt();
                let s = 0.5 + 0.6 * (horizontal / (r_m + 0.4)).min(1.1);
                (s * (0.72 + 0.4 * (p[1] / t.h))).clamp(0.4, 1.15)
            };
            tent.emit(t, material, atlas, out, floor, &shade);
            if near {
                // A dark limb under every other spray, bending down with it.
                if i % 2 == 0 {
                    let at = |sf: f32| {
                        [
                            angle.cos() * len * sf,
                            (y - tent.droop * len * sf.powf(1.6)).max(floor),
                            angle.sin() * len * sf,
                        ]
                    };
                    branches.push(BranchSeg {
                        pts: [[0.0, y, 0.0], at(0.5), at(0.9)],
                        girth: (0.025 + 0.03 * len).min(0.1),
                    });
                }
                // A short, full spray on the inner half, turned a little.
                if i % 4 == 0 && frac < 0.6 {
                    let turn = rng.range(0.25, 0.5) * if rng.next() < 0.5 { 1.0 } else { -1.0 };
                    let inner = match spec.spray {
                        Spray::Fir => FIR_BRANCHES[rng.below(FIR_BRANCHES.len())],
                        Spray::Pine => PINE_BRANCH,
                        Spray::Sapling => cell,
                    };
                    let ilen = len * 0.5;
                    let inner_tent = Tent {
                        origin: [0.0, y - 0.05, 0.0],
                        angle: angle + turn,
                        len: ilen,
                        width: ilen * inner.aspect() * 1.1,
                        droop: tent.droop * 1.1,
                        segs: 1,
                        fold: 0.45,
                        cell: inner,
                        flip: !tent.flip,
                    };
                    let dark = |p: V3| 0.82 * shade(p);
                    inner_tent.emit(t, material, atlas, out, floor, &dark);
                }
            }
        }
    }
    // The leader: two crossed cards up the top.
    let top_y = t.crown_y(spec.base + (1.0 - spec.base) * 0.8);
    let lead = (t.h - top_y).max(0.5);
    let cell = if spec.spray == Spray::Pine {
        PINE_SPRAYS[0]
    } else {
        FIR_SPRAYS[0]
    };
    for k in 0..2 {
        let a = k as f32 * PI * 0.5 + rng.range(0.0, 1.0);
        let dir = [a.cos(), 0.0, a.sin()];
        let hw = 0.5 * lead * cell.aspect();
        let hint = [dir[2], 0.0, -dir[0]];
        let first = out.positions.len() as u32;
        let colour = t.foliage_colour(material, 0.95);
        for (px, py, fx, fy) in [
            (-hw, 0.0, 0.0, 1.0),
            (hw, 0.0, 1.0, 1.0),
            (hw, lead, 1.0, 0.0),
            (-hw, lead, 0.0, 0.0),
        ] {
            let p = [dir[0] * px, (top_y + py).min(t.h), dir[2] * px];
            t.push(out, p, hint, colour, Some(cell.uv(atlas, fx, fy)));
        }
        let toward = t.frame.turn(hint);
        out.tri_toward(first, first + 1, first + 2, toward);
        out.tri_toward(first, first + 2, first + 3, toward);
    }
}

/// A branch as a path of points (tree coordinates) with a radius at each
/// but the last, which is the tip.
struct Limb {
    pts: Vec<V3>,
    radii: Vec<f32>,
    sides: usize,
}

/// A spot where a bunch of leaf cards sits: on a branch or at its end.
struct Cluster {
    pos: V3,
    /// 0 in the middle of the crown, 1 at its rim: how far out the spot is,
    /// for shading and for how many cards it gets.
    outness: f32,
}

/// What a broadleaf's crown hangs on: limbs and twigs, and where the leaf
/// clusters go. Made from the tree's own numbers only, so it is the same
/// every time.
#[derive(Default)]
struct Skeleton {
    branches: Vec<Limb>,
    clusters: Vec<Cluster>,
}

/// Point `w` (0 to 1) of the way from `a` to `b`.
fn lerp3(a: V3, b: V3, w: f32) -> V3 {
    add(a, scale(sub(b, a), w))
}

/// 3 to 6 limbs forking up and out from the lower crown (towards the side
/// lobes of the crown first), each with two twigs, and clusters of leaves
/// along them and at their ends.
fn crown_skeleton(t: &Tree, spec: &Clumps) -> Skeleton {
    let mut sk = Skeleton::default();
    let mut rng = Rng::new(t.seed ^ 0x1b4a);
    let main = spec.envelopes[0];
    let rx = (main[3] * t.width).max(0.5);
    let ry = main[4] * t.h * t.stretch();
    let cy = t.crown_y(main[1]);
    let outness = |p: V3| ((p[0] * p[0] + p[2] * p[2]).sqrt() / rx).min(1.0);
    let n = 4 + rng.below(3);
    let phase = rng.range(0.0, TAU);
    // The lowest limbs fork from the trunk well below the leaves, so a
    // runner sees them against the sky.
    let low = (0.3 * t.h).max(3.0).min(t.top - 2.0);
    let span = (t.top - 1.0 - low).max(0.5);
    for i in 0..n {
        let f = (i as f32 + rng.range(0.1, 0.9)) / n as f32;
        let y0 = low + f * span;
        let mut azimuth = phase + TAU * (i as f32 * 0.618 + rng.range(-0.08, 0.08));
        // Where it ends: a side lobe's centre if there is one for it, else a
        // point towards the rim of the main crown.
        let lobe = spec
            .envelopes
            .get(1 + i)
            .filter(|e| e[0].hypot(e[2]) * t.width > 0.3 * rx);
        let end = if let Some(e) = lobe {
            azimuth = e[2].atan2(e[0]);
            [e[0] * t.width, t.crown_y(e[1]), e[2] * t.width]
        } else {
            let ey = cy + ry * (f * 1.2 - 0.55);
            let rim = (1.0 - ((ey - cy) / ry.max(0.1)).powi(2)).max(0.1).sqrt();
            let reach = rx * rim * rng.range(0.75, 1.0);
            [azimuth.cos() * reach, ey, azimuth.sin() * reach]
        };
        let end = [end[0], end[1].max(y0 + 0.4), end[2]];
        let r_here = t.trunk_radius_at(y0);
        let start = [
            azimuth.cos() * r_here * 0.5,
            y0,
            azimuth.sin() * r_here * 0.5,
        ];
        let r0 = (0.4 * r_here).clamp(0.04, 0.3);
        // Out first, then up: the limb leaves nearly flat and turns
        // skywards towards its end.
        let pts: Vec<V3> = (0..4)
            .map(|k| {
                let s = k as f32 / 3.0;
                let h = s.powf(0.7);
                let v = s.powf(2.0);
                [
                    start[0] + (end[0] - start[0]) * h,
                    start[1] + (end[1] - start[1]) * v,
                    start[2] + (end[2] - start[2]) * h,
                ]
            })
            .collect();
        let radii = vec![r0, 0.8 * r0, 0.6 * r0];
        let limb_len = (end[0] - start[0]).hypot(end[2] - start[2]).max(0.5);
        let on_limb = |s: f32| {
            let k = ((s * 3.0) as usize).min(2);
            lerp3(pts[k], pts[k + 1], s * 3.0 - k as f32)
        };
        // Twigs off the outer half, leaning away to either side.
        for (j, s) in [0.5f32, 0.7, 0.88].into_iter().enumerate() {
            let at = on_limb(s);
            let side = if j % 2 == 0 { 1.0 } else { -1.0 } * rng.range(0.6, 1.1);
            let a = azimuth + side;
            let len = limb_len * rng.range(0.25, 0.4);
            let tip = [
                at[0] + a.cos() * len,
                at[1] + len * rng.range(0.3, 0.7),
                at[2] + a.sin() * len,
            ];
            let k = ((s * 3.0) as usize).min(2);
            sk.branches.push(Limb {
                pts: vec![at, tip],
                radii: vec![(radii[k] * 0.6).max(0.02)],
                sides: 4,
            });
            sk.clusters.push(Cluster {
                pos: tip,
                outness: outness(tip),
            });
        }
        // Clusters on the limb: close to the trunk too, not only the end.
        for &s in &[0.55f32, 0.75, 0.92] {
            let mut p = on_limb(s);
            p[1] += 0.15;
            sk.clusters.push(Cluster {
                pos: p,
                outness: outness(p),
            });
        }
        let tip = pts[3];
        sk.clusters.push(Cluster {
            pos: [tip[0], tip[1] + 0.2, tip[2]],
            outness: outness(tip),
        });
        sk.branches.push(Limb {
            pts,
            radii,
            sides: 5,
        });
    }
    // The leader goes up into the crown and carries leaves too.
    for y in [t.top + 0.4, (t.top + cy) * 0.5 + 0.5] {
        sk.clusters.push(Cluster {
            pos: [0.0, y, 0.0],
            outness: 0.0,
        });
    }
    sk
}

/// Draws a limb as a tapered tube through its points (5 sides, ending in a
/// point), or a single cone for a twig (4 sides).
fn emit_limb(t: &Tree, limb: &Limb, out: &mut ColoredMesh, shade: f32) {
    let colour = t.bark_colour(true, shade);
    let sides = limb.sides;
    if limb.pts.len() == 2 {
        tube(
            t,
            out,
            limb.pts[0],
            limb.pts[1],
            limb.radii[0],
            sides,
            colour,
        );
        return;
    }
    let rings = limb.pts.len() - 1;
    let first = out.positions.len() as u32;
    let mut along = 0.0;
    for k in 0..rings {
        let a = limb.pts[k];
        let axis = normalised(sub(limb.pts[k + 1], a));
        let prev = if k == 0 {
            axis
        } else {
            normalised(sub(a, limb.pts[k - 1]))
        };
        // The ring's plane follows the average of the two segments.
        let dir = normalised(add(axis, prev));
        let helper = if dir[1].abs() > 0.9 {
            [1.0, 0.0, 0.0]
        } else {
            [0.0, 1.0, 0.0]
        };
        let u = normalised(cross(dir, helper));
        let v = cross(dir, u);
        if k > 0 {
            along += dot(sub(a, limb.pts[k - 1]), prev);
        }
        for j in 0..=sides {
            let ang = TAU * j as f32 / sides as f32;
            let (sa, ca) = ang.sin_cos();
            let radial = add(scale(u, ca), scale(v, sa));
            t.push(
                out,
                add(a, scale(radial, limb.radii[k])),
                radial,
                colour,
                Some([
                    j as f32 / sides as f32,
                    t.uv_off[1] + (limb.pts[0][1] + along) / BARK_TILE_M,
                ]),
            );
        }
    }
    let tip_p = limb.pts[rings];
    let tip_axis = normalised(sub(tip_p, limb.pts[rings - 1]));
    along += dot(sub(tip_p, limb.pts[rings - 1]), tip_axis);
    let tip = t.push(
        out,
        tip_p,
        tip_axis,
        colour,
        Some([0.5, t.uv_off[1] + (limb.pts[0][1] + along) / BARK_TILE_M]),
    );
    let ring_len = sides + 1;
    let q = |r: usize, j: usize| first + (r * ring_len + j) as u32;
    for r in 0..rings - 1 {
        for j in 0..sides {
            let (a, b) = (q(r, j), q(r, j + 1));
            let (c, d) = (q(r + 1, j + 1), q(r + 1, j));
            // Away from the limb's path.
            let toward = sub(out.positions[a as usize], t.frame.place(limb.pts[r]));
            out.tri_toward(a, c, b, toward);
            out.tri_toward(a, d, c, toward);
        }
    }
    for j in 0..sides {
        let toward = sub(
            out.positions[q(rings - 1, j) as usize],
            t.frame.place(limb.pts[rings - 1]),
        );
        out.tri_toward(q(rings - 1, j), q(rings - 1, j + 1), tip, toward);
    }
}

/// What one leaf card needs to know about the crown it is in.
struct LeafCtx {
    atlas: (u32, u32),
    cell: Cell,
    floor: f32,
    /// The crown's middle height, and how far from it counts as "far" for
    /// shading.
    centre_y: f32,
    spread: f32,
}

/// One square leaf card at `p`, facing about `radial` (`(p, radial)`), `size` across. `r`
/// is how far out the spot is (0 inside the crown, 1 on the rim): the
/// inside is dark.
fn leaf_card(
    t: &Tree,
    out: &mut ColoredMesh,
    rng: &mut Rng,
    ctx: &LeafCtx,
    (p, radial): (V3, V3),
    size: f32,
    r: f32,
) {
    let material = ForestMaterial::Broadleaf;
    let n_card = normalised(add(scale(radial, 0.5), scale(rng.direction(), 0.9)));
    let helper = rng.direction();
    let u = normalised(cross(n_card, helper));
    let v = cross(n_card, u);
    let half = 0.5 * size * rng.range(0.8, 1.25);
    let hint = normalised([radial[0], radial[1] * 0.6 + 0.4, radial[2]]);
    let first = out.positions.len() as u32;
    let mirror = rng.next() < 0.5;
    for (cu, cv, fx, fy) in [
        (-1.0, -1.0, 0.0, 1.0),
        (1.0, -1.0, 1.0, 1.0),
        (1.0, 1.0, 1.0, 0.0),
        (-1.0, 1.0, 0.0, 0.0),
    ] {
        let mut q = add(p, add(scale(u, cu * half), scale(v, cv * half)));
        q[1] = q[1].clamp(ctx.floor, t.h);
        // Dark inside and underneath, light on the rim and top.
        let off = sub(q, [0.0, ctx.centre_y, 0.0]);
        let d = (dot(off, off).sqrt() / ctx.spread).min(1.2);
        let up = ((q[1] - t.base_m) / (t.h - t.base_m).max(0.5)).clamp(0.0, 1.0);
        let shade = ((0.45 + 0.5 * r * r + 0.15 * d) * (0.8 + 0.3 * up)).clamp(0.4, 1.15);
        let fx = if mirror { 1.0 - fx } else { fx };
        let colour = t.foliage_colour(material, shade);
        t.push(out, q, hint, colour, Some(ctx.cell.uv(ctx.atlas, fx, fy)));
    }
    let toward = t.frame.turn(hint);
    out.tri_toward(first, first + 1, first + 2, toward);
    out.tri_toward(first, first + 2, first + 3, toward);
}

/// A broadleaf crown, or a bush: leaf cards scattered through ellipsoids.
/// Far, a dozen or so big dense cards per ellipsoid; near, hundreds of
/// small open ones, thickest close to the middle, plus (for tall trees) a
/// few cards at each spot of the branch skeleton.
fn emit_clumps(t: &Tree, lod: Lod, spec: &Clumps, sk: &Skeleton, out: &mut ColoredMesh) {
    let near = lod == Lod::Near;
    let mut rng = Rng::new(t.seed ^ if near { 0x51f1 } else { 0x92c3 });
    let stretch = t.stretch();
    let floor = if t.lifted { t.base_m - 0.1 } else { 0.0 };
    // The tree's crown gets one shared centre for shading.
    let centre_y = t.crown_y(0.5 * (1.0 + t.m.crown_base));
    let branchy = !sk.clusters.is_empty();
    for (ei, e) in spec.envelopes.iter().enumerate() {
        let rx = e[3] * t.width;
        let ry = e[4] * t.h * stretch;
        let reff = (rx * rx * ry).cbrt();
        let ctx = LeafCtx {
            atlas: BROADLEAF_ATLAS,
            cell: spec.family.cell(if near { 0 } else { 1 }),
            floor,
            centre_y,
            spread: (reff * 1.6).max(0.3),
        };
        let centre = [e[0] * t.width, t.crown_y(e[1]), e[2] * t.width];
        let area = 2.0 * PI * (rx * rx + ry * ry) * 0.9;
        // The shapes the cards are scattered through: (centre, radii, how
        // many cards, how big).
        let mut lumps: Vec<(V3, f32, f32, usize, f32)> = Vec::new();
        if near {
            let size = (0.3 * reff).clamp(0.45, 1.5);
            // Tall trees have the skeleton's clusters as well, so fewer
            // free cards.
            let per = if branchy { 0.8 } else { 1.5 };
            let n = (area * per / (size * size)).clamp(8.0, 260.0);
            // Fewer, bigger cards where the chunk has too many plants.
            let d = t.density;
            lumps.push((centre, rx, ry, ((n * d) as usize).max(5), size / d.sqrt()));
        } else if t.m.trunk_sides > 0 {
            // Far trees: three lumps inside the envelope instead of one
            // smooth ball, so the crown has a lumpy outline.
            let phase = rng.range(0.0, TAU);
            for k in 0..4 {
                let a = phase + TAU * (k as f32 + rng.range(-0.2, 0.2)) / 4.0;
                let c = [
                    centre[0] + a.cos() * 0.42 * rx,
                    centre[1] + ry * (0.4 * rng.range(-1.0, 1.0) + 0.1),
                    centre[2] + a.sin() * 0.42 * rx,
                ];
                let (lx, ly) = (0.58 * rx, 0.58 * ry);
                let lr = (lx * lx * ly).cbrt();
                lumps.push((c, lx, ly, 5, (1.35 * lr).clamp(0.9, 4.5)));
            }
        } else {
            let size = (0.95 * reff).clamp(0.8, 4.5);
            let n = (11.0 * area / (4.0 * PI * reff * reff))
                .round()
                .clamp(3.0, 14.0) as usize;
            lumps.push((centre, rx, ry, n, size));
        }
        for (centre, rx, ry, n, size) in lumps {
            for _ in 0..n {
                let mut dir = rng.direction();
                if near && branchy && dir[1] < -0.2 {
                    // The lower crown is mostly branch and gaps: only some
                    // of the cards that would go there are kept, moved up.
                    dir[1] = -dir[1] * 0.4;
                }
                // Near: spread evenly through the radius, which packs the
                // cards much tighter in the middle than a shell would, and
                // hides the trunk from outside. Far: the old shell.
                let r = if near && branchy {
                    0.08 + 0.67 * rng.next()
                } else if near {
                    0.2 + 0.8 * rng.next().powf(0.7)
                } else {
                    0.4 + 0.6 * rng.next().sqrt()
                };
                let mut p = [
                    centre[0] + dir[0] * r * rx,
                    centre[1] + dir[1] * r * ry,
                    centre[2] + dir[2] * r * rx,
                ];
                p[1] = p[1].clamp(floor, t.h);
                // Which way the card faces: mostly out from the crown, with
                // a lot of scatter, so the cards fill the volume in all
                // directions.
                let radial = normalised([
                    dir[0] / rx.max(0.1),
                    dir[1] / ry.max(0.1),
                    dir[2] / rx.max(0.1),
                ]);
                // Bigger cards inside, where nobody sees them.
                let k = if near && branchy { 1.25 - 0.4 * r } else { 1.0 };
                leaf_card(t, out, &mut rng, &ctx, (p, radial), size * k, r);
            }
        }
        if ei == 0 && near {
            // Clusters on the branch skeleton: a few small cards round each
            // spot, more of them (and darker) close to the trunk.
            let size = (0.28 * reff).clamp(0.4, 1.1);
            let d = t.density;
            for c in &sk.clusters {
                let wanted = if c.outness < 0.45 { 4.0 } else { 5.0 };
                let count = ((wanted * d).round() as usize).max(1);
                for _ in 0..count {
                    let mut p = add(c.pos, scale(rng.direction(), 0.5 * size));
                    p[1] = p[1].clamp(floor, t.h);
                    let off = sub(p, [0.0, centre_y, 0.0]);
                    let radial = normalised([off[0], off[1] * 0.7 + 0.2, off[2]]);
                    let card = size / d.sqrt();
                    leaf_card(t, out, &mut rng, &ctx, (p, radial), card, c.outness);
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Hashing and baking.
// ---------------------------------------------------------------------------

/// One more round of mixing, for the bits that must not follow the ones
/// already taken from [`instance_hash`].
fn mix(h: u64) -> u64 {
    let mut z = h.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// A hash of where the instance stands and how big it is, for the small
/// per-tree differences that need no storage: colour, lean and width.
fn instance_hash(inst: &Instance) -> u64 {
    let mut h = inst.position[0].to_bits() as u64;
    h = h.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ u64::from(inst.position[2].to_bits());
    h = h.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    h ^= h >> 31;
    h = h.wrapping_mul(0x94d0_49bb_1331_11eb);
    h ^ (h >> 29)
}

/// The low 16 bits of `h` as a number in 0..=1.
fn unit16(h: u64) -> f32 {
    (h & 0xffff) as f32 / 65535.0
}

/// A brightness between about 0.8 and 1.2, from the instance's position.
#[cfg(test)]
fn tint(inst: &Instance) -> f32 {
    tint_of(instance_hash(inst))
}

fn tint_of(hash: u64) -> f32 {
    0.8 + 0.4 * unit16(hash)
}

/// How far the tree leans, as sideways metres per metre of height east and
/// north: the world X and Z, before the instance's own turn. Most trees
/// are nearly upright, a few lean noticeably, and thin young trees lean
/// the most. Low plants stand straight.
fn lean_of(kind: ForestKind, hash: u64) -> (f32, f32) {
    let (least, spread) = match kind {
        ForestKind::Conifer | ForestKind::Broadleaf => (0.01, 0.05),
        ForestKind::YoungTree => (0.03, 0.12),
        ForestKind::FruitTree => (0.02, 0.06),
        ForestKind::Undergrowth | ForestKind::Vine => return (0.0, 0.0),
    };
    let u = unit16(hash >> 16);
    // Squared, so the lean is mostly small; one in forty leans hard.
    let rare = if unit16(hash >> 48) < 0.025 { 2.0 } else { 1.0 };
    let amount = (least + spread * u * u) * rare;
    let (sin, cos) = (unit16(hash >> 40) * TAU).sin_cos();
    (amount * cos, amount * sin)
}

/// Triangles the young trees and bushes of one chunk may use close up.
/// The tall trees get all they want; the small ones, which can be 2 000 in
/// the thickest forest, share this budget.
const SMALL_PLANT_BUDGET: f32 = 160_000.0;
/// Rough triangles of a young tree or a bush close up, for the budget.
const YOUNG_TREE_TRIS: f32 = 350.0;
const BUSH_TRIS: f32 = 80.0;

/// The share of the usual cards that the young trees or bushes of a chunk
/// get close up: 1 unless there are so many that they would use more than
/// [`SMALL_PLANT_BUDGET`], and never below a third.
fn near_density(chunk: &Chunk, kind: ForestKind) -> f32 {
    let wanted = chunk.get(ForestKind::YoungTree).len() as f32 * YOUNG_TREE_TRIS
        + (chunk.get(ForestKind::Undergrowth).len() + chunk.get(ForestKind::Vine).len()) as f32
            * BUSH_TRIS;
    match kind {
        ForestKind::YoungTree | ForestKind::Undergrowth | ForestKind::Vine => {
            (SMALL_PLANT_BUDGET / wanted.max(1.0)).clamp(0.33, 1.0)
        }
        _ => 1.0,
    }
}

fn bake_chunk(models: &Models, chunk: &Chunk, lod: Lod) -> Vec<ForestPiece> {
    let mut layers: [Parts; 2] = Default::default();
    for kind in ForestKind::ALL {
        let slot = match ForestLayer::of(kind) {
            ForestLayer::Trees => 0,
            ForestLayer::Low => 1,
        };
        let density = if lod == Lod::Near {
            near_density(chunk, kind)
        } else {
            1.0
        };
        for inst in chunk.get(kind) {
            models.emit_thinned(kind, inst, lod, density, &mut layers[slot]);
        }
    }
    let mut pieces = Vec::new();
    for (layer, parts) in [ForestLayer::Trees, ForestLayer::Low]
        .into_iter()
        .zip(layers)
    {
        for (material, mesh) in ForestMaterial::ALL.into_iter().zip(parts) {
            let Some((min, max)) = mesh.bounds() else {
                continue;
            };
            pieces.push(ForestPiece {
                x: chunk.x,
                y: chunk.y,
                layer,
                material,
                min,
                max,
                mesh,
            });
        }
    }
    pieces
}

/// How many shapes a kind has. For tools that look at one tree.
pub fn shape_count(kind: ForestKind) -> usize {
    Models::new().by_kind[kind.index()].len()
}

/// One tree of a chosen shape, not merged with anything, as a mesh per
/// material that has any. For looking at trees one at a time (the
/// `tree_dump` example) and for tests.
pub fn tree_meshes(
    kind: ForestKind,
    shape: usize,
    inst: &Instance,
    lod: Lod,
) -> Vec<(ForestMaterial, ColoredMesh)> {
    let models = Models::new();
    let variants = &models.by_kind[kind.index()];
    let mut parts = Parts::default();
    emit_model(
        &variants[shape % variants.len()],
        kind,
        inst,
        lod,
        &mut parts,
    );
    ForestMaterial::ALL
        .into_iter()
        .zip(parts)
        .filter(|(_, m)| !m.is_empty())
        .collect()
}

/// Bakes the near, detailed version of one chunk: trees close up. The
/// pieces replace the chunk's far ones while the camera is near. This is
/// meant to be called on demand, a chunk at a time.
pub fn bake_chunk_near(chunk: &Chunk) -> Vec<ForestPiece> {
    bake_chunk(&Models::new(), chunk, Lod::Near)
}

/// Bakes every chunk of the forest into the far version: per chunk, a piece
/// for each layer (trees, undergrowth) and material in use. `threads` of 0
/// means one per core. The pieces come out in the order of the chunks.
pub fn bake_forest(forest: &Forest, threads: usize) -> ForestMeshes {
    bake_forest_at(forest, threads, Lod::Far)
}

/// Like [`bake_forest`] at a chosen level of detail. The near version of a
/// whole forest is only for measuring: it is far too big to keep.
pub fn bake_forest_at(forest: &Forest, threads: usize, lod: Lod) -> ForestMeshes {
    let t = Instant::now();
    let models = Models::new();
    let wanted = if threads == 0 {
        std::thread::available_parallelism().map_or(1, |n| n.get())
    } else {
        threads
    };
    let workers = wanted.clamp(1, forest.chunks.len().max(1));
    let next = AtomicUsize::new(0);
    let mut results: Vec<(usize, Vec<ForestPiece>)> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..workers)
            .map(|_| {
                scope.spawn(|| {
                    let mut done = Vec::new();
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        let Some(chunk) = forest.chunks.get(i) else {
                            break;
                        };
                        done.push((i, bake_chunk(&models, chunk, lod)));
                    }
                    done
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|h| h.join().expect("a forest bake thread panicked"))
            .collect()
    });
    results.sort_by_key(|(i, _)| *i);
    let pieces: Vec<ForestPiece> = results.into_iter().flat_map(|(_, p)| p).collect();
    let stats = BakeStats {
        pieces: pieces.len(),
        vertices: pieces.iter().map(|p| p.mesh.vertex_count()).sum(),
        triangles: pieces.iter().map(|p| p.mesh.triangle_count()).sum(),
        time: t.elapsed(),
        threads: workers,
    };
    ForestMeshes { pieces, stats }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: f32, z: f32, scale: f32, rotation_y: f32) -> Instance {
        Instance {
            position: [x, 3.0, z],
            scale,
            rotation_y,
        }
    }

    /// All the parts of a tree merged into one mesh.
    fn merged(parts: &Parts) -> ColoredMesh {
        let mut m = ColoredMesh::default();
        for p in parts {
            let base = m.positions.len() as u32;
            m.positions.extend_from_slice(&p.positions);
            m.normals.extend_from_slice(&p.normals);
            m.colors.extend_from_slice(&p.colors);
            m.indices.extend(p.indices.iter().map(|i| i + base));
        }
        m
    }

    fn grow(kind: ForestKind, inst: Instance, lod: Lod) -> Parts {
        let mut parts = Parts::default();
        Models::new().emit(kind, &inst, lod, &mut parts);
        parts
    }

    fn one(kind: ForestKind, inst: Instance, lod: Lod) -> ColoredMesh {
        merged(&grow(kind, inst, lod))
    }

    /// Every shape of a kind, one tree of each, at the given height.
    fn each_shape(kind: ForestKind, h: f32, lod: Lod) -> Vec<Parts> {
        let models = Models::new();
        models.by_kind[kind.index()]
            .iter()
            .map(|m| {
                let mut out = Parts::default();
                emit_model(m, kind, &at(0.0, 0.0, h, 0.4), lod, &mut out);
                out
            })
            .collect()
    }

    fn counts(parts: &Parts) -> (usize, usize) {
        let m = merged(parts);
        (m.vertex_count(), m.triangle_count())
    }

    #[test]
    fn each_kind_has_the_shapes_it_should() {
        let count = |k: ForestKind| Models::new().by_kind[k.index()].len();
        assert_eq!(count(ForestKind::Conifer), 4);
        assert_eq!(count(ForestKind::Broadleaf), 4);
        assert_eq!(count(ForestKind::YoungTree), 3);
        assert_eq!(count(ForestKind::FruitTree), 2);
        assert_eq!(count(ForestKind::Undergrowth), 1);
        assert_eq!(count(ForestKind::Vine), 1);
    }

    /// The triangle budget per tree. Young trees and bushes are the bulk of
    /// a bush map (about 370 000 and 460 000 at Puit de Laven), so their far
    /// version stays the cheap blob; the 60 000 tall trees get the cards.
    #[test]
    fn far_models_stay_within_budget() {
        // (kind, most triangles, most vertices)
        let budget = [
            (ForestKind::Conifer, 120, 190),
            (ForestKind::Broadleaf, 175, 300),
            (ForestKind::YoungTree, 16, 14),
            (ForestKind::FruitTree, 90, 150),
            (ForestKind::Undergrowth, 8, 6),
            (ForestKind::Vine, 8, 6),
        ];
        for (kind, max_tris, max_verts) in budget {
            for h in [4.0f32, 18.0, 26.0] {
                for (i, parts) in each_shape(kind, h, Lod::Far).iter().enumerate() {
                    let (v, t) = counts(parts);
                    assert!(
                        t <= max_tris && v <= max_verts,
                        "{kind:?} shape {i} at {h} m: {v} vertices, {t} triangles"
                    );
                }
            }
        }
        // Bushes are unchanged from the blob.
        let bush = grow(ForestKind::Undergrowth, at(0.0, 0.0, 1.0, 0.0), Lod::Far);
        assert_eq!(counts(&bush), (6, 8));
    }

    #[test]
    fn near_models_stay_within_budget() {
        let budget = [
            (ForestKind::Conifer, 1850),
            (ForestKind::Broadleaf, 2500),
            (ForestKind::YoungTree, 450),
            (ForestKind::FruitTree, 600),
            (ForestKind::Undergrowth, 130),
        ];
        for (kind, max_tris) in budget {
            // Young trees and fruit trees are not 22 m tall.
            let h = match kind {
                ForestKind::Undergrowth => 1.5,
                ForestKind::YoungTree | ForestKind::FruitTree => 6.0,
                _ => 22.0,
            };
            for (i, parts) in each_shape(kind, h, Lod::Near).iter().enumerate() {
                let (_, t) = counts(parts);
                assert!(t <= max_tris, "{kind:?} shape {i}: {t} triangles");
                assert!(t > 20, "{kind:?} shape {i}: only {t} triangles");
            }
        }
    }

    #[test]
    fn shapes_differ_within_a_kind() {
        for kind in [
            ForestKind::Conifer,
            ForestKind::Broadleaf,
            ForestKind::YoungTree,
        ] {
            for lod in [Lod::Far, Lod::Near] {
                let shapes = each_shape(kind, 18.0, lod);
                let sizes: std::collections::BTreeSet<_> =
                    shapes.iter().map(|m| counts(m).0).collect();
                assert!(
                    sizes.len() >= 2,
                    "{kind:?} {lod:?} shapes are alike: {sizes:?}"
                );
            }
        }
    }

    #[test]
    fn near_has_more_detail_than_far() {
        for kind in [ForestKind::Conifer, ForestKind::Broadleaf] {
            let far = counts(&grow(kind, at(5.0, 5.0, 20.0, 0.3), Lod::Far)).1;
            let near = counts(&grow(kind, at(5.0, 5.0, 20.0, 0.3), Lod::Near)).1;
            assert!(near > 3 * far, "{kind:?}: {near} near, {far} far");
        }
    }

    #[test]
    fn crowns_end_at_the_height_and_start_above_a_runners_head() {
        for kind in [ForestKind::Conifer, ForestKind::Broadleaf] {
            for lod in [Lod::Far, Lod::Near] {
                for h in [6.0f32, 12.0, 25.0] {
                    for (i, parts) in each_shape(kind, h, lod).iter().enumerate() {
                        let leaves = [ForestMaterial::Conifer, ForestMaterial::Broadleaf]
                            .map(|m| &parts[m.index()])
                            .into_iter()
                            .filter(|m| !m.is_empty())
                            .fold(ColoredMesh::default(), |mut acc, m| {
                                acc.positions.extend_from_slice(&m.positions);
                                acc
                            });
                        let (lo, hi) = leaves.bounds().unwrap();
                        assert!(
                            hi[1] <= 3.0 + h + 1e-3 && hi[1] >= 3.0 + 0.9 * h,
                            "{kind:?} {lod:?} shape {i} at {h} m tops out at {}",
                            hi[1] - 3.0
                        );
                        let clear = 2.8f32.min(0.5 * h);
                        assert!(
                            lo[1] - 3.0 >= clear - 0.35,
                            "{kind:?} {lod:?} shape {i} at {h} m: crown starts {} m up",
                            lo[1] - 3.0
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn bark_and_leaf_colours_vary_per_tree() {
        let mut barks = std::collections::BTreeSet::new();
        let mut leaves = std::collections::BTreeSet::new();
        for i in 0..200 {
            let parts = grow(
                ForestKind::Conifer,
                at(i as f32 * 3.1, i as f32 * 1.7, 18.0, 0.0),
                Lod::Far,
            );
            let bark = parts
                .iter()
                .find(|p| !p.is_empty() && !p.uvs.is_empty() && !p.colors.is_empty())
                .unwrap();
            barks.insert((bark.colors[0][0] * 1000.0) as i32);
            let leaf = &parts[ForestMaterial::Conifer.index()];
            leaves.insert((leaf.colors[0][1] * 1000.0) as i32);
        }
        assert!(
            barks.len() > 20 && leaves.len() > 20,
            "{} {}",
            barks.len(),
            leaves.len()
        );
    }

    #[test]
    fn trunks_taper_and_flare() {
        for h in [8.0f32, 20.0] {
            for lod in [Lod::Far, Lod::Near] {
                let parts = each_shape(ForestKind::Conifer, h, lod).remove(0);
                let bark = &parts[ForestMaterial::BarkSpruce.index()];
                // Horizontal extent of the vertices within a band of height.
                let (cx, cz) = {
                    let foot: Vec<_> = bark
                        .positions
                        .iter()
                        .filter(|p| (p[1] - 3.0).abs() < 0.01)
                        .collect();
                    (foot[0][0], foot[0][2])
                };
                let width = |lo: f32, hi: f32| {
                    let (mut a, mut b) = (f32::MAX, f32::MIN);
                    // Only the trunk, not branches reaching out of it.
                    for p in bark
                        .positions
                        .iter()
                        .filter(|p| (p[0] - cx).hypot(p[2] - cz) < 1.0)
                    {
                        let y = p[1] - 3.0;
                        if y >= lo && y <= hi {
                            a = a.min(p[0]);
                            b = b.max(p[0]);
                        }
                    }
                    b - a
                };
                let foot = width(-0.01, 0.01);
                assert!(foot > 0.0, "{lod:?}");
                // The far trunk of a spruce is one ring and a point, with no
                // vertex part way up to measure.
                let crown_foot = width(2.7, 2.9);
                if crown_foot > 0.0 {
                    assert!(crown_foot < 0.75 * foot, "no taper at {h} m {lod:?}");
                } else {
                    assert_eq!(lod, Lod::Far, "a near trunk has rings up its length");
                }
            }
        }
        // Close up the foot flares past a plain taper.
        let far = each_shape(ForestKind::Conifer, 20.0, Lod::Far).remove(0);
        let near = each_shape(ForestKind::Conifer, 20.0, Lod::Near).remove(0);
        let foot = |parts: &Parts| {
            let bark = &parts[ForestMaterial::BarkSpruce.index()];
            let xs: Vec<f32> = bark
                .positions
                .iter()
                .filter(|p| (p[1] - 3.0).abs() < 0.01)
                .map(|p| p[0])
                .collect();
            xs.iter().copied().fold(f32::MIN, f32::max)
                - xs.iter().copied().fold(f32::MAX, f32::min)
        };
        assert!(foot(&near) > foot(&far));
    }

    #[test]
    fn trunk_uvs_wrap_a_whole_number_of_times_and_climb() {
        for lod in [Lod::Far, Lod::Near] {
            let parts = each_shape(ForestKind::Conifer, 20.0, lod).remove(0);
            let bark = &parts[ForestMaterial::BarkSpruce.index()];
            assert_eq!(bark.uvs.len(), bark.positions.len());
            // The first ring's last vertex is a whole number of wraps from
            // the first.
            let sides = if lod == Lod::Far { 5 } else { 10 };
            let wraps = bark.uvs[sides][0] - bark.uvs[0][0];
            assert!(
                (wraps - wraps.round()).abs() < 1e-4 && wraps > 0.99,
                "{wraps}"
            );
            // v grows with height.
            let lowest = bark.uvs[0][1];
            let highest = bark
                .uvs
                .iter()
                .zip(&bark.positions)
                .max_by(|a, b| a.1[1].total_cmp(&b.1[1]))
                .unwrap()
                .0[1];
            assert!(highest > lowest + 2.0, "v climbs {lowest} to {highest}");
        }
    }

    #[test]
    fn uvs_are_where_the_material_needs_them() {
        for kind in ForestKind::ALL {
            for lod in [Lod::Far, Lod::Near] {
                let h = if kind == ForestKind::Undergrowth {
                    1.2
                } else {
                    15.0
                };
                let parts = grow(kind, at(1.0, 2.0, h, 0.5), lod);
                for material in ForestMaterial::ALL {
                    let m = &parts[material.index()];
                    if material.textured() {
                        assert_eq!(m.uvs.len(), m.positions.len(), "{kind:?} {material:?}");
                    } else {
                        assert!(m.uvs.is_empty(), "{kind:?} {material:?}");
                    }
                    assert_eq!(m.normals.len(), m.positions.len());
                    assert_eq!(m.colors.len(), m.positions.len());
                    assert!(m.indices.iter().all(|&i| (i as usize) < m.positions.len()));
                    if material.cutout() {
                        // Leaf cards sit inside their atlas.
                        for uv in &m.uvs {
                            assert!(
                                (0.0..=1.0).contains(&uv[0]) && (0.0..=1.0).contains(&uv[1]),
                                "{uv:?}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn foliage_is_the_materials_that_it_should_be() {
        let spruce = grow(ForestKind::Conifer, at(0.0, 0.0, 20.0, 0.0), Lod::Far);
        assert!(!spruce[ForestMaterial::Conifer.index()].is_empty());
        assert!(spruce[ForestMaterial::Broadleaf.index()].is_empty());
        let oak = grow(ForestKind::Broadleaf, at(0.0, 0.0, 20.0, 0.0), Lod::Far);
        assert!(!oak[ForestMaterial::Broadleaf.index()].is_empty());
        assert!(oak[ForestMaterial::Conifer.index()].is_empty());
        // Far young trees stay flat vertex colour; close up they get cards.
        let young = grow(ForestKind::YoungTree, at(0.0, 0.0, 5.0, 0.0), Lod::Far);
        assert!(young[ForestMaterial::Plain.index()].triangle_count() > 0);
        assert!(
            young[ForestMaterial::Broadleaf.index()].is_empty()
                && young[ForestMaterial::Conifer.index()].is_empty()
        );
        let near = grow(ForestKind::YoungTree, at(0.0, 0.0, 5.0, 0.0), Lod::Near);
        assert!(near[ForestMaterial::Plain.index()].is_empty());
    }

    #[test]
    fn low_branches_are_few_far_away() {
        for i in 0..100 {
            let inst = at(i as f32 * 2.9, i as f32 * -1.3, 20.0, 0.0);
            let m = one(ForestKind::Conifer, inst, Lod::Far);
            assert!(m.triangle_count() <= 120, "{}", m.triangle_count());
        }
    }

    #[test]
    fn trees_stand_on_the_ground_and_are_as_tall_as_asked() {
        let h = 6.0;
        for lod in [Lod::Far, Lod::Near] {
            for kind in ForestKind::ALL {
                let m = one(kind, at(10.0, -20.0, h, 1.0), lod);
                let (lo, hi) = m.bounds().unwrap();
                assert!(
                    hi[1] <= 3.0 + h + 1e-4,
                    "{kind:?} {lod:?} is taller than asked"
                );
                if kind.is_trunk() {
                    assert!(
                        (lo[1] - 3.0).abs() < 1e-4,
                        "{kind:?} {lod:?} trunk is off the ground"
                    );
                    assert!(hi[1] >= 3.0 + 0.9 * h, "{kind:?} {lod:?} is too short");
                } else {
                    // Bushes sit a little into the ground in far blob form,
                    // and not at all as cards.
                    assert!(lo[1] >= 3.0 - 0.11 * h && lo[1] <= 3.0 + 1e-4);
                    assert!(hi[1] >= 3.0 + 0.7 * h, "{kind:?} {lod:?} is too short");
                }
            }
        }
    }

    #[test]
    fn triangles_face_the_way_their_normals_say_and_normals_are_unit() {
        for lod in [Lod::Far, Lod::Near] {
            for kind in ForestKind::ALL {
                let h = if kind == ForestKind::Undergrowth {
                    1.2
                } else {
                    12.0
                };
                let m = one(kind, at(0.0, 0.0, h, 0.7), lod);
                for n in &m.normals {
                    assert!((dot(*n, *n) - 1.0).abs() < 1e-3);
                }
                for t in m.indices.chunks(3) {
                    let p = |i: u32| m.positions[i as usize];
                    let n = cross(sub(p(t[1]), p(t[0])), sub(p(t[2]), p(t[0])));
                    assert!(
                        dot(n, n) > 1e-14,
                        "{kind:?} {lod:?} has a degenerate triangle"
                    );
                    let avg = add(
                        add(m.normals[t[0] as usize], m.normals[t[1] as usize]),
                        m.normals[t[2] as usize],
                    );
                    assert!(
                        dot(n, avg) > 0.0,
                        "{kind:?} {lod:?} has a triangle facing inwards"
                    );
                }
            }
        }
    }

    #[test]
    fn rotation_turns_the_tree_like_bevy_does() {
        // Bevy's Quat::from_rotation_y(a) takes +X to (cos a, 0, -sin a).
        let a = 0.9f32;
        let flat = one(ForestKind::Undergrowth, at(0.0, 0.0, 1.0, 0.0), Lod::Far);
        let turned = one(ForestKind::Undergrowth, at(0.0, 0.0, 1.0, a), Lod::Far);
        // The first ring vertex of the diamond lies on +X.
        let (p, q) = (flat.positions[2], turned.positions[2]);
        assert!((q[0] - (p[0] * a.cos())).abs() < 1e-5);
        assert!((q[2] - (-p[0] * a.sin())).abs() < 1e-5);
    }

    #[test]
    fn bush_width_is_capped() {
        for lod in [Lod::Far, Lod::Near] {
            let m = one(ForestKind::Undergrowth, at(0.0, 0.0, 3.0, 0.0), lod);
            let (lo, hi) = m.bounds().unwrap();
            // Cards stick out a little past the blob's radius.
            assert!(hi[0] - lo[0] <= 2.0 * 0.6 * 1.3 + 1.0, "{lod:?}");
            assert!(hi[1] - lo[1] <= 3.0 * 1.1 + 1e-4);
        }
    }

    #[test]
    fn a_tree_is_the_same_tree_every_time() {
        for lod in [Lod::Far, Lod::Near] {
            let a = one(ForestKind::Broadleaf, at(7.0, 9.0, 17.0, 1.1), lod);
            let b = one(ForestKind::Broadleaf, at(7.0, 9.0, 17.0, 1.1), lod);
            assert_eq!(a, b);
            let c = one(ForestKind::Broadleaf, at(7.5, 9.0, 17.0, 1.1), lod);
            assert_ne!(a, c);
        }
    }

    #[test]
    fn near_and_far_agree_on_the_tree() {
        // Same crown height and about the same crown width.
        for kind in [ForestKind::Conifer, ForestKind::Broadleaf] {
            let inst = at(31.0, -12.0, 20.0, 0.4);
            let far = one(kind, inst, Lod::Far).bounds().unwrap();
            let near = one(kind, inst, Lod::Near).bounds().unwrap();
            assert!((far.1[1] - near.1[1]).abs() < 1.0, "{kind:?}");
            for a in [0, 2] {
                let (fw, nw) = (far.1[a] - far.0[a], near.1[a] - near.0[a]);
                assert!(
                    fw > 0.5 * nw && nw > 0.5 * fw,
                    "{kind:?} axis {a}: {fw} far, {nw} near"
                );
            }
        }
    }

    #[test]
    fn bake_merges_a_chunk_into_pieces_by_layer_and_material() {
        let mut chunk = Chunk {
            x: 2,
            y: -1,
            ..Chunk::default()
        };
        chunk.instances[ForestKind::Conifer.index()].push(at(130.0, 10.0, 15.0, 0.0));
        chunk.instances[ForestKind::YoungTree.index()].push(at(140.0, 20.0, 4.0, 1.0));
        chunk.instances[ForestKind::Undergrowth.index()].push(at(135.0, 15.0, 1.0, 2.0));
        let forest = Forest {
            chunk_m: 64.0,
            chunks: vec![chunk.clone()],
            ..Forest::default()
        };
        let baked = bake_forest(&forest, 2);
        let tree = merged(&grow(
            ForestKind::Conifer,
            at(130.0, 10.0, 15.0, 0.0),
            Lod::Far,
        ));
        let young = one(ForestKind::YoungTree, at(140.0, 20.0, 4.0, 1.0), Lod::Far);
        assert_eq!(
            baked.stats.vertices,
            tree.vertex_count() + young.vertex_count() + 6
        );
        assert_eq!(
            baked.stats.triangles,
            tree.triangle_count() + young.triangle_count() + 8
        );
        // The bush is the only thing in the low layer.
        let low: Vec<_> = baked
            .pieces
            .iter()
            .filter(|p| p.layer == ForestLayer::Low)
            .collect();
        assert_eq!(low.len(), 1);
        assert_eq!(low[0].material, ForestMaterial::Plain);
        let trees: Vec<_> = baked
            .pieces
            .iter()
            .filter(|p| p.layer == ForestLayer::Trees)
            .collect();
        let materials: Vec<_> = trees.iter().map(|p| p.material).collect();
        assert!(materials.contains(&ForestMaterial::Conifer));
        assert!(
            materials.contains(&ForestMaterial::BarkSpruce)
                || materials.contains(&ForestMaterial::BarkPine)
        );
        assert!(materials.contains(&ForestMaterial::Plain));
        for p in &baked.pieces {
            assert_eq!((p.x, p.y), (2, -1));
            assert!(!p.mesh.is_empty());
            for pos in &p.mesh.positions {
                assert!((0..3).all(|a| pos[a] >= p.min[a] && pos[a] <= p.max[a]));
            }
        }
        // The tops of the trees are in a tree piece's box.
        assert!(trees.iter().any(|p| p.max[1] >= 3.0 + 14.0));
        // The near version has the same chunk and more triangles.
        let near = bake_chunk_near(&chunk);
        assert!(near.iter().all(|p| (p.x, p.y) == (2, -1)));
        let near_tris: usize = near.iter().map(|p| p.mesh.triangle_count()).sum();
        assert!(near_tris > 2 * baked.stats.triangles);
    }

    #[test]
    fn an_empty_forest_bakes_to_nothing() {
        let baked = bake_forest(&Forest::default(), 0);
        assert!(baked.pieces.is_empty());
        assert_eq!(baked.stats.vertices, 0);
    }

    #[test]
    fn tint_stays_in_range() {
        for i in 0..1000 {
            let t = tint(&at(i as f32 * 1.7, i as f32 * -0.3, 5.0, 0.0));
            assert!((0.8..=1.2).contains(&t));
        }
    }

    #[test]
    fn trees_lean_a_little_and_differ_but_keep_their_feet() {
        let mut leans = Vec::new();
        let mut widths = Vec::new();
        for i in 0..400 {
            let inst = at(i as f32 * 2.3, i as f32 * -1.1, 18.0, 0.0);
            let m = one(ForestKind::Conifer, inst, Lod::Far);
            let (lo, hi) = m.bounds().unwrap();
            // The foot is where the instance stands, whatever the lean.
            let foot = m
                .positions
                .iter()
                .find(|p| (p[1] - 3.0).abs() < 1e-4)
                .unwrap();
            assert!((foot[0] - inst.position[0]).abs() < 0.5);
            // The top is displaced by lean times height, and is bounded.
            let top = m
                .positions
                .iter()
                .max_by(|a, b| a[1].total_cmp(&b[1]))
                .unwrap();
            let lean = ((top[0] - inst.position[0]).powi(2) + (top[2] - inst.position[2]).powi(2))
                .sqrt()
                / 18.0;
            assert!(lean < 0.25, "{lean}");
            leans.push(lean);
            widths.push(hi[0] - lo[0]);
        }
        let max = leans.iter().copied().fold(0.0, f32::max);
        let mean = leans.iter().sum::<f32>() / leans.len() as f32;
        assert!(max > 0.05 && mean > 0.01 && mean < 0.06, "{mean} {max}");
        let (wlo, whi) = widths
            .iter()
            .fold((f32::MAX, 0.0f32), |(a, b), &w| (a.min(w), b.max(w)));
        assert!(whi > 1.2 * wlo, "crown widths {wlo} to {whi}");
        // Low plants stand straight.
        let b = one(ForestKind::Undergrowth, at(5.0, 5.0, 1.0, 0.0), Lod::Far);
        let top = b
            .positions
            .iter()
            .max_by(|a, c| a[1].total_cmp(&c[1]))
            .unwrap();
        assert!((top[0] - 5.0).abs() < 1e-4 && (top[2] - 5.0).abs() < 1e-4);
    }

    #[test]
    fn crowded_chunks_thin_their_small_plants_close_up() {
        let mut chunk = Chunk::default();
        chunk.instances[ForestKind::YoungTree.index()] = vec![at(1.0, 1.0, 4.0, 0.0); 100];
        assert_eq!(near_density(&chunk, ForestKind::YoungTree), 1.0);
        chunk.instances[ForestKind::YoungTree.index()] = vec![at(1.0, 1.0, 4.0, 0.0); 2000];
        chunk.instances[ForestKind::Undergrowth.index()] = vec![at(2.0, 2.0, 1.0, 0.0); 2000];
        let d = near_density(&chunk, ForestKind::YoungTree);
        assert!((0.33..0.5).contains(&d), "{d}");
        assert_eq!(near_density(&chunk, ForestKind::Conifer), 1.0);
        // Thinner means fewer triangles, never more.
        let inst = at(0.0, 0.0, 4.0, 0.0);
        let tris = |density: f32| {
            let mut parts = Parts::default();
            let models = Models::new();
            models.emit_thinned(ForestKind::YoungTree, &inst, Lod::Near, density, &mut parts);
            counts(&parts).1
        };
        assert!(tris(0.33) < tris(1.0));
    }
}
