//! The map behind the main menu when the game opens without one.
//!
//! The menu flies over the loaded map, but until a course has been run
//! there is none. So on opening the menu, once the list of maps has been
//! read, one is chosen (the map run last, from the profile, else any at
//! random) and loaded in the background just like a run's map, minus the
//! run. When it is ready its world is built and the flight starts; until
//! then the menu shows the sky and stays as quick to use as ever.
//!
//! If the player picks that same map to run, the loading screen takes over
//! this load (see `loading::start_loading`) rather than doing it twice.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use bevy::prelude::*;
use bevy::tasks::futures::check_ready;
use bevy::tasks::{AsyncComputeTaskPool, Task};

use crate::loaded::{CoursePick, LoadRequest, MapListing, Stage};
use crate::loading::{Outcome, install, prepare};
use crate::menu::Catalog;
use crate::settings::Settings;
use crate::world::{MapScoped, MapWorldBuilt, build_map_world};
use crate::{Game, Screen};

/// A map being loaded for the menu to fly over.
#[derive(Resource)]
pub struct BackdropJob {
    pub task: Task<Outcome>,
    pub stage: Arc<Mutex<Stage>>,
    map: PathBuf,
    courses: Option<PathBuf>,
}

impl BackdropJob {
    /// Whether this is the load of the map `req` asks for.
    pub fn is_for(&self, req: &LoadRequest) -> bool {
        self.map == req.map && self.courses == req.courses
    }
}

/// Present once a backdrop has been chosen (or found impossible), so it is
/// done once per session.
#[derive(Resource)]
struct BackdropChosen;

/// A backdrop has loaded and its world should be built now.
#[derive(Resource)]
struct BuildBackdropWorld;

pub struct BackdropPlugin;

impl Plugin for BackdropPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                start_backdrop.run_if(
                    not(resource_exists::<Game>)
                        .and_then(not(resource_exists::<BackdropChosen>))
                        .and_then(resource_exists::<Catalog>),
                ),
                collect_backdrop.run_if(resource_exists::<BackdropJob>),
                build_backdrop_world.run_if(resource_exists::<BuildBackdropWorld>),
            )
                .chain()
                .run_if(in_state(Screen::Menu)),
        );
    }
}

/// The listing to use: the map run last if it can still be run, else one
/// picked by `roll`. `maps` has each map's name if it can be run, `None`
/// if not; the answer is an index into it, `None` when no map can be run.
fn pick(maps: &[Option<&str>], last: Option<&str>, roll: usize) -> Option<usize> {
    let usable: Vec<usize> = (0..maps.len()).filter(|&i| maps[i].is_some()).collect();
    usable
        .iter()
        .copied()
        .find(|&i| last.is_some() && maps[i] == last)
        .or_else(|| (!usable.is_empty()).then(|| usable[roll % usable.len()]))
}

/// The name of a map if the menu can fly over it: it reads, and has a
/// course that can be run (loading needs one).
fn usable_name(m: &MapListing) -> Option<&str> {
    (m.problem.is_none() && m.files.courses.is_some() && m.first_runnable().is_some())
        .then_some(m.files.name.as_str())
}

fn start_backdrop(mut commands: Commands, catalog: Res<Catalog>, settings: Res<Settings>) {
    commands.insert_resource(BackdropChosen);
    // Any number will do for the roll; the clock varies it between runs.
    let roll = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| (d.as_nanos() / 1000) as usize);
    let names: Vec<Option<&str>> = catalog.0.iter().map(usable_name).collect();
    let Some(i) = pick(&names, settings.last_map.as_deref(), roll) else {
        eprintln!("no map to fly over behind the menu");
        return;
    };
    let files = &catalog.0[i].files;
    eprintln!("flying over {} behind the menu", files.name);
    let request = LoadRequest {
        map: files.map.clone(),
        courses: files.courses.clone(),
        course: CoursePick::FirstRunnable,
        name: files.name.clone(),
    };
    let (map, courses) = (request.map.clone(), request.courses.clone());
    let map_on_ground = settings.map_on_ground;
    let stage = Arc::new(Mutex::new(Stage::ReadingMap));
    let shared = stage.clone();
    let task = AsyncComputeTaskPool::get()
        .spawn(async move { prepare(&request, None, &shared, map_on_ground, None) });
    commands.insert_resource(BackdropJob {
        task,
        stage,
        map,
        courses,
    });
}

/// Takes the loaded map when it is ready.
fn collect_backdrop(
    mut commands: Commands,
    mut job: ResMut<BackdropJob>,
    mut images: ResMut<Assets<Image>>,
    old_world: Query<Entity, With<MapScoped>>,
) {
    let Some(outcome) = check_ready(&mut job.task) else {
        return;
    };
    commands.remove_resource::<BackdropJob>();
    match outcome.result {
        Ok(prepared) => {
            install(&mut commands, &mut images, &old_world, prepared);
            commands.insert_resource(BuildBackdropWorld);
        }
        // The menu simply stays on the sky.
        Err(e) => eprintln!("can't fly over that map behind the menu: {e}"),
    }
}

/// Builds the world once the map's resources are in place.
fn build_backdrop_world(world: &mut World) {
    world.remove_resource::<BuildBackdropWorld>();
    if world.contains_resource::<Game>() && !world.contains_resource::<MapWorldBuilt>() {
        build_map_world(world);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_map_wins_else_the_roll_picks() {
        let maps = [Some("a"), None, Some("c")];
        assert_eq!(pick(&maps, Some("c"), 0), Some(2));
        // A last map that can't be run is passed over, as is an unknown one.
        assert_eq!(pick(&maps, Some("b"), 0), Some(0));
        assert_eq!(pick(&maps, Some("gone"), 3), Some(2));
        assert_eq!(pick(&maps, None, 1), Some(2));
        assert_eq!(pick(&[None, None], None, 0), None);
        assert_eq!(pick(&[], Some("a"), 0), None);
    }
}
