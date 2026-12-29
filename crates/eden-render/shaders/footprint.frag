#version 450

// The game's ground footprints, the high tier's pixel stage. With the normal
// texel `n` and the tangent-space light `l` both expanded from [0, 1] to
// [-1, 1]:
//     lit = dot(n, l) - l.z + 0.5
// with no renormalisation. Centred on 0.5, MODULATE2X's neutral
// (`DESTCOLOR/SRCCOLOR`): a flat normal gives exactly 0 before the + 0.5, so
// the quad outside the print leaves the ground alone; the print darkens where
// N.L drops and lifts its lit rim.

layout(location = 0) in vec2 v_uv;
layout(location = 1) in vec3 v_ltan;
layout(location = 2) flat in float v_layer;
layout(location = 3) flat in float v_strength;
layout(location = 4) flat in float v_shade;

layout(location = 0) out vec4 out_colour;

// The prints' NORMAL MAPS, one layer per style (layer 0 the client's
// `.dat 191423`).
layout(set = 0, binding = 0) uniform sampler2DArray normal_maps;

// The darkest a generated print draws (MODULATE2X: dst x 0.6). Eden choice.
const float GENERATED_FLOOR = 0.3;

void main() {
    vec4 texel = texture(normal_maps, vec3(v_uv, v_layer));
    vec3 n = texel.rgb * 2.0 - 1.0;
    // Eden's relief: the tilt scaled, the flat response untouched (1 = the
    // client's own print).
    n.xy *= v_strength;
    vec3 l = v_ltan * 2.0 - 1.0;
    // No renormalisation: the client's does none.
    float d = dot(n, l) - l.z;
    // Eden's sole shade on a generated print (its cavity in alpha, the
    // depth's slope plus a little of the depth: `footprint_style`), never on
    // the client's layer 0.
    float shade = v_layer > 0.5 ? clamp(1.0 - v_shade * texel.a * v_strength, 0.0, 1.0) : 1.0;
    float lit = (d + 0.5) * shade;
    // Eden's floor on a generated print: its
    // relief (up to 2x the tilt, unrenormalised) and sole shade drove whole
    // quads to 0, i.e. black under MODULATE2X. At most dst x 0.6; the
    // client's layer 0 is untouched.
    if (v_layer > 0.5) {
        lit = max(lit, GENERATED_FLOOR);
    }
    out_colour = vec4(vec3(lit), 1.0);
}
