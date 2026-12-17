//! Ground rasters baked from the map: speed, ground type, visibility, and
//! where the runner is forbidden or blocked.
//!
//! Symbol meanings come from the caller as a [`SymbolEffect`] per symbol, so
//! this module knows nothing about ISOM or ISSprOM numbers. All output is in
//! ground metres with y pointing north.

use contour_map::{Geometry, Map, Point, SymbolId, SymbolKind};

use crate::Grid;

/// What a symbol does to the ground, supplied by the caller.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SymbolEffect {
    /// Factor of flat-path pace, 1.0 = path. Used for areas and lines.
    pub speed: f32,
    /// Ground type id chosen by the caller. 0 means "none" and leaves the
    /// ground type underneath unchanged.
    pub ground: u8,
    /// 1.0 open to 0.0 none.
    pub visibility: f32,
    /// Entering (areas) or crossing (lines) disqualifies.
    pub dsq: bool,
    /// Cannot pass at all.
    pub blocking: bool,
    /// For lines, the width on the ground in metres (paths about 1.5 m,
    /// walls about 0.3 m). For points, the obstacle radius in metres (tree
    /// trunk about 0.3 m, boulder about 0.8 m).
    pub width_m: f32,
    /// For blocking lines and points: how high the obstacle is in metres if
    /// a runner can jump over it (a passable wall or fence), or 0 if it is
    /// solid at any height. Collision only; the rasters ignore it.
    pub clear_height_m: f32,
}

/// Grids baked from the map, all sharing one origin, cell size and size.
#[derive(Clone, Debug, PartialEq)]
pub struct Rasters {
    /// Speed factor relative to flat-path pace.
    pub speed: Grid<f32>,
    /// Ground type id (caller's numbering).
    pub ground: Grid<u8>,
    /// 1.0 open to 0.0 none.
    pub visibility: Grid<f32>,
    /// Entering this cell disqualifies (DSQ areas, and DSQ lines widened to
    /// cover every cell they pass through).
    pub forbidden: Grid<bool>,
    /// A blocking feature covers this cell. Coarse: the exact shapes for
    /// movement live in [`crate::collision::Obstacles`].
    pub blocked: Grid<bool>,
}

/// Bakes the map into rasters with the same origin, cell size and size as
/// `like` (usually the heights grid).
///
/// Cells start as `unmapped`, the ground where nothing is drawn (forest
/// floor on a bush map, open ground on a sprint map). Then:
///
/// 1. Area objects, in map object order, set speed, visibility and ground
///    (unless the effect's ground is 0) for every cell whose centre is
///    inside the area. Holes and overlapping rings use the even-odd rule.
///    Later objects win.
/// 2. Line objects, in map object order, do the same across their width,
///    so paths and tracks override the vegetation under them. Area symbols
///    with a border line symbol get that border treated as a line too.
///    A line covers every cell whose centre is within half its width,
///    widened to at least half a cell diagonal so thin lines never break up.
///    Blocking lines (walls, fences) set the flags only.
/// 3. Point objects only set the flags, over a disc of their radius
///    (widened the same way).
///
/// Blocking features never write a speed: collision keeps you out of them,
/// and the ground beside a wall or inside a narrow passage between
/// buildings is the ground the map draws there. Blocking areas still set
/// ground type and visibility; blocking lines and points set flags only.
///
/// `forbidden` and `blocked` are ORed in from every step and never cleared.
/// Hidden symbols are skipped, and so are symbols for which `effect`
/// returns `None`.
pub fn bake<T>(
    map: &Map,
    like: &Grid<T>,
    unmapped: SymbolEffect,
    effect: &dyn Fn(SymbolId) -> Option<SymbolEffect>,
) -> Rasters {
    let spec = Spec {
        origin: like.origin,
        cell: like.cell,
        w: like.width,
        h: like.height,
    };
    let n = spec.w * spec.h;
    let mut layers = Layers {
        speed: vec![unmapped.speed; n],
        ground: vec![unmapped.ground; n],
        visibility: vec![unmapped.visibility; n],
        forbidden: vec![unmapped.dsq; n],
        blocked: vec![unmapped.blocking; n],
    };

    let features = features(map, effect);
    let min_half = spec.cell * std::f64::consts::FRAC_1_SQRT_2;
    for f in features.iter().filter(|f| f.kind == FeatureKind::Area) {
        fill_rings(&spec, &f.parts, |row, x0, x1| {
            layers.paint(row * spec.w + x0..row * spec.w + x1, &f.effect, true)
        });
    }
    for f in features.iter().filter(|f| f.kind == FeatureKind::Line) {
        let half = (f64::from(f.effect.width_m) / 2.0).max(min_half);
        // A wall or fence stands on the ground, it isn't the ground: its
        // strip sets the flags only.
        let values = !f.effect.blocking;
        for part in &f.parts {
            for w in part.windows(2) {
                stamp_capsule(&spec, w[0], w[1], half, |row, x0, x1| {
                    layers.paint(row * spec.w + x0..row * spec.w + x1, &f.effect, values)
                });
            }
        }
    }
    for f in features.iter().filter(|f| f.kind == FeatureKind::Point) {
        let r = f64::from(f.effect.width_m).max(min_half);
        let p = f.parts[0][0];
        stamp_capsule(&spec, p, p, r, |row, x0, x1| {
            layers.paint(row * spec.w + x0..row * spec.w + x1, &f.effect, false)
        });
    }

    Rasters {
        speed: spec.grid(layers.speed),
        ground: spec.grid(layers.ground),
        visibility: spec.grid(layers.visibility),
        forbidden: spec.grid(layers.forbidden),
        blocked: spec.grid(layers.blocked),
    }
}

struct Layers {
    speed: Vec<f32>,
    ground: Vec<u8>,
    visibility: Vec<f32>,
    forbidden: Vec<bool>,
    blocked: Vec<bool>,
}

impl Layers {
    /// Applies an effect to a run of cells. `values` false sets the flags
    /// only.
    ///
    /// Blocking features never write a speed, even when they write values:
    /// a wall, fence or building decides where you can't go (collision does
    /// that, from the exact shapes), not how fast the ground beside it is.
    /// Without this a line's strip, which is at least a cell wide, would
    /// stamp zero speed onto the ground next to every wall, and a 2 m
    /// passage between two buildings would read as no speed at all.
    fn paint(&mut self, cells: std::ops::Range<usize>, e: &SymbolEffect, values: bool) {
        if values {
            if !e.blocking {
                self.speed[cells.clone()].fill(e.speed);
            }
            self.visibility[cells.clone()].fill(e.visibility);
            if e.ground != 0 {
                self.ground[cells.clone()].fill(e.ground);
            }
        }
        if e.dsq {
            self.forbidden[cells.clone()].fill(true);
        }
        if e.blocking {
            self.blocked[cells].fill(true);
        }
    }
}

/// Where a grid sits, without its data.
struct Spec {
    origin: Point,
    cell: f64,
    w: usize,
    h: usize,
}

impl Spec {
    fn grid<T>(&self, data: Vec<T>) -> Grid<T> {
        Grid {
            origin: self.origin,
            cell: self.cell,
            width: self.w,
            height: self.h,
            data,
        }
    }

    /// Cell indices whose centre coordinate `origin + i * cell` is in
    /// `[lo, hi)` along one axis, clamped to `0..n`.
    fn half_open(origin: f64, cell: f64, n: usize, lo: f64, hi: f64) -> (usize, usize) {
        let a = ((lo - origin) / cell).ceil().clamp(0.0, n as f64) as usize;
        let b = ((hi - origin) / cell).ceil().clamp(0.0, n as f64) as usize;
        (a, b.max(a))
    }

    /// Cell indices whose centre coordinate is in `[lo, hi]`, clamped.
    fn closed(origin: f64, cell: f64, n: usize, lo: f64, hi: f64) -> (usize, usize) {
        let a = ((lo - origin) / cell).ceil().clamp(0.0, n as f64) as usize;
        let b = (((hi - origin) / cell).floor() + 1.0).clamp(0.0, n as f64) as usize;
        (a, b.max(a))
    }
}

/// Fills closed rings with the even-odd rule, sampling at cell centres.
/// Calls `span(row, x0, x1)` for each run of cells `x0..x1` inside.
///
/// A centre exactly on a left edge is inside and on a right edge is
/// outside; edges count for centres with `ymin <= y < ymax`. This matches
/// [`point_in_rings`].
fn fill_rings(spec: &Spec, rings: &[Vec<Point>], mut span: impl FnMut(usize, usize, usize)) {
    struct Edge {
        a: Point,
        b: Point,
        rows: (usize, usize),
    }
    let mut edges = Vec::new();
    for ring in rings {
        for (i, &a) in ring.iter().enumerate() {
            let b = ring[(i + 1) % ring.len()];
            if a.y == b.y {
                continue;
            }
            let (lo, hi) = if a.y < b.y { (a, b) } else { (b, a) };
            let rows = Spec::half_open(spec.origin.y, spec.cell, spec.h, lo.y, hi.y);
            if rows.0 < rows.1 {
                edges.push(Edge { a: lo, b: hi, rows });
            }
        }
    }
    if edges.is_empty() {
        return;
    }
    edges.sort_by_key(|e| e.rows.0);
    let last = edges.iter().map(|e| e.rows.1).max().unwrap_or(0);
    let mut next = 0;
    let mut active: Vec<usize> = Vec::new();
    let mut xs: Vec<f64> = Vec::new();
    for row in edges[0].rows.0..last {
        while next < edges.len() && edges[next].rows.0 == row {
            active.push(next);
            next += 1;
        }
        active.retain(|&i| edges[i].rows.1 > row);
        if active.is_empty() {
            continue;
        }
        let y = spec.origin.y + row as f64 * spec.cell;
        xs.clear();
        xs.extend(active.iter().map(|&i| {
            let e = &edges[i];
            e.a.x + (y - e.a.y) * (e.b.x - e.a.x) / (e.b.y - e.a.y)
        }));
        xs.sort_by(f64::total_cmp);
        for &[a, b] in xs.as_chunks::<2>().0 {
            let (x0, x1) = Spec::half_open(spec.origin.x, spec.cell, spec.w, a, b);
            if x0 < x1 {
                span(row, x0, x1);
            }
        }
    }
}

/// Covers every cell whose centre is within `r` of the segment `a`-`b`.
/// Calls `span(row, x0, x1)` per row. Only touches the cells it covers
/// (plus a constant per row).
fn stamp_capsule(
    spec: &Spec,
    a: Point,
    b: Point,
    r: f64,
    mut span: impl FnMut(usize, usize, usize),
) {
    let (rows0, rows1) = Spec::closed(
        spec.origin.y,
        spec.cell,
        spec.h,
        a.y.min(b.y) - r,
        a.y.max(b.y) + r,
    );
    let len = a.distance(b);
    let d = if len > 0.0 {
        (b - a) * (1.0 / len)
    } else {
        Point::default()
    };
    for row in rows0..rows1 {
        let y = spec.origin.y + row as f64 * spec.cell;
        let mut lo = f64::INFINITY;
        let mut hi = f64::NEG_INFINITY;
        for c in [a, b] {
            let dy = y - c.y;
            if dy.abs() <= r {
                let s = (r * r - dy * dy).sqrt();
                lo = lo.min(c.x - s);
                hi = hi.max(c.x + s);
            }
        }
        if len > 0.0 {
            // Points (x, y) with |n.(p-a)| <= r and 0 <= d.(p-a) <= len,
            // where n = (-d.y, d.x). Each is linear in x.
            let dy = y - a.y;
            let side = linear_range(-d.y, d.x * dy, -r, r);
            let along = linear_range(d.x, d.y * dy, 0.0, len);
            if let (Some(s), Some(t)) = (side, along) {
                let (l, h) = (s.0.max(t.0), s.1.min(t.1));
                if l <= h {
                    lo = lo.min(a.x + l);
                    hi = hi.max(a.x + h);
                }
            }
        }
        if lo <= hi {
            let (x0, x1) = Spec::closed(spec.origin.x, spec.cell, spec.w, lo, hi);
            if x0 < x1 {
                span(row, x0, x1);
            }
        }
    }
}

/// Values of `x` with `lo <= c * x + e <= hi`, or None if there are none.
fn linear_range(c: f64, e: f64, lo: f64, hi: f64) -> Option<(f64, f64)> {
    if c.abs() < 1e-12 {
        return (lo <= e && e <= hi).then_some((f64::NEG_INFINITY, f64::INFINITY));
    }
    let (p, q) = ((lo - e) / c, (hi - e) / c);
    Some((p.min(q), p.max(q)))
}

/// Even-odd point in polygon test with the same edge rules as the raster
/// fill.
pub(crate) fn point_in_rings(rings: &[Vec<Point>], p: Point) -> bool {
    let mut inside = false;
    for ring in rings {
        for (i, &a) in ring.iter().enumerate() {
            let b = ring[(i + 1) % ring.len()];
            if (a.y <= p.y) != (b.y <= p.y) {
                let x = a.x + (p.y - a.y) * (b.x - a.x) / (b.y - a.y);
                if p.x < x {
                    inside = !inside;
                }
            }
        }
    }
    inside
}

/// Curve flattening tolerance on the ground, in metres. Shared by the
/// rasters and the collision shapes so they agree.
const FLATTEN_M: f64 = 0.05;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FeatureKind {
    Area,
    Line,
    Point,
}

/// A map object that affects play, flattened to ground metres.
pub(crate) struct Feature {
    pub kind: FeatureKind,
    /// The symbol the object is drawn with (an area's border line has the
    /// border symbol).
    pub symbol: SymbolId,
    /// Areas: rings (not repeating the first point). Lines: polylines.
    /// Points: one part with one point.
    pub parts: Vec<Vec<Point>>,
    pub effect: SymbolEffect,
}

/// Every map object with an effect, in map object order. Area borders come
/// right after their area as line features.
pub(crate) fn features(
    map: &Map,
    effect: &dyn Fn(SymbolId) -> Option<SymbolEffect>,
) -> Vec<Feature> {
    let k = map.metres_per_mm();
    let tol = FLATTEN_M / k;
    let flatten = |path: &contour_map::Path| -> Vec<Vec<Point>> {
        path.subpaths
            .iter()
            .map(|sp| sp.flatten(tol).into_iter().map(|p| p * k).collect())
            .filter(|pts: &Vec<Point>| !pts.is_empty())
            .collect()
    };
    let mut out = Vec::new();
    for obj in &map.objects {
        let sym = map.symbol(obj.symbol);
        if sym.hidden {
            continue;
        }
        match (&obj.geometry, &sym.kind) {
            (Geometry::Path(path), SymbolKind::Area(area)) => {
                let fx = effect(obj.symbol);
                let border = area
                    .border
                    .filter(|&b| (b.0 as usize) < map.symbols.len() && !map.symbol(b).hidden)
                    .and_then(effect);
                if fx.is_none() && border.is_none() {
                    continue;
                }
                let mut rings = flatten(path);
                for ring in &mut rings {
                    if ring.len() > 1 && ring.first() == ring.last() {
                        ring.pop();
                    }
                }
                rings.retain(|r| r.len() >= 3);
                if rings.is_empty() {
                    continue;
                }
                if let Some(e) = border {
                    let lines = rings
                        .iter()
                        .map(|r| {
                            let mut l = r.clone();
                            l.push(r[0]);
                            l
                        })
                        .collect();
                    if let Some(e2) = fx {
                        out.push(Feature {
                            kind: FeatureKind::Area,
                            symbol: obj.symbol,
                            parts: rings,
                            effect: e2,
                        });
                    }
                    out.push(Feature {
                        kind: FeatureKind::Line,
                        symbol: area.border.unwrap_or(obj.symbol),
                        parts: lines,
                        effect: e,
                    });
                } else if let Some(e) = fx {
                    out.push(Feature {
                        kind: FeatureKind::Area,
                        symbol: obj.symbol,
                        parts: rings,
                        effect: e,
                    });
                }
            }
            (Geometry::Path(path), SymbolKind::Line(_)) => {
                if let Some(e) = effect(obj.symbol) {
                    let parts = flatten(path);
                    if !parts.is_empty() {
                        out.push(Feature {
                            kind: FeatureKind::Line,
                            symbol: obj.symbol,
                            parts,
                            effect: e,
                        });
                    }
                }
            }
            (Geometry::Point(p), SymbolKind::Point(_)) => {
                if let Some(e) = effect(obj.symbol) {
                    out.push(Feature {
                        kind: FeatureKind::Point,
                        symbol: obj.symbol,
                        parts: vec![vec![*p * k]],
                        effect: e,
                    });
                }
            }
            _ => {}
        }
    }
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use contour_map::symbol::{AreaSymbol, LineSymbol, PointSymbol};
    use contour_map::{MapObject, Path, Segment, SubPath, Symbol, SymbolCode};

    /// A 1:1000 map (1 mm = 1 m) with an area, a line and a point symbol.
    pub(crate) fn test_map() -> Map {
        let sym = |major, kind| Symbol {
            code: SymbolCode::new(major, 0),
            name: String::new(),
            hidden: false,
            kind,
        };
        Map {
            scale: 1000.0,
            colors: Vec::new(),
            symbols: vec![
                sym(1, SymbolKind::Area(AreaSymbol::default())),
                sym(2, SymbolKind::Area(AreaSymbol::default())),
                sym(3, SymbolKind::Line(Box::default())),
                sym(4, SymbolKind::Point(PointSymbol::default())),
                sym(5, SymbolKind::Line(Box::<LineSymbol>::default())),
                sym(6, SymbolKind::Line(Box::<LineSymbol>::default())),
                sym(7, SymbolKind::Area(AreaSymbol::default())),
            ],
            objects: Vec::new(),
        }
    }

    pub(crate) fn polyline(points: &[(f64, f64)], closed: bool) -> SubPath {
        let mut sp = SubPath::new(Point::new(points[0].0, points[0].1));
        for &(x, y) in &points[1..] {
            sp.segments.push(Segment::Line(Point::new(x, y)));
        }
        sp.closed = closed;
        sp
    }

    pub(crate) fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> SubPath {
        polyline(&[(x0, y0), (x1, y0), (x1, y1), (x0, y1)], true)
    }

    pub(crate) fn add(map: &mut Map, symbol: u32, geometry: Geometry) {
        map.objects.push(MapObject {
            symbol: SymbolId(symbol),
            geometry,
            angle: 0.0,
        });
    }

    pub(crate) fn path(subpaths: Vec<SubPath>) -> Geometry {
        Geometry::Path(Path { subpaths })
    }

    pub(crate) const OPEN: SymbolEffect = SymbolEffect {
        speed: 0.8,
        ground: 9,
        visibility: 1.0,
        dsq: false,
        blocking: false,
        width_m: 0.0,
        clear_height_m: 0.0,
    };

    fn like(w: usize, h: usize) -> Grid<f32> {
        Grid::new(Point::new(0.5, 0.5), 1.0, w, h, 0.0)
    }

    #[test]
    fn area_with_hole_uses_even_odd() {
        let mut map = test_map();
        add(
            &mut map,
            0,
            path(vec![rect(0.0, 0.0, 10.0, 10.0), rect(3.0, 3.0, 7.0, 7.0)]),
        );
        let fx = |id: SymbolId| {
            (id.0 == 0).then_some(SymbolEffect {
                speed: 0.5,
                ground: 2,
                dsq: true,
                ..OPEN
            })
        };
        let r = bake(&map, &like(12, 12), OPEN, &fx);
        // Cell (x, y) has its centre at (x + 0.5, y + 0.5).
        assert_eq!(*r.speed.get(1, 1), 0.5);
        assert_eq!(*r.ground.get(1, 1), 2);
        assert!(*r.forbidden.get(1, 1));
        assert_eq!(*r.speed.get(5, 5), 0.8, "hole keeps the default");
        assert_eq!(*r.ground.get(5, 5), 9);
        assert!(!*r.forbidden.get(5, 5));
        assert_eq!(*r.speed.get(10, 5), 0.8, "outside");
        let inside = r.forbidden.data.iter().filter(|&&f| f).count();
        assert_eq!(inside, 100 - 16);
        assert!(!r.blocked.data.iter().any(|&b| b));
    }

    #[test]
    fn later_areas_win_and_ground_zero_keeps_ground() {
        let mut map = test_map();
        add(&mut map, 0, path(vec![rect(0.0, 0.0, 10.0, 10.0)]));
        add(&mut map, 1, path(vec![rect(5.0, 0.0, 10.0, 10.0)]));
        let fx = |id: SymbolId| match id.0 {
            0 => Some(SymbolEffect {
                speed: 0.5,
                ground: 2,
                ..OPEN
            }),
            1 => Some(SymbolEffect {
                speed: 0.2,
                ground: 0,
                visibility: 0.3,
                blocking: true,
                ..OPEN
            }),
            _ => None,
        };
        let r = bake(&map, &like(10, 10), OPEN, &fx);
        assert_eq!(*r.speed.get(2, 2), 0.5);
        // Blocking ground keeps the speed of what is under it.
        assert_eq!(*r.speed.get(7, 2), 0.5);
        assert_eq!(*r.visibility.get(7, 2), 0.3);
        assert_eq!(*r.ground.get(7, 2), 2, "ground 0 leaves it alone");
        assert!(*r.blocked.get(7, 2) && !*r.blocked.get(2, 2));
    }

    /// Two buildings 2 m apart on paving, a fence along one of them and a
    /// wall running down the middle of another passage.
    #[test]
    fn blocking_features_leave_the_speed_of_the_ground_beside_them() {
        let mut map = test_map();
        // Paving over everything (symbol 0), two buildings (symbol 1) with a
        // 2 m passage between them at x = 9..11, an impassable fence
        // (symbol 2) along the west building's south side, and a wall
        // (symbol 5) along the passage's east edge.
        add(&mut map, 0, path(vec![rect(0.0, 0.0, 30.0, 30.0)]));
        add(&mut map, 1, path(vec![rect(0.0, 10.0, 9.0, 20.0)]));
        add(&mut map, 1, path(vec![rect(11.0, 10.0, 20.0, 20.0)]));
        add(
            &mut map,
            2,
            path(vec![polyline(&[(0.0, 9.6), (9.0, 9.6)], false)]),
        );
        add(
            &mut map,
            5,
            path(vec![polyline(&[(11.0, 10.0), (11.0, 20.0)], false)]),
        );
        let fx = |id: SymbolId| match id.0 {
            0 => Some(SymbolEffect {
                speed: 1.0,
                ground: 2,
                ..OPEN
            }),
            1 => Some(SymbolEffect {
                speed: 0.0,
                ground: 3,
                visibility: 0.0,
                blocking: true,
                ..OPEN
            }),
            2 | 5 => Some(SymbolEffect {
                speed: 0.0,
                ground: 4,
                blocking: true,
                dsq: id.0 == 2,
                width_m: 0.1,
                ..OPEN
            }),
            _ => None,
        };
        let r = bake(&map, &like(30, 30), OPEN, &fx);
        // Cell (x, y) has its centre at (x + 0.5, y + 0.5): the passage
        // centre line is x = 10, between cells 9 and 10.
        for y in 10..20 {
            for x in 9..=10 {
                assert_eq!(*r.speed.get(x, y), 1.0, "passage cell {x},{y}");
                assert_eq!(*r.ground.get(x, y), 2, "passage cell {x},{y}");
            }
        }
        // Beside the fence and inside the buildings: still the paving.
        assert_eq!(*r.speed.get(4, 9), 1.0);
        assert_eq!(*r.speed.get(4, 8), 1.0);
        assert_eq!(*r.speed.get(4, 15), 1.0);
        assert!(r.speed.data.iter().all(|&s| s == 1.0));
        // Buildings still set ground type and visibility for their insides
        // and the fence and wall their flags, but no ground.
        assert_eq!(*r.ground.get(4, 15), 3);
        assert_eq!(*r.visibility.get(4, 15), 0.0);
        assert!(*r.blocked.get(4, 15) && *r.blocked.get(4, 9));
        assert!(*r.forbidden.get(4, 9));
        assert_eq!(*r.ground.get(4, 9), 2);
        assert_eq!(*r.ground.get(10, 15), 2);
        assert!(*r.blocked.get(10, 15));
        assert_eq!(*r.visibility.get(4, 9), 1.0);
    }

    #[test]
    fn lines_override_areas_across_their_width() {
        let mut map = test_map();
        add(&mut map, 0, path(vec![rect(0.0, 0.0, 20.0, 20.0)]));
        // A 3 m wide path along y = 10.
        add(
            &mut map,
            2,
            path(vec![polyline(&[(0.0, 10.0), (20.0, 10.0)], false)]),
        );
        let fx = |id: SymbolId| match id.0 {
            0 => Some(SymbolEffect {
                speed: 0.3,
                ground: 2,
                ..OPEN
            }),
            2 => Some(SymbolEffect {
                speed: 1.0,
                ground: 1,
                width_m: 3.0,
                ..OPEN
            }),
            _ => None,
        };
        let r = bake(&map, &like(20, 20), OPEN, &fx);
        // Centres at y = 8.5, 9.5, 10.5, 11.5 are within 1.5 m.
        for y in 8..=11 {
            assert_eq!(*r.speed.get(5, y), 1.0, "row {y}");
            assert_eq!(*r.ground.get(5, y), 1);
        }
        assert_eq!(*r.speed.get(5, 7), 0.3);
        assert_eq!(*r.speed.get(5, 12), 0.3);
    }

    #[test]
    fn thin_diagonal_lines_stay_connected() {
        let mut map = test_map();
        add(
            &mut map,
            2,
            path(vec![polyline(&[(0.0, 0.0), (30.0, 21.0)], false)]),
        );
        let fx = |id: SymbolId| {
            (id.0 == 2).then_some(SymbolEffect {
                dsq: true,
                blocking: true,
                width_m: 0.3,
                ..OPEN
            })
        };
        let r = bake(&map, &like(32, 32), OPEN, &fx);
        // Every cell the line passes through is marked.
        for i in 1..3000 {
            let t = i as f64 / 3000.0;
            let p = Point::new(30.0 * t, 21.0 * t);
            let (x, y) = r.blocked.cell_at(p).unwrap();
            assert!(*r.blocked.get(x, y) && *r.forbidden.get(x, y));
        }
        let marked = r.blocked.data.iter().filter(|&&b| b).count();
        assert!(marked < 31 * 3, "{marked} cells is too wide");
    }

    #[test]
    fn points_only_set_flags() {
        let mut map = test_map();
        add(&mut map, 3, Geometry::Point(Point::new(5.0, 5.0)));
        let fx = |id: SymbolId| {
            (id.0 == 3).then_some(SymbolEffect {
                speed: 0.0,
                blocking: true,
                width_m: 2.0,
                ..OPEN
            })
        };
        let r = bake(&map, &like(10, 10), OPEN, &fx);
        assert!(*r.blocked.get(4, 4) && *r.blocked.get(5, 5));
        assert!(!*r.blocked.get(1, 1));
        assert!(r.speed.data.iter().all(|&s| s == 0.8));
    }

    #[test]
    fn fill_matches_point_in_polygon() {
        // A star-ish polygon with a self-overlap and a hole.
        let outer: Vec<Point> = (0..9)
            .map(|i| {
                let a = i as f64 * std::f64::consts::TAU * 4.0 / 9.0;
                Point::new(20.0 + 15.0 * a.cos(), 20.0 + 15.0 * a.sin())
            })
            .collect();
        let hole = vec![
            Point::new(30.0, 30.0),
            Point::new(37.0, 30.0),
            Point::new(37.0, 37.0),
        ];
        let rings = vec![outer, hole];
        let spec = Spec {
            origin: Point::new(0.3, -0.2),
            cell: 0.7,
            w: 60,
            h: 60,
        };
        let mut filled = vec![false; 3600];
        fill_rings(&spec, &rings, |row, x0, x1| {
            filled[row * 60 + x0..row * 60 + x1].fill(true)
        });
        for y in 0..60 {
            for x in 0..60 {
                let p = Point::new(0.3 + x as f64 * 0.7, -0.2 + y as f64 * 0.7);
                assert_eq!(filled[y * 60 + x], point_in_rings(&rings, p), "{x},{y}");
            }
        }
        assert!(filled.iter().any(|&f| f));
    }
}
