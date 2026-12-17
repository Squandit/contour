//! The runner's legs in motion: a stride that follows the real speed, with
//! no engine in it.
//!
//! Everything is in the body's own frame: X to the right, Y up, and the
//! runner faces down -Z (Bevy's forward). "Forward" distances below are
//! positive in front of the body, so a point `fwd` metres ahead is at
//! `z = -fwd`.
//!
//! How it works:
//!
//! 1. [`Gait::update`] is fed the distance covered and the velocity each
//!    frame and winds a stride cycle forward by it, so the legs turn exactly
//!    as fast as the runner travels. One step (one foot landing) is
//!    [`step_m`] long, the same distance the footstep sounds use
//!    (`contour_sound::steps::stride_m`), so the cadence is what you hear.
//! 2. [`Gait::foot_spots`] says where each foot should be, level with the
//!    hip, for the phase of the cycle. A foot on the ground moves back
//!    exactly as fast as the body goes forward, so it does not skate; a foot
//!    in the air swings forward in an arc.
//! 3. The game looks up the ground height under each spot and calls
//!    [`Gait::pose`], which solves both legs (hip, knee, ankle) so the feet
//!    reach those spots, and gives the hip height and the lean.
//!
//! Standing still the feet are side by side under the hips. Walking,
//! running and sprinting blend from one into the next by speed: shorter time
//! on the ground, higher heel kick, a lean, a crouch and a bounce instead of
//! a roll.

use std::f32::consts::{PI, TAU};

/// Length of the thigh (hip to knee) and the shin (knee to ankle).
pub const THIGH_M: f32 = 0.44;
pub const SHIN_M: f32 = 0.44;
/// How high the ankle joint is above the ground with the foot flat.
pub const ANKLE_M: f32 = 0.072;
/// How far each hip joint is from the middle.
pub const HIP_HALF_M: f32 = 0.095;
/// Hip height standing still. The eye is [`EYE_M`] above the ground, so
/// 0.77 m above the hips.
pub const STAND_HIP_M: f32 = 0.93;
/// The runner's eye height above the ground (the same as `EYE_HEIGHT` in the
/// game's `sim.rs`).
pub const EYE_M: f32 = 1.7;
/// How far in front of the middle of the body the eyes are.
pub const EYE_FWD_M: f32 = 0.15;
/// How far below the hip an ankle can be with the leg nearly straight.
const REACH_M: f32 = 0.86;
/// How far each foot is from the middle standing, and running.
const STAND_FOOT_M: f32 = 0.105;
const RUN_FOOT_M: f32 = 0.075;
/// Under this speed (m/s) the runner stands, over it the legs move.
const MOVING_M_S: f32 = 0.25;

/// The distance between two footfalls at `speed` m/s. This is the formula the
/// footstep sounds use (`contour_sound::steps::stride_m`); a test keeps
/// them equal.
pub fn step_m(speed: f32) -> f32 {
    0.30 + 0.26 * speed.max(0.0)
}

fn smooth(lo: f32, hi: f32, x: f32) -> f32 {
    let t = ((x - lo) / (hi - lo)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// What the runner did this frame, in the body's frame.
#[derive(Clone, Copy, Debug, Default)]
pub struct Motion {
    /// Metres travelled over the ground this frame.
    pub moved_m: f32,
    /// Velocity in m/s: forward, then to the right.
    pub velocity: [f32; 2],
    /// Feet off the ground (jumping or falling).
    pub airborne: bool,
    pub dt: f32,
}

/// Where one foot wants to be, before the ground is looked at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FootSpot {
    /// Metres in front of the middle of the body, and to its right.
    pub fwd: f32,
    pub right: f32,
    /// How high the ankle is lifted above its resting height on the ground.
    pub lift: f32,
    /// Tilt of the foot, in radians: positive points the toes up.
    pub pitch: f32,
    /// 1 while the foot rests on the ground, 0 once it swings.
    pub plant: f32,
}

/// The ground under one foot: its height relative to the ground under the
/// runner (negative if lower; when airborne, also minus the height of the
/// jump), and how steeply it rises ahead (radians, toes up positive).
#[derive(Clone, Copy, Debug, Default)]
pub struct FootGround {
    pub height: f32,
    pub slope: f32,
}

/// The angles of one leg. All are rotations about the X axis (positive
/// swings a limb forward) except `abduction`, which tilts the whole leg
/// sideways about the Z axis (positive to the right).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LegPose {
    pub abduction: f32,
    /// Thigh from straight down, forward positive.
    pub thigh: f32,
    /// Shin relative to the thigh, negative when the knee is bent.
    pub knee: f32,
    /// The foot's tilt from level in the body frame: toes up positive.
    pub foot: f32,
}

/// The whole lower body for one frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BodyPose {
    /// Height of the hip joints above the ground under the runner.
    pub hip_height: f32,
    /// How far the torso leans forward, radians.
    pub lean: f32,
    /// Left leg, then right leg.
    pub legs: [LegPose; 2],
}

/// The stride, wound forward by distance.
#[derive(Clone, Debug)]
pub struct Gait {
    /// Stride cycle, 0 to 1. The left foot lands at 0, the right at 0.5.
    cycle: f32,
    /// How much the legs are working, 0 standing to 1 moving, easing in
    /// and out so a stop does not snap.
    amount: f32,
    /// How much of the flight pose is blended in.
    air: f32,
    /// Speed, smoothed a little, in m/s.
    speed: f32,
    /// Unit direction of travel in the body frame: forward, right.
    dir: [f32; 2],
}

impl Default for Gait {
    fn default() -> Self {
        Gait {
            cycle: 0.0,
            amount: 0.0,
            air: 0.0,
            speed: 0.0,
            dir: [1.0, 0.0],
        }
    }
}

/// The numbers that change with speed.
struct Shape {
    /// Fraction of the cycle a foot is on the ground.
    duty: f32,
    /// How far ahead of the hip the foot lands, as a share of the distance
    /// it travels on the ground.
    ahead_share: f32,
    /// Tilt of the foot at landing and at toe-off, radians.
    land_pitch: f32,
    toe_pitch: f32,
    /// Highest the ankle goes in the swing, above its resting height.
    swing_lift: f32,
    /// How far the hip drops (crouch) and the size of the bob: positive
    /// rises at mid-stance (walking), negative sinks (running).
    crouch: f32,
    bob: f32,
    lean: f32,
    foot_half: f32,
}

impl Shape {
    fn at(speed: f32) -> Shape {
        // Walking to running at about a jog, running to sprinting.
        let w = smooth(1.6, 3.4, speed);
        let s = smooth(5.2, 7.6, speed);
        let mix = |walk: f32, run: f32, sprint: f32| lerp(lerp(walk, run, w), sprint, s);
        Shape {
            duty: mix(0.62, 0.32, 0.22),
            ahead_share: mix(0.5, 0.4, 0.36),
            land_pitch: mix(0.22, 0.06, -0.03),
            toe_pitch: mix(0.6, 0.75, 0.8),
            swing_lift: mix(0.07, 0.22, 0.30),
            crouch: mix(0.0, 0.025, 0.045),
            bob: lerp(lerp(0.012, -0.026, w), -0.03, s),
            lean: mix(0.0, 0.06, 0.16),
            foot_half: lerp(STAND_FOOT_M, RUN_FOOT_M, w),
        }
    }
}

/// How high the ankle rises above its resting height when the foot is
/// tilted toes-down by `pitch` about the ball of the foot.
fn heel_rise(pitch: f32) -> f32 {
    let p = pitch.max(0.0);
    0.2 * p.sin() + ANKLE_M * (p.cos() - 1.0)
}

impl Gait {
    pub fn new() -> Self {
        Gait::default()
    }

    /// Winds the stride forward by one frame.
    pub fn update(&mut self, m: Motion) {
        let dt = m.dt.clamp(0.0, 0.1);
        let speed = (m.velocity[0] * m.velocity[0] + m.velocity[1] * m.velocity[1]).sqrt();
        // Smooth the speed slightly: the sim's speed steps with ground type.
        self.speed = if speed > self.speed {
            speed
        } else {
            self.speed + (speed - self.speed) * (1.0 - (-14.0 * dt).exp())
        };
        if speed > MOVING_M_S {
            let want = [m.velocity[0] / speed, m.velocity[1] / speed];
            // Turn the direction of travel gradually (a strafe change would
            // otherwise flip the feet).
            let k = 1.0 - (-18.0 * dt).exp();
            let d = [
                self.dir[0] + (want[0] - self.dir[0]) * k,
                self.dir[1] + (want[1] - self.dir[1]) * k,
            ];
            let l = (d[0] * d[0] + d[1] * d[1]).sqrt();
            if l > 1e-4 {
                self.dir = [d[0] / l, d[1] / l];
            }
            self.cycle = (self.cycle + m.moved_m.max(0.0) / (2.0 * step_m(self.speed))).fract();
        }
        let target = if speed > MOVING_M_S { 1.0 } else { 0.0 };
        let rate = if target > self.amount { 10.0 } else { 7.0 };
        self.amount += (target - self.amount).clamp(-rate * dt, rate * dt);
        let air_target = if m.airborne { 1.0 } else { 0.0 };
        let air_rate = if m.airborne { 12.0 } else { 6.0 };
        self.air += (air_target - self.air).clamp(-air_rate * dt, air_rate * dt);
    }

    /// Where the legs are in the cycle (0 to 1); the left foot lands at 0.
    pub fn cycle(&self) -> f32 {
        self.cycle
    }

    /// The speed the legs are working to, in m/s, smoothed.
    pub fn speed(&self) -> f32 {
        self.speed
    }

    /// How much the legs are moving: 0 standing, 1 going, easing in and out.
    pub fn moving(&self) -> f32 {
        smooth(0.0, 1.0, self.amount)
    }

    /// The pose of one foot in the gait, with the ground ignored.
    fn gait_spot(&self, foot: usize, shape: &Shape) -> FootSpot {
        let side = if foot == 0 { -1.0 } else { 1.0 };
        let p = (self.cycle + 0.5 * foot as f32).fract();
        let stride = step_m(self.speed);
        // Distance the foot travels over the ground while it rests, and
        // where it lands and leaves along the line of travel.
        let span = (shape.duty * 2.0 * stride).min(1.1);
        let x_land = shape.ahead_share * span;
        let x_leave = x_land - span;
        let (x, lift, pitch, plant) = if p < shape.duty {
            let t = p / shape.duty;
            let toe = shape.toe_pitch * smooth(0.55, 1.0, t);
            let heel = shape.land_pitch * (1.0 - smooth(0.0, 0.3, t));
            (x_land - t * span, heel_rise(toe), heel - toe, 1.0)
        } else {
            let t = (p - shape.duty) / (1.0 - shape.duty);
            let ease = t * t * (3.0 - 2.0 * t);
            let kick = (PI * t.powf(0.75)).sin().max(0.0) * shape.swing_lift;
            let carry = heel_rise(shape.toe_pitch) * (1.0 - smooth(0.0, 0.45, t));
            (
                lerp(x_leave, x_land, ease),
                carry + kick,
                lerp(-shape.toe_pitch, shape.land_pitch, smooth(0.1, 0.95, t)),
                0.0,
            )
        };
        // The line of travel: forward, with a sideways part when strafing.
        // Moving backwards runs the same cycle the other way round.
        FootSpot {
            fwd: x * self.dir[0],
            right: side * shape.foot_half + x * self.dir[1],
            lift,
            pitch,
            plant,
        }
    }

    /// Where each foot wants to be (left, then right), standing, in the
    /// gait, or tucked up in a jump.
    pub fn foot_spots(&self) -> [FootSpot; 2] {
        let shape = Shape::at(self.speed);
        let moving = smooth(0.0, 1.0, self.amount);
        let air = smooth(0.0, 1.0, self.air);
        [0usize, 1].map(|foot| {
            let side = if foot == 0 { -1.0 } else { 1.0 };
            let stand = FootSpot {
                fwd: 0.0,
                right: side * STAND_FOOT_M,
                lift: 0.0,
                pitch: 0.0,
                plant: 1.0,
            };
            let gait = self.gait_spot(foot, &shape);
            // In a jump one knee comes up in front, the other trails.
            let tuck = FootSpot {
                fwd: if foot == 0 { 0.22 } else { -0.06 },
                right: side * STAND_FOOT_M,
                lift: if foot == 0 { 0.26 } else { 0.2 },
                pitch: -0.3,
                plant: 0.0,
            };
            let mix = |a: FootSpot, b: FootSpot, t: f32| FootSpot {
                fwd: lerp(a.fwd, b.fwd, t),
                right: lerp(a.right, b.right, t),
                lift: lerp(a.lift, b.lift, t),
                pitch: lerp(a.pitch, b.pitch, t),
                plant: lerp(a.plant, b.plant, t),
            };
            mix(mix(stand, gait, moving), tuck, air)
        })
    }

    /// Solves both legs for the given ground under the feet (left, then
    /// right).
    pub fn pose(&self, ground: [FootGround; 2]) -> BodyPose {
        let shape = Shape::at(self.speed);
        let moving = smooth(0.0, 1.0, self.amount);
        let air = smooth(0.0, 1.0, self.air);
        // Hip height: a crouch, and a bounce that follows the stance
        // phases (both feet's mid-stance coincide with cos = 1).
        let mid_stance = self.cycle - shape.duty / 2.0;
        let bob = shape.bob * (TAU * 2.0 * mid_stance).cos();
        let mut hip_height = STAND_HIP_M - (shape.crouch - bob) * moving - 0.04 * air;
        // A foot on lower ground has to be reached: the hips sink to let the
        // leg get there, and the other leg bends.
        for g in ground {
            hip_height = hip_height.min(g.height * (1.0 - air) + ANKLE_M + REACH_M);
        }
        let lean = shape.lean * moving;
        let spots = self.foot_spots();
        let legs = [0usize, 1].map(|foot| {
            let spot = spots[foot];
            let g = ground[foot];
            // Ground under the foot only matters while it rests there.
            let air_free = 1.0 - air;
            let ankle_up = g.height * air_free + ANKLE_M + spot.lift;
            let side = if foot == 0 { -1.0 } else { 1.0 };
            let hip = [side * HIP_HALF_M, hip_height];
            let slope_weight = spot.plant * (1.0 - smooth(0.0, 0.08, spot.lift)) * air_free;
            let pitch = spot.pitch + g.slope.clamp(-0.7, 0.7) * slope_weight;
            solve_leg(hip, [spot.right, spot.fwd, ankle_up], pitch)
        });
        BodyPose {
            hip_height,
            lean,
            legs,
        }
    }
}

/// Two-bone solution: the leg whose ankle reaches `ankle` (right, forward,
/// up; the hip is at `hip` = right, up, with the forward axis through it).
/// The knee points forward. A target out of reach gives a straight leg
/// pointing at it.
pub fn solve_leg(hip: [f32; 2], ankle: [f32; 3], foot_pitch: f32) -> LegPose {
    let dx = ankle[0] - hip[0];
    let dz = ankle[1];
    let du = ankle[2] - hip[1];
    // Tilt the leg sideways first, then bend it in the plane it makes.
    let down = (-du).max(0.02);
    let abduction = dx.atan2(down);
    let plane_down = (dx * dx + down * down).sqrt();
    let d = (plane_down * plane_down + dz * dz)
        .sqrt()
        .clamp((THIGH_M - SHIN_M).abs() + 0.02, THIGH_M + SHIN_M - 1e-3);
    // An ankle out of reach is pulled in along the same line, so the leg
    // stretches straight at it.
    let raw = (plane_down * plane_down + dz * dz).sqrt().max(1e-6);
    let (f, dn) = (dz * d / raw, plane_down * d / raw);
    let to_ankle = f.atan2(dn);
    let cos_hip =
        ((THIGH_M * THIGH_M + d * d - SHIN_M * SHIN_M) / (2.0 * THIGH_M * d)).clamp(-1.0, 1.0);
    let thigh = to_ankle + cos_hip.acos();
    // The shin's direction from straight down, so the knee is the
    // difference.
    let knee_f = THIGH_M * thigh.sin();
    let knee_d = THIGH_M * thigh.cos();
    let shin = (f - knee_f).atan2(dn - knee_d);
    LegPose {
        abduction,
        thigh,
        knee: shin - thigh,
        foot: foot_pitch,
    }
}

/// Where the knee and ankle of a leg are (right, up, back: Bevy's axes,
/// relative to the middle of the hips at hip height), for a hip at
/// `(side * HIP_HALF_M, 0, 0)`.
pub fn leg_points(leg: &LegPose, side: f32) -> ([f32; 3], [f32; 3]) {
    // In the leg's own plane: forward and down.
    let knee = [THIGH_M * leg.thigh.sin(), -THIGH_M * leg.thigh.cos()];
    let shin = leg.thigh + leg.knee;
    let ankle = [knee[0] + SHIN_M * shin.sin(), knee[1] - SHIN_M * shin.cos()];
    // Tilt the plane's "down" sideways by the abduction.
    let (sa, ca) = leg.abduction.sin_cos();
    let place = |p: [f32; 2]| [side * HIP_HALF_M - p[1] * sa, p[1] * ca, -p[0]];
    (place(knee), place(ankle))
}

#[cfg(test)]
mod tests {
    use super::*;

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

    fn flat() -> [FootGround; 2] {
        [FootGround::default(); 2]
    }

    #[test]
    fn step_matches_the_footstep_sounds() {
        for v in [0.0, 1.0, 2.5, 4.2, 6.0, 8.0] {
            assert_eq!(step_m(v), contour_sound::steps::stride_m(v));
        }
    }

    #[test]
    fn standing_the_feet_are_under_the_hips() {
        let g = Gait::new();
        let spots = g.foot_spots();
        assert_eq!(spots[0].fwd, 0.0);
        assert_eq!(spots[1].fwd, 0.0);
        assert!(spots[0].right < 0.0 && spots[1].right > 0.0);
        let pose = g.pose(flat());
        assert_eq!(pose.lean, 0.0);
        assert!((pose.hip_height - STAND_HIP_M).abs() < 1e-6);
        for (i, leg) in pose.legs.iter().enumerate() {
            let side = if i == 0 { -1.0 } else { 1.0 };
            let (_, ankle) = leg_points(leg, side);
            // Ankle straight below the hip, on the ground.
            assert!((ankle[2]).abs() < 1e-3, "ankle forward {}", ankle[2]);
            assert!(
                (STAND_HIP_M + ankle[1] - ANKLE_M).abs() < 2e-3,
                "ankle height {}",
                STAND_HIP_M + ankle[1]
            );
        }
    }

    #[test]
    #[allow(clippy::needless_range_loop)]
    fn legs_reach_the_spots_when_in_reach() {
        for speed in [0.0, 1.5, 3.0, 4.2, 6.0, 8.0] {
            let mut g = run(speed, 0.37);
            for _ in 0..40 {
                g.update(Motion {
                    moved_m: speed * DT,
                    velocity: [speed, 0.0],
                    airborne: false,
                    dt: DT,
                });
                let pose = g.pose(flat());
                let spots = g.foot_spots();
                for foot in 0..2 {
                    let side = if foot == 0 { -1.0 } else { 1.0 };
                    let (_, ankle) = leg_points(&pose.legs[foot], side);
                    let want_up = ANKLE_M + spots[foot].lift - pose.hip_height;
                    let dist = (spots[foot].fwd.powi(2)
                        + (spots[foot].right - side * HIP_HALF_M).powi(2)
                        + want_up.powi(2))
                    .sqrt();
                    if dist < THIGH_M + SHIN_M - 0.01 {
                        assert!(
                            (ankle[2] + spots[foot].fwd).abs() < 2e-3,
                            "speed {speed}: forward {} vs {}",
                            -ankle[2],
                            spots[foot].fwd
                        );
                        assert!(
                            (ankle[1] - want_up).abs() < 2e-3,
                            "speed {speed}: up {} vs {want_up}",
                            ankle[1]
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn a_resting_foot_does_not_skate() {
        // Whenever a foot rests on the ground it moves back by exactly the
        // distance the body goes forward.
        for speed in [1.5, 3.0, 4.2, 6.0, 8.0] {
            let mut g = run(speed, 0.5);
            let mut rested = 0;
            let mut prev = g.foot_spots();
            for _ in 0..240 {
                g.update(Motion {
                    moved_m: speed * DT,
                    velocity: [speed, 0.0],
                    airborne: false,
                    dt: DT,
                });
                let now = g.foot_spots();
                for foot in 0..2 {
                    // On the ground in both frames, and not at the very
                    // moment of landing or leaving.
                    if prev[foot].plant > 0.99
                        && now[foot].plant > 0.99
                        && (prev[foot].fwd - now[foot].fwd).abs() < 0.2
                    {
                        rested += 1;
                        let moved_back = prev[foot].fwd - now[foot].fwd;
                        assert!(
                            (moved_back - speed * DT).abs() < speed * DT * 0.05 + 1e-4,
                            "speed {speed}: foot moved back {moved_back}, body {}",
                            speed * DT
                        );
                    }
                }
                prev = now;
            }
            assert!(
                rested > 100,
                "speed {speed}: feet rested only {rested} frames"
            );
        }
    }

    #[test]
    fn feet_land_at_the_footstep_rate() {
        for speed in [2.0, 4.2, 7.0] {
            let seconds = 4.0;
            let mut g = run(speed, 0.5);
            let mut landings = 0;
            let mut prev = g.foot_spots();
            for _ in 0..(seconds / DT) as usize {
                g.update(Motion {
                    moved_m: speed * DT,
                    velocity: [speed, 0.0],
                    airborne: false,
                    dt: DT,
                });
                let now = g.foot_spots();
                for foot in 0..2 {
                    if prev[foot].plant < 0.5 && now[foot].plant >= 0.5 {
                        landings += 1;
                    }
                }
                prev = now;
            }
            let want = seconds * speed / step_m(speed);
            assert!(
                (landings as f32 - want).abs() <= 2.0,
                "speed {speed}: {landings} landings, wanted {want}"
            );
        }
    }

    #[test]
    fn faster_means_higher_heel_kick_and_more_lean() {
        let kick = |speed: f32| {
            let mut g = run(speed, 0.4);
            let mut best = 0.0f32;
            for _ in 0..240 {
                g.update(Motion {
                    moved_m: speed * DT,
                    velocity: [speed, 0.0],
                    airborne: false,
                    dt: DT,
                });
                best = best.max(g.foot_spots()[0].lift);
            }
            best
        };
        assert!(kick(1.5) < kick(4.2) && kick(4.2) < kick(7.5));
        let lean = |v| run(v, 0.5).pose(flat()).lean;
        assert!(lean(1.5) < lean(4.2) && lean(4.2) < lean(7.5));
        assert!(lean(7.5) < 0.25);
    }

    #[test]
    fn stopping_comes_back_to_standing() {
        let mut g = run(5.0, 1.0);
        for _ in 0..120 {
            g.update(Motion {
                moved_m: 0.0,
                velocity: [0.0, 0.0],
                airborne: false,
                dt: DT,
            });
        }
        let spots = g.foot_spots();
        assert!(spots[0].fwd.abs() < 1e-3 && spots[1].fwd.abs() < 1e-3);
        assert!((spots[0].right + STAND_FOOT_M).abs() < 1e-3);
        let pose = g.pose(flat());
        assert!(pose.lean < 1e-3);
        assert!((pose.hip_height - STAND_HIP_M).abs() < 1e-3);
    }

    #[test]
    fn running_backwards_and_sideways_stay_finite() {
        for dir in [
            [-1.0f32, 0.0],
            [0.0, 1.0],
            [0.0, -1.0],
            [0.7, 0.7],
            [-0.7, -0.7],
        ] {
            let speed = 3.5;
            let mut g = Gait::new();
            for _ in 0..300 {
                g.update(Motion {
                    moved_m: speed * DT,
                    velocity: [dir[0] * speed, dir[1] * speed],
                    airborne: false,
                    dt: DT,
                });
                let pose = g.pose(flat());
                for leg in pose.legs {
                    assert!(
                        [leg.abduction, leg.thigh, leg.knee, leg.foot]
                            .iter()
                            .all(|v| v.is_finite()),
                        "{dir:?}: {leg:?}"
                    );
                    // The knee only ever bends one way.
                    assert!(leg.knee <= 0.01, "{dir:?}: knee {}", leg.knee);
                }
            }
        }
        // Strafing right puts the resting foot's travel to the left.
        let mut g = Gait::new();
        for _ in 0..200 {
            g.update(Motion {
                moved_m: 3.0 * DT,
                velocity: [0.0, 3.0],
                airborne: false,
                dt: DT,
            });
        }
        let spread = g
            .foot_spots()
            .iter()
            .map(|s| s.right)
            .fold((f32::MAX, f32::MIN), |(lo, hi), r| (lo.min(r), hi.max(r)));
        assert!(spread.1 - spread.0 > 0.2, "feet should cross when strafing");
    }

    #[test]
    fn the_jump_pose_tucks_the_feet_up_and_comes_back() {
        let mut g = run(4.0, 0.5);
        for _ in 0..60 {
            g.update(Motion {
                moved_m: 4.0 * DT,
                velocity: [4.0, 0.0],
                airborne: true,
                dt: DT,
            });
        }
        let ground = [FootGround {
            height: -0.4,
            slope: 0.0,
        }; 2];
        let pose = g.pose(ground);
        for (i, leg) in pose.legs.iter().enumerate() {
            let side = if i == 0 { -1.0 } else { 1.0 };
            let (_, ankle) = leg_points(leg, side);
            // Feet are drawn up under the body, not hanging out to the
            // ground 0.4 m below.
            assert!(pose.hip_height + ankle[1] > 0.2);
            assert!(leg.knee < -0.3, "knee bent in the air");
        }
        for _ in 0..60 {
            g.update(Motion {
                moved_m: 0.0,
                velocity: [0.0, 0.0],
                airborne: false,
                dt: DT,
            });
        }
        let pose = g.pose(flat());
        assert!((pose.hip_height - STAND_HIP_M).abs() < 1e-3);
    }

    #[test]
    fn feet_follow_the_ground_on_a_slope() {
        let g = Gait::new();
        let low = g.pose([
            FootGround {
                height: -0.2,
                slope: 0.0,
            },
            FootGround {
                height: 0.15,
                slope: 0.3,
            },
        ]);
        let (_, a0) = leg_points(&low.legs[0], -1.0);
        let (_, a1) = leg_points(&low.legs[1], 1.0);
        assert!((low.hip_height + a0[1] - (ANKLE_M - 0.2)).abs() < 3e-3);
        assert!((low.hip_height + a1[1] - (ANKLE_M + 0.15)).abs() < 3e-3);
        // A foot on a rising slope tilts toes up with it.
        assert!((low.legs[1].foot - 0.3).abs() < 1e-5);
    }
}
