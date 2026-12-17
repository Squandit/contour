//! Smooth tubes and blobs from a row of cross-sections, for limbs, shoes and
//! fingers.
//!
//! A [`Ring`] is one cross-section: a centre, two half-axes that span the
//! section's plane, and a colour. [`sweep`] joins a row of rings into a
//! closed, smooth-shaded mesh with a colour per vertex. Two rings at the
//! same place with different colours make a hard colour edge (a sock top, a
//! sleeve cuff). The same rings with different sizes make a step.
//!
//! The runner's body and arm (`runner_body.rs`, `arm.rs`) are made of these.

use std::f32::consts::TAU;

use crate::mesh::MeshData;

pub type V3 = [f32; 3];

pub fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

pub fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub fn scale(a: V3, s: f32) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}

pub fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub fn length(a: V3) -> f32 {
    dot(a, a).sqrt()
}

pub fn normalize(a: V3) -> V3 {
    let l = length(a);
    if l < 1e-9 {
        [0.0, 1.0, 0.0]
    } else {
        scale(a, 1.0 / l)
    }
}

/// An sRGB colour (0 to 1 per channel) as the linear RGBA the meshes carry.
pub fn srgb(r: f32, g: f32, b: f32) -> [f32; 4] {
    [r.powf(2.2), g.powf(2.2), b.powf(2.2), 1.0]
}

/// One cross-section: points `centre + cos(a) * u + sin(a) * v`.
#[derive(Clone, Copy, Debug)]
pub struct Ring {
    pub centre: V3,
    /// Half-axes of the section. Their cross product points one way along the
    /// tube (the winding is fixed up, so either way round works).
    pub u: V3,
    pub v: V3,
    pub color: [f32; 4],
}

impl Ring {
    /// A section in the XZ plane (for a tube along Y) at height `y`, with
    /// half-widths `rx` (along X) and `rz` (along Z) and its middle at
    /// `(cx, y, cz)`.
    pub fn level(y: f32, cx: f32, cz: f32, rx: f32, rz: f32, color: [f32; 4]) -> Ring {
        Ring {
            centre: [cx, y, cz],
            u: [rx, 0.0, 0.0],
            v: [0.0, 0.0, rz],
            color,
        }
    }

    /// A section in the XY plane (for a tube along Z, like a shoe) at depth
    /// `z`, with half-width `w` and from `y_low` to `y_high`.
    pub fn upright(z: f32, w: f32, y_low: f32, y_high: f32, color: [f32; 4]) -> Ring {
        Ring {
            centre: [0.0, (y_low + y_high) / 2.0, z],
            u: [w, 0.0, 0.0],
            v: [0.0, (y_high - y_low) / 2.0, 0.0],
            color,
        }
    }
}

/// How a sweep is cut.
#[derive(Clone, Copy, Debug)]
pub struct Cut {
    /// Points round each section.
    pub segments: usize,
    /// 2 is an ellipse; larger is squarer (a shoe, a board), smaller is
    /// pinched.
    pub squareness: f32,
    /// Close the first and last section with a flat cap.
    pub cap_start: bool,
    pub cap_end: bool,
}

impl Default for Cut {
    fn default() -> Self {
        Cut {
            segments: 16,
            squareness: 2.0,
            cap_start: true,
            cap_end: true,
        }
    }
}

/// Point `k` of `n` round a ring.
fn ring_point(ring: &Ring, k: usize, n: usize, squareness: f32) -> V3 {
    let a = TAU * k as f32 / n as f32;
    let (s, c) = a.sin_cos();
    let e = 2.0 / squareness.max(0.5);
    let c = c.signum() * c.abs().powf(e);
    let s = s.signum() * s.abs().powf(e);
    add(ring.centre, add(scale(ring.u, c), scale(ring.v, s)))
}

/// Joins rings into a closed mesh with smooth normals and a colour per
/// vertex. Fewer than two rings gives an empty mesh.
pub fn sweep(rings: &[Ring], cut: Cut) -> MeshData {
    let mut m = MeshData::new();
    let n = cut.segments.max(3);
    if rings.len() < 2 {
        return m;
    }
    let mut first_of = Vec::with_capacity(rings.len());
    for ring in rings {
        first_of.push(m.positions.len() as u32);
        for k in 0..n {
            m.push_vertex(
                ring_point(ring, k, n, cut.squareness),
                [0.0, 1.0, 0.0],
                [0.0, 0.0],
            );
            m.colors.push(ring.color);
        }
    }
    // Which way round is outward? Look at the first quad of the first
    // pair of rings that are apart: the triangle (a, b, a') should face
    // away from the ring's middle.
    let outward_is_ccw = {
        let r0 = &rings[0];
        let a = m.positions[0];
        let b = m.positions[1];
        let a2 = m.positions[n];
        let normal = cross(sub(b, a), sub(a2, a));
        let out = sub(a, r0.centre);
        // A degenerate pair (same place) falls back to the next one.
        if length(normal) > 1e-12 {
            dot(normal, out) > 0.0
        } else {
            let a2 = m.positions[2 * n];
            dot(cross(sub(b, a), sub(a2, a)), out) > 0.0
        }
    };
    for i in 0..rings.len() - 1 {
        for k in 0..n {
            let k2 = (k + 1) % n;
            let a = first_of[i] + k as u32;
            let b = first_of[i] + k2 as u32;
            let a2 = first_of[i + 1] + k as u32;
            let b2 = first_of[i + 1] + k2 as u32;
            if outward_is_ccw {
                m.push_triangle(a, b, a2);
                m.push_triangle(b, b2, a2);
            } else {
                m.push_triangle(a, a2, b);
                m.push_triangle(b, a2, b2);
            }
        }
    }
    // Smooth the sides now, before the caps add their own flat vertices.
    m.compute_smooth_normals();
    let last = rings.len() - 1;
    for (cap, ring_index, facing) in [(cut.cap_start, 0, -1.0f32), (cut.cap_end, last, 1.0)] {
        if !cap {
            continue;
        }
        let ring = &rings[ring_index];
        // The way along the tube at this end.
        let along = if ring_index == 0 {
            sub(rings[1].centre, ring.centre)
        } else {
            sub(ring.centre, rings[last - 1].centre)
        };
        let along = if length(along) > 1e-9 {
            normalize(along)
        } else {
            normalize(cross(ring.u, ring.v))
        };
        let normal = scale(along, facing);
        let centre = m.push_vertex(ring.centre, normal, [0.0, 0.0]);
        m.colors.push(ring.color);
        let base = m.positions.len() as u32;
        for k in 0..n {
            let p = ring_point(ring, k, n, cut.squareness);
            m.push_vertex(p, normal, [0.0, 0.0]);
            m.colors.push(ring.color);
        }
        for k in 0..n as u32 {
            let (p, q) = (base + k, base + (k + 1) % n as u32);
            // Counter-clockwise seen from outside.
            let tri_normal = cross(
                sub(m.positions[p as usize], m.positions[centre as usize]),
                sub(m.positions[q as usize], m.positions[centre as usize]),
            );
            if dot(tri_normal, normal) >= 0.0 {
                m.push_triangle(centre, p, q);
            } else {
                m.push_triangle(centre, q, p);
            }
        }
    }
    m
}

/// A small cone from `base` (a circle of radius `radius`) to a point `tip`.
pub fn cone(base: V3, tip: V3, radius: f32, segments: usize, color: [f32; 4]) -> MeshData {
    let axis = normalize(sub(tip, base));
    let helper = if axis[1].abs() < 0.9 {
        [0.0, 1.0, 0.0]
    } else {
        [1.0, 0.0, 0.0]
    };
    let u = scale(normalize(cross(axis, helper)), radius);
    let v = scale(normalize(cross(axis, u)), radius);
    let rings = [
        Ring {
            centre: base,
            u,
            v,
            color,
        },
        Ring {
            centre: tip,
            u: scale(u, 0.05),
            v: scale(v, 0.05),
            color,
        },
    ];
    sweep(
        &rings,
        Cut {
            segments,
            ..Cut::default()
        },
    )
}

/// Rings along a bent path, for a finger or a curled thumb. Each point of
/// `path` gets a section across the path (half-widths `radius.0` along the
/// bend's sideways axis and `radius.1` along the bend's normal), with
/// `side` the direction the sections' first axis is kept near.
pub fn path_rings(path: &[V3], radii: &[(f32, f32)], side: V3, color: [f32; 4]) -> Vec<Ring> {
    let n = path.len();
    (0..n)
        .map(|i| {
            let a = path[i.saturating_sub(1)];
            let b = path[(i + 1).min(n - 1)];
            let tangent = normalize(sub(b, a));
            let mut u = sub(side, scale(tangent, dot(side, tangent)));
            if dot(u, u) < 1e-8 {
                u = cross(tangent, [0.0, 1.0, 0.0]);
            }
            let u = normalize(u);
            let v = normalize(cross(tangent, u));
            let r = radii[i.min(radii.len() - 1)];
            Ring {
                centre: path[i],
                u: scale(u, r.0),
                v: scale(v, r.1),
                color,
            }
        })
        .collect()
}

/// Moves and turns a mesh: every vertex is rotated about the X axis by
/// `pitch`, then shifted by `by`. (Normals turn with it.)
pub fn place_pitched(m: &mut MeshData, pitch: f32, by: V3) {
    let (s, c) = pitch.sin_cos();
    let turn = |p: V3| [p[0], p[1] * c - p[2] * s, p[1] * s + p[2] * c];
    for p in &mut m.positions {
        *p = add(turn(*p), by);
    }
    for n in &mut m.normals {
        *n = turn(*n);
    }
}

/// Moves every vertex.
pub fn shift(m: &mut MeshData, by: V3) {
    for p in &mut m.positions {
        *p = add(*p, by);
    }
}

/// Multiplies each vertex colour by a light that depends on the vertex
/// normal: `ambient` plus `1 - ambient` times how squarely the normal faces
/// `toward_light` (clamped at 0), with a little rim from `rim`. For
/// geometry drawn unlit, where the light is fixed relative to the camera.
pub fn bake_light(m: &mut MeshData, toward_light: V3, ambient: f32) {
    let l = normalize(toward_light);
    for (c, n) in m.colors.iter_mut().zip(&m.normals) {
        let lambert = dot(*n, l).max(0.0);
        // Wrap a bit, so shade side is dim but not black.
        let wrapped = (dot(*n, l) * 0.5 + 0.5).powi(2);
        let light = ambient + (1.0 - ambient) * (0.55 * lambert + 0.45 * wrapped);
        c[0] *= light;
        c[1] *= light;
        c[2] *= light;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tube(cap: bool) -> MeshData {
        let white = [1.0; 4];
        let rings = [
            Ring::level(0.0, 0.0, 0.0, 0.1, 0.05, white),
            Ring::level(-0.3, 0.0, 0.0, 0.08, 0.04, white),
            Ring::level(-0.5, 0.0, 0.0, 0.05, 0.05, white),
        ];
        sweep(
            &rings,
            Cut {
                cap_start: cap,
                cap_end: cap,
                ..Cut::default()
            },
        )
    }

    #[test]
    fn is_valid_and_closed_with_caps() {
        let m = tube(true);
        assert!(m.is_valid());
        assert_eq!(m.colors.len(), m.vertex_count());
        // Every edge is used twice (once each way) in a closed mesh, if the
        // cap vertices are welded by position.
        let key = |p: V3| {
            [
                (p[0] * 1e4).round() as i32,
                (p[1] * 1e4).round() as i32,
                (p[2] * 1e4).round() as i32,
            ]
        };
        let mut edges = std::collections::HashMap::<([i32; 3], [i32; 3]), i32>::new();
        for t in m.indices.chunks(3) {
            for e in 0..3 {
                let a = key(m.positions[t[e] as usize]);
                let b = key(m.positions[t[(e + 1) % 3] as usize]);
                *edges.entry((a, b)).or_default() += 1;
            }
        }
        for (&(a, b), &count) in &edges {
            assert_eq!(count, 1, "edge {a:?}->{b:?} used {count} times one way");
            assert_eq!(
                edges.get(&(b, a)),
                Some(&1),
                "edge {a:?}->{b:?} has no mate"
            );
        }
    }

    #[test]
    fn faces_point_outward_whichever_way_the_rings_run() {
        for flip in [false, true] {
            let white = [1.0; 4];
            let mut rings = vec![
                Ring::level(0.0, 0.0, 0.0, 0.1, 0.05, white),
                Ring::level(0.4, 0.0, 0.0, 0.1, 0.05, white),
            ];
            if flip {
                // Same tube, section axes the other way round.
                for r in &mut rings {
                    std::mem::swap(&mut r.u, &mut r.v);
                }
            }
            let m = sweep(&rings, Cut::default());
            for t in m.indices.chunks(3) {
                let p = |i: u32| m.positions[i as usize];
                let n = cross(sub(p(t[1]), p(t[0])), sub(p(t[2]), p(t[0])));
                let mid = scale(add(add(p(t[0]), p(t[1])), p(t[2])), 1.0 / 3.0);
                // Away from the axis (x = z = 0) on the sides, or along it
                // for a cap (which lies at one end).
                let side = [mid[0], 0.0, mid[2]];
                if mid[1] > 0.01 && mid[1] < 0.39 {
                    assert!(dot(n, side) > 0.0, "side faces inward (flip {flip})");
                } else {
                    let up = if mid[1] > 0.2 { 1.0 } else { -1.0 };
                    assert!(n[1] * up > 0.0, "cap faces inward (flip {flip})");
                }
            }
        }
    }

    #[test]
    fn hard_colour_edge_between_coincident_rings() {
        let red = [1.0, 0.0, 0.0, 1.0];
        let blue = [0.0, 0.0, 1.0, 1.0];
        let rings = [
            Ring::level(0.0, 0.0, 0.0, 0.05, 0.05, red),
            Ring::level(-0.2, 0.0, 0.0, 0.05, 0.05, red),
            Ring::level(-0.2, 0.0, 0.0, 0.05, 0.05, blue),
            Ring::level(-0.4, 0.0, 0.0, 0.05, 0.05, blue),
        ];
        let m = sweep(&rings, Cut::default());
        assert!(m.is_valid());
        assert!(m.colors.contains(&red) && m.colors.contains(&blue));
    }

    #[test]
    fn squareness_fills_the_box() {
        let white = [1.0; 4];
        let rings = [
            Ring::upright(0.0, 0.05, -0.05, 0.05, white),
            Ring::upright(-0.2, 0.05, -0.05, 0.05, white),
        ];
        let round = sweep(&rings, Cut::default());
        let square = sweep(
            &rings,
            Cut {
                squareness: 6.0,
                ..Cut::default()
            },
        );
        let corner = |m: &MeshData| {
            m.positions
                .iter()
                .map(|p| (p[0] * p[0] + p[1] * p[1]).sqrt())
                .fold(0.0f32, f32::max)
        };
        assert!(corner(&square) > corner(&round) * 1.2);
    }

    #[test]
    fn a_cone_is_valid() {
        let c = cone([0.0, 0.0, 0.0], [0.0, -0.01, 0.0], 0.005, 6, [0.2; 4]);
        assert!(c.is_valid());
        assert!(c.triangle_count() > 6);
    }

    #[test]
    fn baked_light_is_brighter_towards_the_light() {
        let mut m = tube(true);
        let before = m.colors.clone();
        bake_light(&mut m, [1.0, 0.0, 0.0], 0.3);
        let lit = m
            .normals
            .iter()
            .zip(&m.colors)
            .filter(|(n, _)| n[0] > 0.9)
            .map(|(_, c)| c[0])
            .fold(0.0f32, f32::max);
        let dark = m
            .normals
            .iter()
            .zip(&m.colors)
            .filter(|(n, _)| n[0] < -0.9)
            .map(|(_, c)| c[0])
            .fold(1.0f32, f32::min);
        assert!(lit > dark);
        assert!(lit <= before[0][0] && dark > 0.0);
    }
}
