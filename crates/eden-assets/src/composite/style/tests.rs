#![allow(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::unwrap_used,
    reason = "test arithmetic over small known values, and fixed-size table indexing"
)]

use super::*;
use crate::composite::appearance::Race;

fn appearance(face_style: u32, hair_style: u32, race: u8, sex: u8, profession: u8) -> Appearance {
    Appearance {
        face_style,
        hair_colour: 0,
        hair_style,
        profession: Profession::new(profession).unwrap(),
        race: Race::new(race).unwrap(),
        height: 0,
        sex: Sex::new(sex).unwrap(),
        skin_colour: 0,
    }
}

const ALL_TABLES: [(AppearanceSlot, &OptionCounts); 4] = [
    (AppearanceSlot::FaceStyle, &FACE_STYLE_OPTION_COUNT),
    (AppearanceSlot::HairColour, &HAIR_COLOUR_OPTION_COUNT),
    (AppearanceSlot::HairStyle, &HAIR_STYLE_OPTION_COUNT),
    (AppearanceSlot::SkinColour, &SKIN_COLOUR_OPTION_COUNT),
];

/// **The campaign structure.** A profession is selectable in a race exactly
/// when it is a core profession or that race is its home campaign: in every
/// table and every sex, a profession's options are either in every race or in
/// exactly one, and the four tables agree on which.
///
/// Fails on a transposition, wrong stride, or row/column swap in any of the
/// four tables: the zero pattern is asymmetric in both axes (race 1 zeroes
/// professions 9 and 10, race 2 zeroes 7 and 8).
#[test]
fn the_zero_pattern_is_the_campaign_structure() {
    // Per profession, the races its options are in: from the first table
    // and sex, then every other must agree.
    let races_of = |table: &OptionCounts, sex: usize, column: usize| -> Vec<usize> {
        (0..CHAR_APPEARANCE_RACES)
            .filter(|&race| table[race * CHAR_APPEARANCE_SEXES + sex][column] != 0)
            .collect()
    };
    for column in 0..OPTION_COUNT_PROFESSIONS {
        let want = races_of(ALL_TABLES[0].1, 0, column);
        // A core profession exists everywhere; a campaign one in one race.
        assert!(
            want.len() == CHAR_APPEARANCE_RACES || want.len() == 1,
            "profession {}: races {want:?}",
            column + 1
        );
        for (slot, table) in ALL_TABLES {
            for sex in 0..CHAR_APPEARANCE_SEXES {
                assert_eq!(
                    races_of(table, sex, column),
                    want,
                    "{slot:?}: sex {sex}, profession {}",
                    column + 1
                );
            }
        }
    }
}

/// The 5-bit face field's whole range is 32 values, and the three races'
/// counts must fit it. Warrior/sex 1 sums to exactly 31, so this is tight.
///
/// The hair and skin colour counts agree with the colour tables' info counts
/// for the three races, both sexes and every profession.
#[test]
#[allow(clippy::integer_division, reason = "row / sexes is the race index")]
fn colour_counts_agree_with_the_colour_tables() {
    use crate::composite::body_colour_tables::{HAIR_INFO, SKIN_INFO};
    for (counts, info) in [
        (&HAIR_COLOUR_OPTION_COUNT, &HAIR_INFO),
        (&SKIN_COLOUR_OPTION_COUNT, &SKIN_INFO),
    ] {
        for (row, columns) in counts.iter().enumerate() {
            let race = &info[row / CHAR_APPEARANCE_SEXES];
            for (column, &count) in columns.iter().enumerate() {
                assert_eq!(
                    count,
                    race[column + 1].1,
                    "row {row} profession {}",
                    column + 1
                );
            }
        }
    }
}

#[test]
fn face_totals_fit_the_five_bit_field() {
    let mut saturating = 0;
    for sex in 0..2_u8 {
        for profession in 1..=10_u8 {
            let counts = race_counts(
                AppearanceSlot::FaceStyle,
                Sex::new(sex).unwrap(),
                Profession::new(profession).unwrap(),
            );
            let total: u32 = counts.iter().sum();
            assert!(total <= 31, "sex {sex}, profession {profession}: {total}");
            if total == 31 {
                saturating += 1;
                assert_eq!((sex, profession), (1, 1), "Warrior at sex 1");
            }
        }
    }
    assert_eq!(saturating, 1, "exactly one column saturates the field");
}

/// The hair field is six bits but its reachable range is
/// [`HAIR_STYLE_CLAMP`] = 32, because the client clamps rather than masks.
/// Necromancer/sex 1 sums to exactly 32.
#[test]
fn hair_totals_fit_the_clamped_range() {
    let mut saturating = 0;
    for sex in 0..2_u8 {
        for profession in 1..=10_u8 {
            let counts = race_counts(
                AppearanceSlot::HairStyle,
                Sex::new(sex).unwrap(),
                Profession::new(profession).unwrap(),
            );
            let total: u32 = counts.iter().sum();
            assert!(
                total <= HAIR_STYLE_CLAMP,
                "sex {sex}, profession {profession}: {total}"
            );
            if total == HAIR_STYLE_CLAMP {
                saturating += 1;
                assert_eq!((sex, profession), (1, 4), "Necromancer at sex 1");
            }
        }
    }
    assert_eq!(saturating, 1);
}

/// The four identity slots have no option list — the client's `0x87` mask
/// and the four lookup entries that share one "none" return.
#[test]
fn identity_slots_have_no_options() {
    for slot in [
        AppearanceSlot::Profession,
        AppearanceSlot::Race,
        AppearanceSlot::Height,
        AppearanceSlot::Sex,
    ] {
        for race in 0..4_u8 {
            for profession in 0..=10_u8 {
                assert_eq!(
                    option_count(
                        slot,
                        race,
                        Sex::new(0).unwrap(),
                        Profession::new(profession).unwrap()
                    ),
                    0
                );
            }
        }
    }
}

/// Profession `0` and a race past the third read nothing rather than
/// reading the element before the array, which the client refuses.
#[test]
fn out_of_range_lookups_return_zero_rather_than_a_neighbour() {
    let sex = Sex::new(0).unwrap();
    assert_eq!(
        option_count(
            AppearanceSlot::FaceStyle,
            0,
            sex,
            Profession::new(0).unwrap()
        ),
        0
    );
    for race in 3..=u8::MAX {
        assert_eq!(
            option_count(
                AppearanceSlot::FaceStyle,
                race,
                sex,
                Profession::new(1).unwrap()
            ),
            0
        );
    }
}

/// **The face split, walked across a race boundary.** A race-0 Warrior at
/// sex 0 has counts 9, 7 and 8, so styles 0..=8 are race 0's, 9..=15 are
/// race 1's faces 0..=6, 16..=23 are race 2's faces 0..=7, and 24..=31 are
/// the uncovered branch.
///
/// Fails on an off-by-one in either boundary, a failure to subtract, or
/// reducing the index on the uncovered branch.
#[test]
fn the_face_split_walks_all_three_races_then_falls_through() {
    let expected: [(u8, u32); 32] = [
        (0, 0),
        (0, 1),
        (0, 2),
        (0, 3),
        (0, 4),
        (0, 5),
        (0, 6),
        (0, 7),
        (0, 8),
        (1, 0),
        (1, 1),
        (1, 2),
        (1, 3),
        (1, 4),
        (1, 5),
        (1, 6),
        (2, 0),
        (2, 1),
        (2, 2),
        (2, 3),
        (2, 4),
        (2, 5),
        (2, 6),
        (2, 7),
        // The uncovered branch: the character's own race, and the index
        // stays RAW rather than being reduced.
        (0, 24),
        (0, 25),
        (0, 26),
        (0, 27),
        (0, 28),
        (0, 29),
        (0, 30),
        (0, 31),
    ];
    for (style, &(race, index)) in expected.iter().enumerate() {
        let style = u32::try_from(style).unwrap();
        let split = split_face_style(&appearance(style, 0, 0, 0, 1));
        assert_eq!(split, StyleSplit { race, index }, "face style {style}");
    }
}

/// The uncovered branch keeps the *character's* race, not race 0. A
/// race-2 Dervish at sex 0 has counts 0, 0 and 8, so styles 8..=31 fall
/// through to race 2.
#[test]
fn the_uncovered_face_branch_keeps_the_characters_own_race() {
    for race in 0..3_u8 {
        let split = split_face_style(&appearance(20, 0, race, 0, 10));
        assert_eq!(split, StyleSplit { race, index: 20 });
    }
    // ...and a style the split does cover ignores the character's race,
    // which is what makes the assertion above about the fall-through.
    for race in 0..3_u8 {
        let split = split_face_style(&appearance(3, 0, race, 0, 10));
        assert_eq!(split, StyleSplit { race: 2, index: 3 });
    }
}

/// Eight of ten professions take the plain arithmetic — the seven the
/// client's jump map sends to the generic arm, plus Warrior at sex 1.
#[test]
fn eight_professions_take_the_generic_hair_arithmetic() {
    for profession in [2_u8, 4, 5, 6, 7, 8, 9, 10] {
        for sex in 0..2_u8 {
            let counts = race_counts(
                AppearanceSlot::HairStyle,
                Sex::new(sex).unwrap(),
                Profession::new(profession).unwrap(),
            );
            let total: u32 = counts.iter().sum();
            for style in 0..total {
                let split = split_hair_style(&appearance(0, style, 0, sex, profession))
                    .expect("the generic arm never refuses");
                assert_eq!(
                    Some(split),
                    split_flat_index(style, &counts),
                    "profession {profession}, sex {sex}, style {style}"
                );
            }
        }
    }
    // Warrior at sex 1 is generic too — only sex 0 has the remap.
    let counts = race_counts(
        AppearanceSlot::HairStyle,
        Sex::new(1).unwrap(),
        Profession::new(1).unwrap(),
    );
    for style in 0..counts.iter().sum::<u32>() {
        assert_eq!(
            split_hair_style(&appearance(0, style, 0, 1, 1)),
            split_flat_index(style, &counts)
        );
    }
}

/// **The Warrior remap, and the band with no client answer.**
///
/// Fails on any wrong entry, a wrong first style, or resolving 26..=31 to an
/// index instead of refusing.
#[test]
fn the_warrior_sex_0_remap_and_its_refusal_band() {
    for (offset, &index) in WARRIOR_SEX0_RACE2.iter().enumerate() {
        let style = WARRIOR_SEX0_RACE2_FIRST + u32::try_from(offset).unwrap();
        assert_eq!(
            split_hair_style(&appearance(0, style, 0, 0, 1)),
            Some(StyleSplit { race: 2, index }),
            "hair style {style}"
        );
    }
    for style in 26..HAIR_STYLE_CLAMP {
        assert_eq!(
            split_hair_style(&appearance(0, style, 0, 0, 1)),
            None,
            "hair style {style} has no defined split"
        );
    }
    // Index 1 is unreachable, which is the asymmetry the remap exists for.
    assert!(!WARRIOR_SEX0_RACE2.contains(&1));
}

/// The Monk remaps at both sexes, entry by entry, and the fall-through
/// above them.
#[test]
fn the_monk_remaps_at_both_sexes() {
    let cases: [(u8, &[u32], u32, u8); 4] = [
        (0, &MONK_SEX0_RACE1, MONK_SEX0_RACE1_FIRST, 1),
        (0, &MONK_SEX0_RACE2, MONK_SEX0_RACE2_FIRST, 2),
        (1, &MONK_SEX1_RACE1, MONK_SEX1_RACE1_FIRST, 1),
        (1, &MONK_SEX1_RACE2, MONK_SEX1_RACE2_FIRST, 2),
    ];
    for (sex, table, first, race) in cases {
        for (offset, &index) in table.iter().enumerate() {
            let style = first + u32::try_from(offset).unwrap();
            assert_eq!(
                split_hair_style(&appearance(0, style, 0, sex, 3)),
                Some(StyleSplit { race, index }),
                "sex {sex}, hair style {style}"
            );
        }
    }
    // Above the last range the Monk arms fall through to the character's
    // own race with the style unreduced — never to a neighbouring index.
    for (sex, first_unmapped) in [(0_u8, 28_u32), (1, 26)] {
        for style in first_unmapped..HAIR_STYLE_CLAMP {
            assert_eq!(
                split_hair_style(&appearance(0, style, 1, sex, 3)),
                Some(StyleSplit {
                    race: 1,
                    index: style
                })
            );
        }
    }
}

/// The Warrior remap's hardcoded first style is `n0 + n1` for that
/// `(sex, profession)` — two encodings of 18, in two functions.
#[test]
fn warrior_remap_starts_where_the_generic_split_would() {
    let counts = race_counts(
        AppearanceSlot::HairStyle,
        Sex::new(0).unwrap(),
        Profession::new(1).unwrap(),
    );
    assert_eq!(counts[0] + counts[1], WARRIOR_SEX0_RACE2_FIRST);
    // The remap is one entry shorter than the race-2 count: index 1 is
    // unreachable, which is why the client needed a table at all.
    assert_eq!(
        WARRIOR_SEX0_RACE2.len() + 1,
        usize::try_from(counts[2]).unwrap()
    );
}

/// Each Monk remap starts where the generic split's race boundary is, and
/// each is exactly as many entries shorter than its race's count as it has
/// unreachable indices.
#[test]
fn monk_remaps_start_where_the_generic_split_would() {
    for (sex, first_1, first_2, len_1, len_2) in [
        (0_u8, MONK_SEX0_RACE1_FIRST, MONK_SEX0_RACE2_FIRST, 7, 9),
        (1, MONK_SEX1_RACE1_FIRST, MONK_SEX1_RACE2_FIRST, 9, 7),
    ] {
        let counts = race_counts(
            AppearanceSlot::HairStyle,
            Sex::new(sex).unwrap(),
            Profession::new(3).unwrap(),
        );
        assert_eq!(
            counts[0], first_1,
            "sex {sex}: the race-1 remap starts at n0"
        );
        // The second range starts one past the last style the first covers.
        assert_eq!(first_1 + u32::try_from(len_1).unwrap(), first_2);
        // Each remap drops exactly one unreachable index.
        assert_eq!(len_1 + 1, usize::try_from(counts[1]).unwrap());
        assert_eq!(len_2 + 1, usize::try_from(counts[2]).unwrap());
    }
}

/// A hair style at or past the clamp becomes `0`, not `style & 31`. The
/// two readings differ for every value in `32..=63` except multiples of
/// 32, so this is a discriminating test rather than a restatement.
#[test]
fn hair_style_is_clamped_and_not_masked() {
    let zero = split_hair_style(&appearance(0, 0, 0, 0, 2)).unwrap();
    for style in HAIR_STYLE_CLAMP..64 {
        assert_eq!(
            split_hair_style(&appearance(0, style, 0, 0, 2)),
            Some(zero),
            "hair style {style}"
        );
    }
    // A mask would have sent 33 to style 1, which is a different answer.
    assert_ne!(split_hair_style(&appearance(0, 1, 0, 0, 2)).unwrap(), zero);
}

mod properties {
    use super::super::{split_face_style, split_hair_style};
    use super::appearance;
    use crate::composite::appearance::CHAR_APPEARANCE_RACES;

    quickcheck::quickcheck! {
        /// Neither split ever names a race the composite layer has no id
        /// lists for, and neither panics, for any style at any
        /// `(race, sex, profession)`.
        fn qc_splits_stay_within_the_three_races(
            face: u32, hair: u32, race: u8, sex: u8, profession: u8
        ) -> bool {
            let race = race % 3;
            let sex = sex % 2;
            let profession = profession % 11;
            let a = appearance(face % 32, hair % 64, race, sex, profession);
            let bound = u8::try_from(CHAR_APPEARANCE_RACES).unwrap_or(u8::MAX);
            split_face_style(&a).race < bound
                && split_hair_style(&a).is_none_or(|split| split.race < bound)
        }
    }
}
