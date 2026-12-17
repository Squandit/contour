//! Camera shots for the main menu: a handful of short flights over the
//! loaded map, planned from its extent, heights and paths. No randomness
//! beyond a hash of the map's own numbers, so the same map always gets the
//! same shots. No Bevy here; the game cuts between them every few seconds.
//!
//! The shots, in the order they are cut:
//!
//! 1. a high orbit round the middle of the map,
//! 2. a low glide along a path, at head height,
//! 3. a slow push-in towards the top of a hill,
//! 4. a pass over the start.
//!
//! Then the same four again from other places (a second hill, another path,
//! the other side of the start). Shots that the map can't offer (no paths,
//! no start inside the map) are left out.
//!
//! Nothing ends up inside the ground or a building: every pose is lifted to
//! a minimum height above the terrain under the camera, the high shots stay
//! above the tallest tree and building, and the glide only runs along path
//! that is clear of obstacles.

use contour_map::{Geometry, Map, Point, Rect, SymbolKind};
use contour_terrain::Grid;

use crate::mesh::to_world;

/// Which kind of shot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShotKind {
    HighOrbit,
    LowGlide,
    HillPushIn,
    StartPass,
}

/// Height of the eye above the ground under it for the low glide, in
/// metres.
pub const GLIDE_EYE_M: f64 = 1.8;
/// The high shots stay at least this far above the ground under them. Trees
/// grow to about 30 m and buildings to about 12 m.
pub const HIGH_CLEARANCE_M: f64 = 34.0;
/// How far a glide runs, in metres.
const GLIDE_LENGTH_M: f64 = 34.0;
/// Space left clear of obstacles on either side of the glide, in metres.
const GLIDE_CLEAR_M: f64 = 1.2;
/// How far ahead of the eye the glide looks, in metres.
const GLIDE_LOOK_AHEAD_M: f64 = 16.0;
/// Map edge margin the shots stay inside, as a share of the shorter side.
const MARGIN: f64 = 0.04;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Motion {
    /// A straight run between two ground points, at heights above the
    /// ground that change from one end to the other.
    Line {
        from: Point,
        to: Point,
        above: (f64, f64),
    },
    /// A circle round `centre` at a fixed altitude above sea level.
    Orbit {
        centre: Point,
        radius: f64,
        /// Angles in radians clockwise from north.
        from: f64,
        to: f64,
        altitude: f64,
    },
}

/// Where the camera looks: a ground point and a height above it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Look {
    at: Point,
    above: f64,
}

/// One shot: the eye's flight and what it looks at, both over `t` from 0
/// to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shot {
    pub kind: ShotKind,
    motion: Motion,
    look: (Look, Look),
    /// Slow in and out, for the push-in and the pass.
    ease: bool,
    /// The eye never goes lower than this above the ground under it.
    min_above: f64,
}

fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

fn lerp_point(a: Point, b: Point, t: f64) -> Point {
    Point::new(lerp(a.x, b.x, t), lerp(a.y, b.y, t))
}

impl Shot {
    /// The camera at `t` (0 to 1) through the shot, as a world position
    /// and the world position it looks at (Bevy's Y-up, see
    /// [`to_world`]).
    pub fn pose(&self, t: f64, heights: &Grid<f32>) -> ([f32; 3], [f32; 3]) {
        let t = if t.is_finite() {
            t.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let t = if self.ease {
            t * t * (3.0 - 2.0 * t)
        } else {
            t
        };
        let ground = |p: Point| {
            if heights.width == 0 || heights.height == 0 {
                0.0
            } else {
                f64::from(heights.sample(p))
            }
        };
        let (eye, altitude) = match self.motion {
            Motion::Line { from, to, above } => {
                let p = lerp_point(from, to, t);
                (p, ground(p) + lerp(above.0, above.1, t))
            }
            Motion::Orbit {
                centre,
                radius,
                from,
                to,
                altitude,
            } => {
                let a = lerp(from, to, t);
                (
                    Point::new(centre.x + radius * a.sin(), centre.y + radius * a.cos()),
                    altitude,
                )
            }
        };
        let altitude = altitude.max(ground(eye) + self.min_above);
        let at = lerp_point(self.look.0.at, self.look.1.at, t);
        let above = lerp(self.look.0.above, self.look.1.above, t);
        (to_world(eye, altitude), to_world(at, ground(at) + above))
    }

    /// The ground points the eye passes over, for checking, `n` + 1 of them.
    pub fn eye_track(&self, n: usize) -> Vec<Point> {
        (0..=n)
            .map(|i| {
                let t = i as f64 / n.max(1) as f64;
                match self.motion {
                    Motion::Line { from, to, .. } => lerp_point(from, to, t),
                    Motion::Orbit {
                        centre,
                        radius,
                        from,
                        to,
                        ..
                    } => {
                        let a = lerp(from, to, t);
                        Point::new(centre.x + radius * a.sin(), centre.y + radius * a.cos())
                    }
                }
            })
            .collect()
    }
}

fn splitmix(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

fn unit(h: u64) -> f64 {
    (h >> 11) as f64 / (1u64 << 53) as f64
}

/// Plans the menu's shots over a map, as a list to cut through in order
/// and then repeat. `start` is where the course starts (ground metres);
/// `blocked` says whether a ground point is inside something solid (a
/// building, water, a cliff), which the low glide must avoid.
pub fn plan_shots(
    map: &Map,
    heights: &Grid<f32>,
    start: Point,
    blocked: &dyn Fn(Point) -> bool,
) -> Vec<Shot> {
    if heights.width < 2 || heights.height < 2 {
        return Vec::new();
    }
    let area = extent(map, heights);
    let short = area.width().min(area.height());
    if short.is_nan() || short <= 10.0 {
        return Vec::new();
    }
    let margin = (short * MARGIN).max(2.0);
    let inner = Rect {
        min: Point::new(area.min.x + margin, area.min.y + margin),
        max: Point::new(area.max.x - margin, area.max.y - margin),
    };
    let seed = splitmix(
        area.min.x.to_bits()
            ^ splitmix(area.max.y.to_bits())
            ^ splitmix(heights.width as u64 * 31 + heights.height as u64),
    );
    let centre = Point::new(
        (area.min.x + area.max.x) / 2.0,
        (area.min.y + area.max.y) / 2.0,
    );
    let hill_a = highest(heights, &inner, None).unwrap_or(centre);
    let hill_b = highest(heights, &inner, Some((hill_a, 0.3 * short)))
        .unwrap_or_else(|| offset(centre, 0.2 * short, unit(seed) * std::f64::consts::TAU));
    let paths = gather_paths(map);

    let mut shots = Vec::new();
    for variant in 0..2 {
        let v = u64::from(variant as u32);
        let s = splitmix(seed ^ (v + 1));
        // 1. High orbit.
        let (middle, radius, sweep_dir) = if variant == 0 {
            (centre, (0.28 * short).clamp(40.0, 300.0), 1.0)
        } else {
            (hill_b, (0.18 * short).clamp(30.0, 200.0), -1.0)
        };
        if let Some(shot) = orbit(heights, &inner, middle, radius, sweep_dir, unit(s)) {
            shots.push(shot);
        }
        // 2. Low glide on the nth longest path.
        if let Some(shot) = glide(&paths, variant, blocked, &inner) {
            shots.push(shot);
        }
        // 3. Push-in over a hill.
        let summit = if variant == 0 { hill_a } else { hill_b };
        if let Some(shot) = push_in(summit, &inner, short, unit(splitmix(s ^ 3))) {
            shots.push(shot);
        }
        // 4. Pass over the start.
        if let Some(shot) = start_pass(start, &inner, variant, unit(splitmix(s ^ 4))) {
            shots.push(shot);
        }
    }
    shots
}

/// The part of the ground the shots may show: what the map draws, within
/// the height grid.
fn extent(map: &Map, heights: &Grid<f32>) -> Rect {
    let far = heights.position(heights.width - 1, heights.height - 1);
    let mut area = Rect {
        min: heights.origin,
        max: far,
    };
    let k = map.metres_per_mm();
    let drawn = map.terrain_bounds();
    if !drawn.is_empty() && drawn.width() > 0.0 && drawn.height() > 0.0 {
        let d = Rect {
            min: drawn.min * k,
            max: drawn.max * k,
        };
        let cut = Rect {
            min: Point::new(area.min.x.max(d.min.x), area.min.y.max(d.min.y)),
            max: Point::new(area.max.x.min(d.max.x), area.max.y.min(d.max.y)),
        };
        if cut.width() > 10.0 && cut.height() > 10.0 {
            area = cut;
        }
    }
    area
}

fn offset(p: Point, distance: f64, bearing: f64) -> Point {
    Point::new(
        p.x + distance * bearing.sin(),
        p.y + distance * bearing.cos(),
    )
}

/// The highest ground inside `area`, not within the `avoid` disc. `None`
/// when the ground is flat (under 2 m of relief), where no hill stands out.
fn highest(heights: &Grid<f32>, area: &Rect, avoid: Option<(Point, f64)>) -> Option<Point> {
    let step = heights
        .cell
        .max(area.width().min(area.height()) / 120.0)
        .max(0.5);
    let mut best: Option<(f32, Point)> = None;
    let mut lowest = f32::INFINITY;
    let mut y = area.min.y;
    while y <= area.max.y {
        let mut x = area.min.x;
        while x <= area.max.x {
            let p = Point::new(x, y);
            let h = heights.sample(p);
            lowest = lowest.min(h);
            let away = avoid.is_none_or(|(c, r)| p.distance(c) >= r);
            if away && best.is_none_or(|(b, _)| h > b) {
                best = Some((h, p));
            }
            x += step;
        }
        y += step;
    }
    best.filter(|(h, _)| h - lowest >= 2.0).map(|(_, p)| p)
}

/// Every path and track of the map as ground metres, longest first.
fn gather_paths(map: &Map) -> Vec<Vec<Point>> {
    let k = map.metres_per_mm();
    let tol = 0.1 / k.max(1e-9);
    let mut paths: Vec<(f64, Vec<Point>)> = Vec::new();
    for obj in &map.objects {
        let sym = map.symbol(obj.symbol);
        if sym.hidden
            || !matches!(sym.kind, SymbolKind::Line(_))
            || !(502..=508).contains(&sym.code.major)
        {
            continue;
        }
        let Geometry::Path(path) = &obj.geometry else {
            continue;
        };
        for sp in &path.subpaths {
            let line: Vec<Point> = sp.flatten(tol).into_iter().map(|p| p * k).collect();
            let length: f64 = line.windows(2).map(|w| w[0].distance(w[1])).sum();
            if length >= GLIDE_LENGTH_M {
                paths.push((length, line));
            }
        }
    }
    // Longest first; equal lengths keep the map's order.
    paths.sort_by(|a, b| b.0.total_cmp(&a.0));
    paths.into_iter().map(|(_, line)| line).collect()
}

/// The point `distance` metres along a polyline, and the direction there.
fn along(line: &[Point], distance: f64) -> Option<(Point, Point)> {
    let mut left = distance;
    for w in line.windows(2) {
        let len = w[0].distance(w[1]);
        if len > 1e-9 && left <= len {
            let t = left / len;
            return Some((lerp_point(w[0], w[1], t), w[1] - w[0]));
        }
        left -= len;
    }
    None
}

fn orbit(
    heights: &Grid<f32>,
    inner: &Rect,
    centre: Point,
    radius: f64,
    direction: f64,
    spin: f64,
) -> Option<Shot> {
    // The circle stays inside the map: smaller if the map is small, and
    // moved in from the edge if the hill is near it.
    let radius = radius.min(0.45 * inner.width().min(inner.height()));
    if radius < 15.0 {
        return None;
    }
    let centre = Point::new(
        centre.x.clamp(inner.min.x + radius, inner.max.x - radius),
        centre.y.clamp(inner.min.y + radius, inner.max.y - radius),
    );
    // Above the highest ground on the ring, and the trees on it.
    let mut top = f64::from(heights.sample(centre));
    for i in 0..24 {
        let p = offset(centre, radius, f64::from(i) / 24.0 * std::f64::consts::TAU);
        top = top.max(f64::from(heights.sample(p)));
    }
    let from = spin * std::f64::consts::TAU;
    // About 70 m of flight, but never less than a quarter of a radian.
    let sweep = (70.0 / radius).clamp(0.2, 1.1) * direction;
    Some(Shot {
        kind: ShotKind::HighOrbit,
        motion: Motion::Orbit {
            centre,
            radius,
            from,
            to: from + sweep,
            altitude: top + HIGH_CLEARANCE_M + 24.0,
        },
        look: (
            Look {
                at: centre,
                above: 4.0,
            },
            Look {
                at: centre,
                above: 4.0,
            },
        ),
        ease: false,
        min_above: HIGH_CLEARANCE_M,
    })
}

fn glide(
    paths: &[Vec<Point>],
    variant: usize,
    blocked: &dyn Fn(Point) -> bool,
    inner: &Rect,
) -> Option<Shot> {
    // Variant 0 tries the longest paths first, variant 1 starts further
    // down, so the two glides are on different paths where there are two.
    let order = paths
        .iter()
        .skip(variant.min(paths.len().saturating_sub(1)));
    for line in order.chain(paths.iter()).take(8) {
        let length: f64 = line.windows(2).map(|w| w[0].distance(w[1])).sum();
        // Where along the path to start, tried in turn.
        for f in [0.3, 0.5, 0.15, 0.7, 0.05, 0.85] {
            let f = if variant == 0 { f } else { 1.0 - f };
            let from_m = f * (length - GLIDE_LENGTH_M);
            let (Some((a, _)), Some((b, _))) =
                (along(line, from_m), along(line, from_m + GLIDE_LENGTH_M))
            else {
                continue;
            };
            let d = b - a;
            let chord = d.length();
            if chord < 0.6 * GLIDE_LENGTH_M {
                // Too bendy: the eye would leave the path.
                continue;
            }
            let dir = Point::new(d.x / chord, d.y / chord);
            let clear = (0..=17).all(|i| {
                let p = lerp_point(a, b, f64::from(i) / 17.0);
                inner.contains(p)
                    && !blocked(p)
                    && !blocked(side(p, dir, GLIDE_CLEAR_M))
                    && !blocked(side(p, dir, -GLIDE_CLEAR_M))
            });
            // The eye is on the chord, so the path itself must stay near it.
            let on_path = (0..=8).all(|i| {
                let (p, _) =
                    along(line, from_m + GLIDE_LENGTH_M * f64::from(i) / 8.0).unwrap_or((a, d));
                let q = lerp_point(a, b, f64::from(i) / 8.0);
                p.distance(q) < 3.0
            });
            if !clear || !on_path {
                continue;
            }
            let ahead = |p: Point| {
                Point::new(
                    p.x + dir.x * GLIDE_LOOK_AHEAD_M,
                    p.y + dir.y * GLIDE_LOOK_AHEAD_M,
                )
            };
            return Some(Shot {
                kind: ShotKind::LowGlide,
                motion: Motion::Line {
                    from: a,
                    to: b,
                    above: (GLIDE_EYE_M, GLIDE_EYE_M),
                },
                look: (
                    Look {
                        at: ahead(a),
                        above: 1.2,
                    },
                    Look {
                        at: ahead(b),
                        above: 1.2,
                    },
                ),
                ease: false,
                min_above: GLIDE_EYE_M,
            });
        }
    }
    None
}

/// A point `by` metres to the left of travelling along `dir`.
fn side(p: Point, dir: Point, by: f64) -> Point {
    Point::new(p.x - dir.y * by, p.y + dir.x * by)
}

fn push_in(summit: Point, inner: &Rect, short: f64, spin: f64) -> Option<Shot> {
    let mut back = (0.25 * short).clamp(60.0, 180.0);
    for _ in 0..8 {
        // The first of eight directions, from a hashed one, that starts
        // inside the map.
        for i in 0..8 {
            let bearing = (spin + f64::from(i) / 8.0) * std::f64::consts::TAU;
            let from = offset(summit, back, bearing);
            if inner.contains(from) {
                let to = offset(summit, (0.3 * back).max(28.0), bearing);
                return Some(Shot {
                    kind: ShotKind::HillPushIn,
                    motion: Motion::Line {
                        from,
                        to,
                        above: (HIGH_CLEARANCE_M + 24.0, HIGH_CLEARANCE_M + 4.0),
                    },
                    look: (
                        Look {
                            at: summit,
                            above: 4.0,
                        },
                        Look {
                            at: summit,
                            above: 4.0,
                        },
                    ),
                    ease: true,
                    min_above: HIGH_CLEARANCE_M,
                });
            }
        }
        back *= 0.75;
        if back < 30.0 {
            break;
        }
    }
    None
}

fn start_pass(start: Point, inner: &Rect, variant: usize, spin: f64) -> Option<Shot> {
    if !inner.contains(start) {
        return None;
    }
    // The other pass comes from a quarter turn and a bit away.
    let turn = if variant == 0 { 0.0 } else { 0.37 };
    for scale in [1.0, 0.6] {
        for i in 0..8 {
            let bearing = (spin + turn + f64::from(i) / 8.0) * std::f64::consts::TAU;
            let dir = Point::new(bearing.sin(), bearing.cos());
            let from = side(offset(start, 55.0 * scale, bearing), dir, 9.0);
            let to = side(offset(start, -40.0 * scale, bearing), dir, 9.0);
            if inner.contains(from) && inner.contains(to) {
                let at = Look {
                    at: start,
                    above: 1.5,
                };
                return Some(Shot {
                    kind: ShotKind::StartPass,
                    motion: Motion::Line {
                        from,
                        to,
                        above: (HIGH_CLEARANCE_M - 14.0, HIGH_CLEARANCE_M - 20.0),
                    },
                    look: (at, at),
                    ease: true,
                    // Over the buildings and the trees by the start.
                    min_above: HIGH_CLEARANCE_M - 20.0,
                });
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use contour_map::geometry::{Segment, SubPath};
    use contour_map::symbol::LineSymbol;
    use contour_map::{MapObject, Path, Symbol, SymbolCode, SymbolId};

    /// A 1:1000 map (paper mm are ground metres) with the given footpaths.
    fn map_with_paths(paths: &[&[(f64, f64)]]) -> Map {
        let mut m = Map {
            scale: 1000.0,
            ..Map::default()
        };
        m.symbols.push(Symbol {
            code: SymbolCode::new(505, 0),
            name: String::new(),
            hidden: false,
            kind: SymbolKind::Line(Box::<LineSymbol>::default()),
        });
        // The ground the map draws: a forest area over all of it.
        m.symbols.push(Symbol {
            code: SymbolCode::new(405, 0),
            name: String::new(),
            hidden: false,
            kind: SymbolKind::Area(Default::default()),
        });
        let mut sp = SubPath::new(Point::new(0.0, 0.0));
        for (x, y) in [(600.0, 0.0), (600.0, 600.0), (0.0, 600.0)] {
            sp.segments.push(Segment::Line(Point::new(x, y)));
        }
        sp.closed = true;
        // Drawn several times: the terrain's extent is the biggest cluster
        // of objects, and this must outweigh the paths.
        for _ in 0..4 {
            m.objects.push(MapObject {
                symbol: SymbolId(1),
                geometry: Geometry::Path(Path {
                    subpaths: vec![sp.clone()],
                }),
                angle: 0.0,
            });
        }
        for pts in paths {
            let mut sp = SubPath::new(Point::new(pts[0].0, pts[0].1));
            for &(x, y) in &pts[1..] {
                sp.segments.push(Segment::Line(Point::new(x, y)));
            }
            m.objects.push(MapObject {
                symbol: SymbolId(0),
                geometry: Geometry::Path(Path { subpaths: vec![sp] }),
                angle: 0.0,
            });
        }
        m
    }

    /// 600 m square of ground, 0 to 600 each way, with a hill at (400, 380).
    fn hilly() -> Grid<f32> {
        let mut g = Grid::new(Point::new(0.0, 0.0), 2.0, 301, 301, 0.0f32);
        for y in 0..g.height {
            for x in 0..g.width {
                let p = g.position(x, y);
                let d = p.distance(Point::new(400.0, 380.0));
                g.set(
                    x,
                    y,
                    (40.0 * (-(d / 90.0).powi(2)).exp()) as f32 + 0.02 * p.x as f32,
                );
            }
        }
        g
    }

    fn some_map() -> Map {
        map_with_paths(&[
            &[(50.0, 100.0), (250.0, 120.0), (300.0, 300.0)],
            &[(100.0, 500.0), (500.0, 520.0)],
        ])
    }

    #[test]
    fn offers_every_kind_twice_in_a_fixed_order() {
        let g = hilly();
        let shots = plan_shots(&some_map(), &g, Point::new(200.0, 200.0), &|_| false);
        assert_eq!(
            shots.len(),
            8,
            "{:?}",
            shots.iter().map(|s| s.kind).collect::<Vec<_>>()
        );
        let kinds: Vec<_> = shots.iter().map(|s| s.kind).collect();
        let cycle = [
            ShotKind::HighOrbit,
            ShotKind::LowGlide,
            ShotKind::HillPushIn,
            ShotKind::StartPass,
        ];
        assert_eq!(kinds[..4], cycle);
        assert_eq!(kinds[4..], cycle);
        // Deterministic.
        assert_eq!(
            shots,
            plan_shots(&some_map(), &g, Point::new(200.0, 200.0), &|_| false)
        );
    }

    #[test]
    fn the_camera_is_never_in_the_ground_or_off_the_map() {
        let g = hilly();
        let map = some_map();
        for start in [Point::new(200.0, 200.0), Point::new(5.0, 590.0)] {
            for shot in plan_shots(&map, &g, start, &|_| false) {
                for i in 0..=50 {
                    let (eye, look) = shot.pose(f64::from(i) / 50.0, &g);
                    let at = Point::new(f64::from(eye[0]), -f64::from(eye[2]));
                    let ground = g.sample(at);
                    assert!(
                        eye[1] >= ground + GLIDE_EYE_M as f32 - 1e-3,
                        "{:?} at {i}: eye {} over ground {ground}",
                        shot.kind,
                        eye[1]
                    );
                    if shot.kind != ShotKind::LowGlide {
                        assert!(eye[1] >= ground + 10.0, "{:?}", shot.kind);
                    }
                    assert!(
                        (0.0..=600.0).contains(&at.x) && (0.0..=600.0).contains(&at.y),
                        "{:?} leaves the map at {at:?}",
                        shot.kind
                    );
                    assert!(look.iter().all(|v| v.is_finite()));
                    assert!(eye.iter().all(|v| v.is_finite()));
                }
            }
        }
    }

    #[test]
    fn high_shots_clear_the_trees() {
        let g = hilly();
        for shot in plan_shots(&some_map(), &g, Point::new(200.0, 200.0), &|_| false) {
            if matches!(shot.kind, ShotKind::HighOrbit | ShotKind::HillPushIn) {
                for i in 0..=20 {
                    let (eye, _) = shot.pose(f64::from(i) / 20.0, &g);
                    let at = Point::new(f64::from(eye[0]), -f64::from(eye[2]));
                    assert!(eye[1] >= g.sample(at) + 30.0, "{:?}", shot.kind);
                }
            }
        }
    }

    #[test]
    fn the_push_in_heads_for_the_top_of_the_hill() {
        let g = hilly();
        let shots = plan_shots(&some_map(), &g, Point::new(200.0, 200.0), &|_| false);
        let push = shots
            .iter()
            .find(|s| s.kind == ShotKind::HillPushIn)
            .unwrap();
        let (_, look) = push.pose(0.5, &g);
        let at = Point::new(f64::from(look[0]), -f64::from(look[2]));
        // The hill is at (400, 380) on a slope rising to the east.
        assert!(at.distance(Point::new(400.0, 380.0)) < 40.0, "{at:?}");
        // And the eye gets closer.
        let dist = |t| {
            let (eye, _) = push.pose(t, &g);
            let e = Point::new(f64::from(eye[0]), -f64::from(eye[2]));
            e.distance(at)
        };
        assert!(dist(1.0) < 0.6 * dist(0.0));
    }

    #[test]
    fn the_glide_follows_a_path_and_keeps_clear_of_obstacles() {
        let g = hilly();
        let map = some_map();
        let free = plan_shots(&map, &g, Point::new(200.0, 200.0), &|_| false);
        let glide = free.iter().find(|s| s.kind == ShotKind::LowGlide).unwrap();
        // Close to one of the two paths all the way.
        let near_path = |p: Point| {
            let segs = [
                ((50.0, 100.0), (250.0, 120.0)),
                ((250.0, 120.0), (300.0, 300.0)),
                ((100.0, 500.0), (500.0, 520.0)),
            ];
            segs.iter().any(|&(a, b)| {
                let (a, b) = (Point::new(a.0, a.1), Point::new(b.0, b.1));
                let ab = b - a;
                let t = (((p.x - a.x) * ab.x + (p.y - a.y) * ab.y) / (ab.x * ab.x + ab.y * ab.y))
                    .clamp(0.0, 1.0);
                p.distance(a + ab * t) < 4.0
            })
        };
        assert!(glide.eye_track(10).into_iter().all(near_path));
        // A building over all of the first path's stretch sends the glide
        // elsewhere (or nowhere), never through it.
        let wall = |p: Point| p.y < 200.0;
        let shots = plan_shots(&map, &g, Point::new(200.0, 200.0), &wall);
        for shot in shots.iter().filter(|s| s.kind == ShotKind::LowGlide) {
            assert!(shot.eye_track(34).into_iter().all(|p| !wall(p)));
        }
        // No paths, no glide.
        let bare = plan_shots(&map_with_paths(&[]), &g, Point::new(200.0, 200.0), &|_| {
            false
        });
        assert!(bare.iter().all(|s| s.kind != ShotKind::LowGlide));
        assert!(bare.len() >= 6);
    }

    #[test]
    fn flat_ground_and_odd_input_are_harmless() {
        let flat = Grid::new(Point::new(0.0, 0.0), 2.0, 101, 101, 3.0f32);
        let shots = plan_shots(&some_map(), &flat, Point::new(100.0, 100.0), &|_| false);
        assert!(shots.len() >= 6);
        for s in &shots {
            let (eye, look) = s.pose(0.3, &flat);
            assert!(eye.iter().chain(&look).all(|v| v.is_finite()));
        }
        // A start outside the map just loses the pass.
        let away = plan_shots(&some_map(), &flat, Point::new(900.0, 900.0), &|_| false);
        assert!(away.iter().all(|s| s.kind != ShotKind::StartPass));
        let none = Grid::new(Point::new(0.0, 0.0), 2.0, 0, 0, 0.0f32);
        assert!(plan_shots(&some_map(), &none, Point::new(0.0, 0.0), &|_| false).is_empty());
        assert!(plan_shots(&Map::default(), &flat, Point::new(0.0, 0.0), &|_| false).len() >= 4);
    }
}
