#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::integer_division,
    clippy::arithmetic_side_effects,
    reason = "test arithmetic over small known values"
)]

use super::*;

fn all_slots() -> impl Iterator<Item = (Profession, Sex, TexBlitId)> {
    (0..CHAR_PROFESSIONS as u8).flat_map(|p| {
        (0..CHAR_APPEARANCE_SEXES as u8).flat_map(move |s| {
            (0..MODEL_NUM_TEX_BLITIDS).filter_map(move |b| {
                Some((Profession::new(p)?, Sex::new(s)?, TexBlitId::from_index(b)?))
            })
        })
    })
}

/// **The mapping, on the client's own table.** Disk byte `n` stores
/// `COMBINE_TABLE[n]`, and `blit_slot_for` must invert exactly that: disk
/// `0` is the sentinel, disk `1` is skin, disk `2` is armour, disk `3` is
/// the emblem.
///
/// Fails on a mapping that forgets the `+1` bias (every layer shifts one slot),
/// and on one that reads the sentinel `6` as slot `0` (hair and eyes wear skin,
/// invisibly on every prop).
#[test]
fn the_blit_slot_is_the_plus_one_biased_disk_byte() {
    // The `0x80` bit on the texture byte keeps op 5 from folding away;
    // every other disk value ignores it.
    let slot_of = |disk: u8| blit_slot_for(CombineOp::decode(disk, 0x80));
    assert_eq!(slot_of(0), None, "disk 0 is `no blit texture`");
    assert_eq!(slot_of(1), Some(TexBlitId::Skin));
    assert_eq!(slot_of(2), Some(TexBlitId::Armour));
    assert_eq!(slot_of(3), Some(TexBlitId::Emblem));
    assert_eq!(slot_of(4), Some(TexBlitId::Slot3));
    assert_eq!(slot_of(5), Some(TexBlitId::EnvironmentCube));
    assert_eq!(slot_of(6), Some(TexBlitId::Slot5));
    for disk in 7..=0x1F {
        assert_eq!(slot_of(disk), None, "disk {disk} folds to the sentinel");
    }
}

/// The `0x20` bit rides along and must not reach the slot index.
///
/// Fails on `blit_slot_for` reading a raw byte instead of `CombineOp::value`.
#[test]
fn the_high_bit_does_not_change_the_slot() {
    for disk in 0u8..=6 {
        assert_eq!(
            blit_slot_for(CombineOp::decode(disk, 0x80)),
            blit_slot_for(CombineOp::decode(disk | 0x20, 0x80)),
        );
    }
}

/// A layer resolving to slot 3 or 5 can never resolve to a *bound* composite
/// atlas: both have zero slot dimensions and no format, so the client always
/// falls through to `baseTexs`.
///
/// Note what this is **not**: it is not "3 and 5 never appear". Both are
/// expressible on disk (bytes `4` and `6`) and a correct decode may well
/// produce them — which is exactly why the assertion is on
/// `is_composited` and not on the slot. Slot 4 is the environment cube,
/// legal and real, and is excluded from the *illegality* reading for that
/// reason even though it shares the `false`.
///
/// Fails on an `is_composited` derived from the slot index rather than from the
/// slot formats.
#[test]
fn slots_three_and_five_are_never_composited() {
    assert!(!is_composited(TexBlitId::Slot3));
    assert!(!is_composited(TexBlitId::Slot5));
    assert!(!is_composited(TexBlitId::EnvironmentCube));
    for slot in [TexBlitId::Skin, TexBlitId::Armour, TexBlitId::Emblem] {
        assert!(is_composited(slot), "{slot:?} is a composite destination");
    }
}

fn rects_of(p: Profession, s: Sex, b: TexBlitId) -> Vec<Rect> {
    (0..COMPOSITE_COMPONENTS as u8)
        .filter_map(Component::new)
        .flat_map(|c| blt_rects(p, s, b, c).iter().copied())
        .collect()
}

/// The ninth offset is the client's total, and must equal the rect array's
/// length. A mistyped offset or a dropped rect breaks this.
#[test]
fn every_layout_offsets_table_is_monotonic_and_total() {
    for (i, layout) in LAYOUTS.iter().enumerate() {
        for w in layout.offsets.windows(2) {
            assert!(
                w[0] <= w[1],
                "layout {i} offsets not monotonic: {:?}",
                layout.offsets
            );
        }
        assert_eq!(
            layout.offsets[COMPOSITE_COMPONENTS] as usize,
            layout.rects.len(),
            "layout {i} total offset does not match its rect array"
        );
    }
}

#[test]
fn layout_index_only_names_layouts_that_exist() {
    for &i in &LAYOUT_INDEX {
        assert!(
            (i as usize) < LAYOUTS.len(),
            "layout index {i} out of range"
        );
    }
    // Every layout is reachable; an unreferenced one would mean a
    // mistyped pointer table.
    for i in 0..LAYOUTS.len() as u8 {
        assert!(LAYOUT_INDEX.contains(&i), "layout {i} is never used");
    }
}

/// Slots 3-5 carry the same degenerate entry for every profession and sex,
/// and slot 2 the same single emblem rect.
#[test]
fn unused_and_emblem_slots_are_uniform() {
    for (p, s, b) in all_slots() {
        match b {
            TexBlitId::Emblem => {
                let all = rects_of(p, s, b);
                assert_eq!(all, vec![r(0, 0, 256, 128)]);
                // Component 7 only.
                for c in 0..7u8 {
                    let c = Component::new(c).unwrap();
                    assert_eq!(blt_rects(p, s, b, c), []);
                }
            }
            TexBlitId::Slot3 | TexBlitId::EnvironmentCube | TexBlitId::Slot5 => {
                assert_eq!(rects_of(p, s, b), vec![r(0, 0, 0, 0)]);
            }
            TexBlitId::Skin | TexBlitId::Armour => {}
        }
    }
}

/// Every rect fits its slot. A transposed or shifted coordinate escapes
/// the slot and is caught here.
#[test]
fn every_rect_is_inside_its_slot() {
    for (p, s, b) in all_slots() {
        let desc = slot_desc(b);
        for rect in rects_of(p, s, b) {
            assert!(
                rect.x0 <= rect.x1 && rect.y0 <= rect.y1,
                "{rect:?} inverted"
            );
            if desc.width == 0 {
                assert!(rect.is_empty(), "{rect:?} in a zero-size slot");
                continue;
            }
            assert!(
                rect.x1 <= desc.width && rect.y1 <= desc.height,
                "prof {} sex {} slot {b:?}: {rect:?} escapes {}x{}",
                p.index(),
                s.index(),
                desc.width,
                desc.height
            );
        }
    }
}

/// Every coordinate in the shipped tables is a multiple of 64, which is
/// what makes half resolution an exact integer divide.
#[test]
fn every_coordinate_is_a_multiple_of_64() {
    for (p, s, b) in all_slots() {
        for rect in rects_of(p, s, b) {
            for v in [rect.x0, rect.y0, rect.x1, rect.y1] {
                assert_eq!(v % 64, 0, "prof {} slot {b:?}: {rect:?}", p.index());
            }
        }
    }
}

/// **The check on the tables.** Rasterise each layout's distinct rects onto a
/// 64-texel grid: every cell must be covered exactly once, in every skin,
/// armour and emblem layout (profession 7's skin included). One mistyped
/// coordinate produces a double-covered cell and an uncovered one, and fails
/// here.
#[test]
fn distinct_rects_tile_their_slot_exactly() {
    const CELL: u32 = 64;
    for (p, s, b) in all_slots() {
        let desc = slot_desc(b);
        if desc.width == 0 {
            continue;
        }
        let mut distinct: Vec<Rect> = Vec::new();
        for rect in rects_of(p, s, b) {
            if !distinct.contains(&rect) {
                distinct.push(rect);
            }
        }
        let (cols, rows) = ((desc.width / CELL) as usize, (desc.height / CELL) as usize);
        let mut cover = vec![0u32; cols * rows];
        for rect in &distinct {
            for cy in (rect.y0 / CELL)..(rect.y1 / CELL) {
                for cx in (rect.x0 / CELL)..(rect.x1 / CELL) {
                    cover[cy as usize * cols + cx as usize] += 1;
                }
            }
        }
        for (i, &n) in cover.iter().enumerate() {
            let (cx, cy) = ((i % cols) as u32 * CELL, (i / cols) as u32 * CELL);
            assert_eq!(
                n,
                1,
                "prof {} sex {} slot {b:?}: cell ({cx},{cy}) covered {n} times",
                p.index(),
                s.index()
            );
        }
    }
}

/// Slot 0 is *not* uniform across professions.
#[test]
fn skin_layout_is_not_uniform_across_professions() {
    let s0 = Sex::new(0).unwrap();
    let common = rects_of(Profession::new(0).unwrap(), s0, TexBlitId::Skin);
    let p5 = rects_of(Profession::new(5).unwrap(), s0, TexBlitId::Skin);
    let p6 = rects_of(Profession::new(6).unwrap(), s0, TexBlitId::Skin);
    let p7 = rects_of(Profession::new(7).unwrap(), s0, TexBlitId::Skin);
    assert_ne!(common, p5);
    assert_ne!(common, p7);
    assert_eq!(p5, p6, "professions 5 and 6 share one skin layout");
    assert_eq!(common.len(), 8);
    assert_eq!(p5.len(), 5);
    assert_eq!(p7.len(), 7);
    // ... and it *is* uniform across the other eight.
    for prof in [0u8, 1, 2, 3, 4, 8, 9, 10] {
        for sex in 0..CHAR_APPEARANCE_SEXES as u8 {
            let p = Profession::new(prof).unwrap();
            let sx = Sex::new(sex).unwrap();
            assert_eq!(
                rects_of(p, sx, TexBlitId::Skin),
                common,
                "prof {prof} sex {sex}"
            );
        }
    }
}

#[test]
fn armour_layout_varies_by_sex() {
    let p0 = Profession::new(0).unwrap();
    let male = rects_of(p0, Sex::new(0).unwrap(), TexBlitId::Armour);
    let female = rects_of(p0, Sex::new(1).unwrap(), TexBlitId::Armour);
    assert_ne!(male, female);
    // The female layout drops component 0 entirely.
    let c0 = Component::new(0).unwrap();
    assert_eq!(
        blt_rects(p0, Sex::new(0).unwrap(), TexBlitId::Armour, c0).len(),
        1
    );
    assert_eq!(
        blt_rects(p0, Sex::new(1).unwrap(), TexBlitId::Armour, c0),
        []
    );
}

/// Without a test table the client's stands: types 0..=2 are not
/// composited, the rest feed every component, and type 4 feeds component 6.
#[test]
fn without_a_test_table_the_clients_stands() {
    let fed: Vec<Option<u8>> = (0..COMPOSITE_TYPES as u32)
        .map(|ty| component_for_type(ty).map(Component::index))
        .collect();
    assert_eq!(fed.iter().take_while(|c| c.is_none()).count(), 3);
    assert!(fed.iter().skip(3).all(Option::is_some));
    assert_eq!(fed.get(4), Some(&Some(6)));
    for c in 0..COMPOSITE_COMPONENTS as u8 {
        assert!(fed.contains(&Some(c)), "component {c}");
    }
}

/// Over the made-up table: `8` reads as "not composited", every component
/// `0..=7` is fed by at least one type, and a type past the table has none.
#[test]
fn composite_type_mapping_reads_the_table() {
    use_test_components();
    for ty in 0..3 {
        assert!(
            component_for_type(ty).is_none(),
            "type {ty} should be non-composited"
        );
    }
    assert_eq!(component_for_type(4).map(Component::index), Some(4));
    assert_eq!(component_for_type(19).map(Component::index), Some(1));
    assert!(component_for_type(COMPOSITE_TYPES as u32).is_none());
    assert!(component_for_type(u32::MAX).is_none());
    for c in 0..COMPOSITE_COMPONENTS as u8 {
        assert!(
            (0..COMPOSITE_TYPES as u32)
                .any(|ty| component_for_type(ty).map(Component::index) == Some(c)),
            "component {c} is fed by no composite type"
        );
    }
}

#[test]
fn bounded_indices_refuse_out_of_range() {
    assert!(Profession::new(10).is_some());
    assert!(Profession::new(11).is_none());
    assert!(Sex::new(1).is_some());
    assert!(Sex::new(2).is_none());
    assert!(Component::new(7).is_some());
    assert!(Component::new(8).is_none());
    assert!(TexBlitId::from_index(5).is_some());
    assert!(TexBlitId::from_index(6).is_none());
}

#[test]
fn bounding_box_is_the_union() {
    assert_eq!(bounding_box(&[]), None);
    let rs = [r(256, 128, 512, 256), r(384, 0, 512, 128)];
    assert_eq!(bounding_box(&rs), Some(r(256, 0, 512, 256)));
}

#[test]
fn slot_descriptions_match_the_client_tables() {
    assert_eq!(
        slot_desc(TexBlitId::Skin),
        SlotDesc {
            width: 512,
            height: 256,
            format: Some(SlotFormat::Dxt1)
        }
    );
    assert_eq!(
        slot_desc(TexBlitId::Armour),
        SlotDesc {
            width: 512,
            height: 512,
            format: Some(SlotFormat::Dxt5)
        }
    );
    assert_eq!(
        slot_desc(TexBlitId::Emblem),
        SlotDesc {
            width: 256,
            height: 128,
            format: Some(SlotFormat::Dxt5)
        }
    );
    for slot in [
        TexBlitId::Slot3,
        TexBlitId::EnvironmentCube,
        TexBlitId::Slot5,
    ] {
        assert_eq!(slot_desc(slot).format, None);
        assert_eq!(slot_desc(slot).width, 0);
    }
    assert_eq!(SlotFormat::Dxt1.gr_pixel_format(), 15);
    assert_eq!(SlotFormat::Dxt5.gr_pixel_format(), 19);
}
