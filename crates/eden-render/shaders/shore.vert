#version 450
#extension GL_GOOGLE_include_directive : require

// The game's shore foam ribbon, vertex stage.
//
// The ribbon RIDES THE WATER: the client translates every chunk by
// (0, 0, min(seaLevel, 0)) each frame, so the offset travels in the push
// block (`cam.w`), never in the buffer.
// Camera-relative before the matrix, as `water.vert` note 2.

layout(location = 0) in vec3 position;
// D3DCOLOR read as B8G8R8A8_UNORM, so `.rgb` is R, G, B.
layout(location = 1) in vec4 colour;
layout(location = 2) in vec2 uv;

layout(location = 0) out vec4 v_colour;
layout(location = 1) out vec2 v_uv;
layout(location = 2) out float v_fog;
// Game world position after the ride: the sun-shadow lookup's input.
layout(location = 3) out vec3 v_world;

// The same block the fragment stage declares, field for field.
layout(push_constant) uniform Push {
    mat4 view_proj;
    // xyz: the eye. w: min(sea level, 0), the ride.
    vec4 cam;
    // x: seconds. y: period in seconds, 0 = still. zw: pad.
    vec4 anim;
} push;

layout(set = 0, binding = 0) uniform Shading {
    // rgb: the foam colour (the shore lighting set). w: pad.
    vec4 tint;
    // The water's haze operands (`world_fog.glsl`: depth MAD, height haze).
    vec4 fog_params;
    vec4 fog_colour;
    // rgb: the tint's ambient share. w: the foam shadow strength (OURS).
    vec4 ambient;
} shading;

#include "world_fog.glsl"

void main() {
    vec3 world = position + vec3(0.0, 0.0, push.cam.w);
    vec4 clip = push.view_proj * vec4(world - push.cam.xyz, 1.0);
    gl_Position = clip;
    v_colour = colour;
    v_uv = uv;
    v_world = world;
    // Unclamped, as `water.vert`: clamping a varying is a different function.
    // The water's factor, height haze included, so the foam fades with it.
    v_fog = world_fog(clip.w, world.z, shading.fog_params);
}
