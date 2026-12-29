#version 450
#extension GL_EXT_nonuniform_qualifier : require

// `shadow_cutout.frag` for the INDIRECT caster path (`shadow::indirect`): the
// same alpha test, its rule and texture read from the draw's record. The
// textures are this frame's cut-outs, each with its own sampler.

layout(location = 0) in vec2 v_uv;
layout(location = 1) flat in uint v_draw;

struct CasterData {
    mat4 mvp;
    vec4 offset;
    vec4 cutout;
    uvec4 tex;
    // The prepass's normal rotation (`shadow_indirect_nrm.vert`).
    vec4 rot;
};
layout(std430, set = 0, binding = 0) readonly buffer Casters {
    CasterData d[];
} casters;

// The variable-count array: the highest binding.
layout(set = 0, binding = 1) uniform sampler2D cutouts[];

void main() {
    vec4 cutout = casters.d[v_draw].cutout;
    uint index = casters.d[v_draw].tex.x;
    float alpha = texture(cutouts[nonuniformEXT(index)], v_uv).a;
    if (cutout.x > 0.5 && alpha < cutout.y) {
        discard;
    }
    if (cutout.x < -0.5 && alpha > cutout.y) {
        discard;
    }
}
