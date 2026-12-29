#version 450

// Sun-shadow caster for a POSED part (`eden_render::shadow`): the colour pass's
// own palette, so an animated prop casts where it is drawn (a caster reading
// other attributes casts nothing). A palette
// row triple is already model->world, so the part is placed like the terrain:
// world position minus the box origin, then the light matrix. `mesh.vert`'s
// palette branch, row for row, including the clamp against the group count.

layout(location = 0) in vec3 position;
// The base UV for the cut-out stage; aliases the position when the part has
// no alpha test (the rasterizer then drops it: no fragment stage reads it).
layout(location = 1) in vec2 uv;
// The game's BLENDINDICES0, window-relative; aliases the position with no group
// field, and the clamp below sends such a vertex to group 0 (`mesh.vert`).
layout(location = 2) in uint group;

layout(location = 0) out vec2 v_uv;

// This frame's posed casters' palettes, concatenated; `pc.pal` names the window.
layout(std430, set = 1, binding = 0) readonly buffer CasterPalette {
    vec4 rows[];
} palette;

// `PosedPush` in shadow.rs, 112 bytes: `CasterPush` plus the window.
layout(push_constant) uniform PosedPush {
    mat4 mvp;
    vec4 offset;
    vec4 cutout;
    // x = first row triple, y = group count (>= 1).
    uvec4 pal;
} pc;

void main() {
    uint last = pc.pal.y > 0u ? pc.pal.y - 1u : 0u;
    uint b = (pc.pal.x + min(group, last)) * 3u;
    vec4 p = vec4(position, 1.0);
    vec3 wp = vec3(dot(palette.rows[b], p), dot(palette.rows[b + 1u], p),
                   dot(palette.rows[b + 2u], p));
    gl_Position = pc.mvp * vec4(wp - pc.offset.xyz, 1.0);
    v_uv = uv;
}
