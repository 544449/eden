#version 450
#extension GL_EXT_nonuniform_qualifier : require
#extension GL_GOOGLE_include_directive : require

// BINDLESS form of `mesh.frag` (`mesh::bindless`). Identical shading; the per-draw inputs come
// from the storage buffer `mesh_bindless.vert` also reads, and each stage slot's atlas is one
// element of an unsized texture array indexed by `textures[slot]`, sampled through ONE sampler
// (a separate `sampler` keeps Metal's argument-buffer sampler limit out of the texture count).
// This is the only mesh fragment stage.

layout(location = 0) in vec3 v_world;
layout(location = 1) in vec3 v_normal;
layout(location = 2) in vec2 v_uv;
layout(location = 3) in float v_fog;
// Stage texcoords, read by stage_program.glsl `stage_uv`.
layout(location = 5) in vec4 v_uv12;
layout(location = 6) in vec4 v_uv3_refl;
layout(location = 7) in vec4 v_cam;
// OURS: the air's fog at the vertex (`mesh.vert` `v_air`):
// x the transmittance, y the glow toward the sun; `(1, 0)` on a draw before
// the apply and while there is no fog.
layout(location = 8) in vec2 v_air;
// The draw's map lamps, saturated at each vertex and interpolated
// (`mesh_bindless.vert`).
layout(location = 9) in vec3 v_lamps;
layout(location = 4) flat in uint v_draw;

layout(location = 0) out vec4 colour;
#ifdef GAME_OIT
// The OIT pair (`mesh.frag`).
layout(location = 1) out vec4 reveal;
#endif
#ifdef GAME_GLOW
// A draw in the glow that lights the world.
layout(location = 1) out vec4 deep;
#include "glow_deep.glsl"
#endif

// `mesh.frag`'s `emit`, verbatim but for the weight's scale.
void emit(vec3 rgb, float a, float premul) {
#ifdef GAME_OIT
    a = clamp(a, 0.0, 1.0);
    float z = 1.0 / gl_FragCoord.w;
    // The depth weight at 1/10 of its usual scale: the composite divides it
    // out, and the RGBA16F accumulator (largest 65504) then holds ~240
    // near-eye layers at the cap instead of ~22 before it overflows to inf.
    // A smaller scale pushes far fragments' colour x weight into fp16
    // subnormals, which shows on distant grass.
    float w = a * clamp(3e-3 / (1e-5 + pow(z / 2000.0, 4.0)), 1e-3, 300.0);
    colour = vec4(premul > 0.5 ? rgb : rgb * a, a) * w;
    reveal = vec4(a);
#else
    colour = vec4(rgb, a);
#endif
#ifdef GAME_GLOW
    deep = glow_deep(colour);
#endif
}

layout(set = 0, binding = 0) uniform LightRig {
    vec4 key_dir_intensity;
    vec4 key_colour;
    vec4 fill_dir_intensity;
    vec4 fill_colour;
    vec4 ambient_colour;
    vec4 omni_count;
    vec4 omni_pos_far[8];
    vec4 omni_colour_ref[8];
    vec4 zone_key_dir;
    vec4 zone_key_colour;
    vec4 zone_fill_dir;
    vec4 zone_fill_colour;
    vec4 zone_ambient;
    vec4 constant_sun;
    // The share of its colour a painted part keeps (`w` 1: set).
    vec4 painted_light;
} rig;

// OURS: eight slots, holding the client's seven per draw.
const int OMNI_SLOTS = 8;

layout(set = 0, binding = 2) uniform Camera {
    mat4 view_proj;
    vec4 fog_params;
    vec4 fog_colour;
    // look_at's rows, camera space for the generated texcoords (mesh.rs
    // `CameraUniform::view_rows`).
    vec4 view_rows[3];
    // `mesh.vert`'s, declared up to the air fog's colour
    // and light (`air_fog.glsl` `air_light`).
    vec4 sway;
    vec4 air_eye;
    vec4 air_terms;
    vec4 air_colour;
    vec4 air_sun_dir;
    vec4 air_sun;
    vec4 air_wind;
    // Where the froxel volume is read (`air_volume_at`), `x` 0 without one.
    vec4 air_volume;
} camera;

#include "air_fog.glsl"

// `pal.w` = the draw's stage-table record, `textures[k]` = slot k's array
// index (0 = the white texel). Same struct as `mesh_bindless.vert`.
struct DrawData {
    mat4 model;
    vec4 base_and_flag;
    vec4 texture_flag;
    uvec4 pal;
    uvec4 textures[2];
    // x = the draw's opacity (`mesh.frag`'s `pc.extra`).
    vec4 extra;
};
layout(std430, set = 0, binding = 3) readonly buffer Draws {
    DrawData d[];
} draws;

// The classic pass's stage table (`mesh.frag`); set 1 is shared with it.
layout(std430, set = 1, binding = 1) readonly buffer StageTable {
    uvec4 w[];
} stage_table;

// Binding 1 is the variable-count array and must be the highest binding.
// Binding 0: one sampler per address code (`mesh.rs` `addressed_samplers`;
// 0 wraps, bit 0 clamps U, bit 1 V).
layout(set = 2, binding = 0) uniform sampler atlas_samplers[4];
layout(set = 2, binding = 1) uniform texture2D atlases[];

vec4 stage_sample(uint slot, uint address, vec2 uv, float bias) {
    uint index = draws.d[v_draw].textures[slot >> 2u][slot & 3u];
    return texture(sampler2D(atlases[nonuniformEXT(index)],
                             atlas_samplers[nonuniformEXT(address & 3u)]), uv, bias);
}
#define GAME_STAGE_ADDRESS 1

// Alpha-to-coverage under MSAA (`mesh.frag`; OURS).
layout(constant_id = 20) const int ALPHA_COVERAGE = 0;
#ifndef GAME_GLOW
// 0 in the pipeline of a draw before the air fog's apply, which never reads
// the froxel volume (OURS).
layout(constant_id = 23) const int AIR_DRAW = 1;
#endif

#define GAME_STAGE0_ALPHA
#define GAME_STAGE_TWINS
#include "stage_program.glsl"
// The light terms; the map's lamps arrive per vertex (`v_lamps`).
#include "map_light.glsl"

// The sun shadow, in set 1 beside the palette and stage table: one
// set both paths already bind on every draw (`palette_descriptor_set`).
#define GAME_SHADOW_SET 1
#define GAME_SHADOW_PARAMS_BINDING 2
#define GAME_SHADOW_MAP_BINDING 3
#define GAME_SHADOW_TRANS_BINDING 7
#define GAME_SHADOW_DEPTH_BINDING 18
#include "shadow_sample.glsl"

// The weather's surfaces (`surface.glsl`), set 1 binding 11
// (the block) and 12 (the occlusion map), beside the shadow, and the light of
// fires (`point_light.glsl`), binding 17, which a wet part mirrors.
// The froxel fog's volume (`air_volume_at`), one clear texel without one.
layout(set = 1, binding = 19) uniform sampler3D game_air_volume;

#define GAME_SURFACE_SET 1
#define GAME_SURFACE_BINDING 11
#define GAME_POINT_LIGHT_SET 1
#define GAME_POINT_LIGHT_BINDING 17
#define GAME_POINT_LEFT_MAP game_contact_map
#include "haze_colour.glsl"
#include "surface.glsl"
#include "point_light.glsl"

// THE GRASS'S CLUSTER LIGHT TEXTURE (set 1 bindings 9-10,
// `MeshPass::set_cluster_light`). The client lights its grass as `lrp(t0.a,
// atlas*lightAmbient, atlas*lightDiffusePlusAmbient)`, `t0` the chunk's light
// texture mapped from world XY over its 3072-unit block. So the sun reaches a
// grass pixel times `1 - occlusion`, the plate's intensity, which Eden's R8
// plate stores (`terrain.frag` reads the same). Placement and grid as
// `terrain.frag`'s `plate_coord`; a map with no plate binds the 1x1 fully-lit
// fallback.
layout(set = 1, binding = 9) uniform sampler2DArray game_cluster_plate;
layout(set = 1, binding = 10) uniform ClusterTexgen {
    // xy: the grid's world origin. zw: chunks per world unit, sign included.
    vec4 placement;
    // xy: chunks across and down.
    vec4 grid;
} game_cluster;

float game_cluster_light(vec2 world) {
    vec2 grid = max(game_cluster.grid.xy, vec2(1.0));
    vec2 coord = clamp((world - game_cluster.placement.xy) * game_cluster.placement.zw, vec2(0.0), grid);
    vec2 chunk = min(floor(coord), grid - vec2(1.0));
    return texture(game_cluster_plate, vec3(coord - chunk, chunk.y * grid.x + chunk.x)).r;
}

void main() {
    vec4 base_and_flag = draws.d[v_draw].base_and_flag;
    vec4 texture_flag = draws.d[v_draw].texture_flag;
    vec4 extra = draws.d[v_draw].extra;
    uint record = draws.d[v_draw].pal.w;
    uvec4 prog0 = stage_table.w[record * 3u];
    uvec4 prog1 = stage_table.w[record * 3u + 1u];
    uvec4 prog2 = stage_table.w[record * 3u + 2u];
    // SHARED-BEGIN fragment
    vec3 lit = vec3(1.0);
    if ((GAME_SURFACE & 2) != 0) {
        game_shadow_face = cross(dFdx(v_world), dFdy(v_world));
    }
    float fog_word = abs(texture_flag.w);
    // Whether the weather's surfaces apply below: never on a row that fogs to
    // its own grey (an additive or decal row).
    bool weathered = (GAME_SURFACE & 1) != 0 && fog_word < 0.5 && game_surface_live();
    if (weathered) {
        game_footprint(v_world);
    }
    // OURS: the highlights a full gloss would have here, of the lights and of
    // the sun or the moon.
    vec3 fire_highlight = vec3(0.0);
    vec3 sun_highlight = vec3(0.0);
    // OURS: the light of fires.
    vec3 fires = vec3(0.0);
    // The sun's shadow here, 1 where no term reads it.
    float sun_shadow = 1.0;
    if (base_and_flag.w > 0.5) {
        int flags = int(base_and_flag.w + 0.5);
        vec3 n = dot(v_normal, v_normal) > 0.0 ? normalize(v_normal) : vec3(0.0);

        // MAP LIGHT (`rig.omni_count.y`, `map_light.rs`): the client's
        // max(N.L, 0) and a saturated, unhalved sum (map_light.glsl). Off, the
        // rig keeps abs() and the open sum for the pregame doll.
        bool map_light = rig.omni_count.y > 0.5;
        // CHARACTER LIGHT (flag word bit 4, `GpuMesh::set_character_light`):
        // the client's skinned vertex stage takes ambient + the zone-0 fill +
        // the sun, both directionals through the wrap-and-square; the fill is
        // white at 35 % of the sun (`rig.omni_count.z`), aimed off the camera
        // forward.
        bool character = map_light && (int(base_and_flag.w + 0.5) & 4) != 0;
        // Flag word bit 1024 (`GpuMesh::set_wrap`): the client's per-draw wrap on
        // both directionals.
        bool wrap = map_light && (int(base_and_flag.w + 0.5) & 1024) != 0;
        // A character part outside the prepass reads no screen mask.
        game_screen_masks_on = game_reads_screen_masks(int(base_and_flag.w + 0.5));
        // TWO-SIDED (flag word bit 16, `GpuMesh::set_two_sided`): the
        // foliage's tier-0 grass, saturate(|N.L|) on the sun; no fill.
        bool two_sided = map_light && (flags & 16) != 0;
        // Bit 64: the part takes no directional; bit 8192: none in BAKED mode.
        bool no_directional = (flags & 64) != 0
            || ((flags & 8192) != 0 && game_shadow_mode_is(GAME_SHADOW_BAKED));
        // CHARACTER ZONE (bit 256, below): its own lights replace the sum.
        bool zone = (flags & 256) != 0;
        // Whether the sun reaches this pixel's light: a part with no directional
        // reads the sun's shadow only as its sunless share.
        bool faces_sun = dot(n, rig.key_dir_intensity.xyz) > 0.0;
        bool sun_lit = !zone && (no_directional
            ? faces_sun && rig.omni_count.w > 0.0
            : faces_sun || two_sided || character || wrap || !map_light);
        bool sun_read = sun_lit || weathered;
        vec2 masks = game_screen_masks(v_world, sun_read, map_light && !zone);
        vec3 sun_tint = vec3(1.0);
        if (sun_read) {
            sun_shadow = game_sun_light(v_world, masks.x, sun_tint);
        }
        // OURS: the light of fires, on top of the map's own lamps. It fills
        // the sun's shadow. None in the character zone.
        float shade = sun_shadow;
        if (GAME_POINT_LIT && !zone) {
            // A row that fogs to its own grey adds to a part already drawn.
            if (game_point_lights.highlights.w > 0.0 && fog_word < 0.5 && program_shines(prog0)) {
                vec3 seen = game_seen_normal(v_world, n);
                // The eye, from the view matrix.
                vec3 eye = -(camera.view_rows[0].xyz * camera.view_rows[0].w
                    + camera.view_rows[1].xyz * camera.view_rows[1].w
                    + camera.view_rows[2].xyz * camera.view_rows[2].w);
                vec3 to_eye = normalize(eye - v_world);
                fire_highlight = game_point_highlight(v_world, seen, to_eye);
                if (sun_lit && !no_directional) {
                    sun_highlight = game_sun_highlight(seen, to_eye,
                        normalize(rig.key_dir_intensity.xyz),
                        sun_shadow * dot(sun_tint, vec3(0.2126, 0.7152, 0.0722)));
                }
            }
            // Painted leaves are lit from both sides, as the grass.
            fires = game_point_light(v_world, n,
                two_sided || ((flags & 2048) != 0 && texture_flag.y != 0.0));
            float share = game_point_light_share(fires);
            shade = mix(sun_shadow, 1.0, share);
            sun_tint = mix(sun_tint, vec3(1.0), share);
        }
        // The shadow scales the SUN term alone, so it reaches the
        // colour only through DIFFUSE (`sun * ndl * shd`).
        // Times the light translucent casters let through, coloured.
        vec3 key = rig.key_colour.rgb * rig.key_dir_intensity.w * shade * sun_tint;
        vec3 fill = rig.fill_colour.rgb * rig.fill_dir_intensity.w;
        float faces_key = dot(n, rig.key_dir_intensity.xyz);
        faces_key = two_sided ? min(abs(faces_key), 1.0)
            : map_light ? game_lambert(faces_key, character || wrap)
            : abs(faces_key);
        vec3 directional = key * faces_key;
        if (!two_sided) {
            directional += map_light
                ? game_directional(n, rig.fill_dir_intensity.xyz, fill, wrap)
                : fill * abs(dot(n, rig.fill_dir_intensity.xyz));
        }
        if (character) {
            directional += game_directional(
                n, -game_character_fill_travel(camera.view_rows[2].xyz),
                vec3(rig.omni_count.z), true);
        }
        // OURS: the sunless share, as `dx9s.vert`.
        // Bit 128 as `mesh.frag`: the cluster-lit grass.
        vec3 sunless = vec3(1.0);
        // What the sun's shadow takes from `directional`.
        vec3 shadowed = no_directional ? vec3(0.0)
            : rig.key_colour.rgb * rig.key_dir_intensity.w * faces_key - key * faces_key;
        if (no_directional) {
            directional = vec3(0.0);
            sunless = game_sunless_shadow(shade, sun_tint, n, rig.ambient_colour.rgb,
                rig.key_dir_intensity, rig.key_colour.rgb, rig.omni_count.w);
        } else if ((flags & 128) != 0 && game_shadow_mode_is(GAME_SHADOW_BAKED)) {
            directional *= game_cluster_light(v_world.xy);
        }

        vec3 omni = vec3(0.0);
        int omni_count = int(rig.omni_count.x);
        for (int i = 0; i < OMNI_SLOTS; ++i) {
            if (i >= omni_count) {
                break;
            }
            vec3 to_light = rig.omni_pos_far[i].xyz - v_world;
            float d_sq = dot(to_light, to_light);
            if (d_sq <= 0.0) {
                continue;
            }
            float d = sqrt(d_sq);
            float cutoff = rig.omni_pos_far[i].w;
            if (d >= cutoff) {
                continue;
            }
            vec3 l = to_light / d;
            float ndl = max(dot(n, l), 0.0);
            float omni_reference = rig.omni_colour_ref[i].w;
            float atten = omni_reference / max(d, omni_reference);
            omni += rig.omni_colour_ref[i].rgb * (ndl * atten);
        }
        // THE MAP'S LAMPS: the draw's selection, up to 7 over its box in map
        // order, lit PER VERTEX as the client does (`game_vertex_lamps`).
        if (map_light) {
            omni += v_lamps;
        }

        // The screen AO scales the AMBIENT term alone.
        // The sun's shadow on the AMBIENT alone;
        // the lamps and omnis stay whole. `sunless` is exactly 1
        // for every part that takes the sun.
        lit = map_light
            ? game_light_sum(rig.ambient_colour.rgb * sunless * masks.y, directional, omni)
            : rig.ambient_colour.rgb * sunless + directional + clamp(omni, 0.0, 1.0);
        // CHARACTER ZONE (flag bit 256, `GpuMesh::set_character_zone`): the
        // pregame character's own light zone REPLACES the sum above -- the
        // client creates it exclusive of the default zone, so no scene key,
        // ambient or omni reaches it (`light.rs`, `LightRig::zone_key_dir`).
        // Two directionals plus the zone's ambient, saturated; the mod2x
        // wrap-and-square on both when `zone_ambient.w` says so.
        if (zone) {
            bool zone_wrap = rig.zone_ambient.w > 0.5;
            lit = game_light_sum(rig.zone_ambient.rgb,
                game_directional(n, rig.zone_key_dir.xyz, rig.zone_key_colour.rgb, zone_wrap)
                    + game_directional(n, rig.zone_fill_dir.xyz, rig.zone_fill_colour.rgb,
                        zone_wrap),
                vec3(0.0));
        }
        if (GAME_POINT_LIT) {
            stage_twins_on = game_point_light_joins(fires);
            stage_twins[0] = lit;
            stage_twins[1] = lit;
            if (stage_twins_on) {
                vec3 open = map_light
                    ? game_light_sum(rig.ambient_colour.rgb * masks.y, directional + shadowed, omni)
                    : rig.ambient_colour.rgb + directional + shadowed + clamp(omni, 0.0, 1.0);
                stage_twins[1] = game_point_light_day(open);
            }
            // Past the sum's clamp, so a fire keeps its hue on a part the
            // sun lights.
            lit += fires;
        }
        // Flag bit 8 (`GpuMesh::set_character_light`): the skinned
        // mod2x as shipped (`mod2x per layer` OFF): on a mod2x map every agent
        // submodel's light is doubled, not only a 0x22 layer's.
        if ((int(base_and_flag.w + 0.5) & 8) != 0) {
            lit *= 2.0;
            stage_twins[0] *= 2.0;
            stage_twins[1] *= 2.0;
        }
    }

    // Flag bit 32 (`GpuMesh::set_light_after`): lights
    // a foliage card AFTER its layer chain (`m2x * base * GameLightSum`, the
    // chain fed no light), for a chain that never reads DIFFUSE (the grass'
    // SELECTARG1 texture), which would otherwise stay unlit and unshadowed.
    bool light_after = (int(base_and_flag.w + 0.5) & 32) != 0;
    // OURS: the part without the light of fires, and by day, for that light to
    // join it below.
    bool joins = stage_twins_on;
    stage_twins_on = joins && !light_after;
    vec4 staged = run_stages(prog0, prog1, prog2, light_after ? vec4(1.0) : vec4(lit, 1.0),
        vec4(base_and_flag.rgb, 1.0), game_stage_plate_weight());
    vec3 albedo = light_after ? clamp(staged.rgb * lit, 0.0, 1.0) : staged.rgb;
    if (joins) {
        vec3 layers = light_after ? staged.rgb : vec3(1.0);
        // The light past white too, for it to roll off.
        vec3 with = light_after ? staged.rgb * lit : albedo;
        // Flag bit 4096 (`GpuMesh::set_layered`): the passes are multiplied.
        albedo = game_point_light_join(with, layers * stage_twins[0], layers * stage_twins[1], fires,
            (int(base_and_flag.w + 0.5) & 4096) == 0);
        if (light_after) {
            albedo = clamp(albedo, 0.0, 1.0);
        }
    }
    // OURS: flag bit 2048 (`GpuMesh::set_painted`): the daylight is painted
    // into the textures and no light reaches the stages.
    if ((int(base_and_flag.w + 0.5) & 2048) != 0 && rig.painted_light.w > 0.5) {
        vec3 texels = albedo;
        albedo *= rig.painted_light.rgb;
        // The fires' light is not in the stages either and joins here, by the
        // night: by day the paint holds all the light there is. Not in what adds
        // to the picture, a sunbeam.
        if (joins && fog_word < 0.5) {
            vec3 lights = fires * game_point_lights.head.z * game_point_lights.hour.w;
            albedo = game_point_light_join(albedo + texels * lights, albedo,
                texels * game_point_light_day(rig.painted_light.rgb), fires, true);
        }
    }
    float alpha = staged.a;
    // A NEGATIVE opacity: a faded unblended, untested part (`Scene::set_opacity`,
    // the transparent set's alpha is DIFFUSE on an op-0
    // material, so the fade alone, whatever the texture's alpha holds).
    if (extra.x < 0.0) {
        alpha = 1.0;
    }

    float mode = texture_flag.y;
    float reference = texture_flag.z;
    // Under ALPHA_COVERAGE the test's edge is a one-texel ramp of coverage
    // around the reference (the derivative before any discard).
    float coverage = clamp((alpha - reference) / max(fwidth(alpha), 1.0 / 255.0) + 0.5, 0.0, 1.0);
    if (mode > 0.5 && (ALPHA_COVERAGE != 0 ? coverage <= 0.0 : alpha < reference)) {
        discard;
    }
    if (mode < -0.5 && alpha > reference) {
        discard;
    }
    // The cut split: +t keeps the solid
    // half (alpha >= t), -t the OIT edge half (alpha < t); -1 keeps all.
    if (extra.y > 0.0 && alpha < extra.y) {
        discard;
    }
    if (extra.y < 0.0 && -extra.y < 0.999 && alpha >= -extra.y) {
        discard;
    }
    // The client's cluster fade scales the emitted
    // alpha, after the test.
    alpha *= abs(extra.x);
    // The emitted alpha IS the coverage (`mesh.frag`).
    float covered = mode > 0.5 ? coverage : 1.0;
    if (ALPHA_COVERAGE == 1) {
        alpha = covered;
    }
    // A blended pipeline under coverage blends nothing (`mesh::pipeline`): the
    // coverage carries its whole alpha.
    if (ALPHA_COVERAGE == 2) {
        alpha = clamp(covered * alpha, 0.0, 1.0);
    }

    if (base_and_flag.w <= 0.5) {
        emit(albedo, alpha, extra.z);
        return;
    }

    // Per-row FOGCOLOR (`mesh::fog_target`, the client's table): w 0 = haze,
    // else 1 + the row's identity grey, so a fully fogged blended pass adds nothing.
    // A NEGATIVE word (`FogTarget::mesh_word`, row 5 ONE/SRCALPHA) also fogs
    // the alpha toward 1, the half of that row's identity the colour lacks.
    // A word above 2.5 (`UNHAZED_WORD`, 3) is a draw with no haze: the client's
    // fog factor held at 1 (`Scene::set_unhazed`).
    float fog = fog_word > 2.5 ? 1.0 : clamp(v_fog, 0.0, 1.0);
    // OURS (`surface.glsl`): the weather's levels where the
    // sky reaches, before the fog. Off: GAME_SURFACE's bit 0 is 0 and none of
    // this runs.
    vec3 dry = albedo;
    if (weathered) {
        vec3 sn = dot(v_normal, v_normal) > 0.0 ? normalize(v_normal) : vec3(0.0, 0.0, -1.0);
        vec3 sun = rig.key_colour.rgb * rig.key_dir_intensity.w * sun_shadow;
        // The light an albedo takes here: the stage chain's DIFFUSE.
        // An alpha-tested or two-sided part (foliage cards,
        // the grass) darkens wet but takes no sheen, puddle or sky mirror: a
        // card's normal faces sideways, so the Fresnel term washed it pale.
        float gloss = (texture_flag.y != 0.0 || (int(base_and_flag.w + 0.5) & 16) != 0)
            ? 0.0 : 1.0;
        albedo = game_surface_apply(albedo, clamp(lit, 0.0, 1.0), v_world, sn,
            normalize(rig.key_dir_intensity.xyz), sun, haze_far(camera.fog_colour), gloss);
    }
    if (GAME_POINT_LIT) {
        // The wet film has these highlights too: the brighter ones count.
        vec3 sheen = max(albedo - dry, vec3(0.0));
        albedo += max(stage0_alpha * (fire_highlight + sun_highlight) - sheen, vec3(0.0));
    }
    vec3 fog_colour = fog_word > 0.5 ? vec3(fog_word - 1.0)
        : haze_here(camera.fog_colour, camera.fog_params);
    // An unhazed draw keeps its colour exactly (the
    // client's fog factor 1 leaves the fragment as it is); `mix(x, y, 1)`
    // may round `x + (y - x)` one level off `y`.
    vec3 hazed = fog_word > 2.5 ? albedo : mix(fog_colour, albedo, fog);
    if (texture_flag.w < -0.5) {
        alpha = mix(1.0, alpha, fog);
    }
    // OURS: the air's fog at the draw's own depth, by the
    // row's rule (the client's
    // table): a hazed row toward the fog's light, the others toward
    // their identity colour (an additive row toward black); none on an
    // unhazed draw. `T` 1 leaves the fragment exactly as it was. With the
    // froxel volume on, both come from it, as they do for what stands behind.
    if (fog_word < 2.5) {
        float clear = v_air.x;
        vec3 air_in = (fog_word > 0.5 ? fog_colour
                                      : air_light(camera.air_colour, camera.air_sun, v_air.y))
            * (1.0 - clear);
#ifndef GAME_GLOW
        // Not in the glow, whose target has another size.
        if (AIR_DRAW != 0 && camera.air_volume.x > 0.0
            && (draws.d[v_draw].pal.y & AIR_DRAW_BIT) != 0u) {
            vec4 air = air_volume_at(game_air_volume, gl_FragCoord.xy, 1.0 / gl_FragCoord.w,
                                     camera.air_volume);
            clear = air.a;
            air_in = fog_word > 0.5 ? fog_colour * (1.0 - clear) : air.rgb;
        }
#endif
        hazed = hazed * clear + air_in;
        if (texture_flag.w < -0.5) {
            alpha = alpha * clear + (1.0 - clear);
        }
    }
    emit(hazed, alpha, extra.z);
    // SHARED-END fragment
}
