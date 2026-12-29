#version 450
#extension GL_GOOGLE_include_directive : require

// OURS, beyond the client: what Day and Night draws on the map's own sky: a
// sun or a moon, the stars and the northern lights (`day_stars.glsl`) under
// its clouds (`day_clouds.glsl`). Premultiplied, over the client's atmosphere.
//
// The clouds are lit at the map's own time, as its sky is painted, and take
// the tint of the hour with it; the rest is of the hour. The weather's grey,
// dust and haze come over all of it.
//
// It fades out below the horizon.
//
// The `GAME_PAINTED` build draws the same before a sky of its own, in the
// place of all of the map's: opaque, the clouds of the hour too, and below the
// horizon the colour the ground's fog ends in. It fills its pixels: the
// water's reflection keeps its last picture under them.
//
// Source: GWToolbox++ `Windows/GwForever/Shaders/sky.hlsli` (MIT).

#include "day_clouds.glsl"
#include "day_stars.glsl"
#include "day_tinted.glsl"

layout(location = 0) in vec3 ray;
layout(location = 0) out vec4 out_colour;

// `eden_client::day_night::sky` computes the numbers.
layout(set = 0, binding = 0) uniform Sky {
    // The first's w: a pixel's width in the picture's plane at distance 1.
    vec4 view[3];
    // The hour's tint at the horizon, over it, overhead (`sky_tint.glsl`).
    vec4 tint[3];
    // Toward the light; w: 0 under the horizon.
    vec4 light;
    // Dawn, day, dusk, night.
    vec4 phase;
    // The same two at the map's own time.
    vec4 cloud_light;
    vec4 cloud_phase;
    // The sun's or the moon's colour, how much the clouds let through.
    vec4 source;
    // The colour far clouds take on; w: 0 without a sun and a moon.
    vec4 horizon;
    // The fog's colour at the horizon; w: how far the sky goes toward it.
    vec4 rim;
    // Dust in the air at a brightness of 1; w: how much.
    vec4 dust;
    // How far the colours go toward grey, how far the clouds, the stars and
    // the northern lights have come in (0: the images hold nothing).
    vec4 weather;
    // No opacity: no clouds.
    DayClouds clouds;
    DayStars stars;
#ifdef GAME_PAINTED
    // The painted sky; `eden_client::day_night::sky::PaintedSky` has the same
    // for the fog. A colour and how much of it, unless named otherwise.
    vec4 air;
    vec4 pearl;
    // w: the strength of the style.
    vec4 overhead;
    vec4 local_rim;
    vec4 lamp;
    vec4 belt;
    vec4 air_day;
    vec4 air_night;
    vec4 region_rim;
    // The region's share, how much the light's direction counts.
    vec4 options;
#endif
} sky;

layout(set = 0, binding = 1) uniform sampler2D cloud_sheet;
layout(set = 0, binding = 2) uniform sampler2D cloud_variants;
layout(set = 0, binding = 3) uniform sampler2D star_dome;
layout(set = 0, binding = 4) uniform sampler2D curtains;

const float DISC_OUTER = 0.000135;
const float DISC_INNER = 0.000105;

// `c` is multiplied by how much it covers, `alpha`.
vec3 weathered(vec3 c, float alpha) {
    const vec3 LUMA = vec3(0.2126, 0.7152, 0.0722);
    c = mix(c, vec3(dot(c, LUMA)), sky.weather.x);
    c = mix(c, sky.dust.rgb * dot(c, LUMA), sky.dust.w);
    return mix(c, sky.rim.rgb * alpha, sky.rim.w);
}

#ifdef GAME_PAINTED
// The painted sky at height `h`, `toward` the light (a cosine); `horizon`: its
// colour there.
vec3 painted(float h, float toward, out vec3 horizon) {
    float warmth = clamp(sky.phase.x + sky.phase.z, 0.0, 1.0);
    float night = sky.phase.w;
    float twilight = warmth * (1.0 - night);
    float toward_light = clamp(toward, 0.0, 1.0);

    float facing = clamp(0.5 + 0.5 * toward * sky.options.y, 0.0, 1.0);
    vec3 dusk_air = mix(vec3(0.79, 0.48, 0.62), vec3(1.0, 0.705, 0.45), facing);
    vec3 air = mix(mix(sky.air_day.rgb, dusk_air, warmth * 0.88), sky.air_night.rgb, night);
    horizon = mix(sky.air.rgb, air, sky.air.w);
    horizon = mix(horizon, sky.pearl.rgb, sky.pearl.w);
    horizon = mix(horizon, sky.local_rim.rgb, sky.local_rim.w);

    float gradient = mix(smoothstep(0.015, 0.84, h), smoothstep(0.0, 0.54, h), night);
    float style = sky.overhead.w;
    float belt = 4.0 * gradient * (1.0 - gradient);
    vec3 c = mix(horizon, sky.overhead.rgb, gradient);
    vec3 apricot = mix(vec3(0.65, 0.255, 0.536), vec3(1.0, 0.476, 0.32),
        toward_light * toward_light * sky.light.w);
    c = mix(c, apricot, style * twilight * belt * 0.54);
    c += style * belt * sky.belt.rgb;
    c += style * gradient * twilight * vec3(0.061, -0.045, 0.077);
    c += sky.lamp.rgb * (sky.options.x * sky.region_rim.w * exp2(-h * 7.5) * sky.lamp.w)
        * (1.0 - clamp(c, 0.0, 1.0));
    return c;
}
#endif

void main() {
    vec3 dir = normalize(ray);
    float h = clamp(dir.z, 0.0, 1.0);
    float toward = dot(dir, sky.light.xyz);
    float night = sky.phase.w;
    float shown = sky.horizon.w;

    // The sun or the moon, and the light around it.
    float d = 1.0 - clamp(toward, 0.0, 1.0);
    float disc = (1.0 - smoothstep(DISC_INNER, DISC_OUTER, d))
        * smoothstep(-0.0095, -0.0065, dir.z) * shown;
    float halo = (exp2(-d * 44.0) * 0.17 + exp2(-d * 620.0) * 0.32) * shown;
    float surface = day_moon_face(sky.stars, dir, sky.light.xyz, d);
    float beam = sky.source.w;
    vec3 lights = day_moon_glow(sky.stars, d) * shown;
#ifdef GAME_PAINTED
    vec3 horizon;
    lights += painted(h, toward, horizon);
#else
    vec3 horizon = sky.horizon.rgb;
#endif
    lights += sky.source.rgb * (halo * (1.0 - 0.5 * night) * (0.37 + 0.63 * beam)
        + disc * surface * (0.24 + 0.76 * beam)) * sky.light.w;

    // What the images draw. The conditions are the same for every pixel:
    // `day_stars` takes derivatives.
    vec4 clouds = vec4(0.0);
    float fade = sky.weather.y;
    if (fade > 0.0) {
        if (night > 0.0) {
            vec3 full = day_stars(sky.stars, star_dome, lights, dir, sky.light, night, disc);
            full = day_aurora(sky.stars, curtains, full, dir, sky.light, disc);
            lights = mix(lights, full, fade);
        }
        if (sky.clouds.families.z > 0.0) {
            clouds = fade * day_clouds(sky.clouds, cloud_sheet, cloud_variants, dir,
                horizon, sky.cloud_light, sky.cloud_phase, sky.view[0].w);
        }
    }

    float dither = (day_hash(floor(gl_FragCoord.xy)) - 0.5) / 255.0;
#ifdef GAME_PAINTED
    vec3 c = clamp(clouds.rgb + lights * (1.0 - clouds.a), 0.0, 1.0);
    c = mix(sky.rim.rgb, weathered(c, 1.0), smoothstep(-0.21, -0.02, dir.z));
    out_colour = vec4(c + dither, 1.0);
#else
    vec3 tint = mix(sky.tint[0].rgb, sky.tint[1].rgb, smoothstep(0.0, 0.35, h));
    tint = mix(tint, sky.tint[2].rgb, smoothstep(0.35, 0.8, h));
    vec3 c = clamp(day_tinted(clouds.rgb, tint) + lights * (1.0 - clouds.a), 0.0, 1.0);
    c = weathered(c, clouds.a);
    // The noise hides the steps of a soft light; where nothing is drawn the
    // map's sky stays as it is.
    c += dither * smoothstep(0.0, 2.0 / 255.0, max(c.r, max(c.g, c.b)));
    out_colour = vec4(c, clouds.a) * smoothstep(-0.21, -0.02, dir.z);
#endif
}
