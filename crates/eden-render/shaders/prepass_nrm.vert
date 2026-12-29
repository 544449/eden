#version 450

// The prepass with its normal target (`eden_render::shadow`,
// the camera prepass only): `shadow_caster.vert` / `shadow_cutout.vert`
// plus the WORLD vertex normal for `prepass_nrm.frag`.
//
// `mvp` is folded with the model on the CPU, so the normal turns by `rot`, the
// model's rotation as a unit quaternion (identity for the terrain, whose
// positions are world already). A cut-out caster reads `uv` too.

layout(location = 0) in vec3 position;
layout(location = 1) in vec2 uv;
layout(location = 3) in vec3 normal;

layout(location = 0) out vec2 v_uv;
layout(location = 1) out vec3 v_normal;

// `NrmPush` in shadow.rs, 112 bytes: `CasterPush` plus the rotation.
layout(push_constant) uniform NrmPush {
    mat4 mvp;
    vec4 offset;
    vec4 cutout;
    // xyz the vector part, w the scalar part.
    vec4 rot;
} pc;

vec3 rotate(vec4 q, vec3 v) {
    vec3 t = 2.0 * cross(q.xyz, v);
    return v + q.w * t + cross(q.xyz, t);
}

void main() {
    gl_Position = pc.mvp * vec4(position - pc.offset.xyz, 1.0);
    v_uv = uv;
    v_normal = rotate(pc.rot, normal);
}
