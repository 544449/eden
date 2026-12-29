#version 450
#extension GL_GOOGLE_include_directive : require

// The game's health bar and "V" arrow, fragment stage: each model is two
// layers of ONE texture,
// each layer its own pass:
//
// * pass 0: tex(uv0) with rgb times the submodel colour (layer 0 texFlags
//   0x18a, MODULATE; no alpha-arg bit, so the alpha is the texture's);
// * pass 1: tex(uv1) (texFlags 0x180, LOAD) drawn over it;
// * blend row 7, alpha test GEQUAL 0x01 per pass. Folded into one
//   straight-alpha output that SRC_ALPHA / ONE_MINUS_SRC_ALPHA composites to
//   exactly pass 1 over (pass 0 over dst), as `select_ring.frag` does.
// * Fogged as the terrain (row 7 takes the map haze); fogging the fold equals
//   fogging each pass (affine).

layout(location = 0) in vec2 v_uv0;
layout(location = 1) in vec2 v_uv1;
layout(location = 2) in float v_fog;

layout(location = 0) out vec4 out_colour;

layout(push_constant) uniform Push {
    mat4 view_proj;
    vec4 cam;
    vec4 colour;
} push;

layout(set = 0, binding = 0) uniform Shading {
    vec4 fog_params;
    vec4 fog_colour;
} shading;

layout(set = 0, binding = 1) uniform sampler2D marker_image;

// Blend row 7's alpha test: GEQUAL 0x01.
const float ALPHA_REF = 1.0 / 255.0;

#include "haze_colour.glsl"

void main() {
    // Both samples before any discard: no implicit-derivative sample sits in
    // non-uniform control flow.
    vec4 c0 = texture(marker_image, v_uv0);
    vec4 c1 = texture(marker_image, v_uv1);
    c0.rgb *= push.colour.rgb;
    c0.a = c0.a >= ALPHA_REF ? c0.a : 0.0;
    c1.a = c1.a >= ALPHA_REF ? c1.a : 0.0;
    float a = c0.a + c1.a - c0.a * c1.a;
    if (a <= 0.0) {
        discard;
    }
    vec3 rgb = (c1.rgb * c1.a + c0.rgb * c0.a * (1.0 - c1.a)) / a;
    rgb = mix(haze_here(shading.fog_colour, shading.fog_params), rgb, clamp(v_fog, 0.0, 1.0));
    out_colour = vec4(rgb, a);
}
