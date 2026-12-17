//! The player's settings: pace, mouse sensitivity and field of view, kept
//! together in `profile.toml`.
//!
//! The file started out holding only `pace = "4:00"`, so every other field
//! is optional and an old file still reads.

use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::speed::{FASTEST_PACE_S_PER_KM, RunnerProfile, SLOWEST_PACE_S_PER_KM, format_pace};

/// Pace changes by this many seconds per km per step in the menus.
pub const PACE_STEP_S: f32 = 5.0;

/// Radians of turn per pixel of mouse movement at sensitivity 1.0.
pub const BASE_RADIANS_PER_PIXEL: f32 = 0.0024;
/// Mouse sensitivity range and step, as a multiple of the default.
pub const MIN_SENSITIVITY: f32 = 0.2;
pub const MAX_SENSITIVITY: f32 = 4.0;
pub const SENSITIVITY_STEP: f32 = 0.1;

/// Vertical field of view range, step and default, in degrees.
pub const MIN_FOV_DEG: f32 = 50.0;
pub const MAX_FOV_DEG: f32 = 100.0;
pub const FOV_STEP_DEG: f32 = 5.0;
pub const DEFAULT_FOV_DEG: f32 = 75.0;

/// Sound and music volume, from 0 (off) to 1 (as the game mixes it), in
/// steps of a tenth.
pub const VOLUME_STEP: f32 = 0.1;
pub const DEFAULT_VOLUME: f32 = 1.0;

/// How control descriptions are shown on the description holder.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Descriptions {
    /// What the course file says (Purple Pen's per-course choice).
    #[default]
    CourseDefault,
    Symbols,
    Text,
}

impl Descriptions {
    const ALL: [Descriptions; 3] = [
        Descriptions::CourseDefault,
        Descriptions::Symbols,
        Descriptions::Text,
    ];

    /// As shown on the settings page.
    pub fn label(self) -> &'static str {
        match self {
            Descriptions::CourseDefault => "Course default",
            Descriptions::Symbols => "Symbols",
            Descriptions::Text => "Text",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Descriptions::CourseDefault => "course",
            Descriptions::Symbols => "symbols",
            Descriptions::Text => "text",
        }
    }

    /// The next (or previous, for negative `steps`) choice, wrapping.
    pub fn stepped(self, steps: i32) -> Self {
        let at = Self::ALL.iter().position(|d| *d == self).unwrap_or(0) as i32;
        Self::ALL[(at + steps).rem_euclid(Self::ALL.len() as i32) as usize]
    }
}

/// Everything the player can set.
#[derive(Clone, Debug, PartialEq)]
pub struct PlayerSettings {
    /// Pace on a flat path.
    pub profile: RunnerProfile,
    /// Mouse look speed as a multiple of the default.
    pub mouse_sensitivity: f32,
    /// Vertical field of view, in degrees.
    pub fov_deg: f32,
    /// Draw the map itself on the terrain (the old look). Off shows
    /// natural ground: grass, earth, concrete and so on, by what the
    /// ground is.
    pub map_on_ground: bool,
    /// Symbols or text on the description holder.
    pub descriptions: Descriptions,
    /// Borderless fullscreen on the window's current screen.
    pub fullscreen: bool,
    /// The sun casts shadows (trees, buildings, walls, hills). The costly
    /// part of the lighting, so it can be turned off on a slower machine.
    pub shadows: bool,
    /// The map last run, by its folder name (such as `puit-de-laven`), so
    /// the menu can fly over it the next time the game opens.
    pub last_map: Option<String>,
    /// A DSQ (entering a forbidden area, crossing an uncrossable line)
    /// ends the run at once and shows the results. Off, the race carries
    /// on and the DSQ stands at the finish.
    pub end_race_on_dsq: bool,
    /// Footsteps, beeps, wind and everything else but the music, 0 to 1.
    pub sound_volume: f32,
    /// The menu music, 0 to 1.
    pub music_volume: f32,
}

impl Default for PlayerSettings {
    fn default() -> Self {
        PlayerSettings {
            profile: RunnerProfile::default(),
            mouse_sensitivity: 1.0,
            fov_deg: DEFAULT_FOV_DEG,
            map_on_ground: false,
            descriptions: Descriptions::default(),
            fullscreen: false,
            shadows: true,
            last_map: None,
            end_race_on_dsq: false,
            sound_volume: DEFAULT_VOLUME,
            music_volume: DEFAULT_VOLUME,
        }
    }
}

impl PlayerSettings {
    /// The settings file. Numbers are written rounded to their step, so
    /// the file stays readable when edited by hand.
    pub fn to_toml(&self) -> String {
        let mut text = format!(
            "# Your pace on a flat path, minutes:seconds per km.\n\
             pace = \"{}\"\n\
             # Mouse look speed: 1.0 is the default, 2.0 turns twice as fast.\n\
             mouse_sensitivity = {:.1}\n\
             # Vertical field of view in degrees.\n\
             field_of_view = {:.0}\n\
             # true draws the map on the ground; false shows natural ground.\n\
             map_on_ground = {}\n\
             # true fills the screen (F11 toggles it in the game).\n\
             fullscreen = {}\n\
             # true makes the sun cast shadows; false is faster on a slow machine.\n\
             shadows = {}\n\
             # Control descriptions: \"course\" (the course file decides), \"symbols\" or \"text\".\n\
             descriptions = \"{}\"\n\
             # true ends the run at once when you are disqualified; false lets you carry on.\n\
             end_race_on_dsq = {}\n\
             # Volume of the game's sounds and of the menu music, 0.0 to 1.0.\n\
             sound_volume = {:.1}\n\
             music_volume = {:.1}\n",
            self.profile.pace(),
            self.mouse_sensitivity,
            self.fov_deg,
            self.map_on_ground,
            self.fullscreen,
            self.shadows,
            self.descriptions.key(),
            self.end_race_on_dsq,
            self.sound_volume,
            self.music_volume
        );
        if let Some(map) = &self.last_map {
            // A name from a folder: quotes and backslashes are escaped so
            // the file stays valid.
            let escaped = map.replace('\\', "\\\\").replace('"', "\\\"");
            text.push_str(&format!(
                "# The map you ran last; the menu flies over it.\nlast_map = \"{escaped}\"\n"
            ));
        }
        text
    }

    /// Reads a settings file. Missing fields keep their defaults and
    /// numbers out of range are brought into it; a pace that can't be
    /// read is an error, as before.
    pub fn from_toml(text: &str) -> Result<Self, String> {
        #[derive(Deserialize)]
        struct File {
            pace: Option<String>,
            mouse_sensitivity: Option<f32>,
            field_of_view: Option<f32>,
            map_on_ground: Option<bool>,
            fullscreen: Option<bool>,
            shadows: Option<bool>,
            last_map: Option<String>,
            descriptions: Option<String>,
            end_race_on_dsq: Option<bool>,
            sound_volume: Option<f32>,
            music_volume: Option<f32>,
        }
        let file: File = toml::from_str(text).map_err(|e| e.to_string())?;
        let mut s = PlayerSettings::default();
        if let Some(pace) = &file.pace {
            s.profile = RunnerProfile::from_pace(pace).map_err(|e| format!("pace {pace}: {e}"))?;
        }
        if let Some(v) = file.mouse_sensitivity.filter(|v| v.is_finite()) {
            s.mouse_sensitivity = v.clamp(MIN_SENSITIVITY, MAX_SENSITIVITY);
        }
        if let Some(v) = file.field_of_view.filter(|v| v.is_finite()) {
            s.fov_deg = v.clamp(MIN_FOV_DEG, MAX_FOV_DEG);
        }
        if let Some(v) = file.map_on_ground {
            s.map_on_ground = v;
        }
        if let Some(v) = file.fullscreen {
            s.fullscreen = v;
        }
        if let Some(v) = file.shadows {
            s.shadows = v;
        }
        if let Some(v) = file.end_race_on_dsq {
            s.end_race_on_dsq = v;
        }
        if let Some(v) = file.sound_volume.filter(|v| v.is_finite()) {
            s.sound_volume = v.clamp(0.0, 1.0);
        }
        if let Some(v) = file.music_volume.filter(|v| v.is_finite()) {
            s.music_volume = v.clamp(0.0, 1.0);
        }
        s.last_map = file.last_map.filter(|m| !m.trim().is_empty());
        // A word we don't know keeps the default rather than failing the file.
        if let Some(d) = file
            .descriptions
            .and_then(|v| Descriptions::ALL.into_iter().find(|d| d.key() == v))
        {
            s.descriptions = d;
        }
        Ok(s)
    }

    /// Reads the file at `path`. A missing file gives the defaults; a
    /// broken one is an error the caller can report and then ignore.
    pub fn load(path: &Path) -> Result<Self, String> {
        match std::fs::read_to_string(path) {
            Ok(text) => Self::from_toml(&text).map_err(|e| format!("{}: {e}", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(format!("{}: {e}", path.display())),
        }
    }

    /// Writes the file at `path`, creating its folder if needed.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        path.parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(path, self.to_toml()))
            .map_err(|e| format!("{}: {e}", path.display()))
    }

    /// Changes the pace by `steps` of [`PACE_STEP_S`] (positive is
    /// slower), snapping to the step and staying within the allowed range.
    pub fn step_pace(&mut self, steps: i32) {
        let snapped = (self.profile.flat_pace_s_per_km / PACE_STEP_S).round() * PACE_STEP_S;
        self.profile.flat_pace_s_per_km = (snapped + steps as f32 * PACE_STEP_S)
            .clamp(FASTEST_PACE_S_PER_KM, SLOWEST_PACE_S_PER_KM);
    }

    pub fn step_sensitivity(&mut self, steps: i32) {
        let v = self.mouse_sensitivity + steps as f32 * SENSITIVITY_STEP;
        // Round to one decimal so repeated steps don't drift.
        self.mouse_sensitivity =
            ((v * 10.0).round() / 10.0).clamp(MIN_SENSITIVITY, MAX_SENSITIVITY);
    }

    pub fn step_fov(&mut self, steps: i32) {
        let snapped = (self.fov_deg / FOV_STEP_DEG).round() * FOV_STEP_DEG;
        self.fov_deg = (snapped + steps as f32 * FOV_STEP_DEG).clamp(MIN_FOV_DEG, MAX_FOV_DEG);
    }

    pub fn toggle_map_on_ground(&mut self) {
        self.map_on_ground = !self.map_on_ground;
    }

    pub fn toggle_fullscreen(&mut self) {
        self.fullscreen = !self.fullscreen;
    }

    pub fn toggle_shadows(&mut self) {
        self.shadows = !self.shadows;
    }

    pub fn toggle_end_race_on_dsq(&mut self) {
        self.end_race_on_dsq = !self.end_race_on_dsq;
    }

    pub fn step_sound_volume(&mut self, steps: i32) {
        self.sound_volume = stepped_volume(self.sound_volume, steps);
    }

    pub fn step_music_volume(&mut self, steps: i32) {
        self.music_volume = stepped_volume(self.music_volume, steps);
    }

    pub fn step_descriptions(&mut self, steps: i32) {
        self.descriptions = self.descriptions.stepped(steps);
    }

    /// Radians of turn per pixel of mouse movement.
    pub fn radians_per_pixel(&self) -> f32 {
        BASE_RADIANS_PER_PIXEL * self.mouse_sensitivity
    }

    /// The pace as "m:ss".
    pub fn pace(&self) -> String {
        format_pace(self.profile.flat_pace_s_per_km)
    }
}

/// A volume moved by `steps` tenths, rounded so repeated steps don't drift.
fn stepped_volume(v: f32, steps: i32) -> f32 {
    let tenths = (v / VOLUME_STEP).round() + steps as f32;
    (tenths * VOLUME_STEP).clamp(0.0, 1.0)
}

/// Where the player's settings live: `$XDG_CONFIG_HOME/contour/profile.toml`,
/// else `~/.config/contour/profile.toml`.
pub fn settings_path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("contour").join("profile.toml"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let s = PlayerSettings {
            profile: RunnerProfile::from_pace("4:35").unwrap(),
            mouse_sensitivity: 1.7,
            fov_deg: 85.0,
            map_on_ground: true,
            fullscreen: true,
            shadows: false,
            descriptions: Descriptions::Text,
            last_map: Some("puit-de-laven".into()),
            end_race_on_dsq: true,
            sound_volume: 0.6,
            music_volume: 0.0,
        };
        assert_eq!(PlayerSettings::from_toml(&s.to_toml()).unwrap(), s);
        // A name with quotes still round-trips.
        let odd = PlayerSettings {
            last_map: Some("a \"b\" \\c".into()),
            ..PlayerSettings::default()
        };
        assert_eq!(PlayerSettings::from_toml(&odd.to_toml()).unwrap(), odd);
        for d in Descriptions::ALL {
            let s = PlayerSettings {
                descriptions: d,
                ..PlayerSettings::default()
            };
            assert_eq!(PlayerSettings::from_toml(&s.to_toml()).unwrap(), s);
        }
        assert!(!PlayerSettings::default().map_on_ground);
        // Off by default, and both values survive a round trip.
        assert!(!PlayerSettings::default().end_race_on_dsq);
        for on in [false, true] {
            let s = PlayerSettings {
                end_race_on_dsq: on,
                ..PlayerSettings::default()
            };
            assert_eq!(PlayerSettings::from_toml(&s.to_toml()).unwrap(), s);
        }
        assert_eq!(
            PlayerSettings::from_toml(&PlayerSettings::default().to_toml()).unwrap(),
            PlayerSettings::default()
        );
    }

    #[test]
    fn old_files_still_read() {
        // What `RunnerProfile::to_toml` wrote before there were settings.
        let old = RunnerProfile::from_pace("5:15").unwrap().to_toml();
        let s = PlayerSettings::from_toml(&old).unwrap();
        assert_eq!(s.pace(), "5:15");
        assert_eq!(s.mouse_sensitivity, 1.0);
        assert_eq!(s.fov_deg, DEFAULT_FOV_DEG);
        assert!(!s.map_on_ground);
        assert_eq!(s.last_map, None);
        assert_eq!(s.descriptions, Descriptions::CourseDefault);
        assert!(!s.end_race_on_dsq);
        // Shadows are on unless the file says otherwise.
        assert!(s.shadows);
        assert!(
            !PlayerSettings::from_toml("shadows = false")
                .unwrap()
                .shadows
        );
        assert_eq!(s.sound_volume, DEFAULT_VOLUME);
        assert_eq!(s.music_volume, DEFAULT_VOLUME);
        // And the new file still reads as an old profile.
        assert_eq!(
            RunnerProfile::from_toml(&s.to_toml()).unwrap(),
            RunnerProfile::from_pace("5:15").unwrap()
        );
        assert_eq!(
            PlayerSettings::from_toml("").unwrap(),
            PlayerSettings::default()
        );
    }

    #[test]
    fn bad_values() {
        assert!(PlayerSettings::from_toml("pace = \"fast\"").is_err());
        assert!(PlayerSettings::from_toml("pace = ").is_err());
        let s = PlayerSettings::from_toml("mouse_sensitivity = 99\nfield_of_view = 5").unwrap();
        assert_eq!(s.mouse_sensitivity, MAX_SENSITIVITY);
        assert_eq!(s.fov_deg, MIN_FOV_DEG);
    }

    #[test]
    fn descriptions_setting() {
        let mut s = PlayerSettings::default();
        s.step_descriptions(1);
        assert_eq!(s.descriptions, Descriptions::Symbols);
        s.step_descriptions(1);
        assert_eq!(s.descriptions, Descriptions::Text);
        s.step_descriptions(1);
        assert_eq!(s.descriptions, Descriptions::CourseDefault);
        s.step_descriptions(-1);
        assert_eq!(s.descriptions, Descriptions::Text);
        // A word we don't know leaves the default.
        let s = PlayerSettings::from_toml("descriptions = \"hieroglyphs\"").unwrap();
        assert_eq!(s.descriptions, Descriptions::CourseDefault);
    }

    #[test]
    fn volumes_step_clamp_and_load() {
        let mut s = PlayerSettings::default();
        s.step_sound_volume(-3);
        assert_eq!(s.sound_volume, 0.7);
        s.step_sound_volume(-100);
        assert_eq!(s.sound_volume, 0.0);
        s.step_sound_volume(100);
        assert_eq!(s.sound_volume, 1.0);
        s.step_music_volume(-5);
        assert_eq!(s.music_volume, 0.5);
        let s = PlayerSettings::from_toml("sound_volume = 7\nmusic_volume = -1").unwrap();
        assert_eq!((s.sound_volume, s.music_volume), (1.0, 0.0));
    }

    #[test]
    fn steps() {
        let mut s = PlayerSettings::default();
        s.step_pace(1);
        assert_eq!(s.pace(), "4:05");
        s.step_pace(-3);
        assert_eq!(s.pace(), "3:50");
        // An odd pace from the command line snaps to the step.
        s.profile = RunnerProfile::from_pace("4:02").unwrap();
        s.step_pace(1);
        assert_eq!(s.pace(), "4:05");
        s.step_pace(-1000);
        assert_eq!(s.pace(), "2:30");
        s.step_pace(1000);
        assert_eq!(s.pace(), "20:00");

        for _ in 0..7 {
            s.step_sensitivity(1);
        }
        assert_eq!(s.mouse_sensitivity, 1.7);
        s.step_sensitivity(-100);
        assert_eq!(s.mouse_sensitivity, MIN_SENSITIVITY);

        s.step_fov(2);
        assert_eq!(s.fov_deg, 85.0);
        s.step_fov(100);
        assert_eq!(s.fov_deg, MAX_FOV_DEG);
        assert!((PlayerSettings::default().radians_per_pixel() - 0.0024).abs() < 1e-9);
    }

    #[test]
    fn save_and_load() {
        let dir = std::env::temp_dir().join(format!("contour-settings-{}", std::process::id()));
        let path = dir.join("nested").join("profile.toml");
        assert_eq!(
            PlayerSettings::load(&path).unwrap(),
            PlayerSettings::default()
        );
        let mut s = PlayerSettings::default();
        s.step_fov(-1);
        s.save(&path).unwrap();
        assert_eq!(PlayerSettings::load(&path).unwrap(), s);
        std::fs::write(&path, "pace = 7").unwrap();
        assert!(PlayerSettings::load(&path).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
