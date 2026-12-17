//! Measuring, cutting and offsetting flattened lines.

use contour_map::Point;

/// A flattened line with cumulative distances, for walking along it.
pub struct Polyline {
    pub points: Vec<Point>,
    dist: Vec<f64>,
}

impl Polyline {
    pub fn new(points: Vec<Point>) -> Self {
        let mut dist = Vec::with_capacity(points.len());
        let mut total = 0.0;
        for (i, p) in points.iter().enumerate() {
            if i > 0 {
                total += points[i - 1].distance(*p);
            }
            dist.push(total);
        }
        Polyline { points, dist }
    }

    pub fn length(&self) -> f64 {
        self.dist.last().copied().unwrap_or(0.0)
    }

    fn segment_at(&self, d: f64) -> usize {
        match self
            .dist
            .binary_search_by(|v| v.partial_cmp(&d).unwrap_or(std::cmp::Ordering::Less))
        {
            Ok(i) => i.min(self.points.len().saturating_sub(2)),
            Err(i) => i.saturating_sub(1).min(self.points.len().saturating_sub(2)),
        }
    }

    /// Position and direction (radians, counter-clockwise from east) at a
    /// distance along the line.
    pub fn at(&self, d: f64) -> (Point, f64) {
        if self.points.len() < 2 {
            return (self.points.first().copied().unwrap_or_default(), 0.0);
        }
        let d = d.clamp(0.0, self.length());
        let i = self.segment_at(d);
        let (a, b) = (self.points[i], self.points[i + 1]);
        let seg = self.dist[i + 1] - self.dist[i];
        let t = if seg > 0.0 {
            (d - self.dist[i]) / seg
        } else {
            0.0
        };
        let dir = b - a;
        (a.lerp(b, t), dir.y.atan2(dir.x))
    }

    /// The part of the line between two distances.
    pub fn cut(&self, from: f64, to: f64) -> Vec<Point> {
        if self.points.len() < 2 || to <= from {
            return Vec::new();
        }
        let mut out = vec![self.at(from).0];
        for (i, &d) in self.dist.iter().enumerate() {
            if d > from && d < to {
                out.push(self.points[i]);
            }
        }
        out.push(self.at(to).0);
        out
    }
}

/// Moves a line sideways. Positive `by` moves it to the left of the
/// direction of travel. Joins are mitred, with a limit so sharp corners
/// don't shoot off.
pub fn offset(points: &[Point], by: f64) -> Vec<Point> {
    let n = points.len();
    if n < 2 {
        return points.to_vec();
    }
    let normal = |a: Point, b: Point| {
        let d = b - a;
        let len = d.length();
        if len == 0.0 {
            Point::default()
        } else {
            Point::new(-d.y / len, d.x / len)
        }
    };
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let prev = (i > 0).then(|| normal(points[i - 1], points[i]));
        let next = (i + 1 < n).then(|| normal(points[i], points[i + 1]));
        let dir = match (prev, next) {
            (Some(a), Some(b)) => {
                let sum = a + b;
                let len = sum.length();
                if len < 1e-9 {
                    a
                } else {
                    let m = sum * (1.0 / len);
                    let cos = m.x * a.x + m.y * a.y;
                    // Limit the miter to 4x the offset.
                    m * (1.0 / cos.max(0.25))
                }
            }
            (Some(a), None) => a,
            (None, Some(b)) => b,
            (None, None) => Point::default(),
        };
        out.push(points[i] + dir * by);
    }
    out
}

/// Fits an OCAD dash pattern to a line of length `length`: an end dash, then
/// alternating gaps and main dashes, then an end dash, all stretched to fit.
/// Returns (start, end) distance pairs for each dash.
pub fn fit_dashes(length: f64, main: f64, end: f64, gap: f64) -> Vec<(f64, f64)> {
    let end = if end > 0.0 { end } else { main };
    if main <= 0.0 || gap <= 0.0 || length < 2.0 * end + gap {
        return vec![(0.0, length)];
    }
    let n = ((length - 2.0 * end - gap) / (main + gap)).round().max(0.0) as usize;
    let total = 2.0 * end + n as f64 * main + (n + 1) as f64 * gap;
    let k = length / total;
    let mut out = Vec::with_capacity(n + 2);
    let mut d = 0.0;
    out.push((d, d + end * k));
    d += (end + gap) * k;
    for _ in 0..n {
        out.push((d, d + main * k));
        d += (main + gap) * k;
    }
    out.push((d, length));
    out
}

/// Splits each dash in two around a centred secondary gap.
pub fn split_dashes(dashes: &[(f64, f64)], sec_gap: f64) -> Vec<(f64, f64)> {
    let mut out = Vec::with_capacity(dashes.len() * 2);
    for &(a, b) in dashes {
        let mid = (a + b) / 2.0;
        if b - a > sec_gap * 1.5 {
            out.push((a, mid - sec_gap / 2.0));
            out.push((mid + sec_gap / 2.0, b));
        } else {
            out.push((a, b));
        }
    }
    out
}

/// Distances at which OCAD puts symbols along a solid line: the line is cut
/// into pieces of `main` with `end` pieces at both ends, stretched to fit,
/// and a symbol goes at each cut.
pub fn symbol_spots(length: f64, main: f64, end: f64) -> Vec<f64> {
    if main <= 0.0 || length <= 0.0 {
        return vec![length / 2.0];
    }
    let pieces_len = length - 2.0 * end;
    let n = (pieces_len / main).round().max(0.0) as usize;
    if n == 0 {
        return vec![length / 2.0];
    }
    let k = length / (2.0 * end + n as f64 * main);
    let mut out = Vec::with_capacity(n + 1);
    let mut d = end * k;
    for i in 0..=n {
        let at_end = (i == 0 || i == n) && end <= 0.0;
        if !at_end {
            out.push(d);
        }
        d += main * k;
    }
    if out.is_empty() {
        out.push(length / 2.0);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn walking() {
        let pl = Polyline::new(vec![
            Point::new(0.0, 0.0),
            Point::new(10.0, 0.0),
            Point::new(10.0, 10.0),
        ]);
        assert_eq!(pl.length(), 20.0);
        let (p, a) = pl.at(15.0);
        assert_eq!(p, Point::new(10.0, 5.0));
        assert!((a - std::f64::consts::FRAC_PI_2).abs() < 1e-9);
        assert_eq!(pl.cut(5.0, 15.0).len(), 3);
    }

    #[test]
    fn dashes_fill_the_line() {
        let d = fit_dashes(100.0, 4.0, 2.0, 1.0);
        assert_eq!(d.first().unwrap().0, 0.0);
        assert_eq!(d.last().unwrap().1, 100.0);
        assert!(d.windows(2).all(|w| w[0].1 < w[1].0));
    }

    #[test]
    fn offset_square_corner() {
        let o = offset(
            &[
                Point::new(0.0, 0.0),
                Point::new(10.0, 0.0),
                Point::new(10.0, 10.0),
            ],
            1.0,
        );
        assert_eq!(o[0], Point::new(0.0, 1.0));
        assert!((o[1].x - 9.0).abs() < 1e-9 && (o[1].y - 1.0).abs() < 1e-9);
    }

    #[test]
    fn spots() {
        assert_eq!(symbol_spots(10.0, 5.0, 0.0), vec![5.0]);
        assert_eq!(symbol_spots(12.0, 5.0, 1.0).len(), 3);
    }
}
