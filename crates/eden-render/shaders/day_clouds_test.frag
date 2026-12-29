#version 450
#extension GL_GOOGLE_include_directive : require

// `day_clouds.glsl` over a plain sky, for `crate::day_clouds`' tests only.

#define GAME_PAINTED
#include "day_clouds.glsl"

layout(location = 0) out vec4 colour;

layout(set = 0, binding = 0) uniform Scene {
    DayClouds clouds;
    vec4 light;
    vec4 phase;
    // 1 / the target's size; the picture's half width and height at distance 1.
    vec4 screen;
    // `day_clouds`' pixel.
    vec4 pixel;
} scene;
layout(set = 0, binding = 1) uniform sampler2D sheet;
layout(set = 0, binding = 2) uniform sampler2D variants;

void main() {
    vec2 plane = (gl_FragCoord.xy * scene.screen.xy * vec2(2.0, -2.0) + vec2(-1.0, 1.0))
        * scene.screen.zw;
    // Looking north, 37 degrees up.
    vec3 ray = normalize(vec3(plane.x, 0.8 - 0.6 * plane.y, 0.6 + 0.8 * plane.y));
    vec3 horizon = vec3(0.7, 0.6, 0.5);
    vec3 sky = mix(horizon, vec3(0.1, 0.2, 0.4), clamp(ray.z, 0.0, 1.0));
    vec4 clouds = day_clouds(scene.clouds, sheet, variants, ray, horizon, scene.light,
        scene.phase, scene.pixel.x);
    sky = sky * (1.0 - clouds.a) + clouds.rgb;
    colour = vec4(clamp(sky, 0.0, 1.0), 1.0);
}
