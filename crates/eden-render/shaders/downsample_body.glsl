// OURS, beyond the client: the render scale's downsample from the
// world's own image into the frame, before the UI. Four bilinear taps a
// quarter of a frame pixel either side of the pixel's centre: at 2x each tap
// lands on one source texel's centre (an exact 2x2 box), at 1.5x the taps
// cover the 1.5-texel footprint. `tap` 0 is a 1:1 copy (MSAA's own resolve
// image under refraction). Drawn with `fxaa.vert`'s full-screen triangle.
//
// The client's tint combines: the desaturate combine mixes the frame toward
// its luminance, `mix(lum, frame, s)`; with `tint.a > 0`
// the tint combine then blends a multiply and a screen by
// `tint.rgb`, weighted by lum², and mixes that in by `tint.a`. The bloom term
// of both is Eden's post grey, drawn before (`post.rs`).
//
// Included by `downsample.frag` and `day_finish.frag`. The second defines
// `FINISH_PUSH`, its members after the shared push constants, and `FINISH`,
// what it does to the scene's colour before the tint.

layout(location = 0) in vec2 uv;
layout(location = 0) out vec4 colour;

layout(set = 0, binding = 0) uniform sampler2D world;

layout(push_constant) uniform Push {
    // A quarter of one frame pixel, in uv (0: a copy).
    vec2 tap;
    // The post saturation (`B · 0.98 + 0.008`); 1 with `tint.a` 0: none.
    float saturation;
    float pad;
    // The post tint colour: the live colour and A (0: desaturation alone).
    vec4 tint;
#ifdef FINISH_PUSH
    FINISH_PUSH
#endif
} push;

// The tint combines' luminance weights.
const vec3 LUMINANCE = vec3(0.2125, 0.7154, 0.0721);

void main() {
    vec2 t = push.tap;
    colour = 0.25 * (texture(world, uv + vec2(-t.x, -t.y))
        + texture(world, uv + vec2(t.x, -t.y))
        + texture(world, uv + vec2(-t.x, t.y))
        + texture(world, uv + t));
#ifdef FINISH
    colour.rgb = FINISH(colour.rgb);
#endif
    // Uniform; with no tint the copy and downsample stay bit-exact.
    if (push.saturation < 1.0 || push.tint.a > 0.0) {
        // The luminance.
        float lum = dot(colour.rgb, LUMINANCE);
        // Toward it by the saturation.
        vec3 s = mix(vec3(lum), colour.rgb, clamp(push.saturation, 0.0, 1.0));
        if (push.tint.a > 0.0) {
            vec3 c = clamp(push.tint.rgb, 0.0, 1.0);
            // The weight: luminance squared.
            float w = lum * lum;
            // Multiply by the tint in the darks, screen with it in the lights.
            vec3 tinted = mix(s * c, 1.0 - (1.0 - s) * (1.0 - c), w);
            // Mixed in by the tint's alpha.
            s = mix(s, tinted, clamp(push.tint.a, 0.0, 1.0));
        }
        colour.rgb = s;
    }
}
