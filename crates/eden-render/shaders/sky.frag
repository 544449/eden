#version 450
#ifdef GAME_DAY
#extension GL_GOOGLE_include_directive : require
#endif

// The sky shell, fragment stage: the client's atmosphere material for ONE
// sky computes
//
//     colour = mix(ramp * ramp.a, cloud, cloud.a)
//
// so the ramp, premultiplied by its own alpha, is the base and the cloud is
// layered over it by the cloud's alpha. Getting that order backwards puts the
// clouds underneath the sky.
//
// THE FOG TERM IS THE SKY'S CONTINUITY WITH THE WORLD, not an effect:
//
//     colour.rgb = mix(haze colour, colour.rgb, clamp(v_fog, 0, 1))
//
// so the convention is **1 = clear, 0 = fully fogged**, and the colour is
// `haze.color` -- the same colour distant terrain fogs to. At the shell's
// bottom rim the vertex weight is 1.0, so the factor is the negated haze bias
// and the sky IS the haze colour there. That is how the client guarantees no
// seam at the horizon.
//
// WHAT IS IN THE TWO SAMPLERS. The map's own elevation ramp and cloud layer,
// resolved out of the archive by `eden_client::map_content::sky` -- the `sky` string
// indices address the `Environment` chunk's variant-1 sibling, whose entries
// are encoded file ids rather than filenames.
//
// When a name is absent the client does not skip the pass: it substitutes a 1x1
// solid texture, transparent black, per slot, and `SkyPass` binds exactly that.
// With both slots at the fallback the ramp term is `0 * 0` and the cloud
// contributes nothing at `alpha = 0`, so the output is the fog blend alone: the
// haze colour at the horizon falling to black at the zenith.

layout(location = 0) in vec2 v_uv_ramp;
layout(location = 1) in vec2 v_uv_cloud;
layout(location = 2) in float v_fog;
#ifdef GAME_DAY
layout(location = 3) in vec3 v_from_eye;
#include "sky_tint.glsl"
#include "day_noise.glsl"
#endif

layout(location = 0) out vec4 colour;

layout(set = 0, binding = 0) uniform sampler2D ramp;
layout(set = 0, binding = 1) uniform sampler2D cloud;
// The second sky's ramp and cloud layer (the sky selection's
// lighter selection; transparent black with one sky).
layout(set = 0, binding = 2) uniform sampler2D ramp_b;
layout(set = 0, binding = 3) uniform sampler2D cloud_b;

// The SAME block the vertex stage declares, field for field.
// `haze_color.w` = the first sky's blend weight (1 with one sky).
layout(push_constant) uniform Push {
    mat4 view_proj;
    vec4 sky;
    vec4 haze_color;
} push;

void main() {
    // Two skies blended by the first one's weight `w`: each cloud premultiplied
    // by its alpha (colour only), each ramp by its alpha (alpha too), cloud =
    // mix(b, a, w), ramp = mix(b, a, w), then the cloud over the ramp,
    // premultiplied: ramp * (1 - cloud.a) + cloud. At w = 1 its rgb is the
    // one-sky formula above.
    float w = push.haze_color.w;
    vec4 r = texture(ramp, v_uv_ramp);
    vec4 c = texture(cloud, v_uv_cloud);
    vec4 rb = texture(ramp_b, v_uv_ramp);
    vec4 cb = texture(cloud_b, v_uv_cloud);
    vec4 cloud_pm = mix(vec4(cb.rgb * cb.a, cb.a), vec4(c.rgb * c.a, c.a), w);
#ifdef GAME_DAY
    cloud_pm *= day.keep.x;
#endif
    vec4 ramp_pm = mix(rb * rb.a, r * r.a, w);
    vec3 lit = ramp_pm.rgb * (1.0 - cloud_pm.a) + cloud_pm.rgb;

    // Alpha is 1.0 because this pass does not blend: the atmosphere shell's
    // material flags word is `0xc0`, which selects no blending at all. The
    // client's own material leaves a premultiplied alpha in its output and the
    // fixed-function stage discards it; writing 1.0 here is the same result
    // with nothing to mislead a later reader.
#ifdef GAME_DAY
    vec3 tint = day_tint(v_from_eye);
    // A dark sky has few steps: the noise hides them.
    float dither = (day_hash(floor(gl_FragCoord.xy)) - 0.5) / 255.0;
    colour = vec4(mix(day_haze(push.haze_color.rgb, tint), day_tinted(lit, tint), clamp(v_fog, 0.0, 1.0))
        + dither, 1.0);
#else
    colour = vec4(mix(push.haze_color.rgb, lit, clamp(v_fog, 0.0, 1.0)), 1.0);
#endif
}
