#version 450

// A TRANSLUCENT caster's transmittance
// write (`eden_render::shadow::transmit`). Drawn with no depth test into the
// cascade's transmittance tile (ZERO / SRC_COLOR: dst *= the layer) and its
// nearest-translucent-depth tile (MIN). The material's own test runs first
// (`shadow_cutout.frag`'s rule); the layer passes `mix(1, tint, alpha)`, tint
// black (absorbs) or its texel colour. The path term is OFF, so alpha is
// the texel's times the fade.

layout(location = 0) in vec2 v_uv;

layout(set = 0, binding = 0) uniform sampler2D base_texture;

// `CasterPush` (shadow.rs). cutout: x the test (`> 0.5` keeps alpha >= ref,
// `< -0.5` keeps alpha <= ref, else none), y the reference, z the fade, w 1
// for the coloured tint.
layout(push_constant) uniform CasterPush {
    mat4 mvp;
    vec4 offset;
    vec4 cutout;
} pc;

layout(location = 0) out vec4 o_transmit;
layout(location = 1) out float o_depth;

void main() {
    vec4 tex = texture(base_texture, v_uv);
    if (pc.cutout.x > 0.5 && tex.a < pc.cutout.y) {
        discard;
    }
    if (pc.cutout.x < -0.5 && tex.a > pc.cutout.y) {
        discard;
    }
    float alpha = clamp(tex.a, 0.0, 1.0) * pc.cutout.z;
    vec3 tint = pc.cutout.w > 0.5 ? tex.rgb : vec3(0.0);
    o_transmit = vec4(mix(vec3(1.0), tint, clamp(alpha, 0.0, 1.0)), 1.0);
    o_depth = gl_FragCoord.z;
}
