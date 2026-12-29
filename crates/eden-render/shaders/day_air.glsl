// OURS, beyond the client: the air of Day and Night's finish. The fogs the
// frame was drawn with, the haze that colours what is far away and the rays of
// the sun or the moon. The block holds the paint's constants too.
//
// For `day_finish.frag`, which declares `brightness` before it.
//
// Source: GWToolbox++ `Windows/GwForever/Shaders/finish_ps.hlsl`
// (`applyHaze`, `lightShafts`) (MIT).

#include "air_fog.glsl"
#include "world_fog.glsl"

// `eden_render::day_finish::air::AirUniform`. Directions are Z up.
layout(set = 0, binding = 2) uniform DayAir {
    // What the hour left of a grey surface's light, and how much of its colour
    // a surface keeps.
    vec4 paint_light;
    // The day, the low sun, the night, and how strongly they paint.
    vec4 paint_hour;
    // How much brighter than `paint_light` white is that faces the moon, and
    // how much of its colour a surface would keep by day.
    vec4 paint_white;
    // The pixels `depth_at` has (0: there is no depth), 1 to paint, and
    // for the haze and the rays; 1 to lay the glow over.
    vec4 depth;
    // The view ray, as `day_view.glsl` takes it.
    vec4 right;
    vec4 down;
    vec4 ahead;
    // Toward the sun or the moon, and how much of it is up.
    vec4 light;
    // The low sun, the night, the clouds, the haze.
    vec4 hour;
    // The mist by day and how thick it is; at night, and how thick the
    // distance is.
    vec4 mist_day;
    vec4 mist_night;
    // The moonlight, the moon's own, the sun's glow, the rays (0: none).
    vec4 rays;
    // Where the light stands in the picture, and its size there (uv).
    vec4 disc;
    // The map's fog (`world_fog.glsl`), and its colour; how far the weather's
    // is drawn.
    vec4 map_fog;
    vec4 map_colour;
    // The weather's fog as `air_vertex` takes it: the eye (game world, Z
    // down), the air, the colour, toward the sun, the sun, the wind.
    vec4 fog[6];
    // `x` 1: what glows lights the surfaces around it. `yzw`: the colour the
    // map's fog goes over to with distance (`haze_colour.glsl`).
    vec4 screen;
    // Where what keeps its colour is (uv): the first corner and the last.
    vec4 kept;
} air;

#include "day_view.glsl"

// The fogs in front of `place`, as they were drawn, the weather's over the
// map's: the light they add and, in `a`, how much of the place they leave.
vec4 veil_of(vec3 place, float deep) {
    vec3 eye = air.fog[0].xyz;
    float clear = clamp(world_fog(deep, eye.z - place.z, air.map_fog), 0.0, 1.0);
    vec3 end = place * min(1.0, air.map_colour.w / max(length(place), 1e-4));
    vec2 weather = air_vertex(eye + vec3(end.xy, -end.z), air.fog[0], air.fog[1], air.fog[2],
        air.fog[3], air.fog[5]);
    float near = clamp(deep * air.map_fog.x + air.map_fog.y, 0.0, 1.0);
    vec3 light = mix(air.screen.yzw, air.map_colour.rgb, near) * (1.0 - clear) * weather.x
        + air_light(air.fog[2], air.fog[4], weather.y) * (1.0 - weather.x);
    return vec4(light, clear * weather.x);
}

// `c` at `place`, through the haze of the hour.
vec3 haze(vec3 c, vec3 place) {
    float low_sun = air.hour.x;
    float dist = min(60000.0, length(place));
    vec3 ray = place / max(length(place), 1e-4);

    float valley = 1.22 - 0.22 * smoothstep(-800.0, 400.0, place.z);
    float far_air = 1.0 - exp2(-max(0.0, dist - 420.0) * 0.00039 * valley);
    float low_air = 1.0 - 0.67 * smoothstep(0.03, 0.52, abs(ray.z));
    float floor_mist = 1.0 - smoothstep(0.02, 0.38, abs(ray.z + 0.043));
    float lower = smoothstep(530.0, 3800.0, dist) * valley * floor_mist * 0.62;

    float toward = clamp(dot(ray, air.light.xyz), 0.0, 1.0);
    float backlight = exp2((toward - 1.0) * 6.5) * air.light.w * (1.0 - 0.72 * air.hour.z);
    vec3 evening = mix(vec3(0.676, 0.32, 0.646), vec3(1.0, 0.617, 0.348),
        clamp(toward * toward * air.light.w + 0.26 * backlight, 0.0, 1.0));
    vec3 moon_mist = air.mist_night.rgb + clamp(1.82 * air.rays.x, 0.0, 1.0)
        * vec3(0.060, 0.119, 0.121) * (0.35 + 0.65 * backlight);
    vec3 mist = mix(mix(air.mist_day.rgb, evening, low_sun), moon_mist, air.hour.y);

    float veil = lower * (0.34 + 0.24 * air.hour.y + 0.19 * low_sun)
        + far_air * low_air * air.mist_night.w;
    float amount = clamp(air.hour.w * air.mist_day.w * veil * (0.93 + 0.47 * backlight), 0.0, 1.0);
    return mix(c, mist, amount * smoothstep(0.0, 0.09, brightness(c)));
}

// 1 where the picture shows only sky.
float sky_at(vec2 at) {
    ivec2 last = ivec2(air.depth.xy) - 1;
    ivec2 texel = clamp(ivec2(at * air.depth.xy), ivec2(0), last);
    return depth_at(texel) >= 1.0 ? 1.0 : 0.0;
}

// `c` at `place`, seen at `at`, with the rays that come past what stands in
// front of the light.
vec3 rays(vec3 c, vec2 at, vec3 place, bool is_sky) {
    float dist = length(place);
    float toward = dot(place / max(dist, 1e-4), air.light.xyz);
    if (toward < 0.6) {
        return c;
    }
    vec2 light = air.disc.xy;
    vec2 across = vec2(air.disc.z, 0.0);
    vec2 along = vec2(0.0, air.disc.w);
    float open = 0.2 * (sky_at(light) + sky_at(light + across) + sky_at(light - across)
        + sky_at(light + along) + sky_at(light - along));
    if (open <= 0.0) {
        return c;
    }

    float free_path = 0.0;
    for (int i = 0; i < 10; ++i) {
        float t = (float(i) + 0.5) / 10.0;
        free_path += sky_at(mix(light, at, t * (0.44 + 0.56 * t))) * (1.5 - t);
    }
    free_path *= 0.1;

    float gain = air.rays.w;
    float moon = air.rays.y;
    float low_sun = air.hour.x;
    float sky = is_sky ? 1.0 : 0.0;
    float r2 = max(0.00001, 1.0 - toward * toward);
    float r = sqrt(r2);
    float silhouettes = clamp(4.0 * free_path * (1.0 - free_path), 0.0, 1.0);
    float fade = max(sky, smoothstep(140.0, 3100.0, dist) * 0.77);
    float fan = smoothstep(0.008, 0.075, r) * (1.0 - smoothstep(0.18, 0.625, r));
    float scattering = gain * sqrt(open) * fade * fan * free_path
        * (0.135 + 0.11 * low_sun + 0.62 * silhouettes);
    scattering += gain * open * fade * (0.28 + 0.30 * moon + 0.21 * low_sun) * free_path
        * exp2(-r2 * 25.0);
    vec3 hue = mix(mix(vec3(1.0, 0.946, 0.72), vec3(1.0, 0.645, 0.292), low_sun),
        vec3(0.24, 0.65, 1.0), moon);
    c += (1.0 - clamp(c, 0.0, 1.0)) * hue * clamp(scattering, 0.0, 1.0);

    float glow = air.rays.z * clamp(gain * 1.65, 0.0, 1.0) * open * free_path * fade
        * (0.64 * exp2(-r2 * 35.0) + 0.36 * exp2(-r2 * 180.0)) * (0.10 + 0.90 * sky);
    return c + (1.0 - clamp(c, 0.0, 1.0)) * vec3(0.88, 0.77, 0.49) * glow;
}
