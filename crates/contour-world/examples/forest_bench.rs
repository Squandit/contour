//! Times the forest generator on a synthetic 2 km by 2 km bush map.
//!
//! `cargo run --release -p contour-world --example forest_bench [size_m]`
//!
//! The map is made of random green patches (406 to 410), open fields,
//! paths, roads, streams, ponds, buildings, cliffs, boulders and walls on
//! white background, with rolling ground. The same synthetic map is built
//! every run.

use std::time::Instant;

use contour_map::geometry::{Segment, SubPath};
use contour_map::symbol::{AreaSymbol, PointSymbol};
use contour_map::{
    Geometry, Map, MapObject, MapStandard, Path, Point, Symbol, SymbolCode, SymbolId, SymbolKind,
};
use contour_terrain::Grid;
use contour_world::{ForestConfig, ForestKind, build_forest_with};

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }

    fn range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.next()
    }
}

fn path(points: &[Point], closed: bool) -> Path {
    let mut sp = SubPath::new(points[0]);
    for &p in &points[1..] {
        sp.segments.push(Segment::Line(p));
    }
    sp.closed = closed;
    Path { subpaths: vec![sp] }
}

fn blob(rng: &mut Rng, c: Point, r: f64) -> Vec<Point> {
    let n = 10;
    (0..n)
        .map(|i| {
            let a = std::f64::consts::TAU * f64::from(i) / f64::from(n);
            let rr = r * rng.range(0.6, 1.1);
            Point::new(c.x + rr * a.cos(), c.y + rr * a.sin())
        })
        .collect()
}

fn walk(rng: &mut Rng, start: Point, steps: usize, step: f64, size: f64) -> Vec<Point> {
    let mut p = start;
    let mut heading = rng.range(0.0, std::f64::consts::TAU);
    let mut out = vec![p];
    for _ in 0..steps {
        heading += rng.range(-0.5, 0.5);
        p = Point::new(
            (p.x + step * heading.cos()).clamp(0.0, size),
            (p.y + step * heading.sin()).clamp(0.0, size),
        );
        out.push(p);
    }
    out
}

fn synthetic_map(size: f64) -> Map {
    let kinds: [(u32, SymbolKind); 17] = [
        (401, SymbolKind::Area(AreaSymbol::default())),
        (402, SymbolKind::Area(AreaSymbol::default())),
        (403, SymbolKind::Area(AreaSymbol::default())),
        (406, SymbolKind::Area(AreaSymbol::default())),
        (407, SymbolKind::Area(AreaSymbol::default())),
        (408, SymbolKind::Area(AreaSymbol::default())),
        (409, SymbolKind::Area(AreaSymbol::default())),
        (410, SymbolKind::Area(AreaSymbol::default())),
        (301, SymbolKind::Area(AreaSymbol::default())),
        (521, SymbolKind::Area(AreaSymbol::default())),
        (505, SymbolKind::Line(Box::default())),
        (506, SymbolKind::Line(Box::default())),
        (503, SymbolKind::Line(Box::default())),
        (304, SymbolKind::Line(Box::default())),
        (201, SymbolKind::Line(Box::default())),
        (515, SymbolKind::Line(Box::default())),
        (204, SymbolKind::Point(PointSymbol::default())),
    ];
    let symbols = kinds
        .into_iter()
        .map(|(major, kind)| Symbol {
            code: SymbolCode::new(major, 0),
            name: String::new(),
            hidden: false,
            kind,
        })
        .collect();
    let mut rng = Rng(0x2545_f491_4f6c_dd1d);
    let mut objects = Vec::new();
    let mut add = |symbol: u32, geometry: Geometry| {
        objects.push(MapObject {
            symbol: SymbolId(symbol),
            geometry,
            angle: 0.0,
        });
    };
    let per_km2 = (size / 1000.0).powi(2);
    let count = |n: f64| (n * per_km2).round() as usize;
    let at = |rng: &mut Rng| Point::new(rng.range(0.0, size), rng.range(0.0, size));
    // Fields first, then green over the top, like a map's colour order.
    for _ in 0..count(30.0) {
        let (c, r) = (at(&mut rng), rng.range(40.0, 130.0));
        let b = blob(&mut rng, c, r);
        let sym = [0, 1, 2][(rng.next() * 3.0) as usize];
        add(sym, Geometry::Path(path(&b, true)));
    }
    for _ in 0..count(280.0) {
        let (c, r) = (at(&mut rng), rng.range(20.0, 90.0));
        let b = blob(&mut rng, c, r);
        // Mostly slow running, less often walk, rarely fight.
        let sym = match rng.next() {
            x if x < 0.35 => 3,
            x if x < 0.55 => 4,
            x if x < 0.75 => 5,
            x if x < 0.88 => 6,
            _ => 7,
        };
        add(sym, Geometry::Path(path(&b, true)));
    }
    for _ in 0..count(8.0) {
        let (c, r) = (at(&mut rng), rng.range(15.0, 60.0));
        let b = blob(&mut rng, c, r);
        add(8, Geometry::Path(path(&b, true)));
    }
    for _ in 0..count(40.0) {
        let c = at(&mut rng);
        let s = rng.range(8.0, 25.0);
        let sq = [
            c,
            Point::new(c.x + s, c.y),
            Point::new(c.x + s, c.y + s * 0.7),
            Point::new(c.x, c.y + s * 0.7),
        ];
        add(9, Geometry::Path(path(&sq, true)));
    }
    for _ in 0..count(60.0) {
        let (s, kind) = (at(&mut rng), if rng.next() < 0.7 { 10 } else { 11 });
        let steps = (rng.range(300.0, 1500.0) / 25.0) as usize;
        let l = walk(&mut rng, s, steps, 25.0, size);
        add(kind, Geometry::Path(path(&l, false)));
    }
    for _ in 0..count(4.0) {
        let s = at(&mut rng);
        let l = walk(&mut rng, s, 60, 30.0, size);
        add(12, Geometry::Path(path(&l, false)));
    }
    for _ in 0..count(10.0) {
        let s = at(&mut rng);
        let l = walk(&mut rng, s, 40, 20.0, size);
        add(13, Geometry::Path(path(&l, false)));
    }
    for _ in 0..count(120.0) {
        let s = at(&mut rng);
        let l = walk(&mut rng, s, 4, 8.0, size);
        add(14, Geometry::Path(path(&l, false)));
    }
    for _ in 0..count(20.0) {
        let s = at(&mut rng);
        let l = walk(&mut rng, s, 10, 15.0, size);
        add(15, Geometry::Path(path(&l, false)));
    }
    for _ in 0..count(1500.0) {
        add(16, Geometry::Point(at(&mut rng)));
    }
    Map {
        scale: 1000.0,
        colors: Vec::new(),
        symbols,
        objects,
    }
}

fn rolling_ground(size: f64, cell: f64) -> Grid<f32> {
    let n = (size / cell) as usize + 1;
    let mut g = Grid::new(Point::new(0.0, 0.0), cell, n, n, 0.0f32);
    for y in 0..n {
        for x in 0..n {
            let p = g.position(x, y);
            let h = 30.0 * (p.x / 180.0).sin() * (p.y / 260.0).cos() + 0.05 * p.x;
            g.set(x, y, h as f32);
        }
    }
    g
}

fn main() {
    let size: f64 = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(2000.0);
    let map = synthetic_map(size);
    let heights = rolling_ground(size, 2.0);
    println!(
        "synthetic map {size} x {size} m: {} objects, ground {}x{} cells",
        map.objects.len(),
        heights.width,
        heights.height
    );

    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    for threads in [1, 0] {
        let config = ForestConfig {
            threads,
            ..ForestConfig::default()
        };
        // Once to warm up, once to time.
        build_forest_with(&map, &heights, MapStandard::Isom2017, &config);
        let t = Instant::now();
        let forest = build_forest_with(&map, &heights, MapStandard::Isom2017, &config);
        let total = t.elapsed();
        let s = &forest.stats;
        println!(
            "\n{} thread(s) (of {cores}): {:?} in all = mask {:?} + scatter {:?}",
            s.threads, total, s.mask_time, s.scatter_time
        );
        if threads == 0 {
            println!(
                "{} chunks, {} instances",
                forest.chunks.len(),
                forest.total()
            );
            for k in ForestKind::ALL {
                println!("  {:12} {:>9}", k.name(), forest.count(k));
            }
            for c in &s.classes {
                println!(
                    "  {:>3} {:30} {:>9.0} m2  {:>7} trunks ({:.4}/m2)  {:>7} undergrowth",
                    c.class.code(),
                    c.class.name(),
                    c.free_area_m2,
                    c.trunks(),
                    c.trunk_density(),
                    c.undergrowth(),
                );
            }
        }
    }
}
