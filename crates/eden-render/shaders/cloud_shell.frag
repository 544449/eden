#version 450
#ifdef GAME_DAY
#extension GL_GOOGLE_include_directive : require
#endif

// The cloud shell, fragment stage. For one sky the client's cloud material
// computes
//
//     colour.rgb = mix(haze colour, cloud, fog) * cloud.a
//     colour.a   = cloud.a
//
// Premultiplied, over the atmosphere with `ONE / INV_SRC_ALPHA`: the
// material's op 11 (the sky's cloud material,
// `eden_assets::material::blend` row 11).

layout(location = 0) in vec2 v_uv;
layout(location = 1) in float v_fog;
#ifdef GAME_DAY
layout(location = 2) in vec3 v_from_eye;
#include "sky_tint.glsl"
#endif

layout(location = 0) out vec4 colour;

layout(set = 0, binding = 0) uniform sampler2D cloud;
// The second sky's layer 2 (transparent black with one sky).
layout(set = 0, binding = 1) uniform sampler2D cloud_b;

// `blend.x` = the first sky's blend weight (1 with one sky).
layout(push_constant) uniform Push {
    mat4 view_proj;
    vec4 sky;
    vec4 haze_color;
    vec4 blend;
} push;

void main() {
    // Two skies blended by the first one's weight `w`: each layer
    // premultiplied by its alpha, c = mix(b, a, w), then
    // colour = mix(haze * c.a, c.rgb, fog) with alpha c.a, the fog clamped to
    // [0, 1]; at w = 1 the one-sky formula above.
    float w = push.blend.x;
    vec4 t = texture(cloud, v_uv);
    vec4 tb = texture(cloud_b, v_uv);
#ifdef GAME_DAY
    // A hidden layer is as one with no texture.
    t *= day.keep.y;
    tb *= day.keep.z;
#endif
    vec4 c = mix(vec4(tb.rgb * tb.a, tb.a), vec4(t.rgb * t.a, t.a), w);
#ifdef GAME_DAY
    vec3 tint = day_tint(v_from_eye);
    colour = vec4(mix(day_haze(push.haze_color.rgb, tint) * c.a, day_tinted(c.rgb, tint), v_fog), c.a);
#else
    colour = vec4(mix(push.haze_color.rgb * c.a, c.rgb, v_fog), c.a);
#endif
}
