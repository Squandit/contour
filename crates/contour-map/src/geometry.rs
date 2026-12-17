//! Paths and points in paper millimetres, with y pointing to map north.

use std::ops::{Add, Mul, Sub};

/// A point on the map sheet in millimetres. `y` grows towards north.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

impl Point {
    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }

    pub fn length(self) -> f64 {
        self.x.hypot(self.y)
    }

    pub fn distance(self, other: Point) -> f64 {
        (other - self).length()
    }

    /// Rotates counter-clockwise around the origin.
    pub fn rotated(self, angle: f64) -> Point {
        let (sin, cos) = angle.sin_cos();
        Point::new(self.x * cos - self.y * sin, self.x * sin + self.y * cos)
    }

    pub fn lerp(self, other: Point, t: f64) -> Point {
        self + (other - self) * t
    }
}

impl Add for Point {
    type Output = Point;
    fn add(self, rhs: Point) -> Point {
        Point::new(self.x + rhs.x, self.y + rhs.y)
    }
}

impl Sub for Point {
    type Output = Point;
    fn sub(self, rhs: Point) -> Point {
        Point::new(self.x - rhs.x, self.y - rhs.y)
    }
}

impl Mul<f64> for Point {
    type Output = Point;
    fn mul(self, rhs: f64) -> Point {
        Point::new(self.x * rhs, self.y * rhs)
    }
}

/// An axis-aligned rectangle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub min: Point,
    pub max: Point,
}

impl Rect {
    pub fn empty() -> Self {
        Rect {
            min: Point::new(f64::INFINITY, f64::INFINITY),
            max: Point::new(f64::NEG_INFINITY, f64::NEG_INFINITY),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.min.x > self.max.x || self.min.y > self.max.y
    }

    pub fn include(&mut self, p: Point) {
        self.min.x = self.min.x.min(p.x);
        self.min.y = self.min.y.min(p.y);
        self.max.x = self.max.x.max(p.x);
        self.max.y = self.max.y.max(p.y);
    }

    pub fn union(&mut self, other: &Rect) {
        if !other.is_empty() {
            self.include(other.min);
            self.include(other.max);
        }
    }

    pub fn width(&self) -> f64 {
        self.max.x - self.min.x
    }

    pub fn height(&self) -> f64 {
        self.max.y - self.min.y
    }

    pub fn contains(&self, p: Point) -> bool {
        p.x >= self.min.x && p.x <= self.max.x && p.y >= self.min.y && p.y <= self.max.y
    }

    pub fn grown(&self, by: f64) -> Rect {
        Rect {
            min: Point::new(self.min.x - by, self.min.y - by),
            max: Point::new(self.max.x + by, self.max.y + by),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Segment {
    Line(Point),
    /// Cubic Bézier: two control points, then the end point.
    Cubic(Point, Point, Point),
}

impl Segment {
    pub fn end(&self) -> Point {
        match *self {
            Segment::Line(p) | Segment::Cubic(_, _, p) => p,
        }
    }
}

/// One connected run of segments. Closed sub-paths end where they start.
#[derive(Clone, Debug, PartialEq)]
pub struct SubPath {
    pub start: Point,
    pub segments: Vec<Segment>,
    pub closed: bool,
}

impl SubPath {
    pub fn new(start: Point) -> Self {
        SubPath {
            start,
            segments: Vec::new(),
            closed: false,
        }
    }

    pub fn end(&self) -> Point {
        self.segments.last().map_or(self.start, Segment::end)
    }

    /// Turns curves into straight pieces no further than `tolerance` mm
    /// from the true curve.
    pub fn flatten(&self, tolerance: f64) -> Vec<Point> {
        let mut out = vec![self.start];
        let mut current = self.start;
        for seg in &self.segments {
            match *seg {
                Segment::Line(p) => out.push(p),
                Segment::Cubic(c1, c2, p) => {
                    // The control polygon length bounds the curve length, which
                    // gives a cheap, safe step count.
                    let hull = current.distance(c1) + c1.distance(c2) + c2.distance(p);
                    let steps = ((hull / tolerance.max(1e-6)).sqrt().ceil() as usize).clamp(1, 256);
                    for i in 1..=steps {
                        let t = i as f64 / steps as f64;
                        out.push(cubic_at(current, c1, c2, p, t));
                    }
                }
            }
            current = seg.end();
        }
        if self.closed && out.len() > 1 && out[0] != *out.last().unwrap() {
            out.push(out[0]);
        }
        out
    }

    pub fn bounds(&self) -> Rect {
        let mut r = Rect::empty();
        r.include(self.start);
        for seg in &self.segments {
            match *seg {
                Segment::Line(p) => r.include(p),
                Segment::Cubic(c1, c2, p) => {
                    r.include(c1);
                    r.include(c2);
                    r.include(p);
                }
            }
        }
        r
    }
}

pub fn cubic_at(p0: Point, c1: Point, c2: Point, p3: Point, t: f64) -> Point {
    let u = 1.0 - t;
    p0 * (u * u * u) + c1 * (3.0 * u * u * t) + c2 * (3.0 * u * t * t) + p3 * (t * t * t)
}

/// A line or area outline. For areas, the first sub-path is the outer
/// boundary and any others are holes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Path {
    pub subpaths: Vec<SubPath>,
}

impl Path {
    pub fn bounds(&self) -> Rect {
        let mut r = Rect::empty();
        for sp in &self.subpaths {
            r.union(&sp.bounds());
        }
        r
    }

    pub fn is_empty(&self) -> bool {
        self.subpaths.is_empty()
    }

    /// Total length of the flattened path in mm.
    pub fn length(&self, tolerance: f64) -> f64 {
        self.subpaths
            .iter()
            .map(|sp| polyline_length(&sp.flatten(tolerance)))
            .sum()
    }
}

pub fn polyline_length(points: &[Point]) -> f64 {
    points.windows(2).map(|w| w[0].distance(w[1])).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flatten_straight_and_curved() {
        let mut sp = SubPath::new(Point::new(0.0, 0.0));
        sp.segments.push(Segment::Line(Point::new(10.0, 0.0)));
        sp.segments.push(Segment::Cubic(
            Point::new(15.0, 0.0),
            Point::new(20.0, 5.0),
            Point::new(20.0, 10.0),
        ));
        let pts = sp.flatten(0.01);
        assert_eq!(pts[0], Point::new(0.0, 0.0));
        assert_eq!(pts[1], Point::new(10.0, 0.0));
        assert_eq!(*pts.last().unwrap(), Point::new(20.0, 10.0));
        assert!(pts.len() > 5);
    }

    #[test]
    fn closed_subpath_returns_to_start() {
        let mut sp = SubPath::new(Point::new(0.0, 0.0));
        sp.segments.push(Segment::Line(Point::new(1.0, 0.0)));
        sp.segments.push(Segment::Line(Point::new(1.0, 1.0)));
        sp.closed = true;
        let pts = sp.flatten(0.1);
        assert_eq!(pts.first(), pts.last());
    }

    #[test]
    fn rotation_is_counter_clockwise() {
        let p = Point::new(1.0, 0.0).rotated(std::f64::consts::FRAC_PI_2);
        assert!((p.x).abs() < 1e-12 && (p.y - 1.0).abs() < 1e-12);
    }
}
