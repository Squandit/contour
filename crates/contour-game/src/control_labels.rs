//! Control codes floating above the flags.
//!
//! Within about 15 m of a flag, the code on its punch unit ("34") floats
//! above it, fading in as you come closer. Only the code, not the number on
//! the course: that's what a runner checks at a real control (owner's
//! call). A control with no code falls back to its course number. The
//! labels are ordinary UI text, moved to where the flag is on screen every
//! frame with the camera's `world_to_viewport`, so they always face the
//! camera and stay the same size.
//!
//! The distances and the fade are in `contour_rules::flags`
//! (`LABEL_RANGE_M`, `LABEL_FULL_M`, `label_opacity`). Labels show through
//! trees and hills; only distance hides them.

use bevy::color::Alpha;
use bevy::prelude::*;
use contour_map::Point;
use contour_rules::{LABEL_RANGE_M, label_opacity};

use crate::runner::{GameSet, Player, RunSetup, WorldCamera, eye_transform};
use crate::{Game, Screen};

/// Height of the flag, as built in `world.rs`; the label floats above it.
const FLAG_TOP_M: f32 = 0.8;
/// How far above the top of the flag the label's bottom edge floats.
const FLOAT_M: f32 = 0.3;
/// Size of the label's box in pixels. The text sits at the bottom, centred.
const BOX_W_PX: f32 = 160.0;
const BOX_H_PX: f32 = 80.0;
/// Text size in pixels.
const CODE_PX: f32 = 46.0;
/// The most the opacity may change by before the text is recoloured.
const ALPHA_STEP: f32 = 0.02;

/// One label: where the flag stands and what its box is doing.
#[derive(Component)]
struct FlagLabel {
    /// Where the flag stands on the ground.
    ground: Point,
    /// The point in the world the box's bottom edge is anchored to.
    anchor: Vec3,
    /// The opacity the text was last coloured with.
    alpha: f32,
}

/// A line of text in a label, with the colours it fades from.
#[derive(Component)]
struct LabelText {
    colour: Color,
}

/// The shadow's full-strength colour, behind every label text.
const SHADOW: Color = Color::srgba(0.0, 0.0, 0.0, 0.8);

pub struct ControlLabelsPlugin;

impl Plugin for ControlLabelsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            OnEnter(Screen::Running),
            spawn_labels.in_set(RunSetup::Rest),
        )
        .add_systems(
            Update,
            place_labels
                .in_set(GameSet::View)
                .run_if(in_state(Screen::Running)),
        );
    }
}

/// A hidden box for every flag that has something to show.
fn spawn_labels(mut commands: Commands, game: Res<Game>) {
    for label in &game.course.labels {
        let shown = match label.code.as_deref().filter(|c| !c.is_empty()) {
            Some(code) => code.to_string(),
            None if label.on_course() => label.number_text(),
            None => continue,
        };
        let ground = game.heights.sample(label.position);
        let anchor = Vec3::new(
            label.position.x as f32,
            ground + FLAG_TOP_M + FLOAT_M,
            -label.position.y as f32,
        );
        let root = commands
            .spawn((
                FlagLabel {
                    ground: label.position,
                    anchor,
                    alpha: 0.0,
                },
                Node {
                    position_type: PositionType::Absolute,
                    width: px(BOX_W_PX),
                    height: px(BOX_H_PX),
                    flex_direction: FlexDirection::Column,
                    justify_content: JustifyContent::FlexEnd,
                    align_items: AlignItems::Center,
                    ..default()
                },
                Visibility::Hidden,
                DespawnOnExit(Screen::Running),
            ))
            .id();
        commands.spawn((text(shown, CODE_PX, Color::WHITE), ChildOf(root)));
    }
}

/// A line of label text, invisible until the label is placed.
fn text(string: String, size: f32, colour: Color) -> impl Bundle {
    (
        LabelText { colour },
        Text::new(string),
        TextFont::from_font_size(size),
        TextColor(colour.with_alpha(0.0)),
        TextShadow {
            offset: Vec2::splat(2.0),
            color: SHADOW.with_alpha(0.0),
        },
    )
}

/// Moves each label to its flag on screen and fades it with the distance.
fn place_labels(
    player: Res<Player>,
    game: Res<Game>,
    camera: Single<&Camera, With<WorldCamera>>,
    ui_scale: Res<UiScale>,
    mut labels: Query<(&mut FlagLabel, &mut Node, &mut Visibility, &Children)>,
    mut texts: Query<(&LabelText, &mut TextColor, &mut TextShadow)>,
) {
    // The camera as it is now. The transform it was given last frame is a
    // frame late, and the labels would trail the flags when running.
    let eye = GlobalTransform::from(eye_transform(&player, &game));
    for (mut label, mut node, mut visibility, children) in &mut labels {
        let distance = player.pos.distance(label.ground);
        let mut alpha = if distance < LABEL_RANGE_M {
            label_opacity(distance)
        } else {
            0.0
        };
        let on_screen = if alpha > 0.0 {
            camera.world_to_viewport(&eye, label.anchor).ok()
        } else {
            None
        };
        if on_screen.is_none() {
            alpha = 0.0;
        }
        if let Some(at) = on_screen {
            // `world_to_viewport` gives window pixels, but UI pixels are
            // design pixels that `UiScale` stretches to the window
            // (`ui_style.rs`). Without this the label drifts off its flag,
            // further the further from the top-left corner it is.
            let at = at / ui_scale.0;
            // The bottom edge of the box, centred, on the anchor.
            node.left = px(at.x - BOX_W_PX / 2.0);
            node.top = px(at.y - BOX_H_PX);
        }
        let wanted = if alpha > 0.0 {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
        if *visibility != wanted {
            *visibility = wanted;
        }
        // Recolour only when the opacity has really moved (or reached an end).
        let ends = (alpha == 0.0) != (label.alpha == 0.0) || (alpha == 1.0) != (label.alpha == 1.0);
        if !ends && (alpha - label.alpha).abs() < ALPHA_STEP {
            continue;
        }
        label.alpha = alpha;
        for child in children.iter() {
            if let Ok((look, mut colour, mut shadow)) = texts.get_mut(child) {
                colour.0 = look.colour.with_alpha(alpha);
                shadow.color = SHADOW.with_alpha(SHADOW.alpha() * alpha);
            }
        }
    }
}
