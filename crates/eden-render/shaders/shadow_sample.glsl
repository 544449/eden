// THE SUN-SHADOW RECEIVER -- `eden_render::shadow`'s GLSL half. Nothing is
// decided here; `shadow.rs` carries the numbers and the tests.
//
// Eden's own (OURS): one depth map from the map's sun, a hardware comparison sampler, 3x3 PCF, a
// small receiver bias, a
// fade to lit at the box edge. NOT the client's: the client shades with baked occlusion
// only.
//
// Returns 1.0 = lit, 0.0 = fully shadowed. EVERY failure path of the MAP
// reports no coverage: inactive, outside the box, behind the light. Unknown
// must not paint as dark; `game_sun_light` reads such a point as lit. The
// client's bake is not consulted in DYNAMIC, there or anywhere.
//
// The factor multiplies the SUN term and nothing else -- never the ambient,
// never the stage result (ambient is by definition the light that reaches a
// surface the sun does not).
//
// Include after defining GAME_SHADOW_SET, GAME_SHADOW_PARAMS_BINDING and
// GAME_SHADOW_MAP_BINDING. A fragment stage that also defines
// GAME_SHADOW_DEPTH_BINDING can draw soft edges (`game_soft_tap`).

// `ShadowUniform` in shadow.rs, 576 bytes, std140.
layout(std140, set = GAME_SHADOW_SET, binding = GAME_SHADOW_PARAMS_BINDING)
    uniform GameShadowParams {
    // Per cascade: light clip from (world - origin[c].xyz).
    mat4 view_proj[4];
    // Per cascade: xyz the texel-snapped box centre, world; w its receiver
    // bias in NDC depth (the single map's, scaled like the caster bias).
    vec4 origin[4];
    // Per cascade: x the view depth the next cascade takes over at, y where
    // the blend band toward it starts, zw the cascade's tile offset in the
    // 2x2 atlases (uv).
    vec4 split[4];
    // xyz the eye, world; w the cascade count (0: nothing recorded).
    vec4 cam;
    // xyz the view's forward axis; w one tile's side in the atlas uv.
    vec4 fwd;
    // x the least radius of a soft edge, world units, y what it grows by per
    // unit between a surface and what shades it (0: no soft edges); w: the
    // mode, 0 off, 1 dynamic, 2 baked (`ShadowMode::code`).
    vec4 origin_mode;
    // x: 1 when this frame's map was recorded, z: one texel in a cascade's
    // own uv, w: strength (1 = the sun term fully removed).
    vec4 params;
    // x: PCF taps (1 or 9), y: edge fade slope in 1/uv, z: 2 when this
    // frame wrote the transmittance map (else 0), w:
    // (OURS) the 3x3 taps' spacing in texels, read as max(w, 1) (0 and 1:
    // one texel, as before).
    vec4 params2;
    // The depth prepass's clip from (world - cam.xyz).
    mat4 contact_vp;
    // x 1 when this frame's contact mask was recorded, y relative and z
    // absolute view-depth tolerance of the prepass match, w 1 when
    // its `.z` carries this frame's AO (GTAO).
    vec4 contact;
    // xy the prepass extent in mask texels, z 1 when the frame is larger (a
    // texel is not a pixel then).
    vec4 contact_size;
    // OURS: per cascade, the share of its layer it was
    // drawn into, from the origin (1: the whole layer; 0.5: the far
    // cascades at half resolution). Its uv and texel are the box's, so a
    // tap reads uv * scale and the edge guard counts its own texels.
    vec4 scale;
} game_shadow;

// The cascades, cascade c in layer c.
// Compare LESS_OR_EQUAL, linear (a bilinear of four compares per tap),
// clamp-to-border white.
layout(set = GAME_SHADOW_SET, binding = GAME_SHADOW_MAP_BINDING)
    uniform sampler2DArrayShadow game_shadow_map;

// The mask: (lit 0..1, prepass view depth; 0 = no prepass surface, the
// ambient visibility).
layout(set = GAME_SHADOW_SET, binding = GAME_SHADOW_MAP_BINDING + 1)
    uniform sampler2D game_contact_map;

// The translucent casters' transmittance atlas (rgb, cleared
// white) and their nearest light depth (r, cleared 1), tiled as the map.
// Read only while `params2.z` says this frame wrote them.
#ifdef GAME_SHADOW_TRANS_BINDING
layout(set = GAME_SHADOW_SET, binding = GAME_SHADOW_TRANS_BINDING)
    uniform sampler2D game_trans_map;
layout(set = GAME_SHADOW_SET, binding = GAME_SHADOW_TRANS_BINDING + 1)
    uniform sampler2D game_trans_depth;
#endif

#ifdef GAME_SHADOW_DEPTH_BINDING
#ifndef GAME_SURFACE_DECLARED
#define GAME_SURFACE_DECLARED
layout(constant_id = 21) const int GAME_SURFACE = 0;
#endif
// The cascades again, as plain depth (nearest).
layout(set = GAME_SHADOW_SET, binding = GAME_SHADOW_DEPTH_BINDING)
    uniform sampler2DArray game_shadow_depth;
#endif

// OURS (the AO rule, here on both masks): a
// CHARACTER part the camera prepass did not draw (flag word bit 4 with bit
// 512, `GpuMesh::set_outside_prepass`: a blended cape, hair) reads neither
// screen mask. The masks at its pixels belong to the body just behind it,
// which the depth match cannot tell from a cape a unit or two in front: the
// back's and the arm's contact shadow and AO drew on the cape. The draw's
// main sets it (`game_reads_screen_masks`) before any read; 1 elsewhere.
bool game_screen_masks_on = true;

// Whether a draw with flag word `flags` reads the screen masks.
bool game_reads_screen_masks(int flags) {
    return (flags & 4) == 0 || (flags & 512) == 0;
}

// `world`'s place in the prepass's clip space, the screen masks'.
vec4 game_screen_clip(vec3 world) {
    return game_shadow.contact_vp * vec4(world - game_shadow.cam.xyz, 1.0);
}

// `game_screen_masks` at the clip position `cp`, for the masks that are on.
vec2 game_screen_masks_at(vec4 cp, bool contact_on, bool ao_on) {
    if (cp.w <= 0.0) {
        return vec2(1.0);
    }
    vec2 uv = cp.xy / cp.w * 0.5 + 0.5;
    if (any(lessThan(uv, vec2(0.0))) || any(greaterThanEqual(uv, vec2(1.0)))) {
        return vec2(1.0);
    }
    vec2 st = uv * game_shadow.contact_size.xy - 0.5;
    vec2 b = floor(st);
    vec2 f = st - b;
    ivec2 i0 = ivec2(b);
    ivec2 hi = ivec2(game_shadow.contact_size.xy) - 1;
    float tol = game_shadow.contact.y * cp.w + game_shadow.contact.z;
    int nearest = (f.x >= 0.5 ? 1 : 0) + (f.y >= 0.5 ? 2 : 0);
    if (!contact_on) {
        ivec2 o = ivec2(nearest & 1, nearest >> 1);
        vec3 m = texelFetch(game_contact_map, clamp(i0 + o, ivec2(0), hi), 0).xyz;
        bool held = ao_on && m.y > 0.0 && abs(m.y - cp.w) <= tol;
        return vec2(1.0, held ? clamp(m.z, 0.0, 1.0) : 1.0);
    }
    float ao = 1.0;
    float sum = 0.0;
    float wsum = 0.0;
    for (int k = 0; k < 4; ++k) {
        ivec2 o = ivec2(k & 1, k >> 1);
        vec3 m = texelFetch(game_contact_map, clamp(i0 + o, ivec2(0), hi), 0).xyz;
        float w = (o.x == 1 ? f.x : 1.0 - f.x) * (o.y == 1 ? f.y : 1.0 - f.y);
        if (m.y > 0.0 && abs(m.y - cp.w) <= tol) {
            sum += m.x * w;
            wsum += w;
            if (k == nearest) {
                ao = clamp(m.z, 0.0, 1.0);
            }
        }
    }
    return vec2(wsum > 1e-4 ? clamp(sum / wsum, 0.0, 1.0) : 1.0, ao_on ? ao : 1.0);
}

// The screen masks at `world`: x the contact mask (the sun term's), y the screen
// AO visibility (GTAO, the AMBIENT term's). The contact is a depth-aware 2x2
// bilinear whose taps count only where their prepass depth matches the
// receiver's; the AO is the nearest of those four texels, by the same match. So a
// draw the prepass did not hold keeps the cascades alone and takes no AO, rather
// than the AO of the surface behind it. 1 on every failure path, and for a mask
// the caller does not `want`.
vec2 game_screen_masks(vec3 world, bool want_contact, bool want_ao) {
    bool contact_on = want_contact && game_shadow.contact.x >= 0.5;
    bool ao_on = want_ao && game_shadow.contact.w >= 0.5;
    if (!(contact_on || ao_on) || !game_screen_masks_on) {
        return vec2(1.0);
    }
    return game_screen_masks_at(game_screen_clip(world), contact_on, ao_on);
}

// `origin_mode.w`'s codes, `ShadowMode::code`.
const float GAME_SHADOW_OFF = 0.0;
const float GAME_SHADOW_BAKED = 2.0;

// Whether the mode word is `code` (it is written as an exact float).
bool game_shadow_mode_is(float code) {
    return abs(game_shadow.origin_mode.w - code) < 0.5;
}

// OURS: the 3x3 taps' spacing in texels, `params2.w`
// clamped to at least 1 (the inactive block's 0 reads as 1).
float game_pcf_spacing() {
    return max(game_shadow.params2.w, 1.0);
}

// `world` in cascade c's box as (uv in the
// cascade, ndc z, distance to the box edge in uv). .w < 0: outside the box,
// or within half a texel plus the taps' spacing of its edge (1.5 texels by
// default), where the 3x3 kernel would read the neighbouring tile.
vec4 game_csm_proj(vec3 world, int c) {
    // The light is orthographic (`shadow::fit`): clip w is exactly 1.
    vec3 ndc = (game_shadow.view_proj[c] * vec4(world - game_shadow.origin[c].xyz, 1.0)).xyz;
    // Vulkan's NDC y is already the image's row direction: no D3D-style
    // (0.5, -0.5) flip.
    vec2 uv = ndc.xy * 0.5 + 0.5;
    float edge = min(min(uv.x, 1.0 - uv.x), min(uv.y, 1.0 - uv.y));
    // The guard keeps the outermost tap inside the tile: half a texel plus
    // the taps' spacing (1.5 texels at the default spacing of 1).
    if (ndc.z <= 0.0 || ndc.z >= 1.0
        || edge < (0.5 + game_pcf_spacing()) * game_shadow.params.z / max(game_shadow.scale[c], 1e-3)) {
        edge = -1.0;
    }
    return vec4(uv, ndc.z, edge);
}

// A tap's coordinate in the 2x2 atlas the cascades were drawn into before,
// `atlas` (tile `off`, side `tile`), as cascade c's layer coordinate and
// layer. The atlas expression is kept and taken back EXACTLY: `atlas - off`
// is exact (Sterbenz: the edge guard keeps a tap inside its tile) and the
// scale is a power of two, so the filter sees the very texel position and
// subtexel weights the atlas gave it, 4096 texels over.
vec3 game_csm_layer(vec2 atlas, vec2 off, float tile, int c) {
    precise vec2 uv = (atlas - off) * (tile < 0.75 ? 2.0 : 1.0);
    return vec3(uv, float(c));
}

// The 3x3 PCF (or one tap) on cascade c's layer, with its own bias. The taps
// `game_pcf_spacing()` texels apart (each is already a bilinear of four
// compares, so a fractional spacing is a wider, smooth footprint); `x * 1.0`
// keeps the default spacing's taps where they were.
float game_csm_tap(vec4 p, int c) {
    float zr = p.z - game_shadow.origin[c].w;
    float tile = game_shadow.fwd.w;
    vec2 off = game_shadow.split[c].zw;
    vec2 uv = off + p.xy * game_shadow.scale[c] * tile;
    float t = game_shadow.params.z * tile * game_pcf_spacing();
    if (game_shadow.params2.x > 4.5) {
        float s = 0.0;
        for (int y = -1; y <= 1; ++y) {
            for (int x = -1; x <= 1; ++x) {
                vec2 at = uv + vec2(float(x), float(y)) * t;
                s += texture(game_shadow_map, vec4(game_csm_layer(at, off, tile, c), zr));
            }
        }
        return s * (1.0 / 9.0);
    }
    return texture(game_shadow_map, vec4(game_csm_layer(uv, off, tile, c), zr));
}

#ifdef GAME_SHADOW_DEPTH_BINDING
// OURS: the soft edge of Day and Night's shadows: sharp where a thing stands
// on the ground, wider the farther the shade falls (`ShadowMap::set_soft`).
//
// Source: GWToolbox++ `Windows/GwForever/Shaders/sun_shadow_ps.hlsl` (MIT):
// 8 taps for what is in the way, then a disk of taps for the edge, and the
// bounds of the width.
//
// OURS: the disk. The source turns one of 12 taps by noise and smooths the
// picture afterwards; nothing does here, so any turn shows as a pattern of
// dots. This one stands still: 16 taps on a golden spiral about their own
// middle, the outer 8 last, which reach as far as all of them on every side.
const vec2 GAME_SOFT_DISK[16] = vec2[](
    vec2(.190, .027), vec2(-.213, .234), vec2(.048, -.367), vec2(.298, .398),
    vec2(-.509, -.065), vec2(.508, -.288), vec2(-.152, .643), vec2(-.302, -.581),
    vec2(.698, .277), vec2(-.699, .321), vec2(.357, -.707), vec2(.267, .836),
    vec2(-.752, -.416), vec2(.910, -.170), vec2(-.534, .806), vec2(-.113, -.949));

// OURS: how far off a thing's shade is still looked for as wide as its edge
// falls, world units. The source looks as wide as 4 times the least radius, so
// a wider edge ends in a step on its lit side.
const float GAME_SOFT_HEIGHT = 480.0;

// The normal, of any length and side, of the triangle being shaded; its main
// sets it. 0 stands for a surface that faces the light.
vec3 game_shadow_face = vec3(0.0);

// 1 lit, 0 shadowed at the place `p` in cascade c's box. Lengths are in the
// box's uv.
float game_soft_tap(vec4 p, int c) {
    mat4 vp = game_shadow.view_proj[c];
    // The box's axes: x and y over half its side, z over its depth.
    vec3 right = vec3(vp[0].x, vp[1].x, vp[2].x);
    vec3 up = vec3(vp[0].y, vp[1].y, vp[2].y);
    vec3 along = vec3(vp[0].z, vp[1].z, vp[2].z);
    float uv_per_unit = 0.5 * length(right);
    float depth_per_unit = max(length(along), 1e-9);
    // OURS: how the surface's own depth goes on along the disk, or a slope
    // would lie in its own shade. No steeper than 4 to 1.
    float facing = dot(game_shadow_face, along) / depth_per_unit;
    vec2 slope = vec2(0.0);
    if (abs(facing) > 0.0) {
        vec2 across = vec2(dot(game_shadow_face, right), dot(game_shadow_face, up)) / length(right);
        slope = clamp(-across / facing, -4.0, 4.0) * depth_per_unit / uv_per_unit;
    }
    float z = p.z - game_shadow.origin[c].w;
    float share = game_shadow.scale[c];
    float texel = game_shadow.params.z / max(share, 1e-3);
    // The overcast spreads the taps too: the wider of the two counts.
    float least = max(game_shadow.origin_mode.x * uv_per_unit, texel * game_pcf_spacing());
    // Not past the box (`game_csm_proj`).
    float room = p.w - 0.5 * texel;
    // As far as the edge of what stands GAME_SOFT_HEIGHT away reaches.
    float grown = game_shadow.origin_mode.y * uv_per_unit;
    float search = min(clamp(grown * GAME_SOFT_HEIGHT, least * 4.0, least * 16.0), room);
    float blockers = 0.0;
    float depth = 0.0;
    for (int i = 8; i < 16; ++i) {
        vec2 at = GAME_SOFT_DISK[i] * search;
        float seen = textureLod(game_shadow_depth, vec3((p.xy + at) * share, float(c)), 0.0).r;
        float own = z + dot(slope, at);
        if (seen < own) {
            blockers += 1.0;
            depth += own - seen;
        }
    }
    if (blockers < 0.5) {
        return 1.0;
    }
    float height = depth / blockers / depth_per_unit;
    // No wider than was looked, or the edge would begin with a step.
    float wide = min(max(height * grown, least), search);
    float s = 0.0;
    for (int i = 0; i < 16; ++i) {
        vec2 at = GAME_SOFT_DISK[i] * wide;
        s += texture(game_shadow_map, vec4((p.xy + at) * share, float(c), z + dot(slope, at)));
    }
    return s * (1.0 / 16.0);
}
#endif

// The cascade by view depth, a box miss falling through to the next; `w` the
// blend weight toward c + 1 inside the band before the split. False outside
// every box (or with nothing recorded).
bool game_csm_select(vec3 world, out int c, out vec4 p, out float w) {
    c = 0;
    p = vec4(0.0, 0.0, 0.0, -1.0);
    w = 0.0;
    int n = int(game_shadow.cam.w + 0.5);
    if (game_shadow.params.x < 0.5 || n < 1) {
        return false;
    }
    float vz = dot(world - game_shadow.cam.xyz, game_shadow.fwd.xyz);
    for (int k = 0; k < 3; ++k) {
        if (k + 1 < n && vz > game_shadow.split[k].x) {
            c = k + 1;
        }
    }
    p = game_csm_proj(world, c);
    while (p.w < 0.0 && c + 1 < n) {
        c += 1;
        p = game_csm_proj(world, c);
    }
    if (c + 1 < n) {
        float band = game_shadow.split[c].y;
        w = clamp((vz - band) / max(game_shadow.split[c].x - band, 1.0), 0.0, 1.0);
    }
    return p.w >= 0.0;
}

// Whether `c` is the last cascade (the one whose box edge fades to lit).
bool game_csm_last(int c) {
    return c + 1 >= int(game_shadow.cam.w + 0.5);
}

// A point's place in the cascades: `c` and the point in its box
// (`game_csm_proj`), and inside the blend band the point in the next cascade's
// box with its weight `w` (0: no blend).
struct GameCascade {
    int c;
    vec4 p;
    vec4 next;
    float w;
};

// `game_csm_select`, and the next cascade's box where the two blend.
bool game_csm_pick(vec3 world, out GameCascade at) {
    bool inside = game_csm_select(world, at.c, at.p, at.w);
    at.next = vec4(0.0);
    if (inside && at.w > 0.0) {
        at.next = game_csm_proj(world, at.c + 1);
        if (at.next.w < 0.0) {
            at.w = 0.0;
        }
    }
    return inside;
}

// How much the map covers a picked point: 1, ramping to 0 across the last box's
// outer ~4 % band (the earlier cascades hand over to the next).
float game_csm_coverage(GameCascade at) {
    return game_csm_last(at.c) ? clamp(at.p.w * game_shadow.params2.y, 0.0, 1.0) : 1.0;
}

// The edge of cascade c's shadows at `p`: soft where that is asked for, but in
// the last cascade, whose texels are wider than the softness.
#ifdef GAME_SHADOW_DEPTH_BINDING
float game_csm_edge(vec4 p, int c) {
    if ((GAME_SURFACE & 2) != 0 && game_shadow.origin_mode.y > 0.0 && !game_csm_last(c)) {
        return game_soft_tap(p, c);
    }
    return game_csm_tap(p, c);
}
#else
#define game_csm_edge game_csm_tap
#endif

// The map's visibility at a picked point (1 lit, 0 shadowed, strength NOT
// applied), blended into the next cascade across the band before each split.
float game_csm_visibility(GameCascade at) {
    float s = game_csm_edge(at.p, at.c);
    return at.w > 0.0 ? mix(s, game_csm_edge(at.next, at.c + 1), at.w) : s;
}

#ifdef GAME_SHADOW_TRANS_BINDING
// Cascade c's texel `t` lets its transmittance through only where the receiver
// lies behind that texel's nearest translucent depth.
vec3 game_trans_texel(ivec2 t, ivec2 base, int n, float zr) {
    if (any(lessThan(t, ivec2(0))) || any(greaterThanEqual(t, ivec2(n)))) {
        return vec3(1.0);
    }
    ivec2 at = base + t;
    return zr > texelFetch(game_trans_depth, at, 0).r ? texelFetch(game_trans_map, at, 0).rgb
                                                     : vec3(1.0);
}

// The 2x2 bilinear of `game_trans_texel` on cascade c's tile.
vec3 game_trans_tap(vec4 p, int c) {
    float zr = p.z - game_shadow.origin[c].w;
    int n = int(1.0 / max(game_shadow.params.z, 1e-9) + 0.5);
    // The tile's first texel in the atlas: its uv offset over the atlas side.
    ivec2 base = ivec2(game_shadow.split[c].zw * (float(n) / max(game_shadow.fwd.w, 1e-6)) + 0.5);
    vec2 st = p.xy * game_shadow.scale[c] * float(n) - 0.5;
    vec2 b = floor(st);
    vec2 f = st - b;
    ivec2 i0 = ivec2(b);
    // Nothing translucent before the four texels, as almost everywhere: white.
    float texel = game_shadow.fwd.w / float(n);
    vec4 nearest = textureGather(game_trans_depth, (vec2(base + i0) + 1.0) * texel);
    if (all(lessThanEqual(vec4(zr), nearest))) {
        return vec3(1.0);
    }
    vec3 top = mix(game_trans_texel(i0, base, n, zr), game_trans_texel(i0 + ivec2(1, 0), base, n, zr), f.x);
    vec3 bottom = mix(game_trans_texel(i0 + ivec2(0, 1), base, n, zr),
                      game_trans_texel(i0 + ivec2(1, 1), base, n, zr), f.x);
    return mix(top, bottom, f.y);
}

// The COLOURED light the translucent casters
// in front of a picked point let through (strength NOT applied). 1 unless this
// frame wrote the map (`params2.z` 2).
vec3 game_csm_tint(GameCascade at) {
    if (game_shadow.params2.z < 1.5 || game_shadow_mode_is(GAME_SHADOW_OFF)
        || game_shadow_mode_is(GAME_SHADOW_BAKED)) {
        return vec3(1.0);
    }
    vec3 t = game_trans_tap(at.p, at.c);
    if (at.w > 0.0) {
        t = mix(t, game_trans_tap(at.next, at.c + 1), at.w);
    }
    if (game_csm_last(at.c)) {
        t = mix(vec3(1.0), t, game_csm_coverage(at));
    }
    return clamp(t, 0.0, 1.0);
}
#else
vec3 game_csm_tint(GameCascade at) {
    return vec3(1.0);
}
#endif

// The sun's light at `world`, from one cascade choice: returns the dynamic map's
// shadow (it fades to LIT at the box edge) with the `contact` mask
// (`game_screen_masks`), and the translucent casters' `tint`, a multiplier on the
// sun term beside it. In DYNAMIC this is
// the whole occlusion: the bake is dropped everywhere (kept beyond the map, its
// edge against the map read as a hard cutoff).
float game_sun_light(vec3 world, float contact, out vec3 tint) {
    tint = vec3(1.0);
    float s = 1.0;
    GameCascade at;
    if (game_csm_pick(world, at)) {
        s = mix(1.0, game_csm_visibility(at), game_csm_coverage(at));
        tint = game_csm_tint(at);
    }
    // Min, not a product -- both estimate the same sun. The strength (the
    // setting's times the overcast's) weakens both alike.
    float strength = game_shadow.params.w;
    float light = clamp(min(mix(1.0, s, strength), mix(1.0, contact, strength)), 0.0, 1.0);
    // OURS: the strength counts once for a solid and a translucent caster on one
    // point, or their shadow is darker than either's: light * tint is
    // mix(1, open * tint, strength), `open` the sun past the solid ones.
    // Below 1 the strength leaves light.
    if (strength < 1.0) {
        float open = clamp(min(s, contact), 0.0, 1.0);
        tint = mix(vec3(1.0), tint, strength * open / light);
    }
    return light;
}

// The shadow alone.
float game_sun_shadow(vec3 world) {
    vec3 tint;
    return game_sun_light(world, game_screen_masks(world, true, false).x, tint);
}

// OURS: a part that takes no
// sun (flag word bit 64 / a program with no directional) keeps the share of its
// light a SUN-LIT neighbour with the same normal keeps in the sun's shadow here:
//
//   K    = key colour x intensity x max(N.L_sun, 0)      (the sun it would get)
//   kept = (A + K x shadow x tint) / (A + K)              (A = the ambient)
//   out  = mix(1, kept, strength)                         (strength: rig.omni_count.w)
//
// So the part darkens exactly as much as its sun-lit neighbour at full strength,
// and not at all where the sun would not reach it (K = 0) or with strength 0.
// The caller scales its AMBIENT by `out`, never its lamps or point lights
// (a lamp's light is not the sun's to shadow). `shadow` and `tint` are
// `game_sun_light`'s; where K or the strength is 0 they do not count.
vec3 game_sunless_shadow(float shadow, vec3 tint, vec3 n, vec3 ambient, vec4 key_dir_intensity,
    vec3 key_colour, float strength) {
    if (strength <= 0.0) {
        return vec3(1.0);
    }
    vec3 k = key_colour * key_dir_intensity.w * max(dot(n, key_dir_intensity.xyz), 0.0);
    vec3 whole = ambient + k;
    vec3 shadowed = ambient + k * shadow * tint;
    vec3 kept = vec3(
        whole.r > 0.0 ? shadowed.r / whole.r : 1.0,
        whole.g > 0.0 ? shadowed.g / whole.g : 1.0,
        whole.b > 0.0 ? shadowed.b / whole.b : 1.0);
    return mix(vec3(1.0), clamp(kept, 0.0, 1.0), clamp(strength, 0.0, 1.0));
}

// A texture STAGE's bake (a prop's slot-3 layer): its texel is
// `mix(1, texel, weight)` and the stage's op still runs (`stage_program.glsl`
// `run_stages`). 1 BAKED, 0 OFF and DYNAMIC -- DYNAMIC drops the bake
// everywhere, not only where the sun map covers.
float game_stage_plate_weight() {
    return game_shadow_mode_is(GAME_SHADOW_BAKED) ? 1.0 : 0.0;
}
