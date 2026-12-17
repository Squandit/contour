//! Writes a map's terrain, buildings, walls, fences and canopies to a
//! Wavefront .obj file, to look at in Blender or any mesh viewer.
//!
//! Usage: `cargo run -p contour-world --example export_obj -- [map.ocd] [out.obj]`
//! (defaults to the sprint test map in `maps/local-sprint/` and `world.obj`). Contour settings
//! beside the map (`map.contour.toml`) are used. Y is up, in metres.

use std::fmt::Write as _;
use std::path::PathBuf;

use contour_map::{MapStandard, Point, Rect};
use contour_terrain::MapSettings;
use contour_world::{MeshData, build_world, terrain_mesh};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let map_path = args.next().map(PathBuf::from).unwrap_or_else(|| {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../maps/local-sprint/map.ocd")
    });
    let out_path = args.next().unwrap_or_else(|| "world.obj".to_string());

    let map = contour_formats::read_map(&map_path)?;
    let settings = MapSettings::load_for(&map_path)?;
    let heights = contour_terrain::build(&map, &settings.contours, None).heights;
    let standard = MapStandard::guess_from_scale(map.scale);
    let world = build_world(&map, &heights, standard);

    let half = heights.cell / 2.0;
    let far = heights.position(
        heights.width.saturating_sub(1),
        heights.height.saturating_sub(1),
    );
    let area = Rect {
        min: Point::new(heights.origin.x - half, heights.origin.y - half),
        max: Point::new(far.x + half, far.y + half),
    };
    let terrain = terrain_mesh(&heights, area, 250_000);

    let mut obj = String::from("# contour world export, Y up, metres\n");
    let mut base = 1;
    for (name, mesh) in [
        ("terrain", &terrain),
        ("buildings", &world.buildings),
        ("walls", &world.walls),
        ("fences", &world.fences),
        ("canopies", &world.canopies),
    ] {
        write_object(&mut obj, name, mesh, &mut base);
    }
    std::fs::write(&out_path, obj)?;
    println!(
        "wrote {out_path} (meshes only; {} trees, {} bushes, {} poles, {} boulders are instances)",
        world.trees.len(),
        world.bushes.len(),
        world.poles.len(),
        world.boulders.len()
    );
    Ok(())
}

/// Appends one mesh as an object. `base` is the next vertex number (OBJ
/// counts from 1 across the whole file).
fn write_object(out: &mut String, name: &str, mesh: &MeshData, base: &mut usize) {
    if mesh.is_empty() {
        return;
    }
    let _ = writeln!(out, "o {name}");
    for p in &mesh.positions {
        let _ = writeln!(out, "v {} {} {}", p[0], p[1], p[2]);
    }
    for uv in &mesh.uvs {
        let _ = writeln!(out, "vt {} {}", uv[0], 1.0 - uv[1]);
    }
    for n in &mesh.normals {
        let _ = writeln!(out, "vn {} {} {}", n[0], n[1], n[2]);
    }
    for t in mesh.indices.as_chunks::<3>().0 {
        let [a, b, c] = t.map(|i| i as usize + *base);
        let _ = writeln!(out, "f {a}/{a}/{a} {b}/{b}/{b} {c}/{c}/{c}");
    }
    *base += mesh.positions.len();
}
