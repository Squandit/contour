//! Menu music: the owner's own track (`assets/music/menu.mp3`, see the
//! README beside it), looped while any menu page is up and stopped when a
//! run, the loading screen or the course setter takes over.
//!
//! Not built headless (`build_app`), where Bevy's audio plugin is off.

use bevy::audio::{AudioSink, AudioSinkPlayback, AudioSource, PlaybackSettings, Volume};
use bevy::prelude::*;

use crate::Screen;
use crate::settings::Settings;

/// Loudness of the music, linear (1.0 = as recorded). It sits under the
/// menus, not over them.
const MUSIC_VOL: f32 = 0.42;

pub struct MusicPlugin;

impl Plugin for MusicPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(Screen::Menu), start_music)
            .add_systems(Update, follow_music_volume);
    }
}

/// The menu music, so its volume can follow the setting.
#[derive(Component)]
struct MenuMusic;

/// Starts the loop from the top each time the menus open. The menu pages
/// are sub-states of `Screen::Menu`, so moving between them doesn't
/// restart it. The handle is loaded here, not at `Startup`, because the
/// first `OnEnter` runs before `Startup` does; keeping it means the track
/// is decoded from disk only once.
fn start_music(
    mut commands: Commands,
    assets: Res<AssetServer>,
    settings: Res<Settings>,
    mut track: Local<Option<Handle<AudioSource>>>,
) {
    let track = track.get_or_insert_with(|| assets.load("music/menu.mp3"));
    commands.spawn((
        AudioPlayer(track.clone()),
        PlaybackSettings::LOOP.with_volume(Volume::Linear(MUSIC_VOL * settings.music_volume)),
        MenuMusic,
        DespawnOnExit(Screen::Menu),
    ));
}

/// Moves the playing track to a changed music volume.
fn follow_music_volume(settings: Res<Settings>, mut music: Query<&mut AudioSink, With<MenuMusic>>) {
    if !settings.is_changed() {
        return;
    }
    for mut sink in &mut music {
        sink.set_volume(Volume::Linear(MUSIC_VOL * settings.music_volume));
    }
}
