#version 450
#extension GL_GOOGLE_include_directive : require

// OURS (sheen and puddles on dx9s
// props): the weather's surfaces and the light of fires for a TRANSLATED
// pass, as a library. The
// DX9S translator writes its own SPIR-V (`eden_render::dx9s::emit`), so it
// cannot include `surface.glsl`; instead it links this module's globals and
// functions into each module it emits (`emit.rs` `link_surface`), stores the
// pass's colour and the vertex stage's inputs into the `game_in_*` globals,
// calls `game_dx9s_footprint` and `game_dx9s_fires` before the pass's first
// discard and `game_dx9s_surface` before the fog. So a translated prop runs the
// same code as the terrain and the other props: the wet film's sheen, the
// puddles and their ripples, the snow, the frost and the dust, and the fires.
//
// `main` is never linked: it is here so glslang keeps the functions (it drops
// uncalled ones) and so this file validates as a stage of its own.

// `dx9s.vert`'s set 1 (`draw::SURFACE_BINDING`, `draw::POINT_LIGHT_BINDING`).
#define GAME_SURFACE_SET 1
#define GAME_SURFACE_BINDING 11
#define GAME_POINT_LIGHT_SET 1
#define GAME_POINT_LIGHT_BINDING 17
// The contact mask (`shadow_sample.glsl` `game_contact_map`).
layout(set = 1, binding = 4) uniform sampler2D game_left_map;
#define GAME_POINT_LEFT_MAP game_left_map
// A translated pipeline sets no GAME_SURFACE: the blocks alone say what is on.
#define GAME_FIRES_LIT true
// Linked into programs that have a `gl_FragCoord` of their own.
#define HAZE_FAR_ONLY
#include "haze_colour.glsl"
#include "surface.glsl"
#include "point_light.glsl"
#include "dx9s_pass_bits.glsl"

// `dx9s.vert`'s light rig and camera (set 0, bindings 0 and 2), their
// leading fields (read here, so the vertex stage hands over
// two inputs, not five, and stays within 64 output components).
layout(set = 0, binding = 0) uniform LightRig {
    vec4 key_dir_intensity;
    vec4 key_colour;
    vec4 fill_dir_intensity;
    vec4 fill_colour;
    vec4 ambient_colour;
    layout(offset = 432) vec4 constant_sun;
    vec4 painted_light;
} rig;
layout(set = 0, binding = 2) uniform Camera {
    mat4 view_proj;
    vec4 fog_params;
    vec4 fog_colour;
} camera;

// The pass's colour before the fog.
vec3 game_in_colour;
// The same without the light of fires, and as the map's own light shows it.
vec3 game_in_without;
vec3 game_in_by_day;
// `dx9s.vert`'s `v_surface_world`: xyz the world position, w the pass's bits.
vec4 game_in_world;
// `v_surface_normal`: xyz the world normal.
vec4 game_in_normal;
// rgb the sun's shadow and tint here (`dx9s_light.frag` `game_sun_here`).
vec4 game_in_sun;
// The colour inputs `v0` and `v1`, 0 where the program does not read one.
vec4 game_in_light_0;
vec4 game_in_light_1;
// 0 keeps the surface matte under the wet (an alpha-tested pass, as
// `mesh.frag`'s cards), 1 glossy.
float game_in_gloss;

// What `v0` (or a painted pass's light) and `v1` take more: with the fires,
// for `game_in_without` and for `game_in_by_day`.
vec4 game_fires_0;
vec4 game_fires_1;
vec4 game_without_0;
vec4 game_without_1;
vec4 game_by_day_0;
vec4 game_by_day_1;
// The fires' light here.
vec3 game_fires;
// It is night, so it joins by `game_point_light_join` and `game_in_without`
// and `game_in_by_day` are needed.
bool game_fires_join;

int game_pass_bits() {
    return int(game_in_world.w + 0.5);
}

// The unit normal, `none` on a mesh without one.
vec3 game_dx9s_normal(vec3 none) {
    vec3 n = game_in_normal.xyz;
    return dot(n, n) > 0.0 ? normalize(n) : none;
}

// The pixel's footprint, for `game_dx9s_surface`, and the start values of
// `surface.glsl`'s globals: glslang sets those in `main`, which is not linked.
void game_dx9s_footprint() {
    game_px = 0.0;
    game_low = 0.0;
    game_albedo_slope = vec2(0.0);
    game_rough = 0.0;
    if (game_surface_live()) {
        game_footprint(game_in_world.xyz);
    }
}

// The sun as its shadow leaves it here. With the change in `game_in_sun`, the
// constants' sun times it is the sun now.
vec3 game_dx9s_sun(int bits) {
    return (bits & GAME_PASS_SUN_FOLLOWS) != 0 ? rig.constant_sun.rgb * game_in_sun.rgb
        : rig.key_colour.rgb * rig.key_dir_intensity.w * game_in_sun.rgb;
}

// The light of fires, where the client puts its lamps: in the light the pixel
// program is about to take. A pass that takes none stays as it is.
void game_dx9s_fires() {
    game_fires_0 = vec4(0.0);
    game_fires_1 = vec4(0.0);
    game_without_0 = vec4(0.0);
    game_without_1 = vec4(0.0);
    game_by_day_0 = vec4(0.0);
    game_by_day_1 = vec4(0.0);
    game_fires = vec3(0.0);
    game_fires_join = false;
    int bits = game_pass_bits();
    bool painted = (bits & GAME_PASS_PAINTED) != 0;
    if (!painted && (bits & (GAME_PASS_LIGHT_0 | GAME_PASS_LIGHT_1)) == 0) {
        return;
    }
    vec3 n = game_dx9s_normal(vec3(0.0));
    // What is painted is leaves: lit from both sides, as the grass.
    vec3 p = game_point_light(game_in_world.xyz, n, painted);
    if (dot(p, vec3(1.0)) <= 0.0) {
        return;
    }
    game_fires = p;
    game_fires_join = game_point_light_joins(p);
    // They fill the sun's shadow.
    float facing = max(dot(n, rig.key_dir_intensity.xyz), 0.0);
    vec3 shadowed = vec3(0.0);
    if ((bits & GAME_PASS_SUN) != 0) {
        vec3 open = rig.key_colour.rgb * rig.key_dir_intensity.w;
        shadowed = max(open - game_dx9s_sun(bits), 0.0) * facing;
    }
    vec3 filled = shadowed * game_point_light_share(p);
    // The light the pass takes without them.
    float scale = (bits & GAME_PASS_HALVED) != 0 ? 0.5 : 1.0;
    vec3 own = vec3(0.0);
    if (painted) {
        own = rig.painted_light.w > 0.5 ? rig.painted_light.rgb : vec3(1.0);
    } else {
        own = game_in_light_1.rgb;
        if ((bits & GAME_PASS_LIGHT_0) != 0) {
            own += game_in_light_0.rgb;
        } else if ((bits & GAME_PASS_READS_SUN) != 0) {
            own += game_dx9s_sun(bits) * facing * scale;
        }
    }
    own /= scale;
    vec4 fires = vec4(p + filled, 0.0) * scale;
    vec4 without = vec4(filled, 0.0) * scale;
    vec4 by_day = vec4(game_point_light_day(own + shadowed) - own, 0.0) * scale;
    if ((bits & GAME_PASS_LIGHT_1) != 0) {
        game_fires_1 = fires;
        game_without_1 = without;
        game_by_day_1 = by_day;
    } else {
        game_fires_0 = fires;
        game_without_0 = without;
        game_by_day_0 = by_day;
    }
}

vec3 game_dx9s_surface() {
    int bits = game_pass_bits();
    vec3 colour = game_in_colour;
    if (game_fires_join) {
        // At night, as `mesh_bindless.frag`.
        colour = game_point_light_join(colour, game_in_without, game_in_by_day, game_fires,
            (bits & GAME_PASS_LAYERED) == 0);
    }
    if ((bits & GAME_PASS_WEATHER) == 0 || !game_surface_live()) {
        return colour;
    }
    vec3 n = game_dx9s_normal(vec3(0.0, 0.0, -1.0));
    // The rig holds the TO-light vector; the sun as its shadow leaves it,
    // and the light an albedo takes here.
    vec3 key = rig.key_dir_intensity.xyz;
    vec3 to_sun = dot(key, key) > 0.0 ? normalize(key) : vec3(0.0, 0.0, -1.0);
    vec3 sun = game_dx9s_sun(bits);
    vec3 light = clamp(rig.ambient_colour.rgb + sun * max(dot(n, key), 0.0) + game_fires, 0.0, 1.0);
    return game_surface_apply(colour, light, game_in_world.xyz, n, to_sun, sun,
        haze_far(camera.fog_colour), game_in_gloss);
}

layout(location = 0) in vec4 v_colour;
layout(location = 8) in vec4 v_light_0;
layout(location = 9) in vec4 v_light_1;
layout(location = 12) in vec4 v_sun;
layout(location = 16) in vec4 v_surface_world;
layout(location = 17) in vec4 v_surface_normal;
layout(location = 0) out vec4 out_colour;

void main() {
    game_in_colour = v_colour.rgb;
    game_in_without = v_colour.rgb;
    game_in_by_day = v_colour.rgb;
    game_in_world = v_surface_world;
    game_in_normal = v_surface_normal;
    game_in_sun = v_sun;
    game_in_light_0 = v_light_0;
    game_in_light_1 = v_light_1;
    game_in_gloss = 1.0;
    game_dx9s_footprint();
    game_dx9s_fires();
    out_colour = vec4(game_dx9s_surface(), v_colour.a);
}
