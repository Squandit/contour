use std::collections::BTreeSet;
use std::path::PathBuf;

use contour_map::course::{
    Control, ControlKind, Course, CourseControl, DescriptionBox, DescriptionStyle, Event,
};
use contour_map::geometry::Point;
use contour_render::{
    SYMBOL_TABLE, SheetOptions, SymbolColumn, draw_line_symbol, draw_sheet, draw_symbol,
    sheet_size, symbol_is_known,
};
use tiny_skia as sk;

fn maps_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../maps")
}

fn ink(pixmap: &sk::Pixmap) -> usize {
    pixmap.pixels().iter().filter(|p| p.red() < 128).count()
}

fn blank(side: u32) -> sk::Pixmap {
    let mut p = sk::Pixmap::new(side, side).unwrap();
    p.fill(sk::Color::WHITE);
    p
}

/// Every ref that appears in the two test events' courses.
fn used_refs() -> BTreeSet<String> {
    let mut refs = BTreeSet::new();
    for file in ["local-sprint/courses.ppen", "puit-de-laven/courses.ppen"]
        .into_iter()
        .filter(|f| maps_dir().join(f).exists())
    {
        let event = contour_formats::read_event(maps_dir().join(file)).unwrap();
        for control in &event.controls {
            for b in &control.description {
                refs.insert(b.iof_ref.clone());
            }
        }
    }
    refs
}

/// Your own sprint map isn't in the repo (it isn't ours to share). Put it in
/// `maps/local-sprint/` to run the tests that need it; without it they skip.
fn no_sprint_map() -> bool {
    let missing = !PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../maps/local-sprint/map.ocd")
        .exists();
    if missing {
        eprintln!("skipped: needs maps/local-sprint/map.ocd");
    }
    missing
}

#[test]
fn every_symbol_in_the_test_courses_is_drawn() {
    let refs = used_refs();
    // Puit de Laven alone uses 34 symbols; with the sprint test map it's 68.
    let least = if no_sprint_map() { 30 } else { 60 };
    assert!(refs.len() > least, "only {} refs found", refs.len());
    for code in &refs {
        assert!(symbol_is_known(code), "no symbol for {code}");
        // The whole-line symbols span the sheet; the sheet tests draw them.
        if SYMBOL_TABLE
            .iter()
            .any(|e| e.0 == code.as_str() && e.2 == SymbolColumn::Line)
        {
            continue;
        }
        let mut pixmap = blank(64);
        draw_symbol(&mut pixmap, code, (32.0, 32.0), 64.0);
        assert!(ink(&pixmap) > 20, "{code} drew (almost) nothing");
    }
}

#[test]
fn whole_line_symbols_are_drawn_across_the_row() {
    let mut seen = 0;
    for (code, _, column, _) in SYMBOL_TABLE {
        if *column != SymbolColumn::Line {
            continue;
        }
        seen += 1;
        let mut pixmap = sk::Pixmap::new(8 * 32, 32).unwrap();
        pixmap.fill(sk::Color::WHITE);
        draw_line_symbol(&mut pixmap, code, (128.0, 16.0), 32.0, Some(150.0));
        assert!(ink(&pixmap) > 100, "{code} drew (almost) nothing");
    }
    assert_eq!(seen, 9);
}

#[test]
fn different_symbols_look_different() {
    let draw = |code: &str| {
        let mut pixmap = blank(64);
        draw_symbol(&mut pixmap, code, (32.0, 32.0), 64.0);
        pixmap.data().to_vec()
    };
    // The same symbol turned a different way is a different picture.
    assert_ne!(draw("11.1N"), draw("11.1S"));
    assert_ne!(draw("0.1N"), draw("0.1E"));
    assert_ne!(draw("5.1"), draw("5.2"));
    assert_eq!(draw("5.9"), draw("5.9"));
}

#[test]
fn unknown_codes_show_their_code() {
    assert!(!symbol_is_known("99.9"));
    assert!(!symbol_is_known("5.9X"));
    for code in ["99.9", "5.9X", "7.1", "nonsense"] {
        let mut pixmap = blank(64);
        draw_symbol(&mut pixmap, code, (32.0, 32.0), 64.0);
        assert!(ink(&pixmap) > 20, "{code} drew nothing");
    }
}

/// A course of `n` numbered controls between a start and a finish, with a
/// few boxes each, on a map at 1:10000.
fn course_of(n: usize) -> (Event, Course) {
    let mut event = Event {
        title: "Test".into(),
        map_scale: Some(10000.0),
        ..Event::default()
    };
    let control = |id: u32, kind: ControlKind, x: f64| Control {
        id,
        kind,
        code: (kind == ControlKind::Normal).then(|| (30 + id).to_string()),
        position: Point::new(x, 0.0),
        description: if kind == ControlKind::Normal {
            vec![
                DescriptionBox {
                    column: "D".into(),
                    iof_ref: "2.4".into(),
                },
                DescriptionBox {
                    column: "G".into(),
                    iof_ref: "11.1N".into(),
                },
            ]
        } else {
            Vec::new()
        },
    };
    event.controls.push(control(0, ControlKind::Start, 0.0));
    for i in 0..n {
        event.controls.push(control(
            i as u32 + 1,
            ControlKind::Normal,
            10.0 * (i + 1) as f64,
        ));
    }
    event.controls.push(control(
        n as u32 + 1,
        ControlKind::Finish,
        10.0 * (n + 1) as f64,
    ));
    let course = Course {
        name: "Test".into(),
        controls: (0..event.controls.len())
            .map(|control| CourseControl {
                control,
                map_exchange: false,
                number_offset: None,
            })
            .collect(),
        length: None,
        climb: None,
        description_style: DescriptionStyle::Symbols,
        print_area: None,
    };
    event.courses.push(course.clone());
    (event, course)
}

#[test]
fn sheet_height_follows_the_number_of_controls() {
    let opts = SheetOptions::new(DescriptionStyle::Symbols);
    let cell = opts.cell_px as u32;
    let (e3, c3) = course_of(3);
    let (e10, c10) = course_of(10);
    let (e0, c0) = course_of(0);
    let (w3, h3) = sheet_size(&e3, &c3, &opts);
    let (w10, h10) = sheet_size(&e10, &c10, &opts);
    let (_, h0) = sheet_size(&e0, &c0, &opts);
    // Eight boxes across, plus a margin.
    assert_eq!(w3, w10);
    assert!((8 * cell..9 * cell).contains(&w3), "{w3}");
    // One box tall per control.
    assert!(h10.abs_diff(h3 + 7 * cell) <= 1, "{h3} {h10}");
    assert!(h3.abs_diff(h0 + 3 * cell) <= 1, "{h0} {h3}");
    // Header (title, course line), start, finish and a margin.
    assert!(h0.abs_diff(4 * cell) < cell / 2, "{h0}");
}

#[test]
fn long_courses_can_be_laid_out_in_columns() {
    let (event, course) = course_of(20);
    let one = SheetOptions::new(DescriptionStyle::Symbols);
    let three = SheetOptions { columns: 3, ..one };
    let (w1, h1) = sheet_size(&event, &course, &one);
    let (w3, h3) = sheet_size(&event, &course, &three);
    assert!(w3 > 2 * w1, "{w1} {w3}");
    assert!(h3 * 2 < h1, "{h1} {h3}");
    // And it draws.
    let pixmap = draw_sheet(&event, &course, &three);
    assert_eq!((pixmap.width(), pixmap.height()), (w3, h3));
}

#[test]
fn text_and_both_styles_are_wider_and_draw() {
    let (event, course) = course_of(4);
    let size = |style| sheet_size(&event, &course, &SheetOptions::new(style));
    let (ws, _) = size(DescriptionStyle::Symbols);
    let (wt, _) = size(DescriptionStyle::Text);
    let (wb, _) = size(DescriptionStyle::SymbolsAndText);
    assert!(wt > ws && wb > wt, "{ws} {wt} {wb}");
    let sym = draw_sheet(
        &event,
        &course,
        &SheetOptions::new(DescriptionStyle::Symbols),
    );
    let text = draw_sheet(&event, &course, &SheetOptions::new(DescriptionStyle::Text));
    assert!(ink(&sym) > 1000 && ink(&text) > 1000);
}

#[test]
fn sprint_sheets_draw_for_every_course() {
    if no_sprint_map() {
        return;
    }
    let event = contour_formats::read_event(maps_dir().join("local-sprint/courses.ppen")).unwrap();
    for name in ["LONG", "SHORT", "EASY", "ALL", "BLANK"] {
        let course = event.course(name).unwrap();
        let opts = SheetOptions::new(course.description_style);
        let (w, h) = sheet_size(&event, course, &opts);
        let pixmap = draw_sheet(&event, course, &opts);
        assert_eq!((pixmap.width(), pixmap.height()), (w, h), "{name}");
        assert!(ink(&pixmap) > 500, "{name} drew nothing");
    }
    // Rows: header, start, one per control, the map issue line and the
    // finish.
    let long = event.course("LONG").unwrap();
    let stops = long
        .controls
        .iter()
        .filter(|cc| event.controls[cc.control].kind == ControlKind::Normal)
        .count();
    let opts = SheetOptions::new(DescriptionStyle::Symbols);
    let (_, h) = sheet_size(&event, long, &opts);
    let rows = (h as f32 / opts.cell_px - 0.3).round() as usize;
    assert!(
        (stops + 3..=stops + 6).contains(&rows),
        "{rows} rows for {stops} controls"
    );
}

#[test]
fn puit_de_laven_draws_in_every_style() {
    let event = contour_formats::read_event(maps_dir().join("puit-de-laven/courses.ppen")).unwrap();
    let course = &event.courses[0];
    for style in [
        DescriptionStyle::Symbols,
        DescriptionStyle::Text,
        DescriptionStyle::SymbolsAndText,
    ] {
        let opts = SheetOptions {
            columns: 2,
            ..SheetOptions::new(style)
        };
        let pixmap = draw_sheet(&event, course, &opts);
        assert!(ink(&pixmap) > 1000, "{style:?}");
    }
}
