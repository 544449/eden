// OURS: a colour of the sky under the tint of the hour. An include without a
// pass; `eden_client::day_night::sky` has the same for the fog.

// How much green `c` has over two thirds of the way from its red to its blue,
// or over its red where that is stronger. `most`: that place.
float day_green(vec3 c, out float most) {
    most = max(c.r, mix(c.r, c.b, 2.0 / 3.0));
    return max(c.g - most, 0.0);
}

// `c`, `tint` times as bright. The tint of a blue noon over a yellow sky makes
// it green, as no sky is: green the tint adds beyond a hazy blue goes, at the
// same brightness. What the map's own colour has of it stays.
// `c` may be multiplied by how much it covers.
vec3 day_tinted(vec3 c, vec3 tint) {
    const vec3 LUMA = vec3(0.2126, 0.7152, 0.0722);
    float most;
    float own = day_green(c, most) * tint.g;
    vec3 t = c * tint;
    float over = day_green(t, most) - own;
    if (over <= 0.0) {
        return t;
    }
    vec3 less = vec3(t.r, t.g - over, t.b);
    return less * (dot(t, LUMA) / max(dot(less, LUMA), 1e-6));
}
