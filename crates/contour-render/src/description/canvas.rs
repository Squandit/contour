//! Black ink on a white pixmap, in pixel coordinates (y down).

use tiny_skia as sk;

pub(super) struct Canvas<'a> {
    pub pixmap: &'a mut sk::Pixmap,
    paint: sk::Paint<'static>,
}

impl<'a> Canvas<'a> {
    pub fn new(pixmap: &'a mut sk::Pixmap) -> Self {
        let mut paint = sk::Paint::default();
        paint.set_color_rgba8(0, 0, 0, 255);
        paint.anti_alias = true;
        Canvas { pixmap, paint }
    }

    fn path(pts: &[(f32, f32)], close: bool) -> Option<sk::Path> {
        let (first, rest) = pts.split_first()?;
        let mut pb = sk::PathBuilder::new();
        pb.move_to(first.0, first.1);
        for p in rest {
            pb.line_to(p.0, p.1);
        }
        if close {
            pb.close();
        }
        pb.finish()
    }

    fn stroke(width: f32) -> sk::Stroke {
        sk::Stroke {
            width,
            line_cap: sk::LineCap::Round,
            line_join: sk::LineJoin::Round,
            ..sk::Stroke::default()
        }
    }

    /// A stroked polyline, or polygon outline when `close`.
    pub fn line(&mut self, pts: &[(f32, f32)], width: f32, close: bool) {
        if let Some(path) = Self::path(pts, close) {
            self.pixmap.stroke_path(
                &path,
                &self.paint,
                &Self::stroke(width),
                sk::Transform::identity(),
                None,
            );
        }
    }

    /// A straight line with square ends, for the grid.
    pub fn rule(&mut self, a: (f32, f32), b: (f32, f32), width: f32) {
        if let Some(path) = Self::path(&[a, b], false) {
            let st = sk::Stroke {
                width,
                line_cap: sk::LineCap::Square,
                ..sk::Stroke::default()
            };
            self.pixmap
                .stroke_path(&path, &self.paint, &st, sk::Transform::identity(), None);
        }
    }

    pub fn fill(&mut self, pts: &[(f32, f32)]) {
        if let Some(path) = Self::path(pts, true) {
            self.pixmap.fill_path(
                &path,
                &self.paint,
                sk::FillRule::Winding,
                sk::Transform::identity(),
                None,
            );
        }
    }

    pub fn disc(&mut self, c: (f32, f32), r: f32) {
        if let Some(path) = sk::PathBuilder::from_circle(c.0, c.1, r) {
            self.pixmap.fill_path(
                &path,
                &self.paint,
                sk::FillRule::Winding,
                sk::Transform::identity(),
                None,
            );
        }
    }

    pub fn ring(&mut self, c: (f32, f32), r: f32, width: f32) {
        if let Some(path) = sk::PathBuilder::from_circle(c.0, c.1, r) {
            self.pixmap.stroke_path(
                &path,
                &self.paint,
                &Self::stroke(width),
                sk::Transform::identity(),
                None,
            );
        }
    }
}
