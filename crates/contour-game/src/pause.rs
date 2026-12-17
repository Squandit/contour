//! The pause menu (Esc while running): resume, restart, settings, or quit
//! to the menu. Game time, and with it the race clock, stops while the
//! pause menu or its settings are open.

use bevy::prelude::*;

use crate::fade::{FadeTo, Then};
use crate::race_ui::RaceRes;
use crate::ui_style::{
    BODY, DefaultFocus, Focus, Focusable, HEADING, INK, LABEL, Look, MUTED, SCRIM, UiInput, button,
    clock, label, left_panel_root, panel, rule, text,
};
use crate::{Game, Play, Screen};

#[derive(Component, Clone, Copy, PartialEq, Eq)]
enum Item {
    Resume,
    Restart,
    Settings,
    Quit,
}

/// The race time on the pause panel, still ticking.
#[derive(Component)]
struct PauseClock;

pub struct PausePlugin;

impl Plugin for PausePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(Play::Paused), (spawn_pause, stop_clock))
            .add_systems(OnEnter(Play::Running), start_clock)
            .add_systems(OnExit(Screen::Running), start_clock)
            .add_systems(Update, (act, tick).run_if(in_state(Play::Paused)));
    }
}

fn spawn_pause(
    mut commands: Commands,
    game: Res<Game>,
    race: Res<RaceRes>,
    mut focus: ResMut<Focus>,
) {
    focus.at = None;
    let root = commands
        .spawn((
            left_panel_root(20),
            BackgroundColor(SCRIM),
            DespawnOnExit(Play::Paused),
            DespawnOnExit(Screen::Running),
        ))
        .id();
    let page = commands
        .spawn((
            panel(Node {
                width: px(560),
                row_gap: px(14),
                ..default()
            }),
            ChildOf(root),
        ))
        .id();
    commands.spawn((label(format!("Course {}", game.course.name)), ChildOf(page)));
    commands.spawn((text("Paused", HEADING, INK), ChildOf(page)));
    commands.spawn((
        PauseClock,
        text(clock(race.elapsed_s()), BODY, INK),
        ChildOf(page),
    ));
    commands.spawn((
        text(
            "The race clock is stopped while you're paused.",
            LABEL,
            MUTED,
        ),
        Node {
            margin: UiRect::bottom(px(10)),
            ..default()
        },
        ChildOf(page),
    ));
    commands.spawn((rule(), ChildOf(page)));
    let items = [
        (Item::Resume, "Resume", Look::Primary),
        (Item::Restart, "Restart", Look::Plain),
        (Item::Settings, "Settings", Look::Plain),
        (Item::Quit, "Quit to menu", Look::Plain),
    ];
    for (row, (item, name, look)) in items.into_iter().enumerate() {
        let e = commands
            .spawn((
                button(name, look, Focusable::at(0, row as u16)),
                item,
                ChildOf(page),
            ))
            .id();
        if item == Item::Resume {
            commands.entity(e).insert(DefaultFocus);
        }
    }
    commands.spawn((
        text("Esc resumes.", LABEL, MUTED),
        Node {
            margin: UiRect::top(px(10)),
            ..default()
        },
        ChildOf(page),
    ));
}

fn act(
    items: Query<&Item>,
    input: Res<UiInput>,
    mut fade: MessageWriter<FadeTo>,
    mut play: ResMut<NextState<Play>>,
) {
    if input.back {
        play.set(Play::Running);
        return;
    }
    for e in &input.activated {
        match items.get(*e) {
            Ok(Item::Resume) => play.set(Play::Running),
            // Both fade out first; the pause menu stays up until black.
            Ok(Item::Restart) => {
                fade.write(FadeTo(Then::Restart));
            }
            Ok(Item::Settings) => play.set(Play::Settings),
            Ok(Item::Quit) => {
                fade.write(FadeTo(Then::Screen(Screen::Menu)));
            }
            Err(_) => {}
        }
    }
}

/// Keeps the race time on the panel moving.
fn tick(race: Res<RaceRes>, mut text: Query<&mut Text, With<PauseClock>>) {
    let shown = clock(race.elapsed_s());
    for mut t in &mut text {
        if t.0 != shown {
            t.0 = shown.clone();
        }
    }
}

/// Pausing stops game time, so the runner, the race clock and everything
/// timed by it stand still.
fn stop_clock(mut time: ResMut<Time<Virtual>>) {
    time.pause();
}

/// Game time runs again on resuming, and whenever the run is left.
fn start_clock(mut time: ResMut<Time<Virtual>>) {
    time.unpause();
}
