// OURS: what the
// weather leaves on a surface, applied where the sky reaches it. The client
// has no weather; nothing here is the client's, every look constant is
// `untuned`. `eden_render::shadow::surface` carries the block's layout, the
// numbers and the tests.
//
// OFF IS THE BASE PROGRAM. Every use sits behind `GAME_SURFACE` (a
// specialization constant: bit 0 while the weather's surfaces are on, bit 1
// is `point_light.glsl`'s and the soft shadows' in `shadow_sample.glsl`), so a
// pipeline built without it runs exactly the code it ran before; the block
// and the map below are bound (a placeholder while off) but never read.
//
// Include after defining GAME_SURFACE_SET and GAME_SURFACE_BINDING. The game's up is
// -Z: "up-facing" is `-n.z`.
//
// A VERTEX stage defines GAME_SURFACE_VERTEX first
// (`dx9s.vert`) and gets the block and the maps alone (`game_surface_live`);
// the terms are the fragment stages' (a translated pass runs them through
// `dx9s_surface.frag`).

#ifndef GAME_SURFACE_DECLARED
#define GAME_SURFACE_DECLARED
layout(constant_id = 21) const int GAME_SURFACE = 0;
#endif

// Look constants (`untuned`, to be tuned): a canopy cover between these
// two fades a puddle out; a puddle mirrors at least this much of the sky.
const float PUDDLE_CANOPY_MIN = 0.05;
const float PUDDLE_CANOPY_MAX = 0.3;
const float PUDDLE_MIRROR_MIN = 0.15;
// How sharp a fire is in a puddle (`untuned`): a fire is wider than the sun.
const float PUDDLE_FIRE_EXPONENT = 120.0;

// `SurfaceUniform` in `shadow/surface.rs`, std140, 144 bytes.
layout(std140, set = GAME_SURFACE_SET, binding = GAME_SURFACE_BINDING) uniform GameSurface {
    // The occlusion map's light clip from (world - occl_origin.xyz).
    mat4 occl_vp;
    // xyz the map's box centre, world; w 1 when the map was drawn (0: the
    // sky reaches everything, the up-facing-only fallback).
    vec4 occl_origin;
    // x one texel in uv, y the receiver bias in depth, z the filter's tap
    // spacing in texels, w the edge fade slope in 1/uv.
    vec4 occl_params;
    // The weather's levels, 0..1: x wetness, y snow cover, z dust, w frost.
    vec4 terms;
    // x the rain falling now (0..1: ripples), y the weather's clock in
    // seconds (still on a held shot), z CUTOUT_SHELTER (how much of the
    // sky a canopy keeps off), w 1 while the probe
    // is bound (`game_probe`), else 0 (the analytic sky alone).
    vec4 rain;
    // xyz the eye, world; w the overcast (the mirrored sky goes
    // toward the haze as the dome does).
    vec4 eye;
    // The coarse, map-wide map, as occl_vp / occl_origin /
    // occl_params.
    mat4 coarse_vp;
    vec4 coarse_origin;
    vec4 coarse_params;
    // The sky a wet surface mirrors: the sky ramp's rows (each
    // averaged over the azimuth, premultiplied as the dome draws it) at
    // ~22.5, 45 and 90 degrees of elevation; w 1 when the map has a ramp
    // (else the haze alone, as before).
    vec4 sky_low;
    vec4 sky_mid;
    vec4 sky_top;
} game_surface;

// The occlusion map: depth from above, compare LESS_OR_EQUAL (the sun's
// sampler), border white.
layout(set = GAME_SURFACE_SET, binding = GAME_SURFACE_BINDING + 1)
    uniform sampler2DShadow game_occl_map;
// The coarse map over the whole map, sampled past the fine one.
layout(set = GAME_SURFACE_SET, binding = GAME_SURFACE_BINDING + 2)
    uniform sampler2DShadow game_occl_coarse;
// Each map's canopy (the alpha-tested and blended
// casters: leaf cards, fronds) over the same box, as the maps.
layout(set = GAME_SURFACE_SET, binding = GAME_SURFACE_BINDING + 3)
    uniform sampler2DShadow game_canopy_map;
layout(set = GAME_SURFACE_SET, binding = GAME_SURFACE_BINDING + 4)
    uniform sampler2DShadow game_canopy_coarse;
// OURS: the reflection
// probe's cube, world-space, its view from the cube's level 1 (the mip skip).
// Alpha is coverage, the colour premultiplied: where a face drew
// nothing the live sky fills in. A 1x1 placeholder, never read, while
// `rain.w` is 0 (no probe) and in the probe's own faces.
#ifndef GAME_SURFACE_VERTEX
layout(set = GAME_SURFACE_SET, binding = GAME_SURFACE_BINDING + 5)
    uniform samplerCube game_probe;
#endif
// The probe's levels (of its view): a puddle's near-mirror sharp, the wet
// film's sheen blurrier (`untuned`).
const float PROBE_POOL_LOD = 0.0;
const float PROBE_FILM_LOD = 2.0;

// How much of the sky reaches `world`, 1 open, 0 under a roof or a canopy. A
// 3x3 of filtered compares `params.z` texels apart in one map, so the edge is
// soft and a little shows under the eaves; `inside` its weight, fading over the
// map's rim. The fine map near (ahead of the eye), the coarse map-wide one past
// it, cross-faded at the fine rim; open sky only where neither was drawn. `x`
// the open sky, `y` how much canopy covers `world` (0 none, 1 a closed one),
// from 4 compares at the filter's corners (its cards have holes: a coarser,
// cheaper filter than the roofs').
vec2 game_occl_tap(sampler2DShadow map, sampler2DShadow canopy, mat4 vp, vec4 origin,
    vec4 params, vec3 world, out float inside) {
    inside = 0.0;
    if (origin.w < 0.5) {
        return vec2(1.0, 0.0);
    }
    vec4 p = vp * vec4(world - origin.xyz, 1.0);
    vec2 uv = p.xy * 0.5 + 0.5;
    if (any(lessThan(uv, vec2(0.0))) || any(greaterThan(uv, vec2(1.0)))) {
        return vec2(1.0, 0.0);
    }
    float ref = p.z - params.y;
    float step_uv = params.x * max(params.z, 1.0);
    float sum = 0.0;
    for (int y = -1; y <= 1; ++y) {
        for (int x = -1; x <= 1; ++x) {
            sum += texture(map, vec3(uv + vec2(x, y) * step_uv, ref));
        }
    }
    float leaf = 0.0;
    for (int y = -1; y <= 1; y += 2) {
        for (int x = -1; x <= 1; x += 2) {
            leaf += texture(canopy, vec3(uv + vec2(x, y) * step_uv, ref));
        }
    }
    vec2 rim = min(uv, 1.0 - uv);
    inside = clamp(min(rim.x, rim.y) * params.w, 0.0, 1.0);
    return vec2(sum / 9.0, 1.0 - leaf / 4.0);
}

// `x` the exposure (`min(open, 1 - CUTOUT_SHELTER x canopy)`), `y` the
// canopy's cover alone.
vec2 game_exposure(vec3 world) {
    float fine_in;
    float coarse_in;
    vec2 fine = game_occl_tap(game_occl_map, game_canopy_map, game_surface.occl_vp,
        game_surface.occl_origin, game_surface.occl_params, world, fine_in);
    // Inside the fine map's rim the coarse one does not count.
    if (fine_in >= 1.0) {
        return vec2(min(fine.x, 1.0 - game_surface.rain.z * fine.y), fine.y);
    }
    vec2 coarse = game_occl_tap(game_occl_coarse, game_canopy_coarse, game_surface.coarse_vp,
        game_surface.coarse_origin, game_surface.coarse_params, world, coarse_in);
    vec2 far = mix(vec2(1.0, 0.0), coarse, coarse_in);
    vec2 sky = mix(far, fine, fine_in);
    return vec2(min(sky.x, 1.0 - game_surface.rain.z * sky.y), sky.y);
}

// Whether any weather term is live: the uniform early-out.
bool game_surface_live() {
    return any(greaterThan(game_surface.terms, vec4(0.0)));
}

// A hash in [0, 1) of a cell (Dave Hoskins' hash12).
float game_hash12(vec2 p) {
    vec3 p3 = fract(vec3(p.xyx) * 0.1031);
    p3 += dot(p3, p3.yzx + 33.33);
    return fract((p3.x + p3.y) * p3.z);
}

// The surfaces' noise was
// value noise on a square lattice, a C1 smoothstep between four hashed
// corners: its features line up with the world axes, and the thresholds the
// terms put on it (smoothstep bands, the dust's two tones) cut those
// features into squares. Its finest octaves (7 and 9 units) also had no
// filter, so far away they aliased into blocks. Now: 2-D simplex noise
// (a triangular lattice, three corners with hashed gradients: no axis to
// line up with, one hash fewer than before, no texture), and each octave
// fades to its mean once its cell is under ~2 pixels (`game_px`), as a mip
// would.

// One hashed unit gradient for lattice corner `c`.
vec2 game_gradient(vec2 c) {
    float a = game_hash12(c) * 6.2831853;
    return vec2(cos(a), sin(a));
}

// 2-D simplex noise in about [0, 1], mean 0.5.
float game_simplex(vec2 p) {
    const float K1 = 0.36602540; // (sqrt(3) - 1) / 2
    const float K2 = 0.21132487; // (3 - sqrt(3)) / 6
    vec2 i = floor(p + (p.x + p.y) * K1);
    vec2 a = p - i + (i.x + i.y) * K2;
    vec2 o = a.x > a.y ? vec2(1.0, 0.0) : vec2(0.0, 1.0);
    vec2 b = a - o + K2;
    vec2 c = a - 1.0 + 2.0 * K2;
    vec3 h = max(0.5 - vec3(dot(a, a), dot(b, b), dot(c, c)), 0.0);
    vec3 n = h * h * h * h
        * vec3(dot(a, game_gradient(i)), dot(b, game_gradient(i + o)), dot(c, game_gradient(i + 1.0)));
    return clamp(0.5 + 35.0 * (n.x + n.y + n.z), 0.0, 1.0);
}

// World units a pixel covers here. A fragment stage sets it (`game_footprint`)
// before its first `discard` and before `game_surface_apply`: a derivative taken
// after a pixel of the quad left is undefined.
float game_px = 0.0;

// OURS (every value `untuned`, to be
// tuned): the wet film's bump, the dust's grain, and the wet gloss's cap on
// rough materials.
// The terrain's albedo read as height: world units of relief per unit of
// luma (`terrain.frag` takes the slope).
const float WET_BUMP_HEIGHT = 1.5;
// The micro-bump: the slope of a fine simplex noise, and its features'
// size in world units.
const float WET_MICRO_BUMP = 0.3;
const float WET_MICRO_SCALE = 4.0;
// The bumps fade out between these distances from the eye (the ripples'
// band) and, per pixel, as their texels or cells fall under ~1 pixel.
const float BUMP_FADE_NEAR = 1500.0;
const float BUMP_FADE_FAR = 3000.0;
// The dust's grain: features this many world units across, this much
// brighter / darker, sloped this much, and catching this much of the sun.
const float DUST_GRAIN_SIZE = 4.0;
const float DUST_GRAIN_CONTRAST = 0.18;
const float DUST_GRAIN_BUMP = 0.5;
const float DUST_GRAIN_GLINT = 0.5;
// The gloss cap: a fully rough material keeps this share of the wet sheen
// and of its exponent's rise; roughness ramps over this band of the albedo's
// texel-to-texel contrast (luma).
const float GLOSS_ROUGH_CAP = 0.3;
const float GLOSS_ROUGH_LO = 0.02;
const float GLOSS_ROUGH_HI = 0.10;
// OURS (so the wet surface's specular is not noise only;
// `untuned`): the film's gloss is a base level the noise
// only swings about (`surface::wet_film`, its Rust twin), and the water fills
// the micro relief as it soaks, so the bump fades with the wetness
// (`surface::wet_bump_keep`).
const float WET_FILM_BASE = 0.8;
const float WET_FILM_SWING = 0.4;
const float WET_BUMP_FILL = 0.75;

// OURS (`untuned`;
// `surface::puddle_mask`, its Rust twin): a puddle lies on ground whose
// up-facing share is over PUDDLE_SLOPE_MIN..MAX (none on a slope), where the
// hollow measure passes PUDDLE_HOLLOW_MIN..MAX. The measure is the puddle
// mask's noise, lifted by PUDDLE_LOW_GAIN in a full terrain hollow and lowered
// as much on a rise (`game_low`); on level ground it is the noise alone.
const float PUDDLE_SLOPE_MIN = 0.94;
const float PUDDLE_SLOPE_MAX = 0.99;
const float PUDDLE_HOLLOW_MIN = 0.6;
const float PUDDLE_HOLLOW_MAX = 0.72;
const float PUDDLE_LOW_GAIN = 0.4;
// OURS (`untuned`; `surface::puddle_fill`, its Rust twin): a puddle fills
// with the soak. From PUDDLE_FILL_START of it, the pool's edge sinks from
// PUDDLE_FILL_EDGE of the hollow measure (the deepest spots only) to
// PUDDLE_HOLLOW_MIN at a full soak, so a pool starts small in each hollow's
// lowest point, spreads as the ground soaks and shrinks back as it dries.
const float PUDDLE_FILL_START = 0.25;
const float PUDDLE_FILL_EDGE = 0.95;
const float PUDDLE_FILL_RIM = 0.03;

// OURS (wet darkening applies to STEEP
// faces too, `untuned`): a steep face read covered by itself, since the
// exposure filter's uphill taps (EXPOSURE_SPACING 1.5 texels, ~7.5 units)
// land on the same face higher than the receiver bias (12 units) once it is
// steeper than ~58 degrees. `game_surface_apply` samples the exposure
// EXPOSURE_REACH units outward along the normal's horizontal part, faded in
// over REACH_UP_MIN..MAX of the up-facing share `-n.z`, so vertical
// faces are wet only where rain reaches them: the fade now
// starts under vertical, so a wall samples the sky beside it (an outer wall
// wets; one under a roof or an eave deeper than ~EXPOSURE_REACH plus the
// filter's ~7.5 units stays dry), and a face tilted more than ~6 degrees
// down samples at the face as before (it stays dry under its own top).
#ifndef GAME_SURFACE_VERTEX
const float EXPOSURE_REACH = 16.0;
const float REACH_UP_MIN = -0.1;
const float REACH_UP_MAX = -0.03;
#endif

// Set by the caller before `game_surface_apply` (the terrain only, from its
// pooling map, `terrain/pool.rs`): how far the ground lies under its
// surroundings, 1 a full hollow, -1 a full rise, 0 level (and everywhere
// else).
float game_low = 0.0;

// Set by the caller before `game_surface_apply`, in uniform control flow
// (the terrain only; 0 elsewhere): the albedo-as-height slope per world
// unit, faded by its texel footprint, and the material's roughness 0..1.
vec2 game_albedo_slope = vec2(0.0);
float game_rough = 0.0;

// The surfaces' noise at world `xy` with features `scale` units across,
// fading to its mean 0.5 as a cell falls under ~2 pixels.
float game_noise(vec2 xy, float scale) {
    float fade = smoothstep(0.35, 0.7, game_px / scale);
    return fade >= 1.0 ? 0.5 : mix(game_simplex(xy / scale), 0.5, fade);
}

// The slope of `game_noise` at `xy` (features `scale` across), per world
// unit, by forward differences: zero once the noise has faded to its mean.
vec2 game_noise_slope(vec2 xy, float scale) {
    float d = 0.15 * scale;
    float c = game_noise(xy, scale);
    return vec2(game_noise(xy + vec2(d, 0.0), scale) - c, game_noise(xy + vec2(0.0, d), scale) - c) / d;
}

// The rain's rings (`game_ripples`), shared with `water.frag`.
#include "rain_rings.glsl"

// The sky
// along the reflected ray `r`, for a wet film and a puddle to mirror. Eden
// has no environment cube to sample (a planar target exists only at the sea
// plane), so this is
// the dome itself, analytic: the `haze` at the horizon and below, then the
// sky ramp's three rows up to the zenith, flattened toward the haze by the
// overcast as the dome is. No texture sample; the haze alone on a map with
// no ramp (`sky_low.w` 0).
vec3 game_sky_env(vec3 r, vec3 haze) {
    if (game_surface.sky_low.w < 0.5) {
        return haze;
    }
    // sin(elevation) of the ray, the game's up being -Z: 0.38 is 22.5 degrees,
    // 0.71 is 45.
    float e = clamp(-r.z, 0.0, 1.0);
    vec3 c = mix(haze, game_surface.sky_low.rgb, smoothstep(0.0, 0.38, e));
    c = mix(c, game_surface.sky_mid.rgb, smoothstep(0.38, 0.71, e));
    c = mix(c, game_surface.sky_top.rgb, smoothstep(0.71, 1.0, e));
    return mix(c, haze, 0.5 * clamp(game_surface.eye.w, 0.0, 1.0));
}

// How far a surface soaks, 0..1, at wet `level` (the weather's times the
// exposure), `up` its up-facing share; `hollow` the puddle measure there.
// Higher surfaces dry first, puddles last: each
// surface keeps its wet look down to its own threshold of the global
// level; steep and raised (not hollow) surfaces have the highest, so
// they dry first, the puddles' hollows last. All wet at a full level.
float game_wet_soak(vec3 world, float up, float level, out float hollow) {
    // Where water gathers: the puddle mask's noise, lifted in the terrain's
    // low spots and lowered on its rises (`game_low`).
    hollow = clamp(game_noise(world.xy, 260.0) + PUDDLE_LOW_GAIN * game_low, 0.0, 1.0);
    float keeps = smoothstep(0.4, 0.95, up) * mix(0.4, 1.0, smoothstep(0.35, 0.72, hollow));
    float threshold = 0.6 * (1.0 - keeps);
    return clamp((level - threshold) / (1.0 - threshold), 0.0, 1.0);
}

// How far a puddle covers the ground at `hollow` (the puddle measure) when
// it has soaked `w`: its edge sinks with the fill (PUDDLE_FILL_START), and
// it fades in over the first 0.05 of the fill.
float game_puddle_fill(float hollow, float w) {
    float fill = clamp((w - PUDDLE_FILL_START) / (1.0 - PUDDLE_FILL_START), 0.0, 1.0);
    // The rim widens with the fill: a new pool is small but already clear.
    float band = mix(PUDDLE_FILL_RIM, PUDDLE_HOLLOW_MAX - PUDDLE_HOLLOW_MIN, fill);
    float edge = mix(PUDDLE_FILL_EDGE, PUDDLE_HOLLOW_MIN, fill);
    return smoothstep(edge, edge + band, hollow) * smoothstep(0.0, 0.05, fill);
}

#ifdef GAME_POINT_LIGHT_SET
#ifndef GAME_FIRES_LIT
// Whether the light of fires is in this pipeline.
#define GAME_FIRES_LIT ((GAME_SURFACE & 2) != 0)
#endif
// `point_light.glsl`, which a stage with the light of fires includes next.
vec3 game_point_glint(vec3 world, vec3 n, vec3 v, float exponent);
#endif

#ifndef GAME_SURFACE_VERTEX
// WET (weather source only): `colour` the lit
// colour before the fog, `n` the unit normal, `to_sun` the unit direction to
// the sun and `sun` its colour as it reaches here (shadow included), `sky`
// the haze (the mirrored sky's horizon, `game_sky_env`), `canopy` the
// canopy's cover over it. Porous darkening, a tighter and brighter
// Blinn-Phong lobe, a Fresnel sky reflection, and on up-facing open ground
// puddles: darker, a near mirror, rippled while it rains.
vec3 game_surface_wet(vec3 colour, vec3 world, vec3 n, vec3 to_sun, vec3 sun, vec3 sky,
    float exposure, float canopy, float gloss) {
    // Far ripples would read as noise: the
    // ripples' footprint (`game_px`). A ring is
    // ~0.2 ripple cells across; under ~2 px (0.1 cells a pixel) it fades, as
    // a mip would, and with distance.
    vec2 ripple_uv = world.xy / 40.0;
    float ripple_fade = (1.0 - smoothstep(0.05, 0.1, game_px / 40.0))
        * (1.0 - smoothstep(1500.0, 3000.0, distance(game_surface.eye.xyz, world)));
    float level = clamp(game_surface.terms.x, 0.0, 1.0) * exposure;
    if (level <= 0.0) {
        return colour;
    }
    vec3 v = normalize(game_surface.eye.xyz - world);
    float up = clamp(-n.z, 0.0, 1.0);
    // Where water gathers (`game_wet_soak`'s hollow), on flat ground.
    float hollow;
    float w = game_wet_soak(world, up, level, hollow);
    float flat_ground = smoothstep(PUDDLE_SLOPE_MIN, PUDDLE_SLOPE_MAX, up);
    if (w <= 0.0) {
        return colour;
    }
    // No gloss (a card): no pool, no sheen, so only the porous darkening.
    if (gloss <= 0.0) {
        return colour * (1.0 - 0.45 * w);
    }
    float pool = game_puddle_fill(hollow, w) * flat_ground * gloss;
    // No puddles under tree canopy: a puddle
    // forms only in the open. The canopy alone gates it, so the ground under
    // trees keeps its partial wet (CUTOUT_SHELTER) but never pools, even at
    // a crown's edge where the exposure is most of the way back.
    pool *= 1.0 - smoothstep(PUDDLE_CANOPY_MIN, PUDDLE_CANOPY_MAX, canopy);
    // The film's normal, bumped by the ground's own texture (the
    // terrain's albedo slope) and a micro-bump of noise, so the highlight
    // breaks up along stones and cracks. Faded with distance (the ripples'
    // band) and per pixel (the slope's own footprint fade, the noise's);
    // none where it pools: standing water is a flat mirror.
    float near = 1.0 - smoothstep(BUMP_FADE_NEAR, BUMP_FADE_FAR, distance(game_surface.eye.xyz, world));
    vec2 bump = (game_albedo_slope * WET_BUMP_HEIGHT
        + game_noise_slope(world.xy, WET_MICRO_SCALE) * WET_MICRO_BUMP * WET_MICRO_SCALE)
        * near * (1.0 - pool) * (1.0 - WET_BUMP_FILL * w);
    // The game's up is -Z: a rise toward +x tilts an up-facing normal toward -x.
    vec3 nw = normalize(n - vec3(bump, 0.0) * up);
    if (pool > 0.0 && game_surface.rain.x > 0.0 && ripple_fade > 0.0) {
        float rate = clamp(game_surface.rain.x, 0.0, 1.0);
        vec2 s = game_ripples(ripple_uv, game_surface.rain.y, rate) * 0.35
            * mix(RIPPLE_STRENGTH_MIN, 1.0, rate) * ripple_fade;
        nw = normalize(nw + vec3(s, 0.0) * up);
    }
    // Porous darkening (x 1 - 0.45 w), puddles darker still.
    vec3 out_c = colour * (1.0 - 0.45 * w) * (1.0 - 0.3 * pool);
    // The film's gloss varies over
    // the surface (two octaves of noise) and with the texel's brightness
    // (a dark, rough texel holds less of a sheen), both `untuned`.
    // About a base, WET_FILM_BASE +- WET_FILM_SWING / 2 (before,
    // 0.35 + 0.65 x the noise, which also scaled the lobe's exponent: the
    // sheen read as the noise alone).
    float film_noise = 0.65 * game_noise(world.xy, 35.0) + 0.35 * game_noise(world.xy, 9.0);
    float film = clamp(WET_FILM_BASE + WET_FILM_SWING * (film_noise - 0.5), 0.0, 1.0);
    float lum = dot(colour, vec3(0.299, 0.587, 0.114));
    // The gloss cap: a rough or porous material (`game_rough`) keeps only
    // GLOSS_ROUGH_CAP of the film's sheen and of its exponent's rise, so wet
    // grass or dirt does not shine like wet marble. Puddles are untouched.
    float cap = mix(1.0, GLOSS_ROUGH_CAP, clamp(game_rough, 0.0, 1.0));
    float sheen = film * mix(0.5, 1.0, smoothstep(0.05, 0.35, lum)) * gloss * cap;
    // The sun's lobe: brighter and tighter as it soaks (exponent x (1 + 3 w)),
    // its width the wetness's alone (not the noise's).
    vec3 h = normalize(to_sun + v);
    float film_exponent = 16.0 * (1.0 + 3.0 * w * cap);
    float spec = pow(max(dot(nw, h), 0.0), mix(film_exponent, 400.0, pool));
    out_c += sun * spec * (0.35 * w * sheen + 0.9 * pool);
#ifdef GAME_POINT_LIGHT_SET
    // The fires' lobes beside it, as strong.
    if (GAME_FIRES_LIT) {
        out_c += game_point_glint(world, nw, v, mix(film_exponent, PUDDLE_FIRE_EXPONENT, pool))
            * (0.35 * w * sheen + 0.9 * pool);
    }
#endif
    // The sky's reflection, Fresnel (water's F0 0.02). Along the
    // reflected ray (`game_sky_env`), so the ripples bend the sky they mirror;
    // a puddle mirrors at least PUDDLE_MIRROR_MIN of it (standing water over
    // dark ground reads as a mirror well before grazing).
    float f = 0.02 + 0.98 * pow(1.0 - clamp(dot(nw, v), 0.0, 1.0), 5.0);
    vec3 r = reflect(-v, nw);
    vec3 env = game_sky_env(r, sky);
    // The probe along the same bumped reflection, its
    // uncovered part filled by the live sky (the RDR2-style split).
    if (game_surface.rain.w > 0.5) {
        vec4 probe = textureLod(game_probe, r, mix(PROBE_FILM_LOD, PROBE_POOL_LOD, pool));
        env = probe.rgb + (1.0 - probe.a) * env;
    }
    out_c = mix(out_c, env, f * 0.35 * w * sheen + max(f, PUDDLE_MIRROR_MIN) * 0.6 * pool);
    return out_c;
}
#endif

#ifdef GAME_SNOW_GLINT
#include "snow_glint.glsl"
#endif

// SNOW: snow cover on up-facing, open
// surfaces, patchy while thin (a noise threshold the level eats into), lit by
// `light` (the light that multiplies an albedo here, so it is bluish in the
// shadow), with a faint sparkle of the sun, or crystals that flash in it
// (`snow_glint.glsl`).
vec3 game_surface_snow(vec3 colour, vec3 light, vec3 world, vec3 n, vec3 sun, float exposure) {
    float level = clamp(game_surface.terms.y, 0.0, 1.0);
    if (level <= 0.0) {
        return colour;
    }
    float up = clamp(-n.z, 0.0, 1.0);
    float patches = game_noise(world.xy, 150.0);
    float cover = clamp(level * 1.6 - (1.0 - patches) * 0.6, 0.0, 1.0)
        * smoothstep(0.3, 0.75, up) * exposure;
    vec3 snow = vec3(0.86, 0.89, 0.95) * light;
#ifdef GAME_SNOW_GLINT
    if (GAME_SNOW_GLINT) {
        bool sunny = cover > 0.0 && game_glint_sun.w > 0.02 && max(sun.r, max(sun.g, sun.b)) > 0.01;
        vec3 glint = sunny ? sun * game_glint_sun.w * game_snow_glint(world, n) : vec3(0.0);
        return mix(colour, snow + glint, cover);
    }
#endif
    float sparkle = step(0.996, game_hash12(floor(world.xy * 0.5))) * 0.6;
    return mix(colour, snow + sun * sparkle, cover);
}

// FROST (the weather's light frost under a falling snow): rime on up-facing
// faces and rims, a crystal noise, applied after the wet.
vec3 game_surface_frost(vec3 colour, vec3 light, vec3 world, vec3 n, float exposure) {
    float level = clamp(game_surface.terms.w, 0.0, 1.0) * exposure;
    if (level <= 0.0) {
        return colour;
    }
    vec3 v = normalize(game_surface.eye.xyz - world);
    float rim = pow(1.0 - clamp(abs(dot(n, v)), 0.0, 1.0), 3.0);
    float rime = max(clamp(-n.z, 0.0, 1.0), rim) * game_noise(world.xy, 6.0);
    return mix(colour, vec3(0.78, 0.87, 1.0) * light, level * (0.35 + 0.65 * rime));
}

// DUST: desaturated 60 % and drawn toward tan, mostly on up-facing faces; the
// wet washes it off (`dust × (1 − wet)`).
vec3 game_surface_dust(vec3 colour, vec3 light, vec3 world, vec3 n, vec3 to_sun, vec3 sun,
    float exposure) {
    float level = clamp(game_surface.terms.z, 0.0, 1.0) * (1.0 - clamp(game_surface.terms.x, 0.0, 1.0))
        * exposure;
    if (level <= 0.0) {
        return colour;
    }
    float up = clamp(-n.z, 0.0, 1.0);
    // Dust as layers, not a
    // tint. GWToolbox has no surface dust (its layering is the airborne
    // CloudCover band), so this is OURS, `untuned`: broad drifts that fill
    // first (a threshold the level eats into), a finer grain over them, and two
    // tones (a pale fine silt on top of a warmer sand).
    float drifts = game_noise(world.xy, 320.0);
    float grain = game_noise(world.xy, 22.0);
    float silt = game_noise(world.xy + 221.9, 7.0);
    // Not a flat sheet with a high-contrast camouflage over it: the drifts
    // decide more, the grain
    // and the two tones are softer, and the deposit tops out at 0.8, so the
    // ground's own texture shows through (`untuned`).
    float lie = clamp(level * 1.2 - (1.0 - drifts) * 0.8, 0.0, 1.0);
    float cover = clamp(lie * mix(0.85, 1.0, grain), 0.0, 1.0) * (0.3 + 0.7 * up) * 0.8;
    vec3 sand = mix(vec3(0.70, 0.60, 0.46), vec3(0.78, 0.70, 0.57), smoothstep(0.3, 0.85, silt));
    float grey = dot(colour, vec3(0.299, 0.587, 0.114));
    // Dust under the deposit dulls the surface (45 % desaturated at full).
    vec3 dull = mix(colour, vec3(grey), 0.45 * level);
    // A fine grain in the dust's colour, and a tiny bump of the
    // same noise so the grains catch the sun (the rise in N.L over the flat
    // deposit's). Both fade with the noise (under ~2 px a cell) and with
    // distance.
    float fine = game_noise(world.xy + 57.3, DUST_GRAIN_SIZE);
    vec3 grained = sand * (1.0 + DUST_GRAIN_CONTRAST * (2.0 * fine - 1.0));
    float near = 1.0 - smoothstep(BUMP_FADE_NEAR, BUMP_FADE_FAR, distance(game_surface.eye.xyz, world));
    vec2 slope = game_noise_slope(world.xy + 57.3, DUST_GRAIN_SIZE) * DUST_GRAIN_BUMP * DUST_GRAIN_SIZE
        * near;
    vec3 nb = normalize(n - vec3(slope, 0.0) * up);
    float glint = max(max(dot(nb, to_sun), 0.0) - max(dot(n, to_sun), 0.0), 0.0);
    return mix(dull, grained * light + sun * glint * DUST_GRAIN_GLINT, cover);
}

#ifndef GAME_SURFACE_VERTEX
// Sets `game_px` for this pixel.
void game_footprint(vec3 world) {
    vec2 px = fwidth(world.xy);
    game_px = max(px.x, px.y);
}

// `game_footprint` for a surface with a smooth unit normal `n` (the
// terrain's interpolated one). A pixel's width across the view ray is the same
// on every triangle, and dividing by `n`'s cosine to the eye adds the ground's
// tilt. `fwidth` of the position follows each triangle's own tilt, so the wet
// film's noise and relief fades read through it switched along the
// triangles' edges, which showed as straight light and dark bands on damp ground.
void game_footprint_smooth(vec3 world, vec3 n) {
    vec3 to_eye = normalize(game_surface.eye.xyz - world);
    vec3 wx = dFdx(world), wy = dFdy(world);
    float across = max(length(wx - dot(wx, to_eye) * to_eye), length(wy - dot(wy, to_eye) * to_eye));
    game_px = across / max(abs(dot(n, to_eye)), 0.1);
}

// Every weather level in order (dust, wet, snow, frost), from one exposure
// sample. `light` multiplies an albedo here; `gloss` 0 keeps a surface matte
// under the wet (alpha-tested foliage); the rest as `game_surface_wet`.
// `game_px` is set before.
vec3 game_surface_apply(vec3 colour, vec3 light, vec3 world, vec3 n, vec3 to_sun, vec3 sun,
    vec3 sky, float gloss) {
    float reach = EXPOSURE_REACH * smoothstep(REACH_UP_MIN, REACH_UP_MAX, -n.z);
    vec2 open = game_exposure(world + vec3(n.xy, 0.0) * reach);
    float exposure = open.x;
    vec3 out_c = game_surface_dust(colour, light, world, n, to_sun, sun, exposure);
    out_c = game_surface_wet(out_c, world, n, to_sun, sun, sky, exposure, open.y, gloss);
    out_c = game_surface_snow(out_c, light, world, n, sun, exposure);
    return game_surface_frost(out_c, light, world, n, exposure);
}
#endif
