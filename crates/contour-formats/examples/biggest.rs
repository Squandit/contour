//! Prints the largest area objects with their centres, for picking marks.
use contour_map::{Geometry, SymbolKind};

fn main() {
    let path = std::env::args().nth(1).expect("map path");
    let map = contour_formats::read_map(&path).unwrap();
    let mut areas = Vec::new();
    for obj in &map.objects {
        let sym = map.symbol(obj.symbol);
        if let (SymbolKind::Area(_), Geometry::Path(p)) = (&sym.kind, &obj.geometry) {
            let b = p.bounds();
            areas.push((b.width() * b.height(), sym.code, sym.name.clone(), b));
        }
    }
    areas.sort_by(|a, b| b.0.total_cmp(&a.0));
    for (a, code, name, b) in areas.iter().take(8) {
        println!(
            "{code} {name}: {a:.0} mm2, centre ({:.1}, {:.1})",
            (b.min.x + b.max.x) / 2.0,
            (b.min.y + b.max.y) / 2.0
        );
    }
}
