//! The ground as a grid mesh, whole or in chunks.
//!
//! Vertices sit on height grid cell centres. When the grid has more cells
//! than the vertex budget allows, every n-th row and column is used (always
//! keeping the last ones, so the mesh covers the whole grid). Normals come
//! from the slope between neighbouring vertices, so chunks cut from the
//! same grid line up with no visible seams.

use contour_map::{Point, Rect};
use contour_terrain::Grid;

use crate::mesh::{MeshData, normalize_or, to_world};

/// One mesh for the whole height grid, with at most `max_vertices`
/// vertices (at least 4). UVs map ground positions in `uv_area` (ground
/// metres, `min` is the south-west corner) to the map texture: u runs west
/// to east, v runs north (0) to south (1), as images are stored top row
/// first.
pub fn terrain_mesh(heights: &Grid<f32>, uv_area: Rect, max_vertices: usize) -> MeshData {
    let lattice = Lattice::new(heights, max_vertices);
    if lattice.cols.len() < 2 || lattice.rows.len() < 2 {
        return MeshData::new();
    }
    lattice.mesh(
        0,
        lattice.cols.len() - 1,
        0,
        lattice.rows.len() - 1,
        uv_area,
    )
}

/// The same surface as [`terrain_mesh`], cut into square chunks about
/// `chunk_size_m` metres across, so the game can cull what's out of view.
/// `max_vertices` is the budget for all chunks together. Chunks are listed
/// row by row from the south-west corner.
pub fn terrain_chunks(
    heights: &Grid<f32>,
    uv_area: Rect,
    max_vertices: usize,
    chunk_size_m: f64,
) -> Vec<MeshData> {
    let lattice = Lattice::new(heights, max_vertices);
    if lattice.cols.len() < 2 || lattice.rows.len() < 2 {
        return Vec::new();
    }
    lattice
        .chunk_ranges(chunk_size_m)
        .into_iter()
        .map(|(i0, i1, j0, j1)| lattice.mesh(i0, i1, j0, j1, uv_area))
        .collect()
}

/// How many grid lines [`terrain_mesh`] and [`terrain_chunks`] skip between
/// vertices for this budget: 1 uses every row and column, 2 every other one,
/// and so on. The last row and column are always used as well. The land
/// beyond the map's edge (see [`crate::surroundings`]) uses it to join the
/// mesh without a crack.
pub fn terrain_lattice_step(heights: &Grid<f32>, max_vertices: usize) -> usize {
    Lattice::new(heights, max_vertices).step
}

/// The grid rows and columns that become mesh vertices.
pub(crate) struct Lattice<'a> {
    pub(crate) grid: &'a Grid<f32>,
    pub(crate) step: usize,
    pub(crate) cols: Vec<usize>,
    pub(crate) rows: Vec<usize>,
}

impl<'a> Lattice<'a> {
    pub(crate) fn new(grid: &'a Grid<f32>, max_vertices: usize) -> Self {
        let budget = max_vertices.max(4);
        let along = |n: usize, step: usize| {
            if n == 0 {
                0
            } else {
                (n - 1).div_ceil(step) + 1
            }
        };
        let mut step = 1;
        while along(grid.width, step) * along(grid.height, step) > budget
            && step < grid.width.max(grid.height)
        {
            step += 1;
        }
        let pick = |n: usize| {
            let mut v: Vec<usize> = (0..n).step_by(step).collect();
            if n > 0 && v.last() != Some(&(n - 1)) {
                v.push(n - 1);
            }
            v
        };
        Lattice {
            grid,
            step,
            cols: pick(grid.width),
            rows: pick(grid.height),
        }
    }

    /// The lattice index ranges `(i0, i1, j0, j1)` of the square chunks about
    /// `chunk_size_m` metres across, row by row from the south-west corner.
    /// Neighbouring chunks share their edge vertices.
    pub(crate) fn chunk_ranges(&self, chunk_size_m: f64) -> Vec<(usize, usize, usize, usize)> {
        let spacing = self.grid.cell * self.step as f64;
        let per_chunk = if chunk_size_m.is_finite() && spacing > 0.0 {
            ((chunk_size_m / spacing).round() as usize).max(1)
        } else {
            usize::MAX
        };
        let (last_col, last_row) = (self.cols.len() - 1, self.rows.len() - 1);
        let mut ranges = Vec::new();
        for j0 in (0..last_row).step_by(per_chunk.min(last_row)) {
            for i0 in (0..last_col).step_by(per_chunk.min(last_col)) {
                let i1 = i0.saturating_add(per_chunk).min(last_col);
                let j1 = j0.saturating_add(per_chunk).min(last_row);
                ranges.push((i0, i1, j0, j1));
            }
        }
        ranges
    }

    pub(crate) fn height(&self, i: usize, j: usize) -> f32 {
        let h = *self.grid.get(self.cols[i], self.rows[j]);
        if h.is_finite() { h } else { 0.0 }
    }

    pub(crate) fn ground(&self, i: usize, j: usize) -> Point {
        self.grid.position(self.cols[i], self.rows[j])
    }

    /// Unit normal from central differences over neighbouring vertices
    /// (one-sided at the edges).
    pub(crate) fn normal(&self, i: usize, j: usize) -> [f32; 3] {
        let (i0, i1) = (i.saturating_sub(1), (i + 1).min(self.cols.len() - 1));
        let (j0, j1) = (j.saturating_sub(1), (j + 1).min(self.rows.len() - 1));
        let dx = self.ground(i1, j).x - self.ground(i0, j).x;
        let dy = self.ground(i, j1).y - self.ground(i, j0).y;
        let gx = if dx > 0.0 {
            f64::from(self.height(i1, j) - self.height(i0, j)) / dx
        } else {
            0.0
        };
        let gy = if dy > 0.0 {
            f64::from(self.height(i, j1) - self.height(i, j0)) / dy
        } else {
            0.0
        };
        // Surface y = h(east, north) with world z = -north.
        normalize_or([-gx as f32, 1.0, gy as f32], [0.0, 1.0, 0.0])
    }

    /// Mesh over lattice columns `i0..=i1` and rows `j0..=j1`.
    fn mesh(&self, i0: usize, i1: usize, j0: usize, j1: usize, uv_area: Rect) -> MeshData {
        let mut mesh = MeshData::new();
        let (w, h) = (i1 - i0 + 1, j1 - j0 + 1);
        mesh.positions.reserve(w * h);
        mesh.indices.reserve((w - 1) * (h - 1) * 6);
        let (uw, uh) = (uv_area.width(), uv_area.height());
        for j in j0..=j1 {
            for i in i0..=i1 {
                let p = self.ground(i, j);
                let u = if uw > 0.0 {
                    (p.x - uv_area.min.x) / uw
                } else {
                    0.0
                };
                let v = if uh > 0.0 {
                    (uv_area.max.y - p.y) / uh
                } else {
                    0.0
                };
                mesh.push_vertex(
                    to_world(p, f64::from(self.height(i, j))),
                    self.normal(i, j),
                    [u as f32, v as f32],
                );
            }
        }
        let index = |i: usize, j: usize| (j * w + i) as u32;
        for j in 0..h - 1 {
            for i in 0..w - 1 {
                // Rows run north, so these are counter-clockwise from above.
                let (a, b, c, d) = (
                    index(i, j),
                    index(i + 1, j),
                    index(i + 1, j + 1),
                    index(i, j + 1),
                );
                mesh.push_triangle(a, b, c);
                mesh.push_triangle(a, c, d);
            }
        }
        mesh
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A plane rising 0.5 m per metre to the east.
    fn ramp(width: usize, height: usize) -> Grid<f32> {
        let mut g = Grid::new(Point::new(10.0, 20.0), 1.0, width, height, 0.0f32);
        for y in 0..height {
            for x in 0..width {
                g.set(x, y, x as f32 * 0.5);
            }
        }
        g
    }

    fn area_of(g: &Grid<f32>) -> Rect {
        Rect {
            min: g.position(0, 0),
            max: g.position(g.width - 1, g.height - 1),
        }
    }

    #[test]
    fn full_resolution_mesh() {
        let g = ramp(5, 4);
        let m = terrain_mesh(&g, area_of(&g), 1000);
        assert_eq!(m.vertex_count(), 20);
        assert_eq!(m.triangle_count(), 4 * 3 * 2);
        assert!(m.is_valid());
        // First vertex is the south-west corner: u 0, v 1.
        assert_eq!(m.positions[0], [10.0, 0.0, -20.0]);
        assert_eq!(m.uvs[0], [0.0, 1.0]);
        assert_eq!(*m.uvs.last().unwrap(), [1.0, 0.0]);
        // Rising to the east, the normal leans west.
        let n = m.normals[6];
        assert!(n[0] < 0.0 && n[1] > 0.0 && n[2].abs() < 1e-6);
        // Faces point up.
        let mut flat = m.clone();
        flat.compute_flat_normals();
        assert!(flat.normals.iter().all(|n| n[1] > 0.0));
    }

    #[test]
    fn north_slope_normal() {
        let mut g = Grid::new(Point::new(0.0, 0.0), 1.0, 3, 3, 0.0f32);
        for y in 0..3 {
            for x in 0..3 {
                g.set(x, y, y as f32);
            }
        }
        let m = terrain_mesh(&g, area_of(&g), 100);
        // Rising to the north (-z), the normal leans south (+z).
        let n = m.normals[4];
        assert!(n[2] > 0.0 && n[1] > 0.0);
    }

    #[test]
    fn subsamples_to_budget_and_keeps_edges() {
        let g = ramp(101, 51);
        let m = terrain_mesh(&g, area_of(&g), 1000);
        assert!(m.vertex_count() <= 1000);
        assert!(m.is_valid());
        let (lo, hi) = m.bounds().unwrap();
        assert_eq!(lo[0], 10.0);
        assert_eq!(hi[0], 110.0);
        assert_eq!(hi[2], -20.0);
        assert_eq!(lo[2], -70.0);
    }

    #[test]
    fn chunks_cover_the_same_surface() {
        let g = ramp(41, 23);
        let whole = terrain_mesh(&g, area_of(&g), 10_000);
        let chunks = terrain_chunks(&g, area_of(&g), 10_000, 10.0);
        assert_eq!(chunks.len(), 4 * 3);
        let tris: usize = chunks.iter().map(MeshData::triangle_count).sum();
        assert_eq!(tris, whole.triangle_count());
        assert!(chunks.iter().all(MeshData::is_valid));
        // Shared edges get the same normals on both sides.
        let a = &chunks[0];
        let b = &chunks[1];
        let edge_a: Vec<_> = (0..a.vertex_count())
            .filter(|&k| a.positions[k][0] == 20.0)
            .map(|k| a.normals[k])
            .collect();
        let edge_b: Vec<_> = (0..b.vertex_count())
            .filter(|&k| b.positions[k][0] == 20.0)
            .map(|k| b.normals[k])
            .collect();
        assert!(!edge_a.is_empty());
        assert_eq!(edge_a, edge_b);
    }

    #[test]
    fn tiny_grids_are_empty() {
        let g = Grid::new(Point::default(), 1.0, 1, 5, 0.0f32);
        assert!(terrain_mesh(&g, area_of(&g), 100).is_empty());
        assert!(terrain_chunks(&g, area_of(&g), 100, 10.0).is_empty());
        let g = ramp(3, 3);
        assert!(terrain_mesh(&g, area_of(&g), 0).vertex_count() <= 9);
    }
}
