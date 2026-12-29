// OURS: the texel of a scene depth under this pixel. `depth` is the frame's
// own copy, or the camera prepass, whose image has a fixed side
// (`shadow::contact::CONTACT_SIDE`): a smaller frame is drawn into its corner
// pixel for pixel, a larger one is squeezed to that side. `per_pixel` is 1
// over the frame's extent.
ivec2 prepass_texel(sampler2D depth, vec2 per_pixel) {
    return ivec2(gl_FragCoord.xy * min(vec2(textureSize(depth, 0)) * per_pixel, vec2(1.0)));
}
