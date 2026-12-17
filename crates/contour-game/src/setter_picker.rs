//! The setter's symbol picker and scrolling lists.
//!
//! Clicking a box of a control's description opens a panel over the right
//! side: a search field on top and under it every IOF 2018 symbol that
//! goes in that column, each with its drawn symbol, its number and its
//! English name. Typing narrows the list (by number, name or words like
//! "boulder" or "north"), the arrows and Enter pick, Esc closes. The list
//! and search are `contour_map::describe::Picker`; this is the drawing and
//! the mouse.
//!
//! The same scrolling (`ScrollArea`, mouse wheel) serves the course list
//! and the description sheet.

use std::collections::HashMap;

use bevy::input::mouse::{AccumulatedMouseScroll, MouseScrollUnit};
use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use contour_map::describe::{PickerRow, column_title};
use contour_render::symbol_icon;

use crate::setter::{
    BOTTOM_H, LEFT_W, PICKER_LIST_H, PICKER_ROW_H, PickerState, RIGHT_W, Session, TOP_H,
};
use crate::setter_ui::{Act, WARNINGS_H, act_button};
use crate::textures::mipmapped_image;
use crate::ui_style::{
    BODY, Focusable, INK, LABEL, Look, MUTED, PAPER, PAPER_SHADE, RULE, SMALL, label, purple,
    purple_tint, text,
};

/// Side of a symbol's picture in the texture, in pixels.
const ICON_PX: u32 = 64;
/// Side of a symbol's picture in a list line, in design pixels.
const ICON_SIZE: f32 = 40.0;
/// How far one notch of the wheel scrolls, in design pixels.
const WHEEL_STEP: f32 = 64.0;

/// The pictures of symbols already drawn, by ref.
#[derive(Resource, Default)]
pub struct Icons(HashMap<String, Handle<Image>>);

impl Icons {
    /// The picture of a symbol, drawn the first time it is asked for.
    pub fn get(&mut self, images: &mut Assets<Image>, iof_ref: &str) -> Handle<Image> {
        self.0
            .entry(iof_ref.to_string())
            .or_insert_with(|| {
                images.add(mipmapped_image(
                    symbol_icon(iof_ref, ICON_PX),
                    ICON_PX,
                    ICON_PX,
                ))
            })
            .clone()
    }
}

/// A list the mouse wheel scrolls.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
pub enum ScrollArea {
    Courses,
    Warnings,
    Sheet,
    Picker,
}

/// A line of the picker's list, by place in it.
#[derive(Component)]
pub struct PickerRowAt(pub usize);

/// Draws the picker over the right side of the window.
pub fn build_picker(
    commands: &mut Commands,
    root: Entity,
    state: &PickerState,
    icons: &[Option<Handle<Image>>],
) {
    let picker = &state.picker;
    let column = picker.column();
    let panel = commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                right: px(0),
                top: px(TOP_H),
                bottom: px(BOTTOM_H),
                width: px(RIGHT_W),
                flex_direction: FlexDirection::Column,
                row_gap: px(10),
                padding: UiRect::all(px(16)),
                border: UiRect::left(px(1)),
                overflow: Overflow::clip(),
                ..default()
            },
            BackgroundColor(PAPER),
            BorderColor::all(INK),
            ChildOf(root),
        ))
        .id();

    let header = commands
        .spawn((
            Node {
                justify_content: JustifyContent::SpaceBetween,
                align_items: AlignItems::Center,
                ..default()
            },
            ChildOf(panel),
        ))
        .id();
    let name = if column == "all" {
        "Whole line".to_string()
    } else {
        format!("Box {column}: {}", column_title(column))
    };
    commands.spawn((label(name), ChildOf(header)));
    act_button(
        commands,
        header,
        "Close",
        Act::ClosePicker,
        Focusable::at(2, 99),
        Look::Plain,
        false,
        true,
    );

    // The search field.
    let field = commands
        .spawn((
            Node {
                height: px(48),
                flex_shrink: 0.0,
                border: UiRect::all(px(1)),
                padding: UiRect::horizontal(px(12)),
                align_items: AlignItems::Center,
                ..default()
            },
            BorderColor::all(INK),
            BackgroundColor(Color::WHITE),
            ChildOf(panel),
        ))
        .id();
    if picker.query().is_empty() {
        commands.spawn((
            text(
                "Type a name, a number or a word: boulder, 5.9, north",
                SMALL,
                MUTED,
            ),
            ChildOf(field),
        ));
    } else {
        commands.spawn((
            text(format!("{}_", picker.query()), BODY, INK),
            ChildOf(field),
        ));
    }

    // The list.
    let rows = picker.rows();
    let list = commands
        .spawn((
            ScrollArea::Picker,
            ScrollPosition(Vec2::new(0.0, state.scroll)),
            Node {
                height: px(PICKER_LIST_H),
                flex_shrink: 0.0,
                flex_direction: FlexDirection::Column,
                overflow: Overflow::scroll_y(),
                border: UiRect::top(px(1)),
                ..default()
            },
            BorderColor::all(RULE),
            ChildOf(panel),
        ))
        .id();
    if rows.is_empty() {
        commands.spawn((
            text(
                format!(
                    "Nothing matches \"{}\". Part of a name or number will do.",
                    picker.query()
                ),
                SMALL,
                MUTED,
            ),
            Node {
                margin: UiRect::all(px(12)),
                ..default()
            },
            ChildOf(list),
        ));
    }
    for (i, row) in rows.iter().enumerate() {
        let (number, name) = match row {
            PickerRow::Clear => (String::new(), "Leave this box empty".to_string()),
            PickerRow::Symbol(s) => {
                let current = picker.current() == Some(s.iof_ref);
                let mark = if current { "  (now)" } else { "" };
                (s.iof_ref.to_string(), format!("{}{mark}", s.name))
            }
            PickerRow::Typed(t) => ((*t).to_string(), "Use this ref as typed".to_string()),
        };
        let highlighted = i == picker.highlight();
        let line = commands
            .spawn((
                Button,
                PickerRowAt(i),
                Node {
                    height: px(PICKER_ROW_H),
                    flex_shrink: 0.0,
                    align_items: AlignItems::Center,
                    column_gap: px(12),
                    padding: UiRect {
                        left: px(10),
                        right: px(8),
                        ..default()
                    },
                    border: UiRect {
                        left: px(5),
                        bottom: px(1),
                        ..default()
                    },
                    ..default()
                },
                BorderColor {
                    left: if highlighted { purple() } else { Color::NONE },
                    bottom: RULE,
                    top: Color::NONE,
                    right: Color::NONE,
                },
                BackgroundColor(if highlighted {
                    purple_tint()
                } else {
                    Color::NONE
                }),
                ChildOf(list),
            ))
            .id();
        let swatch = commands
            .spawn((
                Node {
                    width: px(ICON_SIZE),
                    height: px(ICON_SIZE),
                    flex_shrink: 0.0,
                    ..default()
                },
                BackgroundColor(Color::WHITE),
                ChildOf(line),
            ))
            .id();
        if let Some(Some(icon)) = icons.get(i) {
            commands.spawn((
                ImageNode::new(icon.clone()),
                Node {
                    width: percent(100),
                    height: percent(100),
                    ..default()
                },
                ChildOf(swatch),
            ));
        }
        commands.spawn((
            text(number, SMALL, MUTED),
            Node {
                width: px(74),
                flex_shrink: 0.0,
                ..default()
            },
            ChildOf(line),
        ));
        commands.spawn((text(name, SMALL, INK), ChildOf(line)));
    }

    commands.spawn((
        text(
            format!(
                "{} shown.  Up and Down to move, Enter to pick, Esc to close.",
                rows.len()
            ),
            LABEL,
            MUTED,
        ),
        ChildOf(panel),
    ));
}

/// A row of the description sheet, by its place in the course.
#[derive(Component)]
pub struct SheetRowAt(pub usize);

/// A click on a row of the description sheet selects its control.
pub fn sheet_rows(
    mut rows: Query<(&SheetRowAt, &Interaction, &mut BackgroundColor), Changed<Interaction>>,
    mut session: ResMut<Session>,
) {
    if session.picker.is_some() {
        return;
    }
    let selected = session.sel.and_then(|s| s.place);
    let mut clicked = None;
    for (at, interaction, mut background) in &mut rows {
        match *interaction {
            Interaction::Pressed => clicked = Some(at.0),
            Interaction::Hovered => background.0 = purple_tint().with_alpha(0.25),
            Interaction::None => {
                background.0 = if selected == Some(at.0) {
                    purple_tint().with_alpha(0.45)
                } else {
                    Color::NONE
                };
            }
        }
    }
    if let Some(place) = clicked {
        session.select_place(place);
    }
}

/// A click on a line of the picker picks it; hovering shades it.
pub fn picker_rows(
    mut rows: Query<(&PickerRowAt, &Interaction, &mut BackgroundColor), Changed<Interaction>>,
    mut session: ResMut<Session>,
) {
    let highlight = session.picker.as_ref().map(|p| p.picker.highlight());
    let mut picked = None;
    for (at, interaction, mut background) in &mut rows {
        match *interaction {
            Interaction::Pressed => picked = Some(at.0),
            Interaction::Hovered => background.0 = PAPER_SHADE,
            Interaction::None => {
                background.0 = if highlight == Some(at.0) {
                    purple_tint()
                } else {
                    Color::NONE
                };
            }
        }
    }
    if let Some(row) = picked {
        session.pick_row(row);
    }
}

/// The mouse wheel scrolls the list under the pointer: the course list at
/// the left, the picker or the description sheet at the right. The place
/// is kept in the session too, so rebuilding the panels keeps it.
pub fn wheel_scroll(
    window: Single<&Window, With<PrimaryWindow>>,
    ui_scale: Res<UiScale>,
    scroll: Res<AccumulatedMouseScroll>,
    mut session: ResMut<Session>,
    mut areas: Query<(&ScrollArea, &mut ScrollPosition, &ComputedNode)>,
) {
    if scroll.delta.y == 0.0 {
        return;
    }
    let Some(cursor) = window.cursor_position() else {
        return;
    };
    let scale = ui_scale.0;
    let which = if cursor.x < LEFT_W * scale {
        // The warnings are the bottom of the left panel.
        let top = window.height() - (BOTTOM_H + 16.0 + WARNINGS_H + 36.0) * scale;
        if cursor.y > top {
            ScrollArea::Warnings
        } else {
            ScrollArea::Courses
        }
    } else if cursor.x > window.width() - RIGHT_W * scale {
        if session.picker.is_some() {
            ScrollArea::Picker
        } else {
            ScrollArea::Sheet
        }
    } else {
        return;
    };
    // Wheel up scrolls up. Design pixels are what the scroll position is
    // in, whatever the window scale.
    let by = match scroll.unit {
        MouseScrollUnit::Line => scroll.delta.y * WHEEL_STEP,
        MouseScrollUnit::Pixel => scroll.delta.y / scale.max(0.1),
    };
    for (area, mut position, node) in &mut areas {
        if *area != which {
            continue;
        }
        let room = (node.content_size().y - node.size().y) * node.inverse_scale_factor();
        let now = (position.y - by).clamp(0.0, room.max(0.0));
        position.y = now;
        match which {
            ScrollArea::Courses => session.scroll_courses = now,
            ScrollArea::Warnings => session.scroll_warnings = now,
            ScrollArea::Sheet => session.scroll_sheet = now,
            ScrollArea::Picker => {
                if let Some(p) = &mut session.picker {
                    p.scroll = now;
                }
            }
        }
    }
}
