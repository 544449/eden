#version 450

// The client's FXAA quad (its FXAA pass maps the quad's [0,1] corners to
// clip space and adds half a texel, D3D9's pixel-centre fix). One triangle
// over clip space with `uv` 0 at the top-left gives the same texel centres
// under Vulkan's rasterization.

layout(location = 0) out vec2 uv;

void main() {
    vec2 p = vec2(float((gl_VertexIndex << 1) & 2), float(gl_VertexIndex & 2));
    uv = p;
    gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0);
}
