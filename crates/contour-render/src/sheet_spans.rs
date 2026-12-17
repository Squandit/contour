//! Where the rows of a description sheet are in its picture, so a screen
//! can tell which control a click on the sheet is on.
//!
//! The sheet is laid out in `description.rs`; this asks it for sizes only
//! (`sheet_size`), through its public interface, so it keeps working
//! whatever the layout is. A row's height is the difference in height
//! between the sheet up to that control and the sheet up to the one
//! before. The sheet is measured in one column, which is how a scrolling
//! sheet is drawn.

use contour_map::course::{Course, Event};

use crate::description::{SheetOptions, sheet_rows, sheet_size};

/// The rows of one control (or the start, or the finish) in the picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RowSpan {
    /// Its place in the course's list of controls.
    pub place: usize,
    /// Top and bottom edges, in pixels from the top of the picture.
    pub top: f32,
    pub bottom: f32,
}

/// A sheet in one column: the size of its picture and where its rows are.
#[derive(Clone, Debug, PartialEq)]
pub struct SheetSpans {
    pub size: (u32, u32),
    pub rows: Vec<RowSpan>,
}

/// The size of the sheet for `course`, drawn in one column with `opts`
/// (its `columns` is ignored), and where each control's row is. Places
/// that have no row (crossing points) are left out.
pub fn sheet_spans(event: &Event, course: &Course, opts: &SheetOptions) -> SheetSpans {
    let one = SheetOptions {
        columns: 1,
        ..*opts
    };
    let cell = one.cell_px;
    let upto = |count: usize| {
        let mut c = course.clone();
        c.controls.truncate(count);
        sheet_size(event, &c, &one)
    };
    // The header rows (title and course line) are a cell tall each; what
    // is left of the empty sheet's height is the margin, top and bottom.
    let header = sheet_rows(event, &upto_course(course, 0)) as f32;
    let empty = upto(0).1 as f32;
    let margin = ((empty - header * cell) / 2.0).max(0.0);
    let mut y = margin + header * cell;
    let mut before = empty;
    let mut rows = Vec::new();
    for place in 0..course.controls.len() {
        let now = upto(place + 1).1 as f32;
        let height = now - before;
        before = now;
        if height > 0.5 {
            rows.push(RowSpan {
                place,
                top: y,
                bottom: y + height,
            });
            y += height;
        }
    }
    SheetSpans {
        size: sheet_size(event, course, &one),
        rows,
    }
}

fn upto_course(course: &Course, count: usize) -> Course {
    let mut c = course.clone();
    c.controls.truncate(count);
    c
}

impl SheetSpans {
    /// The place of the control whose row is `y` pixels down the picture.
    pub fn place_at(&self, y: f32) -> Option<usize> {
        self.rows
            .iter()
            .find(|r| y >= r.top && y < r.bottom)
            .map(|r| r.place)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use contour_map::course::DescriptionStyle;
    use contour_map::{ControlKind, Point};

    fn event() -> Event {
        let mut ev = Event {
            title: "Club night".into(),
            map_scale: Some(10000.0),
            ..Event::default()
        };
        let s = ev.add_control(ControlKind::Start, Point::new(0.0, 0.0));
        let a = ev.add_control(ControlKind::Normal, Point::new(30.0, 0.0));
        let b = ev.add_control(ControlKind::Normal, Point::new(30.0, 30.0));
        let x = ev.add_control(ControlKind::CrossingPoint, Point::new(20.0, 20.0));
        let f = ev.add_control(ControlKind::Finish, Point::new(0.0, 30.0));
        for (c, boxes) in [
            (a, [("D", "2.4"), ("E", "8.6"), ("G", "11.1S")].as_slice()),
            (
                b,
                [
                    ("C", "0.1N"),
                    ("D", "5.8"),
                    ("E", "8.1"),
                    ("F", "9.2"),
                    ("G", "11.4SE"),
                    ("H", "12.1"),
                ]
                .as_slice(),
            ),
        ] {
            for (col, r) in boxes {
                ev.set_description_box(c, col, Some(r)).unwrap();
            }
        }
        let course = ev.add_course("A").unwrap();
        for c in [s, a, x, b, f] {
            ev.add_to_course(course, c).unwrap();
        }
        ev
    }

    #[test]
    fn rows_follow_one_another_down_the_sheet() {
        let ev = event();
        for style in [
            DescriptionStyle::Symbols,
            DescriptionStyle::Text,
            DescriptionStyle::SymbolsAndText,
        ] {
            let opts = SheetOptions {
                cell_px: 48.0,
                columns: 3,
                style,
            };
            let spans = sheet_spans(&ev, &ev.courses[0], &opts);
            // Start, two controls and the finish; the crossing point has
            // no row.
            let places: Vec<usize> = spans.rows.iter().map(|r| r.place).collect();
            assert_eq!(places, [0, 1, 3, 4], "{style:?}");
            for w in spans.rows.windows(2) {
                assert!((w[0].bottom - w[1].top).abs() < 0.01, "{style:?} {w:?}");
            }
            for r in &spans.rows {
                assert!(r.bottom - r.top >= 47.0, "{style:?} {r:?}");
            }
            // Under the two header rows, and above the bottom margin.
            let first = spans.rows[0].top;
            assert!(first >= 2.0 * 48.0, "{style:?} {first}");
            let last = spans.rows.last().unwrap().bottom;
            assert!(last < spans.size.1 as f32, "{style:?}");
            assert!(spans.size.1 as f32 - last < 20.0, "{style:?}");
            // One column, whatever was asked for.
            let single = sheet_size(&ev, &ev.courses[0], &SheetOptions { columns: 1, ..opts });
            assert_eq!(spans.size, single);
        }
    }

    #[test]
    fn a_long_text_description_makes_a_taller_row() {
        let ev = event();
        let text = SheetOptions {
            cell_px: 48.0,
            columns: 1,
            style: DescriptionStyle::Text,
        };
        let spans = sheet_spans(&ev, &ev.courses[0], &text);
        let height = |place: usize| {
            let r = spans.rows.iter().find(|r| r.place == place).unwrap();
            r.bottom - r.top
        };
        // The control described in six boxes needs more lines than the
        // start, which is just "Start".
        assert!(height(3) > height(0), "{} {}", height(3), height(0));
        // A click in a row finds its control.
        let r = spans.rows[2];
        assert_eq!(spans.place_at((r.top + r.bottom) / 2.0), Some(3));
        assert_eq!(spans.place_at(1.0), None, "the header");
        assert_eq!(spans.place_at(1.0e6), None);
    }

    #[test]
    fn an_empty_course_has_no_rows() {
        let mut ev = event();
        ev.add_course("B").unwrap();
        let spans = sheet_spans(
            &ev,
            &ev.courses[1],
            &SheetOptions::new(DescriptionStyle::Symbols),
        );
        assert!(spans.rows.is_empty());
        assert!(spans.size.1 > 0);
    }
}
