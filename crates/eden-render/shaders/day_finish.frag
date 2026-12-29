#version 450
#extension GL_GOOGLE_include_directive : require

// OURS, beyond the client: Day and Night's finish, in the place of the
// downsample's draw. The scene's colour is sharpened, painted with the light
// of the hour, put behind its haze, takes the light and the glow of flames and
// the hour's rays, then is graded; the client's tint comes after it
// (`downsample_body.glsl`). The sky is neither sharpened nor painted, and has
// no haze. The arrow of a click and the rings under what is selected keep the
// scene's colour.
//
// Source: GWToolbox++ `Windows/GwForever/Shaders/finish_ps.hlsl` (MIT).

// `grade`: the exposure, then the contrast, the vibrance and the warmth.
// `detail`: one frame pixel in uv, the sharpening, 1 to grade. The rest is in
// `day_air.glsl`'s block.
#define FINISH_PUSH vec4 grade; vec4 detail;
#define FINISH(c) finish(c)

vec3 finish(vec3 c);

#include "downsample_body.glsl"

// The glow of flames and spells, as strong as it is laid over the scene; read
// only when `air.depth.w` is 1.
layout(set = 0, binding = 3) uniform sampler2D glow;

// What glows as light on the surfaces around it (`screen_light.frag`); read
// only when `air.screen.x` is 1.
layout(set = 0, binding = 5) uniform sampler2D screen_light;
// What glows, not blurred, which the colour holds already; read as that.
layout(set = 0, binding = 8) uniform sampler2D glowing;
// What keeps its colour (`marker_layer.rs`): in alpha, how much of a pixel it
// covers; read only inside `air.kept`.
layout(set = 0, binding = 9) uniform sampler2D kept;

// The part of the colour the eye sees as brightness.
float brightness(vec3 c) {
    return dot(c, vec3(0.2126, 0.7152, 0.0722));
}

#include "day_air.glsl"

// The light of fires, which the surfaces have already; it holds none where
// there is none. The contact mask, whose `w` is what their shadows leave of it.
#define GAME_POINT_LIGHT_SET 0
#define GAME_POINT_LIGHT_BINDING 6
#define GAME_POINT_LIGHT_AIR
#include "point_light.glsl"
layout(set = 0, binding = 7) uniform sampler2D light_left;

// Against the four pixels around it, less where the contrast is high already.
// One tap each: at a render scale the pixel's centre lies between its texels.
vec3 sharpen(vec3 c) {
    vec2 pixel = push.detail.xy;
    vec3 n = texture(world, uv - vec2(0.0, pixel.y)).rgb;
    vec3 s = texture(world, uv + vec2(0.0, pixel.y)).rgb;
    vec3 e = texture(world, uv + vec2(pixel.x, 0.0)).rgb;
    vec3 w = texture(world, uv - vec2(pixel.x, 0.0)).rgb;
    vec3 low = min(c, min(min(n, s), min(e, w)));
    vec3 high = max(c, max(max(n, s), max(e, w)));
    vec3 room = clamp(min(low, 1.0 - high) / max(high, vec3(0.0001)), 0.0, 1.0);
    vec3 weight = sqrt(room) * (-0.2 * push.detail.z);
    return clamp(((n + s + e + w) * weight + c) / (1.0 + 4.0 * weight), 0.0, 1.0);
}

vec3 grade(vec3 c) {
    c *= push.grade.x;
    c += push.grade.y * (c - 0.5) * c * (1.0 - c);
    float lum = brightness(c);
    float spread = max(c.r, max(c.g, c.b)) - min(c.r, min(c.g, c.b));
    c = mix(vec3(lum), c, 1.0 + push.grade.z * (1.0 - clamp(spread, 0.0, 1.0)));
    // Warm lights, cool shadows.
    c *= 1.0 + push.grade.w * (smoothstep(0.35, 0.9, lum) * vec3(0.8, 0.18, -0.6)
        + (1.0 - smoothstep(0.1, 0.55, lum)) * vec3(-0.25, 0.0, 0.3));
    return c;
}

// The colours of the hour in a pixel's middle tones; `lum`: its brightness
// before the hour took its share.
vec3 paint(vec3 c, float lum) {
    float day = air.paint_hour.x;
    float warmth = air.paint_hour.y;
    float night = air.paint_hour.z;
    float middle = 4.0 * clamp(lum, 0.0, 1.0) * (1.0 - clamp(lum, 0.0, 1.0));
    vec3 painted = c + (c - brightness(c)) * 0.20 * day;
    vec3 edge = mix(vec3(0.087, -0.016, 0.134), vec3(0.32, 0.107, -0.084),
        smoothstep(0.10, 0.71, lum));
    painted += warmth * (1.0 - night) * middle * edge * (1.0 - clamp(c, 0.0, 1.0));
    painted += day * (1.0 - warmth) * middle
        * (vec3(-0.024, 0.045, 0.02) + vec3(0.056, 0.009, -0.062) * lum);
    painted += night * middle * vec3(-0.011, 0.005, 0.028);
    return mix(c, painted, air.paint_hour.w);
}

// The light of `screen_light` on a surface `deep` along the view: the mean of
// 4 by 4 texels, as large as its pattern, of which each four count by how
// little deeper or nearer they lie.
vec3 light_at(float deep) {
    vec2 texel = 1.0 / vec2(textureSize(screen_light, 0));
    vec3 sum = vec3(0.0);
    float weights = 0.0;
    for (int i = 0; i < 4; ++i) {
        vec2 off = vec2((i & 1) * 2 - 1, (i & 2) - 1);
        vec4 tap = texture(screen_light, uv + off * texel);
        float weight = 1.0 / (0.02 + abs(tap.a - deep) / max(deep, 1.0));
        sum += tap.rgb * weight;
        weights += weight;
    }
    return sum / weights;
}

// How much of the light of fires reaches `place`, `deep` along the view. The
// finish does not know which way a surface faces: it is taken to face them.
vec3 fires_at(vec3 place, float deep) {
    vec3 world = air.fog[0].xyz + vec3(place.xy, -place.z);
    vec3 sum = vec3(0.0);
    int count = int(game_point_lights.head.x);
    for (int i = 0; i < count; ++i) {
        vec4 at = game_point_lights.rows[2 * i];
        vec3 to_light = at.xyz - world;
        float ratio = dot(to_light, to_light) / (at.w * at.w);
        if (ratio < 1.0) {
            sum += game_point_lights.rows[2 * i + 1].rgb * game_point_falloff(ratio, at.w);
        }
    }
    if (game_point_lights.left_eye.w > 0.5 && dot(sum, vec3(1.0)) > 0.0) {
        vec4 mask = texelFetch(light_left, ivec2(uv * air.depth.xy), 0);
        float differs = game_point_lights.left_size.z * deep + game_point_lights.left_size.w;
        // Not where the mask shows another surface: cloth has none.
        sum *= abs(mask.y - deep) <= differs ? mask.w : 1.0;
    }
    return sum * game_point_lights.head.z;
}

// The world's light is the hour's already, so greys stay as they are; what a
// light cannot do is take the surfaces' own colour. The fogs have the whole
// hour already, as the sky they meet: what stands behind them changes alone.
vec3 look(vec3 c, vec3 place, float deep) {
    vec4 veil = veil_of(place, deep);
    vec3 bare = max(c - veil.rgb, 0.0) / max(veil.a, 0.001);
    // The surface as the map's own light shows it.
    vec3 n = bare / air.paint_light.rgb;
    float lum = brightness(n);
    // Brighter than the hour makes white: a lamp or a flame, which stays.
    // The ramp starts lower, or its glow would end in a line.
    vec3 white = n / air.paint_white.rgb;
    float lamp = smoothstep(0.6, 2.0, max(white.r, max(white.g, white.b)));
    // A surface in the light of fires is no lamp: only what is brighter than
    // they can make white is. And at night its colour comes back there, by
    // their share of all its light and never past what the day leaves of it:
    // the source's curve gives dark grass nearly all of it in a weak light.
    vec3 fires = fires_at(place, deep);
    bool lit = dot(fires, vec3(1.0)) > 0.0;
    float lamp_in_light = lamp;
    float colour = air.paint_light.a;
    if (lit) {
        vec3 brighter = 1.0 + fires / air.paint_light.rgb;
        white /= brighter;
        lamp_in_light = smoothstep(0.6, 2.0, max(white.r, max(white.g, white.b)));
        float theirs = brightness(fires);
        float share = theirs / (theirs + brightness(air.paint_light.rgb));
        colour = mix(colour, max(colour, air.paint_white.w), air.paint_hour.z * share);
    }
    vec3 greyed = mix(vec3(lum), n, colour) * air.paint_light.rgb;
    vec3 painted = paint(greyed, lum);
    // What the haze below leaves out as a lamp and is none.
    vec3 misted = vec3(0.0);
    if (lit && air.hour.w > 0.0) {
        vec3 shown = bare + (painted - bare) * (1.0 - lamp);
        misted = (haze(shown, place) - shown) * (lamp - lamp_in_light);
    }
    if (air.hour.w > 0.0) {
        painted = haze(painted, place);
    }
    if (air.screen.x > 0.0) {
        // It meets the surface's own colour, and stops at white. What glows
        // before the surface takes none: it gives it.
        vec3 behind = max(c - veil.rgb - texture(glowing, uv).rgb, 0.0) / max(veil.a, 0.001);
        vec3 own = behind / air.paint_light.rgb;
        own /= max(1.0, max(own.r, max(own.g, own.b)));
        painted += clamp(light_at(deep) * own, 0.0, 1.0) * (1.0 - clamp(painted, 0.0, 1.0));
    }
    return c + (painted - bare) * veil.a * (1.0 - lamp) + misted * veil.a;
}

vec3 finish(vec3 c) {
    vec3 drawn = c;
    float depth = air.depth.x > 0.0 ? depth_at(ivec2(uv * air.depth.xy)) : 0.0;
    bool sky = depth >= 1.0;
    if (push.detail.z > 0.0 && !sky) {
        c = sharpen(c);
    }
    float deep = deep_of(depth);
    vec3 place = place_of(uv, deep);
    if (air.depth.z > 0.0 && !sky) {
        c = look(c, place, deep);
    }
    // The source lays it under the hour's paint, which there also makes the
    // night dark. Here that paint would only turn it grey.
    if (air.depth.w > 0.0) {
        vec3 shine = texture(glow, uv).rgb;
        c = shine + c * (1.0 - shine);
    }
    if (air.depth.z > 0.0 && air.rays.w > 0.0) {
        c = rays(c, uv, place, sky);
    }
    if (push.detail.w > 0.0) {
        c = grade(c);
    }
    c = clamp(c, 0.0, 1.0);
    if (all(greaterThanEqual(uv, air.kept.xy)) && all(lessThan(uv, air.kept.zw))) {
        c = mix(c, drawn, textureLod(kept, uv, 0.0).a);
    }
    return c;
}
