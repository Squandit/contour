//! Prints every symbol of a map with how many objects use it and what the
//! game makes of it: the rules behaviour, the 3D feature and the vegetation
//! class. Diff the output before and after touching a symbol table to see
//! what changed on a real map.
//!
//! Usage: `cargo run -p contour-world --example symbol_audit -- [map.ocd] [isom|sprint]`
//!
//! The standard is guessed from the scale unless given.
use std::collections::BTreeMap;
use std::path::PathBuf;

use contour_map::{MapStandard, SymbolKind};
use contour_rules::BehaviourTable;
use contour_world::{VegClass, classify};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let path = args.next().map(PathBuf::from).unwrap_or_else(|| {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../maps/local-sprint/map.ocd")
    });
    let map = contour_formats::read_map(&path)?;
    let standard = match args.next().as_deref() {
        Some("isom") => MapStandard::Isom2017,
        Some("sprint") => MapStandard::Issprom2019,
        _ => MapStandard::guess_from_scale(map.scale),
    };
    println!("{} ({standard:?}, 1:{})", path.display(), map.scale);

    // The contour solver reads knoll, depression and pit symbols, so show
    // what it makes of the map: a changed hash means the heights moved.
    let settings = contour_terrain::MapSettings::load_for(&path)?;
    let terrain = contour_terrain::build(&map, &settings.contours, None);
    let (lo, hi) = terrain.heights.min_max();
    let mean = terrain
        .heights
        .data
        .iter()
        .map(|&h| f64::from(h))
        .sum::<f64>()
        / terrain.heights.data.len().max(1) as f64;
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for h in &terrain.heights.data {
        for b in ((h * 1000.0).round() as i64).to_le_bytes() {
            hash = (hash ^ u64::from(b)).wrapping_mul(0x100_0000_01b3);
        }
    }
    let placed = terrain.line_heights.iter().flatten().count();
    println!(
        "heights: {}x{} cells, min {lo:.2} max {hi:.2} mean {mean:.3}, {placed}/{} contour lines placed, hash {hash:016x}",
        terrain.heights.width,
        terrain.heights.height,
        terrain.line_heights.len()
    );

    let table = BehaviourTable::new(&map, standard, &BTreeMap::new())?;
    let mut counts = vec![0usize; map.symbols.len()];
    for obj in &map.objects {
        counts[obj.symbol.0 as usize] += 1;
    }
    let mut order: Vec<usize> = (0..map.symbols.len()).collect();
    order.sort_by_key(|&i| (map.symbols[i].code.major, map.symbols[i].code.minor));
    for i in order {
        let sym = &map.symbols[i];
        let shape = match sym.kind {
            SymbolKind::Point(_) => "point",
            SymbolKind::Line(_) => "line",
            SymbolKind::Area(_) => "area",
            SymbolKind::Text(_) => "text",
            SymbolKind::Unsupported => "other",
        };
        let behaviour = match table.get(contour_map::SymbolId(i as u32)) {
            Some(b) => format!(
                "speed {:.2} {:?} dsq {} {:?} vis {:.2} w {:.2}",
                b.speed, b.passable, b.dsq, b.ground, b.visibility, b.width_m
            ),
            None => "-".to_string(),
        };
        let feature = classify(standard, sym.code, &sym.kind)
            .map(|f| format!("{f:?}"))
            .unwrap_or_else(|| "-".to_string());
        let veg = if matches!(sym.kind, SymbolKind::Area(_)) {
            VegClass::from_code(standard, sym.code.major)
                .map(|c| c.name())
                .unwrap_or("-")
        } else {
            "-"
        };
        println!(
            "{:>3}.{:<3} {:<5} {}{:>5}x | {} | feature {} | veg {} | {}",
            sym.code.major,
            sym.code.minor,
            shape,
            if sym.hidden { "H " } else { "  " },
            counts[i],
            behaviour,
            feature,
            veg,
            sym.name
        );
    }
    Ok(())
}
