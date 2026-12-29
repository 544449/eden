#version 450

// Eden's debug-line pass. **This is Eden's own developer instrument**; the
// client has none.
//
// Two attributes, no normal, no UV. A line has no surface, so it has no
// lighting term and no texture: the fragment stage writes the colour it was
// handed, unchanged, which is the whole contract.

layout(location = 0) in vec3 position;
layout(location = 1) in vec4 colour;

layout(location = 0) out vec4 v_colour;

// `projection * view`, WITH THE CAMERA AT THE ORIGIN, plus the eye that was
// removed from it. **This is `terrain.vert`'s convention, reused verbatim
// rather than reinvented** -- see `CameraRelative` in `terrain/pass.rs` for the
// measurement, and `terrain.vert` for the derivation.
//
// The short version, because a debug line is exactly the thing that must not
// wobble: a game map reaches +-36,864 world units, and folding the camera's
// translation into the matrix subtracts two large nearly-equal numbers AFTER
// multiplying them, so the low bits move as the camera slides. Measured on the
// terrain pass at a map corner: 0.9760 px of jitter folded, 0.0000 px
// subtracted-first. A debug line drawn beside geometry that does not wobble
// must not wobble either, or the instrument is reporting its own error.
//
// The eye is padded to a `vec4` because a `vec3` in a push block is 16-byte
// aligned; writing three floats and letting the next field slide up would
// mis-decode everything after it. There is no field after it today, which is
// exactly when this is cheapest to get right.
layout(push_constant) uniform Push {
    mat4 view_proj;
    // The eye in game world space, xyz; w unused.
    vec4 camera_pos;
} push;

void main() {
    // Subtract BEFORE the multiply. `view_proj * (position - camera)` is exact
    // where `view_proj * position` is not.
    gl_Position = push.view_proj * vec4(position - push.camera_pos.xyz, 1.0);
    v_colour = colour;
}
