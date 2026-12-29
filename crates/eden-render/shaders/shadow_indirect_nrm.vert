#version 450

// `prepass_nrm.vert` for the INDIRECT caster path (`shadow::indirect`): the
// The prepass's WORLD vertex normal, with what `NrmPush` carried read from
// the per-caster record at `gl_InstanceIndex` (one per instance). With
// `POSED`, `shadow_indirect_posed.vert`'s palette places the position and its
// row triple's 3x3 turns the normal (`prepass_nrm_posed.vert`).

layout(location = 0) in vec3 position;
// The base UV for the cut-out stage; aliases the position without a test.
layout(location = 1) in vec2 uv;
#ifdef POSED
layout(location = 2) in uint group;
#endif
layout(location = 3) in vec3 normal;

layout(location = 0) out vec2 v_uv;
layout(location = 1) flat out uint v_draw;
layout(location = 2) out vec3 v_normal;
// What the target's alpha says of the caster.
layout(location = 3) flat out float v_mark;

// `CasterData` in shadow/indirect.rs, 128 bytes: `tex` as the other indirect
// casters read it, its `w` 1 for a living agent's, then `rot`, a rigid caster's
// model rotation (xyz vector, w scalar).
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

#ifdef POSED
layout(std430, set = 1, binding = 0) readonly buffer CasterPalette {
    vec4 rows[];
} palette;
#endif

vec3 rotate(vec4 q, vec3 v) {
    vec3 t = 2.0 * cross(q.xyz, v);
    return v + q.w * t + cross(q.xyz, t);
}

void main() {
    CasterData c = casters.d[gl_InstanceIndex];
#ifdef POSED
    uint last = c.tex.z > 0u ? c.tex.z - 1u : 0u;
    uint b = (c.tex.y + min(group, last)) * 3u;
    vec4 p = vec4(position, 1.0);
    vec4 r0 = palette.rows[b];
    vec4 r1 = palette.rows[b + 1u];
    vec4 r2 = palette.rows[b + 2u];
    vec3 wp = vec3(dot(r0, p), dot(r1, p), dot(r2, p));
    gl_Position = c.mvp * vec4(wp - c.offset.xyz, 1.0);
    v_normal = vec3(dot(r0.xyz, normal), dot(r1.xyz, normal), dot(r2.xyz, normal));
#else
    gl_Position = c.mvp * vec4(position - c.offset.xyz, 1.0);
    v_normal = rotate(c.rot, normal);
#endif
    v_mark = c.tex.w != 0u ? 0.75 : 1.0;
    v_uv = uv;
    v_draw = uint(gl_InstanceIndex);
}
