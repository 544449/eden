#version 450
#extension GL_GOOGLE_include_directive : require

// The game's health bar and "V" arrow over a living agent, vertex stage
// (the client's character bar). The vertices arrive in
// WORLD space: the CPU applied the bar render's camera-yawed basis;
// camera-relative before the matrix as `select_ring.vert`.

layout(location = 0) in vec3 position;
// Layer 0's texture coordinate (the fill, the arrow's solid half).
layout(location = 1) in vec2 uv0;
// Layer 1's (the frame, the arrow's rim).
layout(location = 2) in vec2 uv1;

layout(location = 0) out vec2 v_uv0;
layout(location = 1) out vec2 v_uv1;
layout(location = 2) out float v_fog;

// The same block the fragment stage declares, field for field. 96 bytes.
layout(push_constant) uniform Push {
    mat4 view_proj;
    // xyz: the eye in game world space. w: pad.
    vec4 cam;
    // The submodel colour (the model's set colour): rgb modulates pass 0; its
    // alpha does not enter.
    vec4 colour;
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
    v_uv0 = uv0;
    v_uv1 = uv1;
    v_fog = world_fog(clip.w, position.z, shading.fog_params);
}
