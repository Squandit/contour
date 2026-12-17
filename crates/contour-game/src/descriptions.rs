//! The description holder on the runner's left forearm.
//!
//! The holder is a clear plastic board strapped on the back of the left
//! forearm with elastic bands, with the control descriptions in it. The
//! forearm is a real arm (see `runner_arms.rs`): it comes up from the bottom
//! of the screen with the paper map (right mouse button), with
//! the hand reaching round behind the map. The holder is a child of that
//! forearm, so it goes where the arm goes, and is only shown while the map
//! is up. It shows the control descriptions of the course being run:
//! symbols, text or both, from the course file or the player's setting.
//! The sheet is drawn by `contour_render` as a texture with mipmaps, like
//! the paper map.

use bevy::camera::visibility::RenderLayers;
use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use contour_map::course::DescriptionStyle;
use contour_render::{SheetOptions, draw_sheet, sheet_rows};
use contour_rules::Descriptions;
use contour_world::arm::{self, FOREARM_BEHIND_HOLDER_M, FOREARM_M};
use contour_world::sweep::bake_light;

use crate::held_map::{self, HeldMap};
use crate::runner::{GameSet, HELD_LAYER, RunSetup};
use crate::runner_arms::{self, ArmRig};
use crate::runner_body::{RunnerModel, mesh_from};
use crate::settings::Settings;
use crate::textures::mipmapped_image;
use crate::{Game, Screen};

/// Pixels per description box in the texture.
const CELL_PX: f32 = 64.0;
/// The biggest a box is on the holder, in metres (the standard says 5 to
/// 7 mm on paper; held at arm's length on a screen it needs to be more).
const CELL_M: f32 = 0.011;
/// The widest the sheet may be, in metres.
const MAX_WIDTH_M: f32 = 0.32;
/// Rows after which a symbol sheet starts another column, and the same
/// for text, whose columns are wider.
const SYMBOL_ROWS_PER_COLUMN: usize = 14;
const TEXT_ROWS_PER_COLUMN: usize = 22;
/// The sheet's right edge, in metres left of the view's centre line.
const RIGHT_EDGE_X: f32 = -0.075;
/// Where the middle of the holder is when up, up the view and away from
/// the eyes. (Put away it goes down with the arm it is strapped to.)
const UP_Y: f32 = -0.04;
const DISTANCE: f32 = 0.3;
/// The holder leans back like the map. The forearm comes up from the
/// bottom left, so it leans a little towards the middle of the view.
const LEAN: f32 = 0.35;
const ROLL: f32 = -0.1;
/// Border of the board round the sheet.
const BORDER_M: f32 = 0.006;
/// How far above the holder's top edge the wrist is (the cuff is here).
const WRIST_ABOVE_M: f32 = 0.03;
/// The elastic bands under the board: the gap from its bottom edge to the
/// first, and between bands.
const BAND_GAP_M: f32 = 0.012;
const BAND_SPACING_M: f32 = 0.036;

/// The holder as built: the sheet's width, and the board's whole height
/// with its border, in metres. The arm needs both to lie under it.
#[derive(Resource, Clone, Copy)]
pub struct HolderLayout {
    pub width: f32,
    pub height: f32,
}

/// The holder.
#[derive(Component)]
struct DescriptionHolder;

pub struct DescriptionsPlugin;

impl Plugin for DescriptionsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            OnEnter(Screen::Running),
            spawn_holder
                .in_set(RunSetup::Rest)
                .after(runner_arms::spawn_arms),
        )
        .add_systems(
            Update,
            hold_descriptions
                .after(held_map::hold_paper)
                .in_set(GameSet::View)
                .run_if(in_state(Screen::Running)),
        );
    }
}

/// What to draw: the course file's choice unless the player overrides it.
pub fn style_for(setting: Descriptions, course: DescriptionStyle) -> DescriptionStyle {
    match setting {
        Descriptions::CourseDefault => course,
        Descriptions::Symbols => DescriptionStyle::Symbols,
        Descriptions::Text => DescriptionStyle::Text,
    }
}

/// Where the middle of the holder is with the map up, in the camera's
/// frame, and how it is turned (its Y up the sheet, its Z towards the
/// eyes). The arm lies under it.
pub fn holder_up_frame(sheet_width: f32) -> (Vec3, Quat) {
    (
        Vec3::new(RIGHT_EDGE_X - sheet_width / 2.0, UP_Y, -DISTANCE),
        Quat::from_rotation_x(-LEAN) * Quat::from_rotation_z(ROLL),
    )
}

/// The sheet of the course being run as a texture, and its size in
/// pixels.
fn sheet_image(game: &Game, setting: Descriptions) -> (Image, (u32, u32)) {
    let course = &game.event.courses[game.course.index];
    let style = style_for(setting, course.description_style);
    let per_column = if style == DescriptionStyle::Symbols {
        SYMBOL_ROWS_PER_COLUMN
    } else {
        TEXT_ROWS_PER_COLUMN
    };
    let max_columns = if style == DescriptionStyle::Symbols {
        4
    } else {
        2
    };
    let opts = SheetOptions {
        cell_px: CELL_PX,
        columns: sheet_rows(&game.event, course)
            .div_ceil(per_column)
            .clamp(1, max_columns) as u32,
        style,
    };
    let pixmap = draw_sheet(&game.event, course, &opts);
    let size = (pixmap.width(), pixmap.height());
    (mipmapped_image(pixmap.take(), size.0, size.1), size)
}

/// Strap the holder on the left forearm, hidden until the map comes up.
#[allow(clippy::too_many_arguments)] // Bevy systems take their data as parameters.
fn spawn_holder(
    mut commands: Commands,
    game: Res<Game>,
    settings: Res<Settings>,
    mut images: ResMut<Assets<Image>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    rig: Res<ArmRig>,
    model: Res<RunnerModel>,
) {
    let (image, (w_px, h_px)) = sheet_image(&game, settings.descriptions);
    // Metres per pixel: boxes are CELL_M, unless that makes it too wide.
    let per_px = (CELL_M / CELL_PX).min(MAX_WIDTH_M / w_px as f32);
    let size = Vec2::new(w_px as f32 * per_px, h_px as f32 * per_px);
    let board_height = size.y + 2.0 * BORDER_M;
    commands.insert_resource(HolderLayout {
        width: size.x,
        height: board_height,
    });

    let flat = |color: Color| StandardMaterial {
        base_color: color,
        unlit: true,
        double_sided: true,
        cull_mode: None,
        ..default()
    };
    let sheet = materials.add(StandardMaterial {
        base_color_texture: Some(images.add(image)),
        ..flat(Color::WHITE)
    });
    let board = materials.add(flat(Color::srgb(0.1, 0.1, 0.12)));
    // The bands are vertex-coloured, with the light baked in like the arm.
    let band_material = materials.add(StandardMaterial {
        base_color: Color::WHITE,
        unlit: true,
        ..default()
    });

    // The holder's own frame is the forearm's, moved up to where the sheet
    // lies: the wrist is just above the top edge, and the board sits on the
    // back of the forearm, a hair in front of it.
    let up = FOREARM_M - (board_height / 2.0 + WRIST_ABOVE_M);
    let root = commands
        .spawn((
            DescriptionHolder,
            Transform::from_xyz(0.0, up, FOREARM_BEHIND_HOLDER_M),
            Visibility::Hidden,
            ChildOf(rig.left_forearm),
        ))
        .id();
    // Each layer a hair in front of the one behind, so none flicker.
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
    commands.spawn((
        piece(
            meshes.add(Rectangle::new(
                size.x + 2.0 * BORDER_M,
                size.y + 2.0 * BORDER_M,
            )),
            board,
            Transform::from_xyz(0.0, 0.0, 0.0008),
        ),
        ChildOf(root),
    ));
    commands.spawn((
        piece(
            meshes.add(Rectangle::new(size.x, size.y)),
            sheet,
            Transform::from_xyz(0.0, 0.0, 0.0016),
        ),
        ChildOf(root),
    ));
    // Two elastic bands round the forearm just below the board, when the
    // forearm reaches that far (a tall sheet covers it all). They are
    // meshes in the forearm's own frame, so move them down to it.
    let board_bottom = up - board_height / 2.0;
    for k in 0..2 {
        let y = board_bottom - BAND_GAP_M - 0.014 - BAND_SPACING_M * k as f32;
        if y < -0.005 {
            continue;
        }
        let mut data = match model.forearm_section(y) {
            Some((centre, radii)) => arm::band_mesh_round(y, centre, radii),
            None => arm::band_mesh(y),
        };
        bake_light(&mut data, [0.25, 0.3, 0.9], 0.5);
        commands.spawn((
            piece(
                meshes.add(mesh_from(&data)),
                band_material.clone(),
                Transform::from_xyz(0.0, -up, -FOREARM_BEHIND_HOLDER_M),
            ),
            ChildOf(root),
        ));
    }
}

/// Shows the holder while the map is up.
fn hold_descriptions(
    held: Res<HeldMap>,
    mut holder: Single<&mut Visibility, With<DescriptionHolder>>,
) {
    **holder = if held.amount > 0.001 {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    };
}
