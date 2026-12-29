#version 450
#extension GL_GOOGLE_include_directive : require

// One separable half of the depth-aware blur, 9 taps
// along `pc.dir`, a tap kept only within the relative view-depth threshold of
// the centre. Writes (ao, depth, ao): the first half's RG target takes
// (ao, depth); the second writes `.b` of the mask alone (write mask B). From a
// half-size input that second half also widens it (`widened`).

layout(set = 0, binding = 0) uniform Gtao {
    mat4 inv_view_proj;
    vec4 right;
    vec4 up;
    vec4 fwd;
    vec4 size; // xy the prepass extent
    vec4 p;
    vec4 q;    // w the relative depth threshold
} ao;

layout(set = 0, binding = 1) uniform sampler2D ao_in;
// The prepass's own depth, at its full size.
layout(set = 0, binding = 2) uniform sampler2D depth_map;

#include "half_size.glsl"

// xy the tap step in texels.
layout(push_constant) uniform BlurPush {
    vec4 dir;
} pc;

layout(location = 0) out vec4 out_ao;

const float WEIGHTS[5] = float[5](0.2270270270, 0.1945945946, 0.1216216216, 0.0540540541,
                                  0.0162162162);

// The weight `k` texels from the middle.
float weight_at(int k) {
    return abs(k) < 5 ? WEIGHTS[abs(k)] : 0.0;
}

// The vertical half from a half-size input, up to `hi`, at this full-size pixel:
// the same taps between the two nearest columns and rows, each kept by the
// pixel's OWN depth (`half_size.glsl`).
float widened(ivec2 hi) {
    ivec2 at = ivec2(gl_FragCoord.xy);
    float d = texelFetch(depth_map, at, 0).r;
    if (d >= 1.0) {
        return 1.0;
    }
    float deep = 1.0 / (ao.inv_view_proj[2][3] * d + ao.inv_view_proj[3][3]);
    // Texel k of the input is the prepass's texel 2k (`gtao.frag`).
    ivec2 base = at / 2;
    ivec2 odd = at & 1;
    vec2 part = vec2(odd) * 0.5;
    float sum = 0.0;
    float wsum = 0.0;
    for (int x = 0; x <= odd.x; ++x) {
        float across = x == 1 ? part.x : 1.0 - part.x;
        for (int k = -4; k <= 4 + odd.y; ++k) {
            vec2 tap = texelFetch(ao_in, clamp(base + ivec2(x, k), ivec2(0), hi), 0).xy;
            if (half_size_fits(tap, deep)) {
                float w = across * mix(weight_at(k), weight_at(k - 1), part.y);
                sum += tap.x * w;
                wsum += w;
            }
        }
    }
    if (wsum > 0.0) {
        return sum / wsum;
    }
    return half_size_closest(ao_in, base, hi, deep);
}

void main() {
    // The input is the prepass extent over `dir.w` (1 or 2), as is what this
    // writes, unless `dir.z` is 2: the full-size mask from a half-size input.
    int s = max(int(pc.dir.w + 0.5), 1);
    ivec2 hi = (ivec2(ao.size.xy) + (s - 1)) / s - 1;
    if (pc.dir.z > 1.5) {
        out_ao = vec4(widened(hi));
        return;
    }
    ivec2 ip = min(ivec2(gl_FragCoord.xy), hi);
    vec2 c = texelFetch(ao_in, ip, 0).xy;
    if (c.y <= 0.0) {
        out_ao = vec4(c, c.x, 0.0);
        return;
    }
    float sum = c.x * WEIGHTS[0];
    float wsum = WEIGHTS[0];
    ivec2 dir = ivec2(pc.dir.xy);
    for (int k = 1; k < 5; ++k) {
        vec2 a = texelFetch(ao_in, clamp(ip + dir * k, ivec2(0), hi), 0).xy;
        vec2 b = texelFetch(ao_in, clamp(ip - dir * k, ivec2(0), hi), 0).xy;
        float wa = (a.y > 0.0 && abs(a.y - c.y) <= ao.q.w * c.y) ? WEIGHTS[k] : 0.0;
        float wb = (b.y > 0.0 && abs(b.y - c.y) <= ao.q.w * c.y) ? WEIGHTS[k] : 0.0;
        sum += a.x * wa + b.x * wb;
        wsum += wa + wb;
    }
    float v = sum / wsum;
    out_ao = vec4(v, c.y, v, 0.0);
}
