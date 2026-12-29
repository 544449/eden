// OURS: the light that fires and glowing things give the world, added to the
// light a surface takes, to the fog around them (`fog_inject.comp`) and to wet
// ground (`surface.glsl`). The client has none; its own lamps are
// `map_light.glsl`. `eden_render::point_lights` carries the block's layout.
//
// Source: GWToolbox++ `Windows/GwForever/Shaders/point_light_ps.hlsl` and
// `finish_ps.hlsl` (MIT): the falloff, what a slope takes, the wrap, how a
// light fills the sun's shadow, how it joins the night, and the highlights on
// shiny parts. A surface's own normal takes the place of the source's, which
// reads it from the depth. Fog and wet ground are Eden's own.
//
// Define GAME_POINT_LIGHT_SET and GAME_POINT_LIGHT_BINDING, then include
// `surface.glsl` and this. A stage that lights no surface defines
// GAME_POINT_LIGHT_AIR and gets the block and the falloff alone. The game's up
// is -Z.

// `PointLightUniform` in `point_lights.rs`, std140, 1296 bytes.
layout(std140, set = GAME_POINT_LIGHT_SET, binding = GAME_POINT_LIGHT_BINDING) uniform GamePointLights {
    // x how many; y the light a surface has at which a light fills half of
    // the sun's shadow (less at night); z what a colour below is multiplied by
    // where the map does not double it.
    vec4 head;
    // Two rows a light: xyz where it is, w how far it reaches, below 0 for a
    // narrow one (`game_point_falloff`); rgb its colour
    // times its brightness, w the wrap.
    vec4 rows[64];
    // The highlights on shiny parts, both 0 without: rgb the sun's or the
    // moon's, w how bright a light's is.
    vec4 highlights;
    // rgb how much brighter the map's own light is than the hour's; w how far
    // it is night, 0 without an hour.
    vec4 hour;
    // What stands in the lights' way (`game_point_left`): the prepass's clip
    // from the world less `left_eye.xyz`; `left_eye.w` 0 without. `left_size`
    // its extent, and the relative and the absolute depth a surface may differ.
    mat4 left_view_proj;
    vec4 left_eye;
    vec4 left_size;
    // How large what burns is, four lights in each.
    vec4 sizes[8];
} game_point_lights;

// How much of a light is left at `ratio`, the distance over its reach, both
// squared: 1 at the light, 0 from its reach on.
// OURS: that of a narrow one (`reach` below 0), a spell's, has a core a third
// as wide, so the ground around it keeps its own pattern.
float game_point_falloff(float ratio, float reach) {
    if (reach < 0.0) {
        float end = max(1.0 - ratio * ratio, 0.0);
        return end * end / (1.0 + 144.0 * ratio);
    }
    float edge = max(1.0 - ratio, 0.0);
    return edge * edge / (1.0 + 16.0 * ratio);
}

#ifndef GAME_POINT_LIGHT_AIR
// OURS: the source lights whoever carries a torch far past white, skin and
// cloth alike. A light on a body (a wrap over 1) lights nothing as if it were
// nearer than its own size, a quarter of its reach.
float game_point_falloff_on(float ratio, float reach, float wrap) {
    return game_point_falloff(wrap > 1.0 ? max(ratio, 0.0625) : ratio, reach);
}

// OURS: and what does not face up, as the ground does (`level`), takes such a
// light `colour` softly up to .9 and no more, before its slope shades it.
// Returns what is left of `falloff`.
float game_point_soft(vec4 colour, float falloff, float level) {
    float strength = max(colour.r, max(colour.g, colour.b)) * falloff * game_point_lights.head.z;
    if (colour.w <= 1.0 || strength <= 0.5) {
        return falloff;
    }
    float soft = 0.9 - 0.4 * exp((0.5 - strength) / 0.4);
    return falloff * mix(soft / strength, 1.0, level);
}

// Whether these lights are in this pipeline (`surface.glsl` GAME_SURFACE).
const bool GAME_POINT_LIT = GAME_FIRES_LIT;

// The normal `n` of the surface at `world`, on the side that is seen: a cloth
// or a leaf has one normal for its two sides. Seen from behind it is mirrored
// at the surface, so a leaf whose normal points up keeps it up.
vec3 game_seen_normal(vec3 world, vec3 n) {
    // X runs right in the picture and Y down, so this points at the eye.
    vec3 seen = cross(dFdx(world), dFdy(world));
    float behind = min(dot(n, seen), 0.0);
    return n - seen * (2.0 * behind / max(dot(seen, seen), 1e-30));
}

// How much of the lights' light nothing keeps from `world`
// (`light_shadow.frag`), by the texels about it that show the same surface; all
// where the picture does not show it. A stage that has the contact mask names
// it GAME_POINT_LEFT_MAP.
float game_point_left(vec3 world) {
#ifdef GAME_POINT_LEFT_MAP
    if (game_point_lights.left_eye.w < 0.5) {
        return 1.0;
    }
#ifdef GAME_SHADOW_SET
    // What the prepass does not hold.
    if (!game_screen_masks_on) {
        return 1.0;
    }
#endif
    vec4 clip = game_point_lights.left_view_proj * vec4(world - game_point_lights.left_eye.xyz, 1.0);
    vec2 uv = clip.xy / max(clip.w, 1e-3) * 0.5 + 0.5;
    if (clip.w <= 0.0 || any(lessThan(uv, vec2(0.0))) || any(greaterThanEqual(uv, vec2(1.0)))) {
        return 1.0;
    }
    vec2 at = uv * game_point_lights.left_size.xy - 0.5;
    ivec2 base = ivec2(floor(at));
    vec2 part = at - floor(at);
    ivec2 last = ivec2(game_point_lights.left_size.xy) - 1;
    float differs = game_point_lights.left_size.z * clip.w + game_point_lights.left_size.w;
    float missing = 0.0;
    float weights = 0.0;
    for (int k = 0; k < 4; ++k) {
        ivec2 o = ivec2(k & 1, k >> 1);
        vec4 mask = texelFetch(GAME_POINT_LEFT_MAP, clamp(base + o, ivec2(0), last), 0);
        if (mask.y > 0.0 && abs(mask.y - clip.w) <= differs) {
            vec2 near = mix(1.0 - part, part, vec2(o));
            missing += (1.0 - mask.w) * near.x * near.y;
            weights += near.x * near.y;
        }
    }
    return weights > 1e-4 ? clamp(1.0 - missing / weights, 0.0, 1.0) : 1.0;
#else
    return 1.0;
#endif
}

// The lights' sum on a surface at `world` with the unit normal `n`; a leaf or
// a blade of grass is lit from `both_sides`. It takes derivatives of `world`:
// call it before any discard.
vec3 game_point_light(vec3 world, vec3 n, bool both_sides) {
    n = game_seen_normal(world, n);
    // How much it faces up. There a light's height counts and not the slope,
    // so a fire lights both sides of a bump in the ground.
    float level = smoothstep(0.12, 0.5, -n.z);
    vec3 sum = vec3(0.0);
    int count = int(game_point_lights.head.x);
    for (int i = 0; i < count; ++i) {
        vec4 at = game_point_lights.rows[2 * i];
        vec3 to_light = at.xyz - world;
        float d_sq = dot(to_light, to_light);
        float ratio = d_sq / (at.w * at.w);
        if (ratio >= 1.0) {
            continue;
        }
        vec4 colour = game_point_lights.rows[2 * i + 1];
        float falloff = game_point_soft(colour, game_point_falloff_on(ratio, at.w, colour.w), level);
        vec3 direction = to_light * inversesqrt(max(d_sq, 1e-4));
        float facing = dot(n, direction);
        if (both_sides) {
            facing = abs(facing);
        }
        facing = mix(facing, -direction.z, level);
        // The wrap carries the light past the edge of the lit side, so the
        // flat triangles beside it do not step.
        sum += colour.rgb * (falloff * clamp((facing + colour.w) / (1.0 + colour.w), 0.0, 1.0));
    }
    return dot(sum, vec3(1.0)) > 0.0 ? sum * game_point_left(world) : sum;
}

// The lights' highlights on a mirror at `world` with the unit normal `n` on the
// side that is seen, looked at from `to_eye`.
vec3 game_point_highlight(vec3 world, vec3 n, vec3 to_eye) {
    vec3 sum = vec3(0.0);
    int count = int(game_point_lights.head.x);
    for (int i = 0; i < count; ++i) {
        vec4 at = game_point_lights.rows[2 * i];
        vec3 to_light = at.xyz - world;
        float d_sq = dot(to_light, to_light);
        float ratio = d_sq / (at.w * at.w);
        if (ratio >= 1.0) {
            continue;
        }
        vec4 colour = game_point_lights.rows[2 * i + 1];
        float falloff = game_point_falloff_on(ratio, at.w, colour.w);
        vec3 direction = to_light * inversesqrt(max(d_sq, 1e-4));
        float lobe = pow(max(dot(n, normalize(direction + to_eye)), 0.0), 20.0);
        // None from a light behind the surface.
        sum += colour.rgb
            * (falloff * lobe * clamp(4.0 * dot(n, direction), 0.0, 1.0));
    }
    sum *= game_point_lights.highlights.w;
    return dot(sum, vec3(1.0)) > 0.0 ? sum * game_point_left(world) : sum;
}

// OURS: the lights mirrored in a wet surface at `world` with the unit normal
// `n`, seen along `v` (toward the eye), as sharp as `exponent`. What is
// mirrored is the fire itself, so it does not darken on the way; it ends with
// the light's reach.
vec3 game_point_glint(vec3 world, vec3 n, vec3 v, float exponent) {
    vec3 sum = vec3(0.0);
    int count = int(game_point_lights.head.x);
    for (int i = 0; i < count; ++i) {
        vec4 at = game_point_lights.rows[2 * i];
        vec3 to_light = at.xyz - world;
        float d_sq = dot(to_light, to_light);
        float ratio = d_sq / (at.w * at.w);
        if (ratio >= 1.0) {
            continue;
        }
        vec3 direction = to_light * inversesqrt(max(d_sq, 1e-4));
        float edge = 1.0 - ratio;
        float lobe = pow(max(dot(n, normalize(direction + v)), 0.0), exponent);
        // None from a light behind the surface.
        sum += game_point_lights.rows[2 * i + 1].rgb
            * (edge * edge * lobe * clamp(8.0 * dot(n, direction), 0.0, 1.0));
    }
    sum *= game_point_lights.head.z;
    return dot(sum, vec3(1.0)) > 0.0 ? sum * game_point_left(world) : sum;
}

// The sun's or the moon's highlight there, `to_sun` the way to it, where its
// light comes through the shadow as `light`.
vec3 game_sun_highlight(vec3 n, vec3 to_eye, vec3 to_sun, float light) {
    float lobe = pow(max(dot(reflect(-to_eye, n), to_sun), 0.0), 16.0);
    return game_point_lights.highlights.rgb
        * (lobe * clamp(4.0 * dot(n, to_sun), 0.0, 1.0) * smoothstep(0.55, 0.95, light));
}

// How far the light `p` fills the sun's shadow: 0 leaves it, 1 lifts it.
float game_point_light_share(vec3 p) {
    float level = dot(p, vec3(0.2126, 0.7152, 0.0722));
    return level / (level + game_point_lights.head.y);
}

// Whether the light `p` joins a surface by `game_point_light_join`.
bool game_point_light_joins(vec3 p) {
    return GAME_POINT_LIT && game_point_lights.hour.w > 0.0 && dot(p, vec3(1.0)) > 0.0;
}

// The light `lit` of the hour as the map itself has it.
vec3 game_point_light_day(vec3 lit) {
    return clamp(lit * game_point_lights.hour.rgb, 0.0, 1.0);
}

// `c` up to .75, then slower and slower toward white.
vec3 game_roll_off(vec3 c) {
    vec3 over = max(c - 0.75, 0.0);
    return min(c, 0.75) + 0.25 * (1.0 - exp(-4.0 * over));
}

// The least of the `share` that the channels of `added` leave. A channel counts
// from half of the strongest on, less below: one the light adds little to does
// not stop the others.
float game_least_share(vec3 share, vec3 added) {
    float most = max(max(added.r, max(added.g, added.b)), 1e-4);
    share = mix(vec3(1.0), share, smoothstep(vec3(0.0), vec3(0.5 * most), added));
    return min(min(share.r, min(share.g, share.b)), 1.0);
}

// A surface's colour `with` the light `p`, `without` it, and as the map's own
// light shows it. The source adds the light to the day's picture, where it
// ends at white, and then makes the night: so there a light that is not warm
// adds no more than the surface lacks to white by day, on snow nothing.
// OURS: every light joins whole and rolls off toward white, as a warm one does
// in the source, but only near white and mostly in its own hue.
// Not where the part's passes are multiplied with each other (`rolls` false):
// one that is near white may be a dark wall in the end. There a warm light
// joins whole, and another adds what the surface lacks by day:
// OURS: `by_day` is without the sun's shadow. With it a shadow on snow lacks
// what the snow around it does not, and a light makes it the brighter one.
// OURS: the source stops each channel by itself, which turns skin blue. Here
// the first to reach white stops all three, so a surface keeps its hue.
vec3 game_point_light_join(vec3 with, vec3 without, vec3 by_day, vec3 p, bool rolls) {
    vec3 added = with - without;
    vec3 some = max(added, vec3(1e-4));
    vec3 share;
    if (rolls) {
        // Of the light alone: what is bright without it gets no darker.
        share = min((game_roll_off(without + some) - game_roll_off(without)) / some, 1.0);
        share = mix(vec3(game_least_share(share, added)), share, 1.0 / 3.0);
    } else {
        float warm = smoothstep(0.10, 0.34, (p.r - p.b) / max(max(p.r, max(p.g, p.b)), 0.001));
        float fits = game_least_share(max(1.0 - by_day, 0.0) / some, added);
        // The night takes a little of a cold light: .86 is left.
        share = vec3(mix(0.86 * fits, 1.0, warm));
    }
    return without + added * mix(vec3(1.0), share, game_point_lights.hour.w);
}
#endif
