//! Lists what overlaps the raised garden beds (sprint 520) on a map, and
//! whether it is drawn above the olive green in OCAD colour priority.
//!
//! Usage: `cargo run --release -p contour-world --example olive_overlaps -- [map.ocd]`
use std::collections::BTreeMap;
use std::path::PathBuf;

use contour_map::{Geometry, Point, Rect, SymbolId, SymbolKind};

const STEP: f64 = 0.1;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../maps/local-sprint/map.ocd")
        });
    let map = contour_formats::read_map(&path)?;
    let k = map.metres_per_mm();
    println!("scale 1:{} k={k}", map.scale);
    for (i, c) in map.colors.iter().enumerate() {
        println!("colour {i}: {}", c.name);
    }
    for (i, s) in map.symbols.iter().enumerate() {
        let n = map
            .objects
            .iter()
            .filter(|o| o.symbol.0 as usize == i)
            .count();
        let cols = map.symbol_colors(SymbolId(i as u32));
        let kind = match &s.kind {
            SymbolKind::Point(_) => "pt",
            SymbolKind::Line(_) => "ln",
            SymbolKind::Area(_) => "ar",
            SymbolKind::Text(_) => "tx",
            SymbolKind::Unsupported => "??",
        };
        println!(
            "sym {i:3} {:3}.{:<3} {kind} n={n:4} cols={:?} {}",
            s.code.major,
            s.code.minor,
            cols.iter().map(|c| c.0).collect::<Vec<_>>(),
            s.name
        );
    }
    let flatten = |p: &contour_map::Path| -> Vec<Vec<Point>> {
        p.subpaths
            .iter()
            .map(|sp| sp.flatten(0.1 / k).into_iter().map(|q| q * k).collect())
            .collect()
    };
    let inside = |rings: &[Vec<Point>], p: Point| {
        let mut odd = false;
        for r in rings {
            let n = r.len();
            for i in 0..n {
                let (a, b) = (r[i], r[(i + 1) % n]);
                if (a.y > p.y) != (b.y > p.y) && p.x < a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x)
                {
                    odd = !odd;
                }
            }
        }
        odd
    };
    let dist_seg = |p: Point, a: Point, b: Point| {
        let e = b - a;
        let ee = e.x * e.x + e.y * e.y;
        let t = if ee == 0.0 {
            0.0
        } else {
            (((p.x - a.x) * e.x + (p.y - a.y) * e.y) / ee).clamp(0.0, 1.0)
        };
        p.distance(a + e * t)
    };
    let top_colour = |id: SymbolId| {
        map.symbol_colors(id)
            .first()
            .copied()
            .map(|c| c.0)
            .unwrap_or(99)
    };
    // Olive green: area symbols with code 520.
    let olive: Vec<usize> = map
        .objects
        .iter()
        .enumerate()
        .filter(|(_, o)| {
            let s = map.symbol(o.symbol);
            s.code.major == 520 && matches!(s.kind, SymbolKind::Area(_))
        })
        .map(|(i, _)| i)
        .collect();
    println!("{} olive objects", olive.len());
    let mut hits: BTreeMap<(usize, bool), (usize, f64, usize, f64)> = BTreeMap::new();
    let mut deep_objs: Vec<String> = Vec::new();
    for &oi in &olive {
        let o = &map.objects[oi];
        let Geometry::Path(p) = &o.geometry else {
            continue;
        };
        let rings = flatten(p);
        let mut b = Rect::empty();
        for q in rings.iter().flatten() {
            b.include(*q);
        }
        let ocolor = top_colour(o.symbol);
        for (ti, t) in map.objects.iter().enumerate() {
            if ti == oi {
                continue;
            }
            let s = map.symbol(t.symbol);
            if s.hidden {
                continue;
            }
            let Geometry::Path(tp) = &t.geometry else {
                continue;
            };
            let parts = flatten(tp);
            let mut tb = Rect::empty();
            for q in parts.iter().flatten() {
                tb.include(*q);
            }
            let (width, is_area) = match &s.kind {
                SymbolKind::Area(_) => (0.0, true),
                SymbolKind::Line(ls) => {
                    let mm = ls
                        .double
                        .map(|d| d.width)
                        .or(ls.main.map(|m| m.width))
                        .unwrap_or(0.0);
                    ((mm * k).max(0.3), false)
                }
                _ => continue,
            };
            let tb = tb.grown(width / 2.0);
            if tb.is_empty()
                || tb.max.x < b.min.x
                || tb.min.x > b.max.x
                || tb.max.y < b.min.y
                || tb.min.y > b.max.y
            {
                continue;
            }
            let lo = Point::new(b.min.x.max(tb.min.x), b.min.y.max(tb.min.y));
            let hi = Point::new(b.max.x.min(tb.max.x), b.max.y.min(tb.max.y));
            let mut area = 0.0;
            let mut deep = 0.0;
            let mut y = lo.y;
            while y < hi.y {
                let mut x = lo.x;
                while x < hi.x {
                    let c = Point::new(x + STEP / 2.0, y + STEP / 2.0);
                    if inside(&rings, c) {
                        let on = if is_area {
                            inside(&parts, c)
                        } else {
                            parts.iter().any(|r| {
                                r.windows(2).any(|w| dist_seg(c, w[0], w[1]) <= width / 2.0)
                            })
                        };
                        if on {
                            area += STEP * STEP;
                            let d = rings
                                .iter()
                                .flat_map(|r| {
                                    let n = r.len();
                                    (0..n).map(move |i| (r[i], r[(i + 1) % n]))
                                })
                                .map(|(a, b)| dist_seg(c, a, b))
                                .fold(f64::INFINITY, f64::min);
                            if d > 0.5 {
                                deep += STEP * STEP;
                            }
                        }
                    }
                    x += STEP;
                }
                y += STEP;
            }
            if area > 0.0 {
                let tc = top_colour(t.symbol);
                let e = hits.entry((t.symbol.0 as usize, tc < ocolor)).or_default();
                e.0 += 1;
                e.1 += area;
                if deep > 0.05 {
                    e.2 += 1;
                    e.3 += deep;
                    deep_objs.push(format!(
                        "  DEEP olive {oi} x obj {ti} {}.{} {}: {deep:.2} m2 deep of {area:.2} at ({:.0},{:.0})",
                        s.code.major,
                        s.code.minor,
                        if tc < ocolor { "ABOVE" } else { "below" },
                        (lo.x + hi.x) / 2.0,
                        (lo.y + hi.y) / 2.0
                    ));
                }
                println!(
                    "  olive obj {oi} (colour {ocolor}) x obj {ti} sym {} {}.{} (top colour {tc}, {}) overlap {area:.2} m2 at ({:.0},{:.0})",
                    t.symbol.0,
                    s.code.major,
                    s.code.minor,
                    if tc < ocolor {
                        "ABOVE olive"
                    } else {
                        "below olive"
                    },
                    (lo.x + hi.x) / 2.0,
                    (lo.y + hi.y) / 2.0
                );
            }
        }
    }
    println!("--- summary by symbol");
    for ((si, above), (n, a, nd, d)) in hits {
        let s = &map.symbols[si];
        println!(
            "{} sym {si} {}.{} {}: {n} overlaps, {a:.1} m2; {nd} reach >0.5 m inside ({d:.1} m2)",
            if above { "ABOVE" } else { "below" },
            s.code.major,
            s.code.minor,
            s.name
        );
    }
    for d in deep_objs {
        println!("{d}");
    }
    Ok(())
}
