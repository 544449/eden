// OURS, beyond the client: single ice crystals that flash in the sun, on the
// weather's snow. Included by `surface.glsl` where the includer defines
// GAME_SNOW_GLINT (`terrain.frag`), which sets the two values below before
// `game_surface_apply`.
//
// Source: wobble-fx `snow/docs/snow/sparkle.mjs` and `snow/docs/noise.mjs`
// (MIT). `glint_scramble` is lowbias32 by Chris Wellons (public domain). A
// crystal is found per pixel here, not drawn as a point. World units, the
// game's up -Z. Every constant is `untuned`.

// World `xy` per pixel along the screen's x and y.
mat2 game_glint_px;
// xyz the direction to the sun, w how much of the sun is open here: 1 in the
// sun, 0 in full shadow, whatever strength the shadow is drawn at.
vec4 game_glint_sun;

// The smallest square that holds one crystal, and the least pixels a square is
// wide.
const float GLINT_CELL = 0.5;
const float GLINT_CELL_PIXELS = 3.5;
// How well a face has to line up, and how bright it flashes.
const float GLINT_EXACT = 0.974;
const float GLINT_POWER = 260.0;
const vec3 GLINT_COLOUR = vec3(0.215, 0.275, 0.36);
// The share of crystals too dull to show.
const float GLINT_DULL = 0.55;
// How far the snow's own slope holds the faces.
const float GLINT_FLAT = 1.35;
// Full brightness up to here, then less with distance, and none past the last.
const float GLINT_FULL = 126.0;
const float GLINT_NEAR = 2000.0;
const float GLINT_FAR = 3500.0;

uint glint_scramble(uint x) {
    x ^= x >> 16u;
    x *= 0x7feb352du;
    x ^= x >> 15u;
    x *= 0x846ca68bu;
    return x ^ (x >> 16u);
}

uint glint_seed(vec2 cell, int level) {
    ivec2 at = ivec2(cell) + level * 7919;
    return glint_scramble(uint(at.x) + glint_scramble(uint(at.y) + 0x9e3779b9u));
}

// The next draw of `seed`, 0..1.
float glint_random(inout uint seed) {
    seed = glint_scramble(seed + 0x9e3779b9u);
    return float(seed >> 8u) / 16777216.0;
}

vec3 glint_rainbow(float x) {
    return clamp(1.5 - abs(4.0 * vec3(x) - vec3(1.0, 2.0, 3.0)), 0.0, 1.0);
}

// The flash at `world` on snow of normal `n`, for a white sun: one crystal a
// square, two faces a crystal. The squares grow with the pixel's footprint, so
// glints are as close together on the screen near and far.
vec3 game_snow_glint(vec3 world, vec3 n) {
    vec3 to_eye = game_surface.eye.xyz - world;
    float far = length(to_eye);
    vec2 dx = game_glint_px[0], dy = game_glint_px[1];
    float det = dx.x * dy.y - dy.x * dx.y;
    if (far >= GLINT_FAR || abs(det) < 1e-8) {
        return vec3(0.0);
    }
    float reach = sqrt(max(dot(dx, dx), dot(dy, dy)));
    float at = max(log2(max(reach, 1e-4) * GLINT_CELL_PIXELS / GLINT_CELL), 0.0);
    // A coarse square takes its place from the four fine ones in it by its own
    // draw, more of them as the pixel grows: no second look, no seam.
    int level = int(at);
    float size = GLINT_CELL * exp2(float(level));
    vec2 cell = floor(world.xy / (2.0 * size));
    uint seed = glint_seed(cell, level + 1);
    if (glint_random(seed) < fract(at)) {
        size *= 2.0;
    } else {
        cell = floor(world.xy / size);
        seed = glint_seed(cell, level);
        glint_random(seed);
    }
    float luck = glint_random(seed);
    if (luck < GLINT_DULL) {
        return vec3(0.0);
    }
    // Off the square's rim, so its dot is never cut.
    float px = glint_random(seed), py = glint_random(seed);
    vec2 d = world.xy - (cell + 0.3 + 0.4 * vec2(px, py)) * size;
    vec2 q = vec2(dy.y * d.x - dy.x * d.y, dx.x * d.y - dx.y * d.x) / det;
    float body = exp(-3.0 * dot(q, q)) * 1.6;
    if (body < 0.02) {
        return vec3(0.0);
    }
    vec3 aim = normalize(game_glint_sun.xyz + to_eye / max(far, 1.0));
    float lined = 0.0;
    for (int i = 0; i < 2; ++i) {
        float around = 6.2831853 * glint_random(seed);
        float z = glint_random(seed) * 2.0 - 1.0;
        vec2 side = sqrt(max(1.0 - z * z, 0.0)) * vec2(cos(around), sin(around));
        lined = max(lined, dot(normalize(n * GLINT_FLAT + vec3(side, z)), aim));
    }
    float flash = smoothstep(GLINT_EXACT, 1.0, lined);
    // A few blaze. Most barely show.
    float strength = (0.030 + 0.10 * luck + 0.9 * pow(luck, 6.0) + 5.0 * pow(luck, 18.0))
        * clamp(GLINT_FULL / max(far, 1.0), 0.25, 1.0)
        * (1.0 - smoothstep(GLINT_NEAR, GLINT_FAR, far));
    vec3 colour = GLINT_COLOUR * GLINT_POWER * strength * flash * body;
    // Some light goes through the ice and splits into colours.
    if (glint_random(seed) < 0.28) {
        float hue = fract(glint_random(seed) + (1.0 - lined) / (1.0 - GLINT_EXACT));
        colour *= mix(vec3(1.0), 2.1 * glint_rainbow(hue), 0.62);
    }
    return colour;
}
