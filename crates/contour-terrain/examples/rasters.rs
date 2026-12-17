//! Bakes the sprint test map's rasters with stand-in symbol effects and writes them
//! as PNGs for checking by eye.
//!
//! `cargo run -p contour-terrain --example rasters [out-dir]`
//!
//! Writes `speed.png` (darker is slower, blocked cells red), `blocked.png`
//! and `forbidden.png` (black where set). North is up.

use std::path::{Path, PathBuf};
use std::time::Instant;

use contour_map::{Map, SymbolId};
use contour_terrain::{Grid, MapSettings, SymbolEffect};
use tiny_skia::Pixmap;

const OPEN: SymbolEffect = SymbolEffect {
    speed: 0.9,
    ground: 3,
    visibility: 1.0,
    dsq: false,
    blocking: false,
    width_m: 0.0,
    clear_height_m: 0.0,
};

/// A stand-in for the real symbol table, enough for a sprint map.
fn effect(map: &Map, id: SymbolId) -> Option<SymbolEffect> {
    let e = match map.symbol(id).code.major {
        521 => SymbolEffect {
            speed: 0.0,
            blocking: true,
            ..OPEN
        },
        515 | 518 => SymbolEffect {
            blocking: true,
            dsq: true,
            width_m: 0.3,
            ..OPEN
        },
        520 | 709 => SymbolEffect { dsq: true, ..OPEN },
        501 => SymbolEffect {
            speed: 1.0,
            ground: 1,
            ..OPEN
        },
        401 => SymbolEffect {
            speed: 0.95,
            ground: 2,
            ..OPEN
        },
        417 => SymbolEffect {
            blocking: true,
            width_m: 0.4,
            ..OPEN
        },
        _ => return None,
    };
    Some(e)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let out = PathBuf::from(std::env::args().nth(1).unwrap_or_else(|| ".".into()));
    let map_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../maps/local-sprint/map.ocd");
    let map = contour_formats::read_map(&map_path)?;
    let settings = MapSettings::load_for(&map_path)?;
    let terrain = contour_terrain::build(&map, &settings.contours, Some(1.0));
    let heights = &terrain.heights;

    let fx = |id| effect(&map, id);
    let t = Instant::now();
    let r = contour_terrain::bake(&map, heights, OPEN, &fx);
    println!(
        "baked {}x{} cells at {} m in {:?}",
        heights.width,
        heights.height,
        heights.cell,
        t.elapsed()
    );

    std::fs::create_dir_all(&out)?;
    let speed = image(&r.speed, |x, y| {
        if *r.blocked.get(x, y) {
            [200, 40, 40]
        } else {
            let v = (r.speed.get(x, y).clamp(0.0, 1.0) * 255.0) as u8;
            [v, v, v]
        }
    });
    let mask = |g: &Grid<bool>| image(g, |x, y| if *g.get(x, y) { [0; 3] } else { [255; 3] });
    for (name, img) in [
        ("speed.png", speed),
        ("blocked.png", mask(&r.blocked)),
        ("forbidden.png", mask(&r.forbidden)),
    ] {
        let path = out.join(name);
        img.save_png(&path)?;
        println!("wrote {}", path.display());
    }
    Ok(())
}

/// One pixel per cell, north up.
fn image<T>(g: &Grid<T>, colour: impl Fn(usize, usize) -> [u8; 3]) -> Pixmap {
    let mut img = Pixmap::new(g.width as u32, g.height as u32).expect("non-empty grid");
    let data = img.data_mut();
    for y in 0..g.height {
        let row = g.height - 1 - y;
        for x in 0..g.width {
            let [r, gr, b] = colour(x, y);
            let i = (row * g.width + x) * 4;
            data[i..i + 4].copy_from_slice(&[r, gr, b, 255]);
        }
    }
    img
}
