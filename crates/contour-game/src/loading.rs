//! Loading a map and course off the main thread, behind a loading screen.
//!
//! The terrain solve, the rasters, the 3D world and drawing the map
//! textures take seconds, so they run on Bevy's async compute pool while
//! the window keeps drawing. Picking another course on the map that is
//! already loaded only redraws the paper map, so it is quick.

use std::panic::AssertUnwindSafe;
use std::sync::{Arc, Mutex};

use bevy::prelude::*;
use bevy::tasks::futures::check_ready;
use bevy::tasks::{AsyncComputeTaskPool, Task};

use crate::backdrop::BackdropJob;
use crate::fade::{FadeTo, Then};
use crate::forest::{PendingForest, bake_pending};
use crate::held_map::paper_image;
use crate::loaded::{LoadRequest, Loaded, Stage};
use crate::natural_ground::{TerrainLook, TerrainStyle, terrain_look};
use crate::settings::Settings;
use crate::ui_style::{
    BODY, DefaultFocus, Focus, Focusable, HEADING, INK, LABEL, Look, MUTED, PAPER, RULE,
    SUBHEADING, UiInput, button, label, progress_offset, purple, screen_root, text,
};
use crate::world::{MapScoped, MapWorldBuilt, PendingTerrain};
use crate::{Game, Screen};

/// What to load when the loading screen opens.
#[derive(Resource)]
pub struct PendingLoad {
    pub request: LoadRequest,
    /// The course's name, when known, for the loading screen.
    pub course_name: Option<String>,
}

/// The texture of the paper map for the course being run, drawn while
/// loading.
#[derive(Resource)]
pub struct PaperTexture(pub Handle<Image>);

/// Everything the task hands back.
pub struct Prepared {
    loaded: Loaded,
    /// The ground texture, when the map is new or the ground look changed.
    terrain: Option<TerrainLook>,
    /// The forest's meshes, when the map's world is (re)built and has a
    /// forest.
    forest: Option<PendingForest>,
    /// Whether that texture has the map drawn on it.
    map_on_ground: bool,
    paper: Image,
}

pub struct Outcome {
    pub result: Result<Prepared, String>,
    /// The map that was loaded before, given back when loading failed.
    kept: Option<Loaded>,
}

/// The load in progress, and the step it is on.
#[derive(Resource)]
struct LoadJob {
    task: Task<Outcome>,
    stage: Arc<Mutex<Stage>>,
}

/// What the loading screen says is loading.
#[derive(Resource)]
struct Loading {
    map: String,
    course: Option<String>,
}

/// Why loading failed.
#[derive(Resource)]
struct LoadError(String);

#[derive(Component)]
struct StageText;

#[derive(Component)]
struct ProgressMark;

/// The part of the screen that changes to an error message.
#[derive(Component)]
struct StatusArea;

#[derive(Component)]
struct BackToMenu;

pub struct LoadingPlugin;

impl Plugin for LoadingPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            OnEnter(Screen::Loading),
            (start_loading, spawn_screen).chain(),
        )
        .add_systems(OnExit(Screen::Loading), forget)
        .add_systems(
            Update,
            (
                poll,
                show_progress,
                show_error.run_if(resource_added::<LoadError>),
                act,
            )
                .chain()
                .run_if(in_state(Screen::Loading)),
        );
    }
}

/// Takes the request (and the map already loaded, which may be reused)
/// and starts the work on the async compute pool.
fn start_loading(world: &mut World) {
    let Some(pending) = world.remove_resource::<PendingLoad>() else {
        world.insert_resource(Loading {
            map: String::new(),
            course: None,
        });
        world.insert_resource(LoadError("Nothing to load.".into()));
        return;
    };
    world.insert_resource(Loading {
        map: pending.request.name.clone(),
        course: pending.course_name,
    });
    let previous = world.remove_resource::<Game>().map(|g| g.0);
    // The ground look is read now, so it holds for the whole run.
    let map_on_ground = world.resource::<Settings>().map_on_ground;
    let built_style = world.get_resource::<TerrainStyle>().map(|s| s.0);
    let request = pending.request;
    remember_map(world, &request.name);
    // The menu may be loading this very map for its backdrop: carry on
    // with that load rather than starting another. A different map's
    // backdrop load is dropped, which stops it.
    let backdrop = world
        .remove_resource::<BackdropJob>()
        .filter(|b| b.is_for(&request));
    let (task, stage) = match backdrop {
        Some(backdrop) => {
            let stage = backdrop.stage;
            let shared = stage.clone();
            let first = backdrop.task;
            let task = AsyncComputeTaskPool::get().spawn(async move {
                continue_backdrop(first.await, &request, &shared, map_on_ground)
            });
            (task, stage)
        }
        None => {
            let stage = Arc::new(Mutex::new(Stage::ReadingMap));
            let shared = stage.clone();
            let task = AsyncComputeTaskPool::get().spawn(async move {
                prepare(&request, previous, &shared, map_on_ground, built_style)
            });
            (task, stage)
        }
    };
    world.insert_resource(LoadJob { task, stage });
}

/// Saves the map's name in the profile, so the menu flies over it next
/// time the game opens.
fn remember_map(world: &mut World, name: &str) {
    let mut settings = world.resource_mut::<Settings>();
    if settings.last_map.as_deref() != Some(name) {
        settings.last_map = Some(name.to_string());
        settings.save();
    }
}

/// The picked course is on a map the menu was already loading for its
/// backdrop. Once that load is done, only the course is left to choose;
/// the backdrop's ground and forest are kept for the run.
fn continue_backdrop(
    first: Outcome,
    req: &LoadRequest,
    stage: &Mutex<Stage>,
    map_on_ground: bool,
) -> Outcome {
    let Ok(done) = first.result else {
        // It failed; try again from scratch and report what happens.
        return prepare(req, None, stage, map_on_ground, None);
    };
    let Prepared {
        loaded,
        terrain,
        forest,
        map_on_ground: built,
        paper: _,
    } = done;
    let mut outcome = prepare(req, Some(loaded), stage, map_on_ground, Some(built));
    if let Ok(second) = &mut outcome.result
        && second.terrain.is_none()
    {
        // Same ground look: the backdrop's ground and forest still stand
        // unspent.
        second.terrain = terrain;
        second.forest = forest;
        second.map_on_ground = built;
    }
    outcome
}

/// Runs on a worker thread: loads (or reuses) the map, picks the course
/// and draws the textures.
pub fn prepare(
    req: &LoadRequest,
    previous: Option<Loaded>,
    stage: &Mutex<Stage>,
    map_on_ground: bool,
    built_style: Option<bool>,
) -> Outcome {
    let mut set = |s: Stage| {
        if let Ok(mut g) = stage.lock() {
            *g = s;
        }
    };
    let mut previous = previous;
    // The same map: only the course changes.
    if let Some(mut loaded) = previous.take_if(|p| p.same_files(req)) {
        set(Stage::Controls);
        return match loaded.choose_course(&req.course) {
            Ok(()) => {
                set(Stage::Printing);
                let paper = paper_image(&loaded);
                // The ground is kept, unless its look has been changed.
                let terrain = (built_style != Some(map_on_ground))
                    .then(|| terrain_look(&loaded, map_on_ground));
                // A new ground look rebuilds the map's world, forest included.
                let forest = terrain.as_ref().and_then(|_| bake_pending(&loaded));
                Outcome {
                    result: Ok(Prepared {
                        loaded,
                        terrain,
                        forest,
                        map_on_ground,
                        paper,
                    }),
                    kept: None,
                }
            }
            Err(e) => Outcome {
                result: Err(e),
                kept: Some(loaded),
            },
        };
    }
    let result = std::panic::catch_unwind(AssertUnwindSafe(|| {
        let loaded = Loaded::load(req, &mut set)?;
        set(Stage::Forest);
        let forest = bake_pending(&loaded);
        set(Stage::Printing);
        let terrain = terrain_look(&loaded, map_on_ground);
        let paper = paper_image(&loaded);
        Ok(Prepared {
            loaded,
            terrain: Some(terrain),
            forest,
            map_on_ground,
            paper,
        })
    }))
    .unwrap_or_else(|_| Err("Loading the map crashed. The terminal has the details.".into()));
    let kept = if result.is_err() { previous } else { None };
    Outcome { result, kept }
}

/// A sheet of paper with the map's name, the course, the step loading is
/// on and a purple mark running along a rule.
fn spawn_screen(mut commands: Commands, loading: Res<Loading>) {
    commands.spawn((Camera2d, IsDefaultUiCamera, DespawnOnExit(Screen::Loading)));
    let root = commands
        .spawn((
            screen_root(
                10,
                Node {
                    flex_direction: FlexDirection::Column,
                    justify_content: JustifyContent::Center,
                    padding: UiRect::left(px(192)),
                    row_gap: px(12),
                    ..default()
                },
            ),
            BackgroundColor(PAPER),
            DespawnOnExit(Screen::Loading),
        ))
        .id();
    commands.spawn((label("Loading"), ChildOf(root)));
    commands.spawn((text(loading.map.clone(), HEADING, INK), ChildOf(root)));
    if let Some(course) = &loading.course {
        commands.spawn((
            text(format!("Course {course}"), SUBHEADING, MUTED),
            ChildOf(root),
        ));
    }
    let status = commands
        .spawn((
            StatusArea,
            Node {
                flex_direction: FlexDirection::Column,
                row_gap: px(16),
                margin: UiRect::top(px(40)),
                width: px(720),
                ..default()
            },
            ChildOf(root),
        ))
        .id();
    // The track and the mark sliding along it.
    let track = commands
        .spawn((
            Node {
                width: px(480),
                height: px(4),
                overflow: Overflow::clip(),
                ..default()
            },
            ChildOf(status),
        ))
        .id();
    commands.spawn((
        Node {
            position_type: PositionType::Absolute,
            top: px(1),
            width: percent(100),
            height: px(1),
            ..default()
        },
        BackgroundColor(RULE),
        ChildOf(track),
    ));
    commands.spawn((
        ProgressMark,
        Node {
            position_type: PositionType::Absolute,
            width: percent(25),
            height: px(4),
            left: percent(0),
            ..default()
        },
        BackgroundColor(purple()),
        ChildOf(track),
    ));
    commands.spawn((
        StageText,
        text(Stage::ReadingMap.text(), BODY, MUTED),
        ChildOf(status),
    ));
}

/// Moves the mark and shows the current step.
fn show_progress(
    time: Res<Time<Real>>,
    job: Option<Res<LoadJob>>,
    mut mark: Query<&mut Node, With<ProgressMark>>,
    mut stage_text: Query<&mut Text, With<StageText>>,
) {
    for mut node in &mut mark {
        node.left = percent(progress_offset(time.elapsed_secs()));
    }
    let Some(job) = job else {
        return;
    };
    let stage = job.stage.lock().map_or(Stage::ReadingMap, |s| *s);
    for mut t in &mut stage_text {
        if t.0 != stage.text() {
            t.0 = stage.text().to_string();
        }
    }
}

/// Picks up the finished load: swaps in the new map (clearing the old
/// map's world if the map changed) and starts the run.
fn poll(
    mut commands: Commands,
    job: Option<ResMut<LoadJob>>,
    mut images: ResMut<Assets<Image>>,
    old_world: Query<Entity, With<MapScoped>>,
    mut fade: MessageWriter<FadeTo>,
) {
    let Some(mut job) = job else {
        return;
    };
    let Some(outcome) = check_ready(&mut job.task) else {
        return;
    };
    commands.remove_resource::<LoadJob>();
    match outcome.result {
        Ok(prepared) => {
            install(&mut commands, &mut images, &old_world, prepared);
            // The loading screen fades out, and the run fades in once its
            // world is built.
            fade.write(FadeTo(Then::Screen(Screen::Running)));
        }
        Err(e) => {
            eprintln!("error: {e}");
            if let Some(kept) = outcome.kept {
                commands.insert_resource(Game(kept));
            }
            commands.insert_resource(LoadError(e));
        }
    }
}

/// Makes a finished load the game's map: swaps in the new map (clearing
/// the old map's world if the map changed) and queues the new world to be
/// built.
pub fn install(
    commands: &mut Commands,
    images: &mut Assets<Image>,
    old_world: &Query<Entity, With<MapScoped>>,
    prepared: Prepared,
) {
    if let Some(terrain) = prepared.terrain {
        // A new map or ground look: its world is built when it is wanted.
        for e in old_world {
            commands.entity(e).despawn();
        }
        commands.remove_resource::<MapWorldBuilt>();
        commands.insert_resource(PendingTerrain(Some(terrain)));
        if let Some(forest) = prepared.forest {
            commands.insert_resource(forest);
        }
        commands.insert_resource(TerrainStyle(prepared.map_on_ground));
    }
    commands.insert_resource(PaperTexture(images.add(prepared.paper)));
    commands.insert_resource(Game(prepared.loaded));
}

/// Replaces the progress with the error and a way back.
fn show_error(
    mut commands: Commands,
    error: Res<LoadError>,
    status: Query<Entity, With<StatusArea>>,
    mut focus: ResMut<Focus>,
) {
    for area in &status {
        commands.entity(area).despawn_children();
        commands.spawn((
            text("This map couldn't be loaded.", BODY, INK),
            ChildOf(area),
        ));
        commands.spawn((text(error.0.clone(), LABEL, MUTED), ChildOf(area)));
        let holder = commands
            .spawn((
                Node {
                    width: px(320),
                    flex_direction: FlexDirection::Column,
                    margin: UiRect::top(px(24)),
                    ..default()
                },
                ChildOf(area),
            ))
            .id();
        commands.spawn((
            button("Back to menu", Look::Primary, Focusable::at(0, 0)),
            BackToMenu,
            DefaultFocus,
            ChildOf(holder),
        ));
    }
    focus.at = None;
}

fn act(
    error: Option<Res<LoadError>>,
    buttons: Query<(), With<BackToMenu>>,
    input: Res<UiInput>,
    mut fade: MessageWriter<FadeTo>,
) {
    let pressed = input.activated.iter().any(|e| buttons.contains(*e));
    if error.is_some() && (pressed || input.back) {
        fade.write(FadeTo(Then::Screen(Screen::Menu)));
    }
}

fn forget(mut commands: Commands) {
    commands.remove_resource::<LoadError>();
    commands.remove_resource::<Loading>();
}
