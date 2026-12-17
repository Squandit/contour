//! Editing an [`Event`]: what the in-game course setter does to controls
//! and courses, with undo and redo.
//!
//! Every operation checks its arguments first and changes nothing when it
//! returns an error. Controls are numbered by their index in
//! [`Event::controls`]; deleting one renumbers everything above it, in
//! every course and leg. Edits that change a course's route clear its
//! stored length, so it is measured from the legs again (the way Purple Pen
//! does when no length has been typed in).

use std::fmt;

use crate::course::{
    Control, ControlKind, Course, CourseControl, DescriptionBox, DescriptionStyle, Event,
};
use crate::geometry::Point;

/// The first control code handed out automatically.
pub const FIRST_CODE: u32 = 31;

/// The whole-row description of a new finish.
pub const FINISH_REF: &str = "14.3";

/// Why an edit was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EditError {
    NoControl(usize),
    NoCourse(usize),
    /// There is no entry at that place in the course.
    NoPlace(usize),
    /// There is no boundary or out-of-bounds area at that place.
    NoShape(usize),
    EmptyName,
    NameTaken(String),
    CodeTaken(String),
    /// A description column other than C to H or "all".
    BadColumn(String),
    /// A description ref that isn't like `5.9` or `11.1SE`.
    BadRef(String),
    /// Something the course doesn't allow, such as moving the start.
    Refused(&'static str),
}

impl fmt::Display for EditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EditError::NoControl(i) => write!(f, "there is no control {i}"),
            EditError::NoCourse(i) => write!(f, "there is no course {i}"),
            EditError::NoPlace(i) => write!(f, "the course has nothing at place {i}"),
            EditError::NoShape(i) => write!(f, "there is no boundary or area {i}"),
            EditError::EmptyName => write!(f, "a course needs a name"),
            EditError::NameTaken(n) => write!(f, "there is already a course called {n}"),
            EditError::CodeTaken(c) => write!(f, "code {c} is already used"),
            EditError::BadColumn(c) => write!(f, "{c} isn't a description column (C to H)"),
            EditError::BadRef(r) => write!(f, "{r} isn't a description symbol number"),
            EditError::Refused(why) => f.write_str(why),
        }
    }
}

impl std::error::Error for EditError {}

/// Position of a description column in a sheet, `all` first.
fn column_order(column: &str) -> usize {
    match column {
        "all" => 0,
        c => c
            .as_bytes()
            .first()
            .map_or(0, |b| 1 + usize::from(b.saturating_sub(b'C'))),
    }
}

/// "c" and "C" are column C; "ALL" is "all". `None` for anything else.
fn normal_column(column: &str) -> Option<String> {
    let c = column.trim();
    if c.eq_ignore_ascii_case("all") {
        return Some("all".to_string());
    }
    let mut chars = c.chars();
    let first = chars.next()?.to_ascii_uppercase();
    (chars.next().is_none() && ('C'..='H').contains(&first)).then(|| first.to_string())
}

/// True for a ref such as `5.9`, `0.1N` or `11.2SE`: digits, a dot, digits,
/// then at most a compass direction.
pub fn is_valid_ref(r: &str) -> bool {
    let Some((head, tail)) = r.split_once('.') else {
        return false;
    };
    let digits = tail.trim_end_matches(|c: char| c.is_ascii_uppercase());
    let suffix = &tail[digits.len()..];
    !head.is_empty()
        && head.chars().all(|c| c.is_ascii_digit())
        && !digits.is_empty()
        && digits.chars().all(|c| c.is_ascii_digit())
        && suffix.len() <= 2
}

fn is_punched(kind: ControlKind) -> bool {
    matches!(kind, ControlKind::Normal | ControlKind::MapExchange)
}

/// Distance from `p` to the segment `a`-`b`.
pub(crate) fn segment_distance(p: Point, a: Point, b: Point) -> f64 {
    let ab = b - a;
    let len2 = ab.x * ab.x + ab.y * ab.y;
    if len2 <= f64::EPSILON {
        return p.distance(a);
    }
    let t = (((p - a).x * ab.x + (p - a).y * ab.y) / len2).clamp(0.0, 1.0);
    p.distance(a + ab * t)
}

impl Event {
    /// An id no control has yet.
    pub fn next_control_id(&self) -> u32 {
        self.controls
            .iter()
            .map(|c| c.id)
            .max()
            .map_or(1, |m| m + 1)
    }

    /// The lowest code from [`FIRST_CODE`] up that no control uses.
    pub fn next_code(&self) -> u32 {
        (FIRST_CODE..)
            .find(|n| {
                let code = n.to_string();
                !self
                    .controls
                    .iter()
                    .any(|c| c.code.as_deref() == Some(&code))
            })
            .expect("there are always codes left")
    }

    /// Adds a control (a start, a finish, or a normal one with the next
    /// free code) and returns its index.
    pub fn add_control(&mut self, kind: ControlKind, position: Point) -> usize {
        let code = is_punched(kind).then(|| self.next_code().to_string());
        let description = if kind == ControlKind::Finish {
            vec![DescriptionBox {
                column: "all".into(),
                iof_ref: FINISH_REF.into(),
            }]
        } else {
            Vec::new()
        };
        let control = Control {
            id: self.next_control_id(),
            kind,
            code,
            position,
            description,
        };
        self.controls.push(control);
        self.controls.len() - 1
    }

    fn check_control(&self, control: usize) -> Result<(), EditError> {
        if control < self.controls.len() {
            Ok(())
        } else {
            Err(EditError::NoControl(control))
        }
    }

    fn check_course(&self, course: usize) -> Result<(), EditError> {
        if course < self.courses.len() {
            Ok(())
        } else {
            Err(EditError::NoCourse(course))
        }
    }

    /// The courses that visit `control`.
    pub fn courses_using(&self, control: usize) -> Vec<usize> {
        (0..self.courses.len())
            .filter(|&i| {
                self.courses[i]
                    .controls
                    .iter()
                    .any(|cc| cc.control == control)
            })
            .collect()
    }

    /// Forgets the typed-in length of the courses using `control`, so they
    /// are measured again.
    fn forget_lengths_using(&mut self, control: usize) {
        for course in &mut self.courses {
            if course.controls.iter().any(|cc| cc.control == control) {
                course.length = None;
            }
        }
    }

    /// Moves a control. Courses that use it are measured again.
    pub fn move_control(&mut self, control: usize, to: Point) -> Result<(), EditError> {
        self.check_control(control)?;
        self.controls[control].position = to;
        self.forget_lengths_using(control);
        Ok(())
    }

    /// Puts the number of the control at `place` in a course where the
    /// setter wants it: its centre `offset` mm from the control's centre,
    /// the way Purple Pen stores it (so it moves with the control). `None`
    /// puts it back in the default place.
    pub fn set_number_offset(
        &mut self,
        course: usize,
        place: usize,
        offset: Option<Point>,
    ) -> Result<(), EditError> {
        self.check_course(course)?;
        let entry = self.courses[course]
            .controls
            .get(place)
            .ok_or(EditError::NoPlace(place))?;
        if !is_punched(self.controls[entry.control].kind) {
            return Err(EditError::Refused("only controls have numbers"));
        }
        self.courses[course].controls[place].number_offset = offset;
        Ok(())
    }

    /// Deletes a control from the event and from every course. Controls
    /// after it move down one place, and legs bent round it are dropped.
    pub fn delete_control(&mut self, control: usize) -> Result<(), EditError> {
        self.check_control(control)?;
        self.forget_lengths_using(control);
        let id = self.controls[control].id;
        self.extras.controls.remove(&id);
        self.extras.legs.retain(|k, _| k.0 != id && k.1 != id);
        self.extras.course_controls.retain(|k, _| k.1 != id);
        self.controls.remove(control);
        let shift = |i: usize| if i > control { i - 1 } else { i };
        for course in &mut self.courses {
            course.controls.retain(|cc| cc.control != control);
            for cc in &mut course.controls {
                cc.control = shift(cc.control);
            }
        }
        self.legs.retain(|l| l.from != control && l.to != control);
        for leg in &mut self.legs {
            leg.from = shift(leg.from);
            leg.to = shift(leg.to);
        }
        Ok(())
    }

    /// Sets or clears a control's code. Codes are unique.
    pub fn set_code(&mut self, control: usize, code: Option<&str>) -> Result<(), EditError> {
        self.check_control(control)?;
        if !is_punched(self.controls[control].kind) {
            return Err(EditError::Refused("only controls have codes"));
        }
        let code = code.map(str::trim).filter(|c| !c.is_empty());
        if let Some(code) = code
            && self
                .controls
                .iter()
                .enumerate()
                .any(|(i, c)| i != control && c.code.as_deref() == Some(code))
        {
            return Err(EditError::CodeTaken(code.to_string()));
        }
        self.controls[control].code = code.map(str::to_string);
        Ok(())
    }

    /// Sets (or with `None` clears) one box of a control's description.
    /// `column` is C to H, or `all` for a whole-row description, which
    /// replaces every other box.
    pub fn set_description_box(
        &mut self,
        control: usize,
        column: &str,
        iof_ref: Option<&str>,
    ) -> Result<(), EditError> {
        self.check_control(control)?;
        let column =
            normal_column(column).ok_or_else(|| EditError::BadColumn(column.to_string()))?;
        let iof_ref = iof_ref.map(str::trim).filter(|r| !r.is_empty());
        if let Some(r) = iof_ref
            && !is_valid_ref(r)
        {
            return Err(EditError::BadRef(r.to_string()));
        }
        let boxes = &mut self.controls[control].description;
        if column == "all" {
            boxes.clear();
        } else {
            boxes.retain(|b| b.column != "all" && b.column != column);
        }
        if let Some(r) = iof_ref {
            boxes.push(DescriptionBox {
                column,
                iof_ref: r.to_string(),
            });
            boxes.sort_by_key(|b| column_order(&b.column));
        }
        Ok(())
    }

    /// The ref in one column of a control's description.
    pub fn description_box(&self, control: usize, column: &str) -> Option<&str> {
        self.controls
            .get(control)?
            .description
            .iter()
            .find(|b| b.column.eq_ignore_ascii_case(column))
            .map(|b| b.iof_ref.as_str())
    }

    /// A course name nobody has used: "Course 1", "Course 2"...
    pub fn new_course_name(&self) -> String {
        (1..)
            .map(|n| format!("Course {n}"))
            .find(|name| self.course(name).is_none())
            .expect("there are always names left")
    }

    fn check_name(&self, name: &str, except: Option<usize>) -> Result<String, EditError> {
        let name = name.trim();
        if name.is_empty() {
            return Err(EditError::EmptyName);
        }
        let taken = self
            .courses
            .iter()
            .enumerate()
            .any(|(i, c)| Some(i) != except && c.name.eq_ignore_ascii_case(name));
        if taken {
            return Err(EditError::NameTaken(name.to_string()));
        }
        Ok(name.to_string())
    }

    /// Adds an empty course at the end of the list and returns its index.
    pub fn add_course(&mut self, name: &str) -> Result<usize, EditError> {
        let name = self.check_name(name, None)?;
        self.courses.push(Course {
            name,
            controls: Vec::new(),
            length: None,
            climb: None,
            description_style: DescriptionStyle::Symbols,
            print_area: None,
        });
        Ok(self.courses.len() - 1)
    }

    pub fn rename_course(&mut self, course: usize, name: &str) -> Result<(), EditError> {
        self.check_course(course)?;
        let name = self.check_name(name, Some(course))?;
        let old = std::mem::replace(&mut self.courses[course].name, name.clone());
        self.extras.rename_course(&old, &name);
        Ok(())
    }

    /// Deletes a course. Its controls stay in the event.
    pub fn delete_course(&mut self, course: usize) -> Result<(), EditError> {
        self.check_course(course)?;
        let removed = self.courses.remove(course);
        self.extras.forget_course(&removed.name);
        Ok(())
    }

    pub fn set_description_style(
        &mut self,
        course: usize,
        style: DescriptionStyle,
    ) -> Result<(), EditError> {
        self.check_course(course)?;
        self.courses[course].description_style = style;
        Ok(())
    }

    /// The part of a course's list that normal controls can sit in: after
    /// the start and before the finish, as a range of places.
    fn free_places(&self, course: usize) -> std::ops::Range<usize> {
        let list = &self.courses[course].controls;
        let kind = |cc: &CourseControl| self.controls[cc.control].kind;
        let lo = usize::from(
            list.first()
                .is_some_and(|cc| kind(cc) == ControlKind::Start),
        );
        let hi = list.len()
            - usize::from(
                list.len() > lo
                    && list
                        .last()
                        .is_some_and(|cc| kind(cc) == ControlKind::Finish),
            );
        lo..hi
    }

    /// Puts `control` into a course at place `at` and returns the place it
    /// went to. A start always goes first, replacing the one the course
    /// has, and a finish last. Other controls go in at `at`, kept after the
    /// start and before the finish (so a place past the end means "just
    /// before the finish").
    pub fn insert_in_course(
        &mut self,
        course: usize,
        at: usize,
        control: usize,
    ) -> Result<usize, EditError> {
        self.check_course(course)?;
        self.check_control(control)?;
        let kind = self.controls[control].kind;
        let entry = CourseControl {
            control,
            map_exchange: kind == ControlKind::MapExchange,
            number_offset: None,
        };
        let free = self.free_places(course);
        let list = &mut self.courses[course].controls;
        let place = match kind {
            ControlKind::Start => {
                if free.start == 1 {
                    list[0] = entry;
                } else {
                    list.insert(0, entry);
                }
                0
            }
            ControlKind::Finish => {
                if free.end < list.len() {
                    *list.last_mut().expect("the finish is there") = entry;
                } else {
                    list.push(entry);
                }
                list.len() - 1
            }
            _ => {
                let place = at.clamp(free.start, free.end);
                list.insert(place, entry);
                place
            }
        };
        self.courses[course].length = None;
        Ok(place)
    }

    /// Adds `control` to the end of a course, before its finish.
    pub fn add_to_course(&mut self, course: usize, control: usize) -> Result<usize, EditError> {
        self.insert_in_course(course, usize::MAX, control)
    }

    /// Takes the entry at place `at` out of a course (the control stays in
    /// the event).
    pub fn remove_from_course(&mut self, course: usize, at: usize) -> Result<(), EditError> {
        self.check_course(course)?;
        if at >= self.courses[course].controls.len() {
            return Err(EditError::NoPlace(at));
        }
        let nth = self.courses[course].controls[..at]
            .iter()
            .filter(|cc| cc.control == self.courses[course].controls[at].control)
            .count();
        let removed = self.courses[course].controls.remove(at);
        let id = self.controls[removed.control].id;
        self.extras.drop_visit(&self.courses[course].name, id, nth);
        self.courses[course].length = None;
        Ok(())
    }

    /// Moves a normal control from place `from` to place `to` in a course.
    /// The start and finish stay where they are.
    pub fn move_in_course(
        &mut self,
        course: usize,
        from: usize,
        to: usize,
    ) -> Result<(), EditError> {
        self.check_course(course)?;
        let free = self.free_places(course);
        if !free.contains(&from) {
            return Err(if from < self.courses[course].controls.len() {
                EditError::Refused("the start and finish stay where they are")
            } else {
                EditError::NoPlace(from)
            });
        }
        let to = to.clamp(free.start, free.end - 1);
        let list = &mut self.courses[course].controls;
        let entry = list.remove(from);
        list.insert(to, entry);
        self.courses[course].length = None;
        Ok(())
    }

    /// The length of a leg in paper mm, bends included.
    fn leg_mm(&self, from: usize, to: usize) -> f64 {
        let mut points = vec![self.controls[from].position];
        points.extend_from_slice(self.leg_bends(from, to));
        points.push(self.controls[to].position);
        points.windows(2).map(|w| w[0].distance(w[1])).sum()
    }

    /// The run of a course as indices into `controls` (map issue points
    /// aren't run).
    fn run_of(&self, course: &Course) -> Vec<usize> {
        course
            .controls
            .iter()
            .map(|cc| cc.control)
            .filter(|&c| self.controls[c].kind != ControlKind::MapIssue)
            .collect()
    }

    /// The length of each leg of a course, in ground metres, from the map
    /// scale. `None` when the scale isn't known.
    pub fn leg_lengths_m(&self, course: usize) -> Option<Vec<f64>> {
        let course = self.courses.get(course)?;
        let k = self.map_scale? / 1000.0;
        Some(
            self.run_of(course)
                .windows(2)
                .map(|w| self.leg_mm(w[0], w[1]) * k)
                .collect(),
        )
    }

    /// The course length in metres: the one typed into the file if it has
    /// one, else measured along the legs. `None` without a map scale.
    pub fn course_length_m(&self, course: usize) -> Option<f64> {
        let c = self.courses.get(course)?;
        c.length
            .filter(|l| *l > 0.0)
            .or_else(|| Some(self.leg_lengths_m(course)?.iter().sum()))
    }

    /// The control nearest to `p`, if one is within `radius` mm.
    pub fn control_at(&self, p: Point, radius: f64) -> Option<usize> {
        self.nearest_control(p, radius, |_| true)
    }

    /// Like [`Event::control_at`], among the controls `allow` accepts.
    pub fn nearest_control(
        &self,
        p: Point,
        radius: f64,
        allow: impl Fn(usize) -> bool,
    ) -> Option<usize> {
        (0..self.controls.len())
            .filter(|&i| allow(i))
            .map(|i| (i, self.controls[i].position.distance(p)))
            .filter(|(_, d)| *d <= radius)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    }

    /// The leg of a course nearest to `p` within `radius` mm, as the place
    /// in the course of the control the leg starts at.
    pub fn nearest_leg(&self, course: usize, p: Point, radius: f64) -> Option<usize> {
        let list = &self.courses.get(course)?.controls;
        list.windows(2)
            .enumerate()
            .filter(|(_, w)| {
                let kind = |cc: &CourseControl| self.controls[cc.control].kind;
                kind(&w[0]) != ControlKind::MapIssue && kind(&w[1]) != ControlKind::MapIssue
            })
            .map(|(place, w)| {
                let mut points = vec![self.controls[w[0].control].position];
                points.extend_from_slice(self.leg_bends(w[0].control, w[1].control));
                points.push(self.controls[w[1].control].position);
                let d = points
                    .windows(2)
                    .map(|s| segment_distance(p, s[0], s[1]))
                    .fold(f64::INFINITY, f64::min);
                (place, d)
            })
            .filter(|(_, d)| *d <= radius)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(place, _)| place)
    }
}

/// An event being edited, with its undo and redo history. A snapshot of the
/// whole event is kept for every change; events are small.
#[derive(Clone, Debug)]
pub struct Editor {
    event: Event,
    undo: Vec<Event>,
    redo: Vec<Event>,
    /// Goes up with every change, undo and redo, so a screen can tell when
    /// to redraw.
    revision: u64,
    /// The event as last saved, to tell when it differs.
    saved: Event,
}

/// Most steps that can be undone.
const UNDO_LIMIT: usize = 200;

impl Editor {
    pub fn new(event: Event) -> Self {
        Editor {
            saved: event.clone(),
            event,
            undo: Vec::new(),
            redo: Vec::new(),
            revision: 0,
        }
    }

    pub fn event(&self) -> &Event {
        &self.event
    }

    pub fn into_event(self) -> Event {
        self.event
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Notes that the event as it is now has been saved.
    pub fn mark_saved(&mut self) {
        self.saved = self.event.clone();
    }

    /// True when the event differs from how it was loaded or last saved
    /// (undoing back to the saved state makes it clean again).
    pub fn is_dirty(&self) -> bool {
        self.event != self.saved
    }

    /// Runs one edit as a single undo step. If it fails, or changes
    /// nothing, there is no step and the event is as it was.
    pub fn edit<T>(
        &mut self,
        change: impl FnOnce(&mut Event) -> Result<T, EditError>,
    ) -> Result<T, EditError> {
        let before = self.event.clone();
        match change(&mut self.event) {
            Ok(value) => {
                if self.event != before {
                    self.undo.push(before);
                    if self.undo.len() > UNDO_LIMIT {
                        self.undo.remove(0);
                    }
                    self.redo.clear();
                    self.revision += 1;
                }
                Ok(value)
            }
            Err(e) => {
                self.event = before;
                Err(e)
            }
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Steps back. Returns false when there is nothing to undo.
    pub fn undo(&mut self) -> bool {
        let Some(previous) = self.undo.pop() else {
            return false;
        };
        self.redo.push(std::mem::replace(&mut self.event, previous));
        self.revision += 1;
        true
    }

    /// Steps forward again. Returns false when there is nothing to redo.
    pub fn redo(&mut self) -> bool {
        let Some(next) = self.redo.pop() else {
            return false;
        };
        self.undo.push(std::mem::replace(&mut self.event, next));
        self.revision += 1;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::course::LegShape;

    fn p(x: f64, y: f64) -> Point {
        Point::new(x, y)
    }

    /// A start, three controls and a finish, in course 0 in that order.
    fn sample() -> Event {
        let mut ev = Event {
            map_scale: Some(10000.0),
            ..Event::default()
        };
        let s = ev.add_control(ControlKind::Start, p(0.0, 0.0));
        let a = ev.add_control(ControlKind::Normal, p(10.0, 0.0));
        let b = ev.add_control(ControlKind::Normal, p(10.0, 10.0));
        let c = ev.add_control(ControlKind::Normal, p(0.0, 10.0));
        let f = ev.add_control(ControlKind::Finish, p(0.0, 20.0));
        let course = ev.add_course("A").unwrap();
        for control in [s, a, b, c, f] {
            ev.add_to_course(course, control).unwrap();
        }
        ev
    }

    fn codes(ev: &Event, course: usize) -> Vec<Option<&str>> {
        ev.courses[course]
            .controls
            .iter()
            .map(|cc| ev.controls[cc.control].code.as_deref())
            .collect()
    }

    #[test]
    fn controls_get_codes_from_31_that_are_never_reused_while_taken() {
        let mut ev = Event::default();
        let a = ev.add_control(ControlKind::Normal, p(0.0, 0.0));
        let b = ev.add_control(ControlKind::Normal, p(1.0, 0.0));
        let s = ev.add_control(ControlKind::Start, p(2.0, 0.0));
        assert_eq!(ev.controls[a].code.as_deref(), Some("31"));
        assert_eq!(ev.controls[b].code.as_deref(), Some("32"));
        assert_eq!(ev.controls[s].code, None);
        // A deleted code is given out again, lowest first.
        ev.delete_control(a).unwrap();
        let c = ev.add_control(ControlKind::Normal, p(3.0, 0.0));
        assert_eq!(ev.controls[c].code.as_deref(), Some("31"));
        // A code typed in by hand is skipped.
        ev.set_code(c, Some("33")).unwrap();
        let d = ev.add_control(ControlKind::Normal, p(4.0, 0.0));
        assert_eq!(ev.controls[d].code.as_deref(), Some("31"));
        let e = ev.add_control(ControlKind::Normal, p(5.0, 0.0));
        assert_eq!(ev.controls[e].code.as_deref(), Some("34"));
        // Ids are unique too.
        let mut ids: Vec<u32> = ev.controls.iter().map(|c| c.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), ev.controls.len());
    }

    #[test]
    fn a_new_finish_has_its_whole_row_description() {
        let mut ev = Event::default();
        let f = ev.add_control(ControlKind::Finish, p(0.0, 0.0));
        assert_eq!(ev.description_box(f, "all"), Some("14.3"));
        assert_eq!(ev.controls[f].code, None);
    }

    #[test]
    fn set_code_checks_uniqueness_and_kind() {
        let mut ev = sample();
        assert_eq!(
            ev.set_code(2, Some("31")),
            Err(EditError::CodeTaken("31".into()))
        );
        assert!(ev.set_code(2, Some(" 99 ")).is_ok());
        assert_eq!(ev.controls[2].code.as_deref(), Some("99"));
        // Setting a control's own code again is fine.
        assert!(ev.set_code(2, Some("99")).is_ok());
        assert!(ev.set_code(2, Some("")).is_ok());
        assert_eq!(ev.controls[2].code, None);
        assert!(matches!(
            ev.set_code(0, Some("5")),
            Err(EditError::Refused(_))
        ));
        assert_eq!(ev.set_code(99, None), Err(EditError::NoControl(99)));
    }

    #[test]
    fn moving_a_control_clears_typed_lengths_of_its_courses() {
        let mut ev = sample();
        ev.courses[0].length = Some(1234.0);
        let other = ev.add_course("B").unwrap();
        ev.courses[other].length = Some(99.0);
        ev.move_control(1, p(12.0, 1.0)).unwrap();
        assert_eq!(ev.controls[1].position, p(12.0, 1.0));
        assert_eq!(ev.courses[0].length, None);
        assert_eq!(ev.courses[other].length, Some(99.0));
        assert_eq!(
            ev.move_control(50, p(0.0, 0.0)),
            Err(EditError::NoControl(50))
        );
    }

    #[test]
    fn deleting_a_control_renumbers_courses_and_legs() {
        let mut ev = sample();
        let second = ev.add_course("B").unwrap();
        for c in [0, 2, 4] {
            ev.add_to_course(second, c).unwrap();
        }
        ev.legs.push(LegShape {
            from: 1,
            to: 2,
            bends: vec![p(5.0, 5.0)],
        });
        ev.legs.push(LegShape {
            from: 3,
            to: 4,
            bends: vec![p(1.0, 15.0)],
        });
        ev.delete_control(1).unwrap();
        assert_eq!(ev.controls.len(), 4);
        assert_eq!(ev.courses[0].controls.len(), 4);
        assert_eq!(
            codes(&ev, 0),
            [None, Some("32"), Some("33"), None],
            "the deleted control left course A"
        );
        // Course B kept its start, second control and finish, renumbered.
        let positions: Vec<Point> = ev.courses[1]
            .controls
            .iter()
            .map(|cc| ev.controls[cc.control].position)
            .collect();
        assert_eq!(positions, [p(0.0, 0.0), p(10.0, 10.0), p(0.0, 20.0)]);
        // The leg that touched the deleted control is gone, the other moved down.
        assert_eq!(ev.legs.len(), 1);
        assert_eq!((ev.legs[0].from, ev.legs[0].to), (2, 3));
        assert_eq!(ev.delete_control(9), Err(EditError::NoControl(9)));
    }

    #[test]
    fn description_boxes_are_kept_in_column_order() {
        let mut ev = sample();
        ev.set_description_box(1, "g", Some("11.1S")).unwrap();
        ev.set_description_box(1, "D", Some("5.9")).unwrap();
        ev.set_description_box(1, "C", Some("0.1N")).unwrap();
        let columns: Vec<&str> = ev.controls[1]
            .description
            .iter()
            .map(|b| b.column.as_str())
            .collect();
        assert_eq!(columns, ["C", "D", "G"]);
        // Replacing and clearing.
        ev.set_description_box(1, "D", Some("5.8")).unwrap();
        assert_eq!(ev.description_box(1, "D"), Some("5.8"));
        ev.set_description_box(1, "C", None).unwrap();
        assert_eq!(ev.description_box(1, "C"), None);
        // A whole-row description replaces the rest, and a column replaces it.
        ev.set_description_box(1, "all", Some("13.6")).unwrap();
        assert_eq!(ev.controls[1].description.len(), 1);
        ev.set_description_box(1, "D", Some("2.4")).unwrap();
        assert_eq!(ev.controls[1].description.len(), 1);
        assert_eq!(ev.description_box(1, "all"), None);
    }

    #[test]
    fn bad_description_input_is_refused_and_changes_nothing() {
        let mut ev = sample();
        let before = ev.clone();
        assert_eq!(
            ev.set_description_box(1, "B", Some("5.9")),
            Err(EditError::BadColumn("B".into()))
        );
        assert_eq!(
            ev.set_description_box(1, "D", Some("banana")),
            Err(EditError::BadRef("banana".into()))
        );
        assert_eq!(ev, before);
        assert!(is_valid_ref("11.2SE"));
        assert!(is_valid_ref("0.1N"));
        assert!(is_valid_ref("5.9"));
        assert!(!is_valid_ref("5"));
        assert!(!is_valid_ref(".9"));
        assert!(!is_valid_ref("5."));
        assert!(!is_valid_ref("5.9 x"));
        assert!(!is_valid_ref("5.9SEW"));
    }

    #[test]
    fn courses_are_created_renamed_and_deleted() {
        let mut ev = Event::default();
        assert_eq!(ev.new_course_name(), "Course 1");
        let a = ev.add_course("Long").unwrap();
        assert_eq!(
            ev.add_course("long"),
            Err(EditError::NameTaken("long".into()))
        );
        assert_eq!(ev.add_course("  "), Err(EditError::EmptyName));
        let b = ev.add_course(ev.new_course_name().as_str()).unwrap();
        assert_eq!(ev.courses[b].name, "Course 1");
        ev.rename_course(b, "Short").unwrap();
        assert_eq!(
            ev.rename_course(b, "LONG"),
            Err(EditError::NameTaken("LONG".into()))
        );
        // Renaming a course to its own name in other case is fine.
        ev.rename_course(a, "LONG").unwrap();
        assert_eq!(ev.courses[a].name, "LONG");
        assert_eq!(ev.rename_course(7, "x"), Err(EditError::NoCourse(7)));
        ev.delete_course(a).unwrap();
        assert_eq!(ev.courses.len(), 1);
        assert_eq!(ev.courses[0].name, "Short");
        assert_eq!(ev.delete_course(5), Err(EditError::NoCourse(5)));
    }

    #[test]
    fn controls_go_between_the_start_and_finish() {
        let mut ev = sample();
        let extra = ev.add_control(ControlKind::Normal, p(5.0, 5.0));
        // Appending goes before the finish.
        let place = ev.add_to_course(0, extra).unwrap();
        assert_eq!(place, 4);
        assert_eq!(ev.courses[0].controls.last().unwrap().control, 4);
        // Inserting at 0 can't go before the start.
        let again = ev.insert_in_course(0, 0, extra).unwrap();
        assert_eq!(again, 1);
        // Inserting in the middle.
        assert_eq!(ev.insert_in_course(0, 3, extra).unwrap(), 3);
        assert_eq!(ev.courses[0].controls.len(), 8);
        assert_eq!(ev.add_to_course(3, 0), Err(EditError::NoCourse(3)));
        assert_eq!(ev.add_to_course(0, 77), Err(EditError::NoControl(77)));
    }

    #[test]
    fn a_second_start_or_finish_replaces_the_first() {
        let mut ev = sample();
        let s2 = ev.add_control(ControlKind::Start, p(-5.0, 0.0));
        let f2 = ev.add_control(ControlKind::Finish, p(-5.0, 20.0));
        assert_eq!(ev.add_to_course(0, s2).unwrap(), 0);
        let last = ev.add_to_course(0, f2).unwrap();
        let list = &ev.courses[0].controls;
        assert_eq!(list.len(), 5);
        assert_eq!(list[0].control, s2);
        assert_eq!(list[last].control, f2);
        // A course with neither takes them in the right ends.
        let empty = ev.add_course("Empty").unwrap();
        let a = ev.add_control(ControlKind::Normal, p(1.0, 1.0));
        ev.add_to_course(empty, f2).unwrap();
        ev.add_to_course(empty, a).unwrap();
        ev.add_to_course(empty, s2).unwrap();
        let kinds: Vec<ControlKind> = ev.courses[empty]
            .controls
            .iter()
            .map(|cc| ev.controls[cc.control].kind)
            .collect();
        assert_eq!(
            kinds,
            [ControlKind::Start, ControlKind::Normal, ControlKind::Finish]
        );
    }

    #[test]
    fn removing_from_a_course_keeps_the_control() {
        let mut ev = sample();
        ev.courses[0].length = Some(5000.0);
        ev.remove_from_course(0, 2).unwrap();
        assert_eq!(ev.courses[0].controls.len(), 4);
        assert_eq!(ev.controls.len(), 5);
        assert_eq!(ev.courses[0].length, None);
        assert_eq!(ev.remove_from_course(0, 9), Err(EditError::NoPlace(9)));
        assert_eq!(ev.remove_from_course(4, 0), Err(EditError::NoCourse(4)));
    }

    #[test]
    fn reordering_never_moves_the_start_or_finish() {
        let mut ev = sample();
        // Start 31 32 33 Finish; move the last control to the front.
        ev.move_in_course(0, 3, 0).unwrap();
        assert_eq!(
            codes(&ev, 0),
            [None, Some("33"), Some("31"), Some("32"), None]
        );
        // Past the end stops before the finish.
        ev.move_in_course(0, 1, 99).unwrap();
        assert_eq!(
            codes(&ev, 0),
            [None, Some("31"), Some("32"), Some("33"), None]
        );
        assert!(matches!(
            ev.move_in_course(0, 0, 2),
            Err(EditError::Refused(_))
        ));
        assert!(matches!(
            ev.move_in_course(0, 4, 2),
            Err(EditError::Refused(_))
        ));
        assert_eq!(ev.move_in_course(0, 9, 2), Err(EditError::NoPlace(9)));
    }

    #[test]
    fn length_comes_from_the_legs_and_the_scale() {
        let mut ev = Event {
            map_scale: Some(10000.0),
            ..Event::default()
        };
        let s = ev.add_control(ControlKind::Start, p(0.0, 0.0));
        let a = ev.add_control(ControlKind::Normal, p(30.0, 40.0));
        let f = ev.add_control(ControlKind::Finish, p(30.0, 40.0 + 20.0));
        let c = ev.add_course("A").unwrap();
        for i in [s, a, f] {
            ev.add_to_course(c, i).unwrap();
        }
        // 50 mm + 20 mm at 1:10000 is 700 m.
        let legs = ev.leg_lengths_m(c).unwrap();
        assert!((legs[0] - 500.0).abs() < 1e-9 && (legs[1] - 200.0).abs() < 1e-9);
        assert!((ev.course_length_m(c).unwrap() - 700.0).abs() < 1e-9);
        // A bend lengthens the leg.
        ev.legs.push(LegShape {
            from: s,
            to: a,
            bends: vec![p(30.0, 0.0)],
        });
        assert!((ev.course_length_m(c).unwrap() - 900.0).abs() < 1e-9);
        // A typed-in length wins until the route changes.
        ev.courses[c].length = Some(1000.0);
        assert_eq!(ev.course_length_m(c), Some(1000.0));
        ev.move_control(a, p(30.0, 40.0)).unwrap();
        assert!((ev.course_length_m(c).unwrap() - 900.0).abs() < 1e-9);
        // No scale, no length. Climb is left empty.
        ev.map_scale = None;
        assert_eq!(ev.course_length_m(c), None);
        assert_eq!(ev.courses[c].climb, None);
        assert_eq!(ev.course_length_m(5), None);
    }

    #[test]
    fn finds_the_nearest_control_and_leg() {
        let ev = sample();
        assert_eq!(ev.control_at(p(10.4, 0.3), 1.0), Some(1));
        assert_eq!(ev.control_at(p(5.0, 5.0), 1.0), None);
        // The nearer of two in range wins.
        assert_eq!(ev.control_at(p(10.0, 5.0), 6.0), Some(1));
        assert_eq!(ev.nearest_control(p(8.0, 1.0), 20.0, |i| i != 1), Some(0));
        // Leg 0-1 runs along y = 0; leg 1-2 along x = 10.
        assert_eq!(ev.nearest_leg(0, p(5.0, 0.5), 1.0), Some(0));
        assert_eq!(ev.nearest_leg(0, p(10.5, 5.0), 1.0), Some(1));
        assert_eq!(ev.nearest_leg(0, p(5.0, 5.0), 1.0), None);
        assert_eq!(ev.nearest_leg(9, p(5.0, 0.0), 1.0), None);
    }

    #[test]
    fn undo_and_redo_step_through_edits() {
        let mut ed = Editor::new(sample());
        assert!(!ed.can_undo() && !ed.is_dirty());
        let a = ed
            .edit(|ev| Ok(ev.add_control(ControlKind::Normal, p(3.0, 3.0))))
            .unwrap();
        ed.edit(|ev| ev.add_to_course(0, a)).unwrap();
        ed.edit(|ev| ev.move_control(a, p(4.0, 4.0))).unwrap();
        assert!(ed.is_dirty());
        assert_eq!(ed.event().controls[a].position, p(4.0, 4.0));

        assert!(ed.undo());
        assert_eq!(ed.event().controls[a].position, p(3.0, 3.0));
        assert!(ed.undo());
        assert_eq!(ed.event().courses[0].controls.len(), 5);
        assert!(ed.undo());
        assert_eq!(ed.event().controls.len(), 5);
        assert!(!ed.undo(), "nothing left to undo");
        assert!(!ed.is_dirty(), "back where it was loaded");

        assert!(ed.redo() && ed.redo() && ed.redo());
        assert_eq!(ed.event().controls[a].position, p(4.0, 4.0));
        assert!(!ed.redo());

        // A new edit drops the redo history.
        ed.undo();
        ed.edit(|ev| ev.move_control(a, p(9.0, 9.0))).unwrap();
        assert!(!ed.can_redo());
    }

    #[test]
    fn a_refused_or_empty_edit_leaves_no_step() {
        let mut ed = Editor::new(sample());
        let r0 = ed.revision();
        assert!(ed.edit(|ev| ev.delete_control(99)).is_err());
        // An edit that fails half way changes nothing.
        let result = ed.edit(|ev| {
            ev.move_control(1, p(50.0, 50.0))?;
            ev.rename_course(9, "x")
        });
        assert!(result.is_err());
        assert_eq!(ed.event().controls[1].position, p(10.0, 0.0));
        // Setting a thing to what it already is changes nothing.
        ed.edit(|ev| ev.move_control(1, p(10.0, 0.0))).unwrap();
        assert!(!ed.can_undo());
        assert_eq!(ed.revision(), r0);
        assert!(!ed.is_dirty());
    }

    #[test]
    fn saving_clears_dirty_until_the_next_change() {
        let mut ed = Editor::new(Event::default());
        ed.edit(|ev| ev.add_course("A")).unwrap();
        assert!(ed.is_dirty());
        ed.mark_saved();
        assert!(!ed.is_dirty());
        ed.undo();
        assert!(ed.is_dirty());
        ed.redo();
        assert!(!ed.is_dirty());
    }

    #[test]
    fn undo_history_is_bounded() {
        let mut ed = Editor::new(Event::default());
        for i in 0..UNDO_LIMIT + 20 {
            ed.edit(|ev| Ok(ev.add_control(ControlKind::Normal, p(i as f64, 0.0))))
                .unwrap();
        }
        let mut steps = 0;
        while ed.undo() {
            steps += 1;
        }
        assert_eq!(steps, UNDO_LIMIT);
    }

    #[test]
    fn purple_pen_extras_follow_the_edits() {
        use crate::extras::{CourseRef, CourseSet, RawXml, Special};
        let mut ev = sample();
        let id = ev.controls[1].id;
        ev.extras.controls.insert(id, RawXml::new("control"));
        let mut leg = RawXml::new("leg");
        leg.children.push(RawXml::new("gaps"));
        ev.extras
            .legs
            .insert((ev.controls[1].id, ev.controls[2].id), leg);
        ev.extras.courses.insert("a".into(), RawXml::new("course"));
        let mut cc = RawXml::new("course-control");
        cc.set_attr("points", "10");
        ev.extras.course_controls.insert(("a".into(), id, 0), cc);
        ev.extras.specials.push(Special {
            kind: "descriptions".into(),
            points: vec![p(0.0, 0.0), p(5.0, 0.0)],
            courses: CourseSet::Only(vec![CourseRef {
                course: Some("A".into()),
                part: None,
            }]),
            template: RawXml::default(),
        });

        ev.rename_course(0, "Blue").unwrap();
        assert!(ev.extras.courses.contains_key("blue"));
        assert!(
            ev.extras
                .course_controls
                .contains_key(&("blue".into(), id, 0))
        );
        assert!(ev.extras.specials[0].courses.includes("blue"));

        // Taking the control out of the course forgets what was said of the visit.
        ev.remove_from_course(0, 1).unwrap();
        assert!(ev.extras.course_controls.is_empty());

        ev.delete_control(1).unwrap();
        assert!(ev.extras.controls.is_empty());
        assert!(ev.extras.legs.is_empty());

        ev.delete_course(0).unwrap();
        assert!(ev.extras.courses.is_empty());
        assert!(!ev.extras.specials[0].courses.includes("Blue"));
    }

    #[test]
    fn a_number_is_placed_by_its_distance_from_the_control() {
        let mut ev = sample();
        // Place 1 is the first control; the start has no number.
        ev.set_number_offset(0, 1, Some(p(-4.0, 3.0))).unwrap();
        assert_eq!(ev.courses[0].controls[1].number_offset, Some(p(-4.0, 3.0)));
        // Moving the control takes the number with it.
        ev.move_control(1, p(50.0, 50.0)).unwrap();
        assert_eq!(ev.courses[0].controls[1].number_offset, Some(p(-4.0, 3.0)));
        ev.set_number_offset(0, 1, None).unwrap();
        assert_eq!(ev.courses[0].controls[1].number_offset, None);
        assert_eq!(
            ev.set_number_offset(0, 0, Some(p(1.0, 1.0))),
            Err(EditError::Refused("only controls have numbers"))
        );
        assert_eq!(ev.set_number_offset(0, 9, None), Err(EditError::NoPlace(9)));
        assert_eq!(
            ev.set_number_offset(3, 1, None),
            Err(EditError::NoCourse(3))
        );
    }
}
