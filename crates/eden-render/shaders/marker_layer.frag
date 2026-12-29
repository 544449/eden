#version 450
#extension GL_GOOGLE_include_directive : require

// OURS, beyond the client: the agents' bars and arrows over the frame that
// Day and Night finished (`marker_layer.rs`). `world` is their own picture,
// its colour times its alpha as they were blended on nothing; it is divided
// out here, and the pipeline blends by the alpha. What the client draws over
// them is still over them: the post grey here, the tint in
// `downsample_body.glsl`.

// `shade.x`: what the post grey multiplies the frame by; 1 with none.
#define FINISH_PUSH vec4 shade;
#define FINISH(c) \
    min((c) / max(colour.a, 1.0 / 255.0) * push.shade.x, vec3(1.0))

#include "downsample_body.glsl"
