//! Set `CONTOUR_SHOTS=<dir>` to save a gallery of views for comparing
//! textures, then quit. After loading, the runner is moved through a fixed
//! list of poses (the start, each kind of ground, the feet, a boulder, a
//! trunk, the forest), each found nearest the course start, and every view
//! is saved as `<dir>/<map>-<pose>.png`. A pose the map has nothing for is
//! skipped with a line on stdout. The HUD, held map, arms and body are
//! hidden, except in the last poses (`runner-*`), which show the runner's
//! own body: looking down standing, running and sprinting (the stride held
//! still), and with the map up.

use std::collections::HashMap;
use std::path::PathBuf;

use bevy::prelude::*;
use bevy::render::view::screenshot::{Screenshot, save_to_disk};
use bevy::window::{CursorGrabMode, CursorOptions, PrimaryWindow};
use contour_map::Point;
use contour_terrain::Grid;
use contour_world::gait::{Gait, Motion};
use contour_world::{ForestKind, Instance, Layer, MeshData, layer_grid};

use crate::runner::{Hands, Player, WorldCamera};
use crate::runner_body::{BodyState, RunnerBody};
use crate::sim::EYE_HEIGHT;
use crate::{Game, Screen};

/// Frames each pose is held before its shot, so the detailed forest chunks
/// and grass near the camera have baked.
const SETTLE_FRAMES: u32 = 150;
/// Frames after the shot before moving on, so the shot is of this pose.
const AFTER_FRAMES: u32 = 10;
/// Ground of one layer needed all round a spot to stand on it, in metres.
const PATCH_M: f64 = 4.0;
/// The same for paths, which are seldom more than a few metres wide.
const PATH_PATCH_M: f64 = 1.0;
/// Trees no shorter than this count as tall, in metres.
const TALL_M: f32 = 8.0;

/// One view: where the runner stands and looks.
#[derive(Clone, Debug)]
struct Pose {
    name: &'static str,
    pos: Point,
    /// Radians clockwise from north.
    heading: f32,
    /// Radians, down is negative.
    pitch: f32,
}

#[derive(Resource)]
pub struct Gallery {
    dir: Option<PathBuf>,
    poses: Option<Vec<Pose>>,
    index: usize,
    frames: u32,
    /// Frame times (seconds) over the last frames of the pose: sum, longest, count.
    ft: (f32, f32, u32),
}

impl Gallery {
    pub fn from_env() -> Self {
        Gallery {
            dir: std::env::var_os("CONTOUR_SHOTS").map(PathBuf::from),
            poses: None,
            index: 0,
            frames: 0,
            ft: (0.0, 0.0, 0),
        }
    }
}

/// Moves the runner through the poses and saves a shot of each. Runs
/// before the game's own input, so the camera follows the pose this frame.
#[allow(clippy::too_many_arguments)] // Bevy systems take their data as parameters.
pub fn gallery(
    mut commands: Commands,
    screen: Option<Res<State<Screen>>>,
    game: Option<Res<Game>>,
    player: Option<ResMut<Player>>,
    mut gallery: ResMut<Gallery>,
    real: Res<Time<Real>>,
    mut cursor: Query<&mut CursorOptions, With<PrimaryWindow>>,
    mut cameras: Query<&mut Camera, Without<WorldCamera>>,
    mut body: Query<&mut Visibility, With<RunnerBody>>,
    mut exit: MessageWriter<AppExit>,
) {
    let Some(dir) = gallery.dir.clone() else {
        return;
    };
    if screen.is_none_or(|s| *s.get() != Screen::Running) {
        return;
    }
    let (Some(game), Some(mut player)) = (game, player) else {
        return;
    };
    if gallery.poses.is_none() {
        if let Err(e) = std::fs::create_dir_all(&dir) {
            eprintln!("shots: can't make {}: {e}", dir.display());
            exit.write(AppExit::error());
            return;
        }
        gallery.poses = Some(find_poses(&game, &player.0));
    }
    // Keep the mouse free, so nothing turns the runner or pauses the run.
    for mut c in &mut cursor {
        c.grab_mode = CursorGrabMode::None;
        c.visible = true;
    }
    let poses = gallery.poses.as_deref().unwrap_or_default();
    let Some(pose) = poses.get(gallery.index).cloned() else {
        exit.write(AppExit::Success);
        return;
    };
    // The held map, arms, compass and HUD are drawn by the second camera;
    // they and the body only show in the runner poses.
    let runner = runner_view(pose.name).is_some();
    for mut camera in &mut cameras {
        camera.is_active = runner;
    }
    for mut v in &mut body {
        *v = if runner {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
    }
    let runner = &mut player.0;
    runner.pos = pose.pos;
    runner.heading = pose.heading;
    runner.pitch = pose.pitch;
    runner.velocity = Point::default();
    runner.air = default();

    gallery.frames += 1;
    // Frame times once the pose has settled (the screen shot's own frame
    // excluded), to compare views for cost.
    if gallery.frames > SETTLE_FRAMES / 2 && gallery.frames < SETTLE_FRAMES {
        let dt = real.delta_secs();
        gallery.ft = (gallery.ft.0 + dt, gallery.ft.1.max(dt), gallery.ft.2 + 1);
    }
    if gallery.frames == SETTLE_FRAMES {
        let (sum, worst, n) = std::mem::take(&mut gallery.ft);
        println!(
            "shots: {} frame time mean {:.1} ms, worst {:.1} ms",
            pose.name,
            1000.0 * sum / n.max(1) as f32,
            1000.0 * worst
        );
        let path = dir.join(format!("{}-{}.png", game.name, pose.name));
        println!("shots: {}", path.display());
        commands
            .spawn(Screenshot::primary_window())
            .observe(save_to_disk(path));
    }
    if gallery.frames >= SETTLE_FRAMES + AFTER_FRAMES {
        gallery.frames = 0;
        gallery.index += 1;
    }
}

/// Every pose the map has, in gallery order.
fn find_poses(game: &Game, start: &crate::sim::Runner) -> Vec<Pose> {
    let from = start.pos;
    let layers = layer_grid(&game.rasters.ground, &game.rasters.speed);
    let tall = tall_trees(game);
    let mut poses = vec![Pose {
        name: "start",
        pos: from,
        heading: start.heading,
        pitch: start.pitch,
    }];
    let mut push = |name: &'static str, pose: Option<Pose>| match pose {
        Some(p) => poses.push(Pose { name, ..p }),
        None => println!("shots: skipping {name}, none on this map"),
    };
    let down = -35f32.to_radians();
    for (name, layer) in [
        ("path", Layer::Path),
        ("forest-floor", Layer::ForestFloor),
        ("grass", Layer::Grass),
        ("rough-grass", Layer::RoughGrass),
        ("rock", Layer::Rock),
        ("sand", Layer::Sand),
        ("paving", Layer::Paving),
        ("marsh", Layer::Marsh),
        ("undergrowth", Layer::Undergrowth),
    ] {
        push(
            name,
            ground_pose(game, &layers, layer, from, down, |_| true),
        );
    }
    push(
        "feet",
        ground_pose(
            game,
            &layers,
            Layer::ForestFloor,
            from,
            -70f32.to_radians(),
            |_| true,
        ),
    );
    push(
        "boulder",
        look_at(game, &game.world.boulders, from, 3.0, 0.4),
    );
    push("trunk", look_at(game, &tall, from, 2.5, 0.0));
    // The crown of a tall broadleaf and of a tall conifer, from 6 m, looking
    // up about 20 degrees.
    for (name, kind) in [
        ("crown", ForestKind::Broadleaf),
        ("conifer", ForestKind::Conifer),
    ] {
        let trees = tall_of(game, kind);
        let up = 20f32.to_radians();
        push(
            name,
            look_at(game, &trees, from, 6.0, 0.0).map(|p| Pose { pitch: up, ..p }),
        );
    }
    // Sprint maps: a building wall from 6 m, a raised bed's wall from 3 m, a
    // picnic table.
    let w = &game.world;
    let wall = w.building_walls.iter().max_by_key(|m| m.vertex_count());
    push(
        "building",
        wall.and_then(|m| face_pose(game, m, from, 6.0, 0.1)),
    );
    push(
        "raised-bed",
        face_pose(game, &w.raised_bed_sides, from, 3.0, -0.35),
    );
    push(
        "picnic-table",
        look_at(game, &w.picnic_tables, from, 2.0, 0.4),
    );
    // Plants: the chunks that hold more than most, to see the thicker
    // undergrowth (the greens), from the middle of the chunk.
    for (name, share) in [
        ("plants-medium", 0.55),
        ("plants-thick", 0.8),
        ("plants-thickest", 0.97),
    ] {
        push(name, plants_pose(game, share));
    }
    // Forest: forest floor with at least a few tall trees close round.
    let buckets = tree_buckets(&tall);
    push(
        "forest",
        ground_pose(game, &layers, Layer::ForestFloor, from, 0.0, |p| {
            trees_near(&buckets, p, 12.0) >= 6
        }),
    );
    // The runner's own body, on forest floor near the start (or at the
    // start): looking down standing, looking down running, and the map up.
    let spot =
        ground_pose(game, &layers, Layer::ForestFloor, from, 0.0, |_| true).unwrap_or(Pose {
            name: "",
            pos: from,
            heading: start.heading,
            pitch: 0.0,
        });
    for (name, pitch_deg) in [
        ("runner-stand", -60.0f32),
        ("runner-run", -50.0),
        ("runner-run-down", -75.0),
        ("runner-sprint", -55.0),
        ("runner-map-up", -20.0),
    ] {
        poses.push(Pose {
            name,
            pitch: pitch_deg.to_radians(),
            ..spot.clone()
        });
    }
    poses
}

/// What the runner's body does in a gallery pose: its speed (m/s) and
/// whether the map is up. `None` for the poses that hide the body.
fn runner_view(name: &str) -> Option<(f32, bool)> {
    match name {
        "runner-stand" => Some((0.0, false)),
        "runner-run" | "runner-run-down" => Some((4.5, false)),
        "runner-sprint" => Some((7.0, false)),
        "runner-map-up" => Some((0.0, true)),
        _ => None,
    }
}

/// A stride wound on at `speed` for `seconds`, as if running.
fn wound_gait(speed: f32, seconds: f32) -> Gait {
    let mut g = Gait::new();
    let dt = 1.0 / 120.0;
    for _ in 0..(seconds / dt) as usize {
        g.update(Motion {
            moved_m: speed * dt,
            velocity: [speed, 0.0],
            airborne: false,
            dt,
        });
    }
    g
}

/// In the runner poses, holds the body in its stride and the map up or
/// down. Runs after the game's input, which would lower the map.
pub fn runner_pose(
    gallery: Res<Gallery>,
    hands: Option<ResMut<Hands>>,
    body: Option<ResMut<BodyState>>,
) {
    if gallery.dir.is_none() {
        return;
    }
    let (Some(mut hands), Some(mut body)) = (hands, body) else {
        return;
    };
    let view = gallery
        .poses
        .as_deref()
        .and_then(|p| p.get(gallery.index))
        .and_then(|p| runner_view(p.name));
    match view {
        Some((speed, map_up)) => {
            hands.reading_map = map_up;
            if body
                .posed
                .as_ref()
                .is_none_or(|g| (g.speed() - speed).abs() > 0.5)
            {
                body.posed = Some(wound_gait(speed, 0.9));
            }
        }
        None => body.posed = None,
    }
}

/// The middle of a chunk of grass and plants with `share` (0 to 1) of the
/// chunks having fewer plants than it, looking along a heading at the ground.
fn plants_pose(game: &Game, share: f32) -> Option<Pose> {
    let grass = &game.grass;
    let step = (grass.chunks.len() / 500).max(1);
    let mut sample: Vec<(usize, i32, i32)> = grass
        .chunks
        .iter()
        .step_by(step)
        .filter_map(|c| {
            let chunk = grass.chunk(c.x, c.y, &game.heights)?;
            Some((chunk.clumps.len(), c.x, c.y))
        })
        .collect();
    sample.sort_unstable();
    let &(_, x, y) = sample.get(((sample.len() as f32 - 1.0) * share) as usize)?;
    let m = grass.chunk_m;
    Some(Pose {
        name: "",
        pos: Point::new((f64::from(x) + 0.5) * m, (f64::from(y) + 0.5) * m),
        heading: 0.6,
        pitch: -18f32.to_radians(),
    })
}

/// The tall trees of the map, from its forest and its single trees.
fn tall_trees(game: &Game) -> Vec<Instance> {
    let mut trees: Vec<Instance> = game
        .world
        .trees
        .iter()
        .filter(|t| t.scale >= TALL_M)
        .copied()
        .collect();
    if let Some(forest) = &game.forest {
        for chunk in &forest.chunks {
            for kind in [ForestKind::Conifer, ForestKind::Broadleaf] {
                trees.extend(chunk.get(kind).iter().filter(|t| t.scale >= TALL_M));
            }
        }
    }
    trees
}

/// The tall (14 m and up) forest trees of one kind.
fn tall_of(game: &Game, kind: ForestKind) -> Vec<Instance> {
    let Some(forest) = &game.forest else {
        return Vec::new();
    };
    forest
        .chunks
        .iter()
        .flat_map(|c| c.get(kind).iter())
        .filter(|t| t.scale >= 14.0)
        .copied()
        .collect()
}

/// The ground position of an instance.
fn ground_of(i: &Instance) -> Point {
    Point::new(f64::from(i.position[0]), -f64::from(i.position[2]))
}

/// The bearing from `a` to `b`, radians clockwise from north.
fn bearing(a: Point, b: Point) -> f32 {
    (b.x - a.x).atan2(b.y - a.y) as f32
}

const BUCKET_M: f64 = 10.0;

fn tree_buckets(trees: &[Instance]) -> HashMap<(i32, i32), Vec<Point>> {
    let mut buckets: HashMap<(i32, i32), Vec<Point>> = HashMap::new();
    for t in trees {
        let p = ground_of(t);
        let key = (
            (p.x / BUCKET_M).floor() as i32,
            (p.y / BUCKET_M).floor() as i32,
        );
        buckets.entry(key).or_default().push(p);
    }
    buckets
}

fn trees_near(buckets: &HashMap<(i32, i32), Vec<Point>>, p: Point, r: f64) -> usize {
    let (bx, by) = (
        (p.x / BUCKET_M).floor() as i32,
        (p.y / BUCKET_M).floor() as i32,
    );
    let reach = (r / BUCKET_M).ceil() as i32;
    let mut n = 0;
    for y in by - reach..=by + reach {
        for x in bx - reach..=bx + reach {
            if let Some(v) = buckets.get(&(x, y)) {
                n += v
                    .iter()
                    .filter(|t| (t.x - p.x).hypot(t.y - p.y) < r)
                    .count();
            }
        }
    }
    n
}

/// Standing on the cell of `layer` nearest `from` that has [`PATCH_M`]
/// ([`PATH_PATCH_M`] for paths) of the same layer all round (and nothing
/// blocking or out of bounds), and passes `extra`, looking the way the
/// layer runs furthest, pitched by `pitch`.
fn ground_pose(
    game: &Game,
    layers: &Grid<u8>,
    layer: Layer,
    from: Point,
    pitch: f32,
    extra: impl Fn(Point) -> bool,
) -> Option<Pose> {
    let want = layer as u8;
    let patch = if layer == Layer::Path {
        PATH_PATCH_M
    } else {
        PATCH_M
    };
    let r = (patch / layers.cell).ceil() as i64;
    let (w, h) = (layers.width as i64, layers.height as i64);
    let (cx, cy) = layers.cell_coords(from);
    let (cx, cy) = (cx.round() as i64, cy.round() as i64);
    let fits = |x: i64, y: i64| -> bool {
        if x - r < 0 || y - r < 0 || x + r >= w || y + r >= h {
            return false;
        }
        for dy in -r..=r {
            for dx in -r..=r {
                if dx * dx + dy * dy > r * r {
                    continue;
                }
                let (ux, uy) = ((x + dx) as usize, (y + dy) as usize);
                // Not in a building, a raised bed or out of bounds.
                if *layers.get(ux, uy) != want
                    || *game.rasters.blocked.get(ux, uy)
                    || *game.rasters.forbidden.get(ux, uy)
                {
                    return false;
                }
            }
        }
        let p = layers.position(x as usize, y as usize);
        !game.trunks.is_blocked(p, 0.8) && extra(p)
    };
    // Rings of cells outwards from the start; the first ring with a fit
    // holds (about) the nearest one.
    let reach = w.max(h);
    for ring in 0..reach {
        let mut best: Option<(i64, i64, i64)> = None;
        for y in cy - ring..=cy + ring {
            for x in cx - ring..=cx + ring {
                let edge = (x - cx).abs() == ring || (y - cy).abs() == ring;
                if !edge {
                    continue;
                }
                let d = (x - cx).pow(2) + (y - cy).pow(2);
                if best.is_none_or(|b| d < b.2) && fits(x, y) {
                    best = Some((x, y, d));
                }
            }
        }
        if let Some((x, y, _)) = best {
            let pos = layers.position(x as usize, y as usize);
            return Some(Pose {
                name: "",
                pos,
                heading: longest_run(layers, want, pos),
                pitch,
            });
        }
    }
    None
}

/// Of sixteen bearings, the one along which `want` goes on furthest from
/// `pos` (up to 30 m), so the view shows as much of the layer as it can.
fn longest_run(layers: &Grid<u8>, want: u8, pos: Point) -> f32 {
    let mut best = (0, 0.0f32);
    for i in 0..16 {
        let b = i as f32 * std::f32::consts::TAU / 16.0;
        let (sx, sy) = (f64::from(b.sin()), f64::from(b.cos()));
        let run = (1..=30)
            .take_while(|&m| {
                let p = Point::new(pos.x + sx * f64::from(m), pos.y + sy * f64::from(m));
                layers
                    .cell_at(p)
                    .is_some_and(|(x, y)| *layers.get(x, y) == want)
            })
            .count();
        if run > best.0 {
            best = (run, b);
        }
    }
    best.1
}

/// Standing `gap` metres out from the vertical face nearest `from` in
/// `mesh`, looking at it (`down` radians of pitch, 0 level).
fn face_pose(game: &Game, mesh: &MeshData, from: Point, gap: f64, down: f32) -> Option<Pose> {
    let at = |i: usize| {
        Point::new(
            f64::from(mesh.positions[i][0]),
            -f64::from(mesh.positions[i][2]),
        )
    };
    let dist = |i: usize| (at(i).x - from.x).hypot(at(i).y - from.y);
    let i = (0..mesh.positions.len())
        .filter(|&i| mesh.normals[i][1].abs() < 0.1 && mesh.positions[i][1] > 0.5)
        .min_by(|&a, &b| dist(a).total_cmp(&dist(b)))?;
    let (face, n) = (at(i), mesh.normals[i]);
    let pos = Point::new(
        face.x + f64::from(n[0]) * gap,
        face.y - f64::from(n[2]) * gap,
    );
    let (x, y) = game.rasters.blocked.cell_at(pos)?;
    if *game.rasters.blocked.get(x, y) {
        return None;
    }
    Some(Pose {
        name: "",
        pos,
        heading: bearing(pos, face),
        pitch: down,
    })
}

/// Standing `gap` metres (plus half its size, for a boulder) from the
/// instance nearest `from`, on the side towards `from`, looking at it
/// `aim` of its size above its base (`aim` 0 aims at 1.5 m, for a trunk).
fn look_at(game: &Game, things: &[Instance], from: Point, gap: f64, aim: f32) -> Option<Pose> {
    let target = things.iter().min_by(|a, b| {
        let da = (ground_of(a).x - from.x).hypot(ground_of(a).y - from.y);
        let db = (ground_of(b).x - from.x).hypot(ground_of(b).y - from.y);
        da.total_cmp(&db)
    })?;
    let at = ground_of(target);
    let away = if aim > 0.0 {
        gap + f64::from(target.scale) / 2.0
    } else {
        gap
    };
    let towards = bearing(at, from);
    // Try the side towards the start first, then round, for a clear spot.
    let pos = (0..8)
        .map(|i| {
            let b = towards + i as f32 * std::f32::consts::TAU / 8.0;
            Point::new(
                at.x + f64::from(b.sin()) * away,
                at.y + f64::from(b.cos()) * away,
            )
        })
        .find(|p| {
            !game.trunks.is_blocked(*p, 0.5)
                && game
                    .rasters
                    .blocked
                    .cell_at(*p)
                    .is_some_and(|(x, y)| !*game.rasters.blocked.get(x, y))
        })?;
    let eye = game.heights.sample(pos) + EYE_HEIGHT;
    let aim_y = if aim > 0.0 {
        target.position[1] + target.scale * aim
    } else {
        target.position[1] + 1.5
    };
    Some(Pose {
        name: "",
        pos,
        heading: bearing(pos, at),
        pitch: (aim_y - eye).atan2(away as f32),
    })
}
