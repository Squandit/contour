//! A low-poly picnic table: the 3D model for symbol 531 (prominent man-made
//! feature, x), which on real maps is usually a picnic table (owner).
//!
//! The model is built once in its own frame and the game places a copy at
//! each table: the origin is the middle of the table on the ground, the long
//! axis runs along X and the benches sit either side along Z. Rotating by the
//! symbol's angle (see [`crate::Instance::rotation_y`]) turns the long axis
//! the way the symbol points.

use crate::mesh::MeshData;

/// Length of the top and benches, in metres.
pub const LENGTH_M: f32 = 1.8;
/// Width across both benches, in metres.
pub const WIDTH_M: f32 = 1.5;
/// Height of the table top, in metres.
pub const HEIGHT_M: f32 = 0.75;

/// Width of the table top.
const TOP_WIDTH_M: f32 = 0.75;
const TOP_THICKNESS_M: f32 = 0.05;
/// Width of each bench seat.
const SEAT_WIDTH_M: f32 = 0.3;
const SEAT_THICKNESS_M: f32 = 0.04;
const SEAT_HEIGHT_M: f32 = 0.45;
/// Distance of each end frame from the middle, and the thickness of its boards.
const FRAME_X_M: f32 = 0.7;
const FRAME_THICKNESS_M: f32 = 0.06;

/// The picnic table as flat-shaded boxes: a top, two bench seats, and at
/// each end an upright board under the top with a crosspiece holding the
/// benches. Seven boxes, 84 triangles.
pub fn picnic_table_mesh() -> MeshData {
    let mut m = MeshData::new();
    let half_len = LENGTH_M / 2.0;
    let half_top = TOP_WIDTH_M / 2.0;
    let half_width = WIDTH_M / 2.0;

    // Top.
    m.push_box(
        [-half_len, HEIGHT_M - TOP_THICKNESS_M, -half_top],
        [half_len, HEIGHT_M, half_top],
    );
    for side in [-1.0f32, 1.0] {
        // Bench seat, from just beyond the top to the table's outer edge.
        let (a, b) = (side * (half_width - SEAT_WIDTH_M), side * half_width);
        m.push_box(
            [-half_len, SEAT_HEIGHT_M - SEAT_THICKNESS_M, a.min(b)],
            [half_len, SEAT_HEIGHT_M, a.max(b)],
        );
        // End frames.
        let x = side * FRAME_X_M;
        let (x0, x1) = (x - FRAME_THICKNESS_M / 2.0, x + FRAME_THICKNESS_M / 2.0);
        // Upright board from the ground to the underside of the top.
        m.push_box(
            [x0, 0.0, -half_top * 0.8],
            [x1, HEIGHT_M - TOP_THICKNESS_M, half_top * 0.8],
        );
        // Crosspiece under both seats.
        m.push_box(
            [
                x0,
                SEAT_HEIGHT_M - SEAT_THICKNESS_M - 0.08,
                -half_width + 0.05,
            ],
            [x1, SEAT_HEIGHT_M - SEAT_THICKNESS_M, half_width - 0.05],
        );
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_a_valid_mesh_of_the_stated_size() {
        let m = picnic_table_mesh();
        assert!(m.is_valid());
        assert!(!m.is_empty());
        let (lo, hi) = m.bounds().expect("not empty");
        assert!((hi[0] - lo[0] - LENGTH_M).abs() < 1e-5, "length");
        assert!((hi[2] - lo[2] - WIDTH_M).abs() < 1e-5, "width");
        assert!((hi[1] - HEIGHT_M).abs() < 1e-5, "height");
        assert!(lo[1].abs() < 1e-5, "stands on the ground");
        // Centred on its middle so the symbol's rotation turns it about it.
        assert!((lo[0] + hi[0]).abs() < 1e-5 && (lo[2] + hi[2]).abs() < 1e-5);
    }

    #[test]
    fn faces_point_outward() {
        let m = picnic_table_mesh();
        // Each box is six quads of four vertices; a face's normal must point
        // away from the middle of its box.
        for boxed in 0..m.positions.len() / 24 {
            let vs = &m.positions[boxed * 24..boxed * 24 + 24];
            let mut centre = [0.0f32; 3];
            for v in vs {
                for k in 0..3 {
                    centre[k] += v[k] / 24.0;
                }
            }
            for face in 0..6 {
                let mut face_centre = [0.0f32; 3];
                for corner in 0..4 {
                    for k in 0..3 {
                        face_centre[k] += vs[face * 4 + corner][k] / 4.0;
                    }
                }
                let n = m.normals[boxed * 24 + face * 4];
                let out: f32 = (0..3).map(|k| n[k] * (face_centre[k] - centre[k])).sum();
                assert!(out > 0.0, "box {boxed} face {face} points inward");
            }
        }
    }

    #[test]
    fn is_low_poly() {
        // Seven boxes of twelve triangles.
        assert_eq!(picnic_table_mesh().triangle_count(), 7 * 12);
    }
}
