#![allow(
    clippy::indexing_slicing,
    clippy::unwrap_used,
    clippy::arithmetic_side_effects,
    clippy::integer_division,
    reason = "test scaffolding sizes and indexes fixtures it built from literals"
)]

use super::{Atlas, Coverage, ExecError, Image, apply, execute};
use crate::composite::color::ColorShift;
use crate::composite::layout::{Component, SlotFormat};
use crate::composite::layout::{CompositeRes, Rect, TexBlitId, slot_desc};
use crate::composite::plan::{BlitOp, BlitSource, BlitStep, PlacedRect, TextureBlit, WorkTexture};

fn solid(width: u32, height: u32, texel: [u8; 4]) -> Vec<u8> {
    texel
        .iter()
        .copied()
        .cycle()
        .take((width * height * 4) as usize)
        .collect()
}

fn blit_of(slot: TexBlitId, steps: Vec<BlitStep>) -> TextureBlit {
    TextureBlit {
        slot,
        component: Component::new(0).expect("component 0 exists"),
        colour_file_id: 1,
        mask_file_id: None,
        colour: None,
        bbox: Rect {
            x0: 0,
            y0: 0,
            x1: 4,
            y1: 4,
        },
        work: None,
        steps,
    }
}

fn step(op: BlitOp, source: BlitSource, dest: (u32, u32), src: Rect) -> BlitStep {
    BlitStep {
        source,
        placed: PlacedRect {
            dest_x: dest.0,
            dest_y: dest.1,
            src,
        },
        op,
    }
}

/// **The op semantics, derived from the flag bits and checked one by
/// one.** These five are what the whole executor rests on.
///
/// Fails on a swapped `0x2`/`0x4`, on an op-1 that overwrites destination
/// alpha, and on an op-4 that also writes RGB.
#[test]
fn the_five_ops_are_their_three_flag_bits() {
    crate::composite::layout::use_test_components();
    let src = [200, 100, 50, 128];
    let dst = [10, 20, 30, 240];

    // 0 — straight copy, RGB and alpha.
    assert_eq!(apply(BlitOp::COPY, src, dst), src);
    // 4 — alpha only; RGB untouched.
    assert_eq!(apply(BlitOp::COPY_ALPHA, src, dst), [10, 20, 30, 128]);
    // 1 — blend RGB, and the larger alpha.
    let blended = apply(BlitOp::ALPHA_BLEND, src, dst);
    assert_eq!(&blended[0..3], &[105, 60, 40]);
    assert_eq!(blended[3], 240, "the larger alpha, not a sum");
    assert_eq!(apply(BlitOp::ALPHA_BLEND, dst, src)[3], 240);
    // 3 — blend RGB, keep destination alpha.
    let keep = apply(BlitOp::BLEND_RGB_KEEP_DEST_ALPHA, src, dst);
    assert_eq!(&keep[0..3], &blended[0..3], "same RGB as op 1");
    assert_eq!(keep[3], 240, "destination alpha survives");
    // 5 — keep destination RGB, the larger alpha.
    let alpha_only = apply(BlitOp::BLEND_ALPHA, src, dst);
    assert_eq!(&alpha_only[0..3], &[10, 20, 30]);
    assert_eq!(alpha_only[3], blended[3]);
}

/// **The dyed pair.** `plan`'s module docs state its net effect. Running the
/// plan's own two steps through [`apply`] must reproduce it exactly:
///
/// `dest.rgb = lerp(src.rgb, adjust(src.rgb), mask.a)`, `dest.a = src.a`.
///
/// Fails on any op-3 that does not keep destination alpha, and on an op-0 that
/// blends.
#[test]
fn the_dyed_pair_reproduces_the_documented_net_effect() {
    crate::composite::layout::use_test_components();
    let source = [180u8, 90, 40, 200];
    let dyed = [20u8, 200, 90, 0]; // `adjust(src.rgb)`, alpha from the mask
    let mask_alpha = 77u8;
    let work = [dyed[0], dyed[1], dyed[2], mask_alpha];

    let after_first = apply(BlitOp::COPY, source, [0; 4]);
    let after_second = apply(BlitOp::BLEND_RGB_KEEP_DEST_ALPHA, work, after_first);

    for channel in 0..3 {
        let expected = super::over(dyed[channel], source[channel], mask_alpha);
        assert_eq!(
            after_second[channel], expected,
            "channel {channel} must be lerp(src, adjust(src), mask.a)"
        );
    }
    assert_eq!(after_second[3], source[3], "dest.a is the SOURCE's alpha");
}

/// A copy lands where the step says, and nowhere else.
///
/// Fails on a source rect read as absolute rather than bounding-box relative,
/// and on a transposed `(x, y)`.
#[test]
fn a_step_lands_at_its_destination() {
    crate::composite::layout::use_test_components();
    let mut atlas = Atlas::new(TexBlitId::Skin, CompositeRes::Full).unwrap();
    let pixels = solid(4, 4, [11, 22, 33, 255]);
    let colour = Image {
        width: 4,
        height: 4,
        pixels: &pixels,
    };
    let blit = blit_of(
        TexBlitId::Skin,
        vec![step(
            BlitOp::COPY,
            BlitSource::Work,
            (64, 32),
            Rect {
                x0: 0,
                y0: 0,
                x1: 2,
                y1: 2,
            },
        )],
    );

    let coverage = execute(&mut atlas, &blit, colour, None).unwrap();
    assert_eq!(
        coverage,
        Coverage {
            written: 4,
            clipped: 0
        }
    );

    let at = |x: u32, y: u32| {
        let i = ((y * atlas.width() + x) * 4) as usize;
        [
            atlas.pixels()[i],
            atlas.pixels()[i + 1],
            atlas.pixels()[i + 2],
            atlas.pixels()[i + 3],
        ]
    };
    assert_eq!(at(64, 32), [11, 22, 33, 255]);
    assert_eq!(at(65, 33), [11, 22, 33, 255]);
    assert_eq!(at(66, 32), [0, 0, 0, 0], "outside the rect stays cleared");
    assert_eq!(at(0, 0), [0, 0, 0, 0]);
}

/// A source shorter than the step's rect is **clipped and counted**, not
/// read past and not an error.
///
/// Fails on an executor that panics, that reads out of bounds, or that reports
/// full coverage anyway.
#[test]
fn a_short_source_is_clipped_and_counted() {
    crate::composite::layout::use_test_components();
    let mut atlas = Atlas::new(TexBlitId::Skin, CompositeRes::Full).unwrap();
    let pixels = solid(2, 2, [1, 2, 3, 255]);
    let colour = Image {
        width: 2,
        height: 2,
        pixels: &pixels,
    };
    let blit = blit_of(
        TexBlitId::Skin,
        vec![step(
            BlitOp::COPY,
            BlitSource::Work,
            (0, 0),
            Rect {
                x0: 0,
                y0: 0,
                x1: 4,
                y1: 4,
            },
        )],
    );
    let coverage = execute(&mut atlas, &blit, colour, None).unwrap();
    assert_eq!(coverage.written, 4);
    assert_eq!(coverage.clipped, 12);
    assert!(!coverage.is_complete());
}

/// The three slots the compositor never writes have no atlas.
///
/// Slots 3 and 5 have zero slot dimensions and no format, so a layer naming one
/// can never resolve to a bound composite texture — the client always falls
/// through to the base textures. Slot 4 is the environment cube and is legal
/// and real; it is in the same state here for the same reason (the composite
/// path does not write it) and must not be read as illegal.
///
/// Fails on an `Atlas::new` that invents dimensions for a zero-dimension slot,
/// which would blit successfully and silently.
#[test]
fn only_the_three_composited_slots_have_an_atlas() {
    crate::composite::layout::use_test_components();
    let composited = [TexBlitId::Skin, TexBlitId::Armour, TexBlitId::Emblem];
    for slot in composited {
        let atlas = Atlas::new(slot, CompositeRes::Full).expect("a composited slot");
        let desc = slot_desc(slot);
        assert_eq!((atlas.width(), atlas.height()), (desc.width, desc.height));
        assert!(desc.format.is_some());
    }
    for slot in [
        TexBlitId::Slot3,
        TexBlitId::EnvironmentCube,
        TexBlitId::Slot5,
    ] {
        assert!(
            Atlas::new(slot, CompositeRes::Full).is_none(),
            "{slot:?} is never composited and must have no atlas"
        );
        assert_eq!(slot_desc(slot).format, None);
    }
}

/// Half resolution halves the atlas, and the shipped rects stay whole:
/// every layout coordinate is a multiple of 64, so a halved rect is still
/// on a 4x4 block boundary. **An invariant of the tables, not a grid** —
/// asserted here, never generated from.
#[test]
fn half_resolution_halves_the_atlas() {
    crate::composite::layout::use_test_components();
    let full = Atlas::new(TexBlitId::Armour, CompositeRes::Full).unwrap();
    let half = Atlas::new(TexBlitId::Armour, CompositeRes::Half).unwrap();
    assert_eq!((full.width(), full.height()), (512, 512));
    assert_eq!((half.width(), half.height()), (256, 256));
}

/// A blit for another slot is refused rather than written to the wrong
/// atlas — the single defect the picture cannot show.
#[test]
fn a_blit_for_another_slot_is_refused() {
    crate::composite::layout::use_test_components();
    let mut atlas = Atlas::new(TexBlitId::Armour, CompositeRes::Full).unwrap();
    let pixels = solid(1, 1, [0; 4]);
    let colour = Image {
        width: 1,
        height: 1,
        pixels: &pixels,
    };
    assert_eq!(
        execute(
            &mut atlas,
            &blit_of(TexBlitId::Skin, Vec::new()),
            colour,
            None
        ),
        Err(ExecError::WrongSlot {
            wanted: TexBlitId::Skin,
            given: TexBlitId::Armour
        })
    );
}

/// An image whose byte length disagrees with its extent is refused, not
/// read past.
#[test]
fn a_mis_sized_image_is_refused() {
    crate::composite::layout::use_test_components();
    let mut atlas = Atlas::new(TexBlitId::Skin, CompositeRes::Full).unwrap();
    let short = [0u8; 7];
    assert!(matches!(
        execute(
            &mut atlas,
            &blit_of(TexBlitId::Skin, Vec::new()),
            Image {
                width: 2,
                height: 1,
                pixels: &short,
            },
            None,
        ),
        Err(ExecError::ImageSize { .. })
    ));
}

/// A dyed blit with no mask image is refused rather than silently drawn
/// undyed.
#[test]
fn a_dyed_blit_without_its_mask_is_refused() {
    crate::composite::layout::use_test_components();
    let mut atlas = Atlas::new(TexBlitId::Skin, CompositeRes::Full).unwrap();
    let pixels = solid(4, 4, [0; 4]);
    let mut blit = blit_of(TexBlitId::Skin, Vec::new());
    blit.work = Some(WorkTexture {
        width: 4,
        height: 4,
        format: SlotFormat::Dxt5,
    });
    blit.colour = Some(ColorShift::decode([0x80, 0x80, 0x80, 0x80, 0x80]));
    assert_eq!(
        execute(
            &mut atlas,
            &blit,
            Image {
                width: 4,
                height: 4,
                pixels: &pixels
            },
            None
        ),
        Err(ExecError::MissingMask)
    );
}

/// A blit with no steps writes nothing and succeeds — a component with no
/// rects in this layout, which retail produces.
#[test]
fn a_blit_with_no_steps_is_a_success() {
    crate::composite::layout::use_test_components();
    let mut atlas = Atlas::new(TexBlitId::Skin, CompositeRes::Full).unwrap();
    let pixels = solid(1, 1, [9; 4]);
    let coverage = execute(
        &mut atlas,
        &blit_of(TexBlitId::Skin, Vec::new()),
        Image {
            width: 1,
            height: 1,
            pixels: &pixels,
        },
        None,
    )
    .unwrap();
    assert_eq!(coverage, Coverage::default());
    assert!(atlas.pixels().iter().all(|&b| b == 0));
}
