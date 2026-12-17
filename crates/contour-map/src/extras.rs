//! What a Purple Pen file holds that the course setter doesn't model, kept
//! so a file read and written again loses nothing: control gaps, punch
//! cards, where the description sheets sit, custom symbol text, the `|`
//! line breaks in the title, and anything newer versions of Purple Pen add.
//!
//! Elements are kept as [`RawXml`] templates. The writer starts from the
//! template of an object and puts what the setter knows on top of it, so
//! attributes and children it never heard of come out unchanged. Templates
//! are keyed by something that stays put while editing (a control's id, a
//! course's name), and the editing operations in `edit.rs` keep the keys
//! in step.

use std::collections::BTreeMap;

use crate::geometry::Point;

/// An XML element carried through unchanged.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RawXml {
    pub name: String,
    pub attrs: Vec<(String, String)>,
    /// The text directly inside the element. Kept exactly for an element
    /// with no children; empty otherwise.
    pub text: String,
    pub children: Vec<RawXml>,
}

impl RawXml {
    pub fn new(name: &str) -> Self {
        RawXml {
            name: name.to_string(),
            ..RawXml::default()
        }
    }

    pub fn attr(&self, key: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    /// Sets an attribute, keeping its place if it is there already.
    pub fn set_attr(&mut self, key: &str, value: impl Into<String>) {
        let value = value.into();
        match self.attrs.iter_mut().find(|(k, _)| k == key) {
            Some((_, v)) => *v = value,
            None => self.attrs.push((key.to_string(), value)),
        }
    }

    /// Sets an attribute only if it isn't there yet.
    pub fn default_attr(&mut self, key: &str, value: impl Into<String>) {
        if self.attr(key).is_none() {
            self.attrs.push((key.to_string(), value.into()));
        }
    }

    pub fn remove_attr(&mut self, key: &str) {
        self.attrs.retain(|(k, _)| k != key);
    }

    pub fn child(&self, name: &str) -> Option<&RawXml> {
        self.children.iter().find(|c| c.name == name)
    }

    /// The first child called `name`, added at the end if there is none.
    pub fn child_mut(&mut self, name: &str) -> &mut RawXml {
        let at = match self.children.iter().position(|c| c.name == name) {
            Some(at) => at,
            None => {
                self.children.push(RawXml::new(name));
                self.children.len() - 1
            }
        };
        &mut self.children[at]
    }

    pub fn remove_children(&mut self, name: &str) {
        self.children.retain(|c| c.name != name);
    }
}

/// A course a special object shows on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CourseRef {
    /// The course's name; `None` is Purple Pen's "all controls" view.
    pub course: Option<String>,
    /// One part of a course that has several, counting from 0.
    pub part: Option<u32>,
}

/// The courses a special object (a boundary, a description sheet...) is
/// on.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum CourseSet {
    #[default]
    All,
    Only(Vec<CourseRef>),
}

impl CourseSet {
    /// True when the object shows on the course called `name`.
    pub fn includes(&self, name: &str) -> bool {
        match self {
            CourseSet::All => true,
            CourseSet::Only(refs) => refs.iter().any(|r| {
                r.course
                    .as_deref()
                    .is_some_and(|c| c.eq_ignore_ascii_case(name))
            }),
        }
    }

    /// True when it shows on the all-controls view.
    pub fn includes_all_controls(&self) -> bool {
        match self {
            CourseSet::All => true,
            CourseSet::Only(refs) => refs.iter().any(|r| r.course.is_none()),
        }
    }

    pub(crate) fn rename(&mut self, from: &str, to: &str) {
        if let CourseSet::Only(refs) = self {
            for r in refs {
                if r.course
                    .as_deref()
                    .is_some_and(|c| c.eq_ignore_ascii_case(from))
                {
                    r.course = Some(to.to_string());
                }
            }
        }
    }

    pub(crate) fn forget(&mut self, name: &str) {
        if let CourseSet::Only(refs) = self {
            refs.retain(|r| {
                !r.course
                    .as_deref()
                    .is_some_and(|c| c.eq_ignore_ascii_case(name))
            });
        }
    }
}

/// A special object the setter doesn't draw or edit: a description sheet,
/// text, a line, an image, a first aid point...
#[derive(Clone, Debug, PartialEq)]
pub struct Special {
    /// Purple Pen's kind, such as `descriptions` or `text`.
    pub kind: String,
    pub points: Vec<Point>,
    pub courses: CourseSet,
    /// The element as read, without its locations and course list.
    pub template: RawXml,
}

/// Everything for the writer to carry along; see the module docs.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Extras {
    /// The `<event>` element as read, title left out.
    pub event: Option<RawXml>,
    /// The title as written in the file, `|` line breaks and all. The
    /// event's own title has them turned into spaces.
    pub title: Option<String>,
    /// The `<control>` elements, by control id.
    pub controls: BTreeMap<u32, RawXml>,
    /// The `<course>` elements, by lower-case course name.
    pub courses: BTreeMap<String, RawXml>,
    /// The `<course-control>` elements that hold anything besides the
    /// control and the next link: by lower-case course name, control id
    /// and which visit of that control in the course.
    pub course_controls: BTreeMap<(String, u32, usize), RawXml>,
    /// The `<leg>` elements (flagging, gaps), by the ids of the two
    /// controls.
    pub legs: BTreeMap<(u32, u32), RawXml>,
    /// Which courses each of [`crate::Event::boundaries`] is on. Missing
    /// entries mean all.
    pub boundary_courses: Vec<CourseSet>,
    /// The same for [`crate::Event::out_of_bounds`].
    pub out_of_bounds_courses: Vec<CourseSet>,
    pub specials: Vec<Special>,
}

/// The key a course is filed under in [`Extras`].
pub fn course_key(name: &str) -> String {
    name.trim().to_lowercase()
}

impl Extras {
    pub(crate) fn rename_course(&mut self, from: &str, to: &str) {
        let (from_key, to_key) = (course_key(from), course_key(to));
        if from_key != to_key {
            if let Some(t) = self.courses.remove(&from_key) {
                self.courses.insert(to_key.clone(), t);
            }
            let moved: Vec<_> = self
                .course_controls
                .keys()
                .filter(|k| k.0 == from_key)
                .cloned()
                .collect();
            for key in moved {
                if let Some(t) = self.course_controls.remove(&key) {
                    self.course_controls
                        .insert((to_key.clone(), key.1, key.2), t);
                }
            }
        }
        for set in self
            .boundary_courses
            .iter_mut()
            .chain(&mut self.out_of_bounds_courses)
        {
            set.rename(from, to);
        }
        for s in &mut self.specials {
            s.courses.rename(from, to);
        }
    }

    /// Forgets the template of one visit of a control to a course, which
    /// was taken out; later visits of it move up.
    pub(crate) fn drop_visit(&mut self, course: &str, control: u32, nth: usize) {
        let key = course_key(course);
        self.course_controls.remove(&(key.clone(), control, nth));
        let later: Vec<_> = self
            .course_controls
            .range((key.clone(), control, nth + 1)..=(key.clone(), control, usize::MAX))
            .map(|(k, _)| k.clone())
            .collect();
        for k in later {
            if let Some(t) = self.course_controls.remove(&k) {
                self.course_controls.insert((k.0, k.1, k.2 - 1), t);
            }
        }
    }

    pub(crate) fn forget_course(&mut self, name: &str) {
        let key = course_key(name);
        self.courses.remove(&key);
        self.course_controls.retain(|k, _| k.0 != key);
        for set in self
            .boundary_courses
            .iter_mut()
            .chain(&mut self.out_of_bounds_courses)
        {
            set.forget(name);
        }
        for s in &mut self.specials {
            s.courses.forget(name);
        }
    }
}
