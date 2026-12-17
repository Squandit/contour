//! The tree textures: bark tiles and the leaf and needle atlases.
//!
//! The PNGs are compiled in (`assets/textures/`, made by
//! `scripts/prepare_tree_textures.py`), decoded once, and given a full mip
//! chain here, because Bevy's loader makes none and a tree seen from far
//! away would shimmer.
//!
//! The leaf and needle atlases are cut out (alpha mask at 0.5). A plain box
//! filter would fade their alpha towards the average as the mips get
//! smaller, and past a few metres the whole crown would drop below the
//! cutoff and vanish. So each mip level has its alpha scaled until the same
//! share of it passes the cutoff as at full size: a far crown keeps its
//! thickness. Colour was bled into the see-through pixels when the atlases
//! were made, so averaging colours doesn't pull in grey.

use bevy::asset::RenderAssetUsages;
use bevy::image::{
    CompressedImageFormats, ImageAddressMode, ImageFilterMode, ImageFormat, ImageSampler,
    ImageSamplerDescriptor, ImageType,
};
use bevy::prelude::*;
use bevy::render::render_resource::TextureFormat;
use contour_world::ForestMaterial;

/// Alpha at or above this passes the mask (0.5 of 255).
const CUTOFF: f32 = 127.5;
/// The mask level handed to the material.
pub const ALPHA_CUTOFF: f32 = 0.5;

fn bytes(material: ForestMaterial) -> Option<&'static [u8]> {
    Some(match material {
        ForestMaterial::Plain => return None,
        ForestMaterial::BarkSpruce => include_bytes!("../assets/textures/bark_spruce.png"),
        ForestMaterial::BarkPine => include_bytes!("../assets/textures/bark_pine.png"),
        ForestMaterial::BarkOak => include_bytes!("../assets/textures/bark_oak.png"),
        ForestMaterial::BarkBirch => include_bytes!("../assets/textures/bark_birch.png"),
        ForestMaterial::Conifer => include_bytes!("../assets/textures/foliage_conifer.png"),
        ForestMaterial::Broadleaf => include_bytes!("../assets/textures/foliage_broadleaf.png"),
    })
}

fn normal_bytes(material: ForestMaterial) -> Option<&'static [u8]> {
    Some(match material {
        ForestMaterial::BarkSpruce => include_bytes!("../assets/textures/bark_spruce_normal.png"),
        ForestMaterial::BarkPine => include_bytes!("../assets/textures/bark_pine_normal.png"),
        ForestMaterial::BarkOak => include_bytes!("../assets/textures/bark_oak_normal.png"),
        ForestMaterial::BarkBirch => include_bytes!("../assets/textures/bark_birch_normal.png"),
        _ => return None,
    })
}

/// The material's tangent-space normal map (OpenGL convention) with its mip
/// chain, for the bark materials.
pub fn tree_normal_image(material: ForestMaterial) -> Option<Image> {
    tiling_png(normal_bytes(material)?, false)
}

/// A tiling opaque PNG with a full mip chain: `srgb` for colour maps, false
/// for normal maps (whose mips just get shorter vectors, which flattens
/// them with distance, as wanted).
pub fn tiling_png(png: &[u8], srgb: bool) -> Option<Image> {
    let png = Image::from_buffer(
        png,
        ImageType::Format(ImageFormat::Png),
        CompressedImageFormats::NONE,
        srgb,
        ImageSampler::Default,
        RenderAssetUsages::RENDER_WORLD,
    )
    .map_err(|e| eprintln!("texture: {e}"))
    .ok()?;
    let want = if srgb {
        TextureFormat::Rgba8UnormSrgb
    } else {
        TextureFormat::Rgba8Unorm
    };
    if png.texture_descriptor.format != want {
        eprintln!("texture: unexpected pixel format");
        return None;
    }
    let (w, h) = (png.width(), png.height());
    let pixels = png.data?;
    Some(mipmapped(
        pixels,
        w,
        h,
        ImageAddressMode::Repeat,
        false,
        want,
    ))
}

/// The material's texture with its mip chain, or `None` for the plain
/// material or if the file can't be read (the tree is then drawn in its
/// vertex colours alone).
pub fn tree_image(material: ForestMaterial) -> Option<Image> {
    let png = Image::from_buffer(
        bytes(material)?,
        ImageType::Format(ImageFormat::Png),
        CompressedImageFormats::NONE,
        true,
        ImageSampler::Default,
        RenderAssetUsages::RENDER_WORLD,
    )
    .map_err(|e| eprintln!("tree texture {:?}: {e}", material.texture()))
    .ok()?;
    if png.texture_descriptor.format != TextureFormat::Rgba8UnormSrgb {
        eprintln!(
            "tree texture {:?}: unexpected pixel format",
            material.texture()
        );
        return None;
    }
    let (w, h) = (png.width(), png.height());
    let pixels = png.data?;
    let address = if material.cutout() {
        ImageAddressMode::ClampToEdge
    } else {
        ImageAddressMode::Repeat
    };
    Some(mipmapped(
        pixels,
        w,
        h,
        address,
        material.cutout(),
        TextureFormat::Rgba8UnormSrgb,
    ))
}

pub(crate) fn mipmapped(
    pixels: Vec<u8>,
    width: u32,
    height: u32,
    address: ImageAddressMode,
    cutout: bool,
    format: TextureFormat,
) -> Image {
    let target = cutout.then(|| coverage(&histogram(&pixels), 1.0));
    let mut levels = 1;
    let mut data = pixels.clone();
    // The chain is averaged from the plain (unscaled) level above, so the
    // alpha scaling doesn't pile up from one level to the next.
    let mut plain = pixels;
    let (mut w, mut h) = (width as usize, height as usize);
    while w > 1 || h > 1 {
        let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
        plain = downsample(&plain, w, h, nw, nh);
        let mut level = plain.clone();
        if let Some(target) = target {
            scale_alpha_to(&mut level, target);
        }
        data.extend_from_slice(&level);
        (w, h) = (nw, nh);
        levels += 1;
    }
    let mut image = Image::new_uninit(
        bevy::render::render_resource::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        bevy::render::render_resource::TextureDimension::D2,
        format,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.data = Some(data);
    image.texture_descriptor.mip_level_count = levels;
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: address,
        address_mode_v: address,
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        mipmap_filter: ImageFilterMode::Linear,
        anisotropy_clamp: 8,
        ..default()
    });
    image
}

/// How many pixels there are of each alpha.
fn histogram(rgba: &[u8]) -> [u32; 256] {
    let mut hist = [0u32; 256];
    for p in rgba.as_chunks::<4>().0 {
        hist[usize::from(p[3])] += 1;
    }
    hist
}

/// The share of pixels whose alpha, times `gain`, reaches the cutoff.
fn coverage(hist: &[u32; 256], gain: f32) -> f32 {
    let pass: u64 = (0..256)
        .filter(|&a| a as f32 * gain >= CUTOFF)
        .map(|a| u64::from(hist[a]))
        .sum();
    let total: u64 = hist.iter().map(|&n| u64::from(n)).sum();
    pass as f32 / total.max(1) as f32
}

/// Scales the alpha of a level so as much of it passes the cutoff as
/// `target`. Looks for the smallest gain that does, up to 8 times.
fn scale_alpha_to(rgba: &mut [u8], target: f32) {
    let hist = histogram(rgba);
    let mut gain = 1.0;
    while gain < 8.0 && coverage(&hist, gain) < target {
        gain += 0.02;
    }
    if gain > 1.0 {
        for p in rgba.as_chunks_mut::<4>().0 {
            // Round, not truncate: 100 x 1.2799999 must land on 128, past the cutoff.
            p[3] = (f32::from(p[3]) * gain).round().min(255.0) as u8;
        }
    }
}

/// Halves an RGBA8 image by averaging 2x2 blocks (edges are clamped).
fn downsample(src: &[u8], w: usize, h: usize, nw: usize, nh: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(nw * nh * 4);
    for y in 0..nh {
        let (y0, y1) = (y * 2, (y * 2 + 1).min(h - 1));
        for x in 0..nw {
            let (x0, x1) = (x * 2, (x * 2 + 1).min(w - 1));
            for c in 0..4 {
                let at = |xx: usize, yy: usize| u32::from(src[(yy * w + xx) * 4 + c]);
                let sum = at(x0, y0) + at(x1, y0) + at(x0, y1) + at(x1, y1);
                out.push(((sum + 2) / 4) as u8);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scaling_alpha_keeps_the_share_that_passes() {
        // A level whose alpha has faded to 0.3 everywhere would vanish; a
        // target share of one half must lift half of it over the cutoff.
        let mut level = Vec::new();
        for i in 0..100 {
            let a = if i % 2 == 0 { 100u8 } else { 20 };
            level.extend_from_slice(&[10, 20, 30, a]);
        }
        assert_eq!(coverage(&histogram(&level), 1.0), 0.0);
        scale_alpha_to(&mut level, 0.5);
        assert!(coverage(&histogram(&level), 1.0) >= 0.5);
        // Colour is untouched.
        assert_eq!(&level[..3], &[10, 20, 30]);
    }

    #[test]
    fn a_level_that_already_covers_enough_is_left_alone() {
        let mut level = vec![0, 0, 0, 255, 0, 0, 0, 0];
        let before = level.clone();
        scale_alpha_to(&mut level, 0.5);
        assert_eq!(level, before);
    }
}
