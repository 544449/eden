// The noise of Day and Night's sky, for its includes.
//
// Source: GWToolbox++ `Windows/GwForever/Shaders/sky.hlsli` (MIT): `hash`,
// `noise`.

#ifndef DAY_NOISE
#define DAY_NOISE

float day_hash(vec2 v) {
    vec3 p = fract(v.xyx * vec3(0.1031, 0.11369, 0.13787));
    p += dot(p, p.yzx + 19.19);
    return fract((p.x + p.y) * p.z);
}

float day_noise(vec2 p) {
    vec2 a = floor(p);
    vec2 t = fract(p);
    t = t * t * (3.0 - 2.0 * t);
    return mix(
        mix(day_hash(a), day_hash(a + vec2(1.0, 0.0)), t.x),
        mix(day_hash(a + vec2(0.0, 1.0)), day_hash(a + 1.0), t.x),
        t.y);
}

#endif
