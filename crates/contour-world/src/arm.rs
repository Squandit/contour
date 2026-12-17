//! The runner's arms: where the joints are while running, while standing,
//! and while holding the map, and the meshes for sleeve and hand. No engine
//! in it.
//!
//! Everything here is in the eye's frame: the origin is the middle between
//! the eyes, X to the right, Y up, and the runner looks down -Z. The game
//! turns that into the camera's frame (which is pitched) with
//! [`ArmPose::transformed`] before drawing.
//!
//! Running arms swing with the legs: when the left foot is in front the
//! right hand is, as it is in a real stride ([`swing_pose`], fed from the
//! same stride cycle as the legs). The elbows close to about a right angle
//! as the pace rises. Holding the map, the left forearm lies under the
//! description holder and the right hand is at the lower right of the map;
//! [`blend`] mixes the two so the arms come up with the map.

use std::f32::consts::TAU;

use crate::gait::Gait;
use crate::mesh::MeshData;
use crate::sweep::{Cut, Ring, V3, add, normalize, path_rings, scale, sub, sweep};
use crate::xform::Xf;

/// Shoulder to elbow, elbow to wrist.
pub const UPPER_ARM_M: f32 = 0.29;
pub const FOREARM_M: f32 = 0.27;
/// Wrist to the tips of the closed fingers.
pub const HAND_M: f32 = 0.165;

/// Where a shoulder joint is in the eye frame. `side` is -1 for the left
/// arm and 1 for the right. This is where a real one is (and where the
/// runner model has it): 19 cm out, 26.5 cm under the eyes and 11.5 cm
/// behind them. It was 17 cm under and 6 cm behind until 1 November 2026,
/// which made the model's shoulders shrug.
pub fn shoulder(side: f32) -> V3 {
    [side * 0.19, -0.265, 0.115]
}

/// The arm's joints. The elbow and wrist are always the real arm's distance
/// from the joint before them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ArmPose {
    /// -1 left, 1 right.
    pub side: f32,
    pub shoulder: V3,
    pub elbow: V3,
    pub wrist: V3,
    /// Unit vector along the hand, from the wrist to the fingertips.
    pub hand_dir: V3,
    /// Unit vector out of the back of the hand.
    pub hand_up: V3,
}

fn smooth(lo: f32, hi: f32, x: f32) -> f32 {
    let t = ((x - lo) / (hi - lo)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn lerp3(a: V3, b: V3, t: f32) -> V3 {
    [
        lerp(a[0], b[0], t),
        lerp(a[1], b[1], t),
        lerp(a[2], b[2], t),
    ]
}

/// The numbers of the swing at one pace.
struct Swing {
    /// How far the upper arm swings each way from its middle, radians.
    amplitude: f32,
    /// Where the swing is centred: the upper arm held a little forward.
    forward: f32,
    /// The elbow's bend: 0 straight, 1.57 a right angle.
    flex: f32,
    /// How far the elbow is held out to the side.
    out: f32,
}

impl Swing {
    fn at(speed: f32, moving: f32) -> Swing {
        let w = smooth(1.6, 3.4, speed);
        let s = smooth(5.2, 7.6, speed);
        let mix = |walk: f32, run: f32, sprint: f32| lerp(lerp(walk, run, w), sprint, s);
        let at_rest = Swing {
            amplitude: 0.0,
            forward: 0.05,
            flex: 0.22,
            out: 0.20,
        };
        let going = Swing {
            amplitude: mix(0.28, 0.36, 0.48),
            forward: mix(0.0, -0.04, -0.04),
            flex: mix(0.45, 1.15, 1.25),
            out: mix(0.14, 0.24, 0.30),
        };
        Swing {
            amplitude: lerp(at_rest.amplitude, going.amplitude, moving),
            forward: lerp(at_rest.forward, going.forward, moving),
            flex: lerp(at_rest.flex, going.flex, moving),
            out: lerp(at_rest.out, going.out, moving),
        }
    }
}

/// How far the upper arm swings forward from hanging straight down, in
/// radians, at this point of the stride. The right arm is forward when the
/// left foot lands (cycle 0), the left arm half a cycle later.
pub fn swing_angle(side: f32, cycle: f32, speed: f32, moving: f32) -> f32 {
    let s = Swing::at(speed, moving);
    s.forward + side * s.amplitude * (TAU * cycle).cos()
}

/// The arm swinging with the stride, or hanging when standing.
pub fn swing_pose(side: f32, cycle: f32, speed: f32, moving: f32) -> ArmPose {
    let s = Swing::at(speed, moving);
    let alpha = swing_angle(side, cycle, speed, moving);
    // The elbow closes more as the arm comes forward.
    let flex = (s.flex + 0.15 * moving * (alpha - s.forward)).clamp(0.1, 1.6);
    let shoulder = shoulder(side);
    let upper = Xf::rot_z(side * s.out).then_after(&Xf::rot_x(alpha));
    let elbow = add(shoulder, scale(upper.dir([0.0, -1.0, 0.0]), UPPER_ARM_M));
    // The forearm comes in towards the middle a little.
    let lower = Xf::rot_z(side * s.out * 0.25).then_after(&Xf::rot_x(alpha + flex));
    let along = lower.dir([0.0, -1.0, 0.0]);
    let wrist = add(elbow, scale(along, FOREARM_M));
    ArmPose {
        side,
        shoulder,
        elbow,
        wrist,
        hand_dir: along,
        // Thumbs up and the back of the hand outward, as in a run.
        hand_up: normalize(sub([side, 0.0, 0.0], scale(along, along[0] * side))),
    }
}

/// The swing for both arms (left, then right) from the legs' stride.
pub fn swing_poses(gait: &Gait) -> [ArmPose; 2] {
    [-1.0, 1.0].map(|side| swing_pose(side, gait.cycle(), gait.speed(), gait.moving()))
}

/// An arm that holds a hand at `wrist`, with the forearm along `forearm`
/// (elbow to wrist) and the hand along `hand_dir` with its back to
/// `hand_up`. The elbow and shoulder follow from the lengths.
pub fn held_pose(side: f32, wrist: V3, forearm: V3, hand_dir: V3, hand_up: V3) -> ArmPose {
    let forearm = normalize(forearm);
    let elbow = sub(wrist, scale(forearm, FOREARM_M));
    let rest = shoulder(side);
    let shoulder = sub(elbow, scale(normalize(sub(elbow, rest)), UPPER_ARM_M));
    ArmPose {
        side,
        shoulder,
        elbow,
        wrist,
        hand_dir: normalize(hand_dir),
        hand_up: normalize(hand_up),
    }
}

/// Where the description holder and the paper map are, in the camera's
/// frame, with the map up. Used to put the hands where they hold them.
#[derive(Clone, Copy, Debug)]
pub struct HeldSpot {
    /// Middle of the holder's sheet, the direction up the sheet (along the
    /// forearm under it), the direction out of it towards the eyes, and its
    /// height in metres.
    pub holder_centre: V3,
    pub holder_up: V3,
    pub holder_normal: V3,
    pub holder_height: f32,
    /// Middle of the paper, its right and up directions, and the
    /// direction out of it towards the eyes.
    pub paper_centre: V3,
    pub paper_right: V3,
    pub paper_up: V3,
    pub paper_normal: V3,
}

/// How far the forearm's middle lies behind the holder's sheet.
pub const FOREARM_BEHIND_HOLDER_M: f32 = 0.045;

/// Both arms holding the map (left, then right). The left forearm lies
/// under the holder, the wrist just above its top edge, and the hand goes
/// on towards the paper's left edge, behind it. The right hand reaches the
/// paper's lower right from below and behind it. The hands are behind the
/// paper's plane, so the paper covers them and only what sticks out past
/// its edges shows.
pub fn held_poses(s: &HeldSpot) -> [ArmPose; 2] {
    let at = |p: V3, right: f32, up: f32, out: f32| {
        add(
            p,
            add(
                scale(s.paper_right, right),
                add(scale(s.paper_up, up), scale(s.paper_normal, out)),
            ),
        )
    };
    // Left: under the holder.
    let axis_point = sub(
        s.holder_centre,
        scale(s.holder_normal, FOREARM_BEHIND_HOLDER_M),
    );
    let wrist_l = add(axis_point, scale(s.holder_up, s.holder_height / 2.0 + 0.03));
    let grip_l = at(s.paper_centre, -0.10, -0.02, -0.025);
    let left = held_pose(
        -1.0,
        wrist_l,
        s.holder_up,
        sub(grip_l, wrist_l),
        s.holder_normal,
    );
    // Right: from the lower right, wrist beside the paper's corner.
    let wrist_r = at(s.paper_centre, 0.215, -0.085, -0.02);
    let forearm_r = add(
        scale(s.paper_up, 0.8),
        add(scale(s.paper_right, -0.3), scale(s.paper_normal, -0.45)),
    );
    let grip_r = at(s.paper_centre, 0.09, -0.05, -0.03);
    let right = held_pose(
        1.0,
        wrist_r,
        forearm_r,
        sub(grip_r, wrist_r),
        s.paper_normal,
    );
    [left, right]
}

/// Mixes two poses of the same arm (`t` 0 gives `a`, 1 gives `b`), keeping
/// the bones their right lengths.
pub fn blend(a: &ArmPose, b: &ArmPose, t: f32) -> ArmPose {
    let shoulder = lerp3(a.shoulder, b.shoulder, t);
    let elbow_raw = lerp3(a.elbow, b.elbow, t);
    let elbow = add(
        shoulder,
        scale(normalize(sub(elbow_raw, shoulder)), UPPER_ARM_M),
    );
    let wrist_raw = lerp3(a.wrist, b.wrist, t);
    let wrist = add(elbow, scale(normalize(sub(wrist_raw, elbow)), FOREARM_M));
    ArmPose {
        side: a.side,
        shoulder,
        elbow,
        wrist,
        hand_dir: normalize(lerp3(a.hand_dir, b.hand_dir, t)),
        hand_up: normalize(lerp3(a.hand_up, b.hand_up, t)),
    }
}

impl ArmPose {
    /// The same pose seen in another frame.
    pub fn transformed(&self, xf: &Xf) -> ArmPose {
        ArmPose {
            side: self.side,
            shoulder: xf.apply(self.shoulder),
            elbow: xf.apply(self.elbow),
            wrist: xf.apply(self.wrist),
            hand_dir: xf.dir(self.hand_dir),
            hand_up: xf.dir(self.hand_up),
        }
    }

    /// Where the bones go. The forearm's Z axis is the back of the hand
    /// (the side a watch or a description holder sits on).
    pub fn parts(&self) -> [(ArmPart, Xf); 3] {
        let hint = self.hand_up;
        [
            (
                ArmPart::UpperArm,
                Xf::along(self.shoulder, sub(self.elbow, self.shoulder), hint),
            ),
            (
                ArmPart::Forearm,
                Xf::along(self.elbow, sub(self.wrist, self.elbow), hint),
            ),
            (
                ArmPart::Hand(self.side),
                Xf::along(self.wrist, self.hand_dir, self.hand_up),
            ),
        ]
    }
}

/// Which piece of the arm a mesh is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ArmPart {
    UpperArm,
    Forearm,
    /// The hand of this side (-1 left, 1 right).
    Hand(f32),
}

/// The colours of the kit.
pub mod colours {
    use crate::sweep::srgb;

    /// The O-top: sleeves and body.
    pub fn top() -> [f32; 4] {
        srgb(0.10, 0.27, 0.46)
    }

    /// The elastic cuff of the sleeve.
    pub fn cuff() -> [f32; 4] {
        srgb(0.07, 0.19, 0.33)
    }

    /// Bare skin (hands, wrists, neck).
    pub fn skin() -> [f32; 4] {
        srgb(0.80, 0.61, 0.49)
    }
}

/// The sleeve from the shoulder to the elbow, along +Y from the shoulder.
pub fn upper_arm_mesh() -> MeshData {
    let c = colours::top();
    let ring = |y: f32, r: f32| Ring::level(y, 0.0, 0.0, r, r * 0.97, c);
    sweep(
        &[
            ring(-0.030, 0.030),
            ring(-0.012, 0.050),
            ring(0.0, 0.054),
            ring(0.07, 0.052),
            ring(0.20, 0.043),
            ring(0.275, 0.041),
            ring(0.298, 0.034),
            ring(0.308, 0.022),
        ],
        Cut {
            segments: 16,
            ..Cut::default()
        },
    )
}

/// The forearm in its sleeve, along +Y from the elbow to the wrist, with an
/// elastic cuff and a bare wrist.
pub fn forearm_mesh() -> MeshData {
    let top = colours::top();
    let cuff = colours::cuff();
    let skin = colours::skin();
    let ring = |y: f32, r: f32, c: [f32; 4]| Ring::level(y, 0.0, 0.0, r, r * 0.9, c);
    sweep(
        &[
            ring(-0.025, 0.030, top),
            ring(-0.005, 0.042, top),
            ring(0.04, 0.042, top),
            ring(0.14, 0.036, top),
            ring(0.225, 0.031, top),
            ring(0.232, 0.030, cuff),
            ring(0.268, 0.029, cuff),
            ring(0.268, 0.026, skin),
            ring(0.290, 0.025, skin),
        ],
        Cut {
            segments: 16,
            ..Cut::default()
        },
    )
}

/// The forearm's outer radius (along X) at `y` from the elbow.
pub fn forearm_radius(y: f32) -> f32 {
    let profile = [
        (-0.005, 0.042),
        (0.04, 0.042),
        (0.14, 0.036),
        (0.225, 0.031),
    ];
    if y <= profile[0].0 {
        return profile[0].1;
    }
    for w in profile.windows(2) {
        if y <= w[1].0 {
            let t = (y - w[0].0) / (w[1].0 - w[0].0);
            return lerp(w[0].1, w[1].1, t);
        }
    }
    profile[3].1
}

/// An elastic strap round the forearm at `y` from the elbow, 14 mm wide,
/// the way a description holder is held on.
pub fn band_mesh(y: f32) -> MeshData {
    let r = forearm_radius(y);
    band_mesh_round(y, [0.0, 0.0], [r, r * 0.9])
}

/// The same strap round a forearm whose cross-section at `y` has its
/// middle at `centre` (X, Z) and half-widths `radii` (see
/// `rig::Rig::forearm_section`).
pub fn band_mesh_round(y: f32, centre: [f32; 2], radii: [f32; 2]) -> MeshData {
    let c = crate::sweep::srgb(0.05, 0.05, 0.055);
    let [rx, rz] = radii.map(|r| r + 0.0035);
    let ring = |y: f32, grow: f32| Ring::level(y, centre[0], centre[1], rx + grow, rz + grow, c);
    sweep(
        &[
            ring(y, -0.002),
            ring(y + 0.0015, 0.0),
            ring(y + 0.0125, 0.0),
            ring(y + 0.014, -0.002),
        ],
        Cut {
            segments: 16,
            ..Cut::default()
        },
    )
}

/// A loosely closed hand, with the wrist at the origin, the fingers along
/// +Y, the back of the hand towards +Z, and the thumb on the +X side for
/// the left hand (`side` -1) and the -X side for the right (`side` 1).
pub fn hand_mesh(side: f32) -> MeshData {
    let skin = colours::skin();
    // The thumb side, in the mesh's own X.
    let t = -side;
    let mut m = sweep(
        &[
            Ring::level(-0.012, 0.0, 0.0, 0.025, 0.018, skin),
            Ring::level(0.020, 0.0, 0.0, 0.039, 0.021, skin),
            Ring::level(0.060, 0.0, 0.0, 0.043, 0.020, skin),
            Ring::level(0.092, 0.0, 0.0, 0.042, 0.018, skin),
            Ring::level(0.100, 0.0, -0.002, 0.036, 0.015, skin),
        ],
        Cut {
            segments: 14,
            squareness: 2.4,
            ..Cut::default()
        },
    );
    // Four fingers that curl towards the palm (-Z).
    // x across the palm (thumb side positive), length scale, thickness.
    let fingers: [(f32, f32, f32); 4] = [
        (0.030, 1.0, 1.0),
        (0.010, 1.08, 1.0),
        (-0.010, 1.0, 0.96),
        (-0.029, 0.84, 0.88),
    ];
    for (x, len, thick) in fingers {
        let lengths = [0.040 * len, 0.028 * len, 0.022 * len];
        let angles = [0.75f32, 1.45, 1.95];
        let mut p = [t * x, 0.094, -0.003];
        let mut path = vec![p];
        for (l, a) in lengths.iter().zip(angles) {
            p = add(p, [0.0, l * a.cos(), -l * a.sin()]);
            path.push(p);
        }
        let radii = [
            (0.0088 * thick, 0.0088 * thick),
            (0.0080 * thick, 0.0080 * thick),
            (0.0073 * thick, 0.0073 * thick),
            (0.0058 * thick, 0.0058 * thick),
        ];
        m.append(&sweep(
            &path_rings(&path, &radii, [1.0, 0.0, 0.0], skin),
            Cut {
                segments: 8,
                ..Cut::default()
            },
        ));
    }
    // The thumb lies along the side of the fist.
    let base = [t * 0.040, 0.022, -0.004];
    let path = [
        base,
        add(base, [t * 0.012, 0.034, -0.008]),
        add(base, [t * 0.020, 0.064, -0.026]),
        add(base, [t * 0.020, 0.086, -0.044]),
    ];
    let radii = [
        (0.0115, 0.0105),
        (0.0100, 0.0095),
        (0.0090, 0.0085),
        (0.0075, 0.0072),
    ];
    m.append(&sweep(
        &path_rings(&path, &radii, [0.0, 0.0, 1.0], skin),
        Cut {
            segments: 8,
            ..Cut::default()
        },
    ));
    m
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gait::{Gait, Motion};
    use crate::sweep::{dot, length};

    const DT: f32 = 1.0 / 120.0;

    fn run(speed: f32, seconds: f32) -> Gait {
        let mut g = Gait::new();
        for _ in 0..(seconds / DT) as usize {
            g.update(Motion {
                moved_m: speed * DT,
                velocity: [speed, 0.0],
                airborne: false,
                dt: DT,
            });
        }
        g
    }

    fn bones_ok(a: &ArmPose) -> bool {
        (length(sub(a.elbow, a.shoulder)) - UPPER_ARM_M).abs() < 1e-4
            && (length(sub(a.wrist, a.elbow)) - FOREARM_M).abs() < 1e-4
    }

    #[test]
    fn standing_the_arms_hang_still_at_the_sides() {
        let g = Gait::new();
        let [l, r] = swing_poses(&g);
        assert!(bones_ok(&l) && bones_ok(&r));
        // Hands below the shoulders, outside their line, level with each
        // other.
        assert!(l.wrist[1] < l.shoulder[1] - 0.3);
        assert!(l.wrist[0] < -0.19 && r.wrist[0] > 0.19);
        assert!((l.wrist[1] - r.wrist[1]).abs() < 1e-5);
        assert!((l.wrist[2] - r.wrist[2]).abs() < 1e-5);
    }

    #[test]
    fn the_arm_opposite_the_forward_leg_is_forward() {
        // Cycle 0 is the left foot landing in front.
        let g = Gait::new();
        assert!(g.foot_spots()[0].fwd >= g.foot_spots()[1].fwd);
        for speed in [2.0f32, 4.2, 7.0] {
            let left = swing_pose(-1.0, 0.0, speed, 1.0);
            let right = swing_pose(1.0, 0.0, speed, 1.0);
            assert!(right.wrist[2] < left.wrist[2], "right hand ahead");
            let left = swing_pose(-1.0, 0.5, speed, 1.0);
            let right = swing_pose(1.0, 0.5, speed, 1.0);
            assert!(left.wrist[2] < right.wrist[2], "left hand ahead");
        }
    }

    #[test]
    fn the_swing_follows_the_stride_of_the_legs() {
        // Run for a while and check, in step with the real legs, that when
        // the left foot is furthest forward the right hand is.
        let speed = 4.2;
        let mut g = run(speed, 0.6);
        let mut checked = 0;
        for _ in 0..360 {
            g.update(Motion {
                moved_m: speed * DT,
                velocity: [speed, 0.0],
                airborne: false,
                dt: DT,
            });
            let feet = g.foot_spots();
            let [l, r] = swing_poses(&g);
            // Only when the feet are well apart, so the legs say which side
            // is in front.
            if (feet[0].fwd - feet[1].fwd).abs() > 0.45 {
                checked += 1;
                let left_leg_ahead = feet[0].fwd > feet[1].fwd;
                let right_hand_ahead = r.wrist[2] < l.wrist[2];
                assert_eq!(left_leg_ahead, right_hand_ahead);
            }
        }
        assert!(checked > 20, "only checked {checked} frames");
    }

    #[test]
    fn swing_is_bigger_and_elbows_closer_to_a_right_angle_when_faster() {
        let reach = |speed: f32| {
            let mut lo = f32::MAX;
            let mut hi = f32::MIN;
            for i in 0..100 {
                let p = swing_pose(1.0, i as f32 / 100.0, speed, 1.0);
                lo = lo.min(p.elbow[2]);
                hi = hi.max(p.elbow[2]);
            }
            hi - lo
        };
        assert!(
            reach(1.2) < reach(4.2) && reach(4.2) < reach(7.5),
            "{} {} {}",
            reach(1.2),
            reach(4.2),
            reach(7.5)
        );
        let flex = |speed: f32| {
            let p = swing_pose(1.0, 0.25, speed, 1.0);
            let upper = normalize(sub(p.elbow, p.shoulder));
            let lower = normalize(sub(p.wrist, p.elbow));
            // Angle between the bones; a straight arm is 0.
            (upper[0] * lower[0] + upper[1] * lower[1] + upper[2] * lower[2])
                .clamp(-1.0, 1.0)
                .acos()
        };
        assert!(flex(1.2) < flex(4.2));
        assert!(
            (flex(4.2) - 1.57).abs() < 0.45,
            "running elbow is about a right angle: {}",
            flex(4.2)
        );
        assert!(flex(7.5) >= flex(4.2) - 0.05);
    }

    #[test]
    fn the_swing_has_the_period_of_the_stride_cycle() {
        let a = swing_pose(1.0, 0.13, 4.0, 1.0);
        let b = swing_pose(1.0, 1.13, 4.0, 1.0);
        assert!(length(sub(a.wrist, b.wrist)) < 1e-4);
        // Half a cycle on it is the other arm's place.
        let c = swing_pose(-1.0, 0.63, 4.0, 1.0);
        assert!((a.wrist[2] - c.wrist[2]).abs() < 1e-4);
        assert!((a.wrist[1] - c.wrist[1]).abs() < 1e-4);
    }

    #[test]
    fn running_hands_stay_out_of_the_middle_of_the_view() {
        for speed in [1.5f32, 4.2, 7.5] {
            for i in 0..50 {
                for side in [-1.0f32, 1.0] {
                    let p = swing_pose(side, i as f32 / 50.0, speed, 1.0);
                    // At least a hand's width off the centre line, on its
                    // own side.
                    for joint in [p.elbow, p.wrist] {
                        assert!(joint[0] * side > 0.14, "{speed} {i}: x {}", joint[0]);
                    }
                }
            }
        }
    }

    #[test]
    fn blending_keeps_the_bones_and_reaches_both_ends() {
        let a = swing_pose(-1.0, 0.2, 4.0, 1.0);
        let b = held_pose(
            -1.0,
            [-0.12, 0.0, -0.33],
            [0.1, 0.9, -0.35],
            [0.8, 0.5, -0.1],
            [0.0, 0.1, 1.0],
        );
        assert!(bones_ok(&b));
        for k in 0..=10 {
            assert!(bones_ok(&blend(&a, &b, k as f32 / 10.0)));
        }
        assert!(length(sub(blend(&a, &b, 0.0).wrist, a.wrist)) < 1e-4);
        assert!(length(sub(blend(&a, &b, 1.0).wrist, b.wrist)) < 1e-3);
    }

    /// The map layout the game uses, in the camera's frame.
    fn spot() -> HeldSpot {
        let tilt = Xf::rot_x(-0.3);
        let holder = Xf::rot_x(-0.35).then_after(&Xf::rot_z(-0.1));
        let d = 0.32;
        HeldSpot {
            holder_centre: [-0.145, -0.04, -0.3],
            holder_up: holder.dir([0.0, 1.0, 0.0]),
            holder_normal: holder.dir([0.0, 0.0, 1.0]),
            holder_height: 0.166,
            paper_centre: [0.34 * d, -0.12 * d, -d],
            paper_right: tilt.dir([1.0, 0.0, 0.0]),
            paper_up: tilt.dir([0.0, 1.0, 0.0]),
            paper_normal: tilt.dir([0.0, 0.0, 1.0]),
        }
    }

    #[test]
    fn the_left_forearm_lies_under_the_holder() {
        let s = spot();
        let [left, right] = held_poses(&s);
        assert!(bones_ok(&left) && bones_ok(&right));
        // The forearm runs along the sheet and sits just behind it.
        let along = normalize(sub(left.wrist, left.elbow));
        assert!(length(sub(along, s.holder_up)) < 1e-4);
        let behind = dot(sub(s.holder_centre, left.elbow), s.holder_normal);
        assert!((behind - FOREARM_BEHIND_HOLDER_M).abs() < 1e-4, "{behind}");
        // The wrist is above the holder's top edge, the elbow below its
        // bottom edge (the sheet is shorter than the forearm).
        let up_of = |p: V3| dot(sub(p, s.holder_centre), s.holder_up);
        assert!(up_of(left.wrist) > s.holder_height / 2.0);
        assert!(up_of(left.elbow) < -s.holder_height / 2.0 + 0.1);
        // The back of the hand faces the eyes, like the holder.
        assert!(dot(left.hand_up, s.holder_normal) > 0.99);
        // The right hand is at the paper's right, below its middle, and
        // both hands are behind the paper's plane (it covers them).
        assert!(dot(sub(right.wrist, s.paper_centre), s.paper_right) > 0.15);
        assert!(dot(sub(right.wrist, s.paper_centre), s.paper_up) < 0.0);
        for hand in [&left, &right] {
            let tip = add(hand.wrist, scale(hand.hand_dir, HAND_M));
            assert!(
                dot(sub(tip, s.paper_centre), s.paper_normal) < 0.0,
                "behind"
            );
        }
    }

    #[test]
    fn both_arms_stay_off_the_middle_of_the_screen_holding_the_map() {
        // The sleeves are at the lower left and lower right: the elbows
        // are below the view's centre and the left forearm is left of it.
        let [left, right] = held_poses(&spot());
        assert!(left.elbow[0] < 0.0 && left.elbow[1] < -0.1);
        assert!(right.elbow[0] > 0.0 && right.elbow[1] < -0.1);
    }

    #[test]
    fn parts_join_up() {
        let p = swing_pose(1.0, 0.3, 4.0, 1.0);
        let [(_, up), (_, fore), (_, hand)] = p.parts();
        // The forearm's far end is at the wrist, and the hand starts there.
        assert!(length(sub(fore.apply([0.0, FOREARM_M, 0.0]), p.wrist)) < 1e-4);
        assert!(length(sub(hand.t, p.wrist)) < 1e-6);
        assert!(length(sub(up.apply([0.0, UPPER_ARM_M, 0.0]), p.elbow)) < 1e-4);
        // The back of the hand is the forearm's Z (near enough).
        assert!(length(sub(fore.cols[2], hand.cols[2])) < 0.5);
    }

    #[test]
    fn meshes_are_valid_and_sized_like_an_arm() {
        for m in [
            upper_arm_mesh(),
            forearm_mesh(),
            hand_mesh(-1.0),
            hand_mesh(1.0),
        ] {
            assert!(m.is_valid());
            assert_eq!(m.colors.len(), m.vertex_count());
            assert!(m.triangle_count() > 50);
        }
        let h = hand_mesh(1.0);
        let top = h.positions.iter().map(|p| p[1]).fold(0.0f32, f32::max);
        assert!((0.12..0.2).contains(&top), "hand length {top}");
        let width = h
            .positions
            .iter()
            .map(|p| p[0].abs())
            .fold(0.0f32, f32::max);
        assert!((0.04..0.075).contains(&width), "hand width {width}");
        // The thumb is on opposite sides for the two hands.
        let thumb_x = |m: &MeshData| {
            m.positions
                .iter()
                .filter(|p| p[1] > 0.03 && p[1] < 0.09)
                .map(|p| p[0])
                .fold(0.0f32, |a, x| if x.abs() > a.abs() { x } else { a })
        };
        assert!(thumb_x(&hand_mesh(-1.0)) > 0.0 && thumb_x(&hand_mesh(1.0)) < 0.0);
    }
}
