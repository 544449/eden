#version 450

// The translucent caster, INSTANCED (`eden_render::shadow::
// transmit`): one draw per run of one geometry's placements in a cascade,
// each instance's light clip matrix (`light * translate(-origin) * model`,
// folded in f64 on the CPU) read at `gl_InstanceIndex` (which counts from the
// draw's `firstInstance`). The base UV goes on to `shadow_trans.frag`.

layout(location = 0) in vec3 position;
layout(location = 1) in vec2 uv;

layout(location = 0) out vec2 v_uv;

layout(std430, set = 1, binding = 0) readonly buffer Instances {
    mat4 mvp[];
} instances;

void main() {
    gl_Position = instances.mvp[gl_InstanceIndex] * vec4(position, 1.0);
    v_uv = uv;
}
