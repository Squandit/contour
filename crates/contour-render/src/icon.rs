//! Small pictures of description symbols, for lists and pickers on
//! screen. The drawing is `draw_symbol`'s, the same as on the sheet.

use tiny_skia as sk;

use crate::description::draw_symbol;

/// The symbol `iof_ref` as a `side` by `side` picture: black on white, as
/// RGBA8 pixels, top row first. A ref with no symbol is drawn as its
/// number, like on the sheet.
pub fn symbol_icon(iof_ref: &str, side: u32) -> Vec<u8> {
    let side = side.max(1);
    let mut pixmap = sk::Pixmap::new(side, side).expect("a side of at least 1");
    pixmap.fill(sk::Color::WHITE);
    let mid = side as f32 / 2.0;
    draw_symbol(&mut pixmap, iof_ref, (mid, mid), side as f32);
    pixmap.take()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dark(pixels: &[u8]) -> usize {
        pixels.chunks(4).filter(|p| p[0] < 128).count()
    }

    #[test]
    fn an_icon_is_black_on_white() {
        let pixels = symbol_icon("5.9", 48);
        assert_eq!(pixels.len(), 48 * 48 * 4);
        assert_eq!(&pixels[..4], &[255, 255, 255, 255], "white corner");
        assert!(dark(&pixels) > 20, "a fence has some ink");
    }

    #[test]
    fn an_unknown_ref_shows_its_number() {
        let pixels = symbol_icon("99.99", 48);
        assert!(dark(&pixels) > 20);
        assert_eq!(symbol_icon("5.9", 0).len(), 4, "a side of 0 is 1 pixel");
    }
}
