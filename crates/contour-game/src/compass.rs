//! The thumb compass, shaped like a left-hand Silva-style one: a clear
//! plate with a straight edge running from the capsule to a pointed tip, a
//! thumb strap, and a capsule with an orange needle.
//!
//! The straight edge always points the way you face. While the map is up,
//! the compass sits on it at the left thumb and the needle lines up with
//! the map's north lines. It doesn't follow you across the map: finding
//! yourself is the game.
//! With the map down, key C raises the compass on its own in the lower
//! right of the view.

use bevy::asset::RenderAssetUsages;
use bevy::camera::visibility::RenderLayers;
use bevy::light::NotShadowCaster;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use bevy::window::{CursorOptions, PrimaryWindow};

use crate::held_map::{self, HeldMap};
use crate::runner::{GameSet, HELD_LAYER, Player, RunSetup, WorldCamera, is_locked};
use crate::{Play, Screen};

/// Seconds to raise or lower the compass on its own.
const MOVE_S: f32 = 0.25;
/// Where the capsule sits relative to the camera on its own, up and put
/// away.
const UP_POS: Vec3 = Vec3::new(0.15, -0.16, -0.38);
const DOWN_POS: Vec3 = Vec3::new(0.2, -0.55, -0.38);
/// On its own the compass leans back by this much, in radians.
const TILT: f32 = 0.5;
/// How far the tip of the straight edge is in front of the capsule centre,
/// in metres. Everything below is measured from the capsule centre, x
/// right and y towards the tip.
const TIP_Y: f32 = 0.085;
/// Where the capsule sits over the map, from the paper's centre (x right,
/// y up, z towards the eyes): low on the left, where a left thumb holds
/// the map.
const ON_MAP: Vec3 = Vec3::new(-0.07, -0.095, 0.006);
/// Outline of the clear plate, clockwise from the tip. The thumb rest with
/// the strap is on the left, for the left thumb.
const PLATE_OUTLINE: [[f32; 2]; 17] = [
    [0.0, TIP_Y],
    [0.005, 0.072],
    [0.005, 0.028],
    [0.016, 0.022],
    [0.025, 0.006],
    [0.024, -0.012],
    [0.012, -0.026],
    [0.0, -0.034],
    [-0.014, -0.027],
    [-0.024, -0.012],
    [-0.026, 0.008],
    [-0.034, 0.022],
    [-0.06, 0.034],
    [-0.064, 0.06],
    [-0.054, 0.072],
    [-0.034, 0.072],
    [-0.012, 0.074],
];
/// A point inside the plate that sees its whole outline, so the plate can
/// be drawn as a fan of triangles from it.
const PLATE_FAN_CENTRE: [f32; 2] = [-0.008, 0.03];
/// Capsule: clear face, a light ring with ticks, a thin dark edge.
const FACE_RADIUS: f32 = 0.0165;
const RING_RADIUS: f32 = 0.0205;
/// How quickly the needle settles, per second. Real needles swing a
/// little; this keeps it lively without wobbling.
const NEEDLE_SETTLE: f32 = 14.0;

/// Whether the compass is raised on its own, how far up it has come (0 to
/// 1), and where the needle points (radians, like the heading).
#[derive(Resource, Default)]
struct CompassState {
    up: bool,
    amount: f32,
    needle: f32,
}

#[derive(Component)]
struct CompassBody;

/// The compass body's pose and visibility.
type BodyQuery<'a> = (&'a mut Transform, &'a mut Visibility);

/// Turns with the runner so it keeps pointing north.
#[derive(Component)]
struct Needle;

pub struct CompassPlugin;

impl Plugin for CompassPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<CompassState>()
            .add_systems(
                OnEnter(Screen::Running),
                spawn_compass.in_set(RunSetup::Rest),
            )
            .add_systems(
                Update,
                (toggle.run_if(in_state(Play::Running)), hold_compass)
                    .chain()
                    .after(held_map::hold_paper)
                    .in_set(GameSet::View)
                    .run_if(in_state(Screen::Running)),
            );
    }
}

/// The plate as a flat mesh: a fan of triangles from a point that sees the
/// whole outline.
fn plate_mesh() -> Mesh {
    let mut positions = vec![[PLATE_FAN_CENTRE[0], PLATE_FAN_CENTRE[1], 0.0]];
    positions.extend(PLATE_OUTLINE.iter().map(|p| [p[0], p[1], 0.0]));
    let n = PLATE_OUTLINE.len() as u32;
    let indices = (0..n).flat_map(|i| [0, 1 + i, 1 + (i + 1) % n]).collect();
    let count = positions.len();
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0.0, 0.0, 1.0]; count])
    .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, vec![[0.0, 0.0]; count])
    .with_inserted_indices(Indices::U32(indices))
}

fn spawn_compass(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    camera: Single<Entity, With<WorldCamera>>,
) {
    commands.insert_resource(CompassState::default());
    let flat = |color: Color| StandardMaterial {
        base_color: color,
        unlit: true,
        double_sided: true,
        cull_mode: None,
        ..default()
    };
    let clear = |color: Color| StandardMaterial {
        alpha_mode: AlphaMode::Blend,
        ..flat(color)
    };
    let plate = materials.add(clear(Color::srgba(0.85, 0.9, 0.93, 0.35)));
    let face = materials.add(clear(Color::srgba(0.9, 0.95, 0.97, 0.15)));
    let dark = materials.add(flat(Color::srgb(0.12, 0.12, 0.14)));
    let strap = materials.add(flat(Color::srgb(0.18, 0.18, 0.2)));
    let ring = materials.add(flat(Color::srgb(0.88, 0.89, 0.89)));
    let orange = materials.add(flat(Color::srgb(1.0, 0.42, 0.04)));
    let south = materials.add(flat(Color::srgb(0.75, 0.77, 0.78)));

    let body = commands
        .spawn((
            CompassBody,
            Transform::from_translation(DOWN_POS),
            Visibility::Hidden,
            ChildOf(*camera),
        ))
        .id();
    // The pieces sit a fraction of a millimetre apart in depth, so none of
    // them flicker against each other.
    let layer = RenderLayers::layer(HELD_LAYER);
    let piece = |mesh: Handle<Mesh>, material: Handle<StandardMaterial>, at: Transform| {
        (
            Mesh3d(mesh),
            MeshMaterial3d(material),
            at,
            layer.clone(),
            NotShadowCaster,
        )
    };
    let at = |x: f32, y: f32, z: f32| Transform::from_xyz(x, y, z);

    // The straight edge, from under the capsule to the tip.
    let edge_bottom = -0.03;
    let edge = meshes.add(Rectangle::new(0.0012, TIP_Y - edge_bottom));
    let mut parts = vec![
        piece(meshes.add(plate_mesh()), plate, at(0.0, 0.0, 0.0)),
        piece(
            edge,
            dark.clone(),
            at(0.0, (TIP_Y + edge_bottom) / 2.0, 0.0008),
        ),
        piece(
            meshes.add(Circle::new(FACE_RADIUS)),
            face,
            at(0.0, 0.0, 0.001),
        ),
        piece(
            meshes.add(Annulus::new(FACE_RADIUS, RING_RADIUS)),
            ring,
            at(0.0, 0.0, 0.0012),
        ),
        piece(
            meshes.add(Annulus::new(RING_RADIUS, RING_RADIUS + 0.001)),
            dark.clone(),
            at(0.0, 0.0, 0.0012),
        ),
        piece(
            meshes.add(Rectangle::new(0.05, 0.022)),
            strap,
            at(-0.036, 0.052, 0.002).with_rotation(Quat::from_rotation_z(-0.3)),
        ),
    ];
    // Twelve ticks round the ring.
    let tick = meshes.add(Rectangle::new(0.0007, 0.003));
    for i in 0..12 {
        let a = i as f32 * std::f32::consts::TAU / 12.0;
        let r = (FACE_RADIUS + RING_RADIUS) / 2.0;
        parts.push(piece(
            tick.clone(),
            dark.clone(),
            at(-a.sin() * r, a.cos() * r, 0.0016).with_rotation(Quat::from_rotation_z(a)),
        ));
    }
    for p in parts {
        commands.spawn((p, ChildOf(body)));
    }

    let needle_north = meshes.add(Triangle2d::new(
        Vec2::new(-0.002, 0.0),
        Vec2::new(0.002, 0.0),
        Vec2::new(0.0, FACE_RADIUS * 0.92),
    ));
    let needle_south = meshes.add(Triangle2d::new(
        Vec2::new(0.002, 0.0),
        Vec2::new(-0.002, 0.0),
        Vec2::new(0.0, -FACE_RADIUS * 0.92),
    ));
    let pivot = commands
        .spawn((
            Needle,
            Transform::from_xyz(0.0, 0.0, 0.003),
            Visibility::Inherited,
            ChildOf(body),
        ))
        .id();
    commands.spawn((
        piece(needle_north, orange, Transform::IDENTITY),
        ChildOf(pivot),
    ));
    commands.spawn((
        piece(needle_south, south, Transform::IDENTITY),
        ChildOf(pivot),
    ));
}

/// C raises or lowers the compass when the map is down.
fn toggle(
    keys: Res<ButtonInput<KeyCode>>,
    cursor: Single<&CursorOptions, With<PrimaryWindow>>,
    mut state: ResMut<CompassState>,
) {
    if is_locked(&cursor) && keys.just_pressed(KeyCode::KeyC) {
        state.up = !state.up;
    }
}

/// Places the compass on the map (as the map comes up) or on its own, and
/// swings the needle towards north. Facing east, north is on the left, so
/// the needle turns counter-clockwise by the heading.
fn hold_compass(
    time: Res<Time>,
    player: Res<Player>,
    held: Res<HeldMap>,
    mut state: ResMut<CompassState>,
    body: Single<BodyQuery, (With<CompassBody>, Without<Needle>)>,
    mut needle: Single<&mut Transform, (With<Needle>, Without<CompassBody>)>,
) {
    let dt = time.delta_secs();
    let step = dt / MOVE_S;
    state.amount = if state.up {
        (state.amount + step).min(1.0)
    } else {
        (state.amount - step).max(0.0)
    };

    let eased = state.amount * state.amount * (3.0 - 2.0 * state.amount);
    let alone = Transform {
        translation: DOWN_POS.lerp(UP_POS, eased),
        rotation: Quat::from_rotation_x(-TILT),
        ..default()
    };
    // On the map it shares the paper's lean but not its turn, so the
    // baseplate keeps pointing ahead.
    let lean = Quat::from_rotation_x(-held_map::TILT);
    let on_map = Transform {
        translation: held.centre() + lean * ON_MAP,
        rotation: lean,
        ..default()
    };
    let (mut transform, mut visibility) = body.into_inner();
    let m = held.eased();
    transform.translation = alone.translation.lerp(on_map.translation, m);
    transform.rotation = alone.rotation.slerp(on_map.rotation, m);
    *visibility = if state.amount > 0.001 || held.amount > 0.001 {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    };

    let turn = (player.heading - state.needle + std::f32::consts::PI)
        .rem_euclid(std::f32::consts::TAU)
        - std::f32::consts::PI;
    state.needle += turn * (1.0 - (-NEEDLE_SETTLE * dt).exp());
    needle.rotation = Quat::from_rotation_z(state.needle);
}
