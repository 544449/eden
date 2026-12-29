// OURS, beyond the client: the night of Day and Night's sky, the stars and
// the Milky Way, the moon's face and glow, the northern lights. An include
// without a pass: the sky's shader calls these on its colour, the clouds come
// after them.
//
// Directions are Z up. `crate::day_stars::DayStars` is the struct's twin.
//
// Source: GWToolbox++ `Windows/GwForever/Shaders/sky.hlsli` (MIT):
// `auroraLight`, `starLayer`, `applyStars`, `moonSurface` and their part of
// `main`.

#include "day_noise.glsl"

struct DayStars {
    // The stars' strength, the Milky Way's, the cosine and sine of its turn.
    vec4 stars;
    // Cloud cover, the region's share, the region's strength of the stars, how
    // far the whole sky has turned round the zenith, radians.
    vec4 sky;
    // The moon's glow; 0 for the sun, up to 1 the more it is the moon.
    vec4 moon;
    // The northern lights' strength, their shape tonight, the hour's fraction.
    vec4 aurora;
};

// One star to a cell of `1 / cells`, in `density` of the cells: round, about
// a pixel wide. `weight`: 0 where the cells are too small to show.
float day_star_layer(vec2 q, float cells, float density, vec2 brightness, float pixel,
                     float seed, out float weight) {
    vec2 g = q * cells;
    vec2 cell = floor(g);
    vec2 centre = cell + 0.3
        + 0.4 * vec2(day_hash(cell + seed + 17.3), day_hash(cell + seed + 41.7));
    vec2 offset = (g - centre) / (pixel * cells);
    float present = step(day_hash(cell + seed), density);
    weight = 1.0 - smoothstep(0.11, 0.19, pixel * cells);
    float level = day_hash(cell + seed + 5.1);
    return present * weight * exp2(-dot(offset, offset) * 1.6)
        * mix(brightness.x, brightness.y, level * level * level * level);
}

// `sky` with the stars. It takes derivatives: call it outside of any branch
// that is not the same for the whole picture.
//
// `dome`: the Milky Way, linear, clamped. `ray`: the pixel's direction, length
// 1. `light`: toward the moon, and how visible it is. `night`: how much it is
// night. `disc`: how much of the pixel is the moon's.
vec3 day_stars(DayStars c, sampler2D dome, vec3 sky, vec3 ray, vec4 light, float night,
               float disc) {
    float h = clamp(ray.z, 0.0, 1.0);
    vec2 q = ray.xy * inversesqrt(1.0 + h);
    float pixel = max(fwidth(q.x), fwidth(q.y));
    // Eden's own: the night turns. The stars' cells turn with it, so a star
    // stays the same star.
    vec2 sky_turn = vec2(cos(c.sky.w), sin(c.sky.w));
    q = vec2(dot(q, sky_turn), dot(q, vec2(-sky_turn.y, sky_turn.x)));

    float clear = night * night * smoothstep(0.005, 0.145, h)
        * (1.0 - smoothstep(0.09, 0.99, c.sky.x) * 0.96);
    clear *= mix(1.0, c.sky.z, c.sky.y);
    // This turn is the Milky Way's against the stars, which are only denser
    // in it.
    vec2 turned = vec2(dot(q, c.stars.zw), dot(q, vec2(-c.stars.w, c.stars.z)));
    vec3 galaxy = textureLod(dome, 0.5 + 0.5 * turned, 0.0).rgb;
    float band = clamp(dot(galaxy, vec3(0.3, 0.5, 0.2)) * 6.0, 0.0, 1.0);
    float coarse, middle, fine, wide;
    float points =
        day_star_layer(q, 150.0, 0.10 + 0.10 * band, vec2(0.35, 2.4), pixel, 0.0, coarse)
        + day_star_layer(q, 290.0, 0.07 + 0.16 * band, vec2(0.18, 0.9), pixel, 31.7, middle)
        + day_star_layer(q, 470.0, 0.05 + 0.22 * band, vec2(0.10, 0.45), pixel, 73.1, fine);

    // Where the picture is too coarse for those, stars farther apart.
    float field =
        day_star_layer(q, 64.0, 0.14 + 0.08 * band, vec2(0.35, 2.4), pixel, 113.3, wide);

    vec3 colour = mix(vec3(0.72, 0.855, 1.0), vec3(1.0, 0.944, 0.82),
        day_hash(floor(q * 290.0) + 9.7));
    vec3 stars = mix(field, points, coarse) * colour;
    return sky + clear * (stars * c.stars.x + galaxy * c.stars.y) * (1.0 - 0.91 * disc * light.w);
}

// How bright the disc is at `ray`; `d` is 1 - the cosine to its middle.
float day_moon_face(DayStars c, vec3 ray, vec3 light, float d) {
    if (c.moon.y <= 0.0 || d >= 0.000135) {
        return 0.86;
    }
    vec3 across = normalize(vec3(-light.y, light.x, 0.0));
    vec2 q = vec2(dot(ray, across), dot(ray, cross(light, across))) * 64.0;
    float maria = day_noise(q * 2.7 + 12.0) * 0.69 + day_noise(q * 7.1 + 3.0) * 0.31;
    float face = 0.61 + 0.18 * sqrt(clamp(1.0 - dot(q, q), 0.0, 1.0)) + 0.20 * maria;
    return mix(0.86, face, c.moon.y);
}

// The moon's glow, added to the sky.
vec3 day_moon_glow(DayStars c, float d) {
    return vec3(0.56, 0.74, 1.0) * c.moon.x
        * (0.10 * exp2(-d * 115.0) + 0.14 * exp2(-d * 1300.0));
}

// `sky` with the northern lights: two curtains from `curtains` (linear,
// repeating across, clamped down), folded and streaked by sines.
vec3 day_aurora(DayStars c, sampler2D curtains, vec3 sky, vec3 ray, vec4 light, float disc) {
    float h = clamp(ray.z, 0.0, 1.0);
    if (c.aurora.x <= 0.0 || h <= 0.013 || h >= 0.97) {
        return sky;
    }
    const float turn = 6.2831853;
    float azimuth = atan(ray.x, ray.y);
    vec2 level = ray.xy * inversesqrt(max(0.001, dot(ray.xy, ray.xy)));
    float u = azimuth * 0.15915494309;
    float time = turn * c.aurora.z;
    float seed = turn * c.aurora.y;
    float bend = time * 3.0;
    float wave = sin(azimuth * 4.0 + bend * 16.0 + seed) + 0.44 * sin(azimuth * 11.0 - bend * 33.0);
    float wave2 = sin(azimuth * 7.0 - bend * 21.0 + seed) + 0.47 * sin(azimuth * 3.0 + bend * 41.0);
    float drift = 0.022 * sin(time * 6.0 + seed) + 0.19 * (c.aurora.y - 0.5);
    vec2 lower_path = vec2(u + drift + 0.005 * wave2 + 0.004 * h * wave, h + 0.025 * wave);
    vec2 upper_path = vec2(-u + drift * 1.35 + 0.142 + 0.009 * wave, h - 0.048 * wave2);
    vec2 lower = textureLod(curtains, lower_path, 0.0).rg;
    vec2 upper = textureLod(curtains, upper_path, 0.0).ba;

    vec2 axis = turn * vec2(lower_path.x, upper_path.x) + h * vec2(0.089, -0.118);
    vec2 swell = sin(axis * vec2(23.0, 31.0) + time * vec2(173.0, -211.0) + seed);
    vec2 thread = sin(axis * vec2(109.0, 137.0) + time * vec2(-323.0, 297.0) + swell * 1.35);
    vec2 strand = sin(axis * vec2(249.0, 217.0) + time * vec2(-583.0, 531.0) + thread * 1.48);
    vec2 filament = clamp(0.34 + 0.36 * thread + 0.27 * strand + 0.19 * swell, 0.0, 1.0);
    filament *= filament * (1.0 - smoothstep(0.57, 0.90, h));
    lower *= vec2(0.845, 0.90) + vec2(0.90, 0.59) * filament.x;
    upper *= vec2(0.86, 0.91) + vec2(0.83, 0.56) * filament.y;

    float breathe = 0.87 + 0.13 * sin(time * 79.0 + azimuth * 15.0 + seed);
    float cross_fade = clamp(0.38 + 0.26 * wave2 + 0.18 * wave + 0.15 * level.x, 0.0, 1.0);
    vec3 oxygen = mix(vec3(0.114, 1.0, 0.38), vec3(0.047, 0.869, 0.965), cross_fade);
    vec3 nitrogen = mix(vec3(0.146, 0.285, 0.727), vec3(0.66, 0.182, 0.71), cross_fade);
    vec3 emission = oxygen * lower.x + nitrogen * lower.y * 0.73;
    emission += vec3(0.16, 0.76, 0.85) * upper.x * 0.73 + vec3(0.458, 0.169, 0.77) * upper.y * 0.62;
    float north = smoothstep(-0.77, 0.80, level.y);
    float extinction = smoothstep(0.013, 0.146, h) * (1.0 - smoothstep(0.755, 0.96, h));
    emission *= c.aurora.x * breathe * extinction * (0.19 + 0.81 * north);
    return sky + emission * (1.0 - clamp(sky, 0.0, 1.0)) * (1.0 - 0.89 * disc * light.w);
}
