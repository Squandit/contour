//! The ground as it looks without the map drawn on it.
//!
//! The terrain is cut up by what the ground is at each point (the baked
//! ground-type raster: grass, forest floor, paving and so on) into one mesh
//! per kind, and each kind wears its own tiling photo texture with a normal
//! map (see `contour-world` `terrain_layers.rs` for the cutting and
//! `world.rs` for the materials). The cutting and the texture decoding are
//! done here, while the map loads, off the main thread.
//!
//! "Map on the ground" is the other look: the map itself drawn as one big
//! texture ([`terrain_image`]).

use bevy::prelude::{Image, Resource};
use contour_map::Point;
use contour_terrain::Rasters;
use contour_world::{Layer, TerrainChunk, layer_grid, terrain_layer_chunks};

use crate::ground_textures::{GroundTextures, load_ground_textures};
use crate::loaded::{Loaded, TERRAIN_VERTICES};
use crate::world::{CHUNK_M, terrain_image};

/// Whether the terrain that is built has the map drawn on it, so a new run
/// can tell when the player's choice has changed.
#[derive(Resource)]
pub struct TerrainStyle(pub bool);

/// What the terrain is drawn with, made while loading and waiting to be put
/// on the ground.
pub enum TerrainLook {
    /// The map as one texture over the whole terrain.
    Map(Box<Image>),
    /// Natural ground: the terrain cut by ground type, and the photo
    /// textures to cover each kind.
    Natural(Box<NaturalTerrain>),
}

/// The natural look, ready for the world to turn into entities.
pub struct NaturalTerrain {
    pub chunks: Vec<TerrainChunk>,
    pub textures: GroundTextures,
}

/// The terrain look the player asked for: the map on the ground, or natural
/// ground.
pub fn terrain_look(game: &Loaded, map_on_ground: bool) -> TerrainLook {
    if map_on_ground {
        TerrainLook::Map(Box::new(terrain_image(game)))
    } else {
        TerrainLook::Natural(Box::new(natural_terrain(game)))
    }
}

/// The terrain cut by ground type, with its textures read.
fn natural_terrain(game: &Loaded) -> NaturalTerrain {
    eprintln!("cutting the terrain by ground type...");
    let started = std::time::Instant::now();
    let layers = layer_grid(&game.rasters.ground, &game.rasters.speed);
    let chunks = terrain_layer_chunks(&game.heights, &layers, TERRAIN_VERTICES, CHUNK_M);
    let vertices: usize = chunks.iter().map(TerrainChunk::vertex_count).sum();
    let triangles: usize = chunks.iter().map(TerrainChunk::triangle_count).sum();
    let pieces: usize = chunks.iter().map(|c| c.pieces.len()).sum();
    eprintln!(
        "ground: {} chunks, {pieces} meshes, {vertices} vertices, {triangles} triangles, {:?}",
        chunks.len(),
        started.elapsed()
    );
    NaturalTerrain {
        chunks,
        textures: load_ground_textures(),
    }
}

/// The natural colour (sRGB, 0 to 255) of the map's own ground at `p`, where
/// that is grass, forest floor or undergrowth, and `None` where it is paving,
/// water, a building and so on. The land beyond the map's edge fades from
/// this into its own colours, so there's no seam of colour at the edge.
pub fn open_colour(rasters: &Rasters, p: Point) -> Option<[f32; 3]> {
    let (x, y) = rasters.ground.cell_at(p)?;
    Layer::of_raster(*rasters.ground.get(x, y), *rasters.speed.get(x, y)).open_colour()
}
