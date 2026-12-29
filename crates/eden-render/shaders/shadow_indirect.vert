#version 450

// `shadow_caster.vert` for the INDIRECT caster path (`shadow::indirect`): the
// same expression, with what `CasterPush` carried read from a per-draw storage
// buffer at `gl_InstanceIndex`: a command draws its casters of one mesh as
// instances from `firstInstance`, one record each. No fragment stage.

layout(location = 0) in vec3 position;

// `CasterData` in shadow/indirect.rs, 128 bytes: `CasterPush`, then `tex.x`,
// the cut-out's index in set 0 binding 1.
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
}
