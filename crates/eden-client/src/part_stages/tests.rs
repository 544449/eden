#![allow(clippy::expect_used, clippy::indexing_slicing)]

use std::sync::Arc;

use eden_assets::animation::Vec3Key;
use eden_assets::animation::tex_anim::{TEX_ANIM_GLOBAL_CLOCK, TexAnim};
use eden_assets::material::stages::{
    GR_TEXOP_TO_D3D, Stage, StageArg, StageArgRef, StageLayer, StagePass, StageTexCoord,
    StageTransform,
};

use super::{
    BLIT_PLATE, LaterRefusal, Lowering, MaterialFacts, MaterialStages, PartArg, PartArgRef,
    PartStage, PartStagesRefusal, PartTexCoord, UvAnims, binary_transform, channel,
    layered_transform, lower, lower_blits, lower_later, settle_later,
};

/// The UV-animation table of these channels, with no ramps.
fn uv_anims(anims: Vec<TexAnim>) -> UvAnims {
    UvAnims {
        anims: Arc::from(anims),
        ramps: Arc::from(Vec::new()),
        constants: Arc::default(),
        seed: None,
    }
}

/// A layered pixel-shader material with a technique only under the map's
/// mod2x latch (`[None, Some]`: the three-layer MODULATE2X blob) keeps it for
/// the latch, not dropped for its empty latch-clear half.
#[test]
fn a_latch_only_layered_technique_is_kept() {
    let technique = crate::dx9s_material::Dx9sTechnique {
        passes: Arc::from(Vec::new()),
        textures: Vec::new(),
        plates: Vec::new(),
        post_surface: false,
        posts: Vec::new(),
        blits: Vec::new(),
        env_cubes: Vec::new(),
        material_flags: 0,
        stage_channels: Vec::new(),
        constants: Vec::new(),
        amat_file: Some(0x202),
        anims: None,
        uv_table: Vec::new(),
    };
    let stages = MaterialStages::default().with_layered_ps([None, Some(technique.clone())]);
    assert_eq!(stages.4.as_deref(), Some(&technique));
    assert!(stages.1.is_none(), "nothing without the latch");
    let none = MaterialStages::default().with_layered_ps([None, None]);
    assert_eq!(none, MaterialStages::default());
}

/// **A binary stage's transform goes through the material's UV-animation
/// table**: `e & 0xFF` indexes it, past the table or `-1` is no matrix. The
/// entry is a channel HASH, resolved as the client does: the channel whose id
/// it is, slot 0 for a hash no channel carries, and no matrix (the identity
/// slot) for a zero hash.
///
/// Fails on: The raw `GRSN` index used as the slot; the `0xFF` mask dropped;
/// past-the-table read as slot 0; a zero hash read as channel 0 (the Ch4
/// aurora's still layer scrolled).
#[test]
fn a_binary_transform_resolves_through_the_uv_table() {
    let with_id = |id: u32| TexAnim {
        id,
        ..scroll(100_000, 1.0)
    };
    let anims = uv_anims(vec![with_id(0x11), with_id(0x22)]);
    let anims = Some(&anims);
    let table = [(0, 0x22), (0, 0x11), (0, 0), (0, 0x99)];
    let at = |e: u32| binary_transform(&table, StageTransform::TableIndex(e), anims);
    assert_eq!(at(0), Some(1), "the channel whose id it is");
    assert_eq!(at(0x101), Some(0), "e & 0xFF");
    assert_eq!(at(2), None, "a zero hash: the identity slot");
    assert_eq!(at(3), Some(0), "a hash no channel carries: slot 0");
    assert_eq!(at(4), None, "past the table");
    assert_eq!(binary_transform(&table, StageTransform::None, anims), None);
    assert_eq!(
        binary_transform(&table, StageTransform::Value(0), anims),
        None
    );
    assert_eq!(
        binary_transform(&table, StageTransform::TableIndex(0), None),
        None,
        "a model with no channels"
    );
}

/// **Layered stages take slot 0** (the zero-filled transform array), a
/// textureless stage none, and a supplied resolver is what binary stages get.
/// Fails on: The transform dropped in lowering, or set on a stage that samples
/// nothing.
#[test]
fn lowering_carries_each_stage_transform() {
    let layers = [layer(0, 0, 0, StageTexCoord::Uv(0))];
    let stages = lower(&layers, &|_| Some(7), false).expect("lowers");
    assert!(
        stages
            .stages
            .iter()
            .all(|s| s.slot.is_none() || s.transform == Some(0))
    );
    assert!(stages.stages.iter().any(|s| s.transform == Some(0)));
    let mut binary = layers;
    binary[0].transform = StageTransform::TableIndex(0);
    let resolved =
        lower_blits(&binary, &|_| Some(7), &|_| None, &|_| Some(5), false).expect("lowers");
    assert!(resolved.stages.iter().any(|s| s.transform == Some(5)));
    assert!(
        resolved
            .stages
            .iter()
            .all(|s| s.slot.is_some() || s.transform.is_none())
    );
}

fn layer(texture: u32, op: u32, flags: u32, tex_coord: StageTexCoord) -> StageLayer {
    StageLayer {
        op,
        tex_flags: flags,
        tex_coord,
        transform: StageTransform::Value(0),
        texture,
    }
}

const fn plain(source: StageArg) -> StageArgRef {
    StageArgRef {
        source,
        complement: false,
    }
}

const fn part(source: PartArg, complement: bool) -> PartArgRef {
    PartArgRef { source, complement }
}

/// **Rows 19/22/24 swap the pair and row 15 complements arg1**, per channel
/// (`GR_TEXOP_TO_D3D`). Fails on: The swap or the complement dropped, or the
/// complement applied after the swap to the wrong slot.
#[test]
fn the_translate_row_swaps_and_complements_the_arguments() {
    let args = (plain(StageArg::Texture), plain(StageArg::Current));
    let straight = channel(5, args).expect("row 5");
    assert_eq!(straight.d3d_op, 18);
    assert_eq!(straight.arg1, part(PartArg::Texture, false));
    let swapped = channel(19, args).expect("row 19");
    assert_eq!(swapped.d3d_op, 18, "MODULATEALPHA_ADDCOLOR");
    assert_eq!(swapped.arg1, part(PartArg::Current, false), "swapped");
    assert_eq!(swapped.arg2, part(PartArg::Texture, false));
    let complemented = channel(15, args).expect("row 15");
    assert_eq!(complemented.d3d_op, 4);
    assert_eq!(complemented.arg1, part(PartArg::Texture, true));
    assert_eq!(complemented.arg2, part(PartArg::Current, false));
    assert_eq!(channel(25, args), Err(PartStagesRefusal::OpOutOfTable));
}

/// Pass 0 without its final stage: a `{0, 13}` material is LOAD(layer 0)
/// then MODULATE(layer 1, CURRENT), alpha passed through at stage 1; the
/// two layers naming one file share a slot; texcoords carried.
/// Fails on: The final (blend) stage kept as a colour stage; stage 1's alpha
/// not a pass-through; slots not deduplicated; a UV set lost.
#[test]
fn pass_zero_lowers_without_its_final_stage() {
    let layers = [
        layer(0, 0, 0, StageTexCoord::Uv(0)),
        layer(1, 13, 0, StageTexCoord::Uv(1)),
    ];
    let same = |_: u32| Some(77);
    let stages = lower(&layers, &same, false).expect("lowers");
    assert_eq!(
        stages.stages.len(),
        2,
        "the final stage is not a colour stage"
    );
    let [s0, s1] = [stages.stages[0], stages.stages[1]];
    assert_eq!(s0.colour.d3d_op, 2, "LOAD = SELECTARG1");
    assert_eq!(s0.colour.arg1, part(PartArg::Texture, false));
    assert_eq!(s1.colour.d3d_op, 4, "MODULATE");
    assert_eq!(s1.colour.arg1, part(PartArg::Texture, false));
    assert_eq!(s1.colour.arg2, part(PartArg::Current, false));
    assert_eq!(s1.alpha.d3d_op, 3, "alpha 0x10 = SELECTARG2(CURRENT)");
    assert_eq!(s1.alpha.arg2.source, PartArg::Current);
    assert_eq!(s1.tex_coord, PartTexCoord::Uv(1));
    assert_eq!(stages.textures, vec![Some(77)], "one file, one slot");
    assert_eq!((s0.slot, s1.slot), (Some(0), Some(0)));
    let distinct = |layer: u32| Some(100 + layer);
    let stages = lower(&layers, &distinct, false).expect("lowers");
    assert_eq!(stages.textures, vec![Some(100), Some(101)]);
    assert_eq!(stages.stages[1].slot, Some(1));
    assert!(!stages.multi_pass);
}

/// A generated coordinate is carried, a UV set past 3 is refused.
/// Fails on: `-3` lowered as a UV set; set 4 accepted.
#[test]
fn generated_coordinates_are_carried_and_high_uv_sets_refused() {
    let gen3 = [layer(0, 0, 0, StageTexCoord::Generated(-3))];
    let stages = lower(&gen3, &|_| None, false).expect("lowers");
    assert_eq!(stages.stages[0].tex_coord, PartTexCoord::Generated(-3));
    assert_eq!(stages.textures, vec![None], "an unresolved layer is white");
    let uv4 = [layer(0, 0, 0, StageTexCoord::Uv(4))];
    assert_eq!(lower(&uv4, &|_| None, false), Err(PartStagesRefusal::UvSet));
}

/// `{0, 7}` with layer 1 reversed (a group break): two passes.
fn two_pass(layer1_flags: u32) -> [StageLayer; 2] {
    [
        layer(0, 0, 0, StageTexCoord::Uv(0)),
        layer(1, 7, REVERSED | layer1_flags, StageTexCoord::Uv(1)),
    ]
}

/// The reversed texFlags bit.
const REVERSED: u32 = 0x40_0000;

/// **Every pass is lowered**: pass 1 is its own one-stage program over layer 1
/// with its own slot, blend row 7 (`SRCALPHA / INVSRCALPHA`, `GEQUAL 0x01`).
/// Fails on: Only pass 0 kept; the later pass's op taken from pass 0; its slots
/// shared with pass 0's.
#[test]
fn a_later_pass_is_lowered_with_its_own_row_and_slots() {
    let distinct = |layer: u32| Some(100 + layer);
    let stages = lower(&two_pass(0), &distinct, false).expect("lowers");
    assert!(stages.multi_pass);
    assert_eq!(stages.textures, vec![Some(100)], "pass 0 samples layer 0");
    let [Ok(later)] = stages.later.as_slice() else {
        panic!("one drawable later pass: {:?}", stages.later);
    };
    assert_eq!((later.index, later.op), (1, 7));
    assert_eq!(later.program.textures, vec![Some(101)]);
    assert_eq!(later.program.stages.len(), 1);
    assert_eq!(later.program.stages[0].slot, Some(0));
    assert_eq!(later.program.stages[0].tex_coord, PartTexCoord::Uv(1));
    assert_eq!(later.program.later, []);
    let (blend, test) = later.draw_state();
    assert_eq!(blend, Some((5, 6)), "row 7: SRCALPHA / INVSRCALPHA");
    assert_eq!(test, Some((true, 1.0 / 255.0)), "row 7: GEQUAL 0x01");
}

/// **A later pass's stages resolve their own transforms** (the
/// per-stage UV matrix): the binary resolver reaches
/// pass 1's stage, so a scrolling material scrolls every pass. Fails on: Later
/// passes lowered without `transform_of` (pass 0 alone scrolls).
#[test]
fn a_later_pass_resolves_its_stage_transforms() {
    let mut layers = two_pass(0);
    layers[1].transform = StageTransform::TableIndex(0);
    let stages =
        lower_blits(&layers, &|_| Some(7), &|_| None, &|_| Some(5), false).expect("lowers");
    let [Ok(later)] = stages.later.as_slice() else {
        panic!("one drawable later pass: {:?}", stages.later);
    };
    assert_eq!(later.program.stages[0].transform, Some(5));
}

/// **A pass with no final stage is refused, not drawn as an opaque
/// overdraw**. Fails on: a missing op read as row 0.
#[test]
fn a_later_pass_without_a_final_op_is_refused() {
    let lowering = Lowering {
        texture_of: &|_| None,
        blit_of: &|_| None,
        transform_of: &|_| None,
        tfactor_halved: false,
    };
    let empty = StagePass { stages: Vec::new() };
    assert_eq!(
        lower_later(1, &empty, &lowering),
        Err(LaterRefusal::NoFinalOp)
    );
}

/// **A later pass's `0xC0` selector is its own last alpha-writing stage's
/// texFlags bit 18**. Pass 1's LOAD stage writes alpha, so its layer's
/// `SHARP_CUTOUT` raises the reference. Fails on: sharp read from pass 0's
/// layer or never.
#[test]
fn a_later_pass_takes_its_own_sharp_cutout() {
    const SHARP: u32 = 0x4_0000;
    let plain = lower(&two_pass(0), &|_| None, false).expect("lowers");
    let sharp = lower(&two_pass(SHARP), &|_| None, false).expect("lowers");
    let [Ok(plain), Ok(sharp)] = [&plain.later[0], &sharp.later[0]] else {
        panic!("both later passes draw");
    };
    assert!(!plain.sharp_cutout);
    assert!(sharp.sharp_cutout);
    assert_eq!(
        sharp.draw_state().1,
        Some((true, 192.0 / 255.0)),
        "GEQUAL 0xC0"
    );
}

/// The facts of a plain material: no flags, no `DX9S`, no UV channels.
const PLAIN: MaterialFacts<'static> = MaterialFacts {
    mf: 0,
    sf: 0,
    dx9s: false,
    uv_anims: None,
};

/// **The material decides what every later pass inherits** (`settle_later`):
/// a `DX9S` material draws none (the client runs its program); material flag
/// `0x40` keeps `LESSEQUAL`, else `EQUAL`; shader flag `0x40000000` marks the
/// client's depth bias; the model's UV channels reach the pass's program (so
/// it scrolls); a pass sampling a missing UV set refuses itself. Fails on: DX9S
/// passes drawn; the flag tests inverted or swapped; the channels left on pass
/// 0 only; a missing set refusing pass 0.
#[test]
fn the_material_settles_its_later_passes() {
    let lowered = || lower(&two_pass(0), &|_| None, false).expect("lowers").later;
    let never = |_: &[PartStage]| false;
    let mut dx9s = lowered();
    settle_later(
        &mut dx9s,
        &never,
        MaterialFacts {
            dx9s: true,
            ..PLAIN
        },
    );
    assert_eq!(dx9s[0], Err(LaterRefusal::Dx9s));
    let mut plain = lowered();
    settle_later(&mut plain, &never, PLAIN);
    let later = plain[0].as_ref().expect("drawn");
    assert!(later.depth_equal && !later.depth_bias);
    assert!(later.program.uv_anims.is_none());
    let anims = uv_anims(Vec::new());
    let mut flagged = lowered();
    settle_later(
        &mut flagged,
        &never,
        MaterialFacts {
            mf: super::MF_LATER_LESSEQUAL,
            sf: super::SF_LATER_DEPTH_BIAS,
            dx9s: false,
            uv_anims: Some(&anims),
        },
    );
    let later = flagged[0].as_ref().expect("drawn");
    assert!(!later.depth_equal && later.depth_bias);
    assert_eq!(later.program.uv_anims.as_ref(), Some(&anims));
    let mut missing = lowered();
    settle_later(
        &mut missing,
        &|stages: &[PartStage]| !stages.is_empty(),
        PLAIN,
    );
    assert_eq!(
        missing[0],
        Err(LaterRefusal::Lower(PartStagesRefusal::UvSetMissing))
    );
}

/// The resolvers of a plain lowering: no textures, no plates, no matrices.
const NO_LOOKUP: Lowering<'static> = Lowering {
    texture_of: &|_| None,
    blit_of: &|_| None,
    transform_of: &|_| None,
    tfactor_halved: false,
};

/// One textureless stage: colour `colour_op`, alpha `alpha_op`, `tex_flags`.
fn raw_stage(colour_op: u32, alpha_op: u32, tex_flags: u32) -> Stage {
    Stage {
        args: 0,
        colour_op,
        alpha_op,
        tex_flags,
        texture: None,
        tex_coord: StageTexCoord::None,
        transform: StageTransform::None,
    }
}

/// Blend row 7: `SRCALPHA / INVSRCALPHA`, the later passes' usual op.
const ROW_7: u32 = 7;

/// **A trapped later pass draws nothing**: a non-final colour op
/// whose `GR_TEXOP_TO_D3D` row is `DISABLE` fails the client's pass. Fails on:
/// `is_trapped` ignored (the pass lowered and drawn).
#[test]
fn a_trapped_later_pass_is_refused() {
    let trapped = GR_TEXOP_TO_D3D
        .iter()
        .position(|row| row.d3d_op == 1)
        .and_then(|op| u32::try_from(op).ok())
        .expect("the table has a DISABLE row");
    let pass = StagePass {
        stages: vec![raw_stage(trapped, 0, 0), raw_stage(ROW_7, 0, 0)],
    };
    assert_eq!(
        lower_later(1, &pass, &NO_LOOKUP),
        Err(LaterRefusal::Trapped)
    );
}

/// **The `0xC0` selector is the LAST alpha-writing stage's bit**: stage 0
/// carries `SHARP_CUTOUT` and writes alpha, stage 1 writes alpha without it, so
/// the pass is not sharp; swapped, it is. Fails on: The first alpha-writing
/// stage read.
#[test]
fn the_sharp_selector_is_the_last_alpha_writing_stage() {
    const SHARP: u32 = 0x4_0000;
    let sharp_of = |first: u32, second: u32| {
        let pass = StagePass {
            stages: vec![
                raw_stage(0, 0, first),
                raw_stage(0, 0, second),
                raw_stage(ROW_7, 0, 0),
            ],
        };
        lower_later(1, &pass, &NO_LOOKUP)
            .expect("lowers")
            .sharp_cutout
    };
    assert!(!sharp_of(SHARP, 0), "the last alpha writer decides");
    assert!(sharp_of(0, SHARP));
}

/// **A binary material with a `DX9S` technique hands the builder `dx9s`**:
/// the `.amat`'s pass-0 cull word is the technique's witness.
/// Fails on: `dx9s` dropped in the `.amat` mapping.
#[test]
fn a_dx9s_amat_marks_its_later_passes() {
    let with = crate::geometry::BinaryAmat {
        dx9s_cull: Some(0),
        ..crate::geometry::BinaryAmat::default()
    };
    assert!(super::binary_inputs(&with).dx9s);
    assert!(!super::binary_inputs(&crate::geometry::BinaryAmat::default()).dx9s);
}

/// **A layered material with a reversed layer biases its later passes**: the
/// shader flag `0x40000000` from any layer's runtime texFlags `0x400000`. Fails
/// on: the layer flag ignored.
#[test]
fn a_reversed_layer_sets_the_later_depth_bias() {
    assert_eq!(
        super::layered_shader_flags(&two_pass(0)),
        super::SF_LATER_DEPTH_BIAS
    );
    assert_eq!(
        super::layered_shader_flags(&[layer(0, 0, 0, StageTexCoord::Uv(0))]),
        0
    );
}

/// A global-clock channel scrolling `u` from 0 to `u_end` over `period` ticks.
fn scroll(period: u32, u_end: f32) -> TexAnim {
    TexAnim {
        base: [0.0; 3],
        flags: TEX_ANIM_GLOBAL_CLOCK,
        id: 0,
        translate: vec![
            Vec3Key {
                tick: 0,
                value: [0.0; 3],
            },
            Vec3Key {
                tick: period,
                value: [u_end, 0.0, 0.0],
            },
        ],
        scale: Vec::new(),
    }
}

/// **Each stage reads the channel its own transform slot names, at the
/// channel's own phase**: channel 0 runs `u` to 2 over 200 000 ticks,
/// channel 1 to 1 over 100 000. At 150 000 ticks, stage 0 (slot 1) is half way
/// round channel 1's loop (`u = 0.5`) and stage 1 (slot 0) three quarters
/// through channel 0's (`u = 1.5`); a slot past the channels, a stage with no
/// texture and a generated texcoord get no matrix. Fails on: Every stage on
/// channel 0, or channel = stage index; the phase not wrapped (`u = 1` held); a
/// matrix on a textureless or generated stage.
#[test]
#[allow(
    clippy::float_cmp,
    reason = "the matrices come from the same keys through the same code"
)]
fn each_stage_reads_its_own_channel_at_its_own_phase() {
    const AT: u64 = 150_000;
    let stage = |slot: Option<u8>, tex_coord: PartTexCoord, transform: Option<u8>| PartStage {
        slot,
        tex_coord,
        transform,
        ..lower(&[layer(0, 0, 0, StageTexCoord::Uv(0))], &|_| Some(1), false)
            .expect("lowers")
            .stages[0]
    };
    let mut stages =
        lower(&[layer(0, 0, 0, StageTexCoord::Uv(0))], &|_| Some(1), false).expect("lowers");
    stages.stages = vec![
        stage(Some(0), PartTexCoord::Uv(0), Some(1)),
        stage(Some(0), PartTexCoord::Uv(0), Some(0)),
        stage(Some(0), PartTexCoord::Uv(0), Some(5)),
        stage(None, PartTexCoord::Uv(0), Some(0)),
        stage(Some(0), PartTexCoord::Generated(-3), Some(0)),
    ];
    stages.uv_anims = Some(uv_anims(vec![scroll(200_000, 2.0), scroll(100_000, 1.0)]));
    let m = stages.uv_transforms(AT, super::NO_SEQUENCE_TICK);
    // Each channel at its own phase: `AT % 100 000` and `AT % 200 000`.
    let half_round = scroll(100_000, 1.0).affine(50_000);
    let three_quarters = scroll(200_000, 2.0).affine(150_000);
    assert_ne!(
        half_round,
        scroll(100_000, 1.0).affine(100_000),
        "wrap visible"
    );
    assert_ne!(half_round, three_quarters, "channels distinct");
    assert_eq!(m[0], Some(half_round), "slot 1, wrapped: {m:?}");
    assert_eq!(m[1], Some(three_quarters), "slot 0: {m:?}");
    assert_eq!(m[2..], [None, None, None], "{m:?}");
    assert!(stages.has_uv_animation());
    assert_eq!(stages.uv_clock_census(), (2, 0));
}

/// **A layered `TRANSFORM` layer reads the channel its id names**
/// (as the client looks it up): over channels with ids `[0xA, 0xB]`, a layer
/// naming `0xB` takes slot 1 and one naming `0xA` slot 0; an id no channel
/// carries, or 0, keeps slot 0; a layer without a transform, or a generated
/// one's slot past the channels, is left alone. Chapter 3's cloud dome names
/// its fourth channel.
///
/// Fails when `layered_slot` returns 0 and the `0xB` layer keeps slot 0.
#[test]
fn a_layered_transform_layer_reads_the_channel_its_id_names() {
    let with_id = |id: u32| TexAnim {
        id,
        ..scroll(100_000, 1.0)
    };
    let anims = uv_anims(vec![with_id(0xA), with_id(0xB)]);
    let mut layers = vec![layer(0, 0, 0, StageTexCoord::Uv(0)); 6];
    let transforms = [
        StageTransform::Value(0),
        StageTransform::Value(0),
        StageTransform::Value(0),
        StageTransform::Value(0),
        StageTransform::None,
        StageTransform::Value(2),
    ];
    for (layer, transform) in layers.iter_mut().zip(transforms) {
        layer.transform = transform;
    }
    super::resolve_layered_slots(&mut layers, [0xB, 0xA, 0xC, 0, 0xB, 0xB], Some(&anims));
    let got: Vec<StageTransform> = layers.iter().map(|l| l.transform).collect();
    assert_eq!(
        got,
        [
            StageTransform::Value(1),
            StageTransform::Value(0),
            StageTransform::Value(0),
            StageTransform::Value(0),
            StageTransform::None,
            StageTransform::Value(2),
        ]
    );
}

/// **a generated `TRANSFORM` layer flags the channel it names
/// `0x20000000`**: over channels `[0xA, 0xB, 0xC]`, a flipping layer naming
/// `0xB` flags slot 1, one naming 0 (or an id no channel carries) flags slot 0,
/// a non-flipping layer naming `0xC` flags nothing; the flagged channel's
/// matrix ends in `v' = 0.5 - 0.5 v`. With no flipping layer the channels are
/// the same allocation.
///
/// Fails on: The store dropped (every channel unflagged), or a non-generated /
/// non-`TRANSFORM` layer flagging its channel.
#[test]
fn a_generated_transform_layer_flips_the_channel_it_names() {
    use eden_assets::animation::tex_anim::TEX_ANIM_V_FLIP;
    let still = |id: u32| TexAnim {
        id,
        base: [0.5, 0.5, 0.0],
        flags: 0,
        translate: Vec::new(),
        scale: Vec::new(),
    };
    let anims = uv_anims(vec![still(0xA), still(0xB), still(0xC)]);
    let same = anims.clone().with_flips([(false, 0xC)]);
    assert!(Arc::ptr_eq(&same.anims, &anims.anims));
    let flipped = anims.with_flips([(true, 0xB), (true, 0), (true, 0xD), (false, 0xC)]);
    let flags: Vec<bool> = flipped
        .anims
        .iter()
        .map(|a| a.flags & TEX_ANIM_V_FLIP != 0)
        .collect();
    assert_eq!(flags, [true, true, false]);
    // base 0.5 cancels the -0.5 pivot: identity, then the remap.
    let m = flipped.anims[1].affine(0);
    assert_eq!(m, [0.5, 0.0, 0.5, 0.0, -0.5, 0.5]);
    assert_eq!(flipped.anims[2].affine(0), [1.0, 0.0, 0.0, 0.0, 1.0, 0.0]);
    let none = UvAnims {
        anims: Arc::from(Vec::new()),
        ..flipped.clone()
    };
    assert!(none.with_flips([(true, 0)]).anims.is_empty());
}

/// **A later pass's textures join the decode set.** Fails on: pass 0's only
/// (its pass then refused as "texture not decoded").
#[test]
fn later_pass_textures_are_decoded() {
    let distinct = |layer: u32| Some(100 + layer);
    let stages = lower(&two_pass(0), &distinct, false).expect("lowers");
    let ids: Vec<u32> = MaterialStages::of_plain(stages).texture_ids().collect();
    assert_eq!(ids, [100, 101]);
}

/// **A blit-slot-3 layer lowers to a PLATE stage with a slot of its own**
/// (the prop's baked lightmap): marked, in the mask, and not sharing a slot
/// with a plain layer that names the same file, so an instance lightmap swaps
/// it alone. Fails on: The mark dropped or put on the wrong stage; the two
/// layers deduplicated into one slot (the swap would retexture the albedo too).
#[test]
fn a_slot_3_layer_is_a_plate_stage_with_its_own_slot() {
    let layers = [
        layer(0, 0, 0, StageTexCoord::Uv(0)),
        layer(1, 13, 0, StageTexCoord::Uv(1)),
    ];
    let same = |_: u32| Some(77);
    let stages = lower_blits(
        &layers,
        &same,
        &|layer| (layer == 1).then_some(BLIT_PLATE),
        &layered_transform,
        false,
    )
    .expect("lowers");
    let [s0, s1] = [stages.stages[0], stages.stages[1]];
    assert!(!s0.plate && s1.plate);
    assert_eq!(stages.plate_mask(), 0b10);
    assert_eq!(
        stages.textures,
        vec![Some(77), Some(77)],
        "one file, two slots"
    );
    assert_eq!((s0.slot, s1.slot), (Some(0), Some(1)));
    assert_eq!(stages.plate_slots().collect::<Vec<_>>(), [1]);
    let unmarked = lower(&layers, &same, false).expect("lowers");
    assert_eq!(unmarked.plate_mask(), 0);
    assert_eq!(unmarked.textures, vec![Some(77)]);
}

/// **A prop's colour finds the slots its blit layers read** (`271`,
/// blit 2, else 1): a layer naming blit 1 is its own slot, apart from a plain
/// layer on the same file, and `blit_slots` names that slot only. Fails on: The
/// blit dropped at lowering, the two layers deduplicated into one slot (the
/// colour would reach the plain layer), or `blit_slots` answering for another
/// blit.
#[test]
fn a_blit_1_layer_has_its_own_slot_for_a_prop_colour() {
    let layers = [
        layer(0, 0, 0, StageTexCoord::Uv(0)),
        layer(1, 13, 0, StageTexCoord::Uv(0)),
    ];
    let same = |_: u32| Some(77);
    let blit = |layer: u32| (layer == 1).then_some(1);
    let stages = lower_blits(&layers, &same, &blit, &|_| None, false).expect("lowers");
    assert_eq!(
        stages.textures,
        vec![Some(77), Some(77)],
        "one file, two slots"
    );
    assert_eq!(stages.blit_slots(1).collect::<Vec<_>>(), [1]);
    assert_eq!(stages.blit_slots(2).count(), 0);
    assert_eq!(stages.plate_slots().count(), 0, "blit 1 is not the plate");
}

/// **A composite-blit layer keeps its blit slot and a slot of its own**
/// (a player's atlas): stage 0 names blit 1 (armour), stage 1 none; it is no
/// plate. Fails on: The blit dropped; the two layers deduplicated into one slot
/// (the atlas would replace the env layer too); blit 1 read as a plate.
#[test]
fn a_composite_blit_layer_keeps_its_slot_and_its_own_texture() {
    let layers = [
        layer(0, 0, 0, StageTexCoord::Uv(0)),
        layer(1, 13, 0, StageTexCoord::Uv(1)),
    ];
    let same = |_: u32| Some(77);
    let blit = |layer: u32| (layer == 0).then_some(1);
    let stages = lower_blits(&layers, &same, &blit, &|_| None, false).expect("lowers");
    let [s0, s1] = [stages.stages[0], stages.stages[1]];
    assert_eq!((s0.blit, s1.blit), (Some(1), None));
    assert!(!s0.plate && !s1.plate);
    assert_eq!((s0.slot, s1.slot), (Some(0), Some(1)));
    assert_eq!(stages.plate_mask(), 0);
}

// ---------------------------------------------------------------- retail

/// A map from the retail archive (the same ids in another install's).
const TRIAGE_MAP: u32 = 214_476;
/// Its fountain: water geosets 0, 3 and 4 over stone geosets 1 and 2.
const FOUNTAIN: u32 = 208_645;
/// `1` turns a missing archive or map into a failure.
const REQUIRE_ENV: &str = "EDEN_REQUIRE_GAME_DAT";

/// **Retail: the fountain's water scrolls and its stone
/// does not.** The stone geosets' four textured stages (a `-3` reflection
/// plate and three mesh-UV layers) carry no `TexFlags::TRANSFORM`, so the
/// client gives them no matrix; the water's single layer does. Every part's
/// stage matrices are printed. Fails on: the stone's mesh-UV stages on slot 0;
/// the water losing its matrix. Skipped when the archive or the map is absent
/// unless `EDEN_REQUIRE_GAME_DAT=1`.
#[test]
#[ignore = "retail: needs EDEN_GAME_DAT"]
fn retail_the_fountain_scrolls_its_water_and_not_its_stone() {
    let path = std::env::var_os("EDEN_GAME_DAT").unwrap_or_default();
    let required = std::env::var(REQUIRE_ENV).as_deref() == Ok("1");
    let source = match eden_store::LegacyArchiveSource::open(std::path::Path::new(&path)) {
        Ok(source) => source,
        Err(error) => {
            assert!(
                !required,
                "{REQUIRE_ENV}=1 and the archive would not open: {error}"
            );
            println!("SKIPPED -- NOT A PASS: {error}");
            return;
        }
    };
    let props = crate::map_content::geometry::load_props(
        &source,
        TRIAGE_MAP,
        crate::map_content::geometry::PropPolicy::default(),
    );
    // (geoset, has a moving stage), one row per geoset of the fountain.
    let mut fountain = std::collections::BTreeMap::new();
    for i in 0..props.len() {
        let Some(origin) = props.part_origin(i) else {
            continue;
        };
        let Some(Ok(stages)) = props.part_stages(i, false) else {
            continue;
        };
        let moves = stages.uv_transforms(0, super::NO_SEQUENCE_TICK);
        if origin.model_id == FOUNTAIN {
            println!(
                "geoset {}: {:?}",
                origin.geoset,
                stages
                    .stages
                    .iter()
                    .zip(&moves)
                    .map(|(s, m)| (s.slot, s.tex_coord, m.is_some()))
                    .collect::<Vec<_>>()
            );
            fountain.insert(origin.geoset, moves.iter().any(Option::is_some));
        }
    }
    if fountain.is_empty() {
        assert!(
            !required,
            "{REQUIRE_ENV}=1 and map {TRIAGE_MAP} has no {FOUNTAIN}"
        );
        println!("SKIPPED -- NOT A PASS: no model {FOUNTAIN} on map {TRIAGE_MAP}");
        return;
    }
    let expected: std::collections::BTreeMap<u32, bool> =
        [(0, true), (1, false), (2, false), (3, true), (4, true)].into();
    assert_eq!(fountain, expected, "geoset -> scrolls");
}

/// **A material's ramp word names its colour ramp**: matched by id, refused for
/// a layered material with a pixel shader, on the sequence time under word1 bit
/// 2 else free-running, `b g r a` turned to RGBA and halved under mod2x. Fails
/// on a ramp picked by index, the pixel-shader gate dropped, the clock bit
/// misread, or the bytes left `b g r a`.
#[test]
fn a_material_word_names_its_colour_ramp() {
    use eden_assets::animation::color_anim::ColorAnim;
    let ramp = |id, colour: [u8; 4]| ColorAnim {
        id,
        ticks: vec![0, 1000],
        colours: vec![colour, colour],
    };
    let anims = UvAnims {
        ramps: Arc::from(vec![ramp(7, [1, 2, 3, 4]), ramp(9, [10, 20, 40, 200])]),
        ..uv_anims(Vec::new())
    };
    let track =
        |word, word1, eligible| super::TfactorTrack::of(Some(&anims), word, word1, eligible);
    assert_eq!(track(0, 0, true), None, "no word, no ramp");
    assert_eq!(track(8, 0, true), None, "no ramp with that id");
    assert_eq!(track(9, 0, false), None, "a pixel-shader material");
    let free = track(9, 0, true).expect("ramp 9");
    assert!(!free.sequence_clock);
    assert!(track(9, 4, true).expect("ramp 9").sequence_clock);
    assert_eq!(free.tfactor(5, 0, false), Some([40, 20, 10, 200]));
    assert_eq!(free.tfactor(5, 0, true), Some([20, 10, 5, 100]));
}

/// **A textured stage clamps the axes its texFlags name**:
/// `0x80` U, `0x100` V (`D3DTADDRESS_CLAMP`), else both wrap; a slot takes its
/// first stage's. Fails on: the bits ignored (every slot wraps) or swapped.
/// `0x1C2` is the retail Dragon Sword flame layer's word (op 4).
#[test]
fn a_stage_clamps_the_axes_its_tex_flags_name() {
    use super::StageAddress;
    let lowered = |flags| {
        lower(
            &[layer(0, 4, flags, StageTexCoord::Uv(0))],
            &|_| Some(1),
            false,
        )
        .expect("lowers")
    };
    let both = StageAddress {
        clamp_u: true,
        clamp_v: true,
        sampler_flags: 0,
        one_level: false,
    };
    let sword = lowered(0x1C2);
    assert_eq!(sword.stages[0].address, both);
    assert_eq!(sword.slot_addresses()[0], both);
    assert_eq!(sword.slot_addresses()[1], StageAddress::WRAP, "no slot 1");
    assert_eq!(lowered(0x42).slot_addresses()[0], StageAddress::WRAP);
    assert_eq!(
        lowered(0xC2).stages[0].address,
        StageAddress {
            clamp_u: true,
            clamp_v: false,
            sampler_flags: 0,
            one_level: false,
        }
    );
    assert_eq!(
        lowered(0x142).stages[0].address,
        StageAddress {
            clamp_u: false,
            clamp_v: true,
            sampler_flags: 0,
            one_level: false,
        }
    );
    // The filter bits ride along (LOD bias 0x8000).
    assert_eq!(
        StageAddress::of_tex_flags(0x0002_8180),
        StageAddress {
            sampler_flags: 0x0002_8000,
            ..both
        }
    );
}

/// A glow's 3-layer material: pass 0 is layer 1 MODULATE diffuse under row 7;
/// pass 1 the effect layer then layer 1, ending in the effect's op (3 -> 4).
/// Without the colour flag the effect stage is SELECTARG1 (`args 3`), with it
/// MODULATE by TFACTOR (`0x303`); an op-7 effect switches the alpha code to
/// `0x15`. Fails if the passes or stage counts are wrong, the final stage is
/// not the pass op with alpha `0x18`, the 3 -> 4 rewrite is lost, or the flags
/// pick the wrong arm.
#[test]
fn a_blob_effect_builds_the_clients_two_pass_glow() {
    use super::{AppendedLayer, ps_effect_program};
    let base = StageLayer {
        op: 0,
        tex_flags: 0x4_0000,
        tex_coord: StageTexCoord::Uv(0),
        transform: StageTransform::None,
        texture: 1,
    };
    let effect = |op: u32| AppendedLayer {
        op,
        tex_flags: 0,
        tex_coord: StageTexCoord::Generated(-3),
        texture: Some(7),
    };
    let passes = ps_effect_program(&base, &effect(3), 0).expect("builds");
    assert_eq!(passes.len(), 2);
    let codes = |p: &StagePass| -> Vec<(u32, u32, Option<u32>)> {
        p.stages
            .iter()
            .map(|s| (s.colour_op, s.alpha_op, s.texture))
            .collect()
    };
    assert_eq!(codes(&passes[0]), [(0xd, 0xe, Some(1)), (7, 0x18, None)]);
    assert_eq!(
        codes(&passes[1]),
        [(0, 0x10, Some(2)), (0x10, 0xe, Some(1)), (4, 0x18, None)]
    );
    assert_eq!(passes[1].stages[0].args, 3);
    assert_eq!(passes[1].stages[1].args, 2);
    assert_ne!(
        passes[1].stages[0].tex_flags & 0x100_0000,
        0,
        "generated texcoord"
    );
    let coloured = ps_effect_program(&base, &effect(14), 1).expect("builds");
    assert_eq!(coloured[1].stages[0].args, 0x303);
    assert_eq!(coloured[1].stages[0].colour_op, 0xd);
    assert_eq!(coloured[1].stages[2].colour_op, 14, "op 14 stays");
    let seven = ps_effect_program(&base, &effect(7), 0).expect("builds");
    assert_eq!(seven[1].stages[0].alpha_op, 0x15);
}

/// **A cloud's layered textures have one level**: those of every layered
/// material a cloud draws with, or whose own flag bit asks for it; the first
/// material naming a texture decides, and a blit layer's texture is counted by
/// its slot. The stages sampling such a file carry the mark, in later passes
/// too, and no other stage does.
/// **Fails if** the clouds' indices or the disk bit are ignored, a later
/// material overrides an earlier one, or the mark goes to every stage.
#[test]
fn a_clouds_layered_textures_have_one_level() {
    use eden_assets::material::layered::{LayeredLayer, LayeredMaterial};
    use eden_assets::material::types::{
        CombineOp, PixelShaderId, RawOpCode, TexCoordSource, TextureIndex,
    };
    use eden_assets::material::{LayeredMaterials, MaterialFlags, TexFlags};
    use std::collections::BTreeSet;

    // One layer per material: its flag byte and its texture's index.
    let model = |materials: &[(u8, u8)], combine: CombineOp| LayeredMaterials {
        materials: (0_u32..)
            .zip(materials)
            .map(|(at, &(b0, _))| LayeredMaterial {
                flags: MaterialFlags::decode(b0),
                sort_band: None,
                sort_raw: 0,
                unknown_word: 0,
                pixel_shader: PixelShaderId::new(0).expect("not reserved"),
                layer_start: at,
                layer_count: 1,
            })
            .collect(),
        layers: materials
            .iter()
            .map(|&(_, index)| LayeredLayer {
                tex_flags: TexFlags::decode(0),
                tex_coord: TexCoordSource::UvSet(0),
                tex_transform: 0,
                raw_op: RawOpCode::decode(0),
                texture: TextureIndex {
                    index,
                    flagged: false,
                },
                combine,
            })
            .collect(),
    };
    let file_of = |index: u8| Some(100 + u32::from(index));
    let one_level = |materials: &[(u8, u8)], combine, clouds: &[u32]| -> Vec<u32> {
        let clouds: BTreeSet<u32> = clouds.iter().copied().collect();
        super::one_level_textures(&model(materials, combine), &file_of, &clouds)
            .into_iter()
            .collect()
    };
    let plain = CombineOp::DEFAULT;
    let three = [(0, 0), (0, 1), (0x20, 2)];
    assert_eq!(one_level(&three, plain, &[1]), [101, 102]);
    assert_eq!(one_level(&three, plain, &[]), [102], "the disk bit alone");
    assert_eq!(one_level(&three, plain, &[9]), [102], "a binary cloud");
    let shared = [(0, 0), (0, 0)];
    assert!(one_level(&shared, plain, &[1]).is_empty(), "the first says");
    assert_eq!(one_level(&shared, plain, &[0]), [100]);
    // Two textures, one blit slot: the first holds it.
    let blit = CombineOp {
        value: 0,
        high_bit: false,
    };
    assert_eq!(one_level(&[(0, 0), (0, 1)], blit, &[1]), [0_u32; 0]);

    let two = lower(
        &[
            layer(0, 4, 0x182, StageTexCoord::Uv(0)),
            layer(1, 4, 0x182, StageTexCoord::Uv(0)),
        ],
        &|texture| Some(100 + texture),
        false,
    )
    .expect("lowers");
    let marked = MaterialStages::of_plain(two).with_one_level(&BTreeSet::from([101]));
    let stages = marked.get(false).expect("a program");
    let marks: Vec<(Option<u32>, bool)> = std::iter::once(stages)
        .chain(stages.later.iter().flatten().map(|pass| &pass.program))
        .flat_map(|program| {
            program.stages.iter().filter_map(|stage| {
                let file = program.textures[usize::from(stage.slot?)];
                Some((file, stage.address.one_level))
            })
        })
        .collect();
    assert!(marks.contains(&(Some(100), false)), "{marks:?}");
    assert!(marks.contains(&(Some(101), true)), "{marks:?}");
}
