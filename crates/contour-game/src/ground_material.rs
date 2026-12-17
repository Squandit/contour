//! The ground's material: Bevy's standard material with a small shader
//! extension (`ground.wgsl`) that samples the layer's photo textures itself.
//!
//! What the shader adds over a plain textured `StandardMaterial`:
//!
//! - **No tiling.** Each texture is read twice at offsets that change over
//!   the ground (a slow noise picks the offset), and the two are blended,
//!   so the 2 to 3 m repeat never lines up into a grid.
//! - **Roughness and ambient occlusion** per pixel, from the packed
//!   `<layer>_rah.png` (R roughness, G occlusion, B height), and the normal
//!   map, whose z is worked out from x and y.
//! - **Ragged borders.** An edge piece (see `contour-world`
//!   `terrain_layers.rs`) knows the layer it lies on and reads that layer's
//!   height map too. Its alpha is the smooth share of the two layers pushed
//!   around by the difference in height of the two textures and a fine
//!   noise, then made sharp, so grass pokes into a path in clumps instead
//!   of fading over a metre. The push is the same, with opposite sign, on
//!   both sides of the border, so the colour is the same from both.
//!
//! Texture coordinates come from the world position (east along x, south
//! along z), so the meshes carry none. The vertex colour is the layer's
//! tint (and the edge share in alpha).

use bevy::asset::embedded_asset;
use bevy::pbr::{ExtendedMaterial, MaterialExtension};
use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, ShaderType};
use bevy::shader::ShaderRef;
use contour_world::{Layer, Role};

/// The terrain's material.
pub type GroundMaterial = ExtendedMaterial<StandardMaterial, GroundExtension>;

/// Registers the material and its shader.
pub struct GroundMaterialPlugin;

impl Plugin for GroundMaterialPlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "ground.wgsl");
        app.add_plugins(MaterialPlugin::<GroundMaterial>::default());
    }
}

/// Numbers the shader needs, packed in two vectors.
#[derive(Clone, Copy, Debug, Default, ShaderType, Reflect)]
pub struct GroundParams {
    /// x: repeats per metre of this layer's texture, y: of the layer under
    /// an edge piece, z: normal map strength, w: how much of the ambient
    /// occlusion is used.
    pub scales: Vec4,
    /// x, y: roughness at black and white of the roughness map; z: 0 for a
    /// base piece, 1 for an edge piece whose layer is the later of the two
    /// in layer order, -1 for one whose layer is the earlier; w: this
    /// layer's number.
    pub misc: Vec4,
    /// x: the number of the layer under an edge piece.
    pub under: Vec4,
}

/// The textures of one layer and the numbers for one role.
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone, Default)]
pub struct GroundExtension {
    #[texture(100)]
    #[sampler(101)]
    pub colour: Option<Handle<Image>>,
    #[texture(102)]
    #[sampler(103)]
    pub normal: Option<Handle<Image>>,
    #[texture(104)]
    #[sampler(105)]
    pub rah: Option<Handle<Image>>,
    /// The roughness, occlusion and height map of the layer under an edge
    /// piece (the layer's own for a base piece; not read there).
    #[texture(106)]
    #[sampler(107)]
    pub under_rah: Option<Handle<Image>>,
    #[uniform(108)]
    pub params: GroundParams,
}

impl MaterialExtension for GroundExtension {
    fn fragment_shader() -> ShaderRef {
        "embedded://contour_game/ground.wgsl".into()
    }
}

/// The uploaded textures of one layer.
#[derive(Clone, Default)]
pub struct LayerHandles {
    pub colour: Option<Handle<Image>>,
    pub normal: Option<Handle<Image>>,
    pub rah: Option<Handle<Image>>,
}

/// The material of a layer in a role. `layers` are the handles of every
/// layer, in layer order.
pub fn ground_material(layer: Layer, role: Role, layers: &[LayerHandles]) -> GroundMaterial {
    let look = layer.look();
    let own = &layers[layer.index()];
    let (mode, under) = match role {
        Role::Base => (0.0, layer),
        Role::Edge { under } => (if layer > under { 1.0 } else { -1.0 }, under),
    };
    let under_look = under.look();
    GroundMaterial {
        base: StandardMaterial {
            // The colour is the texture times the vertex colour, which the
            // shader does; white leaves the vertex colour as it is.
            base_color: Color::WHITE,
            perceptual_roughness: look.roughness[1],
            reflectance: look.reflectance,
            alpha_mode: match role {
                Role::Base => AlphaMode::Opaque,
                Role::Edge { .. } => AlphaMode::Blend,
            },
            // Edge pieces lie exactly on the base they are drawn over. A few
            // units of depth bias (a few steps of the depth buffer, nothing
            // you could see) make sure they pass the depth test against it,
            // and put them in a fixed order when they overlap.
            depth_bias: match role {
                Role::Base => 0.0,
                Role::Edge { .. } => 6.0 + layer.index() as f32,
            },
            ..default()
        },
        extension: GroundExtension {
            colour: own.colour.clone(),
            normal: own.normal.clone(),
            rah: own.rah.clone(),
            under_rah: layers[under.index()].rah.clone().or(own.rah.clone()),
            params: GroundParams {
                scales: Vec4::new(
                    1.0 / look.repeat_m,
                    1.0 / under_look.repeat_m,
                    look.normal_strength,
                    look.ao_strength,
                ),
                misc: Vec4::new(
                    look.roughness[0],
                    look.roughness[1],
                    mode,
                    layer.index() as f32,
                ),
                under: Vec4::new(under.index() as f32, 0.0, 0.0, 0.0),
            },
        },
    }
}
