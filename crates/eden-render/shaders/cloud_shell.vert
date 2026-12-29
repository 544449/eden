#version 450

// The cloud shell, vertex stage: the client's second sky shell, the same
// 264-vertex mesh as the atmosphere's (`sky.vert`) drawn again for cloud
// layer 2. The client's cloud shell computes:
//
//     clip position with z == w, the far plane again
//     uv  = the vertex uv + layer 2's cloud scroll
//     fog = vertex grey * haze scale + haze offset, carried as a vertex colour
//           (so clamped to [0, 1]) beside the haze colour
//
// with its world transform scaled by `0.5 + 0.5 * min(sky[0], 0.95)`.
// The shell's base ring sits at z = 0 and the camera keeps only its z, so a
// smaller shell is a LOWER one: the two cloud layers parallax as the camera
// climbs.

layout(location = 0) in vec3 position;
layout(location = 1) in vec4 diffuse;
layout(location = 2) in vec2 uv;

layout(location = 0) out vec2 v_uv;
layout(location = 1) out float v_fog;
#ifdef GAME_DAY
// From the eye to the point (`sky_tint.glsl`).
layout(location = 2) out vec3 v_from_eye;
#endif

// The atmosphere's block, field for field, with two of its slots carrying
// this shell's own values (`SkyFrame::cloud_shell_push`).
layout(push_constant) uniform Push {
    mat4 view_proj;
    // x: the eye's game world z. y, z: the haze scale and offset. w: layer
    // 2's cloud scroll.
    vec4 sky;
    // rgb: the haze colour. w: the shell's scale.
    vec4 haze_color;
    // x: the first sky's blend weight (`cloud_shell.frag`).
    vec4 blend;
} push;

void main() {
    vec4 clip = push.view_proj
        * vec4(position * push.haze_color.w - vec3(0.0, 0.0, push.sky.x), 1.0);
    gl_Position = vec4(clip.xy, clip.w, clip.w);
    // U only, as layer 1's: the clouds turn about the sky.
    v_uv = uv + vec2(push.sky.w, 0.0);
    // A vertex colour in the client, so the factor arrives clamped.
    v_fog = clamp(diffuse.r * push.sky.y + push.sky.z, 0.0, 1.0);
#ifdef GAME_DAY
    v_from_eye = position * push.haze_color.w - vec3(0.0, 0.0, push.sky.x);
#endif
}
