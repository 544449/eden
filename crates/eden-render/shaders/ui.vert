#version 450

// Immediate-mode UI pass. Vertices arrive in *framebuffer pixels*
// with the origin at the top left, which is what `epaint` tessellates to; the
// push constant carries the framebuffer size so the shader can map that to
// normalised device coordinates without a uniform buffer or a descriptor.

layout(location = 0) in vec2 position;
layout(location = 1) in vec2 tex_coord;
layout(location = 2) in vec4 color;

// `mode` is the fragment shader's; both stages declare the whole block so the
// pipeline layout has one push-constant range (`ui::UiPushConstants`).
layout(push_constant) uniform PushConstants {
    vec2 framebuffer_size;
    uint mode;
} pc;

layout(location = 0) out vec2 v_tex_coord;
layout(location = 1) out vec4 v_color;

void main() {
    gl_Position = vec4(
        2.0 * position.x / pc.framebuffer_size.x - 1.0,
        2.0 * position.y / pc.framebuffer_size.y - 1.0,
        0.0,
        1.0
    );
    v_tex_coord = tex_coord;
    v_color = color;
}
