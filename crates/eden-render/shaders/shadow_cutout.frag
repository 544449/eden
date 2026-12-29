#version 450

// The cut-out caster's alpha test (`eden_render::shadow`), the SAME rule the
// colour pass lowers in `mesh.frag`: `cutout.x > 0.5` keeps alpha >= ref,
// `cutout.x < -0.5` keeps alpha <= ref. No colour output; the depth is the
// whole result: a texel failing the alpha test is discarded.

layout(location = 0) in vec2 v_uv;

layout(set = 0, binding = 0) uniform sampler2D base_texture;

layout(push_constant) uniform CasterPush {
    mat4 mvp;
    vec4 offset;
    vec4 cutout;
} pc;

void main() {
    float alpha = texture(base_texture, v_uv).a;
    if (pc.cutout.x > 0.5 && alpha < pc.cutout.y) {
        discard;
    }
    if (pc.cutout.x < -0.5 && alpha > pc.cutout.y) {
        discard;
    }
}
