#version 450
#extension GL_GOOGLE_include_directive : require

// `day_stars.glsl` over a plain sky, for `crate::day_stars`' tests only.

#include "day_stars.glsl"

layout(location = 0) out vec4 colour;

layout(set = 0, binding = 0) uniform Scene {
    DayStars night;
    vec4 light;
    // How much it is night.
    vec4 phase;
    // 1 / the target's size; the picture's half width and height at distance 1.
    vec4 screen;
    // Where the picture looks.
    vec4 right;
    vec4 up;
    vec4 ahead;
} scene;
layout(set = 0, binding = 1) uniform sampler2D dome;
layout(set = 0, binding = 2) uniform sampler2D curtains;

void main() {
    vec2 plane = (gl_FragCoord.xy * scene.screen.xy * vec2(2.0, -2.0) + vec2(-1.0, 1.0))
        * scene.screen.zw;
    vec3 ray = normalize(scene.ahead.xyz + plane.x * scene.right.xyz + plane.y * scene.up.xyz);
    float d = 1.0 - clamp(dot(ray, scene.light.xyz), 0.0, 1.0);
    float disc = 1.0 - smoothstep(0.000105, 0.000135, d);
    vec3 sky = vec3(0.02, 0.03, 0.06) + day_moon_glow(scene.night, d);
    sky += disc * day_moon_face(scene.night, ray, scene.light.xyz, d) * 0.7;
    sky = day_stars(scene.night, dome, sky, ray, scene.light, scene.phase.x, disc);
    sky = day_aurora(scene.night, curtains, sky, ray, scene.light, disc);
    colour = vec4(clamp(sky, 0.0, 1.0), 1.0);
}
