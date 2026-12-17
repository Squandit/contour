//! The first-person runner: cursor lock, mouse look, WASD movement and the
//! camera that follows the ground simulation in `sim.rs`.
//!
//! The mouse is captured while running. Esc, or the window losing focus,
//! opens the pause menu, which lets the mouse go. The race clock never
//! stops: as in a real race, a pause costs time.

use std::f32::consts::TAU;

use bevy::camera::ClearColorConfig;
use bevy::camera::visibility::RenderLayers;
use bevy::input::mouse::AccumulatedMouseMotion;
use bevy::prelude::*;
use bevy::window::{CursorGrabMode, CursorOptions, PrimaryWindow};
use contour_rules::RunnerProfile;

use crate::race_ui::Countdown;
use crate::settings::Settings;
use crate::sim::{self, EYE_HEIGHT, Input, Violation};
use crate::{Game, Play, Screen};

/// How far up or down you can look, in radians.
const PITCH_LIMIT: f32 = 1.45;
/// Render layer for the held map and compass, drawn by their own camera so
/// walls never poke through them.
pub const HELD_LAYER: usize = 1;

/// The order things happen each frame.
#[derive(SystemSet, Hash, Eq, PartialEq, Clone, Debug)]
pub enum GameSet {
    Input,
    Walk,
    Race,
    View,
}

/// The order of the systems that set up a run on entering
/// [`Screen::Running`]: the run's resources, then the cameras, then
/// everything that hangs off the cameras.
#[derive(SystemSet, Hash, Eq, PartialEq, Clone, Debug)]
pub enum RunSetup {
    Resources,
    Camera,
    Rest,
}

/// The runner on the ground.
#[derive(Resource, Deref, DerefMut)]
pub struct Player(pub sim::Runner);

/// What the player's hands are doing this frame.
#[derive(Resource, Default)]
pub struct Hands {
    /// Right mouse button held: the map is up.
    pub reading_map: bool,
    /// Shift held: sprinting. The map can't come up while sprinting.
    pub sprinting: bool,
}

impl Hands {
    pub fn effort(&self) -> contour_rules::Effort {
        if self.sprinting {
            contour_rules::Effort::Sprint
        } else if self.reading_map {
            contour_rules::Effort::ReadingMap
        } else {
            contour_rules::Effort::Run
        }
    }
}

/// Sent when walking broke a rule that disqualifies.
#[derive(Message)]
pub struct Disqualified(pub Violation);

/// Marks the camera at the runner's eyes.
#[derive(Component)]
pub struct WorldCamera;

/// A runner standing in the start box behind the start of the chosen
/// course, facing the first control.
pub fn new_player(game: &crate::loaded::Loaded, profile: RunnerProfile) -> Player {
    let mut runner = sim::Runner::new(sim::start_box(game), game.course.start_bearing);
    runner.profile = profile;
    Player(runner)
}

/// True while the mouse is captured by the game.
pub fn is_locked(cursor: &CursorOptions) -> bool {
    cursor.grab_mode == CursorGrabMode::Locked
}

pub struct RunnerPlugin;

impl Plugin for RunnerPlugin {
    fn build(&self, app: &mut App) {
        let running = in_state(Screen::Running);
        app.add_message::<Disqualified>()
            .init_resource::<Hands>()
            .configure_sets(
                Update,
                (GameSet::Input, GameSet::Walk, GameSet::Race, GameSet::View).chain(),
            )
            .configure_sets(
                OnEnter(Screen::Running),
                (RunSetup::Resources, RunSetup::Camera, RunSetup::Rest).chain(),
            )
            .add_systems(
                OnEnter(Screen::Running),
                (
                    insert_player.in_set(RunSetup::Resources),
                    spawn_camera.in_set(RunSetup::Camera),
                ),
            )
            .add_systems(OnEnter(Play::Running), grab_cursor)
            .add_systems(OnExit(Play::Running), release_cursor)
            .add_systems(
                Update,
                (cursor_input, look, hands)
                    .chain()
                    .in_set(GameSet::Input)
                    .run_if(in_state(Play::Running)),
            )
            .add_systems(
                Update,
                walk.in_set(GameSet::Walk).run_if(in_state(Play::Running)),
            )
            .add_systems(
                Update,
                (sync_camera, apply_view_settings)
                    .in_set(GameSet::View)
                    .run_if(running),
            );
    }
}

/// A fresh runner at the start, at the pace from the settings.
fn insert_player(world: &mut World) {
    let profile = world.resource::<Settings>().profile;
    let player = new_player(world.resource::<Game>(), profile);
    world.insert_resource(player);
    world.insert_resource(Hands::default());
}

/// The vertical field of view from the settings, in radians.
fn fov(settings: &Settings) -> f32 {
    settings.fov_deg.to_radians()
}

/// The runner's eyes, plus a second camera for the held map and compass.
fn spawn_camera(
    mut commands: Commands,
    player: Res<Player>,
    game: Res<Game>,
    settings: Res<Settings>,
    sky: Res<crate::lighting::Sky>,
) {
    let eye = commands
        .spawn((
            WorldCamera,
            Camera3d::default(),
            Projection::Perspective(PerspectiveProjection {
                fov: fov(&settings),
                near: 0.05,
                far: 3000.0,
                ..default()
            }),
            eye_transform(&player, &game),
            crate::haze(),
            crate::lighting::camera_look(&sky),
            DespawnOnExit(Screen::Running),
        ))
        .id();
    // Drawn on top of the world, with its own depth, so the held map never
    // sinks into walls or trees. Its field of view stays fixed, so the map
    // and compass are the same size whatever the setting.
    commands.spawn((
        Camera3d::default(),
        Camera {
            order: 1,
            clear_color: ClearColorConfig::None,
            ..default()
        },
        Projection::Perspective(PerspectiveProjection {
            fov: 70f32.to_radians(),
            near: 0.02,
            far: 5.0,
            ..default()
        }),
        RenderLayers::layer(HELD_LAYER),
        // The runner's arms are lit like the world.
        crate::lighting::held_camera_look(&sky),
        IsDefaultUiCamera,
        ChildOf(eye),
    ));
}

/// Applies a changed field of view.
fn apply_view_settings(
    settings: Res<Settings>,
    mut camera: Query<&mut Projection, With<WorldCamera>>,
) {
    if !settings.is_changed() {
        return;
    }
    for mut projection in &mut camera {
        if let Projection::Perspective(p) = projection.as_mut() {
            p.fov = fov(&settings);
        }
    }
}

/// Where the eyes are and which way they look. A heading of `b` turns the
/// camera by `-b` around Y, because bearings run clockwise.
pub fn eye_transform(player: &sim::Runner, game: &Game) -> Transform {
    let ground = game.heights.sample(player.pos);
    Transform {
        translation: Vec3::new(
            player.pos.x as f32,
            ground + player.air.height + EYE_HEIGHT,
            -player.pos.y as f32,
        ),
        rotation: Quat::from_rotation_y(-player.heading) * Quat::from_rotation_x(player.pitch),
        ..default()
    }
}

/// Captures the mouse when running starts or resumes, if the window has
/// focus. Otherwise a click captures it (see [`cursor_input`]).
fn grab_cursor(window: Single<(&Window, &mut CursorOptions), With<PrimaryWindow>>) {
    let (window, mut cursor) = window.into_inner();
    if window.focused {
        cursor.grab_mode = CursorGrabMode::Locked;
        cursor.visible = false;
    }
}

/// Lets the mouse go and lowers the map and the pace when leaving the
/// running view (pause, settings, results, menu).
fn release_cursor(
    mut cursor: Single<&mut CursorOptions, With<PrimaryWindow>>,
    mut hands: ResMut<Hands>,
) {
    cursor.grab_mode = CursorGrabMode::None;
    cursor.visible = true;
    *hands = Hands::default();
}

/// Esc, or losing focus while running, pauses. A click captures the mouse
/// if it isn't captured yet.
fn cursor_input(
    mouse: Res<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
    window: Single<(&Window, &mut CursorOptions), With<PrimaryWindow>>,
    mut play: ResMut<NextState<Play>>,
) {
    let (window, mut cursor) = window.into_inner();
    let locked = is_locked(&cursor);
    if keys.just_pressed(KeyCode::Escape) || (locked && !window.focused) {
        play.set(Play::Paused);
    } else if !locked && window.focused && mouse.just_pressed(MouseButton::Left) {
        cursor.grab_mode = CursorGrabMode::Locked;
        cursor.visible = false;
    }
}

/// Mouse look. Moving the mouse right turns you clockwise.
fn look(
    motion: Res<AccumulatedMouseMotion>,
    cursor: Single<&CursorOptions, With<PrimaryWindow>>,
    settings: Res<Settings>,
    mut player: ResMut<Player>,
) {
    if !is_locked(&cursor) {
        return;
    }
    let turn = settings.radians_per_pixel();
    player.heading = (player.heading + motion.delta.x * turn).rem_euclid(TAU);
    player.pitch = (player.pitch - motion.delta.y * turn).clamp(-PITCH_LIMIT, PITCH_LIMIT);
}

/// Right mouse button raises the map; Shift sprints and keeps it down.
fn hands(
    buttons: Res<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
    cursor: Single<&CursorOptions, With<PrimaryWindow>>,
    mut hands: ResMut<Hands>,
) {
    let locked = is_locked(&cursor);
    hands.sprinting =
        locked && (keys.pressed(KeyCode::ShiftLeft) || keys.pressed(KeyCode::ShiftRight));
    hands.reading_map = locked && !hands.sprinting && buttons.pressed(MouseButton::Right);
}

/// WASD moves the runner over the ground, once the mouse is captured.
#[allow(clippy::too_many_arguments)] // Bevy systems take their data as parameters.
fn walk(
    keys: Res<ButtonInput<KeyCode>>,
    time: Res<Time>,
    game: Res<Game>,
    hands: Res<Hands>,
    cursor: Single<&CursorOptions, With<PrimaryWindow>>,
    countdown: Res<Countdown>,
    mut player: ResMut<Player>,
    mut violations: MessageWriter<Disqualified>,
) {
    // Standing in the start box: no moving until the countdown reaches zero.
    if !is_locked(&cursor) || countdown.movement_locked() {
        return;
    }
    let axis = |plus: &[KeyCode], minus: &[KeyCode]| {
        let any = |keys_wanted: &[KeyCode]| keys_wanted.iter().any(|k| keys.pressed(*k));
        f32::from(u8::from(any(plus))) - f32::from(u8::from(any(minus)))
    };
    let input = Input {
        forward: axis(
            &[KeyCode::KeyW, KeyCode::ArrowUp],
            &[KeyCode::KeyS, KeyCode::ArrowDown],
        ),
        right: axis(
            &[KeyCode::KeyD, KeyCode::ArrowRight],
            &[KeyCode::KeyA, KeyCode::ArrowLeft],
        ),
        jump: keys.just_pressed(KeyCode::Space),
    };
    if let Some(v) = player.step(&game, input, hands.effort(), time.delta_secs()) {
        violations.write(Disqualified(v));
    }
}

/// Puts the camera at the runner's eyes.
fn sync_camera(
    player: Res<Player>,
    game: Res<Game>,
    mut camera: Single<&mut Transform, With<WorldCamera>>,
) {
    **camera = eye_transform(&player, &game);
}
