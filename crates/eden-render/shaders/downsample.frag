#version 450
#extension GL_GOOGLE_include_directive : require

// OURS, beyond the client: the render scale's downsample and the client's
// tint, or a plain copy: `downsample_body.glsl` alone.

#include "downsample_body.glsl"
