//! The course setter's panels, in the printed-map style of `ui_style`:
//! the pick page, and around the map on the edit page a tool bar on top,
//! the course list at the left, the description sheet and the control
//! editor at the right, and a status bar below. The map itself is drawn
//! by a camera in the hole between them (see `setter`).
//!
//! Panels are rebuilt whole whenever something they show changes; focus is
//! kept by grid position, so rebuilding doesn't lose it.

use std::path::Path;

use bevy::prelude::*;
use contour_map::describe::{column_title, name_of};
use contour_rules::CourseSummary;

use crate::loaded::MapListing;
use crate::menu::Catalog;
use crate::setter::{
    BOTTOM_H, COLUMNS, Confirm, LEFT_W, PickSource, RIGHT_W, Session, TOP_H, Tool, Which,
};
use crate::setter_picker::{ScrollArea, SheetRowAt};
use crate::ui_style::{
    BODY, Focusable, HEADING, INK, LABEL, Look, MUTED, PAPER, PAPER_SHADE, RULE, SMALL, Selected,
    button, label, label_below, panel, purple_tint, row_node, rule, screen_root, spawn_stepper,
    text,
};

/// What a button on the edit page does.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Act {
    Tool(Tool),
    Undo,
    Redo,
    Save,
    SaveName,
    Export,
    Run,
    Back,
    ViewAll,
    ViewCourse(usize),
    NewCourse,
    RenameCourse,
    DeleteCourse,
    /// The sheet style stepper.
    Style,
    Earlier,
    Later,
    RemoveFromCourse,
    DeleteControl,
    EditCode,
    /// A description box of the selected control (an index into
    /// `COLUMNS`): opens the symbol picker.
    Box(usize),
    ClosePicker,
    ClearBoxes,
    /// Puts the selected control's number back where it goes by itself.
    ResetNumber,
    /// A line of the warnings list: selects its control.
    Warning(usize),
    /// Takes the bends out of the selected leg.
    Straighten,
    /// Deletes the selected bend, corner, leg's bends or shape.
    DeletePicked,
    /// Shows the selected boundary or area on this course only (true) or
    /// on all courses (false).
    ShapeOnly(bool),
    Yes,
    No,
}

/// What a row or button on the pick page does.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
pub enum PickAct {
    Map(usize),
    Source(usize),
    Open,
    Back,
}

/// The edit page's root, so it can be rebuilt.
#[derive(Component)]
pub struct EditRoot;

/// The pick page's root.
#[derive(Component)]
pub struct PickRoot;

/// A smaller button than `ui_style::button`, for the dense edit page.
pub(crate) fn compact_button(label: &str, look: Look, at: Focusable) -> impl Bundle {
    let (fg, border) = match look {
        Look::Primary => (PAPER, Color::NONE),
        Look::Plain => (INK, INK),
        Look::Row => (INK, Color::NONE),
    };
    (
        at,
        look,
        Node {
            height: px(44),
            padding: UiRect::horizontal(px(16)),
            border: UiRect::all(px(1)),
            align_items: AlignItems::Center,
            flex_shrink: 0.0,
            ..default()
        },
        BorderColor::all(border),
        BackgroundColor(Color::NONE),
        children![text(label, SMALL, fg)],
    )
}

/// A button that does something; `chosen` tints it (the tool in use);
/// `enabled` false greys it out and stops it being clicked.
#[allow(clippy::too_many_arguments)] // A button has this many things to say.
pub(crate) fn act_button(
    commands: &mut Commands,
    parent: Entity,
    label: &str,
    act: Act,
    at: Focusable,
    look: Look,
    chosen: bool,
    enabled: bool,
) -> Entity {
    if !enabled {
        return commands
            .spawn((
                Node {
                    height: px(44),
                    padding: UiRect::horizontal(px(16)),
                    border: UiRect::all(px(1)),
                    align_items: AlignItems::Center,
                    flex_shrink: 0.0,
                    ..default()
                },
                BorderColor::all(RULE),
                children![text(label, SMALL, RULE)],
                ChildOf(parent),
            ))
            .id();
    }
    let e = commands
        .spawn((compact_button(label, look, at), act, ChildOf(parent)))
        .id();
    if chosen {
        commands.entity(e).insert(Selected);
    }
    e
}

/// A column of the edit page, with a paper background and a rule on its
/// inner side.
fn side_panel(width: f32, left: bool) -> impl Bundle {
    (
        Node {
            width: px(width),
            flex_shrink: 0.0,
            flex_direction: FlexDirection::Column,
            row_gap: px(8),
            padding: UiRect::all(px(16)),
            border: if left {
                UiRect::right(px(1))
            } else {
                UiRect::left(px(1))
            },
            overflow: Overflow::clip(),
            ..default()
        },
        BackgroundColor(PAPER),
        BorderColor::all(INK),
    )
}

fn row(commands: &mut Commands, parent: Entity, gap: f32) -> Entity {
    commands
        .spawn((
            Node {
                column_gap: px(gap),
                align_items: AlignItems::Center,
                flex_wrap: FlexWrap::Wrap,
                row_gap: px(6),
                ..default()
            },
            ChildOf(parent),
        ))
        .id()
}

/// The description sheet drawn, with where its rows are.
#[derive(Clone)]
pub struct SheetPic {
    pub image: Handle<Image>,
    /// Width over height.
    pub aspect: f32,
    /// Each row's place in the course, and its top and height as
    /// fractions of the picture's height.
    pub rows: Vec<(usize, f32, f32)>,
}

/// Height of the scrolling description sheet, in design pixels.
const SHEET_H: f32 = 290.0;

/// What the edit page needs besides the session.
pub struct EditView<'a> {
    pub session: &'a Session,
    pub summaries: &'a [CourseSummary],
    /// The description sheet of the course in view.
    pub sheet: Option<&'a SheetPic>,
    /// The symbol in each box of the selected control's description, for
    /// the columns of [`COLUMNS`].
    pub box_icons: &'a [Option<Handle<Image>>],
    /// The symbol of each line of the picker's list.
    pub picker_icons: &'a [Option<Handle<Image>>],
    /// Descriptions that don't match the map.
    pub warnings: &'a [contour_map::check::Warning],
}

pub fn build_edit(commands: &mut Commands, v: &EditView) -> Entity {
    let s = v.session;
    let root = commands
        .spawn((
            EditRoot,
            screen_root(
                10,
                Node {
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            ),
            DespawnOnExit(crate::SetterPage::Edit),
        ))
        .id();
    top_bar(commands, root, s);
    let middle = commands
        .spawn((
            Node {
                flex_grow: 1.0,
                min_height: px(0),
                ..default()
            },
            ChildOf(root),
        ))
        .id();
    left_panel(commands, middle, v);
    // The hole the map shows through.
    commands.spawn((
        Node {
            flex_grow: 1.0,
            ..default()
        },
        ChildOf(middle),
    ));
    right_panel(commands, middle, v);
    bottom_bar(commands, root, s);
    if let Some(state) = &s.picker {
        crate::setter_picker::build_picker(commands, root, state, v.picker_icons);
    }
    root
}

fn top_bar(commands: &mut Commands, root: Entity, s: &Session) {
    let bar = commands
        .spawn((
            Node {
                height: px(TOP_H),
                flex_shrink: 0.0,
                padding: UiRect::horizontal(px(16)),
                column_gap: px(8),
                align_items: AlignItems::Center,
                border: UiRect::bottom(px(1)),
                overflow: Overflow::clip(),
                ..default()
            },
            BackgroundColor(PAPER),
            BorderColor::all(INK),
            ChildOf(root),
        ))
        .id();
    let title = if s.dirty() {
        format!("{} *", s.name)
    } else {
        s.name.clone()
    };
    commands.spawn((
        text(title, BODY, INK),
        Node {
            margin: UiRect::right(px(16)),
            ..default()
        },
        ChildOf(bar),
    ));
    let mut n = 0;
    let mut at = || {
        n += 1;
        Focusable::at(1, n - 1)
    };
    let tools = [
        (Tool::Select, "Select"),
        (Tool::Control, "Control"),
        (Tool::Start, "Start"),
        (Tool::Finish, "Finish"),
        (Tool::Boundary, "Boundary"),
        (Tool::OutOfBounds, "Out of bounds"),
    ];
    for (tool, name) in tools {
        act_button(
            commands,
            bar,
            name,
            Act::Tool(tool),
            at(),
            Look::Plain,
            s.tool == tool,
            true,
        );
    }
    commands.spawn((
        Node {
            width: px(1),
            height: px(28),
            margin: UiRect::horizontal(px(8)),
            ..default()
        },
        BackgroundColor(RULE),
        ChildOf(bar),
    ));
    act_button(
        commands,
        bar,
        "Undo",
        Act::Undo,
        at(),
        Look::Plain,
        false,
        s.editor.can_undo(),
    );
    act_button(
        commands,
        bar,
        "Redo",
        Act::Redo,
        at(),
        Look::Plain,
        false,
        s.editor.can_redo(),
    );
    commands.spawn((
        Node {
            flex_grow: 1.0,
            ..default()
        },
        ChildOf(bar),
    ));
    commands.spawn((
        text(s.save_name.clone(), SMALL, MUTED),
        Node {
            margin: UiRect::right(px(4)),
            ..default()
        },
        ChildOf(bar),
    ));
    act_button(
        commands,
        bar,
        "Name",
        Act::SaveName,
        at(),
        Look::Plain,
        false,
        true,
    );
    act_button(
        commands,
        bar,
        "Save",
        Act::Save,
        at(),
        Look::Primary,
        false,
        true,
    );
    act_button(
        commands,
        bar,
        "Export IOF XML",
        Act::Export,
        at(),
        Look::Plain,
        false,
        true,
    );
    act_button(
        commands,
        bar,
        "Run this course",
        Act::Run,
        at(),
        Look::Plain,
        false,
        s.course().is_some(),
    );
    act_button(
        commands,
        bar,
        "Back",
        Act::Back,
        at(),
        Look::Plain,
        false,
        true,
    );
}

/// A list row, smaller than `ui_style::row_node`'s.
fn course_row(commands: &mut Commands, parent: Entity, selected: bool, at: Focusable) -> Entity {
    let e = commands
        .spawn((row_node(selected), at, ChildOf(parent)))
        .id();
    commands.entity(e).insert(Node {
        flex_direction: FlexDirection::Row,
        justify_content: JustifyContent::SpaceBetween,
        align_items: AlignItems::Center,
        column_gap: px(10),
        min_height: px(44),
        padding: UiRect {
            left: px(14),
            right: px(8),
            top: px(4),
            bottom: px(4),
        },
        border: UiRect {
            left: px(5),
            bottom: px(1),
            ..default()
        },
        ..default()
    });
    if selected {
        commands.entity(e).insert(Selected);
    }
    e
}

fn left_panel(commands: &mut Commands, middle: Entity, v: &EditView) {
    let s = v.session;
    let panel = commands
        .spawn((side_panel(LEFT_W, true), ChildOf(middle)))
        .id();
    commands.spawn((label("Courses"), ChildOf(panel)));
    // The courses scroll when there are more than fit.
    let list = commands
        .spawn((
            ScrollArea::Courses,
            ScrollPosition(Vec2::new(0.0, s.scroll_courses)),
            Node {
                flex_direction: FlexDirection::Column,
                flex_grow: 1.0,
                flex_basis: px(0),
                min_height: px(0),
                overflow: Overflow::scroll_y(),
                ..default()
            },
            ChildOf(panel),
        ))
        .id();
    let all = course_row(commands, list, s.view == Which::All, Focusable::at(0, 0));
    commands.entity(all).insert(Act::ViewAll);
    commands.spawn((text("All controls", SMALL, INK), ChildOf(all)));
    commands.spawn((
        text(format!("{}", s.event().controls.len()), LABEL, MUTED),
        ChildOf(all),
    ));
    for (i, c) in s.event().courses.iter().enumerate() {
        let selected = s.view == Which::Course(i);
        let e = course_row(commands, list, selected, Focusable::at(0, 1 + i as u16));
        commands.entity(e).insert(Act::ViewCourse(i));
        let ok = v.summaries.get(i).is_none_or(|x| x.runnable);
        commands.spawn((
            text(c.name.clone(), SMALL, if ok { INK } else { MUTED }),
            ChildOf(e),
        ));
        if let Some(sum) = v.summaries.get(i) {
            commands.spawn((
                text(
                    format!("{}  {:.1} km", sum.controls, sum.length_m / 1000.0),
                    LABEL,
                    MUTED,
                ),
                ChildOf(e),
            ));
        }
    }
    let buttons = row(commands, panel, 8.0);
    commands.entity(buttons).insert(Node {
        margin: UiRect::top(px(8)),
        column_gap: px(8),
        row_gap: px(8),
        flex_wrap: FlexWrap::Wrap,
        ..default()
    });
    let base = 100;
    act_button(
        commands,
        buttons,
        "New course",
        Act::NewCourse,
        Focusable::at(0, base),
        Look::Plain,
        false,
        true,
    );
    let in_course = s.course().is_some();
    act_button(
        commands,
        buttons,
        "Rename",
        Act::RenameCourse,
        Focusable::at(0, base + 1),
        Look::Plain,
        false,
        in_course,
    );
    act_button(
        commands,
        buttons,
        "Delete",
        Act::DeleteCourse,
        Focusable::at(0, base + 2),
        Look::Plain,
        false,
        in_course,
    );
    warnings_list(commands, panel, v);
}

/// Height of the warnings list, in design pixels.
pub const WARNINGS_H: f32 = 190.0;

/// The descriptions that don't match the map, under the courses. A click
/// selects the control.
fn warnings_list(commands: &mut Commands, panel: Entity, v: &EditView) {
    let n = v.warnings.len();
    commands.spawn((
        label_below(
            if n == 0 {
                "Map check".to_string()
            } else {
                format!("Map check: {n}")
            },
            10.0,
        ),
        ChildOf(panel),
    ));
    let list = commands
        .spawn((
            ScrollArea::Warnings,
            ScrollPosition(Vec2::new(0.0, v.session.scroll_warnings)),
            Node {
                height: px(WARNINGS_H),
                flex_shrink: 0.0,
                flex_direction: FlexDirection::Column,
                overflow: Overflow::scroll_y(),
                ..default()
            },
            ChildOf(panel),
        ))
        .id();
    if n == 0 {
        commands.spawn((
            text(
                "Every feature in column D has its symbol near the control.",
                LABEL,
                MUTED,
            ),
            ChildOf(list),
        ));
    }
    for (i, w) in v.warnings.iter().enumerate() {
        commands.spawn((
            Focusable::at(0, 200 + i as u16),
            Look::Row,
            Act::Warning(i),
            Node {
                flex_shrink: 0.0,
                padding: UiRect::vertical(px(5)),
                border: UiRect::bottom(px(1)),
                ..default()
            },
            BorderColor {
                bottom: RULE,
                ..BorderColor::DEFAULT
            },
            children![text(w.summary.clone(), LABEL, INK)],
            ChildOf(list),
        ));
    }
}

fn right_panel(commands: &mut Commands, middle: Entity, v: &EditView) {
    let s = v.session;
    let panel = commands
        .spawn((side_panel(RIGHT_W, false), ChildOf(middle)))
        .id();
    match (s.course(), v.sheet) {
        (Some(ci), Some(pic)) => {
            commands.spawn((
                label(format!("Descriptions: {}", s.event().courses[ci].name)),
                ChildOf(panel),
            ));
            // The sheet scrolls; a click on a row selects its control.
            let frame = commands
                .spawn((
                    ScrollArea::Sheet,
                    ScrollPosition(Vec2::new(0.0, s.scroll_sheet)),
                    Node {
                        height: px(SHEET_H),
                        flex_shrink: 0.0,
                        flex_direction: FlexDirection::Column,
                        border: UiRect::all(px(1)),
                        overflow: Overflow::scroll_y(),
                        ..default()
                    },
                    BorderColor::all(RULE),
                    BackgroundColor(Color::WHITE),
                    ChildOf(panel),
                ))
                .id();
            let content = commands
                .spawn((
                    Node {
                        width: percent(100),
                        aspect_ratio: Some(pic.aspect),
                        flex_shrink: 0.0,
                        ..default()
                    },
                    ChildOf(frame),
                ))
                .id();
            commands.spawn((
                ImageNode::new(pic.image.clone()),
                Node {
                    position_type: PositionType::Absolute,
                    left: px(0),
                    top: px(0),
                    width: percent(100),
                    height: percent(100),
                    ..default()
                },
                ChildOf(content),
            ));
            for &(place, top, height) in &pic.rows {
                let selected = s.sel.is_some_and(|sel| sel.place == Some(place));
                commands.spawn((
                    Button,
                    SheetRowAt(place),
                    Node {
                        position_type: PositionType::Absolute,
                        left: px(0),
                        width: percent(100),
                        top: percent(top * 100.0),
                        height: percent(height * 100.0),
                        ..default()
                    },
                    BackgroundColor(if selected {
                        purple_tint().with_alpha(0.45)
                    } else {
                        Color::NONE
                    }),
                    ChildOf(content),
                ));
            }
            let style = spawn_stepper(
                commands,
                panel,
                Focusable::at(2, 0),
                "Show as",
                s.style_text().to_string(),
                None,
            );
            commands.entity(style).insert(Act::Style);
        }
        _ => {
            commands.spawn((label("Descriptions"), ChildOf(panel)));
            commands.spawn((
                text(
                    "Pick a course on the left to see its description sheet.",
                    SMALL,
                    MUTED,
                ),
                ChildOf(panel),
            ));
        }
    }
    commands.spawn((rule(), ChildOf(panel)));
    control_editor(commands, panel, v);
}

fn control_editor(commands: &mut Commands, panel: Entity, v: &EditView) {
    let s = v.session;
    if let Some((title, note)) = s.picked_text() {
        shape_editor(commands, panel, s, &title, &note);
        return;
    }
    let Some(sel) = s.sel else {
        commands.spawn((label("Control"), ChildOf(panel)));
        commands.spawn((
            text(
                "Click a control on the map to edit its description.",
                SMALL,
                MUTED,
            ),
            ChildOf(panel),
        ));
        return;
    };
    let c = &s.event().controls[sel.control];
    let title = match (c.kind, &c.code) {
        (contour_map::ControlKind::Start, _) => "Start".to_string(),
        (contour_map::ControlKind::Finish, _) => "Finish".to_string(),
        (_, Some(code)) => format!("Control {code}"),
        _ => "Control".to_string(),
    };
    let place = sel
        .place
        .map_or(String::new(), |p| format!("  (place {})", p + 1));
    commands.spawn((label(format!("{title}{place}")), ChildOf(panel)));

    let buttons = row(commands, panel, 8.0);
    let mut n = 0;
    let mut at = || {
        n += 1;
        Focusable::at(2, 100 + n - 1)
    };
    if sel.place.is_some() {
        act_button(
            commands,
            buttons,
            "Earlier",
            Act::Earlier,
            at(),
            Look::Plain,
            false,
            true,
        );
        act_button(
            commands,
            buttons,
            "Later",
            Act::Later,
            at(),
            Look::Plain,
            false,
            true,
        );
        act_button(
            commands,
            buttons,
            "Remove from course",
            Act::RemoveFromCourse,
            at(),
            Look::Plain,
            false,
            true,
        );
    }
    act_button(
        commands,
        buttons,
        "Delete control",
        Act::DeleteControl,
        at(),
        Look::Plain,
        false,
        true,
    );
    if s.number_moved() {
        act_button(
            commands,
            buttons,
            "Put number back",
            Act::ResetNumber,
            at(),
            Look::Plain,
            false,
            true,
        );
    }
    if c.code.is_some() || matches!(c.kind, contour_map::ControlKind::Normal) {
        let code = c.code.clone().unwrap_or_default();
        act_button(
            commands,
            buttons,
            &format!("Code {code}"),
            Act::EditCode,
            at(),
            Look::Plain,
            false,
            true,
        );
    }

    commands.spawn((
        label_below("Description (click a box to choose a symbol)", 8.0),
        ChildOf(panel),
    ));
    for (i, column) in COLUMNS.iter().enumerate() {
        let current = s.event().description_box(sel.control, column);
        let icon = v.box_icons.get(i).cloned().flatten();
        box_row(commands, panel, i, column, current, icon);
    }
    let more = row(commands, panel, 8.0);
    act_button(
        commands,
        more,
        "Clear description",
        Act::ClearBoxes,
        Focusable::at(2, 30),
        Look::Plain,
        false,
        true,
    );
}

/// The panel for a selected leg, bend, boundary or out-of-bounds area.
fn shape_editor(commands: &mut Commands, panel: Entity, s: &Session, title: &str, note: &str) {
    commands.spawn((label(title), ChildOf(panel)));
    commands.spawn((text(note, SMALL, MUTED), ChildOf(panel)));
    let buttons = row(commands, panel, 8.0);
    let mut n = 0;
    let mut at = || {
        n += 1;
        Focusable::at(2, 100 + n - 1)
    };
    use contour_map::Pick;
    match s.picked {
        Some(Pick::Leg { .. } | Pick::Bend { .. }) => {
            act_button(
                commands,
                buttons,
                "Straighten leg",
                Act::Straighten,
                at(),
                Look::Plain,
                false,
                true,
            );
            act_button(
                commands,
                buttons,
                if matches!(s.picked, Some(Pick::Bend { .. })) {
                    "Remove bend"
                } else {
                    "Remove bends"
                },
                Act::DeletePicked,
                at(),
                Look::Plain,
                false,
                true,
            );
        }
        _ => {
            if matches!(s.picked, Some(Pick::Corner { .. })) {
                act_button(
                    commands,
                    buttons,
                    "Remove corner",
                    Act::DeletePicked,
                    at(),
                    Look::Plain,
                    false,
                    true,
                );
            }
            if let Some(shape) = s.picked_shape() {
                let shown = s.event().shape_courses(shape);
                let all = matches!(shown, contour_map::extras::CourseSet::All);
                if s.course().is_some() {
                    act_button(
                        commands,
                        buttons,
                        if all {
                            "Only on this course"
                        } else {
                            "On all courses"
                        },
                        Act::ShapeOnly(all),
                        at(),
                        Look::Plain,
                        false,
                        true,
                    );
                }
                act_button(
                    commands,
                    buttons,
                    "Delete",
                    Act::DeletePicked,
                    at(),
                    Look::Plain,
                    false,
                    true,
                );
            }
        }
    }
    commands.spawn((
        text(
            "Drag to move. Drag a leg or an edge to put a bend or corner in. \
             Delete takes the selected one out.",
            LABEL,
            MUTED,
        ),
        Node {
            margin: UiRect::top(px(12)),
            ..default()
        },
        ChildOf(panel),
    ));
}

/// One box of the selected control's description: its column, the symbol
/// in it and the symbol's name. Clicking it opens the picker.
fn box_row(
    commands: &mut Commands,
    panel: Entity,
    index: usize,
    column: &str,
    current: Option<&str>,
    icon: Option<Handle<Image>>,
) {
    let e = commands
        .spawn((
            Focusable::at(2, 20 + index as u16),
            Act::Box(index),
            Look::Row,
            Node {
                align_items: AlignItems::Center,
                column_gap: px(14),
                height: px(54),
                flex_shrink: 0.0,
                padding: UiRect::horizontal(px(10)),
                border: UiRect::bottom(px(1)),
                ..default()
            },
            BorderColor {
                bottom: RULE,
                ..BorderColor::DEFAULT
            },
            BackgroundColor(Color::NONE),
            ChildOf(panel),
        ))
        .id();
    let name = if column == "all" { "Line" } else { column };
    commands.spawn((
        Node {
            width: px(130),
            flex_direction: FlexDirection::Column,
            flex_shrink: 0.0,
            ..default()
        },
        ChildOf(e),
        children![
            text(name, SMALL, INK),
            text(column_title(column), LABEL, MUTED),
        ],
    ));
    let swatch = commands
        .spawn((
            Node {
                width: px(44),
                height: px(44),
                flex_shrink: 0.0,
                border: UiRect::all(px(1)),
                ..default()
            },
            BorderColor::all(RULE),
            BackgroundColor(Color::WHITE),
            ChildOf(e),
        ))
        .id();
    if let Some(icon) = icon {
        commands.spawn((
            ImageNode::new(icon),
            Node {
                width: percent(100),
                height: percent(100),
                ..default()
            },
            ChildOf(swatch),
        ));
    }
    let (said, color) = match current {
        None => ("empty".to_string(), MUTED),
        Some(r) => (
            match name_of(column, r) {
                Some(n) => format!("{n}  ({r})"),
                None => format!("Ref {r}"),
            },
            INK,
        ),
    };
    commands.spawn((text(said, SMALL, color), ChildOf(e)));
}

fn bottom_bar(commands: &mut Commands, root: Entity, s: &Session) {
    let bar = commands
        .spawn((
            Node {
                height: px(BOTTOM_H),
                flex_shrink: 0.0,
                padding: UiRect::horizontal(px(16)),
                column_gap: px(12),
                align_items: AlignItems::Center,
                border: UiRect::top(px(1)),
                overflow: Overflow::clip(),
                ..default()
            },
            BackgroundColor(PAPER),
            BorderColor::all(INK),
            ChildOf(root),
        ))
        .id();
    if let Some(confirm) = &s.confirm {
        let (question, yes) = match confirm {
            Confirm::Overwrite { path, .. } => (
                format!(
                    "{} already exists and wasn't saved by this session. Replace it?",
                    path.file_name()
                        .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
                ),
                "Replace",
            ),
            Confirm::Leave => (
                "There are unsaved changes. Leave anyway?".to_string(),
                "Leave",
            ),
            Confirm::Run => (
                "Running leaves the setter, and there are unsaved changes. Save first?".to_string(),
                "Run anyway",
            ),
        };
        commands.spawn((text(question, SMALL, INK), ChildOf(bar)));
        act_button(
            commands,
            bar,
            yes,
            Act::Yes,
            Focusable::at(3, 0),
            Look::Primary,
            false,
            true,
        );
        act_button(
            commands,
            bar,
            "Keep editing",
            Act::No,
            Focusable::at(3, 1),
            Look::Plain,
            false,
            true,
        );
        return;
    }
    if let Some(entry) = &s.entry {
        commands.spawn((
            text(format!("{}: {}_", entry.prompt(), entry.text), BODY, INK),
            ChildOf(bar),
        ));
        commands.spawn((
            text("Enter to accept, Esc to cancel.", LABEL, MUTED),
            ChildOf(bar),
        ));
        if !s.status.is_empty() {
            commands.spawn((text(s.status.clone(), SMALL, INK), ChildOf(bar)));
        }
        return;
    }
    let hint = if s.status.is_empty() {
        s.hint()
    } else {
        s.status.clone()
    };
    commands.spawn((
        text(hint, SMALL, if s.status.is_empty() { MUTED } else { INK }),
        ChildOf(bar),
    ));
}

/// The pick page: a map, a course file to start from (or none), Open.
pub fn build_pick(
    commands: &mut Commands,
    catalog: Option<&Catalog>,
    map: usize,
    source: usize,
    sources: &[PickSource],
    error: Option<&str>,
) -> Entity {
    let root = commands
        .spawn((
            PickRoot,
            screen_root(
                10,
                Node {
                    padding: UiRect::axes(vw(4), vh(5)),
                    ..default()
                },
            ),
            BackgroundColor(PAPER_SHADE),
            DespawnOnExit(crate::SetterPage::Pick),
        ))
        .id();
    let sheet = commands
        .spawn((
            panel(Node {
                width: percent(100),
                height: percent(100),
                padding: UiRect::all(px(40)),
                row_gap: px(20),
                ..default()
            }),
            ChildOf(root),
        ))
        .id();
    let header = commands
        .spawn((
            Node {
                align_items: AlignItems::Baseline,
                column_gap: px(28),
                ..default()
            },
            ChildOf(sheet),
        ))
        .id();
    commands.spawn((text("Course setter", HEADING, INK), ChildOf(header)));
    commands.spawn((
        text("Pick a map, and the courses to start from.", BODY, MUTED),
        ChildOf(header),
    ));
    commands.spawn((rule(), ChildOf(sheet)));

    let back = |commands: &mut Commands, parent: Entity| {
        commands.spawn((
            button("Back", Look::Plain, Focusable::at(2, 2)),
            PickAct::Back,
            ChildOf(parent),
        ));
    };
    let Some(catalog) = catalog else {
        commands.spawn((text("Looking for maps...", BODY, MUTED), ChildOf(sheet)));
        let holder = holder(commands, sheet, 240.0);
        back(commands, holder);
        return root;
    };
    if catalog.0.is_empty() {
        commands.spawn((
            text("No maps found. Put a map at maps/NAME/map.ocd.", BODY, INK),
            ChildOf(sheet),
        ));
        let holder = holder(commands, sheet, 240.0);
        back(commands, holder);
        return root;
    }

    let columns = commands
        .spawn((
            Node {
                flex_grow: 1.0,
                min_height: px(0),
                column_gap: px(40),
                ..default()
            },
            ChildOf(sheet),
        ))
        .id();
    let column = |commands: &mut Commands, width: f32| {
        commands
            .spawn((
                Node {
                    width: px(width),
                    flex_shrink: 0.0,
                    flex_direction: FlexDirection::Column,
                    overflow: Overflow::clip(),
                    ..default()
                },
                ChildOf(columns),
            ))
            .id()
    };

    let maps_col = column(commands, 420.0);
    commands.spawn((label("Map"), ChildOf(maps_col)));
    for (i, listing) in catalog.0.iter().enumerate() {
        let selected = i == map;
        let row = commands
            .spawn((
                row_node(selected),
                Focusable::at(0, i as u16),
                PickAct::Map(i),
                ChildOf(maps_col),
            ))
            .id();
        if selected {
            commands.entity(row).insert(Selected);
        }
        commands.spawn((text(listing.files.name.clone(), BODY, INK), ChildOf(row)));
        let details = listing.details();
        if !details.is_empty() {
            commands.spawn((text(details, LABEL, MUTED), ChildOf(row)));
        }
    }

    let files_col = column(commands, 560.0);
    commands.spawn((label("Start from"), ChildOf(files_col)));
    let listing: &MapListing = &catalog.0[map.min(catalog.0.len() - 1)];
    for (i, src) in sources.iter().enumerate() {
        let selected = i == source;
        let row = commands
            .spawn((
                row_node(selected),
                Focusable::at(1, i as u16),
                PickAct::Source(i),
                ChildOf(files_col),
            ))
            .id();
        if selected {
            commands.entity(row).insert(Selected);
        }
        let (name, note) = match src {
            PickSource::File(p) => (
                file_name(p),
                "Opens a copy; the file isn't touched until you save",
            ),
            PickSource::Empty => ("No courses".to_string(), "A new, empty event on this map"),
        };
        commands.spawn((text(name, BODY, INK), ChildOf(row)));
        commands.spawn((text(note, LABEL, MUTED), ChildOf(row)));
    }

    let right = commands
        .spawn((
            Node {
                flex_grow: 1.0,
                flex_basis: px(0),
                min_width: px(0),
                flex_direction: FlexDirection::Column,
                row_gap: px(16),
                ..default()
            },
            ChildOf(columns),
        ))
        .id();
    commands.spawn((label("Saving"), ChildOf(right)));
    commands.spawn((
        text(
            "Your changes are saved beside the map as courses-edited.ppen. \
             An existing file is never replaced without asking.",
            SMALL,
            MUTED,
        ),
        ChildOf(right),
    ));
    if let Some(problem) = &listing.problem
        && listing.map.is_none()
    {
        commands.spawn((text(problem.clone(), SMALL, INK), ChildOf(right)));
    }
    if let Some(e) = error {
        commands.spawn((text(e.to_string(), SMALL, INK), ChildOf(right)));
    }
    let buttons = holder(commands, right, 320.0);
    commands.entity(buttons).insert(Node {
        width: px(320),
        flex_direction: FlexDirection::Column,
        row_gap: px(12),
        margin: UiRect::top(px(20)),
        ..default()
    });
    if listing.map.is_some() {
        commands.spawn((
            button("Open", Look::Primary, Focusable::at(2, 1)),
            PickAct::Open,
            crate::ui_style::DefaultFocus,
            Selected,
            ChildOf(buttons),
        ));
    }
    back(commands, buttons);
    root
}

fn holder(commands: &mut Commands, parent: Entity, width: f32) -> Entity {
    commands
        .spawn((
            Node {
                width: px(width),
                flex_direction: FlexDirection::Column,
                ..default()
            },
            ChildOf(parent),
        ))
        .id()
}

fn file_name(p: &Path) -> String {
    p.file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
}
