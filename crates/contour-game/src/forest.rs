//! Drawing the forest of a bush map: trees and undergrowth in the world.
//!
//! `contour-world` scatters the plants and bakes each 64 m chunk into
//! meshes with the instance transforms already in the vertices: per chunk
//! and layer, one mesh for each material (four barks, conifer foliage,
//! broadleaf foliage, plain vertex colours). That is the far version of the
//! forest, built on the loading task. The meshes wait in [`PendingForest`]
//! until the map's world is built, and each piece is one entity with its
//! culling box set by hand.
//!
//! The near version is built on demand, like the grass. Chunks within
//! [`NEAR_M`] of the camera are baked again at full detail (ten-sided
//! trunks with root flare, hundreds of leaf cards, needle sprays in
//! tiers) on the task pool, and spawned beside the far pieces of the same
//! chunk, which are then hidden. A chunk further than [`NEAR_DROP_M`] goes
//! back to its far version and the near entities are despawned. Both
//! versions are made from the same per-tree numbers, so the swap changes the
//! detail, not the tree.
//!
//! A system hides chunks far from the camera: trees beyond [`TREE_VIEW_M`]
//! and undergrowth beyond [`UNDERGROWTH_VIEW_M`]. The haze (see
//! `crate::haze`) is thick by then, so the far edge of the forest fades rather than
//! popping.
//!
//! Materials: barks are opaque and tile; the two foliage atlases are cut
//! out (alpha mask) with mips that keep their coverage (see
//! `crate::tree_textures`). All carry vertex colours too, which give each
//! tree its tint and darken the inside of crowns.
//!
//! Trunks are solid through `contour_world::TrunkIndex`, used in `sim.rs`.

use std::collections::HashMap;

use bevy::asset::RenderAssetUsages;
use bevy::camera::primitives::Aabb;
use bevy::camera::visibility::NoAutoAabb;
use bevy::light::NotShadowCaster;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use bevy::tasks::futures::check_ready;
use bevy::tasks::{AsyncComputeTaskPool, Task};
use contour_world::{
    ForestLayer, ForestMaterial, ForestMeshes, ForestPiece, bake_chunk_near, bake_forest,
};

use crate::Game;
use crate::loaded::Loaded;
use crate::tree_textures::{ALPHA_CUTOFF, tree_image, tree_normal_image};
use crate::world::{MapScoped, MapWorldBuilt};

/// Chunks of trees farther than this from the camera are hidden, in metres.
pub const TREE_VIEW_M: f32 = 250.0;
/// Chunks of undergrowth farther than this are hidden, in metres.
pub const UNDERGROWTH_VIEW_M: f32 = 80.0;
/// A chunk whose nearest point is closer than this to the camera gets its
/// detailed version, in metres.
pub const NEAR_M: f32 = 55.0;
/// A chunk goes back to its far version once its nearest point is beyond
/// this. The gap to [`NEAR_M`] stops a chunk flipping back and forth.
pub const NEAR_DROP_M: f32 = 75.0;
/// At most this many chunks are being baked at once.
const BAKES_AT_ONCE: usize = 3;
/// At most this many baked chunks are spawned in a frame (the upload of
/// their meshes is the cost).
const SPAWNS_PER_FRAME: usize = 1;
/// Frames a chunk's detailed meshes are on show before its far version is
/// hidden, so the GPU has them when the far ones go.
const SWAP_DELAY_FRAMES: u32 = 3;

/// Which forest a chunk is from: the map's own, or the trees beyond its
/// edge (their chunk coordinates can repeat the map's).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Source {
    Map,
    Beyond,
}

/// A chunk of one forest.
type ChunkKey = (Source, i32, i32);

/// One layer and material of one chunk, as a mesh ready to spawn.
pub struct PendingPiece {
    mesh: Mesh,
    min: Vec3,
    max: Vec3,
    layer: ForestLayer,
    material: ForestMaterial,
    key: ChunkKey,
}

/// The forest's far meshes, built while loading and spawned with the map's
/// world.
#[derive(Resource)]
pub struct PendingForest(pub Vec<PendingPiece>);

/// What a forest piece is, for hiding it by distance and by level of
/// detail.
#[derive(Component)]
struct ForestChunk {
    min: Vec3,
    max: Vec3,
    view_m: f32,
    key: ChunkKey,
    /// Whether this is a detailed piece rather than a far one.
    near: bool,
}

/// The materials, one for each [`ForestMaterial`]. Made once: the textures
/// take a moment to decode.
#[derive(Resource)]
pub struct ForestMaterials([Handle<StandardMaterial>; ForestMaterial::COUNT]);

/// The detailed chunks, baking or on show.
#[derive(Resource, Default)]
struct NearForest {
    chunks: HashMap<ChunkKey, NearChunk>,
    frame: u32,
}

enum NearChunk {
    Baking(Task<Vec<PendingPiece>>),
    /// On show since this frame.
    Shown {
        entities: Vec<Entity>,
        since: u32,
    },
}

impl NearForest {
    /// Whether the detailed version of a chunk has been on show long
    /// enough for its far version to go.
    fn covers(&self, key: ChunkKey) -> bool {
        matches!(
            self.chunks.get(&key),
            Some(NearChunk::Shown { since, .. }) if self.frame >= since + SWAP_DELAY_FRAMES
        )
    }
}

pub struct ForestPlugin;

impl Plugin for ForestPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                stream_near_forest.run_if(resource_exists::<NearForest>),
                hide_far_chunks,
            )
                .chain()
                .run_if(resource_exists::<MapWorldBuilt>),
        );
    }
}

/// Turns a baked piece into a Bevy mesh with its box. Runs on the loading
/// and baking tasks. The meshes keep their data only on the GPU side once
/// uploaded, since nothing reads them again.
fn pending_piece(piece: ForestPiece, source: Source) -> PendingPiece {
    let mesh = piece.mesh;
    let mut bevy = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, mesh.positions)
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, mesh.normals)
    .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, mesh.colors);
    if piece.material.textured() {
        bevy.insert_attribute(Mesh::ATTRIBUTE_UV_0, mesh.uvs);
    }
    bevy.insert_indices(Indices::U32(mesh.indices));
    if piece.material.bark() && bevy.generate_tangents().is_err() {
        eprintln!("forest: no tangents for a bark piece");
    }
    PendingPiece {
        mesh: bevy,
        min: Vec3::from(piece.min),
        max: Vec3::from(piece.max),
        layer: piece.layer,
        material: piece.material,
        key: (source, piece.x, piece.y),
    }
}

/// Bakes the map's forest and the trees beyond the map's edge (see
/// `Loaded::surroundings`) into one set of far pieces, which the same
/// system hides by distance. `None` when there are no trees at all. Runs
/// on the loading task.
pub fn bake_pending(loaded: &Loaded) -> Option<PendingForest> {
    let parts = [
        ("forest", Source::Map, loaded.forest.as_ref()),
        (
            "trees beyond the edge",
            Source::Beyond,
            loaded.surroundings.forest.as_ref(),
        ),
    ];
    let mut all: Option<Vec<PendingPiece>> = None;
    for (what, source, forest) in parts {
        let Some(forest) = forest else { continue };
        let baked: ForestMeshes = bake_forest(forest, 0);
        eprintln!(
            "{what} meshes: {} entities, {} vertices, {} triangles, {:?}",
            baked.stats.pieces, baked.stats.vertices, baked.stats.triangles, baked.stats.time
        );
        let pieces = baked.pieces.into_iter().map(|p| pending_piece(p, source));
        all.get_or_insert_with(Vec::new).extend(pieces);
    }
    all.map(PendingForest)
}

/// The material of each kind of mesh. Bark is opaque; foliage is cut out.
/// Both are drawn from both sides (a card has no back), with colours in the
/// vertices on top of the texture.
fn make_materials(
    images: &mut Assets<Image>,
    materials: &mut Assets<StandardMaterial>,
) -> ForestMaterials {
    ForestMaterials(ForestMaterial::ALL.map(|kind| {
        let texture = tree_image(kind).map(|image| images.add(image));
        let normal = tree_normal_image(kind).map(|image| images.add(image));
        materials.add(StandardMaterial {
            base_color_texture: texture,
            // Bark relief. The meshes carry tangents (see `pending_piece`).
            normal_map_texture: normal,
            perceptual_roughness: 1.0,
            reflectance: 0.05,
            double_sided: true,
            cull_mode: None,
            alpha_mode: if kind.cutout() {
                AlphaMode::Mask(ALPHA_CUTOFF)
            } else {
                AlphaMode::Opaque
            },
            ..default()
        })
    }))
}

fn spawn_piece(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &ForestMaterials,
    piece: PendingPiece,
    near: bool,
) -> Entity {
    let view_m = match piece.layer {
        ForestLayer::Trees => TREE_VIEW_M,
        ForestLayer::Low => UNDERGROWTH_VIEW_M,
    };
    let mut entity = commands.spawn((
        Mesh3d(meshes.add(piece.mesh)),
        MeshMaterial3d(materials.0[piece.material.index()].clone()),
        // The mesh data is gone from the main world once it is on the
        // GPU, so the box is set here and never recomputed.
        Aabb::from_min_max(piece.min, piece.max),
        NoAutoAabb,
        ForestChunk {
            min: piece.min,
            max: piece.max,
            view_m,
            key: piece.key,
            near,
        },
        MapScoped,
    ));
    if piece.layer == ForestLayer::Low {
        // Bushes are too small to be worth drawing into the shadow maps.
        entity.insert(NotShadowCaster);
    }
    entity.id()
}

/// One entity per chunk, layer and material, sharing the materials. Does
/// nothing on a map without a forest.
pub fn spawn_forest(
    mut commands: Commands,
    pending: Option<ResMut<PendingForest>>,
    existing: Option<Res<ForestMaterials>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let Some(mut pending) = pending else {
        commands.remove_resource::<NearForest>();
        return;
    };
    let fresh = existing
        .is_none()
        .then(|| make_materials(&mut images, &mut materials));
    let handles = existing.as_deref().or(fresh.as_ref());
    let Some(handles) = handles else {
        return;
    };
    for piece in std::mem::take(&mut pending.0) {
        spawn_piece(&mut commands, &mut meshes, handles, piece, false);
    }
    if let Some(fresh) = fresh {
        commands.insert_resource(fresh);
    }
    // A fresh map starts with no detailed chunks; tasks of the last map are
    // dropped with the old resource.
    commands.insert_resource(NearForest::default());
}

/// How far a chunk's box is from the eye along the ground (nearest point).
fn ground_distance(min: Vec3, max: Vec3, eye: Vec3) -> f32 {
    let e = Vec2::new(eye.x, eye.z);
    let nearest = e.clamp(Vec2::new(min.x, min.z), Vec2::new(max.x, max.z));
    nearest.distance(e)
}

/// Starts baking the detailed version of chunks coming near, spawns the
/// ones that are done, and drops the ones the camera has left.
fn stream_near_forest(
    mut commands: Commands,
    game: Option<Res<Game>>,
    materials: Option<Res<ForestMaterials>>,
    camera: Query<&GlobalTransform, With<Camera3d>>,
    mut near: ResMut<NearForest>,
    mut meshes: ResMut<Assets<Mesh>>,
) {
    near.frame += 1;
    // The game is gone for a moment between maps.
    let (Some(game), Some(materials)) = (game, materials) else {
        return;
    };
    let Some(eye) = camera.iter().next().map(GlobalTransform::translation) else {
        return;
    };
    let forests = [
        (Source::Map, game.forest.as_ref()),
        (Source::Beyond, game.surroundings.forest.as_ref()),
    ];
    let forest_of = |source: Source| match source {
        Source::Map => game.forest.as_ref(),
        Source::Beyond => game.surroundings.forest.as_ref(),
    };
    let distance_to = |key: ChunkKey| {
        forest_of(key.0)
            .and_then(|f| f.chunk(key.1, key.2))
            .map_or(f32::MAX, |c| {
                ground_distance(Vec3::from(c.min), Vec3::from(c.max), eye)
            })
    };

    // Spawn what has finished baking.
    let mut spawned = 0;
    let frame = near.frame;
    for state in near.chunks.values_mut() {
        if spawned >= SPAWNS_PER_FRAME {
            break;
        }
        let NearChunk::Baking(task) = state else {
            continue;
        };
        let Some(pieces) = check_ready(task) else {
            continue;
        };
        let entities = pieces
            .into_iter()
            .map(|piece| spawn_piece(&mut commands, &mut meshes, &materials, piece, true))
            .collect();
        *state = NearChunk::Shown {
            entities,
            since: frame,
        };
        spawned += 1;
    }

    // Drop what the camera has left behind (a baking task is cancelled by
    // dropping it).
    near.chunks.retain(|&key, state| {
        let gone = distance_to(key) >= NEAR_DROP_M;
        if gone && let NearChunk::Shown { entities, .. } = state {
            for &entity in entities.iter() {
                commands.entity(entity).despawn();
            }
        }
        !gone
    });

    // Start the chunks coming near, the nearest first.
    let baking = near
        .chunks
        .values()
        .filter(|s| matches!(s, NearChunk::Baking(_)))
        .count();
    let mut wanted: Vec<(f32, ChunkKey)> = Vec::new();
    for (source, forest) in forests {
        let Some(forest) = forest else { continue };
        let m = forest.chunk_m as f32;
        // Chunks within reach. Ground north is world -Z.
        let (east, north) = (eye.x, -eye.z);
        let range = |c: f32| ((c - NEAR_M) / m).floor() as i32..=((c + NEAR_M) / m).floor() as i32;
        for y in range(north) {
            for x in range(east) {
                let key = (source, x, y);
                let Some(chunk) = forest.chunk(x, y) else {
                    continue;
                };
                let d = ground_distance(Vec3::from(chunk.min), Vec3::from(chunk.max), eye);
                if d < NEAR_M && !near.chunks.contains_key(&key) {
                    wanted.push((d, key));
                }
            }
        }
    }
    wanted.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (_, key) in wanted
        .into_iter()
        .take(BAKES_AT_ONCE.saturating_sub(baking))
    {
        let Some(chunk) = forest_of(key.0).and_then(|f| f.chunk(key.1, key.2)) else {
            continue;
        };
        let chunk = chunk.clone();
        let source = key.0;
        let task = AsyncComputeTaskPool::get().spawn(async move {
            bake_chunk_near(&chunk)
                .into_iter()
                .map(|p| pending_piece(p, source))
                .collect()
        });
        near.chunks.insert(key, NearChunk::Baking(task));
    }
}

/// Hides every piece farther from the camera than its layer's view
/// distance, and the far pieces of chunks that are on show in detail. The
/// distance is to the nearest point of the piece's box.
fn hide_far_chunks(
    camera: Query<&GlobalTransform, With<Camera3d>>,
    near: Option<Res<NearForest>>,
    mut chunks: Query<(&ForestChunk, &mut Visibility)>,
) {
    let Some(eye) = camera.iter().next().map(GlobalTransform::translation) else {
        return;
    };
    for (chunk, mut visibility) in &mut chunks {
        let nearest = eye.clamp(chunk.min, chunk.max);
        let too_far = nearest.distance_squared(eye) > chunk.view_m * chunk.view_m;
        let replaced = !chunk.near && near.as_ref().is_some_and(|n| n.covers(chunk.key));
        let wanted = if too_far || replaced {
            Visibility::Hidden
        } else {
            Visibility::Inherited
        };
        visibility.set_if_neq(wanted);
    }
}
