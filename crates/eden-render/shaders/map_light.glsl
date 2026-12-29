// The game's MAP light for props and foliage -- the GLSL twin of `map_light.rs`,
// which carries the tests. Nothing is decided here.
//
//   light = saturate(ambient + sun * lambert(N.L) + sum_omni), NOT halved the
//           stage then does tex * light, or saturate(2 * tex * light) for a
//           layer the client promoted to MODULATE2X while the map's mod2x latch
//           (MapParameters flags & 0x20) is set.
//
// No fill: the white 35 % fill is zone 0 = characters.
// PER VERTEX in the client (a generated vertex stage, the light clamped
// before interpolation);
// the per-pixel path is its dot3 bump materials only, which Eden lacks. The
// lamps are evaluated per vertex here too (`game_vertex_lamps`); the sun stays
// per pixel for its shadow.
//
// Include after declaring GAME_MAP_LIGHTS_SET / GAME_MAP_LIGHTS_BINDING to get the
// per-draw loop; the term functions need nothing.

// Plain max(N.L, 0), or the wrap-and-square when the draw's flags say so.
// Directional lights only.
float game_lambert(float ndl, bool wrap) {
    if (wrap) {
        float w = ndl * 0.5 + 0.5;
        return max(w * w, 0.0);
    }
    return max(ndl, 0.0);
}

vec3 game_directional(vec3 n, vec3 to_light, vec3 colour, bool wrap) {
    return colour * game_lambert(dot(n, to_light), wrap);
}

// The client's point-light emit order: hard d < far gate,
// max(N.L, 0) (never wrapped), ref / d with ref = far / 32. The max(d, ref)
// near clamp is not the client's; OURS, kept.
// pos_far = (world xyz, far), colour_ref = (colour * intensity, far / 32).
vec3 game_omni(vec3 n, vec3 p, vec4 pos_far, vec4 colour_ref) {
    vec3 to_light = pos_far.xyz - p;
    float d_sq = dot(to_light, to_light);
    if (d_sq <= 0.0) {
        return vec3(0.0);
    }
    float d = sqrt(d_sq);
    if (d >= pos_far.w) {
        return vec3(0.0);
    }
    float ndl = max(dot(n, to_light / d), 0.0);
    return colour_ref.rgb * (ndl * (colour_ref.w / max(d, colour_ref.w)));
}

// The CHARACTER fill's direction of travel (zone 0 = characters):
// The client's sky light update rotates -view about
// normalize(view.y, -view.x, 0) by -60 degrees (cos 0.5, sin 0.86602545).
// A vertical view falls back to
// straight down (+Z).
vec3 game_character_fill_travel(vec3 view) {
    vec2 a = vec2(view.y, -view.x);
    float a_sq = dot(a, a);
    if (a_sq <= 1e-12) {
        return vec3(0.0, 0.0, 1.0);
    }
    vec3 n = vec3(a * inversesqrt(a_sq), 0.0);
    vec3 u = -view;
    return u * 0.5 - cross(n, u) * 0.86602545 + n * (0.5 * dot(n, u));
}

// The light: the WHOLE sum saturated -- ambient inside the clamp, like the client.
vec3 game_light_sum(vec3 ambient, vec3 directional, vec3 omni) {
    return clamp(ambient + directional + omni, 0.0, 1.0);
}

// A draw's light word (`DrawLights::pack`): eight u16 halves, slots 0..6 the
// indices into the map light table, slot 7 the count (<= 7).
uint game_draw_light(uvec4 word, uint slot) {
    uint w = word[slot >> 1u];
    return (slot & 1u) == 0u ? (w & 0xFFFFu) : (w >> 16u);
}

#ifdef GAME_MAP_LIGHTS_SET
// `MapLightGpu`, 32 bytes each: pos_far then colour_ref.
struct GameMapLight {
    vec4 pos_far;
    vec4 colour_ref;
};
layout(std430, set = GAME_MAP_LIGHTS_SET, binding = GAME_MAP_LIGHTS_BINDING)
    readonly buffer GameMapLights {
    GameMapLight l[];
} game_map_lights;

// The whole per-draw term: map sun + ambient + the draw's selected lamps.
vec3 game_map_diffuse(vec3 n, vec3 p, vec3 ambient, vec3 to_sun, vec3 sun,
                    bool wrap, uvec4 word) {
    vec3 omni = vec3(0.0);
    uint count = min(game_draw_light(word, 7u), 7u);
    for (uint i = 0u; i < count; ++i) {
        GameMapLight light = game_map_lights.l[game_draw_light(word, i)];
        omni += game_omni(n, p, light.pos_far, light.colour_ref);
    }
    return game_light_sum(ambient, game_directional(n, to_sun, sun, wrap), omni);
}

// The draw's lamps at one VERTEX, as the client lights them: its point-light
// term runs in the vertex shader (max(N.L, 0) * ref / d * [d < far], no near
// clamp) and the vertex colour is saturated before the rasteriser
// interpolates it. So a lamp's hard cutoff lands on vertices, and a triangle
// with one vertex inside and one outside ramps across instead of cutting a
// sphere through it. Clamped to [-1, 1]: past either end the saturated sum
// with the sun and ambient no longer moves. d == 0 contributes nothing.
vec3 game_vertex_lamps(vec3 n, vec3 p, uvec4 word) {
    vec3 sum = vec3(0.0);
    uint count = min(game_draw_light(word, 7u), 7u);
    for (uint i = 0u; i < count; ++i) {
        GameMapLight light = game_map_lights.l[game_draw_light(word, i)];
        vec3 to_light = light.pos_far.xyz - p;
        float d = length(to_light);
        if (d <= 0.0 || d >= light.pos_far.w) {
            continue;
        }
        float ndl = max(dot(n, to_light / d), 0.0);
        sum += light.colour_ref.rgb * (ndl * (light.colour_ref.w / d));
    }
    return clamp(sum, -1.0, 1.0);
}
#endif
