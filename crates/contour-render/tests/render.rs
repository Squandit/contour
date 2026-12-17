use std::path::PathBuf;

use contour_render::{RenderOptions, View, draw_course, render_map};

fn maps_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../maps")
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
fn sprint_map_renders_with_course() {
    if no_sprint_map() {
        return;
    }
    let map = contour_formats::read_map(maps_dir().join("local-sprint/map.ocd")).unwrap();
    let event = contour_formats::read_event(maps_dir().join("local-sprint/courses.ppen")).unwrap();
    let view = View::fit(&map, 2.0);
    let mut image = render_map(&map, &view, &RenderOptions::without_course_symbols());

    // Buildings are grey; a sprint map should have plenty of grey pixels.
    let grey = image
        .pixels()
        .iter()
        .filter(|p| {
            let (r, g, b) = (
                i32::from(p.red()),
                i32::from(p.green()),
                i32::from(p.blue()),
            );
            (r - g).abs() < 16 && (g - b).abs() < 16 && (100..200).contains(&r)
        })
        .count();
    assert!(grey > image.pixels().len() / 50, "only {grey} grey pixels");

    let before = image.data().to_vec();
    let long = event.course("LONG").unwrap();
    draw_course(&mut image, &view, &event, long, event.standard.unwrap());
    assert_ne!(before, image.data(), "course drew nothing");
}
