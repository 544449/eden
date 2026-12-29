#version 450

// The overhead cloud sheet (the client's cloud), vertex stage.
//
// The disc is world geometry at world z = -altitude, drawn in the sky's
// camera-XY-zeroed space (so it stays over the player) but at its true depth,
// so terrain occludes it; it is not pinned to the far plane like the shells.
//
// `view_proj` is the sky's camera-at-origin matrix (`SkyFrame::view_proj`), so
// the eye is subtracted on the CPU: `pos.x` is `-altitude - eye_z`.
//
// The client's two texture transforms, applied to the disc's uv:
// - stage 0, the cloud: scale (s, s), translate ((scroll + eye.xy / 56144) * s),
//   s the cloud's uv scale; the CPU wraps the offset to 0..1.
// - stage 1, the terrain cut: scale (56144 / extent.x, -56144 / extent.y),
//   translate ((eye.x - min.x) / extent.x, 1 - (eye.y - min.y) / extent.y).
//   The disc's uv times 56144 is its local xy, so that is the form below.
// The vertex alpha is the disc's ring alpha times the model alpha byte / 255.

layout(location = 0) in vec3 position;
// The vertex alpha is the mesh's (1 - t^2) falloff; the colour is white.
layout(location = 1) in vec4 diffuse;
layout(location = 2) in vec2 uv;

layout(location = 0) out vec2 v_uv;
layout(location = 1) out float v_alpha;
// The terrain cut's uv (transform 1).
layout(location = 2) out vec2 v_cut_uv;
#ifdef GAME_DAY
// From the eye to the point (`sky_tint.glsl`).
layout(location = 3) out vec3 v_from_eye;
#endif

layout(push_constant) uniform Push {
    mat4 view_proj;
    // x: uv scale, yz: uv offset (pre-scaled), w: the model alpha byte / 255
    // (trunc(fade^2 x opacity x weight x 255)).
    vec4 sheet;
    // x: the sheet's z relative to the eye; y: 1 = the terrain cut is on.
    vec4 pos;
    // The cut transform: xy = 1 / map extent, zw = (eye.xy - min) / extent.
    vec4 cut;
} push;

void main() {
    gl_Position = push.view_proj * vec4(position.xy, position.z + push.pos.x, 1.0);
    // Stage 0: uv' = uv * s + offset.
    v_uv = uv * push.sheet.x + push.sheet.yz;
    v_alpha = diffuse.a * push.sheet.w;
    // u = (world.x - x0) / ex, v = 1 - (world.y - y0) / ey; the disc's local
    // xy is world - eye.xy here.
    v_cut_uv = vec2(position.x * push.cut.x + push.cut.z,
                    1.0 - (position.y * push.cut.y + push.cut.w));
#ifdef GAME_DAY
    v_from_eye = vec3(position.xy, position.z + push.pos.x);
#endif
}
