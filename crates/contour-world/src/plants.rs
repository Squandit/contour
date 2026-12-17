//! The mesh of a chunk of grass and plants.
//!
//! Plants are made of cards: crossed, arched quads with an alpha-cutout
//! picture of a sprig on them (the atlas `plants.png`, made by
//! `scripts/prepare_plant_textures.py`): a bilberry shrub is five arched cards
//! with leaves, stems and a few dark berries, a fern is a fan of scanned
//! fronds, a sapling is crossed cards of broadleaf sprig, a tuft is crossed
//! cards of scanned grass blades. The plain meadow grass is still thin
//! tapered blades in vertex colour; they sample a solid white corner of the
//! atlas, so every chunk is one mesh with one material.
//!
//! Every vertex carries a colour that multiplies the atlas: darker at the
//! root (a cheap occlusion), and a little different from plant to plant. The
//! normals point mostly up (and a little the way the card leans), the same
//! on both faces, so a card is lit like the ground under it and its back is
//! not dark.
//!
//! **No pop-in, and a lighter far band.** [`bake_grass_chunk`] can shrink
//! every clump by its distance from the eye ([`GrassView`]): full size inside
//! `GRASS_VIEW_M - GRASS_FADE_M`, nothing at `GRASS_VIEW_M`. Clumps farther
//! than 14 m from the eye get fewer cards, and beyond the start of the fade
//! fewer still. The game rebakes the chunks as the camera moves, so the band
//! follows it.

use crate::grass::{Clump, ClumpKind, GRASS_FADE_M, GRASS_VIEW_M, GrassChunk};
use crate::vegetation::{splitmix, unit};

/// Size of the atlas in pixels.
pub const ATLAS_PX: f32 = 2048.0;

/// Cells of the atlas as (x, y, width, height) in pixels. The same table is
/// printed by `scripts/prepare_plant_textures.py`.
pub const CELLS: [(f32, f32, f32, f32); 20] = [
    (0.0, 0.0, 512.0, 512.0),       // shrub0
    (512.0, 0.0, 512.0, 512.0),     // shrub1 (berries)
    (1024.0, 0.0, 512.0, 512.0),    // shrub2
    (1536.0, 0.0, 512.0, 512.0),    // shrub3 (berries)
    (0.0, 512.0, 512.0, 512.0),     // sapling0
    (512.0, 512.0, 512.0, 512.0),   // sapling1
    (1024.0, 512.0, 512.0, 512.0),  // garden0 (flowers)
    (1536.0, 512.0, 512.0, 512.0),  // garden1
    (0.0, 1024.0, 512.0, 512.0),    // tuft0
    (512.0, 1024.0, 512.0, 512.0),  // tuft1
    (1024.0, 1024.0, 512.0, 512.0), // tuft2
    (1536.0, 1024.0, 512.0, 512.0), // tuft3
    (0.0, 1536.0, 192.0, 512.0),    // fern0
    (192.0, 1536.0, 192.0, 512.0),  // fern1
    (384.0, 1536.0, 192.0, 512.0),  // fern2
    (576.0, 1536.0, 192.0, 512.0),  // fern3
    (768.0, 1536.0, 192.0, 512.0),  // fern4
    (960.0, 1536.0, 128.0, 512.0),  // white
    (1088.0, 1536.0, 512.0, 512.0), // dry0
    (1600.0, 1536.0, 448.0, 512.0), // dry1
];
const SHRUB: [usize; 4] = [0, 1, 2, 3];
const SAPLING: [usize; 2] = [4, 5];
const GARDEN: [usize; 2] = [6, 7];
const TUFT: [usize; 4] = [8, 9, 10, 11];
const FERNS: [usize; 5] = [12, 13, 14, 15, 16];
const WHITE: usize = 17;
const DRY: [usize; 2] = [18, 19];
/// A texel margin kept inside a cell, so filtering doesn't reach the next.
const INSET_PX: f32 = 1.5;

/// Corners of a cell's uv rectangle: (left, top, right, bottom).
fn cell_uv(i: usize) -> [f32; 4] {
    let (x, y, w, h) = CELLS[i];
    [
        (x + INSET_PX) / ATLAS_PX,
        (y + INSET_PX) / ATLAS_PX,
        (x + w - INSET_PX) / ATLAS_PX,
        (y + h - INSET_PX) / ATLAS_PX,
    ]
}

/// The middle of the solid white cell.
fn white_uv() -> [f32; 2] {
    let [l, t, r, b] = cell_uv(WHITE);
    [(l + r) / 2.0, (t + b) / 2.0]
}

/// The mesh of a chunk's grass, ready to draw as one entity.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GrassMesh {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    /// Linear RGBA.
    pub colors: Vec<[f32; 4]>,
    pub indices: Vec<u32>,
}

impl GrassMesh {
    pub fn vertex_count(&self) -> usize {
        self.positions.len()
    }

    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }
}

/// Fresh and dry grass colour (sRGB), at the lit tip of a blade.
const FRESH: [f32; 3] = [0.40, 0.58, 0.20];
const DRY_GRASS: [f32; 3] = [0.66, 0.62, 0.30];

/// Beyond this many metres from the eye a clump has fewer cards.
const LOD_MID_M: f32 = 14.0;
/// Beyond this a clump has fewest cards, and a blade is a single triangle.
const LOD_FAR_M: f32 = GRASS_VIEW_M - GRASS_FADE_M;
/// Clumps scaled below this are not drawn at all.
const MIN_SCALE: f32 = 0.04;

/// Where the camera is, for baking: clumps shrink to nothing toward the
/// edge of the view (so the grass grows in instead of popping in) and
/// the ones far from the eye get fewer, simpler cards and blades.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GrassView {
    /// The camera in world coordinates (only x and z count).
    pub eye: [f32; 3],
}

impl GrassView {
    /// Metres along the ground from the eye.
    pub fn distance(&self, position: [f32; 3]) -> f32 {
        (position[0] - self.eye[0]).hypot(position[2] - self.eye[2])
    }

    /// Scale 1 to 0 for something at a world position: full size to
    /// `GRASS_VIEW_M - GRASS_FADE_M`, gone at `GRASS_VIEW_M`, smooth between.
    pub fn scale_at(&self, position: [f32; 3]) -> f32 {
        let t = ((GRASS_VIEW_M - self.distance(position)) / GRASS_FADE_M).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    }
}

/// How much detail a clump gets.
#[derive(Clone, Copy)]
struct Detail {
    /// Share of the blades or cards drawn.
    share: f32,
    /// Segments in a blade: 2 is a bent strip with a point, 1 a triangle.
    segments: usize,
    /// Rows in a card: 3 bends twice, 2 is a flat quad.
    rows: usize,
}

impl Detail {
    const FULL: Detail = Detail {
        share: 1.0,
        segments: 2,
        rows: 3,
    };

    fn at(distance: f32) -> Detail {
        if distance < LOD_MID_M {
            Detail::FULL
        } else if distance < LOD_FAR_M {
            Detail {
                share: 0.7,
                segments: 2,
                rows: 3,
            }
        } else {
            Detail {
                share: 0.5,
                segments: 1,
                rows: 2,
            }
        }
    }
}

/// The linear colour of an sRGB colour times a brightness.
fn lit(srgb: [f32; 3], shade: f32) -> [f32; 3] {
    srgb.map(|v| (v * shade).clamp(0.0, 1.0).powf(2.2))
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [0, 1, 2].map(|k| a[k] + (b[k] - a[k]) * t)
}

/// A small deterministic random stream per clump, so rebaking a chunk (to
/// move the fade) gives the same plants.
struct Stream(u64);

impl Stream {
    fn of(c: &Clump) -> Stream {
        let bits = |v: f32| u64::from(v.to_bits());
        Stream(splitmix(
            bits(c.position[0]) << 32 ^ bits(c.position[2]) ^ bits(c.rotation_y).rotate_left(17),
        ))
    }

    /// 0 to 1.
    fn next(&mut self) -> f32 {
        self.0 = splitmix(self.0);
        unit(self.0) as f32
    }

    /// 0 to `n` - 1.
    fn pick(&mut self, n: usize) -> usize {
        ((self.next() * n as f32) as usize).min(n - 1)
    }
}

impl GrassMesh {
    fn vertex(&mut self, p: [f32; 3], normal: [f32; 3], uv: [f32; 2], rgb: [f32; 3]) -> u32 {
        self.positions.push(p);
        self.normals.push(normal);
        self.uvs.push(uv);
        self.colors.push([rgb[0], rgb[1], rgb[2], 1.0]);
        (self.positions.len() - 1) as u32
    }

    /// A strip of rows along `points`, each row `half_widths[i]` either
    /// side of the point along the horizontal direction `side`; a row of
    /// width 0 is a single vertex (the tip). Normals point up. All of it
    /// takes the one `uv` (a flat colour).
    fn strip(
        &mut self,
        points: &[[f32; 3]],
        half_widths: &[f32],
        side: [f32; 2],
        cols: &[[f32; 3]],
        uv: [f32; 2],
    ) {
        let mut prev: Option<[u32; 2]> = None;
        for ((p, &hw), &col) in points.iter().zip(half_widths).zip(cols) {
            let up = [0.0, 1.0, 0.0];
            let row = if hw <= 0.0 {
                let t = self.vertex(*p, up, uv, col);
                [t, t]
            } else {
                let l = self.vertex(
                    [p[0] - side[0] * hw, p[1], p[2] - side[1] * hw],
                    up,
                    uv,
                    col,
                );
                let r = self.vertex(
                    [p[0] + side[0] * hw, p[1], p[2] + side[1] * hw],
                    up,
                    uv,
                    col,
                );
                [l, r]
            };
            if let Some(q) = prev {
                if row[0] == row[1] {
                    self.indices.extend_from_slice(&[q[0], q[1], row[0]]);
                } else {
                    self.indices
                        .extend_from_slice(&[q[0], q[1], row[1], q[0], row[1], row[0]]);
                }
            }
            prev = Some(row);
        }
    }

    /// A textured ribbon along `points`: `half` either side of each point
    /// along `axis` (a unit vector, any direction), the picture of `cell`
    /// stretched along it from the first point (the bottom of the cell) to
    /// the last. `flip` mirrors the picture. Colours go from `bottom` to
    /// `top`; the normal is the same on both faces.
    #[allow(clippy::too_many_arguments)]
    fn ribbon(
        &mut self,
        points: &[[f32; 3]],
        half: &[f32],
        axis: [f32; 3],
        cell: usize,
        flip: bool,
        bottom: [f32; 3],
        top: [f32; 3],
        normal: [f32; 3],
    ) {
        let [u0, v_top, u1, v_bottom] = cell_uv(cell);
        let (ul, ur) = if flip { (u1, u0) } else { (u0, u1) };
        let n = points.len() - 1;
        let mut prev: Option<[u32; 2]> = None;
        for (i, (p, &h)) in points.iter().zip(half).enumerate() {
            let t = i as f32 / n as f32;
            let v = v_bottom + (v_top - v_bottom) * t;
            let col = mix(bottom, top, t);
            let l = self.vertex(
                [p[0] - axis[0] * h, p[1] - axis[1] * h, p[2] - axis[2] * h],
                normal,
                [ul, v],
                col,
            );
            let r = self.vertex(
                [p[0] + axis[0] * h, p[1] + axis[1] * h, p[2] + axis[2] * h],
                normal,
                [ur, v],
                col,
            );
            if let Some(q) = prev {
                self.indices.extend_from_slice(&[q[0], q[1], r, q[0], r, l]);
            }
            prev = Some([l, r]);
        }
    }
}

/// Blades of a clump: thin tapered strips from a ring around its foot,
/// each bent a little away from upright, darker at the root.
fn grass_blades(mesh: &mut GrassMesh, c: &Clump, scale: f32, detail: Detail) {
    let tip = lit(mix(FRESH, DRY_GRASS, c.dry), c.shade);
    let mut rng = Stream::of(c);
    let uv = white_uv();
    let full = (c.width * 16.0).round().clamp(4.0, 14.0);
    let blades = (full * detail.share.max(0.4)).round().max(2.0) as usize;
    // Fewer blades are wider, so a far clump still covers its patch.
    let thick = (full / blades as f32).sqrt();
    let reach = c.width * 0.5 * scale;
    for _ in 0..blades {
        let (around, out) = (
            rng.next() * std::f32::consts::TAU,
            rng.next().sqrt() * reach,
        );
        let (turn, bend_to) = (
            rng.next() * std::f32::consts::PI,
            rng.next() * std::f32::consts::TAU,
        );
        let height = c.height * scale * (0.55 + 0.6 * rng.next());
        let width = 0.07 * c.height.powf(0.6) * scale * thick * (0.7 + 0.6 * rng.next());
        let lean = height * (0.1 + 0.4 * rng.next());
        // Each blade a touch different in brightness and dryness.
        let tint = 0.88 + 0.24 * rng.next();
        let col = tip.map(|v| (v * tint).min(1.0));
        let base = [
            c.position[0] + around.cos() * out,
            c.position[1],
            c.position[2] + around.sin() * out,
        ];
        let segments = detail.segments;
        let points: Vec<[f32; 3]> = (0..=segments)
            .map(|k| {
                let t = k as f32 / segments as f32;
                [
                    base[0] + bend_to.cos() * lean * t * t,
                    base[1] + height * t,
                    base[2] + bend_to.sin() * lean * t * t,
                ]
            })
            .collect();
        let widths: Vec<f32> = (0..=segments)
            .map(|k| {
                if k == segments {
                    0.0
                } else {
                    width / 2.0 * (1.0 - 0.3 * k as f32 / segments as f32)
                }
            })
            .collect();
        let cols: Vec<[f32; 3]> = (0..=segments)
            .map(|k| col.map(|v| v * (0.45 + 0.55 * k as f32 / segments as f32)))
            .collect();
        mesh.strip(&points, &widths, [turn.cos(), -turn.sin()], &cols, uv);
    }
}

/// The multiplier on the atlas for a plant: brightness, a touch of yellow
/// for dry plants.
fn tint(c: &Clump) -> [f32; 3] {
    let dry = mix([1.0, 1.0, 1.0], [1.0, 0.9, 0.62], c.dry);
    lit(dry, c.shade.clamp(0.0, 1.3))
}

/// The vertex colours at the root and at the top of a card: the root is
/// darker, as a plant is in its own shade.
fn roots(col: [f32; 3]) -> ([f32; 3], [f32; 3]) {
    (col.map(|v| v * 0.42), col)
}

/// One arched card standing at `base`: `width` wide (along the direction
/// at angle `side_angle`), `height` long, leaning towards the horizontal
/// direction perpendicular to that, from `lean0` radians off vertical at the
/// foot to `lean1` at the top.
struct Card {
    base: [f32; 3],
    side_angle: f32,
    width: f32,
    height: f32,
    lean0: f32,
    lean1: f32,
    cell: usize,
    flip: bool,
}

fn card(mesh: &mut GrassMesh, k: &Card, col: [f32; 3], rows: usize) {
    let (s, co) = k.side_angle.sin_cos();
    // Horizontal direction the card leans: perpendicular to its width.
    let out = [co, 0.0, s];
    let axis = [-s, 0.0, co];
    let step = k.height / rows as f32;
    let mut p = k.base;
    let mut points = vec![p];
    for r in 0..rows {
        let a = k.lean0 + (k.lean1 - k.lean0) * (r as f32 + 0.5) / rows as f32;
        let (sa, ca) = a.sin_cos();
        p = [
            p[0] + out[0] * sa * step,
            p[1] + ca * step,
            p[2] + out[2] * sa * step,
        ];
        points.push(p);
    }
    let half = vec![k.width * 0.5; rows + 1];
    let n = {
        let v = [out[0] * 0.4, 1.0, out[2] * 0.4];
        let len = (v[0] * v[0] + 1.0 + v[2] * v[2]).sqrt();
        v.map(|x| x / len)
    };
    let (bottom, top) = roots(col);
    mesh.ribbon(&points, &half, axis, k.cell, k.flip, bottom, top, n);
}

/// A bilberry shrub: cards radiating from the foot, most leaning out and
/// arching, with berries on some.
fn shrub(mesh: &mut GrassMesh, c: &Clump, scale: f32, detail: Detail) {
    let mut rng = Stream::of(c);
    let col = tint(c);
    let cards = (6.0 * detail.share).round().max(3.0) as usize;
    let h = c.height * 1.2 * scale;
    let w = c.width * scale;
    for i in 0..cards {
        let yaw = (i as f32 + rng.next() * 0.7) / cards as f32 * std::f32::consts::PI;
        let off = rng.next() * c.width * 0.18 * scale;
        let at = rng.next() * std::f32::consts::TAU;
        let sign = if rng.next() < 0.5 { 1.0 } else { -1.0 };
        let (l0, l1) = (
            (0.1 + 0.25 * rng.next()) * sign,
            (0.35 + 0.5 * rng.next()) * sign,
        );
        // The card's lean is along its `out` direction, so a negative lean
        // arches the other way round.
        card(
            mesh,
            &Card {
                base: [
                    c.position[0] + at.cos() * off,
                    c.position[1],
                    c.position[2] + at.sin() * off,
                ],
                side_angle: yaw,
                width: w * (0.85 + 0.3 * rng.next()),
                height: h * (0.8 + 0.3 * rng.next()),
                lean0: l0,
                lean1: l1,
                cell: SHRUB[rng.pick(SHRUB.len())],
                flip: rng.next() < 0.5,
            },
            col,
            detail.rows,
        );
    }
}

/// A small tree: a few upright crossed cards of broadleaf sprig.
fn sapling(mesh: &mut GrassMesh, c: &Clump, scale: f32, detail: Detail) {
    let mut rng = Stream::of(c);
    let col = tint(c);
    let cards = (4.0 * detail.share).round().max(2.0) as usize;
    let h = c.height * 1.15 * scale;
    for i in 0..cards {
        let yaw = (i as f32 + rng.next() * 0.5) / cards as f32 * std::f32::consts::PI;
        let sign = if rng.next() < 0.5 { 1.0 } else { -1.0 };
        card(
            mesh,
            &Card {
                base: c.position,
                side_angle: yaw,
                width: h * (0.85 + 0.25 * rng.next()),
                height: h * (0.85 + 0.2 * rng.next()),
                lean0: 0.04 * sign,
                lean1: (0.1 + 0.25 * rng.next()) * sign,
                cell: SAPLING[rng.pick(SAPLING.len())],
                flip: rng.next() < 0.5,
            },
            col,
            detail.rows,
        );
    }
}

/// Garden ground cover: low wide arched cards (the garden sprigs have a few
/// flowers).
fn garden(mesh: &mut GrassMesh, c: &Clump, scale: f32, detail: Detail) {
    let mut rng = Stream::of(c);
    let col = tint(c);
    let cards = (5.0 * detail.share).round().max(3.0) as usize;
    for i in 0..cards {
        let yaw = (i as f32 + rng.next() * 0.7) / cards as f32 * std::f32::consts::PI;
        let off = rng.next() * c.width * 0.2 * scale;
        let at = rng.next() * std::f32::consts::TAU;
        let sign = if rng.next() < 0.5 { 1.0 } else { -1.0 };
        card(
            mesh,
            &Card {
                base: [
                    c.position[0] + at.cos() * off,
                    c.position[1],
                    c.position[2] + at.sin() * off,
                ],
                side_angle: yaw,
                width: c.width * scale * (0.7 + 0.3 * rng.next()),
                height: c.height * 1.25 * scale * (0.8 + 0.3 * rng.next()),
                lean0: (0.3 + 0.3 * rng.next()) * sign,
                lean1: (0.9 + 0.4 * rng.next()) * sign,
                cell: GARDEN[rng.pick(GARDEN.len())],
                flip: rng.next() < 0.5,
            },
            col,
            detail.rows,
        );
    }
}

/// A tuft of sedge or grass: crossed cards of scanned blades, the dry
/// picture for a dry clump.
fn tuft(mesh: &mut GrassMesh, c: &Clump, scale: f32, detail: Detail) {
    let mut rng = Stream::of(c);
    let col = tint(c);
    let cards = (3.0 * detail.share).round().max(2.0) as usize;
    let dry = c.dry > 0.55;
    for i in 0..cards {
        let yaw = (i as f32 + rng.next() * 0.5) / cards as f32 * std::f32::consts::PI;
        let sign = if rng.next() < 0.5 { 1.0 } else { -1.0 };
        let cell = if dry {
            DRY[rng.pick(DRY.len())]
        } else {
            TUFT[rng.pick(TUFT.len())]
        };
        card(
            mesh,
            &Card {
                base: c.position,
                side_angle: yaw,
                width: c.width * scale * (0.9 + 0.3 * rng.next()),
                height: c.height * 1.1 * scale * (0.85 + 0.25 * rng.next()),
                lean0: 0.0,
                lean1: (0.1 + 0.2 * rng.next()) * sign,
                cell,
                flip: rng.next() < 0.5,
            },
            col,
            detail.rows.min(2),
        );
    }
}

/// A fern: broad scanned fronds that rise and arch over, round the foot.
fn fern(mesh: &mut GrassMesh, c: &Clump, scale: f32, detail: Detail) {
    let mut rng = Stream::of(c);
    let col = tint(c);
    let fronds = if detail.share < 1.0 { 4 } else { 6 };
    let (height, reach) = (c.height * scale, c.width * 0.5 * scale);
    // Row profile: how far out and how high, 0 to 1.
    const OUT: [f32; 5] = [0.0, 0.2, 0.5, 0.82, 1.0];
    const UP: [f32; 5] = [0.0, 0.55, 0.9, 0.95, 0.72];
    let rows = if detail.rows >= 3 { 5 } else { 3 };
    let pick: Vec<usize> = (0..rows)
        .map(|r| r * (OUT.len() - 1) / (rows - 1))
        .collect();
    for i in 0..fronds {
        let a = (i as f32 + 0.6 * rng.next()) / fronds as f32 * std::f32::consts::TAU;
        let len = 0.7 + 0.3 * rng.next();
        let tall = 0.75 + 0.3 * rng.next();
        let (s, co) = a.sin_cos();
        let points: Vec<[f32; 3]> = pick
            .iter()
            .map(|&k| {
                [
                    c.position[0] + co * reach * OUT[k] * len,
                    c.position[1] + height * UP[k] * tall,
                    c.position[2] + s * reach * OUT[k] * len,
                ]
            })
            .collect();
        // A frond is 192 by 512 in its cell; its length along the arch.
        let arc: f32 = points
            .windows(2)
            .map(|w| {
                ((w[1][0] - w[0][0]).powi(2)
                    + (w[1][1] - w[0][1]).powi(2)
                    + (w[1][2] - w[0][2]).powi(2))
                .sqrt()
            })
            .sum();
        let half = vec![arc * 0.5 * 192.0 / 512.0 * 1.1; rows];
        let (bottom, top) = roots(col);
        mesh.ribbon(
            &points,
            &half,
            [-s, 0.0, co],
            FERNS[rng.pick(FERNS.len())],
            rng.next() < 0.5,
            bottom,
            top,
            [0.0, 1.0, 0.0],
        );
    }
}

/// Builds the mesh of one chunk: meadow grass as vertex-coloured blades,
/// the plants as textured cards. Normals point up (or a little the way a
/// card leans), so they are lit like the ground under them. With a `view`,
/// clumps shrink with distance from the eye and the ones that are gone are
/// left out, and far clumps get fewer cards.
pub fn bake_grass_chunk(chunk: &GrassChunk, view: Option<&GrassView>) -> GrassMesh {
    let mut mesh = GrassMesh::default();
    for c in &chunk.clumps {
        let (scale, detail) = match view {
            Some(v) => (v.scale_at(c.position), Detail::at(v.distance(c.position))),
            None => (1.0, Detail::FULL),
        };
        if scale < MIN_SCALE {
            continue;
        }
        match c.kind {
            ClumpKind::Grass => grass_blades(&mut mesh, c, scale, detail),
            ClumpKind::Tuft => tuft(&mut mesh, c, scale, detail),
            ClumpKind::Fern => fern(&mut mesh, c, scale, detail),
            ClumpKind::Shrub => shrub(&mut mesh, c, scale, detail),
            ClumpKind::Sapling => sapling(&mut mesh, c, scale, detail),
            ClumpKind::Garden => garden(&mut mesh, c, scale, detail),
        }
    }
    mesh
}
