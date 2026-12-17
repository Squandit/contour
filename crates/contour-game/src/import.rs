//! The map import screen: check how the heights of a map were solved from
//! its contours, and fix what the solver got wrong.
//!
//! Pick a map, look at it on paper or as a height picture (colour ramp and
//! hillshade, contours on top), and mark the tops of hills and the bottoms
//! of hollows the solver got backwards. The solver's own tops and bottoms
//! show faintly as hints. Re-solve runs the height solve off the main
//! thread and redraws the height picture. Save writes `map.contour.toml`
//! beside the map (see `contour_terrain::settings`); leaving with unsaved
//! changes asks first.
//!
//! Drag with the left mouse button to pan, scroll to zoom. With the Top or
//! Bottom tool picked, a click puts a mark down; a click on a mark takes it
//! away again. Per-symbol and per-object overrides come later (roadmap).

use std::panic::AssertUnwindSafe;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use bevy::input::mouse::{AccumulatedMouseScroll, MouseScrollUnit};
use bevy::prelude::*;
use bevy::tasks::futures::check_ready;
use bevy::tasks::{AsyncComputeTaskPool, Task};
use bevy::ui::{ComputedNode, RelativeCursorPosition};
use contour_map::{Map, Point, Rect};
use contour_render::{RenderOptions, View, render_map};
use contour_terrain::{
    ContourSettings, ExtremaOptions, Extremum, HeightMark, MapSettings, MarkKind, ShadeOptions,
    find_extrema, shade,
};

use crate::fade::Fade;
use crate::menu::Catalog;
use crate::textures::mipmapped_image;
use crate::ui_style::{
    BODY, DefaultFocus, Focus, Focusable, INK, LABEL, Look, MUTED, PAPER, PAPER_SHADE, SMALL,
    SUBHEADING, Selected, UiInput, button, label, panel, purple, rule, screen_root,
    spawn_stepper_wide, text,
};
use crate::{Game, MenuPage, Screen};

/// The contour intervals the stepper offers, in metres.
const INTERVALS: [f64; 5] = [1.0, 2.0, 2.5, 5.0, 10.0];
/// Longest side of the paper map's picture, in pixels.
const PAPER_SIDE: f64 = 4096.0;
/// Longest side of the height picture, in pixels.
const HEIGHT_SIDE: u32 = 2048;
/// How close a click has to be to a mark to hit it, in UI pixels.
const HIT_RADIUS: f32 = 14.0;
/// A press that moves less than this is a click, not a drag, in UI pixels.
const DRAG_START: f32 = 5.0;
/// Hints this close to a mark of their own kind are left out, in metres.
const HINT_HIDDEN_M: f32 = 25.0;
/// Width of the side panel in design pixels.
const SIDEBAR: f32 = 460.0;
/// Zoom limits in UI pixels per ground metre, as multiples of the fit.
const ZOOM_OUT: f32 = 0.5;
const ZOOM_IN_MAX: f32 = 60.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Layer {
    Map,
    Heights,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Tool {
    Look,
    Top,
    Bottom,
}

/// Where the player was going when unsaved changes stopped them.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Leave {
    Menu,
    /// To the map at this place in the catalog.
    Map(usize),
}

/// A solved height picture and what came with it.
struct HeightView {
    image: Handle<Image>,
    /// The ground it covers, metres.
    area: Rect,
    hints: Vec<Extremum>,
    seconds: f64,
    lines: usize,
    unplaced: usize,
    conflicts: usize,
    /// The settings it was solved with.
    used: ContourSettings,
}

/// Where the canvas is looking: the ground point at its middle and how
/// many UI pixels a metre takes.
struct ViewPort {
    centre: Vec2,
    zoom: f32,
    /// Set once the whole map has been fitted into the canvas.
    fitted: bool,
}

/// A mouse press on the canvas that may become a drag or a click.
struct Press {
    at: Vec2,
    centre: Vec2,
    dragging: bool,
}

/// The map being fixed, and everything about the screen's state.
#[derive(Resource)]
struct Session {
    /// Place in the catalog.
    index: usize,
    name: String,
    details: String,
    path: PathBuf,
    map: Arc<Map>,
    /// Ground metres per paper mm.
    k: f64,
    settings: MapSettings,
    /// What is in the file now.
    saved: MapSettings,
    layer: Layer,
    tool: Tool,
    paper: Option<(Handle<Image>, Rect)>,
    heights: Option<HeightView>,
    solving: bool,
    /// Something to tell the player: a save, a failure.
    notice: Option<String>,
    view: ViewPort,
    press: Option<Press>,
    confirm: Option<Leave>,
}

impl Session {
    fn dirty(&self) -> bool {
        self.settings != self.saved
    }

    /// The height picture no longer matches the settings.
    fn stale(&self) -> bool {
        self.heights
            .as_ref()
            .is_some_and(|h| h.used != self.settings.contours)
    }

    /// The ground the canvas fits to.
    fn area(&self) -> Option<Rect> {
        self.paper
            .as_ref()
            .map(|(_, a)| *a)
            .or_else(|| self.heights.as_ref().map(|h| h.area))
    }

    /// Ground metres to canvas pixels (y down), for a canvas `size` wide.
    fn to_screen(&self, ground: Vec2, size: Vec2) -> Vec2 {
        let d = ground - self.view.centre;
        size / 2.0 + Vec2::new(d.x, -d.y) * self.view.zoom
    }

    fn to_ground(&self, screen: Vec2, size: Vec2) -> Vec2 {
        let d = (screen - size / 2.0) / self.view.zoom;
        self.view.centre + Vec2::new(d.x, -d.y)
    }

    fn mark_ground(&self, m: &HeightMark) -> Vec2 {
        Vec2::new((m.x * self.k) as f32, (m.y * self.k) as f32)
    }
}

/// The map picture being drawn.
#[derive(Resource)]
struct PaperJob {
    index: usize,
    task: Task<(Image, Rect)>,
}

/// A height solve under way.
#[derive(Resource)]
struct SolveJob {
    index: usize,
    /// Switch to the height picture when it lands (the player asked).
    show: bool,
    task: Task<Result<Solved, String>>,
}

struct Solved {
    image: Image,
    area: Rect,
    hints: Vec<Extremum>,
    seconds: f64,
    lines: usize,
    unplaced: usize,
    conflicts: usize,
    used: ContourSettings,
}

/// Ask for the side panel to be drawn again.
#[derive(Resource)]
struct Rebuild;

/// Ask for the canvas pictures and markers to be set up again.
#[derive(Resource)]
struct RefreshCanvas;

#[derive(Component)]
struct Sidebar;

#[derive(Component)]
struct Canvas;

#[derive(Component)]
struct LayerImage(Layer);

/// A mark or hint on the canvas.
#[derive(Component)]
struct Marker {
    ground: Vec2,
    size: f32,
}

#[derive(Component, Clone, Copy, PartialEq, Eq)]
enum Item {
    Map,
    Interval,
    Show(Layer),
    Pick(Tool),
    Resolve,
    ClearMarks,
    Save,
    Back,
    SaveAndLeave,
    LeaveWithoutSaving,
    KeepEditing,
}

pub struct ImportPlugin;

impl Plugin for ImportPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(MenuPage::Import), open_screen)
            .add_systems(OnExit(MenuPage::Import), close_screen)
            .add_systems(
                Update,
                (
                    ensure_session,
                    collect_jobs,
                    sidebar_input,
                    canvas_input,
                    refresh_canvas.run_if(resource_exists::<RefreshCanvas>),
                    build_sidebar.run_if(resource_exists::<Rebuild>),
                    layout_canvas,
                )
                    .chain()
                    .run_if(in_state(MenuPage::Import)),
            );
    }
}

/// The empty shell: a side panel to fill and the canvas.
fn open_screen(mut commands: Commands, mut focus: ResMut<Focus>) {
    focus.at = None;
    let root = commands
        .spawn((
            screen_root(10, Node::default()),
            BackgroundColor(PAPER),
            DespawnOnExit(MenuPage::Import),
            DespawnOnExit(Screen::Menu),
        ))
        .id();
    commands.spawn((
        Sidebar,
        panel(Node {
            width: px(SIDEBAR),
            height: percent(100),
            flex_shrink: 0.0,
            padding: UiRect::all(px(28)),
            row_gap: px(8),
            border: UiRect::right(px(1)),
            ..default()
        }),
        ChildOf(root),
    ));
    let canvas = commands
        .spawn((
            Canvas,
            RelativeCursorPosition::default(),
            Node {
                flex_grow: 1.0,
                min_width: px(0),
                height: percent(100),
                overflow: Overflow::clip(),
                ..default()
            },
            BackgroundColor(PAPER_SHADE),
            ChildOf(root),
        ))
        .id();
    for layer in [Layer::Map, Layer::Heights] {
        commands.spawn((
            LayerImage(layer),
            Node {
                position_type: PositionType::Absolute,
                ..default()
            },
            Visibility::Hidden,
            ChildOf(canvas),
        ));
    }
    commands.insert_resource(Rebuild);
}

fn close_screen(mut commands: Commands) {
    commands.remove_resource::<Session>();
    commands.remove_resource::<PaperJob>();
    commands.remove_resource::<SolveJob>();
    commands.remove_resource::<Rebuild>();
    commands.remove_resource::<RefreshCanvas>();
}

/// The catalog places that can be opened: maps that read, each map once
/// (the catalog lists a map again for every course file beside it).
fn usable(catalog: &Catalog) -> Vec<usize> {
    (0..catalog.0.len())
        .filter(|&i| catalog.0[i].map.is_some())
        .filter(|&i| {
            !catalog.0[..i]
                .iter()
                .any(|m| m.files.map == catalog.0[i].files.map)
        })
        .collect()
}

/// Opens the map last run (else the first) once the catalog is read.
fn ensure_session(
    mut commands: Commands,
    session: Option<Res<Session>>,
    catalog: Option<Res<Catalog>>,
    game: Option<Res<Game>>,
) {
    if session.is_some() {
        return;
    }
    let Some(catalog) = catalog else {
        return;
    };
    let usable = usable(&catalog);
    let wanted = game
        .and_then(|g| catalog.0.iter().position(|m| m.files.map == g.map_path))
        .filter(|i| usable.contains(i));
    let Some(index) = wanted.or_else(|| usable.first().copied()) else {
        // The catalog is read and has nothing to open: say so, once.
        if catalog.is_changed() {
            commands.insert_resource(Rebuild);
        }
        return;
    };
    open_map(&mut commands, &catalog, index);
}

/// Starts working on the map at `index`: reads its settings and starts
/// drawing the paper map and solving the heights.
fn open_map(commands: &mut Commands, catalog: &Catalog, index: usize) {
    let listing = &catalog.0[index];
    let Some(map) = listing.map.clone() else {
        return;
    };
    let path = listing.files.map.clone();
    let (settings, notice) = match MapSettings::load_for(&path) {
        Ok(s) => (s, None),
        Err(e) => (MapSettings::default(), Some(e.to_string())),
    };
    let pool = AsyncComputeTaskPool::get();
    let paper_map = map.clone();
    commands.insert_resource(PaperJob {
        index,
        task: pool.spawn(async move { draw_paper(&paper_map) }),
    });
    commands.insert_resource(SolveJob {
        index,
        show: false,
        task: spawn_solve(map.clone(), settings.contours.clone()),
    });
    commands.insert_resource(Session {
        index,
        name: listing.files.name.clone(),
        details: listing.details(),
        k: map.metres_per_mm(),
        path,
        map,
        saved: settings.clone(),
        settings,
        layer: Layer::Map,
        tool: Tool::Look,
        paper: None,
        heights: None,
        solving: true,
        notice,
        view: ViewPort {
            centre: Vec2::ZERO,
            zoom: 1.0,
            fitted: false,
        },
        press: None,
        confirm: None,
    });
    commands.insert_resource(Rebuild);
    commands.insert_resource(RefreshCanvas);
}

/// Draws the paper map at a size that fits one texture.
fn draw_paper(map: &Map) -> (Image, Rect) {
    let mut area = map.terrain_bounds();
    if area.is_empty() {
        area = Rect {
            min: Point::new(0.0, 0.0),
            max: Point::new(100.0, 100.0),
        };
    }
    let area = area.grown(5.0);
    let longest = area.width().max(area.height()).max(1.0);
    let view = View {
        area,
        pixels_per_mm: (PAPER_SIDE / longest).min(12.0),
    };
    let pixmap = render_map(map, &view, &RenderOptions::without_course_symbols());
    let (w, h) = (pixmap.width(), pixmap.height());
    let k = map.metres_per_mm();
    (
        mipmapped_image(pixmap.take(), w, h),
        Rect {
            min: area.min * k,
            max: area.max * k,
        },
    )
}

fn spawn_solve(map: Arc<Map>, contours: ContourSettings) -> Task<Result<Solved, String>> {
    AsyncComputeTaskPool::get().spawn(async move {
        std::panic::catch_unwind(AssertUnwindSafe(|| solve(&map, &contours)))
            .map_err(|_| "The solver crashed. The terminal has the details.".to_string())
    })
}

/// Solves the heights, finds the hints and draws the height picture.
fn solve(map: &Map, contours: &ContourSettings) -> Solved {
    let started = Instant::now();
    let terrain = contour_terrain::build(map, contours, None);
    let seconds = started.elapsed().as_secs_f64();
    let hints = find_extrema(
        &terrain.heights,
        &ExtremaOptions::for_interval(contours.interval),
    );
    let mut shaded = shade(
        &terrain.heights,
        &ShadeOptions::fit(&terrain.heights, HEIGHT_SIDE),
    );
    shaded.draw_contours(&terrain.lines, &terrain.line_heights);
    let (w, h) = (shaded.pixmap.width(), shaded.pixmap.height());
    Solved {
        area: shaded.area,
        image: mipmapped_image(shaded.pixmap.take(), w, h),
        hints,
        seconds,
        lines: terrain.lines.len(),
        unplaced: terrain.line_heights.iter().filter(|h| h.is_none()).count(),
        conflicts: terrain.report.conflicts,
        used: contours.clone(),
    }
}

/// Takes finished pictures and solves.
fn collect_jobs(
    mut commands: Commands,
    mut session: Option<ResMut<Session>>,
    paper: Option<ResMut<PaperJob>>,
    solve: Option<ResMut<SolveJob>>,
    mut images: ResMut<Assets<Image>>,
) {
    if let Some(mut job) = paper
        && let Some((image, area)) = check_ready(&mut job.task)
    {
        commands.remove_resource::<PaperJob>();
        if let Some(session) = session.as_deref_mut()
            && session.index == job.index
        {
            session.paper = Some((images.add(image), area));
            commands.insert_resource(RefreshCanvas);
        }
    }
    if let Some(mut job) = solve
        && let Some(result) = check_ready(&mut job.task)
    {
        commands.remove_resource::<SolveJob>();
        if let Some(session) = session.as_deref_mut()
            && session.index == job.index
        {
            session.solving = false;
            match result {
                Ok(s) => {
                    session.heights = Some(HeightView {
                        image: images.add(s.image),
                        area: s.area,
                        hints: s.hints,
                        seconds: s.seconds,
                        lines: s.lines,
                        unplaced: s.unplaced,
                        conflicts: s.conflicts,
                        used: s.used,
                    });
                    if job.show {
                        session.layer = Layer::Heights;
                    }
                    session.notice = None;
                }
                Err(e) => session.notice = Some(e),
            }
            commands.insert_resource(RefreshCanvas);
            commands.insert_resource(Rebuild);
        }
    }
}

/// The next interval up or down the stepper's list from `current`.
fn step_interval(current: f64, by: i32) -> f64 {
    let at = INTERVALS.iter().position(|&v| (v - current).abs() < 1e-9);
    match at {
        Some(i) => INTERVALS[(i as i32 + by).clamp(0, INTERVALS.len() as i32 - 1) as usize],
        // A value from the file that isn't on the list: the nearest one on
        // the side being stepped to.
        None if by > 0 => INTERVALS
            .iter()
            .copied()
            .find(|&v| v > current)
            .unwrap_or(INTERVALS[INTERVALS.len() - 1]),
        None => INTERVALS
            .iter()
            .copied()
            .rev()
            .find(|&v| v < current)
            .unwrap_or(INTERVALS[0]),
    }
}

/// "5 m", "2.5 m".
fn metres(v: f64) -> String {
    if v.fract() == 0.0 {
        format!("{v:.0} m")
    } else {
        format!("{v} m")
    }
}

/// Clicks, steps and Esc in the side panel.
#[allow(clippy::too_many_arguments)] // Bevy systems take their data as parameters.
fn sidebar_input(
    mut commands: Commands,
    input: Res<UiInput>,
    items: Query<&Item>,
    catalog: Option<Res<Catalog>>,
    session: Option<ResMut<Session>>,
    game: Option<ResMut<Game>>,
    mut page: ResMut<NextState<MenuPage>>,
    mut focus: ResMut<Focus>,
) {
    let Some(mut session) = session else {
        if input.back
            || input
                .activated
                .iter()
                .any(|e| items.get(*e) == Ok(&Item::Back))
        {
            page.set(MenuPage::Main);
        }
        return;
    };
    let mut actions: Vec<(Item, i32)> = Vec::new();
    if input.back {
        actions.push(if session.confirm.is_some() {
            (Item::KeepEditing, 0)
        } else {
            (Item::Back, 0)
        });
    }
    for e in &input.activated {
        if let Ok(item) = items.get(*e) {
            actions.push((*item, 0));
        }
    }
    for &(e, by) in &input.steps {
        if let Ok(item) = items.get(e) {
            actions.push((*item, by));
        }
    }
    if actions.is_empty() {
        return;
    }
    let mut game = game;
    for (item, by) in actions {
        let leave_to = match item {
            Item::Map if by != 0 => {
                let Some(catalog) = catalog.as_deref() else {
                    continue;
                };
                let usable = usable(catalog);
                let at = usable.iter().position(|&i| i == session.index).unwrap_or(0) as i32;
                let next = usable[(at + by).rem_euclid(usable.len() as i32) as usize];
                (next != session.index).then_some(Leave::Map(next))
            }
            Item::Back => Some(Leave::Menu),
            Item::SaveAndLeave => {
                if !save(&mut session, game.as_deref_mut()) {
                    commands.insert_resource(Rebuild);
                    continue;
                }
                session.confirm.take()
            }
            Item::LeaveWithoutSaving => session.confirm.take(),
            Item::KeepEditing => {
                session.confirm = None;
                commands.insert_resource(Rebuild);
                continue;
            }
            Item::Interval if by != 0 => {
                let next = step_interval(session.settings.contours.interval, by);
                session.settings.contours.interval = next;
                session.notice = None;
                commands.insert_resource(Rebuild);
                continue;
            }
            Item::Show(layer) => {
                session.layer = layer;
                commands.insert_resource(Rebuild);
                continue;
            }
            Item::Pick(tool) => {
                session.tool = tool;
                commands.insert_resource(Rebuild);
                continue;
            }
            Item::Resolve => {
                if !session.solving {
                    session.solving = true;
                    session.notice = None;
                    commands.insert_resource(SolveJob {
                        index: session.index,
                        show: true,
                        task: spawn_solve(session.map.clone(), session.settings.contours.clone()),
                    });
                    commands.insert_resource(Rebuild);
                }
                continue;
            }
            Item::ClearMarks => {
                session.settings.contours.marks.clear();
                session.notice = None;
                commands.insert_resource(Rebuild);
                commands.insert_resource(RefreshCanvas);
                continue;
            }
            Item::Save => {
                save(&mut session, game.as_deref_mut());
                commands.insert_resource(Rebuild);
                continue;
            }
            Item::Map | Item::Interval => continue,
        };
        let Some(leave) = leave_to else {
            continue;
        };
        // A confirmed leave goes straight on; otherwise unsaved changes ask.
        let confirmed = matches!(item, Item::SaveAndLeave | Item::LeaveWithoutSaving);
        if session.dirty() && !confirmed {
            session.confirm = Some(leave);
            focus.at = None;
            commands.insert_resource(Rebuild);
            continue;
        }
        match leave {
            Leave::Menu => page.set(MenuPage::Main),
            Leave::Map(index) => {
                if let Some(catalog) = catalog.as_deref() {
                    commands.remove_resource::<PaperJob>();
                    commands.remove_resource::<SolveJob>();
                    open_map(&mut commands, catalog, index);
                }
            }
        }
        break;
    }
}

/// Writes the settings file. Says how it went in the session's notice.
/// Returns whether it was written.
fn save(session: &mut Session, game: Option<&mut Game>) -> bool {
    match session.settings.save_for(&session.path) {
        Ok(path) => {
            session.saved = session.settings.clone();
            session.notice = Some(format!("Saved {}", path.display()));
            // A map already loaded for the game was built from the old
            // settings: load it afresh next time it is run.
            if let Some(game) = game
                && game.map_path == session.path
            {
                game.0.stale = true;
            }
            true
        }
        Err(e) => {
            session.notice = Some(e.to_string());
            false
        }
    }
}

/// Mouse on the canvas: drag to pan, wheel to zoom, click to mark.
fn canvas_input(
    mut commands: Commands,
    session: Option<ResMut<Session>>,
    buttons: Res<ButtonInput<MouseButton>>,
    scroll: Res<AccumulatedMouseScroll>,
    fade: Res<Fade>,
    canvas: Single<(&RelativeCursorPosition, &ComputedNode), With<Canvas>>,
) {
    let Some(mut session) = session else {
        return;
    };
    let (relative, node) = canvas.into_inner();
    let size = node.size() * node.inverse_scale_factor();
    if size.x <= 1.0 || size.y <= 1.0 {
        return;
    }
    if session.confirm.is_some() || fade.busy() {
        session.press = None;
        return;
    }
    let cursor = relative.normalized.map(|n| (n + Vec2::splat(0.5)) * size);

    // Zoom about the cursor, so the ground under it stays put.
    let notches = match scroll.unit {
        MouseScrollUnit::Line => scroll.delta.y,
        MouseScrollUnit::Pixel => scroll.delta.y / 40.0,
    };
    if notches != 0.0
        && relative.cursor_over
        && let Some(c) = cursor
        && let Some(area) = session.area()
    {
        let fit = fit_zoom(&area, size);
        let before = session.to_ground(c, size);
        session.view.zoom = (session.view.zoom * 1.15f32.powf(notches))
            .clamp(fit * ZOOM_OUT, (fit * ZOOM_IN_MAX).max(fit * 2.0));
        let after = session.to_ground(c, size);
        session.view.centre += before - after;
    }

    if buttons.just_pressed(MouseButton::Left)
        && relative.cursor_over
        && let Some(c) = cursor
    {
        session.press = Some(Press {
            at: c,
            centre: session.view.centre,
            dragging: false,
        });
    }
    if buttons.just_released(MouseButton::Left) {
        if let Some(press) = session.press.take()
            && !press.dragging
        {
            click(&mut session, press.at, size);
            commands.insert_resource(Rebuild);
            commands.insert_resource(RefreshCanvas);
        }
    } else if buttons.pressed(MouseButton::Left) {
        let zoom = session.view.zoom;
        if let (Some(press), Some(c)) = (session.press.as_mut(), cursor) {
            let d = c - press.at;
            if press.dragging || d.length() >= DRAG_START {
                press.dragging = true;
                let start = press.centre;
                session.view.centre = start - Vec2::new(d.x, -d.y) / zoom;
            }
        }
    } else {
        session.press = None;
    }
}

/// A click at canvas pixel `at`: takes away the mark under it, else puts
/// one down with the Top or Bottom tool.
fn click(session: &mut Session, at: Vec2, size: Vec2) {
    let marks = &session.settings.contours.marks;
    let hit = marks
        .iter()
        .enumerate()
        .map(|(i, m)| {
            (
                i,
                session.to_screen(session.mark_ground(m), size).distance(at),
            )
        })
        .filter(|(_, d)| *d <= HIT_RADIUS)
        .min_by(|a, b| a.1.total_cmp(&b.1));
    if let Some((i, _)) = hit {
        session.settings.contours.marks.remove(i);
        session.notice = None;
        return;
    }
    let kind = match session.tool {
        Tool::Look => return,
        Tool::Top => MarkKind::Top,
        Tool::Bottom => MarkKind::Bottom,
    };
    let mut ground = session.to_ground(at, size);
    // A click next to one of the solver's own tops or bottoms of the same
    // kind lands on it.
    if let Some(h) = &session.heights {
        let snap = h
            .hints
            .iter()
            .filter(|e| e.kind == kind)
            .map(|e| Vec2::new(e.position.x as f32, e.position.y as f32))
            .map(|g| (g, session.to_screen(g, size).distance(at)))
            .filter(|(_, d)| *d <= HIT_RADIUS)
            .min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((g, _)) = snap {
            ground = g;
        }
    }
    let to_mm = |v: f32| (f64::from(v) / session.k * 100.0).round() / 100.0;
    let mark = HeightMark {
        x: to_mm(ground.x),
        y: to_mm(ground.y),
        kind,
    };
    session.settings.contours.marks.push(mark);
    session.notice = None;
}

/// UI pixels per metre that fit `area` in a canvas `size` with a margin.
fn fit_zoom(area: &Rect, size: Vec2) -> f32 {
    let w = area.width().max(1.0) as f32;
    let h = area.height().max(1.0) as f32;
    (size.x / w).min(size.y / h) * 0.95
}

/// Sets the pictures on their layers and puts down the markers.
fn refresh_canvas(
    mut commands: Commands,
    session: Option<Res<Session>>,
    layers: Query<(Entity, &LayerImage)>,
    old: Query<Entity, With<Marker>>,
    canvas: Single<Entity, With<Canvas>>,
) {
    commands.remove_resource::<RefreshCanvas>();
    for e in &old {
        commands.entity(e).despawn();
    }
    let Some(session) = session else {
        return;
    };
    for (entity, LayerImage(layer)) in &layers {
        let handle = match layer {
            Layer::Map => session.paper.as_ref().map(|(h, _)| h.clone()),
            Layer::Heights => session.heights.as_ref().map(|h| h.image.clone()),
        };
        if let Some(handle) = handle {
            commands.entity(entity).insert(ImageNode::new(handle));
        } else {
            commands.entity(entity).remove::<ImageNode>();
        }
    }
    let canvas = *canvas;
    let marks = &session.settings.contours.marks;
    // The solver's own, faintly, except where a mark already answers them.
    if let Some(h) = &session.heights {
        for e in &h.hints {
            let g = Vec2::new(e.position.x as f32, e.position.y as f32);
            let answered = marks
                .iter()
                .any(|m| m.kind == e.kind && session.mark_ground(m).distance(g) < HINT_HIDDEN_M);
            if !answered {
                spawn_marker(&mut commands, canvas, g, e.kind, true);
            }
        }
    }
    for m in marks {
        spawn_marker(&mut commands, canvas, session.mark_ground(m), m.kind, false);
    }
}

fn spawn_marker(commands: &mut Commands, canvas: Entity, ground: Vec2, kind: MarkKind, hint: bool) {
    let size = if hint { 18.0 } else { 24.0 };
    let (letter, fill, edge, ink) = match (kind, hint) {
        (MarkKind::Top, false) => ("T", purple(), purple(), PAPER),
        (MarkKind::Bottom, false) => ("B", PAPER, purple(), purple()),
        (MarkKind::Top, true) => ("T", Color::srgba(0.96, 0.95, 0.92, 0.5), MUTED, MUTED),
        (MarkKind::Bottom, true) => ("B", Color::srgba(0.96, 0.95, 0.92, 0.5), MUTED, MUTED),
    };
    commands.spawn((
        Marker { ground, size },
        Node {
            position_type: PositionType::Absolute,
            width: px(size),
            height: px(size),
            border: UiRect::all(px(2)),
            align_items: AlignItems::Center,
            justify_content: JustifyContent::Center,
            ..default()
        },
        BackgroundColor(fill),
        BorderColor::all(edge),
        // Faint hints are never in the way of a click: clicks are read from
        // the canvas, not from them.
        children![text(letter, if hint { 12.0 } else { LABEL }, ink)],
        ChildOf(canvas),
    ));
}

/// Fits the map on the first frame it can, then places the pictures and
/// markers for the view.
fn layout_canvas(
    session: Option<ResMut<Session>>,
    canvas: Single<&ComputedNode, With<Canvas>>,
    mut layers: Query<(&LayerImage, &mut Node, &mut Visibility), Without<Marker>>,
    mut markers: Query<(&Marker, &mut Node), Without<LayerImage>>,
) {
    let Some(mut session) = session else {
        return;
    };
    let size = canvas.size() * canvas.inverse_scale_factor();
    if size.x <= 1.0 || size.y <= 1.0 {
        return;
    }
    if !session.view.fitted
        && let Some(area) = session.area()
    {
        session.view.zoom = fit_zoom(&area, size);
        session.view.centre = Vec2::new(
            ((area.min.x + area.max.x) / 2.0) as f32,
            ((area.min.y + area.max.y) / 2.0) as f32,
        );
        session.view.fitted = true;
    }
    for (LayerImage(layer), mut node, mut visibility) in &mut layers {
        let area = match layer {
            Layer::Map => session.paper.as_ref().map(|(_, a)| *a),
            Layer::Heights => session.heights.as_ref().map(|h| h.area),
        };
        let shown = area.is_some() && *layer == session.layer;
        let wanted = if shown {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
        if *visibility != wanted {
            *visibility = wanted;
        }
        let Some(area) = area else {
            continue;
        };
        let top_left = session.to_screen(Vec2::new(area.min.x as f32, area.max.y as f32), size);
        let want = (
            px(top_left.x),
            px(top_left.y),
            px(area.width() as f32 * session.view.zoom),
            px(area.height() as f32 * session.view.zoom),
        );
        if (node.left, node.top, node.width, node.height) != want {
            (node.left, node.top, node.width, node.height) = want;
        }
    }
    for (marker, mut node) in &mut markers {
        let at = session.to_screen(marker.ground, size) - Vec2::splat(marker.size / 2.0);
        let (left, top) = (px(at.x), px(at.y));
        if (node.left, node.top) != (left, top) {
            (node.left, node.top) = (left, top);
        }
    }
}

/// A chip: a short button that shares a row with others.
fn chip(name: &str, at: Focusable) -> impl Bundle {
    (
        at,
        Look::Plain,
        Node {
            height: px(52),
            flex_grow: 1.0,
            flex_basis: px(0),
            border: UiRect::all(px(1)),
            align_items: AlignItems::Center,
            justify_content: JustifyContent::Center,
            ..default()
        },
        BorderColor::all(INK),
        BackgroundColor(Color::NONE),
        children![text(name, SMALL, INK)],
    )
}

/// Writes the whole side panel again from the session.
#[allow(clippy::too_many_arguments)] // Bevy systems take their data as parameters.
fn build_sidebar(
    mut commands: Commands,
    session: Option<Res<Session>>,
    catalog: Option<Res<Catalog>>,
    sidebar: Single<Entity, With<Sidebar>>,
) {
    commands.remove_resource::<Rebuild>();
    let panel = *sidebar;
    commands.entity(panel).despawn_children();
    commands.spawn((text("Import / fix map", SUBHEADING, INK), ChildOf(panel)));
    commands.spawn((rule(), ChildOf(panel)));

    let Some(session) = session else {
        let note = match catalog {
            None => "Looking for maps...",
            Some(_) => "No map to fix. Put a map at maps/NAME/map.ocd.",
        };
        commands.spawn((text(note, BODY, MUTED), ChildOf(panel)));
        commands.spawn((
            button("Back", Look::Plain, Focusable::at(0, 9)),
            Item::Back,
            DefaultFocus,
            ChildOf(panel),
        ));
        return;
    };

    // Unsaved changes: ask before going anywhere.
    if let Some(leave) = session.confirm {
        let going = match leave {
            Leave::Menu => "leaving".to_string(),
            Leave::Map(_) => "opening another map".to_string(),
        };
        commands.spawn((
            text(
                format!(
                    "The corrections to {} aren't saved. Save them before {going}?",
                    session.name
                ),
                BODY,
                INK,
            ),
            Node {
                margin: UiRect::vertical(px(16)),
                ..default()
            },
            ChildOf(panel),
        ));
        let rows = [
            (Item::SaveAndLeave, "Save", Look::Primary),
            (
                Item::LeaveWithoutSaving,
                "Leave without saving",
                Look::Plain,
            ),
            (Item::KeepEditing, "Keep editing", Look::Plain),
        ];
        for (row, (item, name, look)) in rows.into_iter().enumerate() {
            let e = commands
                .spawn((
                    button(name, look, Focusable::at(0, row as u16)),
                    item,
                    ChildOf(panel),
                ))
                .id();
            if row == 0 {
                commands.entity(e).insert(DefaultFocus);
            }
        }
        if let Some(notice) = &session.notice {
            commands.spawn((
                text(notice.clone(), LABEL, MUTED),
                Node {
                    max_width: px(SIDEBAR - 56.0),
                    ..default()
                },
                ChildOf(panel),
            ));
        }
        return;
    }

    // Map.
    let mut name = session.name.clone();
    if session.dirty() {
        name.push('*');
    }
    let at = Focusable::at(0, 0);
    let row = spawn_stepper_wide(
        &mut commands,
        panel,
        at,
        "Map",
        name,
        Some(session.details.as_str()),
        230.0,
    );
    commands.entity(row).insert(Item::Map);

    // View.
    let layers = commands
        .spawn((
            Node {
                column_gap: px(8),
                margin: UiRect::top(px(6)),
                ..default()
            },
            ChildOf(panel),
        ))
        .id();
    for (col, (layer, name)) in [(Layer::Map, "Map"), (Layer::Heights, "Heights")]
        .into_iter()
        .enumerate()
    {
        let e = commands
            .spawn((
                chip(name, Focusable::at(col as u8, 1)),
                Item::Show(layer),
                ChildOf(layers),
            ))
            .id();
        if session.layer == layer {
            commands.entity(e).insert(Selected);
        }
    }

    // Contour interval.
    let interval = spawn_stepper_wide(
        &mut commands,
        panel,
        Focusable::at(0, 2),
        "Contour interval",
        metres(session.settings.contours.interval),
        Some("Sprint maps often use 1 or 2.5 m."),
        150.0,
    );
    commands.entity(interval).insert(Item::Interval);

    // Tools.
    commands.spawn((label("Click on the map to"), ChildOf(panel)));
    let tools = commands
        .spawn((
            Node {
                column_gap: px(8),
                ..default()
            },
            ChildOf(panel),
        ))
        .id();
    for (col, (tool, name)) in [
        (Tool::Look, "Just look"),
        (Tool::Top, "Mark top"),
        (Tool::Bottom, "Mark bottom"),
    ]
    .into_iter()
    .enumerate()
    {
        let e = commands
            .spawn((
                chip(name, Focusable::at(col as u8, 3)),
                Item::Pick(tool),
                ChildOf(tools),
            ))
            .id();
        if session.tool == tool {
            commands.entity(e).insert(Selected);
        }
    }
    let marks = &session.settings.contours.marks;
    let tops = marks.iter().filter(|m| m.kind == MarkKind::Top).count();
    let bottoms = marks.len() - tops;
    commands.spawn((
        text(
            format!(
                "{tops} top{}, {bottoms} bottom{} marked. Click a mark to remove it. \
                 Faint T and B are where the solver thinks hills and hollows are.",
                if tops == 1 { "" } else { "s" },
                if bottoms == 1 { "" } else { "s" },
            ),
            LABEL,
            MUTED,
        ),
        Node {
            max_width: px(SIDEBAR - 56.0),
            ..default()
        },
        ChildOf(panel),
    ));

    // Re-solve.
    let stale = session.stale();
    let look = if stale { Look::Primary } else { Look::Plain };
    commands.spawn((
        button(
            if session.solving {
                "Solving..."
            } else {
                "Re-solve heights"
            },
            look,
            Focusable::at(0, 4),
        ),
        Item::Resolve,
        ChildOf(panel),
    ));
    commands.spawn((
        text(solve_text(&session), LABEL, MUTED),
        Node {
            max_width: px(SIDEBAR - 56.0),
            ..default()
        },
        ChildOf(panel),
    ));
    if !marks.is_empty() {
        commands.spawn((
            button("Clear marks", Look::Plain, Focusable::at(0, 5)),
            Item::ClearMarks,
            ChildOf(panel),
        ));
    }

    // Save, and the way out.
    commands.spawn((
        Node {
            flex_grow: 1.0,
            ..default()
        },
        ChildOf(panel),
    ));
    let save = commands
        .spawn((
            button(
                if session.dirty() {
                    "Save"
                } else {
                    "Save (no changes)"
                },
                if session.dirty() {
                    Look::Primary
                } else {
                    Look::Plain
                },
                Focusable::at(0, 6),
            ),
            Item::Save,
            ChildOf(panel),
        ))
        .id();
    commands.entity(save).insert(DefaultFocus);
    commands.spawn((
        text(
            format!(
                "{}{}",
                MapSettings::path_for(&session.path).display(),
                session
                    .notice
                    .as_ref()
                    .map(|n| format!("\n{n}"))
                    .unwrap_or_default()
            ),
            LABEL,
            MUTED,
        ),
        Node {
            max_width: px(SIDEBAR - 56.0),
            ..default()
        },
        ChildOf(panel),
    ));
    commands.spawn((
        button("Back", Look::Plain, Focusable::at(0, 7)),
        Item::Back,
        ChildOf(panel),
    ));
    commands.spawn((
        text("Drag to pan, scroll to zoom. Esc goes back.", LABEL, MUTED),
        ChildOf(panel),
    ));
}

/// The line under Re-solve: how the last solve went and whether it is out
/// of date.
fn solve_text(session: &Session) -> String {
    if session.solving {
        return "Solving the heights from the contours...".into();
    }
    let Some(h) = &session.heights else {
        return "No heights yet.".into();
    };
    let mut parts = vec![format!(
        "Solved in {} from {} contour lines.",
        if h.seconds < 10.0 {
            format!("{:.2} s", h.seconds)
        } else {
            format!("{:.0} s", h.seconds)
        },
        h.lines,
    )];
    if h.unplaced > 0 {
        parts.push(format!("{} lines couldn't be placed (red).", h.unplaced));
    }
    if h.conflicts > 0 {
        parts.push(format!("{} places where the clues disagree.", h.conflicts));
    }
    if session.stale() {
        parts.push("Marks or interval changed since: re-solve to see it.".into());
    }
    parts.join(" ")
}
