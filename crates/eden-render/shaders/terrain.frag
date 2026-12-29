#version 450
#extension GL_GOOGLE_include_directive : require

// The game's ground blend: up to three layers per cell, composited by the
// tiles' own alpha. Layer 0 is the base and its alpha is not read; layers 1 and
// 2 are laid over it, `col = mix(col, layer.rgb, layer.a)`, in that order.
//
// Each layer arrives as the coordinate inside its tile (`v_uv0..2`, 0..1, the
// cell spanning one quarter from texel 8.5 to 119.5) and a slice word
// (`v_slices`, the array slice plus one; 0 = the cell has no such layer, which
// draws nothing). `terrain::texture` chooses them.

// THE SUN'S NORMAL IS READ IN `terrain.vert`, NOT HERE, AND THAT IS THE POINT.
//
// `N·L` is computed PER VERTEX and arrives as `v_sun` below, as in the client.
// Moving the dot here would make Eden's terrain smoother than the client's on a
// 96-unit grid.
//
// The attribute is kept declared because a terrain vertex really does carry a
// normal (after its position) and `terrain.vert` really does pass it on.
layout(location = 0) centroid in vec3 v_normal;
// CENTROID. Under MSAA the terrain shades once per pixel
// at its centre; on a pixel a thin, grazing triangle only partly covers, the
// centre lies outside it and the layer coordinates extrapolate past the cell's
// quarter, into its border or the next quarter: thin dashes along the far
// ground. Centroid interpolates inside the covered
// samples; with one sample it is the centre (no change without MSAA). The
// derivatives below stay those of the same quad. EVERY
// input is at the centroid: with the UVs alone, faint far dots stayed (the
// lightmap's world position, the shiny terms); with all of them, none.
layout(location = 1) centroid in vec2 v_uv0;
layout(location = 2) centroid in vec2 v_uv1;
layout(location = 3) centroid in vec2 v_uv2;
// The game's fog factor, interpolated and UNCLAMPED. 1 = clear, 0 = fully fogged.
layout(location = 4) centroid in float v_fog;
// The fragment's game world position, for the lightmap lookup.
layout(location = 5) centroid in vec3 v_world;
// THE SUN TERM, `saturate(sunColour * max(N.L, 0))`, already clamped by
// `terrain.vert` because the client's is a D3D9 vertex colour, clamped before
// interpolating. See `terrain.vert` for why the clamp is NOT in this stage
// while the fog's is.
layout(location = 6) centroid in vec3 v_sun;
// THE AMBIENT AND LAMP TERM: `saturate(ambient + the chunk's point lights)`,
// clamped per vertex by `terrain.vert` for the same reason.
layout(location = 11) centroid in vec3 v_v1;
// The three layers' slice words, x to z (see the header).
layout(location = 12) flat in uvec3 v_slices;

layout(location = 0) out vec4 out_colour;

// One slice per distinct tile texture, 256 texels square at level 0.
layout(set = 0, binding = 0) uniform sampler2DArray tiles;
const float TERRAIN_TILE_TEXELS = 256.0;

// x: 1.0 to sample the tiles, 0.0 to draw the flat debug colour.
// y: 1.0 to sample layers 1 and 2, 0.0 to sample only layer 0.
//    THE COMPARISON SWITCH IS HERE. Forcing y to 0 renders the base layer alone, so
//    a picture that is claimed to blend can be shown to differ from one that
//    does not -- which is the only way to tell a working blend from a
//    plausible-looking single layer.
layout(push_constant) uniform Push {
    mat4 view_proj;
    vec4 options;
    // The eye in game world space, xyz; w unused. SUBTRACTED FROM EVERY POSITION
    // BEFORE PROJECTION, and `view_proj` is built with the camera already at
    // the origin, so the two together are exactly the old product and are
    // numerically far better. See `terrain.vert`.
    vec4 camera_pos;
    // The patch's lamp word; `terrain.vert` reads it.
    uvec4 lamps;
} push;

// The map's environment, SET 0 BINDING 1 -- the same block `terrain.vert`
// declares. Built on the CPU by `eden_render::light::TerrainEnv` from the
// map's `Environment` chunk. A uniform and not a push constant because the
// two together do not fit 128 bytes; `TerrainEnv`'s docs carry that
// arithmetic.
layout(set = 0, binding = 1) uniform TerrainEnv {
    // The ambient light: the term the sun is added to; occlusion never
    // attenuates it.
    vec4 light_ambient;
    // Diffuse plus ambient light: UNREAD, as the sum is rebuilt per pixel from
    // `sun_colour` and `light_ambient`.
    vec4 light_diffuse_plus_ambient;
    vec4 fog_params;
    vec4 fog_colour;
    // xy: the grid's world origin. zw: chunks per world unit, sign included.
    vec4 lightmap_placement;
    // xy: chunks across and down, which is what turns a chunk coordinate into
    // an array slice index.
    vec4 lightmap_grid;
    // THE SUN. rgb = the sun colour times its intensity, unscaled by elevation
    // and unclamped -- read by `terrain.vert`, which needs it before `N·L`. w =
    // the mod2x scale, 1.0 or 2.0, read HERE.
    vec4 sun_colour;
    // THE SUN DIRECTION, xyz, the client's own (cos a, 0, sin a) and UNFLIPPED;
    // w unused. Read by `terrain.vert` only.
    vec4 sun_direction;
} env;

// THE GAME'S BAKED TERRAIN LIGHTMAP -- one R8_UNORM slice per terrain chunk.
//
// `sampler2DArray` and not a 2D atlas, because the client gives each
// terrain chunk its own 256x256 plate and Eden keeps that one-plate-per-chunk
// shape. `.r` where the client reads `.a`: its plate is a DXT5 alpha block and
// this is a one-byte format, so there is only one channel to read.
layout(set = 0, binding = 2) uniform sampler2DArray lightmap;

// THE SUN SHADOW (`eden_render::shadow`): bindings 3 and 4. Its mode
// word decides which occlusion this pass takes -- the plate above (BAKED, the
// client's) or the shadow map (DYNAMIC, OURS), which ignores the plate
// everywhere -- never both at one point.
#define GAME_SHADOW_SET 0
#define GAME_SHADOW_PARAMS_BINDING 3
#define GAME_SHADOW_MAP_BINDING 4
#define GAME_SHADOW_TRANS_BINDING 6
#define GAME_SHADOW_DEPTH_BINDING 22
#include "shadow_sample.glsl"

// OURS: what the ground draws beyond its light and the weather, 0 for nothing
// (`TERRAIN_EXTRA_CONSTANT_ID`). Bit 0: the light patterns under water. Bit 1:
// the glint of the weather's snow (`snow_glint.glsl`).
layout(constant_id = 24) const int TERRAIN_EXTRA = 0;
#define GAME_SNOW_GLINT ((TERRAIN_EXTRA & 2) != 0)

// The weather's surfaces (`surface.glsl`), bindings 12 (the
// block) and 13 (the occlusion map), and the light of fires
// (`point_light.glsl`), binding 21, which wet ground mirrors.
#define GAME_SURFACE_SET 0
#define GAME_SURFACE_BINDING 12
#define GAME_POINT_LIGHT_SET 0
#define GAME_POINT_LIGHT_BINDING 21
#define GAME_POINT_LEFT_MAP game_contact_map
#include "haze_colour.glsl"
#include "surface.glsl"
#include "point_light.glsl"

// OURS (`terrain/pool.rs`): the terrain's pooling map,
// one texel a grid node (r how far it lies under its surroundings: byte 128
// level, 255 a full hollow, 1 a full rise), and its placement: xy the world
// corner of texel (0, 0), zw uv per world unit. A 1x1 level texel without
// one.
layout(set = 0, binding = 18) uniform sampler2D pool_map;
layout(set = 0, binding = 19) uniform TerrainPool {
    vec4 place;
    // The sea over this ground (`terrain::pass::Sea`): its world z, its clock
    // in seconds, the strength of its light patterns. Written and read only
    // while TERRAIN_EXTRA asks for them.
    vec4 sea;
} terrain_pool;

#include "water_caustics.glsl"

// The plate coordinate for a world position: `(u, v, slice)`, ready to sample.
//
// **The integer part cannot be interpolated, which is why this is computed from
// `v_world` here rather than handed over as a varying.** A chunk index that ramped
// between two slices across a triangle would select neither.
//
// **THE SLICE AND THE UV ARE DERIVED FROM ONE CLAMPED COORDINATE, and that is the
// fix for a real defect.** Clamping only the slice while the UV was
// `fract()` of the UNCLAMPED coordinate made the two disagree off the grid: a
// chunk-space `-0.03` selected slice 0 with `u = 0.97` -- the FAR edge of the near
// chunk -- and a coordinate of exactly `chunks_x`, which the map's last vertex
// column hits whenever `dim_x` is a multiple of 32, selected the last slice with
// `u = 0`, the NEAR edge of the far chunk. It read the right chunk at the wrong
// texel, which is a seam one chunk wide along two edges of every such map.
//
// Clamping to `[0, grid]` and then taking the slice as `min(floor, grid - 1)`
// keeps `uv = coord - slice` inside `[0, 1]` at both ends: below the grid it is
// the near edge, at or past it the far edge.
//
// ⚠ The clamp is against `lightmap_grid`, a uniform the CALLER sets, not against
// the bound array's real depth. A `with_lightmap` shape that disagrees with
// `set_lightmap`'s array samples the wrong slice silently -- the GPU clamps the
// layer, so it is wrong texels rather than undefined behaviour, and nothing ties
// the two calls together. `eden_render::terrain::pass` owns that pairing.
vec3 plate_coord(vec2 world) {
    vec2 grid = max(env.lightmap_grid.xy, vec2(1.0));
    vec2 coord = clamp(
        (world - env.lightmap_placement.xy) * env.lightmap_placement.zw,
        vec2(0.0),
        grid
    );
    vec2 chunk = min(floor(coord), grid - vec2(1.0));
    return vec3(coord - chunk, chunk.y * grid.x + chunk.x);
}

// Terrain shiny (`terrain/shiny.rs`).
layout(location = 7) centroid in vec4 v_shiny_t1;
layout(location = 8) centroid in vec4 v_shiny_t2;
layout(location = 9) centroid in vec4 v_shiny_t3;
layout(location = 10) centroid in float v_shiny_d0;
layout(set = 0, binding = 8) uniform TerrainShiny {
    vec4 params;
    vec4 opt;
} shiny;
// Every cube the chunks name, six faces each (+X, -X, +Y, -Y, +Z, -Z).
layout(set = 0, binding = 9) uniform sampler2DArray shiny_cubes;
layout(set = 0, binding = 10) uniform sampler2D shiny_bump;
layout(std430, set = 0, binding = 11) readonly buffer ShinyChunks {
    int cube[];
} shiny_chunks;

// A cube lookup of direction `r` in cube `index`: the face and its (s, t) by
// the cube-map rule a samplerCube applies (largest axis; Vulkan = D3D).
vec3 sample_cube(int index, vec3 r) {
    vec3 a = abs(r);
    float face;
    vec2 st;
    float ma;
    if (a.x >= a.y && a.x >= a.z) {
        ma = a.x;
        face = r.x >= 0.0 ? 0.0 : 1.0;
        st = r.x >= 0.0 ? vec2(-r.z, -r.y) : vec2(r.z, -r.y);
    } else if (a.y >= a.z) {
        ma = a.y;
        face = r.y >= 0.0 ? 2.0 : 3.0;
        st = r.y >= 0.0 ? vec2(r.x, r.z) : vec2(r.x, -r.z);
    } else {
        ma = a.z;
        face = r.z >= 0.0 ? 4.0 : 5.0;
        st = r.z >= 0.0 ? vec2(r.x, -r.y) : vec2(-r.x, -r.y);
    }
    vec2 uv = st / max(ma, 1e-12) * 0.5 + 0.5;
    return texture(shiny_cubes, vec3(uv, float(index) * 6.0 + face)).rgb;
}

// The pass-1 colour: cube(R) times the ramp. The interpolated eye vector is
// reflected about the UNNORMALISED bump normal, with a division by N.N.
vec3 shiny_gloss(int cube) {
    vec3 r = v_shiny_t1.xyz;
    if (shiny.opt.y > 0.5) {
        vec3 n = shiny.opt.z > 0.5 ? texture(shiny_bump, v_world.xy * shiny.params.z).rgb
                                   : vec3(0.0, 0.0, 1.0);
        n = n * 2.0 - 1.0;
        vec3 np = vec3(dot(v_shiny_t1.xyz, n), dot(v_shiny_t2.xyz, n), dot(v_shiny_t3.xyz, n));
        vec3 e = vec3(v_shiny_t1.w, v_shiny_t2.w, v_shiny_t3.w);
        r = 2.0 * np * dot(np, e) / max(dot(np, np), 1e-12) - e;
    }
    return sample_cube(cube, r) * v_shiny_d0;
}

// A layer slot the cell does not use: grey with alpha 0, so laid over the
// layers below it changes nothing.
const vec4 TERRAIN_NO_LAYER = vec4(0.5, 0.5, 0.5, 0.0);

// One layer of the ground at `uv` (inside its tile, 0..1), slice word `word`.
// Sampled even for an unused slot so the implicit derivatives stay in uniform
// control flow. They are the triangle's own, and every cell spans 111/256 of a
// tile, so the mip level runs on smoothly from cell to cell.
vec4 terrain_layer(vec2 uv, uint word) {
    vec4 texel = texture(tiles, vec3(uv, float(max(word, 1u) - 1u)));
    return word == 0u ? TERRAIN_NO_LAYER : texel;
}

// OURS: the ground's own texture read as height, for the wet
// film's bump and the wet gloss's cap (`surface.glsl`). Two extra taps of the
// layer that shows most here, one texel along each of its tile's axes; the
// luma's rise per texel is carried into world units through the screen
// Jacobians (a turned layer's axes run backwards), and fades as a texel falls under
// ~1 pixel. Roughness: the client's shiny chunks (authored gloss) are smooth;
// elsewhere the texel-to-texel contrast decides (busy = rough). `game_px` is
// set before. Must run in uniform control flow (derivatives).
void terrain_relief(vec4 l0, vec4 l1, vec4 l2) {
    vec2 dwx = dFdx(v_world.xy), dwy = dFdy(v_world.xy);
    vec2 ux0 = dFdx(v_uv0), uy0 = dFdy(v_uv0);
    vec2 ux1 = dFdx(v_uv1), uy1 = dFdy(v_uv1);
    vec2 ux2 = dFdx(v_uv2), uy2 = dFdy(v_uv2);
    game_albedo_slope = vec2(0.0);
    game_rough = 0.0;
    if (push.options.x < 0.5) {
        return;
    }
    float a1 = push.options.y > 0.5 ? l1.a : 0.0;
    float a2 = push.options.y > 0.5 ? l2.a : 0.0;
    float w0 = (1.0 - a1) * (1.0 - a2), w1 = a1 * (1.0 - a2), w2 = a2;
    vec2 uv = v_uv0, ux = ux0, uy = uy0;
    uint word = v_slices.x;
    vec4 c = l0;
    if (w1 > w0 && w1 >= w2) {
        uv = v_uv1; ux = ux1; uy = uy1; c = l1; word = v_slices.y;
    } else if (w2 > w0 && w2 > w1) {
        uv = v_uv2; ux = ux2; uy = uy2; c = l2; word = v_slices.z;
    }
    if (word == 0u) {
        return;
    }
    float slice = float(word - 1u);
    float texel = 1.0 / TERRAIN_TILE_TEXELS;
    vec3 luma = vec3(0.299, 0.587, 0.114);
    float h0 = dot(c.rgb, luma);
    float hu = dot(textureGrad(tiles, vec3(uv + vec2(texel, 0.0), slice), ux, uy).rgb, luma);
    float hv = dot(textureGrad(tiles, vec3(uv + vec2(0.0, texel), slice), ux, uy).rgb, luma);
    vec2 per_texel = vec2(hu - h0, hv - h0);
    // Roughness from the contrast; a shiny chunk is smooth.
    game_rough = smoothstep(GLOSS_ROUGH_LO, GLOSS_ROUGH_HI, 0.5 * (abs(per_texel.x) + abs(per_texel.y)));
    if (shiny.opt.x > 0.5 && shiny_chunks.cube[int(plate_coord(v_world.xy).z + 0.5)] >= 0) {
        game_rough = 0.0;
    }
    // d(luma)/d(uv), then to world: uv = J_uv · screen, world = J_w · screen.
    mat2 j_uv = mat2(ux, uy);
    mat2 j_w = mat2(dwx, dwy);
    float det = determinant(j_w);
    if (abs(det) < 1e-12) {
        return;
    }
    mat2 m = j_uv * inverse(j_w);
    vec2 slope = transpose(m) * (per_texel * TERRAIN_TILE_TEXELS);
    // Texels per world unit (`m`, the layer's d(uv)/d(world), is the same on
    // every triangle of a cell) times the smooth footprint `game_px`. The
    // screen derivatives of `uv` are each triangle's own, and a fade read
    // through them stepped along the triangles' edges.
    float texels_per_px = max(length(m[0]), length(m[1])) * TERRAIN_TILE_TEXELS * game_px;
    // OURS: the slope fade.
    float fade = 1.0 - smoothstep(0.75, 1.5, texels_per_px);
    float len = length(slope);
    game_albedo_slope = (len > 1.0 ? slope / len : slope) * fade;
}

// 1 in the water reflection's pipeline, the only pass with a clip plane
// (`TERRAIN_CLIP_CONSTANT_ID`): elsewhere no `discard` is left, so the depth
// can be written before this stage runs.
layout(constant_id = 22) const int TERRAIN_CLIP = 0;

// OURS (a saving, the picture unchanged): whether this frame's camera prepass
// put a surface in front of this ground pixel and its eight neighbours, so the
// weather's work here would be drawn over. The neighbours too because the
// prepass and the scene rasterise an edge pixel differently. The main view
// only: the prepass is the main camera's, pixel for pixel (drawn at the same
// extent, from the corner; a frame larger than the prepass is not asked), and
// the water reflection is another view. Four
// gathers of the prepass depth (`.y`, 0 where nothing was drawn) cover the 3x3.
bool terrain_covered() {
    if (TERRAIN_CLIP != 0 || game_shadow.contact.x < 0.5 || game_shadow.contact_size.z > 0.5
        || any(greaterThanEqual(gl_FragCoord.xy + 1.0, game_shadow.contact_size.xy))) {
        return false;
    }
    float own = 1.0 / gl_FragCoord.w;
    float front = own - game_shadow.contact.y * own - game_shadow.contact.z;
    vec2 texel = 1.0 / vec2(textureSize(game_contact_map, 0));
    vec2 at = floor(gl_FragCoord.xy);
    vec4 g0 = textureGather(game_contact_map, at * texel, 1);
    vec4 g1 = textureGather(game_contact_map, (at + vec2(1.0, 0.0)) * texel, 1);
    vec4 g2 = textureGather(game_contact_map, (at + vec2(0.0, 1.0)) * texel, 1);
    vec4 g3 = textureGather(game_contact_map, (at + vec2(1.0, 1.0)) * texel, 1);
    vec4 lo = min(min(g0, g1), min(g2, g3));
    vec4 hi = max(max(g0, g1), max(g2, g3));
    return min(min(lo.x, lo.y), min(lo.z, lo.w)) > 0.0
        && max(max(hi.x, hi.y), max(hi.z, hi.w)) < front;
}

void main() {
    // The water reflection's clip plane (`camera_pos.w`, +inf
    // elsewhere): the client's water render-to-texture sets `{0, 0, -1, sea + 1}`, so
    // ground below the sea (the game's up is -Z: a larger z) is not reflected.
    if (TERRAIN_CLIP != 0 && v_world.z > push.camera_pos.w) {
        discard;
    }
    if ((GAME_SURFACE & 2) != 0) {
        game_shadow_face = cross(dFdx(v_world), dFdy(v_world));
    }
    vec3 base;
    // The three layers' texels, kept for the wet bump.
    vec4 layer0 = vec4(0.0), layer1 = vec4(0.0), layer2 = vec4(0.0);
    if (push.options.x > 0.5) {
        layer0 = terrain_layer(v_uv0, v_slices.x);
        if (push.options.y > 0.5) {
            layer1 = terrain_layer(v_uv1, v_slices.y);
            layer2 = terrain_layer(v_uv2, v_slices.z);
        }
        base = mix(layer0.rgb, layer1.rgb, layer1.a);
        base = mix(base, layer2.rgb, layer2.a);
    } else {
        base = vec3(0.55, 0.58, 0.48);
    }

    // ================= THE MAP'S OWN SUN =======================================
    //
    // The client's terrain light: the sun per vertex, attenuated by the plate,
    // plus the ambient, times the albedo, with `x2` only when mod2x is on.
    //
    //     v0  = saturate(sun * max(N.L, 0)) * (1 - occl)
    //     s   = v0 + saturate(ambient)
    //     out = saturate(m2x * albedo * (m2x > 1.5 ? s : saturate(s)))
    //
    // **WHERE THE `saturate`s COME FROM, because they are not decoration.** `v0`
    // and `v1` are D3D9 VERTEX COLOURS, and D3D9 clamps those to `[0, 1]` before
    // interpolating; the pixel output clamps again. This writes those hardware clamps out by hand.
    // `v_sun` arrives pre-clamped from `terrain.vert` for exactly that reason -- see there for why
    // that is not the mistake `v_fog` avoids.
    //
    // With the sun shadow (`shd`, OURS) and the map's point lights (`mapL`)
    // the sun term would read `saturate(sun * ndl * shd + mapL) * (1 - occl)`.
    // `mapL` is dropped (`mapL = 0`); `shd` is the sun shadow's and is applied
    // below.
    //
    // **ON FLAT GROUND THIS IS THE OLD PICTURE, and that is checkable.** A flat
    // cell's normal is `(0, 0, -1)` -- up is `-Z` -- so `N.L` is exactly `sin a`,
    // which is the `dir.z` the old lerp scaled by. And `saturate(a) + saturate(b)`
    // clamped equals `saturate(a + b)` for non-negative `a` and `b`, so even the
    // clamp positions agree. `tests/terrain_n_dot_l_lighting.rs` asserts both
    // halves: a flat grid must come back at the OLD lerp's value, and a tilted
    // one must change when only the sun's AZIMUTH changes -- which the old lerp,
    // which read `dir.z` alone, could not do.
    //
    // `env.light_diffuse_plus_ambient` is the two-constant lerp's second
    // constant and is now UNREAD. It stays in the block because it is still
    // correct, and `light.rs` documents it as such.
    //
    // ---- THE PLATE, AND WHY IT MULTIPLIES INTO THE SUN ALONE ----
    //
    // The client does not lerp between a lit and a shadowed colour: `(1 -
    // lm.a)` multiplies `v0` and `v1` is added whole, so occlusion attenuates
    // the SUN and leaves the ambient alone -- which is what ambient means: the
    // light that reaches a surface the sun does not.
    //
    // **So NO INVERSION IS NEEDED.** OURS: Eden's plate stores INTENSITY -- the bake's
    // own output -- where the client stores occlusion, because the client's DXT5
    // encode complements both alpha endpoints on the way into the texture and Eden
    // does not compress. `intensity` IS `(1 - occl)` and multiplies straight into the
    // sun term. `eden_render::terrain::lightmap::LightmapPlate::occlusion` is the CPU
    // path's single inversion and is deliberately NOT what this reproduces.
    //
    // `.r` where the client reads `.a`: its plate is a DXT5 alpha block and
    // Eden's is `R8_UNORM`. Same scalar, the only channel a one-byte format has.
    //
    // THE SLICE AND THE UV COME FROM ONE MULTIPLY-ADD. The client's set 3 is
    // `u = (X - chunkX0)/3072, v = (chunkY1 - Y)/3072`; at map scale that is
    // chunk-space, whose integer part IS the chunk index and whose fraction is
    // the chunk-local UV. The V flip rides in the sign of `zw`, which the caller
    // derives from the same `GridPlacement` the mesh was built with -- flipping
    // again here would double it and put the relief on the wrong half of the map,
    // which still looks like terrain.
    //
    // Binding 2 can pass every offscreen test and still fail
    // `DescriptorSet::new` on the WINDOWED device; `eden_cli::map_frame::error_chain`
    // walks `.source()` so the map frame's message names the cause.
    //
    // A chunk with no plate binds the 1x1 fully-lit fallback, which samples 255
    // everywhere, so `plate == 1` and the ground draws as it did with no sampler
    // at all.
    //
    // ---- WHICH OCCLUSION (DYNAMIC is OURS) ----
    //
    // BAKED keeps the plate (the client's picture). DYNAMIC takes the shadow
    // map and ignores the plate everywhere, the same sum with the plate off:
    // `v0 = saturate(sun * ndl * shd + mapL) * (1 - occl)` with occl = 0; past
    // the map's reach the ground is lit (`game_sun_light`). So the plate is
    // read in BAKED only. `shd` multiplies the per-vertex clamped sun, not the
    // unclamped product -- they differ only inside a PCF edge on an over-bright
    // sun. OFF draws neither.
    bool baked = game_shadow_mode_is(GAME_SHADOW_BAKED);
    bool mapped = !baked && !game_shadow_mode_is(GAME_SHADOW_OFF);
    vec2 masks = game_screen_masks(v_world, mapped, true);
    float occl = 1.0;
    vec3 sun_tint = vec3(1.0);
    if (baked) {
        occl = texture(lightmap, plate_coord(v_world.xy)).r;
    } else if (mapped) {
        occl = game_sun_light(v_world, masks.x, sun_tint);
    }

    // OURS: the light of fires, on top of the map's own lamps. It fills the
    // shadow map's shadow; the client's plate stays as it is.
    float shade = occl;
    vec3 fires = vec3(0.0);
    if (GAME_POINT_LIT) {
        vec3 up = dot(v_normal, v_normal) > 0.0 ? normalize(v_normal) : vec3(0.0, 0.0, -1.0);
        fires = game_point_light(v_world, up, false);
        if (mapped) {
            float share = game_point_light_share(fires);
            shade = mix(occl, 1.0, share);
            sun_tint = mix(sun_tint, vec3(1.0), share);
        }
    }

    // `sun * tint * ndl * shd`.
    vec3 v0 = v_sun * sun_tint * shade;
    if ((TERRAIN_EXTRA & 1) != 0) {
        vec2 px = fwidth(v_world.xy);
        vec3 travel = env.sun_direction.xyz * (env.sun_direction.z < 0.0 ? -1.0 : 1.0);
        v0 *= water_caustics(v_world, terrain_pool.sea.xyz, travel, max(px.x, px.y));
    }
    // OURS: the screen AO scales the ambient.
    // `v_v1` is `saturate(ambient + the chunk's lamps)`, per vertex.
    vec3 s = v0 + v_v1 * masks.y;
    // `env.sun_colour.w` is the mod2x scale, 1.0 or 2.0, from the map's
    // `MapParameters::flags & 0x20`. **1.0 is the identity of both the multiply
    // and this predicate**, so a caller that never set it draws the un-doubled
    // ground -- see `light.rs`, which refuses a `0 == unset` encoding.
    float m2x = env.sun_colour.w;
    // With mod2x the client's pixel program writes `2·T·s` unclamped, fogs it, and
    // the colour target clamps after: `late` keeps `lit` raw until after the fog.
    vec3 light_sum = m2x > 1.5 ? s : clamp(s, 0.0, 1.0);
    vec3 own = light_sum;
    if (GAME_POINT_LIT) {
        // Past the clamp, so a fire keeps its hue on ground the sun lights.
        light_sum += fires;
    }
    vec3 lit = m2x * base * light_sum;
    if (game_point_light_joins(fires)) {
        vec3 open = v_sun + v_v1 * masks.y;
        open = m2x > 1.5 ? open : clamp(open, 0.0, 1.0);
        lit = game_point_light_join(lit, m2x * base * own,
            m2x * base * game_point_light_day(open), fires, true);
    }
    bool late = m2x > 1.5;
    if (!late) {
        lit = clamp(lit, 0.0, 1.0);
    }

    // THE GAME'S FOG -- "haze". The blend is the client's own:
    //
    //     colour = mix(fog colour, colour, clamp(fog, 0.0, 1.0))
    //
    // so the convention is **1 = clear, 0 = fully fogged** -- the opposite way
    // round from the "fog amount" most engines carry, and mixing the operands
    // the wrong way makes near geometry the foggiest thing on screen.
    //
    // THE COLOUR IS THE SKY'S. `env.fog_colour` is the same `haze`
    // colour the sky shell's bottom rim fades to, handed to both passes from
    // one `MapSky::haze_color`. The client guarantees there is no seam at the horizon
    // by construction; sourcing the two separately would break that. If a line
    // ever appears where the ground meets the sky, this is the first thing to
    // check.
    //
    // Clamped HERE and not in the vertex stage: clamping a varying clamps the
    // endpoints and then interpolates, which is a different function.
    //
    // No branch for "this map has no fog": `TerrainEnv` encodes that as
    // `fog_params = (0, 1)`, so `v_fog` is 1 everywhere and the mix returns
    // `lit` untouched. The client too holds the factor at 1 rather than
    // dropping the term. OURS (`surface.glsl`): the weather's levels where the
    // sky reaches, before the fog. The sun's to-light is its travel turned up
    // (the shadow fit's downward travel), its colour shadowed as `v0`. Off:
    // GAME_SURFACE's bit 0 is 0 and none of this runs; nor where a surface the
    // prepass drew covers the ground (`terrain_covered`).
    if ((GAME_SURFACE & 1) != 0 && game_surface_live() && !terrain_covered()) {
        vec3 sn = dot(v_normal, v_normal) > 0.0 ? normalize(v_normal) : vec3(0.0, 0.0, -1.0);
        vec3 travel = env.sun_direction.xyz * (env.sun_direction.z < 0.0 ? -1.0 : 1.0);
        vec3 to_sun = dot(travel, travel) > 0.0 ? -normalize(travel) : vec3(0.0, 0.0, -1.0);
        // The light an albedo takes here: the light sum, with its mod2x.
        vec3 light = clamp(m2x * light_sum, 0.0, 1.0);
        // The footprint first: the relief's fade reads it.
        game_footprint_smooth(v_world, sn);
        // The relief and the pools feed the wet film only.
        if (game_surface.terms.x > 0.0) {
            terrain_relief(layer0, layer1, layer2);
            game_low = (textureLod(pool_map, (v_world.xy - terrain_pool.place.xy) * terrain_pool.place.zw, 0.0).r
                * 255.0 - 128.0) / 127.0;
        }
        if (GAME_SNOW_GLINT) {
            game_glint_px = mat2(dFdx(v_world.xy), dFdy(v_world.xy));
            // The map's shadow without the strength it is drawn at.
            float open = mapped
                ? clamp(1.0 - (1.0 - occl) / max(game_shadow.params.w, 1e-3), 0.0, 1.0)
                : occl;
            game_glint_sun = vec4(to_sun, open);
        }
        // The weather path keeps its clamp before the fog, as it was.
        lit = game_surface_apply(clamp(lit, 0.0, 1.0), light, v_world, sn, to_sun,
            env.sun_colour.rgb * occl, haze_far(env.fog_colour), 1.0);
        late = false;
    }
    vec3 hazed = mix(haze_here(env.fog_colour, env.fog_params), lit, clamp(v_fog, 0.0, 1.0));
    if (late) {
        hazed = clamp(hazed, 0.0, 1.0);
    }

    // The shiny chunk's additive pass, extinguished by the fog factor
    // (the rule for every ONE/ONE row). A chunk the client kept on the
    // normal material names no cube.
    if (shiny.opt.x > 0.5) {
        int cube = shiny_chunks.cube[int(plate_coord(v_world.xy).z + 0.5)];
        if (cube >= 0) {
            hazed += shiny_gloss(cube) * clamp(v_fog, 0.0, 1.0);
        }
    }

    out_colour = vec4(hazed, 1.0);
}
