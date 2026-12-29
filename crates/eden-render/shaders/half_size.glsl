// OURS: what a full-size pixel takes of a half-size picture that holds a value
// and the view depth of the surface it is of (`xy`; depth 0: of none). Texel k
// of the picture is the full-size texel 2k, which may show the surface beside
// the pixel's: only texels of the pixel's OWN depth may count, or a line of the
// other surface's value runs along every edge.

// How far apart two depths of one surface may be, against the pixel's.
const float HALF_SIZE_SAME = 0.02;

bool half_size_fits(vec2 tap, float deep) {
    return tap.y > 0.0 && abs(tap.y - deep) <= HALF_SIZE_SAME * deep;
}

// Where no texel fits: the value of the closest in depth of the nine around
// `base`, up to `last`; 1 where they show nothing.
float half_size_closest(sampler2D picture, ivec2 base, ivec2 last, float deep) {
    vec2 closest = vec2(1.0, 1e30);
    for (int k = 0; k < 9; ++k) {
        ivec2 at = clamp(base + ivec2(k % 3, k / 3) - 1, ivec2(0), last);
        vec2 tap = texelFetch(picture, at, 0).xy;
        float apart = abs(tap.y - deep);
        if (tap.y > 0.0 && apart < closest.y) {
            closest = vec2(tap.x, apart);
        }
    }
    return closest.x;
}
