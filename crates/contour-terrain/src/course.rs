//! Course-related queries on the obstacles: the course file's own limits,
//! and where each control flag really stands.
//!
//! A course setter puts the control circle on the feature, so a control
//! "south side of tree" sits at the tree's centre, and one at the edge of
//! olive green can sit a few decimetres inside it. A flag drawn there is
//! buried in the trunk or the raised bed, and punching it would be a DSQ.
//! [`place_controls`] moves every punchable flag the shortest way to a spot
//! where a runner can stand beside it.
//!
//! Positions are ground metres with y pointing north.

use std::collections::HashSet;

use contour_map::course::DescriptionBox;
use contour_map::{ControlKind, Event, Point, Rect};

use crate::collision::{Area, Obstacles, Wall};

/// Adds the course file's own uncrossable boundaries (as DSQ lines) and
/// out-of-bounds areas (as DSQ areas) to the map's obstacles. `k` is ground
/// metres per paper mm.
pub fn with_event_limits(base: Obstacles, event: &Event, k: f64) -> Obstacles {
    let mut dsq_lines = Vec::new();
    for line in &event.boundaries {
        for w in line.windows(2) {
            dsq_lines.push(Wall {
                a: w[0] * k,
                b: w[1] * k,
                half_width: 0.0,
            });
        }
    }
    let mut dsq_areas = Vec::new();
    for ring in &event.out_of_bounds {
        if ring.len() < 3 {
            continue;
        }
        let ring: Vec<Point> = ring.iter().map(|p| *p * k).collect();
        let mut bounds = Rect::empty();
        for p in &ring {
            bounds.include(*p);
        }
        dsq_areas.push(Area {
            rings: vec![ring],
            bounds,
        });
    }
    // Keeps the map's own shapes, low walls included.
    base.with_dsq(dsq_lines, dsq_areas)
}

/// The distances that decide where a flag may stand, in metres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlaceConfig {
    /// How far outside every DSQ area a flag stands, so a runner beside it
    /// is not 0.5 m inside.
    pub margin_m: f64,
    /// Half the width of the flag's stand: it can't be inside a trunk,
    /// boulder or wall this close.
    pub flag_radius_m: f64,
    /// The runner's radius when standing beside the flag.
    pub runner_radius_m: f64,
    /// How far from the flag the runner may stand.
    pub reach_m: f64,
    /// How far from the map position a flag may be moved. Further than
    /// this and the control is left where it is and reported.
    pub max_move_m: f64,
    /// How far into a DSQ area the runner's centre must be for a DSQ.
    pub dsq_margin_m: f64,
}

impl Default for PlaceConfig {
    fn default() -> Self {
        PlaceConfig {
            margin_m: 0.6,
            flag_radius_m: 0.05,
            runner_radius_m: 0.3,
            reach_m: 1.0,
            max_move_m: 15.0,
            dsq_margin_m: 0.5,
        }
    }
}

/// Why a flag could not stay where the map has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cause {
    /// Inside a DSQ area (olive green, out of bounds).
    OutOfBounds,
    /// Outside a DSQ area but nearer to it than the margin.
    NearOutOfBounds,
    /// Inside a building or other blocking area.
    Building,
    /// Inside a tree, boulder, cairn or other blocking point.
    Tree,
    /// Inside a wall or fence.
    Wall,
    /// Free itself, but a runner has nowhere to stand beside it.
    NoRoom,
}

impl Cause {
    /// For example "moved 1.8 m out of out-of-bounds".
    pub fn phrase(self) -> &'static str {
        match self {
            Cause::OutOfBounds => "out of out-of-bounds",
            Cause::NearOutOfBounds => "clear of out-of-bounds",
            Cause::Building => "out of a building",
            Cause::Tree => "out of a tree or boulder",
            Cause::Wall => "off a wall or fence",
            Cause::NoRoom => "to where a runner can stand beside it",
        }
    }
}

/// Where one flag ended up.
#[derive(Clone, Debug, PartialEq)]
pub struct Placement {
    /// The control circle centre from the course file.
    pub original: Point,
    /// Where the flag stands (and where it punches).
    pub position: Point,
    /// What was wrong with the original spot; empty if it was fine.
    pub causes: Vec<Cause>,
    /// The original spot was wrong and no better spot was found nearby.
    pub stuck: bool,
}

impl Placement {
    fn unmoved(p: Point) -> Self {
        Placement {
            original: p,
            position: p,
            causes: Vec::new(),
            stuck: false,
        }
    }

    pub fn moved(&self) -> bool {
        self.position != self.original
    }

    pub fn distance_m(&self) -> f64 {
        self.original.distance(self.position)
    }

    /// For example "control 31 moved 1.8 m out of out-of-bounds"; `None`
    /// if the flag stayed where the map has it.
    pub fn describe(&self, name: &str) -> Option<String> {
        let why = self
            .causes
            .iter()
            .map(|c| c.phrase())
            .collect::<Vec<_>>()
            .join(" and ");
        if self.stuck {
            Some(format!(
                "control {name} is {why} and no better spot was found, left in place"
            ))
        } else if self.moved() {
            let d = self.distance_m();
            let digits = if d < 0.1 { 2 } else { 1 };
            Some(format!("control {name} moved {d:.digits$} m {why}"))
        } else {
            None
        }
    }
}

/// Finds a spot for each flag. Build it once per map and reuse it.
pub struct Placer<'a> {
    obstacles: &'a Obstacles,
    /// Lines a flag may not be moved across: uncrossable lines and walls,
    /// but not the outlines of DSQ areas, which a flag inside one has to
    /// cross to get out. Zero width, so only the centre line counts.
    barriers: Obstacles,
    /// The same lines with their real widths.
    barrier_lines: Vec<Wall>,
    config: PlaceConfig,
}

/// Rings tried per metre of distance, and the least angles per ring.
const RING_STEP_M: f64 = 0.05;
const ARC_STEP_M: f64 = 0.1;
const MIN_ANGLES: usize = 24;
/// A flag that has to leave a tree may stand this much further than the
/// nearest spot if that puts it on the side the description names.
const SIDE_SLACK_M: f64 = 0.2;

impl<'a> Placer<'a> {
    pub fn new(obstacles: &'a Obstacles, config: PlaceConfig) -> Self {
        let outline_edges: HashSet<[u64; 4]> = obstacles
            .dsq_areas()
            .iter()
            .flat_map(|a| a.rings.iter())
            .flat_map(|ring| {
                (0..ring.len()).flat_map(move |i| {
                    let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
                    [edge_key(a, b), edge_key(b, a)]
                })
            })
            .collect();
        let mut lines: Vec<Wall> = obstacles
            .dsq_lines()
            .iter()
            .filter(|w| !outline_edges.contains(&edge_key(w.a, w.b)))
            .copied()
            .collect();
        lines.extend(obstacles.blocking_lines().iter().copied());
        let barriers = Self::barriers_of(&lines);
        Placer {
            obstacles,
            barriers,
            barrier_lines: lines,
            config,
        }
    }

    fn barriers_of(lines: &[Wall]) -> Obstacles {
        let thin = lines
            .iter()
            .map(|w| Wall {
                half_width: 0.0,
                ..*w
            })
            .collect();
        Obstacles::new(Vec::new(), Vec::new(), Vec::new(), thin, Vec::new())
    }

    /// Where the flag for a control at `p` should stand. `side` is the
    /// direction the description names (for "south side", `(0, -1)`), used
    /// to choose between spots nearly as close.
    pub fn place(&self, p: Point, side: Option<Point>) -> Placement {
        let causes = self.problems(p);
        if causes.is_empty() {
            return Placement::unmoved(p);
        }
        let blocked = causes
            .iter()
            .any(|c| matches!(c, Cause::Building | Cause::Tree | Cause::Wall));
        let home = self.areas_at(p);
        let side = side.filter(|_| blocked);
        // A flag on a wall may step off either side of it.
        let r = self.config.flag_radius_m;
        let on_wall = |w: &Wall| distance_to_segment(p, w.a, w.b) < w.half_width + r;
        let local;
        let barriers = if self.barrier_lines.iter().any(on_wall) {
            let rest: Vec<Wall> = self
                .barrier_lines
                .iter()
                .filter(|w| !on_wall(w))
                .copied()
                .collect();
            local = Self::barriers_of(&rest);
            &local
        } else {
            &self.barriers
        };

        let cfg = &self.config;
        let mut best: Option<(f64, Point)> = None;
        let mut nearest = f64::INFINITY;
        let rings = (cfg.max_move_m / RING_STEP_M).ceil() as usize;
        for i in 1..=rings {
            let r = i as f64 * RING_STEP_M;
            if r > nearest + if side.is_some() { SIDE_SLACK_M } else { 0.0 } {
                break;
            }
            let n = ((std::f64::consts::TAU * r / ARC_STEP_M).ceil() as usize).max(MIN_ANGLES);
            for j in 0..n {
                let a = std::f64::consts::TAU * j as f64 / n as f64;
                let q = p + Point::new(a.sin(), a.cos()) * r;
                if !self.problems(q).is_empty() || !self.reachable(barriers, p, q, &home) {
                    continue;
                }
                nearest = nearest.min(r);
                // Smaller is better: with a side wanted, the angle away
                // from it; otherwise the distance.
                let cost = match side {
                    Some(s) => {
                        let dir = Point::new(a.sin(), a.cos());
                        1.0 - (dir.x * s.x + dir.y * s.y) / s.length().max(1e-9)
                    }
                    None => r,
                };
                if best.is_none_or(|(c, _)| cost < c) {
                    best = Some((cost, q));
                }
            }
        }
        match best {
            Some((_, q)) => Placement {
                original: p,
                position: q,
                causes,
                stuck: false,
            },
            None => Placement {
                original: p,
                position: p,
                causes,
                stuck: true,
            },
        }
    }

    /// Everything wrong with a flag standing at `q`.
    pub fn problems(&self, q: Point) -> Vec<Cause> {
        let cfg = &self.config;
        let o = self.obstacles;
        let mut out = Vec::new();
        for a in o.dsq_areas() {
            if !a.bounds.grown(cfg.margin_m).contains(q) {
                continue;
            }
            if a.contains(q) {
                push_once(&mut out, Cause::OutOfBounds);
            } else if a.distance_to_outline(q) < cfg.margin_m {
                push_once(&mut out, Cause::NearOutOfBounds);
            }
        }
        if out.contains(&Cause::OutOfBounds) {
            out.retain(|c| *c != Cause::NearOutOfBounds);
        }
        let r = cfg.flag_radius_m;
        if o.blocking_areas().iter().any(|a| a.contains(q)) {
            out.push(Cause::Building);
        }
        if o.blocking_points()
            .iter()
            .any(|c| q.distance(c.centre) < c.radius + r)
        {
            out.push(Cause::Tree);
        }
        if o.blocking_lines()
            .iter()
            .any(|w| distance_to_segment(q, w.a, w.b) < w.half_width + r)
        {
            out.push(Cause::Wall);
        }
        if out.is_empty() && !self.can_stand_beside(q) {
            out.push(Cause::NoRoom);
        }
        out
    }

    /// A runner can stand at `q` or close to it, on the same side of every
    /// uncrossable line, clear of obstacles and not deep in a DSQ area.
    fn can_stand_beside(&self, q: Point) -> bool {
        let cfg = &self.config;
        let ok = |c: Point| {
            !self.obstacles.is_blocked(c, cfg.runner_radius_m)
                && !self.obstacles.deep_in_dsq_area(c, cfg.dsq_margin_m)
                && !self.barriers.crosses_dsq_line(q, c)
        };
        ok(q)
            || [0.5, 1.0].iter().any(|f| {
                (0..12).any(|j| {
                    let a = std::f64::consts::TAU * f64::from(j) / 12.0;
                    ok(q + Point::new(a.sin(), a.cos()) * (cfg.reach_m * f))
                })
            })
    }

    /// The DSQ and blocking areas a point is inside, as indexes.
    fn areas_at(&self, p: Point) -> (Vec<usize>, Vec<usize>) {
        let find = |areas: &[Area]| {
            areas
                .iter()
                .enumerate()
                .filter(|(_, a)| a.contains(p))
                .map(|(i, _)| i)
                .collect()
        };
        (
            find(self.obstacles.dsq_areas()),
            find(self.obstacles.blocking_areas()),
        )
    }

    /// Walking straight from `from` to `to` crosses no uncrossable line
    /// and enters no area that `from` isn't already in.
    fn reachable(
        &self,
        barriers: &Obstacles,
        from: Point,
        to: Point,
        home: &(Vec<usize>, Vec<usize>),
    ) -> bool {
        if barriers.crosses_dsq_line(from, to) {
            return false;
        }
        let steps = (from.distance(to) / 0.25).ceil().max(1.0) as usize;
        (1..=steps).all(|s| {
            let at = self.areas_at(from.lerp(to, s as f64 / steps as f64));
            at.0.iter().all(|i| home.0.contains(i)) && at.1.iter().all(|i| home.1.contains(i))
        })
    }
}

fn push_once(v: &mut Vec<Cause>, c: Cause) {
    if !v.contains(&c) {
        v.push(c);
    }
}

fn edge_key(a: Point, b: Point) -> [u64; 4] {
    [a.x.to_bits(), a.y.to_bits(), b.x.to_bits(), b.y.to_bits()]
}

fn distance_to_segment(p: Point, a: Point, b: Point) -> f64 {
    let ab = b - a;
    let len2 = ab.x * ab.x + ab.y * ab.y;
    if len2 == 0.0 {
        return p.distance(a);
    }
    let t = (((p.x - a.x) * ab.x + (p.y - a.y) * ab.y) / len2).clamp(0.0, 1.0);
    p.distance(a + ab * t)
}

/// The direction a control description names, such as `(0, -1)` for
/// "11.1S" (south side) or `(1, 1)` for "11.4NE". `None` if the position
/// box doesn't name one.
pub fn side_wanted(description: &[DescriptionBox]) -> Option<Point> {
    let g = description.iter().find(|d| d.column == "G")?;
    let letters = g
        .iof_ref
        .strip_prefix("11.")?
        .trim_start_matches(|c: char| c.is_ascii_digit());
    let (mut x, mut y) = (0.0, 0.0);
    for c in letters.chars() {
        match c {
            'N' => y += 1.0,
            'S' => y -= 1.0,
            'E' => x += 1.0,
            'W' => x -= 1.0,
            _ => return None,
        }
    }
    (x != 0.0 || y != 0.0).then(|| Point::new(x, y))
}

/// Finds the flag spot for every punchable control of an event, indexed
/// like [`Event::controls`]. Start, finish and the other controls with no
/// punch unit stay where the file has them. `k` is ground metres per paper
/// mm.
pub fn place_controls(event: &Event, k: f64, obstacles: &Obstacles) -> Vec<Placement> {
    let placer = Placer::new(obstacles, PlaceConfig::default());
    event
        .controls
        .iter()
        .map(|c| {
            let p = c.position * k;
            if matches!(c.kind, ControlKind::Normal | ControlKind::MapExchange) {
                placer.place(p, side_wanted(&c.description))
            } else {
                Placement::unmoved(p)
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collision::Circle;

    fn p(x: f64, y: f64) -> Point {
        Point::new(x, y)
    }

    fn square(x0: f64, y0: f64, x1: f64, y1: f64) -> Area {
        let ring = vec![p(x0, y0), p(x1, y0), p(x1, y1), p(x0, y1)];
        let mut bounds = Rect::empty();
        for q in &ring {
            bounds.include(*q);
        }
        Area {
            rings: vec![ring],
            bounds,
        }
    }

    fn wall(a: Point, b: Point, half_width: f64) -> Wall {
        Wall { a, b, half_width }
    }

    /// The edges of a square as lines, like the outline of a bed.
    fn outline(a: &Area) -> Vec<Wall> {
        let r = &a.rings[0];
        (0..4)
            .map(|i| wall(r[i], r[(i + 1) % 4], 0.0))
            .collect::<Vec<_>>()
    }

    fn place(obs: &Obstacles, at: Point, side: Option<Point>) -> Placement {
        Placer::new(obs, PlaceConfig::default()).place(at, side)
    }

    fn only_areas(dsq: Vec<Area>) -> Obstacles {
        Obstacles::new(Vec::new(), Vec::new(), Vec::new(), Vec::new(), dsq)
    }

    #[test]
    fn a_flag_in_the_clear_stays() {
        let obs = only_areas(vec![square(0.0, 0.0, 10.0, 10.0)]);
        let got = place(&obs, p(20.0, 5.0), None);
        assert_eq!(got.position, p(20.0, 5.0));
        assert!(got.causes.is_empty() && !got.moved() && !got.stuck);
        assert_eq!(got.describe("31"), None);
    }

    #[test]
    fn a_flag_in_olive_green_goes_to_the_nearest_edge_plus_the_margin() {
        let obs = only_areas(vec![square(0.0, 0.0, 10.0, 10.0)]);
        let got = place(&obs, p(2.0, 5.0), None);
        assert_eq!(got.causes, [Cause::OutOfBounds]);
        let q = got.position;
        assert!(!obs.in_dsq_area(q));
        assert!(q.x <= -0.6 && q.x > -0.7, "{q:?}");
        assert!((q.y - 5.0).abs() < 0.2, "{q:?}");
        let said = got.describe("31").unwrap();
        assert!(
            said.starts_with("control 31 moved 2.6 m out of out-of-bounds"),
            "{said}"
        );
    }

    #[test]
    fn a_flag_hugging_the_edge_is_given_the_margin() {
        let obs = only_areas(vec![square(0.0, 0.0, 10.0, 10.0)]);
        let got = place(&obs, p(10.2, 5.0), None);
        assert_eq!(got.causes, [Cause::NearOutOfBounds]);
        assert!(got.position.x >= 10.6 && got.position.x < 10.7);
        // Far enough is left alone.
        assert!(!place(&obs, p(10.7, 5.0), None).moved());
    }

    #[test]
    fn a_flag_in_a_tree_steps_out_on_the_named_side() {
        let tree = Circle {
            centre: p(0.0, 0.0),
            radius: 0.4,
        };
        let obs = Obstacles::new(Vec::new(), Vec::new(), vec![tree], Vec::new(), Vec::new());
        let any = place(&obs, p(0.05, 0.0), None);
        assert_eq!(any.causes, [Cause::Tree]);
        assert!(any.distance_m() > 0.3 && any.distance_m() < 0.6);
        assert!(!obs.is_blocked(any.position, 0.0));

        let south = place(&obs, p(0.05, 0.0), Some(p(0.0, -1.0)));
        assert!(south.position.y < -0.35, "{:?}", south.position);
        assert!(south.position.x.abs() < 0.2, "{:?}", south.position);
        let north_east = place(&obs, p(0.05, 0.0), Some(p(1.0, 1.0)));
        assert!(north_east.position.x > 0.2 && north_east.position.y > 0.2);
        // Never a long way from the nearest spot.
        assert!(south.distance_m() < any.distance_m() + 0.3);
    }

    #[test]
    fn a_flag_does_not_cross_an_uncrossable_line_to_get_out() {
        let bed = square(0.0, 0.0, 10.0, 10.0);
        // Out the east side is the shortest way, but a line runs just past
        // where the flag would stand.
        let line = wall(p(10.3, -20.0), p(10.3, 20.0), 0.0);
        let obs = Obstacles::new(Vec::new(), Vec::new(), Vec::new(), vec![line], vec![bed]);
        let got = place(&obs, p(9.5, 5.0), None);
        let q = got.position;
        assert!(!obs.in_dsq_area(q));
        assert!(!obs.crosses_dsq_line(p(9.5, 5.0), q), "{q:?}");
        assert!(q.x < 10.3 && q.y > 10.5, "{q:?}");
    }

    #[test]
    fn a_beds_own_outline_is_not_in_the_way() {
        let bed = square(0.0, 0.0, 10.0, 10.0);
        let lines = outline(&bed);
        let obs = Obstacles::new(Vec::new(), Vec::new(), Vec::new(), lines, vec![bed]);
        let got = place(&obs, p(2.0, 5.0), None);
        assert!(!got.stuck && got.moved());
        assert!(got.position.x <= -0.6);
    }

    #[test]
    fn a_flag_stays_on_its_side_of_a_wall() {
        // A 1 m strip of ground between a bed and an impassable wall.
        let bed = square(0.0, 0.0, 10.0, 10.0);
        let wall_line = wall(p(11.0, -20.0), p(11.0, 20.0), 0.1);
        let obs = Obstacles::new(
            Vec::new(),
            vec![wall_line],
            Vec::new(),
            Vec::new(),
            vec![bed],
        );
        let got = place(&obs, p(9.0, 5.0), None);
        let q = got.position;
        assert!(q.x > 10.5 && q.x < 10.8, "{q:?}");
        assert!(!got.stuck);
    }

    #[test]
    fn a_flag_on_a_wall_steps_off_it() {
        let wall_line = wall(p(0.0, -20.0), p(0.0, 20.0), 0.2);
        let obs = Obstacles::new(
            Vec::new(),
            vec![wall_line],
            Vec::new(),
            Vec::new(),
            Vec::new(),
        );
        let got = place(&obs, p(0.05, 3.0), None);
        assert_eq!(got.causes, [Cause::Wall]);
        assert!(got.position.x.abs() > 0.24 && got.position.x.abs() < 0.4);
        assert!(!got.stuck);
    }

    #[test]
    fn a_flag_deep_in_a_building_is_reported_not_flung_away() {
        let building = square(-100.0, -100.0, 100.0, 100.0);
        let obs = Obstacles::new(
            vec![building],
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
        );
        let got = place(&obs, p(0.0, 0.0), None);
        assert!(got.stuck && !got.moved());
        assert_eq!(got.causes, [Cause::Building]);
        let said = got.describe("40").unwrap();
        assert!(said.contains("left in place"), "{said}");
    }

    #[test]
    fn a_flag_with_no_room_beside_it_is_reported() {
        // A tiny walled pen: the flag is free, but nobody can stand by it.
        let pen: Vec<Wall> = [
            (p(-0.2, -0.2), p(0.2, -0.2)),
            (p(0.2, -0.2), p(0.2, 0.2)),
            (p(0.2, 0.2), p(-0.2, 0.2)),
            (p(-0.2, 0.2), p(-0.2, -0.2)),
        ]
        .iter()
        .map(|&(a, b)| wall(a, b, 0.0))
        .collect();
        let obs = Obstacles::new(Vec::new(), pen, Vec::new(), Vec::new(), Vec::new());
        let placer = Placer::new(&obs, PlaceConfig::default());
        assert_eq!(placer.problems(p(0.0, 0.0)), [Cause::NoRoom]);
        // The walls can't be crossed, so there is nowhere to go.
        assert!(placer.place(p(0.0, 0.0), None).stuck);
        // Outside the pen is fine.
        assert!(placer.problems(p(3.0, 0.0)).is_empty());
    }

    #[test]
    fn the_description_names_a_side() {
        let g = |r: &str| {
            vec![DescriptionBox {
                column: "G".into(),
                iof_ref: r.into(),
            }]
        };
        assert_eq!(side_wanted(&g("11.1S")), Some(p(0.0, -1.0)));
        assert_eq!(side_wanted(&g("11.4NE")), Some(p(1.0, 1.0)));
        assert_eq!(side_wanted(&g("11.2SW")), Some(p(-1.0, -1.0)));
        assert_eq!(side_wanted(&g("11.15")), None);
        assert_eq!(side_wanted(&g("11.13")), None);
        assert_eq!(side_wanted(&[]), None);
    }

    #[test]
    fn event_limits_become_dsq_shapes() {
        let event = Event {
            boundaries: vec![vec![p(0.0, 0.0), p(0.0, 10.0)]],
            out_of_bounds: vec![vec![p(5.0, 5.0), p(10.0, 5.0), p(10.0, 10.0)]],
            ..Event::default()
        };
        let obs = with_event_limits(only_areas(Vec::new()), &event, 2.0);
        assert!(obs.crosses_dsq_line(p(-1.0, 10.0), p(1.0, 10.0)));
        assert!(obs.in_dsq_area(p(18.0, 12.0)));
        assert!(!obs.in_dsq_area(p(2.0, 2.0)));
    }

    #[test]
    fn only_punchable_controls_are_placed() {
        use contour_map::course::Control;
        let ctl = |kind, x: f64| Control {
            id: x as u32,
            kind,
            code: None,
            position: p(x, 5.0),
            description: Vec::new(),
        };
        let event = Event {
            controls: vec![
                ctl(ControlKind::Start, 2.0),
                ctl(ControlKind::Normal, 2.5),
                ctl(ControlKind::Finish, 3.0),
            ],
            ..Event::default()
        };
        let obs = only_areas(vec![square(0.0, 0.0, 10.0, 10.0)]);
        let got = place_controls(&event, 1.0, &obs);
        // The start sits in the area, as on the sprint test map, and stays.
        assert!(!got[0].moved() && !got[2].moved());
        assert!(got[1].moved() && !obs.in_dsq_area(got[1].position));
    }
}
