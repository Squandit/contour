//! Materials for the built things on a map: building walls, windows, roofs,
//! raised beds, canopies, stairs, low walls and the picnic table.
//!
//! The textures are CC0 scans (and one drawn window) in
//! `assets/textures/structures/`, compiled in, decoded once per map and given
//! a mip chain by `tree_textures::tiling_png`. The meshes' UVs are in metres
//! (see `contour-world`), so each material scales them by one over the
//! texture's real-world size.

use std::collections::HashMap;

use bevy::math::{Affine2, Mat2};
use bevy::prelude::*;

use crate::tree_textures::tiling_png;

/// A surface texture: a colour map and a normal map (OpenGL, green up).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tex {
    BrickRed,
    BrickCream,
    Render,
    Concrete,
    ConcreteSmooth,
    Metal,
    Wood,
    Mulch,
    Window,
}

impl Tex {
    fn files(self) -> (&'static [u8], &'static [u8]) {
        macro_rules! pair {
            ($name:literal) => {
                (
                    include_bytes!(concat!(
                        "../assets/textures/structures/",
                        $name,
                        "_color.png"
                    )),
                    include_bytes!(concat!(
                        "../assets/textures/structures/",
                        $name,
                        "_normal.png"
                    )),
                )
            };
        }
        match self {
            Tex::BrickRed => pair!("brick_red"),
            Tex::BrickCream => pair!("brick_cream"),
            Tex::Render => pair!("render"),
            Tex::Concrete => pair!("concrete"),
            Tex::ConcreteSmooth => pair!("concrete_smooth"),
            Tex::Metal => pair!("metal"),
            Tex::Wood => pair!("wood"),
            Tex::Mulch => pair!("mulch"),
            Tex::Window => pair!("window"),
        }
    }

    /// How many metres one repeat of the texture covers (a window repeat is
    /// counted in panes by the mesh, so 1).
    fn metres(self) -> f32 {
        match self {
            Tex::BrickRed => 1.0,
            Tex::BrickCream => 2.0,
            Tex::Render => 2.0,
            Tex::Concrete => 2.16,
            Tex::ConcreteSmooth => 3.2,
            Tex::Metal => 2.7,
            Tex::Wood => 1.0,
            Tex::Mulch => 3.0,
            Tex::Window => 1.0,
        }
    }
}

/// A texture's colour map and normal map.
type Maps = (Option<Handle<Image>>, Option<Handle<Image>>);

/// Decoded textures, kept so a texture used by several materials is decoded
/// once.
#[derive(Default)]
pub struct StructureTextures {
    images: HashMap<Tex, Maps>,
}

impl StructureTextures {
    fn maps(&mut self, tex: Tex, images: &mut Assets<Image>) -> Maps {
        self.images
            .entry(tex)
            .or_insert_with(|| {
                let (colour, normal) = tex.files();
                (
                    tiling_png(colour, true).map(|i| images.add(i)),
                    tiling_png(normal, false).map(|i| images.add(i)),
                )
            })
            .clone()
    }

    /// A matt textured material, tinted by `tint` (which also multiplies the
    /// mesh's vertex colours, if it has any).
    pub fn material(
        &mut self,
        tex: Tex,
        tint: Color,
        images: &mut Assets<Image>,
        materials: &mut Assets<StandardMaterial>,
    ) -> Handle<StandardMaterial> {
        self.styled(tex, tint, 0.9, 0.0, images, materials)
    }

    /// Like [`StructureTextures::material`] with the roughness and
    /// metallic factor given.
    pub fn styled(
        &mut self,
        tex: Tex,
        tint: Color,
        roughness: f32,
        metallic: f32,
        images: &mut Assets<Image>,
        materials: &mut Assets<StandardMaterial>,
    ) -> Handle<StandardMaterial> {
        let (colour, normal) = self.maps(tex, images);
        let s = 1.0 / tex.metres();
        materials.add(StandardMaterial {
            base_color: tint,
            base_color_texture: colour,
            normal_map_texture: normal,
            uv_transform: Affine2::from_scale(Vec2::splat(s)),
            perceptual_roughness: roughness,
            metallic,
            reflectance: 0.1,
            double_sided: true,
            cull_mode: None,
            ..default()
        })
    }

    /// Planks whose grain runs along the mesh's u axis (picnic tables, whose
    /// box UVs are in metres on each face).
    pub fn wood_along_u(
        &mut self,
        images: &mut Assets<Image>,
        materials: &mut Assets<StandardMaterial>,
    ) -> Handle<StandardMaterial> {
        let (colour, normal) = self.maps(Tex::Wood, images);
        let s = 1.0 / Tex::Wood.metres();
        materials.add(StandardMaterial {
            base_color: Color::srgb(0.95, 0.85, 0.75),
            base_color_texture: colour,
            normal_map_texture: normal,
            // Swap u and v: the planks in the image run along v.
            uv_transform: Affine2 {
                matrix2: Mat2::from_cols(Vec2::new(0.0, s), Vec2::new(s, 0.0)),
                translation: Vec2::ZERO,
            },
            perceptual_roughness: 0.85,
            reflectance: 0.1,
            double_sided: true,
            cull_mode: None,
            ..default()
        })
    }

    /// Window panes: one repeat of the drawn window per unit of u, a frame
    /// and glass with a baked sky reflection, glossy glass and metal frame.
    pub fn window(
        &mut self,
        images: &mut Assets<Image>,
        materials: &mut Assets<StandardMaterial>,
    ) -> Handle<StandardMaterial> {
        let (colour, normal) = self.maps(Tex::Window, images);
        let mr = tiling_png(
            include_bytes!("../assets/textures/structures/window_mr.png"),
            false,
        )
        .map(|i| images.add(i));
        materials.add(StandardMaterial {
            base_color: Color::WHITE,
            base_color_texture: colour,
            normal_map_texture: normal,
            metallic_roughness_texture: mr,
            perceptual_roughness: 1.0,
            metallic: 1.0,
            reflectance: 0.5,
            double_sided: true,
            cull_mode: None,
            ..default()
        })
    }
}
