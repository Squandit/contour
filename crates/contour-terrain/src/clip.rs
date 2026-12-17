//! Cutting pieces out of map areas.
//!
//! Map areas are lists of rings filled with the even-odd rule (OCAD's own
//! rule). [`difference`] takes ground out of one and hands back rings that
//! use the same rule, so the result can go straight back into an
//! [`Area`](crate::collision::Area) or a mesh builder. The geometry work is
//! done by the `i_overlay` crate (MIT or Apache-2.0).

use contour_map::Point;
use i_overlay::core::fill_rule::FillRule;
use i_overlay::core::overlay_rule::OverlayRule;
use i_overlay::float::simplify::SimplifyShape;
use i_overlay::float::single::SingleFloatOverlay;

type Contour = Vec<[f64; 2]>;

/// Rings as contours, leaving out any that can't enclose anything.
fn contours(rings: &[Vec<Point>]) -> Vec<Contour> {
    rings
        .iter()
        .map(|r| r.iter().map(|p| [p.x, p.y]).collect::<Contour>())
        .filter(|c| c.len() >= 3 && c.iter().flatten().all(|v| v.is_finite()))
        .collect()
}

/// Rings filled even-odd, cleaned into contours that all agree on which way
/// outer rings and holes run, so they can be combined with other fills.
fn normalised(rings: &[Vec<Point>]) -> Vec<Contour> {
    contours(rings)
        .simplify_shape(FillRule::EvenOdd)
        .into_iter()
        .flatten()
        .collect()
}

type Bounds = ([f64; 2], [f64; 2]);

fn bounds(contours: &[Contour]) -> Option<Bounds> {
    let mut points = contours.iter().flatten();
    let first = *points.next()?;
    Some(points.fold((first, first), |(lo, hi), p| {
        (
            [lo[0].min(p[0]), lo[1].min(p[1])],
            [hi[0].max(p[0]), hi[1].max(p[1])],
        )
    }))
}

fn overlaps(a: Bounds, b: Option<Bounds>) -> bool {
    b.is_some_and(|b| a.0[0] <= b.1[0] && a.1[0] >= b.0[0] && a.0[1] <= b.1[1] && a.1[1] >= b.0[1])
}

/// The part of `subject` (rings, even-odd) that is outside every cutter.
///
/// Each cutter is one area's rings, also even-odd, so a cutter can have
/// holes of its own. Cutters may overlap each other and may stick out past
/// the subject. The result is rings (outer rings and holes, even-odd) that
/// don't repeat their first point. It is empty when nothing is left.
pub fn difference(subject: &[Vec<Point>], cutters: &[Vec<Vec<Point>>]) -> Vec<Vec<Point>> {
    let subject = normalised(subject);
    let Some(subject_box) = bounds(&subject) else {
        return Vec::new();
    };
    // Cutters that are nowhere near the subject can't change it.
    let cut: Vec<Contour> = cutters
        .iter()
        .flat_map(|c| normalised(c))
        .filter(|c| overlaps(subject_box, bounds(std::slice::from_ref(c))))
        .collect();
    let shapes = if cut.is_empty() {
        vec![subject]
    } else {
        // Both sides are now consistently wound, so non-zero is a union of
        // the cutters and a plain difference.
        subject.overlay(&cut, OverlayRule::Difference, FillRule::NonZero)
    };
    shapes
        .into_iter()
        .flatten()
        .map(|c| c.into_iter().map(|[x, y]| Point::new(x, y)).collect())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<Point> {
        vec![
            Point::new(x0, y0),
            Point::new(x1, y0),
            Point::new(x1, y1),
            Point::new(x0, y1),
        ]
    }

    /// Net area: outer rings and holes are wound opposite ways, so their
    /// signed areas add up to the filled area.
    fn area(rings: &[Vec<Point>]) -> f64 {
        rings
            .iter()
            .map(|r| {
                let n = r.len();
                (0..n)
                    .map(|i| r[i].x * r[(i + 1) % n].y - r[(i + 1) % n].x * r[i].y)
                    .sum::<f64>()
                    / 2.0
            })
            .sum::<f64>()
            .abs()
    }

    #[test]
    fn nothing_to_cut_keeps_the_area() {
        let out = difference(&[square(0.0, 0.0, 10.0, 10.0)], &[]);
        assert!((area(&out) - 100.0).abs() < 1e-9);
    }

    #[test]
    fn a_cutter_across_the_edge_takes_a_notch() {
        let cutter = vec![square(8.0, 4.0, 14.0, 6.0)];
        let out = difference(&[square(0.0, 0.0, 10.0, 10.0)], &[cutter]);
        assert!((area(&out) - (100.0 - 2.0 * 2.0)).abs() < 1e-9, "{out:?}");
        assert_eq!(out.len(), 1);
    }

    #[test]
    fn a_cutter_through_the_middle_splits_it() {
        let cutter = vec![square(-1.0, 4.0, 11.0, 6.0)];
        let out = difference(&[square(0.0, 0.0, 10.0, 10.0)], &[cutter]);
        assert_eq!(out.len(), 2);
        assert!((area(&out) - 80.0).abs() < 1e-9);
    }

    #[test]
    fn overlapping_cutters_are_not_cut_twice() {
        let a = vec![square(2.0, 2.0, 6.0, 6.0)];
        let b = vec![square(4.0, 4.0, 8.0, 8.0)];
        let out = difference(&[square(0.0, 0.0, 10.0, 10.0)], &[a, b]);
        // 16 + 16 - 4 overlap taken away: one outer ring and one hole.
        assert_eq!(out.len(), 2);
        assert!((area(&out) - (100.0 - 28.0)).abs() < 1e-9, "{out:?}");
    }

    #[test]
    fn holes_in_the_subject_stay_and_holes_in_a_cutter_are_not_cut() {
        let subject = vec![square(0.0, 0.0, 10.0, 10.0), square(1.0, 1.0, 3.0, 3.0)];
        // A ring-shaped cutter: its hole is ground the cutter leaves alone.
        let cutter = vec![square(5.0, 5.0, 9.0, 9.0), square(6.0, 6.0, 8.0, 8.0)];
        let out = difference(&subject, &[cutter]);
        assert!((area(&out) - (100.0 - 4.0 - (16.0 - 4.0))).abs() < 1e-9);
    }

    #[test]
    fn a_cutter_that_covers_everything_leaves_nothing() {
        let out = difference(
            &[square(0.0, 0.0, 10.0, 10.0)],
            &[vec![square(-1.0, -1.0, 11.0, 11.0)]],
        );
        assert!(out.is_empty());
    }

    #[test]
    fn junk_rings_are_ignored() {
        let junk = vec![Point::new(f64::NAN, 0.0), Point::new(1.0, 1.0)];
        let out = difference(&[square(0.0, 0.0, 10.0, 10.0), junk.clone()], &[vec![junk]]);
        assert!((area(&out) - 100.0).abs() < 1e-9);
    }
}
