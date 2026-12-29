#![allow(
    clippy::integer_division,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    reason = "test arithmetic over small known values"
)]

use super::*;
use crate::composite::item::ItemFiles;

fn prof(n: u8) -> Profession {
    Profession::new(n).expect("profession in range")
}
fn sex(n: u8) -> Sex {
    Sex::new(n).expect("sex in range")
}
fn comp(n: u8) -> Component {
    Component::new(n).expect("component in range")
}

fn item(flags: u32) -> CompositeItem {
    CompositeItem {
        flags,
        sex0: ItemFiles {
            geometry: 10,
            colour_a: 20,
            mask_a: 30,
            colour_b: 40,
            mask_b: 50,
        },
        sex1: ItemFiles {
            geometry: 11,
            colour_a: 21,
            mask_a: 31,
            colour_b: 41,
            mask_b: 51,
        },
        ground_file_id: 0,
    }
}

#[test]
fn ceil_pow2_matches_its_definition() {
    for v in [0u32, 1, 2, 3, 4, 5, 7, 8, 63, 64, 65, 128, 192, 256, 512] {
        let got = ceil_pow2(v);
        assert!(got.is_power_of_two() || got == 0, "{v} -> {got}");
        assert!(got >= v, "{v} -> {got}");
        if v > 1 {
            assert!(got < v.saturating_mul(2), "{v} -> {got} is not tight");
        }
    }
    assert_eq!(ceil_pow2(0), 0);
    assert_eq!(ceil_pow2(192), 256);
    assert_eq!(ceil_pow2(256), 256);
}

/// [`plan_component`] for profession 0, with one colour for both pairs.
fn plan3(
    item: &CompositeItem,
    res: CompositeRes,
    sex: Sex,
    component: Component,
    colour: Option<ColorShift>,
) -> Vec<TextureBlit> {
    plan_component(item, res, prof(0), sex, component, colour, colour)
}

/// Pair B goes to the skin atlas with op 1, pair A to the armour atlas
/// with op 0, in that order.
#[test]
fn pair_order_slots_and_ops_match_the_client() {
    let plan = plan3(&item(0), CompositeRes::Full, sex(0), comp(3), None);
    assert_eq!(plan.len(), 2);
    assert_eq!(plan[0].slot, TexBlitId::Skin);
    assert_eq!(plan[1].slot, TexBlitId::Armour);
    assert!(plan[0].steps.iter().all(|s| s.op == BlitOp::ALPHA_BLEND));
    assert!(plan[1].steps.iter().all(|s| s.op == BlitOp::COPY));
}

#[test]
fn a_pair_with_no_colour_image_contributes_nothing() {
    let mut it = item(0);
    it.sex0.colour_b = 0;
    let plan = plan3(&it, CompositeRes::Full, sex(0), comp(3), None);
    assert_eq!(plan.len(), 1);
    assert_eq!(plan[0].slot, TexBlitId::Armour);
}

/// Without a colour the client takes the form without a mask: one step per
/// rect, no mask, no work texture.
#[test]
fn undyed_blit_is_one_step_per_rect() {
    let plan = plan3(
        &item(0x0380_0000),
        CompositeRes::Full,
        sex(0),
        comp(3),
        None,
    );
    let armour = plan.iter().find(|b| b.slot == TexBlitId::Armour).unwrap();
    let rects = blt_rects(prof(0), sex(0), TexBlitId::Armour, comp(3));
    assert_eq!(rects.len(), 2);
    assert_eq!(armour.steps.len(), 2);
    assert!(armour.work.is_none());
    assert!(armour.mask_file_id.is_none());
    assert!(armour.colour.is_none());
    assert!(armour.steps.iter().all(|s| s.source == BlitSource::Work));
}

/// With a mask and a colour: two steps per rect, undyed first to establish
/// RGB and alpha, then the dyed copy with op 3.
#[test]
fn dyed_blit_is_two_steps_per_rect_in_the_documented_order() {
    let dye = ColorShift::prop_tint(4);
    let plan = plan3(
        &item(0x0380_0000),
        CompositeRes::Full,
        sex(0),
        comp(3),
        Some(dye),
    );
    let armour = plan.iter().find(|b| b.slot == TexBlitId::Armour).unwrap();
    assert_eq!(armour.steps.len(), 4);
    assert_eq!(armour.colour, Some(dye));
    assert_eq!(armour.mask_file_id, Some(30));
    assert!(armour.work.is_some());
    for pair in armour.steps.chunks(2) {
        assert_eq!(pair[0].source, BlitSource::Source);
        assert_eq!(pair[0].op, BlitOp::COPY);
        assert_eq!(pair[1].source, BlitSource::Work);
        assert_eq!(pair[1].op, BlitOp::BLEND_RGB_KEEP_DEST_ALPHA);
        // Both passes cover exactly the same destination and source area.
        assert_eq!(pair[0].placed, pair[1].placed);
    }
}

/// A colour with no mask image still dyes — the whole piece, through a
/// plain duplicate of the source: no working texture, one step per rect,
/// and the colour kept on the blit.
///
/// Two ways to reach it: a type below 14 (the threshold forces the mask
/// bit with no image), and bit `0x800` on pair B.
#[test]
fn colour_without_a_mask_file_dyes_the_whole_piece() {
    let dye = ColorShift::prop_tint(1);
    let mut below = item(0x0340_0000);
    below.sex0.mask_a = 0;
    let mut forced = item(0x0380_0800);
    forced.sex0.mask_b = 0;
    for (it, slot) in [(below, TexBlitId::Armour), (forced, TexBlitId::Skin)] {
        let plan = plan3(&it, CompositeRes::Full, sex(0), comp(3), Some(dye));
        let blit = plan.iter().find(|b| b.slot == slot).unwrap();
        assert_eq!(blit.colour, Some(dye), "{slot:?}");
        assert!(blit.mask_file_id.is_none());
        assert!(blit.work.is_none());
        assert_eq!(blit.steps.len(), 2);
        assert!(blit.steps.iter().all(|s| s.source == BlitSource::Work));
    }
    // No mask bit at all (type >= 14, no image, no 0x800): undyed.
    let mut off = item(0x0380_0000);
    off.sex0.mask_a = 0;
    let plan = plan3(&off, CompositeRes::Full, sex(0), comp(3), Some(dye));
    let armour = plan.iter().find(|b| b.slot == TexBlitId::Armour).unwrap();
    assert_eq!(armour.colour, None);
}

/// Source rects are bounding-box relative and the destination is not.
#[test]
fn source_rects_are_bounding_box_relative() {
    let plan = plan3(&item(0), CompositeRes::Full, sex(0), comp(3), None);
    let armour = plan.iter().find(|b| b.slot == TexBlitId::Armour).unwrap();
    // Component 3 of profession 0 / sex 0's armour layout is
    // (0,0,256,256) + (256,0,512,128); their union starts at the origin,
    // so pick a component whose bbox does not.
    assert_eq!(
        armour.bbox,
        Rect {
            x0: 0,
            y0: 0,
            x1: 512,
            y1: 256
        }
    );

    let skin = plan.iter().find(|b| b.slot == TexBlitId::Skin).unwrap();
    // Skin component 3 is (256,128,512,256) + (384,0,512,128): bbox
    // (256,0)-(512,256), so the first rect's source origin is (0,128).
    assert_eq!(
        skin.bbox,
        Rect {
            x0: 256,
            y0: 0,
            x1: 512,
            y1: 256
        }
    );
    assert_eq!(skin.steps[0].placed.dest_x, 256);
    assert_eq!(skin.steps[0].placed.dest_y, 128);
    assert_eq!(
        skin.steps[0].placed.src,
        Rect {
            x0: 0,
            y0: 128,
            x1: 256,
            y1: 256
        }
    );
    assert_eq!(skin.steps[1].placed.dest_x, 384);
    assert_eq!(skin.steps[1].placed.dest_y, 0);
    assert_eq!(
        skin.steps[1].placed.src,
        Rect {
            x0: 128,
            y0: 0,
            x1: 256,
            y1: 128
        }
    );
}

/// Half resolution halves every destination and source coordinate, and
/// switches the load to the paired `N + 1` file id — at one sex, so that
/// what moves between the two plans is the quality and not the field set.
#[test]
fn half_resolution_halves_the_geometry_and_repoints_the_files() {
    let full = plan3(&item(0), CompositeRes::Full, sex(0), comp(3), None);
    let half = plan3(&item(0), CompositeRes::Half, sex(0), comp(3), None);
    for (f, h) in full.iter().zip(half.iter()) {
        assert_eq!(h.bbox.x0 * 2, f.bbox.x0);
        assert_eq!(h.bbox.x1 * 2, f.bbox.x1);
        assert_eq!(h.bbox.y1 * 2, f.bbox.y1);
        assert_eq!(h.steps.len(), f.steps.len());
        for (fs, hs) in f.steps.iter().zip(h.steps.iter()) {
            assert_eq!(hs.placed.dest_x * 2, fs.placed.dest_x);
            assert_eq!(hs.placed.dest_y * 2, fs.placed.dest_y);
            assert_eq!(hs.placed.src.x1 * 2, fs.placed.src.x1);
        }
        // quality 2 -> id, quality 1 -> id + 1.
        assert_eq!(h.colour_file_id, f.colour_file_id + 1);
    }
}

/// A component absent from this layout yields a blit with no steps, not a
/// missing entry — the same "loop ran zero times" the client produces.
#[test]
fn a_component_with_no_rects_yields_no_steps() {
    // Component 7 is empty in every skin and armour layout; only the
    // emblem slot uses it.
    let plan = plan3(&item(0), CompositeRes::Full, sex(0), comp(7), None);
    assert_eq!(plan.len(), 2);
    assert!(plan.iter().all(|b| b.steps.is_empty()));
    assert!(plan.iter().all(|b| b.bbox.is_empty()));
}

/// Sex 1 reads the record's other five-word set: a different set of `.dat`
/// ids at the same resolution. The resolution is `Full` in both plans below and
/// the file ids still differ.
#[test]
fn sex_selects_the_other_file_set() {
    let colour_of = |s: Sex| {
        plan3(&item(0), CompositeRes::Full, s, comp(3), None)
            .iter()
            .find(|b| b.slot == TexBlitId::Armour)
            .expect("armour blit")
            .colour_file_id
    };
    assert_eq!(colour_of(sex(0)), 20);
    assert_eq!(colour_of(sex(1)), 21);
}

#[test]
fn blit_op_bits_are_self_consistent() {
    assert_eq!(BlitOp::COPY.raw(), 0);
    assert_eq!(BlitOp::ALPHA_BLEND.raw(), 1);
    assert_eq!(BlitOp::BLEND_RGB_KEEP_DEST_ALPHA.raw(), 3);
    assert_eq!(BlitOp::COPY_ALPHA.raw(), 4);
    assert_eq!(BlitOp::BLEND_ALPHA.raw(), 5);
    assert!(BlitOp::BLEND_RGB_KEEP_DEST_ALPHA.blends());
    assert!(BlitOp::BLEND_RGB_KEEP_DEST_ALPHA.preserves_dest_alpha());
    assert!(!BlitOp::BLEND_RGB_KEEP_DEST_ALPHA.preserves_dest_rgb());
    assert!(BlitOp::COPY_ALPHA.preserves_dest_rgb());
    assert!(!BlitOp::COPY_ALPHA.blends());
    for op in [
        BlitOp::COPY,
        BlitOp::ALPHA_BLEND,
        BlitOp::BLEND_RGB_KEEP_DEST_ALPHA,
        BlitOp::COPY_ALPHA,
        BlitOp::BLEND_ALPHA,
    ] {
        assert!(op.is_legal(), "op {} rejected", op.raw());
    }
    assert!(!BlitOp(6).is_legal());
}

/// Every step of every plan, over the whole profession/sex/component
/// space, stays inside its destination slot. This is the composition of
/// the layout tables with the rect arithmetic, checked end to end.
#[test]
fn no_planned_step_escapes_its_slot() {
    use crate::composite::layout::slot_desc;
    let dye = ColorShift::prop_tint(2);
    for p in 0..11u8 {
        for s in 0..2u8 {
            for c in 0..8u8 {
                for res in [CompositeRes::Full, CompositeRes::Half] {
                    let plan = plan_component(
                        &item(0),
                        res,
                        prof(p),
                        sex(s),
                        comp(c),
                        Some(dye),
                        Some(dye),
                    );
                    for blit in &plan {
                        let d = slot_desc(blit.slot);
                        let scale = res.scale();
                        for step in &blit.steps {
                            let w = step.placed.src.width();
                            let h = step.placed.src.height();
                            assert!(
                                step.placed.dest_x + w <= d.width / scale
                                    && step.placed.dest_y + h <= d.height / scale,
                                "p{p} s{s} c{c} {res:?}: step {step:?} escapes {d:?}"
                            );
                            if let Some(work) = blit.work {
                                assert!(
                                    step.placed.src.x1 <= work.width
                                        && step.placed.src.y1 <= work.height,
                                    "p{p} s{s} c{c}: src {:?} escapes work {work:?}",
                                    step.placed.src
                                );
                            }
                        }
                    }
                }
            }
        }
    }
}
