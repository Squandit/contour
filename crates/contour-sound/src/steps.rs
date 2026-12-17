//! Footsteps: what the runner is standing on, when a step lands and which
//! recorded files belong to each surface.

use contour_map::MapStandard;
use contour_rules::{Ground, ground_of};

/// What the feet are on, as far as the sound goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Surface {
    /// Gravel and packed earth paths and tracks.
    Path,
    Paving,
    Grass,
    /// Leaves and twigs.
    Forest,
    /// Brushing through brambles and bushes.
    Undergrowth,
    Rock,
    Sand,
    Marsh,
    Water,
}

impl Surface {
    pub const ALL: [Surface; 9] = [
        Surface::Path,
        Surface::Paving,
        Surface::Grass,
        Surface::Forest,
        Surface::Undergrowth,
        Surface::Rock,
        Surface::Sand,
        Surface::Marsh,
        Surface::Water,
    ];

    /// The surface for a ground type.
    pub fn of_ground(ground: Ground) -> Surface {
        match ground {
            Ground::Path | Ground::Other => Surface::Path,
            // You can't walk through a building, but the path across a
            // courtyard of one is paved, so it sounds like it.
            Ground::Paved | Ground::Building => Surface::Paving,
            Ground::Grass => Surface::Grass,
            Ground::Forest => Surface::Forest,
            Ground::Undergrowth => Surface::Undergrowth,
            Ground::Rock => Surface::Rock,
            Ground::Sand => Surface::Sand,
            Ground::Marsh => Surface::Marsh,
            Ground::Water => Surface::Water,
        }
    }

    /// The surface for a cell of the baked ground raster (0 means nothing
    /// was drawn there, which is forest on a bush map and open land on a
    /// sprint map).
    pub fn of_raster_id(id: u8, standard: MapStandard) -> Surface {
        match ground_of(id) {
            Some(g) => Surface::of_ground(g),
            None => match standard {
                MapStandard::Isom2017 => Surface::Forest,
                MapStandard::Issprom2019 => Surface::Grass,
            },
        }
    }

    /// The first part of the file names, under `assets/sounds/steps/`.
    pub fn file_stem(self) -> &'static str {
        match self {
            Surface::Path => "path",
            Surface::Paving => "paving",
            Surface::Grass => "grass",
            Surface::Forest => "forest",
            Surface::Undergrowth => "undergrowth",
            Surface::Rock => "rock",
            Surface::Sand => "sand",
            Surface::Marsh => "marsh",
            Surface::Water => "water",
        }
    }

    /// How many recorded variants there are: `{stem}_1.ogg` up to
    /// `{stem}_{n}.ogg`.
    pub fn variants(self) -> usize {
        match self {
            Surface::Path => 3,
            Surface::Paving => 5,
            Surface::Grass => 7,
            Surface::Forest => 6,
            Surface::Undergrowth => 5,
            Surface::Rock => 5,
            Surface::Sand => 8,
            Surface::Marsh => 4,
            Surface::Water => 4,
        }
    }

    /// The asset path of variant `i` (counting from 0).
    pub fn file(self, i: usize) -> String {
        format!("sounds/steps/{}_{}.ogg", self.file_stem(), i + 1)
    }

    /// How loud this surface is next to the others, as a factor. Paving and
    /// rock ring; grass and sand are soft.
    pub fn loudness(self) -> f32 {
        match self {
            Surface::Paving => 0.9,
            Surface::Rock | Surface::Path => 1.0,
            Surface::Forest | Surface::Marsh | Surface::Water => 1.0,
            Surface::Undergrowth => 0.9,
            Surface::Grass | Surface::Sand => 1.05,
        }
    }
}

/// The distance between two footfalls at `speed` m/s, in metres. It grows
/// with speed but slower than the speed does, so the cadence rises too:
/// about 2 steps a second at a jog of 2.5 m/s, 3 at 4.2 m/s, 3.2 at a sprint.
pub fn stride_m(speed: f32) -> f32 {
    0.30 + 0.26 * speed.max(0.0)
}

/// Slower than this the runner is standing, and there are no steps.
pub const MIN_STEP_SPEED_M_S: f32 = 0.3;
/// A landing at least this fast (m/s downwards) makes a heavy step. Walking
/// off a kerb doesn't.
pub const HEAVY_LANDING_M_S: f32 = 1.5;

/// What the runner did this frame.
#[derive(Clone, Copy, Debug)]
pub struct Motion {
    /// Metres actually travelled on the ground this frame.
    pub moved_m: f32,
    /// Speed in m/s.
    pub speed: f32,
    /// Feet on the ground (or on a low wall).
    pub on_ground: bool,
    /// Upward speed in m/s: negative while falling.
    pub vertical_speed: f32,
}

/// A step that lands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Footfall {
    /// Landing from a jump or a drop.
    pub heavy: bool,
    /// How hard the foot comes down: 0.5 walking, 1.0 flat out. A heavy
    /// landing counts the fall.
    pub strength: f32,
}

/// Works out when footsteps land, one call a frame.
#[derive(Clone, Debug, Default)]
pub struct Walker {
    since_step_m: f32,
    airborne: bool,
    fastest_fall: f32,
}

impl Walker {
    /// The first step after standing still comes after this much walking.
    const FIRST_STEP_M: f32 = 0.3;

    pub fn new() -> Self {
        Walker::default()
    }

    /// Feeds one frame. Returns a footfall if one lands in it. Nothing in
    /// the air; a heavy one on landing; otherwise one per stride travelled.
    pub fn update(&mut self, m: Motion) -> Option<Footfall> {
        if !m.on_ground {
            self.airborne = true;
            self.fastest_fall = self.fastest_fall.min(m.vertical_speed);
            return None;
        }
        if self.airborne {
            self.airborne = false;
            let fall = -self.fastest_fall;
            self.fastest_fall = 0.0;
            self.since_step_m = 0.0;
            return (fall >= HEAVY_LANDING_M_S).then_some(Footfall {
                heavy: true,
                strength: (0.7 + fall / 12.0).min(1.0),
            });
        }
        if m.speed < MIN_STEP_SPEED_M_S {
            self.since_step_m = Self::FIRST_STEP_M;
            return None;
        }
        self.since_step_m += m.moved_m;
        let stride = stride_m(m.speed);
        if self.since_step_m < stride {
            return None;
        }
        self.since_step_m -= stride;
        // A stutter of lag must not fire a burst of steps later.
        self.since_step_m = self.since_step_m.min(stride);
        Some(Footfall {
            heavy: false,
            strength: (0.5 + 0.5 * m.speed / 6.0).clamp(0.5, 1.0),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 1.0 / 60.0;

    fn run(walker: &mut Walker, speed: f32, seconds: f32) -> usize {
        let frames = (seconds / DT) as usize;
        (0..frames)
            .filter(|_| {
                walker
                    .update(Motion {
                        moved_m: speed * DT,
                        speed,
                        on_ground: true,
                        vertical_speed: 0.0,
                    })
                    .is_some()
            })
            .count()
    }

    #[test]
    fn one_step_per_stride() {
        let mut w = Walker::new();
        // 60 m at 4 m/s is 15 s.
        let steps = run(&mut w, 4.0, 15.0);
        let want = 60.0 / stride_m(4.0);
        assert!((steps as f32 - want).abs() <= 2.0, "{steps} vs {want}");
    }

    #[test]
    fn cadence_rises_with_speed() {
        let per_second = |v: f32| run(&mut Walker::new(), v, 20.0) as f32 / 20.0;
        let (walk, jog, sprint) = (per_second(1.5), per_second(4.0), per_second(6.5));
        assert!(walk < jog && jog < sprint, "{walk} {jog} {sprint}");
        assert!((2.5..3.6).contains(&jog), "{jog}");
    }

    #[test]
    fn standing_and_air_are_silent() {
        let mut w = Walker::new();
        assert_eq!(run(&mut w, 0.0, 5.0), 0);
        for _ in 0..30 {
            let f = w.update(Motion {
                moved_m: 0.1,
                speed: 5.0,
                on_ground: false,
                vertical_speed: 1.0,
            });
            assert!(f.is_none());
        }
    }

    #[test]
    fn a_jump_lands_heavy_once() {
        let mut w = Walker::new();
        run(&mut w, 4.0, 1.0);
        let air = |vs: f32| Motion {
            moved_m: 0.07,
            speed: 4.0,
            on_ground: false,
            vertical_speed: vs,
        };
        w.update(air(3.0));
        w.update(air(-3.5));
        let ground = Motion {
            moved_m: 0.07,
            speed: 4.0,
            on_ground: true,
            vertical_speed: 0.0,
        };
        let landed = w.update(ground).expect("lands");
        assert!(landed.heavy && landed.strength > 0.7);
        // Not a second heavy one on the next frame.
        assert!(w.update(ground).is_none());
    }

    #[test]
    fn a_small_drop_is_not_a_heavy_landing() {
        let mut w = Walker::new();
        w.update(Motion {
            moved_m: 0.07,
            speed: 3.0,
            on_ground: false,
            vertical_speed: -0.8,
        });
        let f = w.update(Motion {
            moved_m: 0.05,
            speed: 3.0,
            on_ground: true,
            vertical_speed: 0.0,
        });
        assert!(f.is_none());
    }

    #[test]
    fn a_hitch_does_not_burst() {
        let mut w = Walker::new();
        let big = Motion {
            moved_m: 20.0,
            speed: 4.0,
            on_ground: true,
            vertical_speed: 0.0,
        };
        assert!(w.update(big).is_some());
        // The next small frame doesn't owe a pile of steps.
        let small = Motion {
            moved_m: 0.01,
            ..big
        };
        let mut owed = 0;
        for _ in 0..3 {
            owed += usize::from(w.update(small).is_some());
        }
        assert!(owed <= 1);
    }

    #[test]
    fn surfaces_follow_the_ground() {
        for g in [
            Ground::Path,
            Ground::Paved,
            Ground::Grass,
            Ground::Forest,
            Ground::Undergrowth,
            Ground::Rock,
            Ground::Sand,
            Ground::Marsh,
            Ground::Water,
            Ground::Building,
            Ground::Other,
        ] {
            // Every ground type has a surface, and the raster id is the
            // ground's index plus one.
            let id = g as u8 + 1;
            assert_eq!(
                Surface::of_raster_id(id, MapStandard::Isom2017),
                Surface::of_ground(g)
            );
        }
        assert_eq!(Surface::of_ground(Ground::Paved), Surface::Paving);
        // Nothing drawn: forest in the bush, open land in the town.
        assert_eq!(
            Surface::of_raster_id(0, MapStandard::Isom2017),
            Surface::Forest
        );
        assert_eq!(
            Surface::of_raster_id(0, MapStandard::Issprom2019),
            Surface::Grass
        );
    }

    #[test]
    fn every_recording_is_there() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../contour-game/assets");
        for surface in Surface::ALL {
            for i in 0..surface.variants() {
                let file = dir.join(surface.file(i));
                assert!(file.is_file(), "missing {}", file.display());
            }
            // And nothing extra that would never play.
            let next = dir.join(surface.file(surface.variants()));
            assert!(!next.exists(), "{} is not used", next.display());
        }
        assert!(dir.join("sounds/steps/land.ogg").is_file());
    }
}
