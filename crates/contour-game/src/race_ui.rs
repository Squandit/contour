//! The race on screen: the start countdown, feeding the rules crate, short
//! messages and a clock. At the finish it saves the run and hands the
//! results to the results screen (`results.rs`).
//!
//! A run starts in the start box with a 5 second countdown (see
//! `contour_rules::start`). Until zero the runner can't move and the held
//! map shows its back; at zero the race clock starts.

use bevy::prelude::*;
use bevy::window::{CursorOptions, PrimaryWindow};
use contour_map::Point;
use contour_render::{RenderOptions, View, draw_course, draw_route, render_map};
use contour_rules::{
    Race, RaceEvent, RaceResult, RaceState, Recorder, Replay, Run, STANDING_SPEED_M_S, Split,
    StartCountdown, StartEvent, StartPhase,
};

use crate::fade::{Fade, FadeTo, Then};
use crate::runner::{Disqualified, GameSet, Hands, Player, RunSetup, is_locked, new_player};
use crate::settings::Settings;
use crate::sound::SoundCue;
use crate::textures::mipmapped_image;
use crate::ui_style::clock;
use crate::{Game, Play, Screen};

/// Seconds a message stays on screen.
const NOTICE_S: f32 = 3.0;
/// Seconds between the finish and the results screen, so the finish
/// itself is seen.
const RESULTS_AFTER_S: f32 = 1.5;
/// Seconds between a DSQ and the results when the setting ends the race
/// on a DSQ: at once.
const DSQ_RESULTS_AFTER_S: f32 = 0.0;
/// Pixels on the long side of the route map on the results screen.
const ROUTE_MAP_PIXELS: f64 = 2400.0;
/// The most pixels per paper mm for the route map.
const ROUTE_MAP_MAX_PIXELS_PER_MM: f64 = 14.0;

/// The run being recorded, from the start punch to the finish.
#[derive(Resource, Default)]
struct RunRecorder(Recorder);

/// The runner's race on the chosen course.
#[derive(Resource, Deref, DerefMut)]
pub struct RaceRes(pub Race);

/// The start countdown. Reset on every start and restart.
#[derive(Resource, Deref, DerefMut)]
pub struct Countdown(pub StartCountdown);

/// Puts the runner back at the start with a fresh race.
#[derive(Message)]
pub struct RestartRun;

/// Everything the results screen shows, made at the finish.
#[derive(Resource)]
pub struct LastResult {
    pub course: String,
    pub map: String,
    pub result: RaceResult,
    pub total_s: f64,
    pub splits: Vec<Split>,
    /// The name of each split's control: its number, or "Finish".
    pub labels: Vec<String>,
    /// Seconds standing still on each leg.
    pub standing: Vec<f64>,
    /// Missing controls by name, for a mispunch.
    pub missing: Vec<String>,
    /// The course and the route on the map, and its width over height.
    pub route_map: Handle<Image>,
    pub route_aspect: f32,
    /// Where the run was saved, or why it wasn't.
    pub saved: Result<String, String>,
}

/// Counts down from the finish to the results screen.
#[derive(Resource)]
struct ResultsDue(f32);

/// The message on screen and how long it has left.
#[derive(Resource, Default)]
struct Notice {
    text: String,
    left_s: f32,
}

impl Notice {
    fn show(&mut self, text: impl Into<String>) {
        self.text = text.into();
        self.left_s = NOTICE_S;
    }
}

#[derive(Component)]
struct ClockText;

/// The big countdown number in the middle of the screen, then "Go!".
#[derive(Component)]
struct CountdownText;

/// The size and colour of the countdown text, so the font is only changed
/// when they change (a new font size makes a new glyph atlas).
#[derive(Clone, Copy, PartialEq)]
struct CountdownLook {
    size: f32,
    colour: Color,
}

#[derive(Component)]
struct NoticeText;

/// The "click to run" help, shown while the mouse is free.
#[derive(Component)]
struct HintPanel;

pub struct RaceUiPlugin;

impl Plugin for RaceUiPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<RestartRun>()
            .add_systems(
                OnEnter(Screen::Running),
                (
                    begin_race.in_set(RunSetup::Resources),
                    spawn_hud.in_set(RunSetup::Rest),
                ),
            )
            .add_systems(
                Update,
                (restart, run_countdown, update_race)
                    .chain()
                    .in_set(GameSet::Race)
                    .run_if(in_state(Screen::Running)),
            )
            .add_systems(
                Update,
                show_results_when_due
                    .in_set(GameSet::Race)
                    .after(update_race)
                    .run_if(in_state(Play::Running)),
            )
            .add_systems(
                Update,
                (
                    update_clock,
                    update_notice,
                    update_hint,
                    update_countdown_text,
                )
                    .in_set(GameSet::View)
                    .run_if(in_state(Screen::Running)),
            );
    }
}

/// A fresh race, recorder and message line for a new run.
fn begin_race(world: &mut World) {
    let race = RaceRes(world.resource::<Game>().new_race());
    world.insert_resource(race);
    world.insert_resource(Countdown(StartCountdown::new()));
    world.insert_resource(RunRecorder::default());
    world.insert_resource(Notice::default());
    world.remove_resource::<ResultsDue>();
}

fn spawn_hud(mut commands: Commands, game: Res<Game>) {
    let shadow = TextShadow::default();
    let scoped = DespawnOnExit(Screen::Running);
    commands.spawn((
        ClockText,
        Text::new("0:00"),
        TextFont::from_font_size(30.0),
        TextColor(Color::WHITE),
        shadow,
        Node {
            position_type: PositionType::Absolute,
            top: px(10),
            right: px(16),
            ..default()
        },
        scoped.clone(),
    ));
    commands.spawn((
        Text::new(format!("Course {}", game.course.name)),
        TextFont::from_font_size(18.0),
        TextColor(Color::srgba(1.0, 1.0, 1.0, 0.8)),
        shadow,
        Node {
            position_type: PositionType::Absolute,
            top: px(46),
            right: px(16),
            ..default()
        },
        scoped.clone(),
    ));
    // A full-width strip near the top, with the message centred in it.
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                top: percent(14),
                width: percent(100),
                justify_content: JustifyContent::Center,
                ..default()
            },
            scoped.clone(),
        ))
        .with_child((
            NoticeText,
            Text::new(""),
            TextFont::from_font_size(42.0),
            TextColor(Color::WHITE),
            shadow,
        ));
    // The countdown, big, in the upper middle of the view.
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                top: percent(18),
                width: percent(100),
                justify_content: JustifyContent::Center,
                ..default()
            },
            scoped.clone(),
        ))
        .with_child((
            CountdownText,
            Text::new(""),
            TextFont::from_font_size(COUNT_SIZE),
            TextColor(Color::WHITE),
            shadow,
        ));
    commands
        .spawn((
            HintPanel,
            Node {
                position_type: PositionType::Absolute,
                bottom: px(24),
                width: percent(100),
                justify_content: JustifyContent::Center,
                ..default()
            },
            Visibility::Hidden,
            scoped,
        ))
        .with_child((
            Text::new(
                "Click to run.  WASD move, mouse look, hold right mouse for the map \
                 (wheel zooms), C compass, R restart, Esc pause.",
            ),
            TextFont::from_font_size(20.0),
            TextColor(Color::WHITE),
            shadow,
            TextLayout::justify(Justify::Center),
        ));
}

/// R (while running), or Restart and Run again in the menus, puts the
/// runner back at the start with a fresh race. A new pace from the
/// settings counts from here.
#[allow(clippy::too_many_arguments)] // Bevy systems take their data as parameters.
fn restart(
    mut commands: Commands,
    keys: Res<ButtonInput<KeyCode>>,
    play: Res<State<Play>>,
    mut asked: MessageReader<RestartRun>,
    fade: Res<Fade>,
    mut fades: MessageWriter<FadeTo>,
    game: Res<Game>,
    settings: Res<Settings>,
    mut player: ResMut<Player>,
    mut race: ResMut<RaceRes>,
    mut countdown: ResMut<Countdown>,
    mut notice: ResMut<Notice>,
    mut recorder: ResMut<RunRecorder>,
) {
    // The key fades out and back in; the reset itself happens at black,
    // when the fade sends RestartRun.
    if *play.get() == Play::Running && keys.just_pressed(KeyCode::KeyR) && !fade.busy() {
        fades.write(FadeTo(Then::Restart));
    }
    if asked.read().count() == 0 {
        return;
    }
    *player = new_player(&game, settings.profile);
    race.0 = game.new_race();
    countdown.0 = StartCountdown::new();
    recorder.0 = Recorder::new();
    commands.remove_resource::<ResultsDue>();
    notice.show("Back at the start");
}

/// Runs the start countdown, which begins once the mouse is captured, and
/// starts the race clock at zero.
fn run_countdown(
    time: Res<Time>,
    cursor: Single<&CursorOptions, With<PrimaryWindow>>,
    mut countdown: ResMut<Countdown>,
    mut race: ResMut<RaceRes>,
    mut cues: MessageWriter<SoundCue>,
) {
    let mut events = Vec::new();
    if !countdown.begun() {
        if !is_locked(&cursor) {
            return;
        }
        events.extend(countdown.begin());
    }
    events.extend(countdown.update(time.delta_secs_f64()));
    for event in events {
        play_start_sound(event, &mut cues);
        if event == StartEvent::Go {
            // The race starts at the countdown's zero.
            race.start_at(time.elapsed_secs_f64());
        }
    }
}

/// The start beeps. Called once for each number that comes up
/// (`emphasised` for the last five, which get a short beep each) and once
/// at zero (the long start beep), at the moment they show.
fn play_start_sound(event: StartEvent, cues: &mut MessageWriter<SoundCue>) {
    match event {
        StartEvent::Number {
            emphasised: true, ..
        } => {
            cues.write(SoundCue::Countdown);
        }
        StartEvent::Number { .. } => {
            // Numbers before the last five are silent.
        }
        StartEvent::Go => {
            cues.write(SoundCue::Start);
        }
    }
}

/// Feeds the runner's position to the race and reacts to what happens.
/// Game time stops while paused, so the race clock does too.
#[allow(clippy::too_many_arguments)] // Bevy systems take their data as parameters.
fn update_race(
    mut commands: Commands,
    time: Res<Time>,
    game: Res<Game>,
    player: Res<Player>,
    hands: Res<Hands>,
    mut race: ResMut<RaceRes>,
    mut recorder: ResMut<RunRecorder>,
    mut images: ResMut<Assets<Image>>,
    mut violations: MessageReader<Disqualified>,
    settings: Res<Settings>,
    mut notice: ResMut<Notice>,
    mut cues: MessageWriter<SoundCue>,
    mut was_at_edge: Local<bool>,
) {
    // Said once each time the runner runs into the edge of the map.
    if player.at_edge && !*was_at_edge {
        notice.show("Edge of the map");
    }
    *was_at_edge = player.at_edge;
    let now = time.elapsed_secs_f64();
    let was_finished = race.state() == RaceState::Finished;
    let mut events = Vec::new();
    for v in violations.read() {
        events.extend(race.disqualify(v.0.reason()));
    }
    events.extend(race.update(now, player.pos));
    // With "End the race on a DSQ" on, a DSQ ends the run here and now.
    let mut ended_by_dsq = false;
    if settings.end_race_on_dsq
        && let Some(finished) = race.end_if_disqualified()
    {
        events.push(finished);
        ended_by_dsq = true;
    }
    // Record from the start punch until the finish frame.
    if !was_finished && race.start_time_s().is_some() {
        recorder
            .0
            .record(now, player.pos, player.heading, hands.reading_map);
    }
    for event in events {
        match event {
            // The big "Go!" on the countdown says it.
            RaceEvent::Started { .. } => {}
            RaceEvent::Punched {
                course_index,
                code,
                correct,
                ..
            } => {
                // A real SIAC beeps the same for a right or a wrong control.
                cues.write(SoundCue::Punch);
                let code = code.map(|c| format!(" ({c})")).unwrap_or_default();
                let number = course_index
                    .and_then(|i| game.course.numbers.get(i).copied().flatten())
                    .map(|n| n.to_string());
                match (correct, number) {
                    (true, Some(n)) => notice.show(format!("Punched {n}{code}")),
                    (true, None) => notice.show(format!("Punched{code}")),
                    (false, _) => notice.show(format!("Wrong control{code}")),
                }
            }
            RaceEvent::Disqualified { reason } => notice.show(format!("DSQ: {reason}")),
            RaceEvent::Finished { result, total_s } => {
                // A DSQ that ends the race isn't a finish to cheer.
                if !matches!(result, RaceResult::Dsq { .. }) {
                    cues.write(SoundCue::Finish);
                }
                notice.show(match &result {
                    RaceResult::Ok => format!("Finished {}", clock(total_s)),
                    RaceResult::Mispunch { .. } => "Mispunch".to_string(),
                    RaceResult::Dsq { reason } => format!("DSQ: {reason}"),
                });
                let replay = recorder.0.replay().clone();
                let start_time_s = race.start_time_s().unwrap_or(now);
                let standing =
                    replay.standing_time_per_leg(race.splits(), start_time_s, STANDING_SPEED_M_S);
                let (route_map, route_aspect) = route_map(&game, &replay, &mut images);
                let run = Run::new(
                    game.map_file.clone(),
                    game.course.name.clone(),
                    result.clone(),
                    total_s,
                    start_time_s,
                    race.splits().to_vec(),
                    replay,
                );
                let saved = match run.save() {
                    Ok(path) => {
                        eprintln!("saved run to {}", path.display());
                        Ok(path.display().to_string())
                    }
                    Err(e) => {
                        eprintln!("warning: run not saved: {e}");
                        Err(e.to_string())
                    }
                };
                let missing = match &result {
                    RaceResult::Mispunch { missing } => {
                        missing.iter().map(|i| control_label(&game, *i)).collect()
                    }
                    _ => Vec::new(),
                };
                commands.insert_resource(LastResult {
                    course: game.course.name.clone(),
                    map: game.name.clone(),
                    labels: race
                        .splits()
                        .iter()
                        .map(|s| control_label(&game, s.course_index))
                        .collect(),
                    splits: race.splits().to_vec(),
                    standing,
                    missing,
                    result,
                    total_s,
                    route_map,
                    route_aspect,
                    saved,
                });
                commands.insert_resource(ResultsDue(if ended_by_dsq {
                    DSQ_RESULTS_AFTER_S
                } else {
                    RESULTS_AFTER_S
                }));
            }
        }
    }
}

/// Opens the results a moment after the finish.
fn show_results_when_due(
    mut commands: Commands,
    time: Res<Time>,
    due: Option<ResMut<ResultsDue>>,
    mut play: ResMut<NextState<Play>>,
) {
    let Some(mut due) = due else {
        return;
    };
    due.0 -= time.delta_secs();
    if due.0 <= 0.0 {
        commands.remove_resource::<ResultsDue>();
        play.set(Play::Results);
    }
}

/// The name of a control on the course: its number, or "Finish".
fn control_label(game: &Game, course_index: usize) -> String {
    match game.course.numbers.get(course_index).copied().flatten() {
        Some(n) => n.to_string(),
        None => "Finish".to_string(),
    }
}

/// The course print area with the course and the route over it, and its
/// width over height. Rendered once, at the finish.
fn route_map(game: &Game, replay: &Replay, images: &mut Assets<Image>) -> (Handle<Image>, f32) {
    let area = game.course.print_area;
    let longest = area.width().max(area.height());
    let view = View {
        area,
        pixels_per_mm: (ROUTE_MAP_PIXELS / longest).min(ROUTE_MAP_MAX_PIXELS_PER_MM),
    };
    let mut pixmap = render_map(&game.map, &view, &RenderOptions::without_course_symbols());
    draw_course(
        &mut pixmap,
        &view,
        &game.event,
        &game.event.courses[game.course.index],
        game.standard,
    );
    // Ground metres to paper mm: the same origin, divided by the scale.
    let route: Vec<Point> = replay
        .samples
        .iter()
        .map(|s| s.position() * (1.0 / game.k))
        .collect();
    draw_route(&mut pixmap, &view, &route);
    let (w, h) = (pixmap.width(), pixmap.height());
    let handle = images.add(mipmapped_image(pixmap.take(), w, h));
    (handle, w as f32 / h.max(1) as f32)
}

fn update_clock(race: Res<RaceRes>, mut text: Single<&mut Text, With<ClockText>>) {
    let shown = clock(race.elapsed_s());
    if text.0 != shown {
        text.0 = shown;
    }
}

fn update_notice(
    time: Res<Time>,
    mut notice: ResMut<Notice>,
    mut text: Single<&mut Text, With<NoticeText>>,
) {
    notice.left_s = (notice.left_s - time.delta_secs()).max(0.0);
    let shown = if notice.left_s > 0.0 {
        notice.text.as_str()
    } else {
        ""
    };
    if text.0 != shown {
        text.0 = shown.to_string();
    }
}

/// Pixel sizes of the countdown: the first numbers, the last five, "Go!".
const COUNT_SIZE: f32 = 140.0;
const COUNT_LAST_SIZE: f32 = 210.0;
const COUNT_GO_SIZE: f32 = 190.0;

/// The countdown in big letters: white numbers, orange for the last five
/// and bigger, then a green "Go!" that fades out.
fn update_countdown_text(
    countdown: Res<Countdown>,
    mut text: Single<(&mut Text, &mut TextFont, &mut TextColor), With<CountdownText>>,
    mut shown: Local<Option<CountdownLook>>,
) {
    let (shown_text, look) = match countdown.phase() {
        StartPhase::Waiting | StartPhase::Started => (String::new(), None),
        StartPhase::Counting { number, emphasised } => {
            let look = if emphasised {
                CountdownLook {
                    size: COUNT_LAST_SIZE,
                    colour: Color::srgb(1.0, 0.55, 0.1),
                }
            } else {
                CountdownLook {
                    size: COUNT_SIZE,
                    colour: Color::WHITE,
                }
            };
            (number.to_string(), Some(look))
        }
        StartPhase::Go => {
            // Fully there for a second, then gone.
            let since = countdown.seconds_since_go().unwrap_or(0.0) as f32;
            let alpha = (1.0 - (since - 0.9) / 0.6).clamp(0.0, 1.0);
            (
                "Go!".to_string(),
                Some(CountdownLook {
                    size: COUNT_GO_SIZE,
                    colour: Color::srgba(0.35, 1.0, 0.4, alpha),
                }),
            )
        }
    };
    let (text_component, font, colour) = &mut *text;
    if text_component.0 != shown_text {
        text_component.0 = shown_text;
    }
    if let Some(look) = look {
        if colour.0 != look.colour {
            colour.0 = look.colour;
        }
        if shown.is_none_or(|s| s.size != look.size) {
            **font = TextFont::from_font_size(look.size);
        }
    }
    *shown = look;
}

/// The help text shows while running with the mouse still free (before
/// the first click).
fn update_hint(
    cursor: Single<&CursorOptions, With<PrimaryWindow>>,
    play: Res<State<Play>>,
    mut hint: Single<&mut Visibility, With<HintPanel>>,
) {
    let show = *play.get() == Play::Running && !is_locked(&cursor);
    let wanted = if show {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    };
    if **hint != wanted {
        **hint = wanted;
    }
}
