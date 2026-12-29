// OURS, beyond the client: Day and Night's water. `water.frag` under
// `GAME_DAY` draws the client's water and calls `day_water_surface` before it
// looks up the reflection and `day_water` on the colour it has before the fog.
//
// Two more layers of ripples, the glitter of the sun or the moon, the sky and
// its clouds, a tint, foam along the shore, and rings around walking feet.
// With the strength (`control.x`) at 0 both give the client's picture.
//
// The includer has `vec2 signed_v8u8(vec2)` before it, as `water.frag` does.
// Directions toward the light are Z up; `world` and `from_eye` are the game's,
// Z down. `crate::day_water::DayWater` is the struct's twin.
//
// Source: GWToolbox++ `Windows/GwForever/Shaders/water_ps.hlsl` (MIT). Its
// second bump matrix is zero in the client's draw, and its last factor is 1
// where the water blends by its alpha, as Eden's does: neither is here.

struct DayWater {
    // How far the second layer of ripples has moved, and the third.
    vec4 drift;
    // Strength, height of the ripples, glitter, tint.
    vec4 control;
    // Toward the light; how much the ripples turn its reflection.
    vec4 light;
    // The glitter's colour; the glow of warm water at night.
    vec4 glint;
    // The light on the ripples' backs, and where on them it lies.
    vec4 incident;
    // The sky's colour; how much of it is in the water.
    vec4 sky;
    vec4 cloud_colour;
    // The offset of the clouds' pattern, its scale, the bend at the horizon.
    vec4 cloud_drift;
    // Turns and stretches the pattern: a 2x2 matrix by rows.
    vec4 cloud_frame;
    // Where a cloud begins, 1 / the range to a full one, the opacity; then how
    // much foam is drawn along the shore, 0 where another pass draws it.
    vec4 cloud_shape;
    // The last two steps: where, and their age, 0 new and 1 gone.
    vec4 steps[2];
};

#ifdef GAME_WATER_DEPTH
// The foam and the feet's rings, which `day_water` then leaves out of its
// colour: they lie on the water, however shallow (`water_depth.glsl`).
vec3 day_water_afloat = vec3(0.0);
#endif

// The water's surface at one pixel.
struct DayWaterSurface {
    // The client's ripples and the new ones; what the new ones add.
    vec2 slope;
    vec2 detail;
    // The slope that bends the reflection, in place of the client's.
    vec2 mirror_slope;
    // The rings around the feet and the water within them.
    vec2 wake;
    // 1 close to the eye, 0 from 2740 units on.
    float nearby;
};

// The ring around a foot, and the water within it.
vec2 day_water_step(vec3 world, vec4 foot) {
    vec3 delta = (world - foot.xyz) / 64.0;
    float away = length(delta.xy);
    float envelope = clamp(1.0 - foot.w, 0.0, 1.0) * clamp(foot.w * 8.0, 0.0, 1.0)
        * clamp(1.0 - abs(delta.z), 0.0, 1.0);
    float ridge = clamp(1.0 - abs(away - (foot.w + 0.125)) * 8.0, 0.0, 1.0);
    return vec2(ridge, clamp(1.0 - away, 0.0, 1.0)) * envelope;
}

// The surface at `uv` of `ripples`, the client's own layer, whose texel there
// is `own` (signed). `depth`: along the view. Takes derivatives: call it
// outside any branch that differs between pixels.
DayWaterSurface day_water_surface(DayWater w, sampler2D ripples, vec2 uv, vec2 own, vec3 world,
                                  float depth) {
    DayWaterSurface s;
    s.nearby = clamp(2.0 - depth / 1370.0, 0.0, 1.0);
    vec2 crossing =
        signed_v8u8(texture(ripples, vec2(-uv.y, uv.x) * 1.83 + w.drift.xy).rg);
    vec2 fine = signed_v8u8(texture(ripples, uv * 3.17 + w.drift.zw).rg);
    s.detail = vec2(crossing.y, -crossing.x) * 0.43 + fine * 0.24;
    s.slope = own + w.control.x * w.control.y * (s.detail + own * 0.14);
    s.wake = (day_water_step(world, w.steps[0]) + day_water_step(world, w.steps[1])) * s.nearby;
    s.mirror_slope = s.slope + vec2(0.43, -0.68) * s.wake.x * 0.26 * w.control.x;
    return s;
}

// The sky and its clouds along `ray` (Z up).
vec3 day_water_sky(DayWater w, sampler2D sheet, vec3 ray) {
    float up = max(0.02, ray.z);
    vec2 p = ray.xy * (1.83 * w.cloud_drift.z / (up + w.cloud_drift.w)) + w.cloud_drift.xy;
    vec2 tile = vec2(dot(p, w.cloud_frame.xy), dot(p, w.cloud_frame.zw)) * 0.125;
    float mass = textureLod(sheet, tile, 0.0).r;
    float cloud = smoothstep(0.0, 1.0, (mass - w.cloud_shape.x) * w.cloud_shape.y)
        * w.cloud_shape.z * smoothstep(0.02, 0.16, ray.z);
    return mix(w.sky.rgb, w.cloud_colour.rgb, cloud);
}

// The day's water over the client's.
//
// `water`: the client's colour before the fog, and its alpha after it.
// `mirror_green`: the reflection's green, tinted, before its cover. `cover`:
// that cover. `pattern`, `uv`: the client's pattern layer; `pattern_alpha` its
// texel's alpha there, `shore` the same tinted: how little of the reflection
// is seen. `sheet`: the sky's clouds, linear, repeating. `from_eye`: the pixel
// less the eye. Takes derivatives, as `day_water_surface`.
vec3 day_water(DayWater w, DayWaterSurface s, sampler2D pattern, sampler2D sheet, vec2 uv,
               vec4 water, float mirror_green, float cover, float pattern_alpha, float shore,
               vec3 from_eye) {
    vec3 c = water.rgb;
    float alpha = water.a;
    float sparkle = w.control.z * alpha;
    float along = dot(s.slope, vec2(0.69, -0.72));

    float lum = clamp(dot(c, vec3(0.25, 0.65, 0.1)), 0.0, 1.0);
    float facet = clamp(along * 1.6 + 0.06, 0.0, 1.0);
    facet *= facet;
    facet *= facet;
    float scatter = clamp(lum * 3.1, 0.0, 1.0) * (1.0 - lum) * alpha;
    vec3 added = (c * vec3(-0.38, 0.085, 0.16) + scatter * vec3(0.0, 0.15, 0.25)) * w.control.w;
    added += sparkle * facet * (0.06 + 0.6 * lum) * vec3(0.86, 0.95, 1.0);

    // The glitter: the light in the ripples, a small spot and a wide one.
    vec3 ray = normalize(from_eye * vec3(1.0, 1.0, -1.0));
    vec3 bounced = reflect(ray, normalize(vec3(s.slope * w.light.w, 1.0)));
    float aligned = clamp(dot(bounced, w.light.xyz), 0.0, 1.0);
    float glint = exp2((aligned - 1.0) * 900.0) + 0.16 * exp2((aligned - 1.0) * 70.0);
    added += w.glint.rgb * (glint * sparkle);
    float fold = clamp(1.0 - abs(along + s.detail.y + w.incident.w) * 8.0, 0.0, 1.0);
    added += w.incident.rgb
        * (sparkle * (0.06 + fold * fold * (0.18 + 0.82 * facet) + 0.24 * facet));

    // The sky, on open water only.
    vec3 smooth_bounce = reflect(ray, normalize(vec3(s.slope * 0.12, 1.0)));
    float open_water = clamp(mirror_green * 2.0, 0.0, 1.0) * (1.0 - 0.72 * shore);
    vec3 light = (day_water_sky(w, sheet, smooth_bounce) - c) * (w.sky.a * cover * open_water);

    // The shore: where the pattern's alpha changes within two texels.
    vec2 texels = 2.0 / vec2(textureSize(pattern, 0));
    float left = texture(pattern, uv - vec2(texels.x, -texels.y)).a;
    float right = texture(pattern, uv + texels).a;
    float edge = max(abs(pattern_alpha - left), abs(pattern_alpha - right));
    float shallows = clamp(edge + (1.0 - shore) * 0.38, 0.0, 1.0) * s.nearby;
    float foam = 0.24 * w.cloud_shape.w * edge
        * clamp(0.6 + dot(s.slope, vec2(0.43, 0.68)), 0.0, 1.0);
    light += shallows * 0.07 * (vec3(0.06, 0.68, 0.72) - c);
#ifdef GAME_WATER_DEPTH
    day_water_afloat =
        (s.wake.x * 0.26 + foam * s.nearby) * vec3(0.72, 0.93, 1.0) * (alpha * w.control.x);
#else
    light += (s.wake.x * 0.26 + foam * s.nearby) * vec3(0.72, 0.93, 1.0);
#endif
    light += w.glint.a * (s.wake.x + s.wake.y + facet * 0.18 * s.nearby) * vec3(0.06, 0.82, 1.0);

    return c + (added + light * alpha) * w.control.x;
}
