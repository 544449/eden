#version 450

// An accurate agent shadow's silhouette (`eden_render::agent_shadow`): the
// agent's posed parts from `shadow_posed.vert`, under the oblique projection
// of the client's sun, write full coverage into their atlas tile
// (cleared to 0, as the client clears its shadow texture to black).

layout(location = 0) in vec2 v_uv;

layout(location = 0) out vec4 out_coverage;

void main() {
    out_coverage = vec4(1.0);
}
