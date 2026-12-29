#version 450
#extension GL_GOOGLE_include_directive : require

// OURS (the client has no
// weather): the air's fog, one full-screen pass after the opaque bands and
// the sky bracket, before the translucent bands. Per pixel: the camera depth
// prepass (`shadow::contact`) rebuilds the point, and the
// fog between the eye and it is integrated analytically: an exponential
// height fog over the condition's ground base, its density varied by a
// wind-scrolled 3-D noise, its colour the condition's over the zone haze,
// lit by the zone's key light dimmed. Blended over the scene by its own
// alpha (1 - transmittance). `eden_render::fog` carries the numbers.
//
// Sky pixels (no prepass surface) take a ray of `eye.w` world units, so the
// horizon thickens and the zenith, out of the height fog, stays clear.

layout(set = 0, binding = 0) uniform Fog {
    mat4 inv_view_proj; // clip -> camera-relative world (the eye at 0)
    vec4 eye;           // xyz the eye, world; w the sky's ray length
    vec4 size;          // xy the frame's extent, zw its reciprocal
    vec4 air;           // x extinction at the base (1/unit), y 1/falloff, z base z, w noise amount
    vec4 colour;        // rgb the fog's colour, w how much of the key light reaches it
    vec4 sun_dir;       // xyz toward the sun (unit), w the clock (seconds)
    vec4 sun;           // rgb the key light's colour
    vec4 wind;          // xy the noise's drift (world units / s), z 1 / the noise's scale
} fog;

layout(set = 0, binding = 1) uniform sampler2D depth_map;

layout(location = 0) out vec4 out_colour;

#include "air_fog.glsl"
#include "prepass_texel.glsl"

// The fog's opacity over `len` units of the ray `dir` from the eye
// (`air_fog.glsl`, shared with the world's vertex stages).
float fog_opacity(vec3 dir, float len) {
    return air_opacity(fog.eye.xyz, dir, len, fog.air, fog.wind, fog.sun_dir.w);
}

void main() {
    float d = texelFetch(depth_map, prepass_texel(depth_map, fog.size.zw), 0).r;
    vec2 uv = (vec2(ivec2(gl_FragCoord.xy)) + 0.5) * fog.size.zw;
    vec2 ndc = uv * 2.0 - 1.0;
    vec4 w = fog.inv_view_proj * vec4(ndc, min(d, 0.9999999), 1.0);
    vec3 rel = w.xyz / w.w;
    float len = length(rel);
    vec3 dir = len > 1e-4 ? rel / len : vec3(0.0, 0.0, 1.0);
    if (d >= 1.0) {
        len = fog.eye.w;
    }
    float a = fog_opacity(dir, len);
    // In-scatter: the fog's colour under the dimmed key light, and a forward
    // glow toward the sun.
    float toward = max(dot(dir, fog.sun_dir.xyz), 0.0);
    vec3 lit = fog.colour.rgb * (0.7 + 0.3 * fog.colour.w)
        + fog.sun.rgb * fog.colour.w * 0.35 * pow(toward, 8.0);
    out_colour = vec4(lit, a);
}
