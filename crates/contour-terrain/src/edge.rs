//! The edge of the world: where the runner stops, an invisible wall round
//! the part of the map that is drawn.

use contour_map::{Point, Rect};

/// The area the runner's centre may be in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Edge {
    pub area: Rect,
}

impl Edge {
    /// The box of what the map draws (`drawn`, ground metres), kept inside
    /// the ground the height grid covers, and pulled in by `margin`
    /// metres. A map with nothing drawn, or a box too small to pull in,
    /// falls back to the height grid itself.
    pub fn new(drawn: Rect, ground: Rect, margin: f64) -> Self {
        let both = Rect {
            min: Point::new(drawn.min.x.max(ground.min.x), drawn.min.y.max(ground.min.y)),
            max: Point::new(drawn.max.x.min(ground.max.x), drawn.max.y.min(ground.max.y)),
        };
        let pulled = Rect {
            min: Point::new(both.min.x + margin, both.min.y + margin),
            max: Point::new(both.max.x - margin, both.max.y - margin),
        };
        let area = if drawn.is_empty() || pulled.is_empty() {
            ground
        } else {
            pulled
        };
        Edge { area }
    }

    /// Brings `p` back inside, axis by axis, so a runner pushing at the
    /// edge at an angle slides along it like a wall. The flag says the
    /// edge was hit.
    pub fn keep_inside(&self, p: Point) -> (Point, bool) {
        let a = &self.area;
        let inside = Point::new(p.x.clamp(a.min.x, a.max.x), p.y.clamp(a.min.y, a.max.y));
        (inside, inside != p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Rect {
        Rect {
            min: Point::new(x0, y0),
            max: Point::new(x1, y1),
        }
    }

    #[test]
    fn stops_and_slides() {
        let ground = rect(0.0, 0.0, 100.0, 100.0);
        let edge = Edge::new(rect(10.0, 10.0, 90.0, 60.0), ground, 1.0);
        assert_eq!(edge.area, rect(11.0, 11.0, 89.0, 59.0));
        // Inside: untouched.
        let inside = Point::new(50.0, 30.0);
        assert_eq!(edge.keep_inside(inside), (inside, false));
        // Pushing east and a little north past the east edge: x is
        // stopped, y goes on (sliding along the wall).
        let (p, hit) = edge.keep_inside(Point::new(95.0, 40.0));
        assert!(hit);
        assert_eq!(p, Point::new(89.0, 40.0));
        // A corner stops both.
        let (p, hit) = edge.keep_inside(Point::new(0.0, 99.0));
        assert!(hit);
        assert_eq!(p, Point::new(11.0, 59.0));
    }

    #[test]
    fn never_beyond_the_height_grid() {
        // Drawing reaches past the grid on the west and south.
        let ground = rect(0.0, 0.0, 100.0, 100.0);
        let edge = Edge::new(rect(-50.0, -50.0, 40.0, 40.0), ground, 1.0);
        assert_eq!(edge.area, rect(1.0, 1.0, 39.0, 39.0));
    }

    #[test]
    fn falls_back_to_the_grid() {
        let ground = rect(0.0, 0.0, 100.0, 100.0);
        assert_eq!(Edge::new(Rect::empty(), ground, 1.0).area, ground);
        // Smaller than the margin.
        let sliver = rect(5.0, 5.0, 5.5, 50.0);
        assert_eq!(Edge::new(sliver, ground, 1.0).area, ground);
    }
}
