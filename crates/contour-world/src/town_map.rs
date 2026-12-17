//! What the town beyond a sprint map's edge takes from the map itself: which
//! way its buildings and streets run near the edge, and where its roads and
//! paths leave the edge.
//!
//! Both are read from the symbols (ISSprOM 2019-2 numbers): buildings (521),
//! paved areas (501), and the paved footpath and street lines (501.10 to
//! 501.13 and 501.30 to 501.33) and unpaved paths (505 to 507). Sub-numbers
//! are club symbols, so only the major number and, for the line widths, the
//! owner's own 501.xx numbers are looked at.

use std::f64::consts::FRAC_PI_4;

use contour_map::{Geometry, Map, Point, Rect, SymbolKind};

/// Samples along an edge when looking for where a paved area meets it.
const EDGE_STEP_M: f64 = 0.5;
/// A line that ends this close to the edge counts as leaving it.
const EDGE_TOLERANCE_M: f64 = 2.5;
/// Paved areas wider than this where they meet the edge are plazas or car
/// parks, not streets.
const MAX_EXIT_M: f64 = 30.0;
/// At least this wide at the edge to be a road rather than a path.
const ROAD_MIN_M: f64 = 5.5;
const MAX_EXITS: usize = 24;
/// Buildings and streets within this far of the edge count full when
/// finding the dominant direction; further in they count a third.
const NEAR_EDGE_M: f64 = 120.0;

/// A road or path that leaves the edge of the map.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Exit {
    /// Where it meets the edge, on the edge.
    pub at: Point,
    /// Unit vector pointing out of the map.
    pub out: Point,
    /// Width in metres.
    pub width: f64,
    /// A street with a pavement either side, rather than a footpath.
    pub road: bool,
}

/// What the town takes from the map.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MapLayout {
    /// The direction the town's streets run, in radians counter-clockwise
    /// from east, between -45 and 45 degrees (streets run this way and at
    /// right angles to it).
    pub angle: f64,
    /// How firmly the map's own lines agree on `angle`, 0 to 1.
    pub agreement: f64,
    pub exits: Vec<Exit>,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Building,
    Paved,
    /// A line, with its width in metres and whether it is a street.
    Line(f64, bool),
}

fn kind_of(map: &Map, symbol: contour_map::SymbolId) -> Option<Kind> {
    let sym = map.symbols.get(symbol.0 as usize)?;
    if sym.hidden {
        return None;
    }
    let (major, minor) = (sym.code.major, sym.code.minor);
    match (&sym.kind, major) {
        (SymbolKind::Area(_), 521) => Some(Kind::Building),
        (SymbolKind::Area(_), 501) => Some(Kind::Paved),
        (SymbolKind::Line(_), 501) => match minor {
            10 => Some(Kind::Line(1.4, false)),
            11 => Some(Kind::Line(2.0, false)),
            12 => Some(Kind::Line(3.0, false)),
            13 => Some(Kind::Line(4.0, false)),
            30 => Some(Kind::Line(2.0, true)),
            31 => Some(Kind::Line(4.0, true)),
            32 => Some(Kind::Line(6.0, true)),
            33 => Some(Kind::Line(8.0, true)),
            _ => None,
        },
        (SymbolKind::Line(_), 505..=507) => Some(Kind::Line(2.5, false)),
        _ => None,
    }
}

/// Distance from a point inside `r` to its nearest side.
fn edge_distance(r: &Rect, p: Point) -> f64 {
    (p.x - r.min.x)
        .min(r.max.x - p.x)
        .min(p.y - r.min.y)
        .min(r.max.y - p.y)
}

/// Whether `p` is inside the outline made of `rings` (even-odd, so holes
/// count).
fn inside(rings: &[Vec<Point>], p: Point) -> bool {
    let mut crossings = 0;
    for ring in rings {
        for w in ring.windows(2) {
            let (a, b) = (w[0], w[1]);
            if (a.y > p.y) != (b.y > p.y) {
                let x = a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x);
                if x > p.x {
                    crossings += 1;
                }
            }
        }
    }
    crossings % 2 == 1
}

/// One side of the edge: where it is, which way is out, and its extent.
struct Side {
    /// The coordinate the side sits at (`x` for west and east, `y` for
    /// south and north).
    at: f64,
    /// Whether the side runs along x (south and north) or y.
    along_x: bool,
    out: Point,
    lo: f64,
    hi: f64,
}

impl Side {
    fn all(g: &Rect) -> [Side; 4] {
        [
            Side {
                at: g.min.y,
                along_x: true,
                out: Point::new(0.0, -1.0),
                lo: g.min.x,
                hi: g.max.x,
            },
            Side {
                at: g.max.y,
                along_x: true,
                out: Point::new(0.0, 1.0),
                lo: g.min.x,
                hi: g.max.x,
            },
            Side {
                at: g.min.x,
                along_x: false,
                out: Point::new(-1.0, 0.0),
                lo: g.min.y,
                hi: g.max.y,
            },
            Side {
                at: g.max.x,
                along_x: false,
                out: Point::new(1.0, 0.0),
                lo: g.min.y,
                hi: g.max.y,
            },
        ]
    }

    /// The point `t` along the side, `inset` metres in from it.
    fn point(&self, t: f64, inset: f64) -> Point {
        let across = self.at - self.out.x * inset - self.out.y * inset;
        if self.along_x {
            Point::new(t, across)
        } else {
            Point::new(across, t)
        }
    }

    /// Coordinate of a point along the side, and its distance outside it
    /// (negative inside).
    fn split(&self, p: Point) -> (f64, f64) {
        if self.along_x {
            (p.x, (p.y - self.at) * (self.out.y))
        } else {
            (p.y, (p.x - self.at) * (self.out.x))
        }
    }

    fn exit(&self, t: f64, width: f64, road: bool) -> Exit {
        Exit {
            at: self.point(t, 0.0),
            out: self.out,
            width,
            road,
        }
    }
}

/// Reads the dominant direction and the exits from a map. `ground` is the
/// rectangle the height grid covers, in ground metres.
pub fn read_layout(map: &Map, ground: Rect) -> MapLayout {
    let k = map.metres_per_mm();
    if !k.is_finite() || k <= 0.0 || ground.is_empty() {
        return MapLayout::default();
    }
    let tolerance_mm = 0.15 / k;
    let sides = Side::all(&ground);
    // Weighted sums of cos 4a and sin 4a for the direction of every
    // segment, so lines at right angles agree and a is only known mod 90.
    let (mut c, mut s, mut total) = (0.0, 0.0, 0.0);
    let mut exits: Vec<(usize, Exit)> = Vec::new();

    for obj in &map.objects {
        let Some(kind) = kind_of(map, obj.symbol) else {
            continue;
        };
        let Geometry::Path(path) = &obj.geometry else {
            continue;
        };
        let rings: Vec<Vec<Point>> = path
            .subpaths
            .iter()
            .map(|sp| {
                sp.flatten(tolerance_mm)
                    .into_iter()
                    .map(|p| p * k)
                    .collect()
            })
            .collect();
        let kind_weight = match kind {
            Kind::Building => 1.0,
            Kind::Paved => 0.7,
            Kind::Line(..) => 0.5,
        };
        for ring in &rings {
            for w in ring.windows(2) {
                let d = w[1] - w[0];
                let len = d.length();
                if len < 2.0 {
                    continue;
                }
                let mid = w[0].lerp(w[1], 0.5);
                let near = if ground.contains(mid) && edge_distance(&ground, mid) > NEAR_EDGE_M {
                    0.33
                } else {
                    1.0
                };
                let weight = len * kind_weight * near;
                let a = d.y.atan2(d.x);
                c += weight * (4.0 * a).cos();
                s += weight * (4.0 * a).sin();
                total += weight;
            }
        }

        match kind {
            Kind::Building => {}
            Kind::Paved => {
                let mut bounds = Rect::empty();
                for ring in &rings {
                    for p in ring {
                        bounds.include(*p);
                    }
                }
                for (si, side) in sides.iter().enumerate() {
                    // Not near this side at all.
                    let (lo, hi) = if side.along_x {
                        (bounds.min.y, bounds.max.y)
                    } else {
                        (bounds.min.x, bounds.max.x)
                    };
                    if lo > side.at + 1.0 || hi < side.at - 1.0 {
                        continue;
                    }
                    let n = ((side.hi - side.lo) / EDGE_STEP_M).ceil() as usize;
                    let mut run: Option<f64> = None;
                    for i in 0..=n + 1 {
                        let t = side.lo + i as f64 * EDGE_STEP_M;
                        let on = i <= n && inside(&rings, side.point(t, 1.0));
                        match (on, run) {
                            (true, None) => run = Some(t),
                            (false, Some(start)) => {
                                run = None;
                                let end = t - EDGE_STEP_M;
                                let width = end - start + EDGE_STEP_M;
                                if (2.5..=MAX_EXIT_M).contains(&width) {
                                    exits.push((
                                        si,
                                        side.exit(
                                            (start + end) / 2.0,
                                            width.clamp(3.0, 14.0),
                                            width >= ROAD_MIN_M,
                                        ),
                                    ));
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
            Kind::Line(width, street) => {
                for ring in &rings {
                    for (si, side) in sides.iter().enumerate() {
                        let mut found = |t: f64| {
                            if (side.lo..=side.hi).contains(&t) {
                                exits.push((si, side.exit(t, width.max(2.0), street)));
                            }
                        };
                        for w in ring.windows(2) {
                            let (ta, oa) = side.split(w[0]);
                            let (tb, ob) = side.split(w[1]);
                            if (oa < 0.0) != (ob < 0.0) && oa != ob {
                                found(ta + (tb - ta) * (-oa / (ob - oa)));
                            }
                        }
                        // A line that stops just short of the edge.
                        for end in [ring.first(), ring.last()].into_iter().flatten() {
                            let (t, o) = side.split(*end);
                            if (-EDGE_TOLERANCE_M..0.0).contains(&o) {
                                found(t);
                            }
                        }
                    }
                }
            }
        }
    }

    // Two exits on one side within a few metres are one.
    exits.sort_by(|a, b| {
        let key = |e: &(usize, Exit)| {
            let t = if e.1.out.x == 0.0 { e.1.at.x } else { e.1.at.y };
            (e.0, t)
        };
        let (ka, kb) = (key(a), key(b));
        ka.0.cmp(&kb.0).then(ka.1.total_cmp(&kb.1))
    });
    let mut merged: Vec<(usize, Exit)> = Vec::new();
    for (si, e) in exits {
        match merged.last_mut() {
            Some((sj, prev)) if *sj == si && prev.at.distance(e.at) < 6.0 => {
                if e.width > prev.width {
                    *prev = e;
                }
                prev.road |= e.road;
            }
            _ => merged.push((si, e)),
        }
    }
    merged.truncate(MAX_EXITS);

    let (angle, agreement) = if total > 1e-6 {
        (s.atan2(c) / 4.0, c.hypot(s) / total)
    } else {
        (0.0, 0.0)
    };
    // A map that is square to the page keeps its streets square to it.
    let angle = if angle.abs() < 3.0f64.to_radians() {
        0.0
    } else {
        angle.clamp(-FRAC_PI_4, FRAC_PI_4)
    };
    MapLayout {
        angle,
        agreement,
        exits: merged.into_iter().map(|(_, e)| e).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use contour_map::symbol::AreaSymbol;
    use contour_map::{MapObject, Path, Segment, SubPath, Symbol, SymbolCode, SymbolId};

    fn symbol(major: u32, minor: u32, kind: SymbolKind) -> Symbol {
        Symbol {
            code: SymbolCode::new(major, minor),
            name: String::new(),
            hidden: false,
            kind,
        }
    }

    /// A map at 1:1000, so one paper mm is one metre, with an area symbol
    /// 521 (buildings) and 501 (paved) and a footpath line 501.11.
    fn blank_map() -> Map {
        Map {
            scale: 1000.0,
            symbols: vec![
                symbol(521, 0, SymbolKind::Area(AreaSymbol::default())),
                symbol(501, 0, SymbolKind::Area(AreaSymbol::default())),
                symbol(501, 11, SymbolKind::Line(Box::default())),
            ],
            ..Map::default()
        }
    }

    fn polygon(points: &[(f64, f64)]) -> Geometry {
        let mut sp = SubPath::new(Point::new(points[0].0, points[0].1));
        for &(x, y) in &points[1..] {
            sp.segments.push(Segment::Line(Point::new(x, y)));
        }
        sp.closed = true;
        Geometry::Path(Path { subpaths: vec![sp] })
    }

    fn polyline(points: &[(f64, f64)]) -> Geometry {
        let Geometry::Path(mut p) = polygon(points) else {
            unreachable!()
        };
        p.subpaths[0].closed = false;
        Geometry::Path(p)
    }

    fn object(symbol: u32, geometry: Geometry) -> MapObject {
        MapObject {
            symbol: SymbolId(symbol),
            geometry,
            angle: 0.0,
        }
    }

    fn ground() -> Rect {
        Rect {
            min: Point::new(0.0, 0.0),
            max: Point::new(200.0, 150.0),
        }
    }

    #[test]
    fn buildings_turned_twenty_degrees_turn_the_streets() {
        let mut map = blank_map();
        let a = 20.0f64.to_radians();
        for i in 0..6 {
            let c = Point::new(40.0 + 25.0 * f64::from(i), 60.0);
            let corner = |x: f64, y: f64| {
                let p = Point::new(x, y).rotated(a) + c;
                (p.x, p.y)
            };
            map.objects.push(object(
                0,
                polygon(&[
                    corner(-8.0, -5.0),
                    corner(8.0, -5.0),
                    corner(8.0, 5.0),
                    corner(-8.0, 5.0),
                ]),
            ));
        }
        let layout = read_layout(&map, ground());
        assert!(
            (layout.angle - a).abs() < 0.02,
            "{} against {a}",
            layout.angle
        );
        assert!(layout.agreement > 0.9);
    }

    #[test]
    fn square_buildings_leave_the_streets_square() {
        let mut map = blank_map();
        map.objects.push(object(
            0,
            polygon(&[(30.0, 30.0), (60.0, 30.0), (60.0, 50.0), (30.0, 50.0)]),
        ));
        // A slightly wobbly building does not tilt the whole town.
        let a = 1.5f64.to_radians();
        let p = |x: f64, y: f64| {
            let q = Point::new(x, y).rotated(a);
            (q.x + 100.0, q.y + 40.0)
        };
        map.objects.push(object(
            0,
            polygon(&[p(0.0, 0.0), p(20.0, 0.0), p(20.0, 10.0), p(0.0, 10.0)]),
        ));
        assert_eq!(read_layout(&map, ground()).angle, 0.0);
    }

    #[test]
    fn an_empty_map_has_no_opinion() {
        let layout = read_layout(&blank_map(), ground());
        assert_eq!(layout.angle, 0.0);
        assert!(layout.exits.is_empty());
    }

    #[test]
    fn a_street_leaving_the_south_edge_is_an_exit() {
        let mut map = blank_map();
        // A 8 m wide paved street from y = 20 down past the edge at y = 0.
        map.objects.push(object(
            1,
            polygon(&[(96.0, 20.0), (104.0, 20.0), (104.0, -10.0), (96.0, -10.0)]),
        ));
        let layout = read_layout(&map, ground());
        assert_eq!(layout.exits.len(), 1, "{:?}", layout.exits);
        let e = layout.exits[0];
        assert!(e.road);
        assert!((e.at.x - 100.0).abs() < 1.0 && e.at.y == 0.0, "{e:?}");
        assert_eq!(e.out, Point::new(0.0, -1.0));
        assert!((e.width - 8.0).abs() < 1.0, "{e:?}");
    }

    #[test]
    fn a_plaza_at_the_edge_is_not_a_street() {
        let mut map = blank_map();
        map.objects.push(object(
            1,
            polygon(&[(20.0, 20.0), (120.0, 20.0), (120.0, -10.0), (20.0, -10.0)]),
        ));
        assert!(read_layout(&map, ground()).exits.is_empty());
    }

    #[test]
    fn footpaths_that_cross_or_stop_at_the_edge_are_exits() {
        let mut map = blank_map();
        // Crosses the east edge.
        map.objects
            .push(object(2, polyline(&[(150.0, 70.0), (230.0, 70.0)])));
        // Stops 1 m short of the north edge.
        map.objects
            .push(object(2, polyline(&[(50.0, 100.0), (50.0, 149.0)])));
        // Far from any edge.
        map.objects
            .push(object(2, polyline(&[(50.0, 40.0), (150.0, 40.0)])));
        let layout = read_layout(&map, ground());
        assert_eq!(layout.exits.len(), 2, "{:?}", layout.exits);
        assert!(layout.exits.iter().all(|e| !e.road && e.width >= 2.0));
        assert!(
            layout
                .exits
                .iter()
                .any(|e| e.out == Point::new(1.0, 0.0) && (e.at.y - 70.0).abs() < 0.01)
        );
        assert!(
            layout
                .exits
                .iter()
                .any(|e| e.out == Point::new(0.0, 1.0) && (e.at.x - 50.0).abs() < 0.01)
        );
    }
}
