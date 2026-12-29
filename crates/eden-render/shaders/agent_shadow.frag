#version 450

// The client's character shadow, fragment stage (`eden_render::agent_shadow`):
// a map overlay on the ground under
// the agent, its geometry the ground's own triangles from `select_ring.vert`.
//
// * texgen as the overlay's layer transform with the facing
//   `(0, 1)` both shadow kinds set: u = 0.5 + sx * d.x, v = 0.5 + sy * d.y,
//   d = world xy - the overlay's centre. A blob: sx = sy = 0.5 / r
//   (the overlay's size set); an accurate rectangle: sx = 1 / w, sy = -1 / h
//   (the rectangle size set).
// * one layer, flags 0x0a: texop `(8 | 7)` = blend row 15 (ZERO /
//   INVSRCCOLOR, the pipeline's), texFlags 0x99a = MODULATE: rgb = tex * colour
//   (the overlay's material).
// * row 15 fogs toward black (`fog_target.rs`), its identity: rgb * f.

layout(location = 0) in vec2 v_world_xy;
layout(location = 1) in vec4 v_colour;
layout(location = 2) in float v_fog;

layout(location = 0) out vec4 out_colour;

// `select_ring.vert`'s block, field for field (128 bytes), read as a shadow's.
layout(push_constant) uniform Push {
    mat4 view_proj;
    vec4 cam;
    // xy: the overlay's centre in world xy. zw: (sx, sy).
    vec4 shape;
    // xy: the rectangle's half extents. z: 1 for a rectangle (an accurate
    // shadow's atlas tile), 0 for the blob. w: half a texel of the tile, uv.
    vec4 extent;
    // The image's region: xy its origin, zw its size, in the bound image's uv.
    vec4 tile;
} push;

layout(set = 0, binding = 0) uniform Shading {
    vec4 fog_params;
    vec4 fog_colour;
} shading;

layout(set = 0, binding = 1) uniform sampler2D shadow_image;

// `extent.z` above this: a rectangle.
const float RECT = 0.5;
// The image's centre in uv: transform 3 scaled by s, translated (0.5, 0.5, 0).
const float UV_CENTRE = 0.5;

void main() {
    vec2 d = v_world_xy - push.shape.xy;
    vec2 uv = UV_CENTRE + d * push.shape.zw;
    bool rect = push.extent.z > RECT;
    // Within the tile, half a texel from its edges: no neighbour bleeds in.
    vec2 inner = clamp(uv, vec2(push.extent.w), vec2(1.0 - push.extent.w));
    // Sampled before any discard (implicit derivatives in uniform flow).
    vec4 t = texture(shadow_image, push.tile.xy + inner * push.tile.zw);
    // The silhouette atlas is one channel (coverage); 9087 is grey.
    vec3 texel = rect ? t.rrr : t.rgb;
    if (rect && any(greaterThan(abs(d), push.extent.xy))) {
        discard;
    }
    vec3 rgb = texel * v_colour.rgb * clamp(v_fog, 0.0, 1.0);
    out_colour = vec4(rgb, 1.0);
}
