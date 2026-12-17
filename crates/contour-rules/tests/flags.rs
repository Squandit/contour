//! Every control flag of every course on the sprint test map: is there one, where
//! does it stand, and can it be punched without a DSQ?
//!
//! Run with `--nocapture` to see the table.

use std::collections::BTreeMap;
use std::path::PathBuf;

use contour_map::{ControlKind, Event, Map, MapStandard, Point};
use contour_rules::{
    BehaviourTable, CourseFlag, Race, RaceError, RaceEvent, RaceResult, course_flags, effect_of,
};
use contour_terrain::{
    Grid, MapSettings, Obstacles, PlaceConfig, Placement, Placer, obstacles, place_controls,
    with_event_limits,
};

struct Sprint {
    event: Event,
    k: f64,
    heights: Grid<f32>,
    obstacles: Obstacles,
    placements: Vec<Placement>,
    positions: Vec<Point>,
}

fn sprint() -> Sprint {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../maps/local-sprint");
    let map: Map = contour_formats::read_map(dir.join("map.ocd")).unwrap();
    let event = contour_formats::read_event(dir.join("courses.ppen")).unwrap();
    let k = map.metres_per_mm();
    let settings = MapSettings::load_for(&dir.join("map.ocd")).unwrap();
    let heights = contour_terrain::build(&map, &settings.contours, None).heights;
    let table = BehaviourTable::new(&map, MapStandard::Issprom2019, &BTreeMap::new()).unwrap();
    let effect = |id| table.get(id).map(effect_of);
    let obstacles = with_event_limits(obstacles(&map, &effect), &event, k);
    let placements = place_controls(&event, k, &obstacles);
    let positions = placements.iter().map(|p| p.position).collect();
    Sprint {
        event,
        k,
        heights,
        obstacles,
        placements,
        positions,
    }
}

impl Sprint {
    fn flags(&self, course: usize) -> Vec<CourseFlag> {
        course_flags(&self.event, course, self.k, &self.positions)
    }
}

/// Entries in each course's control list, flags among them (the course
/// file has 21 + 15 + 23 + 40 course controls in all, none unused).
const COURSES: [(&str, usize, usize); 5] = [
    // name, entries (map issue, start, controls, finish), flags
    ("LONG", 21, 18),
    ("SHORT", 15, 12),
    ("EASY", 23, 20),
    ("ALL", 40, 39),
    ("BLANK", 0, 0),
];

/// Your own sprint map isn't in the repo (it isn't ours to share). Put it in
/// `maps/local-sprint/` to run the tests that need it; without it they skip.
fn no_sprint_map() -> bool {
    let missing = !PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../maps/local-sprint/map.ocd")
        .exists();
    if missing {
        eprintln!("skipped: needs maps/local-sprint/map.ocd");
    }
    missing
}

#[test]
fn every_course_control_has_a_flag() {
    if no_sprint_map() {
        return;
    }
    let p = sprint();
    assert_eq!(p.event.courses.len(), COURSES.len());
    for (ci, (name, entries, expected)) in COURSES.iter().enumerate() {
        let course = &p.event.courses[ci];
        assert_eq!(course.name, *name);
        assert_eq!(course.controls.len(), *entries, "{name}: course controls");
        let flags = p.flags(ci);
        println!("== {name}: {} flags", flags.len());
        for f in &flags {
            let code = f.code.as_deref().unwrap_or("?");
            let h = p.heights.sample(f.position);
            println!(
                "  {:2}. control {code:>2} flag ({:7.2}, {:7.2}) ground {h:.2} m  circle ({:7.2}, {:7.2}){}",
                f.number,
                f.position.x,
                f.position.y,
                f.original.x,
                f.original.y,
                match p.placements[f.control].describe(code) {
                    Some(s) => format!("  <- {s}"),
                    None => String::new(),
                }
            );
        }
        // One flag for every control with a punch unit, numbered in order.
        let punchable = course
            .controls
            .iter()
            .filter(|cc| {
                matches!(
                    p.event.controls[cc.control].kind,
                    ControlKind::Normal | ControlKind::MapExchange
                )
            })
            .count();
        assert_eq!(punchable, *expected, "{name}: controls in the file");
        assert_eq!(flags.len(), *expected, "{name}: flags");
        for (i, f) in flags.iter().enumerate() {
            assert_eq!(f.number, i + 1, "{name}: numbering");
            assert!(f.code.is_some(), "{name} {}: no code", f.number);
            assert!(f.position.x.is_finite() && f.position.y.is_finite());
            // On the height grid, where the ground has a sensible height.
            let b = &p.heights;
            assert!(
                b.cell_at(f.position).is_some(),
                "{name} {}: off the map",
                f.number
            );
            let (lo, hi) = b.min_max();
            let h = b.sample(f.position);
            assert!(
                h.is_finite() && h >= lo && h <= hi,
                "{name} {}: height",
                f.number
            );
        }
    }
}

#[test]
fn long_control_5_is_not_in_the_garden_bed_any_more() {
    if no_sprint_map() {
        return;
    }
    let p = sprint();
    let long = p.flags(0);
    let five = &long[4];
    assert_eq!(five.code.as_deref(), Some("58"));
    // The circle is inside olive green: the flag was buried in a raised
    // bed, and walking up to it was a DSQ.
    assert!(p.obstacles.in_dsq_area(five.original));
    assert!(!p.obstacles.in_dsq_area(five.position));
    let moved = five.original.distance(five.position);
    assert!(moved > 0.5 && moved < 2.0, "moved {moved:.2} m");
}

#[test]
fn flags_are_clear_of_trees_and_out_of_bounds() {
    if no_sprint_map() {
        return;
    }
    let p = sprint();
    let placer = Placer::new(&p.obstacles, PlaceConfig::default());
    let mut moved = 0;
    for ci in 0..p.event.courses.len() {
        for f in p.flags(ci) {
            let name = f.code.as_deref().unwrap();
            assert_eq!(
                placer.problems(f.position),
                [],
                "control {name} is still in the way at {:?}",
                f.position
            );
            assert!(!p.obstacles.in_dsq_area(f.position), "control {name}");
            assert!(!p.obstacles.is_blocked(f.position, 0.05), "control {name}");
            let placement = &p.placements[f.control];
            assert!(!placement.stuck, "control {name} could not be placed");
            assert!(
                placement.distance_m() < 3.0,
                "control {name} moved {:.1} m",
                placement.distance_m()
            );
            if placement.moved() {
                moved += 1;
            }
        }
    }
    assert!(
        moved > 0,
        "nothing needed moving, but the sprint map has controls on trees"
    );
}

/// Runs straight from flag to flag on every course that has a start and a
/// finish: a clean run, punching the moved flags where they stand.
#[test]
fn runner_punches_the_flags_where_they_stand() {
    if no_sprint_map() {
        return;
    }
    let p = sprint();
    let mut ran = 0;
    for (ci, course) in p.event.courses.iter().enumerate() {
        let mut race = match Race::new(&p.event, ci, p.k) {
            Ok(race) => race.with_control_positions(&p.positions),
            Err(RaceError::NoStart(_) | RaceError::NoFinish(_)) => continue,
            Err(e) => panic!("course {}: {e}", course.name),
        };
        let mut route = Vec::new();
        for cc in &course.controls {
            let c = &p.event.controls[cc.control];
            if c.kind != ControlKind::MapIssue {
                route.push(p.positions[cc.control]);
            }
        }
        let mut t = 0.0;
        let mut result = None;
        for leg in route.windows(2) {
            let steps = (leg[0].distance(leg[1]) / 0.3).ceil().max(1.0) as usize;
            for s in 0..=steps {
                t += 0.1;
                let at = leg[0].lerp(leg[1], s as f64 / steps as f64);
                for e in race.update(t, at) {
                    if let RaceEvent::Finished { result: r, .. } = e {
                        result.get_or_insert(r);
                    }
                }
            }
        }
        assert_eq!(result, Some(RaceResult::Ok), "course {}", course.name);
        ran += 1;
    }
    assert_eq!(ran, 3, "LONG, SHORT and EASY have a start and a finish");
}
