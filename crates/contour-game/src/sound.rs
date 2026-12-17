//! Game sound: the beeps, footsteps, the map rustling, wind, birds and
//! distant traffic. The recordings are CC0 and listed in
//! `assets/sounds/README.md`; the beeps are tones made by `contour-sound`.
//!
//! Systems elsewhere ask for a beep by writing a [`SoundCue`], which is
//! registered on every build (headless too), so the race can write cues
//! with no audio about. The [`SoundPlugin`] that plays them is only added
//! when there is a window and a sound card (`build_app`).
//!
//! Footsteps, breathing, the map and the ambience are read straight off the
//! run (`Player`, `Hands`) and everything that plays is despawned with the
//! run. Breathing is a recorded breath at a time, with the rate, loudness and
//! hardness set by how hard the runner is working (`contour_sound::breath`);
//! pausing cuts it off.
//! "Sound volume" in the settings scales all of it but the music.

use std::sync::Arc;

use bevy::asset::Asset;
use bevy::audio::{
    AddAudioSource, AudioPlayer, AudioSink, AudioSinkPlayback, AudioSource, ChannelCount,
    Decodable, PlaybackSettings, SampleRate, SpatialListener, SpatialScale, Volume,
};
use bevy::prelude::*;
use bevy::reflect::TypePath;
use contour_map::{MapStandard, Point};
use contour_sound::Rng;
use contour_sound::beeps;
use contour_sound::breath::{self, Breather, Exertion};
use contour_sound::steps::{Motion, Surface, Walker};

use crate::runner::{GameSet, Hands, Player, WorldCamera};
use crate::settings::Settings;
use crate::sim::RADIUS_M;
use crate::{Game, Play, Screen};

/// A sound someone asks for by name.
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub enum SoundCue {
    /// A control was punched, right or wrong: the SIAC's nine beeps.
    Punch,
    /// One of the last five numbers of the start countdown.
    Countdown,
    /// Zero: the long start beep.
    Start,
    /// The finish.
    Finish,
}

/// A tone made in code, as samples for the player.
#[derive(Asset, TypePath, Clone)]
struct Beep(Arc<[f32]>);

/// The stream the audio player pulls samples from.
struct BeepStream {
    data: Arc<[f32]>,
    at: usize,
}

impl Iterator for BeepStream {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        let s = self.data.get(self.at).copied();
        self.at += 1;
        s
    }
}

impl bevy::audio::Source for BeepStream {
    fn current_span_len(&self) -> Option<usize> {
        Some(self.data.len().saturating_sub(self.at))
    }

    fn channels(&self) -> ChannelCount {
        ChannelCount::MIN
    }

    fn sample_rate(&self) -> SampleRate {
        SampleRate::new(beeps::SAMPLE_RATE).unwrap_or(SampleRate::MIN)
    }

    fn total_duration(&self) -> Option<std::time::Duration> {
        Some(std::time::Duration::from_secs_f32(
            self.data.len() as f32 / beeps::SAMPLE_RATE as f32,
        ))
    }
}

impl Decodable for Beep {
    type Decoder = BeepStream;

    fn decoder(&self) -> BeepStream {
        BeepStream {
            data: self.0.clone(),
            at: 0,
        }
    }
}

// Loudness of each sound before the player's volume setting, linear.
const SIAC_LEVEL: f32 = 0.9;
const COUNTDOWN_LEVEL: f32 = 0.7;
const START_LEVEL: f32 = 0.8;
const FINISH_LEVEL: f32 = 0.8;
/// A footstep at a jog; harder and softer ones scale from this.
const STEP_LEVEL: f32 = 0.5;
/// The thump layer under a heavy landing.
const LAND_LEVEL: f32 = 0.45;
const MAP_UP_LEVEL: f32 = 0.6;
const MAP_DOWN_LEVEL: f32 = 0.3;
/// Wind on a bush map, and on a sprint map (where the town breaks it up).
const WIND_BUSH: f32 = 0.5;
const WIND_SPRINT: f32 = 0.22;
const TRAFFIC_LEVEL: f32 = 0.35;
/// A breath at full effort; softer efforts scale down from this.
const BREATH_LEVEL: f32 = 0.6;
/// How far ahead, in metres, the climb is measured for the breathing.
const BREATH_SLOPE_LOOKAHEAD_M: f64 = 2.0;
const BIRD_LEVEL: f32 = 0.55;
/// Birds are spatial: one unit of sound distance is this many metres'
/// worth of fade. At 0.07 a bird 14 m away is at full level, and one 40 m
/// away at about an eighth.
const BIRD_SPATIAL_SCALE: f32 = 0.07;
/// Birds appear this far from the runner, in metres, and this high above
/// the eyes.
const BIRD_DISTANCE_M: (f32, f32) = (10.0, 40.0);
const BIRD_HEIGHT_M: (f32, f32) = (3.0, 12.0);
/// Seconds between one bird phrase and the next.
const BIRD_GAP_S: (f32, f32) = (6.0, 20.0);

/// Every sound the game plays, loaded once at start.
#[derive(Resource)]
struct SoundBank {
    siac: Handle<Beep>,
    countdown: Handle<Beep>,
    start: Handle<Beep>,
    finish: Handle<Beep>,
    /// Indexed like `Surface::ALL`.
    steps: Vec<Vec<Handle<AudioSource>>>,
    land: Handle<AudioSource>,
    map_up: Handle<AudioSource>,
    map_down: Handle<AudioSource>,
    wind: Handle<AudioSource>,
    traffic: Handle<AudioSource>,
    birds: Vec<Handle<AudioSource>>,
    /// The breaths, calmest first.
    breaths: Vec<Handle<AudioSource>>,
}

/// How many bird phrases there are (`ambience/birds_1.ogg` and on).
const BIRD_PHRASES: usize = 8;

/// A looping sound that runs under the whole run, with the level it plays
/// at before the volume setting.
#[derive(Component)]
struct Ambience {
    level: f32,
    /// Wind swells and drops a little, slowly.
    gusty: bool,
}

/// State of the footsteps and the random choices for this run.
#[derive(Resource)]
struct Steps {
    walker: Walker,
    rng: Rng,
    last_pos: Option<Point>,
    /// The variant played last on each surface, so none plays twice in a row.
    last_variant: [usize; Surface::ALL.len()],
}

/// How hard the runner is breathing, and when the next breath is due.
#[derive(Resource)]
struct Breathing(Breather);

/// A breath being played, so a pause can cut it off.
#[derive(Component)]
struct BreathSound;

/// When the next bird calls.
#[derive(Resource)]
struct BirdClock {
    left_s: f32,
    rng: Rng,
    last: usize,
}

pub struct SoundPlugin;

impl Plugin for SoundPlugin {
    fn build(&self, app: &mut App) {
        app.add_audio_source::<Beep>()
            .add_systems(Startup, load_bank)
            .add_systems(OnEnter(Play::Paused), silence_breathing)
            .add_systems(
                OnEnter(Screen::Running),
                (start_run_sound, spawn_ambience).chain(),
            )
            .add_systems(
                Update,
                (
                    play_cues,
                    footsteps
                        .after(GameSet::Walk)
                        .run_if(in_state(Play::Running)),
                    breathing
                        .after(GameSet::Walk)
                        .run_if(in_state(Play::Running)),
                    (map_rustle, add_listener, birds, shape_ambience)
                        .run_if(in_state(Screen::Running)),
                ),
            );
    }
}

fn seed() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(1, |d| d.as_nanos() as u64)
}

fn load_bank(
    mut commands: Commands,
    assets: Res<AssetServer>,
    mut beep_assets: ResMut<Assets<Beep>>,
) {
    let mut beep = |samples: Vec<f32>| beep_assets.add(Beep(samples.into()));
    let siac = beep(beeps::siac());
    let countdown = beep(beeps::countdown());
    let start = beep(beeps::start());
    let finish = beep(beeps::finish());
    let steps = Surface::ALL
        .iter()
        .map(|s| (0..s.variants()).map(|i| assets.load(s.file(i))).collect())
        .collect();
    commands.insert_resource(SoundBank {
        siac,
        countdown,
        start,
        finish,
        steps,
        land: assets.load("sounds/steps/land.ogg"),
        map_up: assets.load("sounds/map/map_up.ogg"),
        map_down: assets.load("sounds/map/map_down.ogg"),
        wind: assets.load("sounds/ambience/wind.ogg"),
        traffic: assets.load("sounds/ambience/traffic.ogg"),
        birds: (1..=BIRD_PHRASES)
            .map(|i| assets.load(format!("sounds/ambience/birds_{i}.ogg")))
            .collect(),
        breaths: (0..breath::CLIPS)
            .map(|i| assets.load(breath::clip_file(i)))
            .collect(),
    });
}

/// Plays a one-shot sound for the length of the run.
fn one_shot(commands: &mut Commands, handle: Handle<AudioSource>, volume: f32, speed: f32) {
    commands.spawn((
        AudioPlayer(handle),
        PlaybackSettings::DESPAWN
            .with_volume(Volume::Linear(volume))
            .with_speed(speed),
        DespawnOnExit(Screen::Running),
    ));
}

fn play_cues(
    mut commands: Commands,
    mut cues: MessageReader<SoundCue>,
    bank: Option<Res<SoundBank>>,
    settings: Res<Settings>,
) {
    let Some(bank) = bank else {
        return;
    };
    for cue in cues.read() {
        let (handle, level) = match cue {
            SoundCue::Punch => (&bank.siac, SIAC_LEVEL),
            SoundCue::Countdown => (&bank.countdown, COUNTDOWN_LEVEL),
            SoundCue::Start => (&bank.start, START_LEVEL),
            SoundCue::Finish => (&bank.finish, FINISH_LEVEL),
        };
        commands.spawn((
            AudioPlayer(handle.clone()),
            PlaybackSettings::DESPAWN.with_volume(Volume::Linear(level * settings.sound_volume)),
            DespawnOnExit(Screen::Running),
        ));
    }
}

/// Fresh footstep and bird state for each run.
fn start_run_sound(mut commands: Commands) {
    commands.insert_resource(Steps {
        walker: Walker::new(),
        rng: Rng::new(seed()),
        last_pos: None,
        last_variant: [usize::MAX; Surface::ALL.len()],
    });
    commands.insert_resource(Breathing(Breather::new(seed() ^ 0xB4EA)));
    let mut rng = Rng::new(seed() ^ 0xB12D);
    commands.insert_resource(BirdClock {
        left_s: rng.range(3.0, 8.0),
        rng,
        last: usize::MAX,
    });
}

/// What the ground is under `p`.
fn surface_at(game: &Game, p: Point) -> Surface {
    if game.world.on_stairs(p, RADIUS_M) {
        return Surface::Paving;
    }
    let id = game
        .rasters
        .ground
        .cell_at(p)
        .map_or(0, |(x, y)| *game.rasters.ground.get(x, y));
    Surface::of_raster_id(id, game.standard)
}

/// One footstep per stride, by what the ground is.
fn footsteps(
    mut commands: Commands,
    player: Res<Player>,
    game: Res<Game>,
    bank: Option<Res<SoundBank>>,
    settings: Res<Settings>,
    steps: Option<ResMut<Steps>>,
) {
    let (Some(bank), Some(mut steps)) = (bank, steps) else {
        return;
    };
    let moved = steps.last_pos.map_or(0.0, |p| p.distance(player.pos));
    steps.last_pos = Some(player.pos);
    // A restart puts the runner back at the start in one frame: not a run.
    let moved_m = if moved > 3.0 { 0.0 } else { moved as f32 };
    let footfall = steps.walker.update(Motion {
        moved_m,
        speed: player.velocity.length() as f32,
        on_ground: player.air.on_ground(),
        vertical_speed: player.air.speed,
    });
    let Some(footfall) = footfall else {
        return;
    };
    let surface = surface_at(&game, player.pos);
    let index = surface as usize;
    let variants = &bank.steps[index];
    // Any variant but the one before.
    let mut pick = steps.rng.index(variants.len());
    if pick == steps.last_variant[index] {
        pick = (pick + 1) % variants.len();
    }
    steps.last_variant[index] = pick;
    let level = STEP_LEVEL * footfall.strength * surface.loudness() * steps.rng.range(0.85, 1.15);
    let mut pitch = steps.rng.range(0.93, 1.07);
    let master = settings.sound_volume;
    if footfall.heavy {
        pitch *= 0.92;
        one_shot(&mut commands, bank.land.clone(), LAND_LEVEL * master, pitch);
    }
    let level = if footfall.heavy { level * 1.5 } else { level };
    one_shot(&mut commands, variants[pick].clone(), level * master, pitch);
}

/// How steeply the ground rises straight ahead of the runner, as rise over
/// run (0.1 is a 10% climb; downhill is negative).
fn gradient_ahead(game: &Game, player: &Player) -> f32 {
    let speed = player.velocity.length();
    if speed < 0.1 {
        return 0.0;
    }
    let ahead = player.pos + player.velocity * (BREATH_SLOPE_LOOKAHEAD_M / speed);
    (game.heights.sample(ahead) - game.heights.sample(player.pos)) / BREATH_SLOPE_LOOKAHEAD_M as f32
}

/// The runner's breathing: silent at rest, a breath at a time as they run,
/// harder and faster when sprinting or climbing, and settling slowly after.
#[allow(clippy::too_many_arguments)] // Bevy systems take their data as parameters.
fn breathing(
    mut commands: Commands,
    time: Res<Time>,
    player: Res<Player>,
    hands: Res<Hands>,
    game: Res<Game>,
    bank: Option<Res<SoundBank>>,
    settings: Res<Settings>,
    breathing: Option<ResMut<Breathing>>,
) {
    let (Some(bank), Some(mut breathing)) = (bank, breathing) else {
        return;
    };
    let exertion = Exertion {
        speed_m_s: player.velocity.length() as f32,
        flat_speed_m_s: player.profile.flat_speed_m_s(),
        sprinting: hands.sprinting,
        gradient: gradient_ahead(&game, &player),
    };
    // A hitch must not stretch the time between breaths.
    let Some(breath) = breathing.0.update(time.delta_secs().min(0.1), &exertion) else {
        return;
    };
    let Some(handle) = bank.breaths.get(breath.clip) else {
        return;
    };
    commands.spawn((
        AudioPlayer(handle.clone()),
        PlaybackSettings::DESPAWN
            .with_volume(Volume::Linear(
                BREATH_LEVEL * breath.volume * settings.sound_volume,
            ))
            .with_speed(breath.pitch),
        BreathSound,
        DespawnOnExit(Screen::Running),
    ));
}

/// Pausing cuts off a breath that is still sounding.
fn silence_breathing(mut commands: Commands, breaths: Query<Entity, With<BreathSound>>) {
    for e in &breaths {
        commands.entity(e).despawn();
    }
}

/// The map rustles as it comes up, and more quietly as it goes down.
fn map_rustle(
    mut commands: Commands,
    hands: Res<Hands>,
    bank: Option<Res<SoundBank>>,
    settings: Res<Settings>,
    mut was_up: Local<bool>,
) {
    let Some(bank) = bank else {
        return;
    };
    if hands.reading_map == *was_up {
        return;
    }
    *was_up = hands.reading_map;
    let (handle, level) = if hands.reading_map {
        (&bank.map_up, MAP_UP_LEVEL)
    } else {
        (&bank.map_down, MAP_DOWN_LEVEL)
    };
    one_shot(
        &mut commands,
        handle.clone(),
        level * settings.sound_volume,
        1.0,
    );
}

/// Wind on every map, birds on bush maps only (see [`birds`]) and distant
/// traffic on sprint maps, looping until the run ends.
fn spawn_ambience(
    mut commands: Commands,
    bank: Option<Res<SoundBank>>,
    game: Res<Game>,
    settings: Res<Settings>,
) {
    let Some(bank) = bank else {
        return;
    };
    let bush = game.standard == MapStandard::Isom2017;
    let mut spawn = |handle: &Handle<AudioSource>, level: f32, gusty: bool| {
        commands.spawn((
            AudioPlayer(handle.clone()),
            PlaybackSettings::LOOP.with_volume(Volume::Linear(level * settings.sound_volume)),
            Ambience { level, gusty },
            DespawnOnExit(Screen::Running),
        ));
    };
    if bush {
        spawn(&bank.wind, WIND_BUSH, true);
    } else {
        spawn(&bank.wind, WIND_SPRINT, true);
        spawn(&bank.traffic, TRAFFIC_LEVEL, false);
    }
}

/// Follows the volume setting, and lets the wind swell and drop.
fn shape_ambience(
    time: Res<Time>,
    settings: Res<Settings>,
    mut loops: Query<(&Ambience, &mut AudioSink)>,
) {
    let t = time.elapsed_secs();
    for (ambience, mut sink) in &mut loops {
        // Two slow waves that never line up, from 0.75 to 1.25 of the level.
        let gust = if ambience.gusty {
            1.0 + 0.15 * (t * 0.21).sin() + 0.10 * (t * 0.47 + 1.3).sin()
        } else {
            1.0
        };
        sink.set_volume(Volume::Linear(
            ambience.level * gust * settings.sound_volume,
        ));
    }
}

/// The listener is the runner's head.
fn add_listener(mut commands: Commands, camera: Query<Entity, Added<WorldCamera>>) {
    for e in &camera {
        commands.entity(e).insert(SpatialListener::new(0.4));
    }
}

/// Now and then a bird calls from somewhere around, on bush maps.
fn birds(
    mut commands: Commands,
    time: Res<Time>,
    game: Res<Game>,
    bank: Option<Res<SoundBank>>,
    settings: Res<Settings>,
    clock: Option<ResMut<BirdClock>>,
    camera: Query<&GlobalTransform, With<WorldCamera>>,
) {
    let (Some(bank), Some(mut clock)) = (bank, clock) else {
        return;
    };
    if game.standard != MapStandard::Isom2017 {
        return;
    }
    let Ok(eyes) = camera.single() else {
        return;
    };
    clock.left_s -= time.delta_secs();
    if clock.left_s > 0.0 {
        return;
    }
    clock.left_s = clock.rng.range(BIRD_GAP_S.0, BIRD_GAP_S.1);
    let mut pick = clock.rng.index(bank.birds.len());
    if pick == clock.last {
        pick = (pick + 1) % bank.birds.len();
    }
    clock.last = pick;
    let angle = clock.rng.range(0.0, std::f32::consts::TAU);
    let distance = clock.rng.range(BIRD_DISTANCE_M.0, BIRD_DISTANCE_M.1);
    let height = clock.rng.range(BIRD_HEIGHT_M.0, BIRD_HEIGHT_M.1);
    let at = eyes.translation() + Vec3::new(angle.sin() * distance, height, angle.cos() * distance);
    let level = BIRD_LEVEL * clock.rng.range(0.6, 1.0) * settings.sound_volume;
    commands.spawn((
        AudioPlayer(bank.birds[pick].clone()),
        PlaybackSettings::DESPAWN
            .with_volume(Volume::Linear(level))
            .with_spatial(true)
            .with_spatial_scale(SpatialScale::new(BIRD_SPATIAL_SCALE)),
        Transform::from_translation(at),
        DespawnOnExit(Screen::Running),
    ));
}
