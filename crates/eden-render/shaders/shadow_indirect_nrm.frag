#version 450
#extension GL_EXT_nonuniform_qualifier : require

// `prepass_nrm.frag` for the INDIRECT caster path (`shadow::indirect`): the
// The prepass's normal target, WORLD normal * 0.5 + 0.5, a = 1, for a living
// agent 0.75 (`light_shadow.frag` asks; to all else it is covered). With
// `CUTOUT`, `shadow_indirect_cutout.frag`'s alpha test first, its rule and
// texture read from the draw's record.

layout(location = 0) in vec2 v_uv;
layout(location = 1) flat in uint v_draw;
layout(location = 2) in vec3 v_normal;
layout(location = 3) flat in float v_mark;

layout(location = 0) out vec4 out_normal;

#ifdef CUTOUT
struct CasterData {
    mat4 mvp;
    vec4 offset;
    vec4 cutout;
    uvec4 tex;
    vec4 rot;
};
layout(std430, set = 0, binding = 0) readonly buffer Casters {
    CasterData d[];
} casters;

// The variable-count array: the highest binding.
layout(set = 0, binding = 1) uniform sampler2D cutouts[];
#endif

void main() {
#ifdef CUTOUT
    vec4 cutout = casters.d[v_draw].cutout;
    uint index = casters.d[v_draw].tex.x;
    float alpha = texture(cutouts[nonuniformEXT(index)], v_uv).a;
    if (cutout.x > 0.5 && alpha < cutout.y) {
        discard;
    }
    if (cutout.x < -0.5 && alpha > cutout.y) {
        discard;
    }
#endif
    // A zero normal would write NaN.
    vec3 n = dot(v_normal, v_normal) > 1e-12 ? normalize(v_normal) : vec3(0.0, 0.0, -1.0);
    out_normal = vec4(n * 0.5 + 0.5, v_mark);
}
