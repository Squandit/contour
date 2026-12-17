//! The course setter: place controls on a map, build courses, write
//! control descriptions, and save them as a Purple Pen file or IOF XML.
//! Modelled on Purple Pen's layout: the map large in the middle (drag to
//! pan, wheel to zoom), the course list at the left, the selected course's
//! description sheet at the right.
//!
//! `Session` holds the event being edited and everything about how it is
//! shown, and does the editing; it has no Bevy systems in it. The systems
//! below it read the mouse and keyboard, move the map camera, draw the
//! course over the map as lines, and turn button presses into `Session`
//! calls. The panels are in `setter_ui`.
//!
//! The map is rendered once to a texture shown on a sprite, so panning and
//! zooming cost nothing. The course on top is drawn as gizmo lines, which
//! stay crisp at any zoom. A second camera draws the panels.
//!
//! Positions on the map are paper mm, y up, the same as the course file.
//! One world unit of the map camera is one mm.

use std::collections::HashSet;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bevy::camera::visibility::RenderLayers;
use bevy::camera::{ClearColorConfig, OrthographicProjection, ScalingMode, Viewport};
use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::input::mouse::{AccumulatedMouseScroll, MouseScrollUnit};
use bevy::prelude::*;
use bevy::tasks::futures::check_ready;
use bevy::tasks::{AsyncComputeTaskPool, Task};
use bevy::window::PrimaryWindow;
use contour_formats::files::{
    beside, clean_file_name, course_sources, default_save_name, iof_name_for, run_file, write_text,
};
use contour_map::Pick;
use contour_map::check::{FeatureIndex, Warning, description_warnings};
use contour_map::course::DescriptionStyle;
use contour_map::describe::{Picker, PickerRow};
use contour_map::{
    ControlKind, EditError, Editor, Event, Map, MapStandard, Point, Rect as MapRect,
};
use contour_render::{
    RenderOptions, SheetOptions, View, all_controls_lines, control_lines, control_radius,
    course_lines, draw_sheet, render_map, sheet_spans,
};
use contour_rules::{Race, course_summaries};

use crate::fade::{FadeTo, Then};
use crate::loaded::{CoursePick, LoadRequest};
use crate::loading::PendingLoad;
use crate::menu::Catalog;
use crate::setter_detail::{Detail, refresh_detail};
use crate::setter_picker::{Icons, picker_rows, sheet_rows, wheel_scroll};
use crate::setter_shapes::{Drawing, Pressed, Reshape, draw_handles};
use crate::setter_ui::{
    Act, EditRoot, EditView, PickAct, PickRoot, SheetPic, build_edit, build_pick,
};
use crate::textures::mipmapped_image;
use crate::ui_style::{PAPER_SHADE, UiInput, purple};
use crate::{Screen, SetterPage};

/// The render layer of the map camera, the map sprite and the course lines.
pub(crate) const MAP_LAYER: usize = 1;

/// Sizes of the panels around the map, in design pixels (see `ui_style`).
pub const TOP_H: f32 = 64.0;
pub const BOTTOM_H: f32 = 56.0;
pub const LEFT_W: f32 = 300.0;
pub const RIGHT_W: f32 = 540.0;

/// Longest side of the map texture, in pixels, and the most pixels per mm.
const MAP_TEXTURE_SIDE: f64 = 5000.0;
const MAP_PIXELS_PER_MM: f64 = 10.0;
/// Closest the map can be zoomed, in mm per screen pixel; the furthest is
/// a multiple of the fit.
const MIN_MM_PER_PX: f32 = 0.02;
const MAX_ZOOM_OUT: f32 = 4.0;
/// How much one notch of the wheel zooms.
const ZOOM_STEP: f32 = 0.87;
/// A press that moves less than this many pixels is a click.
const CLICK_PX: f32 = 4.0;
/// How close to a control a click counts as on it, in screen pixels at
/// least, and how close to a leg to insert into it.
pub const PICK_PX: f32 = 9.0;
const LEG_PX: f32 = 7.0;
/// Description columns, as the boxes of a control's description are listed.
pub use contour_map::describe::COLUMNS;
/// Height of a line in the symbol picker's list, and of the list itself,
/// in design pixels.
pub const PICKER_ROW_H: f32 = 48.0;
pub const PICKER_LIST_H: f32 = 700.0;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Tool {
    /// Click to select, drag a control to move it.
    Select,
    Control,
    Start,
    Finish,
    /// Draw an uncrossable boundary.
    Boundary,
    /// Draw an out-of-bounds area.
    OutOfBounds,
}

/// What the map shows.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Which {
    /// Every control of the event.
    All,
    Course(usize),
}

/// The control being edited, and its place in the course in view.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Sel {
    pub control: usize,
    pub place: Option<usize>,
}

/// What a line of typed text is for.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum EntryKind {
    Code(usize),
    CourseName(usize),
    SaveName,
}

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct TextEntry {
    pub kind: EntryKind,
    pub text: String,
}

impl TextEntry {
    pub fn prompt(&self) -> String {
        match &self.kind {
            EntryKind::Code(_) => "Control code".into(),
            EntryKind::CourseName(_) => "Course name".into(),
            EntryKind::SaveName => "File name".into(),
        }
    }
}

/// A question the setter waits to have answered.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum Confirm {
    /// Writing over a file this session hasn't written.
    Overwrite { path: PathBuf, iof: bool },
    /// Leaving with unsaved changes.
    Leave,
    /// Running a course leaves the setter, with unsaved changes.
    Run,
}

/// Where answering yes to a question takes the setter.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Leaving {
    /// Back to the pick page.
    Back,
    /// On to running the course.
    Run,
}

/// The setter's session, kept while a course is run so that the results
/// screen can offer "Back to setter" with the event, its undo history and
/// the view as they were.
#[derive(Resource)]
pub struct SetterReturn {
    session: Session,
    /// The map view: centre and paper mm per pixel.
    look: Option<(Vec2, f32)>,
}

/// Asks for the setter to open on the kept session instead of the pick
/// page.
#[derive(Resource)]
pub struct RestoreSetter;

/// The event being edited and how it is shown.
#[derive(Resource)]
pub struct Session {
    /// The map's name in the menus.
    pub name: String,
    pub map_path: PathBuf,
    pub map: Arc<Map>,
    pub standard: MapStandard,
    /// Ground metres per paper mm.
    pub k: f64,
    pub editor: Editor,
    pub view: Which,
    pub tool: Tool,
    pub sel: Option<Sel>,
    /// A leg, bend, boundary, area or corner selected instead of a control.
    pub picked: Option<Pick>,
    /// A boundary or area being drawn.
    pub drawing: Option<Drawing>,
    /// What the Save button writes, beside the map.
    pub save_name: String,
    /// Files written in this session, which may be written again without
    /// asking.
    written: HashSet<PathBuf>,
    pub status: String,
    pub entry: Option<TextEntry>,
    pub confirm: Option<Confirm>,
    /// The symbol picker, while a description box is being filled.
    pub picker: Option<PickerState>,
    /// How far the course list and the description sheet are scrolled, in
    /// design pixels.
    pub scroll_courses: f32,
    pub scroll_sheet: f32,
    pub scroll_warnings: f32,
    /// Where the map's features are, for checking descriptions against it.
    pub features: FeatureIndex,
}

/// The symbol picker open on a box of a control's description.
pub struct PickerState {
    pub control: usize,
    pub picker: Picker,
    /// How far the list is scrolled, in design pixels.
    pub scroll: f32,
}

impl PickerState {
    /// Scrolls the list just far enough to show the highlighted line.
    fn follow_highlight(&mut self) {
        let top = self.picker.highlight() as f32 * PICKER_ROW_H;
        let bottom = top + PICKER_ROW_H;
        if top < self.scroll {
            self.scroll = top;
        } else if bottom > self.scroll + PICKER_LIST_H {
            self.scroll = bottom - PICKER_LIST_H;
        }
    }
}

/// Index after stepping `by` through a list of `len` places, wrapping.
fn cycle(len: usize, current: usize, by: i32) -> usize {
    (current as i32 + by).rem_euclid(len as i32) as usize
}

impl Session {
    pub fn new(
        name: String,
        map_path: PathBuf,
        map: Arc<Map>,
        standard: MapStandard,
        event: Event,
        opened: Option<PathBuf>,
    ) -> Self {
        let first = if event.courses.is_empty() {
            Which::All
        } else {
            Which::Course(0)
        };
        let status = opened
            .as_deref()
            .map(|p| {
                format!(
                    "Opened {}. Saving writes a new file beside it.",
                    display_name(p)
                )
            })
            .unwrap_or_default();
        let features = FeatureIndex::new(&map, standard);
        Session {
            status,
            name,
            k: map.metres_per_mm(),
            save_name: default_save_name(opened.as_deref()),
            map_path,
            map,
            standard,
            editor: Editor::new(event),
            view: first,
            tool: Tool::Select,
            sel: None,
            picked: None,
            drawing: None,
            written: HashSet::new(),
            entry: None,
            confirm: None,
            picker: None,
            scroll_courses: 0.0,
            scroll_sheet: 0.0,
            scroll_warnings: 0.0,
            features,
        }
    }

    pub fn event(&self) -> &Event {
        self.editor.event()
    }

    /// The descriptions in view that the map doesn't bear out: those of
    /// the course in view, or of every control.
    pub fn warnings(&self) -> Vec<Warning> {
        let ev = self.event();
        let controls: Option<Vec<usize>> = self.course().map(|ci| {
            ev.courses[ci]
                .controls
                .iter()
                .map(|cc| cc.control)
                .collect()
        });
        description_warnings(
            &self.map,
            &self.features,
            ev,
            self.standard,
            controls.as_deref(),
        )
    }

    /// A click on a warning: selects its control and says the whole of it.
    pub fn show_warning(&mut self, control: usize, message: String) {
        if control < self.event().controls.len() {
            self.select(control);
            self.status = message;
        }
    }

    pub fn dirty(&self) -> bool {
        self.editor.is_dirty()
    }

    /// The course in view, if the view is a course.
    pub fn course(&self) -> Option<usize> {
        match self.view {
            Which::Course(i) if i < self.event().courses.len() => Some(i),
            _ => None,
        }
    }

    /// Everything the panels show, boiled down: when it changes they are
    /// rebuilt.
    pub fn ui_key(&self) -> u64 {
        let mut h = DefaultHasher::new();
        (
            self.editor.revision(),
            self.view,
            self.tool,
            self.sel,
            self.picked,
            self.drawing.as_ref().map(|d| d.points.len()),
            &self.entry,
            &self.status,
            &self.confirm,
        )
            .hash(&mut h);
        (
            &self.save_name,
            self.picker.as_ref().map(|p| (p.control, &p.picker)),
            self.dirty(),
            self.editor.can_undo(),
            self.editor.can_redo(),
        )
            .hash(&mut h);
        h.finish()
    }

    pub fn hint(&self) -> String {
        match self.tool {
            Tool::Select => {
                "Click a control to select it, drag to move it. Drag a leg to bend it, drag a \
                 number, bend or corner to move it. Drag the map to pan, wheel to zoom. \
                 Delete removes."
            }
            Tool::Control => {
                "Click the map to add a control. A click beside a leg puts it into that leg; \
                 a click on a control of another course adds that one."
            }
            Tool::Start => "Click the map to place the start.",
            Tool::Finish => "Click the map to place the finish.",
            Tool::Boundary => {
                "Click to draw an uncrossable boundary. Click the last point again or press \
                 Enter to finish, Esc to give up."
            }
            Tool::OutOfBounds => {
                "Click the corners of an out of bounds area. Click the last corner again or \
                 press Enter to finish, Esc to give up."
            }
        }
        .to_string()
    }

    fn fail(&mut self, e: EditError) {
        self.status = e.to_string();
    }

    fn first_place(&self, control: usize) -> Option<usize> {
        let ci = self.course()?;
        self.event().courses[ci]
            .controls
            .iter()
            .position(|cc| cc.control == control)
    }

    /// A click on a row of the description sheet: selects that control.
    pub fn select_place(&mut self, place: usize) {
        let Some(ci) = self.course() else {
            return;
        };
        let Some(cc) = self.event().courses[ci].controls.get(place) else {
            return;
        };
        self.sel = Some(Sel {
            control: cc.control,
            place: Some(place),
        });
        self.picked = None;
        self.status.clear();
    }

    pub fn select(&mut self, control: usize) {
        self.picked = None;
        self.sel = Some(Sel {
            control,
            place: self.first_place(control),
        });
    }

    pub fn set_view(&mut self, view: Which) {
        self.view = view;
        self.scroll_sheet = 0.0;
        self.sel = None;
        self.picked = None;
        self.drawing = None;
        self.status.clear();
    }

    pub fn set_tool(&mut self, tool: Tool) {
        if self.tool != tool {
            // Drawing stops with what has been drawn, if it is enough.
            self.finish_drawing();
            self.drawing = None;
        }
        self.tool = tool;
        if matches!(tool, Tool::Boundary | Tool::OutOfBounds) {
            self.sel = None;
            self.picked = None;
        }
        self.status.clear();
    }

    /// True when the map shows `control`: those of the course in view, or
    /// every control with an adding tool (so another course's can be
    /// added), or all of them in the all controls view.
    fn shown(&self, control: usize, with_others: bool) -> bool {
        let ev = self.event();
        if ev.controls[control].kind == ControlKind::MapIssue {
            return false;
        }
        match self.course() {
            None => true,
            Some(_) if with_others => true,
            Some(ci) => ev.courses[ci]
                .controls
                .iter()
                .any(|cc| cc.control == control),
        }
    }

    /// How close a click has to be to hit a control of this kind, in mm.
    fn hit_radius(&self, kind: ControlKind, mm_per_px: f32) -> f64 {
        (control_radius(kind, self.standard) + 0.5).max(f64::from(PICK_PX * mm_per_px))
    }

    /// The control under `p` among those shown, nearest first. With
    /// `kind` set, only controls of that kind (a normal control, a start).
    pub(crate) fn control_under(
        &self,
        p: Point,
        mm_per_px: f32,
        with_others: bool,
        kind: Option<ControlKind>,
    ) -> Option<usize> {
        let ev = self.event();
        (0..ev.controls.len())
            .filter(|&i| self.shown(i, with_others))
            .filter(|&i| {
                kind.is_none_or(|k| {
                    let ck = ev.controls[i].kind;
                    ck == k || (k == ControlKind::Normal && ck == ControlKind::MapExchange)
                })
            })
            .filter_map(|i| {
                let c = &ev.controls[i];
                let d = c.position.distance(p);
                (d <= self.hit_radius(c.kind, mm_per_px)).then_some((i, d))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    }

    /// A click with an adding tool: a new control (or the existing one
    /// under the click), added to the course in view.
    pub fn click_add(&mut self, p: Point, mm_per_px: f32) {
        let kind = match self.tool {
            Tool::Select | Tool::Boundary | Tool::OutOfBounds => return,
            Tool::Control => ControlKind::Normal,
            Tool::Start => ControlKind::Start,
            Tool::Finish => ControlKind::Finish,
        };
        let course = self.course();
        let existing = self.control_under(p, mm_per_px, true, Some(kind));
        if let Some(c) = existing {
            let in_course = course.is_some_and(|ci| {
                self.event().courses[ci]
                    .controls
                    .iter()
                    .any(|cc| cc.control == c)
            });
            if course.is_none() || (in_course && kind == ControlKind::Normal) {
                self.select(c);
                return;
            }
        }
        let leg_radius = f64::from(LEG_PX * mm_per_px).max(1.0);
        let result = self.editor.edit(|ev| {
            let (control, created) = match existing {
                Some(c) => (c, false),
                None => (ev.add_control(kind, p), true),
            };
            let place = match course {
                Some(ci) => {
                    let leg = (created && kind == ControlKind::Normal)
                        .then(|| ev.nearest_leg(ci, p, leg_radius))
                        .flatten();
                    Some(match leg {
                        Some(before) => ev.insert_in_course(ci, before + 1, control)?,
                        None => ev.add_to_course(ci, control)?,
                    })
                }
                None => None,
            };
            Ok((control, place))
        });
        match result {
            Ok((control, place)) => {
                self.sel = Some(Sel { control, place });
                self.status.clear();
            }
            Err(e) => self.fail(e),
        }
    }

    /// Ends a drag: the control goes where it was dropped.
    pub fn commit_move(&mut self, control: usize, to: Point) {
        if let Err(e) = self.editor.edit(|ev| ev.move_control(control, to)) {
            self.fail(e);
        }
    }

    /// Delete: takes the selected control out of the course in view, or
    /// out of the event in the all controls view.
    pub fn delete_selected(&mut self) {
        let Some(sel) = self.sel else {
            return;
        };
        match (self.course(), sel.place) {
            (Some(ci), Some(place)) => {
                match self.editor.edit(|ev| ev.remove_from_course(ci, place)) {
                    Ok(()) => self.sel = None,
                    Err(e) => self.fail(e),
                }
            }
            _ => self.delete_control(),
        }
    }

    /// Takes the selected control out of the event, and every course.
    pub fn delete_control(&mut self) {
        let Some(sel) = self.sel else {
            return;
        };
        match self.editor.edit(|ev| ev.delete_control(sel.control)) {
            Ok(()) => {
                self.sel = None;
                self.status.clear();
            }
            Err(e) => self.fail(e),
        }
    }

    /// Moves the selected control `by` places along the course.
    pub fn shift(&mut self, by: isize) {
        let (
            Some(ci),
            Some(Sel {
                control,
                place: Some(place),
            }),
        ) = (self.course(), self.sel)
        else {
            return;
        };
        let to = place.saturating_add_signed(by);
        match self.editor.edit(|ev| ev.move_in_course(ci, place, to)) {
            Ok(()) => {
                let list = &self.event().courses[ci].controls;
                let now = if list.get(to).is_some_and(|cc| cc.control == control) {
                    to
                } else {
                    place
                };
                self.sel = Some(Sel {
                    control,
                    place: Some(now),
                });
                self.status.clear();
            }
            Err(e) => self.fail(e),
        }
    }

    pub fn remove_from_course(&mut self) {
        let (
            Some(ci),
            Some(Sel {
                place: Some(place), ..
            }),
        ) = (self.course(), self.sel)
        else {
            return;
        };
        match self.editor.edit(|ev| ev.remove_from_course(ci, place)) {
            Ok(()) => self.sel = None,
            Err(e) => self.fail(e),
        }
    }

    /// Adds a course named "Course N" and asks for its real name.
    pub fn new_course(&mut self) {
        let name = self.event().new_course_name();
        match self.editor.edit(|ev| ev.add_course(&name)) {
            Ok(i) => {
                self.set_view(Which::Course(i));
                self.begin_entry(EntryKind::CourseName(i));
            }
            Err(e) => self.fail(e),
        }
    }

    pub fn delete_course(&mut self) {
        let Some(ci) = self.course() else {
            return;
        };
        match self.editor.edit(|ev| ev.delete_course(ci)) {
            Ok(()) => self.set_view(Which::All),
            Err(e) => self.fail(e),
        }
    }

    pub fn style_text(&self) -> &'static str {
        match self
            .course()
            .map(|c| self.event().courses[c].description_style)
        {
            Some(DescriptionStyle::Text) => "Text",
            Some(DescriptionStyle::SymbolsAndText) => "Symbols and text",
            _ => "Symbols",
        }
    }

    pub fn step_style(&mut self, by: i32) {
        let Some(ci) = self.course() else {
            return;
        };
        let all = [
            DescriptionStyle::Symbols,
            DescriptionStyle::Text,
            DescriptionStyle::SymbolsAndText,
        ];
        let now = all
            .iter()
            .position(|s| *s == self.event().courses[ci].description_style)
            .unwrap_or(0);
        let next = all[cycle(all.len(), now, by)];
        if let Err(e) = self.editor.edit(|ev| ev.set_description_style(ci, next)) {
            self.fail(e);
        }
    }

    pub fn undo(&mut self) {
        if self.editor.undo() {
            self.settle();
        }
    }

    pub fn redo(&mut self) {
        if self.editor.redo() {
            self.settle();
        }
    }

    /// Makes the view and selection valid again after undo or redo.
    fn settle(&mut self) {
        self.status.clear();
        self.entry = None;
        self.picker = None;
        self.drawing = None;
        self.picked = None;
        if let Which::Course(i) = self.view
            && i >= self.event().courses.len()
        {
            self.view = Which::All;
        }
        self.sel = match self.sel {
            Some(s) if s.control < self.event().controls.len() => Some(Sel {
                control: s.control,
                place: self.first_place(s.control),
            }),
            _ => None,
        };
    }

    // The description editor.

    /// Opens the symbol picker on a box of the selected control: an index
    /// into [`COLUMNS`].
    pub fn open_picker(&mut self, column: usize) {
        let (Some(sel), Some(name)) = (self.sel, COLUMNS.get(column)) else {
            return;
        };
        let current = self.event().description_box(sel.control, name);
        let picker = Picker::new(name, current);
        let mut state = PickerState {
            control: sel.control,
            picker,
            scroll: 0.0,
        };
        // Open with the current symbol in the middle of the list.
        state.follow_highlight();
        state.scroll = (state.picker.highlight() as f32 * PICKER_ROW_H
            - (PICKER_LIST_H - PICKER_ROW_H) / 2.0)
            .max(0.0);
        self.picker = Some(state);
        self.status.clear();
    }

    pub fn close_picker(&mut self) {
        self.picker = None;
    }

    /// Puts line `row` of the picker into the box and closes it.
    pub fn pick_row(&mut self, row: usize) {
        let Some(state) = &self.picker else {
            return;
        };
        let Some(choice) = state.picker.choice(row) else {
            return;
        };
        let (control, column) = (state.control, state.picker.column().to_string());
        self.picker = None;
        if let Err(e) = self
            .editor
            .edit(|ev| ev.set_description_box(control, &column, choice.as_deref()))
        {
            self.fail(e);
        }
    }

    /// A key for the open picker: typing searches, the arrows move the
    /// highlight, Enter picks it, Esc closes.
    pub fn picker_key(&mut self, key: &Key, text: Option<&str>) {
        let Some(state) = &mut self.picker else {
            return;
        };
        let page = (PICKER_LIST_H / PICKER_ROW_H) as isize - 1;
        match key {
            Key::Enter => {
                let row = state.picker.highlight();
                self.pick_row(row);
                return;
            }
            Key::Escape => {
                self.picker = None;
                return;
            }
            Key::Backspace => state.picker.backspace(),
            Key::ArrowDown => state.picker.move_highlight(1),
            Key::ArrowUp => state.picker.move_highlight(-1),
            Key::PageDown => state.picker.move_highlight(page),
            Key::PageUp => state.picker.move_highlight(-page),
            Key::Home => state.picker.home(),
            Key::End => state.picker.end(),
            _ => {
                for c in text.unwrap_or_default().chars() {
                    state.picker.type_char(c);
                }
            }
        }
        // Typing starts the list again from the top.
        if state.picker.highlight() == 0 {
            state.scroll = 0.0;
        }
        state.follow_highlight();
    }

    pub fn clear_boxes(&mut self) {
        let Some(sel) = self.sel else {
            return;
        };
        let result = self.editor.edit(|ev| {
            let columns: Vec<String> = ev.controls[sel.control]
                .description
                .iter()
                .map(|b| b.column.clone())
                .collect();
            for c in columns {
                ev.set_description_box(sel.control, &c, None)?;
            }
            Ok(())
        });
        if let Err(e) = result {
            self.fail(e);
        }
    }

    // Typed text.

    pub fn begin_entry(&mut self, kind: EntryKind) {
        let ev = self.event();
        let text = match &kind {
            EntryKind::Code(c) => ev.controls.get(*c).and_then(|c| c.code.clone()),
            EntryKind::CourseName(i) => ev.courses.get(*i).map(|c| c.name.clone()),
            EntryKind::SaveName => Some(self.save_name.clone()),
        }
        .unwrap_or_default();
        self.status.clear();
        self.entry = Some(TextEntry { kind, text });
    }

    /// Starts typing for a button that asks for text.
    pub fn begin_for(&mut self, act: Act) {
        let kind = match (act, self.sel, self.course()) {
            (Act::EditCode, Some(s), _) => EntryKind::Code(s.control),
            (Act::RenameCourse, _, Some(c)) => EntryKind::CourseName(c),
            (Act::SaveName, _, _) => EntryKind::SaveName,
            _ => return,
        };
        self.begin_entry(kind);
    }

    pub fn cancel_entry(&mut self) {
        self.entry = None;
        self.status.clear();
    }

    /// Applies the typed text. A refused entry stays open with the reason.
    pub fn commit_entry(&mut self) {
        let Some(entry) = self.entry.clone() else {
            return;
        };
        let text = entry.text.trim();
        let result: Result<(), String> = match entry.kind {
            EntryKind::Code(c) => self
                .editor
                .edit(|ev| ev.set_code(c, Some(text)))
                .map_err(|e| e.to_string()),
            EntryKind::CourseName(i) => self
                .editor
                .edit(|ev| ev.rename_course(i, text))
                .map_err(|e| e.to_string()),
            EntryKind::SaveName => match clean_file_name(text, "ppen") {
                Some(name) => {
                    self.save_name = name;
                    Ok(())
                }
                None => Err("That isn't a usable file name.".into()),
            },
        };
        match result {
            Ok(()) => {
                self.entry = None;
                self.status.clear();
            }
            Err(e) => self.status = e,
        }
    }

    pub fn type_char(&mut self, c: char) {
        if let Some(entry) = &mut self.entry
            && !c.is_control()
            && entry.text.chars().count() < 60
        {
            entry.text.push(c);
            self.status.clear();
        }
    }

    pub fn backspace(&mut self) {
        if let Some(entry) = &mut self.entry {
            entry.text.pop();
        }
    }

    // Files.

    fn map_file_name(&self) -> String {
        self.map_path
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
    }

    /// Writes `text` to `path` unless that would replace a file this
    /// session didn't write and `confirmed` is false, in which case the
    /// question is asked instead.
    fn write_file(&mut self, path: PathBuf, text: String, iof: bool, confirmed: bool) -> bool {
        if path.exists() && !confirmed && !self.written.contains(&path) {
            self.confirm = Some(Confirm::Overwrite { path, iof });
            return false;
        }
        match write_text(&path, &text) {
            Ok(()) => {
                self.status = format!("Saved {}", display_name(&path));
                self.written.insert(path);
                true
            }
            Err(e) => {
                self.status = format!("Couldn't save {}: {e}", display_name(&path));
                false
            }
        }
    }

    pub fn save(&mut self, confirmed: bool) {
        let path = beside(&self.map_path, &self.save_name);
        let text = contour_formats::ppen::write(self.event(), &self.map_file_name());
        if self.write_file(path, text, false, confirmed) {
            self.editor.mark_saved();
        }
    }

    pub fn export(&mut self, confirmed: bool) {
        let path = beside(&self.map_path, &iof_name_for(&self.save_name));
        let text = contour_formats::iof::write(self.event());
        self.write_file(path, text, true, confirmed);
    }

    /// Answers the question being asked. Returns where to go when the
    /// answer takes the setter somewhere else.
    pub fn answer(&mut self, yes: bool) -> Option<Leaving> {
        let confirm = self.confirm.take()?;
        if !yes {
            return None;
        }
        match confirm {
            Confirm::Overwrite { iof: false, .. } => self.save(true),
            Confirm::Overwrite { iof: true, .. } => self.export(true),
            Confirm::Leave => return Some(Leaving::Back),
            Confirm::Run => return Some(Leaving::Run),
        }
        None
    }

    /// Writes the course in view to a file in the temporary folder and
    /// asks for it to be loaded and run.
    pub fn run_request(&mut self) -> Result<PendingLoad, String> {
        let ci = self.course().ok_or("Pick a course to run.")?;
        Race::new(self.event(), ci, self.k).map_err(|e| {
            format!(
                "Course {} can't be run yet: {e}. It needs a start and a finish.",
                self.event().courses[ci].name
            )
        })?;
        let file = run_file(&self.name);
        let text = contour_formats::ppen::write(self.event(), &self.map_file_name());
        write_text(&file, &text).map_err(|e| format!("Couldn't write {}: {e}", file.display()))?;
        Ok(PendingLoad {
            request: LoadRequest {
                map: self.map_path.clone(),
                courses: Some(file),
                course: CoursePick::Index(ci),
                name: self.name.clone(),
            },
            course_name: Some(self.event().courses[ci].name.clone()),
        })
    }
}

fn display_name(path: &Path) -> String {
    path.file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
}

// The pick page.

/// Where the setter can start from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PickSource {
    File(PathBuf),
    Empty,
}

/// The map and course file picked on the pick page.
#[derive(Resource, Default)]
struct PickChoice {
    map: usize,
    source: usize,
    error: Option<String>,
}

/// Asks for the pick page to be drawn again.
#[derive(Resource)]
struct PickDirty;

fn sources_for(catalog: &Catalog, map: usize) -> Vec<PickSource> {
    let Some(listing) = catalog.0.get(map) else {
        return Vec::new();
    };
    let mut sources: Vec<PickSource> = course_sources(&listing.files.map)
        .into_iter()
        .map(PickSource::File)
        .collect();
    sources.push(PickSource::Empty);
    sources
}

/// The source to preselect for a map: its default course file.
fn default_source(catalog: &Catalog, map: usize) -> usize {
    let sources = sources_for(catalog, map);
    catalog
        .0
        .get(map)
        .and_then(|l| l.files.courses.as_ref())
        .and_then(|c| {
            sources
                .iter()
                .position(|s| *s == PickSource::File(c.clone()))
        })
        .unwrap_or(0)
}

fn open_session(catalog: &Catalog, choice: &PickChoice) -> Result<Session, String> {
    let listing = catalog
        .0
        .get(choice.map)
        .ok_or("That map isn't there any more.")?;
    let map = listing.map.clone().ok_or_else(|| {
        listing
            .problem
            .clone()
            .unwrap_or_else(|| "The map couldn't be read.".into())
    })?;
    let standard = listing
        .standard
        .unwrap_or_else(|| MapStandard::guess_from_scale(map.scale));
    let sources = sources_for(catalog, choice.map);
    let source = sources
        .get(choice.source)
        .ok_or("Pick where to start from.")?;
    let (mut event, opened) = match source {
        PickSource::File(path) => (
            contour_formats::read_event(path)
                .map_err(|e| format!("Can't read {}: {e}", display_name(path)))?,
            Some(path.clone()),
        ),
        PickSource::Empty => (
            Event {
                title: listing.files.name.clone(),
                ..Event::default()
            },
            None,
        ),
    };
    if event.map_scale.is_none() {
        event.map_scale = Some(map.scale);
    }
    if event.standard.is_none() {
        event.standard = Some(standard);
    }
    let standard = event.standard.unwrap_or(standard);
    Ok(Session::new(
        listing.files.name.clone(),
        listing.files.map.clone(),
        map,
        standard,
        event,
        opened,
    ))
}

fn build_pick_page(
    mut commands: Commands,
    old: Query<Entity, With<PickRoot>>,
    catalog: Option<Res<Catalog>>,
    choice: Res<PickChoice>,
) {
    commands.remove_resource::<PickDirty>();
    for e in &old {
        commands.entity(e).despawn();
    }
    let sources = catalog
        .as_deref()
        .map(|c| sources_for(c, choice.map))
        .unwrap_or_default();
    build_pick(
        &mut commands,
        catalog.as_deref(),
        choice.map,
        choice.source,
        &sources,
        choice.error.as_deref(),
    );
}

fn pick_input(
    mut commands: Commands,
    input: Res<UiInput>,
    acts: Query<&PickAct>,
    catalog: Option<Res<Catalog>>,
    mut choice: ResMut<PickChoice>,
    mut page: ResMut<NextState<SetterPage>>,
    mut fade: MessageWriter<FadeTo>,
) {
    if input.back {
        fade.write(FadeTo(Then::Screen(Screen::Menu)));
        return;
    }
    let Some(catalog) = catalog else {
        for e in &input.activated {
            if acts.get(*e) == Ok(&PickAct::Back) {
                fade.write(FadeTo(Then::Screen(Screen::Menu)));
            }
        }
        return;
    };
    for e in &input.activated {
        match acts.get(*e) {
            Ok(PickAct::Map(i)) => {
                if choice.map != *i {
                    choice.map = *i;
                    choice.source = default_source(&catalog, *i);
                }
                choice.error = None;
                commands.insert_resource(PickDirty);
            }
            Ok(PickAct::Source(i)) => {
                choice.source = *i;
                choice.error = None;
                commands.insert_resource(PickDirty);
            }
            Ok(PickAct::Open) => match open_session(&catalog, &choice) {
                Ok(session) => {
                    commands.insert_resource(session);
                    page.set(SetterPage::Edit);
                }
                Err(e) => {
                    choice.error = Some(e);
                    commands.insert_resource(PickDirty);
                }
            },
            Ok(PickAct::Back) => {
                fade.write(FadeTo(Then::Screen(Screen::Menu)));
            }
            Err(_) => {}
        }
    }
}

// The edit page.

/// The camera that draws the map and the course.
#[derive(Component)]
struct MapCamera;

/// The note shown while the map is being drawn.
#[derive(Component)]
struct MapNote;

/// The sprite showing the rendered map.
#[derive(Component)]
struct MapSprite;

/// The map being rendered in the background, and the part of the sheet it
/// covers (paper mm).
#[derive(Resource)]
struct MapJob(Task<(Image, MapRect)>);

/// Where the map camera looks.
#[derive(Resource, Default)]
pub(crate) struct MapView {
    pub(crate) center: Vec2,
    /// Paper mm per logical screen pixel.
    pub(crate) mm_per_px: f32,
    /// The mm_per_px that fits the whole map.
    fit: f32,
    /// The area to fit, once the map has been rendered.
    area: Option<MapRect>,
    pub(crate) fitted: bool,
    /// Pixels to the millimetre of the picture of the whole map.
    pub(crate) base_ppm: f64,
    /// Where to look once the map has been fitted: coming back from a run.
    restore: Option<(Vec2, f32)>,
}

/// What the left mouse button is doing.
#[derive(Resource, Default)]
enum Drag {
    #[default]
    None,
    /// Moving the map. A click that doesn't move deselects.
    Pan {
        last: Vec2,
        moved: f32,
        deselect: bool,
    },
    /// Moving a bend or a corner, or putting one in (`start` is where the
    /// leg or edge was grabbed); it lands where it is dropped.
    Reshape {
        what: Reshape,
        start: Point,
        grab: Point,
        at: Point,
        moved: f32,
    },
    /// Moving the number of a control; its centre lands where it is dropped.
    Number {
        place: usize,
        control: usize,
        grab: Point,
        at: Point,
        moved: f32,
    },
    /// Moving a control; it lands where it is dropped.
    Move {
        control: usize,
        /// Control position minus the mouse position, so it doesn't jump.
        grab: Point,
        at: Point,
        moved: f32,
    },
}

/// The description sheet last drawn, and what it was drawn for.
#[derive(Resource, Default)]
struct SheetCache {
    key: Option<(u64, usize)>,
    image: Option<SheetPic>,
}

/// The `ui_key` the panels were last built for.
#[derive(Resource, Default)]
struct BuiltKey(Option<u64>);

#[derive(Default, Reflect, GizmoConfigGroup)]
pub struct SetterGizmos;

pub struct SetterPlugin;

impl Plugin for SetterPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<PickChoice>()
            .init_resource::<MapView>()
            .init_resource::<Drag>()
            .init_resource::<SheetCache>()
            .init_resource::<BuiltKey>()
            .init_resource::<Icons>()
            .insert_gizmo_config(
                SetterGizmos,
                GizmoConfig {
                    render_layers: RenderLayers::layer(MAP_LAYER),
                    ..default()
                },
            )
            .add_systems(OnEnter(Screen::Menu), forget_kept_session)
            .add_systems(OnEnter(Screen::Setter), spawn_cameras)
            .add_systems(OnExit(Screen::Setter), leave_setter)
            .add_systems(OnEnter(SetterPage::Pick), open_pick)
            .add_systems(
                Update,
                (
                    pick_input,
                    mark_pick_dirty.run_if(resource_exists_and_changed::<Catalog>),
                    build_pick_page.run_if(resource_exists::<PickDirty>),
                )
                    .chain()
                    .run_if(in_state(SetterPage::Pick)),
            )
            .add_systems(OnEnter(SetterPage::Edit), enter_edit)
            .add_systems(OnExit(SetterPage::Edit), leave_edit)
            .add_systems(
                Update,
                (
                    rebuild_panels,
                    act_buttons,
                    keys,
                    install_map.run_if(resource_exists::<MapJob>),
                    layout_camera,
                    map_input,
                    refresh_detail.run_if(resource_exists::<Detail>),
                    picker_rows,
                    sheet_rows,
                    wheel_scroll,
                    draw_course,
                )
                    .chain()
                    .run_if(in_state(SetterPage::Edit).and_then(resource_exists::<Session>)),
            );
    }
}

fn spawn_cameras(mut commands: Commands) {
    commands.spawn((
        MapCamera,
        Camera2d,
        Camera {
            order: 0,
            clear_color: ClearColorConfig::Custom(PAPER_SHADE),
            ..default()
        },
        Projection::Orthographic(OrthographicProjection {
            scaling_mode: ScalingMode::FixedVertical {
                viewport_height: 100.0,
            },
            ..OrthographicProjection::default_2d()
        }),
        RenderLayers::layer(MAP_LAYER),
        DespawnOnExit(Screen::Setter),
    ));
    // The panels' camera, over the map's, clearing nothing.
    commands.spawn((
        Camera2d,
        Camera {
            order: 1,
            clear_color: ClearColorConfig::None,
            ..default()
        },
        IsDefaultUiCamera,
        DespawnOnExit(Screen::Setter),
    ));
}

/// A session kept for a way back that isn't taken is let go at the menu.
fn forget_kept_session(mut commands: Commands) {
    commands.remove_resource::<SetterReturn>();
    commands.remove_resource::<RestoreSetter>();
}

fn leave_setter(mut commands: Commands) {
    commands.remove_resource::<Session>();
    commands.remove_resource::<MapJob>();
}

fn open_pick(
    mut commands: Commands,
    catalog: Option<Res<Catalog>>,
    mut choice: ResMut<PickChoice>,
    mut focus: ResMut<crate::ui_style::Focus>,
    restore: Option<Res<RestoreSetter>>,
    kept: Option<Res<SetterReturn>>,
) {
    focus.at = None;
    commands.remove_resource::<RestoreSetter>();
    if restore.is_some() && kept.is_some() {
        // Back from a run: straight to editing, as it was left.
        commands.queue(|world: &mut World| {
            let Some(kept) = world.remove_resource::<SetterReturn>() else {
                return;
            };
            let mut session = kept.session;
            session.status = "Back from the run.".into();
            session.entry = None;
            session.confirm = None;
            session.picker = None;
            session.drawing = None;
            world.resource_mut::<MapView>().restore = kept.look;
            world.insert_resource(session);
            world
                .resource_mut::<NextState<SetterPage>>()
                .set(SetterPage::Edit);
        });
        return;
    }
    // Coming in fresh: nothing is kept from an earlier run.
    commands.remove_resource::<SetterReturn>();
    choice.error = None;
    if let Some(catalog) = catalog {
        if choice.map >= catalog.0.len() {
            choice.map = 0;
        }
        choice.source = default_source(&catalog, choice.map);
    }
    commands.insert_resource(PickDirty);
}

fn mark_pick_dirty(mut commands: Commands) {
    commands.insert_resource(PickDirty);
}

/// Starts rendering the map, and resets the view.
fn enter_edit(
    mut commands: Commands,
    session: Option<Res<Session>>,
    mut view: ResMut<MapView>,
    mut built: ResMut<BuiltKey>,
    mut drag: ResMut<Drag>,
    mut focus: ResMut<crate::ui_style::Focus>,
) {
    let restore = view.restore.take();
    *view = MapView::default();
    view.restore = restore;
    *drag = Drag::None;
    built.0 = None;
    focus.at = None;
    let Some(session) = session else {
        return;
    };
    let map = session.map.clone();
    let task = AsyncComputeTaskPool::get().spawn(async move {
        let area = map.terrain_bounds().grown(5.0);
        let longest = area.width().max(area.height()).max(1.0);
        let v = View {
            area,
            pixels_per_mm: (MAP_TEXTURE_SIDE / longest).min(MAP_PIXELS_PER_MM),
        };
        let pixmap = render_map(&map, &v, &RenderOptions::without_course_symbols());
        let (w, h) = (pixmap.width(), pixmap.height());
        (mipmapped_image(pixmap.take(), w, h), area)
    });
    commands.insert_resource(MapJob(task));
    commands.insert_resource(Detail::default());
    commands.spawn((
        MapNote,
        crate::ui_style::screen_root(
            5,
            Node {
                padding: UiRect {
                    left: px(LEFT_W + 40.0),
                    top: px(TOP_H + 40.0),
                    ..default()
                },
                ..default()
            },
        ),
        children![crate::ui_style::text(
            "Drawing the map...",
            crate::ui_style::BODY,
            crate::ui_style::MUTED
        )],
        DespawnOnExit(SetterPage::Edit),
    ));
}

fn leave_edit(
    mut commands: Commands,
    mut camera: Query<&mut Camera, With<MapCamera>>,
    mut sheet: ResMut<SheetCache>,
) {
    commands.remove_resource::<Session>();
    commands.remove_resource::<MapJob>();
    commands.remove_resource::<Detail>();
    *sheet = SheetCache::default();
    for mut c in &mut camera {
        c.viewport = None;
    }
}

/// Puts the finished map on a sprite.
fn install_map(
    mut commands: Commands,
    mut job: ResMut<MapJob>,
    mut images: ResMut<Assets<Image>>,
    mut view: ResMut<MapView>,
    note: Query<Entity, With<MapNote>>,
) {
    let Some((image, area)) = check_ready(&mut job.0) else {
        return;
    };
    commands.remove_resource::<MapJob>();
    for e in &note {
        commands.entity(e).despawn();
    }
    let centre = Vec2::new(
        ((area.min.x + area.max.x) / 2.0) as f32,
        ((area.min.y + area.max.y) / 2.0) as f32,
    );
    view.base_ppm = f64::from(image.width()) / area.width().max(1e-9);
    commands.spawn((
        MapSprite,
        Sprite {
            image: images.add(image),
            custom_size: Some(Vec2::new(area.width() as f32, area.height() as f32)),
            ..default()
        },
        Transform::from_xyz(centre.x, centre.y, -10.0),
        RenderLayers::layer(MAP_LAYER),
        DespawnOnExit(SetterPage::Edit),
    ));
    view.area = Some(area);
}

/// The hole in the panels the map shows through, in logical pixels: its
/// top left corner and size.
pub(crate) fn hole(window: &Window, ui_scale: f32) -> (Vec2, Vec2) {
    let min = Vec2::new(LEFT_W, TOP_H) * ui_scale;
    let size = Vec2::new(
        window.width() - (LEFT_W + RIGHT_W) * ui_scale,
        window.height() - (TOP_H + BOTTOM_H) * ui_scale,
    )
    .max(Vec2::splat(1.0));
    (min, size)
}

impl MapView {
    /// Paper mm under a window position.
    fn to_mm(&self, cursor: Vec2, min: Vec2, size: Vec2) -> Point {
        let rel = cursor - (min + size / 2.0);
        Point::new(
            f64::from(self.center.x + rel.x * self.mm_per_px),
            f64::from(self.center.y - rel.y * self.mm_per_px),
        )
    }
}

/// Fits the view to the map once it is rendered, then keeps the camera's
/// viewport, position and zoom in step with the panels and the view.
fn layout_camera(
    window: Single<&Window, With<PrimaryWindow>>,
    ui_scale: Res<UiScale>,
    mut view: ResMut<MapView>,
    camera: Single<(&mut Camera, &mut Transform, &mut Projection), With<MapCamera>>,
) {
    let (min, size) = hole(&window, ui_scale.0);
    if !view.fitted
        && let Some(area) = view.area
    {
        let fit = (area.width() as f32 / size.x).max(area.height() as f32 / size.y) * 1.03;
        view.fit = fit.max(MIN_MM_PER_PX);
        view.mm_per_px = view.fit;
        view.center = Vec2::new(
            ((area.min.x + area.max.x) / 2.0) as f32,
            ((area.min.y + area.max.y) / 2.0) as f32,
        );
        view.fitted = true;
        if let Some((centre, mm_per_px)) = view.restore.take() {
            view.center = centre;
            view.mm_per_px = mm_per_px.clamp(MIN_MM_PER_PX, view.fit * MAX_ZOOM_OUT);
        }
    }
    if view.mm_per_px <= 0.0 {
        view.mm_per_px = 0.3;
    }
    let (mut cam, mut transform, mut projection) = camera.into_inner();
    let scale = window.scale_factor();
    let position = (min * scale).round().as_uvec2();
    let physical = (size * scale).round().as_uvec2().max(UVec2::ONE);
    let same = cam
        .viewport
        .as_ref()
        .is_some_and(|v| v.physical_position == position && v.physical_size == physical);
    if !same {
        cam.viewport = Some(Viewport {
            physical_position: position,
            physical_size: physical,
            ..default()
        });
    }
    let wanted = Vec3::new(view.center.x, view.center.y, 0.0);
    if transform.translation != wanted {
        transform.translation = wanted;
    }
    if let Projection::Orthographic(o) = &mut *projection {
        let height = size.y * view.mm_per_px;
        let current = matches!(
            o.scaling_mode,
            ScalingMode::FixedVertical { viewport_height } if (viewport_height - height).abs() < 1e-4
        );
        if !current {
            o.scaling_mode = ScalingMode::FixedVertical {
                viewport_height: height,
            };
        }
    }
}

/// Pan, zoom, click to add or select, drag to move.
#[allow(clippy::too_many_arguments)] // Bevy systems take their data as parameters.
fn map_input(
    window: Single<&Window, With<PrimaryWindow>>,
    ui_scale: Res<UiScale>,
    mouse: Res<ButtonInput<MouseButton>>,
    scroll: Res<AccumulatedMouseScroll>,
    mut view: ResMut<MapView>,
    mut drag: ResMut<Drag>,
    mut session: ResMut<Session>,
) {
    let (min, size) = hole(&window, ui_scale.0);
    let cursor = window.cursor_position();
    let inside = cursor.is_some_and(|c| {
        c.x >= min.x && c.y >= min.y && c.x <= min.x + size.x && c.y <= min.y + size.y
    });
    let editing = session.entry.is_none() && session.confirm.is_none() && session.picker.is_none();

    // Zoom about the pointer.
    if let (true, Some(c)) = (inside, cursor)
        && scroll.delta.y != 0.0
        && view.fitted
    {
        let notches = match scroll.unit {
            MouseScrollUnit::Line => scroll.delta.y,
            MouseScrollUnit::Pixel => scroll.delta.y / 40.0,
        };
        let before = view.to_mm(c, min, size);
        view.mm_per_px = (view.mm_per_px * ZOOM_STEP.powf(notches))
            .clamp(MIN_MM_PER_PX, view.fit * MAX_ZOOM_OUT);
        let rel = c - (min + size / 2.0);
        view.center = Vec2::new(
            before.x as f32 - rel.x * view.mm_per_px,
            before.y as f32 + rel.y * view.mm_per_px,
        );
    }

    let Some(c) = cursor else {
        *drag = Drag::None;
        return;
    };
    let mm_per_px = view.mm_per_px;
    match &mut *drag {
        Drag::None => {
            if !inside {
                return;
            }
            let p = view.to_mm(c, min, size);
            if mouse.just_pressed(MouseButton::Right) || mouse.just_pressed(MouseButton::Middle) {
                *drag = Drag::Pan {
                    last: c,
                    moved: 0.0,
                    deselect: false,
                };
            } else if mouse.just_pressed(MouseButton::Left) && editing {
                if session.tool == Tool::Select {
                    match session.press(p, mm_per_px) {
                        Pressed::Control(control) => {
                            let here = session.event().controls[control].position;
                            *drag = Drag::Move {
                                control,
                                grab: here - p,
                                at: here,
                                moved: 0.0,
                            };
                        }
                        Pressed::Number {
                            place,
                            control,
                            grab,
                        } => {
                            *drag = Drag::Number {
                                place,
                                control,
                                grab,
                                at: p + grab,
                                moved: 0.0,
                            };
                        }
                        Pressed::Reshape { what, grab } => {
                            *drag = Drag::Reshape {
                                what,
                                start: p,
                                grab,
                                at: p + grab,
                                moved: 0.0,
                            };
                        }
                        Pressed::Picked => {
                            *drag = Drag::Pan {
                                last: c,
                                moved: 0.0,
                                deselect: false,
                            };
                        }
                        Pressed::Nothing => {
                            *drag = Drag::Pan {
                                last: c,
                                moved: 0.0,
                                deselect: true,
                            };
                        }
                    }
                } else if matches!(session.tool, Tool::Boundary | Tool::OutOfBounds) {
                    session.click_draw(p, mm_per_px);
                } else {
                    session.click_add(p, mm_per_px);
                }
            } else if mouse.just_pressed(MouseButton::Left) {
                *drag = Drag::Pan {
                    last: c,
                    moved: 0.0,
                    deselect: false,
                };
            }
        }
        Drag::Pan {
            last,
            moved,
            deselect,
        } => {
            let any = mouse.pressed(MouseButton::Left)
                || mouse.pressed(MouseButton::Right)
                || mouse.pressed(MouseButton::Middle);
            let delta = c - *last;
            *last = c;
            *moved += delta.length();
            view.center -= Vec2::new(delta.x, -delta.y) * mm_per_px;
            if !any {
                if *deselect && *moved < CLICK_PX {
                    session.sel = None;
                    session.picked = None;
                    session.status.clear();
                }
                *drag = Drag::None;
            }
        }
        Drag::Reshape {
            what,
            start,
            grab,
            at,
            moved,
        } => {
            let p = view.to_mm(c, min, size);
            let target = p + *grab;
            *moved += (target.distance(*at) as f32) / mm_per_px.max(1e-6);
            *at = target;
            if !mouse.pressed(MouseButton::Left) {
                let (what, start, at, moved) = (*what, *start, *at, *moved);
                *drag = Drag::None;
                if moved >= CLICK_PX {
                    session.commit_reshape(what, start, at);
                }
            }
        }
        Drag::Number {
            place,
            control,
            grab,
            at,
            moved,
        } => {
            let p = view.to_mm(c, min, size);
            let target = p + *grab;
            *moved += (target.distance(*at) as f32) / mm_per_px.max(1e-6);
            *at = target;
            if !mouse.pressed(MouseButton::Left) {
                let (place, control, at, moved) = (*place, *control, *at, *moved);
                *drag = Drag::None;
                if moved >= CLICK_PX {
                    session.commit_number(place, control, at);
                }
            }
        }
        Drag::Move {
            control,
            grab,
            at,
            moved,
        } => {
            let p = view.to_mm(c, min, size);
            let target = p + *grab;
            *moved += (target.distance(*at) as f32) / mm_per_px.max(1e-6);
            *at = target;
            if !mouse.pressed(MouseButton::Left) {
                let (control, at, moved) = (*control, *at, *moved);
                *drag = Drag::None;
                if moved >= CLICK_PX {
                    session.commit_move(control, at);
                }
            }
        }
    }
}

/// Typing, shortcuts. Runs before the mouse so a key press can't also
/// act on a click.
fn keys(
    keys: Res<ButtonInput<KeyCode>>,
    mut typed: MessageReader<KeyboardInput>,
    mut session: ResMut<Session>,
    mut page: ResMut<NextState<SetterPage>>,
) {
    if session.picker.is_some() {
        for ev in typed.read() {
            if ev.state == ButtonState::Pressed {
                session.picker_key(&ev.logical_key, ev.text.as_deref());
            }
        }
        return;
    }
    if session.entry.is_some() {
        for ev in typed.read() {
            if ev.state != ButtonState::Pressed {
                continue;
            }
            match &ev.logical_key {
                Key::Enter => session.commit_entry(),
                Key::Escape => session.cancel_entry(),
                Key::Backspace => session.backspace(),
                _ => {
                    if let Some(text) = &ev.text {
                        for c in text.chars() {
                            session.type_char(c);
                        }
                    }
                }
            }
        }
        return;
    }
    typed.clear();
    let pressed = |codes: &[KeyCode]| codes.iter().any(|k| keys.just_pressed(*k));
    let ctrl = keys.pressed(KeyCode::ControlLeft)
        || keys.pressed(KeyCode::ControlRight)
        || keys.pressed(KeyCode::SuperLeft)
        || keys.pressed(KeyCode::SuperRight);
    let shift = keys.pressed(KeyCode::ShiftLeft) || keys.pressed(KeyCode::ShiftRight);
    if session.confirm.is_some() {
        if pressed(&[KeyCode::Escape]) {
            session.confirm = None;
        }
        return;
    }
    if ctrl {
        if pressed(&[KeyCode::KeyZ]) {
            if shift {
                session.redo();
            } else {
                session.undo();
            }
        } else if pressed(&[KeyCode::KeyY]) {
            session.redo();
        } else if pressed(&[KeyCode::KeyS]) {
            session.save(false);
        }
        return;
    }
    let tools = [
        (&[KeyCode::Digit1, KeyCode::Numpad1][..], Tool::Select),
        (&[KeyCode::Digit2, KeyCode::Numpad2][..], Tool::Control),
        (&[KeyCode::Digit3, KeyCode::Numpad3][..], Tool::Start),
        (&[KeyCode::Digit4, KeyCode::Numpad4][..], Tool::Finish),
        (&[KeyCode::Digit5, KeyCode::Numpad5][..], Tool::Boundary),
        (&[KeyCode::Digit6, KeyCode::Numpad6][..], Tool::OutOfBounds),
    ];
    for (codes, tool) in tools {
        if pressed(codes) {
            session.set_tool(tool);
        }
    }
    if pressed(&[KeyCode::Delete, KeyCode::Backspace]) {
        if session.picked.is_some() {
            session.delete_picked();
        } else {
            session.delete_selected();
        }
    }
    if pressed(&[KeyCode::Enter, KeyCode::NumpadEnter]) {
        session.finish_drawing();
    }
    if pressed(&[KeyCode::BracketLeft]) {
        session.shift(-1);
    }
    if pressed(&[KeyCode::BracketRight]) {
        session.shift(1);
    }
    if pressed(&[KeyCode::Escape]) {
        if session.drawing.is_some() {
            session.cancel_drawing();
        } else if session.tool != Tool::Select {
            session.set_tool(Tool::Select);
        } else if session.sel.is_some() || session.picked.is_some() {
            session.sel = None;
            session.picked = None;
        } else if session.dirty() {
            session.confirm = Some(Confirm::Leave);
        } else {
            page.set(SetterPage::Pick);
        }
    }
}

/// Button presses and steppers on the edit page.
#[allow(clippy::too_many_arguments)] // Bevy systems take their data as parameters.
fn act_buttons(
    mut commands: Commands,
    input: Res<UiInput>,
    acts: Query<&Act>,
    mut session: ResMut<Session>,
    mut page: ResMut<NextState<SetterPage>>,
    mut fade: MessageWriter<FadeTo>,
) {
    // The picker owns the keyboard; its buttons are the only ones to answer.
    if session.picker.is_some() {
        for e in &input.activated {
            if acts.get(*e) == Ok(&Act::ClosePicker) {
                session.close_picker();
            }
        }
        return;
    }
    // Typing owns the keyboard, including Enter on a focused button.
    if session.entry.is_some() {
        return;
    }
    for &(entity, by) in &input.steps {
        if acts.get(entity) == Ok(&Act::Style) {
            session.step_style(by);
        }
    }
    for e in &input.activated {
        let Ok(act) = acts.get(*e).copied() else {
            continue;
        };
        match act {
            Act::Tool(t) => session.set_tool(t),
            Act::Undo => session.undo(),
            Act::Redo => session.redo(),
            Act::Save => session.save(false),
            Act::SaveName | Act::EditCode | Act::RenameCourse => session.begin_for(act),
            Act::Export => session.export(false),
            Act::Run => {
                if session.dirty() {
                    session.confirm = Some(Confirm::Run);
                } else {
                    run(&mut session, &mut commands, &mut fade);
                }
            }
            Act::Back => {
                if session.dirty() {
                    session.confirm = Some(Confirm::Leave);
                } else {
                    page.set(SetterPage::Pick);
                }
            }
            Act::ViewAll => session.set_view(Which::All),
            Act::ViewCourse(i) => session.set_view(Which::Course(i)),
            Act::NewCourse => session.new_course(),
            Act::DeleteCourse => session.delete_course(),
            Act::Earlier => session.shift(-1),
            Act::Later => session.shift(1),
            Act::RemoveFromCourse => session.remove_from_course(),
            Act::DeleteControl => session.delete_control(),
            Act::ClearBoxes => session.clear_boxes(),
            Act::ResetNumber => session.reset_number(),
            Act::Warning(i) => {
                if let Some(w) = session.warnings().get(i).cloned() {
                    session.show_warning(w.control, w.message);
                }
            }
            Act::Straighten => session.straighten(),
            Act::DeletePicked => session.delete_picked(),
            Act::ShapeOnly(only) => session.restrict_shape(only),
            Act::Box(column) => session.open_picker(column),
            Act::Yes => match session.answer(true) {
                Some(Leaving::Back) => page.set(SetterPage::Pick),
                Some(Leaving::Run) => run(&mut session, &mut commands, &mut fade),
                None => {}
            },
            Act::No => {
                session.answer(false);
            }
            Act::Style | Act::ClosePicker => {}
        }
    }
}

/// Writes the course and starts loading it to run.
fn run(session: &mut Session, commands: &mut Commands, fade: &mut MessageWriter<FadeTo>) {
    match session.run_request() {
        Ok(pending) => {
            commands.insert_resource(pending);
            fade.write(FadeTo(Then::Screen(Screen::Loading)));
            // The session is kept for the way back from the results.
            commands.queue(|world: &mut World| {
                let look = world
                    .get_resource::<MapView>()
                    .filter(|v| v.fitted)
                    .map(|v| (v.center, v.mm_per_px));
                if let Some(session) = world.remove_resource::<Session>() {
                    world.insert_resource(SetterReturn { session, look });
                }
            });
        }
        Err(e) => session.status = e,
    }
}

/// Redraws the panels when what they show has changed.
fn rebuild_panels(
    mut commands: Commands,
    session: Res<Session>,
    mut built: ResMut<BuiltKey>,
    mut sheet: ResMut<SheetCache>,
    mut images: ResMut<Assets<Image>>,
    mut icons: ResMut<Icons>,
    old: Query<Entity, With<EditRoot>>,
) {
    let key = session.ui_key();
    if built.0 == Some(key) && !old.is_empty() {
        return;
    }
    built.0 = Some(key);
    for e in &old {
        commands.entity(e).despawn();
    }
    let ev = session.event();
    let summaries = course_summaries(ev, session.k);

    let course = session.course();
    let sheet_key = course.map(|ci| (session.editor.revision(), ci));
    if sheet.key != sheet_key || (course.is_some() && sheet.image.is_none()) {
        sheet.key = sheet_key;
        sheet.image = course.map(|ci| {
            let c = &ev.courses[ci];
            // One column, which scrolls; the rows are found by their heights.
            let opts = SheetOptions {
                cell_px: 64.0,
                columns: 1,
                style: c.description_style,
            };
            let spans = sheet_spans(ev, c, &opts);
            let pixmap = draw_sheet(ev, c, &opts);
            let (w, h) = (pixmap.width(), pixmap.height());
            let tall = h.max(1) as f32;
            SheetPic {
                image: images.add(mipmapped_image(pixmap.take(), w, h)),
                aspect: w as f32 / tall,
                rows: spans
                    .rows
                    .iter()
                    .map(|r| (r.place, r.top / tall, (r.bottom - r.top) / tall))
                    .collect(),
            }
        });
    }
    // The symbols in the selected control's boxes, and in the picker.
    let box_icons: Vec<Option<Handle<Image>>> = match session.sel {
        Some(sel) => COLUMNS
            .iter()
            .map(|c| {
                ev.description_box(sel.control, c)
                    .map(|r| icons.get(&mut images, r))
            })
            .collect(),
        None => Vec::new(),
    };
    let picker_icons: Vec<Option<Handle<Image>>> = match &session.picker {
        Some(state) => state
            .picker
            .rows()
            .iter()
            .map(|row| match row {
                PickerRow::Symbol(s) => Some(icons.get(&mut images, s.iof_ref)),
                PickerRow::Typed(t) => Some(icons.get(&mut images, t)),
                PickerRow::Clear => None,
            })
            .collect(),
        None => Vec::new(),
    };
    let warnings = session.warnings();
    build_edit(
        &mut commands,
        &EditView {
            warnings: &warnings,
            session: &session,
            summaries: &summaries,
            sheet: sheet.image.as_ref(),
            box_icons: &box_icons,
            picker_icons: &picker_icons,
        },
    );
}

fn vec2(p: Point) -> Vec2 {
    Vec2::new(p.x as f32, p.y as f32)
}

/// Draws the course over the map as lines.
fn draw_course(
    mut gizmos: Gizmos<SetterGizmos>,
    session: Res<Session>,
    drag: Res<Drag>,
    view: Res<MapView>,
    window: Single<&Window, With<PrimaryWindow>>,
    ui_scale: Res<UiScale>,
) {
    let line = |gizmos: &mut Gizmos<SetterGizmos>, points: &[Point], color: Color| {
        gizmos.linestrip_2d(points.iter().map(|p| vec2(*p)), color);
    };
    // A control, bend or corner being dragged is shown where it is dropped.
    let moved;
    let ev: &Event = match &*drag {
        Drag::Move { control, at, .. } => {
            let mut copy = session.event().clone();
            let _ = copy.move_control(*control, *at);
            moved = copy;
            &moved
        }
        Drag::Reshape {
            what,
            start,
            at,
            moved: far,
            ..
        } if *far >= CLICK_PX => {
            let mut copy = session.event().clone();
            let _ = what.apply(&mut copy, *start, *at);
            moved = copy;
            &moved
        }
        Drag::Number {
            place,
            control,
            at,
            moved: far,
            ..
        } if *far >= CLICK_PX => {
            let mut copy = session.event().clone();
            if let Some(ci) = session.course() {
                let offset = *at - copy.controls[*control].position;
                let _ = copy.set_number_offset(ci, *place, Some(offset));
            }
            moved = copy;
            &moved
        }
        _ => session.event(),
    };
    let standard = session.standard;
    let ink = purple();
    let mine = ink.with_alpha(0.95);
    let others = Color::srgba(0.45, 0.45, 0.45, 0.75);

    match session.course() {
        Some(ci) => {
            if session.tool != Tool::Select {
                let in_course: HashSet<usize> = ev.courses[ci]
                    .controls
                    .iter()
                    .map(|cc| cc.control)
                    .collect();
                for (i, c) in ev.controls.iter().enumerate() {
                    if in_course.contains(&i) || c.kind == ControlKind::MapIssue {
                        continue;
                    }
                    let label = c.code.as_deref().unwrap_or_default();
                    for l in control_lines(c, label, None, None, standard) {
                        line(&mut gizmos, &l, others);
                    }
                }
            }
            for l in course_lines(ev, &ev.courses[ci], standard) {
                line(&mut gizmos, &l, mine);
            }
        }
        None => {
            for l in all_controls_lines(ev, standard) {
                line(&mut gizmos, &l, mine);
            }
        }
    }

    if let Some(sel) = session.sel
        && let Some(c) = ev.controls.get(sel.control)
    {
        let r = control_radius(c.kind, standard) + 1.2;
        let ring = contour_render::circle_line(c.position, r);
        line(&mut gizmos, &ring, Color::srgb(0.1, 0.1, 0.1));
    }

    // Where the pointer is on the map, if it is over it.
    let (min, size) = hole(&window, ui_scale.0);
    let cursor = window
        .cursor_position()
        .filter(|c| c.x >= min.x && c.y >= min.y && c.x <= min.x + size.x && c.y <= min.y + size.y)
        .filter(|_| view.fitted && session.entry.is_none() && session.picker.is_none())
        .map(|c| view.to_mm(c, min, size));

    draw_handles(&mut gizmos, &session, ev, cursor, view.mm_per_px, ink);

    // What a click would place, following the pointer.
    if matches!(session.tool, Tool::Control | Tool::Start | Tool::Finish)
        && matches!(*drag, Drag::None)
        && let Some(position) = cursor
    {
        let kind = match session.tool {
            Tool::Start => ControlKind::Start,
            Tool::Finish => ControlKind::Finish,
            _ => ControlKind::Normal,
        };
        let ghost = contour_map::Control {
            id: 0,
            kind,
            code: None,
            position,
            description: Vec::new(),
        };
        for l in control_lines(&ghost, "", None, None, standard) {
            line(&mut gizmos, &l, ink.with_alpha(0.5));
        }
    }
}
