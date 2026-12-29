#version 450

// OURS, beyond the client: the depth that Day and Night's glow is drawn
// behind (`crate::glow`), from the camera prepass. The farthest of the pixels
// under a texel: a light that lies on the ground is not cut by it.

// The prepass, and the see-through parts' own, as large; under a nearest
// sampler. The nearer of the two is the pixel's.
layout(set = 0, binding = 0) uniform sampler2D prepass;
layout(set = 0, binding = 1) uniform sampler2D cloth;

layout(push_constant) uniform Push {
    // Prepass pixels under a texel.
    vec2 under;
} push;

void main() {
    vec2 corner = floor(gl_FragCoord.xy) * push.under;
    vec2 size = vec2(textureSize(prepass, 0));
    float farthest = 0.0;
    for (int i = 0; i < 16; ++i) {
        vec2 at = (corner + (vec2(i & 3, i >> 2) + 0.5) * 0.25 * push.under) / size;
        float nearer = min(textureLod(prepass, at, 0.0).r, textureLod(cloth, at, 0.0).r);
        farthest = max(farthest, nearer);
    }
    gl_FragDepth = farthest;
}
