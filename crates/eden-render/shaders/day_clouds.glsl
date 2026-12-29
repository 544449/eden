// OURS, beyond the client: the clouds of Day and Night's sky. An include
// without a pass: the sky's shader lays what `day_clouds` returns over its own.
// With `GAME_PAINTED` they have the region's colours, as the sky behind them.
//
// The clouds lie on a flat layer that bends down toward the horizon. Their
// density comes from two repeating textures, one cloud family a channel, and
// from noise where a pixel is small enough to show it. The light is estimated
// from the density at three places on the way to the sun or the moon.
//
// Directions are Z up. `crate::day_clouds::DayClouds` is the struct's twin.
//
// Source: GWToolbox++ `Windows/GwForever/Shaders/sky.hlsli` (MIT):
// `cloudSpace`, `cloudDetail`, `cloudMass`, `applyClouds`.

#include "day_noise.glsl"

struct DayClouds {
    // How far the pattern has moved; its scale; the bend at the horizon.
    vec4 drift;
    // Turns and stretches the pattern: a 2x2 matrix by rows.
    vec4 frame;
    // Cumulus, cirrus; how opaque a full cloud is; added to the brightness.
    vec4 families;
    // Stratus, altocumulus, lenticular, cumulonimbus.
    vec4 variants;
    // Where a cloud begins, 1 / the range to a full one, the thickness;
    // altostratus.
    vec4 shape;
    // Cloud cover, the region's share of the colours, how much the light has
    // a direction, the strength of the painted light.
    vec4 amounts;
    // The underside; how bright the clouds are.
    vec4 base;
    // The region's dusk; the strength of the thin high clouds.
    vec4 dusk;
    // The region's horizon at night; the glow low over it.
    vec4 rim;
    // The sun's or the moon's colour.
    vec4 source;
};

// The edges' frayed look, 0 to 1.
float day_clouds_detail(vec2 tile) {
    vec2 q = tile * 160.0;
    q += vec2(day_noise(q * 0.37 + 7.3), day_noise(q * 0.37 + 1.9)) * 1.7;
    return day_noise(q) * 0.5 + day_noise(q * 2.07 + 3.1) * 0.3
        + day_noise(q * 4.13 + 5.7) * 0.2;
}

// The layer's coordinates, turned and stretched.
vec2 day_clouds_turned(DayClouds c, vec2 p) {
    return vec2(dot(p, c.frame.xy), dot(p, c.frame.zw));
}

// The density of the families in the sky at `uv`.
float day_clouds_mass(DayClouds c, sampler2D sheet, sampler2D variants, vec2 uv) {
    return dot(textureLod(sheet, uv, 0.0).rbg, vec3(c.families.xy, c.shape.w))
        + dot(textureLod(variants, uv, 0.0), c.variants);
}

// The clouds: their colour, multiplied by how much they cover, and that.
//
// `sheet`, `variants`: linear, repeating. `ray`: the pixel's direction,
// length 1. `horizon`: the sky's colour there, which far clouds take on.
// `light`: toward the sun or the moon, and how visible it is. `phase`: dawn,
// day, dusk, night. `pixel`: a WORLD pixel's width in the picture's plane at
// distance 1 (at a render scale not the frame's), which decides how much noise
// it can show.
vec4 day_clouds(DayClouds c, sampler2D sheet, sampler2D variants, vec3 ray, vec3 horizon,
                vec4 light, vec4 phase, float pixel) {
    float h = clamp(ray.z, 0.0, 1.0);
    if (h <= 0.003) {
        return vec4(0.0);
    }
    float warmth = clamp(phase.x + phase.z, 0.0, 1.0);
    float night = phase.w;
    float twilight = warmth * (1.0 - night);
    float overcast = c.amounts.x;
#ifdef GAME_PAINTED
    float local = c.amounts.y;
#endif
    float directional = c.amounts.z;
    float style = c.amounts.w;
    float toward = clamp(dot(ray, light.xyz), 0.0, 1.0);
    float d = 1.0 - toward;

    float bend = h + c.drift.w;
    float zoom = 1.83 * c.drift.z;
    vec2 tile = day_clouds_turned(c, ray.xy * (zoom / bend) + c.drift.xy) * 0.125;
    float edge_fade = smoothstep(0.003, 0.128, h);

    // How many of the noise's finest cells a pixel covers.
    float footprint = pixel * zoom / (bend * bend) * 0.125 * 160.0 * 4.13;
    float sharpen = 1.0 - smoothstep(0.35, 0.9, footprint);
    float detail = sharpen > 0.0 ? (day_clouds_detail(tile) - 0.5) * sharpen : 0.0;

    float field = day_clouds_mass(c, sheet, variants, tile) + detail * 0.17;
    float cutoff = c.shape.x;
    float thickness = c.shape.z;
    float opacity = smoothstep(0.0, 1.0, (field - cutoff) * c.shape.y) * c.families.z;
    opacity = clamp(opacity, 0.0, 1.0) * edge_fade;

    float scatter = 0.0;
    float body = 0.0;
    if (opacity > 0.0) {
        vec2 slope = light.xy - ray.xy * (light.z / bend);
        vec2 incoming = day_clouds_turned(c, slope) * (0.011 * directional)
            * (0.52 + 0.48 * thickness);
        float near = day_clouds_mass(c, sheet, variants, tile + incoming * 0.38);
        float middle = day_clouds_mass(c, sheet, variants, tile + incoming * 1.65);
        float far = day_clouds_mass(c, sheet, variants, tile + incoming * 4.0);
        float relief = (field - near) * 1.95 + (field - middle) * 1.24 + (field - far) * 0.62;
        body = smoothstep(0.0, 0.39, field - cutoff);
        float depth = smoothstep(cutoff, cutoff + 0.36, 0.28 * near + 0.42 * middle + 0.30 * far);
        float diffuse = 0.22 + 0.12 * h + 0.12 * phase.y + 0.17 * (1.0 - body);
        float key = 0.24 * (1.0 - depth) + 0.38 * relief;
        scatter = clamp(diffuse + key * (0.38 + 0.62 * thickness) - 0.11 * overcast
            + c.families.w, 0.0, 1.0);
    }

    // The thin high clouds, a layer of their own.
    vec4 wisp = textureLod(sheet, tile * 0.72 - c.drift.xy * 0.042 + 0.163, 0.0);
    float thin = smoothstep(0.445, 0.77, wisp.b + detail * 0.3)
        * smoothstep(0.26, 0.64, wisp.a + detail * 0.22) * (0.105 + 0.12 * overcast) * edge_fade;
#ifdef GAME_PAINTED
    thin *= mix(1.0, c.dusk.w, local);
#endif
    thin = clamp(thin, 0.0, 1.0) * (1.0 - c.families.y);

    float silver = exp2(-d * 6.2) * directional;
    float halo = exp2(-d * 44.0) * 0.17 + exp2(-d * 620.0) * 0.32;
    float lit = smoothstep(0.0, 1.0, scatter);
    float sunward = mix(0.12, 1.0, toward * toward * light.w);
    vec3 dusk_light = mix(vec3(0.824, 0.573, 0.659), vec3(1.0, 0.702, 0.434), sunward);
#ifdef GAME_PAINTED
    dusk_light = mix(dusk_light, c.dusk.rgb, local * (0.58 - 0.22 * sunward));
#endif
    vec3 sunlit = mix(vec3(1.0, 0.989, 0.96), dusk_light, warmth);
    vec3 shade = mix(c.base.rgb, sunlit, lit) * c.base.w;
    shade = mix(shade, mix(vec3(0.020, 0.036, 0.078), vec3(0.123, 0.193, 0.315), lit), night);
#ifdef GAME_PAINTED
    vec3 backlit = c.rim.rgb * (0.37 + 0.49 * lit + 0.29 * c.rim.w);
    shade = mix(shade, backlit, night * local * (0.37 + 0.40 * c.rim.w));
#endif

    float rim = 4.0 * opacity * (1.0 - opacity) * silver;
    float crest = clamp(1.0 - body, 0.0, 1.0) * lit * silver;
    vec3 edge = mix(vec3(1.0, 0.866, 0.60), vec3(0.35, 0.68, 1.0), night);
    shade += c.source.rgb * light.w * (0.12 * rim + 0.24 * halo + 0.075 * silver * lit)
        * (1.0 - 0.61 * night);
    shade += style * (twilight * (1.0 - lit) * vec3(0.08, -0.012, 0.075)
        + night * vec3(-0.007, 0.014, 0.063) * (0.35 + 0.65 * lit)
        + light.w * edge * (crest * 0.22 + rim * 0.08) * (1.0 - 0.62 * night));
    shade = mix(horizon, shade, 0.46 + 0.54 * smoothstep(0.01, 0.32, h));

    vec3 wisps = mix(sunlit, vec3(0.145, 0.195, 0.316), night);
    return vec4(wisps * thin * (1.0 - opacity) + shade * opacity,
        1.0 - (1.0 - thin) * (1.0 - opacity));
}
