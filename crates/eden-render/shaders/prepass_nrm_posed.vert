#version 450

// `shadow_posed.vert` plus the WORLD vertex normal (the prepass
// normal target, `prepass_nrm.frag`): the palette row triple's 3x3 turns it,
// as `mesh.vert`'s palette branch turns the colour pass's.

layout(location = 0) in vec3 position;
layout(location = 1) in vec2 uv;
layout(location = 2) in uint group;
layout(location = 3) in vec3 normal;

layout(location = 0) out vec2 v_uv;
layout(location = 1) out vec3 v_normal;

layout(std430, set = 1, binding = 0) readonly buffer CasterPalette {
    vec4 rows[];
} palette;

// `PosedPush` in shadow.rs, 112 bytes.
layout(push_constant) uniform PosedPush {
    mat4 mvp;
    vec4 offset;
    vec4 cutout;
    uvec4 pal;
} pc;

void main() {
    uint last = pc.pal.y > 0u ? pc.pal.y - 1u : 0u;
    uint b = (pc.pal.x + min(group, last)) * 3u;
    vec4 p = vec4(position, 1.0);
    vec4 r0 = palette.rows[b];
    vec4 r1 = palette.rows[b + 1u];
    vec4 r2 = palette.rows[b + 2u];
    vec3 wp = vec3(dot(r0, p), dot(r1, p), dot(r2, p));
    gl_Position = pc.mvp * vec4(wp - pc.offset.xyz, 1.0);
    v_uv = uv;
    v_normal = vec3(dot(r0.xyz, normal), dot(r1.xyz, normal), dot(r2.xyz, normal));
}
