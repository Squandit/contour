//! The runner's own body, seen when looking down.
//!
//! The body is a skinned character model (`assets/models/runner.glb`, a
//! CC0 model reshaped and given a painted O-kit by
//! `scripts/prepare_runner_model.py`), posed by `contour_world::rig` from
//! the stride (`contour_world::gait`, which turns the legs exactly as fast
//! as the runner travels) and the arms (`runner_arms.rs`). The skin is
//! worked out on the CPU each frame (a few thousand vertices) and written
//! into two meshes:
//!
//! - the legs and torso, in the world, so they are lit and fogged like
//!   the world (this file);
//! - the arms, drawn by the overlay camera with the held map, so the world
//!   never pokes through them (`runner_arms.rs`).
//!
//! Both come from the same joint moves, so they always meet. The body
//! hangs from the eyes and only comes into view when the runner looks
//! down; there is no head. It casts no shadow (a shadow with no head would
//! look wrong).

use bevy::asset::RenderAssetUsages;
use bevy::camera::visibility::NoFrustumCulling;
use bevy::light::NotShadowCaster;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use contour_map::Point;
use contour_world::body::eye_ahead_of_hips;
use contour_world::gait::{BodyPose, FootGround, Gait, Motion};
use contour_world::mesh::MeshData;
use contour_world::rig::{self, Part, Rig, SkinMesh, Skinned};
use contour_world::xform::Xf;

use crate::runner::{GameSet, Player, RunSetup, eye_transform};
use crate::runner_arms::{ArmState, RunnerArms, pose_arms};
use crate::tree_textures::tiling_png;
use crate::{Game, Screen};

/// How far ahead and behind a foot the ground is measured for its tilt.
const SLOPE_AHEAD_M: f64 = 0.12;
const SLOPE_BEHIND_M: f64 = 0.08;
/// The most a foot's ground may be above or below the runner's (a stair
/// step or a ledge); anything more is a fall, not a step.
const MAX_FOOT_RELIEF_M: f32 = 0.6;

/// The stride, wound forward by the distance run each frame (the arms read
/// it too), and this frame's pose.
#[derive(Resource, Default)]
pub struct BodyState {
    pub gait: Gait,
    /// When set, the body takes this stride instead of the runner's own
    /// (the screenshot gallery's running poses).
    pub posed: Option<Gait>,
    pub pose: BodyPose,
    /// The hips' frame in the world.
    pub root: Mat4,
}

impl BodyState {
    /// The stride being shown.
    pub fn shown(&self) -> &Gait {
        self.posed.as_ref().unwrap_or(&self.gait)
    }
}

/// The model, its two parts, and the meshes and material they are drawn
/// with. Loaded once.
#[derive(Resource)]
pub struct RunnerModel {
    rig: Rig,
    body: SkinMesh,
    arms: SkinMesh,
    pub material: Handle<StandardMaterial>,
}

impl FromWorld for RunnerModel {
    fn from_world(world: &mut World) -> Self {
        let rig = Rig::from_glb(include_bytes!("../assets/models/runner.glb"))
            .expect("assets/models/runner.glb is a runner model");
        let (base, normal, mr) = {
            let mut images = world.resource_mut::<Assets<Image>>();
            let mut add = |bytes: &[u8], srgb: bool| tiling_png(bytes, srgb).map(|i| images.add(i));
            (
                add(include_bytes!("../assets/models/runner_base.png"), true),
                add(include_bytes!("../assets/models/runner_normal.png"), false),
                add(include_bytes!("../assets/models/runner_mr.png"), false),
            )
        };
        // Cloth and skin: the roughness is in the texture's green channel
        // (this factor multiplies it); a low reflectance, so skin and cloth
        // don't shine.
        let material = world
            .resource_mut::<Assets<StandardMaterial>>()
            .add(StandardMaterial {
                base_color: Color::WHITE,
                base_color_texture: base,
                normal_map_texture: normal,
                metallic_roughness_texture: mr,
                perceptual_roughness: 1.0,
                metallic: 0.0,
                reflectance: 0.3,
                ..default()
            });
        RunnerModel {
            body: rig.part(Part::Body),
            arms: rig.part(Part::Arms),
            rig,
            material,
        }
    }
}

impl RunnerModel {
    /// The left forearm's cross-section `y` metres from the elbow, for the
    /// holder's elastic bands (see `Rig::forearm_section`).
    pub fn forearm_section(&self, y: f32) -> Option<([f32; 2], [f32; 2])> {
        self.rig.forearm_section(y)
    }

    /// A Bevy mesh of one part in the T-pose, kept on the CPU so it can be
    /// posed every frame.
    pub fn mesh(&self, part: Part) -> Mesh {
        let m = match part {
            Part::Body => &self.body,
            Part::Arms => &self.arms,
        };
        Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::default(),
        )
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, m.positions.clone())
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, m.normals.clone())
        .with_inserted_attribute(Mesh::ATTRIBUTE_TANGENT, m.tangents.clone())
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, m.uvs.clone())
        .with_inserted_indices(Indices::U32(m.indices.clone()))
    }
}

/// The legs and torso.
#[derive(Component)]
pub struct RunnerBody;

pub struct RunnerBodyPlugin;

impl Plugin for RunnerBodyPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<BodyState>()
            .init_resource::<RunnerModel>()
            .add_systems(OnEnter(Screen::Running), spawn_body.in_set(RunSetup::Rest))
            .add_systems(
                Update,
                (
                    update_body.in_set(GameSet::View),
                    skin_runner
                        .in_set(GameSet::View)
                        .after(update_body)
                        .after(pose_arms),
                )
                    .run_if(in_state(Screen::Running)),
            );
    }
}

/// Converts plain mesh data to a Bevy mesh.
pub fn mesh_from(data: &MeshData) -> Mesh {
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

/// A rotation and shift from `contour-world` as a Bevy matrix.
pub fn matrix(xf: &Xf) -> Mat4 {
    Mat4::from_cols(
        Vec3::from(xf.cols[0]).extend(0.0),
        Vec3::from(xf.cols[1]).extend(0.0),
        Vec3::from(xf.cols[2]).extend(0.0),
        Vec3::from(xf.t).extend(1.0),
    )
}

/// A Bevy matrix (a turn and a shift, no scale) as a `contour-world` one.
pub fn xf_of(m: &Mat4) -> Xf {
    Xf {
        cols: [
            m.x_axis.truncate().to_array(),
            m.y_axis.truncate().to_array(),
            m.z_axis.truncate().to_array(),
        ],
        t: m.w_axis.truncate().to_array(),
    }
}

/// A fresh stride, and the body.
fn spawn_body(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>, model: Res<RunnerModel>) {
    commands.insert_resource(BodyState::default());
    commands.spawn((
        RunnerBody,
        Mesh3d(meshes.add(model.mesh(Part::Body))),
        MeshMaterial3d(model.material.clone()),
        Transform::default(),
        NotShadowCaster,
        // The mesh moves every frame; its bounds from the T-pose would be
        // wrong.
        NoFrustumCulling,
        DespawnOnExit(Screen::Running),
    ));
}

/// The ground height under a spot, relative to the ground under the
/// runner, and how steeply it rises ahead.
fn foot_ground(game: &Game, at: Point, forward: Point, ground_under_runner: f32) -> FootGround {
    let height = (game.heights.sample(at) - ground_under_runner)
        .clamp(-MAX_FOOT_RELIEF_M, MAX_FOOT_RELIEF_M);
    let ahead = game.heights.sample(at + forward * SLOPE_AHEAD_M);
    let behind = game.heights.sample(at - forward * SLOPE_BEHIND_M);
    let slope = ((ahead - behind) / (SLOPE_AHEAD_M + SLOPE_BEHIND_M) as f32).atan();
    FootGround { height, slope }
}

/// Winds the stride on and works out this frame's pose and where the hips
/// are.
fn update_body(
    time: Res<Time>,
    player: Res<Player>,
    game: Res<Game>,
    mut state: ResMut<BodyState>,
) {
    let (forward, right) = player.axes();
    let dot = |a: Point, b: Point| (a.x * b.x + a.y * b.y) as f32;
    let dt = time.delta_secs();
    let speed = player.velocity.length() as f32;
    state.gait.update(Motion {
        moved_m: speed * dt,
        velocity: [dot(player.velocity, forward), dot(player.velocity, right)],
        airborne: !player.air.on_ground(),
        dt,
    });

    // The hips hang under the eyes, behind them by the lean of the torso,
    // and further back looking down (the neck bends the eyes out over the
    // chest).
    let gait = state.shown().clone();
    let ground = game.heights.sample(player.pos);
    let flat = gait.pose([FootGround::default(); 2]);
    let behind = eye_ahead_of_hips(flat.lean, flat.hip_height) + rig::look_down_shift(player.pitch);
    let hips = player.pos - forward * f64::from(behind);
    let spots = gait.foot_spots();
    let grounds = spots.map(|spot| {
        let at = hips + forward * f64::from(spot.fwd) + right * f64::from(spot.right);
        foot_ground(&game, at, forward, ground)
    });
    let pose = gait.pose(grounds);
    state.root = Mat4::from_rotation_translation(
        Quat::from_rotation_y(-player.heading),
        Vec3::new(
            hips.x as f32,
            ground + player.air.height + pose.hip_height,
            -hips.y as f32,
        ),
    );
    state.pose = pose;
}

/// The body's mesh and where it is.
type BodyMesh = (&'static Mesh3d, &'static mut Transform);

/// Poses the model for this frame and writes both meshes: the body in the
/// hips' frame (its entity sits at the hips), the arms in the camera's.
#[allow(clippy::too_many_arguments)] // Bevy systems take their data as parameters.
fn skin_runner(
    player: Res<Player>,
    game: Res<Game>,
    state: Res<BodyState>,
    arms: Res<ArmState>,
    model: Res<RunnerModel>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut body: Query<BodyMesh, (With<RunnerBody>, Without<RunnerArms>)>,
    arm_mesh: Query<&Mesh3d, With<RunnerArms>>,
    mut scratch: Local<Skinned>,
) {
    // From the hips' frame to the camera's: the camera is where the eyes
    // are (see `eye_transform`).
    let camera = eye_transform(&player, &game).to_matrix();
    let hips_to_camera = xf_of(&(camera.inverse() * state.root));
    let arms_in_hips = rig::arms_to_hips(&arms.poses, &hips_to_camera);
    let bones = model
        .rig
        .pose_bones(&state.pose, &arms_in_hips, &arms.hands);

    for (mesh, mut transform) in &mut body {
        *transform = Transform::from_matrix(state.root);
        model.body.skin(&bones, &mut scratch);
        write_pose(&mut meshes, mesh, &scratch);
    }
    if let Ok(mesh) = arm_mesh.single() {
        let bones = rig::reframe(&bones, &hips_to_camera);
        model.arms.skin(&bones, &mut scratch);
        write_pose(&mut meshes, mesh, &scratch);
    }
}

fn write_pose(meshes: &mut Assets<Mesh>, mesh: &Mesh3d, posed: &Skinned) {
    if let Some(mut m) = meshes.get_mut(&mesh.0) {
        m.insert_attribute(Mesh::ATTRIBUTE_POSITION, posed.positions.clone());
        m.insert_attribute(Mesh::ATTRIBUTE_NORMAL, posed.normals.clone());
        m.insert_attribute(Mesh::ATTRIBUTE_TANGENT, posed.tangents.clone());
    }
}
