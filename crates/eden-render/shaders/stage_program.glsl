// The texture-stage uber-shader: one game pass's stage chain, interpreted from
// a 12-word record (`mesh/stage_program.rs` `StageProgram::words` has the
// layout). Included by `mesh_bindless.frag` (and `particle.frag`); the includer defines
// `vec4 stage_sample(uint slot, vec2 uv, float bias)`, the stage texcoord inputs
// (`v_uv`, `v_uv12`, `v_uv3_refl`, `v_cam`) and the `stage_table` buffer
// before the include.
//
// Formulas: the game's texture-stage combine. Colour
// first, then alpha; CURRENT at stage 0 is DIFFUSE. No per-stage saturate
// unless header bit 24 asks for the D3D9 0-1 clamp (`StageClamp`,
// `EDEN_STAGE_CLAMP=1`).

// OURS: the record's packing and the op numbering below are Eden's.
// Header word: `StageProgram::words` in `mesh/stage_program.rs` (`STAGE_BITS`,
// `HEADER_PRESENT_SHIFT`, `HEADER_PLATE_SHIFT`, `HEADER_SATURATE_SHIFT`;
// `the_glsl_header_layout_matches` pins them).
const uint PROGRAM_STAGE_BITS = 127u;
const uint PROGRAM_PRESENT_SHIFT = 8u;
const uint PROGRAM_PLATE_SHIFT = 16u;
const uint PROGRAM_SATURATE_SHIFT = 24u;

// Op codes: `TssOp::code` in `mesh/stage_program.rs` (a test pins them):
// Eden's numbering of the D3DTEXTUREOP set, not D3D's values.
const uint TSS_SELECTARG1 = 0u;
const uint TSS_SELECTARG2 = 1u;
const uint TSS_MODULATE = 2u;
const uint TSS_MODULATE2X = 3u;
const uint TSS_ADD = 4u;
const uint TSS_ADDSMOOTH = 5u;
const uint TSS_BLENDTEXTUREALPHA = 6u;
const uint TSS_BLENDTEXTUREALPHAPM = 7u;
const uint TSS_BLENDCURRENTALPHA = 8u;
const uint TSS_MODULATEALPHA_ADDCOLOR = 9u;

// Argument: bits 0-1 source (0 TEXTURE, 1 CURRENT, 2 DIFFUSE, 3 TFACTOR),
// bit 2 complement.
vec4 tss_arg(uint a, vec4 tex, vec4 cur, vec4 diffuse, vec4 tfactor) {
    uint src = a & 3u;
    vec4 v = src == 0u ? tex : (src == 1u ? cur : (src == 2u ? diffuse : tfactor));
    return (a & 4u) != 0u ? vec4(1.0) - v : v;
}

vec3 tss_colour(uint op, vec4 a1, vec4 a2, float tex_a, float cur_a) {
    switch (op) {
    case TSS_SELECTARG1: return a1.rgb;
    case TSS_SELECTARG2: return a2.rgb;
    case TSS_MODULATE: return a1.rgb * a2.rgb;
    case TSS_MODULATE2X: return 2.0 * a1.rgb * a2.rgb;
    case TSS_ADD: return a1.rgb + a2.rgb;
    case TSS_ADDSMOOTH: return a1.rgb + a2.rgb * (1.0 - a1.rgb);
    case TSS_BLENDTEXTUREALPHA: return mix(a2.rgb, a1.rgb, tex_a);
    case TSS_BLENDTEXTUREALPHAPM: return a1.rgb + a2.rgb * (1.0 - tex_a);
    case TSS_BLENDCURRENTALPHA: return mix(a2.rgb, a1.rgb, cur_a);
    default: return a1.rgb + a1.a * a2.rgb; // MODULATEALPHA_ADDCOLOR
    }
}

float tss_alpha(uint op, float a1, float a2, float tex_a, float cur_a) {
    switch (op) {
    case TSS_SELECTARG1: return a1;
    case TSS_SELECTARG2: return a2;
    case TSS_MODULATE: return a1 * a2;
    case TSS_MODULATE2X: return 2.0 * a1 * a2;
    case TSS_ADD: return a1 + a2;
    case TSS_ADDSMOOTH: return a1 + a2 * (1.0 - a1);
    case TSS_BLENDTEXTUREALPHA: return mix(a2, a1, tex_a);
    case TSS_BLENDTEXTUREALPHAPM: return a1 + a2 * (1.0 - tex_a);
    case TSS_BLENDCURRENTALPHA: return mix(a2, a1, cur_a);
    default: return a1 + a1 * a2; // MODULATEALPHA_ADDCOLOR, arg1 read as .a
    }
}

// A stage's texcoord by its 3-bit code (`StageTexCoord::code`): UV sets 0-3,
// then camera-space position.xy (-1), normal.xy (-2), the sphere-map
// reflection uv (-3). The vertex stage computes them.
vec2 stage_uv(uint code) {
    switch (code) {
    case 0u: return v_uv;
    case 1u: return v_uv12.xy;
    case 2u: return v_uv12.zw;
    case 3u: return v_uv3_refl.xy;
    case 4u: return v_cam.xy;
    case 5u: return v_cam.zw;
    case 6u: return v_uv3_refl.zw;
    // 7: the raw reflection, (R.x, R.y), undoing the vertex stage's bias
    // (`StageTexCoord::CameraReflectionRaw`).
    default: return vec2(2.0 * v_uv3_refl.z - 1.0, 1.0 - 2.0 * v_uv3_refl.w);
    }
}

// Stage word bit 31: the client's sphere-map remap on a
// generated -1/-2 coordinate, `u = 0.5 x + 0.5`, `v = -0.5 y + 0.5`: the remap
// a layered generated layer without TRANSFORM gets
// (`StageTexCoord::*Remapped`).
const uint STAGE_REMAP_SHIFT = 31u;

vec2 stage_uv_remap(uint w, vec2 uv) {
    return ((w >> STAGE_REMAP_SHIFT) & 1u) != 0u
        ? vec2(0.5 * uv.x + 0.5, -0.5 * uv.y + 0.5)
        : uv;
}

// Stage word bits 26-28: 1 + the stage's UV transform in the record's block
// (`uv_transform_block` in `mesh/stage_program.rs`), 0 = none.
const uint STAGE_UV_XFORM_SHIFT = 26u;

// Stage word bits 29-30: the stage's sampler address code (`address_code`:
// bit 0 clamps U, bit 1 V; game texFlags 0x80 / 0x100). An includer that
// defines GAME_STAGE_ADDRESS samples through
// `stage_sample(uint slot, uint address, vec2 uv, float bias)`; the others
// bind one sampler per slot (or per batch) and ignore it.
const uint STAGE_ADDRESS_SHIFT = 29u;

// Record word 10 (`p2.z`): the stages' MIPMAPLODBIAS (`StageProgram::
// with_stage_tex_flags`, texFlags 0x8000 / 0x4000, `anisotropy::
// stage_sampling`): bit i = stage i at -0.5, bit 8 + i = +0.5. Added to the
// implicit LOD as D3D's sampler bias is; the stages share their samplers.
const uint STAGE_BIAS_PLUS_SHIFT = 8u;

float stage_lod_bias(uint bias, uint i) {
    return ((bias >> i) & 1u) != 0u ? -0.5
        : ((bias >> (STAGE_BIAS_PLUS_SHIFT + i)) & 1u) != 0u ? 0.5
        : 0.0;
}

vec4 stage_texel(uint w, uint slot, vec2 uv, float bias) {
#ifdef GAME_STAGE_ADDRESS
    return stage_sample(slot, (w >> STAGE_ADDRESS_SHIFT) & 3u, uv, bias);
#else
    return stage_sample(slot, uv, bias);
#endif
}

// The game's 2-component texture transform:
// u' = _11 u + _12 v + _14, v' = _21 u + _22 v + _24.
// Applied to the interpolated UV, which equals a per-vertex product: an
// affine map commutes with the interpolation. `block` is the
// record's word 9, the block's first stage-table row; two rows per affine.
vec2 stage_uv_xform(uint w, uint block, vec2 uv) {
    uint k = (w >> STAGE_UV_XFORM_SHIFT) & 7u;
    if (k == 0u) {
        return uv;
    }
    uint at = block + 2u * (k - 1u);
    vec3 r0 = uintBitsToFloat(stage_table.w[at].xyz);
    vec3 r1 = uintBitsToFloat(stage_table.w[at + 1u].xyz);
    return vec2(r0.x * uv.x + r0.y * uv.y + r0.z, r1.x * uv.x + r1.y * uv.y + r1.z);
}

#ifdef GAME_STAGE0_ALPHA
// Stage 0's texel alpha as `run_stages` read it (1 with no stage 0 or no
// texture): a particle's coverage (`particle.frag`), a shiny part's gloss
// (`mesh_bindless.frag`).
float stage0_alpha = 1.0;
#endif

#ifdef GAME_STAGE_TWINS
// OURS: the part under two other lights, beside its own: the includer sets
// `stage_twins_on` and the lights in `stage_twins`, which `run_stages` turns
// into the colours the program gives for them.
bool stage_twins_on = false;
vec3 stage_twins[2];
#endif

// OURS: whether the program draws a shiny part: its second or third stage lays
// a reflection over CURRENT, scaled by CURRENT's alpha.
bool program_shines(uvec4 p0) {
    uint count = p0.x & 15u;
    // The colour op and its first argument, not complemented.
    const uint MASK = 15u | (7u << 8u);
    const uint REFLECTION = TSS_MODULATEALPHA_ADDCOLOR | (1u << 8u);
    return (count > 1u && (p0.z & MASK) == REFLECTION)
        || (count > 2u && (p0.w & MASK) == REFLECTION);
}

// Runs the program. `fallback` is what an empty slot samples (the draw's
// opaque base colour, the legacy untextured texel); a textureless stage's
// texel is white and no stage the fix-up builds reads it.
//
// `plate_weight` is how much of a PLATE stage applies (header bits 16-22, one
// per stage: the stage samples the prop's baked lightmap, blit slot 3):
// `game_stage_plate_weight`, 1 in BAKED, 0 in OFF and DYNAMIC. The weight
// scales the TEXEL, `mix(1, texel, w)` (the rule `dx9s::Options::plates`
// applies to the translated programs), and the stage still runs its op: at 0
// the bake is white, so the mod2x latch's `MODULATE2X(plate, DIFFUSE)` pass
// keeps its x2 and a `SELECTARG1(plate)` lightmap pass multiplies by 1. A
// skipped stage would pass CURRENT through instead, which at a later pass's
// stage 0 is DIFFUSE: the prop lit a second time, or the x2 lost
// (Kamadan walls 210381 / 208649).
vec4 run_stages(uvec4 p0, uvec4 p1, uvec4 p2, vec4 diffuse, vec4 fallback,
                float plate_weight) {
    vec4 tfactor = unpackUnorm4x8(p2.x); // TEXTUREFACTOR, RGBA8, r low byte
    uint words[7] = uint[7](p0.y, p0.z, p0.w, p1.x, p1.y, p1.z, p1.w);
    uint count = min(p0.x & 15u, 7u);
    uint present = (p0.x >> PROGRAM_PRESENT_SHIFT) & PROGRAM_STAGE_BITS;
    uint plate = (p0.x >> PROGRAM_PLATE_SHIFT) & PROGRAM_STAGE_BITS;
    bool saturate = ((p0.x >> PROGRAM_SATURATE_SHIFT) & 1u) != 0u;
    vec4 cur = diffuse;
#ifdef GAME_STAGE_TWINS
    vec3 twin_lights[2] = stage_twins;
#endif
    for (uint i = 0u; i < 7u; ++i) {
        if (i >= count) {
            break;
        }
        uint w = words[i];
        uint slot = (w >> 20u) & 7u;
        vec4 tex = vec4(1.0);
        if (slot != 7u) {
            tex = ((present >> slot) & 1u) != 0u
                ? stage_texel(w, slot, stage_uv_xform(w, p2.y, stage_uv_remap(w, stage_uv((w >> 23u) & 7u))),
                              stage_lod_bias(p2.z, i))
                : fallback;
            if (((plate >> i) & 1u) != 0u) {
                tex = mix(vec4(1.0), tex, plate_weight);
            }
        }
#ifdef GAME_STAGE0_ALPHA
        if (i == 0u) {
            stage0_alpha = tex.a;
        }
#endif
        vec4 c1 = tss_arg((w >> 8u) & 7u, tex, cur, diffuse, tfactor);
        vec4 c2 = tss_arg((w >> 11u) & 7u, tex, cur, diffuse, tfactor);
        vec4 a1 = tss_arg((w >> 14u) & 7u, tex, cur, diffuse, tfactor);
        vec4 a2 = tss_arg((w >> 17u) & 7u, tex, cur, diffuse, tfactor);
        vec3 rgb = tss_colour(w & 15u, c1, c2, tex.a, cur.a);
        float a = tss_alpha((w >> 4u) & 15u, a1.a, a2.a, tex.a, cur.a);
        vec4 next = vec4(rgb, a);
        if (saturate) {
            next = clamp(next, 0.0, 1.0);
        }
#ifdef GAME_STAGE_TWINS
        for (int k = 0; stage_twins_on && k < 2; ++k) {
            // The same texel, and the same alphas: a light has none.
            vec4 light = vec4(twin_lights[k], diffuse.a);
            vec4 twin = vec4(stage_twins[k], cur.a);
            twin.rgb = tss_colour(w & 15u, tss_arg((w >> 8u) & 7u, tex, twin, light, tfactor),
                tss_arg((w >> 11u) & 7u, tex, twin, light, tfactor), tex.a, cur.a);
            stage_twins[k] = saturate ? clamp(twin.rgb, 0.0, 1.0) : twin.rgb;
        }
#endif
        cur = next;
    }
    return cur;
}
