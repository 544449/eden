#version 450
#extension GL_GOOGLE_include_directive : require

// OURS (the client has none, GWToolbox draws a shadow cube for a light): how
// much of the light of fires and glowing things (`point_light.glsl`) reaches
// what the camera's depth prepass shows. The light itself stays exact in the passes that take it; here is only
// what is left of it, shadowed over unshadowed (after Heitz, Hill and McGuire,
// "Combining Analytic Direct Illumination and Stochastic Shadows", 2018).
//
// The lights that give a surface most are each looked for along a ray through
// the prepass; the rest count as open. The strongest one past them is taken
// off each, so a light joins them at nothing and no edge shows where two change
// places. Half the prepass's sides; `light_shadow_smooth.frag` takes the grain.
//
// Output (left, view depth); depth 0 marks no prepass surface.

#define GAME_POINT_LIGHT_SET 0
#define GAME_POINT_LIGHT_BINDING 3
#define GAME_FIRES_LIT true
#include "point_light.glsl"

// `ShadowUniform` in `shadow/contact/fires.rs`.
layout(set = 0, binding = 0) uniform Fires {
    mat4 view_proj;     // camera-relative world -> clip
    mat4 inv_view_proj; // clip -> camera-relative world
    vec4 eye;           // xyz the eye, w how deep what casts is taken to be
    vec4 size;          // xy the prepass extent, zw its reciprocal
    vec4 march;         // x steps, y the least a carried light keeps clear, z the edge's fade (uv)
} fires;

layout(set = 0, binding = 1) uniform sampler2D depth_map;
layout(set = 0, binding = 2) uniform sampler2D normal_map;

layout(location = 0) out vec2 out_left;

// How many lights get a ray.
const int TRACED = 4;
// What rises less than this over the surface, for each unit it stands away,
// and `RISE_LEAST` at all, is the surface itself and shades nothing.
const float RISE = 0.06;
const float RISE_LEAST = 2.0;
// A living agent is no part of a fire: this near a larger one it still casts.
const float AGENT_CLEAR = 100.0;
// The way past where things cast is looked at this often, and at most so often.
const float AGENT_STEP = 25.0;
const float AGENT_STEPS = 8.0;
// Vertex and depth normals that agree less are of different surfaces.
const float NORMAL_AGREE = 0.8;

float view_depth(float d) {
    return 1.0 / (fires.inv_view_proj[2][3] * d + fires.inv_view_proj[3][3]);
}

// The place under the prepass texel `ip`, relative to the eye; `w` its depth.
vec4 place_at(ivec2 ip) {
    ip = clamp(ip, ivec2(0), ivec2(fires.size.xy) - 1);
    float d = texelFetch(depth_map, ip, 0).r;
    vec2 ndc = (vec2(ip) + 0.5) * fires.size.zw * 2.0 - 1.0;
    vec4 at = fires.inv_view_proj * vec4(ndc, d, 1.0);
    return vec4(at.xyz / at.w, d);
}

// The surface's own normal: of the nearer neighbour on each axis, so that an
// edge does not tilt it.
vec3 face_normal(ivec2 ip, vec3 c) {
    vec3 l = place_at(ip - ivec2(1, 0)).xyz - c;
    vec3 r = place_at(ip + ivec2(1, 0)).xyz - c;
    vec3 u = place_at(ip - ivec2(0, 1)).xyz - c;
    vec3 d = place_at(ip + ivec2(0, 1)).xyz - c;
    bvec2 first = equal(ip, ivec2(0));
    bvec2 last = equal(ip, ivec2(fires.size.xy) - 1);
    vec3 dx = first.x || (!last.x && dot(r, r) < dot(l, l)) ? r : -l;
    vec3 dy = first.y || (!last.y && dot(d, d) < dot(u, u)) ? d : -u;
    vec3 n = cross(dx, dy);
    n *= inversesqrt(max(dot(n, n), 1e-20));
    return dot(n, c) > 0.0 ? -n : n;
}

// What light `i` gives the surface at `world` with the normal `n`, as
// `game_point_light` has it.
float given(int i, vec3 world, vec3 n, float level) {
    vec4 at = game_point_lights.rows[2 * i];
    vec3 to_light = at.xyz - world;
    float d_sq = dot(to_light, to_light);
    float ratio = d_sq / (at.w * at.w);
    if (ratio >= 1.0) {
        return 0.0;
    }
    vec4 colour = game_point_lights.rows[2 * i + 1];
    float falloff = game_point_soft(colour, game_point_falloff_on(ratio, at.w, colour.w), level);
    vec3 direction = to_light * inversesqrt(max(d_sq, 1e-4));
    float facing = mix(dot(n, direction), -direction.z, level);
    return dot(colour.rgb, vec3(0.2126, 0.7152, 0.0722)) * falloff
        * clamp((facing + colour.w) / (1.0 + colour.w), 0.0, 1.0);
}

// How much of light `i` something hides from `place`, whose surface has the
// normal `n`. A ray that leaves the picture, or passes behind something by more
// than `eye.w`, is open.
float hidden(int i, vec3 place, vec3 n, float jitter) {
    vec4 at = game_point_lights.rows[2 * i];
    vec3 light = at.xyz - fires.eye.xyz;
    // What holds a flame does not hide it: nothing does as near as what burns
    // is large, all of it only half as far again, so a bowl's rim lets go and
    // no edge shows there. One on a body (a wrap over 1) keeps that body clear.
    float size = max(game_point_lights.sizes[i >> 2][i & 3], 1.0);
    float clear = size;
    float agent_size = min(size, AGENT_CLEAR);
    float agent_clear = agent_size;
    if (game_point_lights.rows[2 * i + 1].w > 1.0) {
        clear = max(clear, fires.march.y);
        agent_size = size;
        agent_clear = clear;
    }
    vec3 to_light = light - place;
    float reach = length(to_light) - clear;
    // The rest of the way, and all of it from a place that near, is a living
    // agent's alone.
    bool all_cast = reach > 0.0;
    float rest = clear - agent_clear;
    if (!all_cast) {
        reach += rest;
        clear = agent_clear;
    }
    if (reach <= 0.0) {
        return 0.0;
    }
    vec3 ray = to_light * (reach / (reach + clear));
    vec3 from = (fires.view_proj * vec4(place, 1.0)).xyw;
    vec3 along = (fires.view_proj * vec4(ray, 0.0)).xyw;
    ivec2 own = ivec2((from.xy / from.z * 0.5 + 0.5) * fires.size.xy);
    int steps = int(fires.march.x);
    int agent_steps = all_cast ? int(min(ceil(rest / AGENT_STEP), AGENT_STEPS)) : 0;
    float most = 0.0;
    for (int s = 0; s < steps + agent_steps; ++s) {
        float t;
        if (s < steps) {
            // Closer together near the surface.
            t = (float(s) + jitter) / float(steps);
            t *= mix(0.4, 1.0, t);
        } else {
            t = 1.0 + (float(s - steps) + jitter) / float(agent_steps) * rest / reach;
        }
        vec3 p = from + along * t;
        if (p.z <= 1.0) {
            break;
        }
        vec2 uv = p.xy / p.z * 0.5 + 0.5;
        if (any(lessThanEqual(uv, vec2(0.0))) || any(greaterThanEqual(uv, vec2(1.0)))) {
            break;
        }
        ivec2 texel = ivec2(uv * fires.size.xy);
        if (texel == own) {
            continue;
        }
        vec4 there = place_at(texel);
        if (there.w >= 1.0) {
            continue;
        }
        float behind = p.z - view_depth(there.w);
        if (behind <= 0.0 || behind >= fires.eye.w) {
            continue;
        }
        vec3 to = there.xyz - place;
        if (dot(n, to) < RISE_LEAST + RISE * length(to)) {
            continue;
        }
        float mark = texelFetch(normal_map, texel, 0).a;
        bool agent = mark >= 0.5 && mark < 0.875;
        if (!agent && (s >= steps || !all_cast)) {
            continue;
        }
        vec2 edge = min(uv, 1.0 - uv);
        float hides = clamp(min(edge.x, edge.y) / fires.march.z, 0.0, 1.0)
            * smoothstep(0.0, 0.5, agent
                ? (length(there.xyz - light) - agent_clear) / agent_size
                : (length(there.xyz - light) - clear) / size);
        most = max(most, hides);
        if (most >= 1.0) {
            break;
        }
    }
    return most;
}

void main() {
    ivec2 ip = min(ivec2(gl_FragCoord.xy) * 2, ivec2(fires.size.xy) - 1);
    vec4 c = place_at(ip);
    if (c.w >= 1.0) {
        out_left = vec2(1.0, 0.0);
        return;
    }
    float deep = view_depth(c.w);
    vec3 face = face_normal(ip, c.xyz);
    vec3 n = face;
    vec4 stored = texelFetch(normal_map, ip, 0);
    if (stored.a >= 0.5) {
        vec3 vertex = normalize(stored.xyz * 2.0 - 1.0);
        vertex = dot(vertex, c.xyz) > 0.0 ? -vertex : vertex;
        n = dot(vertex, face) >= NORMAL_AGREE ? vertex : face;
    }
    vec3 world = c.xyz + fires.eye.xyz;
    float level = smoothstep(0.12, 0.5, -n.z);

    // The strongest, in order, and one more.
    float most[TRACED + 1];
    int which[TRACED + 1];
    for (int k = 0; k <= TRACED; ++k) {
        most[k] = 0.0;
        which[k] = -1;
    }
    float all = 0.0;
    int count = int(game_point_lights.head.x);
    for (int i = 0; i < count; ++i) {
        float gives = given(i, world, n, level);
        all += gives;
        int light = i;
        for (int k = 0; k <= TRACED; ++k) {
            if (gives > most[k]) {
                float less = most[k];
                int other = which[k];
                most[k] = gives;
                which[k] = light;
                gives = less;
                light = other;
            }
        }
    }
    float lost = 0.0;
    // A FIXED 4x4 pattern, so two pictures of one scene compare.
    ivec2 cell = ivec2(gl_FragCoord.xy) & 3;
    float jitter = fract(0.5 + float(cell.x + 4 * cell.y) * 0.5698402910);
    for (int k = 0; k < TRACED; ++k) {
        float counts = most[k] - most[TRACED];
        // Less than a byte's step of what is there.
        if (counts <= 0.002 * all) {
            break;
        }
        lost += counts * hidden(which[k], c.xyz, face, fract(jitter + float(k) * 0.7548776662));
    }
    out_left = vec2(all > 0.0 ? clamp(1.0 - lost / all, 0.0, 1.0) : 1.0, deep);
}
