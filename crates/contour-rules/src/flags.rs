//! Which controls of a course get a flag, and where it stands.
//!
//! The game spawns the flags and the race punches them from the same list,
//! so the flag you see and the place you punch agree. Positions are ground
//! metres with y pointing north.

use contour_map::{ControlKind, Event, Point};

/// One control flag on a course.
#[derive(Clone, Debug, PartialEq)]
pub struct CourseFlag {
    /// Index into the course's control list.
    pub course_index: usize,
    /// Index into [`Event::controls`].
    pub control: usize,
    /// The number on the course: 1 for the first control after the start.
    pub number: usize,
    /// The code on the punch unit.
    pub code: Option<String>,
    /// Where the course file puts the control circle.
    pub original: Point,
    /// Where the flag stands and punches.
    pub position: Point,
}

/// The flags of course number `course`, in running order. Start, finish,
/// map issue and crossing points have no flag. `positions` are the flag
/// positions of every control of the event, indexed like
/// [`Event::controls`]; `k` is ground metres per paper mm.
pub fn course_flags(event: &Event, course: usize, k: f64, positions: &[Point]) -> Vec<CourseFlag> {
    let Some(course) = event.courses.get(course) else {
        return Vec::new();
    };
    let mut flags = Vec::new();
    for (i, cc) in course.controls.iter().enumerate() {
        let Some(control) = event.controls.get(cc.control) else {
            continue;
        };
        if !matches!(control.kind, ControlKind::Normal | ControlKind::MapExchange) {
            continue;
        }
        let original = control.position * k;
        flags.push(CourseFlag {
            course_index: i,
            control: cc.control,
            number: flags.len() + 1,
            code: control.code.clone(),
            original,
            position: positions.get(cc.control).copied().unwrap_or(original),
        });
    }
    flags
}

/// A flag within this many metres (on the ground) shows its label.
pub const LABEL_RANGE_M: f64 = 15.0;
/// Within this many metres the label is fully visible; between this and
/// [`LABEL_RANGE_M`] it fades in as you come closer.
pub const LABEL_FULL_M: f64 = 8.0;

/// What floats above one flag: its number or numbers on the runner's course
/// (more than one if the course visits it twice), and the code on the punch
/// unit. A control that is on the event but not on the course has no
/// numbers, so only its code is shown.
#[derive(Clone, Debug, PartialEq)]
pub struct ControlLabel {
    /// Index into [`Event::controls`].
    pub control: usize,
    /// Where the flag stands, ground metres.
    pub position: Point,
    /// The number on the course, in running order. Empty off the course.
    pub numbers: Vec<usize>,
    /// The code on the punch unit.
    pub code: Option<String>,
}

impl ControlLabel {
    /// True if the control is on the runner's course.
    pub fn on_course(&self) -> bool {
        !self.numbers.is_empty()
    }

    /// The number to show: "3", or "3/7" for a control visited twice.
    pub fn number_text(&self) -> String {
        self.numbers
            .iter()
            .map(usize::to_string)
            .collect::<Vec<_>>()
            .join("/")
    }

    /// True if there is anything to show: a number, or a code.
    pub fn has_text(&self) -> bool {
        self.on_course() || self.code.as_deref().is_some_and(|c| !c.is_empty())
    }
}

/// How visible a flag's label is at `distance_m` from the runner on the
/// ground, 0 to 1: gone beyond [`LABEL_RANGE_M`], fully there within
/// [`LABEL_FULL_M`], fading in between.
pub fn label_opacity(distance_m: f64) -> f32 {
    if !distance_m.is_finite() {
        return 0.0;
    }
    let t = (LABEL_RANGE_M - distance_m) / (LABEL_RANGE_M - LABEL_FULL_M);
    t.clamp(0.0, 1.0) as f32
}

/// The labels of every flag on the event, for the runner of course number
/// `course`: controls on the course get their numbers (and code), the rest
/// their code only. Start, finish, map issue and crossing points have no
/// flag and no label. `positions` and `k` are as for [`course_flags`].
pub fn control_labels(
    event: &Event,
    course: usize,
    k: f64,
    positions: &[Point],
) -> Vec<ControlLabel> {
    let on_course = course_flags(event, course, k, positions);
    event
        .controls
        .iter()
        .enumerate()
        .filter(|(_, c)| matches!(c.kind, ControlKind::Normal | ControlKind::MapExchange))
        .map(|(i, c)| ControlLabel {
            control: i,
            position: positions.get(i).copied().unwrap_or(c.position * k),
            numbers: on_course
                .iter()
                .filter(|f| f.control == i)
                .map(|f| f.number)
                .collect(),
            code: c.code.clone(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use contour_map::{Control, Course, CourseControl};

    use super::*;

    fn control(kind: ControlKind, x: f64) -> Control {
        Control {
            id: x as u32,
            kind,
            code: (kind == ControlKind::Normal).then(|| format!("{}", 30 + x as u32)),
            position: Point::new(x, 0.0),
            description: Vec::new(),
        }
    }

    #[test]
    fn numbers_skip_controls_without_a_flag() {
        let event = Event {
            controls: vec![
                control(ControlKind::MapIssue, 0.0),
                control(ControlKind::Start, 1.0),
                control(ControlKind::Normal, 2.0),
                control(ControlKind::Normal, 3.0),
                control(ControlKind::Finish, 4.0),
            ],
            courses: vec![Course {
                name: "A".into(),
                // Control 2 is visited twice.
                controls: [0, 1, 2, 3, 2, 4]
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
            }],
            ..Event::default()
        };
        let moved = vec![Point::default(); 5];
        let flags = course_flags(&event, 0, 2.0, &moved);
        let numbers: Vec<_> = flags.iter().map(|f| (f.number, f.course_index)).collect();
        assert_eq!(numbers, [(1, 2), (2, 3), (3, 4)]);
        assert_eq!(flags[0].original, Point::new(4.0, 0.0));
        assert_eq!(flags[0].position, Point::default());
        assert!(course_flags(&event, 7, 2.0, &moved).is_empty());
    }

    #[test]
    fn labels_have_numbers_on_the_course_and_only_codes_off_it() {
        let event = Event {
            controls: vec![
                control(ControlKind::Start, 1.0),
                control(ControlKind::Normal, 2.0),
                control(ControlKind::Normal, 3.0),
                // On the event but not on the course.
                control(ControlKind::Normal, 5.0),
                control(ControlKind::Finish, 4.0),
                control(ControlKind::MapIssue, 6.0),
            ],
            courses: vec![Course {
                name: "A".into(),
                // Control 1 is visited twice.
                controls: [0, 1, 2, 1, 4]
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
            }],
            ..Event::default()
        };
        let positions: Vec<Point> = (0..6).map(|i| Point::new(i as f64 * 10.0, 0.0)).collect();
        let labels = control_labels(&event, 0, 2.0, &positions);
        // Start, finish and map issue have no label.
        assert_eq!(
            labels.iter().map(|l| l.control).collect::<Vec<_>>(),
            [1, 2, 3]
        );
        assert_eq!(labels[0].numbers, [1, 3]);
        assert_eq!(labels[0].number_text(), "1/3");
        assert_eq!(labels[1].numbers, [2]);
        assert!(labels[1].on_course() && labels[1].has_text());
        // Not on the course: the code only.
        assert!(!labels[2].on_course());
        assert_eq!(labels[2].number_text(), "");
        assert_eq!(labels[2].code.as_deref(), Some("35"));
        assert!(labels[2].has_text());
        assert_eq!(labels[2].position, Point::new(30.0, 0.0));
        // A control with no code and off the course has nothing to show.
        let mut bare = labels[2].clone();
        bare.code = None;
        assert!(!bare.has_text());
        // A course that doesn't exist gives none of them numbers.
        assert!(
            control_labels(&event, 9, 2.0, &positions)
                .iter()
                .all(|l| !l.on_course())
        );
    }

    #[test]
    fn labels_fade_in_between_fifteen_and_eight_metres() {
        assert_eq!(label_opacity(40.0), 0.0);
        assert_eq!(label_opacity(LABEL_RANGE_M), 0.0);
        assert_eq!(label_opacity(LABEL_FULL_M), 1.0);
        assert_eq!(label_opacity(0.0), 1.0);
        let mid = label_opacity((LABEL_RANGE_M + LABEL_FULL_M) / 2.0);
        assert!((mid - 0.5).abs() < 1e-6);
        // Closer is never fainter.
        let mut last = 0.0;
        for d in (0..200).rev() {
            let o = label_opacity(f64::from(d) / 10.0);
            assert!(o >= last);
            last = o;
        }
        assert_eq!(label_opacity(f64::NAN), 0.0);
    }
}
