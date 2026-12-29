#version 450

// The game's ground footprints, the client's high tier (`crate::footprints`).
// The geometry is already world-space and on the ground, so the world transform
// is identity and the light rotated into the print's tangent frame is just
// -sun.

layout(location = 0) in vec3 position;
layout(location = 1) in vec3 normal;
layout(location = 2) in vec3 tangent;
layout(location = 3) in vec3 binormal;
layout(location = 4) in vec2 uv;
// Eden's per-agent print style: the normal map's array layer.
layout(location = 5) in float layer;
// Eden's relief scale on the normal map: 1 for the client's print.
layout(location = 6) in float strength;

layout(location = 0) out vec2 v_uv;
layout(location = 2) flat out float v_layer;
layout(location = 3) flat out float v_strength;
// The sole shade (`eden_render::footprints::SHADE`), push sun.w.
layout(location = 4) flat out float v_shade;
// The tangent-space light, packed *0.5+0.5 and saturated, as the client
// carries it in a vertex colour.
layout(location = 1) out vec3 v_ltan;

layout(push_constant) uniform Push {
    // `projection * view` with the camera at the origin.
    mat4 view_proj;
    // The eye, subtracted first (`terrain.vert`'s camera-relative rule).
    vec4 camera_pos;
    // The sun's direction of TRAVEL; its negation points at the sun. w: the
    // sole shade.
    vec4 sun_direction;
} push;

void main() {
    gl_Position = push.view_proj * vec4(position - push.camera_pos.xyz, 1.0);
    v_uv = uv;
    v_layer = layer;
    v_strength = strength;
    v_shade = push.sun_direction.w;
    vec3 to_sun = -normalize(push.sun_direction.xyz);
    v_ltan = clamp(
        vec3(dot(tangent, to_sun), dot(binormal, to_sun), dot(normal, to_sun)) * 0.5 + 0.5,
        0.0,
        1.0
    );
}
