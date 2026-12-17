//! Loads a map, its course, the terrain and everything baked from them,
//! and lists the maps the menus can offer.
//!
//! No Bevy in here, so the loading logic can be checked without the engine.
//! All positions called "ground" are metres with y pointing north.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use contour_formats::catalog::{MapFiles, catalog, courses_beside};
use contour_map::{ControlKind, Event, Map, MapStandard, Point, Rect, SymbolId};
use contour_rules::{
    BehaviourTable, ControlLabel, CourseSummary, Race, control_labels, course_flags,
    course_summaries, effect_of, unmapped_effect,
};
use contour_terrain::{
    Edge, Grid, MapSettings, Obstacles, Placement, Rasters, SymbolEffect, bake, obstacles_with,
    place_controls, with_event_limits,
};
use contour_world::{
    BedPassages, Forest, ForestConfig, Grass, GrassConfig, Sizes, Surroundings, SurroundingsConfig,
    TrunkIndex, World, build_forest_with, build_grass, build_surroundings_for, level_and_build,
    seed_for, terrain_lattice_step,
};

/// Where the maps live when the game is started from its own folder.
pub const MAPS_DIR: &str = "maps";

/// The map used when the command line names a course but no map, and by
/// the viewer when it is given nothing: your own sprint map in
/// `maps/local-sprint/` when it's there, otherwise Puit de Laven.
fn default_map() -> PathBuf {
    let sprint = PathBuf::from("maps/local-sprint/map.ocd");
    if sprint.exists() {
        sprint
    } else {
        PathBuf::from("maps/puit-de-laven/map.ocd")
    }
}

/// Command line options.
#[derive(Default)]
pub struct Args {
    pub map: Option<PathBuf>,
    pub courses: Option<PathBuf>,
    pub course: Option<String>,
    /// Start the old 2D map viewer instead of the game.
    pub viewer: bool,
    /// Pace on a flat path, such as "4:00" per km.
    pub pace: Option<String>,
    /// Play through every screen with no window or GPU (see `smoke.rs`)
    /// instead of starting the game.
    pub smoke: bool,
}

impl Args {
    pub fn parse() -> Result<Self, String> {
        Self::parse_from(std::env::args().skip(1))
    }

    pub fn parse_from(args: impl IntoIterator<Item = String>) -> Result<Self, String> {
        let mut map = None;
        let mut courses = None;
        let mut course = None;
        let mut viewer = false;
        let mut pace = None;
        let mut smoke = false;
        let mut it = args.into_iter();
        while let Some(arg) = it.next() {
            match arg.as_str() {
                "--courses" => {
                    courses = Some(PathBuf::from(it.next().ok_or("--courses needs a file")?))
                }
                "--course" => course = Some(it.next().ok_or("--course needs a name")?),
                "--viewer" => viewer = true,
                "--smoke" => smoke = true,
                "--pace" => pace = Some(it.next().ok_or("--pace needs a pace like 4:00")?),
                "-h" | "--help" => {
                    println!(
                        "contour-game [MAP.ocd] [--courses FILE.ppen] [--course NAME] [--pace M:SS] [--viewer] [--smoke]\n\n\
                         With no map the game opens its menus. With a map (or --course)\n\
                         it goes straight to that course, the first one if none is named.\n\
                         --smoke plays through every screen with no window or GPU and\n\
                         exits non-zero on a panic (see scripts/smoke.sh)."
                    );
                    std::process::exit(0);
                }
                other if map.is_none() && !other.starts_with("--") => {
                    map = Some(PathBuf::from(other))
                }
                other => return Err(format!("unexpected argument {other}")),
            }
        }
        Ok(Args {
            map,
            courses,
            course,
            viewer,
            pace,
            smoke,
        })
    }

    /// The course to go straight to, when the command line names a map or
    /// a course. `--course` alone means the default map (see
    /// `default_map`).
    pub fn load_request(&self) -> Option<LoadRequest> {
        if self.map.is_none() && self.course.is_none() {
            return None;
        }
        let (map, courses) = self.files();
        Some(LoadRequest {
            name: map_name(&map),
            map,
            courses,
            course: match &self.course {
                Some(name) => CoursePick::Named(name.clone()),
                None => CoursePick::FirstRunnable,
            },
        })
    }

    /// The map and its course file: as given, else the defaults.
    pub fn files(&self) -> (PathBuf, Option<PathBuf>) {
        let map = self.map.clone().unwrap_or_else(default_map);
        let courses = self.courses.clone().or_else(|| courses_beside(&map));
        (map, courses)
    }
}

/// The name the menus show for a map: its folder for `map.ocd`.
pub fn map_name(map: &Path) -> String {
    MapFiles::for_map(map).name
}

/// Which course of the file to run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CoursePick {
    /// The first course with a start and a finish.
    FirstRunnable,
    /// By name, ignoring case (from the command line).
    Named(String),
    /// By its place in the course file (from the menus).
    Index(usize),
}

/// A map and course to load.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoadRequest {
    pub map: PathBuf,
    pub courses: Option<PathBuf>,
    pub course: CoursePick,
    /// What to call the map on the loading screen.
    pub name: String,
}

/// A step of loading, for the loading screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    ReadingMap,
    Terrain,
    World,
    Ground,
    Controls,
    Forest,
    Printing,
}

impl Stage {
    pub fn text(self) -> &'static str {
        match self {
            Stage::ReadingMap => "Reading the map and courses",
            Stage::Terrain => "Building terrain from the contours",
            Stage::World => "Building the 3D world",
            Stage::Ground => "Baking the ground",
            Stage::Controls => "Putting out the controls",
            Stage::Forest => "Growing the forest",
            Stage::Printing => "Printing the maps",
        }
    }
}

/// The course the runner is running, in ground metres.
pub struct CourseInfo {
    /// Index into `Event::courses`.
    pub index: usize,
    pub name: String,
    /// Where the runner stands at the start.
    pub start: Point,
    /// Compass bearing from the start towards the first control, radians
    /// clockwise from north.
    pub start_bearing: f32,
    /// The finish.
    pub finish: Point,
    /// Every control with a punch unit, in running order.
    pub flags: Vec<Point>,
    /// For each entry in the course's control list: its number (1, 2, 3...)
    /// if it has a punch unit.
    pub numbers: Vec<Option<usize>>,
    /// Every flag on the event with what floats above it: the number and
    /// code of those on this course, the code alone for the rest.
    pub labels: Vec<ControlLabel>,
    /// The part of the map printed for this course, in paper mm.
    pub print_area: Rect,
}

/// Everything the game needs, loaded once per map. Picking another course
/// on the same map only replaces `course`.
pub struct Loaded {
    pub map: Map,
    /// The files it came from.
    pub map_path: PathBuf,
    pub courses_path: PathBuf,
    /// What the menus call the map, such as `puit-de-laven`.
    pub name: String,
    /// Folder and file name of the map, such as `puit-de-laven/map.ocd`,
    /// for saved runs.
    pub map_file: String,
    pub event: Event,
    pub standard: MapStandard,
    /// Ground metres per paper mm.
    pub k: f64,
    pub heights: Grid<f32>,
    pub world: World,
    pub rasters: Rasters,
    pub obstacles: Obstacles,
    /// The invisible wall round the part of the map that is drawn.
    pub edge: Edge,
    pub course: CourseInfo,
    /// Where each control of the event really stands (ground metres,
    /// indexed like `Event::controls`): flags are moved off trees and out
    /// of out-of-bounds, and the race punches them where they stand.
    pub control_positions: Vec<Point>,
    /// Trees and undergrowth, for forest (ISOM) maps. They keep clear of
    /// every control of the event, so picking another course on the same
    /// map never needs a new forest. `None` on sprint maps.
    pub forest: Option<Forest>,
    /// Grass clumps on open and rough open land, as instances; the game
    /// bakes the chunks near the camera. Every map has it.
    pub grass: Grass,
    /// The solid trunks of `forest`, for collision. Empty on sprint maps.
    pub trunks: TrunkIndex,
    /// The made-up land and trees beyond the map's edge, so the world doesn't
    /// end in a cliff.
    pub surroundings: Surroundings,
    /// Why each control was moved, for the log.
    placements: Vec<Placement>,
    /// Speed of ground nothing is drawn on.
    pub unmapped_speed: f32,
    /// The map's settings were saved (by the import screen) after this was
    /// built, so its heights are out of date and it must not be reused.
    pub stale: bool,
}

impl Loaded {
    /// Loads the map and course of `req`, reporting each step to
    /// `progress`.
    pub fn load(req: &LoadRequest, progress: &mut dyn FnMut(Stage)) -> Result<Self, String> {
        progress(Stage::ReadingMap);
        let map = contour_formats::read_map(&req.map)
            .map_err(|e| format!("can't read map {}: {e}", req.map.display()))?;
        let courses = req.courses.clone().ok_or_else(|| {
            format!(
                "no course file found next to {} (courses.ppen or courses.xml)",
                req.map.display()
            )
        })?;
        let event = contour_formats::read_event(&courses)
            .map_err(|e| format!("can't read courses {}: {e}", courses.display()))?;
        let standard = event
            .standard
            .unwrap_or_else(|| MapStandard::guess_from_scale(map.scale));
        let k = map.metres_per_mm();

        progress(Stage::Terrain);
        let settings = MapSettings::load_for(&req.map).map_err(|e| e.to_string())?;
        eprintln!("building terrain from contours...");
        let terrain = contour_terrain::build(&map, &settings.contours, None);
        let mut heights = terrain.heights;
        progress(Stage::World);
        eprintln!("building the 3D world...");
        // Stairways climb in the height grid itself, so the terrain, the
        // runner's feet and everything built on the ground agree with them.
        let world = level_and_build(&map, &mut heights, standard);

        progress(Stage::Ground);
        let table = BehaviourTable::new(&map, standard, &BTreeMap::new())
            .map_err(|e| format!("symbol settings: {e}"))?;
        let effect = |id: SymbolId| table.get(id).map(effect_of);
        // Passable walls and fences (513, 516) stop a runner on foot and can
        // be jumped. They no longer slow you down as a climb-over strip: the
        // jump is the way over.
        let sizes = Sizes::DEFAULT;
        let jump_height = |id: SymbolId| {
            let s = map.symbol(id);
            sizes.jump_height(standard, s.code, &s.kind)
        };
        let ground_effect = |id: SymbolId| {
            if jump_height(id).is_some() {
                None
            } else {
                effect(id)
            }
        };
        let collision_effect = |id: SymbolId| {
            effect(id).map(|e| match jump_height(id) {
                Some(h) => SymbolEffect {
                    blocking: true,
                    clear_height_m: h,
                    ..e
                },
                None => e,
            })
        };
        // Paths, paved areas and stairways the map draws above olive green
        // are ways through it, so they are not out of bounds.
        let passages = BedPassages::find(&map, standard);
        let unmapped = unmapped_effect(standard);
        eprintln!("baking ground rasters...");
        let rasters = bake(&map, &heights, unmapped, &ground_effect);
        let obstacles = with_event_limits(
            obstacles_with(&map, &collision_effect, &|id| passages.cutters(id).to_vec()),
            &event,
            k,
        );

        progress(Stage::Controls);
        let placements = place_controls(&event, k, &obstacles);
        let control_positions: Vec<Point> = placements.iter().map(|p| p.position).collect();
        let course = pick_course(&event, &req.course, k, &control_positions)?;

        progress(Stage::Forest);
        let forest = grow_forest(&map, &heights, standard, &control_positions);
        let trunks = index_trunks(forest.as_ref());
        let grass = grow_grass(&map, &heights, standard, &world.raised_bed_tops);
        let surroundings = grow_surroundings(&map, &req.name, &heights, standard, &rasters);
        // The folder and file name, since every test map is called map.ocd.
        let map_file = req
            .map
            .iter()
            .rev()
            .take(2)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .map(|c| c.to_string_lossy())
            .collect::<Vec<_>>()
            .join("/");
        // The runner stops at the edge of what the map draws, a metre in.
        let drawn = map.terrain_bounds();
        let drawn = Rect {
            min: drawn.min * k,
            max: drawn.max * k,
        };
        let edge = Edge::new(drawn, ground_rect(&heights), EDGE_MARGIN_M);
        let loaded = Loaded {
            map,
            map_path: req.map.clone(),
            courses_path: courses,
            name: req.name.clone(),
            map_file,
            event,
            standard,
            k,
            heights,
            world,
            rasters,
            obstacles,
            edge,
            course,
            control_positions,
            forest,
            grass,
            trunks,
            surroundings,
            placements,
            unmapped_speed: unmapped.speed,
            stale: false,
        };
        loaded.log_course();
        Ok(loaded)
    }

    /// True when `req` is for the map and course file already loaded, so
    /// only the course needs changing.
    pub fn same_files(&self, req: &LoadRequest) -> bool {
        !self.stale && self.map_path == req.map && req.courses.as_ref() == Some(&self.courses_path)
    }

    /// Switches to another course of the same file. On error nothing
    /// changes.
    pub fn choose_course(&mut self, pick: &CoursePick) -> Result<(), String> {
        self.course = pick_course(&self.event, pick, self.k, &self.control_positions)?;
        self.log_course();
        Ok(())
    }

    /// Prints the course and the flags that had to be moved.
    fn log_course(&self) {
        eprintln!(
            "course {}: {} controls",
            self.course.name,
            self.course.flags.len()
        );
        for f in course_flags(
            &self.event,
            self.course.index,
            self.k,
            &self.control_positions,
        ) {
            let name = f
                .code
                .clone()
                .unwrap_or_else(|| self.event.controls[f.control].id.to_string());
            if let Some(line) = self.placements[f.control].describe(&name) {
                eprintln!("{line}");
            }
        }
    }

    /// A fresh race on the chosen course. Its clock starts when the game
    /// says so (the zero of the start countdown), not when the runner moves.
    pub fn new_race(&self) -> Race {
        Race::new(&self.event, self.course.index, self.k)
            .expect("the course was checked when it was picked")
            .with_control_positions(&self.control_positions)
            .with_manual_start()
    }

    /// Speed factor of the ground at a position, from the baked raster.
    pub fn ground_speed(&self, p: Point) -> f32 {
        match self.rasters.speed.cell_at(p) {
            Some((x, y)) => *self.rasters.speed.get(x, y),
            None => self.unmapped_speed,
        }
    }

    /// The part of the ground the height grid covers.
    pub fn ground_bounds(&self) -> Rect {
        ground_rect(&self.heights)
    }
}

/// How far inside the drawn map the runner is stopped, in metres.
const EDGE_MARGIN_M: f64 = 1.0;

/// The part of the ground a grid covers.
fn ground_rect(g: &Grid<f32>) -> Rect {
    Rect {
        min: g.origin,
        max: g.position(g.width - 1, g.height - 1),
    }
}

/// Most terrain vertices across all chunks of the map's terrain mesh.
pub const TERRAIN_VERTICES: usize = 1_500_000;

/// Makes the land and trees beyond the map's edge, and on a sprint map a
/// town that follows the map's own streets. It joins the map's terrain mesh
/// edge to edge, so it needs the step that mesh takes.
fn grow_surroundings(
    map: &Map,
    name: &str,
    heights: &Grid<f32>,
    standard: MapStandard,
    rasters: &Rasters,
) -> Surroundings {
    eprintln!("making the land beyond the map's edge...");
    let started = std::time::Instant::now();
    let config = SurroundingsConfig::new(standard, seed_for(name, heights));
    let step = terrain_lattice_step(heights, TERRAIN_VERTICES);
    let surroundings = build_surroundings_for(map, heights, step, &config, &|p| {
        crate::natural_ground::open_colour(rasters, p)
    });
    let s = &surroundings.stats;
    eprintln!(
        "surroundings: {} ground tiles, {} vertices, {} triangles, {} trees, {:?}",
        s.tiles,
        s.vertices,
        s.triangles,
        s.trees,
        started.elapsed()
    );
    if let Some(town) = &surroundings.town {
        let t = &town.stats;
        eprintln!(
            "town beyond the edge: {} blocks, {} buildings, {} entities, {} triangles, streets {:.1} degrees, {:?}",
            t.blocks, t.buildings, t.pieces, t.triangles, t.angle_deg, t.time
        );
    }
    surroundings
}

/// How far trees stay from the middle of a control flag, in metres.
const FLAG_CLEARANCE_M: f64 = 4.0;

/// Scatters the forest of a bush map, keeping the flags clear. Sprint maps
/// have none yet: their hedges and gardens need their own numbers.
fn grow_forest(
    map: &Map,
    heights: &Grid<f32>,
    standard: MapStandard,
    flags: &[Point],
) -> Option<Forest> {
    if standard != MapStandard::Isom2017 {
        return None;
    }
    eprintln!("growing the forest...");
    let started = std::time::Instant::now();
    let config = ForestConfig::default().with_keep_clear(flags, FLAG_CLEARANCE_M);
    let forest = build_forest_with(map, heights, standard, &config);
    eprintln!(
        "forest: {} trees and bushes in {} chunks, {:?}",
        forest.total(),
        forest.chunks.len(),
        started.elapsed()
    );
    Some(forest)
}

/// Scatters grass and plants over the open land, the forest floor and the
/// tops of the raised beds.
fn grow_grass(
    map: &Map,
    heights: &Grid<f32>,
    standard: MapStandard,
    bed_tops: &contour_world::MeshData,
) -> Grass {
    let config = GrassConfig::default();
    let mut grass = build_grass(map, heights, standard, &config);
    contour_world::plant_beds(&mut grass, bed_tops, config.seed);
    eprintln!(
        "grass: {} clumps in {} chunks, {:?}",
        grass.stats.clumps, grass.stats.chunks, grass.stats.time
    );
    grass
}

/// Indexes the trunks of the forest for collision. Build it after the last
/// change to the forest: the index is a copy.
fn index_trunks(forest: Option<&Forest>) -> TrunkIndex {
    let started = std::time::Instant::now();
    let trunks = forest.map(TrunkIndex::build).unwrap_or_default();
    if !trunks.is_empty() {
        eprintln!(
            "trunks: {} indexed ({} KB), {:?}",
            trunks.len(),
            trunks.memory_bytes() / 1024,
            started.elapsed()
        );
    }
    trunks
}

/// Chooses a course: by name, by index, or the first one that can be run
/// (it needs a start and a finish).
fn pick_course(
    event: &Event,
    pick: &CoursePick,
    k: f64,
    positions: &[Point],
) -> Result<CourseInfo, String> {
    let index = match pick {
        CoursePick::Named(name) => event
            .courses
            .iter()
            .position(|c| c.name.eq_ignore_ascii_case(name))
            .ok_or_else(|| {
                let names: Vec<&str> = event.courses.iter().map(|c| c.name.as_str()).collect();
                format!(
                    "no course called {name}; the file has: {}",
                    names.join(", ")
                )
            })?,
        CoursePick::Index(i) => {
            if *i >= event.courses.len() {
                return Err(format!("the course file has no course number {}", i + 1));
            }
            *i
        }
        CoursePick::FirstRunnable => (0..event.courses.len())
            .find(|&i| Race::new(event, i, k).is_ok())
            .ok_or("none of the courses has both a start and a finish")?,
    };
    Race::new(event, index, k)
        .map_err(|e| format!("can't run course {}: {e}", event.courses[index].name))?;
    Ok(course_info(event, index, k, positions))
}

fn course_info(event: &Event, index: usize, k: f64, positions: &[Point]) -> CourseInfo {
    let course = &event.courses[index];
    let kind_of = |i: usize| event.controls[course.controls[i].control].kind;
    let pos_of = |i: usize| positions[course.controls[i].control];
    let punchable = |kind| matches!(kind, ControlKind::Normal | ControlKind::MapExchange);

    let start_i = (0..course.controls.len())
        .find(|&i| kind_of(i) == ControlKind::Start)
        .unwrap_or(0);
    let start = pos_of(start_i);
    let first = (start_i + 1..course.controls.len())
        .find(|&i| punchable(kind_of(i)) || kind_of(i) == ControlKind::Finish);
    let start_bearing = first.map_or(0.0, |i| bearing(start, pos_of(i)));
    let finish_i = (start_i + 1..course.controls.len())
        .rev()
        .find(|&i| kind_of(i) == ControlKind::Finish)
        .unwrap_or(course.controls.len() - 1);

    let list = course_flags(event, index, k, positions);
    let flags = list.iter().map(|f| f.position).collect();
    let mut numbers = vec![None; course.controls.len()];
    for f in &list {
        numbers[f.course_index] = Some(f.number);
    }

    CourseInfo {
        index,
        name: course.name.clone(),
        start,
        start_bearing,
        finish: pos_of(finish_i),
        flags,
        numbers,
        labels: control_labels(event, index, k, positions),
        print_area: print_area(event, index),
    }
}

/// The printed part of the map: the course's own, else the event's, else
/// the course controls with a margin.
pub fn print_area(event: &Event, index: usize) -> Rect {
    let course = &event.courses[index];
    let usable = |r: &Rect| !r.is_empty() && r.width() > 1.0 && r.height() > 1.0;
    if let Some(r) = course
        .print_area
        .filter(usable)
        .or(event.print_area.filter(usable))
    {
        return r;
    }
    let mut r = Rect::empty();
    for cc in &course.controls {
        r.include(event.controls[cc.control].position);
    }
    r.grown(20.0)
}

/// Compass bearing from one ground point to another, radians clockwise
/// from north.
pub fn bearing(from: Point, to: Point) -> f32 {
    let d = to - from;
    d.x.atan2(d.y) as f32
}

/// "Sprint, ISSprOM 2019" or "Forest, ISOM 2017".
pub fn standard_text(standard: MapStandard) -> &'static str {
    match standard {
        MapStandard::Isom2017 => "Forest, ISOM 2017",
        MapStandard::Issprom2019 => "Sprint, ISSprOM 2019",
    }
}

/// One map the run menu can offer, read far enough to list its courses.
pub struct MapListing {
    pub files: MapFiles,
    /// Scale denominator, such as 10000.
    pub scale: Option<f64>,
    pub standard: Option<MapStandard>,
    /// The event title from the course file.
    pub title: String,
    pub courses: Vec<CourseSummary>,
    /// Kept for drawing course previews.
    pub map: Option<Arc<Map>>,
    pub event: Option<Arc<Event>>,
    /// Why the map can't be run, if it can't.
    pub problem: Option<String>,
}

impl MapListing {
    /// Reads one map's course file, with the map itself already read (or
    /// failed). The catalog can list one map several times, once per course
    /// file, and the map is read only once for all of them.
    pub fn read(files: MapFiles, map: Result<Arc<Map>, String>) -> Self {
        let mut listing = MapListing {
            files,
            scale: None,
            standard: None,
            title: String::new(),
            courses: Vec::new(),
            map: None,
            event: None,
            problem: None,
        };
        let map = match map {
            Ok(m) => m,
            Err(e) => {
                listing.problem = Some(format!("Can't read the map: {e}"));
                return listing;
            }
        };
        listing.scale = Some(map.scale);
        listing.standard = Some(MapStandard::guess_from_scale(map.scale));
        let Some(courses) = listing.files.courses.clone() else {
            listing.problem =
                Some("No course file beside the map (courses.ppen or courses.xml).".into());
            listing.map = Some(map);
            return listing;
        };
        match contour_formats::read_event(&courses) {
            Ok(event) => {
                if let Some(s) = event.standard {
                    listing.standard = Some(s);
                }
                listing.title = event.title.clone();
                listing.courses = course_summaries(&event, map.metres_per_mm());
                if !listing.courses.iter().any(|c| c.runnable) {
                    listing.problem = Some("None of its courses has a start and a finish.".into());
                }
                listing.event = Some(Arc::new(event));
            }
            Err(e) => listing.problem = Some(format!("Can't read the courses: {e}")),
        }
        listing.map = Some(map);
        listing
    }

    /// "1:10000  Forest, ISOM 2017".
    pub fn details(&self) -> String {
        match (self.scale, self.standard) {
            (Some(scale), Some(standard)) => format!("1:{scale:.0}  {}", standard_text(standard)),
            _ => String::new(),
        }
    }

    /// Index of the first course that can be run.
    pub fn first_runnable(&self) -> Option<usize> {
        self.courses.iter().position(|c| c.runnable)
    }
}

/// Every map in `maps/` (relative to the working folder) plus `extra`
/// (the one on the command line), read far enough to list.
pub fn scan_maps(extra: &[PathBuf]) -> Vec<MapListing> {
    let mut read: HashMap<PathBuf, Result<Arc<Map>, String>> = HashMap::new();
    catalog(Path::new(MAPS_DIR), extra)
        .into_iter()
        .map(|files| {
            let map = read
                .entry(files.map.clone())
                .or_insert_with(|| {
                    contour_formats::read_map(&files.map)
                        .map(Arc::new)
                        .map_err(|e| e.to_string())
                })
                .clone();
            MapListing::read(files, map)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bearings() {
        let o = Point::new(0.0, 0.0);
        assert!(bearing(o, Point::new(0.0, 5.0)).abs() < 1e-6);
        assert!((bearing(o, Point::new(5.0, 0.0)) - std::f32::consts::FRAC_PI_2).abs() < 1e-6);
        assert!((bearing(o, Point::new(0.0, -5.0)).abs() - std::f32::consts::PI).abs() < 1e-6);
    }

    #[test]
    fn args() {
        let a = Args::parse_from(["--viewer".to_string()]).unwrap();
        assert!(a.viewer);
        assert!(a.load_request().is_none());
        let a = Args::parse_from(["m.ocd".into(), "--course".into(), "Red".into()]).unwrap();
        assert_eq!(a.course.as_deref(), Some("Red"));
        let req = a.load_request().unwrap();
        assert_eq!(req.course, CoursePick::Named("Red".into()));
        assert_eq!(req.name, "m");
        assert!(Args::parse_from(["a".into(), "b".into()]).is_err());
        assert!(
            Args::parse_from(Vec::new())
                .unwrap()
                .load_request()
                .is_none()
        );
    }
}
