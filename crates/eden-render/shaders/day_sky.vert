#version 450

// OURS, beyond the client: Day and Night's sky, one triangle over the frame
// on the far plane (`z == w`), so whatever wrote depth hides it.

layout(location = 0) out vec3 ray;

// The head of `day_sky.frag`'s block.
layout(set = 0, binding = 0) uniform View {
    // The view ray of a pixel is `ahead + x * right + y * up`, Z up.
    vec4 right;
    vec4 up;
    vec4 ahead;
} view;

void main() {
    vec2 p = vec2(float((gl_VertexIndex << 1) & 2), float(gl_VertexIndex & 2)) * 2.0 - 1.0;
    ray = view.ahead.xyz + p.x * view.right.xyz + p.y * view.up.xyz;
    gl_Position = vec4(p, 1.0, 1.0);
}
