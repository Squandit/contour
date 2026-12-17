//! The running speed model from `docs/design.md`:
//!
//! ```text
//! speed = base pace × ground factor × slope factor × effort
//! ```
//!
//! Fatigue is left out for now.

use std::fmt;

use serde::{Deserialize, Serialize};

/// Speed factor while the map is raised (the owner set it to 0.8).
pub const READING_FACTOR: f32 = 0.8;

/// Speed factor while sprinting. You can't read the map at the same time.
pub const SPRINT_FACTOR: f32 = 1.35;

/// Fastest speed the model ever gives, in m/s (about 1:51 per km), high
/// enough that a quick runner sprinting downhill isn't capped.
pub const MAX_SPEED_M_S: f32 = 9.0;

/// How hard the runner is going this moment.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Effort {
    /// Running at base pace.
    #[default]
    Run,
    /// Map raised: slower, by [`READING_FACTOR`].
    ReadingMap,
    /// Sprinting: faster, by [`SPRINT_FACTOR`], and the map stays down.
    Sprint,
}

impl Effort {
    pub fn factor(self) -> f32 {
        match self {
            Effort::Run => 1.0,
            Effort::ReadingMap => READING_FACTOR,
            Effort::Sprint => SPRINT_FACTOR,
        }
    }
}

/// Slowest speed on ground you can move through at all, in m/s. Keeps the
/// runner from getting stuck on a steep slope in thick green.
pub const MIN_SPEED_M_S: f32 = 0.1;

/// Fastest pace a player can set, in seconds per km (2:30).
pub const FASTEST_PACE_S_PER_KM: f32 = 150.0;

/// Slowest pace a player can set, in seconds per km (20:00).
pub const SLOWEST_PACE_S_PER_KM: f32 = 1200.0;

/// How quickly speed falls going uphill (per unit of gradient), at full
/// effort. Only [`UPHILL_COST_SHARE`] of that cost applies, and that share
/// is the number to tune by feel.
const UPHILL_RATE: f32 = 4.5;

/// How much of the uphill cost applies. 0.3 (the owner's call, after the
/// first play test: the full curve made every hill crawl and they wanted
/// to be about 70% quicker up them).
const UPHILL_COST_SHARE: f32 = 0.3;

/// How quickly speed falls going downhill past the fastest gradient.
const DOWNHILL_RATE: f32 = 2.0;

/// The downhill gradient you run fastest on.
const FASTEST_GRADIENT: f32 = -0.05;

/// A player's running ability.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct RunnerProfile {
    /// Pace on a flat path, in seconds per km.
    pub flat_pace_s_per_km: f32,
}

impl Default for RunnerProfile {
    /// 4:00 per km. Real paces feel slow in first person, so the default
    /// is quicker than most people run; players set their own with
    /// `--pace`.
    fn default() -> Self {
        RunnerProfile {
            flat_pace_s_per_km: 240.0,
        }
    }
}

impl RunnerProfile {
    /// A profile from a pace such as "5:15" (minutes and seconds per km).
    pub fn from_pace(pace: &str) -> Result<Self, PaceError> {
        Ok(RunnerProfile {
            flat_pace_s_per_km: parse_pace(pace)?,
        })
    }

    /// Flat path pace as "m:ss".
    pub fn pace(&self) -> String {
        format_pace(self.flat_pace_s_per_km)
    }

    /// The profile as the player's settings file, `pace = "4:00"`.
    pub fn to_toml(&self) -> String {
        format!(
            "# Your pace on a flat path, minutes:seconds per km.\npace = \"{}\"\n",
            self.pace()
        )
    }

    /// Reads a settings file written by [`RunnerProfile::to_toml`] (or by
    /// hand).
    pub fn from_toml(text: &str) -> Result<Self, String> {
        #[derive(Deserialize)]
        struct File {
            pace: String,
        }
        let file: File = toml::from_str(text).map_err(|e| e.to_string())?;
        Self::from_pace(&file.pace).map_err(|e| format!("pace {}: {e}", file.pace))
    }

    /// Speed on a flat path, in m/s.
    pub fn flat_speed_m_s(&self) -> f32 {
        let pace = self
            .flat_pace_s_per_km
            .clamp(FASTEST_PACE_S_PER_KM, SLOWEST_PACE_S_PER_KM);
        1000.0 / pace
    }
}

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum PaceError {
    #[error("pace {0:?} should look like 5:15 (minutes:seconds per km)")]
    Format(String),
    #[error("pace {0} is outside 2:30 to 20:00 per km")]
    OutOfRange(String),
}

/// Parses a pace such as "5:15" or "4:05" into seconds per km.
pub fn parse_pace(s: &str) -> Result<f32, PaceError> {
    let bad = || PaceError::Format(s.to_string());
    let (min, sec) = s.trim().split_once(':').ok_or_else(bad)?;
    if sec.len() != 2 {
        return Err(bad());
    }
    let min: u32 = min.parse().map_err(|_| bad())?;
    let sec: u32 = sec.parse().map_err(|_| bad())?;
    if sec >= 60 {
        return Err(bad());
    }
    let pace = (min * 60 + sec) as f32;
    if !(FASTEST_PACE_S_PER_KM..=SLOWEST_PACE_S_PER_KM).contains(&pace) {
        return Err(PaceError::OutOfRange(s.trim().to_string()));
    }
    Ok(pace)
}

/// Formats seconds per km as "m:ss", rounded to the nearest second.
pub fn format_pace(s_per_km: f32) -> String {
    let total = s_per_km.max(0.0).round() as u32;
    format!("{}:{:02}", total / 60, total % 60)
}

/// A pace formatter for use in `format!`.
pub struct Pace(pub f32);

impl fmt::Display for Pace {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&format_pace(self.0))
    }
}

/// How slope changes speed, as a factor of flat speed (flat = 1.0).
///
/// `gradient` is rise over run along the direction of travel: 0.1 is a 10%
/// climb, -0.1 a 10% descent.
///
/// The curve is in the style of Tobler's hiking function, an exponential
/// either side of a peak, but steeper uphill and gentler downhill to suit
/// running:
///
/// - Uphill (gradient >= 0): the full-length cost is `exp(-4.5 * g)`, only
///   30% of it applies (the owner's call after the first play test: the
///   whole cost made hills crawl and they wanted to be about 70% quicker
///   up them). That gives 0.94 at 5%, 0.89 at 10%, 0.82 at 20%, 0.78 at
///   30% and 0.73 at 50%.
/// - Downhill (gradient < 0): `exp(2.0 * (0.05 - |g + 0.05|))`. Fastest at
///   5% down (1.105), back to flat speed at 10% down, then slower: 0.82 at
///   20%, 0.67 at 30%, 0.45 at 50% and 0.17 at 100% (45 degrees).
///
/// The two halves meet at flat ground. The result never goes below 0.05.
pub fn slope_factor(gradient: f32) -> f32 {
    let g = finite_or_zero(gradient).clamp(-3.0, 3.0);
    let f = if g >= 0.0 {
        // The cost of climbing at full running effort, taken at 30%.
        let cost = 1.0 - (-UPHILL_RATE * g).exp();
        1.0 - UPHILL_COST_SHARE * cost
    } else {
        let from_peak = (g - FASTEST_GRADIENT).abs();
        (DOWNHILL_RATE * (FASTEST_GRADIENT.abs() - from_peak)).exp()
    };
    f.max(0.05)
}

/// Running speed in m/s.
///
/// - `ground_factor`: from [`crate::Behaviour::speed`] (1.0 = flat path).
///   0 means the ground can't be crossed and gives 0.
/// - `gradient`: rise over run along the direction of travel, see
///   [`slope_factor`].
/// - `effort`: running, reading the map or sprinting, see [`Effort`].
///
/// The result is between [`MIN_SPEED_M_S`] and [`MAX_SPEED_M_S`] whenever
/// the ground can be crossed.
pub fn speed_m_s(
    profile: &RunnerProfile,
    ground_factor: f32,
    gradient: f32,
    effort: Effort,
) -> f32 {
    let ground = finite_or_zero(ground_factor).clamp(0.0, 2.0);
    if ground <= 0.0 {
        return 0.0;
    }
    let v = profile.flat_speed_m_s() * ground * slope_factor(gradient) * effort.factor();
    v.clamp(MIN_SPEED_M_S, MAX_SPEED_M_S)
}

/// Speed factor of a stairway going up, relative to flat path pace.
pub const STAIRS_UP: f32 = 0.75;

/// Speed factor of a stairway going down, relative to flat path pace.
pub const STAIRS_DOWN: f32 = 0.85;

/// On stairs, a gradient between plus and minus this counts as level (a
/// landing, or crossing the flight sideways), and gets the mean of up and
/// down.
pub const STAIRS_LEVEL_GRADIENT: f32 = 0.02;

/// How fast you take stairs, as a factor of flat path pace.
///
/// Stairs are a fixed speed: 0.75 going up and 0.85 going down. The
/// gradient only says which way you are going. The ramp the importer
/// levels a flight into is as steep as the steps themselves (0.17 m risers
/// on 0.30 m treads is 57%), and the slope curve would make that crawl,
/// but a runner takes steps at about the same pace whatever the rise.
pub fn stairs_factor(gradient: f32) -> f32 {
    let g = finite_or_zero(gradient);
    if g > STAIRS_LEVEL_GRADIENT {
        STAIRS_UP
    } else if g < -STAIRS_LEVEL_GRADIENT {
        STAIRS_DOWN
    } else {
        (STAIRS_UP + STAIRS_DOWN) / 2.0
    }
}

/// Running speed in m/s on stairs: [`stairs_factor`] of flat pace, times
/// the effort. The slope curve and the ground raster are not used.
pub fn stairs_speed_m_s(profile: &RunnerProfile, gradient: f32, effort: Effort) -> f32 {
    let v = profile.flat_speed_m_s() * stairs_factor(gradient) * effort.factor();
    v.clamp(MIN_SPEED_M_S, MAX_SPEED_M_S)
}

fn finite_or_zero(v: f32) -> f32 {
    if v.is_finite() { v } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.01
    }

    #[test]
    fn pace_round_trip() {
        assert_eq!(parse_pace("5:15").unwrap(), 315.0);
        assert_eq!(parse_pace(" 4:00 ").unwrap(), 240.0);
        let p = RunnerProfile::from_pace("5:15").unwrap();
        assert_eq!(p.pace(), "5:15");
        assert_eq!(RunnerProfile::default().pace(), "4:00");
        assert_eq!(format_pace(299.6), "5:00");
        assert_eq!(Pace(245.0).to_string(), "4:05");
    }

    #[test]
    fn profile_file_round_trip() {
        let p = RunnerProfile::from_pace("3:45").unwrap();
        assert_eq!(RunnerProfile::from_toml(&p.to_toml()).unwrap(), p);
        assert!(RunnerProfile::from_toml("pace = \"fast\"").is_err());
        assert!(RunnerProfile::from_toml("").is_err());
    }

    #[test]
    fn bad_paces() {
        for s in ["", "5", "5:7", "5:60", "a:10", "5:150", "-1:00"] {
            assert!(matches!(parse_pace(s), Err(PaceError::Format(_))), "{s:?}");
        }
        assert!(matches!(parse_pace("1:00"), Err(PaceError::OutOfRange(_))));
        assert!(matches!(parse_pace("30:00"), Err(PaceError::OutOfRange(_))));
    }

    #[test]
    fn flat_path_runs_at_base_pace() {
        let p = RunnerProfile::default();
        assert!(close(speed_m_s(&p, 1.0, 0.0, Effort::Run), 1000.0 / 240.0));
        assert!(close(slope_factor(0.0), 1.0));
    }

    #[test]
    fn uphill_is_gentle_but_still_slower_than_flat() {
        // 30% of the full effort cost (the owner's call): climbing 10% now
        // costs about 11% of your speed, not 36%.
        for g in [0.05, 0.1, 0.2, 0.3, 0.5] {
            assert!(slope_factor(g) < 1.0, "{g}");
            // The full curve's costs, at 30%.
            let full_cost = 1.0 - (-4.5 * g).exp();
            assert!(
                (slope_factor(g) - (1.0 - 0.3 * full_cost)).abs() < 0.01,
                "{g}: {}",
                slope_factor(g)
            );
        }
        assert!(close(slope_factor(0.1), 0.89));
        assert!(close(slope_factor(0.2), 0.82));
        assert!(close(slope_factor(0.3), 0.78));
        assert!(slope_factor(0.0) >= 1.0);
    }

    #[test]
    fn uphill_costs_more_than_downhill() {
        // On gentle ground, where the asymmetry is meant to be strict.
        for g in [0.05, 0.1] {
            assert!(slope_factor(g) < slope_factor(-g), "{g}");
        }
    }

    #[test]
    fn gentle_downhill_is_fastest() {
        assert!(slope_factor(-0.05) > 1.0);
        assert!(close(slope_factor(-0.1), 1.0));
        assert!(slope_factor(-0.3) < slope_factor(-0.1));
        assert!(slope_factor(-1.0) < 0.2);
    }

    #[test]
    fn curve_is_continuous_and_bounded() {
        let mut g = -3.0;
        let mut prev = slope_factor(g);
        while g < 3.0 {
            g += 0.001;
            let f = slope_factor(g);
            assert!((f - prev).abs() < 0.01, "jump at {g}");
            assert!((0.05..=1.11).contains(&f));
            prev = f;
        }
        assert_eq!(slope_factor(f32::NAN), 1.0);
    }

    #[test]
    fn reading_and_ground_slow_you() {
        let p = RunnerProfile::default();
        let base = speed_m_s(&p, 1.0, 0.0, Effort::Run);
        assert!(close(
            speed_m_s(&p, 1.0, 0.0, Effort::ReadingMap),
            base * READING_FACTOR
        ));
        assert!(close(
            speed_m_s(&p, 1.0, 0.0, Effort::Sprint),
            base * SPRINT_FACTOR
        ));
        assert!(close(speed_m_s(&p, 0.85, 0.0, Effort::Run), base * 0.85));
        assert_eq!(speed_m_s(&p, 0.0, 0.0, Effort::Run), 0.0);
        assert_eq!(speed_m_s(&p, f32::NAN, 0.0, Effort::Run), 0.0);
    }

    #[test]
    fn stairs_are_a_fixed_speed_whatever_the_ramp() {
        let p = RunnerProfile::default();
        let flat = speed_m_s(&p, 1.0, 0.0, Effort::Run);
        // 57% is a 0.17 m riser on a 0.30 m tread, the steepest ramp a
        // flight is levelled to; 5% is a 19 m flight on the sprint test map.
        for g in [0.05, 0.1, 0.23, 0.4, 0.57, 1.0] {
            assert!(
                close(stairs_speed_m_s(&p, g, Effort::Run), flat * 0.75),
                "{g}"
            );
            assert!(
                close(stairs_speed_m_s(&p, -g, Effort::Run), flat * 0.85),
                "-{g}"
            );
        }
        // Without the fixed stair pace the 57% ramp (a 0.17 m riser on a
        // 0.30 m tread) follows the slope curve instead, which follows the
        // ramp: 0.70 of flat at 5%, 0.67 at 10%, 0.55 at 57%. A runner
        // picks steps at about the same pace whatever the rise, so stairs
        // get their own rule (above).
        let gentle = speed_m_s(&p, 0.75, 0.05, Effort::Run);
        let steep = speed_m_s(&p, 0.75, 0.57, Effort::Run);
        assert!(gentle > flat * 0.68, "{gentle}");
        assert!(steep < flat * 0.58, "{steep}");
        // Level (a landing, or across the flight) gets the mean.
        assert!(close(stairs_speed_m_s(&p, 0.0, Effort::Run), flat * 0.8));
        // Effort still counts.
        assert!(close(
            stairs_speed_m_s(&p, 0.5, Effort::ReadingMap),
            flat * 0.75 * READING_FACTOR
        ));
        assert!(close(
            stairs_speed_m_s(&p, -0.5, Effort::Sprint),
            flat * 0.85 * SPRINT_FACTOR
        ));
        // Bad input and extreme paces stay in range.
        assert!(close(
            stairs_speed_m_s(&p, f32::NAN, Effort::Run),
            flat * 0.8
        ));
        let fast = RunnerProfile {
            flat_pace_s_per_km: 1.0,
        };
        assert!(stairs_speed_m_s(&fast, -0.5, Effort::Sprint) <= MAX_SPEED_M_S);
    }

    #[test]
    fn speed_is_clamped() {
        let fast = RunnerProfile {
            flat_pace_s_per_km: 1.0,
        };
        assert!(speed_m_s(&fast, 2.0, -0.05, Effort::Run) <= MAX_SPEED_M_S);
        let p = RunnerProfile::default();
        assert_eq!(speed_m_s(&p, 0.01, 2.0, Effort::ReadingMap), MIN_SPEED_M_S);
    }
}
