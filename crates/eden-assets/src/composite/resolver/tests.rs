#![allow(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::unwrap_used,
    reason = "test arithmetic over small known values, and fixed-size table indexing"
)]

use super::*;
use crate::composite::appearance::AppearanceSlot;
use crate::composite::layout::COMPOSITE_TYPES;

const LISTS_PER_RACE: usize = 11 * COMPOSITE_TYPES;

/// `(race, profession, composite type) -> item ids`: one entry of the
/// count-prefixed list section, keyed rather than positional so a
/// fixture only names the lists it cares about.
type ListSpec<'a> = ((usize, usize, usize), &'a [u16]);

/// `(flags, fields)`: one sparse item record, the fields scattered by
/// the flags word's 11-bit presence mask.
type Record<'a> = (u32, &'a [u32]);

/// Packs one appearance field.
fn pack(slot: AppearanceSlot, value: u32) -> u32 {
    let desc = slot.desc();
    (value & (1_u32.wrapping_shl(desc.bits).wrapping_sub(1))).wrapping_shl(desc.shift)
}

/// A **synthesised** character. No real character record appears in this
/// crate — appearance travels with names and GUIDs, which are personal
/// data.
fn word(race: u32, sex: u32, profession: u32) -> u32 {
    pack(AppearanceSlot::Race, race)
        | pack(AppearanceSlot::Sex, sex)
        | pack(AppearanceSlot::Profession, profession)
}

/// Builds a composite data file in its on-disk shape. Same construction
/// as `data.rs`'s own fixture builder, kept local because that one is
/// private to its test module.
///
/// `lists` is `(race, profession, type) -> ids`; `records` is
/// `(flags, fields)` where the fields are scattered by the flags word's
/// 11-bit presence mask, exactly as the file stores them.
fn build(races: usize, lists: &[ListSpec<'_>], records: &[Record<'_>]) -> Vec<u8> {
    let mut out = vec![u8::try_from(races).unwrap()];
    for race in 0..races {
        for profession in 0..11 {
            for composite_type in 0..COMPOSITE_TYPES {
                let key = (race, profession, composite_type);
                let ids: &[u16] = lists
                    .iter()
                    .find(|(k, _)| *k == key)
                    .map_or(&[], |(_, ids)| ids);
                out.extend_from_slice(&u16::try_from(ids.len()).unwrap().to_le_bytes());
                for id in ids {
                    out.extend_from_slice(&id.to_le_bytes());
                }
            }
        }
    }
    assert_eq!(
        out.len(),
        1 + races * LISTS_PER_RACE * 2 + lists.iter().map(|(_, ids)| ids.len() * 2).sum::<usize>()
    );
    for (flags, fields) in records {
        out.extend_from_slice(&flags.to_le_bytes());
        for field in *fields {
            out.extend_from_slice(&field.to_le_bytes());
        }
    }
    out
}

/// Presence mask for fields 1..=n, i.e. "the record supplies its first
/// `n` fields densely".
const fn dense(n: u32) -> u32 {
    (1_u32 << n) - 1
}

/// Packs a composite type into an item record's flags word, where
/// `CompositeItem::composite_type` reads it back from: bits 31..22.
const fn typed(composite_type: u32, flags: u32) -> u32 {
    (composite_type << 22) | flags
}

/// A file with one race, one profession (3), and every type a
/// non-conflicting item id. Item `k` gets geometry `0x1000 + k` for sex 0
/// and `0x2000 + k` for sex 1, so a swapped field set is visible.
///
/// **Items 8..=11 are the worn pieces the replacement rule is tested
/// with**, and each declares its own composite type in its flags word
/// because that is where a worn piece's slot comes from:
///
/// | id | declared type | component | overlay bit | what it is for |
/// |---|---|---|---|---|
/// | 8 | 15 | 3 | clear | replaces base type 3 |
/// | 9 | 15 | 3 | **set** | draws over base type 3, which stays |
/// | 10 | 19 | 1 | clear | a slot with **no** base part under it |
/// | 11 | 15 | 3 | clear | geometry for sex 0 only — the `itemGeom == 0` arm |
///
/// Records 1..=7 deliberately declare type `0`. That is not laziness: it
/// is what makes `component` on a **base** part observably come from the
/// type it was looked up by rather than from the record (see
/// [`ModelPart::component`]). An implementation that read the record's type
/// instead would give every base part `component: None`, nothing would ever
/// be replaced, and the replacement tests below would fail.
fn one_race_file() -> Vec<u8> {
    // Skeleton types 1 and 2, then the four base-body types. Type 3's
    // list has two entries so "only the first id is used" is observable.
    let (skel1, skel2) = ([1_u16], [2_u16]);
    let (base3, base4, base5, base6) = ([3_u16, 30], [4_u16], [5_u16], [6_u16]);
    let lists: Vec<ListSpec<'_>> = vec![
        ((0, 3, 1), &skel1),
        ((0, 3, 2), &skel2),
        ((0, 3, 3), &base3),
        ((0, 3, 4), &base4),
        ((0, 3, 5), &base5),
        ((0, 3, 6), &base6),
    ];

    // Records 0..=11: id 0 is the "absent" slot, 1..=6 are the
    // parts above, 7 is a worn item with the overlay bit set and no
    // declared type, and 8..=11 are the typed worn pieces the table in
    // this function's docs describes.
    let mut records: Vec<(u32, Vec<u32>)> = Vec::new();
    records.push((0, vec![]));
    for k in 1..=6_u32 {
        records.push((
            dense(10),
            vec![0x1000 + k, 0, 0, 0, 0, 0x2000 + k, 0, 0, 0, 0],
        ));
    }
    records.push((
        dense(10) | ITEM_FLAG_OVERLAY,
        vec![0x1007, 0, 0, 0, 0, 0x2007, 0, 0, 0, 0],
    ));
    records.push((
        typed(15, dense(10)),
        vec![0x1008, 0, 0, 0, 0, 0x2008, 0, 0, 0, 0],
    ));
    records.push((
        typed(15, dense(10) | ITEM_FLAG_OVERLAY),
        vec![0x1009, 0, 0, 0, 0, 0x2009, 0, 0, 0, 0],
    ));
    records.push((
        typed(19, dense(10)),
        vec![0x100a, 0, 0, 0, 0, 0x200a, 0, 0, 0, 0],
    ));
    // Item 11 supplies only the sex-0 field set, so at sex 1 it resolves
    // to geometry 0.
    records.push((typed(15, dense(1)), vec![0x100b]));
    let records: Vec<Record<'_>> = records
        .iter()
        .map(|(f, v)| (*f, v.as_slice()))
        .collect::<Vec<_>>();
    build(1, &lists, &records)
}

/// [`word`], plus a face style and a hair style — the two fields the
/// splits consume. Still synthesised: no real character record appears in
/// this crate.
fn style_word(race: u32, profession: u32, face_style: u32, hair_style: u32) -> u32 {
    word(race, 0, profession)
        | pack(AppearanceSlot::FaceStyle, face_style)
        | pack(AppearanceSlot::HairStyle, hair_style)
}

/// A three-race file carrying **face and hair lists at every race**, so
/// that which race a style split to is observable in the result.
///
/// The lists are deliberately different lengths, and none of them matches
/// the option count for that race:
///
/// | type | race 0 | race 1 | race 2 |
/// |---|---|---|---|
/// | 11 — face, sex 0 | `10, 11, 12` | `13, 14` | `15` |
/// | 13 — hair, sex 0 | `16, 17` | `18` | `19, 20, 21` |
///
/// **That mismatch is the point.** `FACE_STYLE_OPTION_COUNT` says race 0
/// offers twelve faces to a profession-5 character and this file stores
/// three, so `ids[index % count]` is *exercised* rather than
/// being a no-op — an implementation that dropped the `%` would panic or
/// return nothing for most styles. It also means a resolver that read the
/// wrong race returns a well-formed id from the wrong list, which is the
/// failure this fixture is shaped to catch.
///
/// Items 30 and 31 are worn head pieces declaring composite type 17
/// (component 2, hair's), 30 with a clear overlay bit and 31 with it set.
fn three_race_file() -> Vec<u8> {
    let (skel, base) = ([1_u16], [2_u16]);
    let (face0, face1, face2) = ([10_u16, 11, 12], [13_u16, 14], [15_u16]);
    let (hair0, hair1, hair2) = ([16_u16, 17], [18_u16], [19_u16, 20, 21]);
    let mut lists: Vec<ListSpec<'_>> = Vec::new();
    // Both professions the tests use, so the Warrior branch has somewhere
    // to resolve to as well.
    for profession in [1_usize, 5] {
        lists.push(((0, profession, 1), &skel));
        for composite_type in [3_usize, 4, 5, 6] {
            lists.push(((0, profession, composite_type), &base));
        }
        lists.push(((0, profession, 11), &face0));
        lists.push(((1, profession, 11), &face1));
        lists.push(((2, profession, 11), &face2));
        lists.push(((0, profession, 13), &hair0));
        lists.push(((1, profession, 13), &hair1));
        lists.push(((2, profession, 13), &hair2));
    }

    // Records 0..=31. Item `k` gets geometry `0x1000 + k` for sex 0 and
    // `0x2000 + k` for sex 1, and declares type 0, so a base or style
    // part's component demonstrably comes from the type it was looked up
    // by rather than from its record.
    let mut records: Vec<(u32, Vec<u32>)> = vec![(0, vec![])];
    for k in 1..=29_u32 {
        records.push((
            dense(10),
            vec![0x1000 + k, 0, 0, 0, 0, 0x2000 + k, 0, 0, 0, 0],
        ));
    }
    records.push((
        typed(17, dense(10)),
        vec![0x101e, 0, 0, 0, 0, 0x201e, 0, 0, 0, 0],
    ));
    records.push((
        typed(17, dense(10) | ITEM_FLAG_OVERLAY),
        vec![0x101f, 0, 0, 0, 0, 0x201f, 0, 0, 0, 0],
    ));
    let records: Vec<Record<'_>> = records
        .iter()
        .map(|(f, v)| (*f, v.as_slice()))
        .collect::<Vec<_>>();
    build(3, &lists, &records)
}

fn parsed(bytes: &[u8]) -> CompositeData {
    CompositeData::parse(bytes).expect("synthesised file parses")
}

#[test]
fn resolves_skeleton_and_base_body_for_sex_0() {
    crate::composite::layout::use_test_components();
    let data = parsed(&one_race_file());
    let m = resolve(&data, word(0, 0, 3), &[], 0).unwrap();

    assert_eq!(m.skeleton.composite_type, Some(1));
    assert_eq!(m.skeleton.item_id, 1);
    assert_eq!(m.skeleton.geometry, 0x1001);

    let types: Vec<_> = m.parts.iter().map(|p| p.composite_type).collect();
    assert_eq!(types, vec![Some(3), Some(4), Some(5), Some(6)]);
    let geom: Vec<_> = m.parts.iter().map(|p| p.geometry).collect();
    assert_eq!(geom, vec![0x1003, 0x1004, 0x1005, 0x1006]);
}

/// The one reading that would silently corrupt output rather than fail:
/// word 6, not word 1, for sex 1.
#[test]
fn sex_1_takes_the_second_field_set() {
    crate::composite::layout::use_test_components();
    let data = parsed(&one_race_file());
    let m = resolve(&data, word(0, 1, 3), &[], 0).unwrap();
    assert_eq!(m.skeleton.geometry, 0x2001);
    let geom: Vec<_> = m.parts.iter().map(|p| p.geometry).collect();
    assert_eq!(geom, vec![0x2003, 0x2004, 0x2005, 0x2006]);
}

/// Only bit 0 of the flags is read: `(flags & 1) + 1`.
#[test]
fn skeleton_type_follows_flag_bit_0() {
    crate::composite::layout::use_test_components();
    let data = parsed(&one_race_file());
    assert_eq!(skeleton_type(0), 1);
    assert_eq!(skeleton_type(1), 2);
    assert_eq!(skeleton_type(0xFFFF_FFFE), 1);
    assert_eq!(skeleton_type(0xFFFF_FFFF), 2);

    let m = resolve(&data, word(0, 0, 3), &[], 1).unwrap();
    assert_eq!(m.skeleton.composite_type, Some(2));
    assert_eq!(m.skeleton.item_id, 2);
    assert_eq!(m.skeleton.geometry, 0x1002);
}

/// Only the first id of every list is used —
/// type 3's list has two entries here.
#[test]
fn only_the_first_id_of_a_list_is_used() {
    crate::composite::layout::use_test_components();
    let data = parsed(&one_race_file());
    assert_eq!(data.ids_with_fallback(0, 3, 3), &[3, 30]);
    let m = resolve(&data, word(0, 0, 3), &[], 0).unwrap();
    assert_eq!(m.parts[0].item_id, 3);
}

/// Items 7 and 5 both declare type `0`, which the (made-up) component table maps to "not
/// composited", so neither claims a slot and the four base parts all
/// survive. That is the *append* half on its own, kept separate from the
/// replacement tests below.
#[test]
fn worn_items_append_in_order_and_carry_the_overlay_bit() {
    crate::composite::layout::use_test_components();
    let data = parsed(&one_race_file());
    let m = resolve(&data, word(0, 0, 3), &[7, 5], 0).unwrap();
    assert_eq!(m.parts.len(), 6);

    let worn = &m.parts[4];
    assert_eq!(worn.composite_type, None);
    assert_eq!(worn.component, None, "type 0 is not composited");
    assert_eq!(worn.item_id, 7);
    assert_eq!(worn.geometry, 0x1007);
    assert!(
        worn.keeps_base_part,
        "item flag 0x4000 is the overlay bit, and set means the base stays"
    );

    assert_eq!(m.parts[5].item_id, 5);
    assert!(!m.parts[5].keeps_base_part);
}

/// **A worn item with the overlay bit CLEAR replaces the base part in its
/// component slot.** Item 8 declares type 15, which the (made-up) table maps to
/// component 3 — the same component base type 3 occupies.
///
/// Fails when the replacement is skipped, when the polarity is inverted, or
/// when a base part's component comes from its record rather than from its
/// looked-up type, since these records declare type 0.
#[test]
fn a_worn_item_with_the_overlay_bit_clear_replaces_the_base_part() {
    crate::composite::layout::use_test_components();
    let data = parsed(&one_race_file());
    let m = resolve(&data, word(0, 0, 3), &[8], 0).unwrap();

    let types: Vec<_> = m.parts.iter().map(|p| p.composite_type).collect();
    assert_eq!(
        types,
        vec![Some(4), Some(5), Some(6), None],
        "base type 3 is replaced by item 8; the other three base parts, \
         which no worn item covers, survive"
    );
    assert!(
        !m.parts.iter().any(|p| p.composite_type == Some(3)),
        "the naked part under the armour must not be emitted"
    );
    assert_eq!(m.parts[3].item_id, 8);
    assert_eq!(m.parts[3].component, Component::new(3));
    assert!(!m.parts[3].keeps_base_part);

    // **And it is KEPT, in `blit_only`.** Without this line a resolver that simply deletes
    // the suppressed part passes this test. See `ResolvedModel::blit_only`.
    assert_eq!(
        m.blit_only
            .iter()
            .map(|p| p.composite_type)
            .collect::<Vec<_>>(),
        vec![Some(3)],
        "the replaced base part keeps its texture blit"
    );
    assert_eq!(m.blit_only[0].geometry, 0x1003, "and its real file id");

    // The skeleton is not a component and is never replaceable.
    assert_eq!(m.skeleton.component, None);
    assert_eq!(m.skeleton.geometry, 0x1001);
}

/// **The same item with the bit SET leaves both.** Item 9 is item 8 with
/// `ITEM_FLAG_OVERLAY` and nothing else changed, which is what makes this
/// the polarity control rather than a second happy path.
///
/// Fails on an implementation that replaces unconditionally, and on an inverted
/// polarity.
#[test]
fn a_worn_item_with_the_overlay_bit_set_leaves_the_base_part() {
    crate::composite::layout::use_test_components();
    let data = parsed(&one_race_file());
    let m = resolve(&data, word(0, 0, 3), &[9], 0).unwrap();

    let types: Vec<_> = m.parts.iter().map(|p| p.composite_type).collect();
    assert_eq!(types, vec![Some(3), Some(4), Some(5), Some(6), None]);
    assert_eq!(m.parts[4].item_id, 9);
    assert!(m.parts[4].keeps_base_part);
    assert_eq!(m.parts[4].component, Component::new(3));
}

/// **The NEITHER case: a worn item whose component slot holds no base
/// part.** Item 10 declares type 19, and the (made-up) table maps it to 1 — a
/// component no base part fills.
///
/// Fails on an implementation that drops a base part per worn item rather than
/// per component.
#[test]
fn a_worn_item_in_a_slot_with_no_base_part_replaces_nothing() {
    crate::composite::layout::use_test_components();
    let data = parsed(&one_race_file());
    let m = resolve(&data, word(0, 0, 3), &[10], 0).unwrap();

    let types: Vec<_> = m.parts.iter().map(|p| p.composite_type).collect();
    assert_eq!(types, vec![Some(3), Some(4), Some(5), Some(6), None]);
    assert_eq!(m.parts[4].component, Component::new(1));
    assert!(!m.parts[4].keeps_base_part);
}

/// **A worn piece with no geometry replaces nothing.** Item 11 declares type 15 and has
/// a clear overlay bit, so it claims component 3 — but it supplies no
/// geometry for sex 1, and a part with no geometry replaces nothing.
/// Erasing the body for it would leave a hole in the character.
///
/// The same item at sex 0 *does* replace, which is what makes the geometry
/// test observable rather than an untested branch.
///
/// Fails on a rule that tests only the overlay bit.
#[test]
fn a_worn_item_with_no_geometry_for_this_sex_replaces_nothing() {
    crate::composite::layout::use_test_components();
    let data = parsed(&one_race_file());

    let m1 = resolve(&data, word(0, 1, 3), &[11], 0).unwrap();
    assert_eq!(m1.parts[4].geometry, 0, "absent for sex 1");
    assert_eq!(
        m1.parts
            .iter()
            .map(|p| p.composite_type)
            .collect::<Vec<_>>(),
        vec![Some(3), Some(4), Some(5), Some(6), None],
        "a worn piece with no geometry must not erase the body under it"
    );
    // Nothing was suppressed, so nothing is blit-only. This is the
    // negative control on `blit_only`: without it, a partition that moved
    // parts unconditionally would pass every other assertion here.
    assert_eq!(m1.blit_only, []);

    let m0 = resolve(&data, word(0, 0, 3), &[11], 0).unwrap();
    assert_eq!(m0.parts[3].geometry, 0x100b);
    assert!(!m0.parts.iter().any(|p| p.composite_type == Some(3)));
    assert_eq!(
        m0.blit_only
            .iter()
            .map(|p| p.composite_type)
            .collect::<Vec<_>>(),
        vec![Some(3)],
        "at sex 0 the same item DOES suppress, and the base part is kept \
         for its blit -- which is what makes the empty case above a \
         control rather than a coincidence"
    );
}

/// **An empty face or hair list is REPORTED, not substituted.**
/// [`one_race_file`] stores no list at composite type 11 or 13, and this
/// module does not substitute another.
///
/// Fails on a resolver that falls back to another race's list, or to the base
/// body's, or that drops the condition silently.
#[test]
fn an_absent_face_or_hair_list_is_reported_not_guessed() {
    crate::composite::layout::use_test_components();
    let data = parsed(&one_race_file());

    let m0 = resolve(&data, word(0, 0, 3), &[], 0).unwrap();
    assert_eq!(
        m0.unresolved
            .iter()
            .map(|u| u.composite_type)
            .collect::<Vec<_>>(),
        vec![face_type(m0.appearance.sex), hair_type(m0.appearance.sex)],
    );
    assert_eq!(
        [face_type(m0.appearance.sex), hair_type(m0.appearance.sex)],
        [11, 13]
    );
    for u in &m0.unresolved {
        assert!(u.reason.contains("substitution search"), "{}", u.reason);
    }

    // The two types follow sex, which is what makes them
    // `11 - (sex != 0)` and `13 - (sex != 0)` rather than constants.
    let m1 = resolve(&data, word(0, 1, 3), &[], 0).unwrap();
    assert_eq!(
        m1.unresolved
            .iter()
            .map(|u| u.composite_type)
            .collect::<Vec<_>>(),
        vec![10, 12]
    );

    // No part claims a face or hair type, so an absent one cannot be
    // mistaken for a resolved one.
    for part in m0.parts.iter().chain(std::iter::once(&m0.skeleton)) {
        assert!(!matches!(part.composite_type, Some(10..=13)));
    }
}

/// **Face and hair resolve, at the race the STYLE names rather than the
/// character's.** The fixture is built so that reading the character's own race
/// instead would give a different, equally well-formed answer.
///
/// Profession 5 at sex 0 offers 12, 7 and 8 faces
/// ([`super::style::FACE_STYLE_OPTION_COUNT`]), so style 14 is race 1's
/// face 2 and style 20 is race 2's face 1. Its hair counts are 8, 8 and 9,
/// so style 18 is race 2's hair 2.
///
/// Fails on indexing the character's own race, on not subtracting the earlier
/// races' counts, on taking `ids[0]` the way a base part does, and on a
/// transposed option-count table.
#[test]
fn face_and_hair_resolve_at_the_race_the_style_names() {
    crate::composite::layout::use_test_components();
    let data = parsed(&three_race_file());

    // Style 14 -> race 1, face 2; the race-1 face list is [13, 14] so
    // `2 % 2` wraps to id 13. Hair 18 -> race 2, hair 2 -> id 21.
    let m = resolve(&data, style_word(0, 5, 14, 18), &[], 0).unwrap();
    let face = m
        .parts
        .iter()
        .find(|p| p.composite_type == Some(11))
        .unwrap();
    let hair = m
        .parts
        .iter()
        .find(|p| p.composite_type == Some(13))
        .unwrap();
    assert!(m.unresolved.is_empty(), "{:?}", m.unresolved);
    assert_eq!(face.item_id, 13);
    assert_eq!(face.geometry, 0x100d);
    assert_eq!(face.component, Component::new(0), "type 11's");
    assert_eq!(hair.item_id, 21);
    assert_eq!(hair.geometry, 0x1015);
    assert_eq!(hair.component, Component::new(2), "type 13's");

    // The character's race is 0 throughout, so a resolver reading its own
    // race would have returned the race-0 lists — which hold entirely
    // different ids. That is what makes the assertions above about the
    // split rather than about the fixture.
    assert_eq!(m.appearance.race.index(), 0);
    assert_eq!(data.ids(0, 5, 11), &[10, 11, 12]);
    assert_eq!(data.ids(0, 5, 13), &[16, 17]);

    // Face and hair sit with the base body, and the whole set is the four
    // base types plus the two.
    assert_eq!(
        m.parts.iter().map(|p| p.composite_type).collect::<Vec<_>>(),
        vec![Some(3), Some(4), Some(5), Some(6), Some(11), Some(13)]
    );
}

/// **Two different characters get two different faces.** A resolver that
/// returned a constant would pass every test above.
///
/// The five styles are neither consecutive nor equal to their indices, and
/// they straddle all three races plus the uncovered branch.
///
/// Fails on a split that collapses onto one race, an index that is discarded,
/// or `ids[0]` for a style part.
#[test]
fn different_face_styles_give_different_faces() {
    crate::composite::layout::use_test_components();
    let data = parsed(&three_race_file());
    // Race 0 holds three faces, race 1 two, race 2 one. Styles 1, 5, 12,
    // 20 and 30 land on race 0 twice (at different ids), then race 1,
    // race 2, and the uncovered branch — and none of the five equals its
    // position in this list, so a resolver returning the loop index would
    // be caught rather than accidentally right.
    let ids: Vec<u16> = [1_u32, 5, 12, 20, 30]
        .into_iter()
        .map(|style| {
            let m = resolve(&data, style_word(0, 5, style, 0), &[], 0).unwrap();
            m.parts
                .iter()
                .find(|p| p.composite_type == Some(11))
                .unwrap()
                .item_id
        })
        .collect();
    assert_eq!(ids, vec![11, 12, 13, 15, 10]);
    assert_eq!(
        ids.iter().collect::<std::collections::HashSet<_>>().len(),
        5,
        "five styles must not collapse onto one face: {ids:?}"
    );
}

/// **The one hair split with no defined answer refuses visibly.** A
/// Warrior (profession 1) at sex 0 with a hair style of `26..=31` has no
/// defined answer. Eden reports the hair component instead of
/// returning the neighbouring index the generic arm would give.
///
/// Fails on an implementation that falls through to the generic split there, or
/// that returns `WARRIOR_SEX0_RACE2`'s last entry. Styles 18..=25 in the same
/// fixture resolve, which is what makes the refusal about the band rather than
/// about the profession.
#[test]
fn the_warrior_hair_band_with_no_client_answer_refuses() {
    crate::composite::layout::use_test_components();
    let data = parsed(&three_race_file());

    for style in 26..32_u32 {
        let m = resolve(&data, style_word(0, 1, 0, style), &[], 0).unwrap();
        assert!(
            !m.parts.iter().any(|p| p.composite_type == Some(13)),
            "style {style} must produce no hair part"
        );
        let hair = m
            .unresolved
            .iter()
            .find(|u| u.composite_type == 13)
            .unwrap_or_else(|| panic!("style {style} must report the hair component"));
        assert!(hair.reason.contains("Warrior at sex 0"), "{}", hair.reason);
    }

    // ...and the band immediately below it resolves, so the refusal is
    // not simply "Warriors have no hair".
    let m = resolve(&data, style_word(0, 1, 0, 25), &[], 0).unwrap();
    assert!(m.parts.iter().any(|p| p.composite_type == Some(13)));
    assert_eq!(m.unresolved, []);
}

/// **A worn head item replaces the hair part**, on the same rule that lets
/// a chest piece replace the naked torso. Item 30 declares
/// composite type 17, which the (made-up) table maps to component 2 — hair's
/// component — and carries a clear overlay bit.
///
/// Fails on a resolver that places face or hair outside the replacement filter,
/// or gives them no component.
#[test]
fn a_worn_head_item_replaces_the_hair_part() {
    crate::composite::layout::use_test_components();
    let data = parsed(&three_race_file());

    let m = resolve(&data, style_word(0, 5, 14, 18), &[30], 0).unwrap();
    assert!(
        !m.parts.iter().any(|p| p.composite_type == Some(13)),
        "the hair under the helmet must not be emitted"
    );
    assert!(
        m.parts.iter().any(|p| p.composite_type == Some(11)),
        "the face is a different component and survives"
    );
    assert_eq!(m.parts.last().unwrap().item_id, 30);
    assert_eq!(m.parts.last().unwrap().component, Component::new(2));

    // The hair keeps its texture blit, exactly as any other suppressed
    // base component does — `ResolvedModel::blit_only`.
    assert_eq!(
        m.blit_only
            .iter()
            .map(|p| p.composite_type)
            .collect::<Vec<_>>(),
        vec![Some(13)]
    );

    // The same item with the overlay bit set leaves the hair, which is the
    // polarity control rather than a second happy path.
    let m = resolve(&data, style_word(0, 5, 14, 18), &[31], 0).unwrap();
    assert!(m.parts.iter().any(|p| p.composite_type == Some(13)));
    assert_eq!(m.blit_only, []);
}

/// The campaign fallback, end to end: a race-0 character whose profession
/// is a campaign one finds nothing at race 0 and resolves through its
/// campaign's race. Without it the character resolves to nothing at all.

#[test]
fn a_campaign_profession_resolves_through_the_campaign_fallback() {
    crate::composite::layout::use_test_components();
    // The made-up chapters map profession 10 to chapter 2, so an empty
    // race-0 list redirects to race 2 - 1 == 1.
    crate::composite::use_test_profession_chapters();
    let (skel, base) = ([1_u16], [2_u16]);
    let lists: Vec<ListSpec<'_>> = vec![
        ((1, 10, 1), &skel),
        ((1, 10, 3), &base),
        ((1, 10, 4), &base),
        ((1, 10, 5), &base),
        ((1, 10, 6), &base),
    ];
    let records: Vec<Record<'_>> = vec![
        (0, &[]),
        (dense(10), &[0x1001, 0, 0, 0, 0, 0x2001, 0, 0, 0, 0]),
        (dense(10), &[0x1002, 0, 0, 0, 0, 0x2002, 0, 0, 0, 0]),
    ];
    let data = parsed(&build(3, &lists, &records));

    // Nothing is stored at the character's own race.
    assert_eq!(data.ids(0, 10, 3), []);

    let m = resolve(&data, word(0, 0, 10), &[], 0).unwrap();
    assert_eq!(m.appearance.race.index(), 0, "the race is not rewritten");
    assert_eq!(m.skeleton.geometry, 0x1001);
    assert_eq!(
        m.parts.iter().map(|p| p.geometry).collect::<Vec<_>>(),
        vec![0x1002; 4]
    );

    // A chapter-0 profession gets no fallback and fails instead.
    let err = resolve(&data, word(0, 0, 1), &[], 0).unwrap_err();
    assert_eq!(
        err,
        ResolveError::NoIds {
            composite_type: 1,
            race: 0,
            profession: 1,
        }
    );
}

#[test]
fn rejects_an_out_of_range_appearance_word() {
    crate::composite::layout::use_test_components();
    let data = parsed(&one_race_file());
    let err = resolve(&data, pack(AppearanceSlot::Race, 3), &[], 0).unwrap_err();
    assert_eq!(
        err,
        ResolveError::Appearance(AppearanceError::Race { value: 3 })
    );

    let err = resolve(&data, pack(AppearanceSlot::Profession, 15), &[], 0).unwrap_err();
    assert_eq!(
        err,
        ResolveError::Appearance(AppearanceError::Profession { value: 15 })
    );
}

/// Item id `0` means "absent" and is never a valid lookup, even though the
/// record exists.
#[test]
fn rejects_item_id_zero_and_ids_past_the_table() {
    crate::composite::layout::use_test_components();
    let data = parsed(&one_race_file());
    assert_eq!(
        resolve(&data, word(0, 0, 3), &[0], 0).unwrap_err(),
        ResolveError::UnknownItem { item_id: 0 }
    );
    assert_eq!(
        resolve(&data, word(0, 0, 3), &[9999], 0).unwrap_err(),
        ResolveError::UnknownItem { item_id: 9999 }
    );
}

/// A list naming an id the item table does not have.
#[test]
fn rejects_a_base_list_pointing_past_the_item_table() {
    crate::composite::layout::use_test_components();
    let skel = [500_u16];
    let lists: Vec<ListSpec<'_>> = vec![((0, 3, 1), &skel)];
    let records: Vec<Record<'_>> = vec![(0, &[])];
    let data = parsed(&build(1, &lists, &records));
    assert_eq!(
        resolve(&data, word(0, 0, 3), &[], 0).unwrap_err(),
        ResolveError::UnknownItem { item_id: 500 }
    );
}

/// A one-race file whose five base lists all name item 1.
fn base_lists_file(records: &[Record<'_>]) -> CompositeData {
    crate::composite::layout::use_test_components();
    let all = [1_u16];
    let lists: Vec<ListSpec<'_>> = [1, 3, 4, 5, 6]
        .into_iter()
        .map(|slot| ((0, 3, slot), &all[..]))
        .collect();
    parsed(&build(1, &lists, records))
}

/// A base part whose record has no geometry for this sex is refused; a **worn**
/// item in the same state is carried through as `0`. Sex 0 resolves both,
/// which is what makes the sex selector observable.
#[test]
fn missing_geometry_for_this_sex_refuses_a_base_part_but_not_a_worn_item() {
    // Sex 0 has geometry; sex 1's word 6 is absent.
    let data = base_lists_file(&[(0, &[]), (dense(1), &[0x1001])]);
    assert_eq!(
        resolve(&data, word(0, 0, 3), &[], 0)
            .unwrap()
            .skeleton
            .geometry,
        0x1001
    );
    assert_eq!(
        resolve(&data, word(0, 1, 3), &[], 0).unwrap_err(),
        ResolveError::NoGeometry {
            composite_type: 1,
            item_id: 1,
            sex: 1,
        }
    );

    let data = base_lists_file(&[
        (0, &[]),
        (dense(10), &[0x1001, 0, 0, 0, 0, 0x2001, 0, 0, 0, 0]),
        // Item 2 supplies only the sex-0 set.
        (dense(1), &[0x1002]),
    ]);
    let m = resolve(&data, word(0, 1, 3), &[2], 0).unwrap();
    assert_eq!(m.parts.last().unwrap().geometry, 0, "absent, not defaulted");
    let m = resolve(&data, word(0, 0, 3), &[2], 0).unwrap();
    assert_eq!(m.parts.last().unwrap().geometry, 0x1002);
}

mod properties {
    use super::super::resolve;
    use super::{one_race_file, parsed};

    quickcheck::quickcheck! {
        /// No appearance word, worn list or flags word makes the
        /// resolver panic over a well-formed data file.
        fn qc_resolve_never_panics(word: u32, worn: Vec<u16>, flags: u32) -> bool {
            let data = parsed(&one_race_file());
            let _ = resolve(&data, word, &worn, flags);
            true
        }
    }
}
