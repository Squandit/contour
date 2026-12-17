//! Warnings when a control's description doesn't match the map: column D
//! says boulder, and there is no boulder anywhere near the circle.
//!
//! Only column D (the feature the control is on) is checked, and only for
//! features that are drawn with a symbol of their own. Landforms that the
//! contours show (spur, saddle, hill, re-entrant, knoll) and vegetation
//! areas can't be judged from symbols and have no rule. A rule lists the
//! map symbols that count as the feature, by major number, and they differ
//! between the two standards: the tables follow the IOF specifications of
//! ISOM 2017-2 and ISSprOM 2019-2 (see [`crate::standard`] for the lists
//! and sources, which a test checks every number here against), and the
//! IOF description numbers are Purple Pen's (see [`crate::describe`]).
//! Where a standard has no symbol
//! for a feature (a sprint map has no ruin) there is no rule for it, so
//! no warning.
//!
//! A feature counts as there when a symbol of the right kind is within
//! [`NEAR_MM`] of the control's centre: that is, inside its circle. Areas
//! count when the control is inside them or that close to their edge.

use crate::course::{ControlKind, Event};
use crate::describe::name_of;
use crate::geometry::{Point, Rect};
use crate::map::{Geometry, Map, MapStandard};
use crate::symbol::SymbolKind;

/// How close to the control's centre a symbol has to be, in paper mm: the
/// radius of the control circle.
pub const NEAR_MM: f64 = 3.0;

/// A rule: the map symbols (major numbers) that show a column D feature.
struct Rule {
    iof_ref: &'static str,
    /// ISOM 2017-2.
    isom: &'static [u32],
    /// ISSprOM 2019-2. Empty when the standard has nothing for it.
    sprint: &'static [u32],
}

const fn rule(iof_ref: &'static str, isom: &'static [u32], sprint: &'static [u32]) -> Rule {
    Rule {
        iof_ref,
        isom,
        sprint,
    }
}

const RULES: &[Rule] = &[
    rule("1.4", &[104], &[104]),                          // earth bank
    rule("1.6", &[105, 106], &[105]),                     // earth wall (sprint: small earth wall)
    rule("1.7", &[107], &[107]),                          // erosion gully
    rule("1.8", &[108], &[108]),                          // small erosion gully
    rule("1.13", &[111], &[111]),                         // small depression
    rule("1.14", &[112], &[112]),                         // pit
    rule("1.15", &[113, 114], &[113]),                    // broken ground
    rule("2.1", &[201, 202], &[201, 202]),                // cliff
    rule("2.2", &[204, 205, 206], &[204, 205, 206]),      // rock pillar
    rule("2.3", &[203], &[203]),                          // cave
    rule("2.4", &[204, 205, 206], &[204, 205, 206]),      // boulder
    rule("2.5", &[208, 209], &[208]),                     // boulder field
    rule("2.6", &[207], &[207]),                          // boulder cluster
    rule("2.7", &[210, 211, 212], &[210]),                // stony ground
    rule("2.8", &[214], &[214]),                          // bare rock
    rule("2.10", &[215], &[107]),                         // trench
    rule("3.1", &[301, 302], &[301, 302]),                // lake
    rule("3.2", &[301, 302, 303], &[301, 302, 303]),      // pond
    rule("3.3", &[303], &[303]),                          // water hole
    rule("3.4", &[304, 305], &[305]),                     // stream
    rule("3.5", &[305, 306], &[305, 306]),                // ditch
    rule("3.6", &[309], &[309]),                          // narrow marsh
    rule("3.7", &[307, 308, 310], &[307, 308, 310]),      // marsh
    rule("3.9", &[311], &[311]),                          // well
    rule("3.10", &[312], &[312]),                         // spring
    rule("3.11", &[311], &[311]),                         // water tank
    rule("4.7", &[416], &[416]),                          // vegetation boundary
    rule("4.9", &[417, 418], &[417, 418]),                // distinctive tree or prominent bush
    rule("5.1", &[502, 503], &[501]),                     // road
    rule("5.2", &[504, 505, 506, 507], &[505, 506, 507]), // path
    rule("5.3", &[508], &[508]),                          // ride
    rule("5.4", &[512], &[512]),                          // bridge
    rule("5.5", &[510, 511], &[510, 511]),                // power line
    rule("5.6", &[511], &[511]),                          // power line pylon
    rule("5.7", &[512], &[512]),                          // tunnel
    rule("5.8", &[513, 514, 515], &[513, 515]),           // stone wall
    rule("5.9", &[516, 517, 518], &[516, 518]),           // fence
    rule("5.10", &[519], &[519]),                         // crossing point
    rule("5.11", &[521], &[521]),                         // building
    rule("5.12", &[501], &[501]),                         // paved area
    rule("5.13", &[523, 514], &[]),                       // ruin, or its ruined walls
    rule("5.15", &[524, 525], &[524, 525]),               // tower
    rule("5.16", &[525], &[525]),                         // shooting platform
    rule("5.17", &[526], &[526]),                         // boundary stone, cairn
    rule("5.18", &[527], &[527]),                         // fodder rack
    rule("5.20", &[526, 530, 531], &[526, 530, 531]),     // monument or statue
    rule("5.24", &[532], &[532]),                         // stairway
    rule("5.25", &[520], &[520]),                         // flower bed, out of bounds area
    rule("5.26", &[509], &[509]),                         // railway
];

fn symbols_for(standard: MapStandard, iof_ref: &str) -> Option<&'static [u32]> {
    let rule = RULES.iter().find(|r| r.iof_ref == iof_ref)?;
    let majors = match standard {
        MapStandard::Isom2017 => rule.isom,
        MapStandard::Issprom2019 => rule.sprint,
    };
    (!majors.is_empty()).then_some(majors)
}

/// How a warning came about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WarningKind {
    /// The map has such symbols, but none close to the control.
    NothingNear,
    /// The map has no such symbol anywhere. If the map's symbol numbers
    /// aren't those of its standard, this is the likely reason.
    NotOnMap,
}

/// One description that doesn't match the map.
#[derive(Clone, Debug, PartialEq)]
pub struct Warning {
    /// Index into [`Event::controls`].
    pub control: usize,
    pub kind: WarningKind,
    /// The column D ref that was checked.
    pub iof_ref: String,
    /// One line for a list.
    pub summary: String,
    /// The whole sentence.
    pub message: String,
}

/// Where the symbols that matter for the rules are on a map, found once so
/// that checking a control doesn't go through every object.
#[derive(Clone, Debug, Default)]
pub struct FeatureIndex {
    entries: Vec<Entry>,
}

#[derive(Clone, Debug)]
struct Entry {
    major: u32,
    bounds: Rect,
    object: usize,
}

impl FeatureIndex {
    pub fn new(map: &Map, standard: MapStandard) -> Self {
        let wanted: Vec<u32> = RULES
            .iter()
            .flat_map(|r| match standard {
                MapStandard::Isom2017 => r.isom,
                MapStandard::Issprom2019 => r.sprint,
            })
            .copied()
            .collect();
        let mut entries = Vec::new();
        for (object, obj) in map.objects.iter().enumerate() {
            let sym = map.symbol(obj.symbol);
            if sym.hidden || !wanted.contains(&sym.code.major) {
                continue;
            }
            let bounds = match &obj.geometry {
                Geometry::Point(p) => {
                    let mut r = Rect::empty();
                    r.include(*p);
                    r
                }
                Geometry::Path(path) => path.bounds(),
                Geometry::Text { .. } => continue,
            };
            if !bounds.is_empty() {
                entries.push(Entry {
                    major: sym.code.major,
                    bounds,
                    object,
                });
            }
        }
        FeatureIndex { entries }
    }

    fn any(&self, majors: &[u32]) -> bool {
        self.entries.iter().any(|e| majors.contains(&e.major))
    }

    /// True when an object of one of the symbols is within `near` mm of `p`.
    fn near(&self, map: &Map, majors: &[u32], p: Point, near: f64) -> bool {
        self.entries
            .iter()
            .filter(|e| majors.contains(&e.major))
            .filter(|e| e.bounds.grown(near).contains(p))
            .any(|e| distance_to_object(map, e.object, p) <= near)
    }
}

/// Distance from `p` to a map object: to a point symbol, along a line, or
/// to an area (nothing if `p` is inside it).
fn distance_to_object(map: &Map, object: usize, p: Point) -> f64 {
    let obj = &map.objects[object];
    match &obj.geometry {
        Geometry::Point(q) => p.distance(*q),
        Geometry::Path(path) => {
            let is_area = matches!(map.symbol(obj.symbol).kind, SymbolKind::Area(_));
            let rings: Vec<Vec<Point>> = path.subpaths.iter().map(|s| s.flatten(0.05)).collect();
            if is_area && inside_even_odd(&rings, p) {
                return 0.0;
            }
            rings
                .iter()
                .flat_map(|r| r.windows(2))
                .map(|w| segment_distance(p, w[0], w[1]))
                .fold(f64::INFINITY, f64::min)
        }
        Geometry::Text { anchor, .. } => p.distance(*anchor),
    }
}

fn segment_distance(p: Point, a: Point, b: Point) -> f64 {
    let ab = b - a;
    let len2 = ab.x * ab.x + ab.y * ab.y;
    if len2 <= f64::EPSILON {
        return p.distance(a);
    }
    let t = (((p - a).x * ab.x + (p - a).y * ab.y) / len2).clamp(0.0, 1.0);
    p.distance(a + ab * t)
}

/// True when `p` is inside the rings, the first being the outline and any
/// others holes (the even-odd rule does both).
fn inside_even_odd(rings: &[Vec<Point>], p: Point) -> bool {
    let mut inside = false;
    for ring in rings {
        let n = ring.len();
        if n < 3 {
            continue;
        }
        let mut j = n - 1;
        for i in 0..n {
            let (a, b) = (ring[i], ring[j]);
            if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
                inside = !inside;
            }
            j = i;
        }
    }
    inside
}

fn list_numbers(majors: &[u32]) -> String {
    majors
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

/// What the controls of an event say that the map doesn't bear out.
/// `controls` limits the check to those controls (indices into
/// [`Event::controls`]); `None` checks them all. Only normal controls
/// with a column D symbol are looked at.
pub fn description_warnings(
    map: &Map,
    index: &FeatureIndex,
    event: &Event,
    standard: MapStandard,
    controls: Option<&[usize]>,
) -> Vec<Warning> {
    let all: Vec<usize>;
    let which: &[usize] = match controls {
        Some(c) => c,
        None => {
            all = (0..event.controls.len()).collect();
            &all
        }
    };
    let metres = map.metres_per_mm() * NEAR_MM;
    let mut out = Vec::new();
    for &i in which {
        let Some(control) = event.controls.get(i) else {
            continue;
        };
        if !matches!(control.kind, ControlKind::Normal | ControlKind::MapExchange) {
            continue;
        }
        let Some(iof_ref) = event.description_box(i, "D") else {
            continue;
        };
        let Some(majors) = symbols_for(standard, iof_ref) else {
            continue;
        };
        if index.near(map, majors, control.position, NEAR_MM) {
            continue;
        }
        let name = name_of("D", iof_ref).unwrap_or(iof_ref).to_lowercase();
        let who = match &control.code {
            Some(code) => format!("Control {code}"),
            None => "A control".to_string(),
        };
        let (kind, summary, message) = if index.any(majors) {
            (
                WarningKind::NothingNear,
                format!("{who}: no {name} within {metres:.0} m"),
                format!(
                    "{who}: D says {name} ({iof_ref}), but no {name} (map symbol {}) is within \
                     {NEAR_MM:.0} mm ({metres:.0} m) of it.",
                    list_numbers(majors)
                ),
            )
        } else {
            (
                WarningKind::NotOnMap,
                format!("{who}: the map has no {name} symbol"),
                format!(
                    "{who}: D says {name} ({iof_ref}), but the map has no symbol for it \
                     (symbol {}) anywhere.",
                    list_numbers(majors)
                ),
            )
        };
        out.push(Warning {
            control: i,
            kind,
            iof_ref: iof_ref.to_string(),
            summary,
            message,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::{Path, Segment, SubPath};
    use crate::map::MapObject;
    use crate::symbol::{AreaSymbol, PointSymbol, Symbol, SymbolCode, SymbolId};

    fn p(x: f64, y: f64) -> Point {
        Point::new(x, y)
    }

    fn symbol(major: u32, kind: SymbolKind) -> Symbol {
        Symbol {
            code: SymbolCode::new(major, 0),
            name: major.to_string(),
            hidden: false,
            kind,
        }
    }

    fn ring(points: &[Point]) -> Path {
        let mut sp = SubPath::new(points[0]);
        for q in &points[1..] {
            sp.segments.push(Segment::Line(*q));
        }
        sp.closed = true;
        Path { subpaths: vec![sp] }
    }

    fn line(points: &[Point]) -> Path {
        let mut sp = SubPath::new(points[0]);
        for q in &points[1..] {
            sp.segments.push(Segment::Line(*q));
        }
        Path { subpaths: vec![sp] }
    }

    /// A map at 1:10000 with a boulder at (10, 10), a lake from (50, 50)
    /// to (80, 80) and a fence along y = 100.
    fn map() -> Map {
        let mut m = Map {
            scale: 10000.0,
            ..Map::default()
        };
        m.symbols = vec![
            symbol(204, SymbolKind::Point(PointSymbol::default())),
            symbol(301, SymbolKind::Area(AreaSymbol::default())),
            symbol(516, SymbolKind::Line(Box::default())),
            symbol(203, SymbolKind::Point(PointSymbol::default())),
        ];
        m.objects = vec![
            MapObject {
                symbol: SymbolId(0),
                geometry: Geometry::Point(p(10.0, 10.0)),
                angle: 0.0,
            },
            MapObject {
                symbol: SymbolId(1),
                geometry: Geometry::Path(ring(&[
                    p(50.0, 50.0),
                    p(80.0, 50.0),
                    p(80.0, 80.0),
                    p(50.0, 80.0),
                ])),
                angle: 0.0,
            },
            MapObject {
                symbol: SymbolId(2),
                geometry: Geometry::Path(line(&[p(0.0, 100.0), p(100.0, 100.0)])),
                angle: 0.0,
            },
        ];
        m
    }

    /// Controls at the given places, each with column D as given.
    fn event(controls: &[(Point, &str)]) -> Event {
        let mut ev = Event::default();
        for (at, d) in controls {
            let c = ev.add_control(ControlKind::Normal, *at);
            ev.set_description_box(c, "D", Some(d)).unwrap();
        }
        ev
    }

    fn check(ev: &Event, standard: MapStandard) -> Vec<Warning> {
        let m = map();
        let index = FeatureIndex::new(&m, standard);
        description_warnings(&m, &index, ev, standard, None)
    }

    #[test]
    fn a_boulder_beside_the_control_is_fine_and_a_far_one_is_not() {
        let ev = event(&[
            (p(11.0, 10.5), "2.4"), // 1.1 mm from the boulder
            (p(30.0, 10.0), "2.4"), // 20 mm away
        ]);
        let w = check(&ev, MapStandard::Isom2017);
        assert_eq!(w.len(), 1);
        assert_eq!(w[0].control, 1);
        assert_eq!(w[0].kind, WarningKind::NothingNear);
        // In words, with the code, the symbol numbers and the distance.
        assert!(
            w[0].message.contains("D says boulder (2.4)"),
            "{}",
            w[0].message
        );
        assert!(w[0].message.contains("204, 205, 206"), "{}", w[0].message);
        assert!(w[0].message.contains("3 mm (30 m)"), "{}", w[0].message);
        assert!(w[0].message.starts_with("Control 32"), "{}", w[0].message);
        assert_eq!(w[0].summary, "Control 32: no boulder within 30 m");
    }

    #[test]
    fn an_area_counts_from_inside_and_at_its_edge() {
        let ev = event(&[
            (p(65.0, 65.0), "3.1"), // in the middle of the lake
            (p(82.0, 65.0), "3.1"), // 2 mm off its shore
            (p(90.0, 65.0), "3.1"), // 10 mm off
        ]);
        let w = check(&ev, MapStandard::Isom2017);
        assert_eq!(w.iter().map(|w| w.control).collect::<Vec<_>>(), [2]);
    }

    #[test]
    fn a_line_counts_along_its_length() {
        let ev = event(&[
            (p(40.0, 101.0), "5.9"),
            (p(40.0, 110.0), "5.9"),
            (p(150.0, 100.0), "5.9"), // off the end
        ]);
        let w = check(&ev, MapStandard::Isom2017);
        assert_eq!(w.iter().map(|w| w.control).collect::<Vec<_>>(), [1, 2]);
    }

    #[test]
    fn a_symbol_the_map_does_not_have_at_all_is_said_so() {
        // The map has a cave symbol (203) but no object of it, and no pit.
        let ev = event(&[(p(10.0, 10.0), "1.14"), (p(10.0, 10.0), "2.3")]);
        let w = check(&ev, MapStandard::Isom2017);
        assert_eq!(w.len(), 2);
        assert!(w.iter().all(|w| w.kind == WarningKind::NotOnMap));
        assert!(
            w[0].message.contains("no symbol for it"),
            "{}",
            w[0].message
        );
        assert_eq!(w[0].summary, "Control 31: the map has no pit symbol");
    }

    #[test]
    fn what_cannot_be_judged_from_symbols_is_left_alone() {
        // A spur is shown by contours; a special item can be anything; an
        // unknown ref has no rule; a sprint map has no ruin.
        let ev = event(&[
            (p(1000.0, 0.0), "1.2"),
            (p(1000.0, 0.0), "6.1"),
            (p(1000.0, 0.0), "9.9"),
        ]);
        assert!(check(&ev, MapStandard::Isom2017).is_empty());
        let ruin = event(&[(p(1000.0, 0.0), "5.13")]);
        assert!(check(&ruin, MapStandard::Issprom2019).is_empty());
        assert_eq!(check(&ruin, MapStandard::Isom2017).len(), 1);
    }

    #[test]
    fn only_normal_controls_with_a_feature_are_checked() {
        let mut ev = Event::default();
        let s = ev.add_control(ControlKind::Start, p(500.0, 0.0));
        ev.set_description_box(s, "D", Some("2.4")).unwrap();
        let f = ev.add_control(ControlKind::Finish, p(500.0, 0.0));
        let _ = f;
        let bare = ev.add_control(ControlKind::Normal, p(500.0, 0.0));
        let _ = bare;
        assert!(check(&ev, MapStandard::Isom2017).is_empty());
    }

    #[test]
    fn a_list_of_controls_limits_the_check() {
        let ev = event(&[(p(500.0, 0.0), "2.4"), (p(600.0, 0.0), "2.4")]);
        let m = map();
        let index = FeatureIndex::new(&m, MapStandard::Isom2017);
        let w = description_warnings(&m, &index, &ev, MapStandard::Isom2017, Some(&[1]));
        assert_eq!(w.len(), 1);
        assert_eq!(w[0].control, 1);
        // An index that is not there is skipped.
        let none = description_warnings(&m, &index, &ev, MapStandard::Isom2017, Some(&[9]));
        assert!(none.is_empty());
    }

    #[test]
    fn the_two_standards_have_their_own_numbers() {
        // Trench: 215 in ISOM, 107 (erosion gully or trench) in a sprint map.
        assert_eq!(symbols_for(MapStandard::Isom2017, "2.10"), Some(&[215][..]));
        assert_eq!(
            symbols_for(MapStandard::Issprom2019, "2.10"),
            Some(&[107][..])
        );
        assert_eq!(
            symbols_for(MapStandard::Issprom2019, "5.1"),
            Some(&[501][..])
        );
        assert_eq!(
            symbols_for(MapStandard::Isom2017, "5.1"),
            Some(&[502, 503][..])
        );
    }

    /// Every number a rule uses is a symbol its standard really has, and
    /// means what the rule says. The names are those of the official lists.
    #[test]
    fn rule_numbers_are_the_standards_numbers() {
        use crate::standard::official_name;
        for r in RULES {
            for (standard, majors) in [
                (MapStandard::Isom2017, r.isom),
                (MapStandard::Issprom2019, r.sprint),
            ] {
                for &m in majors {
                    assert!(
                        official_name(standard, m).is_some(),
                        "rule {} uses {m}, which {standard:?} doesn't have",
                        r.iof_ref
                    );
                }
            }
        }
        // (standard, number, official name) for the numbers whose meaning
        // the rules lean on, including the ones that changed since ISOM 2000.
        let isom = MapStandard::Isom2017;
        let sprint = MapStandard::Issprom2019;
        let table: &[(MapStandard, u32, &str)] = &[
            (isom, 104, "Earth bank"),
            (isom, 105, "Earth wall"),
            (isom, 106, "Ruined earth wall"),
            (isom, 107, "Erosion gully"),
            (isom, 108, "Small erosion gully"),
            (isom, 111, "Small depression"),
            (isom, 112, "Pit"),
            (isom, 113, "Broken ground"),
            (isom, 114, "Very broken ground"),
            (isom, 203, "Rocky pit or cave"),
            (isom, 208, "Boulder field"),
            (isom, 209, "Dense boulder field"),
            (isom, 215, "Trench"),
            (isom, 304, "Crossable watercourse"),
            (isom, 509, "Railway"),
            (isom, 523, "Ruin"),
            (isom, 526, "Cairn"),
            (isom, 530, "Prominent man-made feature - ring"),
            (isom, 531, "Prominent man-made feature - x"),
            (isom, 532, "Stairway"),
            (sprint, 105, "Small earth wall"),
            (sprint, 107, "Erosion gully or trench"),
            (sprint, 111, "Small depression"),
            (sprint, 112, "Pit or hole"),
            (sprint, 113, "Broken ground"),
            (sprint, 203, "Rocky pit or cave"),
            (sprint, 305, "Small crossable watercourse"),
            (sprint, 501, "Paved area"),
            (sprint, 509, "Railway"),
            (sprint, 530, "Prominent man-made feature - ring"),
            (sprint, 531, "Prominent man-made feature - x"),
            (sprint, 532, "Stairway"),
        ];
        for &(standard, m, name) in table {
            assert_eq!(official_name(standard, m), Some(name), "{standard:?} {m}");
        }
    }

    #[test]
    fn every_rule_is_for_a_column_d_symbol_listed_once() {
        for r in RULES {
            assert!(
                crate::describe::find("D", r.iof_ref).is_some(),
                "{} is not a column D symbol",
                r.iof_ref
            );
            assert_eq!(RULES.iter().filter(|x| x.iof_ref == r.iof_ref).count(), 1);
            assert!(!r.isom.is_empty());
        }
    }

    #[test]
    fn a_hole_in_an_area_is_not_inside_it() {
        let outer = ring(&[p(0.0, 0.0), p(20.0, 0.0), p(20.0, 20.0), p(0.0, 20.0)]);
        let hole = ring(&[p(8.0, 8.0), p(12.0, 8.0), p(12.0, 12.0), p(8.0, 12.0)]);
        let rings = vec![
            outer.subpaths[0].flatten(0.1),
            hole.subpaths[0].flatten(0.1),
        ];
        assert!(inside_even_odd(&rings, p(2.0, 2.0)));
        assert!(!inside_even_odd(&rings, p(10.0, 10.0)));
        assert!(!inside_even_odd(&rings, p(30.0, 10.0)));
    }

    #[test]
    fn hidden_symbols_and_text_are_not_features() {
        let mut m = map();
        m.symbols[0].hidden = true;
        let index = FeatureIndex::new(&m, MapStandard::Isom2017);
        let ev = event(&[(p(10.0, 10.0), "2.4")]);
        let w = description_warnings(&m, &index, &ev, MapStandard::Isom2017, None);
        assert_eq!(w.len(), 1, "the hidden boulder doesn't count");
    }
}
