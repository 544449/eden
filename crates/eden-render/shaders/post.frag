#version 450

// The quad's colour: a 4x4 white texture times the model colour, which the
// client sets to `Color4b(grey, grey, grey, grey)` -- so `grey / 255` in every
// channel (the post-process render). The blend
// state, `DST_COLOR / SRC_COLOR`, does the rest: `2 * grey/255 * dst`.

layout(push_constant) uniform Post {
    float grey;
} post;

layout(location = 0) out vec4 f_color;

void main() {
    f_color = vec4(post.grey);
}
