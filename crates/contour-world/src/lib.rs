//! Builds the 3D world from a map and its height grid, as plain data.
//!
//! Terrain becomes a grid mesh, buildings and canopies are extruded from
//! their outlines, walls and fences from their lines, and point symbols
//! (trees, bushes, poles, boulders) become instances placed on the ground.
//! The game uploads the result as meshes. No Bevy here.
//!
//! The land beyond the map's edge is made up by [`build_surroundings`]: ground
//! rings that get coarser with distance, and trees, so the world doesn't end
//! in a cliff.
//!
//! Forests are separate: [`build_forest`] scatters trees and undergrowth over
//! the vegetation areas (see [`vegetation`]), and [`bake_forest`] merges them
//! into a few thousand low-poly meshes (see [`forest_mesh`]).
//!
//! All output uses Bevy's Y-up convention: a ground point (east, north) at
//! height `h` sits at world position `(east, h, -north)`, in metres.
//! Triangles are counter-clockwise seen from outside.

pub mod arm;
pub mod body;
pub mod boulder;
pub mod build;
pub mod features;
pub mod forest_mesh;
pub mod gait;
pub mod grass;
pub mod ground_layers;
pub mod mesh;
pub mod passages;
pub mod picnic_table;
pub mod plants;
pub mod rig;
pub mod shots;
pub mod sky;
pub mod stairs;
pub mod surroundings;
pub mod sweep;
pub mod tape;
pub mod terrain;
pub mod terrain_layers;
pub mod town;
pub mod town_map;
pub mod tree_atlas;
pub mod triangulate;
pub mod trunks;
pub mod vegetation;
pub mod xform;

pub use boulder::{VARIANTS as BOULDER_VARIANTS, boulder_mesh, variant_for as boulder_variant};
pub use build::{
    GRATE_CELL_M, Instance, WALL_STYLES, WallStyle, World, build_world, build_world_with,
    grate_texture,
};
pub use features::{Feature, Sizes, classify};
pub use forest_mesh::{
    BakeStats, ColoredMesh, ForestLayer, ForestMaterial, ForestMeshes, ForestPiece, Lod,
    bake_chunk_near, bake_forest, bake_forest_at, shape_count, tree_meshes,
};
pub use grass::{
    Clump, ClumpKind, Floor, GRASS_FADE_M, GRASS_KINDS, GRASS_VIEW_M, Grass, GrassChunk,
    GrassConfig, GrassStats, build_grass, floor_of, plant_beds,
};
pub use ground_layers::{LAYER_COUNT, Layer, LayerLook, ROUGH_BELOW, layer_grid, tint};
pub use mesh::{MeshData, to_world};
pub use passages::BedPassages;
pub use picnic_table::picnic_table_mesh;
pub use plants::{ATLAS_PX, GrassMesh, GrassView, bake_grass_chunk};
pub use shots::{Shot, ShotKind, plan_shots};
pub use sky::{SkyLook, ambient_cubemap, sky_cubemap, sun_direction};
pub use stairs::{
    StairClue, Stairway, find_stairways, level_and_build, level_and_build_with, level_stairways,
    stairs_mesh, stairs_mesh_on,
};
pub use surroundings::{
    GroundTile, RingInfo, Setting, Surface, Surroundings, SurroundingsConfig, SurroundingsStats,
    build_surroundings, build_surroundings_for, seed_for,
};
pub use tape::{Tape, TapeSizes, build_tape, build_tape_from_lines, is_boundary_symbol};
pub use terrain::{terrain_chunks, terrain_lattice_step, terrain_mesh};
pub use terrain_layers::{EDGE_MIN, Role, TerrainChunk, TerrainPiece, terrain_layer_chunks};
pub use town::{
    BUILD_CLEAR_M, DETAIL_VIEW_M, RING_OUTER_M, TOWN_VIEW_M, Town, TownConfig, TownLayer,
    TownPiece, TownStats, build_town,
};
pub use town_map::{Exit, MapLayout, read_layout};
pub use triangulate::{Polygon, Triangulation, polygons, triangulate, triangulate_polygon};
pub use trunks::TrunkIndex;
pub use vegetation::{
    Chunk, ClassStats, Forest, ForestConfig, ForestKind, ForestStats, KeepClear, VegClass,
    build_forest, build_forest_with,
};
