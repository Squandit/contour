//! The full-screen results after the finish: the time and result in big
//! type, the splits with time standing still per leg, and the route on the
//! map as large as the screen allows.

use bevy::prelude::*;
use contour_rules::RaceResult;

use crate::fade::{FadeTo, Then};
use crate::race_ui::LastResult;
use crate::setter::{RestoreSetter, SetterReturn};
use crate::ui_style::{
    DefaultFocus, FitImage, Focusable, INK, LABEL, Look, MUTED, PAPER, PAPER_SHADE, RULE, SMALL,
    SUBHEADING, UiInput, button, clock, label, rule, screen_root, text,
};
use crate::{Play, Screen};

/// The time in really big type.
const TIME_SIZE: f32 = 120.0;

#[derive(Component, Clone, Copy, PartialEq, Eq)]
enum Item {
    RunAgain,
    /// Back to the course setter the course was run from.
    Setter,
    Menu,
}

pub struct ResultsPlugin;

impl Plugin for ResultsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(Play::Results), spawn_results)
            .add_systems(Update, act.run_if(in_state(Play::Results)));
    }
}

/// "Finished", "Mispunch: missing 4, 7" or "DSQ: ...".
fn verdict(r: &LastResult) -> String {
    match &r.result {
        RaceResult::Ok => "Finished".to_string(),
        RaceResult::Mispunch { .. } if r.missing.is_empty() => "Mispunch".to_string(),
        RaceResult::Mispunch { .. } => format!("Mispunch: missing {}", r.missing.join(", ")),
        RaceResult::Dsq { reason } => format!("Disqualified: {reason}"),
    }
}

fn spawn_results(
    mut commands: Commands,
    result: Option<Res<LastResult>>,
    from_setter: Option<Res<SetterReturn>>,
) {
    let Some(r) = result else {
        return;
    };
    let root = commands
        .spawn((
            screen_root(
                25,
                Node {
                    padding: UiRect::all(px(40)),
                    column_gap: px(48),
                    ..default()
                },
            ),
            BackgroundColor(PAPER),
            DespawnOnExit(Play::Results),
            DespawnOnExit(Screen::Running),
        ))
        .id();

    // The route map, as big as the space beside the table allows.
    let map_area = commands
        .spawn((
            Node {
                flex_grow: 1.0,
                flex_basis: px(0),
                min_width: px(0),
                height: percent(100),
                overflow: Overflow::clip(),
                ..default()
            },
            BackgroundColor(PAPER_SHADE),
            ChildOf(root),
        ))
        .id();
    commands.spawn((
        ImageNode::new(r.route_map.clone()),
        FitImage {
            aspect: r.route_aspect,
        },
        Node {
            position_type: PositionType::Absolute,
            width: px(0),
            height: px(0),
            ..default()
        },
        ChildOf(map_area),
    ));

    // The result and the splits.
    let side = commands
        .spawn((
            Node {
                width: px(600),
                flex_shrink: 0.0,
                flex_direction: FlexDirection::Column,
                row_gap: px(4),
                overflow: Overflow::clip(),
                ..default()
            },
            ChildOf(root),
        ))
        .id();
    commands.spawn((
        label(format!("Course {}   {}", r.course, r.map)),
        ChildOf(side),
    ));
    commands.spawn((text(clock(r.total_s), TIME_SIZE, INK), ChildOf(side)));
    commands.spawn((
        text(verdict(&r), SUBHEADING, INK),
        Node {
            margin: UiRect::bottom(px(20)),
            ..default()
        },
        ChildOf(side),
    ));
    commands.spawn((rule(), ChildOf(side)));

    // The splits table: fixed columns, a thin rule under each row.
    let columns: [(&str, f32); 5] = [
        ("Control", 120.0),
        ("Code", 90.0),
        ("Leg", 110.0),
        ("Total", 120.0),
        ("Standing", 120.0),
    ];
    let table_row = |commands: &mut Commands, cells: [String; 5], size: f32, color: Color| {
        let row = commands
            .spawn((
                Node {
                    padding: UiRect::vertical(px(5)),
                    border: UiRect::bottom(px(1)),
                    ..default()
                },
                BorderColor {
                    bottom: RULE,
                    ..BorderColor::DEFAULT
                },
                ChildOf(side),
            ))
            .id();
        for ((_, width), cell) in columns.iter().zip(cells) {
            commands.spawn((
                text(cell, size, color),
                Node {
                    width: px(*width),
                    ..default()
                },
                ChildOf(row),
            ));
        }
    };
    table_row(
        &mut commands,
        columns.map(|(name, _)| name.to_uppercase()),
        LABEL,
        MUTED,
    );
    for (i, split) in r.splits.iter().enumerate() {
        let still = r.standing.get(i).copied().unwrap_or(0.0);
        table_row(
            &mut commands,
            [
                r.labels.get(i).cloned().unwrap_or_default(),
                split.code.clone().unwrap_or_default(),
                clock(split.leg_s),
                clock(split.total_s),
                format!("{still:.0} s"),
            ],
            SMALL,
            INK,
        );
    }
    let standing_total: f64 = r.standing.iter().sum();
    commands.spawn((
        text(
            format!("Standing still in all: {}", clock(standing_total)),
            SMALL,
            MUTED,
        ),
        Node {
            margin: UiRect::vertical(px(12)),
            ..default()
        },
        ChildOf(side),
    ));

    // Pushes the buttons to the bottom.
    commands.spawn((
        Node {
            flex_grow: 1.0,
            ..default()
        },
        ChildOf(side),
    ));
    let buttons = commands
        .spawn((
            Node {
                column_gap: px(16),
                ..default()
            },
            ChildOf(side),
        ))
        .id();
    commands.spawn((
        button("Run again", Look::Primary, Focusable::at(0, 0)),
        Item::RunAgain,
        DefaultFocus,
        ChildOf(buttons),
    ));
    // Run from the course setter: the way back to it, with the event and
    // its undo history as they were.
    let menu_at = if from_setter.is_some() {
        commands.spawn((
            button("Back to setter", Look::Plain, Focusable::at(1, 0)),
            Item::Setter,
            ChildOf(buttons),
        ));
        2
    } else {
        1
    };
    commands.spawn((
        button("Back to menu", Look::Plain, Focusable::at(menu_at, 0)),
        Item::Menu,
        ChildOf(buttons),
    ));
    let saved = match &r.saved {
        Ok(path) => format!("Run saved to {path}"),
        Err(e) => format!("Run not saved: {e}"),
    };
    commands.spawn((
        text(saved, LABEL, MUTED),
        Node {
            margin: UiRect::top(px(14)),
            ..default()
        },
        ChildOf(side),
    ));
}

fn act(
    mut commands: Commands,
    items: Query<&Item>,
    input: Res<UiInput>,
    mut fade: MessageWriter<FadeTo>,
) {
    for e in &input.activated {
        match items.get(*e) {
            Ok(Item::RunAgain) => {
                fade.write(FadeTo(Then::Restart));
            }
            Ok(Item::Setter) => {
                commands.insert_resource(RestoreSetter);
                fade.write(FadeTo(Then::Screen(Screen::Setter)));
            }
            Ok(Item::Menu) => {
                fade.write(FadeTo(Then::Screen(Screen::Menu)));
            }
            Err(_) => {}
        }
    }
}
