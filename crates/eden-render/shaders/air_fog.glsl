// OURS (the client has no weather): the air's fog
// integral, shared by `fog.frag` (the apply, per pixel) and the world's vertex
// stages (each draw fogged at its own point, the game's per-vertex `v_fog` shape).
// The terms are `fog.frag`'s
// block's (`eden_render::fog::FogUniform`): `air` x the extinction at the
// base (1/unit), y 1/falloff, z the base z, w the noise amount; `colour` rgb
// the fog's colour, w how much of the key light reaches it; `sun_dir` xyz
// toward the sun, w the drift's clock; `wind` xy the noise's drift, z 1 / its
// scale.

// The mesh draw's "fogs itself" bit, in `pal.y`
// (`mesh::AIR_DRAW_BIT`): a draw recorded after the air fog's apply.
const uint AIR_DRAW_BIT = 0x80000000u;

// The in-scatter of a vertex's `(T, glow)` (`air_vertex`): `fog.frag`'s `lit`,
// `colour.rgb (0.7 + 0.3 colour.w) + sun.rgb glow`.
vec3 air_light(vec4 colour, vec4 sun, float glow) {
    return colour.rgb * (0.7 + 0.3 * colour.w) + sun.rgb * glow;
}

// A hash in [0, 1) of a 3-D lattice point.
float air_hash13(vec3 p) {
    p = fract(p * 0.1031);
    p += dot(p, p.zyx + 31.32);
    return fract((p.x + p.y) * p.z);
}

// Value noise in [0, 1), quintic-faded (C2: no creases along the lattice).
float air_value3(vec3 p) {
    vec3 i = floor(p);
    vec3 f = fract(p);
    vec3 u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    float a = mix(air_hash13(i), air_hash13(i + vec3(1, 0, 0)), u.x);
    float b = mix(air_hash13(i + vec3(0, 1, 0)), air_hash13(i + vec3(1, 1, 0)), u.x);
    float c = mix(air_hash13(i + vec3(0, 0, 1)), air_hash13(i + vec3(1, 0, 1)), u.x);
    float d = mix(air_hash13(i + vec3(0, 1, 1)), air_hash13(i + vec3(1, 1, 1)), u.x);
    return mix(mix(a, b, u.y), mix(c, d, u.y), u.z);
}

// Two octaves, the second on a rotated lattice, so neither's axes show.
float air_billow(vec3 p) {
    const mat3 turn = mat3(0.00, 0.80, 0.60, -0.80, 0.36, -0.48, -0.60, -0.48, 0.64);
    return 0.65 * air_value3(p) + 0.35 * air_value3(turn * p * 2.03);
}

// The optical depth over the base's extinction of a ray `len` long rising
// from `h0` to `h0 + dh` above the base (`k` 1 / the falloff), the density
// `exp(-k h)` above the base and HELD at the base's below it, so a ray into
// ground lower than the base sees a uniform layer, not one that grows by
// `exp(k · depth)` (the Kamadan white-out, where the
// orbit's focus, and so the base, floated ~4000 units over the ground). A
// ray wholly above the base takes the closed form as before; one crossing
// the base is split where it crosses.
float air_held_layer(float ha, float dh, float len, float k) {
    float x = dh * k;
    return len * exp(-ha * k) * (abs(x) > 1e-3 ? (1.0 - exp(-x)) / x : 1.0 - 0.5 * x);
}

float air_optical_depth(float h0, float dh, float len, float k) {
    float h1 = h0 + dh;
    if (h0 >= 0.0 && h1 >= 0.0) {
        float x = dh * k;
        return exp(-h0 * k) * len * (abs(x) > 1e-3 ? (1.0 - exp(-x)) / x : 1.0 - 0.5 * x);
    }
    if (h0 < 0.0 && h1 < 0.0) {
        return len;
    }
    // The fraction of the ray before it crosses the base.
    float f = h0 / (h0 - h1);
    return h0 >= 0.0 ? air_held_layer(h0, -h0, len * f, k) + len * (1.0 - f)
                     : len * f + air_held_layer(0.0, h1, len * (1.0 - f), k);
}

// The fog's opacity over `len` units of the ray `dir` from `eye`.
float air_opacity(vec3 eye, vec3 dir, float len, vec4 air, vec4 wind, float clock) {
    // The game's up is -Z: a height above the base is `base - z`.
    float h0 = air.z - eye.z;
    float dh = -dir.z * len;
    float k = air.y;
    // Optical depth: the base's extinction times the integral of the
    // density's shape along the ray, analytic (`air_optical_depth`: exp(-h /
    // falloff) above the base, held at the base's below it).
    float tau = air.x * air_optical_depth(h0, dh, len, k);
    // The wind-scrolled noise at one point of the ray: halfway into its
    // first 1500 units (the near fog, where variation reads).
    vec3 drift = vec3(wind.xy * clock, 0.0);
    float n = air_billow((eye + dir * (0.5 * min(len, 1500.0)) - drift) * wind.z);
    tau *= mix(1.0, 0.25 + 1.5 * n, air.w);
    return 1.0 - exp(-max(tau, 0.0));
}

// The fog's forward glow toward the sun along `dir`: the in-scatter is
// `colour.rgb * (0.7 + 0.3 colour.w) + sun * air_glow(..)`.
float air_glow(vec3 dir, vec4 colour, vec3 to_sun) {
    float toward = max(dot(dir, to_sun), 0.0);
    return colour.w * 0.35 * pow(toward, 8.0);
}

// The froxel volume's light lobe (`fog_inject.comp`, `fog::volume`'s
// constants): the Henyey-Greenstein g, the share scattered evenly, the
// normalised phase's cap, and the view-to-sun cosine band the lobe fades in
// over.
const float AIR_PHASE_G = 0.4;
const float AIR_PHASE_ISOTROPIC = 0.5;
const float AIR_PHASE_MAX = 2.5;
const vec2 AIR_SHAFTS = vec2(0.0, 0.6);
// The volume shadows its key light along the ray (down to its floor, 0.45);
// a vertex cannot, so it takes a mostly-lit share (`untuned`, OURS).
const float AIR_SHADE = 0.8;

// With the froxel volume on, the glow is the volume's light along `dir`:
// `colour.rgb level ((1 - s) + s shade phase hue)`. With the block's `sun`
// set to `colour.rgb level hue` (`FogUniform::air_terms_volume`),
// `air_light` gives `colour.rgb level + sun s (shade phase - 1)`, the same
// light but for `s (hue - 1)` (the hue is within a fifth of 1). `share` the
// volume's key light share (`s` at the band's top), `norm` the phase's
// normaliser.
float air_volume_glow(vec3 dir, vec3 to_sun, float share, float norm) {
    float c = dot(dir, to_sun);
    float g = AIR_PHASE_G;
    float hg = (1.0 - g * g) / pow(max(1.0 + g * g - 2.0 * g * c, 1e-4), 1.5);
    float phase = min(mix(hg, 1.0, AIR_PHASE_ISOTROPIC) * norm, AIR_PHASE_MAX);
    float s = share * smoothstep(AIR_SHAFTS.x, AIR_SHAFTS.y, c);
    return s * (AIR_SHADE * phase - 1.0);
}

// The air's fog between `eye` and the world point `wp`,
// for a vertex: x the transmittance `T` (1 clear), y the glow
// (`air_glow`). `eye.w` below 0.5 is off: `(1, 0)`, no fog; from 2 the
// froxel volume is on, `eye.w - 2` its key light share and `wind.w` its
// phase normaliser, and the glow is the volume's (`air_volume_glow`). The
// fragment takes `rgb * T + in_scatter * (1 - T)` on a hazed row, and the
// row's identity colour for the in-scatter on the others.
vec2 air_vertex(vec3 wp, vec4 eye, vec4 air, vec4 colour, vec4 sun_dir, vec4 wind) {
    if (eye.w < 0.5) {
        return vec2(1.0, 0.0);
    }
    vec3 rel = wp - eye.xyz;
    float len = length(rel);
    vec3 dir = len > 1e-4 ? rel / len : vec3(0.0, 0.0, 1.0);
    float a = air_opacity(eye.xyz, dir, len, air, wind, sun_dir.w);
    float glow = eye.w >= 1.5 ? air_volume_glow(dir, sun_dir.xyz, eye.w - 2.0, wind.w)
                              : air_glow(dir, colour, sun_dir.xyz);
    return vec2(1.0 - a, glow);
}

// The froxel volume where a draw after the apply reads it, as
// `fog_apply.frag` reads it for the solid world behind: the light scattered
// toward the eye (rgb) and the transmittance (a) up to `depth`, the clip `w`,
// at the pixel `frag` (`gl_FragCoord.xy`). `at` (`fog::volume::AirVolume`): xy
// 1 / the picture's size (x 0: no volume, not to be called), z and w the slice
// axis over the depth's logarithm; the sampler's edge clamp ends it. A hazed
// row takes `rgb * a + volume.rgb`, any other keeps `air_vertex`'s rule with
// this `a`. The translated draws' copy: `dx9s/emit.rs` `air_volume`.
vec4 air_volume_at(sampler3D volume, vec2 frag, float depth, vec4 at) {
    return textureLod(volume, vec3(frag * at.xy, log(depth) * at.z + at.w), 0.0);
}
