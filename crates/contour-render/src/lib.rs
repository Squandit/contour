//! Draws maps to images the way OCAD prints them.
//!
//! Every map object is broken into simple fills and strokes, each tagged
//! with its colour. They are then drawn colour by colour from the bottom of
//! the colour table to the top, which is what makes black sit on brown and
//! roads cut through vegetation.

mod course;
mod description;
mod icon;
mod overlay;
mod polyline;
mod route;
mod sheet_spans;

use std::f64::consts::TAU;

use contour_map::geometry::{Rect, Segment, SubPath};
use contour_map::symbol::{
    AreaSymbol, DoubleMode, ElementShape, LineCap, LineJoin, LineSymbol, PointSymbol, Stroke,
};
use contour_map::{ColorId, Geometry, Map, Path, Point, SymbolKind};
use tiny_skia as sk;

pub use course::{COURSE_PURPLE, draw_course};
pub use description::{
    SYMBOL_TABLE, SheetOptions, SymbolColumn, SymbolEntry, draw_line_symbol, draw_sheet,
    draw_symbol, sheet_rows, sheet_size, symbol_is_known,
};
pub use icon::symbol_icon;
pub use overlay::{
    HATCH_SPACING, NumberBox, all_controls_lines, circle_line, control_lines, control_numbers,
    control_radius, course_lines, digit_lines, leg_line, number_centre, number_half_size,
    out_of_bounds_lines,
};
use polyline::{Polyline, fit_dashes, offset, split_dashes, symbol_spots};
pub use route::draw_route;
pub use sheet_spans::{RowSpan, SheetSpans, sheet_spans};

/// What part of the map to draw and how big.
#[derive(Clone, Copy, Debug)]
pub struct View {
    /// Area of the map sheet to draw, in paper mm.
    pub area: Rect,
    /// Output pixels per paper millimetre. 11.8 is about 300 dpi.
    pub pixels_per_mm: f64,
}

impl View {
    /// Fits the whole terrain with a small margin.
    pub fn fit(map: &Map, pixels_per_mm: f64) -> Self {
        View {
            area: map.terrain_bounds().grown(5.0),
            pixels_per_mm,
        }
    }

    pub fn size(&self) -> (u32, u32) {
        (
            (self.area.width() * self.pixels_per_mm).ceil().max(1.0) as u32,
            (self.area.height() * self.pixels_per_mm).ceil().max(1.0) as u32,
        )
    }

    /// Paper mm to pixel coordinates (y down).
    pub fn to_px(&self, p: Point) -> (f32, f32) {
        (
            ((p.x - self.area.min.x) * self.pixels_per_mm) as f32,
            ((self.area.max.y - p.y) * self.pixels_per_mm) as f32,
        )
    }

    fn px_len(&self, mm: f64) -> f32 {
        (mm * self.pixels_per_mm) as f32
    }

    /// Curve flattening tolerance in mm: a quarter of a pixel.
    fn tolerance(&self) -> f64 {
        0.25 / self.pixels_per_mm
    }
}

#[derive(Clone, Debug, Default)]
pub struct RenderOptions {
    /// Symbol numbers (major part) to leave out.
    pub hide_major: Vec<u32>,
    /// Leave out purple course-setting symbols stored in the map file.
    pub hide_course_overprint: bool,
}

impl RenderOptions {
    /// Hides the purple course-setting symbols (701 to 706) that some map
    /// files carry, since courses come from the course file instead.
    pub fn without_course_symbols() -> Self {
        RenderOptions {
            hide_major: Vec::new(),
            hide_course_overprint: true,
        }
    }
}

/// Draws the map to a new white image.
pub fn render_map(map: &Map, view: &View, options: &RenderOptions) -> sk::Pixmap {
    let (w, h) = view.size();
    let mut pixmap = sk::Pixmap::new(w, h).expect("image size is not zero");
    pixmap.fill(sk::Color::WHITE);

    let mut ops = Ops {
        view,
        list: Vec::new(),
    };
    let visible = view.area.grown(10.0);
    for obj in &map.objects {
        let sym = map.symbol(obj.symbol);
        if sym.hidden
            || options.hide_major.contains(&sym.code.major)
            || (options.hide_course_overprint && map.is_course_overprint(obj.symbol))
        {
            continue;
        }
        match (&sym.kind, &obj.geometry) {
            (SymbolKind::Point(ps), Geometry::Point(p)) => {
                if visible.contains(*p) {
                    let angle = if ps.rotatable { obj.angle } else { 0.0 };
                    ops.point_symbol(ps, *p, angle);
                }
            }
            (SymbolKind::Line(ls), Geometry::Path(path)) => {
                if overlaps(&path.bounds(), &visible) {
                    for sp in &path.subpaths {
                        ops.line_symbol(ls, sp);
                    }
                }
            }
            (SymbolKind::Area(area), Geometry::Path(path))
                if overlaps(&path.bounds(), &visible) =>
            {
                ops.area_symbol(map, area, path, obj.angle);
            }
            _ => {}
        }
    }

    // Bottom colour first. Within a colour, keep file order.
    ops.list
        .sort_by(|a, b| b.color.cmp(&a.color).then(a.seq.cmp(&b.seq)));
    for op in &ops.list {
        let Some(color) = map.color(op.color) else {
            continue;
        };
        let [r, g, b, a] = color.rgba();
        let mut paint = sk::Paint::default();
        paint.set_color_rgba8(r, g, b, a);
        paint.anti_alias = true;
        draw(&mut pixmap, &op.kind, &paint);
    }
    pixmap
}

fn overlaps(a: &Rect, b: &Rect) -> bool {
    !a.is_empty()
        && a.min.x <= b.max.x
        && a.max.x >= b.min.x
        && a.min.y <= b.max.y
        && a.max.y >= b.min.y
}

enum OpKind {
    Fill(sk::Path),
    Stroke(sk::Path, sk::Stroke),
    /// Fills and strokes clipped to an area outline. `origin` is the
    /// top-left pixel of `clip`'s bounds.
    Clipped {
        clip: sk::Path,
        inner: Vec<OpKind>,
    },
}

struct Op {
    color: ColorId,
    seq: usize,
    kind: OpKind,
}

struct Ops<'a> {
    view: &'a View,
    list: Vec<Op>,
}

impl Ops<'_> {
    fn push(&mut self, color: ColorId, kind: OpKind) {
        let seq = self.list.len();
        self.list.push(Op { color, seq, kind });
    }

    fn stroke_style(&self, width: f64, cap: LineCap, join: LineJoin) -> sk::Stroke {
        sk::Stroke {
            width: self.view.px_len(width).max(0.01),
            line_cap: match cap {
                LineCap::Flat => sk::LineCap::Butt,
                LineCap::Round | LineCap::Pointed => sk::LineCap::Round,
            },
            line_join: match join {
                LineJoin::Bevel => sk::LineJoin::Bevel,
                LineJoin::Round => sk::LineJoin::Round,
                LineJoin::Miter => sk::LineJoin::Miter,
            },
            ..sk::Stroke::default()
        }
    }

    fn stroke_points(&mut self, points: &[Point], stroke: &Stroke) {
        if let Some(path) = polyline_path(self.view, points, false) {
            let style = self.stroke_style(stroke.width, stroke.cap, stroke.join);
            self.push(stroke.color, OpKind::Stroke(path, style));
        }
    }

    fn point_symbol(&mut self, ps: &PointSymbol, at: Point, angle: f64) {
        let place = |p: Point| at + p.rotated(angle);
        for el in &ps.elements {
            match &el.shape {
                ElementShape::Line {
                    path,
                    width,
                    cap,
                    join,
                } => {
                    let style = self.stroke_style(*width, *cap, *join);
                    if let Some(p) = sk_path(self.view, &transform_path(path, place), false) {
                        self.push(el.color, OpKind::Stroke(p, style));
                    }
                }
                ElementShape::Area { path } => {
                    if let Some(p) = sk_path(self.view, &transform_path(path, place), true) {
                        self.push(el.color, OpKind::Fill(p));
                    }
                }
                ElementShape::Circle {
                    center,
                    radius,
                    width,
                } => {
                    let (x, y) = self.view.to_px(place(*center));
                    if let Some(p) = sk::PathBuilder::from_circle(x, y, self.view.px_len(*radius)) {
                        let style = self.stroke_style(*width, LineCap::Flat, LineJoin::Miter);
                        self.push(el.color, OpKind::Stroke(p, style));
                    }
                }
                ElementShape::Dot { center, radius } => {
                    let (x, y) = self.view.to_px(place(*center));
                    if let Some(p) = sk::PathBuilder::from_circle(x, y, self.view.px_len(*radius)) {
                        self.push(el.color, OpKind::Fill(p));
                    }
                }
            }
        }
    }

    fn line_symbol(&mut self, ls: &LineSymbol, sp: &SubPath) {
        let tol = self.view.tolerance();
        let line = Polyline::new(sp.flatten(tol));
        let length = line.length();
        if length <= 0.0 {
            return;
        }
        let pat = &ls.pattern;

        if let Some(framing) = &ls.framing {
            self.stroke_points(&line.points, framing);
        }

        if let Some(double) = &ls.double {
            let dashes_for = |dashed: bool| {
                if dashed && double.gap > 0.0 && double.dash_length > 0.0 {
                    fit_dashes(
                        length,
                        double.dash_length,
                        double.dash_length / 2.0,
                        double.gap,
                    )
                } else {
                    vec![(0.0, length)]
                }
            };
            if let Some(fill) = double.fill {
                let stroke = Stroke {
                    color: fill,
                    width: double.width,
                    cap: LineCap::Flat,
                    join: LineJoin::Miter,
                };
                for (a, b) in dashes_for(double.mode == DoubleMode::AllDashed) {
                    self.stroke_points(&line.cut(a, b), &stroke);
                }
            }
            for (side, border, dashed) in [
                (1.0, double.left, double.mode != DoubleMode::Continuous),
                (
                    -1.0,
                    double.right,
                    matches!(double.mode, DoubleMode::BothDashed | DoubleMode::AllDashed),
                ),
            ] {
                let Some((color, width)) = border else {
                    continue;
                };
                let shifted =
                    Polyline::new(offset(&line.points, side * (double.width - width) / 2.0));
                let stroke = Stroke {
                    color,
                    width,
                    cap: LineCap::Flat,
                    join: LineJoin::Miter,
                };
                let len = shifted.length();
                let dashes = if dashed && double.gap > 0.0 && double.dash_length > 0.0 {
                    fit_dashes(
                        len,
                        double.dash_length,
                        double.dash_length / 2.0,
                        double.gap,
                    )
                } else {
                    vec![(0.0, len)]
                };
                for (a, b) in dashes {
                    self.stroke_points(&shifted.cut(a, b), &stroke);
                }
            }
        }

        // Main line, dashed or solid. Remember where the gaps are, because
        // primary symbols go in them.
        let dashed = pat.is_dashed();
        let gaps_swapped = pat.sec_gap > 0.0 && pat.main_gap <= 0.0;
        let dashes = if !dashed {
            vec![(0.0, length)]
        } else if gaps_swapped {
            fit_dashes(
                length,
                pat.main_length - pat.sec_gap,
                pat.end_length / 2.0,
                pat.sec_gap,
            )
        } else {
            let d = fit_dashes(length, pat.main_length, pat.end_length, pat.main_gap);
            if pat.sec_gap > 0.0 {
                split_dashes(&d, pat.sec_gap)
            } else {
                d
            }
        };
        if let Some(main) = &ls.main {
            if dashed {
                for &(a, b) in &dashes {
                    self.stroke_points(&line.cut(a, b), main);
                }
            } else {
                self.stroke_points(&line.points, main);
            }
        }

        let spot_symbol = ls.primary.as_ref().or(ls.secondary.as_ref());
        if let Some(sym) = spot_symbol {
            let spots: Vec<f64> = if dashed {
                // Centre of every gap between dashes.
                dashes.windows(2).map(|w| (w[0].1 + w[1].0) / 2.0).collect()
            } else {
                symbol_spots(length, pat.main_length, pat.end_length)
            };
            let per_spot = pat.symbols_per_spot.max(1);
            for d in spots {
                for i in 0..per_spot {
                    let shift =
                        (f64::from(i) - f64::from(per_spot - 1) / 2.0) * pat.symbol_distance;
                    let (p, angle) = line.at(d + shift);
                    self.point_symbol(sym, p, angle);
                }
            }
        }
        if let Some(sym) = &ls.start {
            let (p, angle) = line.at(0.0);
            self.point_symbol(sym, p, angle);
        }
        if let Some(sym) = &ls.end {
            let (p, angle) = line.at(length);
            self.point_symbol(sym, p, angle);
        }
    }

    fn area_symbol(&mut self, map: &Map, area: &AreaSymbol, path: &Path, angle: f64) {
        let Some(outline) = sk_path(self.view, path, true) else {
            return;
        };
        if let Some(fill) = area.fill {
            self.push(fill, OpKind::Fill(outline.clone()));
        }
        let pattern_angle = |a: f64| if area.rotatable { a + angle } else { a };
        let bounds = path.bounds();

        for hatch in &area.hatches {
            if hatch.spacing <= 0.0 {
                continue;
            }
            let style = self.stroke_style(hatch.width, LineCap::Flat, LineJoin::Miter);
            let mut builder = sk::PathBuilder::new();
            for (a, b) in grid_lines(&bounds, hatch.spacing, pattern_angle(hatch.angle)) {
                let (ax, ay) = self.view.to_px(a);
                let (bx, by) = self.view.to_px(b);
                builder.move_to(ax, ay);
                builder.line_to(bx, by);
            }
            if let Some(lines) = builder.finish() {
                self.push(
                    hatch.color,
                    OpKind::Clipped {
                        clip: outline.clone(),
                        inner: vec![OpKind::Stroke(lines, style)],
                    },
                );
            }
        }

        if let Some(st) = &area.structure {
            let rot = pattern_angle(st.angle);
            let mut pattern_ops = Ops {
                view: self.view,
                list: Vec::new(),
            };
            for (center, row) in grid_points(
                &bounds.grown(st.width.max(st.height)),
                st.width,
                st.height,
                rot,
            ) {
                let center = if st.shifted_rows && row % 2 != 0 {
                    center + Point::new(st.width / 2.0, 0.0).rotated(rot)
                } else {
                    center
                };
                pattern_ops.point_symbol(&st.pattern, center, rot);
            }
            // One clipped group per colour, so each lands in its own layer.
            let mut by_color: Vec<(ColorId, Vec<OpKind>)> = Vec::new();
            for op in pattern_ops.list {
                match by_color.iter_mut().find(|(c, _)| *c == op.color) {
                    Some((_, v)) => v.push(op.kind),
                    None => by_color.push((op.color, vec![op.kind])),
                }
            }
            for (color, inner) in by_color {
                self.push(
                    color,
                    OpKind::Clipped {
                        clip: outline.clone(),
                        inner,
                    },
                );
            }
        }

        if let Some(border) = area.border
            && let SymbolKind::Line(ls) = &map.symbol(border).kind
        {
            for sp in &path.subpaths {
                self.line_symbol(ls, sp);
            }
        }
    }
}

/// Parallel lines covering `bounds`, `spacing` apart, at `angle`.
fn grid_lines(bounds: &Rect, spacing: f64, angle: f64) -> Vec<(Point, Point)> {
    let center = Point::new(
        (bounds.min.x + bounds.max.x) / 2.0,
        (bounds.min.y + bounds.max.y) / 2.0,
    );
    let radius = bounds.width().hypot(bounds.height()) / 2.0 + spacing;
    let dir = Point::new(1.0, 0.0).rotated(angle);
    let normal = Point::new(-dir.y, dir.x);
    // Anchor lines to the map origin so neighbouring areas line up.
    let base = (center.x * normal.x + center.y * normal.y) / spacing;
    let first = (base - radius / spacing).floor() as i64;
    let last = (base + radius / spacing).ceil() as i64;
    (first..=last)
        .map(|i| {
            let along_normal = i as f64 * spacing;
            let foot = normal * along_normal;
            let proj = (center.x * dir.x + center.y * dir.y) * 1.0;
            let mid = foot + dir * proj;
            (mid - dir * radius, mid + dir * radius)
        })
        .collect()
}

/// Grid points covering `bounds`, in a grid rotated by `angle` and anchored
/// at the map origin. Returns each point with its row number.
fn grid_points(bounds: &Rect, w: f64, h: f64, angle: f64) -> Vec<(Point, i64)> {
    let corners = [
        bounds.min,
        Point::new(bounds.max.x, bounds.min.y),
        bounds.max,
        Point::new(bounds.min.x, bounds.max.y),
    ];
    // Work in the grid's own rotated frame.
    let local: Vec<Point> = corners.iter().map(|c| c.rotated(-angle)).collect();
    let (mut min, mut max) = (local[0], local[0]);
    for p in &local {
        min.x = min.x.min(p.x);
        min.y = min.y.min(p.y);
        max.x = max.x.max(p.x);
        max.y = max.y.max(p.y);
    }
    let mut out = Vec::new();
    let (r0, r1) = ((min.y / h).floor() as i64, (max.y / h).ceil() as i64);
    let (c0, c1) = ((min.x / w).floor() as i64, (max.x / w).ceil() as i64);
    if (r1 - r0) * (c1 - c0) > 2_000_000 {
        return out;
    }
    for row in r0..=r1 {
        for col in c0..=c1 {
            out.push((
                Point::new(col as f64 * w, row as f64 * h).rotated(angle),
                row,
            ));
        }
    }
    out
}

fn transform_path(path: &Path, f: impl Fn(Point) -> Point) -> Path {
    Path {
        subpaths: path
            .subpaths
            .iter()
            .map(|sp| SubPath {
                start: f(sp.start),
                closed: sp.closed,
                segments: sp
                    .segments
                    .iter()
                    .map(|s| match *s {
                        Segment::Line(p) => Segment::Line(f(p)),
                        Segment::Cubic(a, b, c) => Segment::Cubic(f(a), f(b), f(c)),
                    })
                    .collect(),
            })
            .collect(),
    }
}

fn sk_path(view: &View, path: &Path, close: bool) -> Option<sk::Path> {
    let mut b = sk::PathBuilder::new();
    for sp in &path.subpaths {
        let (x, y) = view.to_px(sp.start);
        b.move_to(x, y);
        for seg in &sp.segments {
            match *seg {
                Segment::Line(p) => {
                    let (x, y) = view.to_px(p);
                    b.line_to(x, y);
                }
                Segment::Cubic(c1, c2, p) => {
                    let (ax, ay) = view.to_px(c1);
                    let (bx, by) = view.to_px(c2);
                    let (x, y) = view.to_px(p);
                    b.cubic_to(ax, ay, bx, by, x, y);
                }
            }
        }
        if close || sp.closed {
            b.close();
        }
    }
    b.finish()
}

fn polyline_path(view: &View, points: &[Point], close: bool) -> Option<sk::Path> {
    let mut b = sk::PathBuilder::new();
    let (first, rest) = points.split_first()?;
    let (x, y) = view.to_px(*first);
    b.move_to(x, y);
    for p in rest {
        let (x, y) = view.to_px(*p);
        b.line_to(x, y);
    }
    if close {
        b.close();
    }
    b.finish()
}

fn draw(pixmap: &mut sk::Pixmap, kind: &OpKind, paint: &sk::Paint) {
    match kind {
        OpKind::Fill(path) => {
            pixmap.fill_path(
                path,
                paint,
                sk::FillRule::EvenOdd,
                sk::Transform::identity(),
                None,
            );
        }
        OpKind::Stroke(path, stroke) => {
            pixmap.stroke_path(path, paint, stroke, sk::Transform::identity(), None);
        }
        OpKind::Clipped { clip, inner } => draw_clipped(pixmap, clip, inner, paint),
    }
}

/// Draws `inner` into a scratch image the size of the clip outline, masks it
/// to the outline, and copies it onto the main image.
fn draw_clipped(pixmap: &mut sk::Pixmap, clip: &sk::Path, inner: &[OpKind], paint: &sk::Paint) {
    let b = clip.bounds();
    let x0 = b.left().floor().max(0.0);
    let y0 = b.top().floor().max(0.0);
    let x1 = b.right().ceil().min(pixmap.width() as f32);
    let y1 = b.bottom().ceil().min(pixmap.height() as f32);
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let (w, h) = ((x1 - x0) as u32, (y1 - y0) as u32);
    let (Some(mut scratch), Some(mut mask)) = (sk::Pixmap::new(w, h), sk::Mask::new(w, h)) else {
        return;
    };
    let shift = sk::Transform::from_translate(-x0, -y0);
    mask.fill_path(clip, sk::FillRule::EvenOdd, true, shift);
    for op in inner {
        match op {
            OpKind::Fill(path) => {
                scratch.fill_path(path, paint, sk::FillRule::EvenOdd, shift, Some(&mask));
            }
            OpKind::Stroke(path, stroke) => {
                scratch.stroke_path(path, paint, stroke, shift, Some(&mask));
            }
            OpKind::Clipped { .. } => {}
        }
    }
    pixmap.draw_pixmap(
        x0 as i32,
        y0 as i32,
        scratch.as_ref(),
        &sk::PixmapPaint::default(),
        sk::Transform::identity(),
        None,
    );
}

/// Angle of a full turn, re-exported for course drawing.
pub(crate) const FULL_TURN: f64 = TAU;
