//! The course overprint as plain lines in paper mm, for screens that draw
//! it themselves (the course setter draws them as crisp lines over the map
//! at any zoom). The shapes and sizes are the ones [`crate::draw_course`]
//! prints: circles, start triangles, double-circle finishes, legs that stop
//! short of the symbols, and numbers in a stroke font.

use std::f64::consts::{FRAC_PI_2, TAU};

use contour_map::course::{Control, ControlKind, Course, Event};
use contour_map::{MapStandard, Point};

use crate::course::{DIGITS, Sizes};
use crate::polyline::Polyline;

/// Straight pieces in a circle.
const CIRCLE_STEPS: usize = 40;

/// How far a control's symbol reaches from its centre, in paper mm: for
/// picking a control with the mouse and for stopping legs short of it.
pub fn control_radius(kind: ControlKind, standard: MapStandard) -> f64 {
    let size = Sizes::for_standard(standard);
    match kind {
        ControlKind::Start => size.triangle / 3f64.sqrt(),
        ControlKind::Finish => size.finish_outer / 2.0,
        _ => size.circle / 2.0,
    }
}

/// A closed circle as a line, first point repeated at the end.
pub fn circle_line(centre: Point, radius: f64) -> Vec<Point> {
    let mut line: Vec<Point> = (0..CIRCLE_STEPS)
        .map(|i| {
            let a = TAU * i as f64 / CIRCLE_STEPS as f64;
            centre + Point::new(radius * a.cos(), radius * a.sin())
        })
        .collect();
    line.push(line[0]);
    line
}

/// The digits of `text` (anything else is skipped) as strokes, `height`
/// mm tall, with the bottom left of the first at `at`.
pub fn digit_lines(text: &str, at: Point, height: f64) -> Vec<Vec<Point>> {
    let unit = height / 6.0;
    let mut x = at.x;
    let mut out = Vec::new();
    for ch in text.chars() {
        let Some(d) = ch.to_digit(10) else {
            continue;
        };
        for stroke in DIGITS[d as usize] {
            out.push(
                stroke
                    .iter()
                    .map(|&(dx, dy)| Point::new(x + dx * unit, at.y + dy * unit))
                    .collect(),
            );
        }
        x += unit * 5.5;
    }
    out
}

/// Where the number of a control is centred, in paper mm: where the setter
/// put it (Purple Pen stores that as a distance from the control's
/// centre), or up and to the right of the circle.
pub fn number_centre(
    control: &Control,
    number_offset: Option<Point>,
    standard: MapStandard,
) -> Point {
    let size = Sizes::for_standard(standard);
    control.position + number_offset.unwrap_or(Point::new(size.circle * 0.8, size.circle * 0.7))
}

/// Half the width and height of the box a number of `digits` digits takes,
/// in paper mm.
pub fn number_half_size(digits: usize, standard: MapStandard) -> Point {
    let unit = Sizes::for_standard(standard).number / 6.0;
    Point::new((digits as f64 * 5.5 - 1.5) * unit / 2.0, 3.0 * unit)
}

/// A control number on the course, for picking it with the mouse.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NumberBox {
    /// Its place in the course's list of controls.
    pub place: usize,
    /// Index into [`Event::controls`].
    pub control: usize,
    pub centre: Point,
    pub half: Point,
}

impl NumberBox {
    /// True when `p` is within `slack` mm of the box.
    pub fn contains(&self, p: Point, slack: f64) -> bool {
        (p.x - self.centre.x).abs() <= self.half.x + slack
            && (p.y - self.centre.y).abs() <= self.half.y + slack
    }
}

/// The numbers a course shows, counted the way [`course_lines`] counts
/// them: every control but the start and finish, map issue points left
/// out.
pub fn control_numbers(event: &Event, course: &Course, standard: MapStandard) -> Vec<NumberBox> {
    let mut number = 0;
    let mut out = Vec::new();
    for (place, cc) in course.controls.iter().enumerate() {
        let c = &event.controls[cc.control];
        match c.kind {
            ControlKind::MapIssue => {}
            ControlKind::Start | ControlKind::Finish => {}
            _ => {
                number += 1;
                out.push(NumberBox {
                    place,
                    control: cc.control,
                    centre: number_centre(c, cc.number_offset, standard),
                    half: number_half_size(number.to_string().len(), standard),
                });
            }
        }
    }
    out
}

/// One control's symbol and its label (the number or code), as lines.
/// `toward` is where the course goes next, which a start's triangle points
/// at (north without it). `number_offset` is where the setter put the
/// label's centre, relative to the control.
pub fn control_lines(
    control: &Control,
    label: &str,
    number_offset: Option<Point>,
    toward: Option<Point>,
    standard: MapStandard,
) -> Vec<Vec<Point>> {
    let size = Sizes::for_standard(standard);
    let at = control.position;
    match control.kind {
        ControlKind::Start => {
            let angle = toward.map_or(FRAC_PI_2, |t| {
                let d = t - at;
                if d.length() < 1e-9 {
                    FRAC_PI_2
                } else {
                    d.y.atan2(d.x)
                }
            });
            let r = size.triangle / 3f64.sqrt();
            let mut tri: Vec<Point> = (0..3)
                .map(|k| at + Point::new(r, 0.0).rotated(angle + f64::from(k) * TAU / 3.0))
                .collect();
            tri.push(tri[0]);
            vec![tri]
        }
        ControlKind::Finish => vec![
            circle_line(at, size.finish_inner / 2.0),
            circle_line(at, size.finish_outer / 2.0),
        ],
        _ => {
            let mut lines = vec![circle_line(at, size.circle / 2.0)];
            let digits = label.chars().filter(char::is_ascii_digit).count();
            let centre = number_centre(control, number_offset, standard);
            let half = number_half_size(digits, standard);
            lines.extend(digit_lines(label, centre - half, size.number));
            lines
        }
    }
}

/// One leg, straight or bent, stopping short of the symbols at either
/// end. `None` when the controls are too close for a line to show.
pub fn leg_line(
    event: &Event,
    from: usize,
    to: usize,
    standard: MapStandard,
) -> Option<Vec<Point>> {
    let (a, b) = (&event.controls[from], &event.controls[to]);
    let pts = event.leg_path(from, to);
    let len: f64 = pts.windows(2).map(|s| s[0].distance(s[1])).sum();
    let clear = |c: &Control| control_radius(c.kind, standard) + 0.3;
    let (ca, cb) = (clear(a), clear(b));
    (len > ca + cb + 0.5).then(|| Polyline::new(pts).cut(ca, len - cb))
}

/// The leg lines between consecutive controls of a run: straight or bent,
/// stopping short of the symbols at either end.
fn leg_lines(event: &Event, run: &[usize], standard: MapStandard) -> Vec<Vec<Point>> {
    run.windows(2)
        .filter_map(|w| leg_line(event, w[0], w[1], standard))
        .collect()
}

/// Gap between the hatch lines of an out-of-bounds area, in paper mm.
pub const HATCH_SPACING: f64 = 1.4;

/// An out-of-bounds area as lines: its outline (closed), and hatching at
/// 45 degrees across it, `spacing` mm apart.
pub fn out_of_bounds_lines(ring: &[Point], spacing: f64) -> Vec<Vec<Point>> {
    if ring.len() < 3 {
        return Vec::new();
    }
    let mut outline = ring.to_vec();
    outline.push(ring[0]);
    let mut out = vec![outline];
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    for p in ring {
        lo = lo.min(p.y - p.x);
        hi = hi.max(p.y - p.x);
    }
    // Lines y = x + c, a step of `spacing` apart across the lines.
    let step = spacing.max(0.05) * std::f64::consts::SQRT_2;
    let mut c = (lo / step).ceil() * step;
    while c < hi {
        let mut xs: Vec<f64> = Vec::new();
        for (i, a) in ring.iter().enumerate() {
            let b = ring[(i + 1) % ring.len()];
            let (fa, fb) = (a.y - a.x - c, b.y - b.x - c);
            if (fa >= 0.0) != (fb >= 0.0) {
                xs.push(a.x + (b.x - a.x) * fa / (fa - fb));
            }
        }
        xs.sort_by(f64::total_cmp);
        for pair in xs.as_chunks::<2>().0 {
            out.push(vec![
                Point::new(pair[0], pair[0] + c),
                Point::new(pair[1], pair[1] + c),
            ]);
        }
        c += step;
    }
    out
}

/// The uncrossable boundaries and out-of-bounds areas shown in a view (a
/// course by name, or all controls with `None`), as lines.
fn special_lines(event: &Event, course: Option<&str>) -> Vec<Vec<Point>> {
    let mut out: Vec<Vec<Point>> = event
        .boundaries_on(course)
        .into_iter()
        .map(|(_, line)| line.clone())
        .collect();
    for (_, ring) in event.out_of_bounds_on(course) {
        out.extend(out_of_bounds_lines(ring, HATCH_SPACING));
    }
    out
}

/// A course as lines: boundaries, legs, control symbols and numbers.
/// Map issue points aren't part of the run and are left out.
pub fn course_lines(event: &Event, course: &Course, standard: MapStandard) -> Vec<Vec<Point>> {
    let mut out = special_lines(event, Some(&course.name));
    let run: Vec<(usize, Option<Point>)> = course
        .controls
        .iter()
        .filter(|cc| event.controls[cc.control].kind != ControlKind::MapIssue)
        .map(|cc| (cc.control, cc.number_offset))
        .collect();
    let indices: Vec<usize> = run.iter().map(|(c, _)| *c).collect();
    out.extend(leg_lines(event, &indices, standard));
    let mut number = 0;
    for (i, &(control, offset)) in run.iter().enumerate() {
        let c = &event.controls[control];
        let toward = indices.get(i + 1).map(|&n| event.controls[n].position);
        let label = match c.kind {
            ControlKind::Start | ControlKind::Finish => String::new(),
            _ => {
                number += 1;
                number.to_string()
            }
        };
        out.extend(control_lines(c, &label, offset, toward, standard));
    }
    out
}

/// Every control of the event, labelled with its code, the way Purple
/// Pen shows "All controls".
pub fn all_controls_lines(event: &Event, standard: MapStandard) -> Vec<Vec<Point>> {
    let mut out = special_lines(event, None);
    for c in &event.controls {
        if c.kind == ControlKind::MapIssue {
            continue;
        }
        let label = c.code.as_deref().unwrap_or_default();
        out.extend(control_lines(c, label, None, None, standard));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event() -> Event {
        let mut ev = Event::default();
        let s = ev.add_control(ControlKind::Start, Point::new(0.0, 0.0));
        let a = ev.add_control(ControlKind::Normal, Point::new(40.0, 0.0));
        let f = ev.add_control(ControlKind::Finish, Point::new(40.0, 40.0));
        let c = ev.add_course("A").unwrap();
        for i in [s, a, f] {
            ev.add_to_course(c, i).unwrap();
        }
        ev
    }

    fn bounds(lines: &[Vec<Point>]) -> (Point, Point) {
        let mut lo = Point::new(f64::MAX, f64::MAX);
        let mut hi = Point::new(f64::MIN, f64::MIN);
        for p in lines.iter().flatten() {
            lo = Point::new(lo.x.min(p.x), lo.y.min(p.y));
            hi = Point::new(hi.x.max(p.x), hi.y.max(p.y));
        }
        (lo, hi)
    }

    #[test]
    fn a_course_has_legs_symbols_and_numbers() {
        let ev = event();
        let lines = course_lines(&ev, &ev.courses[0], MapStandard::Isom2017);
        // Two legs, a triangle, a circle and the digit "1" (two strokes),
        // two finish circles.
        let closed = lines.iter().filter(|l| l.first() == l.last()).count();
        assert_eq!(closed, 4, "triangle, circle, two finish circles");
        assert_eq!(lines.len(), 2 + 4 + 2);
        // Legs stop short of the control centres.
        let leg = &lines[0];
        assert!(leg[0].x > 3.0, "{leg:?}");
        assert!(leg.last().unwrap().x < 37.5);
    }

    #[test]
    fn the_triangle_points_at_the_next_control() {
        let ev = event();
        let start = &ev.controls[0];
        let tri = &control_lines(
            start,
            "",
            None,
            Some(Point::new(0.0, 50.0)),
            MapStandard::Isom2017,
        )[0];
        // The first corner is the tip, straight up.
        assert!(tri[0].x.abs() < 1e-9 && tri[0].y > 3.0);
        let north = &control_lines(start, "", None, None, MapStandard::Isom2017)[0];
        assert!(north[0].x.abs() < 1e-9 && north[0].y > 3.0);
    }

    #[test]
    fn numbers_sit_beside_the_circle_unless_placed() {
        let ev = event();
        let control = &ev.controls[1];
        let std = MapStandard::Isom2017;
        let default = control_lines(control, "12", None, None, std);
        let (lo, _) = bounds(&default[1..]);
        assert!(lo.x > control.position.x, "up and right of the centre");
        let placed = control_lines(control, "12", Some(Point::new(-8.0, 0.0)), None, std);
        let (_, hi) = bounds(&placed[1..]);
        assert!(hi.x < control.position.x);
    }

    #[test]
    fn all_controls_shows_codes_and_skips_map_issue_points() {
        let mut ev = event();
        let issue = ev.add_control(ControlKind::MapIssue, Point::new(5.0, 5.0));
        let all = all_controls_lines(&ev, MapStandard::Issprom2019);
        // Start, finish (two circles), control with a two digit code
        // (circle plus strokes).
        assert!(all.len() > 4);
        let near_issue = all
            .iter()
            .flatten()
            .any(|p| p.distance(ev.controls[issue].position) < 3.0);
        assert!(!near_issue);
        // The circle is bigger on sprint maps.
        assert!(
            control_radius(ControlKind::Normal, MapStandard::Issprom2019)
                > control_radius(ControlKind::Normal, MapStandard::Isom2017)
        );
    }

    #[test]
    fn digits_are_strokes_and_other_characters_are_skipped() {
        let strokes = digit_lines("1a1", Point::new(0.0, 0.0), 6.0);
        assert_eq!(strokes.len(), 4);
        assert!(digit_lines("x", Point::new(0.0, 0.0), 6.0).is_empty());
        let c = circle_line(Point::new(1.0, 1.0), 2.0);
        assert_eq!(c.first(), c.last());
        assert!(
            c.iter()
                .all(|p| (p.distance(Point::new(1.0, 1.0)) - 2.0).abs() < 1e-9)
        );
    }

    #[test]
    fn an_area_is_an_outline_with_hatching_inside_it() {
        let square = [
            Point::new(0.0, 0.0),
            Point::new(10.0, 0.0),
            Point::new(10.0, 10.0),
            Point::new(0.0, 10.0),
        ];
        let lines = out_of_bounds_lines(&square, 1.0);
        assert_eq!(lines[0].first(), lines[0].last(), "the outline is closed");
        assert_eq!(lines[0].len(), 5);
        let hatch = &lines[1..];
        assert!(hatch.len() > 10, "{}", hatch.len());
        for h in hatch {
            assert_eq!(h.len(), 2);
            for p in h {
                assert!(p.x >= -1e-9 && p.x <= 10.0 + 1e-9, "{p:?}");
                assert!(p.y >= -1e-9 && p.y <= 10.0 + 1e-9, "{p:?}");
            }
            // 45 degrees.
            let d = h[1] - h[0];
            assert!((d.x - d.y).abs() < 1e-9);
        }
        // Nothing for fewer than three corners.
        assert!(out_of_bounds_lines(&square[..2], 1.0).is_empty());
    }

    #[test]
    fn a_hollow_area_is_not_hatched_across_its_hollow() {
        // A "C" shape: the hatching must not cross the notch.
        let c = [
            Point::new(0.0, 0.0),
            Point::new(10.0, 0.0),
            Point::new(10.0, 3.0),
            Point::new(3.0, 3.0),
            Point::new(3.0, 7.0),
            Point::new(10.0, 7.0),
            Point::new(10.0, 10.0),
            Point::new(0.0, 10.0),
        ];
        for h in &out_of_bounds_lines(&c, 0.7)[1..] {
            let mid = h[0].lerp(h[1], 0.5);
            let in_notch = mid.x > 3.0 && mid.y > 3.0 && mid.y < 7.0;
            assert!(!in_notch, "{h:?}");
        }
    }

    #[test]
    fn a_course_shows_the_boundaries_and_areas_of_its_own() {
        let mut ev = event();
        ev.add_course("B").unwrap();
        let line = ev
            .add_boundary(vec![Point::new(1.0, 1.0), Point::new(5.0, 5.0)])
            .unwrap();
        let area = ev
            .add_out_of_bounds(vec![
                Point::new(50.0, 50.0),
                Point::new(60.0, 50.0),
                Point::new(60.0, 60.0),
            ])
            .unwrap();
        let std = MapStandard::Isom2017;
        let on_a = course_lines(&ev, &ev.courses[0], std).len();
        let on_b_before = course_lines(&ev, &ev.courses[1], std).len();
        // Both show on every course at first, the area as outline and hatching.
        assert!(on_b_before > 2);
        ev.show_shape_only_on(line, 0).unwrap();
        ev.show_shape_only_on(area, 0).unwrap();
        assert_eq!(course_lines(&ev, &ev.courses[0], std).len(), on_a);
        assert!(course_lines(&ev, &ev.courses[1], std).is_empty());
        // The all controls view only has those that are on it.
        let all = all_controls_lines(&ev, std);
        assert!(all.iter().all(|l| l.iter().all(|p| p.x < 49.0)));
    }

    #[test]
    fn numbers_can_be_found_where_they_sit() {
        let mut ev = event();
        let std = MapStandard::Isom2017;
        let course = ev.courses[0].clone();
        let boxes = control_numbers(&ev, &course, std);
        // The start and finish have none; the one control is number 1.
        assert_eq!(boxes.len(), 1);
        let b = boxes[0];
        assert_eq!((b.place, b.control), (1, 1));
        // The lines of "1" are inside the box.
        let lines = control_lines(&ev.controls[1], "1", None, None, std);
        for p in lines[1..].iter().flatten() {
            assert!(b.contains(*p, 0.01), "{p:?} {b:?}");
        }
        assert!(b.contains(b.centre, 0.0));
        assert!(!b.contains(b.centre + Point::new(20.0, 0.0), 1.0));
        // Placed by hand, it is found there.
        ev.courses[0].controls[1].number_offset = Some(Point::new(-9.0, 2.0));
        let moved = control_numbers(&ev, &ev.courses[0], std)[0];
        assert_eq!(
            moved.centre,
            ev.controls[1].position + Point::new(-9.0, 2.0)
        );
    }
}
