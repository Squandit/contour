//! Set `CONTOUR_SCREENSHOT=out.png` to save a screenshot and quit. Used to
//! check rendering on machines without a screen. For a gallery of views to
//! compare textures, see `CONTOUR_SHOTS` in `shots.rs`.

use std::path::PathBuf;

use bevy::prelude::*;
use bevy::render::view::screenshot::{Screenshot, save_to_disk};

use crate::Screen;

#[derive(Resource)]
pub struct AutoScreenshot {
    path: Option<PathBuf>,
    frames: u32,
}

impl AutoScreenshot {
    pub fn from_env() -> Self {
        AutoScreenshot {
            path: std::env::var_os("CONTOUR_SCREENSHOT").map(PathBuf::from),
            frames: 0,
        }
    }
}

/// Takes the screenshot 30 frames after loading is over (so a run started
/// from the command line is shown, not its loading screen), and quits 60
/// frames later.
pub fn auto_screenshot(
    mut commands: Commands,
    screen: Option<Res<State<Screen>>>,
    mut shot: ResMut<AutoScreenshot>,
    mut exit: MessageWriter<AppExit>,
) {
    let Some(path) = shot.path.clone() else {
        return;
    };
    if screen.is_some_and(|s| *s.get() == Screen::Loading) {
        return;
    }
    shot.frames += 1;
    if shot.frames == 30 {
        commands
            .spawn(Screenshot::primary_window())
            .observe(save_to_disk(path));
    }
    if shot.frames == 90 {
        exit.write(AppExit::Success);
    }
}
