#version 450

// The OIT composite, drawn SRCALPHA/INVSRCALPHA over the scene: the weighted
// average colour at 1 - revealage.
layout(set = 0, binding = 0) uniform sampler2D accum;
layout(set = 0, binding = 1) uniform sampler2D reveal;

layout(location = 0) out vec4 colour;

void main() {
    // A texel load as a sample at the texel's centre (the set's
    // sampler is nearest): vulkano 0.35.2 reflects no read for OpImageFetch,
    // so with texelFetch its barrier never ordered the pair's layout
    // transition before this pass (the symptom: 8x8 dark tiles).
    vec2 at = gl_FragCoord.xy / vec2(textureSize(reveal, 0));
    float r = textureLod(reveal, at, 0.0).r;
    // Nothing accumulated here: leave the scene untouched.
    if (r >= 0.9999) {
        discard;
    }
    vec4 a = textureLod(accum, at, 0.0);
    colour = vec4(a.rgb / max(a.a, 1e-5), 1.0 - r);
}
