#version 450

// The prepass's normal target, the WORLD vertex normal * 0.5 + 0.5, a = 1
// marking coverage (cleared to 0). With `CUTOUT`, `shadow_cutout.frag`'s
// alpha test first (the prepass cuts where the scene cuts).

layout(location = 0) in vec2 v_uv;
layout(location = 1) in vec3 v_normal;

layout(location = 0) out vec4 out_normal;

#ifdef CUTOUT
layout(set = 0, binding = 0) uniform sampler2D base_texture;

layout(push_constant) uniform CasterPush {
    mat4 mvp;
    vec4 offset;
    vec4 cutout;
} pc;
#endif

void main() {
#ifdef CUTOUT
    float alpha = texture(base_texture, v_uv).a;
    if (pc.cutout.x > 0.5 && alpha < pc.cutout.y) {
        discard;
    }
    if (pc.cutout.x < -0.5 && alpha > pc.cutout.y) {
        discard;
    }
#endif
    // A zero normal would write NaN.
    vec3 n = dot(v_normal, v_normal) > 1e-12 ? normalize(v_normal) : vec3(0.0, 0.0, -1.0);
    out_normal = vec4(n * 0.5 + 0.5, 1.0);
}
