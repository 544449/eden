#version 450
#extension GL_GOOGLE_include_directive : require

// OURS, beyond the client and GWToolbox: what gives the light of
// `screen_light.frag`: what glows in the picture, less what the lights of the
// list give already. `a`: the sum of the three times how deep it is, which
// averages as they do.

layout(location = 0) in vec2 uv;
layout(location = 0) out vec4 colour;

// What glows, alone on black.
layout(set = 0, binding = 0) uniform sampler2D alone;
// Its depth (`glow_deep`), added up over all that glows in a texel.
layout(set = 0, binding = 1) uniform sampler2D deep;

layout(set = 0, binding = 2) uniform ScreenLight {
    vec4 right;
    vec4 down;
    vec4 ahead;
    vec4 size;
    // The lights the world is lit by already, two rows each: from the camera,
    // Z up, and how large what gives it off is; then `x`, how far it is in.
    vec4 listed[64];
} air;

layout(push_constant) uniform Push {
    // How many are `listed`.
    float count;
} push;

#include "glow_deep.glsl"

// What glows fades over this share of the picture at its edges, so that its
// light does not jump when it leaves.
const float EDGE = 0.08;

// How much of what glows along `ray` is no light of the list.
float unlisted(vec3 ray) {
    float share = 1.0;
    for (int i = 0; i < int(push.count); ++i) {
        vec4 light = air.listed[2 * i];
        float t = dot(light.xyz, ray) / dot(ray, ray);
        if (t > 0.0) {
            float beside = smoothstep(1.0, 1.5, distance(light.xyz, ray * t) / light.w);
            share = min(share, mix(1.0, beside, air.listed[2 * i + 1].x));
        }
    }
    return share;
}

void main() {
    vec3 light = textureLod(alone, uv, 0.0).rgb;
    vec2 sum = textureLod(deep, uv, 0.0).rg;
    colour = vec4(0.0);
    if (max(light.r, max(light.g, light.b)) <= 0.0 || sum.g <= 0.0) {
        return;
    }
    vec2 p = uv * 2.0 - 1.0;
    vec3 ray = air.ahead.xyz + p.x * air.right.xyz + p.y * air.down.xyz;
    vec2 leaves = smoothstep(vec2(0.0), vec2(EDGE), min(uv, 1.0 - uv));
    light *= leaves.x * leaves.y * unlisted(ray);
    // What shares a texel is taken to be at its mean depth, by brightness.
    colour = vec4(light, (light.r + light.g + light.b) * sum.r / sum.g);
}
