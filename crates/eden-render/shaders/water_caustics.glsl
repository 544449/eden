// OURS, beyond the client: the moving net of light the sun throws through the
// water on the ground under it, for `terrain.frag`.
//
// The includer has `game_hash12` and `game_simplex` (`surface.glsl`) and the
// sea's block before it.
//
// Source: wobble-fx `realistic-water/docs/pond.mjs` `caustic` (MIT), with
// Eden's hash and noise. World units, the game's up -Z. Every constant is
// `untuned`.

// A cell of the net.
const float CAUSTIC_CELL = 26.0;
const vec3 CAUSTIC_COLOUR = vec3(0.7, 0.9, 0.85);
// The net comes in over this depth and fades by this one.
const float CAUSTIC_SHORE = 20.0;
const float CAUSTIC_DEEP = 150.0;
// Water's index of refraction.
const float CAUSTIC_BEND = 1.333;

// The net's light at `p`, in cells: bright where two cells meet. `sharp`: 1 at
// the surface, less where the net blurs with depth.
float caustic_net(vec2 p, float clock, float sharp) {
    vec2 g = floor(p), w = fract(p);
    float a = 8.0, b = 8.0;
    for (int j = -1; j <= 1; ++j) {
        for (int i = -1; i <= 1; ++i) {
            vec2 cell = vec2(i, j);
            float phase = 6.283 * game_hash12(g + cell);
            float other = 6.283 * game_hash12(g + cell + 71.7);
            vec2 d = cell + 0.5 + 0.382 * sin(vec2(phase, other) + clock * 0.63) - w;
            float l = dot(d, d);
            b = min(b, max(a, l));
            a = min(a, l);
        }
    }
    float h = sqrt(b) - sqrt(a);
    return exp(-10.0 * sharp * h) + 0.3 * exp(-4.0 * h);
}

// What the sun's light is times on the ground at `world`. `sea`: the surface's
// world z, its clock in seconds, the strength. `travel`: the way the light
// goes down. `px`: the world units a pixel covers.
vec3 water_caustics(vec3 world, vec3 sea, vec3 travel, float px) {
    float depth = world.z - sea.x;
    float seen = sea.z * (1.0 - smoothstep(0.15, 0.4, px / CAUSTIC_CELL));
    if (depth <= 0.0 || seen <= 0.0) {
        return vec3(1.0);
    }
    // Where this light came through the surface: the sun's way, bent.
    vec2 from = world.xy - travel.xy / CAUSTIC_BEND * depth;
    float clock = sea.y;
    // The net's lines bend: its plane is warped before the cells are cut.
    vec2 plane = from / CAUSTIC_CELL;
    plane += 0.7 * vec2(game_simplex(plane * 0.7 + 0.11 * clock),
        game_simplex(plane.yx * 0.7 + 31.7 - 0.13 * clock));
    float net = caustic_net(plane + vec2(0.052, -0.067) * clock, clock,
        mix(1.0, 0.35, smoothstep(0.0, CAUSTIC_DEEP, depth)))
        * (0.32 + 0.9 * game_simplex(from / (1.4 * CAUSTIC_CELL) + 0.19 * clock));
    return 1.0 + CAUSTIC_COLOUR * net * seen * smoothstep(0.0, CAUSTIC_SHORE, depth)
        * exp(-depth / CAUSTIC_DEEP);
}
