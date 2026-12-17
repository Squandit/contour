//! The ground texture files the layer table points at: they are there and
//! square (the shader repeats every texture the same distance both ways),
//! with power-of-two sides so they mip down cleanly. Only the PNG headers are
//! read.

use std::path::PathBuf;

use contour_world::Layer;

fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../contour-game/assets/textures/ground")
}

/// Width and height from a PNG's header.
fn png_size(name: &str) -> (u32, u32) {
    let path = dir().join(name);
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n", "{name} is not a PNG");
    assert_eq!(&bytes[12..16], b"IHDR");
    let be = |i: usize| u32::from_be_bytes(bytes[i..i + 4].try_into().unwrap());
    (be(16), be(20))
}

#[test]
fn every_layer_has_its_files() {
    let mut textured = 0;
    for layer in Layer::ALL {
        let look = layer.look();
        let Some(stem) = look.texture else {
            continue;
        };
        textured += 1;
        for kind in ["color", "normal", "rah"] {
            let (w, h) = png_size(&format!("{stem}_{kind}.png"));
            assert!(w.is_power_of_two(), "{stem}_{kind}: {w} x {h}");
            assert_eq!(w, h, "{stem}_{kind} is not square");
        }
    }
    assert_eq!(textured, 9);
}
