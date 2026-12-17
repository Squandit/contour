//! Draws a course's description sheet to a PNG, to look at it.
//!
//! cargo run -p contour-render --example description_sheet -- \
//!     maps/local-sprint/courses.ppen LONG out.png [symbols|text|both] [columns]

use contour_map::course::DescriptionStyle;
use contour_render::{SheetOptions, draw_sheet};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [courses, course, out, rest @ ..] = args.as_slice() else {
        return Err(
            "usage: description_sheet <courses file> <course> <out.png> [symbols|text|both] [columns]"
                .into(),
        );
    };
    let event = contour_formats::read_event(courses)?;
    let course = event
        .course(course)
        .ok_or_else(|| format!("no course called {course}"))?;
    let style = match rest.first().map(String::as_str) {
        Some("symbols") => DescriptionStyle::Symbols,
        Some("text") => DescriptionStyle::Text,
        Some("both") => DescriptionStyle::SymbolsAndText,
        _ => course.description_style,
    };
    let mut opts = SheetOptions::new(style);
    opts.columns = rest.get(1).and_then(|c| c.parse().ok()).unwrap_or(1);
    let pixmap = draw_sheet(&event, course, &opts);
    pixmap.save_png(out)?;
    println!("{out}: {}x{}", pixmap.width(), pixmap.height());
    Ok(())
}
