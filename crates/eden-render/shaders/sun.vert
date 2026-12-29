#version 450

// The sun sprite, vertex stage.
//
// The client has NO PROGRAM HERE. The client's sprite material is one texture, op 7,
// texture flags 0x180 and material flags 0x1c0, with no programs, so the quad goes
// through the fixed-function transform with whatever view and projection the sky
// bracket has bound. This stage is therefore that fixed-function transform written
// out, plus one deliberate divergence, below.
//
// THE PUSH BLOCK IS `sky.vert`'s, FIELD FOR FIELD, AND THAT IS THE POINT.
// The sprite lives in the same shell-centred space as the atmosphere: its
// centre is `-sunDirection * R` with R the shell radius, so it must go through
// exactly the transform the shell goes through or the sun drifts off the dome
// as the camera climbs. Sharing `SkyFrame::push` makes that structural rather
// than a thing two call sites have to keep agreeing about. `haze_color` and
// `sky.yzw` are unread here; they are declared because Vulkan takes the union
// of the push block across stages and pipelines, and a block that disagrees is
// a validation error that only fires on some drivers.
//
// THE DIVERGENCE: `z == w`. The client's fixed-function sun gets its real
// depth at distance R = 33,941, which survives only if the bound projection's
// far plane reaches past the sky. Eden's map viewer deliberately fits its far
// plane to the map and the water disc and NOT to the sky -- see `MapContent`'s
// `depth` field -- precisely because the shells pin themselves to the far
// plane with this same trick. A sun at its true depth would be clipped away
// entirely. Pinning it here puts it at depth exactly 1.0, the same place the
// shells land, and the draw order does the rest: the sun is recorded after
// both shells, the depth compare is LESS_OR_EQUAL, and depth writes are off,
// so it blends over the sky it is coplanar with.

layout(location = 0) in vec3 position;
// The client's `D3DCOLOR` diffuse, `0xffffffff` on all four corners
// (the sun's geometry). The sun material is fixed-function, so this is a real
// modulate against the texture rather than an unread field -- it is carried
// through instead of being folded away, because the vertex really has it.
layout(location = 1) in vec4 diffuse;
layout(location = 2) in vec2 uv;

layout(location = 0) out vec2 v_uv;
layout(location = 1) out vec4 v_diffuse;

layout(push_constant) uniform Push {
    mat4 view_proj;
    // x: the eye's game world z, the only part of the camera the sky may see.
    // yzw: skyHazeScale and the cloud scroll -- `sky.vert`'s, unread here.
    vec4 sky;
    // The haze colour, unread here. Assumed: the sun sprite carries no fog at
    // all, which is also the only reading under which it is visible -- at
    // distance R a range-fogged quad would be a flat haze-coloured square.
    vec4 haze_color;
} push;

void main() {
    vec4 clip = push.view_proj * vec4(position - vec3(0.0, 0.0, push.sky.x), 1.0);
    gl_Position = vec4(clip.xy, clip.w, clip.w);
    v_uv = uv;
    v_diffuse = diffuse;
}
