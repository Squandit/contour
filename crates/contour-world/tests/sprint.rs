//! The 3D world built from a real sprint map (your own, in `maps/local-sprint/`).

use std::path::PathBuf;
use std::time::Instant;

use contour_map::{Map, MapStandard, Point, Rect};
use contour_terrain::{Grid, MapSettings};
use contour_world::{Instance, MeshData, World, build_world};

fn sprint() -> (Map, Grid<f32>) {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../maps/local-sprint/map.ocd");
    let map = contour_formats::read_map(&path).unwrap();
    let settings = MapSettings::load_for(&path).unwrap();
    let terrain = contour_terrain::build(&map, &settings.contours, None);
    (map, terrain.heights)
}

fn check_mesh(name: &str, mesh: &MeshData) {
    assert!(mesh.is_valid(), "{name} has inconsistent arrays or indices");
    assert!(
        mesh.positions.iter().flatten().all(|v| v.is_finite()),
        "{name} has non-finite positions"
    );
    assert!(
        mesh.normals.iter().flatten().all(|v| v.is_finite()),
        "{name} has non-finite normals"
    );
    let n = mesh.positions.len() as u32;
    assert!(mesh.indices.iter().all(|&i| i < n), "{name} index range");
    assert_eq!(mesh.indices.len() % 3, 0);
}

fn check_instances(name: &str, list: &[Instance]) {
    for i in list {
        assert!(i.position.iter().all(|v| v.is_finite()), "{name} position");
        assert!(i.scale.is_finite() && i.scale > 0.0, "{name} scale");
        assert!(i.rotation_y.is_finite(), "{name} rotation");
    }
}

fn check_world(w: &World) {
    check_mesh("buildings", &w.buildings);
    check_mesh("canopies", &w.canopies);
    check_mesh("walls", &w.walls);
    check_mesh("fences", &w.fences);
    check_mesh("grate frames", &w.grate_frames);
    check_mesh("grate panels", &w.grate_panels);
    check_mesh("stairs", &w.stairs);
    for (name, list) in [
        ("trees", &w.trees),
        ("bushes", &w.bushes),
        ("poles", &w.poles),
        ("boulders", &w.boulders),
        ("picnic tables", &w.picnic_tables),
        ("others", &w.others),
    ] {
        check_instances(name, list);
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
fn builds_the_sprint_map() {
    if no_sprint_map() {
        return;
    }
    let (map, heights) = sprint();
    let start = Instant::now();
    let world = build_world(&map, &heights, MapStandard::Issprom2019);
    println!("built in {:?}", start.elapsed());

    check_world(&world);
    assert_eq!(world.trees.len(), 86);
    assert!(!world.buildings.is_empty());
    println!("buildings: {} vertices", world.buildings.vertex_count());
    // Olive green out-of-bounds areas are raised garden beds on sprint maps.
    assert!(!world.raised_beds.is_empty());
    assert!(world.raised_beds.is_valid());
    assert!(!world.walls.is_empty());
    // The sprint map's fences are all metal grate.
    assert!(world.fences.is_empty());
    assert!(!world.grate_frames.is_empty() && !world.grate_panels.is_empty());
    assert!(world.grate_frames.is_valid() && world.grate_panels.is_valid());
    println!(
        "grate fences: {} vertices",
        world.grate_frames.vertex_count() + world.grate_panels.vertex_count()
    );

    // Trees stand on the ground, and buildings stay within a sane height.
    let (lo, hi) = heights.min_max();
    for t in &world.trees {
        assert!(t.position[1] >= lo - 0.01 && t.position[1] <= hi + 0.01);
    }
    let (blo, bhi) = world.buildings.bounds().unwrap();
    assert!(blo[1] >= lo - 1.0 && bhi[1] <= hi + 10.0);

    // Same map, same world.
    assert_eq!(world, build_world(&map, &heights, MapStandard::Issprom2019));
}

#[test]
fn builds_terrain_meshes_for_the_sprint_map() {
    if no_sprint_map() {
        return;
    }
    let (_, heights) = sprint();
    let half = heights.cell / 2.0;
    let far = heights.position(heights.width - 1, heights.height - 1);
    let area = Rect {
        min: Point::new(heights.origin.x - half, heights.origin.y - half),
        max: Point::new(far.x + half, far.y + half),
    };
    let mesh = contour_world::terrain_mesh(&heights, area, 50_000);
    check_mesh("terrain", &mesh);
    assert!(mesh.positions.len() <= 50_000);
    let chunks = contour_world::terrain_chunks(&heights, area, 50_000, 100.0);
    assert!(chunks.len() > 1);
    chunks.iter().for_each(|c| check_mesh("chunk", c));
}

#[test]
fn builds_tape_for_sprint_boundaries() {
    if no_sprint_map() {
        return;
    }
    let (map, heights) = sprint();
    let courses =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../maps/local-sprint/courses.ppen");
    let event = contour_formats::read_event(courses).unwrap();
    // The course setter drew four uncrossable boundaries.
    assert_eq!(event.boundaries.len(), 4);
    let standard = MapStandard::Issprom2019;
    let tape = contour_world::build_tape(&map, &heights, standard, &event.boundaries);
    check_mesh("tape posts", &tape.posts);
    check_mesh("red tape", &tape.red);
    check_mesh("white tape", &tape.white);
    assert!(!tape.red.is_empty() && !tape.white.is_empty() && !tape.posts.is_empty());

    // The map itself has two 708 out-of-bounds boundary lines on top of the
    // course file's four, so there is more tape than the course file alone.
    let k = map.metres_per_mm();
    let lines: Vec<Vec<Point>> = event
        .boundaries
        .iter()
        .map(|l| l.iter().map(|&p| p * k).collect())
        .collect();
    let course_only =
        contour_world::build_tape_from_lines(&lines, &heights, &contour_world::TapeSizes::DEFAULT);
    println!(
        "tape: {:.1} m with {} posts ({:.1} m and {} posts from the course file)",
        tape.length_m, tape.post_count, course_only.length_m, course_only.post_count
    );
    assert!(tape.length_m > course_only.length_m + 10.0);
    assert!(tape.post_count > course_only.post_count);

    // Same boundaries on the same ground build the same tape.
    assert_eq!(
        tape,
        contour_world::build_tape(&map, &heights, standard, &event.boundaries)
    );

    // Posts stay within a sane height of the ground.
    let (lo, hi) = heights.min_max();
    let (plo, phi) = tape.posts.bounds().unwrap();
    assert!(plo[1] >= lo - 0.5 && phi[1] <= hi + 1.5);
}

#[test]
fn stairs_climb_on_the_sprint_map() {
    if no_sprint_map() {
        return;
    }
    use contour_world::{Sizes, StairClue, find_stairways, level_and_build};
    let (map, raw) = sprint();
    let standard = MapStandard::Issprom2019;
    let stairs = find_stairways(&map, &raw, standard, &Sizes::DEFAULT);
    // Every stairway on the map is a straight two-point line.
    assert_eq!(stairs.len(), 35);
    let mut flat = 0;
    for s in &stairs {
        let solved = (raw.sample(s.top) - raw.sample(s.bottom)).abs();
        if solved < 0.15 {
            flat += 1;
        }
        println!(
            "object {:4}: {:5.2} m long, {:.2} m wide, solved ground {:.2} -> {:.2}, climbs {:.2} m ({:?})",
            s.object,
            s.run(),
            s.width,
            raw.sample(s.bottom),
            raw.sample(s.top),
            s.rise(),
            s.clue
        );
    }
    let clues = |c| stairs.iter().filter(|s| s.clue == c).count();
    println!(
        "{flat} of {} flights are flat on the solved ground; direction from contours {}, \
         buildings {}, joined flights {}, guessed {}",
        stairs.len(),
        clues(StairClue::Contours),
        clues(StairClue::Building),
        clues(StairClue::Continues),
        clues(StairClue::Guessed)
    );
    // The contours don't carry the climb: nearly every flight is flat on
    // the solved ground.
    assert!(flat >= 30);

    let mut heights = raw.clone();
    let world = level_and_build(&map, &mut heights, standard);
    check_world(&world);
    assert!(!world.stairs.is_empty());
    // Now the ground the runner walks on climbs every flight.
    for s in &stairs {
        assert!(s.rise() >= 0.5, "object {} climbs {}", s.object, s.rise());
        // The 1 m grid rounds the corners at the ends of short, steep flights
        // by up to 15 cm.
        let (bottom, top) = (heights.sample(s.bottom), heights.sample(s.top));
        assert!(
            (f64::from(bottom) - s.bottom_height).abs() < 0.15
                && (f64::from(top) - s.top_height).abs() < 0.15,
            "object {}: ground {bottom} -> {top}, stairs {} -> {}",
            s.object,
            s.bottom_height,
            s.top_height
        );
        let middle = f64::from(heights.sample(s.bottom.lerp(s.top, 0.5)));
        let want = (s.bottom_height + s.top_height) / 2.0;
        let close = if s.run() > 2.5 { 0.02 } else { 0.1 };
        assert!(
            (middle - want).abs() < close,
            "object {}: middle {middle}, stairs {want}",
            s.object
        );
    }
    // The steps stand within a sane height of the levelled ground.
    let (lo, hi) = heights.min_max();
    let (slo, shi) = world.stairs.bounds().unwrap();
    assert!(slo[1] >= lo - 1.0 && shi[1] <= hi + 0.01);
    // Same map, same stairs.
    let mut again = raw.clone();
    assert_eq!(world, level_and_build(&map, &mut again, standard));
    assert_eq!(heights, again);
}

/// True if a triangle of a mesh's upward faces covers the ground point.
fn top_covers(mesh: &MeshData, p: Point) -> bool {
    mesh.indices.chunks(3).any(|t| {
        if mesh.normals[t[0] as usize][1] < 0.5 {
            return false;
        }
        let v = |i: u32| {
            let q = mesh.positions[i as usize];
            Point::new(f64::from(q[0]), f64::from(-q[2]))
        };
        let (a, b, c) = (v(t[0]), v(t[1]), v(t[2]));
        let side = |u: Point, w: Point| (w.x - u.x) * (p.y - u.y) - (w.y - u.y) * (p.x - u.x);
        let (s0, s1, s2) = (side(a, b), side(b, c), side(c, a));
        (s0 >= 0.0 && s1 >= 0.0 && s2 >= 0.0) || (s0 <= 0.0 && s1 <= 0.0 && s2 <= 0.0)
    })
}

#[test]
fn stairs_and_paths_drawn_above_olive_are_ways_through_it() {
    if no_sprint_map() {
        return;
    }
    use contour_map::{Geometry, SymbolKind};
    use contour_terrain::{SymbolEffect, obstacles, obstacles_with};
    use contour_world::BedPassages;
    let (map, heights) = sprint();
    let standard = MapStandard::Issprom2019;
    let k = map.metres_per_mm();
    let passages = BedPassages::find(&map, standard);
    assert!(!passages.is_empty());

    // The olive green areas, as out-of-bounds areas.
    let olive = SymbolEffect {
        speed: 1.0,
        ground: 1,
        visibility: 1.0,
        dsq: true,
        blocking: false,
        width_m: 0.0,
        clear_height_m: 0.0,
    };
    let fx = |id: contour_map::SymbolId| {
        let s = map.symbol(id);
        (s.code.major == 520 && matches!(s.kind, SymbolKind::Area(_))).then_some(olive)
    };
    let plain = obstacles(&map, &fx);
    let cut = obstacles_with(&map, &fx, &|id| passages.cutters(id).to_vec());
    assert_eq!(plain.dsq_areas().len(), 111);

    // Sample every stairway and every path with a body along its length.
    let mut samples = 0;
    let mut stair_samples = 0;
    let mut stair_points = Vec::new();
    for obj in &map.objects {
        let sym = map.symbol(obj.symbol);
        let SymbolKind::Line(ls) = &sym.kind else {
            continue;
        };
        let walkable = match sym.code.major {
            532 => true,
            501 | 505 => ls.double.is_some(),
            _ => false,
        };
        let Geometry::Path(path) = &obj.geometry else {
            continue;
        };
        if !walkable || sym.hidden {
            continue;
        }
        for sp in &path.subpaths {
            let pts: Vec<Point> = sp.flatten(0.1 / k).into_iter().map(|p| p * k).collect();
            for w in pts.windows(2) {
                let n = (w[0].distance(w[1]) / 0.25).ceil().max(1.0) as usize;
                for i in 1..n {
                    let p = w[0].lerp(w[1], i as f64 / n as f64);
                    if plain.deep_in_dsq_area(p, 0.5) {
                        samples += 1;
                        if sym.code.major == 532 {
                            stair_samples += 1;
                            stair_points.push(p);
                        }
                        // Out of bounds on a plain reading, a way through
                        // once the map's drawing order is read.
                        assert!(
                            !cut.in_dsq_area(p),
                            "{}.{} at {p:?} is drawn above the olive but still out of bounds",
                            sym.code.major,
                            sym.code.minor
                        );
                    }
                }
            }
        }
    }
    println!(
        "{samples} samples along walkable lines were inside olive ({stair_samples} on stairs)"
    );
    // The 4 m stairway across the olive strip near (68, 78), and footpaths.
    assert!(stair_samples >= 5, "the stairway through the olive");
    assert!(samples > stair_samples + 20, "and footpaths through it");
    assert!(
        stair_points
            .iter()
            .any(|p| (p.x - 68.0).abs() < 6.0 && (p.y - 78.0).abs() < 6.0)
    );

    // Olive that nothing is drawn over is still out of bounds, deep inside.
    let (before, after) = (
        plain
            .dsq_areas()
            .iter()
            .map(|a| a.rings.len())
            .sum::<usize>(),
        cut.dsq_areas().iter().map(|a| a.rings.len()).sum::<usize>(),
    );
    println!("{before} rings before, {after} after the cuts");
    assert!(cut.dsq_areas().len() >= 100 && after >= before);
    let mut stayed = 0;
    for a in plain.dsq_areas() {
        let c = Point::new(
            (a.bounds.min.x + a.bounds.max.x) / 2.0,
            (a.bounds.min.y + a.bounds.max.y) / 2.0,
        );
        if plain.deep_in_dsq_area(c, 1.0) && cut.deep_in_dsq_area(c, 1.0) {
            stayed += 1;
        }
    }
    assert!(stayed > 20, "most olive stays out of bounds: {stayed}");

    // The raised beds leave the stairway out too.
    let world = build_world(&map, &heights, standard);
    check_mesh("raised beds", &world.raised_beds);
    assert!(!world.raised_beds.is_empty());
    for p in &stair_points {
        assert!(
            !top_covers(&world.raised_beds, *p),
            "bed over the stairs at {p:?}"
        );
    }
}
