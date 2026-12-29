#version 450
#extension GL_GOOGLE_include_directive : require

// The game's selection ring, fragment stage, with the world position taken
// from the geometry:
//
// * Per layer: texture op 7, material flags 0x40, sort band 4, cull none.
// * uv per layer from world XY: u = 0.5 + dot(L.xy, d), v = 0.5 + dot(L.zw, d),
//   d = world xy - ring centre (the overlay's layer transform).
// * TWO PASSES, not two stages: each layer
//   is rgb = tex.rgb * colour.rgb, a = tex.a * colour.a, alpha test GEQUAL
//   0x01, blend row 7, layer 1 over layer 0. Folded into one straight-alpha
//   output that SRC_ALPHA / ONE_MINUS_SRC_ALPHA composites to exactly
//   L1 over (L0 over dst), as `shore.frag` does.
// * Fogged as the terrain; fogging the fold equals fogging each pass (affine).

layout(location = 0) in vec2 v_world_xy;
layout(location = 1) in vec4 v_colour;
layout(location = 2) in float v_fog;

layout(location = 0) out vec4 out_colour;

layout(push_constant) uniform Push {
    mat4 view_proj;
    vec4 cam;
    vec4 ring;
    vec4 layer0;
    vec4 layer1;
} push;

layout(set = 0, binding = 0) uniform Shading {
    vec4 fog_params;
    vec4 fog_colour;
} shading;

layout(set = 0, binding = 1) uniform sampler2D ring_image;

// Blend row 7's alpha test: GEQUAL 0x01.
const float ALPHA_REF = 1.0 / 255.0;
// More than one layer: the second pass exists.
const float SECOND_LAYER = 1.5;
// The image's centre in uv.
const float UV_CENTRE = 0.5;

#include "haze_colour.glsl"

void main() {
    vec2 d = v_world_xy - push.ring.xy;
    // Both layers sampled before any discard, so no implicit-derivative
    // sample sits in non-uniform control flow.
    vec2 uv0 = UV_CENTRE + vec2(dot(push.layer0.xy, d), dot(push.layer0.zw, d));
    vec2 uv1 = UV_CENTRE + vec2(dot(push.layer1.xy, d), dot(push.layer1.zw, d));
    vec4 t0 = texture(ring_image, uv0);
    vec4 t1 = texture(ring_image, uv1);

    vec4 c0 = t0 * v_colour;
    vec4 c1 = t1 * v_colour;
    c0.a = c0.a >= ALPHA_REF ? c0.a : 0.0;
    c1.a = (push.cam.w > SECOND_LAYER && c1.a >= ALPHA_REF) ? c1.a : 0.0;
    float a = c0.a + c1.a - c0.a * c1.a;
    // Outside the footprint circle, or both passes alpha-tested away.
    if (dot(d, d) > push.ring.z * push.ring.z || a <= 0.0) {
        discard;
    }
    vec3 rgb = (c1.rgb * c1.a + c0.rgb * c0.a * (1.0 - c1.a)) / a;
    rgb = mix(haze_here(shading.fog_colour, shading.fog_params), rgb, clamp(v_fog, 0.0, 1.0));
    out_colour = vec4(rgb, a);
}
