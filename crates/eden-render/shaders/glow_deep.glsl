// OURS: what a draw that gives off light leaves beside its colour in Day and
// Night's glow (`crate::glow`), for `screen_light.frag` to know where it is:
// its depth times its brightness and its brightness, both added up. The alpha
// is the draw's own, for a blend that takes it.

// The depth is stored over this, so that many layers fit a half float
// (`crate::glow::DEEP`).
const float GLOW_DEEP = 256.0;

#ifdef GAME_GLOW
vec4 glow_deep(vec4 colour) {
    // No brighter than the colour's own target takes it.
    vec3 light = clamp(colour.rgb, 0.0, 1.0);
    float bright = light.r + light.g + light.b;
    return vec4(bright / (gl_FragCoord.w * GLOW_DEEP), bright, 0.0, colour.a);
}
#endif
