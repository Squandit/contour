//! What cutting a map's terrain by ground type costs: vertices, triangles and
//! meshes before and after, and how much of the ground each layer covers.
//!
//! It bakes the ground and speed rasters the way the game does (see
//! `Loaded::load`), makes the plain terrain chunks and the layered ones with
//! the game's vertex budget and chunk size, and prints both.
//!
//! Usage: `cargo run --release -p contour-world --example terrain_layers -- [map.ocd ...]`
//! (with no map: the sprint test map and Puit de Laven).
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Instant;

use contour_map::{MapStandard, Rect, SymbolId};
use contour_rules::{BehaviourTable, effect_of, unmapped_effect};
use contour_terrain::{MapSettings, bake};
use contour_world::{
    Layer, Role, Sizes, layer_grid, level_and_build, terrain_chunks, terrain_layer_chunks,
};

/// The game's terrain vertex budget and chunk size (`TERRAIN_VERTICES` in
/// `loaded.rs`, `CHUNK_M` in `world.rs`).
const TERRAIN_VERTICES: usize = 1_500_000;
const CHUNK_M: f64 = 100.0;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut paths: Vec<PathBuf> = std::env::args().skip(1).map(PathBuf::from).collect();
    if paths.is_empty() {
        let maps = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../maps");
        paths = vec![
            maps.join("local-sprint/map.ocd"),
            maps.join("puit-de-laven/map.ocd"),
        ];
    }
    for path in paths {
        report(&path)?;
    }
    Ok(())
}

fn report(path: &PathBuf) -> Result<(), Box<dyn std::error::Error>> {
    println!("\n{}", path.display());
    let map = contour_formats::read_map(path)?;
    let standard = MapStandard::guess_from_scale(map.scale);
    let settings = MapSettings::load_for(path)?;
    let mut heights = contour_terrain::build(&map, &settings.contours, None).heights;
    level_and_build(&map, &mut heights, standard);
    let table = BehaviourTable::new(&map, standard, &BTreeMap::new())?;
    let sizes = Sizes::DEFAULT;
    let ground_effect = |id: SymbolId| {
        let s = map.symbol(id);
        if sizes.jump_height(standard, s.code, &s.kind).is_some() {
            None
        } else {
            table.get(id).map(effect_of)
        }
    };
    let rasters = bake(&map, &heights, unmapped_effect(standard), &ground_effect);
    let (w, h) = (heights.width, heights.height);
    println!(
        "grid {w} x {h} cells of {} m ({:.0} x {:.0} m)",
        heights.cell,
        w as f64 * heights.cell,
        h as f64 * heights.cell
    );

    let layers = layer_grid(&rasters.ground, &rasters.speed);
    let mut cells = [0usize; contour_world::LAYER_COUNT];
    for &l in &layers.data {
        cells[usize::from(l).min(cells.len() - 1)] += 1;
    }
    let total = layers.data.len() as f64;
    for l in Layer::ALL {
        let share = cells[l.index()] as f64 / total * 100.0;
        if share >= 0.05 {
            println!("  {:<12} {share:5.1} % of the ground", format!("{l:?}"));
        }
    }

    let area = Rect {
        min: heights.origin,
        max: heights.position(w - 1, h - 1),
    };
    let started = Instant::now();
    let plain = terrain_chunks(&heights, area, TERRAIN_VERTICES, CHUNK_M);
    let plain_time = started.elapsed();
    let plain_vertices: usize = plain.iter().map(|m| m.vertex_count()).sum();
    let plain_triangles: usize = plain.iter().map(|m| m.triangle_count()).sum();

    let started = Instant::now();
    let cut = terrain_layer_chunks(&heights, &layers, TERRAIN_VERTICES, CHUNK_M);
    let cut_time = started.elapsed();
    let vertices: usize = cut.iter().map(|c| c.vertex_count()).sum();
    let triangles: usize = cut.iter().map(|c| c.triangle_count()).sum();
    let meshes: usize = cut.iter().map(|c| c.pieces.len()).sum();
    println!(
        "before: {} chunks, {plain_vertices} vertices, {plain_triangles} triangles ({plain_time:?})",
        plain.len()
    );
    println!(
        "after:  {} chunks, {meshes} meshes, {vertices} vertices, {triangles} triangles ({cut_time:?})",
        cut.len()
    );
    for edge in [false, true] {
        let (mut v, mut t, mut n) = (0, 0, 0);
        for piece in cut
            .iter()
            .flat_map(|c| &c.pieces)
            .filter(|p| matches!(p.role, Role::Edge { .. }) == edge)
        {
            v += piece.vertex_count();
            t += piece.triangle_count();
            n += 1;
        }
        let name = if edge { "Edge" } else { "Base" };
        println!("  {name}: {n} meshes, {v} vertices, {t} triangles");
    }
    // Memory: position, normal and colour for every vertex.
    let bytes: usize = cut
        .iter()
        .flat_map(|c| &c.pieces)
        .map(|p| p.vertex_count() * (12 + 12 + 16) + p.indices.len() * 4)
        .sum();
    let before = plain_vertices * (12 + 12 + 8) + plain_triangles * 12;
    println!(
        "vertex data: {:.0} MB before, {:.0} MB after",
        before as f64 / 1e6,
        bytes as f64 / 1e6,
    );
    Ok(())
}
