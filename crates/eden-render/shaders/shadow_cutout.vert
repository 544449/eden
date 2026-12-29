#version 450

// Sun-shadow caster for an ALPHA-TESTED part (`eden_render::shadow`): the
// depth-only caster plus the base UV, so `shadow_cutout.frag` can cut the
// silhouette the colour pass cuts: without it a fence casts a wall.

layout(location = 0) in vec3 position;
layout(location = 1) in vec2 uv;

layout(location = 0) out vec2 v_uv;

layout(push_constant) uniform CasterPush {
    mat4 mvp;
    vec4 offset;
    vec4 cutout;
} pc;

void main() {
    gl_Position = pc.mvp * vec4(position - pc.offset.xyz, 1.0);
    v_uv = uv;
}
