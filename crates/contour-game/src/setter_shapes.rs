//! Bending legs and drawing boundaries and out-of-bounds areas in the
//! setter.
//!
//! With the Select tool a press on a leg grabs it: dragging puts a bend in
//! it, and dragging a bend moves it. A press on a boundary or an
//! out-of-bounds area selects it and shows its corners, which can be
//! dragged; dragging a selected shape's edge puts a corner in. Delete
//! takes out the selected bend, corner or shape. The Boundary and Out of
//! bounds tools draw a new one point by point: click the last point again
//! (or press Enter) to finish, Esc to give up.
//!
//! The model and its checks are in `contour_map::shapes`; this is the
//! mouse side and the drawing of handles.

use bevy::prelude::*;
use contour_map::{EditError, Event, Pick, Point, Shape};
use contour_render::{control_numbers, leg_line};

use crate::setter::{PICK_PX, Sel, Session, SetterGizmos, Tool};

/// A boundary or area being drawn, point by point.
pub struct Drawing {
    pub area: bool,
    pub points: Vec<Point>,
}

impl Drawing {
    fn least(&self) -> usize {
        if self.area { 3 } else { 2 }
    }
}

/// What dragging a bend or a corner will do.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Reshape {
    /// A bend of the leg `from` to `to`; `None` puts a new one in where
    /// the leg was grabbed.
    Bend {
        from: usize,
        to: usize,
        index: Option<usize>,
    },
    /// A corner of a boundary or area; `None` puts a new one in where the
    /// edge was grabbed.
    Corner { shape: Shape, index: Option<usize> },
}

impl Reshape {
    /// Does the reshaping to an event: the grabbed point goes to `at`, a
    /// new one made at `start`. Returns what is then selected.
    pub fn apply(self, ev: &mut Event, start: Point, at: Point) -> Result<Pick, EditError> {
        match self {
            Reshape::Bend {
                from,
                to,
                index: Some(index),
            } => {
                ev.move_leg_bend(from, to, index, at)?;
                Ok(Pick::Bend { from, to, index })
            }
            Reshape::Bend {
                from,
                to,
                index: None,
            } => {
                let index = ev.add_leg_bend(from, to, start)?;
                ev.move_leg_bend(from, to, index, at)?;
                Ok(Pick::Bend { from, to, index })
            }
            Reshape::Corner {
                shape,
                index: Some(index),
            } => {
                ev.move_corner(shape, index, at)?;
                Ok(Pick::Corner { shape, index })
            }
            Reshape::Corner { shape, index: None } => {
                let index = ev.insert_corner(shape, start)?;
                ev.move_corner(shape, index, at)?;
                Ok(Pick::Corner { shape, index })
            }
        }
    }
}

/// What a press with the Select tool landed on.
pub enum Pressed {
    Control(usize),
    /// Something that can be dragged; `grab` is the thing's position minus
    /// the pointer's, so it doesn't jump.
    Reshape {
        what: Reshape,
        grab: Point,
    },
    /// The number of a control, to be dragged by its centre.
    Number {
        place: usize,
        control: usize,
        grab: Point,
    },
    /// A leg or shape that is selected now but can't be dragged.
    Picked,
    Nothing,
}

impl Session {
    /// The press of the left button with the Select tool at `p`: selects
    /// what is there.
    pub fn press(&mut self, p: Point, mm_per_px: f32) -> Pressed {
        self.status.clear();
        if let Some(control) = self.control_under(p, mm_per_px, false, None) {
            self.select(control);
            self.picked = None;
            return Pressed::Control(control);
        }
        // The numbers beside the controls of the course in view.
        if let Some(ci) = self.course() {
            let ev = self.event();
            let slack = f64::from(4.0 * mm_per_px);
            let found = control_numbers(ev, &ev.courses[ci], self.standard)
                .into_iter()
                .find(|b| b.contains(p, slack));
            if let Some(b) = found {
                self.picked = None;
                self.sel = Some(Sel {
                    control: b.control,
                    place: Some(b.place),
                });
                return Pressed::Number {
                    place: b.place,
                    control: b.control,
                    grab: b.centre - p,
                };
            }
        }
        let radius = f64::from(PICK_PX * mm_per_px);
        let before = self.picked;
        let pick = self.event().pick_at(self.course(), p, radius);
        self.sel = None;
        self.picked = pick;
        let at = |q: Option<&Point>| q.copied().unwrap_or(p) - p;
        match pick {
            Some(Pick::Bend { from, to, index }) => Pressed::Reshape {
                what: Reshape::Bend {
                    from,
                    to,
                    index: Some(index),
                },
                grab: at(self.event().leg_bends(from, to).get(index)),
            },
            Some(Pick::Corner { shape, index }) => Pressed::Reshape {
                what: Reshape::Corner {
                    shape,
                    index: Some(index),
                },
                grab: at(self
                    .event()
                    .shape_points(shape)
                    .and_then(|pts| pts.get(index))),
            },
            Some(Pick::Leg { from, to }) => Pressed::Reshape {
                what: Reshape::Bend {
                    from,
                    to,
                    index: None,
                },
                grab: Point::default(),
            },
            Some(Pick::Shape(shape)) => {
                // An edge that was already selected can be dragged to put
                // a corner in.
                let on_edge = before == pick
                    && self
                        .event()
                        .shape_edge_distance(shape, p)
                        .is_some_and(|d| d <= radius);
                if on_edge {
                    Pressed::Reshape {
                        what: Reshape::Corner { shape, index: None },
                        grab: Point::default(),
                    }
                } else {
                    Pressed::Picked
                }
            }
            None => Pressed::Nothing,
        }
    }

    /// A drag of a bend or corner ended with the pointer at `at`.
    pub fn commit_reshape(&mut self, what: Reshape, start: Point, at: Point) {
        match self.editor.edit(|ev| what.apply(ev, start, at)) {
            Ok(pick) => {
                self.picked = Some(pick);
                self.status.clear();
            }
            Err(e) => self.status = e.to_string(),
        }
    }

    /// A drag of a control's number ended with its centre at `at`.
    pub fn commit_number(&mut self, place: usize, control: usize, at: Point) {
        let Some(ci) = self.course() else {
            return;
        };
        let offset = at - self.event().controls[control].position;
        if let Err(e) = self
            .editor
            .edit(|ev| ev.set_number_offset(ci, place, Some(offset)))
        {
            self.status = e.to_string();
        }
    }

    /// True when the selected control's number has been moved by hand.
    pub fn number_moved(&self) -> bool {
        let (
            Some(ci),
            Some(Sel {
                place: Some(place), ..
            }),
        ) = (self.course(), self.sel)
        else {
            return false;
        };
        self.event().courses[ci]
            .controls
            .get(place)
            .is_some_and(|cc| cc.number_offset.is_some())
    }

    /// Puts the selected control's number back where it goes by itself.
    pub fn reset_number(&mut self) {
        let (
            Some(ci),
            Some(Sel {
                place: Some(place), ..
            }),
        ) = (self.course(), self.sel)
        else {
            return;
        };
        if let Err(e) = self.editor.edit(|ev| ev.set_number_offset(ci, place, None)) {
            self.status = e.to_string();
        }
    }

    /// Delete with a bend, corner, leg or shape selected.
    pub fn delete_picked(&mut self) {
        let Some(pick) = self.picked else {
            return;
        };
        let result = self.editor.edit(|ev| match pick {
            Pick::Bend { from, to, index } => ev.remove_leg_bend(from, to, index).map(|()| None),
            Pick::Corner { shape, index } => ev
                .remove_corner(shape, index)
                .map(|()| Some(Pick::Shape(shape))),
            Pick::Leg { from, to } => ev.clear_leg_bends(from, to).map(|()| None),
            Pick::Shape(shape) => ev.delete_shape(shape).map(|()| None),
        });
        match result {
            Ok(next) => {
                self.picked = next;
                self.status.clear();
            }
            Err(e) => self.status = e.to_string(),
        }
    }

    /// Takes all the bends out of the selected leg.
    pub fn straighten(&mut self) {
        let (Some(Pick::Leg { from, to }) | Some(Pick::Bend { from, to, .. })) = self.picked else {
            return;
        };
        match self.editor.edit(|ev| ev.clear_leg_bends(from, to)) {
            Ok(()) => self.picked = Some(Pick::Leg { from, to }),
            Err(e) => self.status = e.to_string(),
        }
    }

    /// The boundary or area selected, if one is (or one of its corners).
    pub fn picked_shape(&self) -> Option<Shape> {
        match self.picked? {
            Pick::Shape(shape) | Pick::Corner { shape, .. } => Some(shape),
            _ => None,
        }
    }

    /// Shows the selected boundary or area on the course in view only, or
    /// on all courses again.
    pub fn restrict_shape(&mut self, only_this_course: bool) {
        let (Some(shape), course) = (self.picked_shape(), self.course()) else {
            return;
        };
        let result = self.editor.edit(|ev| match (only_this_course, course) {
            (true, Some(c)) => ev.show_shape_only_on(shape, c),
            _ => ev.set_shape_courses(shape, contour_map::extras::CourseSet::All),
        });
        if let Err(e) = result {
            self.status = e.to_string();
        }
    }

    /// What is selected, in words, with the number of bends or corners.
    pub fn picked_text(&self) -> Option<(String, String)> {
        let ev = self.event();
        Some(match self.picked? {
            Pick::Bend { from, to, .. } | Pick::Leg { from, to } => {
                let bends = ev.leg_bends(from, to).len();
                let name = |c: usize| match ev.controls[c].kind {
                    contour_map::ControlKind::Start => "start".to_string(),
                    contour_map::ControlKind::Finish => "finish".to_string(),
                    _ => ev.controls[c]
                        .code
                        .as_ref()
                        .map_or("control".to_string(), |code| format!("control {code}")),
                };
                (
                    "Leg".to_string(),
                    format!(
                        "From {} to {}. {} {}.",
                        name(from),
                        name(to),
                        bends,
                        if bends == 1 { "bend" } else { "bends" }
                    ),
                )
            }
            Pick::Corner { shape, .. } | Pick::Shape(shape) => {
                let points = ev.shape_points(shape)?.len();
                let (title, unit) = if shape.is_area() {
                    ("Out of bounds area", "corners")
                } else {
                    ("Uncrossable boundary", "points")
                };
                let on = match ev.shape_courses(shape) {
                    contour_map::extras::CourseSet::All => "all courses".to_string(),
                    contour_map::extras::CourseSet::Only(refs) => {
                        let names: Vec<String> = refs
                            .iter()
                            .map(|r| r.course.clone().unwrap_or_else(|| "all controls".into()))
                            .collect();
                        names.join(", ")
                    }
                };
                (
                    title.to_string(),
                    format!("{points} {unit}. Shows on {on}."),
                )
            }
        })
    }

    // Drawing a new boundary or area.

    /// A click with the Boundary or Out of bounds tool.
    pub fn click_draw(&mut self, p: Point, mm_per_px: f32) {
        let area = self.tool == Tool::OutOfBounds;
        let radius = f64::from(PICK_PX * mm_per_px);
        let drawing = self.drawing.get_or_insert_with(|| Drawing {
            area,
            points: Vec::new(),
        });
        // A click on the last point again (or on the first, to close an
        // area) finishes.
        let done = drawing.points.len() >= drawing.least()
            && (drawing
                .points
                .last()
                .is_some_and(|l| l.distance(p) <= radius)
                || (area
                    && drawing
                        .points
                        .first()
                        .is_some_and(|f| f.distance(p) <= radius)));
        if done {
            self.finish_drawing();
        } else {
            drawing.points.push(p);
            self.status.clear();
        }
    }

    /// Adds what has been drawn to the event, if it has enough points.
    pub fn finish_drawing(&mut self) {
        let Some(drawing) = &self.drawing else {
            return;
        };
        if drawing.points.len() < drawing.least() {
            self.status = format!("Needs at least {} points.", drawing.least());
            return;
        }
        let Some(drawing) = self.drawing.take() else {
            return;
        };
        let result = self.editor.edit(|ev| {
            if drawing.area {
                ev.add_out_of_bounds(drawing.points)
            } else {
                ev.add_boundary(drawing.points)
            }
        });
        match result {
            Ok(shape) => {
                self.picked = Some(Pick::Shape(shape));
                self.sel = None;
                self.status.clear();
            }
            Err(e) => self.status = e.to_string(),
        }
    }

    pub fn cancel_drawing(&mut self) {
        self.drawing = None;
        self.status.clear();
    }
}

/// A small square handle on a bend or corner.
fn square(centre: Point, half: f64) -> Vec<Vec2> {
    let c = |dx: f64, dy: f64| Vec2::new((centre.x + dx) as f32, (centre.y + dy) as f32);
    vec![
        c(-half, -half),
        c(half, -half),
        c(half, half),
        c(-half, half),
        c(-half, -half),
    ]
}

/// Draws the handles of bends and corners, the selected leg or shape, and
/// the boundary being drawn. `ev` is the event with any drag applied.
pub fn draw_handles(
    gizmos: &mut Gizmos<SetterGizmos>,
    session: &Session,
    ev: &Event,
    cursor: Option<Point>,
    mm_per_px: f32,
    ink: Color,
) {
    let half = f64::from(3.5 * mm_per_px);
    let dark = Color::srgb(0.1, 0.1, 0.1);
    let course = session.course();
    let name = course
        .and_then(|c| ev.courses.get(c))
        .map(|c| c.name.as_str());

    // Bends on the legs of the course in view.
    if let Some(c) = course {
        for (from, to) in ev.course_legs(c) {
            for (i, bend) in ev.leg_bends(from, to).iter().enumerate() {
                let picked = session.picked == Some(Pick::Bend { from, to, index: i });
                let h = if picked { half * 1.5 } else { half };
                gizmos.linestrip_2d(square(*bend, h), if picked { dark } else { ink });
            }
        }
        // The leg selected, drawn over the course in the dark.
        if let Some(Pick::Leg { from, to } | Pick::Bend { from, to, .. }) = session.picked
            && let Some(line) = leg_line(ev, from, to, session.standard)
        {
            gizmos.linestrip_2d(line.iter().map(|p| Vec2::new(p.x as f32, p.y as f32)), dark);
        }
    }

    // The selected boundary or area, in the dark, with its corners.
    if let Some(shape) = session.picked_shape()
        && ev.shape_shown(shape, name)
        && let Some(points) = ev.shape_points(shape)
    {
        let mut line: Vec<Vec2> = points
            .iter()
            .map(|p| Vec2::new(p.x as f32, p.y as f32))
            .collect();
        if shape.is_area()
            && let Some(first) = line.first().copied()
        {
            line.push(first);
        }
        gizmos.linestrip_2d(line, dark);
        for (i, corner) in points.iter().enumerate() {
            let picked = session.picked == Some(Pick::Corner { shape, index: i });
            let h = if picked { half * 1.5 } else { half };
            gizmos.linestrip_2d(square(*corner, h), dark);
        }
    }

    // What is being drawn, with a line to the pointer.
    if let Some(drawing) = &session.drawing {
        let mut line: Vec<Vec2> = drawing
            .points
            .iter()
            .map(|p| Vec2::new(p.x as f32, p.y as f32))
            .collect();
        if let Some(c) = cursor {
            line.push(Vec2::new(c.x as f32, c.y as f32));
            if drawing.area
                && let Some(first) = line.first().copied()
            {
                line.push(first);
            }
        }
        gizmos.linestrip_2d(line, ink);
        for p in &drawing.points {
            gizmos.linestrip_2d(square(*p, half), ink);
        }
    }
}
