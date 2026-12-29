#version 450

// The client's distortion. The geoset is a 40 x 40 grid of points `p = (i, j) /
// 39`, two triangles a cell. The vertex stage keeps each point's texture
// coordinates and moves the point: d = p - 0.5, len = |d|, dir = d / len s = A *
// sin(F * (len, sqrt2 (d.x + d.y), sqrt2 (d.y - d.x)) + T) offset = (dir.x s.x +
// sqrt2 s.y - sqrt2 s.z, dir.y s.x + sqrt2 s.y + sqrt2 s.z) e = min(min(p, 1 - p) *
// 10, 1), f = e.x e.y (0 below 0.001) position = p + offset * f / 3 A is the
// amount, F the frequency times pi, T the phase. D3D9's half texel on the
// coordinates is not needed in Vulkan.

layout(location = 0) out vec2 uv;

layout(push_constant) uniform Push {
    float amount;
    float frequency;
    float phase;
    float pad;
} pc;

const int CELLS = 39;
const float PI = 3.1415927;
const float SQRT2 = 1.4142135;
const ivec2 CORNERS[6] = ivec2[6](
    ivec2(0, 0), ivec2(1, 0), ivec2(0, 1),
    ivec2(0, 1), ivec2(1, 0), ivec2(1, 1));

void main() {
    int cell = gl_VertexIndex / 6;
    ivec2 at = ivec2(cell % CELLS, cell / CELLS) + CORNERS[gl_VertexIndex % 6];
    vec2 p = vec2(at) / float(CELLS);
    vec2 d = p - 0.5;
    float len = length(d);
    vec2 dir = len > 0.0 ? d / len : vec2(0.0);
    vec3 s = pc.amount * sin(
        vec3(len, SQRT2 * (d.x + d.y), SQRT2 * (d.y - d.x)) * (pc.frequency * PI) + pc.phase);
    vec2 offset = vec2(
        dir.x * s.x + SQRT2 * s.y - SQRT2 * s.z,
        dir.y * s.x + SQRT2 * s.y + SQRT2 * s.z);
    vec2 e = min(min(p, 1.0 - p) * 10.0, vec2(1.0));
    float f = e.x * e.y;
    f = f < 0.001 ? 0.0 : f;
    uv = p;
    gl_Position = vec4((p + offset * f / 3.0) * 2.0 - 1.0, 0.0, 1.0);
}
