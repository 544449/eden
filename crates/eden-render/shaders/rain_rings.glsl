// OURS (the client has no weather): the rain's rings, shared by the puddles
// (`surface.glsl`) and the water (`water.frag`). The including file declares
// the cell hash they key on, `game_hash12`.

// OURS (so light rain does not ripple every puddle;
// `untuned`): a cell rings in a cycle only while the
// rain's `rate` (0..1, `surface::ripple_on`, its Rust twin) passes that
// cycle's draw for the cell, faded in over RIPPLE_GATE below it, so light rain
// rings a few cells and none rings at 0. Each ring's strength is
// RIPPLE_STRENGTH_MIN..1 of the full as the rate rises.
const float RIPPLE_HZ = 1.3;
const float RIPPLE_GATE = 0.05;
const float RIPPLE_STRENGTH_MIN = 0.5;

// Rain rings on standing water: the slope of the rings around `p` (in ring
// cells) at time `t`, each cell's drop on its own phase, at `rate`. A cell
// that does not ring this cycle adds nothing and is skipped.
vec2 game_ripples(vec2 p, float t, float rate) {
    vec2 slope = vec2(0.0);
    vec2 cell = floor(p);
    for (int y = -1; y <= 1; ++y) {
        for (int x = -1; x <= 1; ++x) {
            vec2 c = cell + vec2(x, y);
            float h = game_hash12(c);
            vec2 centre = c + vec2(h, fract(h * 17.0));
            float cycle = t * RIPPLE_HZ + h * 7.0;
            float phase = fract(cycle);
            float draw = game_hash12(c + floor(cycle) * vec2(0.618, 1.414));
            float on = clamp((rate - draw) / RIPPLE_GATE, 0.0, 1.0);
            if (on <= 0.0) {
                continue;
            }
            vec2 d = p - centre;
            float r = length(d);
            float ring = r - phase * 1.1;
            float w = exp(-ring * ring * 40.0) * (1.0 - phase) * on;
            slope += (r > 1e-4 ? d / r : vec2(0.0)) * sin(ring * 30.0) * w;
        }
    }
    return slope;
}
