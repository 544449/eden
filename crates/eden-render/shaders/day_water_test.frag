#version 450
#extension GL_GOOGLE_include_directive : require

// `day_water.glsl` on a flat plane of water, for `crate::day_water`'s tests
// only.

// `water.frag`'s.
vec2 signed_v8u8(vec2 unorm) {
    vec2 byte_value = unorm * 255.0;
    return clamp((byte_value - 128.0) / 127.0, vec2(-1.0), vec2(1.0));
}

#include "day_water.glsl"

layout(location = 0) out vec4 colour;

layout(set = 0, binding = 0) uniform Scene {
    DayWater water;
    // `water.frag`'s two tints.
    vec4 pattern;
    vec4 absorption;
    // The haze's colour; how clear it is.
    vec4 haze;
    // The ripples' scale and the pattern's, the bump's, the ramp's.
    vec4 scales;
    // 1 / the target's size; the picture's half width and height at distance 1.
    vec4 screen;
    // The eye over the water; the camera, all with Z down.
    vec4 eye;
    vec4 right;
    vec4 up;
    vec4 ahead;
} scene;
layout(set = 0, binding = 1) uniform sampler2D perturb_map;
layout(set = 0, binding = 2) uniform sampler2D reflection_map;
layout(set = 0, binding = 3) uniform sampler2D fresnel_ramp;
layout(set = 0, binding = 4) uniform sampler2D pattern_map;
layout(set = 0, binding = 5) uniform sampler2D clouds;

void main() {
    vec2 across = gl_FragCoord.xy * scene.screen.xy;
    vec2 plane = (across * vec2(2.0, -2.0) + vec2(-1.0, 1.0)) * scene.screen.zw;
    vec3 ray = scene.ahead.xyz + plane.x * scene.right.xyz + plane.y * scene.up.xyz;
    // `ray` is 1 long along the view, so this is the depth.
    float depth = -scene.eye.z / ray.z;
    vec3 from_eye = ray * depth;
    vec3 world = scene.eye.xyz + from_eye;

    vec2 ripple_uv = world.xy * scene.scales.x;
    vec2 pattern_uv = world.xy * scene.scales.y;
    vec2 own = signed_v8u8(texture(perturb_map, ripple_uv).rg);
    DayWaterSurface s =
        day_water_surface(scene.water, perturb_map, ripple_uv, own, world, depth);

    vec4 texel = texture(pattern_map, pattern_uv);
    vec4 body = texel * scene.pattern;
    vec2 lookup = vec2(across.x, 1.0 - across.y) + s.mirror_slope * scene.scales.z;
    vec3 mirror = texture(reflection_map, lookup).rgb * scene.absorption.rgb;
    float ramp = normalize(from_eye).z * scene.scales.w;
    float cover = texture(fresnel_ramp, vec2(ramp)).a * scene.absorption.a;
    vec3 c = mix(mirror * cover, body.rgb, body.a);
    float alpha = 1.0 - (1.0 - body.a) * (1.0 - cover) * scene.haze.a;

    c = day_water(scene.water, s, pattern_map, clouds, pattern_uv, vec4(c, alpha), mirror.g,
                  cover, texel.a, body.a, from_eye);
    colour = vec4(mix(scene.haze.rgb, c, scene.haze.a), alpha);
}
