//! The main menu and the run setup page, over drone shots of the loaded
//! map: a cut every few seconds between a high orbit, a low glide along a
//! path, a push-in over a hill and a pass over the start (planned by
//! `contour_world::plan_shots`). With no map loaded yet, the backdrop
//! module loads one; until it is ready the menu shows the sky.
//!
//! Main menu: Run, Settings, Quit. Run setup: pick a map (every
//! `maps/*/map.ocd`, plus the map given on the command line), a course
//! from its course file, and your pace, with a preview of the course on
//! the map; then Start.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use bevy::prelude::*;
use bevy::tasks::futures::check_ready;
use bevy::tasks::{AsyncComputeTaskPool, Task};
use contour_map::{Event, Map, MapStandard};
use contour_render::{RenderOptions, View, draw_course, render_map};
use contour_world::{Shot, plan_shots};

use crate::fade::{self, FadeTo, Then};
use crate::loaded::{CoursePick, LoadRequest, MapListing, print_area, scan_maps};
use crate::loading::PendingLoad;
use crate::settings::Settings;
use crate::textures::mipmapped_image;
use crate::ui_style::{
    BODY, DefaultFocus, FitImage, Focus, Focusable, HEADING, INK, LABEL, Look, MARGIN_Y, MUTED,
    PAPER_SHADE, RULE, SMALL, SUBHEADING, Selected, StepValue, TITLE, UiInput, button, label,
    left_panel_root, panel, row_node, rule, screen_root, spawn_stepper, text,
};
use crate::world::MapWorldBuilt;
use crate::{Game, MenuPage, Screen};

/// Height of the menu camera when there is only sky to see, in metres.
const FLY_HEIGHT_M: f32 = 30.0;
/// How long each shot lasts before the cut, in seconds.
const SHOT_SECONDS: f32 = 5.0;
/// How long the screen fades to black before a cut, and back from black
/// after it, in seconds.
const FADE_SECONDS: f32 = 0.25;
/// Clearance round the low glide's eye that must be free of obstacles
/// (water, buildings, cliffs), in metres.
const GLIDE_CLEARANCE_M: f64 = 0.5;
/// Longest side of a course preview, in pixels.
const PREVIEW_PIXELS: f64 = 1200.0;

/// The map named on the command line, offered in the run menu too.
#[derive(Resource)]
pub struct CommandLineMap(pub Option<PathBuf>);

/// Every map the run menu offers. Read once, in the background.
#[derive(Resource)]
pub struct Catalog(pub Vec<MapListing>);

#[derive(Resource)]
struct CatalogJob(Task<Vec<MapListing>>);

/// The map and course picked in the run menu, as indices into the
/// catalog and the map's course list.
#[derive(Resource, Default)]
struct Choice {
    map: usize,
    course: Option<usize>,
}

/// A map and one of its courses, as indices into the catalog and the
/// map's course list.
type CourseKey = (usize, usize);

/// A course preview being drawn: the image and its width over height.
type PreviewTask = Task<(Image, f32)>;

/// Course previews drawn so far, and the one being drawn.
#[derive(Resource, Default)]
struct Previews {
    done: HashMap<CourseKey, (Handle<Image>, f32)>,
    drawing: Option<(CourseKey, PreviewTask)>,
}

/// Asks for the run setup page to be drawn again.
#[derive(Resource)]
struct Rebuild;

#[derive(Component)]
struct SetupRoot;

#[derive(Component, Clone, Copy, PartialEq, Eq)]
enum MainItem {
    Run,
    Setter,
    Import,
    Settings,
    Quit,
}

#[derive(Component, Clone, Copy, PartialEq, Eq)]
enum SetupItem {
    Map(usize),
    Course(usize),
    Pace,
    Start,
    Back,
}

/// The camera flying over the map behind the menus.
#[derive(Component)]
struct MenuCamera {
    /// The shots planned for the map being flown over.
    plan: Option<ShotPlan>,
}

/// The shots of one map and where the cutting has got to.
struct ShotPlan {
    /// The map they were planned for.
    map: PathBuf,
    shots: Vec<Shot>,
    /// The shot on screen.
    current: usize,
    /// When it began, in seconds of real time.
    started: f32,
}

/// A black sheet behind the menus, over the 3D view, that fades in and out
/// round each cut.
#[derive(Component)]
struct FadeCurtain;

/// The name of the map being flown over, bottom right.
#[derive(Component)]
struct MapNameLabel;

pub struct MenuPlugin;

impl Plugin for MenuPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Choice>()
            .init_resource::<Previews>()
            .add_systems(Startup, start_catalog)
            .add_systems(Update, collect_catalog)
            .add_systems(OnEnter(Screen::Menu), spawn_menu_camera)
            .add_systems(Update, fly.run_if(in_state(Screen::Menu)))
            .add_systems(OnEnter(MenuPage::Main), spawn_main_menu)
            .add_systems(
                Update,
                (main_menu, show_map_name).run_if(in_state(MenuPage::Main)),
            )
            .add_systems(OnEnter(MenuPage::RunSetup), open_setup)
            .add_systems(
                Update,
                (
                    setup_input,
                    follow_keyboard,
                    draw_previews,
                    show_pace,
                    build_setup.run_if(resource_exists::<Rebuild>),
                )
                    .chain()
                    .run_if(in_state(MenuPage::RunSetup)),
            );
    }
}

/// Reads every map in the background, so the run menu opens at once.
fn start_catalog(mut commands: Commands, cli: Res<CommandLineMap>) {
    let extra: Vec<PathBuf> = cli.0.iter().cloned().collect();
    let task = AsyncComputeTaskPool::get().spawn(async move { scan_maps(&extra) });
    commands.insert_resource(CatalogJob(task));
}

fn collect_catalog(
    mut commands: Commands,
    job: Option<ResMut<CatalogJob>>,
    page: Option<Res<State<MenuPage>>>,
) {
    let Some(mut job) = job else {
        return;
    };
    if let Some(maps) = check_ready(&mut job.0) {
        eprintln!("found {} maps", maps.len());
        commands.insert_resource(Catalog(maps));
        commands.remove_resource::<CatalogJob>();
        if page.is_some_and(|p| *p.get() == MenuPage::RunSetup) {
            commands.insert_resource(Rebuild);
        }
    }
}

/// The camera behind every menu page. With no map loaded it sees only sky.
fn spawn_menu_camera(mut commands: Commands, sky: Res<crate::lighting::Sky>) {
    // HOOK (owner's note, later): a background video or a recorded run,
    // and menu music, start here, and stop in an OnExit(Screen::Menu)
    // system. The flight below is the stand-in until then.
    commands.spawn((
        MenuCamera { plan: None },
        Camera3d::default(),
        Projection::Perspective(PerspectiveProjection {
            fov: 55f32.to_radians(),
            near: 0.1,
            far: 3000.0,
            ..default()
        }),
        crate::haze(),
        crate::lighting::camera_look(&sky),
        Transform::from_xyz(0.0, FLY_HEIGHT_M, 0.0),
        IsDefaultUiCamera,
        DespawnOnExit(Screen::Menu),
    ));
    // Below the menu pages (which sit at 10), above the 3D view.
    commands.spawn((FadeCurtain, fade::curtain(1), DespawnOnExit(Screen::Menu)));
}

/// Cuts between the map's drone shots, one every [`SHOT_SECONDS`], with a
/// quick fade to black and back round the cut. Looks at the sky until a
/// map is loaded and its world built.
fn fly(
    time: Res<Time<Real>>,
    game: Option<Res<Game>>,
    built: Option<Res<MapWorldBuilt>>,
    camera: Single<(&mut Transform, &mut MenuCamera)>,
    mut curtain: Query<&mut BackgroundColor, With<FadeCurtain>>,
) {
    let (mut transform, mut cam) = camera.into_inner();
    let mut dim = |alpha: f32| {
        for mut bg in &mut curtain {
            *bg = fade::black(alpha);
        }
    };
    let sky = Transform::from_xyz(0.0, FLY_HEIGHT_M, 0.0);
    let (Some(game), Some(_)) = (game, built) else {
        // Nothing to fly over: look at the sky.
        cam.plan = None;
        *transform = sky;
        dim(0.0);
        return;
    };
    let now = time.elapsed_secs();
    if cam.plan.as_ref().is_none_or(|p| p.map != game.map_path) {
        // Planned once per map: from its extent, heights and paths, so the
        // same map always gets the same shots.
        let blocked = |p| game.obstacles.is_blocked(p, GLIDE_CLEARANCE_M);
        cam.plan = Some(ShotPlan {
            map: game.map_path.clone(),
            shots: plan_shots(&game.map, &game.heights, game.course.start, &blocked),
            current: 0,
            started: now,
        });
    }
    let Some(plan) = cam.plan.as_mut().filter(|p| !p.shots.is_empty()) else {
        *transform = sky;
        dim(0.0);
        return;
    };
    if now - plan.started >= SHOT_SECONDS {
        plan.current = (plan.current + 1) % plan.shots.len();
        plan.started = now;
    }
    let elapsed = (now - plan.started).clamp(0.0, SHOT_SECONDS);
    let (eye, look) =
        plan.shots[plan.current].pose(f64::from(elapsed / SHOT_SECONDS), &game.heights);
    *transform = Transform::from_translation(Vec3::from(eye)).looking_at(Vec3::from(look), Vec3::Y);
    // Black at either end of the shot, clear in between.
    let edge = elapsed.min(SHOT_SECONDS - elapsed);
    dim((1.0 - edge / FADE_SECONDS).clamp(0.0, 1.0));
}

fn spawn_main_menu(mut commands: Commands, mut focus: ResMut<Focus>) {
    focus.at = None;
    let root = commands
        .spawn((
            left_panel_root(10),
            DespawnOnExit(MenuPage::Main),
            DespawnOnExit(Screen::Menu),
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
    commands.spawn((text("contour", TITLE, INK), ChildOf(page)));
    commands.spawn((
        text("First-person orienteering", SUBHEADING, MUTED),
        ChildOf(page),
    ));
    commands.spawn((
        Node {
            height: px(1),
            width: percent(100),
            margin: UiRect::vertical(px(24)),
            ..default()
        },
        BackgroundColor(RULE),
        ChildOf(page),
    ));
    let items = [
        (MainItem::Run, "Run", Look::Primary),
        (MainItem::Setter, "Course setter", Look::Plain),
        (MainItem::Import, "Import / fix map", Look::Plain),
        (MainItem::Settings, "Settings", Look::Plain),
        (MainItem::Quit, "Quit", Look::Plain),
    ];
    for (row, (item, name, look)) in items.into_iter().enumerate() {
        let e = commands
            .spawn((
                button(name, look, Focusable::at(0, row as u16)),
                item,
                ChildOf(page),
            ))
            .id();
        if item == MainItem::Run {
            commands.entity(e).insert(DefaultFocus);
        }
    }
    commands.spawn((
        text(
            "Arrows or WASD to move, Enter to choose, Esc to go back.",
            LABEL,
            MUTED,
        ),
        Node {
            margin: UiRect::top(px(24)),
            ..default()
        },
        ChildOf(page),
    ));
}

/// Names the map being flown over, bottom right, like a map's title. The
/// map may only arrive after the page has opened.
fn show_map_name(
    mut commands: Commands,
    game: Option<Res<Game>>,
    built: Option<Res<MapWorldBuilt>>,
    label: Query<(), With<MapNameLabel>>,
) {
    let (Some(game), Some(_)) = (game, built) else {
        return;
    };
    if !label.is_empty() {
        return;
    }
    commands.spawn((
        MapNameLabel,
        screen_root(
            10,
            Node {
                justify_content: JustifyContent::FlexEnd,
                align_items: AlignItems::FlexEnd,
                padding: UiRect::all(px(32)),
                ..default()
            },
        ),
        DespawnOnExit(MenuPage::Main),
        DespawnOnExit(Screen::Menu),
        children![(
            Node {
                padding: UiRect::axes(px(16), px(8)),
                ..default()
            },
            BackgroundColor(crate::ui_style::PAPER),
            children![text(game.name.clone(), SMALL, INK)],
        )],
    ));
}

fn main_menu(
    items: Query<&MainItem>,
    input: Res<UiInput>,
    mut page: ResMut<NextState<MenuPage>>,
    mut exit: MessageWriter<AppExit>,
    mut fade: MessageWriter<FadeTo>,
) {
    for e in &input.activated {
        match items.get(*e) {
            Ok(MainItem::Run) => page.set(MenuPage::RunSetup),
            Ok(MainItem::Setter) => {
                fade.write(FadeTo(Then::Screen(Screen::Setter)));
            }
            Ok(MainItem::Import) => page.set(MenuPage::Import),
            Ok(MainItem::Settings) => page.set(MenuPage::Settings),
            Ok(MainItem::Quit) => {
                exit.write(AppExit::Success);
            }
            Err(_) => {}
        }
    }
}

/// Opens the run setup on the map and course last run, if any.
fn open_setup(
    mut commands: Commands,
    game: Option<Res<Game>>,
    catalog: Option<Res<Catalog>>,
    mut choice: ResMut<Choice>,
    mut focus: ResMut<Focus>,
) {
    focus.at = None;
    if let (Some(game), Some(catalog)) = (game, &catalog)
        && let Some(i) = catalog.0.iter().position(|m| m.files.map == game.map_path)
    {
        choice.map = i;
        choice.course = Some(game.course.index);
    }
    if let Some(catalog) = &catalog {
        fix_choice(&mut choice, catalog);
    }
    commands.insert_resource(Rebuild);
}

/// Keeps the choice pointing at a real map and a runnable course.
fn fix_choice(choice: &mut Choice, catalog: &Catalog) {
    if choice.map >= catalog.0.len() {
        choice.map = 0;
        choice.course = None;
    }
    let Some(listing) = catalog.0.get(choice.map) else {
        choice.course = None;
        return;
    };
    let runnable = |i: usize| listing.courses.get(i).is_some_and(|c| c.runnable);
    if !choice.course.is_some_and(runnable) {
        choice.course = listing.first_runnable();
    }
}

/// Clicks and Enter on the run setup page.
#[allow(clippy::too_many_arguments)] // Bevy systems take their data as parameters.
fn setup_input(
    mut commands: Commands,
    input: Res<UiInput>,
    items: Query<&SetupItem>,
    catalog: Option<Res<Catalog>>,
    mut choice: ResMut<Choice>,
    mut settings: ResMut<Settings>,
    mut focus: ResMut<Focus>,
    mut page: ResMut<NextState<MenuPage>>,
    mut fade: MessageWriter<FadeTo>,
) {
    if input.back {
        page.set(MenuPage::Main);
        return;
    }
    for &(entity, by) in &input.steps {
        if items.get(entity) == Ok(&SetupItem::Pace) {
            let before = settings.0.clone();
            settings.step_pace(by);
            if settings.0 != before {
                // Only the pace text changes, and it is rewritten in place
                // (see `show_pace`); rebuilding the page would flash.
                settings.save();
            }
        }
    }
    let Some(catalog) = catalog else {
        return;
    };
    for e in &input.activated {
        match items.get(*e) {
            Ok(SetupItem::Map(i)) => {
                if choice.map != *i {
                    choice.map = *i;
                    choice.course = None;
                    fix_choice(&mut choice, &catalog);
                }
                // On to the courses.
                focus.at = Some((1, choice.course.unwrap_or(0) as u16));
                focus.by_keyboard = false;
                commands.insert_resource(Rebuild);
            }
            Ok(SetupItem::Course(i)) => {
                choice.course = Some(*i);
                // On to Start.
                focus.at = Some(START_AT);
                focus.by_keyboard = false;
                commands.insert_resource(Rebuild);
            }
            Ok(SetupItem::Start) => {
                if let Some(pending) = load_for(&catalog, &choice) {
                    commands.insert_resource(pending);
                    fade.write(FadeTo(Then::Screen(Screen::Loading)));
                }
            }
            Ok(SetupItem::Back) => page.set(MenuPage::Main),
            Ok(SetupItem::Pace) | Err(_) => {}
        }
    }
}

/// Where Start sits in the navigation grid.
const START_AT: (u8, u16) = (2, 1);

/// The load the Start button asks for.
fn load_for(catalog: &Catalog, choice: &Choice) -> Option<PendingLoad> {
    let listing = catalog.0.get(choice.map)?;
    let course = listing.courses.get(choice.course?)?;
    course.runnable.then(|| PendingLoad {
        request: LoadRequest {
            map: listing.files.map.clone(),
            courses: listing.files.courses.clone(),
            course: CoursePick::Index(course.index),
            name: listing.files.name.clone(),
        },
        course_name: Some(course.name.clone()),
    })
}

/// Arrowing up and down a list picks as it goes, like a radio list. (The
/// mouse only picks on a click.)
fn follow_keyboard(
    mut commands: Commands,
    focus: Res<Focus>,
    items: Query<(&Focusable, &SetupItem)>,
    catalog: Option<Res<Catalog>>,
    mut choice: ResMut<Choice>,
) {
    if !focus.is_changed() || !focus.by_keyboard {
        return;
    }
    let Some(catalog) = catalog else {
        return;
    };
    let Some(item) = items
        .iter()
        .find(|(f, _)| focus.is(f))
        .map(|(_, item)| *item)
    else {
        return;
    };
    match item {
        SetupItem::Map(i) if choice.map != i => {
            choice.map = i;
            choice.course = None;
            fix_choice(&mut choice, &catalog);
            commands.insert_resource(Rebuild);
        }
        SetupItem::Course(i) if choice.course != Some(i) => {
            choice.course = Some(i);
            commands.insert_resource(Rebuild);
        }
        _ => {}
    }
}

/// Draws the chosen course's preview in the background, one at a time,
/// and keeps the ones already drawn.
fn draw_previews(
    mut commands: Commands,
    catalog: Option<Res<Catalog>>,
    choice: Res<Choice>,
    mut previews: ResMut<Previews>,
    mut images: ResMut<Assets<Image>>,
) {
    if let Some((key, task)) = &mut previews.drawing
        && let Some((image, aspect)) = check_ready(task)
    {
        let key = *key;
        previews.drawing = None;
        previews.done.insert(key, (images.add(image), aspect));
        if Some(key) == choice.course.map(|c| (choice.map, c)) {
            commands.insert_resource(Rebuild);
        }
    }
    if previews.drawing.is_some() {
        return;
    }
    let (Some(catalog), Some(course)) = (catalog, choice.course) else {
        return;
    };
    let key = (choice.map, course);
    if previews.done.contains_key(&key) {
        return;
    }
    let Some(listing) = catalog.0.get(choice.map) else {
        return;
    };
    let (Some(map), Some(event), Some(standard)) =
        (listing.map.clone(), listing.event.clone(), listing.standard)
    else {
        return;
    };
    let task = AsyncComputeTaskPool::get()
        .spawn(async move { preview_image(&map, &event, course, standard) });
    previews.drawing = Some((key, task));
}

/// The course's print area with the course on it, small.
fn preview_image(
    map: &Arc<Map>,
    event: &Arc<Event>,
    course: usize,
    standard: MapStandard,
) -> (Image, f32) {
    let area = print_area(event, course);
    let longest = area.width().max(area.height()).max(1.0);
    let view = View {
        area,
        pixels_per_mm: (PREVIEW_PIXELS / longest).min(10.0),
    };
    let mut pixmap = render_map(map, &view, &RenderOptions::without_course_symbols());
    draw_course(&mut pixmap, &view, event, &event.courses[course], standard);
    let (w, h) = (pixmap.width(), pixmap.height());
    (
        mipmapped_image(pixmap.take(), w, h),
        w as f32 / h.max(1) as f32,
    )
}

/// Shows the pace on the page's stepper, in place.
fn show_pace(
    settings: Res<Settings>,
    rows: Query<&SetupItem>,
    mut values: Query<(&StepValue, &mut Text)>,
) {
    if !settings.is_changed() {
        return;
    }
    for (step, mut text) in &mut values {
        if rows.get(step.0) == Ok(&SetupItem::Pace) {
            let shown = format!("{} /km", settings.pace());
            if text.0 != shown {
                text.0 = shown;
            }
        }
    }
}

/// The run setup page: maps, courses, and the preview with the pace and
/// Start. Rebuilt when the maps, courses or preview change (not for the
/// pace, which is rewritten in place); focus is kept by grid position, so
/// rebuilding doesn't lose it.
fn build_setup(
    mut commands: Commands,
    old: Query<Entity, With<SetupRoot>>,
    catalog: Option<Res<Catalog>>,
    choice: Res<Choice>,
    previews: Res<Previews>,
    settings: Res<Settings>,
) {
    commands.remove_resource::<Rebuild>();
    for e in &old {
        commands.entity(e).despawn();
    }
    let root = commands
        .spawn((
            SetupRoot,
            screen_root(
                10,
                Node {
                    padding: UiRect::axes(px(77), px(MARGIN_Y)),
                    ..default()
                },
            ),
            DespawnOnExit(MenuPage::RunSetup),
            DespawnOnExit(Screen::Menu),
        ))
        .id();
    let sheet = commands
        .spawn((
            panel(Node {
                width: percent(100),
                height: percent(100),
                padding: UiRect::all(px(40)),
                row_gap: px(20),
                ..default()
            }),
            ChildOf(root),
        ))
        .id();
    let header = commands
        .spawn((
            Node {
                align_items: AlignItems::Baseline,
                column_gap: px(28),
                ..default()
            },
            ChildOf(sheet),
        ))
        .id();
    commands.spawn((text("Run", HEADING, INK), ChildOf(header)));
    commands.spawn((
        text("Pick a map, a course and your pace.", BODY, MUTED),
        ChildOf(header),
    ));
    commands.spawn((rule(), ChildOf(sheet)));

    let Some(catalog) = catalog else {
        commands.spawn((text("Looking for maps...", BODY, MUTED), ChildOf(sheet)));
        back_only(&mut commands, sheet);
        return;
    };
    if catalog.0.is_empty() {
        commands.spawn((
            text(
                "No maps found. Put a map at maps/NAME/map.ocd, with its courses beside it \
                 as courses.ppen or courses.xml, or start the game with a map: \
                 contour-game path/to/map.ocd",
                BODY,
                INK,
            ),
            Node {
                max_width: px(1000),
                ..default()
            },
            ChildOf(sheet),
        ));
        back_only(&mut commands, sheet);
        return;
    }

    let columns = commands
        .spawn((
            Node {
                flex_grow: 1.0,
                min_height: px(0),
                column_gap: px(40),
                ..default()
            },
            ChildOf(sheet),
        ))
        .id();
    let column = |commands: &mut Commands, width: f32| {
        commands
            .spawn((
                Node {
                    width: px(width),
                    flex_shrink: 0.0,
                    flex_direction: FlexDirection::Column,
                    overflow: Overflow::clip(),
                    ..default()
                },
                ChildOf(columns),
            ))
            .id()
    };

    // Maps.
    let maps_col = column(&mut commands, 380.0);
    commands.spawn((label("Map"), ChildOf(maps_col)));
    for (i, listing) in catalog.0.iter().enumerate() {
        let selected = i == choice.map;
        let row = commands
            .spawn((
                row_node(selected),
                Focusable::at(0, i as u16),
                SetupItem::Map(i),
                ChildOf(maps_col),
            ))
            .id();
        if selected {
            commands.entity(row).insert(Selected);
        }
        commands.spawn((text(listing.files.name.clone(), BODY, INK), ChildOf(row)));
        let details = listing.details();
        if !details.is_empty() {
            commands.spawn((text(details, LABEL, MUTED), ChildOf(row)));
        }
        if !listing.title.is_empty() {
            commands.spawn((text(listing.title.clone(), LABEL, MUTED), ChildOf(row)));
        }
    }

    // Courses.
    let courses_col = column(&mut commands, 560.0);
    commands.spawn((label("Course"), ChildOf(courses_col)));
    let listing = &catalog.0[choice.map.min(catalog.0.len() - 1)];
    if let Some(problem) = &listing.problem
        && listing.first_runnable().is_none()
    {
        commands.spawn((text(problem.clone(), BODY, INK), ChildOf(courses_col)));
    }
    for c in &listing.courses {
        let selected = choice.course == Some(c.index);
        let row = commands
            .spawn((row_node(selected), ChildOf(courses_col)))
            .id();
        if c.runnable {
            commands
                .entity(row)
                .insert((Focusable::at(1, c.index as u16), SetupItem::Course(c.index)));
        }
        if selected {
            commands.entity(row).insert(Selected);
        }
        let line = commands
            .spawn((
                Node {
                    justify_content: JustifyContent::SpaceBetween,
                    align_items: AlignItems::Baseline,
                    column_gap: px(16),
                    ..default()
                },
                ChildOf(row),
            ))
            .id();
        let name_colour = if c.runnable { INK } else { MUTED };
        commands.spawn((text(c.name.clone(), BODY, name_colour), ChildOf(line)));
        let mut details = vec![c.length_text()];
        if let Some(climb) = c.climb_text() {
            details.push(format!("{climb} climb"));
        }
        details.push(c.controls_text());
        commands.spawn((text(details.join("   "), SMALL, MUTED), ChildOf(line)));
        if !c.runnable {
            commands.spawn((
                text("Can't be run: no start or no finish", LABEL, MUTED),
                ChildOf(row),
            ));
        }
    }

    // Preview, pace and Start.
    let right = commands
        .spawn((
            Node {
                flex_grow: 1.0,
                flex_basis: px(0),
                min_width: px(0),
                flex_direction: FlexDirection::Column,
                row_gap: px(16),
                ..default()
            },
            ChildOf(columns),
        ))
        .id();
    commands.spawn((label("Preview"), ChildOf(right)));
    let frame = commands
        .spawn((
            Node {
                flex_grow: 1.0,
                min_height: px(0),
                border: UiRect::all(px(1)),
                overflow: Overflow::clip(),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
            BorderColor::all(RULE),
            BackgroundColor(PAPER_SHADE),
            ChildOf(right),
        ))
        .id();
    let preview = choice
        .course
        .and_then(|c| previews.done.get(&(choice.map, c)));
    match preview {
        Some((image, aspect)) => {
            commands.spawn((
                ImageNode::new(image.clone()),
                FitImage { aspect: *aspect },
                Node {
                    position_type: PositionType::Absolute,
                    width: px(0),
                    height: px(0),
                    ..default()
                },
                ChildOf(frame),
            ));
        }
        None if choice.course.is_some() => {
            commands.spawn((text("Drawing the course...", SMALL, MUTED), ChildOf(frame)));
        }
        None => {}
    }
    let pace = spawn_stepper(
        &mut commands,
        right,
        Focusable::at(2, 0),
        "Your pace",
        format!("{} /km", settings.pace()),
        Some("On a flat path. Saved for next time."),
    );
    commands.entity(pace).insert(SetupItem::Pace);
    let buttons = commands
        .spawn((
            // Stacked like the grid they navigate in: Start above Back.
            Node {
                width: px(320),
                flex_direction: FlexDirection::Column,
                row_gap: px(12),
                ..default()
            },
            ChildOf(right),
        ))
        .id();
    if load_for(&catalog, &choice).is_some() {
        // Selected too, so arrowing right from the courses lands on it.
        commands.spawn((
            button(
                "Start",
                Look::Primary,
                Focusable::at(START_AT.0, START_AT.1),
            ),
            SetupItem::Start,
            DefaultFocus,
            Selected,
            ChildOf(buttons),
        ));
    }
    commands.spawn((
        button("Back", Look::Plain, Focusable::at(2, 2)),
        SetupItem::Back,
        ChildOf(buttons),
    ));
}

/// Just a Back button, for when there is nothing to pick.
fn back_only(commands: &mut Commands, parent: Entity) {
    let holder = commands
        .spawn((
            Node {
                width: px(240),
                flex_direction: FlexDirection::Column,
                ..default()
            },
            ChildOf(parent),
        ))
        .id();
    commands.spawn((
        button("Back", Look::Plain, Focusable::at(2, 2)),
        SetupItem::Back,
        DefaultFocus,
        ChildOf(holder),
    ));
}
