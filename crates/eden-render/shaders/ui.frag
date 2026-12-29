#version 450

// One shader for every `ui::UiBlend`; `mode` carries what differs in the
// fragment stage, the pipeline's blend state carries the rest.
//
// egui (`Premultiplied`, mode 0): the vertex colour and the texel are both
// premultiplied, so the product is too and the pipeline blends ONE /
// ONE_MINUS_SRC_ALPHA. Game keys: texels and colours are STRAIGHT, and
// only op 7 and op 4 premultiply here, standing in for the client's SRCALPHA
// source factor. No colour-space conversion happens: the render target is a
// non-sRGB UNORM format. See `ui::UiPass` module docs.
//
// `mode` bits, matching `ui.rs`'s `MODE_*`:
//   0..1  alpha test on round(a * 255): 0 none, 1 >= 1, 2 >= 0x80, 3 <= 0x7f
//   2     premultiply rgb by a

layout(location = 0) in vec2 v_tex_coord;
layout(location = 1) in vec4 v_color;

layout(location = 0) out vec4 f_color;

layout(set = 0, binding = 0) uniform sampler2D font_tex;

layout(push_constant) uniform PushConstants {
    vec2 framebuffer_size;
    uint mode;
} pc;

void main() {
    vec4 colour = v_color * texture(font_tex, v_tex_coord);

    uint test = pc.mode & 3u;
    if (test != 0u) {
        float a8 = floor(colour.a * 255.0 + 0.5);
        if ((test == 1u && a8 < 1.0) || (test == 2u && a8 < 128.0) || (test == 3u && a8 > 127.0)) {
            discard;
        }
    }
    if ((pc.mode & 4u) != 0u) {
        colour.rgb *= colour.a;
    }
    f_color = colour;
}
