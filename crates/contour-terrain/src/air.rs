//! The runner's feet off the ground: jumping, falling and landing.
//!
//! Only the feet leave the ground. Movement, DSQ rules and everything else
//! stay on the 2D map plane; the one thing height changes is collision with
//! low obstacles (see [`Obstacles::move_runner_at`](crate::Obstacles)): a
//! passable wall or fence stops a runner whose feet are below its top and
//! lets one through whose feet are above it. Impassable walls and buildings
//! are solid at any height.

/// Upward speed of a jump in m/s. The arc peaks at `v²/2g`, about 0.62 m, and
/// the feet stay above 0.5 m for about a third of a second.
pub const JUMP_SPEED: f32 = 3.5;
/// Gravity in m/s².
pub const GRAVITY: f32 = 9.81;
/// Walking down ground steeper than this (metres of drop per metre moved)
/// leaves the ground and falls instead of snapping down.
pub const FALL_SLOPE: f32 = 1.5;
/// Drops smaller than this always snap down, so standing still or a rough
/// patch of grid never sets off a fall.
pub const SNAP_DOWN_M: f32 = 0.05;

/// How high the runner's feet are off the ground.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Air {
    /// Metres above the ground under the runner, never negative.
    pub height: f32,
    /// Upward speed in m/s.
    pub speed: f32,
    /// How high the thing the feet last rested on stands above the ground:
    /// 0 for the ground itself, the wall's height when standing on top of a
    /// low wall.
    pub floor: f32,
}

impl Air {
    /// True when the feet rest on the ground or on a low obstacle.
    pub fn on_ground(&self) -> bool {
        self.speed <= 0.0 && self.height <= self.floor
    }

    /// Moves the feet for `dt` seconds. The runner moved `moved` metres
    /// across ground that went from `ground_before` to `ground_after`
    /// metres high, and now stands over a low obstacle `floor` metres high
    /// (0 if none). `jump` is whether jump was pressed this frame; it only
    /// works from the ground, so there are no double jumps.
    ///
    /// - A jump launches at [`JUMP_SPEED`] and lands when the feet come
    ///   back down to the floor (or the ground rises to meet them).
    /// - Walking off a drop steeper than [`FALL_SLOPE`], a step, or the
    ///   edge of a low wall leaves the feet where they were and falls.
    /// - In the air the feet keep their height above sea level while the
    ///   ground under them changes.
    pub fn step(
        &mut self,
        ground_before: f32,
        ground_after: f32,
        moved: f32,
        floor: f32,
        jump: bool,
        dt: f32,
    ) {
        let drop = ground_before - ground_after;
        if self.on_ground() {
            if jump {
                self.speed = JUMP_SPEED;
            } else if drop > SNAP_DOWN_M + FALL_SLOPE * moved {
                // Walked off an edge: the feet stay where they were.
                self.height += drop;
            } else if self.height <= floor {
                // Still resting on the ground, or on top of something.
                self.height = floor;
                self.floor = floor;
                return;
            }
            // Otherwise what held the feet up is gone: fall.
        } else {
            self.height += drop;
        }
        self.height += self.speed * dt - 0.5 * GRAVITY * dt * dt;
        self.speed -= GRAVITY * dt;
        if self.height <= floor {
            self.height = floor;
            self.speed = 0.0;
        }
        self.floor = floor;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Jumps on flat ground and steps until landing, pressing jump the
    /// whole way. Returns the highest point and the time in the air.
    fn flight(air: &mut Air, dt: f32) -> (f32, f32) {
        let (mut peak, mut time) = (0.0f32, 0.0f32);
        loop {
            air.step(0.0, 0.0, 0.0, 0.0, true, dt);
            time += dt;
            if air.on_ground() {
                return (peak, time);
            }
            peak = peak.max(air.height);
            assert!(time < 2.0, "never landed");
        }
    }

    #[test]
    fn jump_arc() {
        let dt = 1.0 / 120.0;
        let mut air = Air::default();
        assert!(air.on_ground());
        let (peak, time) = flight(&mut air, dt);
        // Up v²/2g, in the air for 2v/g. Holding jump doesn't jump again
        // in the air.
        let want_peak = JUMP_SPEED * JUMP_SPEED / (2.0 * GRAVITY);
        let want_time = 2.0 * JUMP_SPEED / GRAVITY;
        assert!((peak - want_peak).abs() < 0.01, "peak {peak}");
        assert!((time - want_time).abs() < 2.0 * dt, "time {time}");
        assert!(peak > 0.55 && peak < 0.7, "about 0.6 m: {peak}");
        // Lands on the ground, ready to jump again.
        assert_eq!(air, Air::default());
        let (again, _) = flight(&mut air, dt);
        assert!((again - peak).abs() < 1e-4);
    }

    #[test]
    fn the_arc_does_not_depend_on_the_frame_rate() {
        let slow = flight(&mut Air::default(), 1.0 / 30.0);
        let fast = flight(&mut Air::default(), 1.0 / 240.0);
        assert!((slow.0 - fast.0).abs() < 0.05, "{slow:?} {fast:?}");
        assert!((slow.1 - fast.1).abs() < 0.07, "{slow:?} {fast:?}");
    }

    #[test]
    fn no_double_jumps() {
        let dt = 1.0 / 120.0;
        let mut air = Air::default();
        air.step(0.0, 0.0, 0.0, 0.0, true, dt);
        // Mash jump all the way up and down: the arc is the single one.
        let mut peak = 0.0f32;
        let mut frames = 1;
        while !air.on_ground() {
            air.step(0.0, 0.0, 0.0, 0.0, true, dt);
            peak = peak.max(air.height);
            frames += 1;
            assert!(frames < 400);
        }
        assert!(peak < 0.65, "peak {peak}");
    }

    #[test]
    fn standing_and_walking_on_flat_or_gentle_ground_stay_down() {
        let mut air = Air::default();
        for _ in 0..100 {
            air.step(5.0, 5.0, 0.0, 0.0, false, 1.0 / 60.0);
        }
        assert_eq!(air, Air::default());
        // Down a slope or stairs: the feet follow the ground.
        air.step(5.0, 4.95, 0.1, 0.0, false, 1.0 / 60.0);
        assert!(air.on_ground() && air.height == 0.0);
        // Stairs: 0.17 m riser over a 0.30 m tread, walking at 4 m/s.
        air.step(5.0, 4.9, 0.07, 0.0, false, 1.0 / 60.0);
        assert!(air.on_ground() && air.height == 0.0);
    }

    #[test]
    fn walking_off_an_edge_falls() {
        let dt = 1.0 / 60.0;
        let mut air = Air::default();
        // Off a 1 m step: the feet stay up, then fall.
        air.step(5.0, 4.0, 0.1, 0.0, false, dt);
        assert!(air.height > 0.9 && air.height <= 1.0, "{air:?}");
        assert!(!air.on_ground());
        let mut time = dt;
        while !air.on_ground() {
            air.step(4.0, 4.0, 0.1, 0.0, false, dt);
            time += dt;
        }
        // About sqrt(2h/g) to fall 1 m.
        let want = (2.0 / GRAVITY).sqrt();
        assert!((time - want).abs() < 3.0 * dt, "fell for {time}");
        assert_eq!(air, Air::default());
    }

    #[test]
    fn jumping_up_a_slope_lands_sooner_on_the_higher_ground() {
        let dt = 1.0 / 60.0;
        let mut air = Air::default();
        let (mut ground, mut time) = (0.0, 0.0);
        let mut jump = true;
        loop {
            air.step(ground, ground + 0.05, 0.1, 0.0, jump, dt);
            (ground, time, jump) = (ground + 0.05, time + dt, false);
            if air.on_ground() {
                break;
            }
        }
        assert!(time < 2.0 * JUMP_SPEED / GRAVITY - 0.05, "{time}");
        assert!(ground > 0.0);
    }

    #[test]
    fn jumping_over_a_low_wall_and_standing_on_it() {
        let dt = 1.0 / 120.0;
        let wall = 0.5;
        let mut air = Air::default();
        air.step(0.0, 0.0, 0.0, 0.0, true, dt);
        // Over the wall, so it holds the feet up once they drop back to its
        // top. (Collision only lets the runner overlap it with feet above.)
        let mut over = 0;
        let mut frames = 0;
        while !air.on_ground() {
            let floor = if air.height >= wall { wall } else { 0.0 };
            air.step(0.0, 0.0, 0.0, floor, false, dt);
            if air.height >= wall {
                over += 1;
            }
            frames += 1;
            assert!(frames < 400);
        }
        // Landed on top of the wall, not through it.
        assert_eq!(air.height, wall);
        assert_eq!(air.floor, wall);
        assert!(air.on_ground());
        // About 0.32 s above 0.5 m.
        let secs = over as f32 * dt;
        assert!(secs > 0.2 && secs < 0.45, "{secs}");
        // Stays put while on top, and can jump from there.
        air.step(0.0, 0.0, 0.0, wall, false, dt);
        assert_eq!(air.height, wall);
        air.step(0.0, 0.0, 0.0, wall, true, dt);
        assert!(air.height > wall && !air.on_ground());
    }

    #[test]
    fn stepping_off_the_wall_falls_to_the_ground() {
        let dt = 1.0 / 60.0;
        let mut air = Air {
            height: 0.5,
            speed: 0.0,
            floor: 0.5,
        };
        // Moved off the wall's far edge: nothing under the feet now.
        air.step(0.0, 0.0, 0.07, 0.0, false, dt);
        assert!(air.height < 0.5 && !air.on_ground(), "{air:?}");
        let mut frames = 1;
        while !air.on_ground() {
            air.step(0.0, 0.0, 0.0, 0.0, false, dt);
            frames += 1;
            assert!(frames < 60);
        }
        assert_eq!(air, Air::default());
    }
}
