//! The ground's photo textures, read from `assets/textures/ground/` while a
//! map loads (so on a worker thread, not in a frame).
//!
//! Every layer in [`contour_world::Layer`] with a texture has three files:
//! a colour map (`<name>_color.png`, sRGB), a normal map
//! (`<name>_normal.png`, OpenGL style, green up, with x in the grey channel
//! and y in alpha; the shader works out z) and a packed map
//! (`<name>_rah.png`: roughness, ambient occlusion and height in red, green
//! and blue). Each is decoded here and given a full mip chain and 16x
//! anisotropic filtering ([`ground_texture`]), because Bevy builds no mips
//! for a loaded PNG and a repeating photo without them shimmers and shows its
//! tiles in the distance.
//!
//! A texture that can't be read doesn't stop the game: the layer gets a flat
//! image instead (its average colour, a flat normal, middling height), and
//! the terrain still has its colours. Water, which has no texture, gets the
//! flat images too. Where the sources and licences are:
//! `assets/textures/README.md`.

use std::path::PathBuf;

use bevy::asset::RenderAssetUsages;
use bevy::image::{CompressedImageFormats, ImageSampler, ImageType};
use bevy::prelude::Image;
use bevy::render::render_resource::TextureFormat;
use contour_world::Layer;

use crate::textures::ground_texture;

/// The decoded images of one layer, ready to hand to Bevy's image assets.
#[derive(Default)]
pub struct LayerImages {
    pub colour: Option<Image>,
    pub normal: Option<Image>,
    pub rah: Option<Image>,
}

/// The images of every layer, in layer order.
pub struct GroundTextures {
    layers: Vec<LayerImages>,
}

impl GroundTextures {
    pub fn take(&mut self, layer: Layer) -> LayerImages {
        std::mem::take(&mut self.layers[layer.index()])
    }
}

/// Reads every layer's textures. Slow (27 PNGs, a couple of seconds), so
/// call it off the main thread.
pub fn load_ground_textures() -> GroundTextures {
    eprintln!("reading the ground textures...");
    let started = std::time::Instant::now();
    let dir = asset_root().join("textures").join("ground");
    let layers = std::thread::scope(|s| {
        let jobs: Vec<_> = Layer::ALL
            .iter()
            .map(|&layer| {
                let dir = &dir;
                s.spawn(move || load_layer(layer, dir))
            })
            .collect();
        jobs.into_iter()
            .map(|j| j.join().unwrap_or_default())
            .collect()
    });
    eprintln!("ground textures read in {:?}", started.elapsed());
    GroundTextures { layers }
}

fn load_layer(layer: Layer, dir: &std::path::Path) -> LayerImages {
    let look = layer.look();
    let Some(stem) = look.texture else {
        return LayerImages {
            colour: Some(flat([255, 255, 255, 255], true)),
            normal: Some(flat(FLAT_NORMAL, false)),
            rah: Some(flat(FLAT_RAH, false)),
        };
    };
    let colour = match read_png(&dir.join(format!("{stem}_color.png")), true) {
        Ok((pixels, w, h)) => ground_texture(pixels, w, h, true),
        Err(e) => {
            eprintln!("ground texture {stem}: {e}; using its plain colour");
            flat_colour(look.mean_linear)
        }
    };
    let normal = match read_png(&dir.join(format!("{stem}_normal.png")), false) {
        Ok((pixels, w, h)) => ground_texture(pixels, w, h, false),
        Err(e) => {
            eprintln!("ground normal map {stem}: {e}; going without");
            flat(FLAT_NORMAL, false)
        }
    };
    let rah = match read_png(&dir.join(format!("{stem}_rah.png")), false) {
        Ok((pixels, w, h)) => ground_texture(pixels, w, h, false),
        Err(e) => {
            eprintln!("ground roughness map {stem}: {e}; going without");
            flat(FLAT_RAH, false)
        }
    };
    LayerImages {
        colour: Some(colour),
        normal: Some(normal),
        rah: Some(rah),
    }
}

/// A normal map pixel of a flat surface (x in red, y in alpha).
const FLAT_NORMAL: [u8; 4] = [128, 128, 128, 128];
/// Roughest, no occlusion, middling height.
const FLAT_RAH: [u8; 4] = [255, 255, 128, 255];

/// Where Bevy looks for assets: the same rule as its own file asset reader
/// (`BEVY_ASSET_ROOT`, else the crate's folder under cargo, else beside the
/// executable), then `assets`.
fn asset_root() -> PathBuf {
    let base = std::env::var_os("BEVY_ASSET_ROOT")
        .or_else(|| std::env::var_os("CARGO_MANIFEST_DIR"))
        .map(PathBuf::from)
        .or_else(|| {
            std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(PathBuf::from))
        })
        .unwrap_or_default();
    base.join("assets")
}

/// A PNG as RGBA8 pixels, top row first, and its size. A grey and alpha
/// PNG comes out with the grey in red, green and blue.
fn read_png(path: &std::path::Path, srgb: bool) -> Result<(Vec<u8>, u32, u32), String> {
    let bytes = std::fs::read(path).map_err(|e| format!("can't read {}: {e}", path.display()))?;
    let image = Image::from_buffer(
        &bytes,
        ImageType::Extension("png"),
        CompressedImageFormats::NONE,
        srgb,
        ImageSampler::Default,
        RenderAssetUsages::MAIN_WORLD,
    )
    .map_err(|e| format!("can't decode {}: {e}", path.display()))?;
    let (w, h) = (image.width(), image.height());
    if !matches!(
        image.texture_descriptor.format,
        TextureFormat::Rgba8Unorm | TextureFormat::Rgba8UnormSrgb
    ) {
        return Err(format!("{} is not an 8-bit RGBA image", path.display()));
    }
    let data = image.data.ok_or("no pixels")?;
    if data.len() != w as usize * h as usize * 4 {
        return Err(format!("{} has the wrong amount of data", path.display()));
    }
    Ok((data, w, h))
}

/// A small image of one pixel value.
fn flat(px: [u8; 4], srgb: bool) -> Image {
    let pixels = (0..4 * 4).flat_map(|_| px).collect();
    ground_texture(pixels, 4, 4, srgb)
}

/// A small image of one colour (linear RGB), for a layer whose file is
/// missing.
fn flat_colour(linear: [f32; 3]) -> Image {
    let byte = |v: f32| {
        let s = if v <= 0.003_130_8 {
            v * 12.92
        } else {
            1.055 * v.powf(1.0 / 2.4) - 0.055
        };
        (s.clamp(0.0, 1.0) * 255.0).round() as u8
    };
    flat(
        [byte(linear[0]), byte(linear[1]), byte(linear[2]), 255],
        true,
    )
}
