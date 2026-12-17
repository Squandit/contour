//! A finished run as one file: what was run, how it went and the replay.
//!
//! The game saves one JSON file per run under [`runs_dir`]. Later phases
//! (ghosts, route comparison) read them back.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::race::{RaceResult, Split};
use crate::replay::Replay;

/// Bumped if the file layout changes in a way old readers can't follow.
pub const FORMAT_VERSION: u32 = 1;

#[derive(Debug, thiserror::Error)]
pub enum RunError {
    #[error("can't write {0}: {1}")]
    Io(PathBuf, std::io::Error),
    #[error("can't encode the run: {0}")]
    Json(#[from] serde_json::Error),
    #[error("no place to keep runs: neither XDG_DATA_HOME nor HOME is set")]
    NoDataDir,
}

/// One finished run.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Run {
    pub version: u32,
    /// File name of the map, such as `map.ocd`.
    pub map_file: String,
    pub course: String,
    /// When the run finished, UTC, like `2026-10-08T14:03:22Z`.
    pub date_time: String,
    pub result: RaceResult,
    /// Final time in seconds.
    pub total_s: f64,
    /// Game time the clock started, to line the replay up with the splits.
    pub start_time_s: f64,
    pub splits: Vec<Split>,
    pub replay: Replay,
}

impl Run {
    /// A run finishing now.
    pub fn new(
        map_file: String,
        course: String,
        result: RaceResult,
        total_s: f64,
        start_time_s: f64,
        splits: Vec<Split>,
        replay: Replay,
    ) -> Self {
        Run {
            version: FORMAT_VERSION,
            map_file,
            course,
            date_time: utc_stamp(SystemTime::now()),
            result,
            total_s,
            start_time_s,
            splits,
            replay,
        }
    }

    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }

    pub fn from_json(text: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(text)
    }

    /// The file name this run is saved under: date, time and course.
    pub fn file_name(&self) -> String {
        let stamp: String = self
            .date_time
            .chars()
            .filter(|c| c.is_ascii_digit() || *c == 'T')
            .collect();
        let course: String = self
            .course
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect();
        format!("{stamp}-{course}.json")
    }

    /// Writes the run into `dir`, creating it if needed, and returns the
    /// file's path. Never overwrites: a name clash gets a number.
    pub fn save_in(&self, dir: &Path) -> Result<PathBuf, RunError> {
        let json = self.to_json()?;
        std::fs::create_dir_all(dir).map_err(|e| RunError::Io(dir.to_owned(), e))?;
        let name = self.file_name();
        let stem = name.trim_end_matches(".json");
        let mut path = dir.join(&name);
        let mut n = 2;
        while path.exists() {
            path = dir.join(format!("{stem}-{n}.json"));
            n += 1;
        }
        std::fs::write(&path, json).map_err(|e| RunError::Io(path.clone(), e))?;
        Ok(path)
    }

    /// Saves into [`runs_dir`].
    pub fn save(&self) -> Result<PathBuf, RunError> {
        self.save_in(&runs_dir().ok_or(RunError::NoDataDir)?)
    }
}

/// Where runs are kept: `$XDG_DATA_HOME/contour/runs`, else
/// `~/.local/share/contour/runs`. `None` if neither variable is usable.
pub fn runs_dir() -> Option<PathBuf> {
    let absolute = |var: &str| {
        std::env::var_os(var)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    let data =
        absolute("XDG_DATA_HOME").or_else(|| absolute("HOME").map(|h| h.join(".local/share")))?;
    Some(data.join("contour").join("runs"))
}

/// `2026-10-08T14:03:22Z` for a moment in time.
pub fn utc_stamp(time: SystemTime) -> String {
    let secs = time
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // Days since 1970-01-01 to a calendar date (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use contour_map::Point;

    use super::*;
    use crate::replay::Recorder;

    fn sample_run() -> Run {
        let mut rec = Recorder::new();
        rec.record(10.0, Point::new(1.0, 2.0), 0.5, false);
        rec.record(10.1, Point::new(1.5, 2.5), 0.6, true);
        Run {
            version: FORMAT_VERSION,
            map_file: "map.ocd".into(),
            course: "Long 1".into(),
            date_time: "2026-10-08T14:03:22Z".into(),
            result: RaceResult::Mispunch { missing: vec![2] },
            total_s: 312.4,
            start_time_s: 10.0,
            splits: vec![Split {
                course_index: 1,
                control: 3,
                code: Some("31".into()),
                leg_s: 100.5,
                total_s: 100.5,
            }],
            replay: rec.finish(),
        }
    }

    #[test]
    fn round_trips_through_json() {
        let run = sample_run();
        let back = Run::from_json(&run.to_json().unwrap()).unwrap();
        assert_eq!(back, run);
    }

    #[test]
    fn saves_without_overwriting() {
        let dir = std::env::temp_dir().join(format!("contour-run-test-{}", std::process::id()));
        let run = sample_run();
        let a = run.save_in(&dir).unwrap();
        let b = run.save_in(&dir).unwrap();
        assert_ne!(a, b);
        assert_eq!(
            a.file_name().unwrap().to_str().unwrap(),
            "20261008T140322-Long_1.json"
        );
        let text = std::fs::read_to_string(&a).unwrap();
        assert_eq!(Run::from_json(&text).unwrap(), run);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn formats_utc_time() {
        let at = |s: u64| utc_stamp(UNIX_EPOCH + Duration::from_secs(s));
        assert_eq!(at(0), "1970-01-01T00:00:00Z");
        assert_eq!(at(951_696_000 + 86_399), "2000-02-28T23:59:59Z");
        assert_eq!(at(1_791_468_202), "2026-10-08T14:03:22Z");
    }
}
