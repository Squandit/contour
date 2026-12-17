//! Runs the rules against the real test maps in `maps/`.

use std::collections::BTreeMap;
use std::path::PathBuf;

use contour_map::{ControlKind, MapStandard, Point, SymbolCode};
use contour_rules::{BehaviourTable, Passability, Race, RaceError, RaceEvent, RaceResult};

fn maps_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../maps")
}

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
fn sprint_map_behaviours() {
    if no_sprint_map() {
        return;
    }
    let map = contour_formats::read_map(maps_dir().join("local-sprint/map.ocd")).unwrap();
    let table = BehaviourTable::new(&map, MapStandard::Issprom2019, &BTreeMap::new()).unwrap();
    let get = |major, minor| {
        let id = map.find_symbol(SymbolCode::new(major, minor)).unwrap();
        table.get(id).copied()
    };
    assert_eq!(get(521, 0).unwrap().passable, Passability::Blocked);
    assert!(get(520, 1).unwrap().dsq);
    assert!(get(709, 4).unwrap().dsq);
    assert_eq!(get(541, 0).unwrap().passable, Passability::Blocked);
    assert_eq!(get(544, 0).unwrap().passable, Passability::Blocked);
    assert_eq!(get(501, 201).unwrap().speed, 1.0);
    assert!(matches!(
        get(513, 100).unwrap().passable,
        Passability::ClimbOver { .. }
    ));
    // Contours, text and hidden symbols do nothing.
    assert!(get(101, 0).is_none());
    assert!(get(900, 0).is_none());
    assert!(get(714, 1).is_none());
}

/// Runs straight from control to control on every course: a clean run
/// every time.
#[test]
fn sprint_map_courses_run_clean() {
    if no_sprint_map() {
        return;
    }
    let map = contour_formats::read_map(maps_dir().join("local-sprint/map.ocd")).unwrap();
    let event = contour_formats::read_event(maps_dir().join("local-sprint/courses.ppen")).unwrap();
    let mut skipped = 0;
    for (ci, course) in event.courses.iter().enumerate() {
        let mut race = match Race::new(&event, ci, map.metres_per_mm()) {
            Ok(race) => race,
            // The "all controls" course has no start or finish to run.
            Err(RaceError::NoStart(_) | RaceError::NoFinish(_)) => {
                skipped += 1;
                continue;
            }
            Err(e) => panic!("course {}: {e}", course.name),
        };
        let route: Vec<Point> = course
            .controls
            .iter()
            .filter(|cc| event.controls[cc.control].kind != ControlKind::MapIssue)
            .map(|cc| map.to_ground(event.controls[cc.control].position))
            .collect();
        let mut t = 0.0;
        let mut finished = None;
        for leg in route.windows(2) {
            let steps = (leg[0].distance(leg[1]) / 0.3).ceil().max(1.0) as usize;
            for s in 0..=steps {
                t += 0.1;
                let p = leg[0].lerp(leg[1], s as f64 / steps as f64);
                for e in race.update(t, p) {
                    if let RaceEvent::Finished { result, .. } = e {
                        finished.get_or_insert(result);
                    }
                }
            }
        }
        assert_eq!(finished, Some(RaceResult::Ok), "course {}", course.name);
        assert!(race.splits().len() >= 2);
    }
    assert!(skipped < event.courses.len(), "no course was run");
}
