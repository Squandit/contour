//! Red and white tape on posts along every uncrossable boundary: the ones
//! the course setter drew and the map's own boundary lines.

use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use contour_world::{MeshData, build_tape};

use crate::Game;
use crate::world::MapScoped;

/// Converts plain mesh data from `contour-world` to a Bevy mesh.
fn mesh_from(data: &MeshData) -> Mesh {
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, data.positions.clone())
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, data.normals.clone())
    .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, data.uvs.clone())
    .with_inserted_indices(Indices::U32(data.indices.clone()))
}

/// A plain, matt material that shows both faces, since the tape is a single
/// thin strip.
fn flat(color: Color) -> StandardMaterial {
    StandardMaterial {
        base_color: color,
        perceptual_roughness: 0.9,
        reflectance: 0.1,
        double_sided: true,
        cull_mode: None,
        ..default()
    }
}

/// Built with the rest of the map's world (see `crate::world`).
pub fn spawn_tape(
    mut commands: Commands,
    game: Res<Game>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let tape = build_tape(
        &game.map,
        &game.heights,
        game.standard,
        &game.event.boundaries,
    );
    if tape.is_empty() {
        return;
    }
    eprintln!(
        "boundary tape: {:.0} m on {} posts",
        tape.length_m, tape.post_count
    );
    let parts = [
        (&tape.posts, Color::srgb(0.85, 0.85, 0.82)),
        (&tape.red, Color::srgb(0.85, 0.08, 0.06)),
        (&tape.white, Color::srgb(0.96, 0.96, 0.96)),
    ];
    for (data, color) in parts {
        if data.is_empty() {
            continue;
        }
        commands.spawn((
            Mesh3d(meshes.add(mesh_from(data))),
            MeshMaterial3d(materials.add(flat(color))),
            MapScoped,
        ));
    }
}
