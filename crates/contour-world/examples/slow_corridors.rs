//! Finds ground the runner can stand on that reads much slower in the baked
//! speed raster than the ground under their feet really is.
//!
//! It bakes the speed raster the way the game does (see `Loaded::load`), and
//! a second one from the walkable symbols only (blocking symbols left out,
//! because collision already handles those). Wherever a free spot reads less
//! than 60% of its walkable speed it is listed, grouped into spots a few
//! metres across with the blocking symbols that sit next to it.
//!
//! Usage: `cargo run --release -p contour-world --example slow_corridors -- [map.ocd]`
use std::collections::BTreeMap;
use std::path::PathBuf;

use contour_map::{Geometry, MapStandard, Point, SymbolId, SymbolKind};
use contour_rules::{BehaviourTable, effect_of, unmapped_effect};
use contour_terrain::{MapSettings, SymbolEffect, bake, obstacles_with};
use contour_world::{BedPassages, Sizes, level_and_build};

const STEP: f64 = 0.25;
const RADIUS: f64 = 0.3;
/// A free spot reading under this share of its walkable speed is slow.
const SLOW_SHARE: f32 = 0.6;
/// Slow spots closer than this are one place.
const MERGE_M: f64 = 3.0;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../maps/local-sprint/map.ocd")
        });
    let map = contour_formats::read_map(&path)?;
    let standard = MapStandard::guess_from_scale(map.scale);
    let settings = MapSettings::load_for(&path)?;
    let mut heights = contour_terrain::build(&map, &settings.contours, None).heights;
    level_and_build(&map, &mut heights, standard);

    let table = BehaviourTable::new(&map, standard, &BTreeMap::new())?;
    let sizes = Sizes::DEFAULT;
    let jump = |id: SymbolId| {
        let s = map.symbol(id);
        sizes.jump_height(standard, s.code, &s.kind)
    };
    let effect = |id: SymbolId| table.get(id).map(effect_of);
    let ground = |id: SymbolId| if jump(id).is_some() { None } else { effect(id) };
    let collide = |id: SymbolId| {
        effect(id).map(|e| match jump(id) {
            Some(h) => SymbolEffect {
                blocking: true,
                clear_height_m: h,
                ..e
            },
            None => e,
        })
    };
    let walkable = |id: SymbolId| ground(id).filter(|e| !e.blocking);
    let unmapped = unmapped_effect(standard);
    let game = bake(&map, &heights, unmapped, &ground);
    let feet = bake(&map, &heights, unmapped, &walkable);
    let passages = BedPassages::find(&map, standard);
    let obstacles = obstacles_with(&map, &collide, &|id| passages.cutters(id).to_vec());

    // Blocking symbols, to say what sits next to a slow spot.
    let k = map.metres_per_mm();
    let mut blockers: Vec<(String, bool, Vec<Vec<Point>>)> = Vec::new();
    for o in &map.objects {
        let s = map.symbol(o.symbol);
        let blocks = collide(o.symbol).is_some_and(|e| e.blocking);
        let Geometry::Path(p) = &o.geometry else {
            continue;
        };
        if !blocks || s.hidden || matches!(s.kind, SymbolKind::Point(_)) {
            continue;
        }
        let parts = p
            .subpaths
            .iter()
            .map(|sp| sp.flatten(0.1 / k).into_iter().map(|q| q * k).collect())
            .collect();
        blockers.push((
            format!("{}.{}", s.code.major, s.code.minor),
            matches!(s.kind, SymbolKind::Area(_)),
            parts,
        ));
    }

    let (w, h) = (heights.width, heights.height);
    let (lo, hi) = (heights.position(0, 0), heights.position(w - 1, h - 1));
    let mut slow: Vec<(Point, f32, f32)> = Vec::new();
    let mut free = 0usize;
    let mut y = lo.y;
    while y <= hi.y {
        let mut x = lo.x;
        while x <= hi.x {
            let p = Point::new(x, y);
            if !obstacles.is_blocked(p, RADIUS) {
                free += 1;
                let at = |g: &contour_terrain::Rasters| {
                    g.speed
                        .cell_at(p)
                        .map_or(unmapped.speed, |(cx, cy)| *g.speed.get(cx, cy))
                };
                let (read, real) = (at(&game), at(&feet));
                if real > 0.0 && read < real * SLOW_SHARE {
                    slow.push((p, read, real));
                }
            }
            x += STEP;
        }
        y += STEP;
    }
    println!(
        "{} of {free} free spots ({STEP} m apart) read under {:.0}% of their walkable speed",
        slow.len(),
        SLOW_SHARE * 100.0
    );

    // Group into places.
    let mut places: Vec<Vec<(Point, f32, f32)>> = Vec::new();
    for s in slow {
        match places
            .iter_mut()
            .find(|pl| pl.iter().any(|q| q.0.distance(s.0) < MERGE_M))
        {
            Some(pl) => pl.push(s),
            None => places.push(vec![s]),
        }
    }
    places.sort_by_key(|pl| std::cmp::Reverse(pl.len()));
    println!("{} places", places.len());
    for pl in places.iter().take(60) {
        let n = pl.len() as f64;
        let c = Point::new(
            pl.iter().map(|q| q.0.x).sum::<f64>() / n,
            pl.iter().map(|q| q.0.y).sum::<f64>() / n,
        );
        let worst = pl.iter().map(|q| q.1).fold(f32::INFINITY, f32::min);
        let real = pl.iter().map(|q| q.2).fold(0.0, f32::max);
        let mut causes: BTreeMap<String, usize> = BTreeMap::new();
        for q in pl {
            for (code, is_area, parts) in &blockers {
                let near = parts.iter().any(|part| {
                    if *is_area && inside(part, q.0) {
                        return true;
                    }
                    part.iter()
                        .zip(part.iter().cycle().skip(1))
                        .take(if *is_area { part.len() } else { part.len() - 1 })
                        .any(|(&a, &b)| dist_segment(q.0, a, b) < 1.6)
                });
                if near {
                    *causes.entry(code.clone()).or_default() += 1;
                }
            }
        }
        let mut causes: Vec<_> = causes.into_iter().collect();
        causes.sort_by_key(|c| std::cmp::Reverse(c.1));
        println!(
            "({:7.1}, {:7.1}) {:4} spots, raster {:.2} vs {:.2} underfoot; next to {:?}",
            c.x,
            c.y,
            pl.len(),
            worst,
            real,
            causes.iter().take(3).collect::<Vec<_>>()
        );
    }

    // Passages between two buildings: spots about midway between the
    // outlines of two different buildings that are under 5 m apart.
    let buildings: Vec<(Vec<Vec<Point>>, [f64; 4])> = map
        .objects
        .iter()
        .filter(|o| {
            let s = map.symbol(o.symbol);
            s.code.major == 521 && matches!(s.kind, SymbolKind::Area(_)) && !s.hidden
        })
        .filter_map(|o| match &o.geometry {
            Geometry::Path(p) => Some(
                p.subpaths
                    .iter()
                    .map(|sp| {
                        sp.flatten(0.1 / k)
                            .into_iter()
                            .map(|q| q * k)
                            .collect::<Vec<_>>()
                    })
                    .collect::<Vec<_>>(),
            ),
            _ => None,
        })
        .map(|rings| {
            let mut b = [
                f64::INFINITY,
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::NEG_INFINITY,
            ];
            for q in rings.iter().flatten() {
                b = [b[0].min(q.x), b[1].min(q.y), b[2].max(q.x), b[3].max(q.y)];
            }
            (rings, b)
        })
        .collect();
    let outline_distance = |rings: &[Vec<Point>], p: Point| {
        rings
            .iter()
            .flat_map(|r| r.iter().zip(r.iter().cycle().skip(1)))
            .map(|(&a, &b)| dist_segment(p, a, b))
            .fold(f64::INFINITY, f64::min)
    };
    let (mut gap_spots, mut gap_slow) = (0usize, 0usize);
    let mut worst: Vec<(f32, Point, f64)> = Vec::new();
    for (i, (_, bb)) in buildings.iter().enumerate() {
        let mut y = bb[1] - 2.5;
        while y <= bb[3] + 2.5 {
            let mut x = bb[0] - 2.5;
            while x <= bb[2] + 2.5 {
                let p = Point::new(x, y);
                x += STEP;
                if obstacles.is_blocked(p, RADIUS) {
                    continue;
                }
                let own = outline_distance(&buildings[i].0, p);
                if own > 2.5 {
                    continue;
                }
                // Nearest other building, counted once per pair.
                let mut other = (f64::INFINITY, usize::MAX);
                for (j, (rings, bb2)) in buildings.iter().enumerate() {
                    if j <= i
                        || p.x < bb2[0] - 2.5
                        || p.x > bb2[2] + 2.5
                        || p.y < bb2[1] - 2.5
                        || p.y > bb2[3] + 2.5
                    {
                        continue;
                    }
                    let d = outline_distance(rings, p);
                    if d < other.0 {
                        other = (d, j);
                    }
                }
                if other.1 == usize::MAX || (own - other.0).abs() > 0.3 || own + other.0 > 5.0 {
                    continue;
                }
                gap_spots += 1;
                let read = game
                    .speed
                    .cell_at(p)
                    .map_or(unmapped.speed, |(cx, cy)| *game.speed.get(cx, cy));
                if read < 0.6 {
                    gap_slow += 1;
                }
                worst.push((read, p, own + other.0));
            }
            y += STEP;
        }
    }
    worst.sort_by(|a, b| a.0.total_cmp(&b.0));
    println!(
        "\nmidway between two buildings less than 5 m apart: {gap_spots} spots, {gap_slow} read under 0.6"
    );
    for (read, p, width) in worst.iter().take(10) {
        println!(
            "  ({:7.1}, {:7.1}) gap {:.1} m reads {:.2}",
            p.x, p.y, width, read
        );
    }
    Ok(())
}

fn dist_segment(p: Point, a: Point, b: Point) -> f64 {
    let ab = b - a;
    let len2 = ab.x * ab.x + ab.y * ab.y;
    let t = if len2 > 0.0 {
        (((p.x - a.x) * ab.x + (p.y - a.y) * ab.y) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    p.distance(a + ab * t)
}

fn inside(ring: &[Point], p: Point) -> bool {
    let mut odd = false;
    let n = ring.len();
    for i in 0..n {
        let (a, b) = (ring[i], ring[(i + 1) % n]);
        if (a.y > p.y) != (b.y > p.y) && p.x < a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x) {
            odd = !odd;
        }
    }
    odd
}
