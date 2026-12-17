//! What each map symbol means in play: how fast you run through it, whether
//! you can cross it, whether touching it disqualifies you, what the ground
//! is like and how far you can see.
//!
//! Defaults come from `docs/isom-mapping.md`, looked up by the symbol's
//! major code and the map's standard (ISOM 2017-2 and ISSprOM 2019-2 reuse
//! numbers). Club sub-numbers such as 501.201 fall back to their major code.
//! Per-map corrections from `map.contour.toml` go on top through
//! [`BehaviourTable`].
//!
//! # Speeds
//!
//! Every speed is a factor of the runner's base pace, and base pace is pace
//! on a flat path. So a path is 1.0 and white forest (405) is
//! [`FOREST`] (0.9). The numbers in `docs/isom-mapping.md` were written
//! with white forest as 1.0, so every terrain number from that doc (rock,
//! water, marsh, vegetation, broken ground) is multiplied by [`FOREST`]
//! here. Paths and paved ground are set against a path directly.

use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

use contour_map::{Map, MapStandard, SymbolCode, SymbolId, SymbolKind};
use serde::{Deserialize, Serialize};

/// Speed in white forest (405) relative to a flat path. Terrain factors in
/// `docs/isom-mapping.md` are scaled by this.
pub const FOREST: f32 = 0.9;

/// Whether a line or object can be crossed.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Passability {
    /// Run straight over or through it.
    Free,
    /// Crossable, but you slow to `speed` (a factor of base pace) while
    /// climbing over.
    ClimbOver { speed: f32 },
    /// Solid. Collision stops you.
    Blocked,
}

/// What the ground is, for textures and footstep sounds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ground {
    Path,
    Paved,
    Grass,
    Forest,
    Undergrowth,
    Rock,
    Sand,
    Marsh,
    Water,
    Building,
    Other,
}

/// How one symbol behaves in the game.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Behaviour {
    /// Speed inside the symbol's footprint, as a factor of base pace
    /// (1.0 = flat path). 0 for blocked symbols. For a crossable barrier
    /// this is the climbing speed.
    pub speed: f32,
    /// Whether it can be crossed.
    pub passable: Passability,
    /// Entering (areas) or crossing (lines) disqualifies the runner.
    pub dsq: bool,
    pub ground: Ground,
    /// How far you can see through it: 1.0 open, 0.0 nothing.
    pub visibility: f32,
    /// Lines: width on the ground in metres. Points: radius of the object
    /// on the ground. Areas: 0.
    pub width_m: f32,
}

impl Behaviour {
    /// Open, free running at path pace with no other effect. Overrides
    /// for symbols that have no default start from this.
    pub const NEUTRAL: Behaviour = Behaviour {
        speed: 1.0,
        passable: Passability::Free,
        dsq: false,
        ground: Ground::Other,
        visibility: 1.0,
        width_m: 0.0,
    };

    const fn run(speed: f32, ground: Ground) -> Self {
        Behaviour {
            speed,
            ground,
            ..Self::NEUTRAL
        }
    }

    const fn blocked(ground: Ground) -> Self {
        Behaviour {
            speed: 0.0,
            passable: Passability::Blocked,
            ground,
            ..Self::NEUTRAL
        }
    }

    const fn climb(speed: f32, ground: Ground) -> Self {
        Behaviour {
            speed,
            passable: Passability::ClimbOver { speed },
            ground,
            ..Self::NEUTRAL
        }
    }

    /// A line or area the runner must not cross or enter.
    const fn forbidden() -> Self {
        Behaviour {
            dsq: true,
            ..Self::NEUTRAL
        }
    }

    const fn vis(self, visibility: f32) -> Self {
        Behaviour { visibility, ..self }
    }

    const fn width(self, width_m: f32) -> Self {
        Behaviour { width_m, ..self }
    }

    const fn dsq(self) -> Self {
        Behaviour { dsq: true, ..self }
    }

    /// Keeps every value inside its valid range.
    fn clamped(mut self) -> Self {
        self.speed = clamp_speed(self.speed);
        if let Passability::ClimbOver { speed } = &mut self.passable {
            *speed = clamp_speed(*speed);
        }
        self.visibility = finite_or(self.visibility, 1.0).clamp(0.0, 1.0);
        self.width_m = finite_or(self.width_m, 0.0).max(0.0);
        self
    }
}

fn clamp_speed(v: f32) -> f32 {
    finite_or(v, 0.0).clamp(0.0, 2.0)
}

fn finite_or(v: f32, fallback: f32) -> f32 {
    if v.is_finite() { v } else { fallback }
}

/// The three symbol shapes that can matter in play.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shape {
    Point,
    Line,
    Area,
}

impl Shape {
    fn of(kind: &SymbolKind) -> Option<Shape> {
        match kind {
            SymbolKind::Point(_) => Some(Shape::Point),
            SymbolKind::Line(_) => Some(Shape::Line),
            SymbolKind::Area(_) => Some(Shape::Area),
            SymbolKind::Text(_) | SymbolKind::Unsupported => None,
        }
    }
}

/// The default behaviour of a symbol, or `None` when it has no effect on
/// play (contours, text, north lines, course overprint and so on).
///
/// Looks up the major code only, so club sub-numbers get the behaviour of
/// their parent. Unknown point symbols in the rock, vegetation and man-made
/// ranges become small solid objects; any other unknown code has no
/// effect. Never panics.
pub fn default_behaviour(
    standard: MapStandard,
    code: SymbolCode,
    kind: &SymbolKind,
) -> Option<Behaviour> {
    let shape = Shape::of(kind)?;
    let found = match standard {
        MapStandard::Isom2017 => isom(code, shape),
        MapStandard::Issprom2019 => sprint(code, shape),
    };
    let b = match found {
        Lookup::Known(b) => b,
        Lookup::Unknown => fallback(code.major, shape),
    }?;
    Some(match shape {
        Shape::Area => b.width(0.0),
        Shape::Point | Shape::Line => b,
    })
}

enum Lookup {
    Known(Option<Behaviour>),
    Unknown,
}

/// ISSprOM 2019-2. Most numbers mean the same as in ISOM 2017-2 and come
/// from [`shared`]; the rest are the symbols only one of the two has. The
/// sprint standard has no very broken ground, dense boulder field, stony
/// ground grades, trench, crossable watercourse, roads and tracks (they are
/// 501 and 505 there), ruined walls and fences, or ruins.
fn sprint(code: SymbolCode, shape: Shape) -> Lookup {
    use Behaviour as B;
    use Lookup::Known;
    match code.major {
        // Impassable vegetation, back in the sprint standard (it is no
        // longer in ISOM 2017-2). Hedges are drawn as 411 too.
        411 => Known(Some(B::blocked(Ground::Undergrowth).vis(0.0))),
        // 501.1 and 501.2 are the step or edge of a paved area, not a way
        // to run along.
        501 if shape == Shape::Line && matches!(code.minor, 1 | 2) => Known(None),
        // Area with obstacles: too small to map one by one. Not modelled yet.
        533 => Known(None),
        // Temporary construction or closed area.
        714 => Known(Some(B::forbidden())),
        _ => shared(code.major, shape),
    }
}

/// ISOM 2017-2. The symbols that only it has come first, then [`shared`].
fn isom(code: SymbolCode, shape: Shape) -> Lookup {
    use Behaviour as B;
    use Ground::*;
    use Lookup::{Known, Unknown};
    let b = match code.major {
        // Ruined earth wall, registration mark and spot height.
        106 | 602 | 603 => None,
        114 => Some(B::run(FOREST * 0.7, Forest)),
        209 | 211 => Some(B::run(FOREST * 0.4, Rock)),
        212 => Some(B::run(FOREST * 0.15, Rock)),
        215 => Some(B::blocked(Other).width(1.0)),
        304 => Some(B::run(FOREST * 0.5, Water).width(1.5)),
        // Roads and tracks. A flat path is the reference, so these are not
        // scaled by FOREST.
        501 if shape == Shape::Line => None,
        502 => Some(B::run(1.0, Paved).width(8.0)),
        503 => Some(B::run(1.0, Paved).width(5.0)),
        504 => Some(B::run(0.98, Path).width(3.0)),
        514 => Some(B::climb(0.6, Other).width(0.5)),
        517 => Some(B::climb(0.6, Other).width(0.1)),
        523 => Some(match shape {
            Shape::Area => B::run(FOREST * 0.8, Rock),
            _ => B::climb(0.6, Rock).width(0.5),
        }),
        // Forbidden route: you may cross it, but not run along it.
        711 => None,
        // First aid post and refreshment point.
        712 | 713 => Some(B::blocked(Other).width(1.0)),
        // Only in the sprint standard (or in ISOM 2017, first edition).
        411 | 533 | 714 | 715 => return Unknown,
        _ => return shared(code.major, shape),
    };
    Known(b)
}

/// The symbols with the same number and meaning in ISOM 2017-2 and
/// ISSprOM 2019-2, plus the club codes 541 and 544. A number neither
/// standard has is [`Lookup::Unknown`].
fn shared(major: u32, shape: Shape) -> Lookup {
    use Behaviour as B;
    use Ground::*;
    use Lookup::{Known, Unknown};
    let b = match major {
        // Landforms shape the heightfield and do nothing else, apart from
        // broken ground (113). 105 is an earth wall in ISOM and a small
        // earth wall in sprint maps; 106 is ISOM only.
        101..=105 | 107..=112 | 115 => None,
        113 => Some(B::run(FOREST * 0.85, Forest)),

        // Rock and boulders. 210 is graded in ISOM (210 to 212) and a single
        // grade in sprint maps.
        201 => Some(B::blocked(Rock).width(1.0)),
        202 => Some(B::climb(FOREST * 0.3, Rock).width(1.0)),
        203 => Some(B::blocked(Rock).width(1.0)),
        204 => Some(B::blocked(Rock).width(0.8)),
        205 => Some(B::blocked(Rock).width(1.3)),
        206 => Some(B::blocked(Rock).width(2.5)),
        207 => Some(B::blocked(Rock).width(1.5)),
        208 | 210 => Some(B::run(FOREST * 0.75, Rock)),
        213 => Some(B::run(FOREST * 0.8, Sand)),
        214 => Some(B::run(FOREST, Rock)),

        // Water and marsh.
        301 => Some(B::blocked(Water)),
        302 => Some(B::run(FOREST * 0.3, Water)),
        303 => Some(B::run(FOREST * 0.3, Water).width(1.5)),
        305 => Some(B::run(FOREST * 0.8, Water).width(0.7)),
        306 => None,
        307 => Some(B::blocked(Marsh)),
        308 => Some(B::run(FOREST * 0.6, Marsh)),
        309 => Some(B::run(FOREST * 0.7, Marsh).width(2.0)),
        310 => Some(B::run(FOREST * 0.85, Marsh)),
        311 => Some(B::blocked(Other).width(0.8)),
        312 => None,
        313 => Some(B::blocked(Other).width(0.5)),

        // Vegetation. 411 is not here: impassable vegetation is a sprint
        // symbol only.
        401 => Some(B::run(1.0, Grass)),
        402 => Some(B::run(1.0, Grass).vis(0.9)),
        403 => Some(B::run(FOREST * 0.85, Grass)),
        404 => Some(B::run(FOREST * 0.85, Grass).vis(0.9)),
        405 => Some(B::run(FOREST, Forest).vis(0.8)),
        406 => Some(B::run(FOREST * 0.7, Undergrowth).vis(0.4)),
        407 => Some(B::run(FOREST * 0.7, Undergrowth).vis(0.8)),
        408 => Some(B::run(FOREST * 0.4, Undergrowth).vis(0.4)),
        409 => Some(B::run(FOREST * 0.4, Undergrowth).vis(0.8)),
        410 => Some(B::run(FOREST * 0.15, Undergrowth).vis(0.15)),
        412 => Some(B::run(FOREST * 0.9, Grass)),
        413 => Some(B::run(FOREST, Grass).vis(0.8)),
        414 => Some(B::run(FOREST * 0.9, Grass).vis(0.7)),
        415 | 416 => None,
        417 => Some(B::blocked(Forest).width(0.4)),
        418 => Some(B::blocked(Undergrowth).width(0.7)),
        419 => Some(B::blocked(Forest).width(0.5)),

        // Paths. A flat path is the reference, so these are not scaled by
        // FOREST. Paved areas are 501 in both; the lines in sprint maps
        // (footprints of narrow paved ways) run as paved ground.
        501 => Some(B::run(1.0, Paved).width(1.5)),
        505 => Some(B::run(1.0, Path).width(1.5)),
        506 => Some(B::run(0.95, Path).width(1.0)),
        507 => Some(B::run(0.9, Path).width(0.8)),
        508 => Some(B::run(FOREST * 1.05, Forest).width(2.0)),
        // Railway (ISOM 509; 509.1 in sprint maps, which also have the
        // tramway 509.2).
        509 => Some(B::run(FOREST * 0.8, Other).width(3.0)),
        // Power lines, bridges and crossing points need geometry, not a
        // ground type.
        510..=512 | 519 => None,

        // Walls and fences. 513 is a passable wall, 516 a passable fence.
        513 => Some(B::climb(0.3, Other).width(0.4)),
        515 => Some(B::blocked(Other).dsq().width(0.4)),
        516 => Some(B::climb(0.25, Other).width(0.1)),
        518 => Some(B::blocked(Other).dsq().width(0.1)),

        520 => Some(B::forbidden()),
        521 => Some(B::blocked(Building).vis(0.0).width(match shape {
            Shape::Point => 1.0,
            _ => 0.3,
        })),
        // A canopy is a roof you run under. Its outline does nothing.
        522 => (shape == Shape::Area).then_some(B::run(1.0, Paved)),
        524 => Some(B::blocked(Other).width(2.0)),
        525 => Some(B::blocked(Other).width(1.0)),
        526 | 530 => Some(B::blocked(Other).width(0.5)),
        // 531 is built as a picnic table, 1.8 by 1.5 m, so it blocks a
        // circle that covers its length (collision circles can't turn).
        531 => Some(B::blocked(Other).width(0.9)),
        527 => Some(B::blocked(Other).width(0.8)),
        528 => Some(match shape {
            Shape::Line => B::climb(0.5, Other).width(0.5),
            _ => B::blocked(Other).width(0.5),
        }),
        529 => Some(B::blocked(Other).width(0.5)),
        // On the raster, one factor for both directions. The game takes
        // stairs at `STAIRS_UP` and `STAIRS_DOWN` instead (see
        // `stairs_speed_m_s`), found from the flights themselves.
        532 => Some(B::run(0.75, Paved).width(2.0)),
        // Club symbols: play equipment and poles.
        541 => Some(B::blocked(Other).width(match shape {
            Shape::Point => 1.0,
            _ => 0.3,
        })),
        544 => Some(B::blocked(Other).width(0.15)),

        // Magnetic north lines.
        601 => None,

        // Course overprint. Controls and lines come from the course file.
        // 707 is a marked route: following it is a matter for the course.
        // 708 is the out-of-bounds boundary and 709 the out-of-bounds
        // area; you may not cross or enter either. 710 is a crossing point.
        701..=707 | 710 => None,
        708 | 709 => Some(Behaviour::forbidden()),

        _ => return Unknown,
    };
    Known(b)
}

/// Unknown point symbols in the rock, vegetation and man-made ranges are
/// taken to be small solid objects. Everything else unknown is ignored.
fn fallback(major: u32, shape: Shape) -> Option<Behaviour> {
    if shape != Shape::Point {
        return None;
    }
    let ground = match major {
        200..=299 => Ground::Rock,
        400..=499 => Ground::Forest,
        500..=599 => Ground::Other,
        _ => return None,
    };
    Some(Behaviour::blocked(ground).width(0.5))
}

/// A per-map correction for one symbol, read from `map.contour.toml`:
///
/// ```toml
/// [symbols."541.0"]
/// passable = { climb_over = { speed = 0.4 } }
///
/// [symbols."501"]
/// speed = 1.05
/// ```
///
/// Every field is optional and only replaces what it names.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SymbolOverride {
    /// `true` makes the symbol have no effect on play at all.
    pub ignore: Option<bool>,
    pub speed: Option<f32>,
    pub passable: Option<Passability>,
    pub dsq: Option<bool>,
    pub ground: Option<Ground>,
    pub visibility: Option<f32>,
    pub width_m: Option<f32>,
}

impl SymbolOverride {
    fn sets_anything(&self) -> bool {
        self.speed.is_some()
            || self.passable.is_some()
            || self.dsq.is_some()
            || self.ground.is_some()
            || self.visibility.is_some()
            || self.width_m.is_some()
    }

    /// Applies this override to a behaviour. A symbol with no behaviour
    /// gets one, starting from [`Behaviour::NEUTRAL`], when the override
    /// sets any field.
    pub fn apply(&self, base: Option<Behaviour>) -> Option<Behaviour> {
        if self.ignore == Some(true) {
            return None;
        }
        if self.ignore == Some(false) && base.is_none() {
            return Some(self.fill(Behaviour::NEUTRAL));
        }
        match base {
            Some(b) => Some(self.fill(b)),
            None if self.sets_anything() => Some(self.fill(Behaviour::NEUTRAL)),
            None => None,
        }
    }

    fn fill(&self, mut b: Behaviour) -> Behaviour {
        if let Some(v) = self.passable {
            // Keep speed in step with the new passability unless the
            // override sets it too. Something made free that wasn't
            // before runs at path pace.
            b.speed = match (b.passable, v) {
                (Passability::Free, Passability::Free) => b.speed,
                (_, Passability::Free) => 1.0,
                (_, Passability::ClimbOver { speed }) => speed,
                (_, Passability::Blocked) => 0.0,
            };
            b.passable = v;
        }
        if let Some(v) = self.speed {
            b.speed = v;
        }
        if let Some(v) = self.dsq {
            b.dsq = v;
        }
        if let Some(v) = self.ground {
            b.ground = v;
        }
        if let Some(v) = self.visibility {
            b.visibility = v;
        }
        if let Some(v) = self.width_m {
            b.width_m = v;
        }
        b.clamped()
    }
}

/// A symbol code as written in an override key: "541" (every 541 symbol)
/// or "541.0" (exactly that one).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct OverrideKey {
    pub major: u32,
    pub minor: Option<u32>,
}

impl FromStr for OverrideKey {
    type Err = BehaviourError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let bad = || BehaviourError::BadKey(s.to_string());
        let (major, minor) = match s.trim().split_once('.') {
            Some((a, b)) => (a, Some(b)),
            None => (s.trim(), None),
        };
        let major = major.parse().map_err(|_| bad())?;
        let minor = minor
            .map(|m| m.parse::<u32>())
            .transpose()
            .map_err(|_| bad())?;
        Ok(OverrideKey { major, minor })
    }
}

impl fmt::Display for OverrideKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.minor {
            Some(m) => write!(f, "{}.{m}", self.major),
            None => write!(f, "{}", self.major),
        }
    }
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum BehaviourError {
    #[error("bad symbol code {0:?}: expected a number like \"541\" or \"541.0\"")]
    BadKey(String),
}

/// The behaviour of every symbol in one map, with the map's overrides
/// applied.
///
/// For each symbol the default comes first, then a major-only override
/// ("541") replaces the fields it sets, then an exact override ("541.0")
/// replaces the fields it sets. Hidden symbols aren't printed, so the
/// runner can't know about them: they have no behaviour unless an exact
/// override names them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BehaviourTable {
    entries: Vec<Option<Behaviour>>,
}

impl BehaviourTable {
    pub fn new(
        map: &Map,
        standard: MapStandard,
        overrides: &BTreeMap<String, SymbolOverride>,
    ) -> Result<Self, BehaviourError> {
        let mut parsed = BTreeMap::new();
        for (key, o) in overrides {
            parsed.insert(key.parse::<OverrideKey>()?, o);
        }
        let entries = map
            .symbols
            .iter()
            .map(|sym| {
                let exact = parsed.get(&OverrideKey {
                    major: sym.code.major,
                    minor: Some(sym.code.minor),
                });
                if sym.hidden && exact.is_none() {
                    return None;
                }
                let major = parsed.get(&OverrideKey {
                    major: sym.code.major,
                    minor: None,
                });
                let mut b = default_behaviour(standard, sym.code, &sym.kind);
                for o in [major, exact].into_iter().flatten() {
                    b = o.apply(b);
                }
                b
            })
            .collect();
        Ok(BehaviourTable { entries })
    }

    /// The behaviour of a symbol, or `None` if it has no effect on play.
    pub fn get(&self, id: SymbolId) -> Option<&Behaviour> {
        self.entries.get(id.0 as usize)?.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use contour_map::Symbol;
    use contour_map::symbol::{AreaSymbol, PointSymbol};

    use super::*;

    const ISOM: MapStandard = MapStandard::Isom2017;
    const SPRINT: MapStandard = MapStandard::Issprom2019;

    fn area() -> SymbolKind {
        SymbolKind::Area(AreaSymbol::default())
    }

    fn line() -> SymbolKind {
        SymbolKind::Line(Box::default())
    }

    fn point() -> SymbolKind {
        SymbolKind::Point(PointSymbol::default())
    }

    fn get(standard: MapStandard, major: u32, minor: u32, kind: SymbolKind) -> Option<Behaviour> {
        default_behaviour(standard, SymbolCode::new(major, minor), &kind)
    }

    #[test]
    fn man_made_x_blocks_as_wide_as_a_picnic_table() {
        // 531 is "Prominent man-made feature - x" in both standards, and is
        // built as a 1.8 by 1.5 m picnic table.
        for standard in [ISOM, SPRINT] {
            let b = get(standard, 531, 0, point()).unwrap();
            assert_eq!(b.passable, Passability::Blocked, "{standard:?}");
            assert!(b.width_m >= 0.9, "{standard:?}: {}", b.width_m);
        }
    }

    #[test]
    fn white_forest_is_slower_than_a_path() {
        let forest = get(ISOM, 405, 0, area()).unwrap();
        let path = get(ISOM, 505, 0, line()).unwrap();
        assert_eq!(forest.speed, 0.9);
        assert_eq!(path.speed, 1.0);
        assert_eq!(forest.width_m, 0.0);
        assert_eq!(path.width_m, 1.5);
    }

    #[test]
    fn vegetation_gets_slower_in_order() {
        let speed = |c| get(ISOM, c, 0, area()).unwrap().speed;
        let order = [401, 405, 406, 408, 410];
        for w in order.windows(2) {
            assert!(speed(w[0]) > speed(w[1]), "{} vs {}", w[0], w[1]);
        }
        // Impassable vegetation is a sprint symbol (411); ISOM 2017-2 has
        // dropped it.
        let impassable = get(SPRINT, 411, 0, area()).unwrap();
        assert_eq!(impassable.passable, Passability::Blocked);
        assert_eq!(impassable.speed, 0.0);
        assert!(get(ISOM, 411, 0, area()).is_none());
        // 410 is fight vegetation in both, passable but very slow.
        for std in [ISOM, SPRINT] {
            let fight = get(std, 410, 0, area()).unwrap();
            assert_eq!(fight.passable, Passability::Free);
            assert!(fight.speed > 0.0 && fight.speed < 0.2);
        }
    }

    #[test]
    fn no_effect_symbols() {
        assert!(get(ISOM, 101, 0, line()).is_none());
        assert!(get(ISOM, 601, 0, line()).is_none());
        assert!(get(ISOM, 703, 0, point()).is_none());
        let text = SymbolKind::Unsupported;
        assert!(get(ISOM, 405, 0, text).is_none());
    }

    #[test]
    fn forbidden_areas_disqualify() {
        for (std, code) in [(ISOM, 520), (ISOM, 709), (SPRINT, 520), (SPRINT, 709)] {
            assert!(get(std, code, 0, area()).unwrap().dsq, "{code}");
        }
        // The out-of-bounds boundary is 708 in both standards.
        for std in [ISOM, SPRINT] {
            assert!(get(std, 708, 0, line()).unwrap().dsq);
            // The marked route and the crossing point do nothing.
            assert!(get(std, 707, 0, line()).is_none());
            assert!(get(std, 710, 0, point()).is_none());
        }
        // A forbidden route may be crossed, just not followed.
        assert!(get(ISOM, 711, 0, line()).is_none());
        // Temporary construction or closed area: sprint only.
        assert!(get(SPRINT, 714, 0, area()).unwrap().dsq);
        assert!(get(ISOM, 714, 0, area()).is_none());
    }

    #[test]
    fn landforms_have_their_2017_numbers() {
        // Broken ground is 113 and very broken ground 114 (ISOM only). In
        // ISOM 2000 they were 115 and 116, and 115 is now a prominent
        // landform feature that does nothing.
        let broken = get(ISOM, 113, 0, area()).unwrap();
        let very_broken = get(ISOM, 114, 0, area()).unwrap();
        assert!(broken.speed > very_broken.speed && very_broken.speed > 0.0);
        assert_eq!(get(SPRINT, 113, 0, area()).unwrap().speed, broken.speed);
        assert!(get(SPRINT, 114, 0, area()).is_none());
        for std in [ISOM, SPRINT] {
            assert!(get(std, 115, 0, point()).is_none());
            // Knolls, depressions and pits only shape the heightfield.
            for m in 109..=112 {
                assert!(get(std, m, 0, point()).is_none(), "{m}");
            }
        }
    }

    #[test]
    fn the_standards_have_their_own_rock_water_and_road_numbers() {
        // ISOM grades stony ground and boulder fields; sprint maps have one
        // grade (210) and one boulder field (208).
        let speed = |c| get(ISOM, c, 0, area()).unwrap().speed;
        assert!(speed(211) < speed(210));
        assert!(speed(212) < speed(211));
        assert!(get(ISOM, 209, 0, area()).is_some());
        for m in [209, 211, 212, 215, 304, 502, 503, 504, 514, 517, 523] {
            assert!(get(SPRINT, m, 0, area()).is_none(), "{m} area");
            assert!(get(SPRINT, m, 0, line()).is_none(), "{m} line");
        }
        // The sprint step or edge of a paved area (501.1) is not a path.
        assert!(get(SPRINT, 501, 1, line()).is_none());
        assert!(get(SPRINT, 501, 10, line()).is_some());
        // Trench: 215 in ISOM.
        let trench = get(ISOM, 215, 0, line()).unwrap();
        assert_eq!(trench.passable, Passability::Blocked);
        // A road is paved ground in ISOM.
        assert_eq!(get(ISOM, 503, 0, line()).unwrap().ground, Ground::Paved);
        // A railway is in both standards, a ruin and ruined walls only in ISOM.
        assert!(get(ISOM, 509, 0, line()).is_some());
        assert!(get(SPRINT, 509, 1, line()).is_some());
    }

    /// Every number the tables handle is a symbol of that standard (or one
    /// of the club codes), so a number from another edition of the
    /// specification can't slip in.
    #[test]
    fn handled_numbers_exist_in_the_standard() {
        use contour_map::standard::is_official;
        type Table = fn(SymbolCode, Shape) -> Lookup;
        let tables: [(MapStandard, Table); 2] = [(ISOM, isom), (SPRINT, sprint)];
        for (standard, lookup) in tables {
            for major in 0..1000 {
                for minor in [0, 1, 2, 10] {
                    for shape in [Shape::Point, Shape::Line, Shape::Area] {
                        let code = SymbolCode::new(major, minor);
                        if matches!(lookup(code, shape), Lookup::Known(_)) {
                            assert!(
                                is_official(standard, major) || [541, 544].contains(&major),
                                "{standard:?} {major} is handled but isn't one of its symbols"
                            );
                        }
                    }
                }
            }
        }
    }

    /// (standard, number, official name, shape, what it does): the intended
    /// behaviour of the symbols that matter, against the names in the
    /// specifications.
    #[test]
    fn behaviours_are_on_the_symbols_they_were_meant_for() {
        use contour_map::standard::official_name;
        enum Does {
            Nothing,
            Blocks,
            Slows,
            Climbs,
            Disqualifies,
            Runs,
        }
        use Does::*;
        let (a, l, p) = (Shape::Area, Shape::Line, Shape::Point);
        #[rustfmt::skip]
        let table: &[(MapStandard, u32, &str, Shape, Does)] = &[
            (ISOM, 104, "Earth bank", l, Nothing),
            (ISOM, 109, "Small knoll", p, Nothing),
            (ISOM, 111, "Small depression", p, Nothing),
            (ISOM, 112, "Pit", p, Nothing),
            (ISOM, 113, "Broken ground", a, Slows),
            (ISOM, 114, "Very broken ground", a, Slows),
            (ISOM, 115, "Prominent landform feature", p, Nothing),
            (ISOM, 201, "Impassable cliff", l, Blocks),
            (ISOM, 202, "Cliff", l, Climbs),
            (ISOM, 203, "Rocky pit or cave", p, Blocks),
            (ISOM, 204, "Boulder", p, Blocks),
            (ISOM, 205, "Large boulder", p, Blocks),
            (ISOM, 206, "Gigantic boulder", a, Blocks),
            (ISOM, 207, "Boulder cluster", p, Blocks),
            (ISOM, 208, "Boulder field", a, Slows),
            (ISOM, 209, "Dense boulder field", a, Slows),
            (ISOM, 210, "Stony ground, slow running", a, Slows),
            (ISOM, 211, "Stony ground, walk", a, Slows),
            (ISOM, 212, "Stony ground, fight", a, Slows),
            (ISOM, 213, "Sandy ground", a, Slows),
            (ISOM, 214, "Bare rock", a, Runs),
            (ISOM, 215, "Trench", l, Blocks),
            (ISOM, 301, "Uncrossable body of water", a, Blocks),
            (ISOM, 302, "Shallow body of water", a, Slows),
            (ISOM, 304, "Crossable watercourse", l, Slows),
            (ISOM, 305, "Small crossable watercourse", l, Slows),
            (ISOM, 307, "Uncrossable marsh", a, Blocks),
            (ISOM, 308, "Marsh", a, Slows),
            (ISOM, 309, "Narrow marsh", l, Slows),
            (ISOM, 310, "Indistinct marsh", a, Slows),
            (ISOM, 403, "Rough open land", a, Slows),
            (ISOM, 405, "Forest", a, Runs),
            (ISOM, 406, "Vegetation: slow running", a, Slows),
            (ISOM, 408, "Vegetation: walk", a, Slows),
            (ISOM, 410, "Vegetation: fight", a, Slows),
            (ISOM, 417, "Prominent large tree", p, Blocks),
            (ISOM, 502, "Wide road", l, Runs),
            (ISOM, 503, "Road", l, Runs),
            (ISOM, 504, "Vehicle track", l, Runs),
            (ISOM, 505, "Footpath", l, Runs),
            (ISOM, 506, "Small footpath", l, Runs),
            (ISOM, 507, "Less distinct small footpath", l, Runs),
            (ISOM, 509, "Railway", l, Slows),
            (ISOM, 513, "Wall", l, Climbs),
            (ISOM, 514, "Ruined wall", l, Climbs),
            (ISOM, 515, "Impassable wall", l, Disqualifies),
            (ISOM, 516, "Fence", l, Climbs),
            (ISOM, 517, "Ruined fence", l, Climbs),
            (ISOM, 518, "Impassable fence", l, Disqualifies),
            (ISOM, 520, "Area that shall not be entered", a, Disqualifies),
            (ISOM, 521, "Building", a, Blocks),
            (ISOM, 523, "Ruin", a, Slows),
            (ISOM, 524, "High tower", p, Blocks),
            (ISOM, 526, "Cairn", p, Blocks),
            (ISOM, 531, "Prominent man-made feature - x", p, Blocks),
            (ISOM, 532, "Stairway", l, Slows),
            (ISOM, 707, "Marked route", l, Nothing),
            (ISOM, 708, "Out-of-bounds boundary", l, Disqualifies),
            (ISOM, 709, "Out-of-bounds area", a, Disqualifies),
            (ISOM, 710, "Crossing point", p, Nothing),
            (ISOM, 711, "Out-of-bounds route", l, Nothing),
            (SPRINT, 104, "Earth bank", l, Nothing),
            (SPRINT, 105, "Small earth wall", l, Nothing),
            (SPRINT, 107, "Erosion gully or trench", l, Nothing),
            (SPRINT, 111, "Small depression", p, Nothing),
            (SPRINT, 112, "Pit or hole", p, Nothing),
            (SPRINT, 113, "Broken ground", a, Slows),
            (SPRINT, 202, "Passable rock face", l, Climbs),
            (SPRINT, 208, "Boulder field", a, Slows),
            (SPRINT, 210, "Stony ground", a, Slows),
            (SPRINT, 213, "Open sandy ground", a, Slows),
            (SPRINT, 302, "Crossable body of water", a, Slows),
            (SPRINT, 305, "Small crossable watercourse", l, Slows),
            (SPRINT, 403, "Rough open land", a, Slows),
            (SPRINT, 410, "Vegetation: fight", a, Slows),
            (SPRINT, 411, "Impassable vegetation", a, Blocks),
            (SPRINT, 501, "Paved area", a, Runs),
            (SPRINT, 505, "Unpaved footpath or track", l, Runs),
            (SPRINT, 509, "Railway", l, Slows),
            (SPRINT, 513, "Passable wall", l, Climbs),
            (SPRINT, 515, "Impassable wall", l, Disqualifies),
            (SPRINT, 516, "Passable fence or railing", l, Climbs),
            (SPRINT, 518, "Impassable fence or railing", l, Disqualifies),
            (SPRINT, 520, "Area that shall not be entered", a, Disqualifies),
            (SPRINT, 521, "Building", a, Blocks),
            (SPRINT, 522, "Canopy", a, Runs),
            (SPRINT, 530, "Prominent man-made feature - ring", p, Blocks),
            (SPRINT, 531, "Prominent man-made feature - x", p, Blocks),
            (SPRINT, 532, "Stairway", l, Slows),
            (SPRINT, 707, "Marked route", l, Nothing),
            (SPRINT, 708, "Out-of-bounds boundary", l, Disqualifies),
            (SPRINT, 709, "Out-of-bounds area", a, Disqualifies),
            (SPRINT, 714, "Temporary construction or closed area", a, Disqualifies),
        ];
        for (standard, major, name, shape, does) in table {
            assert_eq!(
                official_name(*standard, *major),
                Some(*name),
                "{standard:?} {major} isn't called {name}"
            );
            let kind = match shape {
                Shape::Point => point(),
                Shape::Line => line(),
                Shape::Area => area(),
            };
            let b = default_behaviour(*standard, SymbolCode::new(*major, 0), &kind);
            let what = format!("{standard:?} {major} {name}");
            match does {
                Nothing => assert!(b.is_none(), "{what}"),
                Blocks => assert_eq!(b.expect(&what).passable, Passability::Blocked, "{what}"),
                Slows => {
                    let b = b.expect(&what);
                    assert!(b.speed > 0.0 && b.speed < FOREST, "{what}: {}", b.speed);
                }
                Climbs => assert!(
                    matches!(b.expect(&what).passable, Passability::ClimbOver { .. }),
                    "{what}"
                ),
                Disqualifies => assert!(b.expect(&what).dsq, "{what}"),
                Runs => assert!(b.expect(&what).speed >= FOREST, "{what}"),
            }
        }
    }

    #[test]
    fn walls_and_fences() {
        let wall = get(SPRINT, 513, 100, line()).unwrap();
        assert!(matches!(wall.passable, Passability::ClimbOver { .. }));
        let impassable = get(SPRINT, 515, 0, line()).unwrap();
        assert_eq!(impassable.passable, Passability::Blocked);
        assert!(impassable.dsq);
    }

    #[test]
    fn sub_numbers_and_club_codes() {
        let paved = get(SPRINT, 501, 201, area()).unwrap();
        assert_eq!(paved.ground, Ground::Paved);
        let play = get(SPRINT, 541, 0, point()).unwrap();
        assert_eq!(play.passable, Passability::Blocked);
        let pole = get(SPRINT, 544, 0, point()).unwrap();
        assert!(pole.width_m < 0.3);
    }

    #[test]
    fn unknown_codes_fall_back() {
        let x = get(ISOM, 599, 3, point()).unwrap();
        assert_eq!(x.passable, Passability::Blocked);
        assert!(get(ISOM, 599, 3, area()).is_none());
        assert!(get(ISOM, 0, 0, point()).is_none());
        assert!(get(ISOM, u32::MAX, u32::MAX, line()).is_none());
    }

    #[test]
    fn override_keys() {
        assert_eq!(
            "541.0".parse::<OverrideKey>().unwrap(),
            OverrideKey {
                major: 541,
                minor: Some(0)
            }
        );
        assert_eq!("541".parse::<OverrideKey>().unwrap().minor, None);
        assert!("abc".parse::<OverrideKey>().is_err());
        assert!("541.".parse::<OverrideKey>().is_err());
        assert_eq!(
            "501.201".parse::<OverrideKey>().unwrap().to_string(),
            "501.201"
        );
    }

    #[test]
    fn override_reads_from_toml() {
        let o: BTreeMap<String, SymbolOverride> = toml::from_str(
            r#"
            ["541.0"]
            passable = { climb_over = { speed = 0.4 } }
            ["544"]
            passable = "free"
            ground = "paved"
            "#,
        )
        .unwrap();
        assert_eq!(
            o["541.0"].passable,
            Some(Passability::ClimbOver { speed: 0.4 })
        );
        assert_eq!(o["544"].ground, Some(Ground::Paved));
        assert!(toml::from_str::<SymbolOverride>("sped = 1.0").is_err());
    }

    fn symbol(major: u32, minor: u32, kind: SymbolKind, hidden: bool) -> Symbol {
        Symbol {
            code: SymbolCode::new(major, minor),
            name: String::new(),
            hidden,
            kind,
        }
    }

    #[test]
    fn table_layers_overrides() {
        let map = Map {
            scale: 4000.0,
            symbols: vec![
                symbol(541, 0, point(), false),
                symbol(541, 2, line(), false),
                symbol(405, 0, area(), false),
                symbol(714, 1, line(), true),
                symbol(705, 1, point(), false),
                symbol(714, 2, line(), true),
            ],
            ..Map::default()
        };
        let overrides: BTreeMap<String, SymbolOverride> = toml::from_str(
            r#"
            ["541"]
            passable = { climb_over = { speed = 0.5 } }
            ["541.2"]
            width_m = 1.0
            ["405"]
            speed = 0.9
            ["705.1"]
            passable = "blocked"
            width_m = 2.0
            ["714.2"]
            ignore = false
            "#,
        )
        .unwrap();
        let t = BehaviourTable::new(&map, SPRINT, &overrides).unwrap();
        let b = |i| t.get(SymbolId(i)).copied();
        assert_eq!(
            b(0).unwrap().passable,
            Passability::ClimbOver { speed: 0.5 }
        );
        assert_eq!(b(0).unwrap().speed, 0.5);
        assert_eq!(
            b(1).unwrap().passable,
            Passability::ClimbOver { speed: 0.5 }
        );
        assert_eq!(b(1).unwrap().width_m, 1.0);
        assert_eq!(b(2).unwrap().speed, 0.9);
        // Hidden symbols do nothing unless named exactly.
        assert!(b(3).is_none());
        assert!(b(5).unwrap().dsq);
        // A club point on a course number gets a behaviour from scratch.
        assert_eq!(b(4).unwrap().passable, Passability::Blocked);
        assert_eq!(b(4).unwrap().width_m, 2.0);
        assert!(t.get(SymbolId(99)).is_none());
    }

    #[test]
    fn table_rejects_bad_keys() {
        let mut o = BTreeMap::new();
        o.insert("x41".to_string(), SymbolOverride::default());
        let err = BehaviourTable::new(&Map::default(), ISOM, &o).unwrap_err();
        assert_eq!(err, BehaviourError::BadKey("x41".into()));
    }

    #[test]
    fn overrides_are_clamped() {
        let o = SymbolOverride {
            speed: Some(-3.0),
            visibility: Some(f32::NAN),
            ..Default::default()
        };
        let b = o.apply(None).unwrap();
        assert_eq!(b.speed, 0.0);
        assert_eq!(b.visibility, 1.0);
        let ignore = SymbolOverride {
            ignore: Some(true),
            ..Default::default()
        };
        assert!(ignore.apply(Some(Behaviour::NEUTRAL)).is_none());
    }
}
