//! The 3D world: terrain wearing the map, buildings, walls and fences,
//! trees and other point features, the forest, control flags, and the sun.
//!
//! The map's own world ([`MapScoped`]) is built the first time a run starts
//! on a newly loaded map and kept until another map loads. The course's
//! flags and start and finish markers belong to the run.

use std::collections::HashMap;

use bevy::asset::RenderAssetUsages;
use bevy::camera::primitives::Aabb;
use bevy::camera::visibility::NoAutoAabb;
use bevy::ecs::schedule::ScheduleLabel;
use bevy::light::NotShadowCaster;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use contour_map::{Point, Rect};
use contour_render::{RenderOptions, View, render_map};
use contour_world::{
    BOULDER_VARIANTS, ColoredMesh, GRATE_CELL_M, Instance, Layer, MeshData, Role, TerrainPiece,
    boulder_mesh, boulder_variant, grate_texture, picnic_table_mesh, terrain_chunks,
};

use crate::ground_material::{GroundMaterial, GroundMaterialPlugin, LayerHandles, ground_material};
use crate::loaded::{Loaded, TERRAIN_VERTICES};
use crate::natural_ground::{NaturalTerrain, TerrainLook, TerrainStyle, terrain_look};
use crate::structure_textures::{StructureTextures, Tex};
use crate::textures::{MAX_TEXTURE, mipmapped_image, tiling_image};
use crate::tree_textures::tiling_png;
use crate::{Game, Screen};

/// Terrain chunk size in metres, for culling.
pub const CHUNK_M: f64 = 100.0;
/// The most map pixels per paper mm on the terrain texture.
const TERRAIN_PIXELS_PER_MM: f64 = 10.0;
/// Control flags are 30 cm boxes on a stand this high.
const FLAG_HEIGHT: f32 = 0.8;
const FLAG_SIZE: f32 = 0.3;

/// Marks what belongs to the loaded map rather than to one run: the
/// terrain, buildings, trees, tape and the sun. It stays while the map is
/// loaded, so the menus can fly over it, and goes when another map loads.
#[derive(Component)]
pub struct MapScoped;

/// A chunk of the made-up town beyond the map's edge, which is hidden while
/// the camera is farther from it than `view_m` (the haze is thick by then).
#[derive(Component)]
struct HideFar {
    min: Vec3,
    max: Vec3,
    view_m: f32,
}

/// Present once the loaded map's world has been built.
#[derive(Resource)]
pub struct MapWorldBuilt;

/// The terrain look made while loading (the map as a texture, or the
/// ground cut by type with its photo textures), waiting to be put on the
/// ground.
#[derive(Resource)]
pub struct PendingTerrain(pub Option<TerrainLook>);

/// The schedule that builds the loaded map's world. It runs when a run
/// starts on a map whose world isn't built yet, and when the menu's
/// backdrop map has loaded.
#[derive(ScheduleLabel, Debug, Clone, PartialEq, Eq, Hash)]
pub struct BuildMapWorld;

/// Builds the loaded map's world now, unless it is built already.
pub fn build_map_world(world: &mut World) {
    world.run_schedule(BuildMapWorld);
}

pub struct WorldPlugin;

impl Plugin for WorldPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(GroundMaterialPlugin)
            .add_schedule(Schedule::new(BuildMapWorld))
            .add_systems(
                BuildMapWorld,
                (
                    (
                        spawn_terrain,
                        spawn_surroundings,
                        spawn_structures,
                        spawn_points,
                        spawn_boulders,
                        crate::forest::spawn_forest,
                        crate::grass::spawn_grass,
                        crate::lighting::spawn_sun,
                        crate::tape::spawn_tape,
                    )
                        .run_if(not(resource_exists::<MapWorldBuilt>)),
                    mark_built,
                )
                    .chain(),
            )
            .add_systems(
                Update,
                hide_far_chunks.run_if(resource_exists::<MapWorldBuilt>),
            )
            .add_systems(
                OnEnter(Screen::Running),
                (build_map_world, spawn_flags, spawn_markers),
            );
    }
}

fn mark_built(mut commands: Commands) {
    commands.insert_resource(MapWorldBuilt);
    commands.remove_resource::<PendingTerrain>();
    commands.remove_resource::<crate::forest::PendingForest>();
}

/// Converts plain mesh data from `contour-world` to a Bevy mesh.
fn mesh_from(data: &MeshData) -> Mesh {
    let mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, data.positions.clone())
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, data.normals.clone())
    .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, data.uvs.clone())
    .with_inserted_indices(Indices::U32(data.indices.clone()));
    if data.colors.is_empty() {
        mesh
    } else {
        mesh.with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, data.colors.clone())
    }
}

/// A plain, matt, two-sided material.
fn flat(color: Color) -> StandardMaterial {
    StandardMaterial {
        base_color: color,
        perceptual_roughness: 1.0,
        reflectance: 0.1,
        double_sided: true,
        cull_mode: None,
        ..default()
    }
}

/// The view of the map that covers the ground exactly: the size of the
/// ground texture, whatever is drawn on it.
pub fn terrain_view(game: &Loaded) -> View {
    // The texture covers exactly the area the height grid does.
    let ground = game.ground_bounds();
    let inv_k = 1.0 / game.k;
    let area = Rect {
        min: ground.min * inv_k,
        max: ground.max * inv_k,
    };
    let longest = area.width().max(area.height()).max(1.0);
    View {
        area,
        pixels_per_mm: (MAX_TEXTURE / longest).min(TERRAIN_PIXELS_PER_MM),
    }
}

/// The map drawn for the ground's texture. Slow for a big map, so it is
/// done while loading, off the main thread.
pub fn terrain_image(game: &Loaded) -> Image {
    let view = terrain_view(game);
    eprintln!("drawing the map onto the terrain...");
    let pixmap = render_map(&game.map, &view, &RenderOptions::without_course_symbols());
    let (w, h) = (pixmap.width(), pixmap.height());
    mipmapped_image(pixmap.take(), w, h)
}

/// The ground, as the player asked for it: wearing the map as its texture,
/// or cut by ground type with a photo texture on each kind.
fn spawn_terrain(
    mut commands: Commands,
    game: Res<Game>,
    pending: Option<ResMut<PendingTerrain>>,
    style: Option<Res<TerrainStyle>>,
    mut meshes: ResMut<Assets<Mesh>>,
    (mut materials, mut ground_materials): (
        ResMut<Assets<StandardMaterial>>,
        ResMut<Assets<GroundMaterial>>,
    ),
    mut images: ResMut<Assets<Image>>,
) {
    let look = pending
        .and_then(|mut p| p.0.take())
        .unwrap_or_else(|| terrain_look(&game, style.is_some_and(|s| s.0)));
    match look {
        TerrainLook::Map(image) => {
            let image = *image;
            spawn_map_terrain(
                &mut commands,
                &game,
                image,
                &mut meshes,
                &mut materials,
                &mut images,
            );
        }
        TerrainLook::Natural(natural) => {
            spawn_natural_terrain(
                &mut commands,
                *natural,
                &mut meshes,
                &mut ground_materials,
                &mut images,
            );
        }
    }
}

/// The ground with the map drawn on it as its texture.
fn spawn_map_terrain(
    commands: &mut Commands,
    game: &Loaded,
    image: Image,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    images: &mut Assets<Image>,
) {
    let texture = images.add(image);
    let ground = game.ground_bounds();
    let material = materials.add(StandardMaterial {
        base_color_texture: Some(texture),
        perceptual_roughness: 1.0,
        reflectance: 0.05,
        ..default()
    });
    for chunk in terrain_chunks(&game.heights, ground, TERRAIN_VERTICES, CHUNK_M) {
        commands.spawn((
            Mesh3d(meshes.add(mesh_from(&chunk))),
            MeshMaterial3d(material.clone()),
            MapScoped,
        ));
    }
}

/// The ground cut by type: every piece from `contour-world` becomes one
/// entity with the material of its layer and role (`ground_material.rs`).
///
/// - `Base` pieces are opaque and cast shadows like the old single mesh did.
/// - `Edge` pieces are alpha blended over the base of the layer under them,
///   to make a ragged border (the vertex alpha is the share of the two
///   layers, which the shader roughens).
///
/// The vertex colour carries the layer's tint and slow brightness wander.
/// Meshes keep no copy in main memory, and their boxes come from the
/// splitter, as with the land beyond the map's edge. Blended pieces cast no
/// shadow.
fn spawn_natural_terrain(
    commands: &mut Commands,
    natural: NaturalTerrain,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<GroundMaterial>,
    images: &mut Assets<Image>,
) {
    let NaturalTerrain {
        chunks,
        mut textures,
    } = natural;
    let handles: Vec<LayerHandles> = Layer::ALL
        .iter()
        .map(|&layer| {
            let t = textures.take(layer);
            LayerHandles {
                colour: t.colour.map(|i| images.add(i)),
                normal: t.normal.map(|i| images.add(i)),
                rah: t.rah.map(|i| images.add(i)),
            }
        })
        .collect();
    let mut by_kind: HashMap<(Layer, Role), Handle<GroundMaterial>> = HashMap::new();
    for chunk in chunks {
        for piece in chunk.pieces {
            let (layer, role) = (piece.layer, piece.role);
            let material = by_kind
                .entry((layer, role))
                .or_insert_with(|| materials.add(ground_material(layer, role, &handles)))
                .clone();
            let (min, max) = (Vec3::from(piece.min), Vec3::from(piece.max));
            let mut entity = commands.spawn((
                Mesh3d(meshes.add(terrain_piece_mesh(piece))),
                MeshMaterial3d(material),
                Aabb::from_min_max(min, max),
                NoAutoAabb,
                MapScoped,
            ));
            if role != Role::Base {
                entity.insert(NotShadowCaster);
            }
        }
    }
}

/// A Bevy mesh from a piece of terrain, kept only on the GPU once uploaded.
fn terrain_piece_mesh(piece: TerrainPiece) -> Mesh {
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, piece.positions)
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, piece.normals)
    .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, piece.colors)
    .with_inserted_indices(Indices::U32(piece.indices))
}

/// Turns a mesh with a colour per vertex into a Bevy mesh that lives only on
/// the GPU once uploaded.
fn vertex_coloured(data: &ColoredMesh) -> Mesh {
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, data.positions.clone())
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, data.normals.clone())
    .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, data.colors.clone())
    .with_inserted_indices(Indices::U32(data.indices.clone()))
}

/// The made-up land beyond the map's edge: vertex-coloured tiles that join
/// the terrain, and on sprint maps the town on them (streets, buildings,
/// fences) in chunks that are hidden when far from the camera. They keep out
/// of the shadow maps, since the sun's cascades reach 220 m and flat ground
/// shadows nothing worth the cost.
fn spawn_surroundings(
    mut commands: Commands,
    game: Res<Game>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let material = materials.add(StandardMaterial {
        perceptual_roughness: 1.0,
        reflectance: 0.05,
        ..default()
    });
    for tile in &game.surroundings.ground {
        commands.spawn((
            Mesh3d(meshes.add(vertex_coloured(&tile.mesh))),
            MeshMaterial3d(material.clone()),
            // The box is known, so Bevy needn't read the mesh back.
            Aabb::from_min_max(Vec3::from(tile.min), Vec3::from(tile.max)),
            NoAutoAabb,
            NotShadowCaster,
            MapScoped,
        ));
    }
    if let Some(town) = &game.surroundings.town {
        for piece in &town.pieces {
            let (min, max) = (Vec3::from(piece.min), Vec3::from(piece.max));
            commands.spawn((
                Mesh3d(meshes.add(vertex_coloured(&piece.mesh))),
                MeshMaterial3d(material.clone()),
                Aabb::from_min_max(min, max),
                NoAutoAabb,
                NotShadowCaster,
                HideFar {
                    min,
                    max,
                    view_m: piece.layer.view_m(),
                },
                MapScoped,
            ));
        }
    }
}

/// Hides every chunk of the town farther from the camera than its view
/// distance. The distance is to the nearest point of the chunk's box.
fn hide_far_chunks(
    camera: Query<&GlobalTransform, With<Camera3d>>,
    mut chunks: Query<(&HideFar, &mut Visibility)>,
) {
    let Some(eye) = camera.iter().next().map(GlobalTransform::translation) else {
        return;
    };
    for (chunk, mut visibility) in &mut chunks {
        let nearest = eye.clamp(chunk.min, chunk.max);
        let wanted = if nearest.distance_squared(eye) > chunk.view_m * chunk.view_m {
            Visibility::Hidden
        } else {
            Visibility::Inherited
        };
        visibility.set_if_neq(wanted);
    }
}

/// Buildings, canopies, walls, fences, raised garden beds and stairs.
fn spawn_structures(
    mut commands: Commands,
    game: Res<Game>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
) {
    let world = &game.world;
    let mut tex = StructureTextures::default();
    macro_rules! add {
        ($tex:expr, $t:expr, $tint:expr) => {
            $tex.material($t, $tint, &mut images, &mut materials)
        };
    }
    // Building walls: one mesh per masonry style, tinted per building in the
    // vertex colours (so the material tint is white).
    let styles = [Tex::BrickRed, Tex::BrickCream, Tex::Render];
    let mut parts: Vec<(&MeshData, Handle<StandardMaterial>)> = Vec::new();
    for (data, t) in world.building_walls.iter().zip(styles) {
        parts.push((data, add!(tex, t, Color::WHITE)));
    }
    parts.push((&world.building_feet, add!(tex, Tex::Concrete, Color::WHITE)));
    let fascia = tex.styled(
        Tex::Metal,
        Color::WHITE,
        0.45,
        0.6,
        &mut images,
        &mut materials,
    );
    parts.push((&world.building_edges, fascia));
    let glass = tex.window(&mut images, &mut materials);
    parts.push((&world.building_glass, glass));
    parts.push((
        &world.building_roofs,
        add!(tex, Tex::ConcreteSmooth, Color::WHITE),
    ));
    // Raised beds: retaining walls and a mulch top (the grass worker may
    // plant on it later).
    parts.push((
        &world.raised_bed_sides,
        add!(tex, Tex::Concrete, Color::srgb(0.92, 0.9, 0.86)),
    ));
    parts.push((
        &world.raised_bed_tops,
        add!(tex, Tex::Mulch, Color::srgb(0.62, 0.7, 0.42)),
    ));
    parts.push((
        &world.canopies,
        add!(tex, Tex::ConcreteSmooth, Color::srgb(0.9, 0.9, 0.92)),
    ));
    parts.push((
        &world.walls,
        add!(tex, Tex::Concrete, Color::srgb(0.7, 0.7, 0.72)),
    ));
    // Concrete steps.
    parts.push((
        &world.stairs,
        add!(tex, Tex::Concrete, Color::srgb(0.95, 0.94, 0.9)),
    ));
    let fences = materials.add(flat(Color::srgb(0.42, 0.27, 0.14)));
    parts.push((&world.fences, fences));
    for (data, material) in parts {
        if data.is_empty() {
            continue;
        }
        commands.spawn((
            Mesh3d(meshes.add(mesh_from(data))),
            MeshMaterial3d(material),
            MapScoped,
        ));
    }
    // Metal grate fences: dark posts and rails, and a mesh panel whose
    // wire pattern is an alpha-blended texture made in code (no image file).
    if !world.grate_frames.is_empty() {
        commands.spawn((
            Mesh3d(meshes.add(mesh_from(&world.grate_frames))),
            MeshMaterial3d(materials.add(StandardMaterial {
                metallic: 0.5,
                perceptual_roughness: 0.5,
                ..flat(Color::srgb(0.2, 0.22, 0.24))
            })),
            MapScoped,
        ));
    }
    if !world.grate_panels.is_empty() {
        let size = 16;
        let texture = images.add(tiling_image(grate_texture(size), size as u32, size as u32));
        commands.spawn((
            Mesh3d(meshes.add(mesh_from(&world.grate_panels))),
            MeshMaterial3d(materials.add(StandardMaterial {
                base_color_texture: Some(texture),
                // The mesh UVs are in metres; the texture covers a cell.
                uv_transform: bevy::math::Affine2::from_scale(Vec2::splat(1.0 / GRATE_CELL_M)),
                alpha_mode: AlphaMode::Blend,
                // Blended things are drawn far to near by the middle of
                // their mesh, and this one mesh is the whole map's fences.
                // The bias counts as distance in that order, so it puts the
                // fences after the blended ground pieces (which would
                // otherwise sometimes be drawn over the fence). It moves the
                // fence a centimetre in depth at most.
                depth_bias: 1000.0,
                metallic: 0.5,
                ..flat(Color::WHITE)
            })),
            NotShadowCaster,
            MapScoped,
        ));
    }
}

/// One piece of a model that is one unit tall.
struct Part {
    mesh: Handle<Mesh>,
    material: Handle<StandardMaterial>,
    /// Where the piece sits relative to the model's base.
    offset: Vec3,
    scale: Vec3,
}

impl Part {
    fn new(
        mesh: Handle<Mesh>,
        material: Handle<StandardMaterial>,
        offset: Vec3,
        scale: Vec3,
    ) -> Self {
        Part {
            mesh,
            material,
            offset,
            scale,
        }
    }
}

/// Places a copy of a model at each instance.
fn spawn_instances(commands: &mut Commands, instances: &[Instance], parts: &[Part]) {
    for inst in instances {
        commands
            .spawn((
                Transform {
                    translation: Vec3::from(inst.position),
                    rotation: Quat::from_rotation_y(inst.rotation_y),
                    scale: Vec3::splat(inst.scale),
                },
                Visibility::default(),
                MapScoped,
            ))
            .with_children(|parent| {
                for part in parts {
                    parent.spawn((
                        Mesh3d(part.mesh.clone()),
                        MeshMaterial3d(part.material.clone()),
                        Transform::from_translation(part.offset).with_scale(part.scale),
                    ));
                }
            });
    }
}

/// Trees, bushes, poles, boulders and other point features, as simple
/// low-poly shapes.
fn spawn_points(
    mut commands: Commands,
    game: Res<Game>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
) {
    let world = &game.world;
    let mut colour = |r: f32, g: f32, b: f32| materials.add(flat(Color::srgb(r, g, b)));
    let (bark, leaves, bush, pole, other) = (
        colour(0.36, 0.23, 0.12),
        colour(0.13, 0.36, 0.16),
        colour(0.22, 0.45, 0.2),
        colour(0.4, 0.4, 0.42),
        // Placeholder for features without a model yet (play equipment,
        // memorials, man-made x): plain concrete, so it isn't mistaken for
        // course markings.
        colour(0.55, 0.52, 0.46),
    );
    let blob = |meshes: &mut Assets<Mesh>| {
        meshes.add(
            Sphere::new(0.5)
                .mesh()
                .ico(1)
                .unwrap_or_else(|_| Sphere::new(0.5).mesh().build()),
        )
    };

    // Trees: a trunk and a cone of leaves, one unit tall.
    let trunk = meshes.add(Cylinder::new(0.02, 0.3).mesh().resolution(6));
    let crown = meshes.add(Cone::new(0.2, 0.7).mesh().resolution(8));
    let tree = [
        Part::new(trunk, bark.clone(), Vec3::new(0.0, 0.15, 0.0), Vec3::ONE),
        Part::new(crown, leaves, Vec3::new(0.0, 0.65, 0.0), Vec3::ONE),
    ];
    spawn_instances(&mut commands, &world.trees, &tree);

    // Small trees (418): a short trunk and a round crown, one unit tall.
    let small_tree = [
        Part::new(
            meshes.add(Cylinder::new(0.025, 0.45).mesh().resolution(6)),
            bark.clone(),
            Vec3::new(0.0, 0.225, 0.0),
            Vec3::ONE,
        ),
        Part::new(
            blob(&mut meshes),
            bush,
            Vec3::new(0.0, 0.68, 0.0),
            Vec3::new(0.62, 0.64, 0.62),
        ),
    ];
    spawn_instances(&mut commands, &world.bushes, &small_tree);

    let pole_part = [Part::new(
        meshes.add(Cylinder::new(0.025, 1.0).mesh().resolution(6)),
        pole,
        Vec3::new(0.0, 0.5, 0.0),
        Vec3::ONE,
    )];
    spawn_instances(&mut commands, &world.poles, &pole_part);

    let other_part = [Part::new(
        meshes.add(Cuboid::new(0.6, 1.2, 0.6)),
        other,
        Vec3::new(0.0, 0.6, 0.0),
        Vec3::ONE,
    )];
    spawn_instances(&mut commands, &world.others, &other_part);

    // Picnic tables (531): one shared mesh, turned by each symbol's angle.
    if !world.picnic_tables.is_empty() {
        let table = meshes.add(mesh_from(&picnic_table_mesh()));
        let wood = StructureTextures::default().wood_along_u(&mut images, &mut materials);
        for inst in &world.picnic_tables {
            commands.spawn((
                Mesh3d(table.clone()),
                MeshMaterial3d(wood.clone()),
                Transform {
                    translation: Vec3::from(inst.position),
                    rotation: Quat::from_rotation_y(inst.rotation_y),
                    scale: Vec3::splat(inst.scale),
                },
                MapScoped,
            ));
        }
    }
}

/// Boulders: a few faceted rock shapes (`contour_world::boulder`) with a
/// textured rock material and mossy tops in the vertex colours. Which shape
/// goes where comes from the position.
fn spawn_boulders(
    mut commands: Commands,
    game: Res<Game>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
) {
    let boulders = &game.world.boulders;
    if boulders.is_empty() {
        return;
    }
    let colour = tiling_png(include_bytes!("../assets/textures/rock_boulder.png"), true);
    let normal = tiling_png(
        include_bytes!("../assets/textures/rock_boulder_normal.png"),
        false,
    );
    let material = materials.add(StandardMaterial {
        base_color_texture: colour.map(|i| images.add(i)),
        normal_map_texture: normal.map(|i| images.add(i)),
        perceptual_roughness: 0.92,
        reflectance: 0.1,
        ..default()
    });
    let shapes: Vec<Handle<Mesh>> = (0..BOULDER_VARIANTS)
        .map(|v| {
            let mut mesh = mesh_from(&boulder_mesh(v));
            if mesh.generate_tangents().is_err() {
                eprintln!("boulder {v}: no tangents");
            }
            meshes.add(mesh)
        })
        .collect();
    for inst in boulders {
        commands.spawn((
            Mesh3d(shapes[boulder_variant(inst.position)].clone()),
            MeshMaterial3d(material.clone()),
            Transform {
                translation: Vec3::from(inst.position),
                rotation: Quat::from_rotation_y(inst.rotation_y),
                scale: Vec3::splat(inst.scale),
            },
            MapScoped,
        ));
    }
}

/// Orange and white, split along the diagonal, as on a real flag.
fn flag_image() -> Image {
    const N: usize = 64;
    let mut data = Vec::with_capacity(N * N * 4);
    for y in 0..N {
        for x in 0..N {
            let white = x + y < N;
            let rgb: [u8; 3] = if white {
                [250, 250, 250]
            } else {
                [255, 105, 0]
            };
            data.extend_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
        }
    }
    Image::new(
        Extent3d {
            width: N as u32,
            height: N as u32,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD,
    )
}

/// A flag on a thin stand at every control of the course.
fn spawn_flags(
    mut commands: Commands,
    game: Res<Game>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
) {
    let stand = meshes.add(Cylinder::new(0.012, FLAG_HEIGHT).mesh().resolution(6));
    let stand_material = materials.add(flat(Color::srgb(0.85, 0.85, 0.85)));
    let flag = meshes.add(Cuboid::new(FLAG_SIZE, FLAG_SIZE, FLAG_SIZE));
    let flag_material = materials.add(StandardMaterial {
        base_color_texture: Some(images.add(flag_image())),
        perceptual_roughness: 0.9,
        ..default()
    });
    // The flags of the course, and the other courses' flags standing round
    // the map too: the race lets you punch them (wrongly), so they are there.
    let others = game
        .course
        .labels
        .iter()
        .filter(|l| !l.on_course())
        .map(|l| &l.position);
    for p in game.course.flags.iter().chain(others) {
        let ground = game.heights.sample(*p);
        let base = Vec3::new(p.x as f32, ground, -p.y as f32);
        commands
            .spawn((
                Transform::from_translation(base),
                Visibility::default(),
                DespawnOnExit(Screen::Running),
            ))
            .with_children(|parent| {
                parent.spawn((
                    Mesh3d(stand.clone()),
                    MeshMaterial3d(stand_material.clone()),
                    Transform::from_xyz(0.0, FLAG_HEIGHT / 2.0, 0.0),
                ));
                parent.spawn((
                    Mesh3d(flag.clone()),
                    MeshMaterial3d(flag_material.clone()),
                    Transform::from_xyz(0.0, FLAG_HEIGHT - FLAG_SIZE / 2.0, 0.0),
                ));
            });
    }
}

/// A small triangle where the runner starts and a tall banner at the
/// finish, so both can be found.
fn spawn_markers(
    mut commands: Commands,
    game: Res<Game>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let purple = materials.add(flat(Color::srgb(0.8, 0.1, 0.55)));
    let base = |p: Point| Vec3::new(p.x as f32, game.heights.sample(p), -p.y as f32);

    let triangle = meshes.add(Cone::new(0.3, 0.6).mesh().resolution(3));
    commands.spawn((
        Mesh3d(triangle),
        MeshMaterial3d(purple.clone()),
        Transform::from_translation(base(game.course.start) + Vec3::new(0.0, 0.3, 0.0)),
        DespawnOnExit(Screen::Running),
    ));

    let pole = meshes.add(Cylinder::new(0.03, 2.4).mesh().resolution(6));
    let banner = meshes.add(Cuboid::new(1.0, 0.5, 0.03));
    let finish = base(game.course.finish);
    commands.spawn((
        Mesh3d(pole),
        MeshMaterial3d(purple.clone()),
        Transform::from_translation(finish + Vec3::new(0.0, 1.2, 0.0)),
        DespawnOnExit(Screen::Running),
    ));
    commands.spawn((
        Mesh3d(banner),
        MeshMaterial3d(purple),
        Transform::from_translation(finish + Vec3::new(0.5, 2.1, 0.0)),
        DespawnOnExit(Screen::Running),
    ));
}
