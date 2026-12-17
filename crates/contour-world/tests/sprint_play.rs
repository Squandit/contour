//! How the sprint test map plays: its stairways can be seen and are climbed at a
//! fixed speed, and the runnable ground between buildings is as fast as the
//! map says.

use std::collections::BTreeMap;
use std::path::PathBuf;

use contour_map::{Geometry, Map, MapStandard, Point, Rect, SymbolId, SymbolKind};
use contour_rules::{
    BehaviourTable, Effort, RunnerProfile, effect_of, slope_factor, speed_m_s, stairs_speed_m_s,
    unmapped_effect,
};
use contour_terrain::{Grid, MapSettings, SymbolEffect, bake, obstacles_with};
use contour_world::{
    BedPassages, Feature, Sizes, find_stairways, level_and_build, stairs_mesh_on, terrain_mesh,
};

const STANDARD: MapStandard = MapStandard::Issprom2019;

fn sprint() -> (Map, Grid<f32>) {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../maps/local-sprint/map.ocd");
    let map = contour_formats::read_map(&path).unwrap();
    let settings = MapSettings::load_for(&path).unwrap();
    let terrain = contour_terrain::build(&map, &settings.contours, None);
    (map, terrain.heights)
}

fn whole_grid(g: &Grid<f32>) -> Rect {
    let half = g.cell / 2.0;
    let far = g.position(g.width - 1, g.height - 1);
    Rect {
        min: Point::new(g.origin.x - half, g.origin.y - half),
        max: Point::new(far.x + half, far.y + half),
    }
}

/// Every stairway the map draws has steps you can see in the world: none
/// is dropped, none is buried in the ground or hidden inside a building,
/// and each tread stands clear of the ground with some riser showing.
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
fn every_stairway_has_steps_you_can_see() {
    if no_sprint_map() {
        return;
    }
    let (map, raw) = sprint();
    let sizes = Sizes::DEFAULT;

    // The 532 objects on the map: eight widths, all drawn as lines.
    let drawn: Vec<usize> = map
        .objects
        .iter()
        .enumerate()
        .filter(|(_, o)| {
            let s = map.symbol(o.symbol);
            !s.hidden && sizes.classify(STANDARD, s.code, &s.kind) == Some(Feature::Stairs)
        })
        .map(|(i, _)| i)
        .collect();
    let minors: std::collections::BTreeSet<u32> = drawn
        .iter()
        .map(|&i| map.symbol(map.objects[i].symbol).code.minor)
        .collect();
    assert_eq!(minors.len(), 8, "532.0 to 532.7: {minors:?}");
    assert_eq!(drawn.len(), 35);
    for &i in &drawn {
        let o = &map.objects[i];
        assert!(matches!(map.symbol(o.symbol).kind, SymbolKind::Line(_)));
        assert!(matches!(o.geometry, Geometry::Path(_)));
    }

    let stairs = find_stairways(&map, &raw, STANDARD, &sizes);
    for &i in &drawn {
        assert!(
            stairs.iter().any(|s| s.object == i),
            "532 object {i} has no flight"
        );
    }

    let mut heights = raw.clone();
    let world = level_and_build(&map, &mut heights, STANDARD);
    assert_eq!(world.flights, stairs);
    let terrain = terrain_mesh(&heights, whole_grid(&heights), 1_500_000);
    let (mut worst_tread, mut worst_riser) = (f64::MAX, f64::MAX);
    for (n, st) in stairs.iter().enumerate() {
        let own = stairs_mesh_on(std::slice::from_ref(st), &sizes, &heights);
        assert!(!own.is_empty(), "object {} has no steps", st.object);
        let steps = st.steps(f64::from(sizes.stair_riser));
        let tread = st.run() / steps as f64;
        assert!(steps >= 3, "object {}: {steps} steps", st.object);
        let at = |s: f64| st.bottom.lerp(st.top, s / st.run());
        for i in 0..steps {
            let mid = at((i as f64 + 0.5) * tread);
            let top = own.top_at(mid).expect("tread");
            let ground = terrain.top_at(mid).expect("terrain");
            worst_tread = worst_tread.min(top - ground);
            assert!(
                top - ground >= 0.02,
                "object {} (flight {n}) tread {i} of {steps} is {:.3} m above the ground",
                st.object,
                top - ground
            );
            // Nothing built over the tread hides it.
            for (name, mesh) in [
                ("building", &world.buildings),
                ("wall", &world.walls),
                ("fence", &world.fences),
                ("raised bed", &world.raised_beds),
            ] {
                if let Some(h) = mesh.top_at(mid) {
                    assert!(h <= top + 0.01, "object {} is under a {name}", st.object);
                }
            }
            // And some of the riser in front of it shows.
            let front = terrain.top_at(at(i as f64 * tread - 0.03)).expect("front");
            let riser = own.top_at(at(i as f64 * tread + 0.03)).expect("riser") - front;
            worst_riser = worst_riser.min(riser);
            assert!(
                riser >= 0.07,
                "object {} riser {i} of {steps} shows {riser:.3} m",
                st.object
            );
        }
        // The runner is on the flight in its middle, and not far away.
        assert!(world.on_stairs(at(st.run() / 2.0), 0.0));
    }
    println!(
        "{} flights: least tread above ground {worst_tread:.3} m, least riser showing {worst_riser:.3} m",
        stairs.len()
    );
}

/// Running up a levelled flight takes 0.75 of flat pace, and down 0.85,
/// whatever the ramp's gradient; the slope curve alone crawls.
#[test]
fn stairs_are_climbed_at_a_fixed_speed() {
    if no_sprint_map() {
        return;
    }
    let (map, raw) = sprint();
    let mut heights = raw.clone();
    let world = level_and_build(&map, &mut heights, STANDARD);
    let profile = RunnerProfile::default();
    let flat = profile.flat_speed_m_s();
    let mut steepest = 0.0f32;
    for st in &world.flights {
        steepest = steepest.max((st.rise() / st.run()) as f32);
        // As the game measures it: height 2 m ahead over the 2 m.
        for (from, to, factor) in [(st.bottom, st.top, 0.75), (st.top, st.bottom, 0.85)] {
            let dir = (to - from) * (1.0 / from.distance(to));
            let mid = from.lerp(to, 0.5);
            let ahead = mid + dir * 2.0;
            let gradient = (heights.sample(ahead) - heights.sample(mid)) / 2.0;
            assert!(world.on_stairs(mid, 0.3));
            let now = stairs_speed_m_s(&profile, gradient, Effort::Run);
            assert!(
                (now - flat * factor).abs() < 1e-3,
                "object {}: {now} m/s at gradient {gradient}",
                st.object
            );
        }
        // Up the whole ramp, stairs take 0.75 of flat pace; the slope curve
        // would have given less on all but the gentlest.
        let g = (st.rise() / st.run()) as f32;
        let old = speed_m_s(&profile, 0.75, g, Effort::Run) / flat;
        assert!(old <= 0.75 + 1e-3);
    }
    println!(
        "steepest ramp {:.0}%: the slope curve alone gives {:.2} of flat pace, stairs give 0.75",
        steepest * 100.0,
        0.75 * slope_factor(steepest)
    );
    // The short flights are steep enough for the slope curve to bite,
    // even with the owner's gentler uphill (0.72 of flat at 57%).
    assert!(steepest > 0.4 && slope_factor(steepest) < 0.8);
}

/// The ground rasters the way the game bakes them (`Loaded::load`).
struct Ground {
    map: Map,
    heights: Grid<f32>,
    table: BehaviourTable,
}

impl Ground {
    fn new() -> Self {
        let (map, mut heights) = sprint();
        level_and_build(&map, &mut heights, STANDARD);
        let table = BehaviourTable::new(&map, STANDARD, &BTreeMap::new()).unwrap();
        Ground {
            map,
            heights,
            table,
        }
    }

    fn effect(&self, id: SymbolId) -> Option<SymbolEffect> {
        self.table.get(id).map(effect_of)
    }

    fn jump(&self, id: SymbolId) -> Option<f32> {
        let s = self.map.symbol(id);
        Sizes::DEFAULT.jump_height(STANDARD, s.code, &s.kind)
    }

    /// Passable walls and fences are jumped, not painted.
    fn ground_effect(&self, id: SymbolId) -> Option<SymbolEffect> {
        if self.jump(id).is_some() {
            None
        } else {
            self.effect(id)
        }
    }
}

/// Runnable ground reads the speed of the ground under the runner's feet:
/// beside a building, a wall or a fence, and in the narrow passages between
/// buildings, the baked speed is what the map's walkable symbols say. Only
/// blocking symbols used to stamp zero speed there, which the game then
/// raised to its minimum, so those corridors were crawled through.
#[test]
fn passages_between_buildings_read_the_speed_underfoot() {
    if no_sprint_map() {
        return;
    }
    let g = Ground::new();
    let unmapped = unmapped_effect(STANDARD);
    let game = bake(&g.map, &g.heights, unmapped, &|id| g.ground_effect(id));
    // The same map with every blocking symbol left out: what is walkable.
    let feet = bake(&g.map, &g.heights, unmapped, &|id| {
        g.ground_effect(id).filter(|e| !e.blocking)
    });
    let collide = |id: SymbolId| {
        g.effect(id).map(|e| match g.jump(id) {
            Some(h) => SymbolEffect {
                blocking: true,
                clear_height_m: h,
                ..e
            },
            None => e,
        })
    };
    let passages = BedPassages::find(&g.map, STANDARD);
    let obstacles = obstacles_with(&g.map, &collide, &|id| passages.cutters(id).to_vec());
    let at = |r: &contour_terrain::Rasters, p: Point| {
        r.speed
            .cell_at(p)
            .map_or(unmapped.speed, |(x, y)| *r.speed.get(x, y))
    };

    // Every spot a runner can stand reads what is walkable under it.
    let (lo, hi) = (
        g.heights.position(0, 0),
        g.heights
            .position(g.heights.width - 1, g.heights.height - 1),
    );
    let (mut free, mut wrong, mut zero) = (0usize, 0usize, 0usize);
    let mut y = lo.y;
    while y <= hi.y {
        let mut x = lo.x;
        while x <= hi.x {
            let p = Point::new(x, y);
            if !obstacles.is_blocked(p, 0.3) {
                free += 1;
                let (read, real) = (at(&game, p), at(&feet, p));
                if read < real * 0.6 {
                    wrong += 1;
                }
                if read <= 0.0 {
                    zero += 1;
                }
            }
            x += 0.5;
        }
        y += 0.5;
    }
    println!("{free} free spots, {wrong} read under 60% of the ground, {zero} read zero");
    assert!(free > 500_000);
    assert_eq!(wrong, 0);
    assert_eq!(zero, 0);

    // Midway between two buildings under 5 m apart, the runner is on the
    // paving, grass or rough ground the map draws there.
    let k = g.map.metres_per_mm();
    let buildings: Vec<Vec<Vec<Point>>> = g
        .map
        .objects
        .iter()
        .filter(|o| {
            let s = g.map.symbol(o.symbol);
            s.code.major == 521 && matches!(s.kind, SymbolKind::Area(_)) && !s.hidden
        })
        .filter_map(|o| match &o.geometry {
            Geometry::Path(p) => Some(
                p.subpaths
                    .iter()
                    .map(|sp| sp.flatten(0.1 / k).into_iter().map(|q| q * k).collect())
                    .collect(),
            ),
            _ => None,
        })
        .collect();
    let outline = |rings: &[Vec<Point>], p: Point| {
        rings
            .iter()
            .flat_map(|r| r.iter().zip(r.iter().cycle().skip(1)))
            .map(|(&a, &b)| segment_distance(p, a, b))
            .fold(f64::INFINITY, f64::min)
    };
    let boxes: Vec<Rect> = buildings
        .iter()
        .map(|rings| {
            let mut r = Rect::empty();
            rings.iter().flatten().for_each(|&p| r.include(p));
            r.grown(2.5)
        })
        .collect();
    let (mut midway, mut slow) = (0usize, 0usize);
    let mut lowest = f32::MAX;
    for (i, rings) in buildings.iter().enumerate() {
        let b = boxes[i];
        let mut y = b.min.y;
        while y <= b.max.y {
            let mut x = b.min.x;
            while x <= b.max.x {
                let p = Point::new(x, y);
                x += 0.25;
                if obstacles.is_blocked(p, 0.3) {
                    continue;
                }
                let own = outline(rings, p);
                if own > 2.5 {
                    continue;
                }
                let other = (i + 1..buildings.len())
                    .filter(|&j| boxes[j].contains(p))
                    .map(|j| outline(&buildings[j], p))
                    .fold(f64::INFINITY, f64::min);
                if !(own + other < 5.0 && (own - other).abs() < 0.3) {
                    continue;
                }
                midway += 1;
                let read = at(&game, p);
                lowest = lowest.min(read);
                if read < 0.6 {
                    slow += 1;
                }
            }
            y += 0.25;
        }
    }
    println!("{midway} spots midway between buildings, lowest {lowest:.2}, {slow} under 0.6");
    assert!(midway > 1000, "{midway}");
    assert_eq!(slow, 0);
    // The slowest ground the map draws in these gaps is rough open land.
    assert!(lowest > 0.6);
}

fn segment_distance(p: Point, a: Point, b: Point) -> f64 {
    let ab = b - a;
    let len2 = ab.x * ab.x + ab.y * ab.y;
    let t = if len2 > 0.0 {
        (((p.x - a.x) * ab.x + (p.y - a.y) * ab.y) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    p.distance(a + ab * t)
}
