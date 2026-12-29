#version 450

// Sun-shadow caster, depth only (`eden_render::shadow`). No fragment stage:
// the depth is the whole output: the position times the light's matrix.
//
// Terrain pushes `mvp` = the light's camera-relative matrix and `offset` = the
// box origin, and its WORLD positions are subtracted first -- the receiver's
// exact expression, so caster and receiver round alike. A prop pushes
// `mvp` = light * translate(-origin) * model, folded on the CPU in f64, and a
// zero offset: its positions are model-local and small.

layout(location = 0) in vec3 position;

// `CasterPush` in shadow.rs, 96 bytes. The cut-out stage reads `cutout`.
layout(push_constant) uniform CasterPush {
    mat4 mvp;
    vec4 offset;
    vec4 cutout;
} pc;

void main() {
    gl_Position = pc.mvp * vec4(position - pc.offset.xyz, 1.0);
}
