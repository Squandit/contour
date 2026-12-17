//! Fades to and from black between screens, instead of cuts.
//!
//! One black sheet over everything. Ask for a change with a [`FadeTo`]
//! message: the screen fades out, the change happens at full black, and
//! the screen fades in again once the new one is ready (for a run, once
//! its 3D world is built). The game opens with a fade in, too.
//!
//! Fades run on real time, so they play while game time is stopped (the
//! pause menu). While one is under way the menus take no input, so a
//! double click can't ask for the same change twice.
//!
//! The menus' drone shots also fade to black round each cut; that sheet
//! sits behind the menu pages instead, so it uses [`curtain`] and
//! [`black`] from here but is driven by the menu.

use bevy::prelude::*;

use crate::race_ui::RestartRun;
use crate::ui_style::UiInput;
use crate::world::MapWorldBuilt;
use crate::{Play, Screen};

/// Seconds to fade out to black.
pub const FADE_OUT_S: f32 = 0.35;
/// Seconds to fade in from black.
pub const FADE_IN_S: f32 = 0.5;
/// Frames held at full black after the change, so the new screen has been
/// built, laid out and drawn once before it is shown.
const SETTLE_FRAMES: u32 = 3;
/// Longest the screen stays black waiting for the new one, in seconds, so
/// a change that never happens can't leave the player staring at black.
const GIVE_UP_S: f32 = 5.0;
/// The longest step a frame may advance a fade, in seconds. A frame that
/// builds a whole world takes a second or more; the fade-in after it
/// should still begin from the start.
const MAX_STEP_S: f32 = 1.0 / 30.0;
/// Above every screen and panel.
const OVERLAY_Z: i32 = 1000;

/// What happens at full black.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Then {
    /// Go to this screen.
    Screen(Screen),
    /// Back at the start with a fresh race, in a running run.
    Restart,
}

/// Fade out, make the change, fade in.
#[derive(Message)]
pub struct FadeTo(pub Then);

#[derive(Clone, Copy, Debug)]
enum Phase {
    Clear,
    Out {
        t: f32,
        then: Then,
    },
    /// Fully black, waiting for the screen that was asked for.
    Black {
        frames: u32,
        waited_s: f32,
        wait_for: Option<Screen>,
    },
    In {
        t: f32,
    },
}

#[derive(Resource)]
pub struct Fade {
    phase: Phase,
    /// A change asked for while another was still fading.
    pending: Option<Then>,
}

impl Fade {
    /// A fade is under way, or about to be.
    pub fn busy(&self) -> bool {
        !matches!(self.phase, Phase::Clear) || self.pending.is_some()
    }

    /// How black the overlay is, 0 to 1.
    fn alpha(&self) -> f32 {
        let smooth = |x: f32| {
            let x = x.clamp(0.0, 1.0);
            x * x * (3.0 - 2.0 * x)
        };
        match self.phase {
            Phase::Clear => 0.0,
            Phase::Out { t, .. } => smooth(t / FADE_OUT_S),
            Phase::Black { .. } => 1.0,
            Phase::In { t } => 1.0 - smooth(t / FADE_IN_S),
        }
    }
}

impl Default for Fade {
    /// Starts black, so the game opens with a fade in.
    fn default() -> Self {
        Fade {
            phase: Phase::Black {
                frames: 0,
                waited_s: 0.0,
                wait_for: None,
            },
            pending: None,
        }
    }
}

/// The full-screen black sheet.
#[derive(Component)]
struct Overlay;

/// Black with this much opacity.
pub fn black(alpha: f32) -> BackgroundColor {
    BackgroundColor(Color::srgba(0.0, 0.0, 0.0, alpha))
}

/// A clear, full-screen black sheet at UI layer `z`, ready to be faded by
/// setting its [`black`] alpha.
pub fn curtain(z: i32) -> impl Bundle {
    (
        Node {
            position_type: PositionType::Absolute,
            left: px(0),
            top: px(0),
            width: percent(100),
            height: percent(100),
            ..default()
        },
        black(0.0),
        GlobalZIndex(z),
    )
}

pub struct FadePlugin;

impl Plugin for FadePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Fade>()
            .add_message::<FadeTo>()
            .add_systems(Startup, spawn_overlay)
            .add_systems(Update, (queue, advance, paint).chain());
    }
}

fn spawn_overlay(mut commands: Commands) {
    // The game opens on black and fades in. `curtain` already carries a
    // background colour, so the starting black is inserted after spawning:
    // a bundle can't hold the same component twice.
    commands
        .spawn((Overlay, curtain(OVERLAY_Z)))
        .insert(black(1.0));
}

/// Takes the changes asked for. One at a time: a change asked for during a
/// fade waits for it to finish, and asking twice for the same one is once.
fn queue(mut asked: MessageReader<FadeTo>, mut fade: ResMut<Fade>) {
    for FadeTo(then) in asked.read() {
        let in_progress = matches!(fade.phase, Phase::Out { then: t, .. } if t == *then);
        if !in_progress && fade.pending != Some(*then) {
            fade.pending = Some(*then);
        }
    }
}

/// Moves the fade on by a frame, making the change at full black.
#[allow(clippy::too_many_arguments)] // Bevy systems take their data as parameters.
fn advance(
    time: Res<Time<Real>>,
    mut fade: ResMut<Fade>,
    screen: Res<State<Screen>>,
    built: Option<Res<MapWorldBuilt>>,
    mut next_screen: ResMut<NextState<Screen>>,
    mut next_play: ResMut<NextState<Play>>,
    mut restart: MessageWriter<RestartRun>,
) {
    let dt = time.delta_secs().min(MAX_STEP_S);
    fade.phase = match fade.phase {
        Phase::Clear => match fade.pending.take() {
            Some(then) => Phase::Out { t: 0.0, then },
            None => Phase::Clear,
        },
        Phase::Out { t, then } => {
            let t = t + dt;
            if t < FADE_OUT_S {
                Phase::Out { t, then }
            } else {
                let wait_for = match then {
                    Then::Screen(to) => {
                        next_screen.set(to);
                        Some(to)
                    }
                    Then::Restart => {
                        restart.write(RestartRun);
                        NextState::set_if_neq(&mut next_play, Play::Running);
                        None
                    }
                };
                Phase::Black {
                    frames: 0,
                    waited_s: 0.0,
                    wait_for,
                }
            }
        }
        Phase::Black {
            frames,
            waited_s,
            wait_for,
        } => {
            let (frames, waited_s) = (frames + 1, waited_s + dt);
            // A run is ready when its world stands; the other screens as
            // soon as they are up.
            let arrived = wait_for
                .is_none_or(|to| *screen.get() == to && (to != Screen::Running || built.is_some()));
            if (frames >= SETTLE_FRAMES && arrived) || waited_s >= GIVE_UP_S {
                Phase::In { t: 0.0 }
            } else {
                Phase::Black {
                    frames,
                    waited_s,
                    wait_for,
                }
            }
        }
        Phase::In { t } => {
            let t = t + dt;
            if t < FADE_IN_S {
                Phase::In { t }
            } else {
                Phase::Clear
            }
        }
    };
}

/// Shows the fade on the overlay, hidden altogether when clear.
fn paint(
    fade: Res<Fade>,
    mut overlay: Single<(&mut BackgroundColor, &mut Visibility), With<Overlay>>,
) {
    let alpha = fade.alpha();
    let (color, visibility) = &mut *overlay;
    let wanted = black(alpha);
    if color.0 != wanted.0 {
        **color = wanted;
    }
    let wanted = if alpha > 0.0 {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    };
    if **visibility != wanted {
        **visibility = wanted;
    }
}

/// The menus take no input while a fade is under way. Runs last in the
/// frame's input gathering (see `ui_style`).
pub fn block_input(fade: Res<Fade>, mut input: ResMut<UiInput>) {
    if fade.busy() {
        input.activated.clear();
        input.steps.clear();
        input.back = false;
    }
}
