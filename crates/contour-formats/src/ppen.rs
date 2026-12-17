//! Purple Pen event files (.ppen).
//!
//! Plain XML with a `course-scribe-event` root. Positions are paper mm in
//! the map's own coordinate space. Each course points at its first
//! `course-control`, and every course-control points at the next, so a
//! course is a linked list.

use std::collections::{BTreeMap, HashMap, HashSet};

use contour_map::course::{
    Control, ControlKind, Course, CourseControl, DescriptionBox, DescriptionStyle, Event, LegShape,
};
use contour_map::extras::{CourseRef, CourseSet, RawXml, Special, course_key};
use contour_map::geometry::{Point, Rect};
use contour_map::map::MapStandard;
use roxmltree::{Document, Node};

use crate::FormatError;

pub fn read(xml: &str) -> Result<Event, FormatError> {
    let doc = Document::parse(xml)?;
    let root = doc.root_element();
    if root.tag_name().name() != "course-scribe-event" {
        return Err(FormatError::Invalid("not a Purple Pen event file".into()));
    }

    let mut event = Event::default();
    if let Some(ev) = child(root, "event") {
        let mut template = raw(ev);
        let title = template
            .child("title")
            .map(|t| t.text.clone())
            .unwrap_or_default();
        // Purple Pen uses '|' for line breaks in titles. The event keeps the
        // title with spaces; the extras keep the breaks.
        event.title = title.replace('|', " ");
        event.extras.title = Some(title);
        template.remove_children("title");
        event.map_scale = child(ev, "map").and_then(|m| attr_f64(m, "scale"));
        event.print_area = whole_print_area(ev);
        event.standard = child(ev, "standards")
            .and_then(|s| s.attribute("map"))
            .map(standard_of);
        event.extras.event = Some(template);
    }

    let mut control_index = HashMap::new();
    for node in elements(root, "control") {
        let Some(id) = attr_u32(node, "id") else {
            continue;
        };
        let kind = match node.attribute("kind").unwrap_or("normal") {
            "start" => ControlKind::Start,
            "finish" => ControlKind::Finish,
            "map-issue" => ControlKind::MapIssue,
            "crossing-point" => ControlKind::CrossingPoint,
            "map-exchange" => ControlKind::MapExchange,
            _ => ControlKind::Normal,
        };
        let Some(position) = child(node, "location").and_then(location) else {
            continue;
        };
        let description = elements(node, "description")
            .filter_map(|d| {
                Some(DescriptionBox {
                    column: d.attribute("box")?.to_string(),
                    iof_ref: d.attribute("iof-2004-ref")?.to_string(),
                })
            })
            .collect();

        // What is left over: other attributes (crossing point angle...),
        // gaps, punch patterns, extra description text, and any
        // description element that says more than a box and a symbol.
        let mut template = raw(node);
        template.remove_attr("id");
        template.remove_attr("kind");
        template.remove_children("code");
        template.remove_children("location");
        template.children.retain_mut(|c| {
            if c.name != "description" {
                return true;
            }
            c.remove_attr("iof-2004-ref");
            !(c.attrs.len() == 1 && c.attrs[0].0 == "box" && c.text.trim().is_empty())
        });
        keep_if_used(&mut event.extras.controls, id, template);

        control_index.insert(id, event.controls.len());
        event.controls.push(Control {
            id,
            kind,
            code: child(node, "code")
                .and_then(|c| c.text())
                .map(|t| t.trim().to_string()),
            position,
            description,
        });
    }

    let course_controls: HashMap<u32, Node> = elements(root, "course-control")
        .filter_map(|n| Some((attr_u32(n, "id")?, n)))
        .collect();

    let mut courses: Vec<(i64, Course, RawXml)> = Vec::new();
    // Course ids in the file, for the special objects that name them.
    let mut course_names: HashMap<u32, String> = HashMap::new();
    for node in elements(root, "course") {
        let name = child(node, "name")
            .and_then(|n| n.text())
            .unwrap_or_default()
            .to_string();
        if let Some(id) = attr_u32(node, "id") {
            course_names.insert(id, name.clone());
        }
        let options = child(node, "options");
        let mut controls = Vec::new();
        let mut seen = HashSet::new();
        let mut visits: HashMap<u32, usize> = HashMap::new();
        let mut next = child(node, "first").and_then(|f| attr_u32(f, "course-control"));
        while let Some(cc_id) = next {
            if !seen.insert(cc_id) {
                return Err(FormatError::Invalid(format!("course {name} loops")));
            }
            let Some(cc) = course_controls.get(&cc_id) else {
                break;
            };
            let control_id = attr_u32(*cc, "control");
            if let Some(&control) = control_id.and_then(|c| control_index.get(&c)) {
                controls.push(CourseControl {
                    control,
                    map_exchange: cc.attribute("map-exchange") == Some("true"),
                    number_offset: child(*cc, "number-location").and_then(location),
                });
                let control_id = control_id.unwrap_or_default();
                let visit = visits.entry(control_id).or_default();
                let mut template = raw(*cc);
                for attr in [
                    "id",
                    "control",
                    "map-exchange",
                    "variation",
                    "variation-end",
                ] {
                    template.remove_attr(attr);
                }
                for c in ["next", "number-location", "variation"] {
                    template.remove_children(c);
                }
                keep_if_used(
                    &mut event.extras.course_controls,
                    (course_key(&name), control_id, *visit),
                    template,
                );
                *visit += 1;
            }
            next = child(*cc, "next").and_then(|n| attr_u32(n, "course-control"));
        }
        let order = node
            .attribute("order")
            .and_then(|o| o.parse().ok())
            .unwrap_or(i64::MAX);
        let mut template = raw(node);
        template.remove_attr("id");
        template.remove_attr("order");
        courses.push((
            order,
            Course {
                name,
                controls,
                length: options.and_then(|o| attr_f64(o, "course-length")),
                climb: options.and_then(|o| attr_f64(o, "climb")),
                description_style: description_style(
                    options.and_then(|o| o.attribute("description-kind")),
                ),
                print_area: whole_print_area(node),
            },
            template,
        ));
    }
    courses.sort_by_key(|(order, _, _)| *order);
    for (_, course, template) in courses {
        event
            .extras
            .courses
            .insert(course_key(&course.name), template);
        event.courses.push(course);
    }

    for node in elements(root, "leg") {
        let (Some(from), Some(to)) = (
            attr_u32(node, "start-control"),
            attr_u32(node, "end-control"),
        ) else {
            continue;
        };
        let (Some(&from_index), Some(&to_index)) =
            (control_index.get(&from), control_index.get(&to))
        else {
            continue;
        };
        let bends: Vec<Point> = child(node, "bends")
            .map(|b| elements(b, "location").filter_map(location).collect())
            .unwrap_or_default();
        let mut template = raw(node);
        for attr in ["id", "start-control", "end-control"] {
            template.remove_attr(attr);
        }
        template.remove_children("bends");
        keep_if_used(&mut event.extras.legs, (from, to), template);
        if !bends.is_empty() {
            event.legs.push(LegShape {
                from: from_index,
                to: to_index,
                bends,
            });
        }
    }

    for node in elements(root, "special-object") {
        let points: Vec<Point> = elements(node, "location").filter_map(location).collect();
        let courses = course_set(node, &course_names);
        match node.attribute("kind") {
            Some("boundary") if points.len() >= 2 => {
                event.boundaries.push(points);
                event.extras.boundary_courses.push(courses);
            }
            Some("out-of-bounds") if points.len() >= 3 => {
                event.out_of_bounds.push(points);
                event.extras.out_of_bounds_courses.push(courses);
            }
            kind => {
                let mut template = raw(node);
                template.remove_attr("id");
                template.remove_attr("kind");
                template.remove_children("location");
                template.remove_children("courses");
                event.extras.specials.push(Special {
                    kind: kind.unwrap_or_default().to_string(),
                    points,
                    courses,
                    template,
                });
            }
        }
    }

    Ok(event)
}

/// Files `template` under `key` unless there is nothing in it.
fn keep_if_used<K: Ord>(map: &mut BTreeMap<K, RawXml>, key: K, template: RawXml) {
    if !template.attrs.is_empty() || !template.children.is_empty() {
        map.insert(key, template);
    }
}

fn standard_of(map: &str) -> MapStandard {
    if map.starts_with("Spr") {
        MapStandard::Issprom2019
    } else {
        MapStandard::Isom2017
    }
}

fn description_style(kind: Option<&str>) -> DescriptionStyle {
    match kind {
        Some("text") => DescriptionStyle::Text,
        Some("symbols-and-text") => DescriptionStyle::SymbolsAndText,
        _ => DescriptionStyle::Symbols,
    }
}

/// The print area that is for the whole event or course, not one part of a
/// course.
fn whole_print_area(node: Node) -> Option<Rect> {
    elements(node, "print-area")
        .find(|p| p.attribute("part").is_none())
        .and_then(print_area)
}

/// The courses a special object is on, with course ids turned into names.
fn course_set(node: Node, names: &HashMap<u32, String>) -> CourseSet {
    let Some(courses) = child(node, "courses") else {
        return CourseSet::All;
    };
    if courses.attribute("all") == Some("true") {
        return CourseSet::All;
    }
    CourseSet::Only(
        elements(courses, "course")
            .filter_map(|c| {
                let id = attr_u32(c, "course")?;
                let course = if id == 0 {
                    None
                } else {
                    Some(names.get(&id)?.clone())
                };
                Some(CourseRef {
                    course,
                    part: attr_u32(c, "part"),
                })
            })
            .collect(),
    )
}

/// An element and everything in it, as it is in the file.
fn raw(node: Node) -> RawXml {
    let mut out = RawXml::new(node.tag_name().name());
    out.attrs = node
        .attributes()
        .map(|a| (a.name().to_string(), a.value().to_string()))
        .collect();
    out.children = node.children().filter(Node::is_element).map(raw).collect();
    if out.children.is_empty() {
        out.text = node
            .children()
            .filter(Node::is_text)
            .filter_map(|t| t.text())
            .collect();
    }
    out
}

/// Writes an event as a Purple Pen file, the inverse of [`read`]: reading
/// the result gives the same event back, and nothing the file held is
/// lost, including what the setter doesn't model (control gaps, punch
/// cards, where the descriptions sit, custom symbol text, the `|` breaks in
/// the title; see `Event::extras`). `map_file` is the map's file name for
/// the `<map>` element.
///
/// Courses that fork or loop (Purple Pen's variations) are not modelled:
/// they are read as far as the fork and written that way.
pub fn write(event: &Event, map_file: &str) -> String {
    let mut root = RawXml::new("course-scribe-event");
    root.children.push(event_element(event, map_file));

    for c in &event.controls {
        root.children.push(control_element(event, c));
    }

    // Courses and their course-controls get ids as they are written.
    let mut next_cc = 1u32;
    let mut course_controls = Vec::new();
    for (i, course) in event.courses.iter().enumerate() {
        let first_cc = next_cc;
        root.children
            .push(course_element(event, course, i, first_cc));
        let key = course_key(&course.name);
        let mut visits: HashMap<u32, usize> = HashMap::new();
        for (n, cc) in course.controls.iter().enumerate() {
            let id = first_cc + n as u32;
            let control = event.controls[cc.control].id;
            let visit = visits.entry(control).or_default();
            let mut el = event
                .extras
                .course_controls
                .get(&(key.clone(), control, *visit))
                .cloned()
                .unwrap_or_else(|| RawXml::new("course-control"));
            *visit += 1;
            el.name = "course-control".into();
            el.attrs.retain(|(k, _)| k != "id" && k != "control");
            el.attrs.insert(0, ("control".into(), control.to_string()));
            el.attrs.insert(0, ("id".into(), id.to_string()));
            if cc.map_exchange {
                el.set_attr("map-exchange", "true");
            }
            let mut children = Vec::new();
            if n + 1 < course.controls.len() {
                let mut next = RawXml::new("next");
                next.set_attr("course-control", (id + 1).to_string());
                children.push(next);
            }
            if let Some(at) = cc.number_offset {
                children.push(point_element("number-location", at));
            }
            children.append(&mut el.children);
            el.children = children;
            course_controls.push(el);
        }
        next_cc += course.controls.len() as u32;
    }
    root.children.append(&mut course_controls);

    root.children.extend(leg_elements(event));

    let course_ids: HashMap<String, u32> = event
        .courses
        .iter()
        .enumerate()
        .map(|(i, c)| (course_key(&c.name), i as u32 + 1))
        .collect();
    let mut next_object = 1;
    let mut objects = Vec::new();
    for (kind, shapes, sets) in [
        (
            "boundary",
            &event.boundaries,
            &event.extras.boundary_courses,
        ),
        (
            "out-of-bounds",
            &event.out_of_bounds,
            &event.extras.out_of_bounds_courses,
        ),
    ] {
        for (i, points) in shapes.iter().enumerate() {
            let set = sets.get(i).cloned().unwrap_or_default();
            objects.push(special_element(
                next_object,
                kind,
                points,
                &set,
                &RawXml::default(),
                &course_ids,
            ));
            next_object += 1;
        }
    }
    for s in &event.extras.specials {
        objects.push(special_element(
            next_object,
            &s.kind,
            &s.points,
            &s.courses,
            &s.template,
            &course_ids,
        ));
        next_object += 1;
    }
    root.children.append(&mut objects);

    let mut out = String::from("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n");
    root.write_to(&mut out, 0);
    out
}

fn event_element(event: &Event, map_file: &str) -> RawXml {
    let has_template = event.extras.event.is_some();
    let mut el = event
        .extras
        .event
        .clone()
        .unwrap_or_else(|| RawXml::new("event"));
    el.default_attr("id", "1");

    let mut title = RawXml::new("title");
    title.text = event.raw_title().to_string();
    el.children.insert(0, title);

    let map = el.child_mut("map");
    map.default_attr("kind", "OCAD");
    match event.map_scale {
        Some(s) => {
            if map.attr("scale").and_then(|v| v.parse::<f64>().ok()) != Some(s) {
                map.set_attr("scale", num(s));
            }
        }
        None => map.remove_attr("scale"),
    }
    map.default_attr("ignore-missing-fonts", "false");
    if map.text != map_file {
        // The old absolute path no longer says where the map is.
        map.remove_attr("absolute-path");
        map.text = map_file.to_string();
    }

    if let Some(standard) = event.standard {
        let standards = el.child_mut("standards");
        let current = standards.attr("map").map(standard_of);
        if current != Some(standard) {
            standards.set_attr(
                "map",
                match standard {
                    MapStandard::Isom2017 => "2017",
                    MapStandard::Issprom2019 => "Spr2019",
                },
            );
        }
        standards.default_attr("description", "2018");
    }

    overlay_print_area(&mut el, event.print_area.as_ref());

    if !has_template {
        let mut all = RawXml::new("all-controls");
        if let Some(s) = event.map_scale {
            all.set_attr("print-scale", num(s));
        }
        all.set_attr("description-kind", "symbols");
        el.children.push(all);
        let mut numbering = RawXml::new("numbering");
        numbering.set_attr("start", "31");
        numbering.set_attr("disallow-invertible", "false");
        el.children.push(numbering);
        let mut descriptions = RawXml::new("descriptions");
        descriptions.set_attr("lang", "en-GB");
        descriptions.set_attr("color", "black");
        el.children.push(descriptions);
    }
    el
}

/// Puts a print area on an `<event>` or `<course>` element: the one for
/// the whole event or course, not for a part. An area that already reads
/// as `area` is left as it is, with its page settings.
fn overlay_print_area(el: &mut RawXml, area: Option<&Rect>) {
    let at = el
        .children
        .iter()
        .position(|c| c.name == "print-area" && c.attr("part").is_none());
    let current = at.and_then(|i| print_area_of(&el.children[i]));
    if current.as_ref() == area {
        return;
    }
    match (at, area) {
        (Some(i), None) => {
            el.children.remove(i);
        }
        (at, Some(r)) => {
            let mut p = at
                .map(|i| el.children[i].clone())
                .unwrap_or_else(|| RawXml::new("print-area"));
            p.set_attr("automatic", "false");
            p.default_attr("restrict-to-page-size", "true");
            p.set_attr("left", num(r.min.x));
            p.set_attr("top", num(r.max.y));
            p.set_attr("right", num(r.max.x));
            p.set_attr("bottom", num(r.min.y));
            p.default_attr("page-width", "827");
            p.default_attr("page-height", "1169");
            p.default_attr("page-margins", "0");
            p.default_attr("page-landscape", "true");
            match at {
                Some(i) => el.children[i] = p,
                None => el.children.push(p),
            }
        }
        (None, None) => {}
    }
}

fn control_element(event: &Event, c: &Control) -> RawXml {
    let mut el = event
        .extras
        .controls
        .get(&c.id)
        .cloned()
        .unwrap_or_else(|| RawXml::new("control"));
    el.name = "control".into();
    let kind = match c.kind {
        ControlKind::Start => "start",
        ControlKind::Normal => "normal",
        ControlKind::Finish => "finish",
        ControlKind::MapIssue => "map-issue",
        ControlKind::CrossingPoint => "crossing-point",
        ControlKind::MapExchange => "map-exchange",
    };
    el.attrs.insert(0, ("kind".into(), kind.into()));
    el.attrs.insert(0, ("id".into(), c.id.to_string()));

    let mut children = Vec::new();
    if let Some(code) = c.code.as_deref().filter(|c| !c.is_empty()) {
        let mut e = RawXml::new("code");
        e.text = code.to_string();
        children.push(e);
    }
    children.push(point_element("location", c.position));

    // Description boxes: the symbols are ours, any text or extra attributes
    // are the template's.
    let mut kept: Vec<RawXml> = Vec::new();
    let mut boxes: Vec<RawXml> = Vec::new();
    for child in std::mem::take(&mut el.children) {
        if child.name == "description" {
            boxes.push(child);
        } else {
            kept.push(child);
        }
    }
    for b in &c.description {
        match boxes
            .iter_mut()
            .find(|e| e.attr("box") == Some(b.column.as_str()))
        {
            Some(e) => e.set_attr("iof-2004-ref", b.iof_ref.clone()),
            None => {
                let mut e = RawXml::new("description");
                e.set_attr("box", b.column.clone());
                e.set_attr("iof-2004-ref", b.iof_ref.clone());
                boxes.push(e);
            }
        }
    }
    // A template box whose symbol was cleared stays if it has text; the
    // symbol itself only ever comes from the description.
    let symbols: HashSet<&str> = c.description.iter().map(|b| b.column.as_str()).collect();
    boxes.retain(|e| {
        symbols.contains(e.attr("box").unwrap_or_default())
            || !e.text.trim().is_empty()
            || e.attrs.len() > 1
    });
    boxes.sort_by_key(|e| column_rank(e.attr("box").unwrap_or_default()));
    children.extend(boxes);
    children.extend(kept);
    el.children = children;
    el
}

fn column_rank(column: &str) -> u8 {
    match column {
        "all" => 0,
        c => c.bytes().next().map_or(0, |b| b.saturating_sub(b'C') + 1),
    }
}

fn course_element(event: &Event, course: &Course, index: usize, first_cc: u32) -> RawXml {
    let mut el = event
        .extras
        .courses
        .get(&course_key(&course.name))
        .cloned()
        .unwrap_or_else(|| RawXml::new("course"));
    el.name = "course".into();
    el.default_attr("kind", "normal");
    el.attrs.retain(|(k, _)| k != "id" && k != "order");
    el.attrs
        .insert(0, ("order".into(), (index + 1).to_string()));
    el.attrs.insert(0, ("id".into(), (index + 1).to_string()));

    el.child_mut("name").text = course.name.clone();
    if el.child("labels").is_none() {
        let labels = el.child_mut("labels");
        labels.set_attr("label-kind", "sequence");
    }
    if course.controls.is_empty() {
        el.remove_children("first");
    } else {
        el.child_mut("first")
            .set_attr("course-control", first_cc.to_string());
    }
    overlay_print_area(&mut el, course.print_area.as_ref());

    let options = el.child_mut("options");
    if options.attr("print-scale").is_none()
        && let Some(s) = event.map_scale
    {
        options.set_attr("print-scale", num(s));
    }
    overlay_number(options, "course-length", course.length);
    overlay_number(options, "climb", course.climb);
    options.default_attr("hide-from-reports", "false");
    let style = match course.description_style {
        DescriptionStyle::Symbols => "symbols",
        DescriptionStyle::Text => "text",
        DescriptionStyle::SymbolsAndText => "symbols-and-text",
    };
    if options.attr("description-kind").is_none()
        || description_style(options.attr("description-kind")) != course.description_style
    {
        options.set_attr("description-kind", style);
    }
    el
}

/// Sets a number attribute to `value`, leaving it alone if it already
/// reads as that.
fn overlay_number(el: &mut RawXml, key: &str, value: Option<f64>) {
    let current = el.attr(key).and_then(|v| v.parse::<f64>().ok());
    match value {
        Some(v) if current != Some(v) => el.set_attr(key, num(v)),
        None if current.is_some() => el.remove_attr(key),
        _ => {}
    }
}

/// The `<leg>` elements: every leg with bends, and every leg that only
/// has flagging or gaps.
fn leg_elements(event: &Event) -> Vec<RawXml> {
    let id = |i: usize| event.controls[i].id;
    let mut legs: Vec<((u32, u32), Vec<Point>)> = event
        .legs
        .iter()
        .filter(|l| !l.bends.is_empty())
        .map(|l| ((id(l.from), id(l.to)), l.bends.clone()))
        .collect();
    let known: HashSet<u32> = event.controls.iter().map(|c| c.id).collect();
    for key in event.extras.legs.keys() {
        if known.contains(&key.0) && known.contains(&key.1) && !legs.iter().any(|(k, _)| k == key) {
            legs.push((*key, Vec::new()));
        }
    }
    legs.into_iter()
        .enumerate()
        .map(|(i, ((from, to), bends))| {
            let mut el = event
                .extras
                .legs
                .get(&(from, to))
                .cloned()
                .unwrap_or_else(|| RawXml::new("leg"));
            el.name = "leg".into();
            el.attrs.clear();
            el.set_attr("id", (i + 1).to_string());
            el.set_attr("start-control", from.to_string());
            el.set_attr("end-control", to.to_string());
            // Purple Pen insists a flagging point is one of the bends.
            if let Some(f) = el.child("flagging").cloned() {
                let at = f
                    .attr("x")
                    .and_then(|x| x.parse::<f64>().ok())
                    .zip(f.attr("y").and_then(|y| y.parse::<f64>().ok()));
                if at.is_some_and(|(x, y)| !bends.contains(&Point::new(x, y))) {
                    el.remove_children("flagging");
                }
            }
            if !bends.is_empty() {
                let mut b = RawXml::new("bends");
                b.children = bends
                    .iter()
                    .map(|p| point_element("location", *p))
                    .collect();
                // Flagging first, then bends, then gaps, as Purple Pen writes.
                let at = el
                    .children
                    .iter()
                    .position(|c| c.name != "flagging")
                    .unwrap_or(el.children.len());
                el.children.insert(at, b);
            }
            el
        })
        .collect()
}

fn special_element(
    id: u32,
    kind: &str,
    points: &[Point],
    courses: &CourseSet,
    template: &RawXml,
    course_ids: &HashMap<String, u32>,
) -> RawXml {
    let mut el = template.clone();
    el.name = "special-object".into();
    el.attrs.retain(|(k, _)| k != "id" && k != "kind");
    el.attrs.insert(0, ("kind".into(), kind.to_string()));
    el.attrs.insert(0, ("id".into(), id.to_string()));
    el.children
        .extend(points.iter().map(|p| point_element("location", *p)));
    let mut set = RawXml::new("courses");
    match courses {
        CourseSet::All => set.set_attr("all", "true"),
        CourseSet::Only(refs) => {
            for r in refs {
                let course = match &r.course {
                    None => 0,
                    Some(name) => match course_ids.get(&course_key(name)) {
                        Some(&id) => id,
                        None => continue,
                    },
                };
                let mut c = RawXml::new("course");
                c.set_attr("course", course.to_string());
                if let Some(part) = r.part {
                    c.set_attr("part", part.to_string());
                }
                set.children.push(c);
            }
        }
    }
    el.children.push(set);
    el
}

fn point_element(name: &str, p: Point) -> RawXml {
    let mut el = RawXml::new(name);
    el.set_attr("x", num(p.x));
    el.set_attr("y", num(p.y));
    el
}

/// A number the way [`read`] parses it back exactly.
fn num(v: f64) -> String {
    v.to_string()
}

/// Escapes text for an XML element or attribute.
pub(crate) fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c => out.push(c),
        }
    }
    out
}

/// Writing [`RawXml`] as indented XML.
trait WriteXml {
    fn write_to(&self, out: &mut String, depth: usize);
}

impl WriteXml for RawXml {
    fn write_to(&self, out: &mut String, depth: usize) {
        let pad = "  ".repeat(depth);
        out.push_str(&pad);
        out.push('<');
        out.push_str(&self.name);
        for (k, v) in &self.attrs {
            let v = escape(v)
                .replace('\n', "&#10;")
                .replace('\r', "&#13;")
                .replace('\t', "&#9;");
            out.push_str(&format!(" {k}=\"{v}\""));
        }
        if !self.children.is_empty() {
            out.push_str(">\n");
            for c in &self.children {
                c.write_to(out, depth + 1);
            }
            out.push_str(&pad);
            out.push_str(&format!("</{}>\n", self.name));
        } else if !self.text.is_empty() {
            out.push_str(&format!(">{}</{}>\n", escape(&self.text), self.name));
        } else {
            out.push_str(" />\n");
        }
    }
}

fn elements<'a, 'i>(node: Node<'a, 'i>, name: &'static str) -> impl Iterator<Item = Node<'a, 'i>> {
    node.children()
        .filter(move |n| n.is_element() && n.tag_name().name() == name)
}

fn child<'a, 'i>(node: Node<'a, 'i>, name: &'static str) -> Option<Node<'a, 'i>> {
    elements(node, name).next()
}

fn attr_u32(node: Node, name: &str) -> Option<u32> {
    node.attribute(name)?.parse().ok()
}

fn attr_f64(node: Node, name: &str) -> Option<f64> {
    node.attribute(name)?.parse().ok()
}

fn print_area(node: Node) -> Option<Rect> {
    rect_of(|name| attr_f64(node, name))
}

fn print_area_of(el: &RawXml) -> Option<Rect> {
    rect_of(|name| el.attr(name)?.parse().ok())
}

fn rect_of(get: impl Fn(&str) -> Option<f64>) -> Option<Rect> {
    let mut r = Rect::empty();
    r.include(Point::new(get("left")?, get("top")?));
    r.include(Point::new(get("right")?, get("bottom")?));
    (!r.is_empty()).then_some(r)
}

fn location(node: Node) -> Option<Point> {
    Some(Point::new(attr_f64(node, "x")?, attr_f64(node, "y")?))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SMALL: &str = r#"<course-scribe-event>
      <event id="1"><title>Test|Event</title><map kind="OCAD" scale="10000">m.ocd</map>
        <standards map="2017" description="2018" /></event>
      <control id="1" kind="start"><location x="0" y="0" /></control>
      <control id="2" kind="normal"><code>31</code><location x="10" y="5" />
        <description box="D" iof-2004-ref="1.3" /></control>
      <control id="3" kind="finish"><location x="20" y="0" /></control>
      <course id="1" kind="normal" order="1"><name>A</name><first course-control="10" />
        <options course-length="1200" climb="35" description-kind="text" /></course>
      <course-control id="10" control="1"><next course-control="11" /></course-control>
      <course-control id="11" control="2"><next course-control="12" /></course-control>
      <course-control id="12" control="3" />
      <leg id="1" start-control="2" end-control="3"><bends><location x="15" y="10" /></bends></leg>
    </course-scribe-event>"#;

    #[test]
    fn reads_a_small_event() {
        let ev = read(SMALL).unwrap();
        assert_eq!(ev.title, "Test Event");
        assert_eq!(ev.map_scale, Some(10000.0));
        assert_eq!(ev.standard, Some(MapStandard::Isom2017));
        let course = ev.course("a").unwrap();
        assert_eq!(course.controls.len(), 3);
        assert_eq!(course.length, Some(1200.0));
        assert_eq!(course.climb, Some(35.0));
        assert_eq!(course.description_style, DescriptionStyle::Text);
        let second = &ev.controls[course.controls[1].control];
        assert_eq!(second.code.as_deref(), Some("31"));
        assert_eq!(second.description[0].iof_ref, "1.3");
        assert_eq!(ev.leg_bends(1, 2), &[Point::new(15.0, 10.0)]);
    }
}
