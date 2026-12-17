//! The start procedure: a countdown from 5 to 0 in the start box.
//!
//! The runner stands in a start box behind the start line with the map held
//! face down. The game calls [`StartCountdown::begin`] when the run is ready
//! (the mouse is captured), then [`StartCountdown::update`] every frame with
//! the time since the last frame, and gets back [`StartEvent`]s to beep on.
//! Until zero the runner can't move and the map shows its back; at zero the
//! game starts the race clock (see [`crate::Race::start_at`]), so the race
//! start time is the countdown's zero.
//!
//! Time is whatever the caller feeds in, so pausing the game's clock pauses
//! the countdown with it.

/// Seconds from the beginning of the countdown to zero. Five, the owner's
/// call: a 10 second wait was too long, and with five every number is one
/// of the last five and gets a beep, like a real start clock.
pub const COUNTDOWN_S: f64 = 5.0;
/// The last this many numbers are emphasised, and get a beep. At
/// [`COUNTDOWN_S`] that is all of them.
pub const EMPHASISED_FROM: u32 = 5;
/// How long "Go!" stays on screen after zero, in seconds.
pub const GO_SHOWN_S: f64 = 1.5;

/// What the countdown shows right now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartPhase {
    /// Not begun yet: standing in the box, waiting for the player.
    Waiting,
    /// Counting down. `number` is the whole second on show, 5 down to 1;
    /// `emphasised` for the last [`EMPHASISED_FROM`] of them, which at five
    /// seconds is all of them.
    Counting { number: u32, emphasised: bool },
    /// Zero was reached less than [`GO_SHOWN_S`] ago: "Go!".
    Go,
    /// Started and "Go!" has gone.
    Started,
}

/// Something to beep on. The game has a clearly marked hook for each (Phase 8
/// sound).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartEvent {
    /// A new number came up. Beep for the emphasised ones.
    Number { number: u32, emphasised: bool },
    /// Zero: the start beep. The clock starts now.
    Go,
}

/// The countdown. Engine-free; owns no clock of its own.
#[derive(Clone, Debug, PartialEq)]
pub struct StartCountdown {
    begun: bool,
    /// Seconds since the countdown began.
    elapsed_s: f64,
    /// The whole second last reported, so each number is reported once.
    reported: Option<u32>,
    gone: bool,
}

impl Default for StartCountdown {
    fn default() -> Self {
        Self::new()
    }
}

impl StartCountdown {
    /// A countdown that hasn't begun: the runner is in the box.
    pub fn new() -> Self {
        StartCountdown {
            begun: false,
            elapsed_s: 0.0,
            reported: None,
            gone: false,
        }
    }

    /// Starts counting. Does nothing if it already has. Returns the first
    /// number's event (5), so it can be announced at once.
    pub fn begin(&mut self) -> Vec<StartEvent> {
        if self.begun {
            return Vec::new();
        }
        self.begun = true;
        self.report()
    }

    /// True once [`StartCountdown::begin`] has been called.
    pub fn begun(&self) -> bool {
        self.begun
    }

    /// Moves on by `dt_s` seconds. A negative or non-finite step is
    /// ignored. After a long hitch only the number now showing is reported,
    /// not the ones skipped; zero is always reported.
    pub fn update(&mut self, dt_s: f64) -> Vec<StartEvent> {
        if !self.begun || !dt_s.is_finite() || dt_s <= 0.0 {
            return Vec::new();
        }
        self.elapsed_s += dt_s;
        self.report()
    }

    fn report(&mut self) -> Vec<StartEvent> {
        if self.gone {
            return Vec::new();
        }
        if self.elapsed_s >= COUNTDOWN_S {
            self.gone = true;
            self.reported = Some(0);
            return vec![StartEvent::Go];
        }
        let number = self.number();
        if self.reported == Some(number) {
            return Vec::new();
        }
        self.reported = Some(number);
        vec![StartEvent::Number {
            number,
            emphasised: number <= EMPHASISED_FROM,
        }]
    }

    /// The whole second on show while counting, 5 down to 1.
    fn number(&self) -> u32 {
        let left = (COUNTDOWN_S - self.elapsed_s).max(0.0);
        (left.ceil() as u32).clamp(1, COUNTDOWN_S as u32)
    }

    /// Seconds until zero, or 0 once it has passed. The full countdown
    /// before it begins.
    pub fn seconds_left(&self) -> f64 {
        (COUNTDOWN_S - self.elapsed_s).max(0.0)
    }

    /// Seconds since zero, or `None` before it.
    pub fn seconds_since_go(&self) -> Option<f64> {
        (self.elapsed_s >= COUNTDOWN_S).then_some(self.elapsed_s - COUNTDOWN_S)
    }

    /// What to show.
    pub fn phase(&self) -> StartPhase {
        if !self.begun {
            StartPhase::Waiting
        } else if self.elapsed_s < COUNTDOWN_S {
            let number = self.number();
            StartPhase::Counting {
                number,
                emphasised: number <= EMPHASISED_FROM,
            }
        } else if self.elapsed_s - COUNTDOWN_S < GO_SHOWN_S {
            StartPhase::Go
        } else {
            StartPhase::Started
        }
    }

    /// Zero has been reached.
    pub fn has_started(&self) -> bool {
        self.begun && self.elapsed_s >= COUNTDOWN_S
    }

    /// The runner can't move until zero.
    pub fn movement_locked(&self) -> bool {
        !self.has_started()
    }

    /// The held map shows the back of the paper until zero.
    pub fn map_face_down(&self) -> bool {
        !self.has_started()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs the countdown at `fps` until `seconds` have passed and collects
    /// every event with the time it came at.
    fn run(c: &mut StartCountdown, seconds: f64, fps: f64) -> Vec<(f64, StartEvent)> {
        let mut out = Vec::new();
        let steps = (seconds * fps).round() as usize;
        for i in 1..=steps {
            for e in c.update(1.0 / fps) {
                out.push((i as f64 / fps, e));
            }
        }
        out
    }

    #[test]
    fn waits_until_begun() {
        let mut c = StartCountdown::new();
        assert_eq!(c.phase(), StartPhase::Waiting);
        assert!(c.movement_locked() && c.map_face_down());
        assert!(c.update(5.0).is_empty(), "no time passes before begin");
        assert_eq!(c.seconds_left(), COUNTDOWN_S);
        assert_eq!(
            c.begin(),
            [StartEvent::Number {
                number: 5,
                emphasised: true
            }]
        );
        assert!(c.begun());
        assert!(c.begin().is_empty(), "begins once");
    }

    #[test]
    fn counts_five_to_one_then_go_once() {
        let mut c = StartCountdown::new();
        let mut events: Vec<StartEvent> = c.begin();
        events.extend(run(&mut c, 8.0, 60.0).into_iter().map(|(_, e)| e));
        let mut want: Vec<StartEvent> = (1..=5)
            .rev()
            .map(|number| StartEvent::Number {
                number,
                emphasised: true,
            })
            .collect();
        want.push(StartEvent::Go);
        assert_eq!(events, want);
    }

    #[test]
    fn numbers_change_on_the_second_and_go_is_at_five() {
        let mut c = StartCountdown::new();
        c.begin();
        let events = run(&mut c, 7.0, 100.0);
        let at = |e: StartEvent| events.iter().find(|(_, x)| *x == e).unwrap().0;
        // 5 was announced by begin(). Each next number comes up when its
        // second has gone, give or take a frame (and rounding).
        for (number, second) in [(4, 1.0), (2, 3.0), (1, 4.0)] {
            let t = at(StartEvent::Number {
                number,
                emphasised: true,
            });
            assert!(
                (second - 0.001..=second + 0.021).contains(&t),
                "{number} at {t}"
            );
        }
        let go = at(StartEvent::Go);
        assert!((4.999..=5.021).contains(&go), "go at {go}");
    }

    #[test]
    fn every_number_is_emphasised() {
        let mut c = StartCountdown::new();
        c.begin();
        for (secs, number) in [(0.5, 5), (2.5, 3), (4.5, 1)] {
            let mut d = c.clone();
            d.update(secs);
            assert_eq!(
                d.phase(),
                StartPhase::Counting {
                    number,
                    emphasised: true
                },
                "after {secs} s"
            );
        }
    }

    #[test]
    fn locked_and_face_down_until_zero() {
        let mut c = StartCountdown::new();
        c.begin();
        c.update(4.99);
        assert!(c.movement_locked() && c.map_face_down() && !c.has_started());
        c.update(0.02);
        assert!(!c.movement_locked() && !c.map_face_down() && c.has_started());
        assert_eq!(c.phase(), StartPhase::Go);
        assert_eq!(c.seconds_left(), 0.0);
    }

    #[test]
    fn go_goes_away() {
        let mut c = StartCountdown::new();
        c.begin();
        c.update(COUNTDOWN_S);
        assert_eq!(c.phase(), StartPhase::Go);
        assert_eq!(c.seconds_since_go(), Some(0.0));
        c.update(GO_SHOWN_S - 0.1);
        assert_eq!(c.phase(), StartPhase::Go);
        c.update(0.2);
        assert_eq!(c.phase(), StartPhase::Started);
        assert!(!c.movement_locked(), "stays unlocked");
        assert!(c.update(1.0).is_empty(), "nothing more to report");
    }

    #[test]
    fn a_hitch_reports_the_number_now_and_always_go() {
        let mut c = StartCountdown::new();
        c.begin();
        // Straight from 5 to 2.8 left: only 3 is reported.
        assert_eq!(
            c.update(2.2),
            [StartEvent::Number {
                number: 3,
                emphasised: true
            }]
        );
        // Straight past zero: Go, and only Go.
        assert_eq!(c.update(60.0), [StartEvent::Go]);
    }

    #[test]
    fn bad_steps_are_ignored() {
        let mut c = StartCountdown::new();
        c.begin();
        for dt in [-1.0, 0.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(c.update(dt).is_empty());
            assert_eq!(c.seconds_left(), COUNTDOWN_S);
        }
    }

    #[test]
    fn a_fresh_countdown_repeats_it_all() {
        let mut c = StartCountdown::new();
        c.begin();
        c.update(20.0);
        assert!(c.has_started());
        // Restarting the run makes a new one.
        c = StartCountdown::new();
        assert_eq!(c.phase(), StartPhase::Waiting);
        assert!(c.movement_locked());
    }
}
