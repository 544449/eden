// OURS, beyond the client: how Day and Night changes the client's own sky,
// for the `GAME_DAY` builds of its programs. An include without a pass.
//
// Each colour is multiplied by how much brighter a sky of this hour is than
// one of the map's own time, in three bands from the horizon to the zenith.
// `crate::sky::tint::TintUniform` is the block's twin.
//
// Source: GWToolbox++ `Windows/GwForever/Shaders/finish_ps.hlsl` (MIT), but
// for the green it leaves (`day_tinted.glsl`).

#include "day_tinted.glsl"

layout(set = 1, binding = 0) uniform Tint {
    vec4 horizon;
    vec4 middle;
    vec4 zenith;
    // How much of the map's clouds shows: the atmosphere's layer, the first
    // and the second sky's shell. w: how far the weather has closed the sky.
    vec4 keep;
} day;

// `from_eye`: from the eye to the pixel's point, any length, z down.
vec3 day_tint(vec3 from_eye) {
    float h = clamp(-normalize(from_eye).z, 0.0, 1.0);
    vec3 low = mix(day.horizon.rgb, day.middle.rgb, smoothstep(0.0, 0.35, h));
    return mix(low, day.zenith.rgb, smoothstep(0.35, 0.8, h));
}

// The haze where the sky is tinted by `tint`. Its colour is the ground fog's
// end, which has the horizon's tint: further up it takes that of its place,
// under the weather's clouds none of it.
vec3 day_haze(vec3 haze, vec3 tint) {
    return day_tinted(haze,
        mix(tint / max(day.horizon.rgb, vec3(0.001)), vec3(1.0), day.keep.w));
}
