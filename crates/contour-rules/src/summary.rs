//! What the course list shows: each course's length, climb and number of
//! controls, and whether it can be run at all.

use contour_map::{ControlKind, Event};

use crate::flags::course_flags;
use crate::race::Race;

/// One line of the course list.
#[derive(Clone, Debug, PartialEq)]
pub struct CourseSummary {
    /// Index into [`Event::courses`].
    pub index: usize,
    pub name: String,
    /// The length the course file gives, else measured: straight lines
    /// from the start through every control to the finish, following the
    /// setter's leg bends, as course setting programs measure it.
    pub length_m: f64,
    /// Climb in metres, if the course file gives it.
    pub climb_m: Option<f64>,
    /// Controls with a flag (start and finish don't count).
    pub controls: usize,
    /// The course has a start and a finish, so the race can run it.
    pub runnable: bool,
}

impl CourseSummary {
    /// "3.2 km".
    pub fn length_text(&self) -> String {
        format!("{:.1} km", self.length_m / 1000.0)
    }

    /// "35 m", or `None` when unknown.
    pub fn climb_text(&self) -> Option<String> {
        self.climb_m.map(|c| format!("{c:.0} m"))
    }

    /// "12 controls" or "1 control".
    pub fn controls_text(&self) -> String {
        match self.controls {
            1 => "1 control".to_string(),
            n => format!("{n} controls"),
        }
    }
}

/// Every course of the event, in file order. `k` is ground metres per
/// paper mm.
pub fn course_summaries(event: &Event, k: f64) -> Vec<CourseSummary> {
    (0..event.courses.len())
        .map(|index| {
            let course = &event.courses[index];
            CourseSummary {
                index,
                name: course.name.clone(),
                length_m: course
                    .length
                    .filter(|l| *l > 0.0)
                    .unwrap_or_else(|| measured_length_m(event, index, k)),
                climb_m: course.climb.filter(|c| *c >= 0.0),
                controls: course_flags(event, index, k, &[]).len(),
                runnable: Race::new(event, index, k).is_ok(),
            }
        })
        .collect()
}

/// Length of course `index` along its legs, in ground metres. Map issue
/// points are not part of the run and are left out.
pub fn measured_length_m(event: &Event, index: usize, k: f64) -> f64 {
    let Some(course) = event.courses.get(index) else {
        return 0.0;
    };
    let stops: Vec<usize> = course
        .controls
        .iter()
        .map(|cc| cc.control)
        .filter(|&c| {
            event
                .controls
                .get(c)
                .is_some_and(|c| c.kind != ControlKind::MapIssue)
        })
        .collect();
    let mm: f64 = stops
        .windows(2)
        .map(|w| {
            let mut pts = vec![event.controls[w[0]].position];
            pts.extend_from_slice(event.leg_bends(w[0], w[1]));
            pts.push(event.controls[w[1]].position);
            pts.windows(2).map(|s| s[0].distance(s[1])).sum::<f64>()
        })
        .sum();
    mm * k
}

#[cfg(test)]
mod tests {
    use contour_map::course::LegShape;
    use contour_map::{Control, Course, CourseControl, Point};

    use super::*;

    fn control(kind: ControlKind, x: f64, y: f64) -> Control {
        Control {
            id: (x * 10.0 + y) as u32,
            kind,
            code: (kind == ControlKind::Normal).then(|| "31".to_string()),
            position: Point::new(x, y),
            description: Vec::new(),
        }
    }

    fn course(name: &str, controls: &[usize]) -> Course {
        Course {
            name: name.into(),
            controls: controls
                .iter()
                .map(|&control| CourseControl {
                    control,
                    map_exchange: false,
                    number_offset: None,
                })
                .collect(),
            length: None,
            climb: None,
            description_style: Default::default(),
            print_area: None,
        }
    }

    fn event() -> Event {
        Event {
            controls: vec![
                control(ControlKind::MapIssue, -50.0, 0.0),
                control(ControlKind::Start, 0.0, 0.0),
                control(ControlKind::Normal, 30.0, 0.0),
                control(ControlKind::Normal, 30.0, 40.0),
                control(ControlKind::Finish, 0.0, 40.0),
            ],
            courses: vec![
                course("Long", &[0, 1, 2, 3, 4]),
                Course {
                    length: Some(1234.0),
                    climb: Some(25.0),
                    ..course("Short", &[1, 3, 4])
                },
                course("No finish", &[1, 2]),
            ],
            legs: vec![LegShape {
                from: 3,
                to: 4,
                // A dog-leg out to x = 15 and back: 2 × 25 mm instead of 30.
                bends: vec![Point::new(15.0, 60.0)],
            }],
            ..Event::default()
        }
    }

    #[test]
    fn summaries() {
        // 1:10000, so 10 m per paper mm.
        let list = course_summaries(&event(), 10.0);
        assert_eq!(list.len(), 3);

        let long = &list[0];
        assert_eq!(long.name, "Long");
        // 30 + 40 + 25 + 25 mm, the map issue leg left out.
        assert!((long.length_m - 1200.0).abs() < 1e-6, "{}", long.length_m);
        assert_eq!(long.length_text(), "1.2 km");
        assert_eq!(long.controls, 2);
        assert_eq!(long.controls_text(), "2 controls");
        assert_eq!(long.climb_text(), None);
        assert!(long.runnable);

        let short = &list[1];
        assert_eq!(short.length_m, 1234.0);
        assert_eq!(short.climb_text().as_deref(), Some("25 m"));
        assert_eq!(short.controls_text(), "1 control");

        assert!(!list[2].runnable);
        assert_eq!(measured_length_m(&event(), 9, 10.0), 0.0);
    }

    #[test]
    fn real_courses() {
        // Your own sprint map, which isn't in the repo: skipped without it.
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../maps/local-sprint");
        if !dir.join("courses.ppen").exists() {
            return;
        }
        let event = contour_formats::read_event(dir.join("courses.ppen")).unwrap();
        // 1:2000 is 2 m per paper mm.
        let list = course_summaries(&event, 2.0);
        assert!(!list.is_empty());
        let long = list.iter().find(|c| c.name == "LONG").unwrap();
        assert!(long.runnable);
        assert!(long.controls > 5, "{long:?}");
        assert_eq!(long.length_text(), "3.2 km");
        // The measured length is in the same ballpark as the setter's.
        let measured = measured_length_m(&event, long.index, 2.0);
        assert!((1500.0..4000.0).contains(&measured), "{measured}");
    }
}
