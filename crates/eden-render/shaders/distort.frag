#version 450

// The client's distortion: the frame as it stood before the warp, sampled at
// the grid point's own coordinates (`distort.vert`). The combine's tint is
// drawn after, per pixel (`downsample.frag`).

layout(location = 0) in vec2 uv;
layout(location = 0) out vec4 colour;

layout(set = 0, binding = 0) uniform sampler2D frame;

void main() {
    colour = texture(frame, uv);
}
