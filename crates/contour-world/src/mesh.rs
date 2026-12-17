//! Triangle meshes as plain arrays, ready to hand to the GPU.

use contour_map::Point;

/// An indexed triangle list. The vertex arrays line up: vertex `i` has
/// `positions[i]`, `normals[i]` and `uvs[i]` (and `colors[i]` if there are any). Triangles are counter-clockwise
/// seen from the front, which is Bevy's default front face.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MeshData {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    /// Colour per vertex (linear RGBA), or empty for a mesh drawn in one
    /// colour. When filled it lines up with the other arrays.
    pub colors: Vec<[f32; 4]>,
    pub indices: Vec<u32>,
}

/// World position of a ground point (metres, y north) at a height.
pub fn to_world(ground: Point, height: f64) -> [f32; 3] {
    [ground.x as f32, height as f32, -ground.y as f32]
}

impl MeshData {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn vertex_count(&self) -> usize {
        self.positions.len()
    }

    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }

    /// True when there is nothing to draw.
    pub fn is_empty(&self) -> bool {
        self.indices.is_empty()
    }

    /// Adds a vertex and returns its index.
    pub fn push_vertex(&mut self, position: [f32; 3], normal: [f32; 3], uv: [f32; 2]) -> u32 {
        let index = self.positions.len() as u32;
        self.positions.push(position);
        self.normals.push(normal);
        self.uvs.push(uv);
        index
    }

    pub fn push_triangle(&mut self, a: u32, b: u32, c: u32) {
        self.indices.extend_from_slice(&[a, b, c]);
    }

    /// Adds a flat quad from four corners in counter-clockwise order seen
    /// from the front. The normal comes from the diagonals, so slightly
    /// twisted quads still get a sensible one.
    pub fn push_quad(&mut self, corners: [[f32; 3]; 4], uvs: [[f32; 2]; 4]) {
        let [a, b, c, d] = corners;
        let normal = normalize_or(cross(sub(c, a), sub(d, b)), [0.0, 1.0, 0.0]);
        let first = self.positions.len() as u32;
        for (p, uv) in corners.into_iter().zip(uvs) {
            self.push_vertex(p, normal, uv);
        }
        self.push_triangle(first, first + 1, first + 2);
        self.push_triangle(first, first + 2, first + 3);
    }

    /// Adds an axis-aligned box from its smallest to its largest corner,
    /// with six flat faces facing outward. UVs are in metres on each face:
    /// (x, z) on the top and bottom, (z, -y) on the east and west faces and
    /// (x, -y) on the others, so a texture's v runs down the side faces.
    pub fn push_box(&mut self, lo: [f32; 3], hi: [f32; 3]) {
        let [x0, y0, z0] = lo;
        let [x1, y1, z1] = hi;
        // Top, bottom, east, west, south (z up), north; and the axis each
        // is perpendicular to.
        let faces = [
            ([[x0, y1, z1], [x1, y1, z1], [x1, y1, z0], [x0, y1, z0]], 1),
            ([[x0, y0, z0], [x1, y0, z0], [x1, y0, z1], [x0, y0, z1]], 1),
            ([[x1, y0, z1], [x1, y0, z0], [x1, y1, z0], [x1, y1, z1]], 0),
            ([[x0, y0, z0], [x0, y0, z1], [x0, y1, z1], [x0, y1, z0]], 0),
            ([[x0, y0, z1], [x1, y0, z1], [x1, y1, z1], [x0, y1, z1]], 2),
            ([[x1, y0, z0], [x0, y0, z0], [x0, y1, z0], [x1, y1, z0]], 2),
        ];
        for (corners, axis) in faces {
            let uvs = corners.map(|p| match axis {
                1 => [p[0], p[2]],
                0 => [p[2], -p[1]],
                _ => [p[0], -p[1]],
            });
            self.push_quad(corners, uvs);
        }
    }

    /// Colours every vertex from number `from` on, which is how a part of
    /// a mesh gets its own colour. Earlier vertices without a colour turn
    /// white.
    pub fn paint(&mut self, from: usize, color: [f32; 4]) {
        self.colors.resize(from, [1.0; 4]);
        self.colors.resize(self.positions.len(), color);
    }

    /// Adds every vertex and triangle of another mesh.
    pub fn append(&mut self, other: &MeshData) {
        if !self.colors.is_empty() || !other.colors.is_empty() {
            self.colors.resize(self.positions.len(), [1.0; 4]);
            if other.colors.is_empty() {
                self.colors
                    .resize(self.positions.len() + other.positions.len(), [1.0; 4]);
            } else {
                self.colors.extend_from_slice(&other.colors);
            }
        }
        let offset = self.positions.len() as u32;
        self.positions.extend_from_slice(&other.positions);
        self.normals.extend_from_slice(&other.normals);
        self.uvs.extend_from_slice(&other.uvs);
        self.indices
            .extend(other.indices.iter().map(|i| i + offset));
    }

    /// Sets each vertex normal to the area-weighted average of the faces
    /// that share it, for smooth shading.
    pub fn compute_smooth_normals(&mut self) {
        let mut sums = vec![[0.0f32; 3]; self.positions.len()];
        for tri in self.indices.as_chunks::<3>().0 {
            let face = self.face_normal(tri);
            for &i in tri {
                sums[i as usize] = add(sums[i as usize], face);
            }
        }
        self.normals = sums
            .into_iter()
            .map(|n| normalize_or(n, [0.0, 1.0, 0.0]))
            .collect();
    }

    /// Gives every triangle its own three vertices with the face normal,
    /// for faceted shading. This unshares vertices, so the mesh grows.
    pub fn compute_flat_normals(&mut self) {
        let mut out = MeshData::new();
        out.positions.reserve(self.indices.len());
        for tri in self.indices.as_chunks::<3>().0 {
            let normal = normalize_or(self.face_normal(tri), [0.0, 1.0, 0.0]);
            for &i in tri {
                let uv = self.uvs.get(i as usize).copied().unwrap_or_default();
                let v = out.push_vertex(self.positions[i as usize], normal, uv);
                if let Some(&c) = self.colors.get(i as usize) {
                    out.colors.push(c);
                }
                out.indices.push(v);
            }
        }
        *self = out;
    }

    /// Checks the arrays line up, every index is in range and every number
    /// is finite.
    pub fn is_valid(&self) -> bool {
        let n = self.positions.len();
        self.normals.len() == n
            && self.uvs.len() == n
            && (self.colors.is_empty() || self.colors.len() == n)
            && self.colors.iter().flatten().all(|v| v.is_finite())
            && self.indices.len().is_multiple_of(3)
            && self.indices.iter().all(|&i| (i as usize) < n)
            && self.positions.iter().flatten().all(|v| v.is_finite())
            && self.normals.iter().flatten().all(|v| v.is_finite())
            && self.uvs.iter().flatten().all(|v| v.is_finite())
    }

    /// Smallest and largest corner of the box around every vertex.
    pub fn bounds(&self) -> Option<([f32; 3], [f32; 3])> {
        let first = *self.positions.first()?;
        Some(self.positions.iter().fold((first, first), |(lo, hi), p| {
            (
                [lo[0].min(p[0]), lo[1].min(p[1]), lo[2].min(p[2])],
                [hi[0].max(p[0]), hi[1].max(p[1]), hi[2].max(p[2])],
            )
        }))
    }

    /// Height of the highest surface of the mesh straight above or below a
    /// ground point (east, north), or `None` if no triangle covers it.
    /// Vertical faces cover no ground, so they are skipped. This is what a
    /// camera looking straight down would see first, if nothing else were
    /// in the way.
    pub fn top_at(&self, p: Point) -> Option<f64> {
        let (px, pz) = (p.x as f32, -p.y as f32);
        let mut best: Option<f64> = None;
        for t in self.indices.as_chunks::<3>().0 {
            let [a, b, c] = [0, 1, 2].map(|k| self.positions[t[k] as usize]);
            // Cheap box test before the barycentric one.
            if px < a[0].min(b[0]).min(c[0])
                || px > a[0].max(b[0]).max(c[0])
                || pz < a[2].min(b[2]).min(c[2])
                || pz > a[2].max(b[2]).max(c[2])
            {
                continue;
            }
            let det = (b[2] - c[2]) * (a[0] - c[0]) + (c[0] - b[0]) * (a[2] - c[2]);
            if det.abs() < 1e-9 {
                continue;
            }
            let l0 = ((b[2] - c[2]) * (px - c[0]) + (c[0] - b[0]) * (pz - c[2])) / det;
            let l1 = ((c[2] - a[2]) * (px - c[0]) + (a[0] - c[0]) * (pz - c[2])) / det;
            let l2 = 1.0 - l0 - l1;
            let eps = -1e-5;
            if l0 >= eps && l1 >= eps && l2 >= eps {
                let y = f64::from(l0 * a[1] + l1 * b[1] + l2 * c[1]);
                if best.is_none_or(|h| y > h) {
                    best = Some(y);
                }
            }
        }
        best
    }

    /// Unnormalised normal of a triangle; its length is twice the area.
    fn face_normal(&self, tri: &[u32]) -> [f32; 3] {
        let [a, b, c] = [0, 1, 2].map(|k| self.positions[tri[k] as usize]);
        cross(sub(b, a), sub(c, a))
    }
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn add(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// Unit vector along `v`, or `fallback` when `v` is (nearly) zero.
pub(crate) fn normalize_or(v: [f32; 3], fallback: [f32; 3]) -> [f32; 3] {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if len > 1e-12 && len.is_finite() {
        [v[0] / len, v[1] / len, v[2] / len]
    } else {
        fallback
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn box_uvs_are_in_metres() {
        let mut m = MeshData::new();
        m.push_box([0.0, 0.0, 0.0], [2.0, 0.5, 0.75]);
        assert!(m.is_valid());
        for (p, uv) in m.positions.iter().zip(&m.uvs) {
            // Every UV is made of the vertex's own coordinates (the height
            // negated), never the old 0..1 corner values.
            assert!(
                uv.iter().all(|c| [p[0], p[2], -p[1]].contains(c)),
                "{p:?} {uv:?}"
            );
        }
        assert!(m.uvs.iter().any(|uv| uv[0] == 2.0));
    }

    fn square() -> MeshData {
        let mut m = MeshData::new();
        m.push_quad(
            [
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [1.0, 0.0, -1.0],
                [0.0, 0.0, -1.0],
            ],
            [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
        );
        m
    }

    #[test]
    fn map_counter_clockwise_faces_up() {
        // East then north on the map is counter-clockwise from above.
        let m = square();
        assert_eq!(m.normals[0], [0.0, 1.0, 0.0]);
        assert_eq!(m.triangle_count(), 2);
        assert!(m.is_valid());
    }

    #[test]
    fn world_flips_north_to_minus_z() {
        assert_eq!(to_world(Point::new(3.0, 4.0), 5.0), [3.0, 5.0, -4.0]);
    }

    #[test]
    fn append_offsets_indices() {
        let mut a = square();
        a.append(&square());
        assert_eq!(a.vertex_count(), 8);
        assert_eq!(a.triangle_count(), 4);
        assert_eq!(&a.indices[6..], &[4, 5, 6, 4, 6, 7]);
        assert!(a.is_valid());
    }

    #[test]
    fn painted_parts_keep_their_colours_through_append_and_flat_normals() {
        let red = [1.0, 0.0, 0.0, 1.0];
        let mut a = square();
        a.paint(0, red);
        let mut b = square();
        b.append(&a);
        // The plain half turns white, the painted half stays red.
        assert_eq!(b.colors.len(), 8);
        assert_eq!(b.colors[0], [1.0; 4]);
        assert_eq!(b.colors[7], red);
        assert!(b.is_valid());
        b.compute_flat_normals();
        assert_eq!(b.colors.len(), b.vertex_count());
        assert!(b.is_valid());
        // Painting from the middle leaves the first part white.
        let mut c = square();
        c.append(&square());
        c.paint(4, red);
        assert_eq!((c.colors[3], c.colors[4]), ([1.0; 4], red));
    }

    #[test]
    fn smooth_and_flat_normals() {
        let mut m = square();
        m.normals.iter_mut().for_each(|n| *n = [1.0, 0.0, 0.0]);
        m.compute_smooth_normals();
        assert!(m.normals.iter().all(|n| *n == [0.0, 1.0, 0.0]));
        m.compute_flat_normals();
        assert_eq!(m.vertex_count(), 6);
        assert_eq!(m.triangle_count(), 2);
        assert!(m.normals.iter().all(|n| *n == [0.0, 1.0, 0.0]));
        assert!(m.is_valid());
    }

    #[test]
    fn top_at_finds_the_highest_surface() {
        let mut m = square();
        // A second, higher square over the same ground, and a vertical wall.
        m.push_quad(
            [
                [0.0, 2.0, 0.0],
                [1.0, 2.0, 0.0],
                [1.0, 2.0, -1.0],
                [0.0, 2.0, -1.0],
            ],
            [[0.0, 0.0]; 4],
        );
        m.push_quad(
            [
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [1.0, 9.0, 0.0],
                [0.0, 9.0, 0.0],
            ],
            [[0.0, 0.0]; 4],
        );
        assert_eq!(m.top_at(Point::new(0.5, 0.5)), Some(2.0));
        assert_eq!(m.top_at(Point::new(5.0, 0.5)), None);
    }

    #[test]
    fn empty_and_bounds() {
        let m = MeshData::new();
        assert!(m.is_empty());
        assert_eq!(m.bounds(), None);
        let (lo, hi) = square().bounds().unwrap();
        assert_eq!(lo, [0.0, 0.0, -1.0]);
        assert_eq!(hi, [1.0, 0.0, 0.0]);
    }
}
