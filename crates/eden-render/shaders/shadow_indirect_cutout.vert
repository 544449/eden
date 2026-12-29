#version 450

// `shadow_cutout.vert` for the INDIRECT caster path (`shadow::indirect`): the
// depth-only caster plus the base UV, its record read at `gl_InstanceIndex`
// and handed to `shadow_indirect_cutout.frag` as `v_draw`.

layout(location = 0) in vec3 position;
layout(location = 1) in vec2 uv;

layout(location = 0) out vec2 v_uv;
layout(location = 1) flat out uint v_draw;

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

void main() {
    CasterData c = casters.d[gl_InstanceIndex];
    gl_Position = c.mvp * vec4(position - c.offset.xyz, 1.0);
    v_uv = uv;
    v_draw = uint(gl_InstanceIndex);
}
