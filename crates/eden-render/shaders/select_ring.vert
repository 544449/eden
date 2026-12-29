#version 450
#extension GL_GOOGLE_include_directive : require

// The game's selection ring, vertex stage. The geometry is the
// ground's own triangles under the ring, already lifted by the client's world
// translate (0, 0, -0.5) on the CPU. Camera-relative before the matrix, as
// `terrain.vert`, so the lifted copy lands on the same pixels as the terrain
// it was taken from.

layout(location = 0) in vec3 position;
// The overlay colour, a D3DCOLOR read as B8G8R8A8_UNORM: `.rgba` is R, G, B, A.
layout(location = 1) in vec4 colour;

layout(location = 0) out vec2 v_world_xy;
layout(location = 1) out vec4 v_colour;
layout(location = 2) out float v_fog;

// The same block the fragment stage declares, field for field. 128 bytes.
layout(push_constant) uniform Push {
    mat4 view_proj;
    // xyz: the eye in game world space. w: the layer count.
    vec4 cam;
    // xy: the ring centre (texture and footprint). z: the radius. w: pad.
    vec4 ring;
    // Layer 0's texture rows: u = 0.5 + dot(.xy, d), v = 0.5 + dot(.zw, d).
    vec4 layer0;
    // Layer 1's, the same form.
    vec4 layer1;
} push;

layout(set = 0, binding = 0) uniform Shading {
    // The terrain's fog operands and colour (`TerrainEnv`).
    vec4 fog_params;
    vec4 fog_colour;
} shading;

#include "world_fog.glsl"

void main() {
    vec4 clip = push.view_proj * vec4(position - push.cam.xyz, 1.0);
    gl_Position = clip;
    v_world_xy = position.xy;
    v_colour = colour;
    v_fog = world_fog(clip.w, position.z, shading.fog_params);
}
