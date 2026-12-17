//! Draws every description symbol to a PNG chart, in the order of the IOF
//! 2018 specification, to check them against its tables.
//!
//! cargo run -p contour-render --example description_symbols -- out.png [cell_px] [columns]

use contour_render::{SYMBOL_TABLE, SymbolColumn, draw_line_symbol, draw_symbol};
use tiny_skia as sk;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(out) = args.first() else {
        return Err("usage: description_symbols <out.png> [cell_px] [columns]".into());
    };
    let cell: f32 = args.get(1).and_then(|c| c.parse().ok()).unwrap_or(111.0);
    let columns: u32 = args.get(2).and_then(|c| c.parse().ok()).unwrap_or(10);

    // The whole-line symbols belong to the sheet, not to one box.
    let boxes: Vec<_> = SYMBOL_TABLE
        .iter()
        .filter(|e| e.2 != SymbolColumn::Line)
        .collect();
    let rows = (boxes.len() as u32).div_ceil(columns);
    let pad = 4.0;
    let side = cell + 2.0 * pad;
    let mut pixmap = sk::Pixmap::new((columns as f32 * side) as u32, (rows as f32 * side) as u32)
        .ok_or("empty chart")?;
    pixmap.fill(sk::Color::WHITE);
    let mut frame = sk::Paint::default();
    frame.set_color_rgba8(190, 190, 190, 255);
    for (i, (code, spec, ..)) in boxes.iter().enumerate() {
        let (col, row) = ((i as u32 % columns) as f32, (i as u32 / columns) as f32);
        let (x, y) = (col * side + pad, row * side + pad);
        if let Some(rect) = sk::Rect::from_xywh(x, y, cell, cell) {
            let path = sk::PathBuilder::from_rect(rect);
            pixmap.stroke_path(
                &path,
                &frame,
                &sk::Stroke {
                    width: 1.0,
                    ..sk::Stroke::default()
                },
                sk::Transform::identity(),
                None,
            );
        }
        draw_symbol(&mut pixmap, code, (x + cell / 2.0, y + cell / 2.0), cell);
        // The spec's number, in the corner (an unknown code is drawn as text).
        draw_symbol(
            &mut pixmap,
            &format!("s{spec}"),
            (x + cell * 0.12, y + cell * 0.1),
            cell * 0.3,
        );
    }
    pixmap.save_png(out)?;
    println!("{out}: {}x{}", pixmap.width(), pixmap.height());

    // The whole-line symbols, one row each, eight boxes wide, beside the
    // chart as "<out>.lines.png".
    let lines: Vec<_> = SYMBOL_TABLE
        .iter()
        .filter(|e| e.2 == SymbolColumn::Line)
        .collect();
    let box_px = cell * 0.6;
    let mut strip = sk::Pixmap::new((8.0 * box_px) as u32, (lines.len() as f32 * box_px) as u32)
        .ok_or("empty chart")?;
    strip.fill(sk::Color::WHITE);
    for (i, (code, _, _, _)) in lines.iter().enumerate() {
        let y = (i as f32 + 0.5) * box_px;
        // A distance, where the symbol has a gap for one.
        let metres = (!matches!(*code, "13.3" | "13.4")).then_some(150.0);
        draw_line_symbol(&mut strip, code, (4.0 * box_px, y), box_px, metres);
    }
    let lines_out = format!("{out}.lines.png");
    strip.save_png(&lines_out)?;
    println!("{lines_out}: {}x{}", strip.width(), strip.height());
    Ok(())
}
