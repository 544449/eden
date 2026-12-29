#version 450

// Offscreen textured quad. Positions arrive already in
// normalised device coordinates, so this stage carries no transform: the offscreen path exists
// to prove the pipeline end to end, not to be a camera.

layout(location = 0) in vec2 position;
layout(location = 1) in vec2 tex_coord;

layout(location = 0) out vec2 v_tex_coord;

void main() {
    gl_Position = vec4(position, 0.0, 1.0);
    v_tex_coord = tex_coord;
}
