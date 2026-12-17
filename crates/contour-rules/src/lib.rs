//! Game rules with no rendering in them.
//!
//! Runner speed model, punching, course order checks, disqualification,
//! timing, the start countdown, results and replay records.

pub mod behaviour;
pub mod effects;
pub mod flags;
pub mod race;
pub mod replay;
pub mod run;
pub mod settings;
pub mod speed;
pub mod start;
pub mod summary;

pub use behaviour::{
    Behaviour, BehaviourError, BehaviourTable, Ground, Passability, SymbolOverride,
    default_behaviour,
};
pub use effects::{OPEN_LAND, effect_of, ground_of, unmapped_effect};
pub use flags::{
    ControlLabel, CourseFlag, LABEL_FULL_M, LABEL_RANGE_M, control_labels, course_flags,
    label_opacity,
};
pub use race::{Punch, Race, RaceConfig, RaceError, RaceEvent, RaceResult, RaceState, Split};
pub use replay::{Recorder, Replay, STANDING_SPEED_M_S, Sample};
pub use run::{Run, RunError, runs_dir, utc_stamp};
pub use settings::{Descriptions, PlayerSettings, settings_path};
pub use speed::{
    Effort, RunnerProfile, STAIRS_DOWN, STAIRS_UP, slope_factor, speed_m_s, stairs_factor,
    stairs_speed_m_s,
};
pub use start::{COUNTDOWN_S, EMPHASISED_FROM, GO_SHOWN_S, StartCountdown, StartEvent, StartPhase};
pub use summary::{CourseSummary, course_summaries};
