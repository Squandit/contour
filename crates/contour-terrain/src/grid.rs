//! A regular grid over the ground, in metres with y pointing north.

use contour_map::Point;

#[derive(Clone, Debug, PartialEq)]
pub struct Grid<T> {
    /// Ground position of cell (0, 0)'s centre.
    pub origin: Point,
    /// Cell size in metres.
    pub cell: f64,
    pub width: usize,
    pub height: usize,
    pub data: Vec<T>,
}

impl<T: Clone> Grid<T> {
    pub fn new(origin: Point, cell: f64, width: usize, height: usize, fill: T) -> Self {
        Grid {
            origin,
            cell,
            width,
            height,
            data: vec![fill; width * height],
        }
    }

    pub fn get(&self, x: usize, y: usize) -> &T {
        &self.data[y * self.width + x]
    }

    pub fn set(&mut self, x: usize, y: usize, v: T) {
        self.data[y * self.width + x] = v;
    }

    /// Ground position of a cell centre.
    pub fn position(&self, x: usize, y: usize) -> Point {
        Point::new(
            self.origin.x + x as f64 * self.cell,
            self.origin.y + y as f64 * self.cell,
        )
    }

    /// Fractional cell coordinates of a ground position.
    pub fn cell_coords(&self, p: Point) -> (f64, f64) {
        (
            (p.x - self.origin.x) / self.cell,
            (p.y - self.origin.y) / self.cell,
        )
    }

    /// The cell containing a ground position, if it's inside the grid.
    pub fn cell_at(&self, p: Point) -> Option<(usize, usize)> {
        let (fx, fy) = self.cell_coords(p);
        let (x, y) = (fx.round(), fy.round());
        (x >= 0.0 && y >= 0.0 && (x as usize) < self.width && (y as usize) < self.height)
            .then_some((x as usize, y as usize))
    }
}

impl Grid<f32> {
    /// Bilinear sample at a ground position, clamped to the edges.
    pub fn sample(&self, p: Point) -> f32 {
        let (fx, fy) = self.cell_coords(p);
        let fx = fx.clamp(0.0, (self.width - 1) as f64);
        let fy = fy.clamp(0.0, (self.height - 1) as f64);
        let (x0, y0) = (fx.floor() as usize, fy.floor() as usize);
        let (x1, y1) = ((x0 + 1).min(self.width - 1), (y0 + 1).min(self.height - 1));
        let (tx, ty) = ((fx - x0 as f64) as f32, (fy - y0 as f64) as f32);
        let a = self.get(x0, y0) * (1.0 - tx) + self.get(x1, y0) * tx;
        let b = self.get(x0, y1) * (1.0 - tx) + self.get(x1, y1) * tx;
        a * (1.0 - ty) + b * ty
    }

    pub fn min_max(&self) -> (f32, f32) {
        self.data
            .iter()
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), &v| {
                (lo.min(v), hi.max(v))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bilinear() {
        let mut g = Grid::new(Point::new(0.0, 0.0), 1.0, 2, 2, 0.0f32);
        g.set(1, 0, 1.0);
        g.set(1, 1, 1.0);
        assert!((g.sample(Point::new(0.5, 0.5)) - 0.5).abs() < 1e-6);
        assert_eq!(g.cell_at(Point::new(0.9, 0.2)), Some((1, 0)));
        assert_eq!(g.cell_at(Point::new(-2.0, 0.0)), None);
    }
}
