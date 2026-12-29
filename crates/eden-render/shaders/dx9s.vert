#version 450
#extension GL_GOOGLE_include_directive : require

// THE DX9S TRANSLATOR'S VERTEX STAGE: what the client's GENERATED vertex
// shader writes for a material pass whose pixel program the translator runs.
// The fragment stage is the translated
// module (`eden_render::dx9s::translate`); it reads `t#` at locations 0..7 and
// `v0`/`v1` at 8/9, and this file writes exactly those.
//
// Each arm follows the client's generated program, lighting before texcoords,
// and names the part of it
// it stands for. Float precision: GPU arithmetic (`vs_1_1`).
//
// THE KEY VOCABULARY IS CLOSED. `eden_render::dx9s::vertex::stage_keys`
// refuses every key outside the arms below BEFORE upload (hard refusal, no
// zero fill), so the `default:` arms are unreachable; they write NaN so a
// key that slipped past the guard is loud on screen rather than plausible.
//
// Inputs, push constants, the palette and the camera block are `mesh.vert`'s,
// declared identically so one pipeline layout serves both; locations 7/8
// (the tangent frame) are bound by the mesh pipeline and read only here.

layout(location = 0) in vec3 position;
layout(location = 1) in vec3 normal;
layout(location = 2) in vec2 texcoord0;
layout(location = 3) in uint group;
layout(location = 4) in vec2 texcoord1;
layout(location = 5) in vec2 texcoord2;
layout(location = 6) in vec2 texcoord3;
// The authored tangent frame (`MeshDesc::tangent_offset` / `bitangent_offset`).
// Aliased onto the position when the mesh has none, and then never read:
// `vertex::stage_keys` refuses a tangent-space key without CONFIG_HAS_FRAME.
layout(location = 7) in vec3 tangent;
layout(location = 8) in vec3 bitangent;

// `t0..t7`: `eden_render::dx9s::TEXCOORD_LOCATION + #`. Eight variables, not
// one array: the translated module declares one `vec4` per location, and an
// array is a different interface type.
layout(location = 0) out vec4 t0_out;
layout(location = 1) out vec4 t1_out;
layout(location = 2) out vec4 t2_out;
layout(location = 3) out vec4 t3_out;
layout(location = 4) out vec4 t4_out;
layout(location = 5) out vec4 t5_out;
layout(location = 6) out vec4 t6_out;
layout(location = 7) out vec4 t7_out;
// `v0`, `v1`: `eden_render::dx9s::COLOUR_LOCATION + #`.
layout(location = 8) out vec4 v0_out;
layout(location = 9) out vec4 v1_out;
// The game's fog factor, as `mesh.vert` computes it (1 = clear), for the epilogue.
layout(location = 10) out float v_fog;
// How much of the prop's baked lightmap (its plate layer) applies here
// (`game_stage_plate_weight`: 1 baked, 0 off and dynamic), for a
// translated sampler on that layer (`eden_render::dx9s::PLATE_LOCATION`).
layout(location = 11) out float v_plate;
// OURS: what the fragment stage takes the sun's shadow and the screen AO off
// the light with, at each pixel (`dx9s_light.frag`). `v0` and `v1` hold the light
// with neither. `v_sun` rgb: what the clamp cut off the output the ambient is in
// (w: the air's fog, below). `v_lit`: how the pass is lit (`GAME_LIT_*`).
// `v_light` w: the sun's `N.L` in oD0 (the mod2x half in it), 0 without a sun;
// rgb: the light a painted pass's colour is scaled by (CONFIG_PAINTED).
layout(location = 12) out vec4 v_sun;
layout(location = 14) flat out uint v_lit;
layout(location = 15) out vec4 v_light;
// OURS: what the translated fragment stage hands the
// weather's surfaces (`dx9s_surface.frag` `game_dx9s_surface`;
// `eden_render::dx9s::Options::surface`). `v_surface_world`: xyz the world
// position, w the pass's bits (`dx9s_pass_bits.glsl`; no weather on an
// additive, modulate or unhazed pass). `v_surface_normal`: xyz the world
// normal. The rig and the haze the fragment stage reads itself (60 output
// components, within the 64 every device takes).
layout(location = 16) out vec4 v_surface_world;
layout(location = 17) out vec4 v_surface_normal;

// `mesh.vert`'s light rig, field for field (`light.rs` `LightRig`).
layout(set = 0, binding = 0) uniform LightRig {
    vec4 key_dir_intensity;
    vec4 key_colour;
    vec4 fill_dir_intensity;
    vec4 fill_colour;
    vec4 ambient_colour;
    vec4 omni_count;
    vec4 omni_pos_far[8];
    vec4 omni_colour_ref[8];
    // APPENDED at 352 (`light.rs` `LightRig::zone_key_dir`): the pregame
    // character's own light zone, read only under flag bit 256.
    vec4 zone_key_dir;
    vec4 zone_key_colour;
    vec4 zone_fill_dir;
    vec4 zone_fill_colour;
    vec4 zone_ambient;
    // APPENDED at 432: the sun the pass constants hold (`w` 1: set).
    vec4 constant_sun;
    // APPENDED at 448: the share of its colour a painted pass keeps (`w` 1: set).
    vec4 painted_light;
} rig;

// `mesh.vert`'s camera block, field for field.
layout(set = 0, binding = 2) uniform Camera {
    mat4 view_proj;
    vec4 fog_params;
    vec4 fog_colour;
    vec4 view_rows[3];
    // `grTime` (`dx9s::draw` `CameraBlock::time`), declared for the offsets
    // below.
    vec4 time;
    // OURS: the air's fog (`fog.frag`'s block, `mesh.rs`
    // `CameraUniform::air_eye` on): `air_eye` xyz the eye, w 1 while on;
    // `air_vertex` (`air_fog.glsl`) takes the rest. All zero: off.
    vec4 air_eye;
    vec4 air_terms;
    vec4 air_colour;
    vec4 air_sun_dir;
    vec4 air_sun;
    vec4 air_wind;
    // `mesh_bindless.frag`'s `air_volume`: `x` 0 without the froxel volume.
    vec4 air_volume;
} camera;

#include "air_fog.glsl"

layout(std430, set = 1, binding = 0) readonly buffer PartPalette {
    vec4 rows[];
} palette;

// The frame's animated grTexTrans blocks (`Dx9sDraw::tex_trans`, 16 rows a
// draw): a draw with `pc.pal.z > 0` reads block `pal.z - 1` instead of its
// pass's load-time rows (the per-frame texture transform).
layout(std430, set = 1, binding = 5) readonly buffer FrameTexTrans {
    vec4 rows[];
} frame_tex_trans;

// The sun shadow's block (OURS: not the client's), at `mesh.frag`'s bindings
// beside the palette. The fragment stage looks the shadow up
// (`dx9s_light.frag`); here only what is on is read.
#define GAME_SHADOW_SET 1
#define GAME_SHADOW_PARAMS_BINDING 2
#define GAME_SHADOW_MAP_BINDING 3
#define GAME_SHADOW_TRANS_BINDING 6
#include "shadow_sample.glsl"
// The weather's surfaces (`surface.glsl`'s block), set 1
// bindings 11 (the block) to 16 (`draw::SURFACE_BINDING`).
#define GAME_SURFACE_SET 1
#define GAME_SURFACE_BINDING 11
#define GAME_SURFACE_VERTEX
#include "surface.glsl"
#include "dx9s_pass_bits.glsl"
// The map's lamps (`Dx9sPass::set_map_lights`): the draw's selection is
// `pc.lights` (`DrawLights::pack`), `mesh.frag`'s word.
#define GAME_MAP_LIGHTS_SET 1
#define GAME_MAP_LIGHTS_BINDING 8
#include "map_light.glsl"

// THE RECORD FORM (`dx9s_record.vert.spv`, the only build;
// `eden_render::dx9s::record`): the draw's values and
// its pass's are read from records -- the draw's at `gl_InstanceIndex` (set 1,
// binding 9), its pass's in the pass table (set 2, binding 0) -- and the pass
// index goes to the translated fragment stage flat at location 13
// (`eden_render::dx9s::PASS_LOCATION`). Offsets: `record::PassRecord` /
// `DrawRecord`.
struct Dx9sPassRecord {
    vec4 constants[32];
    uint images[16];
    uint samplers[16];
    uvec4 keys[2];
    uvec4 config;
    vec4 tex_trans[16];
    // The authored program's slots (`vs.rs`' record form); unread here.
    vec4 vs_constants[32];
};
layout(std430, set = 2, binding = 0) readonly buffer Dx9sPasses {
    Dx9sPassRecord p[];
} passes;
struct Dx9sDrawRecord {
    mat4 model;
    vec4 base_and_flag;
    vec4 texture_flag;
    uvec4 pal;
    uvec4 lights;
    uvec4 pass_index;
};
layout(std430, set = 1, binding = 9) readonly buffer Dx9sDraws {
    Dx9sDrawRecord d[];
} draws;
layout(location = 13) flat out uint v_pass;
#define pc draws.d[gl_InstanceIndex]
#define pass passes.p[draws.d[gl_InstanceIndex].pass_index.x]

// grTexTrans row `i`: this frame's animated block, else the pass's own.
vec4 tex_trans_row(uint i) {
    return pc.pal.z > 0u ? frame_tex_trans.rows[(pc.pal.z - 1u) * 16u + i]
                         : pass.tex_trans[i];
}

// --- The key's fields: the `DX9S` stage keys Gw.dat materials carry -------
const uint KEY_NONE = 0xFFFFFFFFu;
const uint KEY_KIND = 0xFu;
const uint KEY_SPACE_SHIFT = 4u;
const uint KEY_SPACE = 0xFu;
// `0x200`: store .xyz instead of .xy.
const uint KEY_XYZ = 0x200u;
// `0x400`: `u = 0.5 x + 0.5, v = -0.5 y + 0.5`, then .xy.
const uint KEY_BIAS = 0x400u;
// `0x2000`: reflect about that space's normal, R = 2(N.V)N - V.
const uint KEY_REFLECT = 0x2000u;
// `0x8000`: grTexTrans<k> on (V.xy, 1, 1), rows 0 and 1, then .xy.
const uint KEY_TRANSFORM_2 = 0x8000u;
// `0x20000`: the vector goes to the next COLOUR output, as `0.5 V + 0.5`, not
// to a texcoord; `0x40000` swizzles it `.wyzx` first.
const uint KEY_COLOUR_OUT = 0x20000u;
const uint KEY_COLOUR_WYZX = 0x40000u;
// Kinds 0..7 are mesh UV sets; then the generated vectors.
const uint KIND_UV_LAST = 7u;
const uint KIND_EYE = 8u;
const uint KIND_HALF_ANGLE = 9u;
const uint KIND_LIGHT = 0xAu;
const uint KIND_NORMAL = 0xBu;
const uint SPACE_TANGENT = 1u;
const uint SPACE_VIEW = 2u;
const uint SPACE_WORLD = 3u;
// The vertex colour outputs, `oD0` / `oD1` (OURS: Eden's packing).
const uint COLOUR_OUTPUTS = 2u;
// The vertex layout's UV inputs (`mesh.rs`: sets 0..3).
const uint MESH_UV_INPUTS = 4u;

// --- The lighting request (key >> 8); the LIGHT_* and CONFIG_* packing is OURS
const uint LIGHT_OD0 = 1u;
const uint LIGHT_OD1 = 2u;
const uint LIGHT_N_DOT_V = 4u;
// Wrap: each directional N.L -> (0.5 N.L + 0.5)^2.
const uint LIGHT_WRAP = 8u;
// Halve the colour outputs, mod2x.
const uint LIGHT_HALVE = 0x10u;
// The point-light unroll: the client lights at most 7 omnis per vertex
// (`light.rs` `RIG_OMNI_SLOTS` docs).
const uint OMNI_PER_VERTEX = 7u;
// config.w: the directional count, and the declaration carries a normal.
const uint CONFIG_DIRECTIONAL = 0x7u;
const uint CONFIG_HAS_NORMAL = 0x100u;
const uint CONFIG_HAS_FRAME = 0x200u;
// The pass multiplies into a destination that already took
// the AO (`DESTCOLOR` / `SRCCOLOR` modulate): the decal gate.
const uint CONFIG_NO_AO = 0x400u;
// A pass that does not write its own colour (additive,
// modulate) takes no weather (`vertex::surface_config`).
const uint CONFIG_NO_SURFACE = 0x800u;
// The pixel program lights with the sun itself, which its shadow scales
// (`vertex::sun_config`).
const uint CONFIG_READS_SUN = 0x1000u;
// The pass's light is painted into its textures (`vertex::painted_config`).
const uint CONFIG_PAINTED = 0x2000u;
// OURS: the part's passes are multiplied with each other (`vertex.rs`).
const uint CONFIG_LAYERED = 0x4000u;

vec4 mesh_uv(uint set) {
    // A 2-float texcoord declaration: D3D9 fills the input's z, w with 0, 1.
    vec2 uv = set == 0u ? texcoord0 : set == 1u ? texcoord1 : set == 2u ? texcoord2 : texcoord3;
    return vec4(uv, 0.0, 1.0);
}

vec3 safe_normalize(vec3 v) {
    return dot(v, v) > 0.0 ? normalize(v) : vec3(0.0);
}

// A tangent-space vector (light, half-angle, eye): the world vector through the
// TRANSPOSE of the world (or bone) 3x3, which is its inverse for the rigid
// transforms the client requires (scale cancels in the normalise), then dotted
// with the raw T, B and N and always normalised. Returns xyz the unit vector, w
// the inverse square root of its squared length (what a `.wyzx` colour output
// reads in x).
vec4 tangent_space(vec3 v_object) {
    vec3 v = vec3(dot(tangent, v_object), dot(bitangent, v_object), dot(normal, v_object));
    float len2 = dot(v, v);
    float r = len2 > 0.0 ? inversesqrt(len2) : 0.0;
    return vec4(v * r, r);
}

// A later pass of the same part tests this depth with EQUAL from another pipeline.
invariant gl_Position;

void main() {
    // A character part outside the prepass reads no screen mask
    // (`shadow_sample.glsl` `game_screen_masks_on`): neither the sun's contact
    // term nor the AO.
    bool masks_on = game_reads_screen_masks(int(pc.base_and_flag.w + 0.5));
    // Model -> world, as `mesh.vert` (palette window or `pc.model`).
    vec3 wp;
    vec3 n;
    // The 3x3 this vertex's world transform applies (world = m3 * v): the
    // bone rows or the model's.
    mat3 m3;
    if (pc.pal.x > 0u) {
        uint last = pc.pal.y > 0u ? pc.pal.y - 1u : 0u;
        uint b = (pc.pal.x - 1u + min(group, last)) * 3u;
        vec4 r0 = palette.rows[b];
        vec4 r1 = palette.rows[b + 1u];
        vec4 r2 = palette.rows[b + 2u];
        vec4 p = vec4(position, 1.0);
        wp = vec3(dot(r0, p), dot(r1, p), dot(r2, p));
        n = vec3(dot(r0.xyz, normal), dot(r1.xyz, normal), dot(r2.xyz, normal));
        m3 = transpose(mat3(r0.xyz, r1.xyz, r2.xyz));
    } else {
        wp = (pc.model * vec4(position, 1.0)).xyz;
        n = mat3(pc.model) * normal;
        m3 = mat3(pc.model);
    }
    // A world vector into object space by the transpose.
    mat3 to_object = transpose(m3);
    vec4 clip = camera.view_proj * vec4(wp, 1.0);
    gl_Position = clip;

    // The shared vectors. Normals are always normalised. Normal, world space:
    // by grWorld (or the bones), unit.
    vec3 n_world = safe_normalize(n);
    // Normal, view space: by grWorldView (skinned: grView of the world normal),
    // unit. Same direction either way.
    vec3 n_view = safe_normalize(vec3(dot(camera.view_rows[0].xyz, n),
                                      dot(camera.view_rows[1].xyz, n),
                                      dot(camera.view_rows[2].xyz, n)));
    // Position, view space: by grWorldView, w = 1.
    vec3 p_view = vec3(dot(camera.view_rows[0].xyz, wp) + camera.view_rows[0].w,
                       dot(camera.view_rows[1].xyz, wp) + camera.view_rows[1].w,
                       dot(camera.view_rows[2].xyz, wp) + camera.view_rows[2].w);
    // grCameraPosition: the look-at's eye, -R^T t (orthonormal rows).
    vec3 eye = -(camera.view_rows[0].w * camera.view_rows[0].xyz
                 + camera.view_rows[1].w * camera.view_rows[1].xyz
                 + camera.view_rows[2].w * camera.view_rows[2].xyz);
    // Eye direction, world space: normalize(grCameraPosition - P_w).
    vec3 eye_world = safe_normalize(eye - wp);
    // Eye direction, view space: -normalize(P_v).
    vec3 eye_view = -safe_normalize(p_view);

    // --- Lighting, before the texcoords ---------------------------------------
    // Outputs the request does not ask for are never written by the client;
    // `vertex::lighting` refuses a program that reads one, so 0 here is never
    // read.
    v0_out = vec4(0.0);
    v1_out = vec4(0.0);
    // `v_sun.rgb` and `v_light.w`.
    vec3 over = vec3(0.0);
    float sun_facing = 0.0;
    uint request = pass.config.z;
    bool want0 = (request & LIGHT_OD0) != 0u;
    bool dual = (request & LIGHT_OD1) != 0u;
    bool has_normal = (pass.config.w & CONFIG_HAS_NORMAL) != 0u;
    // Flag bit 8192 (`mesh.frag`'s): no directional light in BAKED mode.
    uint directional = (int(pc.base_and_flag.w + 0.5) & 8192) != 0
            && game_shadow_mode_is(GAME_SHADOW_BAKED)
        ? 0u : pass.config.w & CONFIG_DIRECTIONAL;
    // A part marked by `Scene::set_character_zone`
    // (flag bit 256, `mesh.frag`'s) is lit by the pregame character's
    // own light zone INSTEAD of the scene's key, fill, ambient, omnis
    // and lamps: the scene's frame prepare hands the zone to the model
    // as a whole, and the zone is
    // created exclusive of the default one (`light.rs`). Its two
    // directionals take the program's own wrap (the request's bit).
    bool zone = (int(pc.base_and_flag.w + 0.5) & 256) != 0;
    // The weather's surfaces apply on an opaque, hazed pass (`mesh.frag`'s gate).
    bool weathered = game_surface_live() && (pass.config.w & CONFIG_NO_SURFACE) == 0u
        && pc.texture_flag.x < 0.5;
    if (want0 || dual) {
        if (!has_normal) {
            // Neither normal nor colour in the declaration: both colours are 1.
            v0_out = vec4(1.0);
            v1_out = vec4(1.0);
        } else {
            // N.V mode (bit 2): N.V = dot(E_w, N_w); every N.L is multiplied by
            // it instead of max(., 0).
            bool ndv_mode = (request & LIGHT_N_DOT_V) != 0u;
            float ndv = dot(eye_world, n_world);
            // Single: acc0 = grLightAmbient, every light into it. Dual: acc0 =
            // 0, acc1 = grLightAmbient; directional 0 -> acc0, the others and
            // every point light -> acc1.
            vec3 amb = zone ? rig.zone_ambient.rgb : rig.ambient_colour.rgb;
            vec3 acc0 = dual ? vec3(0.0) : amb;
            vec3 acc1 = amb;
            // The directional lights: N_w. TO-light (the rig's vector), max 0
            // or x N.V, times the light's diffuse. Directional 0 is SKIPPED
            // when oD0 is not requested.
            bool wrap = (request & LIGHT_WRAP) != 0u;
            // A character draw (flag word bit 4, `mesh.frag`'s): directional 1
            // is the zone-0 white fill, not the rig's fill slot.
            bool character = (int(pc.base_and_flag.w + 0.5) & 4) != 0;
            vec4 fill_dir = character
                ? vec4(-game_character_fill_travel(camera.view_rows[2].xyz), rig.omni_count.z)
                : rig.fill_dir_intensity;
            vec3 fill_colour = character ? vec3(1.0) : rig.fill_colour.rgb;
            for (uint i = want0 ? 0u : 1u; i < directional; ++i) {
                vec4 dir = i == 0u ? rig.key_dir_intensity : fill_dir;
                vec3 colour = i == 0u
                    ? rig.key_colour.rgb * dir.w
                    : fill_colour * dir.w;
                if (zone) {
                    dir = i == 0u ? rig.zone_key_dir : rig.zone_fill_dir;
                    colour = i == 0u ? rig.zone_key_colour.rgb : rig.zone_fill_colour.rgb;
                }
                float ndl = dot(n_world, dir.xyz);
                if (wrap) {
                    // (0.5 t + 0.5)^2, before the max / N.V step, directionals
                    // only.
                    ndl = ndl * 0.5 + 0.5;
                    ndl = ndl * ndl;
                }
                ndl = ndv_mode ? ndl * ndv : max(ndl, 0.0);
                if (i == 0u && !zone) {
                    sun_facing = ndl;
                }
                if (dual && i != 0u) {
                    acc1 += colour * ndl;
                } else {
                    acc0 += colour * ndl;
                }
            }
            // Point lights: N.Lhat (max or x N.V) * (1/d) * (far/32) * [d <
            // far], into acc1 when dual. No near clamp (the client's output
            // saturates instead); d == 0 contributes nothing here where the
            // client divides by zero.
            uint points = zone ? 0u : min(uint(rig.omni_count.x), OMNI_PER_VERTEX);
            for (uint i = 0u; i < points; ++i) {
                vec3 to_light = rig.omni_pos_far[i].xyz - wp;
                float d = length(to_light);
                if (d <= 0.0 || d >= rig.omni_pos_far[i].w) {
                    continue;
                }
                float ndl = dot(n_world, to_light / d);
                ndl = ndv_mode ? ndl * ndv : max(ndl, 0.0);
                vec3 term = rig.omni_colour_ref[i].rgb * (ndl * (rig.omni_colour_ref[i].w / d));
                if (dual) {
                    acc1 += term;
                } else {
                    acc0 += term;
                }
            }
            // The map's lamps (`rig.omni_count.y`, `mesh.frag`'s gate): the
            // client sets each prop draw's selection as its point lights
            // (the map's lights), so the same term.
            uint lamps = rig.omni_count.y > 0.5 && !zone
                ? min(game_draw_light(pc.lights, 7u), 7u)
                : 0u;
            for (uint i = 0u; i < lamps; ++i) {
                GameMapLight lamp = game_map_lights.l[game_draw_light(pc.lights, i)];
                vec3 to_light = lamp.pos_far.xyz - wp;
                float d = length(to_light);
                if (d <= 0.0 || d >= lamp.pos_far.w) {
                    continue;
                }
                float ndl = dot(n_world, to_light / d);
                ndl = ndv_mode ? ndl * ndv : max(ndl, 0.0);
                vec3 term = lamp.colour_ref.rgb * (ndl * (lamp.colour_ref.w / d));
                if (dual) {
                    acc1 += term;
                } else {
                    acc0 += term;
                }
            }
            // Mod2x: every colour output is half the accumulator (key bit
            // 0x1000).
            float scale = (request & LIGHT_HALVE) != 0u ? 0.5 : 1.0;
            sun_facing *= scale;
            if (!dual) {
                // oD0.xyz = acc0, oD0.w = 1.
                v0_out = vec4(clamp(acc0 * scale, 0.0, 1.0), 1.0);
                over = max(acc0 * scale - 1.0, vec3(0.0));
            } else {
                // Dual lighting: with more than one light, oD0 = acc0 + min(acc1,
                // 0) (oD1's negative excess); with one, oD0 = acc0. oD0.w = 0,
                // since grLightDirDiffuse.w = 0 (Assumed: grLightAmbient.w plays
                // no part). oD1.xyz = acc1, .w = 1. HALVED, the fold is DROPPED,
                // as the client draws it.
                if (want0) {
                    uint lights = directional + points + lamps;
                    bool fold_kept = lights != 1u && scale == 1.0;
                    vec3 fold = fold_kept ? min(acc1, vec3(0.0)) : vec3(0.0);
                    v0_out = vec4(clamp((acc0 + fold) * scale, 0.0, 1.0), 0.0);
                }
                v1_out = vec4(clamp(acc1 * scale, 0.0, 1.0), 1.0);
                // The ambient rides rAcc1 alone in the dual form.
                over = max(acc1 * scale - 1.0, vec3(0.0));
            }
        }
    }

    // --- Texture coordinates ---------------------------------
    // Unwritten lanes read 0 (DXVK zeroes an output at its first write).
    vec4 t_out[8];
    for (uint k = 0u; k < 8u; ++k) {
        t_out[k] = vec4(0.0);
    }
    // The colour outputs a `KEY_COLOUR_OUT` stage overwrites, after lighting.
    vec4 d_out[2];
    d_out[0] = v0_out;
    d_out[1] = v1_out;
    // The client numbers its outputs as it writes them, oT and oD each in
    // their own count -- a colour-output stage takes no texcoord slot, so
    // the stages after it shift down.
    uint t_slot = 0u;
    uint d_slot = 0u;
    uint stages = min(pass.config.x, 8u);
    for (uint k = 0u; k < stages; ++k) {
        uint key = pass.keys[k >> 2u][k & 3u];
        if (key == KEY_NONE) {
            // `oT[k].xy = 0`: the STAGE's number, then the slot advances.
            t_out[min(k, 7u)] = vec4(0.0);
            ++t_slot;
            continue;
        }
        uint kind = key & KEY_KIND;
        uint space = (key >> KEY_SPACE_SHIFT) & KEY_SPACE;
        bool xyz = (key & KEY_XYZ) != 0u;
        bool colour = (key & KEY_COLOUR_OUT) != 0u;
        vec4 v;
        vec3 reflect_normal = vec3(0.0);
        if (kind <= KIND_UV_LAST) {
            // A set the mesh lacks: the output is 0 and nothing else.
            if (kind >= pass.config.y || kind >= MESH_UV_INPUTS) {
                if (colour) {
                    d_out[min(d_slot, COLOUR_OUTPUTS - 1u)] = vec4(0.0);
                    ++d_slot;
                } else {
                    t_out[min(t_slot, 7u)] = vec4(0.0);
                    ++t_slot;
                }
                continue;
            }
            v = mesh_uv(kind);
        } else if (space == SPACE_TANGENT && kind == KIND_LIGHT) {
            // Light direction, tangent space: WorldInv(-grLightDirDir0);
            // the rig's key holds the TO-light vector. Forces .xyz.
            v = tangent_space(to_object * rig.key_dir_intensity.xyz);
            reflect_normal = vec3(0.0, 0.0, 1.0);
            xyz = true;
        } else if (space == SPACE_TANGENT && kind == KIND_HALF_ANGLE) {
            // Half-angle, tangent space: WorldInv(H_w), H_w as the
            // world arm below. Forces .xyz.
            v = tangent_space(to_object * safe_normalize(eye_world + rig.key_dir_intensity.xyz));
            reflect_normal = vec3(0.0, 0.0, 1.0);
            xyz = true;
        } else if (space == SPACE_TANGENT && kind == KIND_EYE) {
            // Eye direction, tangent space: WorldInv(E_w), each dot product
            // reading it NEGATED. Forces .xyz.
            v = tangent_space(-(to_object * eye_world));
            reflect_normal = vec3(0.0, 0.0, 1.0);
            xyz = true;
        } else if (space == SPACE_TANGENT && kind == KIND_NORMAL) {
            // Normal, tangent space: (0, 0, 1, 1).
            v = vec4(0.0, 0.0, 1.0, 1.0);
            reflect_normal = vec3(0.0, 0.0, 1.0);
        } else if (kind == KIND_EYE && space == SPACE_VIEW) {
            v = vec4(eye_view, 0.0);
            reflect_normal = n_view;
        } else if (kind == KIND_EYE && space == SPACE_WORLD) {
            v = vec4(eye_world, 0.0);
            reflect_normal = n_world;
        } else if (kind == KIND_HALF_ANGLE && space == SPACE_WORLD) {
            // Half-angle, world space: normalize(E_w - grLightDirDir0);
            // the rig's key holds the TO-light vector, so E_w + L. Forces .xyz.
            v = vec4(safe_normalize(eye_world + rig.key_dir_intensity.xyz), 0.0);
            xyz = true;
        } else if (kind == KIND_NORMAL && space == SPACE_VIEW) {
            v = vec4(n_view, 0.0);
            reflect_normal = n_view;
        } else if (kind == KIND_NORMAL && space == SPACE_WORLD) {
            v = vec4(n_world, 0.0);
            reflect_normal = n_world;
        } else {
            // Unreachable: `stage_keys` refuses it before upload.
            t_out[min(t_slot, 7u)] = vec4(uintBitsToFloat(0x7FC00000u));
            ++t_slot;
            continue;
        }
        if ((key & KEY_REFLECT) != 0u) {
            // Reflect: R = 2(N.V)N - V.
            v.xyz = 2.0 * dot(v.xyz, reflect_normal) * reflect_normal - v.xyz;
        }
        if ((key & KEY_BIAS) != 0u) {
            // u = 0.5 V.x + 0.5, v = -0.5 V.y + 0.5, then .xy.
            v = vec4(v.x * 0.5 + 0.5, -v.y * 0.5 + 0.5, 0.0, 0.0);
            xyz = false;
        }
        if ((key & KEY_TRANSFORM_2) != 0u) {
            // P = (V.xy, 1, 1); u = dot(P, row0), v = dot(P, row1).
            vec4 p = vec4(v.xy, 1.0, 1.0);
            v = vec4(dot(p, tex_trans_row(2u * k)), dot(p, tex_trans_row(2u * k + 1u)), 0.0, 0.0);
            xyz = false;
        }
        if (colour) {
            // `0.5 V(.wyzx) + 0.5`, all four lanes; D3D9 clamps a colour output
            // to 0..1.
            vec4 c = (key & KEY_COLOUR_WYZX) != 0u ? v.wyzx : v;
            d_out[min(d_slot, COLOUR_OUTPUTS - 1u)] = clamp(c * 0.5 + 0.5, 0.0, 1.0);
            ++d_slot;
        } else {
            t_out[min(t_slot, 7u)] = xyz ? vec4(v.xyz, 0.0) : vec4(v.xy, 0.0, 0.0);
            ++t_slot;
        }
    }
    v0_out = d_out[0];
    v1_out = d_out[1];
    v_light = vec4(0.0, 0.0, 0.0, sun_facing);
    if ((pass.config.w & CONFIG_PAINTED) != 0u) {
        // OURS: the light its colour is scaled by, exactly 1 where none is set.
        v_light.rgb = rig.painted_light.w > 0.5 ? rig.painted_light.rgb : vec3(1.0);
    }
    t0_out = t_out[0];
    t1_out = t_out[1];
    t2_out = t_out[2];
    t3_out = t_out[3];
    t4_out = t_out[4];
    t5_out = t_out[5];
    t6_out = t_out[6];
    t7_out = t_out[7];

    // The game's fog, as `mesh.vert` (linear in view depth, then the height haze).
    float fog = clip.w * camera.fog_params.x + camera.fog_params.y;
    if (camera.fog_params.z > 0.0) {
        float height = camera.fog_params.w - wp.z * camera.fog_params.z;
        float near_ramp = 1.0 - clip.w * 0.5 * camera.fog_params.z;
        fog = max(min(fog, height), near_ramp);
    }
    // `texture_flag.x` = 1: the draw takes no haze (`Dx9sDraw::unhazed`), as
    // the client draws it.
    v_fog = pc.texture_flag.x > 0.5 ? 1.0 : fog;
    v_plate = game_stage_plate_weight();
    bool sun_follows = rig.constant_sun.w > 0.5 && (pass.config.w & CONFIG_READS_SUN) != 0u;
    // The weather's inputs, on an opaque, hazed pass
    // (`mesh.frag`'s gate), and how the pass is lit. No weather and no light of
    // fires: the fragment stage keeps the pass's own colour exactly.
    v_surface_world = vec4(wp, 0.0);
    v_surface_normal = vec4(n_world, 0.0);
    // OURS: the air's fog at this vertex (`air_fog.glsl`),
    // in the two spare components (the output budget is full): `v_sun.w` the
    // transmittance, `v_surface_normal.w` the glow. Off: `(1, 0)`, the values
    // they held before.
    // On a hazed draw after the apply (`texture_flag.y`, `Dx9sDraw::air`).
    vec2 air = pc.texture_flag.y > 0.5 && pc.texture_flag.x < 0.5
        ? air_vertex(wp, camera.air_eye, camera.air_terms, camera.air_colour,
                     camera.air_sun_dir, camera.air_wind)
        : vec2(1.0, 0.0);
    // Below 0 (`-1 - T`) on a draw that reads the froxel volume instead.
    bool in_volume = camera.air_volume.x > 0.0 && pc.texture_flag.y > 0.5
        && pc.texture_flag.x < 0.5;
    v_sun = vec4(over, in_volume ? -1.0 - air.x : air.x);
    v_surface_normal.w = air.y;
    bool reads_sun = (pass.config.w & CONFIG_READS_SUN) != 0u;
    int bits = weathered ? GAME_PASS_WEATHER : 0;
    bits |= sun_follows ? GAME_PASS_SUN_FOLLOWS : 0;
    bits |= reads_sun ? GAME_PASS_READS_SUN : 0;
    // A colour-output stage has overwritten the outputs below `d_slot`. The
    // character zone keeps to its own lights.
    if (!zone && (want0 || dual)) {
        bits |= want0 && d_slot == 0u ? GAME_PASS_LIGHT_0 : 0;
        bits |= dual && d_slot < 2u ? GAME_PASS_LIGHT_1 : 0;
        bits |= has_normal && (request & LIGHT_HALVE) != 0u ? GAME_PASS_HALVED : 0;
        bits |= has_normal && directional > 0u && (want0 || reads_sun) ? GAME_PASS_SUN : 0;
    }
    bits |= (pass.config.w & CONFIG_PAINTED) != 0u ? GAME_PASS_PAINTED : 0;
    bits |= (pass.config.w & CONFIG_LAYERED) != 0u ? GAME_PASS_LAYERED : 0;
    v_surface_world.w = float(bits);
    // A colour-output stage has overwritten the outputs below `d_slot`.
    uint lit = 0u;
    if (want0 || dual) {
        lit |= d_slot == 0u ? GAME_LIT_HOLDS_0 : 0u;
        lit |= d_slot < 2u ? GAME_LIT_HOLDS_1 : 0u;
        lit |= dual ? GAME_LIT_DUAL : 0u;
        lit |= (request & LIGHT_HALVE) != 0u ? GAME_LIT_HALVED : 0u;
        lit |= !has_normal || (directional == 0u && !zone) ? GAME_LIT_SUNLESS : 0u;
        // Not a modulate re-draw, nor a light of 1.
        lit |= has_normal && masks_on && game_shadow.contact.w >= 0.5
            && (pass.config.w & CONFIG_NO_AO) == 0u ? GAME_LIT_AO : 0u;
    }
    lit |= has_normal ? 0u : GAME_LIT_NO_NORMAL;
    lit |= zone ? GAME_LIT_ZONE : 0u;
    lit |= masks_on ? GAME_LIT_MASKS : 0u;
    lit |= weathered || reads_sun ? GAME_LIT_SEES_SUN : 0u;
    lit |= sun_follows ? GAME_LIT_SUN_FOLLOWS : 0u;
    v_lit = lit;
    v_pass = draws.d[gl_InstanceIndex].pass_index.x;
}
