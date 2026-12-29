// OURS, beyond the client: where a pixel of the camera prepass stands, for the
// stages of Day and Night that read it. The includer declares a uniform block
// `air` before it, with
//
//     vec4 right; vec4 down; vec4 ahead;
//
// The view ray of a point of the picture (-1 to 1) is `ahead + x * right
// + y * down`, one unit deep, Z up. A depth `d` is `right.w / (d - down.w)`
// deep.

// The camera prepass: the solid world, 1 where there is only sky. Then the
// see-through parts' own, as large.
layout(set = 0, binding = 1) uniform sampler2D scene_depth;
layout(set = 0, binding = 4) uniform sampler2D cloth_depth;

// The depth of what the picture shows at `texel`: cloth is a surface too.
float depth_at(ivec2 texel) {
    return min(texelFetch(scene_depth, texel, 0).r, texelFetch(cloth_depth, texel, 0).r);
}

// How deep a depth lies along the view; the sky is as far as anything gets.
float deep_of(float depth) {
    float deep = depth < 1.0 ? air.right.w / (depth - air.down.w) : 60000.0;
    return clamp(deep, 0.0, 60000.0);
}

// The point seen at `at`, `deep` along the view, from the camera.
vec3 place_of(vec2 at, float deep) {
    vec2 p = at * 2.0 - 1.0;
    return (air.ahead.xyz + p.x * air.right.xyz + p.y * air.down.xyz) * deep;
}
