#version 450
#extension GL_GOOGLE_include_directive : require

// OURS: takes the grain out of `light_shadow.frag`'s picture, whose pattern
// repeats every 4 texels: the mean of 4x4 of them, of those that lie on the
// same surface. With `push.widen` the picture's nearest four, of the pixel's
// own depth (`half_size.glsl`), into the prepass's size: the contact mask's
// `.w`. The means are of what is
// missing, so where nothing is, all is left to the last bit.

layout(set = 0, binding = 0) uniform Fires {
    mat4 view_proj;
    mat4 inv_view_proj;
    vec4 eye;
    vec4 size; // xy the prepass extent
    vec4 march;
} fires;

layout(set = 0, binding = 1) uniform sampler2D left_map;
layout(set = 0, binding = 2) uniform sampler2D normal_map;
layout(set = 0, binding = 3) uniform sampler2D depth_map;

#include "half_size.glsl"

layout(push_constant) uniform Smooth {
    int widen;
} push;

layout(location = 0) out vec4 out_left;

float view_depth(float d) {
    return 1.0 / (fires.inv_view_proj[2][3] * d + fires.inv_view_proj[3][3]);
}

ivec2 last() {
    return (ivec2(fires.size.xy) + 1) / 2 - 1;
}

void smoothed() {
    ivec2 ip = ivec2(gl_FragCoord.xy);
    vec2 c = texelFetch(left_map, ip, 0).xy;
    vec3 n = texelFetch(normal_map, min(ip * 2, ivec2(fires.size.xy) - 1), 0).xyz * 2.0 - 1.0;
    float sum = 0.0;
    float weights = 0.0;
    for (int k = 0; k < 16; ++k) {
        ivec2 at = clamp(ip + ivec2(k & 3, k >> 2) - 2, ivec2(0), last());
        vec2 tap = texelFetch(left_map, at, 0).xy;
        vec3 other = texelFetch(normal_map, min(at * 2, ivec2(fires.size.xy) - 1), 0).xyz * 2.0 - 1.0;
        // A step on a surface seen flat is deeper than on one seen straight.
        if (tap.y > 0.0 && abs(tap.y - c.y) <= 0.02 * c.y && dot(n, other) > 0.6) {
            sum += 1.0 - tap.x;
            weights += 1.0;
        }
    }
    out_left = vec4(weights > 0.0 ? 1.0 - sum / weights : c.x, c.y, 0.0, 0.0);
}

void widened() {
    float d = texelFetch(depth_map, ivec2(gl_FragCoord.xy), 0).r;
    if (d >= 1.0) {
        out_left = vec4(1.0);
        return;
    }
    float deep = view_depth(d);
    // Texel k of the half picture is the prepass's texel 2k.
    ivec2 base = ivec2(gl_FragCoord.xy) / 2;
    vec2 part = vec2(ivec2(gl_FragCoord.xy) & 1) * 0.5;
    float sum = 0.0;
    float weights = 0.0;
    for (int k = 0; k < 4; ++k) {
        ivec2 o = ivec2(k & 1, k >> 1);
        vec2 tap = texelFetch(left_map, min(base + o, last()), 0).xy;
        vec2 near = mix(1.0 - part, part, vec2(o));
        float weight = half_size_fits(tap, deep) ? near.x * near.y : 0.0;
        sum += (1.0 - tap.x) * weight;
        weights += weight;
    }
    out_left = vec4(weights > 0.0 ? 1.0 - sum / weights
                                  : half_size_closest(left_map, base, last(), deep));
}

void main() {
    if (push.widen == 0) {
        smoothed();
    } else {
        widened();
    }
}
