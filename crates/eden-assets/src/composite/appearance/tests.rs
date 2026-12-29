#![allow(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::unwrap_used,
    reason = "test arithmetic over small known values, and fixed-size table indexing"
)]

use super::*;

/// The client's 96-byte appearance-slot table.
const RAW_TABLE: [u8; 96] = [
    0x00, 0x00, 0x00, 0x00, 0x0f, 0x00, 0x00, 0x00, 0x05, 0x00, 0x00, 0x00, //
    0x01, 0x00, 0x00, 0x00, 0x0a, 0x00, 0x00, 0x00, 0x05, 0x00, 0x00, 0x00, //
    0x02, 0x00, 0x00, 0x00, 0x18, 0x00, 0x00, 0x00, 0x06, 0x00, 0x00, 0x00, //
    0x03, 0x00, 0x00, 0x00, 0x14, 0x00, 0x00, 0x00, 0x04, 0x00, 0x00, 0x00, //
    0x04, 0x00, 0x00, 0x00, 0x1e, 0x00, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00, //
    0x05, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x04, 0x00, 0x00, 0x00, //
    0x06, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, //
    0x07, 0x00, 0x00, 0x00, 0x05, 0x00, 0x00, 0x00, 0x05, 0x00, 0x00, 0x00, //
];

fn word_at(offset: usize) -> u32 {
    u32::from_le_bytes(RAW_TABLE[offset..offset + 4].try_into().unwrap())
}

/// The table matches the bytes, field by field.
#[test]
fn table_matches_the_bytes() {
    for (i, desc) in S_APPEARANCE_SLOT.iter().enumerate() {
        let base = i * 0xc;
        assert_eq!(desc.slot, word_at(base), "slot {i}");
        assert_eq!(desc.shift, word_at(base + 4), "shift {i}");
        assert_eq!(desc.bits, word_at(base + 8), "bits {i}");
    }
}

/// The client re-checks this on every unpack, so a
/// row that broke it would be a row the
/// client would trap on.
#[test]
fn slot_field_is_its_own_index() {
    for (i, desc) in S_APPEARANCE_SLOT.iter().enumerate() {
        assert_eq!(desc.slot as usize, i);
    }
}

/// The enum and the array cannot drift: the array is built from the enum,
/// and `ALL` is in table order.
#[test]
fn all_slots_are_in_table_order() {
    for (i, slot) in AppearanceSlot::ALL.iter().enumerate() {
        assert_eq!(slot.desc(), S_APPEARANCE_SLOT[i]);
        assert_eq!(slot.desc().slot as usize, i);
    }
}

/// The eight fields are an exact partition of all 32 bits: none overlap
/// and none is left over. This is what makes "every `u32` is a
/// well-formed appearance word" true rather than merely convenient, and
/// it is a positive control on the shifts and widths — a
/// mistyped shift or width almost certainly breaks it.
#[test]
fn fields_partition_the_word() {
    let mut seen = 0_u32;
    for desc in S_APPEARANCE_SLOT {
        let mask = ((1_u64 << desc.bits) - 1) << desc.shift;
        let mask = u32::try_from(mask).expect("every field fits in 32 bits");
        assert_eq!(
            seen & mask,
            0,
            "slot {} overlaps an earlier field",
            desc.slot
        );
        seen |= mask;
    }
    assert_eq!(seen, u32::MAX, "the eight fields do not cover all 32 bits");
}

/// A test-only appearance pack (the client's): mask to the field width, shift into place.
/// The client's version does not clear the destination, so composing is
/// the caller's job — which is exactly what `word_of` does below.
fn pack(slot: AppearanceSlot, value: u32) -> u32 {
    let desc = slot.desc();
    (value & (1_u32.wrapping_shl(desc.bits).wrapping_sub(1))).wrapping_shl(desc.shift)
}

fn word_of(fields: [(AppearanceSlot, u32); APPEARANCE_SLOTS]) -> u32 {
    fields.iter().fold(0, |w, &(slot, v)| w | pack(slot, v))
}

/// Pack then unpack returns every field unchanged — the round trip the
/// partition property implies.
#[test]
fn pack_unpack_round_trips_every_field() {
    for slot in AppearanceSlot::ALL {
        let width = slot.desc().bits;
        for value in 0..1_u32.wrapping_shl(width) {
            assert_eq!(unpack(slot, pack(slot, value)), value, "{slot:?} {value}");
        }
    }
}

/// One hand-built word, every field distinct, unpacked whole. A synthetic
/// character: no real record appears in this crate's tests.
#[test]
fn unpacks_a_synthesised_word() {
    let word = word_of([
        (AppearanceSlot::FaceStyle, 17),
        (AppearanceSlot::HairColour, 9),
        (AppearanceSlot::HairStyle, 40),
        (AppearanceSlot::Profession, 9),
        (AppearanceSlot::Race, 2),
        (AppearanceSlot::Height, 3),
        (AppearanceSlot::Sex, 1),
        (AppearanceSlot::SkinColour, 21),
    ]);
    let a = Appearance::from_word(word).unwrap();
    assert_eq!(a.face_style, 17);
    assert_eq!(a.hair_colour, 9);
    assert_eq!(a.hair_style, 40);
    assert_eq!(a.profession.index(), 9);
    assert_eq!(a.race.index(), 2);
    assert_eq!(a.height, 3);
    assert_eq!(a.sex.index(), 1);
    assert_eq!(a.skin_colour, 21);
}

/// Sign extension over the whole 4-bit domain.
#[test]
fn height_is_sign_extended_from_four_bits() {
    for raw in 0..16_u32 {
        let word = pack(AppearanceSlot::Height, raw);
        let expected = if raw < 8 {
            i8::try_from(raw).unwrap()
        } else {
            i8::try_from(raw).unwrap() - 16
        };
        assert_eq!(
            Appearance::from_word(word).unwrap().height,
            expected,
            "{raw}"
        );
    }
    assert_eq!(
        Appearance::from_word(pack(AppearanceSlot::Height, 8))
            .unwrap()
            .height,
        -8
    );
}

/// Race `3` is representable in two bits and is not a race.
#[test]
fn rejects_the_fourth_race() {
    let word = pack(AppearanceSlot::Race, 3);
    assert_eq!(
        Appearance::from_word(word),
        Err(AppearanceError::Race { value: 3 })
    );
    // ...and every race the client accepts is accepted.
    for race in 0..3 {
        let a = Appearance::from_word(pack(AppearanceSlot::Race, race)).unwrap();
        assert_eq!(u32::from(a.race.index()), race);
    }
}

/// Professions `11..=15` fit the field and are not professions.
#[test]
fn rejects_professions_past_the_eleventh() {
    for value in 11..16_u32 {
        let word = pack(AppearanceSlot::Profession, value);
        assert_eq!(
            Appearance::from_word(word),
            Err(AppearanceError::Profession { value }),
            "profession {value}"
        );
    }
    for value in 0..11_u32 {
        assert!(Appearance::from_word(pack(AppearanceSlot::Profession, value)).is_ok());
    }
}

/// Race is checked before profession, so a word that is wrong in both
/// ways reports the race. Fixing the order silently would change which
/// error a caller sees; pinning it makes that a deliberate change.
#[test]
fn race_is_reported_before_profession() {
    let word = pack(AppearanceSlot::Race, 3) | pack(AppearanceSlot::Profession, 15);
    assert_eq!(
        Appearance::from_word(word),
        Err(AppearanceError::Race { value: 3 })
    );
}

/// The client's bit positions, as a create
/// would pack them: female, minimum height, Assassin, Factions.
#[test]
fn to_word_puts_each_field_at_its_documented_bits() {
    let a = Appearance {
        face_style: 0,
        hair_colour: 0,
        hair_style: 0,
        profession: Profession::new(7).unwrap(),
        race: Race::new(1).unwrap(),
        height: -8,
        sex: Sex::new(1).unwrap(),
        skin_colour: 0,
    };
    // sex bit 0, height 8 (= -8) at bits 1-4, profession 7 at 20-23,
    // race 1 at 30-31.
    assert_eq!(a.to_word().unwrap(), 1 | (8 << 1) | (7 << 20) | (1 << 30));

    let tall = Appearance { height: 7, ..a };
    assert_eq!(tall.to_word().unwrap() >> 1 & 0xf, 7);
}

/// A value past its field's width is refused, not masked into a
/// different character.
#[test]
fn to_word_refuses_a_field_past_its_width() {
    let base = Appearance::from_word(0).unwrap();
    for (a, slot, value) in [
        (
            Appearance {
                face_style: 32,
                ..base
            },
            AppearanceSlot::FaceStyle,
            32,
        ),
        (
            Appearance {
                hair_style: 64,
                ..base
            },
            AppearanceSlot::HairStyle,
            64,
        ),
        (
            Appearance {
                skin_colour: u32::MAX,
                ..base
            },
            AppearanceSlot::SkinColour,
            i64::from(u32::MAX),
        ),
        (
            Appearance { height: -9, ..base },
            AppearanceSlot::Height,
            -9,
        ),
        (Appearance { height: 8, ..base }, AppearanceSlot::Height, 8),
    ] {
        assert_eq!(
            a.to_word(),
            Err(AppearanceError::FieldOverflow { slot, value })
        );
    }
}

mod properties {
    use super::super::{Appearance, AppearanceError};

    quickcheck::quickcheck! {
        /// No `u32` whatsoever makes the unpack panic, and the only two
        /// reachable failures are the two the client refuses.
        fn qc_from_word_never_panics(word: u32) -> bool {
            !matches!(
                Appearance::from_word(word),
                Err(AppearanceError::Sex { .. })
            )
        }

        /// Every word the client accepts packs back to itself.
        fn qc_to_word_inverts_from_word(word: u32) -> bool {
            Appearance::from_word(word).map_or(true, |a| a.to_word() == Ok(word))
        }
    }
}
