//! Lists every 532 (stairway) object on a map and what the world builder
//! makes of it: how much of each flight shows above the terrain mesh, what
//! covers it, and how much riser each step shows.
//!
//! Pass an object index as the second argument for a profile along that
//! flight.
//!
//! Usage: `cargo run --release -p contour-world --example stair_audit -- [map.ocd [object]]`
use std::path::PathBuf;

use contour_map::{Geometry, MapStandard, Point, Rect, SymbolKind};
use contour_world::{Sizes, find_stairways, level_and_build, stairs_mesh, terrain_mesh};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../maps/local-sprint/map.ocd")
        });
    let map = contour_formats::read_map(&path)?;
    let k = map.metres_per_mm();
    for (i, s) in map.symbols.iter().enumerate() {
        if s.code.major == 532 {
            let kind = match &s.kind {
                SymbolKind::Point(_) => "point",
                SymbolKind::Line(_) => "line",
                SymbolKind::Area(_) => "area",
                SymbolKind::Text(_) => "text",
                SymbolKind::Unsupported => "unsupported",
            };
            let n = map
                .objects
                .iter()
                .filter(|o| o.symbol.0 as usize == i)
                .count();
            println!(
                "sym {i} {}.{} {kind} hidden={} n={n} {:?}",
                s.code.major, s.code.minor, s.hidden, s.name
            );
        }
    }
    for (index, o) in map.objects.iter().enumerate() {
        let s = &map.symbols[o.symbol.0 as usize];
        if s.code.major != 532 {
            continue;
        }
        let Geometry::Path(p) = &o.geometry else {
            println!("obj {index}: non-path geometry");
            continue;
        };
        let desc: Vec<String> = p
            .subpaths
            .iter()
            .map(|sp| {
                let pts = sp.flatten(0.1 / k);
                format!(
                    "{}seg closed={} len={:.2}m first={:?} last={:?}",
                    sp.segments.len(),
                    sp.closed,
                    pts.windows(2).map(|w| w[0].distance(w[1])).sum::<f64>() * k,
                    pts.first().map(|q| (q.x * k, q.y * k)),
                    pts.last().map(|q| (q.x * k, q.y * k))
                )
            })
            .collect();
        println!("obj {index}: {}.{} {:?}", s.code.major, s.code.minor, desc);
    }
    // What is visible of each flight.
    let standard = MapStandard::Issprom2019;
    let settings = contour_terrain::MapSettings::load_for(&path)?;
    let raw = contour_terrain::build(&map, &settings.contours, None).heights;
    let stairs = find_stairways(&map, &raw, standard, &Sizes::DEFAULT);
    let mut heights = raw.clone();
    let world = level_and_build(&map, &mut heights, standard);
    let half = heights.cell / 2.0;
    let far = heights.position(heights.width - 1, heights.height - 1);
    let area = Rect {
        min: Point::new(heights.origin.x - half, heights.origin.y - half),
        max: Point::new(far.x + half, far.y + half),
    };
    let terrain = terrain_mesh(&heights, area, 1_500_000);
    println!("{} flights", stairs.len());
    for st in &stairs {
        let riser = f64::from(Sizes::DEFAULT.stair_riser);
        let n = st.steps(riser);
        let (mut seen, mut under_ground, mut under_other) = (0, 0, 0);
        let mut worst: f64 = 0.0;
        let mut blockers = Vec::new();
        for i in 0..n {
            let t = (i as f64 + 0.5) / n as f64;
            let c = st.bottom.lerp(st.top, t);
            let top = world.stairs.top_at(c).unwrap_or(f64::NAN);
            let ground = terrain.top_at(c).unwrap_or(f64::NAN);
            let mut other = f64::NEG_INFINITY;
            let mut name = "";
            for (nm, m) in [
                ("building", &world.buildings),
                ("wall", &world.walls),
                ("fence", &world.fences),
                ("bed", &world.raised_beds),
            ] {
                if let Some(h) = m.top_at(c)
                    && h > other
                {
                    other = h;
                    name = nm;
                }
            }
            let ground_gap = top - ground;
            worst = worst.min(ground_gap);
            if other > top + 0.01 {
                under_other += 1;
                blockers.push(name);
            } else if ground >= top - 0.01 {
                under_ground += 1;
            } else {
                seen += 1;
            }
        }
        blockers.dedup();
        println!(
            "obj {:4} {:5.2} m x {:.2} m rise {:.2} {:?}: {n} treads, {seen} visible, {under_ground} under ground, {under_other} under {:?}, worst tread-ground {:.2}",
            st.object,
            st.run(),
            st.width,
            st.rise(),
            st.clue,
            blockers,
            worst
        );
    }
    if let Some(want) = std::env::args()
        .nth(2)
        .and_then(|a| a.parse::<usize>().ok())
    {
        for st in stairs.iter().filter(|s| s.object == want) {
            println!("{st:?}");
            let own = stairs_mesh(std::slice::from_ref(st), &Sizes::DEFAULT);
            let mut t = -0.15;
            while t < 1.15 {
                let c = st.bottom.lerp(st.top, t);
                let r = |v: Option<f64>| v.map(|v| (v * 100.0).round() / 100.0);
                println!(
                    "t {t:5.2} at {:7.2},{:7.2}: steps {:?} terrain {:?} building {:?} wall {:?} fence {:?} bed {:?} raw {:.2}",
                    c.x,
                    c.y,
                    r(own.top_at(c)),
                    r(terrain.top_at(c)),
                    r(world.buildings.top_at(c)),
                    r(world.walls.top_at(c)),
                    r(world.fences.top_at(c)),
                    r(world.raised_beds.top_at(c)),
                    raw.sample(c)
                );
                t += 0.1;
            }
        }
    }
    println!("exposed riser faces (tread top minus terrain just in front of the riser)");
    for st in &stairs {
        let n = st.steps(f64::from(Sizes::DEFAULT.stair_riser));
        let tread = st.run() / n as f64;
        let rise = st.rise() / n as f64;
        let exposed: Vec<f64> = (0..n)
            .map(|i| {
                let front = st.bottom.lerp(st.top, (i as f64 * tread - 0.03) / st.run());
                let on = st.bottom.lerp(st.top, (i as f64 * tread + 0.03) / st.run());
                world.stairs.top_at(on).unwrap_or(f64::NAN)
                    - terrain.top_at(front).unwrap_or(f64::NAN)
            })
            .collect();
        let mean = exposed.iter().sum::<f64>() / n as f64;
        let hidden = exposed.iter().filter(|e| **e < 0.05).count();
        println!(
            "obj {:4} run {:5.2} tread {:.2} riser {:.3}: mean exposed {:.3}, {hidden}/{n} risers under 5 cm  {:?}",
            st.object,
            st.run(),
            tread,
            rise,
            mean,
            exposed
                .iter()
                .map(|e| (e * 100.0).round() / 100.0)
                .collect::<Vec<_>>()
        );
    }
    println!("footprint scan, 0.2 m resolution, own steps only");
    for (idx, st) in stairs.iter().enumerate() {
        let own = stairs_mesh(std::slice::from_ref(st), &Sizes::DEFAULT);
        let rest: Vec<_> = stairs
            .iter()
            .enumerate()
            .filter(|(j, _)| *j != idx)
            .map(|(_, s)| s.clone())
            .collect();
        let others_mesh = stairs_mesh(&rest, &Sizes::DEFAULT);
        let (along, left) = {
            let d = st.top - st.bottom;
            let l = d.length();
            let a = d * (1.0 / l);
            (a, Point::new(-a.y, a.x))
        };
        let (mut total, mut exposed, mut covered, mut sum_gap) = (0, 0, 0, 0.0);
        let run = st.run();
        let mut s_pos = 0.1;
        while s_pos < run {
            let mut u = -st.width / 2.0 + 0.1;
            while u < st.width / 2.0 {
                let c = st.bottom + along * s_pos + left * u;
                total += 1;
                let top = own.top_at(c).unwrap_or(f64::NAN);
                let ground = terrain.top_at(c).unwrap_or(f64::NAN);
                let other = [
                    &others_mesh,
                    &world.buildings,
                    &world.walls,
                    &world.fences,
                    &world.raised_beds,
                ]
                .iter()
                .filter_map(|m| m.top_at(c))
                .fold(f64::NEG_INFINITY, f64::max);
                if other > top + 0.01 {
                    covered += 1;
                } else if top > ground + 0.02 {
                    exposed += 1;
                }
                sum_gap += top - ground;
                u += 0.2;
            }
            s_pos += 0.2;
        }
        println!(
            "obj {:4}: {total} samples, {:.0}% exposed >2 cm over ground, {:.0}% covered by other geometry, mean height over ground {:.3}",
            st.object,
            100.0 * f64::from(exposed) / f64::from(total),
            100.0 * f64::from(covered) / f64::from(total),
            sum_gap / f64::from(total)
        );
    }
    Ok(())
}
