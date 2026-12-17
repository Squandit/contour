//! The plant atlas: alpha-cutout pictures of sprigs, fronds and blades.
//!
//! `assets/textures/plants.png` is made by `scripts/prepare_plant_textures.py`
//! and compiled in. It gets the same treatment as the tree foliage atlases
//! (see `tree_textures.rs`): a full mip chain whose alpha is scaled back up at
//! each level so as much of it passes the cutoff as at full size, so a far
//! plant keeps its thickness instead of thinning out and vanishing. The
//! colour was bled into the see-through pixels, so averaging doesn't pull in
//! grey.

use bevy::asset::RenderAssetUsages;
use bevy::image::{CompressedImageFormats, ImageAddressMode, ImageFormat, ImageSampler, ImageType};
use bevy::prelude::*;
use bevy::render::render_resource::TextureFormat;

use crate::tree_textures::mipmapped;

/// The mask level handed to the material.
pub use crate::tree_textures::ALPHA_CUTOFF;

/// The atlas, with its mip chain, or `None` if the file can't be read (the
/// plants are then not drawn).
pub fn plant_image() -> Option<Image> {
    let png = Image::from_buffer(
        include_bytes!("../assets/textures/plants.png"),
        ImageType::Format(ImageFormat::Png),
        CompressedImageFormats::NONE,
        true,
        ImageSampler::Default,
        RenderAssetUsages::RENDER_WORLD,
    )
    .map_err(|e| eprintln!("plant atlas: {e}"))
    .ok()?;
    if png.texture_descriptor.format != TextureFormat::Rgba8UnormSrgb {
        eprintln!("plant atlas: unexpected pixel format");
        return None;
    }
    let (w, h) = (png.width(), png.height());
    let pixels = png.data?;
    Some(mipmapped(
        pixels,
        w,
        h,
        ImageAddressMode::ClampToEdge,
        true,
        TextureFormat::Rgba8UnormSrgb,
    ))
}
