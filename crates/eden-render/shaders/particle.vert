#version 450
#extension GL_GOOGLE_include_directive : require

// A particle sprite's vertex: world position, the ramp colour, one UV set;
// projected, with the world fog factor `mesh.vert` takes (`world_fog.glsl`).
//
// One record per sprite, per instance (`scene::particles`,
// `push_sprite`), placed here: six vertices per instance, the quad's two
// triangles over its corners `0 1 3, 3 1 2` (the client's quad output). A
// three-cornered record (a triangle sprite, a lightning's ready-placed
// triangle) repeats its third corner for vertices 3..6: no area, nothing
// drawn. The corners are the CPU's f32 sums in its order, `c + (right * a +
// up * b)`, kept from contraction to FMA (`precise`): the same bits the CPU
// placed.

// Fifteen floats: a sprite's centre, size and four UVs (and a streak's
// half-length axis in the last three); a ready-placed triangle's three
// (position, UV).
layout(location = 0) in vec4 r0;
layout(location = 1) in vec4 r1;
layout(location = 2) in vec4 r2;
layout(location = 3) in vec3 r3;
// The corner rule (low byte) and a ground sprite's table step (next byte).
layout(location = 4) in uint shape;
// The colour; a ready-placed triangle's per corner.
layout(location = 5) in vec4 colour0;
layout(location = 6) in vec4 colour1;
layout(location = 7) in vec4 colour2;

layout(location = 0) out vec4 v_colour;
layout(location = 2) out vec2 v_uv;
layout(location = 3) out float v_fog;
// OURS: the air's fog at this corner, x the transmittance,
// y the glow toward the sun (`air_fog.glsl` `air_vertex`).
layout(location = 4) out vec2 v_air;

// The view-projection, then the material's stage record (`particle.frag`),
// then the fog target and alpha test.
layout(push_constant) uniform PushConstants {
    mat4 view_proj;
    uvec4 p0;
    uvec4 p1;
    uvec4 p2;
    vec4 cut_fog;
} pc;

// `mesh.vert`'s camera block, field for field (the mesh pass's own buffer,
// written for the frame's camera): the fog operands and the view's right and
// up rows, which face the billboards.
layout(set = 0, binding = 1) uniform Camera {
    mat4 view_proj;
    vec4 fog_params;
    vec4 fog_colour;
    vec4 view_rows[3];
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

#include "world_fog.glsl"
#include "air_fog.glsl"

const uint BILLBOARD = 0u;
const uint GROUND = 1u;
const uint TRIANGLE = 2u;
const uint PLACED = 3u;
// OURS: a quad `size` wide across the view, running along
// its half-length axis (f[12..15], world units): a rain streak.
const uint STREAK = 4u;

const uint QUAD_TRIANGLES[6] = uint[6](0u, 1u, 3u, 3u, 1u, 2u);
// In (right, up) units of half the size.
const vec2 BILLBOARD_CORNERS[4] =
    vec2[4](vec2(-1.0, 1.0), vec2(1.0, 1.0), vec2(1.0, -1.0), vec2(-1.0, -1.0));
// The client's triangle output: in (right, up) units of the size, and the texcoords.
const vec2 TRIANGLE_CORNERS[3] = vec2[3](vec2(0.0, 1.5), vec2(1.0, -0.5), vec2(-1.0, -0.5));
const vec2 TRIANGLE_UVS[3] = vec2[3](vec2(0.5, -1.0), vec2(1.5, 1.0), vec2(-0.5, 1.0));
// The ground sprite's rotation table, generated from
// `scene::particles::GROUND_TABLE` (one source; a test keeps them equal).
#include "ground_table.glsl"

void main() {
    float f[15] = float[15](r0.x, r0.y, r0.z, r0.w, r1.x, r1.y, r1.z, r1.w,
                            r2.x, r2.y, r2.z, r2.w, r3.x, r3.y, r3.z);
    uint kind = shape & 0xFFu;
    uint vertex = min(uint(gl_VertexIndex), 5u);
    vec3 centre = vec3(f[0], f[1], f[2]);
    float size = f[3];
    vec3 right = camera.view_rows[0].xyz;
    vec3 up = camera.view_rows[1].xyz;
    precise vec3 position;
    vec4 colour = colour0;
    vec2 uv;
    if (kind == PLACED) {
        uint k = min(vertex, 2u);
        uint at = 5u * k;
        position = vec3(f[at], f[at + 1u], f[at + 2u]);
        uv = vec2(f[at + 3u], f[at + 4u]);
        colour = k == 0u ? colour0 : (k == 1u ? colour1 : colour2);
    } else if (kind == TRIANGLE) {
        uint k = min(vertex, 2u);
        vec2 corner = TRIANGLE_CORNERS[k];
        position = centre + (right * (corner.x * size) + up * (corner.y * size));
        uv = TRIANGLE_UVS[k];
    } else {
        uint k = QUAD_TRIANGLES[vertex];
        uv = vec2(f[4u + 2u * k], f[5u + 2u * k]);
        if (kind == GROUND) {
            uint at = ((shape >> 8) + 4u * k) & 15u;
            vec2 xy = uintBitsToFloat(uvec2(GROUND_TABLE[2u * at], GROUND_TABLE[2u * at + 1u]));
            position = centre + vec3(xy.x * size, xy.y * size, 0.0);
        } else if (kind == STREAK) {
            // Turned about its axis to face the eye: across = axis x forward
            // (the view's right where the axis looks straight down the view).
            vec3 axis = vec3(f[12], f[13], f[14]);
            vec3 across = cross(axis, camera.view_rows[2].xyz);
            float width = length(across);
            across = width > 1e-6 ? across / width : right;
            vec2 corner = BILLBOARD_CORNERS[k];
            position = centre + (across * (corner.x * 0.5 * size) + axis * corner.y);
        } else {
            float half_size = 0.5 * size;
            vec2 corner = BILLBOARD_CORNERS[k];
            position = centre + (right * (corner.x * half_size) + up * (corner.y * half_size));
        }
    }
    gl_Position = pc.view_proj * vec4(position, 1.0);
    v_colour = colour;
    v_uv = uv;
    v_fog = world_fog(gl_Position.w, position.z, camera.fog_params);
    // On a batch after the air fog's apply (`cut_fog.w` 2, `scene::particles`).
    v_air = pc.cut_fog.w > 1.5
        ? air_vertex(position, camera.air_eye, camera.air_terms, camera.air_colour,
                     camera.air_sun_dir, camera.air_wind)
        : vec2(1.0, 0.0);
}
