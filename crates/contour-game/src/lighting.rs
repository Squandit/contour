//! Light, sky and tone for a daytime run: the sun and its shadows, the sky
//! behind everything, soft light in the shade, exposure and tone mapping.
//!
//! The pieces:
//!
//! - **Sun**: one warm directional light, low enough in the south west that
//!   trees, walls and buildings throw long shadows. Its shadows come from
//!   three cascades that cover the nearest 150 m (a runner sees little more
//!   than that in detail; the haze takes over beyond). The Shadows setting
//!   turns them off.
//! - **Sky**: a cube map made in code (`contour-world` `sky.rs`): a pale
//!   horizon fading to blue, a few soft clouds, a glow round the sun. It is
//!   drawn behind the world by Bevy's `Skybox`.
//! - **Light in the shade**: a small second cube map holds the light the
//!   sky and the ground give a surface facing each way, which Bevy uses as
//!   the ambient light (`EnvironmentMapLight`). Tops of things get blue sky
//!   light, undersides get dim ground bounce, so shade is not one flat grey.
//! - **Exposure and tone mapping**: a fixed exposure for a bright day, the
//!   neutral TonyMcMapface tone map (Bevy's default, picked on purpose) and
//!   a touch less colour.
//!
//! Every camera that looks at the world takes [`camera_look`]. The held map
//! and compass camera does not: its things are unlit and want no sky.
//!
//! The sun's numbers and the sky's colours are constants here, so they are
//! easy to change. The camera is not HDR: Bevy then tone maps in each
//! material's shader and draws the sky without tone mapping, so the sky's
//! colours show exactly as made. The haze (see `haze` in `main.rs`) fades
//! the land into the colour the sky has at the horizon.

use bevy::asset::RenderAssetUsages;
use bevy::camera::Exposure;
use bevy::core_pipeline::tonemapping::Tonemapping;
use bevy::image::ImageSampler;
use bevy::light::{
    CascadeShadowConfigBuilder, DirectionalLightShadowMap, EnvironmentMapLight, GlobalAmbientLight,
    Skybox,
};
use bevy::prelude::*;
use bevy::render::render_resource::{
    Extent3d, TextureDimension, TextureFormat, TextureViewDescriptor, TextureViewDimension,
};
use bevy::render::view::{ColorGrading, ColorGradingGlobal};
use contour_world::{SkyLook, ambient_cubemap, sky_cubemap};

use crate::settings::Settings;
use crate::world::MapScoped;

/// Where the sun is, as a compass bearing in degrees (0 north, 90 east).
/// South west is the afternoon sun of the northern hemisphere's sprint
/// and forest seasons.
pub const SUN_BEARING_DEG: f32 = 225.0;
/// How high the sun is, in degrees above the horizon. Lower makes longer
/// shadows (about 1.1 times an object's height at 42 degrees).
pub const SUN_ELEVATION_DEG: f32 = 42.0;
/// The sun's light in lux. 55 000 is a bright day with a little haze; full
/// sun is about 100 000, an overcast day about 1 000 to 20 000. Tune
/// together with [`EXPOSURE_EV100`].
const SUN_LUX: f32 = 55_000.0;
/// The sun's colour, slightly warm.
const SUN_COLOUR: Color = Color::srgb(1.0, 0.95, 0.86);
/// The camera's exposure (EV at ISO 100). Higher is darker. 13.5 puts a
/// light surface in the sun at about 0.8 of full white on screen.
pub const EXPOSURE_EV100: f32 = 13.5;
/// How bright the light from the sky is, as a fraction of how bright the
/// sky looks. About 0.47 makes a sunlit top surface four times as bright
/// as the same surface in shade. Raise it for softer, flatter light.
const SKY_LIGHT_SHARE: f32 = 0.47;
/// A little uniform light so nothing is ever pure black, as a fraction of
/// full white on screen.
const AMBIENT_FLOOR: f32 = 0.012;
/// Colour left in the picture after tone mapping, 1.0 is as it comes.
/// Slightly under 1 calms the greens.
const COLOUR_SATURATION: f32 = 0.94;

/// The sun's shadows reach this far from the camera, in metres.
const SHADOW_MAX_M: f32 = 150.0;
/// The first (sharpest) shadow cascade ends here, in metres.
const SHADOW_FIRST_CASCADE_M: f32 = 10.0;
/// Number of cascades. More is smoother in the middle distance and costs
/// another pass over the trees in range.
const SHADOW_CASCADES: usize = 3;
/// Side in pixels of each cascade's shadow map (Bevy's default).
const SHADOW_MAP_PX: usize = 2048;

/// Side in pixels of each face of the sky cube map.
const SKY_FACE_PX: usize = 512;
/// Side in pixels of each face of the ambient light cube map; it is a
/// blurry gradient, so little is enough.
const AMBIENT_FACE_PX: usize = 16;

/// The sky and the light it gives, as cube map images.
#[derive(Resource)]
pub struct Sky {
    skybox: Handle<Image>,
    ambient: Handle<Image>,
}

impl FromWorld for Sky {
    fn from_world(world: &mut World) -> Self {
        let look = sky_look();
        let skybox = cube_image(SKY_FACE_PX, sky_cubemap(SKY_FACE_PX, &look));
        let ambient = cube_image(AMBIENT_FACE_PX, ambient_cubemap(AMBIENT_FACE_PX, &look));
        let mut images = world.resource_mut::<Assets<Image>>();
        Sky {
            skybox: images.add(skybox),
            ambient: images.add(ambient),
        }
    }
}

/// The sky's look: the default, with the sun where [`SUN_BEARING_DEG`] and
/// [`SUN_ELEVATION_DEG`] put it.
fn sky_look() -> SkyLook {
    SkyLook::with_sun(SUN_BEARING_DEG, SUN_ELEVATION_DEG)
}

/// A cube map image from 16-bit float RGBA bytes, six faces of `size`.
fn cube_image(size: usize, bytes: Vec<u8>) -> Image {
    let mut image = Image::new(
        Extent3d {
            width: size as u32,
            height: size as u32,
            depth_or_array_layers: 6,
        },
        TextureDimension::D2,
        bytes,
        TextureFormat::Rgba16Float,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.texture_view_descriptor = Some(TextureViewDescriptor {
        dimension: Some(TextureViewDimension::Cube),
        ..default()
    });
    image.sampler = ImageSampler::linear();
    image
}

/// How much a camera's exposure scales light: Bevy multiplies lit colours
/// by this, so dividing by it turns "fraction of white" into scene units.
fn exposure_scale() -> f32 {
    Exposure {
        ev100: EXPOSURE_EV100,
    }
    .exposure()
}

/// What a camera that looks at the world needs: exposure, tone mapping, the
/// sky behind and the sky's light on everything. Add it to the camera's
/// spawn (with the haze).
pub fn camera_look(sky: &Sky) -> impl Bundle {
    let scale = exposure_scale();
    (
        Tonemapping::TonyMcMapface,
        Exposure {
            ev100: EXPOSURE_EV100,
        },
        ColorGrading {
            global: ColorGradingGlobal {
                post_saturation: COLOUR_SATURATION,
                ..default()
            },
            ..default()
        },
        // The sky's texels are what should show on screen, so its
        // brightness cancels the exposure Bevy applies to it.
        Skybox {
            image: Some(sky.skybox.clone()),
            brightness: 1.0 / scale,
            ..default()
        },
        EnvironmentMapLight {
            diffuse_map: sky.ambient.clone(),
            specular_map: sky.ambient.clone(),
            intensity: SKY_LIGHT_SHARE / scale,
            ..default()
        },
    )
}

/// What the overlay camera (the held map, compass and the runner's arms)
/// needs to light the arms like the world: the same exposure and the same
/// sky light. The held map, compass and holder are unlit, so neither
/// touches them; tone mapping is the camera's default, as before.
pub fn held_camera_look(sky: &Sky) -> impl Bundle {
    let scale = exposure_scale();
    (
        Exposure {
            ev100: EXPOSURE_EV100,
        },
        EnvironmentMapLight {
            diffuse_map: sky.ambient.clone(),
            specular_map: sky.ambient.clone(),
            intensity: SKY_LIGHT_SHARE / scale,
            ..default()
        },
    )
}

/// The overlay layer's sun, which the Shadows setting leaves alone.
#[derive(Component)]
pub struct HeldSun;

/// A copy of the sun for the overlay layer, which the world's sun doesn't
/// light (Bevy lights a camera's view only with the lights on its layers).
/// No shadows: the arms are always in the light. Add the layer to it.
pub fn held_sun() -> impl Bundle {
    let toward_sun = Vec3::from(contour_world::sun_direction(
        SUN_BEARING_DEG,
        SUN_ELEVATION_DEG,
    ));
    (
        HeldSun,
        DirectionalLight {
            color: SUN_COLOUR,
            illuminance: SUN_LUX,
            shadow_maps_enabled: false,
            ..default()
        },
        Transform::IDENTITY.looking_to(-toward_sun, Vec3::Y),
    )
}

/// The sun, with shadows if the settings have them on. Part of the map's
/// world, so it goes when another map loads.
pub fn spawn_sun(mut commands: Commands, settings: Res<Settings>) {
    let toward_sun = Vec3::from(contour_world::sun_direction(
        SUN_BEARING_DEG,
        SUN_ELEVATION_DEG,
    ));
    commands.spawn((
        DirectionalLight {
            color: SUN_COLOUR,
            illuminance: SUN_LUX,
            shadow_maps_enabled: settings.shadows,
            ..default()
        },
        // Light shines along the transform's forward, away from the sun.
        Transform::IDENTITY.looking_to(-toward_sun, Vec3::Y),
        CascadeShadowConfigBuilder {
            num_cascades: SHADOW_CASCADES,
            minimum_distance: 0.1,
            first_cascade_far_bound: SHADOW_FIRST_CASCADE_M,
            maximum_distance: SHADOW_MAX_M,
            ..default()
        }
        .build(),
        MapScoped,
    ));
}

/// Follows the Shadows setting while the sun is up.
fn apply_shadow_setting(
    settings: Res<Settings>,
    mut suns: Query<&mut DirectionalLight, Without<HeldSun>>,
) {
    if !settings.is_changed() {
        return;
    }
    for mut sun in &mut suns {
        if sun.shadow_maps_enabled != settings.shadows {
            sun.shadow_maps_enabled = settings.shadows;
        }
    }
}

pub struct LightingPlugin;

impl Plugin for LightingPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(DirectionalLightShadowMap {
            size: SHADOW_MAP_PX,
        })
        .insert_resource(GlobalAmbientLight {
            color: Color::srgb(0.85, 0.92, 1.0),
            brightness: AMBIENT_FLOOR / exposure_scale(),
            ..default()
        })
        .init_resource::<Sky>()
        .add_systems(Update, apply_shadow_setting);
    }
}
