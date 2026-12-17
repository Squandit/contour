//! Drawing grass and forest floor cover near the camera.
//!
//! `contour-world` scatters the grass as plain instances in 16 m chunks
//! (`Loaded::grass`). Meshes for all of it would be millions of vertices on
//! a bush map, so only the chunks within [`GRASS_VIEW_M`] of the camera
//! have a mesh: a chunk is baked and spawned as one entity when the camera
//! comes near, and despawned when it has gone out of range.
//!
//! Meadow grass is blade strips coloured in their vertices; every other
//! plant (bilberry shrubs, ferns, saplings, tufts, garden ground cover) is a
//! few arched cards with an alpha-cutout picture from one atlas
//! (`plant_textures.rs`). The blades sample a solid white corner of the atlas,
//! so all chunks share one alpha-masked material and one draw each.
//!
//! Clumps shrink to nothing over the last [`contour_world::GRASS_FADE_M`]
//! metres before the edge and have fewer blades far from the eye. Both
//! depend on where the camera is, so a chunk is rebaked once the camera
//! has moved [`REBAKE_M`] since its last bake (chunks nearer than
//! [`STILL_M`] all round look the same wherever the camera is, and are
//! left alone). Rebakes are limited per frame.

use std::collections::HashMap;

use bevy::asset::RenderAssetUsages;
use bevy::camera::primitives::Aabb;
use bevy::camera::visibility::NoAutoAabb;
use bevy::light::NotShadowCaster;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use contour_world::{GRASS_VIEW_M, GrassChunk, GrassMesh, GrassView, bake_grass_chunk};
use std::sync::Arc;

use crate::Game;
use crate::plant_textures::{ALPHA_CUTOFF, plant_image};
use crate::world::{MapScoped, MapWorldBuilt};

/// A chunk is baked again when the camera has moved this far (on the
/// ground) since its last bake.
const REBAKE_M: f32 = 2.0;
/// A chunk whose farthest corner is nearer than this to the camera is all
/// at full detail and size, so moving doesn't change it.
const STILL_M: f32 = 12.0;
/// At most this many chunks are baked in a frame, and no more once the frame
/// has spent [`BAKE_BUDGET`] on it (a thick forest chunk takes several
/// times what a lawn one does), so arriving somewhere grassy doesn't stall.
const BAKES_PER_FRAME: usize = 12;
const BAKE_BUDGET: std::time::Duration = std::time::Duration::from_micros(2500);

/// The grass of the map that is drawn right now.
#[derive(Resource)]
pub struct GrassField {
    material: Handle<StandardMaterial>,
    /// Each chunk that has been baked, by chunk coordinate.
    baked: HashMap<(i32, i32), Baked>,
}

/// One baked chunk: where the camera was, its entity (none when every
/// clump was too far to show) and its plants. The plants are made when the
/// camera comes near (`Grass::chunk`) and kept while it stays, so rebaking
/// the fade as the camera moves doesn't scatter them again.
struct Baked {
    at: Vec2,
    entity: Option<Entity>,
    chunk: Arc<GrassChunk>,
}

pub struct GrassPlugin;

impl Plugin for GrassPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            stream_grass
                .run_if(resource_exists::<MapWorldBuilt>)
                .run_if(resource_exists::<GrassField>),
        );
    }
}

fn bevy_mesh(data: GrassMesh) -> Mesh {
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, data.positions)
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, data.normals)
    .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, data.uvs)
    .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, data.colors)
    .with_inserted_indices(Indices::U32(data.indices))
}

/// Makes the shared material and an empty field, when the map's world is
/// built. A field left from an earlier map is replaced; its chunks went
/// with the rest of the map.
pub fn spawn_grass(
    mut commands: Commands,
    game: Res<Game>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
) {
    if game.grass.chunks.is_empty() {
        commands.remove_resource::<GrassField>();
        return;
    }
    let atlas = plant_image().map(|image| images.add(image));
    let material = materials.add(StandardMaterial {
        base_color_texture: atlas,
        perceptual_roughness: 1.0,
        reflectance: 0.05,
        // Drawn from both sides, but the normals are the same on both (up,
        // like the ground under them), so the back of a card isn't dark.
        double_sided: false,
        cull_mode: None,
        // Cut out: the plants' pictures have see-through gaps.
        alpha_mode: AlphaMode::Mask(ALPHA_CUTOFF),
        ..default()
    });
    commands.insert_resource(GrassField {
        material,
        baked: HashMap::new(),
    });
}

/// How far the nearest and the farthest point of a chunk's box are from
/// the eye along the ground.
fn spans(min: [f32; 3], max: [f32; 3], eye: Vec3) -> (f32, f32) {
    let (lo, hi) = (Vec3::from(min), Vec3::from(max));
    let flat = |v: Vec3| Vec2::new(v.x, v.z);
    let e = flat(eye);
    let nearest = e.clamp(flat(lo), flat(hi)).distance(e);
    let farthest = Vec2::new(
        (e.x - lo.x).abs().max((e.x - hi.x).abs()),
        (e.y - lo.z).abs().max((e.y - hi.z).abs()),
    )
    .length();
    (nearest, farthest)
}

/// Spawns the chunks near the camera, rebakes the ones whose fade or detail
/// has moved on, and drops the ones it has left.
fn stream_grass(
    mut commands: Commands,
    game: Option<Res<Game>>,
    camera: Query<&GlobalTransform, With<Camera3d>>,
    mut field: ResMut<GrassField>,
    mut meshes: ResMut<Assets<Mesh>>,
) {
    // The game is gone for a moment between maps.
    let Some(game) = game else {
        return;
    };
    let Some(eye) = camera.iter().next().map(GlobalTransform::translation) else {
        return;
    };
    let grass = &game.grass;
    let view = GrassView {
        eye: eye.to_array(),
    };
    let here = Vec2::new(eye.x, eye.z);

    // Drop what the camera has left behind.
    field.baked.retain(|&(x, y), baked| {
        let far = grass
            .info(x, y)
            .is_none_or(|c| spans(c.min, c.max, eye).0 >= GRASS_VIEW_M);
        if far && let Some(entity) = baked.entity {
            commands.entity(entity).despawn();
        }
        !far
    });

    // Chunks within reach. Ground north is world -Z.
    let m = grass.chunk_m as f32;
    let (east, north) = (eye.x, -eye.z);
    let range =
        |c: f32| ((c - GRASS_VIEW_M) / m).floor() as i32..=((c + GRASS_VIEW_M) / m).floor() as i32;
    let mut new = Vec::new();
    let mut stale = Vec::new();
    for y in range(north) {
        for x in range(east) {
            let Some(info) = grass.info(x, y) else {
                continue;
            };
            let (nearest, farthest) = spans(info.min, info.max, eye);
            if nearest >= GRASS_VIEW_M {
                continue;
            }
            match field.baked.get(&(x, y)) {
                None => new.push((nearest, (x, y))),
                Some(b) if farthest > STILL_M && b.at.distance(here) >= REBAKE_M => {
                    stale.push((b.at.distance(here), (x, y)));
                }
                Some(_) => {}
            }
        }
    }
    // New chunks nearest first, then the ones moved on the most.
    new.sort_by(|a, b| a.0.total_cmp(&b.0));
    stale.sort_by(|a, b| b.0.total_cmp(&a.0));

    let started = std::time::Instant::now();
    for (_, (x, y)) in new.into_iter().chain(stale).take(BAKES_PER_FRAME) {
        // Always one, so the grass keeps up however thick it is.
        if started.elapsed() > BAKE_BUDGET {
            break;
        }
        let Some(info) = grass.info(x, y) else {
            continue;
        };
        let chunk = match field.baked.get(&(x, y)) {
            Some(b) => b.chunk.clone(),
            None => match grass.chunk(x, y, &game.heights) {
                Some(c) => Arc::new(c),
                None => continue,
            },
        };
        let data = bake_grass_chunk(&chunk, Some(&view));
        let mesh = (!data.indices.is_empty()).then(|| meshes.add(bevy_mesh(data)));
        let old = field.baked.get(&(x, y)).and_then(|b| b.entity);
        let entity = match (old, mesh) {
            (Some(entity), Some(mesh)) => {
                // Swapping the mesh drops the old one.
                commands.entity(entity).insert(Mesh3d(mesh));
                Some(entity)
            }
            (Some(entity), None) => {
                commands.entity(entity).despawn();
                None
            }
            (None, Some(mesh)) => Some(
                commands
                    .spawn((
                        Mesh3d(mesh),
                        MeshMaterial3d(field.material.clone()),
                        // The mesh data is gone from the main world once it
                        // is on the GPU, so the box is set here.
                        Aabb::from_min_max(Vec3::from(info.min), Vec3::from(info.max)),
                        NoAutoAabb,
                        NotShadowCaster,
                        MapScoped,
                    ))
                    .id(),
            ),
            (None, None) => None,
        };
        field.baked.insert(
            (x, y),
            Baked {
                at: here,
                entity,
                chunk,
            },
        );
    }
}
