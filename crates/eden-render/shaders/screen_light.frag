#version 450
#extension GL_GOOGLE_include_directive : require

// OURS, beyond the client and GWToolbox: the light that what glows in the
// picture throws on the surfaces around it (`crate::glow::light`), before it
// meets their own colour. `a`: how deep the surface lies, for the finish,
// which smooths the pattern below.

layout(location = 0) in vec2 uv;
layout(location = 0) out vec4 colour;

// `screen_light_from.frag`'s, each level smoothed from the one before
// (`screen_light_level.frag`).
layout(set = 0, binding = 0) uniform sampler2D from;

layout(set = 0, binding = 2) uniform ScreenLight {
    vec4 right;
    vec4 down;
    vec4 ahead;
    // The prepass's pixels, then this picture's texels.
    vec4 size;
} air;

layout(push_constant) uniform Push {
    // How far the light reaches, and how bright it is.
    float reach;
    float gain;
} push;

#include "day_view.glsl"
#include "glow_deep.glsl"

const float PI = 3.14159265358979;
const int WAYS = 8;
const int STEPS = 6;
// The farthest tap, as a share of the picture's height: as far at any render
// scale.
const float FARTHEST = 0.36;
// How far around a surface the light goes, as that of a fire in the open.
const float WRAP = 0.4;
// What glows is no point: nearer than this its light grows no more.
const float EVEN = 125.0;

vec3 seen(ivec2 texel) {
    texel = clamp(texel, ivec2(0), ivec2(air.size.xy) - 1);
    return place_of((vec2(texel) + 0.5) / air.size.xy, deep_of(depth_at(texel)));
}

// The surface's side toward the eye, along each axis from the nearer
// neighbour: an outline does not tilt it.
vec3 normal_at(ivec2 texel, vec3 place) {
    vec3 w = place - seen(texel - ivec2(1, 0));
    vec3 e = seen(texel + ivec2(1, 0)) - place;
    vec3 n = place - seen(texel - ivec2(0, 1));
    vec3 s = seen(texel + ivec2(0, 1)) - place;
    bvec2 first = lessThan(texel, ivec2(1));
    bvec2 last = greaterThan(texel, ivec2(air.size.xy) - 2);
    vec3 across = first.x || (!last.x && dot(e, e) < dot(w, w)) ? e : w;
    vec3 along = first.y || (!last.y && dot(s, s) < dot(n, n)) ? s : n;
    vec3 normal = cross(across, along);
    normal /= max(length(normal), 1e-6);
    return dot(normal, place) > 0.0 ? -normal : normal;
}

void main() {
    ivec2 texel = min(ivec2(uv * air.size.xy), ivec2(air.size.xy) - 1);
    float depth = depth_at(texel);
    float deep = deep_of(depth);
    colour = vec4(0.0, 0.0, 0.0, deep);
    if (depth >= 1.0) {
        return;
    }
    // One texel's width a unit away.
    float texel_size = 2.0 * length(air.right.xyz) / air.size.z;
    float reach = push.reach;
    float radius = min(reach / max(deep * texel_size, 1e-4), FARTHEST * air.size.w);
    if (radius < 1.0) {
        return;
    }
    vec3 place = place_of((vec2(texel) + 0.5) / air.size.xy, deep);
    vec3 normal = normal_at(texel, place);

    // A fixed pattern of 4 by 4 texels, so that nothing crawls.
    ivec2 cell = ivec2(gl_FragCoord.xy) & 3;
    float at = float(cell.x + 4 * cell.y);
    float turn = fract(0.5 + at * 0.7548776662);
    float shift = fract(0.5 + at * 0.5698402910);
    vec3 sum = vec3(0.0);
    for (int way = 0; way < WAYS; ++way) {
        float angle = (float(way) + turn) * 2.0 * PI / float(WAYS);
        vec2 toward = vec2(cos(angle), sin(angle));
        for (int i = 0; i < STEPS; ++i) {
            // Closer together near the middle, where light is strongest.
            float t = (float(i) + shift) / float(STEPS);
            float away = radius * t * t;
            vec2 tap = uv + toward * away / air.size.zw;
            vec2 inside = min(tap, 1.0 - tap);
            if (min(inside.x, inside.y) <= 0.0) {
                continue;
            }
            // The texels this tap stands for, all of them: a small flame does
            // not fall between two taps.
            float texels = away * 2.0 * radius * t / float(STEPS) * 2.0 * PI / float(WAYS);
            float level = 0.5 * log2(max(texels, 1.0));
            vec4 light = textureLod(from, tap, level);
            if (max(light.r, max(light.g, light.b)) < 1e-4) {
                continue;
            }
            float there = GLOW_DEEP * light.a / (light.r + light.g + light.b);
            vec3 to = place_of(tap, there) - place;
            float far = dot(to, to);
            float edge = max(0.0, 1.0 - far / (reach * reach));
            float rim = 1.0 - t * t * t * t;
            float faces = clamp((dot(normal, to) / sqrt(max(far, 1e-4)) + WRAP) / (1.0 + WRAP),
                0.0, 1.0);
            float side = texel_size * there;
            float area = texels * side * side;
            float spread = far + EVEN * EVEN;
            sum += light.rgb * (faces * edge * edge * rim * area / spread);
        }
    }
    sum *= push.gain / PI;
    // A large thing that glows is one bright light, not many.
    colour.rgb = sum / (1.0 + max(sum.r, max(sum.g, sum.b)));
}
