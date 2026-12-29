#version 450
#extension GL_GOOGLE_include_directive : require

// OURS: the sun's shadow and the screen AO on a TRANSLATED pass, at each pixel,
// as `mesh_bindless.frag` takes them. A library, as `dx9s_surface.frag`:
// `emit.rs` `link_light` links it into every module that reads the light, and
// calls `game_dx9s_light` before the program.
//
// The client's lighting stays at the vertex (`dx9s.vert`), and here it arrives
// OPEN: no shadow, no AO. A pixel only takes away what the two keep off it, so
// where the sun shines and nothing occludes, the light is the vertex stage's to
// the last bit. Looked up at the vertices, the shadow of a rim over the corners
// of a large face darkened all of the face.
//
// `main` is never linked (see `dx9s_surface.frag`).

#define GAME_SHADOW_SET 1
#define GAME_SHADOW_PARAMS_BINDING 2
#define GAME_SHADOW_MAP_BINDING 3
#define GAME_SHADOW_TRANS_BINDING 6
#include "shadow_sample.glsl"
#include "dx9s_pass_bits.glsl"

// `dx9s.vert`'s light rig, the fields read here.
layout(set = 0, binding = 0) uniform LightRig {
    vec4 key_dir_intensity;
    vec4 key_colour;
    vec4 fill_dir_intensity;
    vec4 fill_colour;
    vec4 ambient_colour;
    vec4 omni_count;
    layout(offset = 416) vec4 zone_ambient;
    vec4 constant_sun;
} rig;

// `dx9s.vert`'s `v_surface_world` and `v_surface_normal`.
vec4 game_in_world;
vec4 game_in_normal;
// `v_sun`: rgb what the light output's clamp cut off.
vec4 game_in_over;
// `v_light`: w how much of the sun oD0 holds.
vec4 game_in_facing;
// `v_lit`: how the pass is lit (`GAME_LIT_*`).
uint game_in_lit;
// The colour inputs `v0` and `v1`, 0 where the program does not read one; and
// as the shadow and the AO leave them.
vec4 game_in_light_0;
vec4 game_in_light_1;
// The sun's shadow and tint here, for what lights with the sun by itself: the
// program's own sun constant, and the weather. `GAME_LIT_SUN_FOLLOWS`: times
// the sun's change since the constants were filled.
vec4 game_sun_here;

bool game_lit(uint bit) {
    return (game_in_lit & bit) != 0u;
}

// `open` without `taken`: `over` is what its clamp cut off.
vec3 game_less(vec3 open, vec3 over, vec3 taken) {
    return max(min(open, open + over - taken), vec3(0.0));
}

void game_dx9s_light() {
    // A light with no normal is measured on an upward face: game world up is `-Z`.
    vec3 n = game_in_normal.xyz;
    n = game_lit(GAME_LIT_NO_NORMAL) || dot(n, n) <= 0.0 ? vec3(0.0, 0.0, -1.0) : normalize(n);
    bool holds = game_lit(GAME_LIT_HOLDS_0) || game_lit(GAME_LIT_HOLDS_1);
    // A program with no sun of its own takes the shadow on its ambient.
    bool sunless = holds && game_lit(GAME_LIT_SUNLESS) && rig.omni_count.w > 0.0
        && dot(n, rig.key_dir_intensity.xyz) > 0.0;
    float facing = game_lit(GAME_LIT_HOLDS_0) ? game_in_facing.w : 0.0;
    bool looks = game_lit(GAME_LIT_SEES_SUN) || sunless || facing != 0.0;
    bool contact_on = looks && game_lit(GAME_LIT_MASKS) && game_shadow.contact.x >= 0.5;
    bool ao_on = holds && game_lit(GAME_LIT_AO);
    vec2 masks = contact_on || ao_on
        ? game_screen_masks_at(game_screen_clip(game_in_world.xyz), contact_on, ao_on)
        : vec2(1.0);
    vec3 sun = vec3(1.0);
    vec3 kept = vec3(1.0);
    if (looks) {
        vec3 tint;
        float shadow = game_sun_light(game_in_world.xyz, masks.x, tint);
        sun = shadow * tint;
        if (sunless) {
            kept = game_sunless_shadow(shadow, tint, n, rig.ambient_colour.rgb,
                rig.key_dir_intensity, rig.key_colour.rgb, rig.omni_count.w);
        }
    }
    vec3 key = rig.key_colour.rgb * rig.key_dir_intensity.w;
    game_sun_here = vec4(sun, 1.0);
    if (game_lit(GAME_LIT_SUN_FOLLOWS)) {
        // OURS: the sun as it is now over the one the pixel program's constant
        // was filled with (`light.rs` `LightRig::constant_sun`).
        game_sun_here.rgb *= mix(vec3(1.0), key / max(rig.constant_sun.rgb, vec3(1e-6)),
            greaterThan(rig.constant_sun.rgb, vec3(1e-6)));
    }
    if (game_lit(GAME_LIT_NO_NORMAL)) {
        // All of its light is the client's 1.0.
        game_in_light_0.rgb *= game_lit(GAME_LIT_HOLDS_0) ? kept : vec3(1.0);
        game_in_light_1.rgb *= game_lit(GAME_LIT_HOLDS_1) ? kept : vec3(1.0);
        return;
    }
    // What the shadow and the AO keep off the ambient and off the sun.
    vec3 ambient = (game_lit(GAME_LIT_ZONE) ? rig.zone_ambient.rgb : rig.ambient_colour.rgb)
        * (game_lit(GAME_LIT_HALVED) ? 0.5 : 1.0) * (1.0 - kept * masks.y);
    vec3 direct = key * facing;
    vec3 shaded = direct * (1.0 - sun);
    if (!game_lit(GAME_LIT_DUAL)) {
        if (game_lit(GAME_LIT_HOLDS_0)) {
            game_in_light_0.rgb = game_less(game_in_light_0.rgb, game_in_over.rgb, ambient + shaded);
        }
        return;
    }
    // Dual: the sun alone is in oD0, the ambient in oD1.
    if (game_lit(GAME_LIT_HOLDS_0)) {
        game_in_light_0.rgb = game_less(game_in_light_0.rgb,
            max(direct - game_in_light_0.rgb, vec3(0.0)), shaded);
    }
    if (game_lit(GAME_LIT_HOLDS_1)) {
        game_in_light_1.rgb = game_less(game_in_light_1.rgb, game_in_over.rgb, ambient);
    }
}

layout(location = 8) in vec4 v_light_0;
layout(location = 9) in vec4 v_light_1;
layout(location = 12) in vec4 v_sun;
layout(location = 14) flat in uint v_lit;
layout(location = 15) in vec4 v_light;
layout(location = 16) in vec4 v_surface_world;
layout(location = 17) in vec4 v_surface_normal;
layout(location = 0) out vec4 out_colour;

void main() {
    game_in_world = v_surface_world;
    game_in_normal = v_surface_normal;
    game_in_over = v_sun;
    game_in_facing = v_light;
    game_in_lit = v_lit;
    game_in_light_0 = v_light_0;
    game_in_light_1 = v_light_1;
    game_dx9s_light();
    out_colour = game_in_light_0 + game_in_light_1 + game_sun_here;
}
