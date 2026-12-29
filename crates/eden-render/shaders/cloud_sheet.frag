#version 450
#ifdef GAME_DAY
#extension GL_GOOGLE_include_directive : require
#endif

// The overhead cloud sheet, fragment stage.
//
// The client's clouds: one layer, SRC_ALPHA / INV_SRC_ALPHA, alpha test >= 1 of
// 255.
// - three-stage form (the cloud has a terrain cut): stage 0 modulates the
//   cloud texture by the vertex colour, stage 1 modulates the cut in (colour
//   and alpha; the cut is white, so only its alpha counts), stage 2 passes on.
// - two-stage form (no cut): stage 0 as above, stage 1 passes on.

layout(location = 0) in vec2 v_uv;
layout(location = 1) in float v_alpha;
layout(location = 2) in vec2 v_cut_uv;
#ifdef GAME_DAY
layout(location = 3) in vec3 v_from_eye;
#include "sky_tint.glsl"
#endif

layout(location = 0) out vec4 colour;

layout(set = 0, binding = 0) uniform sampler2D sheet;
// The terrain cut: stage 1 of the three-stage form.
layout(set = 0, binding = 1) uniform sampler2D cut;

// `cloud_sheet.vert`'s block, field for field.
layout(push_constant) uniform Push {
    mat4 view_proj;
    vec4 sheet;
    vec4 pos;
    vec4 cut;
} push;

void main() {
    vec4 t = texture(sheet, v_uv);
    float a = t.a * v_alpha;
    if (push.pos.y > 0.5) {
        a *= texture(cut, v_cut_uv).a;
    }
    if (round(a * 255.0) < 1.0) {
        discard;
    }
#ifdef GAME_DAY
    t.rgb = day_tinted(t.rgb, day_tint(v_from_eye));
#endif
    colour = vec4(t.rgb, a);
}
