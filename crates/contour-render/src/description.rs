//! The control description sheet (IOF 2018 layout) for a course: a header
//! with the course name, length and climb, one row per control in columns
//! A to H, and the line from the last control to the finish. Drawn to a
//! pixmap in black on white with vector symbols, so it stays sharp at any
//! size; the game puts it on the description holder.
//!
//! The boxes come from the course file (Purple Pen stores each one as an
//! `iof-2004-ref`). Symbols we don't draw show their code, so nothing is
//! silently missing. Text descriptions use a small built-in stroke font,
//! capitals only, until the game has a licensed proportional font.
//!
//! A long course can be laid out in several side-by-side columns of rows,
//! the way sheets are printed on maps, so the holder doesn't have to be
//! tall and thin.

mod canvas;
mod font;
mod refs;
mod symbols;
mod wording;

use contour_map::course::{ControlKind, Course, DescriptionStyle, Event};
use contour_map::geometry::Point;
use tiny_skia as sk;

use canvas::Canvas;
use font::{chars_that_fit, draw_distance, draw_text, draw_text_centred, text_width, wrap};
use symbols::draw_shapes;

pub use refs::{Column as SymbolColumn, Entry as SymbolEntry, TABLE as SYMBOL_TABLE};
pub use symbols::is_known as symbol_is_known;

/// Width of the text part of a row, in cells.
const TEXT_W: f32 = 16.0;
/// Height of text capitals in the text part, in cells.
const TEXT_H: f32 = 0.34;
/// White space round the sheet and between columns of rows, in cells.
const MARGIN: f32 = 0.15;
const GAP: f32 = 0.35;

/// How to draw a sheet.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SheetOptions {
    /// Side of one box, in pixels.
    pub cell_px: f32,
    /// How many side-by-side columns of rows to lay the sheet out in.
    pub columns: u32,
    /// Symbols, text, or both.
    pub style: DescriptionStyle,
}

impl SheetOptions {
    pub fn new(style: DescriptionStyle) -> Self {
        SheetOptions {
            cell_px: 64.0,
            columns: 1,
            style,
        }
    }

    fn symbols(&self) -> bool {
        self.style != DescriptionStyle::Text
    }

    fn text(&self) -> bool {
        self.style != DescriptionStyle::Symbols
    }

    /// Width of one column of rows, in cells.
    fn block_cells(&self) -> f32 {
        let boxes = if self.symbols() { 8.0 } else { 2.0 };
        boxes + if self.text() { TEXT_W } else { 0.0 }
    }

    /// Where the text part starts, in cells from the left of a block.
    fn text_at(&self) -> f32 {
        if self.symbols() { 8.0 } else { 2.0 }
    }
}

#[derive(Debug)]
struct ControlRow {
    /// `None` for the start.
    number: Option<u32>,
    code: String,
    /// The refs of columns C to H.
    boxes: [Option<String>; 6],
    text: String,
}

#[derive(Debug)]
struct SpecialRow {
    iof_ref: String,
    /// Distance for the finish lines and the line from the map issue point
    /// to the start triangle, to the nearest 10 m.
    metres: Option<f64>,
    text: String,
}

#[derive(Debug)]
enum Item {
    Title(String),
    CourseLine {
        name: String,
        length_m: Option<f64>,
        climb_m: Option<f64>,
    },
    Control(ControlRow),
    Special(SpecialRow),
}

/// An item with its text wrapped and its height decided.
struct Placed {
    item: Item,
    lines: Vec<String>,
    /// Height in cells.
    h: f32,
}

struct Layout {
    placed: Vec<Placed>,
    /// Item indices of each column of rows, left to right.
    blocks: Vec<Vec<usize>>,
    size: (u32, u32),
}

fn column_of(name: &str) -> Option<usize> {
    let mut chars = name.chars();
    let c = chars.next()?;
    (chars.next().is_none() && ('C'..='H').contains(&c)).then(|| c as usize - 'C' as usize)
}

/// Path length through `points` in paper mm.
fn path_mm(points: &[Point]) -> f64 {
    points.windows(2).map(|w| w[0].distance(w[1])).sum()
}

/// The stops of the course that are run (not map issue points), as indices
/// into `event.controls`.
fn run_stops(event: &Event, course: &Course) -> Vec<usize> {
    course
        .controls
        .iter()
        .map(|cc| cc.control)
        .filter(|&c| event.controls[c].kind != ControlKind::MapIssue)
        .collect()
}

/// Length in paper mm of the leg between two controls, bends included.
fn leg_mm(event: &Event, from: usize, to: usize) -> f64 {
    let mut pts = vec![event.controls[from].position];
    pts.extend_from_slice(event.leg_bends(from, to));
    pts.push(event.controls[to].position);
    path_mm(&pts)
}

fn items(event: &Event, course: &Course) -> Vec<Item> {
    let stops = run_stops(event, course);
    // Paper mm to ground metres.
    let to_m = event.map_scale.map(|s| s / 1000.0);
    let length_m = course.length.or_else(|| {
        let mm: f64 = stops.windows(2).map(|w| leg_mm(event, w[0], w[1])).sum();
        to_m.map(|k| mm * k).filter(|m| *m > 0.0)
    });

    let mut out = Vec::new();
    if !event.title.trim().is_empty() {
        out.push(Item::Title(event.title.trim().to_string()));
    }
    out.push(Item::CourseLine {
        name: course.name.clone(),
        length_m,
        climb_m: course.climb,
    });

    let mut number = 0;
    for cc in &course.controls {
        let control = &event.controls[cc.control];
        let mut boxes: [Option<String>; 6] = Default::default();
        let mut all = None;
        for b in &control.description {
            if b.column == "all" {
                all = Some(b.iof_ref.clone());
            } else if let Some(i) = column_of(&b.column) {
                boxes[i] = Some(b.iof_ref.clone());
            }
        }
        match control.kind {
            ControlKind::Finish => {
                let metres = to_m.and_then(|k| {
                    let at = stops.iter().position(|&s| s == cc.control)?;
                    let prev = *stops.get(at.checked_sub(1)?)?;
                    Some((leg_mm(event, prev, cc.control) * k / 10.0).round() * 10.0)
                });
                let iof_ref = all.unwrap_or_else(|| "14.3".to_string());
                out.push(Item::Special(SpecialRow {
                    text: wording::special_text(&iof_ref, metres),
                    iof_ref,
                    metres,
                }));
            }
            _ if all.is_some() || control.kind == ControlKind::MapIssue => {
                let iof_ref = all.unwrap_or_else(|| "13.6".to_string());
                // From a map issue point, the distance to the start
                // triangle: the next place on the course that is run.
                let metres = (control.kind == ControlKind::MapIssue)
                    .then(|| {
                        let k = to_m?;
                        let at = course
                            .controls
                            .iter()
                            .position(|c| c.control == cc.control)?;
                        let next = course.controls[at + 1..]
                            .iter()
                            .map(|c| c.control)
                            .find(|&c| event.controls[c].kind != ControlKind::MapIssue)?;
                        Some((leg_mm(event, cc.control, next) * k / 10.0).round() * 10.0)
                    })
                    .flatten();
                out.push(Item::Special(SpecialRow {
                    text: wording::special_text(&iof_ref, metres),
                    iof_ref,
                    metres,
                }));
            }
            ControlKind::Start => {
                let described = wording::control_text(&boxes);
                out.push(Item::Control(ControlRow {
                    number: None,
                    code: String::new(),
                    text: if described.is_empty() {
                        "Start".to_string()
                    } else {
                        format!("Start: {described}")
                    },
                    boxes,
                }));
            }
            ControlKind::Normal | ControlKind::MapExchange => {
                number += 1;
                out.push(Item::Control(ControlRow {
                    number: Some(number),
                    code: control.code.clone().unwrap_or_default(),
                    text: wording::control_text(&boxes),
                    boxes,
                }));
            }
            // Crossing points with no description line aren't listed.
            ControlKind::CrossingPoint | ControlKind::MapIssue => {}
        }
    }
    out
}

fn build(event: &Event, course: &Course, opts: &SheetOptions) -> Layout {
    let cap = chars_that_fit((TEXT_W - 0.3) * opts.cell_px, TEXT_H * opts.cell_px);
    let placed: Vec<Placed> = items(event, course)
        .into_iter()
        .map(|item| {
            let text = match &item {
                Item::Control(r) => Some(&r.text),
                Item::Special(r) => Some(&r.text),
                _ => None,
            };
            let lines = match text {
                Some(t) if opts.text() => wrap(t, cap),
                _ => Vec::new(),
            };
            let h = if lines.len() <= 1 {
                1.0
            } else {
                0.5 * lines.len() as f32 + 0.2
            };
            Placed { item, lines, h }
        })
        .collect();

    let columns = opts.columns.max(1) as usize;
    let total: f32 = placed.iter().map(|p| p.h).sum();
    let share = (total / columns as f32).max(1e-3);
    let mut blocks: Vec<Vec<usize>> = Vec::new();
    let mut before = 0.0;
    for (i, p) in placed.iter().enumerate() {
        let b = (((before + p.h / 2.0) / share) as usize).min(columns - 1);
        while blocks.len() <= b {
            blocks.push(Vec::new());
        }
        blocks[b].push(i);
        before += p.h;
    }
    if blocks.is_empty() {
        blocks.push(Vec::new());
    }
    let rows_h = blocks
        .iter()
        .map(|b| b.iter().map(|&i| placed[i].h).sum::<f32>())
        .fold(0.0, f32::max);
    let n = blocks.len() as f32;
    let w = 2.0 * MARGIN + n * opts.block_cells() + (n - 1.0) * GAP;
    let h = 2.0 * MARGIN + rows_h;
    Layout {
        placed,
        blocks,
        size: (
            (w * opts.cell_px).ceil().max(1.0) as u32,
            (h * opts.cell_px).ceil().max(1.0) as u32,
        ),
    }
}

/// Size in pixels of the sheet for `course`.
pub fn sheet_size(event: &Event, course: &Course, opts: &SheetOptions) -> (u32, u32) {
    build(event, course, opts).size
}

/// How many rows the sheet has (header lines, start, controls, special
/// lines and finish), to choose a number of columns.
pub fn sheet_rows(event: &Event, course: &Course) -> usize {
    items(event, course).len()
}

/// Draws the description sheet for `course` to a new white pixmap.
pub fn draw_sheet(event: &Event, course: &Course, opts: &SheetOptions) -> sk::Pixmap {
    let layout = build(event, course, opts);
    let (w, h) = layout.size;
    let mut pixmap = sk::Pixmap::new(w, h).expect("sheet size is not zero");
    pixmap.fill(sk::Color::WHITE);
    let mut canvas = Canvas::new(&mut pixmap);
    let s = Sheet {
        cell: opts.cell_px,
        opts,
    };
    for (b, rows) in layout.blocks.iter().enumerate() {
        let x0 = (MARGIN + b as f32 * (opts.block_cells() + GAP)) * s.cell;
        let mut y = MARGIN * s.cell;
        let mut controls_seen = 0;
        for &i in rows {
            let p = &layout.placed[i];
            let top = y;
            y += p.h * s.cell;
            s.draw_item(&mut canvas, p, x0, top);
            // A thicker line after every third control, and round the
            // header, the start and the special lines.
            let thick_below = match &p.item {
                Item::Control(r) if r.number.is_some() => {
                    controls_seen += 1;
                    controls_seen % 3 == 0
                }
                _ => true,
            };
            let thick_above = matches!(p.item, Item::Special(_));
            let right = x0 + opts.block_cells() * s.cell;
            if thick_below {
                canvas.rule((x0, y), (right, y), s.thick());
            }
            if thick_above {
                canvas.rule((x0, top), (right, top), s.thick());
            }
        }
        // The outside of the column.
        let (l, t) = (x0, MARGIN * s.cell);
        let r = x0 + opts.block_cells() * s.cell;
        canvas.line(&[(l, t), (r, t), (r, y), (l, y)], s.thick(), true);
    }
    pixmap
}

/// Draws the symbol for `iof_ref` centred in the box with the given centre
/// and side, or the code itself when we have no symbol for it.
pub fn draw_symbol(pixmap: &mut sk::Pixmap, iof_ref: &str, centre: (f32, f32), cell: f32) {
    let mut canvas = Canvas::new(pixmap);
    draw_box(&mut canvas, iof_ref, centre, cell);
}

/// Draws a whole-line symbol (the special instructions and the finish
/// lines) across the eight boxes of a row, centred on `centre`, with the
/// distance in metres in the middle if it has one. The row's box side is
/// `cell`. A ref that isn't a whole-line symbol is drawn as a box symbol.
pub fn draw_line_symbol(
    pixmap: &mut sk::Pixmap,
    iof_ref: &str,
    centre: (f32, f32),
    cell: f32,
    metres: Option<f64>,
) {
    let mut canvas = Canvas::new(pixmap);
    draw_line(&mut canvas, iof_ref, centre, cell, metres);
}

fn draw_line(
    canvas: &mut Canvas,
    iof_ref: &str,
    centre: (f32, f32),
    cell: f32,
    metres: Option<f64>,
) {
    match symbols::line_shapes(iof_ref) {
        Some(shapes) => draw_shapes(canvas, &shapes, centre, cell),
        None => draw_box(canvas, iof_ref, centre, cell),
    }
    if let Some(m) = metres {
        let h = 0.42 * cell;
        draw_distance(canvas, m, centre.0, centre.1, h, h * 0.13);
    }
}

fn draw_box(canvas: &mut Canvas, iof_ref: &str, centre: (f32, f32), cell: f32) {
    match symbols::shapes(iof_ref) {
        Some(shapes) => draw_shapes(canvas, &shapes, centre, cell),
        None => {
            // Two short lines at the dot, so "11.99" fits: "11" over "99".
            let stroke = (cell * 0.032).max(1.0);
            let height = cell * 0.26;
            let (head, tail) = iof_ref.split_once('.').unwrap_or((iof_ref, ""));
            if tail.is_empty() {
                draw_text_centred(canvas, head, centre.0, centre.1, height, stroke);
            } else {
                draw_text_centred(
                    canvas,
                    head,
                    centre.0,
                    centre.1 - cell * 0.17,
                    height,
                    stroke,
                );
                draw_text_centred(
                    canvas,
                    &format!(".{tail}"),
                    centre.0,
                    centre.1 + cell * 0.17,
                    height,
                    stroke,
                );
            }
        }
    }
}

struct Sheet<'a> {
    cell: f32,
    opts: &'a SheetOptions,
}

impl Sheet<'_> {
    fn thin(&self) -> f32 {
        (self.cell * 0.028).max(1.0)
    }

    fn thick(&self) -> f32 {
        (self.cell * 0.07).max(2.0)
    }

    /// Strokes a box (x, y, width and height in pixels).
    fn frame(&self, canvas: &mut Canvas, x: f32, y: f32, w: f32, h: f32) {
        canvas.line(
            &[(x, y), (x + w, y), (x + w, y + h), (x, y + h)],
            self.thin(),
            true,
        );
    }

    fn draw_item(&self, canvas: &mut Canvas, p: &Placed, x0: f32, top: f32) {
        let c = self.cell;
        let width = self.opts.block_cells() * c;
        let height = p.h * c;
        match &p.item {
            Item::Title(title) => {
                self.frame(canvas, x0, top, width, height);
                self.fit_text(
                    canvas,
                    title,
                    x0 + 0.2 * c,
                    top + height / 2.0,
                    width - 0.4 * c,
                    0.5,
                );
            }
            Item::CourseLine {
                name,
                length_m,
                climb_m,
            } => {
                let shares = [3.0 / 8.0, 3.0 / 8.0, 2.0 / 8.0];
                let length = length_m.map(|m| format!("{:.1} KM", m / 1000.0));
                let climb = climb_m.map(|m| format!("{} M", (m / 5.0).round() * 5.0));
                let texts = [Some(name.clone()), length, climb];
                let mut x = x0;
                for (share, text) in shares.iter().zip(texts) {
                    let w = width * share;
                    self.frame(canvas, x, top, w, height);
                    if let Some(t) = text {
                        self.fit_text(
                            canvas,
                            &t,
                            x + 0.2 * c,
                            top + height / 2.0,
                            w - 0.4 * c,
                            0.5,
                        );
                    }
                    x += w;
                }
            }
            Item::Control(row) => self.draw_control(canvas, p, row, x0, top),
            Item::Special(row) => self.draw_special(canvas, p, row, x0, top),
        }
    }

    /// Draws `text` vertically centred on `y`, shrinking it to fit `room`.
    fn fit_text(&self, canvas: &mut Canvas, text: &str, x: f32, y: f32, room: f32, height: f32) {
        let mut h = height * self.cell;
        let w = text_width(text, h);
        if w > room {
            h *= room / w;
        }
        draw_text(canvas, text, x, y + h / 2.0, h, (h * 0.15).max(1.0));
    }

    /// Draws `text` centred on `at` in a box, `height` cells tall (less if
    /// it would not fit across the box) with strokes `weight` of its height.
    fn centred_fit(
        &self,
        canvas: &mut Canvas,
        text: &str,
        at: (f32, f32),
        height: f32,
        weight: f32,
    ) {
        let mut h = height * self.cell;
        let w = text_width(text, h);
        let room = 0.78 * self.cell;
        if w > room {
            h *= room / w;
        }
        draw_text_centred(canvas, text, at.0, at.1, h, h * weight);
    }

    /// The wrapped text of a row, in the text part.
    fn draw_text_part(&self, canvas: &mut Canvas, lines: &[String], x: f32, top: f32, h: f32) {
        let c = self.cell;
        let th = TEXT_H * c;
        let used = lines.len() as f32 * 0.5 * c;
        let start = top + (h - used) / 2.0;
        for (i, line) in lines.iter().enumerate() {
            let mid = start + (i as f32 + 0.5) * 0.5 * c;
            draw_text(
                canvas,
                line,
                x + 0.15 * c,
                mid + th / 2.0,
                th,
                (th * 0.15).max(1.0),
            );
        }
    }

    fn draw_control(&self, canvas: &mut Canvas, p: &Placed, row: &ControlRow, x0: f32, top: f32) {
        let c = self.cell;
        let h = p.h * c;
        let mid = top + h / 2.0;
        let boxes = if self.opts.symbols() { 8 } else { 2 };
        for i in 0..boxes {
            self.frame(canvas, x0 + i as f32 * c, top, c, h);
        }
        // A: the number, or the start triangle. B: the code.
        let a = (x0 + 0.5 * c, mid);
        match row.number {
            Some(n) => {
                self.centred_fit(canvas, &n.to_string(), a, 0.56, 0.17);
            }
            None => {
                let at = |x: f32, y: f32| (a.0 + x * c, a.1 - y * c);
                canvas.line(
                    &[at(0.0, 0.3), at(-0.27, -0.17), at(0.27, -0.17)],
                    self.thick() * 0.8,
                    true,
                );
            }
        }
        if !row.code.is_empty() {
            self.centred_fit(canvas, &row.code, (x0 + 1.5 * c, mid), 0.46, 0.14);
        }
        if self.opts.symbols() {
            for (i, code) in row.boxes.iter().enumerate() {
                if let Some(code) = code {
                    let centre = (x0 + (i as f32 + 2.5) * c, mid);
                    draw_box(canvas, code, centre, c);
                }
            }
        }
        if self.opts.text() {
            let tx = x0 + self.opts.text_at() * c;
            self.frame(canvas, tx, top, TEXT_W * c, h);
            self.draw_text_part(canvas, &p.lines, tx, top, h);
        }
    }

    fn draw_special(&self, canvas: &mut Canvas, p: &Placed, row: &SpecialRow, x0: f32, top: f32) {
        let c = self.cell;
        let h = p.h * c;
        let mid = top + h / 2.0;
        // One box across all the columns for the symbol.
        let symbols_w = if self.opts.symbols() { 8.0 } else { 2.0 };
        self.frame(canvas, x0, top, symbols_w * c, h);
        if self.opts.symbols() {
            self.draw_line_symbol(canvas, row, (x0 + 4.0 * c, mid));
        }
        if self.opts.text() {
            let tx = x0 + self.opts.text_at() * c;
            self.frame(canvas, tx, top, TEXT_W * c, h);
            self.draw_text_part(canvas, &p.lines, tx, top, h);
        }
    }

    /// The picture of a whole-line symbol across the eight boxes, centred
    /// on `centre`, with its distance in the gap in the middle.
    fn draw_line_symbol(&self, canvas: &mut Canvas, row: &SpecialRow, centre: (f32, f32)) {
        draw_line(canvas, &row.iof_ref, centre, self.cell, row.metres);
    }
}
