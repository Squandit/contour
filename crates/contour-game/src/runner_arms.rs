//! The runner's arms.
//!
//! With the map down both arms swing in a running action, in time with the
//! legs (the opposite arm to the foot in front), still at rest and bigger
//! the faster the runner goes, the hands in a loose fist. With the map up
//! they come into the holding pose: the left forearm under the description
//! holder (see `descriptions.rs`, whose holder hangs from the forearm bone
//! kept here) and the hands behind the paper, holding its edges. The two
//! are blended by how far up the map is (`HeldMap::eased`), so the arms
//! come up with the map and go back to swinging when it goes down.
//!
//! The pose is worked out here in the camera's frame by
//! `contour_world::arm` (the swing is level with the body and turned by
//! the camera's pitch, so the arms hang out of view looking ahead and come
//! into view looking down). The arms are part of the runner's model, posed
//! and skinned with the body in `runner_body.rs`, and drawn by the overlay
//! camera (`HELD_LAYER`) as a child of the world camera, so the world never
//! pokes through them. They are lit like the world: a copy of the sun that
//! only lights that layer, and the sky's light on the overlay camera
//! (`lighting.rs`). The held map, compass and holder stay unlit, as they
//! were.

use bevy::camera::visibility::{NoFrustumCulling, RenderLayers};
use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use contour_world::arm::{self, ArmPose, HeldSpot};
use contour_world::gait::Gait;
use contour_world::rig::{self, HandShape, Part};

use crate::Screen;
use crate::descriptions::{self, HolderLayout};
use crate::held_map::{self, HeldMap};
use crate::runner::{GameSet, HELD_LAYER, Player, RunSetup, WorldCamera};
use crate::runner_body::{BodyState, RunnerModel, matrix};

/// One bone of one arm, placed where the pose puts it but not drawn (the
/// model is): `side` 0 left, 1 right; `part` 0 upper arm, 1 forearm,
/// 2 hand (the order of `ArmPose::parts`). The holder hangs from the left
/// forearm.
#[derive(Component)]
pub struct ArmBone {
    side: usize,
    part: usize,
}

/// The arms' mesh.
#[derive(Component)]
pub struct RunnerArms;

/// The left forearm, for the holder to hang from.
#[derive(Resource)]
pub struct ArmRig {
    pub left_forearm: Entity,
}

/// This frame's arms, in the camera's frame, and how closed the hands are.
#[derive(Resource)]
pub struct ArmState {
    pub poses: [ArmPose; 2],
    pub hands: [HandShape; 2],
}

impl Default for ArmState {
    fn default() -> Self {
        ArmState {
            poses: arm::swing_poses(&Gait::new()),
            hands: [HandShape::FIST; 2],
        }
    }
}

pub struct RunnerArmsPlugin;

impl Plugin for RunnerArmsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ArmState>()
            .add_systems(OnEnter(Screen::Running), spawn_arms.in_set(RunSetup::Rest))
            .add_systems(
                Update,
                pose_arms
                    .after(held_map::hold_paper)
                    .in_set(GameSet::View)
                    .run_if(in_state(Screen::Running)),
            );
    }
}

/// The arms' mesh and their bones, as children of the world camera on the
/// overlay layer, and the light for that layer.
pub fn spawn_arms(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    model: Res<RunnerModel>,
    camera: Single<Entity, With<WorldCamera>>,
) {
    commands.insert_resource(ArmState::default());
    commands.spawn((
        RunnerArms,
        Mesh3d(meshes.add(model.mesh(Part::Arms))),
        MeshMaterial3d(model.material.clone()),
        Transform::default(),
        RenderLayers::layer(HELD_LAYER),
        NotShadowCaster,
        NoFrustumCulling,
        ChildOf(*camera),
    ));
    commands.spawn((
        crate::lighting::held_sun(),
        RenderLayers::layer(HELD_LAYER),
        DespawnOnExit(Screen::Running),
    ));
    let mut left_forearm = None;
    for side in 0..2 {
        for part in 0..3 {
            let id = commands
                .spawn((
                    ArmBone { side, part },
                    Transform::default(),
                    Visibility::default(),
                    ChildOf(*camera),
                ))
                .id();
            if side == 0 && part == 1 {
                left_forearm = Some(id);
            }
        }
    }
    if let Some(left_forearm) = left_forearm {
        commands.insert_resource(ArmRig { left_forearm });
    }
}

/// Where the holder and the paper are with the map fully up, in the
/// camera's frame, for the hands to find.
fn held_spot(held: &HeldMap, holder: &HolderLayout) -> HeldSpot {
    let tilt = Quat::from_rotation_x(-held_map::TILT);
    let (holder_centre, holder_rot) = descriptions::holder_up_frame(holder.width);
    HeldSpot {
        holder_centre: holder_centre.to_array(),
        holder_up: (holder_rot * Vec3::Y).to_array(),
        holder_normal: (holder_rot * Vec3::Z).to_array(),
        holder_height: holder.height,
        paper_centre: held.centre_at(1.0).to_array(),
        paper_right: (tilt * Vec3::X).to_array(),
        paper_up: (tilt * Vec3::Y).to_array(),
        paper_normal: (tilt * Vec3::Z).to_array(),
    }
}

/// Swings the arms with the stride, or brings them to the map, and puts
/// every bone where that says.
pub fn pose_arms(
    state: Res<BodyState>,
    player: Res<Player>,
    held: Res<HeldMap>,
    holder: Res<HolderLayout>,
    mut arms: ResMut<ArmState>,
    mut bones: Query<(&ArmBone, &mut Transform)>,
) {
    // The swing is in the level frame the body is in, moved back with the
    // body when looking down; the camera is pitched from it.
    let swing = rig::swing_in_camera(state.shown(), player.pitch);
    let hold = arm::held_poses(&held_spot(&held, &holder));
    let m = held.eased();
    arms.poses = [0, 1].map(|side| arm::blend(&swing[side], &hold[side], m));
    let fist = HandShape::swinging(state.shown().moving());
    arms.hands = [fist.lerp(&HandShape::GRIP, m); 2];
    let parts = arms.poses.map(|p| p.parts());
    for (bone, mut transform) in &mut bones {
        *transform = Transform::from_matrix(matrix(&parts[bone.side][bone.part].1));
    }
}
