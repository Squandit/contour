//! The terrain cut into one mesh per kind of ground, so each kind can wear
//! its own tiling texture.
//!
//! The terrain is the same lattice mesh as [`crate::terrain`], in the same
//! chunks. Every triangle belongs to one [`Layer`], chosen from the ground
//! raster, and goes into that layer's [`Role::Base`] piece (opaque). To hide
//! the edge between two kinds of ground:
//!
//! - Every vertex has a weight for each layer: its own cell counts double,
//!   and the 3 by 3 vertices around it share the rest. The weights add up
//!   to 1 and fall off over about a metre either side of a border.
//! - A triangle of layer A that has a vertex with some weight for layer B is
//!   also in B's [`Role::Edge`] piece for A (`Edge { under: A }`), which is
//!   drawn over it with alpha blending. The vertex alpha is B's share of the
//!   two weights, `wB / (wA + wB)`, so at a vertex the two sides of a border
//!   carry alphas that add up to 1. The game's ground shader turns that
//!   smooth share into a ragged edge (clumps of grass poking into a path)
//!   with the textures' heights and a noise, in a way that gives the same
//!   colour from both sides, so there is no seam where the base triangles
//!   change layer. Because each edge piece knows the layer it lies on, its
//!   material can read that layer's height map too.
//!
//! The vertex colour is [`tint`]: a gain that makes the texture read as the
//! layer's colour on average, times a slow wander in brightness. The shader
//! multiplies it into the texture.
//!
//! Pieces carry no texture coordinates or tangents: the shader works both
//! out from the world position and the normal (the texture runs east along
//! world x and south along world z; the tangent is east laid flat on the
//! surface), which keeps the vertex data small and the texture continuous
//! across chunks.

use contour_terrain::Grid;

use crate::ground_layers::{LAYER_COUNT, Layer, tint};
use crate::terrain::Lattice;

/// A layer with less weight than this at a vertex is left out of an overlay.
pub const EDGE_MIN: f32 = 0.03;

/// What a piece of terrain mesh is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Role {
    /// The layer's own triangles, opaque.
    Base,
    /// Triangles of layer `under` that the layer bleeds into, alpha blended
    /// over them; the vertex alpha is the layer's share of the two weights.
    Edge { under: Layer },
}

/// One mesh of one layer in one role, in one chunk. Plain vertex arrays that
/// line up.
#[derive(Clone, Debug, PartialEq)]
pub struct TerrainPiece {
    pub layer: Layer,
    pub role: Role,
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    /// Linear RGBA: the [`tint`] and the blend alpha.
    pub colors: Vec<[f32; 4]>,
    pub indices: Vec<u32>,
    /// Smallest and largest corner of the vertices.
    pub min: [f32; 3],
    pub max: [f32; 3],
}

impl TerrainPiece {
    pub fn vertex_count(&self) -> usize {
        self.positions.len()
    }

    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }
}

/// The pieces of one square of terrain: base pieces first, then the edge
/// overlays.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct TerrainChunk {
    pub pieces: Vec<TerrainPiece>,
}

impl TerrainChunk {
    pub fn vertex_count(&self) -> usize {
        self.pieces.iter().map(TerrainPiece::vertex_count).sum()
    }

    pub fn triangle_count(&self) -> usize {
        self.pieces.iter().map(TerrainPiece::triangle_count).sum()
    }

    /// The vertices in base pieces, or in edge pieces.
    pub fn vertices_of(&self, edge: bool) -> usize {
        self.pieces
            .iter()
            .filter(|p| matches!(p.role, Role::Edge { .. }) == edge)
            .map(TerrainPiece::vertex_count)
            .sum()
    }
}

/// The terrain of `heights`, in chunks about `chunk_size_m` metres across
/// (the same chunks, in the same order, as [`crate::terrain_chunks`] with the
/// same `max_vertices`), cut by the layer of each cell of `layers` (a grid of
/// [`Layer`] numbers over the same ground; see
/// [`crate::ground_layers::layer_grid`]).
pub fn terrain_layer_chunks(
    heights: &Grid<f32>,
    layers: &Grid<u8>,
    max_vertices: usize,
    chunk_size_m: f64,
) -> Vec<TerrainChunk> {
    let lattice = Lattice::new(heights, max_vertices);
    if lattice.cols.len() < 2 || lattice.rows.len() < 2 {
        return Vec::new();
    }
    let (nc, nr) = (lattice.cols.len(), lattice.rows.len());
    let own: Vec<u8> = (0..nr)
        .flat_map(|j| (0..nc).map(move |i| (i, j)))
        .map(|(i, j)| layer_at(layers, lattice.ground(i, j)))
        .collect();
    let weights = Weights { own: &own, nc, nr };
    lattice
        .chunk_ranges(chunk_size_m)
        .into_iter()
        .map(|(i0, i1, j0, j1)| build_chunk(&lattice, &weights, i0, i1, j0, j1))
        .collect()
}

/// The layer number at a ground point, clamped to the grid's edge.
fn layer_at(layers: &Grid<u8>, p: contour_map::Point) -> u8 {
    let (fx, fy) = layers.cell_coords(p);
    let x = (fx.round().max(0.0) as usize).min(layers.width.saturating_sub(1));
    let y = (fy.round().max(0.0) as usize).min(layers.height.saturating_sub(1));
    layers.data.get(y * layers.width + x).copied().unwrap_or(0)
}

/// The weight of every layer at the lattice vertices.
struct Weights<'a> {
    own: &'a [u8],
    nc: usize,
    nr: usize,
}

impl Weights<'_> {
    /// The weights at vertex `(i, j)`: its own layer counts double and the
    /// 3 by 3 vertices round it (a tent filter, edges repeated) share the
    /// rest. They add up to 1.
    fn at(&self, i: usize, j: usize) -> [f32; LAYER_COUNT] {
        let mut w = [0.0f32; LAYER_COUNT];
        let mine = usize::from(self.own[j * self.nc + i]).min(LAYER_COUNT - 1);
        w[mine] += 2.0;
        for dj in -1i32..=1 {
            for di in -1i32..=1 {
                let ii = (i as i32 + di).clamp(0, self.nc as i32 - 1) as usize;
                let jj = (j as i32 + dj).clamp(0, self.nr as i32 - 1) as usize;
                let layer = usize::from(self.own[jj * self.nc + ii]).min(LAYER_COUNT - 1);
                w[layer] += ((2 - di.abs()) * (2 - dj.abs())) as f32 / 16.0;
            }
        }
        w.map(|v| v / 3.0)
    }
}

/// The share of layer `a` in the pair `a`, `b` at a vertex with these
/// weights: `wa / (wa + wb)`, a half where neither has any weight (a vertex
/// of a third layer, at a corner where three meet).
fn share(w: &[f32; LAYER_COUNT], a: usize, b: usize) -> f32 {
    let (wa, wb) = (w[a], w[b]);
    if wa + wb < 1e-6 { 0.5 } else { wa / (wa + wb) }
}

/// A piece being built. `remap` maps a chunk vertex to its number in the
/// piece, or `u32::MAX` if it has none yet.
struct Builder {
    piece: TerrainPiece,
    remap: Vec<u32>,
}

impl Builder {
    fn new(layer: Layer, role: Role, vertices: usize) -> Self {
        Builder {
            piece: TerrainPiece {
                layer,
                role,
                positions: Vec::new(),
                normals: Vec::new(),
                colors: Vec::new(),
                indices: Vec::new(),
                min: [f32::MAX; 3],
                max: [f32::MIN; 3],
            },
            remap: vec![u32::MAX; vertices],
        }
    }

    /// Adds a triangle of chunk vertices, with the blend alpha of each.
    fn triangle(&mut self, chunk: &Chunk, verts: [usize; 3], alphas: [f32; 3]) {
        for (&k, &a) in verts.iter().zip(&alphas) {
            let index = self.vertex(chunk, k, a);
            self.piece.indices.push(index);
        }
    }

    /// The piece's vertex for chunk vertex `k`, made on first use. The alpha
    /// of a vertex is the same in every triangle of the piece that uses it
    /// (it depends only on the vertex and the piece's two layers), so it is
    /// set when the vertex is made.
    fn vertex(&mut self, chunk: &Chunk, k: usize, alpha: f32) -> u32 {
        if self.remap[k] != u32::MAX {
            return self.remap[k];
        }
        let piece = &mut self.piece;
        let index = piece.positions.len() as u32;
        let (p, n) = (chunk.positions[k], chunk.normals[k]);
        let (gx, gy) = chunk.ground[k];
        let t = tint(piece.layer, gx, gy);
        piece.colors.push([t[0], t[1], t[2], alpha]);
        piece.positions.push(p);
        piece.normals.push(n);
        for (axis, v) in p.iter().enumerate() {
            piece.min[axis] = piece.min[axis].min(*v);
            piece.max[axis] = piece.max[axis].max(*v);
        }
        self.remap[k] = index;
        index
    }
}

/// What the chunk's pieces share.
struct Chunk {
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    /// Ground metres (east, north).
    ground: Vec<(f64, f64)>,
    weights: Vec<[f32; LAYER_COUNT]>,
    /// The layers with weight over [`EDGE_MIN`] at each vertex, as bits.
    masks: Vec<u16>,
}

fn build_chunk(
    lattice: &Lattice,
    weights: &Weights,
    i0: usize,
    i1: usize,
    j0: usize,
    j1: usize,
) -> TerrainChunk {
    let (w, h) = (i1 - i0 + 1, j1 - j0 + 1);
    let mut chunk = Chunk {
        positions: Vec::with_capacity(w * h),
        normals: Vec::with_capacity(w * h),
        ground: Vec::with_capacity(w * h),
        weights: Vec::with_capacity(w * h),
        masks: Vec::with_capacity(w * h),
    };
    for j in j0..=j1 {
        for i in i0..=i1 {
            let p = lattice.ground(i, j);
            chunk
                .positions
                .push(crate::mesh::to_world(p, f64::from(lattice.height(i, j))));
            chunk.normals.push(lattice.normal(i, j));
            chunk.ground.push((p.x, p.y));
            let wt = weights.at(i, j);
            let mask = wt
                .iter()
                .enumerate()
                .filter(|&(_, &v)| v > EDGE_MIN)
                .fold(0u16, |m, (l, _)| m | 1 << l);
            chunk.weights.push(wt);
            chunk.masks.push(mask);
        }
    }

    let mut base: [Option<Builder>; LAYER_COUNT] = Default::default();
    // Edge pieces by (overlay layer, layer under it).
    let mut edge: Vec<Option<Builder>> = (0..LAYER_COUNT * LAYER_COUNT).map(|_| None).collect();
    let index = |i: usize, j: usize| j * w + i;
    for j in 0..h - 1 {
        for i in 0..w - 1 {
            let (a, b) = (index(i, j), index(i + 1, j));
            let (c, d) = (index(i + 1, j + 1), index(i, j + 1));
            // Rows run north, so these are counter-clockwise from above.
            for tri in [[a, b, c], [a, c, d]] {
                add_triangle(&chunk, tri, &mut base, &mut edge);
            }
        }
    }

    let mut pieces: Vec<TerrainPiece> = base.into_iter().flatten().map(|b| b.piece).collect();
    pieces.extend(edge.into_iter().flatten().map(|b| b.piece));
    TerrainChunk { pieces }
}

/// Puts one triangle into its base piece and into the edge overlay of every
/// other layer that reaches it.
fn add_triangle(
    chunk: &Chunk,
    tri: [usize; 3],
    base: &mut [Option<Builder>; LAYER_COUNT],
    edge: &mut [Option<Builder>],
) {
    let union = tri.iter().fold(0u16, |m, &k| m | chunk.masks[k]);
    // The layer with the most weight over the three corners; the later
    // layer on a tie.
    let mut best = 0;
    let mut best_sum = f32::MIN;
    for l in 0..LAYER_COUNT {
        if union & (1 << l) == 0 {
            continue;
        }
        let sum: f32 = tri.iter().map(|&k| chunk.weights[k][l]).sum();
        if sum >= best_sum {
            best = l;
            best_sum = sum;
        }
    }
    let layer = Layer::ALL[best];
    let n = chunk.positions.len();
    base[best]
        .get_or_insert_with(|| Builder::new(layer, Role::Base, n))
        .triangle(chunk, tri, [1.0; 3]);
    let others = union & !(1 << best);
    for l in 0..LAYER_COUNT {
        if others & (1 << l) != 0 {
            let alphas = tri.map(|k| share(&chunk.weights[k], l, best));
            edge[l * LAYER_COUNT + best]
                .get_or_insert_with(|| Builder::new(Layer::ALL[l], Role::Edge { under: layer }, n))
                .triangle(chunk, tri, alphas);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terrain::terrain_chunks;
    use contour_map::{Point, Rect};

    /// A flat or gently tilted heightfield of `w` by `h` metre cells.
    fn field(w: usize, h: usize) -> Grid<f32> {
        let mut g = Grid::new(Point::new(10.0, 20.0), 1.0, w, h, 0.0f32);
        for y in 0..h {
            for x in 0..w {
                g.set(x, y, 0.3 * x as f32 + 0.1 * y as f32);
            }
        }
        g
    }

    /// Layers by column: `split` and beyond is `second`.
    fn two_zones(g: &Grid<f32>, split: usize, first: Layer, second: Layer) -> Grid<u8> {
        let mut l = Grid::new(g.origin, g.cell, g.width, g.height, first as u8);
        for y in 0..g.height {
            for x in split..g.width {
                l.set(x, y, second as u8);
            }
        }
        l
    }

    fn area_of(g: &Grid<f32>) -> Rect {
        Rect {
            min: g.position(0, 0),
            max: g.position(g.width - 1, g.height - 1),
        }
    }

    fn edge_on(under: Layer) -> Role {
        Role::Edge { under }
    }

    fn pieces(
        chunks: &[TerrainChunk],
        layer: Layer,
        role: Role,
    ) -> impl Iterator<Item = &TerrainPiece> {
        chunks
            .iter()
            .flat_map(|c| &c.pieces)
            .filter(move |p| p.layer == layer && p.role == role)
    }

    #[test]
    fn one_layer_is_the_terrain() {
        let g = field(21, 15);
        let layers = Grid::new(g.origin, g.cell, 21, 15, Layer::Grass as u8);
        let chunks = terrain_layer_chunks(&g, &layers, 10_000, 10.0);
        let plain = terrain_chunks(&g, area_of(&g), 10_000, 10.0);
        assert_eq!(chunks.len(), plain.len());
        for (c, p) in chunks.iter().zip(&plain) {
            // One base piece and nothing else; same vertices as the plain
            // mesh.
            assert_eq!(c.pieces.len(), 1);
            assert_eq!(c.pieces[0].role, Role::Base);
            assert_eq!(c.pieces[0].triangle_count(), p.triangle_count());
            assert_eq!(c.pieces[0].vertex_count(), p.vertex_count());
            // The same vertices, in the order the triangles first use them.
            let bits = |v: &[[f32; 3]]| {
                let mut b: Vec<[u32; 3]> = v.iter().map(|p| p.map(f32::to_bits)).collect();
                b.sort_unstable();
                b
            };
            assert_eq!(bits(&c.pieces[0].positions), bits(&p.positions));
            assert!(c.pieces[0].colors.iter().all(|c| c[3] == 1.0));
            assert!(
                c.pieces[0]
                    .normals
                    .iter()
                    .all(|n| { (n[0] * n[0] + n[1] * n[1] + n[2] * n[2] - 1.0).abs() < 1e-4 })
            );
        }
    }

    #[test]
    fn every_triangle_is_in_exactly_one_base_piece() {
        let g = field(33, 25);
        let layers = two_zones(&g, 14, Layer::Grass, Layer::Paving);
        let chunks = terrain_layer_chunks(&g, &layers, 10_000, 10.0);
        let plain = terrain_chunks(&g, area_of(&g), 10_000, 10.0);
        let base: usize = chunks
            .iter()
            .flat_map(|c| &c.pieces)
            .filter(|p| p.role == Role::Base)
            .map(TerrainPiece::triangle_count)
            .sum();
        let all: usize = plain.iter().map(|m| m.triangle_count()).sum();
        assert_eq!(base, all);
        for piece in chunks.iter().flat_map(|c| &c.pieces) {
            let n = piece.vertex_count() as u32;
            assert_eq!(piece.indices.len() % 3, 0);
            assert!(piece.indices.iter().all(|&i| i < n));
            assert_eq!(piece.normals.len(), piece.vertex_count());
            assert_eq!(piece.colors.len(), piece.vertex_count());
            assert!(piece.positions.iter().flatten().all(|v| v.is_finite()));
            for p in &piece.positions {
                for (axis, v) in p.iter().enumerate() {
                    assert!(*v >= piece.min[axis] && *v <= piece.max[axis]);
                }
            }
        }
    }

    #[test]
    fn a_border_is_a_short_soft_blend() {
        let g = field(41, 11);
        let layers = two_zones(&g, 20, Layer::Grass, Layer::Paving);
        let chunks = terrain_layer_chunks(&g, &layers, 10_000, 100.0);
        // Paving bleeds over grass triangles and grass over paving ones.
        let over_grass: Vec<_> = pieces(&chunks, Layer::Paving, edge_on(Layer::Grass)).collect();
        let over_paving: Vec<_> = pieces(&chunks, Layer::Grass, edge_on(Layer::Paving)).collect();
        assert_eq!(over_grass.len(), 1);
        assert_eq!(over_paving.len(), 1);
        for piece in [over_grass[0], over_paving[0]] {
            let alphas: Vec<f32> = piece.colors.iter().map(|c| c[3]).collect();
            assert!(alphas.iter().all(|&a| (0.0..=1.0).contains(&a)));
            assert!(alphas.iter().any(|&a| a > 0.3), "the blend is visible");
            assert!(alphas.iter().any(|&a| a < 0.1), "and it fades out");
            // Nowhere near the border: nothing.
            for (p, c) in piece.positions.iter().zip(&piece.colors) {
                if (p[0] - 30.0).abs() > 3.0 {
                    assert!(c[3] < 0.05, "blend far from the border at {p:?}: {}", c[3]);
                }
            }
        }
        // Triangles well inside a zone have no overlay at all: the overlays
        // are small beside the bases.
        let edge: usize = chunks
            .iter()
            .flat_map(|c| &c.pieces)
            .filter(|p| p.role != Role::Base)
            .map(TerrainPiece::triangle_count)
            .sum();
        let base: usize = chunks
            .iter()
            .flat_map(|c| &c.pieces)
            .filter(|p| p.role == Role::Base)
            .map(TerrainPiece::triangle_count)
            .sum();
        assert!(
            edge * 5 < base,
            "{edge} overlay against {base} base triangles"
        );
    }

    #[test]
    fn colour_is_continuous_across_a_border() {
        // A vertex shared by a grass triangle and a paving triangle gets
        // paving's share as the alpha of the overlay on the grass side and
        // grass's share as the alpha of the overlay on the paving side.
        // They add up to 1, so both sides blend to the same colour.
        let g = field(41, 11);
        let layers = two_zones(&g, 20, Layer::Grass, Layer::Paving);
        let chunks = terrain_layer_chunks(&g, &layers, 10_000, 100.0);
        let alphas = |layer: Layer, under: Layer| -> std::collections::HashMap<[u32; 3], f32> {
            pieces(&chunks, layer, edge_on(under))
                .flat_map(|p| {
                    p.positions
                        .iter()
                        .zip(&p.colors)
                        .map(|(pos, c)| (pos.map(f32::to_bits), c[3]))
                })
                .collect()
        };
        let (over_grass, over_paving) = (
            alphas(Layer::Paving, Layer::Grass),
            alphas(Layer::Grass, Layer::Paving),
        );
        let mut shared = 0;
        for (pos, a) in &over_grass {
            if let Some(b) = over_paving.get(pos) {
                shared += 1;
                assert!((a + b - 1.0).abs() < 1e-4, "{a} and {b} do not add up");
            }
        }
        assert!(shared >= 10, "only {shared} shared vertices");
    }

    #[test]
    fn weights_add_up_to_one() {
        let own: Vec<u8> = (0..30).map(|k| (k * 7 % 10) as u8).collect();
        let weights = Weights {
            own: &own,
            nc: 6,
            nr: 5,
        };
        for j in 0..5 {
            for i in 0..6 {
                let w = weights.at(i, j);
                assert!((w.iter().sum::<f32>() - 1.0).abs() < 1e-5);
                assert!(w.iter().all(|&v| v >= 0.0));
                // The vertex's own layer always has the most.
                let mine = usize::from(own[j * 6 + i]);
                assert!(w.iter().all(|&v| v <= w[mine] + 1e-6));
            }
        }
    }

    #[test]
    fn a_narrow_path_survives() {
        // A path one cell wide down a grass field.
        let g = field(31, 21);
        let mut layers = Grid::new(g.origin, g.cell, 31, 21, Layer::Grass as u8);
        for y in 0..21 {
            layers.set(15, y, Layer::Path as u8);
        }
        let chunks = terrain_layer_chunks(&g, &layers, 10_000, 100.0);
        let path: usize = pieces(&chunks, Layer::Path, Role::Base)
            .map(TerrainPiece::triangle_count)
            .sum();
        assert!(path >= 20, "path triangles: {path}");
        // Paths win a tie against grass, so they are not broken up.
        let first_row_path = pieces(&chunks, Layer::Path, Role::Base)
            .next()
            .expect("a path piece");
        assert!(first_row_path.positions.iter().any(|p| p[0] == 25.0));
    }

    #[test]
    fn edge_pieces_know_the_layer_under_them() {
        // Grass, a path and sand side by side: the path's overlay on grass
        // and its overlay on sand are separate pieces, and every triangle of
        // an overlay is a triangle of the base it says it lies on.
        let g = field(41, 11);
        let mut layers = two_zones(&g, 25, Layer::Grass, Layer::Sand);
        for y in 0..11 {
            for x in 18..25 {
                layers.set(x, y, Layer::Path as u8);
            }
        }
        let chunks = terrain_layer_chunks(&g, &layers, 10_000, 100.0);
        let tris = |p: &TerrainPiece| -> Vec<[[u32; 3]; 3]> {
            p.indices
                .chunks(3)
                .map(|t| {
                    let mut v = [0, 1, 2].map(|k| p.positions[t[k] as usize].map(f32::to_bits));
                    v.sort_unstable();
                    v
                })
                .collect()
        };
        for under in [Layer::Grass, Layer::Sand] {
            let overlay: Vec<_> = pieces(&chunks, Layer::Path, edge_on(under)).collect();
            assert_eq!(overlay.len(), 1, "path over {under:?}");
            let base: std::collections::HashSet<_> =
                pieces(&chunks, under, Role::Base).flat_map(tris).collect();
            assert!(tris(overlay[0]).iter().all(|t| base.contains(t)));
        }
    }

    #[test]
    fn a_share_is_a_half_where_neither_layer_is() {
        let mut w = [0.0; LAYER_COUNT];
        w[0] = 0.75;
        w[1] = 0.25;
        assert_eq!(share(&w, 1, 0), 0.25);
        assert_eq!(share(&w, 0, 1), 0.75);
        assert_eq!(share(&w, 2, 3), 0.5);
    }

    #[test]
    fn colours_carry_the_tint() {
        let g = field(9, 9);
        let layers = Grid::new(g.origin, g.cell, 9, 9, Layer::Paving as u8);
        let chunks = terrain_layer_chunks(&g, &layers, 10_000, 100.0);
        let piece = &chunks[0].pieces[0];
        let k = 7;
        let want = tint(
            Layer::Paving,
            f64::from(piece.positions[k][0]),
            -f64::from(piece.positions[k][2]),
        );
        assert_eq!(&piece.colors[k][..3], &want[..]);
    }

    #[test]
    fn subsampled_lattices_and_tiny_grids() {
        let g = field(101, 61);
        let layers = Grid::new(g.origin, g.cell, 101, 61, Layer::Grass as u8);
        let chunks = terrain_layer_chunks(&g, &layers, 1000, 20.0);
        assert!(!chunks.is_empty());
        let verts: usize = chunks.iter().map(|c| c.vertices_of(false)).sum();
        // Chunks repeat their shared edge vertices, but stay near the budget.
        assert!(verts < 2000, "{verts}");
        let tiny = Grid::new(Point::default(), 1.0, 1, 5, 0.0f32);
        let l = Grid::new(Point::default(), 1.0, 1, 5, 0u8);
        assert!(terrain_layer_chunks(&tiny, &l, 100, 10.0).is_empty());
    }
}
