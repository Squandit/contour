//! The daytime sky as pixels, made in code so no image file is needed.
//!
//! Two cube maps come from here, both drawn by the game's lighting pass:
//!
//! - the sky you see: a pale horizon fading up into blue, a warm glow round
//!   the sun and a thin layer of soft clouds ([`sky_colour`]);
//! - the light the sky gives: a blurry version with no sun or clouds and a
//!   dim ground below the horizon, so surfaces facing up get sky light and
//!   surfaces facing down get ground bounce ([`ambient_colour`]).
//!
//! Directions are world directions: x east, y up, z south (the game's world
//! has north along minus z). Colours are linear RGB. The sky's colours are
//! meant to be shown as they are (the game scales them so a texel of 1.0 is
//! full white on screen).
//!
//! Cube map faces follow the usual graphics convention (the OpenGL, Vulkan
//! and D3D face table), and Bevy's shaders sample with the z axis flipped,
//! which [`texel_direction`] undoes.

/// How the sky looks. [`SkyLook::default`] is the game's sky.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SkyLook {
    /// Unit vector pointing at the sun, in world directions.
    pub sun: [f32; 3],
    /// Colour of the sky at the horizon. The game's distance haze fades
    /// into the same colour, so the land melts into the sky.
    pub horizon: [f32; 3],
    /// Colour of the sky straight up.
    pub zenith: [f32; 3],
    /// Colour of the sun's light.
    pub sun_colour: [f32; 3],
    /// Colour of the ground seen from the sky's point of view, as the light
    /// it bounces back up (a dim green-brown).
    pub ground: [f32; 3],
    /// How much cloud there is, 0 (clear) to 1 (overcast).
    pub cloud_cover: f32,
}

impl SkyLook {
    /// A sky with the sun at a compass bearing (degrees, 0 is north, 90 is
    /// east) and a height above the horizon (degrees).
    pub fn with_sun(bearing_deg: f32, elevation_deg: f32) -> Self {
        SkyLook {
            sun: sun_direction(bearing_deg, elevation_deg),
            ..SkyLook::default()
        }
    }
}

impl Default for SkyLook {
    fn default() -> Self {
        SkyLook {
            sun: sun_direction(225.0, 42.0),
            // sRGB (0.76, 0.83, 0.92), the haze's in-scattering colour.
            horizon: srgb_to_linear([0.76, 0.83, 0.92]),
            // A soft mid blue rather than a deep one.
            zenith: srgb_to_linear([0.34, 0.54, 0.86]),
            sun_colour: srgb_to_linear([1.0, 0.93, 0.8]),
            ground: [0.16, 0.15, 0.09],
            cloud_cover: 0.5,
        }
    }
}

/// The unit vector toward the sun for a compass bearing and elevation, both
/// in degrees. Bearing 0 is north (minus z), 90 is east (plus x).
pub fn sun_direction(bearing_deg: f32, elevation_deg: f32) -> [f32; 3] {
    let (b, e) = (bearing_deg.to_radians(), elevation_deg.to_radians());
    [b.sin() * e.cos(), e.sin(), -b.cos() * e.cos()]
}

/// sRGB (0 to 1 per channel) to linear light.
pub fn srgb_to_linear(c: [f32; 3]) -> [f32; 3] {
    c.map(|v| {
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    })
}

/// The world direction a cube map texel looks along. `face` is 0 to 5 in
/// the order +x, -x, +y, -y, +z, -z; `u` and `v` are 0 to 1 across the
/// face, `v` counting down from the top row of the face's image.
pub fn texel_direction(face: usize, u: f32, v: f32) -> [f32; 3] {
    let (sc, tc) = (2.0 * u - 1.0, 2.0 * v - 1.0);
    // The face table of the graphics APIs, as a direction in the cube map's
    // own (left-handed) axes.
    let (x, y, z) = match face {
        0 => (1.0, -tc, -sc),
        1 => (-1.0, -tc, sc),
        2 => (sc, 1.0, tc),
        3 => (sc, -1.0, -tc),
        4 => (sc, -tc, 1.0),
        _ => (-sc, -tc, -1.0),
    };
    // Bevy samples cube maps with z negated, so a texel for the cube map's
    // direction (x, y, z) shows what is along world (x, y, -z).
    normalise([x, y, -z])
}

fn normalise(v: [f32; 3]) -> [f32; 3] {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if len < 1e-9 {
        [0.0, 1.0, 0.0]
    } else {
        [v[0] / len, v[1] / len, v[2] / len]
    }
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

fn smoothstep(lo: f32, hi: f32, x: f32) -> f32 {
    let t = ((x - lo) / (hi - lo)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A hash of a lattice point, 0 to 1.
fn hash(ix: i32, iy: i32) -> f32 {
    let mut h =
        (ix as u32).wrapping_mul(0x85eb_ca6b) ^ (iy as u32).wrapping_mul(0xc2b2_ae35) ^ 0x27d4_eb2f;
    h ^= h >> 15;
    h = h.wrapping_mul(0x2c1b_3c6d);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297a_2d39);
    h ^= h >> 15;
    (h >> 8) as f32 / 16_777_216.0
}

/// Smooth value noise, 0 to 1.
fn value_noise(x: f32, y: f32) -> f32 {
    let (fx, fy) = (x.floor(), y.floor());
    let (ix, iy) = (fx as i32, fy as i32);
    let (tx, ty) = (x - fx, y - fy);
    let (sx, sy) = (tx * tx * (3.0 - 2.0 * tx), ty * ty * (3.0 - 2.0 * ty));
    let top = hash(ix, iy) + (hash(ix + 1, iy) - hash(ix, iy)) * sx;
    let bottom = hash(ix, iy + 1) + (hash(ix + 1, iy + 1) - hash(ix, iy + 1)) * sx;
    top + (bottom - top) * sy
}

/// Layered value noise, about 0.5 on average. `detail` (0 to 1) fades the
/// two finest layers out, since near the horizon the cloud layer is seen so
/// edge-on that fine detail would only alias.
fn fbm(x: f32, y: f32, detail: f32) -> f32 {
    let weights = [1.0, 0.5, 0.25, 0.125 * detail, 0.0625 * detail * detail];
    let (mut sum, mut total, mut scale) = (0.0, 0.0, 1.0);
    for (i, w) in weights.into_iter().enumerate() {
        // Each layer is shifted so they don't all line up at the origin.
        let shift = 17.3 * i as f32;
        sum += w * value_noise(x * scale + shift, y * scale - shift);
        total += w;
        scale *= 2.03;
    }
    sum / total
}

/// How much cloud there is along a direction, 0 to 1 (0 below the horizon).
fn cloud_density(look: &SkyLook, d: [f32; 3]) -> f32 {
    let y = d[1];
    if y <= 0.0 {
        return 0.0;
    }
    // The clouds are on a flat layer overhead, so the layer's coordinates
    // are the direction stretched by 1/height.
    let k = 1.6 / (y + 0.2);
    let detail = smoothstep(0.08, 0.5, y);
    let n = fbm(d[0] * k + 7.3, d[2] * k - 3.1, detail);
    let lo = 0.62 - 0.30 * look.cloud_cover.clamp(0.0, 1.0);
    smoothstep(lo, lo + 0.16, n)
}

/// The colour of the sky along a direction, as it should show on screen
/// (linear, full white is 1.0; the sun's centre goes higher than that).
pub fn sky_colour(look: &SkyLook, d: [f32; 3]) -> [f32; 3] {
    let y = d[1];
    if y <= 0.0 {
        // Below the horizon: the haze colour, so any gap in the land beyond
        // the map melts into the horizon rather than showing as a hole.
        return look.horizon;
    }
    let up = y.min(1.0).powf(0.55);
    let mut sky = mix(look.horizon, look.zenith, up);
    // The horizon warms on the sun's side.
    let (hl, sl) = (
        (d[0] * d[0] + d[2] * d[2]).sqrt(),
        (look.sun[0] * look.sun[0] + look.sun[2] * look.sun[2]).sqrt(),
    );
    if hl > 1e-4 && sl > 1e-4 {
        let along = ((d[0] * look.sun[0] + d[2] * look.sun[2]) / (hl * sl)).max(0.0);
        let warm = along.powi(4) * (1.0 - up) * 0.3;
        for (c, s) in sky.iter_mut().zip(look.sun_colour) {
            *c += s * warm * 0.5;
        }
    }

    // Clouds, lit from the sun's side and darker where they are thick.
    let density = cloud_density(look, d);
    let fade = smoothstep(0.02, 0.28, y);
    let cover = density * fade * 0.95;
    if cover > 0.0 {
        let towards_sun = normalise([
            d[0] + look.sun[0] * 0.05,
            d[1] + look.sun[1] * 0.05,
            d[2] + look.sun[2] * 0.05,
        ]);
        let lit = (0.7 + 1.5 * (density - cloud_density(look, towards_sun)) - 0.25 * density)
            .clamp(0.0, 1.0);
        let cloud = mix([0.5, 0.57, 0.7], [1.0, 0.98, 0.94], lit);
        sky = mix(sky, cloud, cover);
    }

    // The sun: a small bright core, a halo and a wide glow, dimmed by cloud.
    let angle = dot(d, look.sun).clamp(-1.0, 1.0).acos();
    let core = 1.0 - smoothstep(0.012, 0.024, angle);
    let glow = core * 10.0 + 0.5 * (-angle / 0.1).exp() + 0.1 * (-angle / 0.5).exp();
    let visible = 1.0 - 0.85 * cover;
    for (c, s) in sky.iter_mut().zip(look.sun_colour) {
        *c += s * glow * visible;
    }
    sky
}

/// The light that surrounds a point, along a direction, relative to the
/// sky's own brightness: sky above the horizon, the ground's bounce below,
/// a little brighter toward the sun.
pub fn ambient_colour(look: &SkyLook, d: [f32; 3]) -> [f32; 3] {
    let up = d[1].clamp(0.0, 1.0).powf(0.7);
    let sky = mix(look.horizon, look.zenith, up);
    let weight = smoothstep(-0.2, 0.2, d[1]);
    let mut c = mix(look.ground, sky, weight);
    let toward_sun = dot(d, look.sun).max(0.0);
    let boost = 1.0 + 0.25 * toward_sun * weight;
    for v in &mut c {
        *v *= boost;
    }
    c
}

/// Evenly spread unit vectors over the sphere (a Fibonacci spiral).
fn sphere_samples(count: usize) -> Vec<[f32; 3]> {
    let golden_angle = std::f32::consts::PI * (3.0 - 5f32.sqrt());
    (0..count)
        .map(|i| {
            let y = 1.0 - 2.0 * (i as f32 + 0.5) / count as f32;
            let r = (1.0 - y * y).max(0.0).sqrt();
            let phi = golden_angle * i as f32;
            [r * phi.cos(), y, r * phi.sin()]
        })
        .collect()
}

/// What a matt surface facing along `n` gets from its surroundings: the
/// ambient light of every direction, weighted by how squarely it faces
/// that way. This is the blurry "diffuse" light map, and it is why the top
/// of a trunk is lit by sky and the underside of a branch by the ground.
fn irradiance(samples: &[([f32; 3], [f32; 3])], n: [f32; 3]) -> [f32; 3] {
    let (mut sum, mut weights) = ([0.0f32; 3], 0.0f32);
    for (d, colour) in samples {
        let w = dot(n, *d).max(0.0);
        for (s, c) in sum.iter_mut().zip(colour) {
            *s += c * w;
        }
        weights += w;
    }
    if weights <= 0.0 {
        return [0.0; 3];
    }
    sum.map(|v| v / weights)
}

/// The bits of a number as a 16-bit float (round to nearest even; numbers
/// too big become infinity, too small become zero).
pub fn f32_to_f16_bits(value: f32) -> u16 {
    let bits = value.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exp = ((bits >> 23) & 0xff) as i32;
    let man = bits & 0x007f_ffff;
    if exp == 0xff {
        // Infinity, or not a number.
        return sign | 0x7c00 | if man != 0 { 0x0200 } else { 0 };
    }
    let e = exp - 127 + 15;
    if e >= 0x1f {
        return sign | 0x7c00;
    }
    if e <= 0 {
        if e < -10 {
            return sign;
        }
        let m = man | 0x0080_0000;
        let shift = (14 - e) as u32;
        let mut half = (m >> shift) as u16;
        let rest = m & ((1 << shift) - 1);
        let halfway = 1 << (shift - 1);
        if rest > halfway || (rest == halfway && half & 1 == 1) {
            half += 1;
        }
        return sign | half;
    }
    let mut half = sign | ((e as u16) << 10) | (man >> 13) as u16;
    let rest = man & 0x1fff;
    if rest > 0x1000 || (rest == 0x1000 && half & 1 == 1) {
        // A carry into the exponent is right, and reaches infinity at most.
        half += 1;
    }
    half
}

/// A cube map of `size` by `size` texels per face as 16-bit float RGBA
/// bytes, face after face (+x, -x, +y, -y, +z, -z), each face's rows from
/// the top. `colour` gives each texel's colour from its world direction.
pub fn cubemap_rgba16f(size: usize, colour: impl Fn([f32; 3]) -> [f32; 3]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(6 * size * size * 8);
    for face in 0..6 {
        for row in 0..size {
            for col in 0..size {
                let u = (col as f32 + 0.5) / size as f32;
                let v = (row as f32 + 0.5) / size as f32;
                let c = colour(texel_direction(face, u, v));
                for channel in [c[0], c[1], c[2], 1.0] {
                    // A 16-bit float tops out at 65 504.
                    let safe = if channel.is_finite() {
                        channel.clamp(0.0, 60_000.0)
                    } else {
                        0.0
                    };
                    bytes.extend_from_slice(&f32_to_f16_bits(safe).to_le_bytes());
                }
            }
        }
    }
    bytes
}

/// The sky you see, as a cube map (see [`cubemap_rgba16f`]).
pub fn sky_cubemap(size: usize, look: &SkyLook) -> Vec<u8> {
    cubemap_rgba16f(size, |d| sky_colour(look, d))
}

/// The light the sky and ground give, as a small cube map (see
/// [`cubemap_rgba16f`]): each texel is what a matt surface facing that way
/// receives, so it can be used as the scene's ambient light.
pub fn ambient_cubemap(size: usize, look: &SkyLook) -> Vec<u8> {
    let samples: Vec<([f32; 3], [f32; 3])> = sphere_samples(512)
        .into_iter()
        .map(|d| (d, ambient_colour(look, d)))
        .collect();
    cubemap_rgba16f(size, |n| irradiance(&samples, n))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: [f32; 3], b: [f32; 3]) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-4)
    }

    fn luminance(c: [f32; 3]) -> f32 {
        0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
    }

    #[test]
    fn face_centres_look_along_the_axes() {
        // Up and down are plain; the cube map's +z face is world north
        // (minus z) because Bevy flips z when it samples.
        assert!(close(texel_direction(0, 0.5, 0.5), [1.0, 0.0, 0.0]));
        assert!(close(texel_direction(1, 0.5, 0.5), [-1.0, 0.0, 0.0]));
        assert!(close(texel_direction(2, 0.5, 0.5), [0.0, 1.0, 0.0]));
        assert!(close(texel_direction(3, 0.5, 0.5), [0.0, -1.0, 0.0]));
        assert!(close(texel_direction(4, 0.5, 0.5), [0.0, 0.0, -1.0]));
        assert!(close(texel_direction(5, 0.5, 0.5), [0.0, 0.0, 1.0]));
    }

    #[test]
    fn the_top_row_of_a_side_face_looks_higher() {
        for face in [0, 1, 4, 5] {
            let top = texel_direction(face, 0.5, 0.05);
            let bottom = texel_direction(face, 0.5, 0.95);
            assert!(top[1] > 0.5 && bottom[1] < -0.5, "face {face}");
        }
    }

    #[test]
    fn face_edges_meet() {
        // The right edge of the +x face (looking out from inside, in the
        // cube map's own axes) is the cube map's -z side, which is world
        // +z; the same corner reached from that face's side must agree.
        let a = texel_direction(0, 1.0, 0.5);
        let b = texel_direction(5, 0.0, 0.5);
        assert!(close(a, b), "{a:?} {b:?}");
        let a = texel_direction(2, 0.5, 1.0);
        let b = texel_direction(4, 0.5, 0.0);
        assert!(close(a, b), "{a:?} {b:?}");
    }

    #[test]
    fn the_sun_points_the_way_asked() {
        // Bearing 90 is east (plus x); bearing 0 is north (minus z).
        assert!(close(sun_direction(90.0, 0.0), [1.0, 0.0, 0.0]));
        assert!(close(sun_direction(0.0, 0.0), [0.0, 0.0, -1.0]));
        assert!(close(sun_direction(0.0, 90.0), [0.0, 1.0, 0.0]));
        let sw = sun_direction(225.0, 42.0);
        assert!(sw[0] < 0.0 && sw[2] > 0.0 && sw[1] > 0.6);
        assert!((dot(sw, sw) - 1.0).abs() < 1e-5);
    }

    #[test]
    fn the_sky_is_finite_and_bluer_overhead() {
        let look = SkyLook::default();
        for face in 0..6 {
            for i in 0..16 {
                for j in 0..16 {
                    let d = texel_direction(face, (i as f32 + 0.5) / 16.0, (j as f32 + 0.5) / 16.0);
                    for c in sky_colour(&look, d)
                        .into_iter()
                        .chain(ambient_colour(&look, d))
                    {
                        assert!(c.is_finite() && c >= 0.0, "{d:?}");
                    }
                }
            }
        }
        // Away from the sun and with no cloud in the way (no cloud at all),
        // the zenith is bluer than the horizon.
        let clear = SkyLook {
            cloud_cover: 0.0,
            ..SkyLook::default()
        };
        let up = sky_colour(&clear, [0.0, 1.0, 0.0]);
        let low = sky_colour(&clear, normalise([0.7, 0.05, -0.7]));
        assert!(up[2] / up[0] > low[2] / low[0]);
    }

    #[test]
    fn the_horizon_is_the_haze_colour() {
        let look = SkyLook::default();
        // On the sun's far side, below and at the horizon.
        assert_eq!(sky_colour(&look, [0.0, -0.5, 0.0]), look.horizon);
        let away = normalise([-look.sun[0], 0.0005, -look.sun[2]]);
        let c = sky_colour(&look, away);
        assert!(
            c.iter()
                .zip(look.horizon)
                .all(|(a, b)| (a - b).abs() < 0.02),
            "{c:?}"
        );
    }

    #[test]
    fn the_sun_is_the_brightest_thing_in_the_sky() {
        let look = SkyLook::default();
        let sun = luminance(sky_colour(&look, look.sun));
        assert!(sun > 2.0, "{sun}");
        // Well away from it, the sky stays under full white.
        let far = normalise([-look.sun[0], 0.6, -look.sun[2]]);
        assert!(luminance(sky_colour(&look, far)) < 1.0);
    }

    #[test]
    fn cloud_cover_makes_more_cloud() {
        let count = |cover: f32| {
            let look = SkyLook {
                cloud_cover: cover,
                ..SkyLook::default()
            };
            let mut n = 0;
            for i in 0..40 {
                for j in 0..40 {
                    let d = texel_direction(2, (i as f32 + 0.5) / 40.0, (j as f32 + 0.5) / 40.0);
                    if cloud_density(&look, d) > 0.5 {
                        n += 1;
                    }
                }
            }
            n
        };
        let (clear, some, grey) = (count(0.0), count(0.5), count(1.0));
        assert!(clear < some && some < grey, "{clear} {some} {grey}");
        // Partly cloudy, not blanket.
        assert!(some < 40 * 40 * 3 / 4, "{some}");
    }

    #[test]
    fn ambient_light_comes_from_above() {
        let look = SkyLook::default();
        let samples: Vec<([f32; 3], [f32; 3])> = sphere_samples(512)
            .into_iter()
            .map(|d| (d, ambient_colour(&look, d)))
            .collect();
        let at = |n| luminance(irradiance(&samples, n));
        let (up, side, down) = (
            at([0.0, 1.0, 0.0]),
            at([0.0, 0.0, 1.0]),
            at([0.0, -1.0, 0.0]),
        );
        assert!(up > side && side > down, "{up} {side} {down}");
        // The shade is a good fraction of the sky's brightness, not a sliver.
        assert!(up > 0.3 && up < 1.0, "{up}");
        assert!(down > 0.05, "{down}");
    }

    #[test]
    fn irradiance_of_a_flat_colour_is_that_colour() {
        let samples: Vec<([f32; 3], [f32; 3])> = sphere_samples(256)
            .into_iter()
            .map(|d| (d, [0.4, 0.5, 0.6]))
            .collect();
        let c = irradiance(&samples, normalise([0.3, 0.8, -0.2]));
        assert!(close(c, [0.4, 0.5, 0.6]), "{c:?}");
    }

    #[test]
    fn half_floats_are_right() {
        assert_eq!(f32_to_f16_bits(0.0), 0x0000);
        assert_eq!(f32_to_f16_bits(1.0), 0x3c00);
        assert_eq!(f32_to_f16_bits(0.5), 0x3800);
        assert_eq!(f32_to_f16_bits(2.0), 0x4000);
        assert_eq!(f32_to_f16_bits(-2.0), 0xc000);
        assert_eq!(f32_to_f16_bits(65504.0), 0x7bff);
        assert_eq!(f32_to_f16_bits(70000.0), 0x7c00);
        assert_eq!(f32_to_f16_bits(std::f32::consts::PI), 0x4248);
        // The smallest normal number, and one below it (a subnormal).
        assert_eq!(f32_to_f16_bits(6.103_515_6e-5), 0x0400);
        assert_eq!(f32_to_f16_bits(3.051_757_8e-5), 0x0200);
        assert_eq!(f32_to_f16_bits(1e-12), 0x0000);
        assert_eq!(f32_to_f16_bits(f32::INFINITY), 0x7c00);
    }

    #[test]
    fn a_cube_map_has_every_texel() {
        let look = SkyLook::default();
        assert_eq!(sky_cubemap(8, &look).len(), 6 * 8 * 8 * 8);
        let bytes = ambient_cubemap(4, &look);
        assert_eq!(bytes.len(), 6 * 4 * 4 * 8);
        // Alpha is 1.0 in every texel.
        assert!(bytes.chunks(8).all(|t| t[6..8] == [0x00, 0x3c]));
    }
}
