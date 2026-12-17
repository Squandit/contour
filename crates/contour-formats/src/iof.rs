//! IOF XML 3.0 course data (`CourseData`), as exported by Purple Pen, OCAD
//! and Condes.
//!
//! Control positions come from `MapPosition` (paper mm, y up like the map).
//! Checked against Purple Pen's export of a real sprint event's courses.

use std::collections::HashMap;

use contour_map::course::{Control, ControlKind, Course, CourseControl, DescriptionStyle, Event};
use contour_map::geometry::{Point, Rect};
use roxmltree::{Document, Node};

use crate::FormatError;
use crate::ppen::escape;

pub fn read(xml: &str) -> Result<Event, FormatError> {
    let doc = Document::parse(xml)?;
    let root = doc.root_element();
    if root.tag_name().name() != "CourseData" {
        return Err(FormatError::Invalid("not IOF XML course data".into()));
    }
    let mut event = Event {
        title: child(root, "Event")
            .and_then(|e| child(e, "Name"))
            .and_then(|n| n.text())
            .unwrap_or_default()
            .trim()
            .to_string(),
        ..Event::default()
    };
    // Only the first race is read; multi-race files are rare for one map.
    let Some(race) = child(root, "RaceCourseData") else {
        return Ok(event);
    };
    event.map_scale = child(race, "Map")
        .and_then(|m| child(m, "Scale"))
        .and_then(|s| s.text())
        .and_then(|t| t.trim().parse().ok());

    let mut by_code = HashMap::new();
    for node in children(race, "Control") {
        let Some(code) = child(node, "Id")
            .and_then(|i| i.text())
            .map(|t| t.trim().to_string())
        else {
            continue;
        };
        let Some(position) = child(node, "MapPosition").and_then(|p| {
            Some(Point::new(
                p.attribute("x")?.parse().ok()?,
                p.attribute("y")?.parse().ok()?,
            ))
        }) else {
            continue;
        };
        let kind = match node.attribute("type").unwrap_or("Control") {
            "Start" => ControlKind::Start,
            "Finish" => ControlKind::Finish,
            "CrossingPoint" => ControlKind::CrossingPoint,
            "MapExchange" => ControlKind::MapExchange,
            _ => ControlKind::Normal,
        };
        by_code.insert(code.clone(), event.controls.len());
        event.controls.push(Control {
            id: event.controls.len() as u32,
            kind,
            code: (kind == ControlKind::Normal).then_some(code),
            position,
            description: Vec::new(),
        });
    }

    for node in children(race, "Course") {
        let name = child(node, "Name")
            .and_then(|n| n.text())
            .unwrap_or_default()
            .trim()
            .to_string();
        let controls = children(node, "CourseControl")
            .filter_map(|cc| {
                let code = child(cc, "Control")?.text()?.trim();
                Some(CourseControl {
                    control: *by_code.get(code)?,
                    map_exchange: false,
                    number_offset: None,
                })
            })
            .collect();
        event.courses.push(Course {
            name,
            controls,
            length: child(node, "Length")
                .and_then(|l| l.text())
                .and_then(|t| t.trim().parse().ok()),
            climb: child(node, "Climb")
                .and_then(|l| l.text())
                .and_then(|t| t.trim().parse().ok()),
            description_style: DescriptionStyle::Symbols,
            print_area: None,
        });
    }
    Ok(event)
}

/// Writes the controls and courses of an event as IOF XML 3.0 `CourseData`,
/// the way Purple Pen exports it: controls by their map position in paper
/// mm (there is no georeferencing, so no `Position`). Reading the result
/// back with [`read`] gives the same controls, positions and courses.
/// Descriptions and map issue points are not part of this export.
pub fn write(event: &Event) -> String {
    let mut out = String::new();
    let mut line = |depth: usize, text: String| {
        out.push_str(&"  ".repeat(depth));
        out.push_str(&text);
        out.push('\n');
    };
    line(0, "<?xml version=\"1.0\" encoding=\"utf-8\"?>".into());
    line(
        0,
        "<CourseData xmlns=\"http://www.orienteering.org/datastandard/3.0\" iofVersion=\"3.0\" \
         creator=\"contour\">"
            .into(),
    );
    line(1, "<Event>".into());
    line(2, format!("<Name>{}</Name>", escape(&event.title)));
    line(1, "</Event>".into());
    line(1, "<RaceCourseData>".into());

    if let Some(scale) = event.map_scale {
        let area = event
            .print_area
            .filter(|r| !r.is_empty())
            .unwrap_or_else(|| {
                let mut r = Rect::empty();
                for c in &event.controls {
                    r.include(c.position);
                }
                if r.is_empty() {
                    Rect {
                        min: Point::new(0.0, 0.0),
                        max: Point::new(0.0, 0.0),
                    }
                } else {
                    r.grown(20.0)
                }
            });
        line(2, "<Map>".into());
        line(3, format!("<Scale>{scale}</Scale>"));
        line(
            3,
            format!(
                "<MapPositionTopLeft x=\"{}\" y=\"{}\" />",
                area.min.x, area.max.y
            ),
        );
        line(
            3,
            format!(
                "<MapPositionBottomRight x=\"{}\" y=\"{}\" />",
                area.max.x, area.min.y
            ),
        );
        line(2, "</Map>".into());
    }

    let ids = control_ids(event);
    for (c, id) in event.controls.iter().zip(&ids) {
        let Some(id) = id else {
            continue;
        };
        line(2, format!("<Control type=\"{}\">", type_name(c.kind)));
        line(3, format!("<Id>{}</Id>", escape(id)));
        line(
            3,
            format!(
                "<MapPosition x=\"{}\" y=\"{}\" />",
                c.position.x, c.position.y
            ),
        );
        line(2, "</Control>".into());
    }

    for (index, course) in event.courses.iter().enumerate() {
        line(2, "<Course>".into());
        line(3, format!("<Name>{}</Name>", escape(&course.name)));
        if let Some(length) = event.course_length_m(index) {
            line(3, format!("<Length>{}</Length>", length.round()));
        }
        if let Some(climb) = course.climb {
            line(3, format!("<Climb>{}</Climb>", climb.round()));
        }
        let legs = event.leg_lengths_m(index);
        let mut number = 0;
        let run = course
            .controls
            .iter()
            .filter(|cc| ids[cc.control].is_some());
        for (n, cc) in run.enumerate() {
            let c = &event.controls[cc.control];
            line(3, format!("<CourseControl type=\"{}\">", type_name(c.kind)));
            let id = ids[cc.control].as_deref().unwrap_or_default();
            line(4, format!("<Control>{}</Control>", escape(id)));
            if matches!(c.kind, ControlKind::Normal | ControlKind::MapExchange) {
                number += 1;
                line(4, format!("<MapText>{number}</MapText>"));
            }
            if n > 0
                && let Some(leg) = legs.as_ref().and_then(|l| l.get(n - 1))
            {
                line(4, format!("<LegLength>{}</LegLength>", leg.round()));
            }
            line(3, "</CourseControl>".into());
        }
        line(2, "</Course>".into());
    }

    line(1, "</RaceCourseData>".into());
    line(0, "</CourseData>".into());
    out
}

/// IOF's name for a kind of control. Map exchanges are plain controls.
fn type_name(kind: ControlKind) -> &'static str {
    match kind {
        ControlKind::Start => "Start",
        ControlKind::Finish => "Finish",
        ControlKind::CrossingPoint => "CrossingPoint",
        _ => "Control",
    }
}

/// Each control's `Id`: its code, or STA1, FIN1, CRS1 for the rest. Map
/// issue points have none, as they are not exported. Ids are unique, since
/// a repeated one would merge two controls on reading.
fn control_ids(event: &Event) -> Vec<Option<String>> {
    let (mut starts, mut finishes, mut crossings) = (0, 0, 0);
    let mut used = std::collections::HashSet::new();
    event
        .controls
        .iter()
        .map(|c| {
            let wanted = match c.kind {
                ControlKind::MapIssue => return None,
                ControlKind::Start => {
                    starts += 1;
                    format!("STA{starts}")
                }
                ControlKind::Finish => {
                    finishes += 1;
                    format!("FIN{finishes}")
                }
                ControlKind::CrossingPoint => {
                    crossings += 1;
                    format!("CRS{crossings}")
                }
                ControlKind::Normal | ControlKind::MapExchange => c
                    .code
                    .clone()
                    .filter(|code| !code.trim().is_empty())
                    .unwrap_or_else(|| format!("C{}", c.id)),
            };
            let mut id = wanted.clone();
            let mut n = 1;
            while !used.insert(id.clone()) {
                n += 1;
                id = format!("{wanted}-{n}");
            }
            Some(id)
        })
        .collect()
}

fn children<'a, 'i>(node: Node<'a, 'i>, name: &'static str) -> impl Iterator<Item = Node<'a, 'i>> {
    node.children()
        .filter(move |n| n.is_element() && n.tag_name().name() == name)
}

fn child<'a, 'i>(node: Node<'a, 'i>, name: &'static str) -> Option<Node<'a, 'i>> {
    children(node, name).next()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<CourseData xmlns="http://www.orienteering.org/datastandard/3.0" iofVersion="3.0">
  <Event><Name>Club night</Name></Event>
  <RaceCourseData>
    <Map><Scale>10000</Scale></Map>
    <Control type="Start"><Id>S1</Id><MapPosition x="1.5" y="2.5" unit="mm" /></Control>
    <Control><Id>31</Id><MapPosition x="10" y="20" unit="mm" /></Control>
    <Control type="Finish"><Id>F1</Id><MapPosition x="30" y="5" unit="mm" /></Control>
    <Course>
      <Name>Long</Name><Length>4200</Length><Climb>85</Climb>
      <CourseControl type="Start"><Control>S1</Control></CourseControl>
      <CourseControl type="Control"><Control>31</Control></CourseControl>
      <CourseControl type="Finish"><Control>F1</Control></CourseControl>
    </Course>
  </RaceCourseData>
</CourseData>"#;

    #[test]
    fn reads_course_data() {
        let ev = read(SAMPLE).unwrap();
        assert_eq!(ev.title, "Club night");
        assert_eq!(ev.map_scale, Some(10000.0));
        let long = ev.course("long").unwrap();
        assert_eq!(long.length, Some(4200.0));
        assert_eq!(long.climb, Some(85.0));
        let kinds: Vec<_> = long
            .controls
            .iter()
            .map(|c| ev.controls[c.control].kind)
            .collect();
        assert_eq!(
            kinds,
            [ControlKind::Start, ControlKind::Normal, ControlKind::Finish]
        );
        assert_eq!(ev.controls[1].code.as_deref(), Some("31"));
        assert_eq!(ev.controls[1].position, Point::new(10.0, 20.0));
    }
}
