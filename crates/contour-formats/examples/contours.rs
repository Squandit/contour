//! Lists contour-related objects in a map, for working on the height solver.
use contour_map::{Geometry, SymbolKind};

fn main() {
    let path = std::env::args().nth(1).expect("map path");
    let map = contour_formats::read_map(&path).unwrap();
    for obj in &map.objects {
        let sym = map.symbol(obj.symbol);
        if !(101..=117).contains(&sym.code.major) && sym.code.major != 603 {
            continue;
        }
        let kind = match sym.kind {
            SymbolKind::Line(_) => "line",
            SymbolKind::Point(_) => "point",
            SymbolKind::Area(_) => "area",
            _ => "other",
        };
        match &obj.geometry {
            Geometry::Path(p) => {
                for sp in &p.subpaths {
                    let pts = sp.flatten(0.05);
                    let len: f64 = pts.windows(2).map(|w| w[0].distance(w[1])).sum();
                    println!(
                        "{} {kind} closed={} len={len:.1}mm start=({:.1},{:.1}) end=({:.1},{:.1})",
                        sym.code,
                        sp.closed,
                        sp.start.x,
                        sp.start.y,
                        sp.end().x,
                        sp.end().y
                    );
                }
            }
            Geometry::Point(p) => println!("{} {kind} at ({:.1},{:.1})", sym.code, p.x, p.y),
            Geometry::Text { text, .. } => println!("{} text {text}", sym.code),
        }
    }
    let b = map.terrain_bounds();
    println!(
        "terrain bounds ({:.1},{:.1})-({:.1},{:.1})",
        b.min.x, b.min.y, b.max.x, b.max.y
    );
}
