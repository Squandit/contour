//! Ear clipping for polygons with holes.
//!
//! Map outlines are messy: repeated points, nearly straight runs, rings drawn
//! in either direction, holes that touch the outline. Rings are cleaned and
//! oriented first, then sorted into outer rings and holes by how deeply they
//! nest (the even-odd rule, which is how OCAD fills areas). Each hole is
//! bridged into its outer ring with a cut to the nearest vertex it can see,
//! and the single ring left is cut into triangles one ear at a time. When a
//! ring is too broken for a clean ear, a vertex is clipped anyway rather
//! than looping forever, so the worst case is a slightly wrong roof, never a
//! hang or a panic.

use contour_map::Point;

/// One outer ring with its holes. Rings are open (the last point is not a
/// copy of the first), with no repeated or collinear points.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Polygon {
    /// Counter-clockwise with y pointing north.
    pub outer: Vec<Point>,
    /// Each one clockwise.
    pub holes: Vec<Vec<Point>>,
}

/// Triangles over a list of points.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Triangulation {
    /// Every ring's points; triangles index into this.
    pub points: Vec<Point>,
    /// Counter-clockwise with y pointing north, so they face up once in the
    /// world.
    pub triangles: Vec<[u32; 3]>,
}

impl Triangulation {
    /// Total area covered by the triangles.
    pub fn area(&self) -> f64 {
        self.triangles
            .iter()
            .map(|t| {
                let [a, b, c] = t.map(|i| self.points[i as usize]);
                cross(a, b, c) / 2.0
            })
            .sum()
    }
}

/// Area of a ring by the shoelace formula, positive when counter-clockwise.
pub fn signed_area(ring: &[Point]) -> f64 {
    let n = ring.len();
    (0..n)
        .map(|i| {
            let (a, b) = (ring[i], ring[(i + 1) % n]);
            a.x * b.y - b.x * a.y
        })
        .sum::<f64>()
        / 2.0
}

/// Triangulates an area outline given as rings (outer first, holes after,
/// in any winding). Rings outside every other ring become separate
/// polygons, so islands are filled too.
pub fn triangulate(rings: &[Vec<Point>]) -> Triangulation {
    let mut out = Triangulation::default();
    for poly in polygons(rings) {
        let t = triangulate_polygon(&poly);
        let offset = out.points.len() as u32;
        out.points.extend(t.points);
        out.triangles
            .extend(t.triangles.into_iter().map(|t| t.map(|i| i + offset)));
    }
    out
}

/// Cleans rings and sorts them into polygons by nesting depth: rings at
/// even depth are outer rings, rings at odd depth are holes in the ring
/// that directly contains them.
pub fn polygons(rings: &[Vec<Point>]) -> Vec<Polygon> {
    let extent = extent(rings);
    if !extent.is_finite() || extent <= 0.0 {
        return Vec::new();
    }
    let tol = extent * 1e-5;
    let mut cleaned: Vec<(Vec<Point>, f64)> = rings
        .iter()
        .map(|r| clean_ring(r, tol))
        .filter(|r| r.len() >= 3)
        .map(|r| {
            let area = signed_area(&r);
            (r, area)
        })
        .filter(|(_, area)| area.abs() > tol * tol)
        .collect();
    // Largest first, so a ring's containers always come before it. The sort
    // is stable, which keeps file order for equal areas.
    cleaned.sort_by(|a, b| b.1.abs().total_cmp(&a.1.abs()));

    let mut out: Vec<Polygon> = Vec::new();
    let mut depth = vec![0usize; cleaned.len()];
    let mut polygon_of = vec![usize::MAX; cleaned.len()];
    for i in 0..cleaned.len() {
        // The smallest ring that holds this one is the last one found.
        let container = (0..i)
            .rev()
            .find(|&j| contains(&cleaned[j].0, &cleaned[i].0));
        depth[i] = container.map_or(0, |j| depth[j] + 1);
        let (mut ring, area) = (cleaned[i].0.clone(), cleaned[i].1);
        match container {
            Some(j) if depth[i] % 2 == 1 => {
                if area > 0.0 {
                    ring.reverse();
                }
                out[polygon_of[j]].holes.push(ring);
            }
            _ => {
                if area < 0.0 {
                    ring.reverse();
                }
                polygon_of[i] = out.len();
                out.push(Polygon {
                    outer: ring,
                    holes: Vec::new(),
                });
            }
        }
    }
    out
}

/// Triangulates one polygon. Its rings must already be oriented, as
/// [`polygons`] leaves them.
pub fn triangulate_polygon(poly: &Polygon) -> Triangulation {
    let mut points = poly.outer.clone();
    let mut ring: Vec<u32> = (0..points.len() as u32).collect();
    let mut holes: Vec<Vec<u32>> = Vec::new();
    for hole in &poly.holes {
        let start = points.len() as u32;
        points.extend_from_slice(hole);
        holes.push((start..points.len() as u32).collect());
    }
    // Bridge the hole furthest east first; that keeps cuts short and stops
    // later holes having to cut across earlier bridges.
    let max_x = |h: &Vec<u32>| {
        h.iter()
            .map(|&i| points[i as usize].x)
            .fold(f64::NEG_INFINITY, f64::max)
    };
    holes.sort_by(|a, b| max_x(b).total_cmp(&max_x(a)));
    for k in 0..holes.len() {
        if let Some(merged) = bridge(&points, &ring, &holes[k], &holes[k + 1..]) {
            ring = merged;
        }
    }
    let extent = extent(std::slice::from_ref(&poly.outer));
    let triangles = ear_clip(&points, &ring, extent * extent * 1e-14);
    Triangulation { points, triangles }
}

fn cross(a: Point, b: Point, c: Point) -> f64 {
    (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x)
}

/// Width or height of the box around every point, whichever is larger.
fn extent(rings: &[Vec<Point>]) -> f64 {
    let (mut lo, mut hi) = (
        Point::new(f64::INFINITY, f64::INFINITY),
        Point::new(f64::NEG_INFINITY, f64::NEG_INFINITY),
    );
    for p in rings.iter().flatten() {
        if p.x.is_finite() && p.y.is_finite() {
            lo = Point::new(lo.x.min(p.x), lo.y.min(p.y));
            hi = Point::new(hi.x.max(p.x), hi.y.max(p.y));
        }
    }
    (hi.x - lo.x).max(hi.y - lo.y)
}

/// Drops non-finite points, repeated points, the closing point, and points
/// within `tol` of the line through their neighbours (which also removes
/// zero-width spikes).
fn clean_ring(ring: &[Point], tol: f64) -> Vec<Point> {
    let collinear = |a: Point, b: Point, c: Point| {
        let len = a.distance(c);
        len <= tol || cross(a, c, b).abs() / len <= tol
    };
    let mut out: Vec<Point> = Vec::with_capacity(ring.len());
    for &p in ring {
        if !(p.x.is_finite() && p.y.is_finite()) {
            continue;
        }
        if out.last().is_some_and(|q| q.distance(p) <= tol) {
            continue;
        }
        out.push(p);
        while out.len() >= 3 {
            let n = out.len();
            if collinear(out[n - 3], out[n - 2], out[n - 1]) {
                out.remove(n - 2);
            } else {
                break;
            }
        }
    }
    // Around the seam where the ring closes.
    loop {
        let n = out.len();
        if n < 3 {
            break;
        }
        if out[0].distance(out[n - 1]) <= tol || collinear(out[n - 2], out[n - 1], out[0]) {
            out.pop();
        } else if collinear(out[n - 1], out[0], out[1]) {
            out.remove(0);
        } else {
            break;
        }
    }
    out
}

/// Even-odd point in ring test.
fn point_in_ring(ring: &[Point], p: Point) -> bool {
    let mut inside = false;
    let mut j = ring.len() - 1;
    for i in 0..ring.len() {
        let (a, b) = (ring[i], ring[j]);
        if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// True when most of `inner`'s points are inside `outer`. Counting a
/// majority copes with holes that touch or slightly cross their outline.
fn contains(outer: &[Point], inner: &[Point]) -> bool {
    let inside = inner.iter().filter(|&&p| point_in_ring(outer, p)).count();
    inside * 2 > inner.len()
}

fn on_segment(a: Point, b: Point, p: Point) -> bool {
    p.x >= a.x.min(b.x) && p.x <= a.x.max(b.x) && p.y >= a.y.min(b.y) && p.y <= a.y.max(b.y)
}

/// Segment intersection, counting touches.
fn segments_meet(p1: Point, p2: Point, q1: Point, q2: Point) -> bool {
    let d1 = cross(q1, q2, p1);
    let d2 = cross(q1, q2, p2);
    let d3 = cross(p1, p2, q1);
    let d4 = cross(p1, p2, q2);
    if ((d1 > 0.0 && d2 < 0.0) || (d1 < 0.0 && d2 > 0.0))
        && ((d3 > 0.0 && d4 < 0.0) || (d3 < 0.0 && d4 > 0.0))
    {
        return true;
    }
    (d1 == 0.0 && on_segment(q1, q2, p1))
        || (d2 == 0.0 && on_segment(q1, q2, p2))
        || (d3 == 0.0 && on_segment(p1, p2, q1))
        || (d4 == 0.0 && on_segment(p1, p2, q2))
}

/// Whether the direction from `v` to `m` points into the polygon at `v`,
/// for a counter-clockwise ring where `prev` and `next` are `v`'s neighbours.
fn locally_inside(prev: Point, v: Point, next: Point, m: Point) -> bool {
    if cross(prev, v, next) >= 0.0 {
        cross(prev, v, m) >= 0.0 && cross(v, next, m) >= 0.0
    } else {
        cross(prev, v, m) >= 0.0 || cross(v, next, m) >= 0.0
    }
}

/// Whether segment `a`-`b` meets any edge of a ring, ignoring edges that
/// end at `a` or `b`.
fn cuts_ring(points: &[Point], ring: &[u32], a: Point, b: Point) -> bool {
    let n = ring.len();
    (0..n).any(|i| {
        let p = points[ring[i] as usize];
        let q = points[ring[(i + 1) % n] as usize];
        p != a && p != b && q != a && q != b && segments_meet(a, b, p, q)
    })
}

/// Joins a hole into the ring with a two-way cut from the hole's eastmost
/// point to the nearest ring vertex it can see. None if no cut works.
fn bridge(points: &[Point], ring: &[u32], hole: &[u32], pending: &[Vec<u32>]) -> Option<Vec<u32>> {
    let at = |i: u32| points[i as usize];
    let mi = (0..hole.len()).max_by(|&a, &b| {
        let (pa, pb) = (at(hole[a]), at(hole[b]));
        pa.x.total_cmp(&pb.x).then(pb.y.total_cmp(&pa.y))
    })?;
    let m = at(hole[mi]);
    let n = ring.len();
    let mut candidates: Vec<usize> = (0..n).collect();
    candidates.sort_by(|&a, &b| {
        let (da, db) = (at(ring[a]).distance(m), at(ring[b]).distance(m));
        da.total_cmp(&db)
    });
    let c = candidates.into_iter().find(|&c| {
        let v = at(ring[c]);
        locally_inside(at(ring[(c + n - 1) % n]), v, at(ring[(c + 1) % n]), m)
            && !cuts_ring(points, ring, v, m)
            && !cuts_ring(points, hole, v, m)
            && !pending.iter().any(|h| cuts_ring(points, h, v, m))
    })?;
    let mut out = Vec::with_capacity(n + hole.len() + 2);
    out.extend_from_slice(&ring[..=c]);
    out.extend((0..=hole.len()).map(|k| hole[(mi + k) % hole.len()]));
    out.push(ring[c]);
    out.extend_from_slice(&ring[c + 1..]);
    Some(out)
}

/// Clips ears off a counter-clockwise ring (which may visit a point twice,
/// along a bridge). Every pass removes one vertex, so it always ends.
fn ear_clip(points: &[Point], ring: &[u32], area_eps: f64) -> Vec<[u32; 3]> {
    let n = ring.len();
    if n < 3 {
        return Vec::new();
    }
    let at = |k: usize| points[ring[k] as usize];
    let mut prev: Vec<usize> = (0..n).map(|i| (i + n - 1) % n).collect();
    let mut next: Vec<usize> = (0..n).map(|i| (i + 1) % n).collect();
    let mut tris = Vec::with_capacity(n - 2);
    let mut alive = n;
    let mut ear = 0;
    let mut misses = 0;

    let is_ear = |prev: &[usize], next: &[usize], b: usize| {
        let (a, c) = (prev[b], next[b]);
        let (pa, pb, pc) = (at(a), at(b), at(c));
        if cross(pa, pb, pc) <= area_eps {
            return false;
        }
        let (lo_x, hi_x) = (pa.x.min(pb.x).min(pc.x), pa.x.max(pb.x).max(pc.x));
        let (lo_y, hi_y) = (pa.y.min(pb.y).min(pc.y), pa.y.max(pb.y).max(pc.y));
        let mut k = next[c];
        while k != a {
            let q = at(k);
            if q.x >= lo_x
                && q.x <= hi_x
                && q.y >= lo_y
                && q.y <= hi_y
                && q != pa
                && q != pb
                && q != pc
                && cross(pa, pb, q) >= 0.0
                && cross(pb, pc, q) >= 0.0
                && cross(pc, pa, q) >= 0.0
            {
                return false;
            }
            k = next[k];
        }
        true
    };

    while alive > 3 {
        let mut clip = None;
        if is_ear(&prev, &next, ear) {
            clip = Some((ear, true));
        } else {
            ear = next[ear];
            misses += 1;
            if misses >= alive {
                // No clean ear left: the ring is broken somewhere. Drop a
                // flat vertex if there is one, otherwise clip the first
                // convex vertex anyway.
                let mut k = ear;
                let mut flat = None;
                let mut convex = None;
                for _ in 0..alive {
                    let turn = cross(at(prev[k]), at(k), at(next[k]));
                    if turn.abs() <= area_eps {
                        flat = Some(k);
                        break;
                    }
                    if turn > 0.0 && convex.is_none() {
                        convex = Some(k);
                    }
                    k = next[k];
                }
                clip = Some(match (flat, convex) {
                    (Some(k), _) => (k, false),
                    (None, Some(k)) => (k, true),
                    (None, None) => (ear, false),
                });
            }
        }
        if let Some((k, emit)) = clip {
            let (a, c) = (prev[k], next[k]);
            if emit && cross(at(a), at(k), at(c)) > 0.0 {
                tris.push([ring[a], ring[k], ring[c]]);
            }
            next[a] = c;
            prev[c] = a;
            alive -= 1;
            ear = c;
            misses = 0;
        }
    }
    let (a, c) = (prev[ear], next[ear]);
    if cross(at(a), at(ear), at(c)) > area_eps {
        tris.push([ring[a], ring[ear], ring[c]]);
    }
    tris
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ring(coords: &[(f64, f64)]) -> Vec<Point> {
        coords.iter().map(|&(x, y)| Point::new(x, y)).collect()
    }

    fn square(x: f64, y: f64, size: f64) -> Vec<Point> {
        ring(&[(x, y), (x + size, y), (x + size, y + size), (x, y + size)])
    }

    fn all_ccw(t: &Triangulation) -> bool {
        t.triangles.iter().all(|tri| {
            let [a, b, c] = tri.map(|i| t.points[i as usize]);
            cross(a, b, c) > 0.0
        })
    }

    fn assert_area(t: &Triangulation, expected: f64) {
        assert!(
            (t.area() - expected).abs() < 1e-6 * expected.max(1.0),
            "area {} expected {expected}",
            t.area()
        );
        assert!(all_ccw(t));
    }

    #[test]
    fn square_in_either_winding() {
        let t = triangulate(&[square(0.0, 0.0, 2.0)]);
        assert_eq!(t.triangles.len(), 2);
        assert_area(&t, 4.0);
        let mut cw = square(0.0, 0.0, 2.0);
        cw.reverse();
        assert_area(&triangulate(&[cw]), 4.0);
    }

    #[test]
    fn concave_shapes() {
        // An L and a comb.
        let l = ring(&[
            (0.0, 0.0),
            (3.0, 0.0),
            (3.0, 1.0),
            (1.0, 1.0),
            (1.0, 3.0),
            (0.0, 3.0),
        ]);
        assert_area(&triangulate(&[l]), 5.0);
        let mut comb = vec![Point::new(0.0, 0.0), Point::new(10.0, 0.0)];
        for i in (0..5).rev() {
            let x = i as f64 * 2.0;
            comb.extend(ring(&[
                (x + 2.0, 5.0),
                (x + 1.5, 5.0),
                (x + 1.5, 1.0),
                (x, 1.0),
            ]));
        }
        assert_area(&triangulate(&[comb]), 10.0 + 5.0 * 0.5 * 4.0);
    }

    #[test]
    fn holes_in_any_winding() {
        let outer = square(0.0, 0.0, 10.0);
        let hole_a = square(2.0, 2.0, 2.0);
        let mut hole_b = square(6.0, 5.0, 3.0);
        hole_b.reverse();
        let t = triangulate(&[outer, hole_a, hole_b]);
        assert_area(&t, 100.0 - 4.0 - 9.0);
    }

    #[test]
    fn hole_beside_a_concave_notch() {
        // The nearest outer vertex to the hole is round a corner it can't see.
        let outer = ring(&[
            (0.0, 0.0),
            (10.0, 0.0),
            (10.0, 10.0),
            (6.0, 10.0),
            (6.0, 4.0),
            (5.0, 4.0),
            (5.0, 10.0),
            (0.0, 10.0),
        ]);
        let hole = square(6.5, 6.0, 1.0);
        let area = 100.0 - 6.0 - 1.0;
        assert_area(&triangulate(&[outer, hole]), area);
    }

    #[test]
    fn messy_rings() {
        // Closing point, repeats and points along straight edges.
        let messy = ring(&[
            (0.0, 0.0),
            (0.0, 0.0),
            (1.0, 0.0),
            (2.0, 1e-9),
            (4.0, 0.0),
            (4.0, 4.0),
            (4.0, 4.0),
            (2.0, 4.0),
            (0.0, 4.0),
            (0.0, 2.0),
            (0.0, 0.0),
        ]);
        let t = triangulate(&[messy]);
        assert_eq!(t.triangles.len(), 2);
        assert_area(&t, 16.0);
    }

    #[test]
    fn islands_and_nesting() {
        // Two separate squares, and an island inside a hole.
        let t = triangulate(&[square(0.0, 0.0, 1.0), square(5.0, 0.0, 2.0)]);
        assert_area(&t, 5.0);
        let polys = polygons(&[
            square(0.0, 0.0, 10.0),
            square(2.0, 2.0, 6.0),
            square(4.0, 4.0, 2.0),
        ]);
        assert_eq!(polys.len(), 2);
        assert_eq!(polys[0].holes.len(), 1);
        assert!(signed_area(&polys[0].holes[0]) < 0.0);
        let t = triangulate(&[
            square(0.0, 0.0, 10.0),
            square(2.0, 2.0, 6.0),
            square(4.0, 4.0, 2.0),
        ]);
        assert_area(&t, 100.0 - 36.0 + 4.0);
    }

    #[test]
    fn hole_touching_outline() {
        let outer = square(0.0, 0.0, 4.0);
        let hole = ring(&[(0.0, 1.0), (2.0, 1.0), (2.0, 3.0), (0.0, 3.0)]);
        let t = triangulate(&[outer, hole]);
        assert!(all_ccw(&t));
        assert!(t.area() <= 16.0 + 1e-9);
    }

    #[test]
    fn broken_input_never_panics() {
        assert!(triangulate(&[]).triangles.is_empty());
        assert!(
            triangulate(&[ring(&[(0.0, 0.0), (1.0, 1.0)])])
                .triangles
                .is_empty()
        );
        assert!(
            triangulate(&[ring(&[(0.0, 0.0), (1.0, 1.0), (2.0, 2.0)])])
                .triangles
                .is_empty()
        );
        assert!(
            triangulate(&[ring(&[(f64::NAN, 0.0), (1.0, 1.0), (2.0, 0.0)])])
                .triangles
                .is_empty()
        );
        // A bow tie crosses itself; any answer will do as long as it ends.
        let bow = ring(&[(0.0, 0.0), (2.0, 2.0), (2.0, 0.0), (0.0, 2.0)]);
        let t = triangulate(&[bow]);
        assert!(all_ccw(&t));
        // A hole outside its outline becomes an island instead.
        let t = triangulate(&[square(0.0, 0.0, 1.0), square(3.0, 0.0, 1.0)]);
        assert_area(&t, 2.0);
    }

    #[test]
    fn star_with_many_points() {
        let n = 400;
        let star: Vec<Point> = (0..n)
            .map(|i| {
                let a = i as f64 / n as f64 * std::f64::consts::TAU;
                let r = if i % 2 == 0 { 10.0 } else { 6.0 };
                Point::new(r * a.cos(), r * a.sin())
            })
            .collect();
        let area = signed_area(&star);
        let t = triangulate(&[star, square(-1.0, -1.0, 2.0)]);
        assert_eq!(t.triangles.len(), n + 4 + 2 - 2);
        assert_area(&t, area - 4.0);
    }
}
