#version 450

// The sun sprite, fragment stage: one texture, one modulate, one alpha test.
//
// The client has no program for it, so the sprite is fixed-function: `texture *
// diffuse`, then the blend and the alpha test the material's flags word
// selects.
//
// THE ALPHA TEST IS THE ONLY THING IN THIS FILE THAT IS NOT OBVIOUS. The
// material's values, mapped to blend state (the mapping is assumed):
//
//     sun sprite | op 7 | flags 0x1c0 | SRC_ALPHA / INV_SRC_ALPHA
//                                     | alpha test GREATEREQUAL, ref 0x01
//                                     | cull NONE
//
// `GREATEREQUAL` against ref `0x01` is a test on the **8-bit** alpha, after
// filtering, so it discards exactly the texels whose alpha quantises to zero.
// `round(a * 255) < 1` is that predicate written out; a bare `a <= 0.0` would
// keep a sub-quantum band the client discards, and `a * 255 < 1` would discard
// half a quantum the client keeps. Neither difference is visible, which is why
// the exact form is written down instead of chosen.
//
// The blend is NOT premultiplied -- that is the cloud shell's `ONE /
// INV_SRC_ALPHA`, a different row of the same table. So the colour goes out
// straight and `SunPass` sets `SRC_ALPHA / INV_SRC_ALPHA` on the attachment.

layout(location = 0) in vec2 v_uv;
layout(location = 1) in vec4 v_diffuse;

layout(location = 0) out vec4 colour;

layout(set = 0, binding = 0) uniform sampler2D sun;

// The SAME block the vertex stage declares, field for field. Nothing here
// reads it; see `sun.vert` for why it is declared anyway.
layout(push_constant) uniform Push {
    mat4 view_proj;
    vec4 sky;
    vec4 haze_color;
} push;

void main() {
    vec4 c = texture(sun, v_uv) * v_diffuse;
    if (round(c.a * 255.0) < 1.0) {
        discard;
    }
    colour = c;
}
