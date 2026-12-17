//! Courses: controls, the order they're visited in, and course-level
//! extras like uncrossable boundaries. Positions are paper mm in the same
//! space as the map.

use crate::extras::Extras;
use crate::geometry::{Point, Rect};
use crate::map::MapStandard;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlKind {
    Start,
    Normal,
    Finish,
    MapIssue,
    CrossingPoint,
    MapExchange,
}

/// One box of an IOF control description, e.g. box D = "5.20".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DescriptionBox {
    /// "C" to "H", or "all" for a whole-row special description.
    pub column: String,
    /// IOF 2004 reference, e.g. "5.20" or "11.1S".
    pub iof_ref: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Control {
    /// Identifier from the source file, unique within an event.
    pub id: u32,
    pub kind: ControlKind,
    /// The code on the punch unit, if it has one.
    pub code: Option<String>,
    pub position: Point,
    pub description: Vec<DescriptionBox>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DescriptionStyle {
    #[default]
    Symbols,
    Text,
    SymbolsAndText,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CourseControl {
    /// Index into [`Event::controls`].
    pub control: usize,
    /// The runner swaps maps after punching this control.
    pub map_exchange: bool,
    /// Where the setter put the control number, relative to the control.
    pub number_offset: Option<Point>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Course {
    pub name: String,
    /// In running order, start first and finish last.
    pub controls: Vec<CourseControl>,
    /// Course length in metres if the source file gave one.
    pub length: Option<f64>,
    /// Climb in metres if the source file gave one.
    pub climb: Option<f64>,
    pub description_style: DescriptionStyle,
    /// The part of the map printed for this course, in paper mm.
    pub print_area: Option<Rect>,
}

/// How a leg between two controls is drawn, when it isn't straight.
#[derive(Clone, Debug, PartialEq)]
pub struct LegShape {
    pub from: usize,
    pub to: usize,
    pub bends: Vec<Point>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Event {
    pub title: String,
    pub map_scale: Option<f64>,
    /// Default printed part of the map, in paper mm.
    pub print_area: Option<Rect>,
    pub standard: Option<MapStandard>,
    pub controls: Vec<Control>,
    pub courses: Vec<Course>,
    pub legs: Vec<LegShape>,
    /// Uncrossable boundaries drawn by the course setter. Crossing one is a DSQ.
    pub boundaries: Vec<Vec<Point>>,
    /// Out-of-bounds areas drawn by the course setter.
    pub out_of_bounds: Vec<Vec<Point>>,
    /// What a Purple Pen file holds that is not modelled above, so that
    /// writing the event again loses nothing.
    pub extras: Extras,
}

impl Event {
    /// The title as lines: Purple Pen writes `|` where a title breaks. The
    /// `title` field itself has the breaks as spaces.
    pub fn title_lines(&self) -> Vec<String> {
        self.raw_title()
            .split('|')
            .map(|l| l.trim().to_string())
            .filter(|l| !l.is_empty())
            .collect()
    }

    /// The title with its `|` breaks, as a Purple Pen file has it. If the
    /// title was changed since it was read, the breaks are gone.
    pub fn raw_title(&self) -> &str {
        match self.extras.title.as_deref() {
            Some(raw) if raw.replace('|', " ") == self.title => raw,
            _ => &self.title,
        }
    }

    pub fn course(&self, name: &str) -> Option<&Course> {
        self.courses
            .iter()
            .find(|c| c.name.eq_ignore_ascii_case(name))
    }

    pub fn leg_bends(&self, from: usize, to: usize) -> &[Point] {
        self.legs
            .iter()
            .find(|l| l.from == from && l.to == to)
            .map_or(&[], |l| &l.bends)
    }
}
