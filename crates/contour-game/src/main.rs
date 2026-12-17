//! The game: stand at the start of a course on a real map and run it in
//! first person.
//!
//! Usage: `contour-game [MAP.ocd] [--courses FILE.ppen] [--course NAME] [--pace M:SS] [--viewer]`
//!
//! With no map the game opens its main menu. With a map (or `--course`) it
//! loads that course straight away, as it always has. `--viewer` opens
//! the old 2D map viewer instead. See `docs/design.md`.
//!
//! The screens are Bevy states: [`Screen`] says whether the menus, the
//! loading screen or a run is up, and two sub-states say which menu page
//! ([`MenuPage`]) or which part of a run ([`Play`]) is showing. The map's
//! 3D world stays built while its map is loaded, so the menus can fly over
//! it; everything belonging to one run (the runner's cameras, the held map
//! and compass, the flags, the race on screen) is spawned on entering
//! [`Screen::Running`] and despawned on leaving it.

mod backdrop;
mod compass;
mod control_labels;
mod descriptions;
mod fade;
mod forest;
mod grass;
mod ground_material;
mod ground_textures;
mod held_map;
mod import;
mod lighting;
mod loaded;
mod loading;
mod menu;
mod music;
mod natural_ground;
mod pause;
mod plant_textures;
mod race_ui;
mod results;
mod runner;
mod runner_arms;
mod runner_body;
mod screenshot;
mod setter;
mod setter_detail;
mod setter_picker;
mod setter_shapes;
mod setter_ui;
mod settings;
mod shots;
mod sim;
mod smoke;
mod sound;
mod structure_textures;
mod tape;
mod textures;
mod tree_textures;
mod ui_style;
mod viewer;
mod world;

use std::ops::Deref;

use bevy::prelude::*;

use crate::loaded::{Args, Loaded};
use crate::screenshot::{AutoScreenshot, auto_screenshot};

/// Everything loaded from the map and course, shared by all systems.
/// Present from the first successful load on (the menus fly over it).
#[derive(Resource)]
pub struct Game(pub Loaded);

impl Deref for Game {
    type Target = Loaded;
    fn deref(&self) -> &Loaded {
        &self.0
    }
}

/// Light blue sky, used for the clear colour and the distant fog.
pub const SKY: Color = Color::srgb(0.64, 0.79, 0.94);

/// How far you can see through the haze, in metres: past this, things have
/// all but faded into it.
const HAZE_VISIBILITY_M: f32 = 400.0;

/// Atmospheric haze for every 3D camera: distance fades into a pale sky
/// colour that warms towards the sun, which gives depth and hides where the
/// forest and the far terrain stop being drawn.
pub fn haze() -> bevy::pbr::DistanceFog {
    bevy::pbr::DistanceFog {
        color: Color::srgba(0.62, 0.72, 0.84, 1.0),
        directional_light_color: Color::srgba(1.0, 0.9, 0.72, 0.5),
        directional_light_exponent: 24.0,
        falloff: bevy::pbr::FogFalloff::from_visibility_colors(
            HAZE_VISIBILITY_M,
            Color::srgb(0.42, 0.5, 0.62),
            Color::srgb(0.76, 0.83, 0.92),
        ),
    }
}

/// Which screen is up.
#[derive(States, Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum Screen {
    #[default]
    Menu,
    Loading,
    Running,
    /// The course setter.
    Setter,
}

/// The page of the menus.
#[derive(SubStates, Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
#[source(Screen = Screen::Menu)]
pub enum MenuPage {
    #[default]
    Main,
    RunSetup,
    Settings,
    /// Check and fix how a map's heights were solved.
    Import,
}

/// The page of the course setter.
#[derive(SubStates, Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
#[source(Screen = Screen::Setter)]
pub enum SetterPage {
    /// Choosing a map and a course file to start from.
    #[default]
    Pick,
    /// Editing.
    Edit,
}

/// What is showing during a run.
#[derive(SubStates, Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
#[source(Screen = Screen::Running)]
pub enum Play {
    /// Running the course.
    #[default]
    Running,
    /// The pause menu. Game time and the race clock are stopped.
    Paused,
    /// Settings, opened from the pause menu.
    Settings,
    /// The full-screen results after the finish.
    Results,
}

fn main() -> AppExit {
    let args = match Args::parse() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("error: {e}");
            return AppExit::error();
        }
    };
    if args.smoke {
        return smoke::run();
    }
    if args.viewer {
        return viewer::run(&args);
    }
    let player_settings = match settings::Settings::load(args.pace.as_deref()) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("error: {e}");
            return AppExit::error();
        }
    };

    build_app(false, player_settings, &args).run()
}

/// The plugins Bevy brings. `headless` swaps the window, the GPU renderer,
/// audio and gamepads for nothing, and keeps everything else (the assets
/// of meshes, materials and images, the UI layout, the input and state
/// machinery, and a primary window as a plain entity), so the game's own
/// systems run exactly as in play. Used by the smoke test (see `smoke.rs`).
fn bevy_plugins(headless: bool) -> bevy::app::PluginGroupBuilder {
    let plugins = DefaultPlugins.set(WindowPlugin {
        primary_window: Some(Window {
            title: "contour".into(),
            ..default()
        }),
        ..default()
    });
    if !headless {
        return plugins;
    }
    plugins
        // No backends: the render plugin registers its assets and
        // components but starts no renderer.
        .set(bevy::render::RenderPlugin {
            render_creation: bevy::render::settings::WgpuSettings {
                backends: None,
                ..default()
            }
            .into(),
            ..default()
        })
        .disable::<bevy::winit::WinitPlugin>()
        .disable::<bevy::render::pipelined_rendering::PipelinedRenderingPlugin>()
        .disable::<bevy::audio::AudioPlugin>()
        .disable::<bevy::gilrs::GilrsPlugin>()
}

/// Builds the game with all of its plugins, ready to `run`. `headless`
/// builds it with no window or GPU, to be driven by hand (see `smoke.rs`).
fn build_app(headless: bool, player_settings: settings::Settings, args: &Args) -> App {
    let mut app = App::new();
    // A system that can't run (a resource missing for a frame, say) logs a
    // warning and is skipped instead of crashing the game. The headless
    // smoke test keeps Bevy's default and panics, so it still catches them.
    if !headless {
        app.set_error_handler(bevy::ecs::error::warn);
    }
    app.add_plugins(bevy_plugins(headless))
        .insert_resource(ClearColor(SKY))
        .insert_resource(player_settings)
        // Cues for beeps are written by the race whether or not anything
        // plays them, so the message exists headless too.
        .add_message::<sound::SoundCue>()
        .insert_resource(menu::CommandLineMap(args.map.clone()));
    // A map on the command line goes straight to loading it.
    match args.load_request() {
        Some(request) => {
            app.insert_resource(loading::PendingLoad {
                course_name: match &request.course {
                    loaded::CoursePick::Named(n) => Some(n.clone()),
                    _ => None,
                },
                request,
            })
            .insert_state(Screen::Loading);
        }
        None => {
            app.init_state::<Screen>();
        }
    }
    app.add_sub_state::<MenuPage>()
        .add_sub_state::<SetterPage>()
        .add_sub_state::<Play>()
        .add_plugins((
            lighting::LightingPlugin,
            ui_style::UiStylePlugin,
            fade::FadePlugin,
            menu::MenuPlugin,
            backdrop::BackdropPlugin,
            loading::LoadingPlugin,
            settings::SettingsPlugin,
            pause::PausePlugin,
            results::ResultsPlugin,
            setter::SetterPlugin,
            import::ImportPlugin,
        ))
        .add_plugins((
            world::WorldPlugin,
            forest::ForestPlugin,
            grass::GrassPlugin,
            runner::RunnerPlugin,
            runner_body::RunnerBodyPlugin,
            runner_arms::RunnerArmsPlugin,
            held_map::HeldMapPlugin,
            descriptions::DescriptionsPlugin,
            compass::CompassPlugin,
            control_labels::ControlLabelsPlugin,
            race_ui::RaceUiPlugin,
        ));
    if headless {
        // Despawning anything with a camera or light component notes it in
        // this plugin's resource. Without a renderer nothing adds the
        // plugin, and the despawn would panic on the missing resource.
        app.add_plugins(bevy::render::sync_world::SyncWorldPlugin);
    } else {
        // Audio is off headless, so the music and sounds only come with a
        // window.
        app.add_plugins((music::MusicPlugin, sound::SoundPlugin))
            .insert_resource(AutoScreenshot::from_env())
            .insert_resource(shots::Gallery::from_env())
            .add_systems(Update, auto_screenshot)
            .add_systems(Update, shots::gallery.before(runner::GameSet::Input))
            .add_systems(
                Update,
                shots::runner_pose
                    .after(runner::GameSet::Input)
                    .before(runner::GameSet::View),
            );
    }
    app
}
