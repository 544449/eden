#version 450

// OURS, beyond the client and GWToolbox: one level of what gives the light of
// `screen_light.frag`, half as wide and high as the one before. Each of its
// texels counts 1, 3, 3 and 1 of theirs along each axis: what glows fades from
// one texel into the next as it moves, where the mean of two by two would hop.

layout(location = 0) in vec2 uv;
layout(location = 0) out vec4 colour;

// The level before, under a linear sampler.
layout(set = 0, binding = 0) uniform sampler2D before;

layout(push_constant) uniform Push {
    // Between two of its texels, three parts to one.
    vec2 off;
} push;

void main() {
    vec2 off = push.off;
    colour = 0.25 * (textureLod(before, uv - off, 0.0)
        + textureLod(before, uv + vec2(off.x, -off.y), 0.0)
        + textureLod(before, uv + vec2(-off.x, off.y), 0.0)
        + textureLod(before, uv + off, 0.0));
}
