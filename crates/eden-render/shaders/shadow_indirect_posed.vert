#version 450

// `shadow_posed.vert` for the INDIRECT caster path (`shadow::indirect`): the
// colour pass's own palette, with what `PosedPush` carried read
// from the per-caster record at `gl_InstanceIndex` (one per instance). The
// same expression row for row, including the clamp against the group count,
// so the map is byte-identical to the classic posed caster. Its layout is the
// one every indirect caster pipeline shares (set 0: records, then the
// variable-count cut-out array, which must be the set's last binding; set 1:
// the palette rows).

layout(location = 0) in vec3 position;
// The base UV for the cut-out stage; aliases the position without a test.
layout(location = 1) in vec2 uv;
// The game's BLENDINDICES0, window-relative; aliases the position with no group
// field, as `shadow_posed.vert`.
layout(location = 2) in uint group;

layout(location = 0) out vec2 v_uv;
layout(location = 1) flat out uint v_draw;

// `CasterData` in shadow/indirect.rs, 128 bytes: for a posed caster `mvp` is
// the light matrix and `offset` the box origin (`PosedPush`'s), `tex.x` the
// cut-out index, `tex.y` the palette window's first row triple, `tex.z` its
// group count (>= 1).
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

// This frame's posed casters' palettes, concatenated (`ShadowMap`'s rows).
layout(std430, set = 1, binding = 0) readonly buffer CasterPalette {
    vec4 rows[];
} palette;

void main() {
    CasterData c = casters.d[gl_InstanceIndex];
    uint last = c.tex.z > 0u ? c.tex.z - 1u : 0u;
    uint b = (c.tex.y + min(group, last)) * 3u;
    vec4 p = vec4(position, 1.0);
    vec3 wp = vec3(dot(palette.rows[b], p), dot(palette.rows[b + 1u], p),
                   dot(palette.rows[b + 2u], p));
    gl_Position = c.mvp * vec4(wp - c.offset.xyz, 1.0);
    v_uv = uv;
    v_draw = uint(gl_InstanceIndex);
}
