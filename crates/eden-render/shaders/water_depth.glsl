// OURS, beyond the client: water whose cover follows its depth
// (`water::depth`). `water.frag` under `GAME_WATER_DEPTH` asks it how much of
// what lies behind the water comes through, by colour: the bed shows at the
// shore and goes under with depth, its red first.
//
// The includer defines `GAME_WATER_GROUND_SET`.
//
// Source: wobble-fx `realistic-water/docs/pond.mjs` (MIT): the ratio of the
// absorption between the colours. How strongly a water absorbs is taken from
// the map's own cover of it, which holds at WATER_REFERENCE of depth. World
// units, the game's up -Z. Every constant is `untuned`.

// Absorption per metre there, vec3(2.96, 1.1, .84), over its green.
const vec3 WATER_ABSORPTION = vec3(2.69, 1.0, 0.76);
// The depth at which the water covers as much as the map says.
const float WATER_REFERENCE = 60.0;
// The least cover of a water, so that a clear one still has depth.
const float WATER_COVER_MIN = 0.15;
// Past the shore a water keeps this share of the map's own cover, however
// shallow, so a brook does not vanish.
const float WATER_COVER_KEPT = 0.55;
// Over this depth the surface and its mirror come in at the shore.
const float WATER_SHORE = 10.0;
// Water's index of refraction, squared.
const float WATER_REFRACTION = 1.777;

// The ground's height at each node of the terrain's grid, a float's four bytes
// in a texel.
layout(set = GAME_WATER_GROUND_SET, binding = 0) uniform sampler2D water_ground_map;
layout(set = GAME_WATER_GROUND_SET, binding = 1) uniform WaterGround {
    // xy: the world place of node (0, 0). z: nodes per world unit.
    vec4 place;
    // xy: the last node.
    vec4 last;
} water_ground;

float water_ground_node(ivec2 at) {
    uvec4 b = uvec4(texelFetch(water_ground_map, at, 0) * 255.0 + 0.5);
    return uintBitsToFloat(b.r | (b.g << 8u) | (b.b << 16u) | (b.a << 24u));
}

// How far the ground lies under `plane` at world `xy`; past the grid as at its
// edge.
float water_depth(vec2 xy, float plane) {
    vec2 at = clamp((xy - water_ground.place.xy) * water_ground.place.z,
        vec2(0.0), water_ground.last.xy);
    ivec2 lo = ivec2(at), hi = min(lo + 1, ivec2(water_ground.last.xy));
    vec2 f = at - vec2(lo);
    float z = mix(
        mix(water_ground_node(lo), water_ground_node(ivec2(hi.x, lo.y)), f.x),
        mix(water_ground_node(ivec2(lo.x, hi.y)), water_ground_node(hi), f.x), f.y);
    return max(z - plane, 0.0);
}

// The share of the light from behind the water that comes through it, by
// colour: `ray` from the eye, `body` the map's cover of the water and `mirror`
// of its reflection.
vec3 water_through(vec2 xy, float plane, vec3 ray, float body, float mirror) {
    float depth = water_depth(xy, plane);
    float down = clamp(normalize(ray).z, 0.0, 1.0);
    float bent = sqrt(1.0 - (1.0 - down * down) / WATER_REFRACTION);
    // Down to the bed and back up to the eye.
    float way = depth * 0.5 * (1.0 + 1.0 / bent);
    float cover = -log(1.0 - clamp(body, WATER_COVER_MIN, 0.98));
    vec3 clear = exp(-WATER_ABSORPTION * cover * way / WATER_REFERENCE);
    float shore = smoothstep(0.0, WATER_SHORE, depth);
    clear = min(clear, vec3(1.0 - WATER_COVER_KEPT * body * shore));
    return clear * (1.0 - mirror * shore);
}
