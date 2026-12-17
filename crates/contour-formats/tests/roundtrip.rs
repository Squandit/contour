//! Writing courses and reading them back, on the owner's real events.

use std::path::PathBuf;

use contour_formats::{iof, ppen, read_event};
use contour_map::{ControlKind, Event, Point};

fn maps_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../maps")
}

/// The event without the Purple Pen details it carries along.
fn modelled(ev: &Event) -> Event {
    Event {
        extras: Default::default(),
        ..ev.clone()
    }
}

const EVENTS: [&str; 2] = ["local-sprint/courses.ppen", "puit-de-laven/courses.ppen"];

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
fn purple_pen_files_survive_read_write_read() {
    for file in EVENTS.into_iter().filter(|f| maps_dir().join(f).exists()) {
        let first = read_event(maps_dir().join(file)).unwrap();
        assert!(!first.courses.is_empty(), "{file}");
        let text = ppen::write(&first, "map.ocd");
        let second = ppen::read(&text).unwrap();
        assert_eq!(modelled(&first), modelled(&second), "{file}");
        // Writing the copy gives the same file: nothing drifts.
        assert_eq!(text, ppen::write(&second, "map.ocd"), "{file}");
    }
}

/// A file reduced to what it means: ids that only link things together are
/// replaced by what they point at, numbers are compared as numbers, and
/// objects that Purple Pen writes in no particular order are sorted.
mod canon {
    use std::collections::HashMap;

    use roxmltree::{Document, Node};

    fn value(v: &str) -> String {
        match v.parse::<f64>() {
            Ok(n) => format!("{n}"),
            Err(_) => v.to_string(),
        }
    }

    struct Links {
        courses: HashMap<String, String>,
        course_controls: HashMap<String, String>,
    }

    fn element(n: Node, links: &Links, skip: &[&str]) -> String {
        let mut attrs: Vec<String> = n
            .attributes()
            .filter(|a| !skip.contains(&a.name()))
            .map(|a| {
                let v = match (n.tag_name().name(), a.name()) {
                    (_, "course-control") => links
                        .course_controls
                        .get(a.value())
                        .cloned()
                        .unwrap_or_else(|| format!("dangling {}", a.value())),
                    ("course", "course") => links
                        .courses
                        .get(a.value())
                        .cloned()
                        .unwrap_or_else(|| "all controls".into()),
                    _ => value(a.value()),
                };
                format!("{}={v}", a.name())
            })
            .collect();
        attrs.sort();
        let kids: Vec<String> = n
            .children()
            .filter(Node::is_element)
            .map(|c| element(c, links, &[]))
            .collect();
        let text = if kids.is_empty() {
            let t: String = n.children().filter_map(|c| c.text()).collect();
            value(t.trim())
        } else {
            String::new()
        };
        format!(
            "<{} {}>{text}{}</>",
            n.tag_name().name(),
            attrs.join(" "),
            kids.join("")
        )
    }

    pub fn of(xml: &str) -> Vec<String> {
        let doc = Document::parse(xml).unwrap();
        let root = doc.root_element();
        let kids = |name: &'static str| {
            root.children()
                .filter(move |n| n.is_element() && n.tag_name().name() == name)
        };
        let name_of = |c: Node| {
            c.children()
                .find(|n| n.has_tag_name("name"))
                .and_then(|n| n.text())
                .unwrap_or_default()
                .to_string()
        };
        let mut links = Links {
            courses: HashMap::new(),
            course_controls: HashMap::new(),
        };
        let by_id: HashMap<String, Node> = kids("course-control")
            .map(|n| (n.attribute("id").unwrap().to_string(), n))
            .collect();
        let mut order: Vec<(i64, String)> = Vec::new();
        for c in kids("course") {
            let name = name_of(c);
            links
                .courses
                .insert(c.attribute("id").unwrap().to_string(), name.clone());
            order.push((c.attribute("order").unwrap().parse().unwrap(), name.clone()));
            let mut next = c
                .children()
                .find(|n| n.has_tag_name("first"))
                .map(|f| f.attribute("course-control").unwrap().to_string());
            let mut place = 0;
            while let Some(id) = next {
                links
                    .course_controls
                    .insert(id.clone(), format!("{name} #{place}"));
                place += 1;
                next = by_id[&id]
                    .children()
                    .find(|n| n.has_tag_name("next"))
                    .map(|n| n.attribute("course-control").unwrap().to_string());
            }
        }
        order.sort();
        let mut out = vec![format!(
            "course order {:?}",
            order.iter().map(|o| &o.1).collect::<Vec<_>>()
        )];
        out.push(format!("root {}", root.tag_name().name()));
        let mut objects: Vec<String> = Vec::new();
        for n in root.children().filter(Node::is_element) {
            let skip: &[&str] = match n.tag_name().name() {
                "course" => &["id", "order"],
                "course-control" | "leg" | "special-object" => &["id"],
                _ => &[],
            };
            let mut text = element(n, &links, skip);
            if n.tag_name().name() == "course-control" {
                let own = links
                    .course_controls
                    .get(n.attribute("id").unwrap())
                    .cloned()
                    .unwrap_or_else(|| "unused".into());
                text = format!("{own} {text}");
            }
            objects.push(text);
        }
        objects.sort();
        out.extend(objects);
        out
    }
}

/// Reading a Purple Pen file and writing it again changes nothing that
/// means anything: control gaps, punch cards, description placement,
/// custom symbol text, `|` breaks in the title and the rest all come back.
#[test]
fn purple_pen_files_come_back_whole() {
    for file in EVENTS.into_iter().filter(|f| maps_dir().join(f).exists()) {
        let text = std::fs::read_to_string(maps_dir().join(file)).unwrap();
        let ev = ppen::read(&text).unwrap();
        let map = ev
            .extras
            .event
            .as_ref()
            .and_then(|e| e.child("map"))
            .map(|m| m.text.clone())
            .unwrap();
        let written = ppen::write(&ev, &map);
        let (before, after) = (canon::of(&text), canon::of(&written));
        assert_eq!(before.len(), after.len(), "{file}");
        for (a, b) in before.iter().zip(&after) {
            assert_eq!(a, b, "{file}");
        }
    }
}

#[test]
fn the_extras_are_really_there() {
    if no_sprint_map() {
        return;
    }
    let text = std::fs::read_to_string(maps_dir().join("local-sprint/courses.ppen")).unwrap();
    let ev = ppen::read(&text).unwrap();
    let out = ppen::write(&ev, "elsewhere.ocd");
    for needle in [
        "<circle-gaps scale=\"2000\">114.73571:154.078537</circle-gaps>",
        "<punch-card ",
        "kind=\"descriptions\"",
        "<custom-symbol-text iof-2004-ref=\"6.2\"",
        "Fire Hydrant",
        "<title>",
        "<gap start=\"49.55591\"",
    ] {
        assert!(out.contains(needle), "{needle}");
    }
    // Moved to another map file, the old absolute path goes.
    assert!(!out.contains("absolute-path"));
    // A two-line title ("event|date") reads as two lines and joins with a space.
    let lines = ev.title_lines();
    assert_eq!(lines.len(), 2);
    assert_eq!(ev.title, lines.join(" "));
}

#[test]
fn the_round_trip_keeps_what_the_setter_cares_about() {
    if no_sprint_map() {
        return;
    }
    let ev = read_event(maps_dir().join("local-sprint/courses.ppen")).unwrap();
    let back = ppen::read(&ppen::write(&ev, "map.ocd")).unwrap();
    // Leg bends, boundaries, descriptions, map exchanges and print areas are
    // all in the Event, so equality covers them; check they are really there.
    assert!(!back.legs.is_empty());
    assert!(!back.boundaries.is_empty());
    assert!(back.controls.iter().any(|c| !c.description.is_empty()));
    assert!(back.courses.iter().any(|c| c.print_area.is_some()));
    assert!(
        back.courses
            .iter()
            .any(|c| c.controls.iter().any(|cc| cc.map_exchange))
    );
    assert!(
        back.courses
            .iter()
            .any(|c| c.controls.iter().any(|cc| cc.number_offset.is_some()))
    );
}

/// The run of a course as (kind, position, code), map issue points left
/// out: what IOF XML can carry.
fn run(ev: &Event, course: usize) -> Vec<(ControlKind, Point, Option<String>)> {
    ev.courses[course]
        .controls
        .iter()
        .map(|cc| &ev.controls[cc.control])
        .filter(|c| c.kind != ControlKind::MapIssue)
        .map(|c| {
            // IOF has no map exchange control; it comes back as a plain one.
            let kind = if c.kind == ControlKind::MapExchange {
                ControlKind::Normal
            } else {
                c.kind
            };
            (kind, c.position, c.code.clone())
        })
        .collect()
}

#[test]
fn iof_xml_export_reads_back() {
    for file in EVENTS.into_iter().filter(|f| maps_dir().join(f).exists()) {
        let ev = read_event(maps_dir().join(file)).unwrap();
        let xml = iof::write(&ev);
        let back = iof::read(&xml).unwrap();
        assert_eq!(back.title, ev.title.trim(), "{file}");
        assert_eq!(back.map_scale, ev.map_scale, "{file}");
        assert_eq!(back.courses.len(), ev.courses.len(), "{file}");
        for (i, course) in ev.courses.iter().enumerate() {
            let read = &back.courses[i];
            assert_eq!(read.name, course.name.trim(), "{file}");
            assert_eq!(run(&back, i), run(&ev, i), "{file}: {}", course.name);
            // The length is the typed-in one or measured from the legs,
            // rounded to a metre.
            if let Some(length) = ev.course_length_m(i) {
                assert_eq!(read.length, Some(length.round()), "{file}: {}", course.name);
            }
            assert_eq!(read.climb, course.climb.map(f64::round), "{file}");
        }
    }
}

#[test]
fn iof_xml_is_still_what_purple_pen_exports() {
    if no_sprint_map() {
        return;
    }
    // The export reads back like Purple Pen's own export of the same event.
    let ppen_ev = read_event(maps_dir().join("local-sprint/courses.ppen")).unwrap();
    let ours = iof::read(&iof::write(&ppen_ev)).unwrap();
    let theirs = read_event(maps_dir().join("local-sprint/courses.xml")).unwrap();
    for name in ["LONG", "SHORT", "EASY"] {
        let (a, b) = (ours.course(name).unwrap(), theirs.course(name).unwrap());
        let places = |ev: &Event, c: &contour_map::Course| -> Vec<Point> {
            c.controls
                .iter()
                .map(|cc| ev.controls[cc.control].position)
                .collect()
        };
        let (pa, pb) = (places(&ours, a), places(&theirs, b));
        assert_eq!(pa.len(), pb.len(), "{name}");
        for (x, y) in pa.iter().zip(&pb) {
            assert!(x.distance(*y) < 0.01, "{name}");
        }
    }
}

#[test]
fn an_event_made_from_nothing_round_trips() {
    use contour_map::{Editor, MapStandard};
    let mut ed = Editor::new(Event {
        title: "Club <night> & \"friends\"".into(),
        map_scale: Some(10000.0),
        standard: Some(MapStandard::Isom2017),
        ..Event::default()
    });
    ed.edit(|ev| {
        let s = ev.add_control(ControlKind::Start, Point::new(0.0, 0.0));
        let a = ev.add_control(ControlKind::Normal, Point::new(30.5, 40.25));
        let b = ev.add_control(ControlKind::Normal, Point::new(-12.0, 55.0));
        let f = ev.add_control(ControlKind::Finish, Point::new(5.0, 70.0));
        ev.set_description_box(a, "D", Some("5.9"))?;
        ev.set_description_box(a, "G", Some("11.1SE"))?;
        let course = ev.add_course("Red & Blue")?;
        for c in [s, a, b, f] {
            ev.add_to_course(course, c)?;
        }
        ev.add_course("Empty")?;
        Ok(())
    })
    .unwrap();
    let ev = ed.event();
    let back = ppen::read(&ppen::write(ev, "map <1>.ocd")).unwrap();
    assert_eq!(modelled(&back), modelled(ev));
    let xml = iof::read(&iof::write(ev)).unwrap();
    assert_eq!(xml.courses.len(), 2);
    assert_eq!(xml.courses[0].name, "Red & Blue");
    assert_eq!(xml.courses[0].controls.len(), 4);
    assert!(xml.courses[1].controls.is_empty());
    // The length is measured from the legs, to the metre.
    let expected = ev.course_length_m(0).unwrap().round();
    assert_eq!(xml.courses[0].length, Some(expected));
}

#[test]
fn bends_boundaries_and_areas_are_written_as_purple_pen_writes_them() {
    use contour_map::{Editor, Shape};
    let mut ed = Editor::new(Event {
        map_scale: Some(10000.0),
        ..Event::default()
    });
    ed.edit(|ev| {
        let s = ev.add_control(ControlKind::Start, Point::new(0.0, 0.0));
        let a = ev.add_control(ControlKind::Normal, Point::new(30.0, 0.0));
        let f = ev.add_control(ControlKind::Finish, Point::new(30.0, 30.0));
        let course = ev.add_course("A")?;
        for c in [s, a, f] {
            ev.add_to_course(course, c)?;
        }
        ev.add_leg_bend(1, 2, Point::new(40.0, 10.0))?;
        ev.add_boundary(vec![Point::new(1.0, 2.0), Point::new(3.0, 4.0)])?;
        ev.add_out_of_bounds(vec![
            Point::new(5.0, 5.0),
            Point::new(9.0, 5.0),
            Point::new(9.0, 9.0),
        ])?;
        Ok(())
    })
    .unwrap();
    let text = ppen::write(ed.event(), "map.ocd");

    // A leg with its bends, and special objects of the kinds Purple Pen
    // knows, with their corners and the courses they are on.
    let doc = roxmltree::Document::parse(&text).unwrap();
    let root = doc.root_element();
    let leg = root
        .children()
        .find(|n| n.has_tag_name("leg"))
        .expect("a leg");
    assert_eq!(leg.attribute("start-control"), Some("2"));
    assert_eq!(leg.attribute("end-control"), Some("3"));
    let bends: Vec<_> = leg
        .children()
        .find(|n| n.has_tag_name("bends"))
        .unwrap()
        .children()
        .filter(|n| n.has_tag_name("location"))
        .map(|n| (n.attribute("x").unwrap(), n.attribute("y").unwrap()))
        .collect();
    assert_eq!(bends, [("40", "10")]);
    let specials: Vec<_> = root
        .children()
        .filter(|n| n.has_tag_name("special-object"))
        .collect();
    let kinds: Vec<_> = specials.iter().map(|n| n.attribute("kind")).collect();
    assert_eq!(kinds, [Some("boundary"), Some("out-of-bounds")]);
    for (special, corners) in specials.iter().zip([2, 3]) {
        let locations = special
            .children()
            .filter(|n| n.has_tag_name("location"))
            .count();
        assert_eq!(locations, corners);
        let courses = special
            .children()
            .find(|n| n.has_tag_name("courses"))
            .unwrap();
        assert_eq!(courses.attribute("all"), Some("true"));
    }

    // And it reads back as it was.
    let back = ppen::read(&text).unwrap();
    assert_eq!(modelled(&back), modelled(ed.event()));
    assert_eq!(text, ppen::write(&back, "map.ocd"));

    // Shown on one course only, it names that course by its id.
    ed.edit(|ev| ev.show_shape_only_on(Shape::Boundary(0), 0))
        .unwrap();
    let only = ppen::write(ed.event(), "map.ocd");
    assert!(only.contains(r#"<course course="1" />"#), "{only}");
    let back = ppen::read(&only).unwrap();
    assert!(back.shape_shown(Shape::Boundary(0), Some("A")));
    assert!(!back.shape_shown(Shape::Boundary(0), None));
}

#[test]
fn drawing_on_a_real_event_and_taking_it_out_again_changes_nothing() {
    use contour_map::{Editor, Shape};
    for file in EVENTS.into_iter().filter(|f| maps_dir().join(f).exists()) {
        let original = read_event(maps_dir().join(file)).unwrap();
        let mut ed = Editor::new(original.clone());
        let (from, to) = original.course_legs(0)[0];
        let mid = original.controls[from]
            .position
            .lerp(original.controls[to].position, 0.5);
        let p = mid + Point::new(3.0, 3.0);
        let shapes_before = original.shapes().len();
        ed.edit(|ev| {
            ev.add_leg_bend(from, to, p)?;
            ev.add_boundary(vec![Point::new(0.0, 0.0), Point::new(10.0, 10.0)])?;
            Ok(())
        })
        .unwrap();
        let back = ppen::read(&ppen::write(ed.event(), "map.ocd")).unwrap();
        assert!(back.leg_bends(from, to).contains(&p), "{file}");
        assert_eq!(back.shapes().len(), shapes_before + 1, "{file}");
        // Take both out again: the file is as it was.
        ed.edit(|ev| {
            let at = ev.leg_bends(from, to).iter().position(|b| *b == p).unwrap();
            ev.remove_leg_bend(from, to, at)?;
            ev.delete_shape(Shape::Boundary(original.boundaries.len()))
        })
        .unwrap();
        let mut again = ppen::read(&ppen::write(ed.event(), "map.ocd")).unwrap();
        // (Bending a leg makes the courses on it be measured again, so the
        // lengths typed into the file are gone.)
        for (a, b) in again.courses.iter_mut().zip(&original.courses) {
            a.length = b.length;
        }
        assert_eq!(modelled(&again), modelled(&original), "{file}");
    }
}

#[test]
fn a_moved_number_is_stored_as_a_distance_from_the_control() {
    if no_sprint_map() {
        return;
    }
    use contour_map::Editor;
    let original = read_event(maps_dir().join("local-sprint/courses.ppen")).unwrap();
    let mut ed = Editor::new(original.clone());
    // The first numbered control of the first course.
    let place = original.courses[0]
        .controls
        .iter()
        .position(|cc| original.controls[cc.control].kind == ControlKind::Normal)
        .unwrap();
    ed.edit(|ev| ev.set_number_offset(0, place, Some(Point::new(-2.5, 4.25))))
        .unwrap();
    let text = ppen::write(ed.event(), "map.ocd");
    assert!(
        text.contains(r#"<number-location x="-2.5" y="4.25" />"#),
        "Purple Pen reads x and y as the distance from the control"
    );
    let back = ppen::read(&text).unwrap();
    assert_eq!(
        back.courses[0].controls[place].number_offset,
        Some(Point::new(-2.5, 4.25))
    );
    // Putting it back takes the element out again.
    ed.edit(|ev| ev.set_number_offset(0, place, original.courses[0].controls[place].number_offset))
        .unwrap();
    let again = ppen::write(ed.event(), "map.ocd");
    assert_eq!(again, ppen::write(&original, "map.ocd"));
}
