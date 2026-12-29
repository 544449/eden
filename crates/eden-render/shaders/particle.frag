#version 450
#extension GL_GOOGLE_include_directive : require

// A particle sprite through its cloud material's stage program
// (`stage_program.glsl`): DIFFUSE is the vertex's ramp colour, as the
// client's stage 0 reads the particle vertex colour. Then the material's alpha
// test and the client's per-row fog, as `mesh.frag` applies both (the row's
// fog colour, black for an additive row, so a distant glow fades out). No light.

layout(location = 0) in vec4 v_colour;
layout(location = 2) in vec2 v_uv;
layout(location = 3) in float v_fog;
// OURS: the air's fog at this corner (`particle.vert`).
layout(location = 4) in vec2 v_air;

layout(location = 0) out vec4 colour;
#ifdef GAME_GLOW
// `particle_glow.frag.spv`, a batch in the glow that lights the world.
layout(location = 1) out vec4 deep;
#include "glow_deep.glsl"
#endif

// cut_fog: x = the alpha-test mode (0 none, +1 keep a >= ref, -1 keep
// a <= ref), y = the reference 0..1, z = the fog target
// (`FogTarget::shader_word`: 0 haze, else 1 + grey), w = 2 on a batch that
// fogs itself (`particle.vert`), else 0.
layout(push_constant) uniform PushConstants {
    mat4 view_proj;
    uvec4 p0;
    uvec4 p1;
    uvec4 p2;
    vec4 cut_fog;
} pc;

layout(set = 0, binding = 0) uniform sampler2D atlas[7];

#ifdef GAME_SOFT
// OURS (GWToolbox's weather has no fade): `particle_soft.frag.spv`,
// a weather batch's soft fade. The frame's scene depth (the OIT pair's copy
// once written, else the camera prepass; `scene::particles::SoftDepth`)
// rebuilds the view depth behind the fragment, and the alpha fades to 0 as
// the fragment nears it.
layout(set = 1, binding = 0) uniform Soft {
    mat4 inv_view_proj; // the depth's clip -> camera-relative world
    vec4 size;          // xy the frame's extent, zw its reciprocal
    vec4 fade;          // x 1 / the fade distance (world units)
} soft;
layout(set = 1, binding = 1) uniform sampler2D scene_depth;
// The see-through parts' own depth, which `scene_depth` leaves out (that one
// again while none is in view).
layout(set = 1, binding = 2) uniform sampler2D cloth_depth;

#include "prepass_texel.glsl"

// How much of the fragment shows: 0 where it meets the scene, 1 from the
// fade distance in front of it on (and over the sky).
float soft_fade() {
    float d = min(texelFetch(scene_depth, prepass_texel(scene_depth, soft.size.zw), 0).r,
                  texelFetch(cloth_depth, prepass_texel(cloth_depth, soft.size.zw), 0).r);
    if (d >= 1.0) {
        return 1.0;
    }
    // Both view depths are the clip `w`: the scene's from its depth alone (the
    // inverse's last row), the fragment's from the rasteriser.
    float scene = 1.0 / (soft.inv_view_proj[2][3] * d + soft.inv_view_proj[3][3]);
    float gap = scene - 1.0 / gl_FragCoord.w;
    return clamp(gap * soft.fade.x, 0.0, 1.0);
}
#endif

// `particle.vert`'s block, field for field.
layout(set = 0, binding = 1) uniform Camera {
    mat4 view_proj;
    vec4 fog_params;
    vec4 fog_colour;
    vec4 view_rows[3];
    vec4 sway;
    // `particle.vert`'s air fog members (`air_fog.glsl`).
    vec4 air_eye;
    vec4 air_terms;
    vec4 air_colour;
    vec4 air_sun_dir;
    vec4 air_sun;
    vec4 air_wind;
    // Where the froxel volume is read (`air_volume_at`), `x` 0 without one.
    vec4 air_volume;
} camera;

layout(set = 0, binding = 2) uniform sampler3D air_volume_map;

#include "air_fog.glsl"
#include "haze_colour.glsl"

// Constant indices only, as `mesh.frag`.
vec4 stage_sample(uint slot, vec2 uv, float bias) {
    switch (slot) {
    case 0u: return texture(atlas[0], uv, bias);
    case 1u: return texture(atlas[1], uv, bias);
    case 2u: return texture(atlas[2], uv, bias);
    case 3u: return texture(atlas[3], uv, bias);
    case 4u: return texture(atlas[4], uv, bias);
    case 5u: return texture(atlas[5], uv, bias);
    default: return texture(atlas[6], uv, bias);
    }
}

// `stage_program.glsl`'s other inputs: a sprite has one UV set, no generated
// texcoords and no UV transform block (word 9 stays 0).
const vec4 v_uv12 = vec4(0.0);
const vec4 v_uv3_refl = vec4(0.0);
const vec4 v_cam = vec4(0.0);
struct StageTableStub {
    uvec4 w[1];
};
const StageTableStub stage_table = StageTableStub(uvec4[1](uvec4(0u)));

#define GAME_STAGE0_ALPHA
#include "stage_program.glsl"

void main() {
    vec4 c = run_stages(pc.p0, pc.p1, pc.p2, v_colour, vec4(1.0), 0.0);
    // The alpha is stage 0's texel alpha times the ramp's, deliberately: a
    // cloud's alpha argument can name TFACTOR (layer flags 0x200), which drops
    // the ramp's fade (tower plumes, map 289087).
    c.a = stage0_alpha * v_colour.a;
    float mode = pc.cut_fog.x;
    float reference = pc.cut_fog.y;
    if (mode > 0.5 && c.a < reference) {
        discard;
    }
    if (mode < -0.5 && c.a > reference) {
        discard;
    }
    // The alpha is coverage and is not fogged (`mesh.frag`).
    float fog_word = pc.cut_fog.z;
    vec3 fog_colour = fog_word > 0.5 ? vec3(fog_word - 1.0)
        : haze_here(camera.fog_colour, camera.fog_params);
    vec3 rgb = mix(fog_colour, c.rgb, clamp(v_fog, 0.0, 1.0));
    // OURS: the air's fog at the corner's own depth, by the
    // row's rule: a hazed row
    // toward the fog's light, the others toward their identity colour.
    float clear = v_air.x;
    vec3 air_in = (fog_word > 0.5 ? fog_colour
                                  : air_light(camera.air_colour, camera.air_sun, v_air.y))
        * (1.0 - clear);
#ifndef GAME_GLOW
    // Not in the glow, whose target has another size.
    if (camera.air_volume.x > 0.0 && pc.cut_fog.w > 1.5) {
        vec4 air = air_volume_at(air_volume_map, gl_FragCoord.xy, 1.0 / gl_FragCoord.w,
                                 camera.air_volume);
        clear = air.a;
        air_in = fog_word > 0.5 ? fog_colour * (1.0 - clear) : air.rgb;
    }
#endif
    rgb = rgb * clear + air_in;
    colour = vec4(rgb, c.a);
#ifdef GAME_SOFT
    colour.a *= soft_fade();
#endif
#ifdef GAME_GLOW
    deep = glow_deep(colour);
#endif
}
