//! Leg bends, uncrossable boundaries and out-of-bounds areas: adding,
//! moving and deleting them, the way Purple Pen does.
//!
//! * A **bend** is a point a leg passes through. A leg's bends are shared
//!   by every course that has the leg, as in Purple Pen. Adding one puts it
//!   into the stretch of the leg nearest the click. A leg's flagging and
//!   gaps (kept in [`Extras`](crate::Extras)) follow the changes: flagging
//!   always starts or stops at a bend, and gaps keep their place along the
//!   new path.
//! * A **boundary** is a line of two or more points and an **out-of-bounds
//!   area** a ring of three or more. A new one shows on all courses, which
//!   is what Purple Pen does; [`Event::set_shape_courses`] narrows that.
//!
//! All the operations check their arguments first and change nothing when
//! they fail, like those in [`crate::edit`].

use crate::course::{ControlKind, CourseControl, Event, LegShape};
use crate::edit::{EditError, segment_distance};
use crate::extras::{CourseSet, RawXml};
use crate::geometry::Point;

/// A line or area drawn by the setter, by place in
/// [`Event::boundaries`] or [`Event::out_of_bounds`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Shape {
    Boundary(usize),
    OutOfBounds(usize),
}

impl Shape {
    /// True for an area, whose last point joins up with the first.
    pub fn is_area(self) -> bool {
        matches!(self, Shape::OutOfBounds(_))
    }

    /// Fewest points it can have.
    pub fn least_points(self) -> usize {
        if self.is_area() { 3 } else { 2 }
    }

    pub fn index(self) -> usize {
        match self {
            Shape::Boundary(i) | Shape::OutOfBounds(i) => i,
        }
    }
}

/// Something on the map the pointer is over.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Pick {
    /// A bend of a leg (its place in the leg's bends).
    Bend {
        from: usize,
        to: usize,
        index: usize,
    },
    /// A corner of a boundary or area.
    Corner { shape: Shape, index: usize },
    /// A leg, away from its bends and controls. `from` and `to` are
    /// indices into [`Event::controls`].
    Leg { from: usize, to: usize },
    /// A boundary or out-of-bounds area, away from its corners.
    Shape(Shape),
}

/// Distance from `p` to a polyline, closed if `ring`.
fn distance_to(points: &[Point], ring: bool, p: Point) -> f64 {
    let mut best = f64::INFINITY;
    let n = points.len();
    for i in 0..n.saturating_sub(1) {
        best = best.min(segment_distance(p, points[i], points[i + 1]));
    }
    if ring && n > 2 {
        best = best.min(segment_distance(p, points[n - 1], points[0]));
    }
    if n == 1 {
        best = p.distance(points[0]);
    }
    best
}

/// Where a point added at `p` goes in a path: the place in the list of
/// points for the stretch nearest `p` (between points `i` and `i + 1`, or
/// for a ring also between the last and the first, which is the end).
fn insert_place(points: &[Point], ring: bool, p: Point) -> usize {
    let n = points.len();
    let mut best = (f64::INFINITY, n);
    for i in 0..n.saturating_sub(1) {
        let d = segment_distance(p, points[i], points[i + 1]);
        if d < best.0 {
            best = (d, i + 1);
        }
    }
    if ring && n > 2 {
        let d = segment_distance(p, points[n - 1], points[0]);
        if d < best.0 {
            best = (d, n);
        }
    }
    best.1
}

/// True when `p` is inside the ring (even-odd rule).
fn inside(ring: &[Point], p: Point) -> bool {
    let mut inside = false;
    let n = ring.len();
    let mut j = n.wrapping_sub(1);
    for i in 0..n {
        let (a, b) = (ring[i], ring[j]);
        if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// The point `along` mm from the start of a path, held to the ends.
fn point_along(path: &[Point], along: f64) -> Point {
    let mut left = along.max(0.0);
    for w in path.windows(2) {
        let len = w[0].distance(w[1]);
        if left <= len && len > 0.0 {
            return w[0].lerp(w[1], left / len);
        }
        left -= len;
    }
    path.last().copied().unwrap_or_default()
}

/// How far `p` is from a path, and how far along the path the nearest
/// point is.
fn nearest_along(path: &[Point], p: Point) -> (f64, f64) {
    let mut best = (f64::INFINITY, 0.0);
    let mut before = 0.0;
    for w in path.windows(2) {
        let ab = w[1] - w[0];
        let len = ab.length();
        let t = if len > 0.0 {
            ((p - w[0]).x * ab.x + (p - w[0]).y * ab.y) / (len * len)
        } else {
            0.0
        }
        .clamp(0.0, 1.0);
        let d = p.distance(w[0] + ab * t);
        if d < best.0 {
            best = (d, before + len * t);
        }
        before += len;
    }
    best
}

fn same_point(a: Point, b: Point) -> bool {
    a.distance(b) < 1e-6
}

/// The point of a `<flagging>` element, if it has one.
fn flagging_point(el: &RawXml) -> Option<Point> {
    Some(Point::new(
        el.attr("x")?.parse().ok()?,
        el.attr("y")?.parse().ok()?,
    ))
}

/// Gaps in a leg's template (`start` and `length` along the path) moved to
/// a new path: each end goes to the nearest point of the new path, and a
/// gap that would have moved far is dropped, as in Purple Pen.
fn move_gaps(template: &mut RawXml, old: &[Point], new: &[Point]) {
    let Some(gaps) = template.children.iter_mut().find(|c| c.name == "gaps") else {
        return;
    };
    let mut moved: Vec<(f64, f64)> = Vec::new();
    for gap in gaps.children.iter().filter(|g| g.name == "gap") {
        let num = |k: &str| gap.attr(k).and_then(|v| v.parse::<f64>().ok());
        let (Some(start), Some(length)) = (num("start"), num("length")) else {
            continue;
        };
        let (ds, a) = nearest_along(new, point_along(old, start));
        let (de, b) = nearest_along(new, point_along(old, start + length));
        if ds + de <= 2.0 * length {
            moved.push((a.min(b), a.max(b)));
        }
    }
    moved.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut merged: Vec<(f64, f64)> = Vec::new();
    for (a, b) in moved {
        match merged.last_mut() {
            Some(last) if a <= last.1 => last.1 = last.1.max(b),
            _ => merged.push((a, b)),
        }
    }
    gaps.children = merged
        .into_iter()
        .filter(|(a, b)| b - a > 1e-9)
        .map(|(a, b)| {
            let mut gap = RawXml::new("gap");
            gap.set_attr("start", a.to_string());
            gap.set_attr("length", (b - a).to_string());
            gap
        })
        .collect();
    if gaps.children.is_empty() {
        template.remove_children("gaps");
    }
}

impl Event {
    // Legs.

    /// The line a leg runs along: the centre of the control it leaves,
    /// its bends, and the centre of the control it arrives at.
    pub fn leg_path(&self, from: usize, to: usize) -> Vec<Point> {
        let mut path = vec![self.controls[from].position];
        path.extend_from_slice(self.leg_bends(from, to));
        path.push(self.controls[to].position);
        path
    }

    fn check_leg(&self, from: usize, to: usize) -> Result<(), EditError> {
        for c in [from, to] {
            if c >= self.controls.len() {
                return Err(EditError::NoControl(c));
            }
        }
        if from == to {
            return Err(EditError::Refused("a leg needs two different controls"));
        }
        Ok(())
    }

    /// The courses that have a leg from `from` straight to `to` are
    /// measured again.
    fn forget_lengths_of_leg(&mut self, from: usize, to: usize) {
        for course in &mut self.courses {
            let has = course
                .controls
                .windows(2)
                .any(|w: &[CourseControl]| w[0].control == from && w[1].control == to);
            if has {
                course.length = None;
            }
        }
    }

    /// The `<leg>` template of a leg in the extras, to follow its bends.
    fn leg_template(&mut self, from: usize, to: usize) -> Option<&mut RawXml> {
        let key = (self.controls[from].id, self.controls[to].id);
        self.extras.legs.get_mut(&key)
    }

    /// Stores new bends for a leg (none removes the leg's entry), and
    /// moves its gaps onto the new path.
    fn set_bends(&mut self, from: usize, to: usize, bends: Vec<Point>) {
        let old = self.leg_path(from, to);
        self.legs.retain(|l| !(l.from == from && l.to == to));
        if !bends.is_empty() {
            self.legs.push(LegShape { from, to, bends });
        }
        let new = self.leg_path(from, to);
        if let Some(template) = self.leg_template(from, to) {
            move_gaps(template, &old, &new);
        }
        self.forget_lengths_of_leg(from, to);
    }

    /// Puts a bend at `p` into the leg `from` to `to`, in the stretch of
    /// it nearest `p`. Returns the place of the new bend among the leg's
    /// bends.
    pub fn add_leg_bend(&mut self, from: usize, to: usize, p: Point) -> Result<usize, EditError> {
        self.check_leg(from, to)?;
        let path = self.leg_path(from, to);
        // Path points 1.. are the bends, so a new point at place `at` of
        // the path is bend `at - 1`.
        let at = insert_place(&path, false, p);
        let mut bends = self.leg_bends(from, to).to_vec();
        bends.insert(at - 1, p);
        self.set_bends(from, to, bends);
        Ok(at - 1)
    }

    /// Moves a bend of a leg. Flagging that starts or stops at it goes
    /// with it.
    pub fn move_leg_bend(
        &mut self,
        from: usize,
        to: usize,
        index: usize,
        p: Point,
    ) -> Result<(), EditError> {
        self.check_leg(from, to)?;
        let mut bends = self.leg_bends(from, to).to_vec();
        let old = *bends.get(index).ok_or(EditError::NoPlace(index))?;
        bends[index] = p;
        self.set_bends(from, to, bends);
        if let Some(template) = self.leg_template(from, to)
            && let Some(flag) = template.children.iter_mut().find(|c| c.name == "flagging")
            && flagging_point(flag).is_some_and(|f| same_point(f, old))
        {
            flag.set_attr("x", p.x.to_string());
            flag.set_attr("y", p.y.to_string());
        }
        Ok(())
    }

    /// Takes a bend out of a leg. Flagging that started or stopped at it
    /// moves to the next bend along, or covers the whole leg when no bend
    /// is left.
    pub fn remove_leg_bend(
        &mut self,
        from: usize,
        to: usize,
        index: usize,
    ) -> Result<(), EditError> {
        self.check_leg(from, to)?;
        let mut bends = self.leg_bends(from, to).to_vec();
        if index >= bends.len() {
            return Err(EditError::NoPlace(index));
        }
        let removed = bends.remove(index);
        // The leg's middle, for a map issue point left with no bend.
        let middle = {
            let (a, b) = (self.controls[from].position, self.controls[to].position);
            a.lerp(b, 0.5)
        };
        let remaining = bends.clone();
        if let Some(template) = self.leg_template(from, to)
            && let Some(flag) = template.children.iter_mut().find(|c| c.name == "flagging")
            && flagging_point(flag).is_some_and(|f| same_point(f, removed))
        {
            let kind = flag.attr("kind").unwrap_or_default().to_string();
            if remaining.is_empty() {
                if kind == "map-issue-middle" {
                    // The map issue point needs a bend to sit at.
                    bends.push(middle);
                    flag.set_attr("x", middle.x.to_string());
                    flag.set_attr("y", middle.y.to_string());
                } else {
                    flag.set_attr("kind", "all");
                    flag.remove_attr("x");
                    flag.remove_attr("y");
                }
            } else {
                // Move to the bend at the flagged end, if there is one.
                let to_next = (index == 0 || kind == "end-part") && index < remaining.len();
                let target = if to_next {
                    remaining[index]
                } else {
                    remaining[index - 1]
                };
                flag.set_attr("x", target.x.to_string());
                flag.set_attr("y", target.y.to_string());
            }
        }
        self.set_bends(from, to, bends);
        Ok(())
    }

    /// Straightens a leg: all its bends go. Its flagging, if any, covers
    /// the whole leg.
    pub fn clear_leg_bends(&mut self, from: usize, to: usize) -> Result<(), EditError> {
        self.check_leg(from, to)?;
        while !self.leg_bends(from, to).is_empty() {
            self.remove_leg_bend(from, to, 0)?;
        }
        Ok(())
    }

    // Boundaries and out-of-bounds areas.

    /// The corners of a boundary or area.
    pub fn shape_points(&self, shape: Shape) -> Option<&[Point]> {
        match shape {
            Shape::Boundary(i) => self.boundaries.get(i),
            Shape::OutOfBounds(i) => self.out_of_bounds.get(i),
        }
        .map(Vec::as_slice)
    }

    /// Every boundary and area, boundaries first.
    pub fn shapes(&self) -> Vec<Shape> {
        (0..self.boundaries.len())
            .map(Shape::Boundary)
            .chain((0..self.out_of_bounds.len()).map(Shape::OutOfBounds))
            .collect()
    }

    /// Keeps the lists of courses level with the shapes they belong to.
    fn align_course_sets(&mut self) {
        self.extras
            .boundary_courses
            .resize(self.boundaries.len(), CourseSet::All);
        self.extras
            .out_of_bounds_courses
            .resize(self.out_of_bounds.len(), CourseSet::All);
    }

    fn shape_points_mut(&mut self, shape: Shape) -> Result<&mut Vec<Point>, EditError> {
        match shape {
            Shape::Boundary(i) => self.boundaries.get_mut(i),
            Shape::OutOfBounds(i) => self.out_of_bounds.get_mut(i),
        }
        .ok_or(EditError::NoShape(shape.index()))
    }

    /// Adds an uncrossable boundary of two or more points. It shows on all
    /// courses.
    pub fn add_boundary(&mut self, points: Vec<Point>) -> Result<Shape, EditError> {
        if points.len() < 2 {
            return Err(EditError::Refused("a boundary needs at least two points"));
        }
        self.align_course_sets();
        self.boundaries.push(points);
        self.extras.boundary_courses.push(CourseSet::All);
        Ok(Shape::Boundary(self.boundaries.len() - 1))
    }

    /// Adds an out-of-bounds area of three or more corners. It shows on
    /// all courses.
    pub fn add_out_of_bounds(&mut self, points: Vec<Point>) -> Result<Shape, EditError> {
        if points.len() < 3 {
            return Err(EditError::Refused(
                "an out of bounds area needs at least three corners",
            ));
        }
        self.align_course_sets();
        self.out_of_bounds.push(points);
        self.extras.out_of_bounds_courses.push(CourseSet::All);
        Ok(Shape::OutOfBounds(self.out_of_bounds.len() - 1))
    }

    /// Deletes a boundary or area. Those after it move up one place.
    pub fn delete_shape(&mut self, shape: Shape) -> Result<(), EditError> {
        self.shape_points_mut(shape)?;
        self.align_course_sets();
        match shape {
            Shape::Boundary(i) => {
                self.boundaries.remove(i);
                self.extras.boundary_courses.remove(i);
            }
            Shape::OutOfBounds(i) => {
                self.out_of_bounds.remove(i);
                self.extras.out_of_bounds_courses.remove(i);
            }
        }
        Ok(())
    }

    /// Puts a corner at `p` into the stretch of the shape nearest it (for
    /// an area, the closing stretch too). Returns the corner's place.
    pub fn insert_corner(&mut self, shape: Shape, p: Point) -> Result<usize, EditError> {
        let points = self.shape_points_mut(shape)?;
        let at = insert_place(points, shape.is_area(), p);
        points.insert(at, p);
        Ok(at)
    }

    pub fn move_corner(&mut self, shape: Shape, index: usize, p: Point) -> Result<(), EditError> {
        let points = self.shape_points_mut(shape)?;
        *points.get_mut(index).ok_or(EditError::NoPlace(index))? = p;
        Ok(())
    }

    /// Takes a corner out. A boundary keeps at least two points and an
    /// area three.
    pub fn remove_corner(&mut self, shape: Shape, index: usize) -> Result<(), EditError> {
        let points = self.shape_points_mut(shape)?;
        if index >= points.len() {
            return Err(EditError::NoPlace(index));
        }
        if points.len() <= shape.least_points() {
            return Err(EditError::Refused(if shape.is_area() {
                "an out of bounds area needs at least three corners"
            } else {
                "a boundary needs at least two points"
            }));
        }
        points.remove(index);
        Ok(())
    }

    /// How far `p` is from the edge of a boundary or area.
    pub fn shape_edge_distance(&self, shape: Shape, p: Point) -> Option<f64> {
        let points = self.shape_points(shape)?;
        Some(distance_to(points, shape.is_area(), p))
    }

    /// The courses a boundary or area shows on.
    pub fn shape_courses(&self, shape: Shape) -> CourseSet {
        let sets = match shape {
            Shape::Boundary(_) => &self.extras.boundary_courses,
            Shape::OutOfBounds(_) => &self.extras.out_of_bounds_courses,
        };
        sets.get(shape.index()).cloned().unwrap_or_default()
    }

    /// Chooses the courses a boundary or area shows on.
    pub fn set_shape_courses(&mut self, shape: Shape, courses: CourseSet) -> Result<(), EditError> {
        self.shape_points_mut(shape)?;
        self.align_course_sets();
        match shape {
            Shape::Boundary(i) => self.extras.boundary_courses[i] = courses,
            Shape::OutOfBounds(i) => self.extras.out_of_bounds_courses[i] = courses,
        }
        Ok(())
    }

    /// Shows a boundary or area on the named course only.
    pub fn show_shape_only_on(&mut self, shape: Shape, course: usize) -> Result<(), EditError> {
        let name = self
            .courses
            .get(course)
            .ok_or(EditError::NoCourse(course))?
            .name
            .clone();
        self.set_shape_courses(
            shape,
            CourseSet::Only(vec![crate::extras::CourseRef {
                course: Some(name),
                part: None,
            }]),
        )
    }

    /// True when a boundary or area shows in a view: a course by name, or
    /// the all controls view (`None`).
    pub fn shape_shown(&self, shape: Shape, course: Option<&str>) -> bool {
        let set = self.shape_courses(shape);
        match course {
            Some(name) => set.includes(name),
            None => set.includes_all_controls(),
        }
    }

    /// The boundaries shown in a view, with their places.
    pub fn boundaries_on(&self, course: Option<&str>) -> Vec<(usize, &Vec<Point>)> {
        self.boundaries
            .iter()
            .enumerate()
            .filter(|(i, _)| self.shape_shown(Shape::Boundary(*i), course))
            .collect()
    }

    /// The out-of-bounds areas shown in a view, with their places.
    pub fn out_of_bounds_on(&self, course: Option<&str>) -> Vec<(usize, &Vec<Point>)> {
        self.out_of_bounds
            .iter()
            .enumerate()
            .filter(|(i, _)| self.shape_shown(Shape::OutOfBounds(*i), course))
            .collect()
    }

    /// The legs of a course that can be bent, as indices into
    /// [`Event::controls`] (map issue points aren't run, so legs to them
    /// aren't drawn).
    pub fn course_legs(&self, course: usize) -> Vec<(usize, usize)> {
        let Some(c) = self.courses.get(course) else {
            return Vec::new();
        };
        let kind = |cc: &CourseControl| self.controls[cc.control].kind;
        c.controls
            .windows(2)
            .filter(|w| {
                kind(&w[0]) != ControlKind::MapIssue && kind(&w[1]) != ControlKind::MapIssue
            })
            .map(|w| (w[0].control, w[1].control))
            .collect()
    }

    /// What is under the pointer at `p`, within `radius` mm, in a view
    /// (a course, or `None` for all controls). Bends come first, then
    /// corners, then legs, then boundaries and areas, so a small thing on
    /// top of a big one can be picked. Controls are not looked for here.
    pub fn pick_at(&self, course: Option<usize>, p: Point, radius: f64) -> Option<Pick> {
        let name = course
            .and_then(|c| self.courses.get(c))
            .map(|c| c.name.as_str());
        let legs = course.map_or_else(Vec::new, |c| self.course_legs(c));

        let bend = legs
            .iter()
            .flat_map(|&(from, to)| {
                self.leg_bends(from, to)
                    .iter()
                    .enumerate()
                    .map(move |(index, b)| (Pick::Bend { from, to, index }, b.distance(p)))
            })
            .filter(|(_, d)| *d <= radius)
            .min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((pick, _)) = bend {
            return Some(pick);
        }

        let corner = self
            .shapes()
            .into_iter()
            .filter(|&s| self.shape_shown(s, name))
            .flat_map(|shape| {
                self.shape_points(shape)
                    .unwrap_or_default()
                    .iter()
                    .enumerate()
                    .map(move |(index, c)| (Pick::Corner { shape, index }, c.distance(p)))
            })
            .filter(|(_, d)| *d <= radius)
            .min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((pick, _)) = corner {
            return Some(pick);
        }

        let leg = legs
            .iter()
            .map(|&(from, to)| {
                let d = distance_to(&self.leg_path(from, to), false, p);
                (Pick::Leg { from, to }, d)
            })
            .filter(|(_, d)| *d <= radius)
            .min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((pick, _)) = leg {
            return Some(pick);
        }

        let shape = self
            .shapes()
            .into_iter()
            .filter(|&s| self.shape_shown(s, name))
            .filter_map(|s| {
                let points = self.shape_points(s)?;
                let d = distance_to(points, s.is_area(), p);
                // Inside an area counts as on it, though not as near as
                // its edge.
                let d = if s.is_area() && inside(points, p) {
                    d.min(radius)
                } else {
                    d
                };
                (d <= radius).then_some((Pick::Shape(s), d))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1));
        shape.map(|(pick, _)| pick)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit::Editor;

    fn p(x: f64, y: f64) -> Point {
        Point::new(x, y)
    }

    /// Start (0,0), controls at (30,0) and (30,30), finish (0,30); course
    /// "A" visits them in that order.
    fn sample() -> Event {
        let mut ev = Event {
            map_scale: Some(10000.0),
            ..Event::default()
        };
        let s = ev.add_control(ControlKind::Start, p(0.0, 0.0));
        let a = ev.add_control(ControlKind::Normal, p(30.0, 0.0));
        let b = ev.add_control(ControlKind::Normal, p(30.0, 30.0));
        let f = ev.add_control(ControlKind::Finish, p(0.0, 30.0));
        let course = ev.add_course("A").unwrap();
        for c in [s, a, b, f] {
            ev.add_to_course(course, c).unwrap();
        }
        ev
    }

    #[test]
    fn a_bend_goes_into_the_stretch_nearest_the_click() {
        let mut ev = sample();
        assert_eq!(ev.add_leg_bend(1, 2, p(40.0, 10.0)).unwrap(), 0);
        assert_eq!(ev.leg_bends(1, 2), &[p(40.0, 10.0)]);
        // Now the leg has two stretches: a click near the second goes
        // after the first bend, one near the first before it.
        assert_eq!(ev.add_leg_bend(1, 2, p(40.0, 25.0)).unwrap(), 1);
        assert_eq!(ev.add_leg_bend(1, 2, p(36.0, 2.0)).unwrap(), 0);
        assert_eq!(
            ev.leg_bends(1, 2),
            &[p(36.0, 2.0), p(40.0, 10.0), p(40.0, 25.0)]
        );
        assert_eq!(
            ev.leg_path(1, 2),
            vec![
                p(30.0, 0.0),
                p(36.0, 2.0),
                p(40.0, 10.0),
                p(40.0, 25.0),
                p(30.0, 30.0)
            ]
        );
    }

    #[test]
    fn bends_move_and_go_and_the_leg_entry_goes_with_the_last() {
        let mut ev = sample();
        ev.add_leg_bend(1, 2, p(40.0, 10.0)).unwrap();
        ev.move_leg_bend(1, 2, 0, p(45.0, 15.0)).unwrap();
        assert_eq!(ev.leg_bends(1, 2), &[p(45.0, 15.0)]);
        assert_eq!(ev.legs.len(), 1);
        ev.remove_leg_bend(1, 2, 0).unwrap();
        assert!(ev.legs.is_empty());
        assert_eq!(ev.remove_leg_bend(1, 2, 0), Err(EditError::NoPlace(0)));
        assert_eq!(
            ev.move_leg_bend(1, 2, 3, p(0.0, 0.0)),
            Err(EditError::NoPlace(3))
        );
        assert_eq!(
            ev.add_leg_bend(1, 9, p(0.0, 0.0)),
            Err(EditError::NoControl(9))
        );
        assert!(ev.add_leg_bend(1, 1, p(0.0, 0.0)).is_err());
        ev.add_leg_bend(1, 2, p(40.0, 10.0)).unwrap();
        ev.add_leg_bend(1, 2, p(40.0, 20.0)).unwrap();
        ev.clear_leg_bends(1, 2).unwrap();
        assert!(ev.legs.is_empty());
    }

    #[test]
    fn bending_a_leg_measures_the_course_again() {
        let mut ev = sample();
        ev.courses[0].length = Some(1000.0);
        let before = ev.course_length_m(0).unwrap();
        assert_eq!(before, 1000.0);
        ev.add_leg_bend(1, 2, p(60.0, 15.0)).unwrap();
        assert_eq!(ev.courses[0].length, None);
        // 30, two stretches of sqrt(30^2 + 15^2) and 30, at 1:10000.
        let leg = 2.0 * (30.0f64 * 30.0 + 15.0 * 15.0).sqrt();
        let want = (30.0 + leg + 30.0) * 10.0;
        assert!((ev.course_length_m(0).unwrap() - want).abs() < 1e-6);
    }

    fn with_template(ev: &mut Event, flagging: &str, extra: Vec<RawXml>) {
        let mut leg = RawXml::new("leg");
        let mut f = RawXml::new("flagging");
        f.set_attr("kind", flagging);
        leg.children.push(f);
        leg.children.extend(extra);
        let key = (ev.controls[1].id, ev.controls[2].id);
        ev.extras.legs.insert(key, leg);
    }

    fn flag(ev: &Event) -> RawXml {
        let key = (ev.controls[1].id, ev.controls[2].id);
        ev.extras.legs[&key].child("flagging").unwrap().clone()
    }

    #[test]
    fn flagging_follows_the_bend_it_starts_at() {
        let mut ev = sample();
        ev.add_leg_bend(1, 2, p(40.0, 10.0)).unwrap();
        ev.add_leg_bend(1, 2, p(40.0, 20.0)).unwrap();
        with_template(&mut ev, "beginning-part", vec![]);
        let key = (ev.controls[1].id, ev.controls[2].id);
        {
            let f = ev.extras.legs.get_mut(&key).unwrap().child_mut("flagging");
            f.set_attr("x", "40");
            f.set_attr("y", "10");
        }
        ev.move_leg_bend(1, 2, 0, p(42.0, 11.0)).unwrap();
        assert_eq!(flagging_point(&flag(&ev)), Some(p(42.0, 11.0)));
        // Taking it out moves the flagging to the next bend...
        ev.remove_leg_bend(1, 2, 0).unwrap();
        assert_eq!(flagging_point(&flag(&ev)), Some(p(40.0, 20.0)));
        // ...and with no bend left the whole leg is flagged.
        ev.remove_leg_bend(1, 2, 0).unwrap();
        let f = flag(&ev);
        assert_eq!(f.attr("kind"), Some("all"));
        assert_eq!(f.attr("x"), None);
    }

    #[test]
    fn a_map_issue_flag_keeps_a_bend_at_the_middle() {
        let mut ev = sample();
        ev.add_leg_bend(1, 2, p(40.0, 15.0)).unwrap();
        with_template(&mut ev, "map-issue-middle", vec![]);
        let key = (ev.controls[1].id, ev.controls[2].id);
        {
            let f = ev.extras.legs.get_mut(&key).unwrap().child_mut("flagging");
            f.set_attr("x", "40");
            f.set_attr("y", "15");
        }
        ev.remove_leg_bend(1, 2, 0).unwrap();
        assert_eq!(ev.leg_bends(1, 2), &[p(30.0, 15.0)]);
        assert_eq!(flagging_point(&flag(&ev)), Some(p(30.0, 15.0)));
    }

    #[test]
    fn gaps_stay_where_they_were_on_the_leg() {
        let mut ev = sample();
        let mut gaps = RawXml::new("gaps");
        let mut gap = RawXml::new("gap");
        gap.set_attr("start", "10");
        gap.set_attr("length", "5");
        gaps.children.push(gap);
        with_template(&mut ev, "none", vec![gaps]);
        // A bend put on the straight leg doesn't move the gap.
        ev.add_leg_bend(1, 2, p(30.0, 20.0)).unwrap();
        let key = (ev.controls[1].id, ev.controls[2].id);
        let g = ev.extras.legs[&key].child("gaps").unwrap().children[0].clone();
        let n = |k: &str| g.attr(k).unwrap().parse::<f64>().unwrap();
        assert!((n("start") - 10.0).abs() < 1e-9 && (n("length") - 5.0).abs() < 1e-9);
        // A bend far to the side puts the gap's ends on the new path, near
        // where they were.
        ev.move_leg_bend(1, 2, 0, p(30.0, 5.0)).unwrap();
        let g = ev.extras.legs[&key].child("gaps").unwrap().children[0].clone();
        let n = |k: &str| g.attr(k).unwrap().parse::<f64>().unwrap();
        assert!(n("start") > 0.0 && n("length") > 0.0);
        // A gap that would be thrown far away is dropped.
        ev.move_leg_bend(1, 2, 0, p(300.0, 5.0)).unwrap();
        assert!(ev.extras.legs[&key].child("gaps").is_none());
    }

    #[test]
    fn boundaries_and_areas_are_added_changed_and_deleted() {
        let mut ev = sample();
        assert!(ev.add_boundary(vec![p(0.0, 0.0)]).is_err());
        assert!(
            ev.add_out_of_bounds(vec![p(0.0, 0.0), p(1.0, 1.0)])
                .is_err()
        );
        let b = ev.add_boundary(vec![p(0.0, 5.0), p(20.0, 5.0)]).unwrap();
        let o = ev
            .add_out_of_bounds(vec![p(50.0, 0.0), p(60.0, 0.0), p(60.0, 10.0)])
            .unwrap();
        assert_eq!((b, o), (Shape::Boundary(0), Shape::OutOfBounds(0)));
        assert_eq!(ev.shapes(), vec![b, o]);
        assert_eq!(ev.shape_courses(b), CourseSet::All);

        // A corner in the stretch nearest the click.
        assert_eq!(ev.insert_corner(b, p(10.0, 7.0)).unwrap(), 1);
        assert_eq!(ev.insert_corner(o, p(65.0, 3.0)).unwrap(), 2);
        // The closing stretch of an area is the end of the list.
        assert_eq!(ev.insert_corner(o, p(52.0, 7.0)).unwrap(), 4);
        ev.move_corner(b, 1, p(10.0, 8.0)).unwrap();
        assert_eq!(ev.boundaries[0][1], p(10.0, 8.0));
        assert!(ev.move_corner(b, 9, p(0.0, 0.0)).is_err());

        ev.remove_corner(b, 1).unwrap();
        assert_eq!(
            ev.remove_corner(b, 0),
            Err(EditError::Refused("a boundary needs at least two points"))
        );
        ev.remove_corner(o, 4).unwrap();
        ev.remove_corner(o, 2).unwrap();
        assert!(ev.remove_corner(o, 0).is_err(), "an area keeps three");

        ev.delete_shape(b).unwrap();
        assert!(ev.boundaries.is_empty());
        assert_eq!(ev.delete_shape(b), Err(EditError::NoShape(0)));
        assert_eq!(ev.out_of_bounds.len(), 1);
    }

    #[test]
    fn the_courses_of_the_other_shapes_stay_matched_when_one_is_deleted() {
        let mut ev = sample();
        ev.add_course("B").unwrap();
        let first = ev.add_boundary(vec![p(0.0, 0.0), p(1.0, 0.0)]).unwrap();
        let second = ev.add_boundary(vec![p(0.0, 5.0), p(1.0, 5.0)]).unwrap();
        ev.show_shape_only_on(second, 1).unwrap();
        assert!(ev.shape_shown(first, Some("A")));
        assert!(ev.shape_shown(second, Some("B")));
        assert!(!ev.shape_shown(second, Some("A")));
        assert!(
            !ev.shape_shown(second, None),
            "not in the all controls view"
        );
        ev.delete_shape(first).unwrap();
        // What was second is now first, and still shows on B only.
        assert!(ev.shape_shown(Shape::Boundary(0), Some("B")));
        assert!(!ev.shape_shown(Shape::Boundary(0), Some("A")));
        assert_eq!(ev.boundaries_on(Some("A")).len(), 0);
        assert_eq!(ev.boundaries_on(Some("B")).len(), 1);
        assert!(ev.show_shape_only_on(Shape::Boundary(0), 5).is_err());
        // Back to all.
        ev.set_shape_courses(Shape::Boundary(0), CourseSet::All)
            .unwrap();
        assert_eq!(ev.boundaries_on(None).len(), 1);
    }

    #[test]
    fn picking_finds_bends_then_corners_then_legs_then_shapes() {
        let mut ev = sample();
        ev.add_leg_bend(1, 2, p(40.0, 15.0)).unwrap();
        let b = ev.add_boundary(vec![p(0.0, 8.0), p(20.0, 8.0)]).unwrap();
        let o = ev
            .add_out_of_bounds(vec![p(50.0, 0.0), p(60.0, 0.0), p(60.0, 10.0)])
            .unwrap();
        let at = |x: f64, y: f64| ev.pick_at(Some(0), p(x, y), 1.5);
        assert_eq!(
            at(40.5, 15.0),
            Some(Pick::Bend {
                from: 1,
                to: 2,
                index: 0
            })
        );
        assert_eq!(at(0.5, 8.5), Some(Pick::Corner { shape: b, index: 0 }));
        // On a leg away from the bend: the leg.
        assert_eq!(at(35.0, 7.5), Some(Pick::Leg { from: 1, to: 2 }));
        // On a boundary's edge, and inside an area.
        assert_eq!(at(10.0, 8.5), Some(Pick::Shape(b)));
        assert_eq!(at(57.0, 3.0), Some(Pick::Shape(o)));
        assert_eq!(at(100.0, 100.0), None);
        // The all controls view has no legs, so no bends either.
        assert_eq!(ev.pick_at(None, p(40.5, 15.0), 1.5), None);
        assert_eq!(ev.pick_at(None, p(10.0, 8.5), 1.5), Some(Pick::Shape(b)));
        // A shape that isn't on the course in view can't be picked.
        ev.add_course("B").unwrap();
        ev.show_shape_only_on(b, 1).unwrap();
        assert_eq!(ev.pick_at(Some(0), p(10.0, 8.5), 1.5), None);
    }

    #[test]
    fn course_legs_skip_map_issue_points() {
        let mut ev = sample();
        let issue = ev.add_control(ControlKind::MapIssue, p(5.0, 5.0));
        ev.insert_in_course(0, 1, issue).unwrap();
        // start, issue, a, b, finish: the legs touching the issue point
        // aren't drawn.
        assert_eq!(ev.course_legs(0), vec![(1, 2), (2, 3)]);
        assert!(ev.course_legs(7).is_empty());
    }

    #[test]
    fn each_edit_is_one_undo_step() {
        let mut ed = Editor::new(sample());
        ed.edit(|ev| ev.add_leg_bend(1, 2, p(40.0, 10.0))).unwrap();
        ed.edit(|ev| ev.add_boundary(vec![p(0.0, 5.0), p(5.0, 5.0)]))
            .unwrap();
        assert!(ed.is_dirty());
        assert!(ed.undo());
        assert!(ed.event().boundaries.is_empty());
        assert!(ed.undo());
        assert!(ed.event().legs.is_empty());
        // A refused edit leaves no step.
        assert!(ed.edit(|ev| ev.remove_leg_bend(1, 2, 0)).is_err());
        assert!(!ed.can_undo());
    }
}
