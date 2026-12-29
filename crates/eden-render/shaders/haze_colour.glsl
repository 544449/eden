// What the map's distance fog fades a surface to. `haze` is the fog's colour;
// its `w`, unless 0, holds the sky's horizon (`eden_render::light::horizon_word`),
// which the colour goes over to as the distance fog thickens.

// The colour where the fog is full: the horizon, else the fog's one colour.
vec3 haze_far(vec4 haze) {
    if (haze.w <= 0.0) {
        return haze.rgb;
    }
    float code = haze.w - 1.0;
    float blue = floor(code / 65536.0);
    float rest = code - blue * 65536.0;
    float green = floor(rest / 256.0);
    return vec3(rest - green * 256.0, green, blue) / 255.0;
}

#ifndef HAZE_FAR_ONLY
// The colour at this pixel. The height haze has no part in the going over.
vec3 haze_here(vec4 haze, vec4 fog_params) {
    if (haze.w <= 0.0) {
        return haze.rgb;
    }
    float clear = clamp(fog_params.x / gl_FragCoord.w + fog_params.y, 0.0, 1.0);
    return mix(haze_far(haze), haze.rgb, clear);
}
#endif
