//! Builds the forest of a real bush map, indexes its trunks and times
//! collision queries on it.
//!
//! `cargo run --release -p contour-world --example trunk_bench [map.ocd]`
//! (default `maps/puit-de-laven/map.ocd`, flat ground to skip the solver).

use std::path::PathBuf;
use std::time::Instant;

use contour_map::{MapStandard, Point};
use contour_terrain::Grid;
use contour_world::{ForestKind, TrunkIndex, build_forest};

fn main() {
    let path = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../maps/puit-de-laven/map.ocd")
        });
    let map = contour_formats::read_map(&path).expect("read map");
    let k = map.metres_per_mm();
    let b = map.terrain_bounds();
    let cell = 2.0;
    let heights = Grid::new(
        Point::new(b.min.x * k - 10.0, b.min.y * k - 10.0),
        cell,
        ((b.width() * k + 20.0) / cell).ceil() as usize + 1,
        ((b.height() * k + 20.0) / cell).ceil() as usize + 1,
        0.0f32,
    );
    let forest = build_forest(&map, &heights, MapStandard::Isom2017);
    println!("forest: {} instances", forest.total());
    for kind in ForestKind::ALL {
        println!("  {:<12} {:>9}", kind.name(), forest.count(kind));
    }

    let started = Instant::now();
    let index = TrunkIndex::build(&forest);
    println!(
        "index: {} trunks, built in {:?}, {:.1} MB",
        index.len(),
        started.elapsed(),
        index.memory_bytes() as f64 / 1e6
    );

    // Walk random headings from the middle of every chunk and time the steps.
    let mut state = 0x2545F4914F6CDD1Du64;
    let mut rnd = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 11) as f64 / (1u64 << 53) as f64
    };
    let mut steps = 0u32;
    let mut stopped = 0u32;
    let mut elapsed = std::time::Duration::ZERO;
    for chunk in &forest.chunks {
        let mut at = Point::new(
            (f64::from(chunk.x) + 0.5) * forest.chunk_m,
            (f64::from(chunk.y) + 0.5) * forest.chunk_m,
        );
        let mut heading = rnd() * std::f64::consts::TAU;
        for _ in 0..200 {
            heading += (rnd() - 0.5) * 0.5;
            let to = at + Point::new(heading.sin(), heading.cos()) * 0.06;
            let t = Instant::now();
            let next = index.move_runner(at, to, 0.3);
            elapsed += t.elapsed();
            steps += 1;
            stopped += u32::from(next.distance(to) > 0.03);
            at = next;
        }
    }
    println!(
        "{steps} steps: {:?} per step, {:.0}% of them stopped or slid",
        elapsed / steps.max(1),
        f64::from(stopped) * 100.0 / f64::from(steps.max(1))
    );
}
