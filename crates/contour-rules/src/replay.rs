//! Route recording for replays, ghosts and route analysis.
//!
//! The game hands [`Recorder::record`] the runner's state every frame and
//! the recorder keeps one sample per tick of a fixed rate (10 Hz by
//! default), whatever the frame rate.

use contour_map::Point;
use serde::{Deserialize, Serialize};

use crate::race::Split;

/// Samples per second the design asks for.
pub const DEFAULT_RATE_HZ: f64 = 10.0;

/// Below this speed, in m/s, the runner counts as standing still. Slower
/// than any walk.
pub const STANDING_SPEED_M_S: f64 = 0.5;

/// The runner at one moment.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sample {
    /// Game time in seconds.
    pub t: f64,
    /// Ground position in metres, y pointing north.
    pub x: f64,
    pub y: f64,
    /// Facing as a compass bearing in radians: 0 is north, clockwise.
    pub heading: f32,
    /// The map is raised.
    pub map_up: bool,
}

impl Sample {
    pub fn position(&self) -> Point {
        Point::new(self.x, self.y)
    }
}

/// A recorded run.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Replay {
    pub rate_hz: f64,
    pub samples: Vec<Sample>,
}

impl Default for Replay {
    fn default() -> Self {
        Replay {
            rate_hz: DEFAULT_RATE_HZ,
            samples: Vec::new(),
        }
    }
}

impl Replay {
    /// Seconds spent standing still (slower than `threshold_m_s`) on each
    /// leg, one entry per split. `start_time_s` is the game time the clock
    /// started (see [`crate::Race::start_time_s`]). Each gap between two
    /// samples goes to the leg its midpoint falls in; time before the start
    /// or after the last split isn't counted.
    pub fn standing_time_per_leg(
        &self,
        splits: &[Split],
        start_time_s: f64,
        threshold_m_s: f64,
    ) -> Vec<f64> {
        let mut out = vec![0.0; splits.len()];
        for w in self.samples.windows(2) {
            let (a, b) = (w[0], w[1]);
            let dt = b.t - a.t;
            if dt <= 0.0 || a.position().distance(b.position()) / dt >= threshold_m_s {
                continue;
            }
            let mid = (a.t + b.t) / 2.0 - start_time_s;
            if mid < 0.0 {
                continue;
            }
            if let Some(leg) = splits.iter().position(|s| mid < s.total_s) {
                out[leg] += dt;
            }
        }
        out
    }
}

/// Takes samples at a fixed rate from a stream of frames.
#[derive(Clone, Debug, Default)]
pub struct Recorder {
    replay: Replay,
    next_due: Option<f64>,
}

impl Recorder {
    /// A recorder at [`DEFAULT_RATE_HZ`].
    pub fn new() -> Self {
        Self::default()
    }

    /// A recorder at another rate. Rates that aren't positive fall back to
    /// the default.
    pub fn with_rate(rate_hz: f64) -> Self {
        let rate_hz = if rate_hz > 0.0 && rate_hz.is_finite() {
            rate_hz
        } else {
            DEFAULT_RATE_HZ
        };
        Recorder {
            replay: Replay {
                rate_hz,
                samples: Vec::new(),
            },
            next_due: None,
        }
    }

    /// Offers one frame. Keeps it, and returns true, when a sample is due.
    /// Frames that come slower than the rate are all kept, without
    /// back-filling the ticks that were missed.
    pub fn record(&mut self, time_s: f64, position_m: Point, heading: f32, map_up: bool) -> bool {
        // A little slack so float rounding in the game clock doesn't push a
        // sample to the next frame.
        let slack = 1e-6;
        if self.next_due.is_some_and(|due| time_s + slack < due) {
            return false;
        }
        let period = 1.0 / self.replay.rate_hz;
        let mut due = self.next_due.unwrap_or(time_s) + period;
        while due <= time_s + slack {
            due += period;
        }
        self.next_due = Some(due);
        self.replay.samples.push(Sample {
            t: time_s,
            x: position_m.x,
            y: position_m.y,
            heading,
            map_up,
        });
        true
    }

    pub fn replay(&self) -> &Replay {
        &self.replay
    }

    pub fn finish(self) -> Replay {
        self.replay
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_at_ten_hertz_from_sixty_fps() {
        let mut rec = Recorder::new();
        for frame in 0..=600 {
            let t = frame as f64 / 60.0;
            rec.record(t, Point::new(t, 0.0), 0.0, false);
        }
        let n = rec.replay().samples.len();
        assert!((100..=102).contains(&n), "{n} samples");
        let gaps: Vec<f64> = rec
            .replay()
            .samples
            .windows(2)
            .map(|w| w[1].t - w[0].t)
            .collect();
        assert!(gaps.iter().all(|&g| (0.09..0.12).contains(&g)));
    }

    #[test]
    fn slow_frames_are_all_kept() {
        let mut rec = Recorder::with_rate(10.0);
        assert!(rec.record(0.0, Point::default(), 0.0, false));
        assert!(rec.record(0.5, Point::default(), 0.0, false));
        assert!(!rec.record(0.55, Point::default(), 0.0, false));
        assert!(rec.record(0.6, Point::default(), 0.0, false));
        assert_eq!(rec.finish().samples.len(), 3);
        assert_eq!(Recorder::with_rate(-1.0).replay().rate_hz, 10.0);
    }

    #[test]
    fn round_trips_through_toml() {
        let mut rec = Recorder::new();
        rec.record(0.0, Point::new(1.5, -2.0), 1.0, true);
        rec.record(0.1, Point::new(1.6, -2.0), 1.1, false);
        let replay = rec.finish();
        let text = toml::to_string(&replay).unwrap();
        let back: Replay = toml::from_str(&text).unwrap();
        assert_eq!(back, replay);
    }

    fn split(total_s: f64) -> Split {
        Split {
            course_index: 0,
            control: 0,
            code: None,
            leg_s: 0.0,
            total_s,
        }
    }

    #[test]
    fn standing_time_per_leg() {
        // Start at t = 100. Leg 1 ends at 10 s, leg 2 at 20 s. The runner
        // moves at 3 m/s except for 3 s standing in leg 1 and 2 s in leg 2.
        let mut rec = Recorder::new();
        let mut x = 0.0;
        for i in 0..=250 {
            let t = 95.0 + i as f64 * 0.1;
            let race_t = t - 100.0;
            let standing = (4.0..7.0).contains(&race_t) || (15.0..17.0).contains(&race_t);
            if !standing {
                x += 0.3;
            }
            rec.record(t, Point::new(x, 0.0), 0.0, false);
        }
        let splits = [split(10.0), split(20.0)];
        let legs = rec
            .replay()
            .standing_time_per_leg(&splits, 100.0, STANDING_SPEED_M_S);
        assert_eq!(legs.len(), 2);
        assert!((legs[0] - 3.0).abs() < 0.15, "{legs:?}");
        assert!((legs[1] - 2.0).abs() < 0.15, "{legs:?}");
    }
}
