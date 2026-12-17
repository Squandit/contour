//! A tiny stroke font for the description sheet, since tiny-skia has no
//! text. Digits are the same vector digits the course numbers use; the
//! capitals and a little punctuation are drawn the same way, on a 4 by 6
//! grid with y up. Everything is shown in capitals. It is a stand-in until
//! the game has a proper proportional font (see docs/design.md).

use super::canvas::Canvas;
use crate::course::DIGITS;

type Strokes = &'static [&'static [(f64, f64)]];

/// Width of a normal glyph and the gap after it, in grid units.
const ADVANCE: f64 = 5.5;
const NARROW: f64 = 3.0;

const A: Strokes = &[
    &[(0., 0.), (0., 4.), (2., 6.), (4., 4.), (4., 0.)],
    &[(0., 3.), (4., 3.)],
];
const B: Strokes = &[
    &[
        (0., 0.),
        (0., 6.),
        (3., 6.),
        (4., 5.),
        (4., 4.),
        (3., 3.),
        (0., 3.),
    ],
    &[(3., 3.), (4., 2.), (4., 1.), (3., 0.), (0., 0.)],
];
const C: Strokes = &[&[
    (4., 5.),
    (3., 6.),
    (1., 6.),
    (0., 5.),
    (0., 1.),
    (1., 0.),
    (3., 0.),
    (4., 1.),
]];
const D: Strokes = &[&[
    (0., 0.),
    (0., 6.),
    (2., 6.),
    (4., 4.),
    (4., 2.),
    (2., 0.),
    (0., 0.),
]];
const E: Strokes = &[
    &[(4., 6.), (0., 6.), (0., 0.), (4., 0.)],
    &[(0., 3.), (3., 3.)],
];
const F: Strokes = &[&[(4., 6.), (0., 6.), (0., 0.)], &[(0., 3.), (3., 3.)]];
const G: Strokes = &[&[
    (4., 5.),
    (3., 6.),
    (1., 6.),
    (0., 5.),
    (0., 1.),
    (1., 0.),
    (3., 0.),
    (4., 1.),
    (4., 3.),
    (2., 3.),
]];
const H: Strokes = &[
    &[(0., 0.), (0., 6.)],
    &[(4., 0.), (4., 6.)],
    &[(0., 3.), (4., 3.)],
];
const I: Strokes = &[
    &[(1., 6.), (3., 6.)],
    &[(2., 6.), (2., 0.)],
    &[(1., 0.), (3., 0.)],
];
const J: Strokes = &[&[(4., 6.), (4., 1.), (3., 0.), (1., 0.), (0., 1.)]];
const K: Strokes = &[
    &[(0., 0.), (0., 6.)],
    &[(4., 6.), (0., 2.5)],
    &[(1.2, 3.6), (4., 0.)],
];
const L: Strokes = &[&[(0., 6.), (0., 0.), (4., 0.)]];
const M: Strokes = &[&[(0., 0.), (0., 6.), (2., 3.), (4., 6.), (4., 0.)]];
const N: Strokes = &[&[(0., 0.), (0., 6.), (4., 0.), (4., 6.)]];
const O: Strokes = &[&[
    (1., 0.),
    (3., 0.),
    (4., 1.),
    (4., 5.),
    (3., 6.),
    (1., 6.),
    (0., 5.),
    (0., 1.),
    (1., 0.),
]];
const P: Strokes = &[&[
    (0., 0.),
    (0., 6.),
    (3., 6.),
    (4., 5.),
    (4., 4.),
    (3., 3.),
    (0., 3.),
]];
const Q: Strokes = &[
    &[
        (1., 0.),
        (3., 0.),
        (4., 1.),
        (4., 5.),
        (3., 6.),
        (1., 6.),
        (0., 5.),
        (0., 1.),
        (1., 0.),
    ],
    &[(2.5, 2.), (4., 0.)],
];
const R: Strokes = &[
    &[
        (0., 0.),
        (0., 6.),
        (3., 6.),
        (4., 5.),
        (4., 4.),
        (3., 3.),
        (0., 3.),
    ],
    &[(2., 3.), (4., 0.)],
];
const S: Strokes = &[&[
    (4., 5.),
    (3., 6.),
    (1., 6.),
    (0., 5.),
    (0., 4.),
    (1., 3.),
    (3., 3.),
    (4., 2.),
    (4., 1.),
    (3., 0.),
    (1., 0.),
    (0., 1.),
]];
const T: Strokes = &[&[(0., 6.), (4., 6.)], &[(2., 6.), (2., 0.)]];
const U: Strokes = &[&[(0., 6.), (0., 1.), (1., 0.), (3., 0.), (4., 1.), (4., 6.)]];
const V: Strokes = &[&[(0., 6.), (2., 0.), (4., 6.)]];
const W: Strokes = &[&[(0., 6.), (1., 0.), (2., 3.), (3., 0.), (4., 6.)]];
const X: Strokes = &[&[(0., 6.), (4., 0.)], &[(4., 6.), (0., 0.)]];
const Y: Strokes = &[&[(0., 6.), (2., 3.), (4., 6.)], &[(2., 3.), (2., 0.)]];
const Z: Strokes = &[&[(0., 6.), (4., 6.), (0., 0.), (4., 0.)]];
const LETTERS: [Strokes; 26] = [
    A, B, C, D, E, F, G, H, I, J, K, L, M, N, O, P, Q, R, S, T, U, V, W, X, Y, Z,
];

const DOT: Strokes = &[&[(1., 0.), (1., 0.2)]];
const COMMA: Strokes = &[&[(1.2, 0.5), (0.6, -1.0)]];
const COLON: Strokes = &[&[(1., 0.), (1., 0.2)], &[(1., 3.5), (1., 3.7)]];
const DASH: Strokes = &[&[(0.5, 3.), (3.5, 3.)]];
const SLASH: Strokes = &[&[(0., 0.), (4., 6.)]];
const OPEN: Strokes = &[&[(3., 6.), (1.5, 4.), (1.5, 2.), (3., 0.)]];
const CLOSE: Strokes = &[&[(0.5, 6.), (2., 4.), (2., 2.), (0.5, 0.)]];
const TICK: Strokes = &[&[(1., 6.), (1., 4.5)]];
const BOX: Strokes = &[&[(0., 0.), (4., 0.), (4., 6.), (0., 6.), (0., 0.)]];

/// Plain letters for the Latin-1 accents we're likely to meet in course
/// and event names.
fn fold(c: char) -> char {
    match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'À' | 'Á' | 'Â' | 'Ã' | 'Ä' | 'Å' => 'A',
        'ç' | 'Ç' => 'C',
        'è' | 'é' | 'ê' | 'ë' | 'È' | 'É' | 'Ê' | 'Ë' => 'E',
        'ì' | 'í' | 'î' | 'ï' | 'Ì' | 'Í' | 'Î' | 'Ï' => 'I',
        'ñ' | 'Ñ' => 'N',
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'Ò' | 'Ó' | 'Ô' | 'Õ' | 'Ö' | 'Ø' => 'O',
        'ù' | 'ú' | 'û' | 'ü' | 'Ù' | 'Ú' | 'Û' | 'Ü' => 'U',
        'ý' | 'ÿ' | 'Ý' => 'Y',
        '’' | '‘' => '\'',
        '–' | '—' => '-',
        _ => c,
    }
}

/// The strokes of one character and how far to move on after it. A
/// character we have no strokes for is drawn as a box, so it shows up.
fn glyph(c: char) -> (Strokes, f64) {
    let c = fold(c).to_ascii_uppercase();
    match c {
        'A'..='Z' => (LETTERS[(c as u8 - b'A') as usize], ADVANCE),
        '0'..='9' => (DIGITS[(c as u8 - b'0') as usize], ADVANCE),
        ' ' => (&[], NARROW),
        '.' => (DOT, 2.5),
        ',' => (COMMA, 2.5),
        ':' => (COLON, 2.5),
        '-' => (DASH, 4.5),
        '/' => (SLASH, ADVANCE),
        '(' => (OPEN, 4.),
        ')' => (CLOSE, 4.),
        '\'' => (TICK, 2.5),
        _ => (BOX, ADVANCE),
    }
}

/// Width of `text` when its capitals are `height` tall, in the same units.
pub(super) fn text_width(text: &str, height: f32) -> f32 {
    let units: f64 = text.chars().map(|c| glyph(c).1).sum();
    // The last glyph's trailing gap doesn't count.
    (units - (ADVANCE - 4.0).min(units)) as f32 * height / 6.0
}

/// How many characters fit in `width` at `height`.
pub(super) fn chars_that_fit(width: f32, height: f32) -> usize {
    ((width / (height / 6.0) + 1.5) / ADVANCE as f32)
        .floor()
        .max(1.0) as usize
}

/// Draws `text` with its bottom-left at (`x`, `y_bottom`) in pixels.
pub(super) fn draw_text(
    canvas: &mut Canvas,
    text: &str,
    x: f32,
    y_bottom: f32,
    height: f32,
    stroke: f32,
) {
    let unit = f64::from(height) / 6.0;
    let mut pen = f64::from(x);
    for c in text.chars() {
        let (strokes, advance) = glyph(c);
        for s in strokes {
            let pts: Vec<(f32, f32)> = s
                .iter()
                .map(|&(gx, gy)| {
                    (
                        (pen + gx * unit) as f32,
                        (f64::from(y_bottom) - gy * unit) as f32,
                    )
                })
                .collect();
            canvas.line(&pts, stroke, false);
        }
        pen += advance * unit;
    }
}

/// Draws `text` centred on (`cx`, `cy`).
pub(super) fn draw_text_centred(
    canvas: &mut Canvas,
    text: &str,
    cx: f32,
    cy: f32,
    height: f32,
    stroke: f32,
) {
    let w = text_width(text, height);
    draw_text(
        canvas,
        text,
        cx - w / 2.0,
        cy + height / 2.0,
        height,
        stroke,
    );
}

/// The strokes of a lowercase "m", for the unit after a distance (the
/// specification writes "150 m", and the capital would read as something
/// else): a stem and two arches, four units high and four and a half wide.
const SMALL_M: Strokes = &[
    &[(0., 0.), (0., 4.)],
    &[(0., 3.), (0.6, 4.), (1.6, 4.), (2.2, 3.), (2.2, 0.)],
    &[(2.2, 3.), (2.8, 4.), (3.8, 4.), (4.4, 3.), (4.4, 0.)],
];

/// Draws a distance in metres, "150 m", centred on (`cx`, `cy`).
pub(super) fn draw_distance(
    canvas: &mut Canvas,
    metres: f64,
    cx: f32,
    cy: f32,
    height: f32,
    stroke: f32,
) {
    let number = format!("{metres:.0}");
    let unit = f64::from(height) / 6.0;
    let number_units: f64 = number.chars().map(|c| glyph(c).1).sum();
    // The number, a little over a space, then the "m" (4.4 units wide).
    let total = (number_units + 5.9) * unit;
    let left = f64::from(cx) - total / 2.0;
    let bottom = cy + height / 2.0;
    draw_text(canvas, &number, left as f32, bottom, height, stroke);
    let pen = left + (number_units + 1.5) * unit;
    for s in SMALL_M {
        let pts: Vec<(f32, f32)> = s
            .iter()
            .map(|&(gx, gy)| {
                (
                    (pen + gx * unit) as f32,
                    (f64::from(bottom) - gy * unit) as f32,
                )
            })
            .collect();
        canvas.line(&pts, stroke, false);
    }
}

/// Splits `text` into lines of at most `max_chars`, breaking at spaces
/// (a word longer than a line is cut).
pub(super) fn wrap(text: &str, max_chars: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        let mut word = word.to_string();
        while word.chars().count() > max_chars {
            if !line.is_empty() {
                lines.push(std::mem::take(&mut line));
            }
            let head: String = word.chars().take(max_chars).collect();
            word = word.chars().skip(max_chars).collect();
            lines.push(head);
        }
        let needed = line.chars().count() + usize::from(!line.is_empty()) + word.chars().count();
        if needed > max_chars && !line.is_empty() {
            lines.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(&word);
    }
    if !line.is_empty() || lines.is_empty() {
        lines.push(line);
    }
    lines
}
