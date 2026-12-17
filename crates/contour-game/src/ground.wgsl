// The ground's shader: Bevy's standard material, with the colour, normal,
// roughness and occlusion read here from the layer's photo textures without
// visible tiling, and ragged borders between layers. See ground_material.rs.

#import bevy_pbr::{
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions::{apply_pbr_lighting, main_pass_post_lighting_processing},
    forward_io::{VertexOutput, FragmentOutput},
}

struct GroundParams {
    // x: repeats per metre, y: of the layer under, z: normal strength,
    // w: occlusion strength.
    scales: vec4<f32>,
    // x, y: roughness range; z: 0 base, 1 edge of the later layer, -1 edge
    // of the earlier layer; w: layer number.
    misc: vec4<f32>,
    // x: number of the layer under.
    under: vec4<f32>,
}

@group(#{MATERIAL_BIND_GROUP}) @binding(100) var colour_tex: texture_2d<f32>;
@group(#{MATERIAL_BIND_GROUP}) @binding(101) var colour_smp: sampler;
@group(#{MATERIAL_BIND_GROUP}) @binding(102) var normal_tex: texture_2d<f32>;
@group(#{MATERIAL_BIND_GROUP}) @binding(103) var normal_smp: sampler;
@group(#{MATERIAL_BIND_GROUP}) @binding(104) var rah_tex: texture_2d<f32>;
@group(#{MATERIAL_BIND_GROUP}) @binding(105) var rah_smp: sampler;
@group(#{MATERIAL_BIND_GROUP}) @binding(106) var under_tex: texture_2d<f32>;
@group(#{MATERIAL_BIND_GROUP}) @binding(107) var under_smp: sampler;
@group(#{MATERIAL_BIND_GROUP}) @binding(108) var<uniform> params: GroundParams;

// Dave Hoskins' hash: a lattice point to 0..1.
fn hash12(p: vec2<f32>) -> f32 {
    var p3 = fract(vec3<f32>(p.xyx) * 0.1031);
    p3 += dot(p3, p3.yzx + 33.33);
    return fract((p3.x + p3.y) * p3.z);
}

// Smooth value noise, 0..1, one lattice point per unit.
fn value_noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = hash12(i);
    let b = hash12(i + vec2(1.0, 0.0));
    let c = hash12(i + vec2(0.0, 1.0));
    let d = hash12(i + vec2(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

// How a texture is read without tiling (after Inigo Quilez, "texture
// repetition", technique 3): two offsets and a blend between them. A slow
// noise over the ground steps through eight offsets; between two steps the
// two reads are blended. The noise depends on the layer, so two layers
// don't change offset in the same places.
struct Tile {
    uv: vec2<f32>,
    off_a: vec2<f32>,
    off_b: vec2<f32>,
    blend: f32,
    ddx: vec2<f32>,
    ddy: vec2<f32>,
}

fn tile(xz: vec2<f32>, scale: f32, layer: f32) -> Tile {
    var t: Tile;
    t.uv = xz * scale;
    t.ddx = dpdx(t.uv);
    t.ddy = dpdy(t.uv);
    let k = value_noise(t.uv * 0.9 + vec2(layer * 17.31, layer * 5.77));
    let l = k * 8.0;
    let ia = floor(l);
    let f = fract(l);
    t.off_a = sin(vec2(3.0, 7.0) * ia);
    t.off_b = sin(vec2(3.0, 7.0) * (ia + 1.0));
    t.blend = smoothstep(0.25, 0.75, f);
    return t;
}

fn read(tex: texture_2d<f32>, smp: sampler, t: Tile) -> vec4<f32> {
    let a = textureSampleGrad(tex, smp, t.uv + t.off_a, t.ddx, t.ddy);
    let b = textureSampleGrad(tex, smp, t.uv + t.off_b, t.ddx, t.ddy);
    return mix(a, b, t.blend);
}

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
    // Ground metres: east along x, south along z.
    let xz = in.world_position.xz;
    let layer = params.misc.w;
    let own = tile(xz, params.scales.x, layer);
    let rah = read(rah_tex, rah_smp, own);

    var alpha = 1.0;
    let mode = params.misc.z;
    if mode != 0.0 {
        // An edge piece: the share of the later layer of the pair, pushed
        // by the two heights and a fine noise, near the middle of the blend
        // only (the push fades to nothing where one layer has it all, so
        // the overlay ends where its piece does). The same push from both
        // sides of a border, with the sign the other way, gives the same
        // colour from both.
        let later = mode > 0.0;
        let under = tile(xz, params.scales.y, params.under.x);
        let h_under = read(under_tex, under_smp, under).b;
        let share = in.color.a;
        let w = select(1.0 - share, share, later);
        let h_later = select(h_under, rah.b, later);
        let h_earlier = select(rah.b, h_under, later);
        let lo = min(layer, params.under.x);
        let hi = max(layer, params.under.x);
        let seed = vec2(lo * 13.7 + hi * 3.1, hi * 7.3);
        let n = value_noise(xz * 2.7 + seed) * 0.6 + value_noise(xz * 8.3 - seed) * 0.4;
        // The later layer (paths, paving, sand and rock come after the
        // vegetation) gets a little of the middle ground, so a path one
        // lattice cell wide stays a ragged band instead of breaking up.
        let push = 0.35 * (h_later - h_earlier) + 0.55 * (n - 0.5) + 0.1;
        let t = w + push * 4.0 * w * (1.0 - w);
        let later_part = smoothstep(0.46, 0.54, t);
        alpha = select(1.0 - later_part, later_part, later);
        if alpha < 0.003 {
            discard;
        }
    }

    let colour = read(colour_tex, colour_smp, own);
    let nrm = read(normal_tex, normal_smp, own);

    var pbr_input = pbr_input_from_standard_material(in, is_front);
    pbr_input.material.base_color = vec4(colour.rgb * in.color.rgb, alpha);

    // The normal map: x in red, y in alpha, OpenGL style (y towards the top
    // of the image, which is north). The tangent is east laid flat on the
    // surface.
    let nxy = vec2(nrm.r, nrm.a) * 2.0 - 1.0;
    let nz = sqrt(max(1.0 - dot(nxy, nxy), 0.0));
    let nt = normalize(vec3(nxy * params.scales.z, nz));
    let N = normalize(in.world_normal);
    let T = normalize(vec3(1.0, 0.0, 0.0) - N * N.x);
    let B = cross(N, T);
    pbr_input.N = normalize(nt.x * T + nt.y * B + nt.z * N);

    pbr_input.material.perceptual_roughness = mix(params.misc.x, params.misc.y, rah.r);
    let ao = mix(1.0, rah.g, params.scales.w);
    pbr_input.diffuse_occlusion = vec3(ao);
    pbr_input.specular_occlusion = ao;

    var out: FragmentOutput;
    out.color = apply_pbr_lighting(pbr_input);
    out.color = main_pass_post_lighting_processing(pbr_input, out.color);
    return out;
}
