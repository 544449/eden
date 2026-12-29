#version 450
#extension GL_GOOGLE_include_directive : require

// The game's open water, vertex stage: the client's LEGACY water material (what
// a D3D9 device draws).
//
// The haze (a depth term, a height term and a near ramp) is CLAMPED PER VERTEX.
// Its height term reads the model-space z (0 on the disc) on techniques 3 and
// 4, the world z on 1 and 2.
//
// THREE THINGS HERE ARE NOT DECORATION.
//
// 1. THE PLANE'S Z COMES FROM THE PUSH BLOCK, NOT FROM THE VERTEX. The disc is
//    built once and never touched again: the client sums four sines into a
//    **scalar** and moves the whole surface by it. There is no spatial term
//    anywhere, so a vertex swell here would not be a subtle error -- it is not
//    what the engine does. `position.z` is the reference height the buffer was
//    built at, and it is deliberately discarded.
// 2. THE POSITION IS MADE CAMERA-RELATIVE BEFORE THE MATRIX. `push.view_proj`
//    is built with the camera at the origin, exactly as `sky.vert` and
//    `terrain.vert` take it. The disc is 33,941 units across; subtracting the
//    eye in f32 before the projection is what keeps a far vertex from
//    shimmering, measured as 0.976 px -> 0.000 px at a
//    map corner. (OURS: the client transforms the world position.)
// 3. `v_rel` IS `world - camera`, AND THAT IS THE FRESNEL VECTOR ALREADY. It is
//    normalised here, per vertex, as the client does, and `v_ramp` is
//    interpolated. The fragment stage normalises `v_rel` again only for the
//    rain's rings.
//
// The game's world up is `-Z` and nothing here re-bases it: a camera
// above the sea has a NEGATIVE z, and so does the water plane on every map
// whose `base_height` is positive.

// Position only. The client's water vertex is 24 bytes -- three floats of
// position then a constant `(0, 0, -1)` normal -- and **the normal is never
// read by either water program**. It is not declared here rather than declared
// and ignored: an unused vertex input is an attribute vulkano would have to
// describe, and describing one nothing consumes is how a layout starts to
// drift from the block it claims to read. The stride stays 24; the binding
// simply consumes the first twelve bytes of it.
layout(location = 0) in vec3 position;

// `world - camera`, in game world units. The fragment stage needs BOTH halves:
// this one alone for the Fresnel view vector, and `+ push.cam.xyz` for the
// scrolling pattern UV, which the client computes in world space.
layout(location = 0) out vec3 v_rel;
// The game's fog factor, clamped to [0, 1] here and then interpolated. 1 =
// clear, 0 = fully fogged; the client applies it TWICE. See the fragment stage.
layout(location = 1) out float v_fog;
// The Fresnel ramp coordinate of the still surface, per vertex as the client
// computes it: the unit view ray's z times the Fresnel constant.
layout(location = 2) out float v_ramp;

// The SAME block the fragment stage declares, field for field. Vulkan takes
// the union across stages and two stages disagreeing about a push block is a
// validation error that only fires on some drivers.
//
// 128 bytes, exactly the 128 every conforming Vulkan 1.0 device guarantees.
// The two authored COLOURS are not in it: they are per-map rather than
// per-frame, and they are in a uniform buffer the pass rewrites only when they
// change -- see the fragment stage.
layout(push_constant) uniform Push {
    // `projection * view` with the camera at the origin.
    mat4 view_proj;
    // xyz: the eye in game world space. w: the live sea level, i.e. the bobbing
    // plane's world z -- `2*sum*bob_amplitude - base_height`, recomputed every
    // frame by the caller's `WaterBob`.
    vec4 cam;
    // xy: the flow direction, a unit vector derived from the map's wind. It is NOT in the
    // map's water record. z: elapsed seconds. w: `pattern_speed`.
    vec4 anim;
    // x: `pattern_uv_scale`. y: `fresnel_const`. zw: 1 / frame extent, the
    // reflection's screen-space scale (0: none).
    vec4 params;
    // x: `perturb_uv_scale`, y: `perturb_scroll_speed`, z: the bump-env scale
    // (0 without a du/dv layer), w: the technique, read by both stages.
    vec4 params2;
} push;

// THE SAME BLOCK the fragment stage declares, field for field. Only
// `fog_params` is read here; the two colours belong to the fragment stage. The
// declaration must match because Vulkan takes the union across stages.
layout(set = 0, binding = 0) uniform Shading {
    vec4 pattern;
    vec4 absorption;
    vec4 fog_params;
    vec4 fog_colour;
} shading;

#include "world_fog.glsl"

void main() {
    // See note 1: the buffer's z is the build-time reference and the live
    // plane height replaces it.
    vec3 world = vec3(position.xy, push.cam.w);
    v_rel = world - push.cam.xyz;
    v_ramp = normalize(v_rel).z * push.params.y;
    vec4 clip = push.view_proj * vec4(v_rel, 1.0);
    gl_Position = clip;

    // THE GAME'S FOG, AS ONE MAD ON VIEW-SPACE DEPTH -- the same term `terrain.vert`
    // and `mesh.vert` compute, so the sea, the shore and the props on it fog
    // together.
    //
    // `clip.w` IS the view-space depth: `camera.rs` builds every camera here
    // with the perspective row `(0, 0, 1, 0)`. **That holds for this pass even
    // though its matrix is camera-relative** -- the camera is at the origin and
    // `v_rel` is already relative to it, so `clip.w` is the depth of the same
    // point either way. Range fog would thicken toward the screen corners and
    // disagree with the terrain by `1/cos` exactly at the shoreline.
    //
    // CLAMPED HERE, unlike the terrain: the water's haze is a vertex colour,
    // clamped per vertex and then interpolated; the terrain's goes through
    // the fog register and is clamped per fragment.
    //
    // AND THE HEIGHT HAZE, whose z depends on the technique. The Fresnel
    // programs (3, 4) read the vertex's own z, 0 on the disc, so their height
    // term is the constant `hazeHeight.w` on every map. The generated programs
    // (1, 2) read the z after the world matrix, which carries the sea level.
    // The rest is the terrain's factor (`world_fog.glsl`).
    float haze_z = push.params2.w < 2.5 ? push.cam.w : 0.0;
    v_fog = clamp(world_fog(clip.w, haze_z, shading.fog_params), 0.0, 1.0);
}
