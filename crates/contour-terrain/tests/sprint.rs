//! Rasters and collision on a real sprint map (your own, in `maps/local-sprint/`).

use std::path::PathBuf;
use std::time::Instant;

use contour_map::{Map, Point, SymbolId, SymbolKind};
use contour_terrain::{Grid, SymbolEffect};

fn load() -> Map {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../maps/local-sprint/map.ocd");
    contour_formats::read_map(path).unwrap()
}

const OPEN: SymbolEffect = SymbolEffect {
    speed: 0.9,
    ground: 3,
    visibility: 1.0,
    dsq: false,
    blocking: false,
    width_m: 0.0,
    clear_height_m: 0.0,
};

/// A stand-in for the real symbol table.
fn effect(map: &Map) -> impl Fn(SymbolId) -> Option<SymbolEffect> + '_ {
    move |id| {
        let e = match map.symbol(id).code.major {
            521 => SymbolEffect {
                speed: 0.0,
                blocking: true,
                ..OPEN
            },
            515 | 518 => SymbolEffect {
                blocking: true,
                dsq: true,
                width_m: 0.3,
                ..OPEN
            },
            // Passable walls and fences: stop runners on foot, not jumpers.
            513 | 516 => SymbolEffect {
                blocking: true,
                width_m: 0.3,
                clear_height_m: 0.5,
                ..OPEN
            },
            520 | 709 => SymbolEffect { dsq: true, ..OPEN },
            501 => SymbolEffect {
                speed: 1.0,
                ground: 1,
                ..OPEN
            },
            401 => SymbolEffect {
                speed: 0.95,
                ground: 2,
                ..OPEN
            },
            417 => SymbolEffect {
                blocking: true,
                width_m: 0.4,
                ..OPEN
            },
            _ => return None,
        };
        Some(e)
    }
}

/// A 1 m grid over the terrain, like the heights grid.
fn like(map: &Map) -> Grid<f32> {
    let k = map.metres_per_mm();
    let b = map.terrain_bounds();
    let (min, max) = (b.min * k, b.max * k);
    let min = min - Point::new(10.0, 10.0);
    let w = (max.x - min.x + 20.0).ceil() as usize + 1;
    let h = (max.y - min.y + 20.0).ceil() as usize + 1;
    Grid::new(min, 1.0, w, h, 0.0)
}

/// Small deterministic random numbers.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// Your own sprint map isn't in the repo (it isn't ours to share). Put it in
/// `maps/local-sprint/` to run the tests that need it; without it they skip.
fn no_sprint_map() -> bool {
    let missing = !PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../maps/local-sprint/map.ocd")
        .exists();
    if missing {
        eprintln!("skipped: needs maps/local-sprint/map.ocd");
    }
    missing
}

#[test]
fn sprint_rasters() {
    if no_sprint_map() {
        return;
    }
    let map = load();
    for code in [401, 417, 501, 515, 518, 520, 521, 709] {
        let ids: Vec<usize> = (0..map.symbols.len())
            .filter(|&i| map.symbols[i].code.major == code)
            .collect();
        let objects = map
            .objects
            .iter()
            .filter(|o| ids.contains(&(o.symbol.0 as usize)))
            .count();
        let kinds: Vec<&str> = ids
            .iter()
            .map(|&i| match map.symbols[i].kind {
                SymbolKind::Point(_) => "point",
                SymbolKind::Line(_) => "line",
                SymbolKind::Area(_) => "area",
                _ => "other",
            })
            .collect();
        println!("{code}: {kinds:?}, {objects} objects");
    }

    let like = like(&map);
    let fx = effect(&map);
    let t = Instant::now();
    let r = contour_terrain::bake(&map, &like, OPEN, &fx);
    let baked = t.elapsed();
    let t = Instant::now();
    let obs = contour_terrain::obstacles(&map, &fx);
    let collected = t.elapsed();
    println!(
        "{}x{} cells: baked in {baked:?}, obstacles in {collected:?}",
        like.width, like.height
    );
    println!(
        "{} blocking areas, {} wall pieces, {} trees, {} DSQ line pieces, {} DSQ areas",
        obs.blocking_areas().len(),
        obs.blocking_lines().len(),
        obs.blocking_points().len(),
        obs.dsq_lines().len(),
        obs.dsq_areas().len()
    );
    assert!(baked.as_secs_f64() < 5.0);
    assert_eq!(r.speed.width, like.width);
    assert_eq!(r.blocked.origin, like.origin);

    let n = r.speed.data.len();
    let count = |f: &dyn Fn(usize) -> bool| (0..n).filter(|&i| f(i)).count();
    let blocked = count(&|i| r.blocked.data[i]);
    let forbidden = count(&|i| r.forbidden.data[i]);
    let paved = count(&|i| r.ground.data[i] == 1);
    let open = count(&|i| r.ground.data[i] == 2);
    println!("of {n}: {blocked} blocked, {forbidden} forbidden, {paved} paved, {open} open land");
    assert!(blocked > n / 50 && blocked < n / 2);
    assert!(forbidden > 0 && forbidden < n / 2);
    assert!(paved > n / 20 && open > n / 50);
    assert_eq!(obs.blocking_points().len(), 86);
    assert!(!obs.blocking_areas().is_empty() && !obs.dsq_lines().is_empty());

    // The rasters and the exact shapes agree at every cell centre.
    for y in 0..r.speed.height {
        for x in 0..r.speed.width {
            let c = r.speed.position(x, y);
            if obs.in_dsq_area(c) {
                assert!(*r.forbidden.get(x, y), "DSQ at {c:?} not forbidden");
            }
            if obs.is_blocked(c, 0.0) {
                assert!(*r.blocked.get(x, y), "blocked at {c:?} not in raster");
            }
        }
    }
}

#[test]
fn sprint_random_runners_stay_out_of_walls() {
    if no_sprint_map() {
        return;
    }
    let map = load();
    let fx = effect(&map);
    let obs = contour_terrain::obstacles(&map, &fx);
    // Only the impassable walls and fences, to check nobody gets through.
    // (Out-of-bounds boundary lines are DSQ too, but you can cross them.)
    let walls = contour_terrain::obstacles(&map, &|id| {
        fx(id).filter(|e| e.blocking && e.dsq && e.width_m > 0.0)
    });
    assert!(!walls.dsq_lines().is_empty());
    let g = like(&map);
    let size = Point::new(g.width as f64, g.height as f64);
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    let radius = 0.35;
    let mut runners = 0;
    let mut stopped = 0;
    let t = Instant::now();
    while runners < 500 {
        let mut p = Point::new(
            g.origin.x + rng.next() * size.x,
            g.origin.y + rng.next() * size.y,
        );
        if obs.is_blocked(p, radius) {
            continue;
        }
        runners += 1;
        let mut heading = rng.next() * std::f64::consts::TAU;
        for _ in 0..400 {
            heading += (rng.next() - 0.5) * 0.8;
            let step = 0.2 + rng.next() * 0.8;
            let want = p + Point::new(heading.cos(), heading.sin()) * step;
            let next = obs.move_runner(p, want, radius);
            assert!(!obs.is_blocked(next, radius), "{p:?} -> {next:?}");
            assert!(
                !walls.crosses_dsq_line(p, next),
                "{p:?} -> {next:?} crossed a wall"
            );
            if next.distance(want) > 1e-9 {
                stopped += 1;
                heading += 1.5;
            }
            p = next;
        }
    }
    println!(
        "{stopped} of 200000 steps hit something, in {:?}",
        t.elapsed()
    );
    assert!(stopped > 100);
}

#[test]
fn sprint_jumpers_clear_passable_walls_but_never_impassable_ones() {
    if no_sprint_map() {
        return;
    }
    let map = load();
    let fx = effect(&map);
    let obs = contour_terrain::obstacles(&map, &fx);
    let low = contour_terrain::obstacles(&map, &|id| fx(id).filter(|e| e.clear_height_m > 0.0));
    let solid = contour_terrain::obstacles(&map, &|id| {
        fx(id).filter(|e| e.blocking && e.dsq && e.width_m > 0.0)
    });
    assert!(
        obs.low_walls().len() > 100,
        "the sprint map has many passable walls"
    );
    assert_eq!(low.low_walls().len(), obs.low_walls().len());
    assert!(!solid.dsq_lines().is_empty());
    let g = like(&map);
    let size = Point::new(g.width as f64, g.height as f64);
    let radius = 0.35;
    // Runners that start from the same places and wander the same way, once
    // on foot and once with the feet 0.6 m up (a jump's peak).
    let mut over_low_walls = [0usize; 2];
    for (case, feet) in [0.0f32, 0.6].into_iter().enumerate() {
        let mut rng = Rng(0x2545_f491_4f6c_dd1d);
        let mut runners = 0;
        while runners < 500 {
            let mut p = Point::new(
                g.origin.x + rng.next() * size.x,
                g.origin.y + rng.next() * size.y,
            );
            if obs.is_blocked(p, radius) {
                continue;
            }
            runners += 1;
            let mut heading = rng.next() * std::f64::consts::TAU;
            for _ in 0..400 {
                heading += (rng.next() - 0.5) * 0.8;
                let step = 0.2 + rng.next() * 0.8;
                let want = p + Point::new(heading.cos(), heading.sin()) * step;
                let next = obs.move_runner_at(p, want, radius, feet);
                assert!(!obs.is_blocked_at(next, radius, feet), "{p:?} -> {next:?}");
                // No height gets through a solid wall, fence or building.
                assert!(!solid.crosses_dsq_line(p, next), "{p:?} -> {next:?}");
                if low.is_blocked(next, radius) {
                    over_low_walls[case] += 1;
                }
                if next.distance(want) > 1e-9 {
                    heading += 1.5;
                }
                p = next;
            }
        }
    }
    println!(
        "steps over passable walls: on foot {}, jumping {}",
        over_low_walls[0], over_low_walls[1]
    );
    assert_eq!(
        over_low_walls[0], 0,
        "on foot nobody gets onto a passable wall"
    );
    assert!(over_low_walls[1] > 20, "jumpers do");
}

/// The solved heights show the owner's top mark as a top, and can be drawn.
#[test]
fn solved_heights_have_the_marked_top_and_draw() {
    if no_sprint_map() {
        return;
    }
    use contour_terrain::{ExtremaOptions, MapSettings, MarkKind, ShadeOptions};
    let map = load();
    let settings = MapSettings::load_for(
        &PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../maps/local-sprint/map.ocd"),
    )
    .unwrap();
    let terrain = contour_terrain::build(&map, &settings.contours, None);
    let found = contour_terrain::find_extrema(
        &terrain.heights,
        &ExtremaOptions::for_interval(settings.contours.interval),
    );
    let mark = &settings.contours.marks[0];
    let k = map.metres_per_mm();
    let at = Point::new(mark.x * k, mark.y * k);
    let near = found
        .iter()
        .filter(|e| e.kind == MarkKind::Top)
        .map(|e| e.position.distance(at))
        .fold(f64::INFINITY, f64::min);
    eprintln!(
        "{} extrema; nearest top to the mark: {near:.1} m",
        found.len()
    );
    assert!(near < 60.0, "{found:?}");
    let mut shaded =
        contour_terrain::shade(&terrain.heights, &ShadeOptions::fit(&terrain.heights, 1024));
    shaded.draw_contours(&terrain.lines, &terrain.line_heights);
    assert!(shaded.pixmap.width() > 10);
}
