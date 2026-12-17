//! Ways through out-of-bounds olive green on sprint maps.
//!
//! Olive green (520) is drawn in OCAD colour priority like everything else.
//! Where the map draws a path, paved area or stairway *above* the olive, a
//! reader sees the path running through it, and that is the legal way
//! through: a flight of stairs crossing a garden bed, a footpath running
//! along a strip of olive. Where the olive is drawn above (a "lower" paved
//! area the mapper put under it on purpose), the olive wins and the ground
//! stays forbidden. So the rule is the map's own: **a walkable surface drawn
//! above the olive in colour priority is a passage**.
//!
//! Walkable surfaces are paved areas (501), paths and roads that have a body
//! (501 to 507 lines with a drawn width, not the thin step-or-edge lines
//! drawn along paved areas), and stairways (532). Walls, fences, buildings
//! and canopies drawn above the olive are not passages: they sit on the
//! edge of a bed, or inside a bed they don't make the ground walkable.
//!
//! [`BedPassages`] finds them. The raised-bed mesh and the game's DSQ areas
//! both cut them out, so what you see and what disqualifies you agree.

use contour_map::{Geometry, Map, MapStandard, Point, SymbolId, SymbolKind};

use crate::features::{Feature, Sizes};

/// Curves are flattened to within this many metres.
const FLATTEN_M: f64 = 0.1;
/// A path with no body is at least this wide when it is a passage, in
/// metres: a small path is a corridor you can use, not a hair.
const MIN_PATH_WIDTH_M: f64 = 1.0;
/// Narrowest stairway, and its width when the symbol doesn't say.
const MIN_STAIR_WIDTH_M: f64 = 0.8;
const DEFAULT_STAIR_WIDTH_M: f64 = 1.5;

/// One area to cut: rings filled even-odd, in ground metres.
pub type Cutter = Vec<Vec<Point>>;

/// For each raised-bed (olive) symbol, the surfaces drawn above it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BedPassages {
    beds: Vec<(SymbolId, Vec<Cutter>)>,
}

impl BedPassages {
    /// Finds the passages on a map. Only sprint maps have them.
    pub fn find(map: &Map, standard: MapStandard) -> Self {
        Self::find_with(map, standard, &Sizes::DEFAULT)
    }

    /// [`BedPassages::find`] with the given feature sizes.
    pub fn find_with(map: &Map, standard: MapStandard, sizes: &Sizes) -> Self {
        if standard != MapStandard::Issprom2019 {
            return Self::default();
        }
        let top = |id: SymbolId| map.symbol_colors(id).first().map(|c| c.0);
        // Which symbols are beds, and how high in colour priority.
        let beds: Vec<(SymbolId, u16)> = map
            .symbols
            .iter()
            .enumerate()
            .filter(|(_, s)| {
                !s.hidden
                    && matches!(
                        sizes.classify(standard, s.code, &s.kind),
                        Some(Feature::RaisedBed { .. })
                    )
            })
            .filter_map(|(i, _)| {
                let id = SymbolId(i as u32);
                top(id).map(|c| (id, c))
            })
            .collect();
        if beds.is_empty() {
            return Self::default();
        }
        // Every walkable surface on the map, with its colour.
        let k = map.metres_per_mm();
        let mut surfaces: Vec<(u16, Cutter)> = Vec::new();
        for obj in &map.objects {
            let sym = map.symbol(obj.symbol);
            let Geometry::Path(path) = &obj.geometry else {
                continue;
            };
            if sym.hidden {
                continue;
            }
            let Some(colour) = top(obj.symbol) else {
                continue;
            };
            let rings: Vec<Vec<Point>> = path
                .subpaths
                .iter()
                .map(|sp| sp.flatten(FLATTEN_M / k.max(1e-9)))
                .map(|r| r.into_iter().map(|p| p * k).collect())
                .collect();
            let major = sym.code.major;
            match &sym.kind {
                SymbolKind::Area(_) if major == 501 || major == 532 => {
                    let rings = rings
                        .into_iter()
                        .map(|mut r| {
                            if r.len() > 1 && r.first() == r.last() {
                                r.pop();
                            }
                            r
                        })
                        .filter(|r| r.len() >= 3)
                        .collect::<Vec<_>>();
                    if !rings.is_empty() {
                        surfaces.push((colour, rings));
                    }
                }
                SymbolKind::Line(ls) => {
                    let body = ls.double.map(|d| d.width * k).filter(|w| *w > 0.0);
                    let stroke = ls.main.map(|m| m.width * k).filter(|w| *w > 0.0);
                    let width = if major == 532
                        && sizes.classify(standard, sym.code, &sym.kind) == Some(Feature::Stairs)
                    {
                        Some(
                            body.or(stroke)
                                .map_or(DEFAULT_STAIR_WIDTH_M, |w| w.max(MIN_STAIR_WIDTH_M)),
                        )
                    } else if (501..=503).contains(&major) {
                        body
                    } else if (504..=507).contains(&major) {
                        body.or(stroke.map(|w| w.max(MIN_PATH_WIDTH_M)))
                    } else {
                        None
                    };
                    let Some(width) = width else { continue };
                    for line in &rings {
                        for cutter in strip(line, width / 2.0) {
                            surfaces.push((colour, cutter));
                        }
                    }
                }
                _ => {}
            }
        }
        let beds = beds
            .into_iter()
            .map(|(id, bed_colour)| {
                // A lower number is drawn on top.
                let above = surfaces
                    .iter()
                    .filter(|(c, _)| *c < bed_colour)
                    .map(|(_, rings)| rings.clone())
                    .collect();
                (id, above)
            })
            .collect();
        BedPassages { beds }
    }

    /// The surfaces drawn above bed symbol `bed`, to cut out of its areas.
    pub fn cutters(&self, bed: SymbolId) -> &[Cutter] {
        self.beds
            .iter()
            .find(|(id, _)| *id == bed)
            .map_or(&[][..], |(_, c)| c)
    }

    /// True when no bed has a passage.
    pub fn is_empty(&self) -> bool {
        self.beds.iter().all(|(_, c)| c.is_empty())
    }
}

/// A polyline thickened by `half` metres each side, as one rectangle per
/// straight piece with an octagon at each bend so the pieces join.
fn strip(line: &[Point], half: f64) -> Vec<Cutter> {
    let mut out = Vec::new();
    let points: Vec<Point> = line
        .iter()
        .copied()
        .filter(|p| p.x.is_finite() && p.y.is_finite())
        .collect();
    for (i, w) in points.windows(2).enumerate() {
        let (a, b) = (w[0], w[1]);
        let d = b - a;
        let len = d.length();
        if len < 1e-9 {
            continue;
        }
        let n = Point::new(-d.y, d.x) * (half / len);
        out.push(vec![vec![a + n, b + n, b - n, a - n]]);
        if i > 0 {
            out.push(vec![octagon(a, half)]);
        }
    }
    out
}

fn octagon(c: Point, r: f64) -> Vec<Point> {
    (0..8)
        .map(|i| {
            let t = i as f64 * std::f64::consts::TAU / 8.0;
            c + Point::new(t.cos(), t.sin()) * r
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use contour_map::color::{Cmyk, Color, ColorId};
    use contour_map::geometry::{Segment, SubPath};
    use contour_map::symbol::{AreaSymbol, DoubleLine, DoubleMode, LineSymbol};
    use contour_map::{MapObject, Path, Symbol, SymbolCode};

    fn path(points: &[(f64, f64)], closed: bool) -> Path {
        let mut sp = SubPath::new(Point::new(points[0].0, points[0].1));
        for &(x, y) in &points[1..] {
            sp.segments.push(Segment::Line(Point::new(x, y)));
        }
        sp.closed = closed;
        Path { subpaths: vec![sp] }
    }

    fn sym(major: u32, minor: u32, kind: SymbolKind) -> Symbol {
        Symbol {
            code: SymbolCode::new(major, minor),
            name: String::new(),
            hidden: false,
            kind,
        }
    }

    fn area(colour: u16) -> SymbolKind {
        SymbolKind::Area(AreaSymbol {
            fill: Some(ColorId(colour)),
            ..AreaSymbol::default()
        })
    }

    fn body_line(colour: u16, width_mm: f64) -> SymbolKind {
        SymbolKind::Line(Box::new(LineSymbol {
            double: Some(DoubleLine {
                mode: DoubleMode::Continuous,
                width: width_mm,
                fill: Some(ColorId(colour)),
                left: None,
                right: None,
                dash_length: 0.0,
                gap: 0.0,
            }),
            ..LineSymbol::default()
        }))
    }

    /// A 1:1000 map (1 mm is 1 m). Colour 0 is on top, 3 at the bottom.
    /// Symbol 0: olive bed (colour 2). 1: paved area above it (colour 1).
    /// 2: paved area below it (colour 3). 3: stairway, 2 m wide (colour 1).
    /// 4: footpath line (colour 1), 1.4 m wide. 5: edge line (thin).
    /// 6: passable wall.
    fn map() -> Map {
        let colour = |name: &str| Color {
            name: name.into(),
            cmyk: Cmyk::default(),
            opacity: 1.0,
        };
        let mut m = Map {
            scale: 1000.0,
            colors: ["top", "upper", "olive", "lower"].map(colour).to_vec(),
            symbols: vec![
                sym(520, 1, area(2)),
                sym(501, 1, area(1)),
                sym(501, 2, area(3)),
                sym(532, 4, body_line(1, 2.0)),
                sym(501, 10, body_line(1, 1.4)),
                sym(501, 100, SymbolKind::Line(Box::default())),
                sym(513, 100, SymbolKind::Line(Box::default())),
            ],
            objects: Vec::new(),
        };
        let mut add = |symbol: u32, geometry: Path| {
            m.objects.push(MapObject {
                symbol: SymbolId(symbol),
                geometry: Geometry::Path(geometry),
                angle: 0.0,
            });
        };
        add(
            0,
            path(&[(0.0, 0.0), (20.0, 0.0), (20.0, 20.0), (0.0, 20.0)], true),
        );
        add(
            1,
            path(&[(2.0, 2.0), (6.0, 2.0), (6.0, 6.0), (2.0, 6.0)], true),
        );
        add(
            2,
            path(&[(10.0, 2.0), (14.0, 2.0), (14.0, 6.0), (10.0, 6.0)], true),
        );
        add(3, path(&[(8.0, -5.0), (8.0, 25.0)], false));
        add(4, path(&[(15.0, 10.0), (19.0, 10.0), (19.0, 18.0)], false));
        add(5, path(&[(1.0, 15.0), (3.0, 15.0)], false));
        add(6, path(&[(1.0, 17.0), (3.0, 17.0)], false));
        m
    }

    #[test]
    fn surfaces_drawn_above_the_olive_are_passages() {
        let passages = BedPassages::find(&map(), MapStandard::Issprom2019);
        let cutters = passages.cutters(SymbolId(0));
        // The upper paved area, the stairway (1 piece) and the footpath
        // (2 pieces and a bend octagon).
        assert_eq!(cutters.len(), 1 + 1 + 3, "{cutters:?}");
        let covers = |p: Point| {
            cutters.iter().any(|c| {
                let ring = &c[0];
                let n = ring.len();
                let mut odd = false;
                for i in 0..n {
                    let (a, b) = (ring[i], ring[(i + 1) % n]);
                    if (a.y > p.y) != (b.y > p.y)
                        && p.x < a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x)
                    {
                        odd = !odd;
                    }
                }
                odd
            })
        };
        assert!(covers(Point::new(4.0, 4.0)), "upper paved area");
        assert!(covers(Point::new(8.8, 10.0)), "inside the 2 m stairway");
        assert!(!covers(Point::new(9.2, 10.0)), "beside the stairway");
        assert!(covers(Point::new(17.0, 10.3)), "footpath");
        assert!(covers(Point::new(19.3, 13.0)), "footpath after the bend");
        assert!(
            !covers(Point::new(12.0, 4.0)),
            "lower paved area: olive wins"
        );
        assert!(!covers(Point::new(2.0, 15.0)), "step or edge line");
        assert!(!covers(Point::new(2.0, 17.0)), "passable wall");
    }

    #[test]
    fn forest_maps_have_none() {
        assert!(BedPassages::find(&map(), MapStandard::Isom2017).is_empty());
        assert!(
            BedPassages::find(&map(), MapStandard::Issprom2019)
                .cutters(SymbolId(1))
                .is_empty(),
            "only beds have passages"
        );
    }
}
