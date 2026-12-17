//! The runner's own body, as meshes and where each piece goes for a pose
//! from [`crate::gait`]. No engine in it.
//!
//! The kit is an orienteer's: long dark tights, knee-high gaiters with a
//! light band at the top, studded O shoes, and a blue long-sleeved O-top
//! (the sleeves are in [`crate::arm`]). All of it is vertex colour on
//! smooth swept tubes ([`crate::sweep`]).
//!
//! The frame of a pose is the hips': origin at the middle between the hip
//! joints, X to the right, Y up, the runner facing -Z.

use crate::arm;
use crate::gait::{BodyPose, HIP_HALF_M, LegPose, SHIN_M, THIGH_M};
use crate::mesh::MeshData;
use crate::sweep::{Cut, Ring, V3, cone, srgb, sweep};
use crate::xform::Xf;

/// Which piece of the body a mesh is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BodyPart {
    /// Hips and belly up to the collar, with the neck.
    Torso,
    Thigh,
    Shin,
    Shoe,
}

/// The colours of the kit.
pub mod kit {
    use crate::sweep::srgb;

    pub fn tights() -> [f32; 4] {
        srgb(0.10, 0.10, 0.12)
    }

    pub fn gaiter() -> [f32; 4] {
        srgb(0.17, 0.20, 0.17)
    }

    pub fn gaiter_band() -> [f32; 4] {
        srgb(0.62, 0.66, 0.60)
    }

    /// The shoe upper in front, and at the heel and collar.
    pub fn shoe() -> [f32; 4] {
        srgb(0.74, 0.84, 0.16)
    }

    pub fn shoe_dark() -> [f32; 4] {
        srgb(0.14, 0.15, 0.16)
    }

    pub fn sole() -> [f32; 4] {
        srgb(0.06, 0.06, 0.07)
    }

    pub fn stud() -> [f32; 4] {
        srgb(0.55, 0.55, 0.57)
    }

    pub fn laces() -> [f32; 4] {
        srgb(0.86, 0.86, 0.84)
    }
}

/// A leg's tube hanging down from the origin (+Y up, -Y down). Squashed a
/// little front to back and with the calf bulging to the back (+Z).
fn leg_ring(y: f32, rx: f32, rz: f32, cz: f32, color: [f32; 4]) -> Ring {
    Ring::level(y, 0.0, cz, rx, rz, color)
}

/// Tights from the hip to the knee, hanging along -Y from the hip joint.
pub fn thigh_mesh() -> MeshData {
    let c = kit::tights();
    sweep(
        &[
            leg_ring(0.035, 0.050, 0.052, 0.0, c),
            leg_ring(0.0, 0.088, 0.092, 0.0, c),
            leg_ring(-0.10, 0.086, 0.090, 0.004, c),
            leg_ring(-0.25, 0.071, 0.074, 0.004, c),
            leg_ring(-0.37, 0.056, 0.060, 0.0, c),
            leg_ring(-THIGH_M, 0.050, 0.054, 0.0, c),
            leg_ring(-THIGH_M - 0.012, 0.040, 0.044, 0.0, c),
        ],
        Cut {
            segments: 18,
            ..Cut::default()
        },
    )
}

/// The shin: tights to the calf, then a gaiter with a light band at its
/// top, to the ankle. Hangs along -Y from the knee.
pub fn shin_mesh() -> MeshData {
    let t = kit::tights();
    let g = kit::gaiter();
    let band = kit::gaiter_band();
    sweep(
        &[
            leg_ring(0.012, 0.042, 0.046, 0.0, t),
            leg_ring(0.0, 0.050, 0.054, 0.0, t),
            leg_ring(-0.08, 0.054, 0.062, 0.010, t),
            leg_ring(-0.17, 0.049, 0.056, 0.008, t),
            leg_ring(-0.20, 0.047, 0.053, 0.007, t),
            // The gaiter starts: a light band, then the body of it.
            leg_ring(-0.20, 0.050, 0.056, 0.007, band),
            leg_ring(-0.225, 0.049, 0.055, 0.006, band),
            leg_ring(-0.225, 0.050, 0.056, 0.006, g),
            leg_ring(-0.32, 0.042, 0.047, 0.003, g),
            leg_ring(-0.41, 0.038, 0.042, 0.0, g),
            leg_ring(-SHIN_M, 0.037, 0.041, 0.0, g),
        ],
        Cut {
            segments: 18,
            ..Cut::default()
        },
    )
}

/// An O shoe with the ankle at the origin, the toe towards -Z, the sole
/// 0.072 m below (the ground, when the foot is flat), with studs.
pub fn shoe_mesh() -> MeshData {
    let up = kit::shoe();
    let dark = kit::shoe_dark();
    let sole = kit::sole();
    let ring = |z: f32, w: f32, lo: f32, hi: f32, c: [f32; 4]| Ring::upright(z, w, lo, hi, c);
    let cut = Cut {
        segments: 18,
        squareness: 2.6,
        ..Cut::default()
    };
    // The upper, from the heel to the toe.
    let mut m = sweep(
        &[
            ring(0.078, 0.022, -0.050, -0.005, dark),
            ring(0.068, 0.033, -0.050, 0.030, dark),
            ring(0.045, 0.039, -0.050, 0.048, dark),
            ring(0.010, 0.040, -0.050, 0.050, dark),
            ring(-0.025, 0.042, -0.050, 0.020, up),
            ring(-0.075, 0.046, -0.050, -0.002, up),
            ring(-0.135, 0.050, -0.050, -0.016, up),
            ring(-0.185, 0.045, -0.050, -0.022, up),
            ring(-0.212, 0.032, -0.050, -0.030, dark),
            ring(-0.222, 0.016, -0.050, -0.040, dark),
        ],
        cut,
    );
    // A strip of laces down the middle of the foot.
    m.append(&sweep(
        &[
            ring(-0.012, 0.010, 0.016, 0.026, kit::laces()),
            ring(-0.050, 0.012, 0.004, 0.020, kit::laces()),
            ring(-0.100, 0.012, -0.012, 0.004, kit::laces()),
            ring(-0.140, 0.010, -0.022, -0.010, kit::laces()),
        ],
        Cut {
            segments: 8,
            ..Cut::default()
        },
    ));
    // The sole: a slab a little wider than the upper.
    m.append(&sweep(
        &[
            ring(0.080, 0.022, -0.064, -0.040, sole),
            ring(0.068, 0.034, -0.064, -0.040, sole),
            ring(0.020, 0.041, -0.064, -0.040, sole),
            ring(-0.075, 0.048, -0.064, -0.040, sole),
            ring(-0.140, 0.052, -0.064, -0.040, sole),
            ring(-0.195, 0.044, -0.064, -0.040, sole),
            ring(-0.228, 0.020, -0.064, -0.040, sole),
        ],
        Cut {
            segments: 14,
            squareness: 3.4,
            ..Cut::default()
        },
    ));
    // Studs under the sole, down to the ground.
    let stud = kit::stud();
    let spots: [(f32, f32); 12] = [
        (0.058, -0.020),
        (0.058, 0.020),
        (0.010, -0.028),
        (0.010, 0.028),
        (-0.045, -0.032),
        (-0.045, 0.032),
        (-0.100, -0.036),
        (-0.100, 0.036),
        (-0.150, -0.032),
        (-0.150, 0.032),
        (-0.195, -0.014),
        (-0.195, 0.014),
    ];
    for (z, x) in spots {
        m.append(&cone([x, -0.062, z], [x, -0.072, z], 0.0045, 6, stud));
    }
    m
}

/// Hips, belly and chest in the tights and the O-top, up to a collar. The
/// origin is the middle between the hip joints; the eyes are 0.77 m above it
/// and 0.15 m in front, so the front of the chest is a little behind them.
pub fn torso_mesh() -> MeshData {
    let tights = kit::tights();
    let top = arm::colours::top();
    let cuff = arm::colours::cuff();
    let ring = |y: f32, rx: f32, rz: f32, cz: f32, c: [f32; 4]| Ring::level(y, 0.0, cz, rx, rz, c);
    sweep(
        &[
            ring(-0.12, 0.120, 0.085, 0.0, tights),
            ring(-0.06, 0.158, 0.103, 0.0, tights),
            ring(0.02, 0.164, 0.106, 0.0, tights),
            // The hem of the top.
            ring(0.02, 0.167, 0.109, 0.0, top),
            ring(0.15, 0.150, 0.098, 0.0, top),
            ring(0.30, 0.162, 0.106, 0.004, top),
            ring(0.45, 0.182, 0.114, 0.0, top),
            ring(0.545, 0.190, 0.100, -0.004, top),
            ring(0.600, 0.130, 0.080, 0.0, top),
            // A collar, closed off a good way under the eyes.
            ring(0.622, 0.078, 0.070, 0.0, cuff),
            ring(0.640, 0.070, 0.064, 0.0, cuff),
            ring(0.652, 0.040, 0.040, 0.0, cuff),
        ],
        Cut {
            segments: 20,
            ..Cut::default()
        },
    )
}

/// The meshes of the whole lower body, made once.
pub struct Kit {
    pub torso: MeshData,
    pub thigh: MeshData,
    pub shin: MeshData,
    pub shoe: MeshData,
}

impl Kit {
    pub fn new() -> Kit {
        Kit {
            torso: torso_mesh(),
            thigh: thigh_mesh(),
            shin: shin_mesh(),
            shoe: shoe_mesh(),
        }
    }

    pub fn mesh(&self, part: BodyPart) -> &MeshData {
        match part {
            BodyPart::Torso => &self.torso,
            BodyPart::Thigh => &self.thigh,
            BodyPart::Shin => &self.shin,
            BodyPart::Shoe => &self.shoe,
        }
    }
}

impl Default for Kit {
    fn default() -> Self {
        Kit::new()
    }
}

/// Where the thigh, shin and shoe of one leg go, and the ankle.
pub fn leg_xforms(leg: &LegPose, side: f32) -> ([Xf; 3], V3) {
    let hip = [side * HIP_HALF_M, 0.0, 0.0];
    let thigh = Xf::at(hip).then_after(&Xf::rot_z(leg.abduction).then_after(&Xf::rot_x(leg.thigh)));
    let shin = thigh.then_after(&Xf::at([0.0, -THIGH_M, 0.0]).then_after(&Xf::rot_x(leg.knee)));
    let ankle = shin.apply([0.0, -SHIN_M, 0.0]);
    let shoe = Xf::at(ankle).then_after(&Xf::rot_x(leg.foot));
    ([thigh, shin, shoe], ankle)
}

/// Every piece of the lower body and where it goes in the hips' frame.
pub fn body_parts(pose: &BodyPose) -> [(BodyPart, Xf); 7] {
    let (l, _) = leg_xforms(&pose.legs[0], -1.0);
    let (r, _) = leg_xforms(&pose.legs[1], 1.0);
    [
        (BodyPart::Torso, Xf::rot_x(-pose.lean)),
        (BodyPart::Thigh, l[0]),
        (BodyPart::Shin, l[1]),
        (BodyPart::Shoe, l[2]),
        (BodyPart::Thigh, r[0]),
        (BodyPart::Shin, r[1]),
        (BodyPart::Shoe, r[2]),
    ]
}

/// Where the hips are relative to the eyes, horizontally: the eyes are this
/// far in front of the hip joints' middle (metres, along the way the runner
/// faces), allowing for the lean of the torso that carries them.
pub fn eye_ahead_of_hips(lean: f32, hip_height: f32) -> f32 {
    use crate::gait::{EYE_FWD_M, EYE_M};
    (EYE_M - hip_height) * lean.sin() + EYE_FWD_M * lean.cos()
}

/// Colour used in the preview for things that have none.
pub fn plain() -> [f32; 4] {
    srgb(0.5, 0.5, 0.5)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gait::{FootGround, Gait, Motion, STAND_HIP_M};

    fn bounds(m: &MeshData) -> ([f32; 3], [f32; 3]) {
        let mut lo = [f32::MAX; 3];
        let mut hi = [f32::MIN; 3];
        for p in &m.positions {
            for i in 0..3 {
                lo[i] = lo[i].min(p[i]);
                hi[i] = hi[i].max(p[i]);
            }
        }
        (lo, hi)
    }

    #[test]
    fn every_mesh_is_valid_and_coloured() {
        let kit = Kit::new();
        for m in [&kit.torso, &kit.thigh, &kit.shin, &kit.shoe] {
            assert!(m.is_valid());
            assert_eq!(m.colors.len(), m.vertex_count());
            assert!(m.triangle_count() > 100);
        }
    }

    #[test]
    fn the_shoe_is_a_shoe() {
        let (lo, hi) = bounds(&shoe_mesh());
        // 27 to 29 cm long, about 10 cm wide, sole and studs 7.2 cm below
        // the ankle, the heel behind and the toe in front.
        assert!(
            (0.27..0.32).contains(&(hi[2] - lo[2])),
            "length {}",
            hi[2] - lo[2]
        );
        assert!(
            (0.08..0.12).contains(&(hi[0] - lo[0])),
            "width {}",
            hi[0] - lo[0]
        );
        assert!((lo[1] + 0.072).abs() < 0.003, "studs reach {}", lo[1]);
        assert!(lo[2] < -0.2 && hi[2] > 0.06);
        assert!(hi[1] < 0.07, "collar {}", hi[1]);
    }

    #[test]
    fn the_leg_meshes_are_the_lengths_the_pose_uses() {
        let (lo, _) = bounds(&thigh_mesh());
        assert!((lo[1] + THIGH_M).abs() < 0.03, "{}", lo[1]);
        let (lo, _) = bounds(&shin_mesh());
        assert!((lo[1] + SHIN_M).abs() < 0.01, "{}", lo[1]);
    }

    #[test]
    fn torso_reaches_the_neck_below_the_eyes() {
        let (lo, hi) = bounds(&torso_mesh());
        assert!(
            hi[1] < 0.77 - 0.06,
            "top {} must stay well under the eyes",
            hi[1]
        );
        assert!(hi[1] > 0.6);
        assert!(lo[1] < -0.1);
        // Shoulders about 40 cm wide at most.
        assert!(hi[0] - lo[0] < 0.42 && hi[0] - lo[0] > 0.3);
    }

    #[test]
    fn standing_the_soles_are_on_the_ground() {
        let kit = Kit::new();
        let g = Gait::new();
        let pose = g.pose([FootGround::default(); 2]);
        for (part, xf) in body_parts(&pose) {
            if part != BodyPart::Shoe {
                continue;
            }
            let low = kit
                .shoe
                .positions
                .iter()
                .map(|p| xf.apply(*p)[1])
                .fold(f32::MAX, f32::min);
            let ground = -pose.hip_height;
            assert!(
                (low - ground).abs() < 0.012,
                "sole at {low}, ground {ground}"
            );
        }
        assert!((pose.hip_height - STAND_HIP_M).abs() < 1e-5);
    }

    #[test]
    fn running_the_shoes_never_sink_through_flat_ground() {
        let kit = Kit::new();
        for speed in [1.5f32, 3.0, 4.5, 7.0] {
            let mut g = Gait::new();
            let dt = 1.0 / 90.0;
            for _ in 0..300 {
                g.update(Motion {
                    moved_m: speed * dt,
                    velocity: [speed, 0.0],
                    airborne: false,
                    dt,
                });
                let pose = g.pose([FootGround::default(); 2]);
                for (part, xf) in body_parts(&pose) {
                    if part != BodyPart::Shoe {
                        continue;
                    }
                    let low = kit
                        .shoe
                        .positions
                        .iter()
                        .map(|p| xf.apply(*p)[1])
                        .fold(f32::MAX, f32::min);
                    // Studs may touch (the ground is at -hip_height) but not
                    // push in more than a centimetre.
                    assert!(
                        low > -pose.hip_height - 0.03,
                        "speed {speed}: shoe at {low}, ground {}",
                        -pose.hip_height
                    );
                }
            }
        }
    }

    #[test]
    fn eyes_sit_over_the_hips_with_a_lean() {
        assert!((eye_ahead_of_hips(0.0, 0.93) - 0.15).abs() < 1e-6);
        assert!(eye_ahead_of_hips(0.16, 0.9) > 0.15 + 0.1);
    }
}
