//! The player's settings and the settings page.
//!
//! The page opens from the main menu or the pause menu. Every change is
//! saved straight away to `profile.toml` (see `contour_rules::settings`).
//! Mouse sensitivity and field of view apply at once; a new pace counts
//! from the next start, so a race in progress isn't run at two paces, and
//! the ground look changes the next time a run is started from the menu.
//!
//! The page is built once, when it opens. A change only rewrites the text
//! of the value that changed, so nothing flashes and hover is kept.

use bevy::prelude::*;
use contour_rules::{PlayerSettings, RunnerProfile, settings_path};

use crate::ui_style::{
    DefaultFocus, Focus, Focusable, HEADING, INK, LABEL, Look, MUTED, SCRIM, StepValue, UiInput,
    button, left_panel_root_from_top, panel, spawn_stepper, text,
};
use crate::{MenuPage, Play, Screen};

/// The player's settings, loaded at start.
#[derive(Resource, Deref, DerefMut, Clone)]
pub struct Settings(pub PlayerSettings);

impl Settings {
    /// The saved settings, with `--pace` applied (and saved) if given. A
    /// broken settings file is reported and ignored rather than stopping
    /// the game; a bad `--pace` is an error.
    pub fn load(pace: Option<&str>) -> Result<Self, String> {
        let path = settings_path();
        let mut s = match &path {
            Some(path) => PlayerSettings::load(path).unwrap_or_else(|e| {
                eprintln!("warning: ignoring settings: {e}");
                PlayerSettings::default()
            }),
            None => PlayerSettings::default(),
        };
        if let Some(p) = pace {
            s.profile = RunnerProfile::from_pace(p).map_err(|e| format!("--pace {p}: {e}"))?;
            let settings = Settings(s);
            settings.save();
            return Ok(settings);
        }
        eprintln!("pace {} per km (change it in Settings)", s.pace());
        Ok(Settings(s))
    }

    /// Writes the settings file, reporting (not failing on) errors.
    pub fn save(&self) {
        let Some(path) = settings_path() else {
            eprintln!("warning: no home folder, settings not saved");
            return;
        };
        match self.0.save(&path) {
            Ok(()) => eprintln!("settings saved to {}", path.display()),
            Err(e) => eprintln!("warning: settings not saved: {e}"),
        }
    }
}

/// The rows of the settings page.
#[derive(Component, Clone, Copy, PartialEq, Eq)]
enum Row {
    Sensitivity,
    FieldOfView,
    Pace,
    MapOnGround,
    Fullscreen,
    Shadows,
    Descriptions,
    EndOnDsq,
    SoundVolume,
    MusicVolume,
    Back,
}

/// Which menu the page was opened from.
#[derive(Resource, Clone, Copy, PartialEq, Eq)]
enum OpenedFrom {
    MainMenu,
    PauseMenu,
}

/// Asks for the page to be drawn (when it opens).
#[derive(Resource)]
struct Rebuild;

#[derive(Component)]
struct PageRoot;

pub struct SettingsPlugin;

impl Plugin for SettingsPlugin {
    fn build(&self, app: &mut App) {
        let on_page = in_state(MenuPage::Settings).or_else(in_state(Play::Settings));
        app.add_systems(OnEnter(MenuPage::Settings), open_from_main_menu)
            .add_systems(OnEnter(Play::Settings), open_from_pause_menu)
            .add_systems(
                Update,
                (act, build.run_if(resource_exists::<Rebuild>), show_values)
                    .chain()
                    .run_if(on_page),
            )
            .add_systems(Update, (toggle_fullscreen_key, apply_window_mode).chain());
    }
}

fn open_from_main_menu(commands: Commands, focus: ResMut<Focus>) {
    open(commands, focus, OpenedFrom::MainMenu);
}

fn open_from_pause_menu(commands: Commands, focus: ResMut<Focus>) {
    open(commands, focus, OpenedFrom::PauseMenu);
}

fn open(mut commands: Commands, mut focus: ResMut<Focus>, from: OpenedFrom) {
    commands.insert_resource(from);
    commands.insert_resource(Rebuild);
    focus.at = None;
}

fn value(row: Row, s: &PlayerSettings) -> String {
    match row {
        Row::Sensitivity => format!("{:.1}x", s.mouse_sensitivity),
        Row::FieldOfView => format!("{:.0} deg", s.fov_deg),
        Row::Pace => format!("{} /km", s.pace()),
        Row::MapOnGround => if s.map_on_ground { "On" } else { "Off" }.to_string(),
        Row::Fullscreen => if s.fullscreen { "On" } else { "Off" }.to_string(),
        Row::Shadows => if s.shadows { "On" } else { "Off" }.to_string(),
        Row::Descriptions => s.descriptions.label().to_string(),
        Row::EndOnDsq => if s.end_race_on_dsq { "On" } else { "Off" }.to_string(),
        Row::SoundVolume => percent(s.sound_volume),
        Row::MusicVolume => percent(s.music_volume),
        Row::Back => String::new(),
    }
}

fn percent(volume: f32) -> String {
    format!("{:.0}%", volume * 100.0)
}

fn build(
    mut commands: Commands,
    settings: Res<Settings>,
    from: Res<OpenedFrom>,
    old: Query<Entity, With<PageRoot>>,
) {
    commands.remove_resource::<Rebuild>();
    for e in &old {
        commands.entity(e).despawn();
    }
    let root = commands
        .spawn((PageRoot, left_panel_root_from_top(30)))
        .id();
    match *from {
        OpenedFrom::MainMenu => {
            commands.entity(root).insert((
                DespawnOnExit(MenuPage::Settings),
                DespawnOnExit(Screen::Menu),
            ));
        }
        OpenedFrom::PauseMenu => {
            commands.entity(root).insert((
                DespawnOnExit(Play::Settings),
                DespawnOnExit(Screen::Running),
                BackgroundColor(SCRIM),
            ));
        }
    }
    let page = commands
        .spawn((
            panel(Node {
                width: px(780),
                row_gap: px(6),
                ..default()
            }),
            ChildOf(root),
        ))
        .id();
    commands.spawn((
        text("Settings", HEADING, INK),
        Node {
            margin: UiRect::bottom(px(24)),
            ..default()
        },
        ChildOf(page),
    ));
    let s = &settings.0;
    let pace_note = match *from {
        OpenedFrom::MainMenu => "Your pace on a flat path",
        OpenedFrom::PauseMenu => "Your pace on a flat path, from your next start",
    };
    let rows = [
        (
            Row::Sensitivity,
            "Mouse sensitivity",
            "How fast the view turns",
        ),
        (Row::FieldOfView, "Field of view", "Vertical, in degrees"),
        (Row::Pace, "Pace", pace_note),
        (
            Row::MapOnGround,
            "Map on the ground",
            "On draws the map on the terrain; off shows natural ground. From your next start from the menu",
        ),
        (
            Row::Fullscreen,
            "Fullscreen",
            "Fills the screen. F11 toggles it anywhere",
        ),
        (
            Row::Shadows,
            "Shadows",
            "The sun's shadows from trees, buildings and hills. Off is faster on a slow machine. Takes effect at once",
        ),
        (
            Row::Descriptions,
            "Descriptions",
            "Control descriptions on your left arm: the course's own choice, symbols or text. From your next start",
        ),
        (
            Row::EndOnDsq,
            "End the race on a DSQ",
            "On ends the run at once and shows the results when you are disqualified. Off lets you carry on",
        ),
        (
            Row::SoundVolume,
            "Sound volume",
            "Footsteps, beeps, wind and birds",
        ),
        (Row::MusicVolume, "Music volume", "The menu music"),
    ];
    let back_row = rows.len() as u16;
    for (i, (row, name, note)) in rows.into_iter().enumerate() {
        let e = spawn_stepper(
            &mut commands,
            page,
            Focusable::at(0, i as u16),
            name,
            value(row, s),
            Some(note),
        );
        commands.entity(e).insert(row);
        if i == 0 {
            commands.entity(e).insert(DefaultFocus);
        }
    }
    let saved_to = settings_path().map_or_else(
        || "Not saved: no home folder".to_string(),
        |p| format!("Saved to {}", p.display()),
    );
    commands.spawn((
        text(saved_to, LABEL, MUTED),
        Node {
            margin: UiRect::vertical(px(20)),
            ..default()
        },
        ChildOf(page),
    ));
    commands.spawn((
        button("Back", Look::Plain, Focusable::at(0, back_row)),
        Row::Back,
        ChildOf(page),
    ));
    commands.spawn((
        text(
            "Left and right change a value. Esc goes back.",
            LABEL,
            MUTED,
        ),
        Node {
            margin: UiRect::top(px(20)),
            ..default()
        },
        ChildOf(page),
    ));
}

fn act(
    mut settings: ResMut<Settings>,
    from: Option<Res<OpenedFrom>>,
    rows: Query<&Row>,
    input: Res<UiInput>,
    mut menu: ResMut<NextState<MenuPage>>,
    mut play: ResMut<NextState<Play>>,
) {
    let mut changed = false;
    for &(entity, by) in &input.steps {
        let Ok(row) = rows.get(entity) else {
            continue;
        };
        let before = settings.0.clone();
        match row {
            Row::Sensitivity => settings.step_sensitivity(by),
            Row::FieldOfView => settings.step_fov(by),
            Row::Pace => settings.step_pace(by),
            Row::MapOnGround => settings.toggle_map_on_ground(),
            Row::Fullscreen => settings.toggle_fullscreen(),
            Row::Shadows => settings.toggle_shadows(),
            Row::Descriptions => settings.step_descriptions(by),
            Row::EndOnDsq => settings.toggle_end_race_on_dsq(),
            Row::SoundVolume => settings.step_sound_volume(by),
            Row::MusicVolume => settings.step_music_volume(by),
            Row::Back => {}
        }
        changed |= settings.0 != before;
    }
    if changed {
        settings.save();
    }
    let leave = input.back
        || input
            .activated
            .iter()
            .any(|e| rows.get(*e).is_ok_and(|r| *r == Row::Back));
    if leave {
        match from.as_deref() {
            Some(OpenedFrom::PauseMenu) => play.set(Play::Paused),
            _ => menu.set(MenuPage::Main),
        }
    }
}

/// Writes each value's text when a setting changes, in place.
fn show_values(
    settings: Res<Settings>,
    rows: Query<&Row>,
    mut values: Query<(&StepValue, &mut Text)>,
) {
    if !settings.is_changed() {
        return;
    }
    for (step, mut text) in &mut values {
        let Ok(row) = rows.get(step.0) else {
            continue;
        };
        let shown = value(*row, &settings.0);
        if text.0 != shown {
            text.0 = shown;
        }
    }
}

/// F11 toggles fullscreen anywhere in the game, and saves it.
fn toggle_fullscreen_key(keys: Res<ButtonInput<KeyCode>>, mut settings: ResMut<Settings>) {
    if keys.just_pressed(KeyCode::F11) {
        settings.toggle_fullscreen();
        settings.save();
    }
}

/// Keeps the window's mode in step with the fullscreen setting: at start,
/// and whenever the setting changes.
fn apply_window_mode(
    settings: Res<Settings>,
    mut window: Single<&mut Window, With<bevy::window::PrimaryWindow>>,
) {
    use bevy::window::{MonitorSelection, WindowMode};
    let wanted = if settings.fullscreen {
        WindowMode::BorderlessFullscreen(MonitorSelection::Current)
    } else {
        WindowMode::Windowed
    };
    if window.mode != wanted {
        window.mode = wanted;
    }
}
