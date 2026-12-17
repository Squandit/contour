//! Boulders: a handful of irregular, faceted rock shapes with mossy tops.
//!
//! Each variant is a cube-sphere pulled into the inside of a few random
//! half-spaces (the cut planes of a broken rock), with a little noise on
//! top, flattened, and planted a bit into the ground. The mesh is one unit
//! across (its longest horizontal extent) with the ground at `y = 0`, so the
//! game scales it by [`crate::Instance::scale`] and turns it by
//! `rotation_y`. [`variant_for`] picks the variant from the position.
//!
//! UVs are a baked box projection: each triangle is projected along the
//! axis its face looks along most, so the rock texture doesn't stretch on
//! the sides. The texture is world-scaled in boulder units (one repeat per
//! [`UV_PERIOD`]), so a bigger boulder gets bigger rock. Vertex colours are
//! multiplied with the texture: near white for bare rock, green on faces
//! that look up (moss, as on the real thing), and darker towards the
//! ground.

use crate::mesh::MeshData;
use std::collections::HashMap;

/// How many different boulder shapes there are.
pub const VARIANTS: usize = 6;
/// Cells along one edge of the cube-sphere's faces.
const GRID: i32 = 14;
/// One repeat of the rock texture, in boulder units (the boulder is 1 across).
pub const UV_PERIOD: f32 = 0.9;
/// How far into the ground the shape sits, as a share of its height.
const SINK: f32 = 0.14;

/// Tint of bare rock and of moss (linear, multiplied with the texture).
const ROCK_TINT: [f32; 3] = [1.9, 1.85, 1.75];
const MOSS_TINT: [f32; 3] = [0.95, 1.7, 0.5];

/// Per variant: height as a share of the width, number of cut planes, and
/// how much of the top is moss (0 to 1).
const LOOKS: [(f32, usize, f32); VARIANTS] = [
    (0.62, 11, 0.9),
    (0.48, 13, 0.7),
    (0.8, 10, 1.0),
    (0.55, 15, 0.5),
    (0.7, 12, 0.85),
    (0.4, 12, 0.6),
];

/// Splitmix-style hash to a number in `0..1`.
fn hash01(mut x: u64) -> f32 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^= x >> 31;
    (x >> 40) as f32 / (1u64 << 24) as f32
}

/// Smooth value noise in `-1..1` at a point.
fn noise(seed: u64, p: [f32; 3]) -> f32 {
    let f = p.map(f32::floor);
    let t = [p[0] - f[0], p[1] - f[1], p[2] - f[2]].map(|t| t * t * (3.0 - 2.0 * t));
    let corner = |dx: i64, dy: i64, dz: i64| {
        let key = seed
            ^ ((f[0] as i64 + dx) as u64).wrapping_mul(0x1000_0000_01B3)
            ^ ((f[1] as i64 + dy) as u64).wrapping_mul(0x9E37_79B1_85EB_CA87)
            ^ ((f[2] as i64 + dz) as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
        hash01(key) * 2.0 - 1.0
    };
    let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let x = |dy, dz| lerp(corner(0, dy, dz), corner(1, dy, dz), t[0]);
    let y = |dz| lerp(x(0, dz), x(1, dz), t[1]);
    lerp(y(0), y(1), t[2])
}

fn normalize(v: [f32; 3]) -> [f32; 3] {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-9);
    [v[0] / l, v[1] / l, v[2] / l]
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

/// Which variant stands at a world position: the same one every time.
pub fn variant_for(position: [f32; 3]) -> usize {
    let key = (u64::from(position[0].to_bits()) << 32) | u64::from(position[2].to_bits());
    (hash01(key) * VARIANTS as f32) as usize % VARIANTS
}

/// The shape of one boulder variant (indices past [`VARIANTS`] wrap).
pub fn boulder_mesh(variant: usize) -> MeshData {
    let variant = variant % VARIANTS;
    let (aspect, planes, moss) = LOOKS[variant];
    let seed = 0xB001_D000 + variant as u64 * 7919;

    // Cut planes: random normals, a bit off centre. A flat-ish top and a
    // flat bottom are always there.
    let mut cuts: Vec<([f32; 3], f32)> = Vec::new();
    for i in 0..planes {
        let h = |k: u64| hash01(seed.wrapping_mul(31).wrapping_add(i as u64 * 8 + k));
        let n = normalize([h(1) * 2.0 - 1.0, h(2) * 2.0 - 1.0, h(3) * 2.0 - 1.0]);
        cuts.push((n, 0.78 + 0.22 * h(4)));
    }
    cuts.push(([0.0, -1.0, 0.0], 0.7));
    cuts.push((normalize([0.15, 1.0, -0.1]), 0.8));

    let reach = |d: [f32; 3]| {
        let mut r = 1.6f32;
        for &(n, off) in &cuts {
            let c = dot(d, n);
            if c > 1e-3 {
                r = r.min(off / c);
            }
        }
        // A little roughness so the faces aren't ruler flat.
        r * (1.0
            + 0.045 * noise(seed, d.map(|v| v * 3.1))
            + 0.02 * noise(seed ^ 5, d.map(|v| v * 8.0)))
    };

    // Cube-sphere vertices, welded along the cube's edges.
    let mut index: HashMap<[i32; 3], u32> = HashMap::new();
    let mut pos: Vec<[f32; 3]> = Vec::new();
    let mut tris: Vec<[u32; 3]> = Vec::new();
    let mut vertex = |c: [i32; 3], pos: &mut Vec<[f32; 3]>| -> u32 {
        *index.entry(c).or_insert_with(|| {
            let d = normalize(c.map(|v| v as f32));
            let r = reach(d);
            pos.push(d.map(|v| v * r));
            (pos.len() - 1) as u32
        })
    };
    for axis in 0..3 {
        for sign in [-GRID, GRID] {
            let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
            let at = |i: i32, j: i32| {
                let mut c = [0; 3];
                c[axis] = sign;
                c[u] = i - GRID;
                c[v] = j - GRID;
                c
            };
            for i in 0..2 * GRID {
                for j in 0..2 * GRID {
                    let q = [
                        vertex(at(i, j), &mut pos),
                        vertex(at(i + 1, j), &mut pos),
                        vertex(at(i + 1, j + 1), &mut pos),
                        vertex(at(i, j + 1), &mut pos),
                    ];
                    // Winding: outward is counter-clockwise.
                    let flip = sign > 0;
                    let (a, b, c, d) = (q[0], q[1], q[2], q[3]);
                    if flip {
                        tris.push([a, b, c]);
                        tris.push([a, c, d]);
                    } else {
                        tris.push([a, c, b]);
                        tris.push([a, d, c]);
                    }
                }
            }
        }
    }

    // Fit: one unit across, the given height, the lowest point SINK of the
    // height below the ground.
    let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
    for p in &pos {
        for k in 0..3 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    let width = (hi[0] - lo[0]).max(hi[2] - lo[2]);
    let s = 1.0 / width;
    let sy = aspect / (hi[1] - lo[1]);
    let centre = [(lo[0] + hi[0]) / 2.0, (lo[2] + hi[2]) / 2.0];
    for p in &mut pos {
        *p = [
            (p[0] - centre[0]) * s,
            (p[1] - lo[1]) * sy - SINK * aspect,
            (p[2] - centre[1]) * s,
        ];
    }

    // Smooth normals, area weighted, from the welded mesh.
    let mut normals = vec![[0.0f32; 3]; pos.len()];
    for t in &tris {
        let n = cross(
            sub(pos[t[1] as usize], pos[t[0] as usize]),
            sub(pos[t[2] as usize], pos[t[0] as usize]),
        );
        for &i in t {
            for k in 0..3 {
                normals[i as usize][k] += n[k];
            }
        }
    }
    let normals: Vec<[f32; 3]> = normals.into_iter().map(normalize).collect();

    // Unweld: every triangle gets its own vertices so the box projection
    // can change axis between triangles.
    let mut out = MeshData::new();
    for t in &tris {
        let p = t.map(|i| pos[i as usize]);
        let fnrm = normalize(cross(sub(p[1], p[0]), sub(p[2], p[0])));
        let a = fnrm.map(f32::abs);
        let axis = if a[0] >= a[1] && a[0] >= a[2] {
            0
        } else if a[1] >= a[2] {
            1
        } else {
            2
        };
        for (k, &i) in t.iter().enumerate() {
            let q = p[k];
            let uv = match axis {
                0 => [q[2] * fnrm[0].signum(), q[1]],
                1 => [q[0], q[2] * fnrm[1].signum()],
                _ => [q[0] * -fnrm[2].signum(), q[1]],
            };
            let uv = [uv[0] / UV_PERIOD + 0.37 * variant as f32, uv[1] / UV_PERIOD];
            let n = normals[i as usize];
            let id = out.push_vertex(q, n, uv);
            debug_assert_eq!(id as usize, out.colors.len());
            out.colors.push(colour(q, n, moss, seed, aspect));
        }
        let base = out.positions.len() as u32 - 3;
        out.push_triangle(base, base + 1, base + 2);
    }
    out
}

/// Rock grey, going to moss on upward faces and dark near the ground.
fn colour(p: [f32; 3], n: [f32; 3], moss: f32, seed: u64, aspect: f32) -> [f32; 4] {
    let patchy =
        0.55 * noise(seed ^ 11, p.map(|v| v * 4.0)) + 0.25 * noise(seed ^ 13, p.map(|v| v * 11.0));
    // Moss wants up-facing surfaces; more of it the more `moss` is.
    let up = n[1] + patchy * 0.5;
    let lo = 0.92 - 0.45 * moss;
    let m = smooth((up - lo) / 0.28);
    // A touch of moss creeping up from the ground on the sides too.
    let foot = smooth(1.0 - (p[1] / (0.22 * aspect)).max(0.0)) * 0.4;
    let m = m.max(foot * (0.5 + 0.5 * patchy.abs().min(1.0)));
    let mut c = [0.0; 3];
    for k in 0..3 {
        c[k] = ROCK_TINT[k] + (MOSS_TINT[k] - ROCK_TINT[k]) * m;
    }
    // Darker low down and in the crevices.
    let shade = 0.72 + 0.28 * smooth(p[1] / (0.35 * aspect) + 0.4);
    [c[0] * shade, c[1] * shade, c[2] * shade, 1.0]
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_variant_is_a_closed_unit_sized_rock_on_the_ground() {
        for v in 0..VARIANTS {
            let m = boulder_mesh(v);
            assert!(m.triangle_count() > 1000, "variant {v} is too coarse");
            assert_eq!(m.positions.len(), m.colors.len());
            assert_eq!(m.positions.len(), m.uvs.len());
            let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
            for p in &m.positions {
                for k in 0..3 {
                    lo[k] = lo[k].min(p[k]);
                    hi[k] = hi[k].max(p[k]);
                }
            }
            let wide = (hi[0] - lo[0]).max(hi[2] - lo[2]);
            assert!((wide - 1.0).abs() < 1e-3, "variant {v} is {wide} wide");
            assert!(
                lo[1] < 0.0 && hi[1] > 0.3,
                "variant {v} y {} to {}",
                lo[1],
                hi[1]
            );
            assert!(lo[1] > -0.2, "variant {v} sunk too deep");
            // Outward: normals point away from the centre on average.
            let out: f32 = m
                .positions
                .iter()
                .zip(&m.normals)
                .map(|(p, n)| dot(normalize([p[0], p[1] - 0.2, p[2]]), *n))
                .sum::<f32>()
                / m.positions.len() as f32;
            assert!(out > 0.5, "variant {v} faces the wrong way: {out}");
            // The geometric winding agrees with the normals.
            let mut agree = 0;
            for t in m.indices.chunks(3) {
                let p = |i: u32| m.positions[i as usize];
                let g = cross(sub(p(t[1]), p(t[0])), sub(p(t[2]), p(t[0])));
                if dot(g, m.normals[t[0] as usize]) > 0.0 {
                    agree += 1;
                }
            }
            assert!(agree * 100 > m.triangle_count() * 98, "variant {v} winding");
        }
    }

    #[test]
    fn variants_differ_and_are_picked_stably() {
        assert_ne!(boulder_mesh(0).positions, boulder_mesh(1).positions);
        assert_eq!(boulder_mesh(2), boulder_mesh(2 + VARIANTS));
        let p = [12.5, 3.0, -40.25];
        assert_eq!(variant_for(p), variant_for(p));
        let mut seen = [false; VARIANTS];
        for i in 0..200 {
            seen[variant_for([i as f32 * 3.7, 0.0, i as f32 * -1.3])] = true;
        }
        assert!(seen.iter().all(|&s| s), "not every variant gets picked");
    }

    #[test]
    fn moss_is_on_top_and_rock_on_the_sides() {
        let m = boulder_mesh(0);
        let (mut up, mut side) = ([0.0f32; 2], [0.0f32; 2]);
        for (n, c) in m.normals.iter().zip(&m.colors) {
            let bucket = if n[1] > 0.9 {
                &mut up
            } else if n[1].abs() < 0.3 {
                &mut side
            } else {
                continue;
            };
            // Greenness: green over red.
            bucket[0] += c[1] / c[0];
            bucket[1] += 1.0;
        }
        assert!(up[1] > 0.0 && side[1] > 0.0);
        assert!(up[0] / up[1] > side[0] / side[1] + 0.2);
    }
}
