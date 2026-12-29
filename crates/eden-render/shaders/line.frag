#version 450

// The colour arrives at the framebuffer UNCHANGED. No lighting, no tone curve,
// no sRGB encode -- which is not a shortcut but the contract: this pass exists
// so a developer can ask for a line of a stated colour and read that colour
// back out of a screenshot. A shading term would make the read-back a function
// of where the line happens to point.
//
// Consistent with the rest of the crate rather than special: every target here
// is a non-sRGB `UNORM` format and no fragment shader in this directory applies
// a gamma encode (`mesh.frag`: "no pow, no sRGB encode, no gamma"). So a
// requested 1.0 lands as 255 and the colour assertion in `debug_lines.rs` is
// exact rather than approximate.

layout(location = 0) in vec4 v_colour;

layout(location = 0) out vec4 out_colour;

void main() {
    out_colour = v_colour;
}
