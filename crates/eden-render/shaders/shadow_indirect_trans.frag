#version 450
#extension GL_EXT_nonuniform_qualifier : require

// `shadow_trans.frag` for the INDIRECT posed casters (`shadow::indirect`'s
// translucent runs, drawn in `shadow::transmit`'s pass):
// the same test and transmittance write, the cut and texture read from the
// draw's record. The textures are this frame's cut-outs, each with its own
// sampler.

layout(location = 0) in vec2 v_uv;
layout(location = 1) flat in uint v_draw;

// `CasterData` (shadow/indirect.rs). cutout: x the test (`> 0.5` keeps
// alpha >= ref, `< -0.5` keeps alpha <= ref, else none), y the reference, z
// the fade, w 1 for the coloured tint.
struct CasterData {
    mat4 mvp;
    vec4 offset;
    vec4 cutout;
    uvec4 tex;
    vec4 rot;
};
layout(std430, set = 0, binding = 0) readonly buffer Casters {
    CasterData d[];
} casters;

// The variable-count array: the highest binding.
layout(set = 0, binding = 1) uniform sampler2D cutouts[];

layout(location = 0) out vec4 o_transmit;
layout(location = 1) out float o_depth;

void main() {
    vec4 cutout = casters.d[v_draw].cutout;
    uint index = casters.d[v_draw].tex.x;
    vec4 tex = texture(cutouts[nonuniformEXT(index)], v_uv);
    if (cutout.x > 0.5 && tex.a < cutout.y) {
        discard;
    }
    if (cutout.x < -0.5 && tex.a > cutout.y) {
        discard;
    }
    float alpha = clamp(tex.a, 0.0, 1.0) * cutout.z;
    vec3 tint = cutout.w > 0.5 ? tex.rgb : vec3(0.0);
    o_transmit = vec4(mix(vec3(1.0), tint, clamp(alpha, 0.0, 1.0)), 1.0);
    o_depth = gl_FragCoord.z;
}
