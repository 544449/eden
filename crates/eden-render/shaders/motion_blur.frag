#version 450

// The client's motion blur (its scaled post blend, with alpha `a` and zoom
// `b`). It maps the quad to `uv · (1 − 2h) + h` with `h = (b − 1) / 2` (plus
// D3D9's half texel, which Vulkan's rasterization does not need) and draws last
// frame's picture with alpha `a`, blended over this one (SRCALPHA /
// INVSRCALPHA, the pipeline's blend).

layout(location = 0) in vec2 uv;
layout(location = 0) out vec4 colour;

layout(set = 0, binding = 0) uniform sampler2D history;

layout(push_constant) uniform Push {
    float amount;
    float zoom;
} pc;

void main() {
    float h = (pc.zoom - 1.0) * 0.5;
    vec2 at = uv * (1.0 - 2.0 * h) + h;
    colour = vec4(texture(history, at).rgb, pc.amount);
}
