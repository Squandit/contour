//! `contour terrain`: solve heights and draw them for checking.

use std::path::Path;

use contour_map::Point;
use contour_terrain::{Grid, MapSettings};
use tiny_skia as sk;

pub fn run(
    map_path: &Path,
    out: &Path,
    interval: Option<f64>,
    cell: Option<f64>,
) -> Result<(), Box<dyn std::error::Error>> {
    let map = contour_formats::read_map(map_path)?;
    let mut settings = MapSettings::load_for(map_path)?;
    if let Some(i) = interval {
        settings.contours.interval = i;
    }
    let terrain = contour_terrain::build(&map, &settings.contours, cell);
    let g = &terrain.heights;
    let (lo, hi) = g.min_max();
    let k = map.metres_per_mm();

    println!(
        "{} contour lines, interval {} m, grid {}x{} at {:.1} m",
        terrain.report.lines, settings.contours.interval, g.width, g.height, g.cell
    );
    println!("heights {lo:.1} to {hi:.1} m");
    if terrain.report.conflicts > 0 {
        println!(
            "{} neighbour pairs disagreed with the solution",
            terrain.report.conflicts
        );
    }
    for grp in &terrain.report.groups {
        println!(
            "group {}: {} lines, {:.0} to {:.0} m, around map ({:.0}, {:.0}) mm, direction {}{}",
            grp.number,
            grp.lines,
            grp.lowest,
            grp.highest,
            grp.centre.x / k,
            grp.centre.y / k,
            if grp.direction_from_clues {
                "from map clues"
            } else {
                "GUESSED (mark a top or bottom in the settings file)"
            },
            if grp.flipped { ", flipped" } else { "" },
        );
    }

    let image = draw(g, &terrain, lo, hi);
    image.save_png(out)?;
    println!("wrote {}", out.display());
    Ok(())
}

/// Shaded relief with a height tint, contour lines on top, and markers on
/// the highest (up triangle) and lowest (down triangle) points.
fn draw(g: &Grid<f32>, terrain: &contour_terrain::Terrain, lo: f32, hi: f32) -> sk::Pixmap {
    // Two pixels per cell keeps small maps readable.
    let px = 2usize;
    let (w, h) = (g.width * px, g.height * px);
    let mut pixmap = sk::Pixmap::new(w as u32, h as u32).expect("non-empty grid");
    let range = (hi - lo).max(0.01);
    let light = {
        let (az, alt) = (315f32.to_radians(), 45f32.to_radians());
        [az.sin() * alt.cos(), az.cos() * alt.cos(), alt.sin()]
    };
    let data = pixmap.data_mut();
    for y in 0..g.height {
        for x in 0..g.width {
            let v = *g.get(x, y);
            let dzdx = (*g.get((x + 1).min(g.width - 1), y) - *g.get(x.saturating_sub(1), y))
                / (2.0 * g.cell as f32);
            let dzdy = (*g.get(x, (y + 1).min(g.height - 1)) - *g.get(x, y.saturating_sub(1)))
                / (2.0 * g.cell as f32);
            // Exaggerate relief so gentle sprint slopes still show.
            let ex = 4.0;
            let n = [-dzdx * ex, -dzdy * ex, 1.0];
            let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
            let shade =
                ((n[0] * light[0] + n[1] * light[1] + n[2] * light[2]) / len).clamp(0.0, 1.0);
            let t = (v - lo) / range;
            // Low green to high brown.
            let tint = [
                0.35 + 0.45 * t,
                0.55 + 0.15 * t - 0.25 * t * t,
                0.30 + 0.05 * t,
            ];
            let c: Vec<u8> = tint
                .iter()
                .map(|ch| ((ch * (0.45 + 0.55 * shade)) * 255.0).clamp(0.0, 255.0) as u8)
                .collect();
            for dy in 0..px {
                for dx in 0..px {
                    // Grid y grows north; image y grows down.
                    let iy = (g.height - 1 - y) * px + dy;
                    let i = (iy * w + x * px + dx) * 4;
                    data[i..i + 4].copy_from_slice(&[c[0], c[1], c[2], 255]);
                }
            }
        }
    }

    let to_px = |p: Point| {
        let (fx, fy) = g.cell_coords(p);
        (
            (fx as f32 + 0.5) * px as f32,
            ((g.height as f64 - 1.0 - fy) as f32 + 0.5) * px as f32,
        )
    };
    let mut paint = sk::Paint {
        anti_alias: true,
        ..sk::Paint::default()
    };
    let stroke = sk::Stroke {
        width: 1.5,
        ..sk::Stroke::default()
    };
    for (line, height) in terrain.lines.iter().zip(&terrain.line_heights) {
        let mut b = sk::PathBuilder::new();
        for (i, p) in line.points.iter().enumerate() {
            let (x, y) = to_px(*p);
            if i == 0 {
                b.move_to(x, y);
            } else {
                b.line_to(x, y);
            }
        }
        match height {
            Some(_) => paint.set_color_rgba8(120, 60, 20, 255),
            None => paint.set_color_rgba8(220, 0, 0, 255),
        }
        if let Some(path) = b.finish() {
            pixmap.stroke_path(&path, &paint, &stroke, sk::Transform::identity(), None);
        }
    }

    // Mark the highest and lowest cells.
    let (mut top, mut bottom) = ((0, 0, f32::NEG_INFINITY), (0, 0, f32::INFINITY));
    for y in 0..g.height {
        for x in 0..g.width {
            let v = *g.get(x, y);
            if v > top.2 {
                top = (x, y, v);
            }
            if v < bottom.2 {
                bottom = (x, y, v);
            }
        }
    }
    for ((x, y, _), up, color) in [(top, true, [200, 0, 0]), (bottom, false, [0, 60, 200])] {
        let (cx, cy) = to_px(g.position(x, y));
        let s = 10.0f32;
        let mut b = sk::PathBuilder::new();
        let dir = if up { -1.0 } else { 1.0 };
        b.move_to(cx, cy + dir * s);
        b.line_to(cx - s, cy - dir * s * 0.6);
        b.line_to(cx + s, cy - dir * s * 0.6);
        b.close();
        paint.set_color_rgba8(color[0], color[1], color[2], 255);
        if let Some(path) = b.finish() {
            pixmap.fill_path(
                &path,
                &paint,
                sk::FillRule::Winding,
                sk::Transform::identity(),
                None,
            );
        }
    }
    pixmap
}
