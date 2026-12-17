//! The runner's own breathing: how hard they are working, and from that,
//! when a breath is heard, how loud, and which recording.
//!
//! The recordings are single breaths (`assets/sounds/breath/breath_01.ogg`
//! and on), numbered from calm to hard. Nothing here makes a sound. The
//! game asks [`Breather::update`] every frame and plays what comes back.
//!
//! The effort it works from is one number from 0 (standing) to 1 (a hard
//! sprint uphill). It climbs within a second or two of starting to run, and
//! comes back down over many seconds after stopping, the way a real runner
//! recovers.

use crate::Rng;

/// How many breath recordings there are: `breath_01.ogg` up to
/// `breath_16.ogg`, calmest first.
pub const CLIPS: usize = 16;

/// The asset path of clip `i` (counting from 0).
pub fn clip_file(i: usize) -> String {
    format!("sounds/breath/breath_{:02}.ogg", i + 1)
}

/// How much effort a flat run at the runner's own pace is. A sprint adds
/// [`SPRINT_EFFORT`] on top and a steep climb adds more, so there is room
/// above a jog.
pub const JOG_EFFORT: f32 = 0.45;
/// What sprinting adds, as long as the runner is really moving.
pub const SPRINT_EFFORT: f32 = 0.45;
/// Effort added per unit of uphill gradient (0.1 is a 10% climb), up to
/// [`MAX_CLIMB_GRADIENT`].
pub const CLIMB_EFFORT_PER_GRADIENT: f32 = 2.5;
pub const MAX_CLIMB_GRADIENT: f32 = 0.3;
/// Slower than this (m/s) the runner is standing, and effort falls.
pub const STANDING_SPEED_M_S: f32 = 0.3;

/// Seconds for effort to close about two thirds of the way up to a harder
/// target. Quick: you are puffing within a few strides.
pub const RISE_S: f32 = 1.2;
/// Seconds for effort to close about two thirds of the way down. Slow: it
/// takes a sprint some 15 seconds to settle to silence.
pub const FALL_S: f32 = 5.0;
/// Effort also falls at least this fast per second, so it reaches silence
/// in the end instead of trailing off for ever.
pub const FALL_FLOOR_PER_S: f32 = 0.03;

/// Below this effort there is no breathing to hear.
pub const SILENT_BELOW: f32 = 0.05;
/// Seconds between breaths at the quietest and at full effort.
pub const PERIOD_CALM_S: f32 = 2.2;
pub const PERIOD_HARD_S: f32 = 0.8;
/// A fraction of the rest between one breath and the next that is left to
/// chance, so it never ticks like a metronome.
const PERIOD_JITTER: f32 = 0.08;

/// What the runner is doing this frame.
#[derive(Clone, Copy, Debug, Default)]
pub struct Exertion {
    /// Speed over the ground in m/s.
    pub speed_m_s: f32,
    /// The runner's own flat running speed in m/s (from their pace). Speed
    /// is judged against it, so a slow runner at their jog is as winded as
    /// a fast one at theirs.
    pub flat_speed_m_s: f32,
    /// Shift is held.
    pub sprinting: bool,
    /// Rise over run straight ahead: positive uphill, 0.1 is a 10% climb.
    pub gradient: f32,
}

impl Exertion {
    /// The effort this asks for, 0 to 1, before it is eased in or out.
    pub fn target(&self) -> f32 {
        let moving = self.speed_m_s.is_finite() && self.speed_m_s > STANDING_SPEED_M_S;
        if !moving || self.flat_speed_m_s.is_nan() || self.flat_speed_m_s <= 0.0 {
            return 0.0;
        }
        let pace = (self.speed_m_s / self.flat_speed_m_s).clamp(0.0, 1.2);
        let mut e = JOG_EFFORT * pace;
        // Held down but crawling through thick bush is not a sprint.
        if self.sprinting && pace > 0.5 {
            e += SPRINT_EFFORT;
        }
        if self.gradient.is_finite() {
            e += CLIMB_EFFORT_PER_GRADIENT * self.gradient.clamp(0.0, MAX_CLIMB_GRADIENT);
        }
        e.clamp(0.0, 1.0)
    }
}

/// Moves `effort` towards `target` by `dt` seconds: up fast, down slowly.
pub fn ease_effort(effort: f32, target: f32, dt: f32) -> f32 {
    let dt = dt.max(0.0);
    if target >= effort {
        effort + (target - effort) * (1.0 - (-dt / RISE_S).exp())
    } else {
        let exp = effort + (target - effort) * (1.0 - (-dt / FALL_S).exp());
        let floor = effort - FALL_FLOOR_PER_S * dt;
        // Whichever falls faster, but never below the target.
        exp.min(floor).max(target)
    }
}

/// Seconds from one breath to the next at this effort.
pub fn period_s(effort: f32) -> f32 {
    let t = effort.clamp(0.0, 1.0);
    PERIOD_CALM_S + (PERIOD_HARD_S - PERIOD_CALM_S) * t
}

/// How loud a breath is at this effort before the sound setting, 0 to 1.
/// Nothing at all below [`SILENT_BELOW`].
pub fn volume(effort: f32) -> f32 {
    if effort < SILENT_BELOW {
        return 0.0;
    }
    ((effort - SILENT_BELOW) / (1.0 - SILENT_BELOW))
        .clamp(0.0, 1.0)
        .powf(0.9)
}

/// Which recording to play at this effort: one near the matching place on
/// the calm to hard scale, never the one `last` (when there is one).
pub fn pick_clip(effort: f32, last: Option<usize>, rng: &mut Rng) -> usize {
    let centre = effort.clamp(0.0, 1.0) * (CLIPS - 1) as f32;
    let lo = (centre - 2.0).max(0.0).round() as usize;
    let hi = ((centre + 2.0).round() as usize).min(CLIPS - 1);
    let mut pick = lo + rng.index(hi - lo + 1);
    if Some(pick) == last {
        pick = if pick < hi { pick + 1 } else { pick - 1 };
    }
    pick
}

/// One breath to play.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Breath {
    /// Which file, counting from 0 (see [`clip_file`]).
    pub clip: usize,
    /// Loudness before the sound setting, 0 to 1.
    pub volume: f32,
    /// Playback speed, very near 1, so no two breaths are quite alike.
    pub pitch: f32,
}

/// Keeps the effort and the time to the next breath.
#[derive(Clone, Debug)]
pub struct Breather {
    effort: f32,
    /// 0 to 1: how far through the wait for the next breath. It advances
    /// faster as effort rises, so the rate follows the effort smoothly.
    phase: f32,
    jitter: f32,
    last: Option<usize>,
    rng: Rng,
}

impl Breather {
    pub fn new(seed: u64) -> Self {
        Breather {
            effort: 0.0,
            phase: 0.0,
            jitter: 1.0,
            last: None,
            rng: Rng::new(seed),
        }
    }

    /// The current effort, 0 to 1.
    pub fn effort(&self) -> f32 {
        self.effort
    }

    /// Moves on by `dt` seconds. Returns a breath when one is due.
    pub fn update(&mut self, dt: f32, exertion: &Exertion) -> Option<Breath> {
        self.effort = ease_effort(self.effort, exertion.target(), dt);
        if self.effort < SILENT_BELOW {
            // Rested. The first breath of the next effort comes soon.
            self.phase = 0.6;
            return None;
        }
        self.phase += dt.max(0.0) / (period_s(self.effort) * self.jitter);
        if self.phase < 1.0 {
            return None;
        }
        self.phase -= 1.0;
        self.jitter = 1.0 + self.rng.range(-PERIOD_JITTER, PERIOD_JITTER);
        let clip = pick_clip(self.effort, self.last, &mut self.rng);
        self.last = Some(clip);
        Some(Breath {
            clip,
            volume: volume(self.effort) * self.rng.range(0.9, 1.0),
            pitch: self.rng.range(0.97, 1.03),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 1.0 / 60.0;
    const FLAT: f32 = 4.0;

    fn jog() -> Exertion {
        Exertion {
            speed_m_s: FLAT,
            flat_speed_m_s: FLAT,
            ..Exertion::default()
        }
    }

    fn sprint() -> Exertion {
        Exertion {
            speed_m_s: FLAT * 1.35,
            sprinting: true,
            ..jog()
        }
    }

    fn still() -> Exertion {
        Exertion {
            speed_m_s: 0.0,
            ..jog()
        }
    }

    /// Runs for `seconds` and returns the breaths.
    fn run(b: &mut Breather, e: &Exertion, seconds: f32) -> Vec<Breath> {
        (0..(seconds / DT) as usize)
            .filter_map(|_| b.update(DT, e))
            .collect()
    }

    #[test]
    fn standing_still_is_silent() {
        let mut b = Breather::new(1);
        assert!(run(&mut b, &still(), 60.0).is_empty());
        assert_eq!(b.effort(), 0.0);
    }

    #[test]
    fn effort_targets_rank_as_expected() {
        let climb = Exertion {
            gradient: 0.15,
            ..jog()
        };
        let steep_sprint = Exertion {
            gradient: 0.3,
            ..sprint()
        };
        assert_eq!(still().target(), 0.0);
        assert!(jog().target() > 0.3 && jog().target() < 0.6);
        assert!(climb.target() > jog().target());
        assert!(sprint().target() > climb.target());
        assert!(sprint().target() >= 0.95);
        assert_eq!(steep_sprint.target(), 1.0);
        // Downhill is no extra work.
        let down = Exertion {
            gradient: -0.2,
            ..jog()
        };
        assert_eq!(down.target(), jog().target());
    }

    #[test]
    fn sprint_key_in_thick_bush_is_not_a_sprint() {
        let crawl = Exertion {
            speed_m_s: 0.8,
            sprinting: true,
            ..jog()
        };
        assert!(crawl.target() < jog().target());
    }

    #[test]
    fn bad_numbers_are_no_effort() {
        let nan = Exertion {
            speed_m_s: f32::NAN,
            ..jog()
        };
        assert_eq!(nan.target(), 0.0);
        let no_pace = Exertion {
            flat_speed_m_s: 0.0,
            ..jog()
        };
        assert_eq!(no_pace.target(), 0.0);
        let nan_slope = Exertion {
            gradient: f32::NAN,
            ..jog()
        };
        assert_eq!(nan_slope.target(), jog().target());
    }

    #[test]
    fn effort_rises_quickly() {
        let mut b = Breather::new(2);
        run(&mut b, &sprint(), 3.0);
        assert!(b.effort() > 0.8, "{}", b.effort());
    }

    #[test]
    fn effort_falls_slowly_then_reaches_silence() {
        let mut b = Breather::new(3);
        run(&mut b, &sprint(), 20.0);
        assert!(b.effort() > 0.95);
        run(&mut b, &still(), 3.0);
        assert!(b.effort() > 0.4, "gone too fast: {}", b.effort());
        run(&mut b, &still(), 7.0);
        assert!(b.effort() > 0.05, "still heard at 10 s: {}", b.effort());
        run(&mut b, &still(), 15.0);
        assert!(b.effort() < SILENT_BELOW, "{}", b.effort());
    }

    #[test]
    fn rate_follows_effort() {
        let mut b = Breather::new(4);
        // A minute of jogging settles at a jog's rate.
        let jogging = run(&mut b, &jog(), 60.0);
        let mut b2 = Breather::new(4);
        let sprinting = run(&mut b2, &sprint(), 60.0);
        assert!(sprinting.len() > jogging.len() + 15);
        // About one breath every 1.5 s at a jog, 0.8 s at a sprint.
        assert!((35..=47).contains(&jogging.len()), "{}", jogging.len());
        assert!((65..=80).contains(&sprinting.len()), "{}", sprinting.len());
    }

    #[test]
    fn harder_breaths_are_louder_and_come_from_harder_clips() {
        let mut b = Breather::new(5);
        let jogging = run(&mut b, &jog(), 40.0);
        let mut b2 = Breather::new(5);
        let sprinting = run(&mut b2, &sprint(), 40.0);
        let mean =
            |v: &[Breath], f: fn(&Breath) -> f32| v.iter().map(f).sum::<f32>() / v.len() as f32;
        assert!(mean(&sprinting, |b| b.volume) > mean(&jogging, |b| b.volume) + 0.3);
        assert!(mean(&sprinting, |b| b.clip as f32) > mean(&jogging, |b| b.clip as f32) + 3.0);
        assert!(sprinting.iter().all(|b| b.volume <= 1.0));
    }

    #[test]
    fn breaths_slow_and_soften_while_settling() {
        let mut b = Breather::new(6);
        run(&mut b, &sprint(), 20.0);
        let first = run(&mut b, &still(), 4.0);
        let later = run(&mut b, &still(), 8.0);
        assert!(!first.is_empty() && !later.is_empty());
        let rate = |v: &[Breath], s: f32| v.len() as f32 / s;
        assert!(rate(&later, 8.0) < rate(&first, 4.0));
        assert!(later.last().unwrap().volume < first.first().unwrap().volume);
    }

    #[test]
    fn first_breath_comes_soon_after_starting_to_run() {
        let mut b = Breather::new(7);
        let mut t = 0.0;
        let mut first = None;
        while first.is_none() && t < 10.0 {
            first = b.update(DT, &jog());
            t += DT;
        }
        assert!(first.is_some());
        assert!(t < 2.5, "{t}");
    }

    #[test]
    fn clips_are_in_range_and_never_repeat() {
        let mut rng = Rng::new(8);
        for effort in [0.0, 0.1, 0.5, 0.9, 1.0, 2.0, -1.0] {
            let mut last = None;
            for _ in 0..200 {
                let c = pick_clip(effort, last, &mut rng);
                assert!(c < CLIPS);
                assert_ne!(Some(c), last);
                last = Some(c);
            }
        }
    }

    #[test]
    fn volume_is_zero_when_rested_and_rises() {
        assert_eq!(volume(0.0), 0.0);
        assert_eq!(volume(SILENT_BELOW - 0.01), 0.0);
        assert!(volume(0.1) > 0.0);
        assert!(volume(0.5) > volume(0.2));
        assert!((volume(1.0) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn clip_files_are_numbered_from_one() {
        assert_eq!(clip_file(0), "sounds/breath/breath_01.ogg");
        assert_eq!(clip_file(CLIPS - 1), "sounds/breath/breath_16.ogg");
    }
}
