#version 450
#extension GL_GOOGLE_include_directive : require

// BINDLESS form of `mesh.vert` (`mesh::bindless`). Identical arithmetic -- the
// palette branch, the model branch, fog and height haze are copied line for line
// -- with ONE change: what `mesh.vert` reads from push constants is read here
// from a per-draw storage buffer, at the slot `firstInstance` carries. With
// `instanceCount == 1`, `gl_InstanceIndex == firstInstance` (the Vulkan
// definition of `InstanceIndex` includes the base), so no `shaderDrawParameters`
// is needed. This is the only mesh vertex stage.

layout(location = 0) in vec3 position;
layout(location = 1) in vec3 normal;
layout(location = 2) in vec2 texcoord0;
layout(location = 3) in uint group;
// Texcoord sets 1-3; alias the position when absent.
layout(location = 4) in vec2 texcoord1;
layout(location = 5) in vec2 texcoord2;
layout(location = 6) in vec2 texcoord3;

layout(location = 0) out vec3 v_world;
layout(location = 1) out vec3 v_normal;
layout(location = 2) out vec2 v_uv;
layout(location = 3) out float v_fog;
// Stage texcoords (stage_program.glsl `stage_uv`): sets 1/2; set 3 + the -3
// sphere-map uv; camera-space position.xy + normal.xy (-1/-2).
layout(location = 5) out vec4 v_uv12;
layout(location = 6) out vec4 v_uv3_refl;
layout(location = 7) out vec4 v_cam;
// OURS: the air's fog at this vertex, x the transmittance,
// y the glow toward the sun (`air_fog.glsl` `air_vertex`).
layout(location = 8) out vec2 v_air;
// The draw's map lamps at this vertex (`map_light.glsl` `game_vertex_lamps`).
layout(location = 9) out vec3 v_lamps;
// This draw's slot in `draws`, for the fragment stage. `flat`: an integer.
layout(location = 4) flat out uint v_draw;

layout(set = 0, binding = 2) uniform Camera {
    mat4 view_proj;
    vec4 fog_params;
    vec4 fog_colour;
    // look_at's rows, camera space for the generated texcoords (mesh.rs
    // `CameraUniform::view_rows`).
    vec4 view_rows[3];
    // `mesh.vert`'s cluster sway constants.
    vec4 sway;
    // OURS: the air's fog (`fog.frag`'s block, `mesh.rs`
    // `CameraUniform::air_eye` on): `air_eye` xyz the eye, w 1 while on;
    // `air_vertex` (`air_fog.glsl`) takes the rest. All zero: off.
    vec4 air_eye;
    vec4 air_terms;
    vec4 air_colour;
    vec4 air_sun_dir;
    vec4 air_sun;
    vec4 air_wind;
} camera;

#include "air_fog.glsl"

// What `mesh.vert`'s push block carried, one record per draw, in the same
// order: `pal.z` additionally carries the texture index and `pal.w` the
// stage-table record (`pal.zw` were unused).
struct DrawData {
    mat4 model;
    vec4 base_and_flag;
    vec4 texture_flag;
    uvec4 pal;
    // The slot textures, read by the fragment stage only; declared so both
    // stages index `d[]` with the same 160-byte stride.
    uvec4 textures[2];
    // x = the draw's opacity (`mesh.frag`'s `pc.extra`), fragment only.
    vec4 extra;
};
layout(std430, set = 0, binding = 3) readonly buffer Draws {
    DrawData d[];
} draws;

layout(std430, set = 1, binding = 0) readonly buffer PartPalette {
    vec4 rows[];
} palette;

// The map's lamps and each draw's selection, read per vertex
// (`game_vertex_lamps`); the word's index is `extra.w`.
#define GAME_MAP_LIGHTS_SET 1
#define GAME_MAP_LIGHTS_BINDING 5
#include "map_light.glsl"
layout(std430, set = 1, binding = 6) readonly buffer DrawLightWords {
    uvec4 w[];
} draw_light_words;

// A later pass of the same part tests this depth with EQUAL from another pipeline.
invariant gl_Position;

void main() {
    DrawData dd = draws.d[gl_InstanceIndex];
    mat4 model = dd.model;
    uvec4 pal = dd.pal;
    // A draw after the air fog's apply (`AIR_DRAW_BIT` in
    // `pal.y`, `mesh::record` `push_for`) fogs itself.
    bool air_on = (pal.y & AIR_DRAW_BIT) != 0u;
    pal.y &= ~AIR_DRAW_BIT;
    // `base_and_flag.w` bits (`GpuMesh::flag_word`): 1 lit, 2 sway, 4 character.
    int flags = int(dd.base_and_flag.w + 0.5);
    v_draw = uint(gl_InstanceIndex);
    // SHARED-BEGIN vertex
    vec3 wp;
    vec3 n;

    if (pal.x > 0u) {
        uint last = pal.y > 0u ? pal.y - 1u : 0u;
        uint b = (pal.x - 1u + min(group, last)) * 3u;
        vec4 r0 = palette.rows[b];
        vec4 r1 = palette.rows[b + 1u];
        vec4 r2 = palette.rows[b + 2u];
        vec4 p = vec4(position, 1.0);
        wp = vec3(dot(r0, p), dot(r1, p), dot(r2, p));
        n = vec3(dot(r0.xyz, normal), dot(r1.xyz, normal), dot(r2.xyz, normal));
    } else {
        wp = (model * vec4(position, 1.0)).xyz;
        n = mat3(model) * normal;
        // `mesh.vert`'s cluster sway, verbatim.
        if ((flags & 2) != 0 && camera.sway.x > 0.0) {
            vec2 a = fract((camera.sway.y * model[3].xy + camera.sway.w) * 0.15915494 + 0.25);
            wp.xy += cos(a * 6.28318531 - 3.14159265) * (camera.sway.x * texcoord1.y);
        }
    }

    v_world = wp;
    v_normal = n;
    v_lamps = vec3(0.0);
    if (flags > 0) {
        vec3 un = dot(n, n) > 0.0 ? normalize(n) : vec3(0.0);
        v_lamps = game_vertex_lamps(un, wp, draw_light_words.w[uint(dd.extra.w + 0.5)]);
    }
    v_uv = texcoord0;
    // UV sets 1-3 and the game's generated texcoords, per vertex as the client's
    // generated vertex shader does. Camera space = look_at's rows
    // (D3DXMatrixLookAtLH). -3: the eye vector (vertex -> camera, unit) reflected
    // about the unit view normal, R = 2(N.E)N - E, then u = 0.5 R.x + 0.5, v =
    // -0.5 R.y + 0.5.
    v_uv12 = vec4(texcoord1, texcoord2);
    vec3 vp = vec3(dot(camera.view_rows[0].xyz, wp) + camera.view_rows[0].w,
                   dot(camera.view_rows[1].xyz, wp) + camera.view_rows[1].w,
                   dot(camera.view_rows[2].xyz, wp) + camera.view_rows[2].w);
    vec3 vn = vec3(dot(camera.view_rows[0].xyz, n), dot(camera.view_rows[1].xyz, n),
                   dot(camera.view_rows[2].xyz, n));
    vn = dot(vn, vn) > 0.0 ? normalize(vn) : vec3(0.0);
    vec3 eye_dir = dot(vp, vp) > 0.0 ? -normalize(vp) : vec3(0.0, 0.0, -1.0);
    vec3 refl = 2.0 * dot(vn, eye_dir) * vn - eye_dir;
    v_uv3_refl = vec4(texcoord3, 0.5 * refl.x + 0.5, -0.5 * refl.y + 0.5);
    v_cam = vec4(vp.xy, vn.xy);
    vec4 clip = camera.view_proj * vec4(wp, 1.0);
    gl_Position = clip;

    float fog = clip.w * camera.fog_params.x + camera.fog_params.y;
    if (camera.fog_params.z > 0.0) {
        float height = camera.fog_params.w - wp.z * camera.fog_params.z;
        float near_ramp = 1.0 - clip.w * 0.5 * camera.fog_params.z;
        fog = max(min(fog, height), near_ramp);
    }
    v_fog = fog;
    // The air's fog to this vertex (`air_fog.glsl`); `(1, 0)`
    // while off.
    v_air = air_on ? air_vertex(wp, camera.air_eye, camera.air_terms, camera.air_colour,
                                camera.air_sun_dir, camera.air_wind)
                   : vec2(1.0, 0.0);
    // SHARED-END vertex
}
