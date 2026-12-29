#version 450

// OURS, beyond the client: one of the four blurs of Day and Night's glow
// (`crate::glow`), along one axis of a picture into another of its size.
//
// Source: GWToolbox++ `Windows/GwForever/Shaders/glow_ps.hlsl` (MIT).

layout(location = 0) in vec2 uv;
layout(location = 0) out vec4 colour;

layout(set = 0, binding = 0) uniform sampler2D picture;

layout(push_constant) uniform Push {
    // From one tap to the next, in uv.
    vec2 apart;
    // What the sum is multiplied by.
    float gain;
} push;

// Of the middle and of the four taps on either side of it: 1 together.
const float WEIGHTS[5] = float[5](0.227027, 0.1945946, 0.1216216, 0.054054, 0.016216);

void main() {
    vec3 sum = textureLod(picture, uv, 0.0).rgb * WEIGHTS[0];
    for (int i = 1; i < 5; ++i) {
        vec2 away = push.apart * float(i);
        sum += (textureLod(picture, uv + away, 0.0).rgb + textureLod(picture, uv - away, 0.0).rgb)
            * WEIGHTS[i];
    }
    colour = vec4(sum * push.gain, 1.0);
}
