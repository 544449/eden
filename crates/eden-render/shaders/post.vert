#version 450

// The client's last full-frame draw with post effects off: one quad over the
// whole frame (the post-process render). A single
// triangle covering clip space does the same with no vertex buffer; the
// fragment stage writes a constant, so how the triangle covers the frame does
// not matter.

void main() {
    vec2 p = vec2(float((gl_VertexIndex << 1) & 2), float(gl_VertexIndex & 2));
    gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0);
}
