use super::{
    GR_TEXOP_REVERSE, GR_TEXOP_TO_D3D, GrsnError, MAX_PASSES, MAX_STAGE_BUDGET, OP_PASSTHROUGH,
    OP_PLAIN, PLAIN_ROW, StageArg, StageError, StageLayer, StagePass, StageTexCoord,
    StageTransform, binary_layers, binary_tex_flags, build_program, build_raw, fix_up, op_x,
    promote_mod2x, texop_row,
};
use crate::material::layered::{LayeredLayer, LayeredMaterial, LayeredMaterials};
use crate::material::types::{CombineOp, PixelShaderId, RawOpCode, TexCoordSource, TextureIndex};
use crate::material::{MaterialFlags, TexFlags};

/// Runtime texFlags used below.
const MOD: u32 = 0x2;
const ADD: u32 = 0x1;
const C_TFACTOR: u32 = 0x8;
const C_DIFFUSE: u32 = 0x20;
const A_DIFFUSE: u32 = 0x40;
const IDENTITY: u32 = 0x20_0000;

/// A layer with an authored op and runtime flags; texture = its own index.
fn layer(i: u32, op: u32, flags: u32) -> StageLayer {
    StageLayer {
        op,
        tex_flags: flags,
        tex_coord: StageTexCoord::Uv(0),
        transform: StageTransform::Value(0),
        texture: i,
    }
}

fn program(ops_flags: &[(u32, u32)], budget: usize) -> Vec<StagePass> {
    build_program(&program_layers(ops_flags), budget).expect("builds")
}

/// [`layer`] over each `(op, flags)`.
fn program_layers(ops_flags: &[(u32, u32)]) -> Vec<StageLayer> {
    ops_flags
        .iter()
        .enumerate()
        .map(|(i, &(op, flags))| layer(u32::try_from(i).expect("few"), op, flags))
        .collect()
}

/// `(colour_op, alpha_op, texture)` per stage, the shape most rules are about.
fn shape(pass: &StagePass) -> Vec<(u32, u32, Option<u32>)> {
    pass.stages
        .iter()
        .map(|s| (s.colour_op, s.alpha_op, s.texture))
        .collect()
}

/// **`OpX` is the self-reversing set.** The client's predicate: alpha is forced to
/// PASSTHROUGH exactly for `{0, 3, 6, 9, 10, 13, 14}`; 11 and 12 reverse to
/// each other but are excluded by name. Catches: an `op < 16 && REVERSE < 16`
/// test without the 11/12 exclusion fails ops 11 and 12.
#[test]
fn op_x_is_false_exactly_on_the_self_reversing_ops() {
    let forced: Vec<u32> = (0..16).filter(|&op| !op_x(op)).collect();
    assert_eq!(forced, vec![0, 3, 6, 9, 10, 13, 14]);
    assert!(op_x(16) && op_x(24), "out-of-domain ops never force");
    assert_eq!(GR_TEXOP_REVERSE[15], 24);
}

/// **A single plain layer is LOAD then the final stage, and the final stage
/// carries the blend op.** Op 7 (not self-reversing) lets the texture's alpha
/// through (alpha op 0, ALPHAARG1 = TEXTURE) — the path the cut-out ladder
/// rests on. Op 0 forces alpha PASSTHROUGH.
///
/// Catches: a builder writing the blend op on stage 0 instead of the final
/// stage; alpha not following `OpX` (op 7 row gets PASSTHROUGH); the fixup's
/// stage-0 `op := 0` rewrite skipped.
#[test]
fn a_single_plain_layer_is_load_then_final() {
    let p = program(&[(7, 0)], MAX_STAGE_BUDGET);
    assert_eq!(p.len(), 1);
    assert_eq!(shape(&p[0]), vec![(0, 0, Some(0)), (7, OP_PLAIN, None)]);
    assert_eq!(p[0].blend_op(), Some(7));
    let s0 = p[0].stages[0];
    assert_eq!(s0.args, 0x3, "COLORARG1 and ALPHAARG1 = TEXTURE");
    assert_eq!(s0.alpha_args().0.source, StageArg::Texture);

    let p = program(&[(0, 0)], MAX_STAGE_BUDGET);
    assert_eq!(
        shape(&p[0]),
        vec![(0, OP_PASSTHROUGH, Some(0)), (0, OP_PLAIN, None)]
    );
    assert_eq!(p[0].stages[0].args, 0x1, "no alpha argument is written");
}

/// **A detail layer MODULATES; it does not replace.** Stage k >= 1 takes
/// `texOps[layer]` (13), and its arguments are TEXTURE x CURRENT.
/// A 32x32 plate painting over a 256x256 skin is exactly this rule
/// inverted. Catches: stage 1 given op 0 (LOAD); arg2 taken from the flags at
/// stage k.
#[test]
fn a_detail_layer_modulates_rather_than_replaces() {
    let p = program(&[(0, 0), (13, 0)], MAX_STAGE_BUDGET);
    assert_eq!(p.len(), 1);
    assert_eq!(
        shape(&p[0]),
        vec![
            (0, OP_PASSTHROUGH, Some(0)),
            (13, OP_PASSTHROUGH, Some(1)),
            (0, OP_PLAIN, None)
        ]
    );
    let (a1, a2) = p[0].stages[1].colour_args();
    assert_eq!(
        (a1.source, a2.source),
        (StageArg::Texture, StageArg::Current)
    );
}

/// **A group boundary is a PASS boundary only when the pass blends.**
///
/// `texOps = {0, 13, 14, 14}` does split into groups `{0,1} {2} {3}` (14 is
/// not repeatable), but the pass's final op is 0 — no blend state — and
/// the builder's end test skips the op
/// rules for op 0, so all three groups chain into ONE pass of four textured
/// stages, **not** "3 passes, final ops 0, 14, 14" (the analyser alone
/// reads it that way).
///
/// With a non-commutative final op (`{14, 14}`) every group is its own pass,
/// each with blend op 14.
///
/// Catches: ending a pass at every group boundary (3 passes); never ending one (the `{14,14}`
/// case becomes one pass); the pass-2+ op taken from anything but the new group's base.
#[test]
fn a_group_boundary_is_a_pass_boundary_only_when_the_pass_blends() {
    let p = program(&[(0, 0), (13, 0), (14, 0), (14, 0)], MAX_STAGE_BUDGET);
    assert_eq!(p.len(), 1);
    assert_eq!(
        shape(&p[0]),
        vec![
            (0, OP_PASSTHROUGH, Some(0)),
            (13, OP_PASSTHROUGH, Some(1)),
            (14, OP_PASSTHROUGH, Some(2)),
            (14, OP_PASSTHROUGH, Some(3)),
            (0, OP_PLAIN, None)
        ]
    );

    let p = program(&[(14, 0), (14, 0)], MAX_STAGE_BUDGET);
    let ops: Vec<Option<u32>> = p.iter().map(StagePass::blend_op).collect();
    assert_eq!(ops, vec![Some(14), Some(14)]);
    assert_eq!(p[1].stages[0].texture, Some(1));
}

/// **A detail layer with an op after a load layer is drawn FIRST, and the
/// load layer after it with the reversed op**: `{0, 13}`
/// where layer 1's flags say MODULATE gives stage 0 = layer 1, stage 1 =
/// layer 0 with op `REVERSE[13] = 13`. Catches: the reversal skipped (layer 0
/// first, as a plain load would draw); the pending reversed op not used for the
/// load layer (it would take op 0).
#[test]
fn a_load_layer_after_a_flagged_detail_takes_the_reversed_op() {
    let p = program(&[(0, 0), (13, MOD | C_TFACTOR)], 3);
    assert_eq!(p.len(), 1);
    assert_eq!(
        shape(&p[0]),
        vec![
            (13, OP_PASSTHROUGH, Some(1)),
            (13, OP_PASSTHROUGH, Some(0)),
            (0, OP_PLAIN, None)
        ]
    );
    // Stage 0 keeps its op and reads TFACTOR as arg2.
    assert_eq!(p[0].stages[0].args, 0x101);
}

/// **A plain-grouped layer whose flags carry an op gets a second,
/// textureless stage for that op**, and the budget splits a
/// pass. Catches: the textureless stage dropped (the TFACTOR modulate lost); a
/// stage-0 continuation that does not rewrite the pass's final op; the budget
/// not enforced (one pass of five stages).
#[test]
fn a_flag_op_gets_its_own_textureless_stage_and_the_budget_splits_passes() {
    let p = program(
        &[(13, MOD | C_TFACTOR), (13, MOD | C_TFACTOR)],
        MAX_STAGE_BUDGET,
    );
    assert_eq!(p.len(), 1);
    assert_eq!(
        shape(&p[0]),
        vec![
            (13, OP_PASSTHROUGH, Some(0)),
            (13, OP_PASSTHROUGH, Some(1)),
            (13, OP_PASSTHROUGH, None),
            (13, OP_PLAIN, None)
        ]
    );
    // The textureless stage modulates by TFACTOR.
    assert_eq!(p[0].stages[2].colour_args().0.source, StageArg::TFactor);

    // Budget 3: the textureless stage no longer fits, so it opens pass 1,
    // where at stage 0 it becomes `SELECTARG1(TFACTOR)` and its flag op the
    // pass's blend op.
    let p = program(&[(13, MOD | C_TFACTOR), (13, MOD | C_TFACTOR)], 3);
    assert_eq!(p.len(), 2);
    assert_eq!(
        shape(&p[1]),
        vec![(0, OP_PASSTHROUGH, None), (13, OP_PLAIN, None)]
    );
    assert_eq!(p[1].stages[0].colour_args().0.source, StageArg::TFactor);
    assert!(p.iter().all(|pass| pass.stages.len() <= 3));
}

/// **The fixup's stage-0 argument rules.** Colour DIFFUSE wins over
/// TFACTOR; the alpha pair is independent. Catches: the colour and alpha bits
/// read from each other's masks (an easy transposition).
#[test]
fn the_stage_zero_argument_word_follows_the_flags() {
    let p = program(&[(7, ADD | C_DIFFUSE | A_DIFFUSE)], MAX_STAGE_BUDGET);
    let s0 = p[0].stages[0];
    assert_eq!(s0.args, 0x401 | 0x802);
    assert_eq!(s0.colour_args().1.source, StageArg::Diffuse);
    assert_eq!(s0.alpha_args().1.source, StageArg::Diffuse);

    // The two halves disagree: colour TFACTOR, alpha DIFFUSE.
    let p = program(&[(7, ADD | C_TFACTOR | A_DIFFUSE)], MAX_STAGE_BUDGET);
    assert_eq!(p[0].stages[0].args, 0x101 | 0x802);

    // A textureless stage reads its colour DIFFUSE bit as ARG1.
    let p = program(
        &[(13, MOD | C_DIFFUSE), (13, MOD | C_DIFFUSE)],
        MAX_STAGE_BUDGET,
    );
    assert_eq!(p[0].stages[2].texture, None);
    assert_eq!(p[0].stages[2].args, 0x10);
}

/// **Every material the client refuses is a named refusal.** Catches: an identity
/// layer with no op bits accepted (the client aborts); an op of 16 indexed into
/// the 16-entry tables; a budget of 1 accepted.
#[test]
fn the_client_refusals_are_named_errors() {
    let bad = |ops_flags: &[(u32, u32)], budget: usize| {
        build_program(&program_layers(ops_flags), budget).unwrap_err()
    };
    assert_eq!(
        bad(&[(0, IDENTITY)], 7),
        StageError::Refused {
            reason: "an identity layer carries no op"
        }
    );
    assert_eq!(
        bad(&[(16, 0)], 7),
        StageError::OpOutOfDomain { layer: 0, op: 16 }
    );
    assert_eq!(
        bad(&[(0, 0)], 1),
        StageError::BudgetOutOfRange { budget: 1 }
    );
    assert_eq!(build_program(&[], 7).unwrap_err(), StageError::NoLayers);
    assert!(matches!(
        bad(&[(0, 0); 16], 7),
        StageError::TooManyLayers { count: 16 }
    ));
}

/// **The binary flag remap moves bits, then canonicalises.** File bit 17 is
/// `SHARP_CUTOUT` (runtime `0x40000`), file bit 21 is MODULATE2X (`0x4`), and
/// two op bits cancel. Catches: the layered dialect's permutation used for
/// binary; the popcount rule tested on bits 0..1 only.
#[test]
fn the_binary_flag_remap_matches_the_client() {
    assert_eq!(binary_tex_flags(0x2_0000), 0x4_0000);
    assert_eq!(binary_tex_flags(0x20_0000 | 0x4), 0x4 | 0x8);
    assert_eq!(binary_tex_flags(0x2 | 0x10), 0x2 | 0x20);
    // MOD + MOD2X (+ an arg): more than one op bit clears all of them, and
    // then the arg bit goes too.
    assert_eq!(binary_tex_flags(0x2 | 0x20_0000 | 0x10), 0);
}

/// A GRSN payload builder: `(count, [ops, coords, transforms, flags, map])`.
fn amat(arrays: [&[u32]; 5]) -> Vec<u8> {
    let count = arrays[0].len();
    let mut payload = u32::try_from(count).expect("few").to_le_bytes().to_vec();
    // Five self-relative fields at chunk offsets 0x0C..=0x1C, arrays after.
    let fields_end = 0x20usize;
    for (k, _) in arrays.iter().enumerate() {
        let field = 0x0C_usize.saturating_add(k.saturating_mul(4));
        let array_at = fields_end.saturating_add(count.saturating_mul(4).saturating_mul(k));
        payload.extend_from_slice(
            &u32::try_from(array_at.saturating_sub(field))
                .expect("small")
                .to_le_bytes(),
        );
    }
    for array in arrays {
        for v in array {
            payload.extend_from_slice(&v.to_le_bytes());
        }
    }
    let mut out = b"AMAT".to_vec();
    out.extend_from_slice(&4u32.to_le_bytes());
    out.extend_from_slice(b"GRMT");
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(b"GRSN");
    out.extend_from_slice(&u32::try_from(payload.len()).expect("small").to_le_bytes());
    out.extend_from_slice(&payload);
    out
}

/// **GRSN's arrays reach the stage fields.** Ops through `GRSN_OP_TABLE`
/// (file 6 → 7), texcoords clamped (-5 → -2, -3 kept), the texture MAP
/// (+0x1C) becomes the stage texture, `0xFFFFFFFF` transform is none.
/// Catches: the texture taken as the layer index instead of the map; the clamp
/// missing; the arrays read at the wrong field.
#[test]
fn grsn_arrays_reach_the_stage_layers() {
    let bytes = amat([
        &[6, 0],
        &[0u32.wrapping_sub(5), 0u32.wrapping_sub(3)],
        &[u32::MAX, 2],
        &[0x2, 0],
        &[4, 9],
    ]);
    let layers = binary_layers(&bytes).expect("parses");
    assert_eq!(layers.len(), 2);
    assert_eq!(layers[0].op, 7);
    assert_eq!(layers[0].tex_coord, StageTexCoord::Generated(-2));
    assert_eq!(layers[1].tex_coord, StageTexCoord::Generated(-3));
    assert_eq!(layers[0].transform, StageTransform::None);
    assert_eq!(layers[1].transform, StageTransform::TableIndex(2));
    assert_eq!((layers[0].texture, layers[1].texture), (4, 9));
    // The flags word is remapped, not copied: file 0x2 is runtime 0x2, but
    // without an arg bit it canonicalises away.
    assert_eq!(layers[0].tex_flags, 0);

    let mut dx9s_only = b"AMAT".to_vec();
    dx9s_only.extend_from_slice(&4u32.to_le_bytes());
    dx9s_only.extend_from_slice(b"DX9S");
    dx9s_only.extend_from_slice(&0u32.to_le_bytes());
    assert_eq!(binary_layers(&dx9s_only), Err(GrsnError::NoGrsn));

    let mut past = amat([&[1], &[0], &[0], &[0], &[0]]);
    // Point the ops field far past its chunk.
    let at = 8 + 8 + 8 + 0x0C;
    past[at..at + 4].copy_from_slice(&0x1000u32.to_le_bytes());
    assert_eq!(binary_layers(&past), Err(GrsnError::OutOfBounds));
}

/// A layered section of one material over layers of
/// `(disk texFlags, texcoord)`.
fn layered_section(layers: &[(u16, TexCoordSource)]) -> LayeredMaterials {
    LayeredMaterials {
        materials: vec![LayeredMaterial {
            flags: MaterialFlags::decode(0),
            sort_band: None,
            sort_raw: 0,
            unknown_word: 0,
            pixel_shader: PixelShaderId::new(0).expect("not reserved"),
            layer_start: 0,
            layer_count: u8::try_from(layers.len()).expect("few"),
        }],
        layers: layers
            .iter()
            .map(|&(disk_flags, tex_coord)| LayeredLayer {
                tex_flags: TexFlags::decode(disk_flags),
                tex_coord,
                tex_transform: 0,
                raw_op: RawOpCode::decode(0),
                texture: TextureIndex::decode(0),
                combine: CombineOp::DEFAULT,
            })
            .collect(),
    }
}

/// **Only a layered layer carrying [`TexFlags::TRANSFORM`] takes a texture
/// matrix** (else every stage of the waterfall 208645 scrolls). The client
/// gives no matrix to a layer whose runtime texFlags lack `0x800`; the rest
/// keep slot 0. Disk `0x0040` decodes to `0x800`. Catches: every layer on slot
/// 0 (the bug: the stone stages slid with the water); the gate on the wrong bit
/// or inverted.
#[test]
fn only_a_transform_layer_takes_the_layered_matrix() {
    use TexCoordSource::UvSet;

    const DISK_TRANSFORM: u16 = 0x0040;
    let section = layered_section(&[
        (0, UvSet(0)),
        (DISK_TRANSFORM, UvSet(0)),
        (0x0002, UvSet(0)),
    ]);
    assert!(section.layers[1].tex_flags.contains(TexFlags::TRANSFORM));
    let layers = super::layered_layers(&section, &section.materials[0], 0);
    let transforms: Vec<StageTransform> = layers.iter().map(|l| l.transform).collect();
    assert_eq!(
        transforms,
        [
            StageTransform::None,
            StageTransform::Value(0),
            StageTransform::None
        ]
    );
}

/// The instance model's model build
/// gives a generated layer without `TRANSFORM` the flag and the first slot
/// past the model's channels (the sphere-map remap); a UV layer without it
/// stays matrix-free. Phoenix 28108 sub 2: L0 `-3`, disk flags `0x600`.
/// Fails without the `built` arm: the generated layer's transform is `None`
/// (the raw reflection).
#[test]
fn a_generated_layer_without_transform_takes_the_remap_slot() {
    use TexCoordSource::{Generated3, UvSet};

    let section = layered_section(&[(0, Generated3), (0, UvSet(0))]);
    let layers = super::layered_layers(&section, &section.materials[0], 2);
    assert_eq!(
        layers[0].transform,
        StageTransform::Value(2),
        "past 2 channels"
    );
    assert_ne!(layers[0].tex_flags & TexFlags::TRANSFORM, 0);
    assert_eq!(layers[1].transform, StageTransform::None);
    assert_eq!(layers[1].tex_flags & TexFlags::TRANSFORM, 0);
}

/// The translate table is the client's.
#[test]
fn the_translate_table_marks_the_trap_rows() {
    let disabled: Vec<usize> = GR_TEXOP_TO_D3D
        .iter()
        .enumerate()
        .filter(|(_, row)| row.d3d_op == 1)
        .map(|(i, _)| i)
        .collect();
    // 0x161716: the trap mask.
    let mask: Vec<usize> = (0..24).filter(|i| (0x0016_1716u32 >> i) & 1 == 1).collect();
    assert_eq!(disabled, mask);
    let swapped: Vec<usize> = GR_TEXOP_TO_D3D
        .iter()
        .enumerate()
        .filter(|(_, row)| row.swap_args)
        .map(|(i, _)| i)
        .collect();
    assert_eq!(swapped, vec![19, 22]);
}

/// [`texop_row`] reads the client's 24 rows, adds Eden's own row for
/// [`OP_PLAIN`] (24), and has nothing past it.
#[test]
fn the_plain_op_takes_edens_own_row_and_nothing_follows() {
    assert_eq!(GR_TEXOP_TO_D3D.len(), 24);
    assert_eq!(texop_row(15), Some(GR_TEXOP_TO_D3D[15]));
    assert_eq!(texop_row(OP_PLAIN), Some(PLAIN_ROW));
    assert_eq!(texop_row(OP_PLAIN + 1), None);
}

/// **A reversed op that is not self-reversing keeps the stage's alpha.**
/// `{0, 4}` with layer 1 flagged: layer 1 draws first, the load reverses
/// to `REVERSE[4] = 20`, and because OpX(20) holds, stage 0's alpha follows
/// its colour op instead of PASSTHROUGH — which the fixup then turns into
/// `0` (SELECTARG1: the texel's alpha), since the flags name no alpha arg. Op 20 is a DISABLE row, so the
/// client's translator refuses this pass, and the pass build
/// rebuilds it one stage shorter: the load layer moves to pass 1.
/// Catches: the reversal flag ignored for the alpha (stage 0 alpha 0x10); the
/// pending reversed op not given to the load layer; the trapped pass kept.
#[test]
fn a_non_self_reversing_reversal_keeps_the_alpha_and_traps() {
    let layers = [(0, 0), (4, MOD | C_TFACTOR)];
    let ops: Vec<u32> = layers.iter().map(|&(op, _)| op).collect();
    let flags: Vec<u32> = layers.iter().map(|&(_, f)| f).collect();
    let raw = build_raw(&ops, &flags, &[MAX_STAGE_BUDGET; MAX_PASSES]).expect("builds");
    let trapped = fix_up(&raw[0], &program_layers(&layers));
    assert_eq!(
        shape(&trapped),
        vec![
            (13, 0, Some(1)),
            (20, OP_PASSTHROUGH, Some(0)),
            (0, OP_PLAIN, None)
        ]
    );
    assert!(trapped.is_trapped());
    let p = program(&layers, MAX_STAGE_BUDGET);
    assert_eq!(shape(&p[0]), vec![(13, 0, Some(1)), (0, OP_PLAIN, None)]);
    assert!(p.iter().all(|pass| !pass.is_trapped()));
    assert_eq!(p.len(), 2);
}

/// **The budget binds even inside one step, and a continuation pass blends
/// with its group's LAST op.** Budget 2 leaves room for one textured stage:
/// the flagged layer 1 fills pass 0, so the load layer opens pass 1, drawn
/// as a LOAD with blend op `texOps[1] = 13`. Catches: the plain emitter
/// ignoring the budget (a third stage, which the client refuses); the
/// continuation's blend op taken from the group base (0).
#[test]
fn the_budget_binds_and_a_continuation_blends_with_the_groups_last_op() {
    let p = program(&[(0, 0), (13, MOD | C_TFACTOR)], 2);
    assert_eq!(p.len(), 2);
    assert_eq!(
        shape(&p[0]),
        vec![(13, OP_PASSTHROUGH, Some(1)), (0, OP_PLAIN, None)]
    );
    assert_eq!(
        shape(&p[1]),
        vec![(0, OP_PASSTHROUGH, Some(0)), (13, OP_PLAIN, None)]
    );
}

/// **The mod2x rewrite**: only `0x22` layers move,
/// MODULATE becomes MODULATE2X, and a stage-0 MODULATE(DIFFUSE) layer then
/// builds a MODULATE2X stage. Catches: a rewrite that keys on `0x2` alone
/// (TFACTOR layers promoted), keeps bit `0x2`, or never runs.
#[test]
fn the_mod2x_latch_promotes_exactly_the_modulate_diffuse_layers() {
    let mut layers = vec![
        layer(0, 0, MOD | C_DIFFUSE),
        layer(1, 13, MOD | C_TFACTOR),
        layer(2, 13, MOD),
    ];
    assert!(promote_mod2x(&mut layers));
    assert_eq!(layers[0].tex_flags, 0x4 | C_DIFFUSE);
    assert_eq!(layers[1].tex_flags, MOD | C_TFACTOR, "TFACTOR is not 0x22");
    assert_eq!(layers[2].tex_flags, MOD);
    let mut plain = vec![layer(0, 0, MOD | C_TFACTOR)];
    assert!(!promote_mod2x(&mut plain));
    let promoted = build_program(&layers[..1], MAX_STAGE_BUDGET).expect("builds");
    let before = build_program(&[layer(0, 0, MOD | C_DIFFUSE)], MAX_STAGE_BUDGET).expect("b");
    assert_eq!(before[0].stages[0].colour_op, 13);
    assert_eq!(
        promoted[0].stages[0].colour_op, 14,
        "MODULATE2X on the latch"
    );
}
