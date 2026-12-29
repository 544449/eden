#version 450

// The game's shore foam, fragment stage. The client's values:
//
// * TWO LAYERS per chain. P is the reciprocal of the chain's rate (0 for a
//   zero rate). Layer A: phase fract(t / P), uTrans 0; layer B: phase
//   fract((t + P/2) / P), uTrans -0.65. P == 0 is a still chain at phase
//   0.5 on both, which the envelope turns into vTrans 0.0625 and alpha 229:
//   layer A at (0, 0.0625), layer B at (-0.65, 0.0625).
// * Envelope: p < 0.5: crest = sin(p*pi), a = (2p)^8 * 0.4 + 0.5; else
//   crest = cos((p-0.5)*pi*0.5), a = cos((p-0.5)*pi) * 0.9.
//   vTrans = crest * 1.0625 - 1; the alpha byte is floor(clamp(a*255, 0, 255)).
// * uv' = uv + (uTrans, vTrans). The ribbon's water edge is v = 1, its land
//   edge v = 0. V is CLAMPED (texture flags bit 0x100; shore.rs
//   foam_address), so v' < 0 reads the foam's alpha-0 row 0.
// * Material: texture op 7 (SRCALPHA / INVSRCALPHA, alpha test >= 1),
//   material flags 0x40, sort band 6. The client has a two-stage form and a
//   one-stage fallback; both sample and blend the same, and Eden draws one
//   form: per layer rgb = tex.rgb * vcol.rgb * tint, a = tex.a * vcol.a * env.
//
// The two layers are folded into one straight-alpha output that
// SRC_ALPHA / ONE_MINUS_SRC_ALPHA composites to B over (A over dst), exactly.
//
// THE FOAM RECEIVES THE SUN SHADOW, AND THAT IS NOT THE CLIENT (OURS, default ON
// at strength 0.5). The client's tint is one flat colour, `ambient + sun * dir.z`
// (its shore lighting set); here the sun share is scaled by `mix(1, shadow,
// strength)`. The client-accurate picture is BAKED: the map is inactive there,
// `game_sun_shadow` is 1 and the tint is the flat one, exactly.

#extension GL_GOOGLE_include_directive : require

layout(location = 0) in vec4 v_colour;
layout(location = 1) in vec2 v_uv;
layout(location = 2) in float v_fog;
layout(location = 3) in vec3 v_world;

layout(location = 0) out vec4 out_colour;

layout(push_constant) uniform Push {
    mat4 view_proj;
    vec4 cam;
    vec4 anim;
} push;

layout(set = 0, binding = 0) uniform Shading {
    vec4 tint;
    vec4 fog_params;
    vec4 fog_colour;
    // rgb: the tint's ambient share. w: the foam shadow strength.
    vec4 ambient;
    // OURS: the air's fog (`water::AIR_FLOATS`, written
    // each frame; zero is off): `air_fog.glsl`'s terms, the eye's `w` 1 on.
    vec4 air_eye;
    vec4 air_terms;
    vec4 air_colour;
    vec4 air_sun_dir;
    vec4 air_sun;
    vec4 air_wind;
    // Where the froxel volume is read (`air_volume_at`), `x` 0 without one.
    vec4 air_volume;
} shading;

#include "air_fog.glsl"
#include "haze_colour.glsl"

layout(set = 0, binding = 1) uniform sampler2D foam;
layout(set = 0, binding = 5) uniform sampler3D air_volume_map;

#define GAME_SHADOW_SET 0
#define GAME_SHADOW_PARAMS_BINDING 2
#define GAME_SHADOW_MAP_BINDING 3
#include "shadow_sample.glsl"

const float PI = 3.1415927;

float envelope(float p, out float crest) {
    if (p < 0.5) {
        crest = sin(p * PI);
        float q = (p + p) * (p + p);
        q = q * q;
        return q * q * 0.4 + 0.5;
    }
    float h = (p - 0.5) * PI;
    crest = cos(h * 0.5);
    return cos(h) * 0.9;
}

// One layer's straight colour and alpha, after the alpha test.
vec4 layer(float phase, float u_shift, vec3 tint) {
    float crest;
    float a = envelope(phase, crest);
    float env = floor(clamp(a * 255.0, 0.0, 255.0)) / 255.0;
    vec4 texel = texture(foam, v_uv + vec2(u_shift, crest * 1.0625 - 1.0));
    float alpha = texel.a * v_colour.a * env;
    // ALPHAREF 0x01, GEQUAL.
    alpha = alpha * 255.0 >= 1.0 ? alpha : 0.0;
    return vec4(texel.rgb * v_colour.rgb * tint, alpha);
}

void main() {
    float t = push.anim.x;
    float period = push.anim.y;
    float phase_a = period != 0.0 ? fract(t / period) : 0.5;
    float phase_b = period != 0.0 ? fract((t + period * 0.5) / period) : 0.5;
    // The sun share is what the tint holds above its ambient share.
    vec3 ambient = shading.ambient.rgb;
    float shade = mix(1.0, game_sun_shadow(v_world), shading.ambient.w);
    vec3 tint = ambient + (shading.tint.rgb - ambient) * shade;
    vec4 a = layer(phase_a, 0.0, tint);
    vec4 b = layer(phase_b, -0.65, tint);

    float alpha = a.a + b.a - a.a * b.a;
    vec3 rgb = alpha > 0.0 ? (b.rgb * b.a + a.rgb * a.a * (1.0 - b.a)) / alpha : vec3(0.0);
    // Blended, so it fades toward the haze like the world beside it.
    rgb = mix(haze_here(shading.fog_colour, shading.fog_params), rgb, clamp(v_fog, 0.0, 1.0));
    // OURS: drawn after the air fog's apply, so it fogs
    // itself at its own depth toward the fog's light. Off: unchanged.
    if (shading.air_volume.x > 0.0) {
        vec4 air = air_volume_at(air_volume_map, gl_FragCoord.xy, 1.0 / gl_FragCoord.w,
                                 shading.air_volume);
        rgb = rgb * air.a + air.rgb;
    } else {
        vec2 air = air_vertex(v_world, shading.air_eye, shading.air_terms, shading.air_colour,
                              shading.air_sun_dir, shading.air_wind);
        rgb = rgb * air.x
            + air_light(shading.air_colour, shading.air_sun, air.y) * (1.0 - air.x);
    }
    out_colour = vec4(rgb, alpha);
}
