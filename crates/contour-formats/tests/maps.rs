//! Reads the test maps in `maps/`.

use std::path::PathBuf;

use contour_map::{Geometry, SymbolCode, SymbolKind};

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
fn sprint_map_ocad9() {
    if no_sprint_map() {
        return;
    }
    let map = contour_formats::read_map(maps_dir().join("local-sprint/map.ocd")).unwrap();
    assert_eq!(map.scale, 2000.0);
    assert_eq!(map.symbols.len(), 237);
    assert_eq!(map.objects.len(), 1471);
    assert!(map.colors.len() > 10);

    let building = map.find_symbol(SymbolCode::new(521, 0)).unwrap();
    assert!(matches!(map.symbol(building).kind, SymbolKind::Area(_)));
    assert!(map.symbol(building).name.starts_with("Building"));

    let tree = map.find_symbol(SymbolCode::new(417, 0)).unwrap();
    let trees = map.objects.iter().filter(|o| o.symbol == tree).count();
    assert_eq!(trees, 86);
    assert!(
        map.objects
            .iter()
            .filter(|o| o.symbol == tree)
            .all(|o| matches!(o.geometry, Geometry::Point(_)))
    );

    // A sprint map at 1:2000 is a few hundred metres across.
    let b = map.terrain_bounds();
    let width_m = b.width() * map.metres_per_mm();
    assert!((200.0..1500.0).contains(&width_m), "width {width_m} m");
}

#[test]
fn ocad2geojson_fixtures() {
    let dir = maps_dir().join("fixtures/ocad2geojson");
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let map =
            contour_formats::read_map(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        assert!(!map.objects.is_empty(), "{} has no objects", path.display());
        assert!(!map.colors.is_empty(), "{} has no colours", path.display());
    }
}

#[test]
fn sprint_map_courses() {
    if no_sprint_map() {
        return;
    }
    let ev = contour_formats::read_event(maps_dir().join("local-sprint/courses.ppen")).unwrap();
    assert_eq!(ev.map_scale, Some(2000.0));
    assert_eq!(ev.standard, Some(contour_map::MapStandard::Issprom2019));
    let names: Vec<_> = ev.courses.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["LONG", "SHORT", "EASY", "ALL", "BLANK"]);

    let long = ev.course("LONG").unwrap();
    assert_eq!(long.length, Some(3200.0));
    use contour_map::ControlKind;
    let kinds: Vec<_> = long
        .controls
        .iter()
        .map(|cc| ev.controls[cc.control].kind)
        .collect();
    assert_eq!(kinds.first(), Some(&ControlKind::MapIssue));
    assert_eq!(kinds[1], ControlKind::Start);
    assert_eq!(kinds.last(), Some(&ControlKind::Finish));
    assert!(long.controls.iter().any(|cc| cc.map_exchange));
    assert_eq!(ev.boundaries.len(), 4);
}

/// Nothing in the course file is dropped on the way in: every control is
/// read, and every course control is on exactly one course's list.
#[test]
fn sprint_map_courses_lose_nothing() {
    if no_sprint_map() {
        return;
    }
    let path = maps_dir().join("local-sprint/courses.ppen");
    let text = std::fs::read_to_string(&path).unwrap();
    let ev = contour_formats::read_event(&path).unwrap();
    assert_eq!(ev.controls.len(), text.matches("<control ").count());
    let listed: usize = ev.courses.iter().map(|c| c.controls.len()).sum();
    assert_eq!(listed, text.matches("<course-control ").count());
    let sizes: Vec<_> = ev.courses.iter().map(|c| c.controls.len()).collect();
    assert_eq!(sizes, [21, 15, 23, 40, 0]);
    // Control 5 on the Long course is code 58, the one in olive green.
    let long = ev.course("LONG").unwrap();
    let code = |i: usize| ev.controls[long.controls[i].control].code.as_deref();
    assert_eq!(code(6), Some("58"));
}

#[test]
fn puit_de_laven_courses() {
    let ev = contour_formats::read_event(maps_dir().join("puit-de-laven/courses.ppen")).unwrap();
    assert_eq!(ev.map_scale, Some(10000.0));
    assert!(!ev.courses.is_empty());
    assert!(ev.courses.iter().all(|c| c.controls.len() >= 2));
}

#[test]
fn sprint_map_course_overprint_detection() {
    if no_sprint_map() {
        return;
    }
    let map = contour_formats::read_map(maps_dir().join("local-sprint/map.ocd")).unwrap();
    let overprint = |major, minor| {
        map.is_course_overprint(map.find_symbol(SymbolCode::new(major, minor)).unwrap())
    };
    // The club uses 705.1 for play equipment, which must stay on the map.
    assert!(!overprint(705, 1));
    assert!(overprint(703, 1));
}

#[test]
fn sprint_map_iof_xml_matches_purple_pen() {
    if no_sprint_map() {
        return;
    }
    use contour_map::ControlKind;
    let iof = contour_formats::read_event(maps_dir().join("local-sprint/courses.xml")).unwrap();
    let ppen = contour_formats::read_event(maps_dir().join("local-sprint/courses.ppen")).unwrap();
    assert_eq!(iof.map_scale, Some(2000.0));

    // Same courses, same controls in the same places (the XML rounds to 0.01 mm).
    for name in ["LONG", "SHORT", "EASY"] {
        let a = iof.course(name).unwrap();
        let b = ppen.course(name).unwrap();
        let run = |ev: &contour_map::Event, c: &contour_map::Course| -> Vec<contour_map::Point> {
            c.controls
                .iter()
                .map(|cc| &ev.controls[cc.control])
                .filter(|c| c.kind != ControlKind::MapIssue)
                .map(|c| c.position)
                .collect()
        };
        let (pa, pb) = (run(&iof, a), run(&ppen, b));
        assert_eq!(pa.len(), pb.len(), "{name}");
        for (x, y) in pa.iter().zip(&pb) {
            assert!(x.distance(*y) < 0.01, "{name}: {x:?} vs {y:?}");
        }
        // Purple Pen only stores a length when the setter typed one in.
        if let Some(len) = b.length {
            assert_eq!(a.length, Some(len), "{name}");
        }
    }
}

#[test]
fn description_warnings_on_the_real_events_are_few_and_make_sense() {
    if no_sprint_map() {
        return;
    }
    use contour_map::check::{FeatureIndex, description_warnings};
    for (dir, standard) in [
        ("local-sprint", contour_map::MapStandard::Issprom2019),
        ("puit-de-laven", contour_map::MapStandard::Isom2017),
    ]
    .into_iter()
    .filter(|(dir, _)| maps_dir().join(dir).join("map.ocd").exists())
    {
        let map = contour_formats::read_map(maps_dir().join(dir).join("map.ocd")).unwrap();
        let ev = contour_formats::read_event(maps_dir().join(dir).join("courses.ppen")).unwrap();
        let index = FeatureIndex::new(&map, standard);
        let warnings = description_warnings(&map, &index, &ev, standard, None);
        let described = (0..ev.controls.len())
            .filter(|&i| ev.description_box(i, "D").is_some())
            .count();
        for w in &warnings {
            assert!(w.control < ev.controls.len());
            assert!(ev.description_box(w.control, "D") == Some(w.iof_ref.as_str()));
            println!("{dir}: {}", w.message);
        }
        println!(
            "{dir}: {} warnings for {described} described controls",
            warnings.len()
        );
        // A real, checked event mostly agrees with its own map.
        assert!(warnings.len() * 2 <= described, "{dir}");
    }
}
