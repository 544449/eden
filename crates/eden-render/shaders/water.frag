#version 450
#extension GL_GOOGLE_include_directive : require

// The game's open water, fragment stage: the client's LEGACY water material
//
//     The du/dv map displaces the reflection. The reflection takes the absorption colour
//     and covers by the Fresnel ramp's alpha times that colour's. The tinted pattern lies
//     over it by its alpha, and the haze takes both colour and alpha.
//
// The material blends `SRC_ALPHA / ONE_MINUS_SRC_ALPHA` with an alpha test
// `>= 1/255`, so the rgb is multiplied by the alpha once more at the blend;
// a fragment whose alpha is below 1/255 is discarded.
//
// # THE REFLECTION
//
// Stage 1 is a planar reflection render target that the client draws with a
// mirrored look-at and one clip plane. Eden draws it too (`water::reflect`, a
// mirrored camera): it is bound at binding 4 and sampled while `params.z > 0`.
//
// Without a target the reflection is black, and that is the client's own value,
// not a stand-in: the client clears that target to zero, and skips the whole
// reflection block when the map lacks its reflection feature bit, when the
// water is not rendered, or when the detail slider is at or below 1. With no
// reflection, water reads as its own body colour instead of as sky.
//
// Its cover is NOT zero, and that is the half that still matters -- it is
// `fresnelRamp.a * absorption.a`, the view-angle coverage term, and it is what
// makes water opaque at grazing angles and thin looking straight down. This is
// the ONLY varying input to water's opacity: there is no depth read and no
// scene-depth texture anywhere in the program.
//
// # THE PERTURBATION MAP
//
// Stage 0 -- the signed `V8U8` du/dv map, bound at binding 3 (on technique 1,
// the animated noise frame in its place, 32 frames at 32/3 a second, sampled
// the same way) -- displaces **stage 1**, the reflection, by its signed
// texel (`signed_v8u8`) times `bumpenv_scale * 0.04`. The pattern is not
// displaced on either technique. OURS, the one exception: Eden's weather. While
// it rains, `game_ripples` below rings the surface; the client has no weather,
// and with none falling the surface is the client's, untouched.
//
// # WHAT ELSE THIS DOES NOT DRAW
//
// * **A glitter pass.** The legacy material has one pass, so technique 4
//   draws no sun glitter on a D3D9 device and the water's specular colour
//   reaches nothing. See the lighting note below.
//
// The haze colour IS applied: `water.vert` computes the haze factor (its height
// term at the disc's model-space z, 0), and both the colour `lrp` and the alpha
// fold below read it (THE GAME'S FOG ON WATER).
//
// # THE LIGHTING RULE, AND IT IS THE OPPOSITE OF FOLIAGE'S
//
// Assumed: the client's water is in a light zone of its own that does *not fall
// back to the default zone*. So water sees the environment sun and **not one
// point light**, where props and foliage fall through to the default zone and
// pick up every map point light and torch whose `[pos +- far]` box overlaps
// them.
//
// In this program that rule is not a term to be weighted -- it is the reason
// **there is no lighting input in this file at all**. The sun's colour reaches
// water through the specular colour, `specular_intensity * sunRGB`, and through
// nothing else, and the legacy material's one pass does not read it. So the
// client's water is literally unlit on a D3D9 device. A water shader that took
// a light rig would be wrong in a way that looks deliberate; there is nowhere
// here for a point light to arrive.

layout(location = 0) in vec3 v_rel;
// The game's fog factor. 1 = clear, 0 = fully fogged. Clamped HERE, not in the
// vertex stage; `water.vert` carries why.
layout(location = 1) in float v_fog;
// The Fresnel ramp coordinate of the still surface (`water.vert`).
layout(location = 2) in float v_ramp;

#ifdef GAME_WATER_DEPTH
// OURS: `water_depth.frag.spv` and `water_day_depth.frag.spv`, the water that
// knows its depth (`water::depth`). The second output is what comes through,
// by colour, and the blend does not multiply the first.
layout(location = 0, index = 0) out vec4 colour;
layout(location = 0, index = 1) out vec4 behind;
#ifdef GAME_DAY
#define GAME_WATER_GROUND_SET 2
#else
#define GAME_WATER_GROUND_SET 1
#endif
#include "water_depth.glsl"
#else
layout(location = 0) out vec4 colour;
#endif

// The two authored colours. They are per-map, not per-frame, so they sit in a
// uniform buffer the pass rewrites on demand rather than in the push block --
// the same shape `SkyPass::set_ramp` uses for the sky's textures. They are
// already divided by 255, and both arrive here in straight RGBA: the record's
// B,G,R,A byte order is undone on the caller's side of the seam.
layout(set = 0, binding = 0) uniform Shading {
    // The BODY colour: it tints the pattern texture, i.e. the water itself.
    vec4 pattern;
    // The REFLECTION tint, whose `.w` is the Fresnel coverage scale. The client
    // clamps that alpha to `[1, 254]/255` before upload, so fully opaque and
    // fully transparent absorption are both unreachable; the caller does that
    // clamp, because it owns the authored bytes.
    vec4 absorption;
    // The game's haze operands: `f = z_view * x + y`, clamped, **1 = clear**. `zw`
    // unused. `[0, 1]` is fog off -- the client's own constant -- so water with
    // no haze set draws exactly as it did before fog existed. Read by
    // `water.vert`, which needs it before the interpolation.
    vec4 fog_params;
    // The haze colour in rgb. Must be the same `MapSky::haze_color` the other
    // three passes get -- `scene_haze` owns why. w: the horizon
    // (`haze_colour.glsl`).
    vec4 fog_colour;
    // x: (OURS) the rain falling now, 0..1 (`game_ripples`); 0 while dry.
    vec4 rain;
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

layout(set = 0, binding = 1) uniform sampler2D pattern_map;
layout(set = 0, binding = 2) uniform sampler2D fresnel_ramp;
// Stage 0, the du/dv perturbation (`texbem`), and t1's source: the
// mirrored-camera target (`water::reflect`).
layout(set = 0, binding = 3) uniform sampler2D perturb_map;
layout(set = 0, binding = 4) uniform sampler2D reflection_map;
layout(set = 0, binding = 5) uniform sampler3D air_volume_map;

// The SAME block the vertex stage declares, field for field.
layout(push_constant) uniform Push {
    mat4 view_proj;
    vec4 cam;
    vec4 anim;
    vec4 params;
    vec4 params2;
} push;

// The client's water scale constants: the pattern's speed and scale, the
// perturb layer's speed and scale (technique 1's fixed 0.001), the bump-env
// scale.
const float PATTERN_ANIM_SPEED = 0.01;
const float PATTERN_TEX_SCALE = 0.00025;
const float PERTURB_ANIM_SPEED = 0.02;
const float PERTURB_TEX_SCALE = 0.0005;
const float PERTURB_TEX_SCALE_T1 = 0.001;
const float BUMPENV_SCALE = 0.04;
// The material's alpha test reference, 1/255.
const float ALPHA_TEST_MIN = 1.0 / 255.0;

// OURS: the rain's rings, the puddles' (`game_ripples`, gated by the rain's
// `rate` as the puddles' are). The hash is `surface.glsl`'s, copied: that file
// declares the surface bindings.
float game_hash12(vec2 p) {
    vec3 p3 = fract(vec3(p.xyx) * 0.1031);
    p3 += dot(p3, p3.yzx + 33.33);
    return fract((p3.x + p3.y) * p3.z);
}

#include "rain_rings.glsl"

// How far the rings bend the reflection, screen uv per unit of slope
// (`untuned`).
const float RAIN_REFLECT = 0.02;

// A `V8U8` texel (stage 0), read through an unsigned view, as the signed pair
// the client's bump mapping applies: each byte less 128, over 127, kept in [-1,
// 1].
vec2 signed_v8u8(vec2 unorm) {
    vec2 byte_value = unorm * 255.0;
    return clamp((byte_value - 128.0) / 127.0, vec2(-1.0), vec2(1.0));
}

#ifdef GAME_DAY
// OURS: `water_day.frag.spv`, the water of Day and Night (`water::day`): the
// client's with more on it. Its alpha is the client's.
#include "day_water.glsl"

layout(set = 1, binding = 0) uniform Day {
    DayWater day;
};
// The sheet the sky's clouds are drawn from.
layout(set = 1, binding = 1) uniform sampler2D day_clouds;
#endif

void main() {
    // World XY. `v_rel` is `world - camera`, so this recovers the world
    // position the client's pattern transform sees -- recovered rather than
    // interpolated, because interpolating a large world coordinate is the
    // precision loss the vertex stage went out of its way to avoid.
    vec2 surface_xy = v_rel.xy + push.cam.xy;

    // The pattern scroll is ADDED along the flow direction (and the
    // perturbation layer's SUBTRACTED, which is what makes the two slide across
    // each other rather than move as one sheet).
    vec2 pattern_coord = surface_xy * (push.params.x * PATTERN_TEX_SCALE)
        + push.anim.xy * (push.anim.z * PATTERN_ANIM_SPEED * push.anim.w);

    // Stage 0: the perturbation layer, scrolling against the flow from
    // technique 2, shifts the REFLECTION lookup (stage 1) in screen space by
    // its signed texel times the bump-env matrix. A zero scale (no layer bound)
    // leaves it where it was. The pattern is not displaced.
    bool moving = push.params2.w > 1.5;
    float perturb_scale = push.params2.x * (moving ? PERTURB_TEX_SCALE : PERTURB_TEX_SCALE_T1);
    float perturb_scroll = moving ? push.anim.z * PERTURB_ANIM_SPEED * push.params2.y : 0.0;
    vec2 perturb_coord = surface_xy * perturb_scale - push.anim.xy * perturb_scroll;
#ifdef GAME_DAY
    DayWaterSurface surface = day_water_surface(
        day, perturb_map, perturb_coord, signed_v8u8(texture(perturb_map, perturb_coord).rg),
        push.cam.xyz + v_rel, 1.0 / gl_FragCoord.w);
    vec2 reflect_shift = surface.mirror_slope * (push.params2.z * BUMPENV_SCALE);
#else
    vec2 reflect_shift = signed_v8u8(texture(perturb_map, perturb_coord).rg)
        * (push.params2.z * BUMPENV_SCALE);
#endif

    // OURS: while it rains, the puddles' rings tilt the surface: they
    // bend the reflection and the Fresnel term. Faded as the puddles' are,
    // where a ring is under ~2 px and with distance; the footprint taken here
    // in uniform control flow. Dry (`rain.x` 0): the client's water.
    float rain = shading.rain.x;
    vec2 ripple_uv = surface_xy / 40.0;
    vec2 ripple_px = fwidth(ripple_uv);
    float ripple_fade = (1.0 - smoothstep(0.05, 0.1, max(ripple_px.x, ripple_px.y)))
        * (1.0 - smoothstep(1500.0, 3000.0, length(v_rel)));
    vec2 rings = vec2(0.0);
    if (rain > 0.0 && ripple_fade > 0.0) {
        float rate = clamp(rain, 0.0, 1.0);
        rings = game_ripples(ripple_uv, push.anim.z, rate) * 0.35
            * mix(RIPPLE_STRENGTH_MIN, 1.0, rate) * ripple_fade;
        reflect_shift += rings * RAIN_REFLECT;
    }

    // Stage 2's coordinate: the surface normal's share of the unit view ray, times the
    // Fresnel constant. The game's up is `-Z`, so in this eye->fragment frame the still
    // surface's normal is +Z, and looking straight down gives a large POSITIVE
    // `v_rel.z`. While it rains the rings tilt that normal. The ramp's rows are all
    // alike, so it is read on its diagonal. The still surface's share comes per vertex,
    // as the client computes it; the rings add their own per pixel.
    float ramp_u = v_ramp;
    if (rain > 0.0) {
        vec3 view_ray = normalize(v_rel);
        ramp_u += (dot(view_ray, normalize(vec3(-rings, 1.0))) - view_ray.z) * push.params.y;
    }
    float fresnel = texture(fresnel_ramp, vec2(ramp_u)).a;

    // The two layers as (colour, cover). Stage 3, the tinted pattern: the
    // water's own colour.
    vec4 body = texture(pattern_map, pattern_coord) * shading.pattern;
    // Stage 1, the reflection tinted by the absorption colour: the
    // mirrored-camera target at this pixel, flipped vertically (the mirrored
    // LookAt keeps its up) and shifted by stage 0; the client's cleared black
    // without a target. Its cover is the Fresnel alpha times that colour's, and
    // its colour is premultiplied by that cover.
    vec4 mirror = vec4(vec3(0.0), fresnel * shading.absorption.a);
    if (push.params.z > 0.0) {
        vec2 screen = gl_FragCoord.xy * push.params.zw;
        vec2 lookup = vec2(screen.x, 1.0 - screen.y) + reflect_shift;
        mirror.rgb = texture(reflection_map, lookup).rgb * shading.absorption.rgb;
    }
#ifdef GAME_DAY
    float mirror_green = mirror.g;
#endif
    mirror.rgb *= mirror.a;

    // The body over the reflection by its cover.
    vec3 rgb = mix(mirror.rgb, body.rgb, body.a);

    // ======= THE GAME'S FOG ON WATER, AND IT IS APPLIED TWICE ======================
    //
    // The client applies the fog in two places, and reproducing only the colour
    // half gives fogged water that stayed as TRANSPARENT as clear water.
    //
    //   1. The ALPHA fold, `a = 1 - a*fog`. Folded into the coverage product
    //      below, so fully fogged water is fully OPAQUE haze. Without it,
    //      distant sea keeps its Fresnel transparency and the terrain shows
    //      through the haze that should have hidden it.
    //   2. The COLOUR lerp toward the haze colour.
    //
    // `v_fog` arrives clamped per vertex (`water.vert`), as the client's does;
    // the interpolant of clamped values stays in [0, 1].
    float fog = v_fog;
    // What each layer lets through, multiplied, then the fog's fold.
    float see_through = (1.0 - body.a) * (1.0 - mirror.a);
    float alpha = 1.0 - see_through * fog;
#ifdef GAME_WATER_DEPTH
    vec3 through = water_through(surface_xy, push.cam.w, v_rel, body.a, mirror.a) * fog;
    // What lies on the water, foam and rings: not under the shore's fade.
    vec3 afloat = vec3(0.0);
#endif
#ifdef GAME_DAY
    rgb = day_water(day, surface, pattern_map, day_clouds, pattern_coord, vec4(rgb, alpha),
                    mirror_green, mirror.a, texture(pattern_map, pattern_coord).a, body.a, v_rel);
#ifdef GAME_WATER_DEPTH
    afloat = day_water_afloat * fog;
#endif
#endif
    rgb = mix(haze_here(shading.fog_colour, shading.fog_params), rgb, fog);
    // OURS: the water is drawn after the air fog's apply,
    // so it fogs itself at its own depth, as the haze above: the colour toward
    // the fog's light and the alpha folded, so fully fogged water is opaque
    // fog. Off (`air_eye.w` 0): `(1, 0)`, exactly as before.
    if (shading.air_volume.x > 0.0) {
        // From the froxel volume, as the shore and the hills behind have it.
        vec4 air = air_volume_at(air_volume_map, gl_FragCoord.xy, 1.0 / gl_FragCoord.w,
                                 shading.air_volume);
        alpha = 1.0 - (1.0 - alpha) * air.a;
#ifdef GAME_WATER_DEPTH
        through *= air.a;
        afloat *= air.a;
#endif
        rgb = rgb * air.a + air.rgb;
    } else if (shading.air_eye.w > 0.5) {
        vec2 air = air_vertex(shading.air_eye.xyz + v_rel, shading.air_eye, shading.air_terms,
                              shading.air_colour, shading.air_sun_dir, shading.air_wind);
        alpha = 1.0 - (1.0 - alpha) * air.x;
#ifdef GAME_WATER_DEPTH
        through *= air.x;
        afloat *= air.x;
#endif
        rgb = rgb * air.x + air_light(shading.air_colour, shading.air_sun, air.y) * (1.0 - air.x);
    }

    // One colour for all four passes --
    // `eden_cli::map_frame::scene_haze` owns why.
    // The material's alpha test, `GREATEREQUAL 1` on the byte: a fragment
    // under 1/255 is discarded (`water::ALPHA_TEST_MIN`).
#ifdef GAME_WATER_DEPTH
    // As strong as the client's blend makes it, however shallow the water.
    afloat *= alpha;
    alpha = max(1.0 - min(through.r, min(through.g, through.b)),
        max(afloat.r, max(afloat.g, afloat.b)));
#endif
    if (alpha < ALPHA_TEST_MIN) {
        discard;
    }
#ifdef GAME_WATER_DEPTH
    colour = vec4(rgb * (1.0 - through) + afloat, alpha);
    behind = vec4(through, 1.0);
#else
    colour = vec4(rgb, alpha);
#endif
}
