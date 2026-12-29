#version 450
#extension GL_GOOGLE_include_directive : require

// OURS: the
// froxel fog's apply, in the analytic pass's place (after every band). Per
// pixel: the prepass depth gives the view depth along the camera's forward
// axis (a sky pixel: the far slice), its slice coordinate (`fog::volume::
// depth_slice`), and one trilinear tap of the integrated volume `(S, T)`.
// Blended `ONE, SRC_ALPHA` with `T` in alpha: `dst * T + S`; the
// destination's alpha kept. The block is `fog.frag`'s, with `eye.w` the far
// edge, `sun.w` the near and `wind.w` the slice count.

layout(set = 0, binding = 0) uniform Fog {
    mat4 inv_view_proj;
    vec4 eye;
    vec4 size;
    vec4 air;
    vec4 colour;
    vec4 sun_dir;
    vec4 sun;
    vec4 wind;
} fog;

layout(set = 0, binding = 1) uniform sampler2D depth_map;
layout(set = 0, binding = 2) uniform sampler3D volume;

layout(location = 0) out vec4 out_colour;

#include "prepass_texel.glsl"

void main() {
    float d = texelFetch(depth_map, prepass_texel(depth_map, fog.size.zw), 0).r;
    vec2 uv = (vec2(ivec2(gl_FragCoord.xy)) + 0.5) * fog.size.zw;
    float near = fog.sun.w;
    float far = fog.eye.w;
    float slices = fog.wind.w;
    // The view depth is the clip `w`, from the depth alone (the inverse's last row).
    float z = d >= 1.0 ? far : 1.0 / (fog.inv_view_proj[2][3] * d + fog.inv_view_proj[3][3]);
    float k = clamp(log(max(z, near) / near) / log(far / near) * slices, 0.0, slices);
    vec3 uvw = vec3(uv, (k - 0.5) / slices);
    vec4 v = texture(volume, uvw);
    out_colour = vec4(v.rgb, v.a);
}
