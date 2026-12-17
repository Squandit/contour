//! Turns rendered maps into GPU textures.

use bevy::asset::RenderAssetUsages;
use bevy::image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor};
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};

/// Biggest texture side we ask the GPU for.
pub const MAX_TEXTURE: f64 = 8192.0;

/// Converts raw RGBA8 pixels (top row first) to an image with a full mip
/// chain and anisotropic filtering, so a map seen at a grazing angle or far
/// away stays smooth instead of shimmering.
pub fn mipmapped_image(pixels: Vec<u8>, width: u32, height: u32) -> Image {
    mipmapped_with(pixels, width, height, ImageAddressMode::ClampToEdge, false)
}

/// Like [`mipmapped_image`], but the texture repeats instead of stopping at
/// its edge, for tiling patterns such as fence mesh.
pub fn tiling_image(pixels: Vec<u8>, width: u32, height: u32) -> Image {
    mipmapped_with(pixels, width, height, ImageAddressMode::Repeat, false)
}

/// Anisotropic filtering for the ground, which is seen at a grazing angle
/// from a runner's eye.
const GROUND_ANISOTROPY: u16 = 16;

/// A tiling photo texture for the ground (RGBA8, top row first), with a full
/// mip chain and the strongest anisotropic filtering. `srgb` is true for a
/// colour map, whose mips are averaged in linear light; false for a normal
/// map, which is stored as plain numbers (and whose mips are then simply
/// averaged, so the bumps fade with distance instead of shimmering).
pub fn ground_texture(pixels: Vec<u8>, width: u32, height: u32, srgb: bool) -> Image {
    let mut image = mipmapped_with(pixels, width, height, ImageAddressMode::Repeat, srgb);
    if !srgb {
        image.texture_descriptor.format = TextureFormat::Rgba8Unorm;
    }
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::Repeat,
        address_mode_v: ImageAddressMode::Repeat,
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        mipmap_filter: ImageFilterMode::Linear,
        anisotropy_clamp: GROUND_ANISOTROPY,
        ..default()
    });
    image
}

/// `gamma_average` averages colour channels in linear light (for colour
/// textures that repeat across the ground); otherwise the stored values are
/// averaged as they are.
fn mipmapped_with(
    pixels: Vec<u8>,
    width: u32,
    height: u32,
    address: ImageAddressMode,
    gamma_average: bool,
) -> Image {
    let lut = gamma_average.then(srgb_to_linear_table);
    let mut levels = 1;
    let mut data = pixels;
    let (mut w, mut h) = (width as usize, height as usize);
    let mut start = 0;
    while w > 1 || h > 1 {
        let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
        let next = downsample(&data[start..start + w * h * 4], w, h, nw, nh, lut.as_ref());
        start += w * h * 4;
        data.extend_from_slice(&next);
        (w, h) = (nw, nh);
        levels += 1;
    }
    let mut image = Image::new_uninit(
        Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        TextureFormat::Rgba8UnormSrgb,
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

/// The linear value (0 to 1) of each sRGB byte.
fn srgb_to_linear_table() -> [f32; 256] {
    std::array::from_fn(|i| {
        let v = i as f32 / 255.0;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    })
}

/// The sRGB byte of a linear value.
fn linear_to_srgb_byte(v: f32) -> u8 {
    let v = v.clamp(0.0, 1.0);
    let s = if v <= 0.003_130_8 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    };
    (s * 255.0).round() as u8
}

/// Halves an RGBA8 image by averaging 2x2 blocks (edges are clamped). With
/// `linear` (a table from [`srgb_to_linear_table`]) the colour channels are
/// averaged in linear light, and alpha as it is.
fn downsample(
    src: &[u8],
    w: usize,
    h: usize,
    nw: usize,
    nh: usize,
    linear: Option<&[f32; 256]>,
) -> Vec<u8> {
    let mut out = Vec::with_capacity(nw * nh * 4);
    for y in 0..nh {
        let (y0, y1) = (y * 2, (y * 2 + 1).min(h - 1));
        for x in 0..nw {
            let (x0, x1) = (x * 2, (x * 2 + 1).min(w - 1));
            for c in 0..4 {
                let at = |xx: usize, yy: usize| src[(yy * w + xx) * 4 + c];
                let corners = [at(x0, y0), at(x1, y0), at(x0, y1), at(x1, y1)];
                match linear {
                    Some(table) if c < 3 => {
                        let sum: f32 = corners.iter().map(|&b| table[usize::from(b)]).sum();
                        out.push(linear_to_srgb_byte(sum / 4.0));
                    }
                    _ => {
                        let sum: u32 = corners.iter().map(|&b| u32::from(b)).sum();
                        out.push(((sum + 2) / 4) as u8);
                    }
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 2 by 2 image: two black pixels over two white ones.
    fn black_and_white() -> Vec<u8> {
        [
            0u8, 0, 0, 255, 0, 0, 0, 255, 255, 255, 255, 255, 255, 255, 255, 255,
        ]
        .to_vec()
    }

    #[test]
    fn plain_mips_average_the_stored_values() {
        let mip = downsample(&black_and_white(), 2, 2, 1, 1, None);
        assert_eq!(mip, vec![128, 128, 128, 255]);
    }

    #[test]
    fn colour_mips_average_in_linear_light() {
        // Half black and half white is a 188 grey in sRGB, not 128, and
        // alpha is averaged as it is.
        let table = srgb_to_linear_table();
        let mip = downsample(&black_and_white(), 2, 2, 1, 1, Some(&table));
        assert_eq!(mip, vec![188, 188, 188, 255]);
    }

    #[test]
    fn a_ground_texture_has_a_full_mip_chain() {
        let image = ground_texture(vec![200; 8 * 4 * 4], 8, 4, true);
        // 8 by 4, 4 by 2, 2 by 1, 1 by 1.
        assert_eq!(image.texture_descriptor.mip_level_count, 4);
        assert_eq!(
            image.texture_descriptor.format,
            TextureFormat::Rgba8UnormSrgb
        );
        let normal = ground_texture(vec![128; 4 * 4 * 4], 4, 4, false);
        assert_eq!(normal.texture_descriptor.format, TextureFormat::Rgba8Unorm);
        let data = normal.data.expect("pixels");
        // 16 + 4 + 1 pixels of four bytes.
        assert_eq!(data.len(), 21 * 4);
    }
}
