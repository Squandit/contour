//! The runner's movement on the ground, with no Bevy in it.
//!
//! Speed comes from the rules crate (ground raster, slope along the
//! direction of travel, map reading), collision from the terrain crate.
//! Everything is in ground metres with y pointing north; headings are
//! radians clockwise from north.

use contour_map::Point;
use contour_rules::{Effort, RunnerProfile, speed_m_s, stairs_speed_m_s};
use contour_terrain::Air;

use crate::loaded::Loaded;

/// Radius of the runner on the ground, in metres.
pub const RADIUS_M: f64 = 0.3;
/// Eye height above the ground, in metres.
pub const EYE_HEIGHT: f32 = 1.7;
/// How quickly the runner gets up to speed, in m/s per second.
const ACCEL: f64 = 12.0;
/// How quickly the runner stops when no key is held.
const BRAKE: f64 = 30.0;
/// Ground whose raster speed is zero still lets you step away from it;
/// collision decides what really blocks you.
const MIN_GROUND_SPEED: f32 = 0.25;
/// How far ahead the slope is measured, in metres.
const SLOPE_LOOKAHEAD_M: f64 = 2.0;
/// How far inside an out-of-bounds area the runner's centre must be before
/// it is a DSQ, so brushing an edge or cutting a corner is forgiven.
const DSQ_MARGIN_M: f64 = 0.5;
/// Longest time step, so a hitch never lets the runner jump through walls.
const MAX_DT: f32 = 0.1;
/// How much of the ground acceleration works in the air, so a jump over
/// a wall carries on instead of being dragged to a stop mid-flight.
const AIR_CONTROL: f64 = 0.2;

/// What the player is asking for. Both axes run from -1 to 1.
#[derive(Clone, Copy, Debug, Default)]
pub struct Input {
    pub forward: f32,
    pub right: f32,
    /// Jump pressed this frame. Ignored in the air, so no double jumps.
    pub jump: bool,
}

/// Why the runner was disqualified by moving.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Violation {
    CrossedLine,
    EnteredArea,
}

impl Violation {
    pub fn reason(self) -> &'static str {
        match self {
            Violation::CrossedLine => "crossed an uncrossable line",
            Violation::EnteredArea => "entered a forbidden area",
        }
    }
}

/// The runner on the ground.
#[derive(Clone, Debug)]
pub struct Runner {
    pub pos: Point,
    /// Radians clockwise from north.
    pub heading: f32,
    /// Looking up (positive) or down, radians. Not part of the ground sim.
    pub pitch: f32,
    pub velocity: Point,
    pub profile: RunnerProfile,
    /// Feet off the ground from jumping or falling.
    pub air: Air,
    /// The last step ran into the edge of the map.
    pub at_edge: bool,
}

impl Runner {
    pub fn new(pos: Point, heading: f32) -> Self {
        Runner {
            pos,
            heading,
            pitch: 0.0,
            velocity: Point::default(),
            profile: RunnerProfile::default(),
            air: Air::default(),
            at_edge: false,
        }
    }

    /// Unit vectors (forward, right) on the ground for the current heading.
    pub fn axes(&self) -> (Point, Point) {
        let (s, c) = f64::from(self.heading).sin_cos();
        (Point::new(s, c), Point::new(c, -s))
    }

    /// Moves the runner for `dt` seconds. Returns a violation if the move
    /// ended in a forbidden area or crossed an uncrossable line.
    pub fn step(
        &mut self,
        world: &Loaded,
        input: Input,
        effort: Effort,
        dt: f32,
    ) -> Option<Violation> {
        let dt = dt.clamp(0.0, MAX_DT);
        if dt <= 0.0 {
            return None;
        }
        let dt = f64::from(dt);
        let (forward, right) = self.axes();
        let wish = forward * f64::from(input.forward) + right * f64::from(input.right);
        let pushing = wish.length() > 1e-6;
        let target = if pushing {
            let dir = wish * (1.0 / wish.length());
            dir * f64::from(self.target_speed(world, dir, effort))
        } else {
            Point::default()
        };
        let dv = target - self.velocity;
        // Feet off the ground: you steer a little, and don't brake.
        let (accel, brake) = if self.air.on_ground() {
            (ACCEL, BRAKE)
        } else {
            (ACCEL * AIR_CONTROL, 0.0)
        };
        let max_dv = if pushing { accel } else { brake } * dt;
        self.velocity = if dv.length() > max_dv {
            self.velocity + dv * (max_dv / dv.length())
        } else {
            target
        };

        let from = self.pos;
        let wanted = from + self.velocity * dt;
        // Passable walls and fences stop feet below their tops, and let
        // feet above them through; solid things stop everything.
        let feet = self.air.height;
        let moved = move_round_obstacles(world, from, wanted, feet);
        // The edge of the map is a wall: stop at it and slide along it.
        let (to, at_edge) = world.edge.keep_inside(moved);
        self.at_edge = at_edge;
        self.pos = to;
        self.velocity = (to - from) * (1.0 / dt);
        self.air.step(
            world.heights.sample(from),
            world.heights.sample(to),
            from.distance(to) as f32,
            world.obstacles.support_height(to, RADIUS_M, feet),
            input.jump,
            dt as f32,
        );

        if world.obstacles.crosses_dsq_line(from, to) {
            Some(Violation::CrossedLine)
        } else if world.obstacles.deep_in_dsq_area(to, DSQ_MARGIN_M)
            && !world.obstacles.deep_in_dsq_area(from, DSQ_MARGIN_M)
        {
            // Only walking in counts, and only well past the edge. A start
            // point that sits on the edge of a forbidden area (the sprint
            // test map's does) is not a DSQ.
            Some(Violation::EnteredArea)
        } else {
            None
        }
    }

    /// Speed in m/s when heading in `dir` from here.
    fn target_speed(&self, world: &Loaded, dir: Point, effort: Effort) -> f32 {
        let ahead = self.pos + dir * SLOPE_LOOKAHEAD_M;
        let rise = world.heights.sample(clamp_to(world, ahead)) - world.heights.sample(self.pos);
        let gradient = rise / SLOPE_LOOKAHEAD_M as f32;
        // Stairs go at their own speed, up or down. The ramp they are
        // levelled into is far too steep for the slope curve.
        if world.world.on_stairs(self.pos, RADIUS_M) || world.world.on_stairs(ahead, 0.0) {
            return stairs_speed_m_s(&self.profile, gradient, effort);
        }
        let ground = world.ground_speed(self.pos).max(MIN_GROUND_SPEED);
        speed_m_s(&self.profile, ground, gradient, effort)
    }
}

/// Moves the runner's circle from `from` towards `wanted`, stopping at
/// walls, fences and the like (`Obstacles`) and at forest trunks, and
/// sliding round both. Walls matter more than trunks (they can mean a DSQ),
/// so the walls get the last word: trunks first, then walls, then trunks
/// again for the slide the walls caused, then walls once more. A runner
/// that ends up touching a trunk by a hair is better than one inside a wall.
fn move_round_obstacles(world: &Loaded, from: Point, wanted: Point, feet: f32) -> Point {
    let walls = |to| world.obstacles.move_runner_at(from, to, RADIUS_M, feet);
    if world.trunks.is_empty() {
        return walls(wanted);
    }
    let trunks = |to| world.trunks.move_runner(from, to, RADIUS_M);
    let by_trunks = trunks(wanted);
    let by_walls = walls(by_trunks);
    if by_walls == by_trunks {
        return by_walls;
    }
    // Walls moved the runner off the line the trunks cleared: check again.
    walls(trunks(by_walls))
}

/// How far behind the start triangle the start box is, tried in this order
/// (furthest first). The forest keeps 4 m round the start clear.
const START_BOX_BACK_M: [f64; 6] = [3.5, 3.0, 2.5, 2.0, 1.5, 1.0];

/// Where the runner waits for the start: in the start box, straight behind
/// the start triangle (the opposite way to `bearing`, which faces the first
/// control). `is_free` says whether a spot is somewhere the runner can
/// stand and walk from to the start. If nothing behind the start is free the
/// runner waits at the triangle itself.
pub fn start_box_spot(start: Point, bearing: f32, is_free: impl Fn(Point) -> bool) -> Point {
    let (s, c) = f64::from(bearing).sin_cos();
    let forward = Point::new(s, c);
    START_BOX_BACK_M
        .into_iter()
        .map(|back| start - forward * back)
        .find(|&p| is_free(p))
        .unwrap_or(start)
}

/// The start box on this map (see [`start_box_spot`]): inside the map, out
/// of walls, trunks and forbidden areas, with a clear walk to the start.
pub fn start_box(world: &Loaded) -> Point {
    let start = world.course.start;
    start_box_spot(start, world.course.start_bearing, |p| {
        let walk_is_clear = |to: Point| {
            world.obstacles.move_runner(p, to, RADIUS_M).distance(to) < 0.01
                && world.trunks.move_runner(p, to, RADIUS_M).distance(to) < 0.01
        };
        !world.edge.keep_inside(p).1
            && !world.obstacles.is_blocked(p, RADIUS_M)
            && !world.trunks.is_blocked(p, RADIUS_M)
            && !world.obstacles.in_dsq_area(p)
            && !world.obstacles.crosses_dsq_line(p, start)
            && walk_is_clear(start)
    })
}

/// Keeps a position inside the height grid.
fn clamp_to(world: &Loaded, p: Point) -> Point {
    let b = world.ground_bounds();
    Point::new(p.x.clamp(b.min.x, b.max.x), p.y.clamp(b.min.y, b.max.y))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_box_is_behind_the_start() {
        // Facing east, so the box is west of the start, 3.5 m back.
        let start = Point::new(10.0, 20.0);
        let spot = start_box_spot(start, std::f32::consts::FRAC_PI_2, |_| true);
        assert!((spot.x - 6.5).abs() < 1e-5 && (spot.y - 20.0).abs() < 1e-5);
        // Facing north, it is south.
        let spot = start_box_spot(start, 0.0, |_| true);
        assert!((spot.x - 10.0).abs() < 1e-5 && (spot.y - 16.5).abs() < 1e-5);
    }

    #[test]
    fn start_box_comes_closer_when_blocked_and_falls_back_to_the_start() {
        let start = Point::new(0.0, 0.0);
        // A wall 2.2 m behind the start: the box fits at 2.0 m.
        let spot = start_box_spot(start, 0.0, |p| p.y > -2.2);
        assert!((spot.y + 2.0).abs() < 1e-5, "{spot:?}");
        // Nothing free: wait on the triangle.
        assert_eq!(start_box_spot(start, 0.0, |_| false), start);
    }

    #[test]
    fn axes_follow_the_heading() {
        let mut r = Runner::new(Point::default(), 0.0);
        let (f, rt) = r.axes();
        assert!((f.y - 1.0).abs() < 1e-9 && (rt.x - 1.0).abs() < 1e-9);
        r.heading = std::f32::consts::FRAC_PI_2;
        let (f, rt) = r.axes();
        assert!((f.x - 1.0).abs() < 1e-6 && (rt.y + 1.0).abs() < 1e-6);
    }
}
