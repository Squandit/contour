//! The race itself: start, punching, course order, finish and result.
//!
//! The game calls [`Race::update`] every frame with the clock and the
//! runner's ground position, and gets back [`RaceEvent`]s to beep and flash
//! on. Positions are ground metres with y pointing north, the same as
//! [`contour_map::Map::to_ground`].
//!
//! The rules:
//!
//! - The runner waits at the start triangle. The clock starts the moment
//!   they move more than [`RaceConfig::start_radius_m`] from it, unless the
//!   race has a [manual start](Race::with_manual_start): then it starts
//!   when the game calls [`Race::start_at`], which is the zero of the start
//!   countdown (see [`crate::start`]).
//! - Punching is SIAC style, with no key press: coming within
//!   [`RaceConfig::punch_radius_m`] of a control punches it. Every control
//!   on the event can be punched, on this course or not, and every punch is
//!   recorded. To punch the same control again you have to leave its
//!   radius first.
//! - Controls count only in course order. A wrong control is recorded but
//!   doesn't move you on.
//! - Map issue points and crossing points have no punch unit and aren't
//!   part of the run. A separate map exchange point must be visited like a
//!   control.
//! - Coming within [`RaceConfig::finish_radius_m`] of the finish ends the
//!   race. You have to arrive there from outside, and not within the first
//!   [`RaceConfig::finish_lockout_s`] of the clock, so a finish next to the
//!   start (0.65 m away on Puit de Laven) doesn't end the race as it begins.
//! - The result is a mispunch if any control was missed, and a DSQ if the
//!   game called [`Race::disqualify`] (for entering a forbidden area). DSQ
//!   beats mispunch.

use contour_map::{ControlKind, Event, Point};
use serde::{Deserialize, Serialize};

/// Distances that decide when things happen.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct RaceConfig {
    /// How close to a control's centre you must get to punch, in metres.
    pub punch_radius_m: f64,
    /// How far from the start you go before the clock starts, in metres.
    pub start_radius_m: f64,
    /// How close to the finish you must get to stop the clock, in metres.
    /// Wider than a punch because the finish is a line across a funnel.
    pub finish_radius_m: f64,
    /// For this long after the clock starts the finish can't be reached, in
    /// seconds. The owner's rule: no finish in the first 10 s of a course.
    #[serde(default = "default_finish_lockout_s")]
    pub finish_lockout_s: f64,
}

fn default_finish_lockout_s() -> f64 {
    10.0
}

impl Default for RaceConfig {
    fn default() -> Self {
        RaceConfig {
            punch_radius_m: 1.5,
            start_radius_m: 3.0,
            finish_radius_m: 3.0,
            finish_lockout_s: default_finish_lockout_s(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RaceState {
    /// At the start, clock not running.
    Waiting,
    Running,
    Finished,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum RaceResult {
    Ok,
    /// Controls missed, as indices into the course's control list.
    Mispunch {
        missing: Vec<usize>,
    },
    Dsq {
        reason: String,
    },
}

/// One punch, right or wrong.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Punch {
    /// Index into [`Event::controls`].
    pub control: usize,
    pub code: Option<String>,
    /// Seconds since the start.
    pub time_s: f64,
    /// It was the next control on the course.
    pub correct: bool,
}

/// Time to one control on the course, and the finish.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Split {
    /// Index into the course's control list.
    pub course_index: usize,
    /// Index into [`Event::controls`].
    pub control: usize,
    pub code: Option<String>,
    /// Seconds since the previous control punched (or the start).
    pub leg_s: f64,
    /// Seconds since the start.
    pub total_s: f64,
}

/// Something the game should react to.
#[derive(Clone, Debug, PartialEq)]
pub enum RaceEvent {
    /// The clock started. `time_s` is the game clock at the start.
    Started {
        time_s: f64,
    },
    Punched {
        /// Index into [`Event::controls`].
        control: usize,
        /// Index into the course's control list when the punch was correct.
        course_index: Option<usize>,
        code: Option<String>,
        correct: bool,
        /// The runner swaps to the next map now.
        map_exchange: bool,
    },
    Disqualified {
        reason: String,
    },
    Finished {
        result: RaceResult,
        total_s: f64,
    },
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum RaceError {
    #[error("the event has no course number {0}")]
    NoCourse(usize),
    #[error("course {0:?} has no start")]
    NoStart(String),
    #[error("course {0:?} has no finish")]
    NoFinish(String),
    #[error("course {0:?} refers to control {1}, which doesn't exist")]
    BadControl(String, usize),
}

/// A control that has to be punched, in course order.
#[derive(Clone, Debug)]
struct Stop {
    course_index: usize,
    control: usize,
    map_exchange: bool,
}

#[derive(Clone, Debug)]
struct EventControl {
    position: Point,
    code: Option<String>,
    punchable: bool,
}

/// One runner's race on one course.
#[derive(Clone, Debug)]
pub struct Race {
    config: RaceConfig,
    controls: Vec<EventControl>,
    start: Point,
    finish: Point,
    finish_index: usize,
    finish_control: usize,
    stops: Vec<Stop>,
    /// Index into `stops` of the next control to punch.
    next: usize,
    /// Per event control: the runner is inside its punch radius.
    inside: Vec<bool>,
    in_finish: bool,
    /// The clock starts only when [`Race::start_at`] says so.
    manual_start: bool,
    state: RaceState,
    start_time: Option<f64>,
    now: f64,
    total: Option<f64>,
    last_punch_s: f64,
    punches: Vec<Punch>,
    splits: Vec<Split>,
    dsq: Option<String>,
    result: Option<RaceResult>,
}

impl Race {
    /// Sets up a race on course number `course` of `event`, with default
    /// distances. `metres_per_mm` converts the event's paper positions to
    /// ground metres (see [`contour_map::Map::metres_per_mm`]).
    pub fn new(event: &Event, course: usize, metres_per_mm: f64) -> Result<Self, RaceError> {
        Self::with_config(event, course, metres_per_mm, RaceConfig::default())
    }

    pub fn with_config(
        event: &Event,
        course: usize,
        metres_per_mm: f64,
        config: RaceConfig,
    ) -> Result<Self, RaceError> {
        let c = event
            .courses
            .get(course)
            .ok_or(RaceError::NoCourse(course))?;
        if let Some(cc) = c
            .controls
            .iter()
            .find(|cc| cc.control >= event.controls.len())
        {
            return Err(RaceError::BadControl(c.name.clone(), cc.control));
        }
        let kind = |i: usize| event.controls[c.controls[i].control].kind;
        let start_index = (0..c.controls.len())
            .find(|&i| kind(i) == ControlKind::Start)
            .ok_or_else(|| RaceError::NoStart(c.name.clone()))?;
        let finish_index = (0..c.controls.len())
            .rev()
            .find(|&i| kind(i) == ControlKind::Finish && i > start_index)
            .ok_or_else(|| RaceError::NoFinish(c.name.clone()))?;

        let controls: Vec<EventControl> = event
            .controls
            .iter()
            .map(|ctl| EventControl {
                position: ctl.position * metres_per_mm,
                code: ctl.code.clone(),
                punchable: is_punchable(ctl.kind),
            })
            .collect();
        let stops = (start_index + 1..finish_index)
            .filter(|&i| is_punchable(kind(i)))
            .map(|i| Stop {
                course_index: i,
                control: c.controls[i].control,
                map_exchange: c.controls[i].map_exchange,
            })
            .collect();
        let finish_control = c.controls[finish_index].control;
        Ok(Race {
            config,
            start: controls[c.controls[start_index].control].position,
            finish: controls[finish_control].position,
            finish_index,
            finish_control,
            inside: vec![false; controls.len()],
            controls,
            stops,
            next: 0,
            in_finish: false,
            manual_start: false,
            state: RaceState::Waiting,
            start_time: None,
            now: 0.0,
            total: None,
            last_punch_s: 0.0,
            punches: Vec::new(),
            splits: Vec::new(),
            dsq: None,
            result: None,
        })
    }

    /// Punches the flags where they really stand instead of where the
    /// course file puts the control circles. `positions` are ground metres
    /// for every control of the event, indexed like [`Event::controls`]
    /// (see [`crate::flags`]); extra or missing entries are ignored.
    pub fn with_control_positions(mut self, positions: &[Point]) -> Self {
        for (ctl, p) in self.controls.iter_mut().zip(positions) {
            ctl.position = *p;
        }
        if let Some(c) = self.controls.get(self.finish_control) {
            self.finish = c.position;
        }
        self
    }

    /// Makes the clock start only when [`Race::start_at`] is called, not when
    /// the runner leaves the start. For a start procedure, where the runner
    /// waits in a start box (which may be further than
    /// [`RaceConfig::start_radius_m`] from the triangle) until the countdown
    /// reaches zero.
    pub fn with_manual_start(mut self) -> Self {
        self.manual_start = true;
        self
    }

    /// Starts the clock at game time `time_s`, the zero of the countdown.
    /// Returns the start event, or `None` if the race has already started.
    /// The runner is taken to be at the start, so no control is punched by
    /// starting.
    pub fn start_at(&mut self, time_s: f64) -> Option<RaceEvent> {
        if self.state != RaceState::Waiting {
            return None;
        }
        self.now = time_s;
        self.state = RaceState::Running;
        self.start_time = Some(time_s);
        Some(RaceEvent::Started { time_s })
    }

    /// Moves the race on to game time `time_s` (seconds) with the runner at
    /// `position_m` (ground metres). Call it every frame.
    pub fn update(&mut self, time_s: f64, position_m: Point) -> Vec<RaceEvent> {
        self.now = time_s;
        let mut events = Vec::new();
        match self.state {
            RaceState::Finished => return events,
            RaceState::Waiting => {
                if self.manual_start
                    || position_m.distance(self.start) <= self.config.start_radius_m
                {
                    return events;
                }
                self.state = RaceState::Running;
                self.start_time = Some(time_s);
                self.in_finish = self.near_finish(position_m);
                events.push(RaceEvent::Started { time_s });
            }
            RaceState::Running => {}
        }
        self.punch_controls(position_m, &mut events);
        let near_finish = self.near_finish(position_m);
        let locked = self.race_time() < self.config.finish_lockout_s;
        if near_finish && !self.in_finish && !locked {
            events.push(self.finish());
        }
        self.in_finish = near_finish;
        events
    }

    fn near_finish(&self, p: Point) -> bool {
        p.distance(self.finish) <= self.config.finish_radius_m
    }

    fn punch_controls(&mut self, position: Point, events: &mut Vec<RaceEvent>) {
        let expected = self.stops.get(self.next).map(|s| s.control);
        let mut fresh = Vec::new();
        for (i, ctl) in self.controls.iter().enumerate() {
            let near =
                ctl.punchable && position.distance(ctl.position) <= self.config.punch_radius_m;
            if near && !self.inside[i] {
                fresh.push(i);
            }
            self.inside[i] = near;
        }
        // If two controls are in reach at once, the right one counts.
        fresh.sort_by_key(|&i| Some(i) != expected);
        for control in fresh {
            events.push(self.punch(control));
        }
    }

    fn punch(&mut self, control: usize) -> RaceEvent {
        let time = self.race_time();
        let code = self.controls[control].code.clone();
        let stop = self
            .stops
            .get(self.next)
            .filter(|s| s.control == control)
            .cloned();
        self.punches.push(Punch {
            control,
            code: code.clone(),
            time_s: time,
            correct: stop.is_some(),
        });
        let Some(stop) = stop else {
            return RaceEvent::Punched {
                control,
                course_index: None,
                code,
                correct: false,
                map_exchange: false,
            };
        };
        self.next += 1;
        self.add_split(stop.course_index, control, time);
        RaceEvent::Punched {
            control,
            course_index: Some(stop.course_index),
            code,
            correct: true,
            map_exchange: stop.map_exchange,
        }
    }

    fn add_split(&mut self, course_index: usize, control: usize, time: f64) {
        self.splits.push(Split {
            course_index,
            control,
            code: self.controls[control].code.clone(),
            leg_s: time - self.last_punch_s,
            total_s: time,
        });
        self.last_punch_s = time;
    }

    fn finish(&mut self) -> RaceEvent {
        let total = self.race_time();
        self.add_split(self.finish_index, self.finish_control, total);
        let result = if let Some(reason) = &self.dsq {
            RaceResult::Dsq {
                reason: reason.clone(),
            }
        } else if self.next < self.stops.len() {
            RaceResult::Mispunch {
                missing: self.stops[self.next..]
                    .iter()
                    .map(|s| s.course_index)
                    .collect(),
            }
        } else {
            RaceResult::Ok
        };
        self.state = RaceState::Finished;
        self.total = Some(total);
        self.result = Some(result.clone());
        RaceEvent::Finished {
            result,
            total_s: total,
        }
    }

    /// Disqualifies the runner, for example for entering an out-of-bounds
    /// area. The race goes on and the result at the finish is a DSQ.
    /// Returns the event to show, or `None` if the runner was already
    /// disqualified (the first reason is kept) or has finished.
    pub fn disqualify(&mut self, reason: impl Into<String>) -> Option<RaceEvent> {
        if self.dsq.is_some() || self.state == RaceState::Finished {
            return None;
        }
        let reason = reason.into();
        self.dsq = Some(reason.clone());
        Some(RaceEvent::Disqualified { reason })
    }

    /// Ends the race now if the runner has been disqualified and hasn't
    /// finished (the "end the race on a DSQ" setting). The clock stops at
    /// the time of the last [`Race::update`], no split is made for the
    /// finish, and the result is the DSQ. Returns the finish event, or
    /// `None` if there is nothing to end.
    pub fn end_if_disqualified(&mut self) -> Option<RaceEvent> {
        if self.state == RaceState::Finished {
            return None;
        }
        let reason = self.dsq.clone()?;
        let total = self.race_time();
        let result = RaceResult::Dsq { reason };
        self.state = RaceState::Finished;
        self.total = Some(total);
        self.result = Some(result.clone());
        Some(RaceEvent::Finished {
            result,
            total_s: total,
        })
    }

    fn race_time(&self) -> f64 {
        self.start_time.map_or(0.0, |s| self.now - s)
    }

    pub fn state(&self) -> RaceState {
        self.state
    }

    /// Game time when the clock started.
    pub fn start_time_s(&self) -> Option<f64> {
        self.start_time
    }

    /// Seconds on the clock: 0 before the start, the final time after the
    /// finish.
    pub fn elapsed_s(&self) -> f64 {
        self.total.unwrap_or_else(|| self.race_time())
    }

    /// The control to go to next, as an index into the course's control
    /// list. The finish once every control is punched, and `None` after
    /// the finish.
    pub fn next_control(&self) -> Option<usize> {
        if self.state == RaceState::Finished {
            return None;
        }
        Some(
            self.stops
                .get(self.next)
                .map_or(self.finish_index, |s| s.course_index),
        )
    }

    /// Splits for every control punched in order, then the finish.
    pub fn splits(&self) -> &[Split] {
        &self.splits
    }

    /// Every punch, right or wrong, in the order they happened.
    pub fn punches(&self) -> &[Punch] {
        &self.punches
    }

    /// The result, once finished.
    pub fn result(&self) -> Option<&RaceResult> {
        self.result.as_ref()
    }

    pub fn dsq_reason(&self) -> Option<&str> {
        self.dsq.as_deref()
    }

    /// Ground position of every control on the event, in metres, indexed
    /// like [`Event::controls`]. Where to put the flags.
    pub fn control_position_m(&self, control: usize) -> Option<Point> {
        self.controls.get(control).map(|c| c.position)
    }
}

/// Controls with a punch unit.
fn is_punchable(kind: ControlKind) -> bool {
    matches!(kind, ControlKind::Normal | ControlKind::MapExchange)
}

#[cfg(test)]
mod tests {
    use contour_map::{Control, Course, CourseControl};

    use super::*;

    /// Paper mm, at 1:10000 (10 m per mm).
    const M_PER_MM: f64 = 10.0;

    fn control(id: u32, kind: ControlKind, x: f64, y: f64) -> Control {
        Control {
            id,
            kind,
            code: (kind == ControlKind::Normal).then(|| (30 + id).to_string()),
            position: Point::new(x, y),
            description: Vec::new(),
        }
    }

    /// Start at the origin, controls 100 m apart along x, finish at 400 m.
    /// Control 4 is on the event but not on this course.
    fn event() -> Event {
        let controls = vec![
            control(0, ControlKind::Start, 0.0, 0.0),
            control(1, ControlKind::Normal, 10.0, 0.0),
            control(2, ControlKind::Normal, 20.0, 0.0),
            control(3, ControlKind::Normal, 30.0, 0.0),
            control(4, ControlKind::Normal, 0.0, 30.0),
            control(5, ControlKind::Finish, 40.0, 0.0),
            control(6, ControlKind::MapIssue, -5.0, 0.0),
        ];
        let order = [6, 0, 1, 2, 3, 5];
        Event {
            controls,
            courses: vec![Course {
                name: "Long".into(),
                controls: order
                    .iter()
                    .map(|&control| CourseControl {
                        control,
                        map_exchange: control == 2,
                        number_offset: None,
                    })
                    .collect(),
                length: None,
                climb: None,
                description_style: Default::default(),
                print_area: None,
            }],
            ..Event::default()
        }
    }

    fn at(x: f64, y: f64) -> Point {
        Point::new(x, y)
    }

    fn race() -> Race {
        Race::new(&event(), 0, M_PER_MM).unwrap()
    }

    #[test]
    fn manual_start_waits_for_start_at_however_far_the_runner_is() {
        let mut r = race().with_manual_start();
        // 30 m behind the triangle is well outside the start radius.
        assert!(r.update(1.0, at(-30.0, 0.0)).is_empty());
        assert!(r.update(2.0, at(-25.0, 0.0)).is_empty());
        assert_eq!(r.state(), RaceState::Waiting);
        assert_eq!(r.elapsed_s(), 0.0);
        assert_eq!(r.start_time_s(), None);
        // Zero of the countdown at game time 5.
        assert_eq!(r.start_at(5.0), Some(RaceEvent::Started { time_s: 5.0 }));
        assert_eq!(r.state(), RaceState::Running);
        assert_eq!(r.start_at(6.0), None, "only starts once");
        r.update(15.0, at(50.0, 0.0));
        assert_eq!(r.elapsed_s(), 10.0, "timed from the countdown's zero");
        assert_eq!(r.start_time_s(), Some(5.0));
        // And the course goes on as usual: the first control is next.
        assert_eq!(r.next_control(), Some(2));
        r.update(20.0, at(100.0, 0.0));
        assert_eq!(r.next_control(), Some(3));
    }

    /// The course of [`event`] with the finish on the start triangle.
    fn finish_on_the_start() -> Race {
        let mut e = event();
        e.controls[5].position = Point::new(0.0, 0.0);
        Race::new(&e, 0, M_PER_MM).unwrap().with_manual_start()
    }

    #[test]
    fn no_finish_in_the_first_ten_seconds() {
        let mut r = finish_on_the_start();
        r.start_at(5.0);
        // On the finish at the start, out and straight back in: nothing.
        assert!(r.update(5.1, at(0.0, 0.0)).is_empty());
        assert!(r.update(8.0, at(10.0, 0.0)).is_empty());
        assert!(r.update(14.9, at(0.0, 0.0)).is_empty());
        assert_eq!(r.state(), RaceState::Running);
    }

    #[test]
    fn after_ten_seconds_the_finish_counts_once_you_arrive() {
        let mut r = finish_on_the_start();
        r.start_at(5.0);
        // Still standing in it when the lockout ends: not an arrival.
        r.update(5.1, at(0.0, 0.0));
        assert!(r.update(16.0, at(0.0, 0.0)).is_empty());
        // Out and back in after the lockout finishes the race.
        r.update(20.0, at(10.0, 0.0));
        let ev = r.update(30.0, at(0.0, 0.0));
        assert!(
            matches!(ev.as_slice(), [RaceEvent::Finished { .. }]),
            "{ev:?}"
        );
    }

    #[test]
    fn manual_start_does_not_punch_before_the_start() {
        let mut r = race().with_manual_start();
        // Standing on control 1 while waiting punches nothing.
        assert!(r.update(1.0, at(100.0, 0.0)).is_empty());
        assert!(r.punches().is_empty());
    }

    #[test]
    fn clock_starts_when_leaving_the_start() {
        let mut r = race();
        assert!(r.update(1.0, at(1.0, 0.0)).is_empty());
        assert_eq!(r.state(), RaceState::Waiting);
        assert_eq!(r.elapsed_s(), 0.0);
        let ev = r.update(2.0, at(4.0, 0.0));
        assert_eq!(ev, [RaceEvent::Started { time_s: 2.0 }]);
        r.update(12.0, at(50.0, 0.0));
        assert_eq!(r.elapsed_s(), 10.0);
        assert_eq!(r.next_control(), Some(2));
    }

    #[test]
    fn clean_run() {
        let mut r = race();
        r.update(0.0, at(5.0, 0.0));
        let ev = r.update(20.0, at(99.0, 1.0));
        assert_eq!(
            ev,
            [RaceEvent::Punched {
                control: 1,
                course_index: Some(2),
                code: Some("31".into()),
                correct: true,
                map_exchange: false,
            }]
        );
        let ev = r.update(50.0, at(200.0, 0.0));
        assert!(matches!(
            ev[0],
            RaceEvent::Punched {
                map_exchange: true,
                ..
            }
        ));
        r.update(70.0, at(300.0, 0.0));
        let ev = r.update(90.0, at(398.0, 0.0));
        assert_eq!(
            ev,
            [RaceEvent::Finished {
                result: RaceResult::Ok,
                total_s: 90.0
            }]
        );
        let legs: Vec<f64> = r.splits().iter().map(|s| s.leg_s).collect();
        assert_eq!(legs, [20.0, 30.0, 20.0, 20.0]);
        assert_eq!(r.splits().last().unwrap().total_s, 90.0);
        assert_eq!(r.next_control(), None);
        // Nothing happens after the finish.
        assert!(r.update(100.0, at(0.0, 0.0)).is_empty());
        assert_eq!(r.elapsed_s(), 90.0);
    }

    #[test]
    fn wrong_and_repeated_punches() {
        let mut r = race();
        r.update(0.0, at(5.0, 0.0));
        // Control 2 before control 1: logged, not counted.
        let ev = r.update(10.0, at(200.0, 0.0));
        assert!(matches!(ev[0], RaceEvent::Punched { correct: false, .. }));
        // Standing still doesn't punch again.
        assert!(r.update(11.0, at(200.5, 0.0)).is_empty());
        // A control from another course.
        let ev = r.update(20.0, at(0.0, 300.0));
        assert!(matches!(
            ev[0],
            RaceEvent::Punched {
                control: 4,
                correct: false,
                ..
            }
        ));
        r.update(30.0, at(100.0, 0.0));
        r.update(40.0, at(150.0, 0.0));
        let ev = r.update(50.0, at(200.0, 0.0));
        assert!(matches!(ev[0], RaceEvent::Punched { correct: true, .. }));
        assert_eq!(r.punches().len(), 4);
        assert_eq!(r.punches().iter().filter(|p| p.correct).count(), 2);
    }

    #[test]
    fn missed_control_is_a_mispunch() {
        let mut r = race();
        r.update(0.0, at(5.0, 0.0));
        r.update(10.0, at(100.0, 0.0));
        r.update(30.0, at(300.0, 0.0));
        let ev = r.update(40.0, at(400.0, 0.0));
        assert_eq!(
            ev,
            [RaceEvent::Finished {
                result: RaceResult::Mispunch {
                    missing: vec![3, 4]
                },
                total_s: 40.0
            }]
        );
    }

    #[test]
    fn dsq_beats_mispunch() {
        let mut r = race();
        r.update(0.0, at(5.0, 0.0));
        assert!(r.disqualify("entered 520").is_some());
        assert!(r.disqualify("again").is_none());
        let ev = r.update(40.0, at(400.0, 0.0));
        assert_eq!(
            ev,
            [RaceEvent::Finished {
                result: RaceResult::Dsq {
                    reason: "entered 520".into()
                },
                total_s: 40.0
            }]
        );
        assert!(r.disqualify("late").is_none());
    }

    #[test]
    fn dsq_can_end_the_race_at_once() {
        let mut r = race();
        // Nothing to end until somebody is disqualified.
        assert!(r.end_if_disqualified().is_none());
        r.update(0.0, at(5.0, 0.0));
        r.update(10.0, at(100.0, 0.0));
        r.disqualify("entered 520");
        r.update(12.0, at(120.0, 0.0));
        let ev = r.end_if_disqualified();
        assert_eq!(
            ev,
            Some(RaceEvent::Finished {
                result: RaceResult::Dsq {
                    reason: "entered 520".into()
                },
                total_s: 12.0
            })
        );
        assert_eq!(r.state(), RaceState::Finished);
        assert_eq!(r.elapsed_s(), 12.0);
        // No finish split, and it only ends once.
        assert_eq!(r.splits().len(), 1);
        assert!(r.end_if_disqualified().is_none());
        assert!(r.update(40.0, at(400.0, 0.0)).is_empty());
    }

    #[test]
    fn finish_beside_the_start_needs_a_return() {
        let mut ev = event();
        ev.controls[5].position = Point::new(0.4, 0.0);
        let mut r = Race::new(&ev, 0, M_PER_MM).unwrap();
        // Leaving the start lands inside the finish radius; that's no finish.
        let out = r.update(1.0, at(3.5, 0.0));
        assert_eq!(out, [RaceEvent::Started { time_s: 1.0 }]);
        r.update(5.0, at(20.0, 0.0));
        // Back after the 10 s lockout.
        let out = r.update(12.0, at(4.5, 0.0));
        assert!(matches!(out[0], RaceEvent::Finished { .. }));
    }

    #[test]
    fn punches_where_the_flag_was_moved() {
        let mut moved: Vec<Point> = event()
            .controls
            .iter()
            .map(|c| c.position * M_PER_MM)
            .collect();
        // Control 1 stands 10 m north of its circle.
        moved[1] = at(100.0, 10.0);
        let mut r = Race::new(&event(), 0, M_PER_MM)
            .unwrap()
            .with_control_positions(&moved);
        assert_eq!(r.control_position_m(1), Some(at(100.0, 10.0)));
        r.update(0.0, at(5.0, 0.0));
        assert!(r.update(10.0, at(100.0, 0.0)).is_empty(), "the old spot");
        let ev = r.update(20.0, at(100.0, 10.5));
        assert!(matches!(ev[0], RaceEvent::Punched { correct: true, .. }));
    }

    #[test]
    fn map_issue_is_not_a_control() {
        let r = race();
        assert_eq!(r.stops.len(), 3);
        assert_eq!(r.next_control(), Some(2));
        assert_eq!(r.control_position_m(1), Some(at(100.0, 0.0)));
    }

    #[test]
    fn bad_courses() {
        let ev = event();
        assert_eq!(Race::new(&ev, 3, 1.0).unwrap_err(), RaceError::NoCourse(3));
        let mut no_finish = ev.clone();
        no_finish.courses[0].controls.pop();
        assert!(matches!(
            Race::new(&no_finish, 0, 1.0),
            Err(RaceError::NoFinish(_))
        ));
        let mut no_start = ev.clone();
        no_start.courses[0].controls.remove(1);
        assert!(matches!(
            Race::new(&no_start, 0, 1.0),
            Err(RaceError::NoStart(_))
        ));
        let mut bad = ev;
        bad.courses[0].controls[2].control = 99;
        assert!(matches!(
            Race::new(&bad, 0, 1.0),
            Err(RaceError::BadControl(_, 99))
        ));
    }
}
