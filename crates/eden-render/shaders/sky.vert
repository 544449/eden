#version 450

// The sky shell, vertex stage. The client's atmosphere shell computes:
//
//     clip position from the shell position, with z == w (depth 1.0, the far plane)
//     ramp uv  = the vertex uv, static
//     cloud uv = the vertex uv + the cloud scroll
//     fog      = vertex grey * haze scale + haze offset
//
// THREE THINGS HERE ARE NOT DECORATION.
//
// 1. `z == w`. The game's sky gives the clip z and w the SAME value, so the shell
//    lands exactly on the far plane and can never occlude the world. That is what
//    lets it be drawn last. Reproduced below as `vec4(clip.xy, clip.w, clip.w)`; it
//    pairs with a `LESS_OR_EQUAL` depth test against a depth buffer cleared to 1.0,
//    and with `Less` the sky would vanish entirely.
// 2. THE EYE'S XY IS DROPPED AND ITS Z IS KEPT. The client pushes a view
//    transform built as `eye = (0, 0, eyeZ)` with the look-at point moved by
//    `-eye.xy` (the client's look-at), so the camera is always on
//    the shell's own axis and only ever climbs inside it. `push.sky.x` is that
//    z, and there is nowhere in this block for an x or a y to arrive.
// 3. THE VERTEX GREY IS THE BAKED HORIZON-HAZE WEIGHT, not a colour. The shell's
//    vertex grey is `(1 - v)^2`: 1.0 at the bottom rim, ~0 at the zenith. It
//    is the only input to the fog term.
//
// The game's world up is `-Z` and nothing here re-bases it: the
// shell's own z is already negative.

layout(location = 0) in vec3 position;
// The client's `D3DCOLOR` diffuse, bound as `B8G8R8A8_UNORM` so the byte order
// on the wire is the one the client writes. Only `.r` is read, and the three
// colour channels are equal in every shell vertex, so the order is
// unobservable here -- it is stated because the next format to reuse this code
// may not have that property.
layout(location = 1) in vec4 diffuse;
layout(location = 2) in vec2 uv;

layout(location = 0) out vec2 v_uv_ramp;
layout(location = 1) out vec2 v_uv_cloud;
layout(location = 2) out float v_fog;
#ifdef GAME_DAY
// From the eye to the point (`sky_tint.glsl`).
layout(location = 3) out vec3 v_from_eye;
#endif

// The SAME block the fragment stage declares, field for field. Vulkan takes
// the union across stages and two stages disagreeing about a push block is a
// validation error that only fires on some drivers.
layout(push_constant) uniform Push {
    // `projection * view` with the camera at the origin, exactly as
    // `terrain.vert` takes it.
    mat4 view_proj;
    // x: the eye's game world z, the only part of the camera the sky may see.
    // y: the haze scale, 1 / haze height^2, or 1e8 when the haze height is 0.
    // z: the haze offset, the negated haze bias.
    // w: the cloud layer's scroll phase, `frac(accumulator / 2pi)`.
    vec4 sky;
    // The haze colour, `haze.color`, the same colour distant terrain fogs to.
    // Anything that sources these two from different places shows a seam at
    // the horizon immediately.
    vec4 haze_color;
} push;

void main() {
    vec4 clip = push.view_proj * vec4(position - vec3(0.0, 0.0, push.sky.x), 1.0);
    // z == w. See the header.
    gl_Position = vec4(clip.xy, clip.w, clip.w);

    v_uv_ramp = uv;
    // The cloud uv plus the scroll, uploaded as `(frac, 0, 0, 0)`: the
    // clouds scroll in U ONLY, i.e. they rotate
    // azimuthally around the can. There is no V pan and no mesh rotation.
    v_uv_cloud = uv + vec2(push.sky.w, 0.0);
    v_fog = diffuse.r * push.sky.y + push.sky.z;
#ifdef GAME_DAY
    v_from_eye = position - vec3(0.0, 0.0, push.sky.x);
#endif
}
