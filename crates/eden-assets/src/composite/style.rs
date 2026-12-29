//! The appearance option counts, and the two splits that turn a
//! flat style index into `(race, index)`.
//!
//! The appearance word stores a character's face and hair as **one flat index
//! across all three races' sets** ([`super::appearance::AppearanceSlot`] slots
//! 0 and 2), not as an index into the character's own race. Resolving either
//! one therefore takes two steps: split the flat value back into a
//! `(race, index)` pair, then index that race's id list. This module is the
//! first step; [`super::resolver`] does the second.
//!
//! ```text
//! face_style  ──► split by n0/n1/n2 ──► (race, index) ──► id_list(11|10, race, prof)[index % n]
//! hair_style  ──► same, plus two per-profession remaps ──► id_list(13|12, race, prof)[index % n]
//! ```
//!
//! # Why a flat index needs a table at all
//!
//! The option count for `(appearance, race, profession, sex)` answers *"how
//! many options does this race offer for this property, to a character of this
//! profession and sex"*. Summing the three races' answers and subtracting is
//! the whole of the split: a `face_style` of 13 for a character whose races
//! offer 9, 7 and 8 faces is race 1's face 4. **Without the counts there is no
//! way to know which race a style belongs to**; without them face and hair are
//! reported unresolved.
//!
//! # The four properties that have counts, and the four that do not
//!
//! Only four slots have counts: [`AppearanceSlot::FaceStyle`],
//! [`AppearanceSlot::HairColour`], [`AppearanceSlot::HairStyle`] and
//! [`AppearanceSlot::SkinColour`]. The other
//! four (profession, race, height, sex) are the character's *identity* rather
//! than a choice among options, and have no list to count.
//!
//! # The colour splits
//!
//! [`split_hair_colour`] and [`split_skin_colour`] turn the 5-bit hair and
//! skin colour fields into `(race, index)`, with per-profession ranges and four
//! small hair remap arrays.

use super::appearance::{Appearance, AppearanceSlot, CHAR_APPEARANCE_RACES};
use super::layout::{CHAR_APPEARANCE_SEXES, Profession, Sex};

/// How many professions each option-count table has a column for.
///
/// The tables are indexed `profession - 1`, so profession `0` (none) has no
/// column.
pub const OPTION_COUNT_PROFESSIONS: usize = 10;

/// How many `(race, sex)` rows each option-count table has: three races times
/// two sexes.
pub const OPTION_COUNT_ROWS: usize = CHAR_APPEARANCE_RACES * CHAR_APPEARANCE_SEXES;

/// One option count table: 60 `u32`, laid out `[race][sex][profession - 1]`.
///
/// A row here is one `(race, sex)` pair and the row order is `(0,0) (0,1) (1,0)
/// (1,1) (2,0) (2,1)`.
type OptionCounts = [[u32; OPTION_COUNT_PROFESSIONS]; OPTION_COUNT_ROWS];

/// Face-style option counts — appearance field 0.
///
/// The test `face_totals_fit_the_five_bit_field` checks that
/// every `(sex, profession)` column sums to at most 31 — the whole range of
/// the 5-bit field — and Warrior/sex 1 sums to **exactly** 31, so the bound is
/// tight rather than slack. A transposed table breaks it.
pub const FACE_STYLE_OPTION_COUNT: OptionCounts = [
    [9, 11, 10, 11, 12, 11, 0, 0, 0, 0],
    [16, 13, 11, 15, 13, 12, 0, 0, 0, 0],
    [7, 7, 7, 7, 7, 7, 7, 7, 0, 0],
    [7, 7, 7, 7, 7, 8, 7, 7, 0, 0],
    [8, 8, 8, 8, 8, 8, 0, 0, 10, 8],
    [8, 8, 8, 8, 8, 8, 0, 0, 9, 9],
];

/// Hair-colour option counts — appearance field 1.
///
/// The colour-info table's `count` column
/// (`super::body_colour_tables::HAIR_INFO`) carries the same numbers.
/// The two sex rows of each race are identical here, and the colour-info table has no
/// sex axis at all — two encodings of one fact.
///
/// Row 0 is the Prophecies count [`split_hair_colour`] tests against.
pub const HAIR_COLOUR_OPTION_COUNT: OptionCounts = [
    [8, 7, 5, 11, 8, 10, 0, 0, 0, 0],
    [8, 7, 5, 11, 8, 10, 0, 0, 0, 0],
    [8, 8, 5, 11, 8, 10, 7, 7, 0, 0],
    [8, 8, 5, 11, 8, 10, 7, 7, 0, 0],
    [16, 16, 16, 16, 16, 16, 0, 0, 16, 16],
    [16, 16, 16, 16, 16, 16, 0, 0, 16, 16],
];

/// Hair-style option counts — appearance field 2.
///
/// The invariant is the 6-bit field's *reachable* range rather than its width:
/// every `(sex, profession)` column sums to at most 32, and Necromancer/sex 1
/// sums to exactly 32. A hair style at or above 32 is clamped to `0` — see
/// [`split_hair_style`] — so 32 is the whole domain and not an accident of
/// these numbers.
pub const HAIR_STYLE_OPTION_COUNT: OptionCounts = [
    [9, 10, 12, 9, 8, 9, 0, 0, 0, 0],
    [10, 10, 10, 11, 10, 9, 0, 0, 0, 0],
    [9, 8, 8, 8, 8, 9, 8, 9, 0, 0],
    [10, 10, 10, 10, 10, 10, 10, 10, 0, 0],
    [9, 9, 10, 10, 9, 9, 0, 0, 11, 12],
    [9, 9, 8, 11, 9, 9, 0, 0, 13, 11],
];

/// Skin-colour option counts — appearance field 7.
///
/// The skin colour-info table's `count` column
/// (`super::body_colour_tables::SKIN_INFO`) carries the same numbers.
///
/// Row 0 is the Prophecies count [`split_skin_colour`] tests against.
pub const SKIN_COLOUR_OPTION_COUNT: OptionCounts = [
    [8, 7, 7, 7, 6, 9, 0, 0, 0, 0],
    [8, 7, 7, 7, 6, 9, 0, 0, 0, 0],
    [7, 7, 6, 6, 6, 6, 6, 7, 0, 0],
    [7, 7, 6, 6, 6, 6, 6, 7, 0, 0],
    [8, 8, 8, 8, 8, 8, 0, 0, 8, 8],
    [8, 8, 8, 8, 8, 8, 0, 0, 8, 8],
];

/// The hair-style field's clamp: a value at or above this is `0`.
///
/// **It is a clamp, not a mask** — the field is six bits wide, so 32..=63
/// becomes `0` rather than `hair & 31`. Reading it as a mask gives every
/// tall-numbered hair style a plausible and wrong value.
pub const HAIR_STYLE_CLAMP: u32 = 32;

/// Warrior (profession 1), sex 0: the race-2 hair remap, for a clamped style
/// of `18..=25`.
///
/// `0, 2, 3, 4, 5, 6, 7, 8`. Index `1` is unreachable: the race-2 set has nine
/// hairstyles and only eight are selectable from the flat encoding.
const WARRIOR_SEX0_RACE2: [u32; 8] = [0, 2, 3, 4, 5, 6, 7, 8];

/// The clamped style [`WARRIOR_SEX0_RACE2`]'s first entry corresponds to.
///
/// It equals `n0 + n1` (9 + 9 = 18) and the test
/// `warrior_remap_starts_where_the_generic_split_would` asserts it, so a wrong
/// option-count row cannot hide behind a right literal.
const WARRIOR_SEX0_RACE2_FIRST: u32 = 18;

/// Monk (profession 3), sex 0: the race-1 remap, for a clamped style of
/// `12..=18`. Index `0` is unreachable.
const MONK_SEX0_RACE1: [u32; 7] = [1, 2, 3, 4, 5, 6, 7];
/// Monk, sex 0: the race-2 remap, for `19..=27`. Index `0` is unreachable.
const MONK_SEX0_RACE2: [u32; 9] = [1, 2, 3, 4, 5, 6, 7, 8, 9];
/// Monk, sex 1: the race-1 remap, for `10..=18`. Index `6` is unreachable.
const MONK_SEX1_RACE1: [u32; 9] = [0, 1, 2, 3, 4, 5, 7, 8, 9];
/// Monk, sex 1: the race-2 remap, for `19..=25`. Index `3` is unreachable.
const MONK_SEX1_RACE2: [u32; 7] = [0, 1, 2, 4, 5, 6, 7];

/// The clamped style each Monk remap's first entry corresponds to. Sex 0's
/// race-1 remap starts at that `(sex, profession)`'s own `n0`, and sex 1's at
/// its own — the test `monk_remaps_start_where_the_generic_split_would`
/// asserts both against [`HAIR_STYLE_OPTION_COUNT`].
const MONK_SEX0_RACE1_FIRST: u32 = 12;
/// See [`MONK_SEX0_RACE1_FIRST`].
const MONK_SEX0_RACE2_FIRST: u32 = 19;
/// See [`MONK_SEX0_RACE1_FIRST`].
const MONK_SEX1_RACE1_FIRST: u32 = 10;
/// See [`MONK_SEX0_RACE1_FIRST`].
const MONK_SEX1_RACE2_FIRST: u32 = 19;

/// A flat style index resolved back to the race whose set it belongs to, and
/// the index within that set.
///
/// The index is **not** yet bounded by the id list's length: the list is read
/// at `index % count`, which is what makes the uncovered branch below
/// terminate. [`super::resolver`] applies it.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct StyleSplit {
    /// The race whose id list holds this style. `0..CHAR_APPEARANCE_RACES`.
    pub race: u8,
    /// The index within that list, before the `% count`.
    pub index: u32,
}

/// How many options `race` offers for one appearance property, for
/// `(slot, race, profession, sex)`.
///
/// Returns `0` for the four identity slots (profession, race, height, sex),
/// for a race at or past [`CHAR_APPEARANCE_RACES`], and for profession `0`.
///
/// Profession `0` has no column, which lands such a character on the same
/// uncovered branch a too-large style takes — its own race, the raw index,
/// bounded by `% count`.
#[must_use]
pub fn option_count(slot: AppearanceSlot, race: u8, sex: Sex, profession: Profession) -> u32 {
    let Some(table) = option_count_table(slot) else {
        return 0;
    };
    // `profession - 1`; profession 0 takes the early exit.
    let Some(column) = usize::from(profession.index()).checked_sub(1) else {
        return 0;
    };
    let row = usize::from(race)
        .saturating_mul(CHAR_APPEARANCE_SEXES)
        .saturating_add(usize::from(sex.index()));
    table
        .get(row)
        .and_then(|counts| counts.get(column))
        .copied()
        .unwrap_or(0)
}

/// The table for one appearance slot, or `None` for the four that have none.
const fn option_count_table(slot: AppearanceSlot) -> Option<&'static OptionCounts> {
    match slot {
        AppearanceSlot::FaceStyle => Some(&FACE_STYLE_OPTION_COUNT),
        AppearanceSlot::HairColour => Some(&HAIR_COLOUR_OPTION_COUNT),
        AppearanceSlot::HairStyle => Some(&HAIR_STYLE_OPTION_COUNT),
        AppearanceSlot::SkinColour => Some(&SKIN_COLOUR_OPTION_COUNT),
        AppearanceSlot::Profession
        | AppearanceSlot::Race
        | AppearanceSlot::Height
        | AppearanceSlot::Sex => None,
    }
}

/// One property's option count at every race, for a fixed `(sex, profession)`
/// — the `n0`, `n1`, `n2` both splits are built out of.
fn race_counts(
    slot: AppearanceSlot,
    sex: Sex,
    profession: Profession,
) -> [u32; CHAR_APPEARANCE_RACES] {
    let mut counts = [0; CHAR_APPEARANCE_RACES];
    for (race, count) in counts.iter_mut().enumerate() {
        *count = option_count(slot, u8::try_from(race).unwrap_or(u8::MAX), sex, profession);
    }
    counts
}

/// The arithmetic both splits share: the first race whose running total the
/// value falls under, and the value less everything before it.
///
/// `None` is the *uncovered* branch — a style at or past the sum of
/// all three counts, which every caller resolves to the character's own race
/// with the index left **raw**.
fn split_flat_index(value: u32, counts: &[u32; CHAR_APPEARANCE_RACES]) -> Option<StyleSplit> {
    let mut below = 0_u32;
    for (race, &count) in counts.iter().enumerate() {
        let above = below.saturating_add(count);
        if value < above {
            return Some(StyleSplit {
                race: u8::try_from(race).unwrap_or(u8::MAX),
                index: value.wrapping_sub(below),
            });
        }
        below = above;
    }
    None
}

/// One remap array applied to a clamped style, or `None` when the style is
/// outside the range the array covers.
fn remap(table: &[u32], style: u32, first: u32, race: u8) -> Option<StyleSplit> {
    let offset = usize::try_from(style.checked_sub(first)?).ok()?;
    Some(StyleSplit {
        race,
        index: *table.get(offset)?,
    })
}

/// The face split: the flat 5-bit face style back to `(race, index)`.
///
/// Face has no remap, because the face sets have no holes.
///
/// Three things a reimplementation gets wrong if they are not stated:
///
/// * **The character's own race is the *default*, not an unused input.** When no
///   race's range holds the style, the character's race stays, for hair too.
/// * **On that branch the index is NOT reduced.** It keeps the raw `0..=31`
///   value, and the `% count` the resolver applies is what makes it land.
/// * **The id list is then read at the SPLIT race**, not the character's.
///   Getting that wrong draws a Prophecies face on a Factions character and
///   nothing about the result looks wrong.
///
/// The uncovered branch is reachable for every profession whose three counts
/// sum below 31 — a Dervish at sex 0 totals 8, so styles 8..=31 all take it.
/// A retail character-creation UI never stores such a value; a corrupted or
/// hand-built appearance word can.
#[must_use]
pub fn split_face_style(appearance: &Appearance) -> StyleSplit {
    let counts = race_counts(
        AppearanceSlot::FaceStyle,
        appearance.sex,
        appearance.profession,
    );
    split_flat_index(appearance.face_style, &counts).unwrap_or(StyleSplit {
        race: appearance.race.index(),
        index: appearance.face_style,
    })
}

/// The hair-style split: the flat 6-bit hair style back to `(race, index)`,
/// through two per-profession remaps.
///
/// **Profession 1 (only at sex 0) and profession 3 are special; the other eight
/// are plain arithmetic.**
///
/// The ranges the remap arrays cover are derivable from [`HAIR_STYLE_OPTION_COUNT`], which is
/// what this module's tests check.
///
/// # The one case that returns `None`
///
/// Warrior at sex 0 with a clamped style of `26..=31`. The race-2 remap there
/// has only eight entries and no answer past them, so this refuses and
/// [`super::resolver`] reports the hair component as unresolved rather than
/// returning a neighbouring index. It is unreachable from a retail character:
/// the reachable total for that `(sex, profession)` is 26.
///
/// The module does not fall through as the other professions do: a visible
/// refusal can be revisited; a silent index cannot be reviewed.
#[must_use]
pub fn split_hair_style(appearance: &Appearance) -> Option<StyleSplit> {
    let counts = race_counts(
        AppearanceSlot::HairStyle,
        appearance.sex,
        appearance.profession,
    );
    let style = if appearance.hair_style < HAIR_STYLE_CLAMP {
        appearance.hair_style
    } else {
        0
    };
    let own_race = StyleSplit {
        race: appearance.race.index(),
        index: style,
    };

    // The race-0 test is outside the per-profession cases.
    if let Some(&n0) = counts.first()
        && style < n0
    {
        return Some(StyleSplit {
            race: 0,
            index: style,
        });
    }

    match (appearance.profession.index(), appearance.sex.index()) {
        (1, 0) => {
            let generic = split_flat_index(style, &counts);
            if let Some(split) = generic.filter(|split| split.race == 1) {
                return Some(split);
            }
            // Race 2 is the remap.
            remap(&WARRIOR_SEX0_RACE2, style, WARRIOR_SEX0_RACE2_FIRST, 2)
        }
        (3, 0) => Some(
            remap(&MONK_SEX0_RACE1, style, MONK_SEX0_RACE1_FIRST, 1)
                .or_else(|| remap(&MONK_SEX0_RACE2, style, MONK_SEX0_RACE2_FIRST, 2))
                .unwrap_or(own_race),
        ),
        (3, 1) => Some(
            remap(&MONK_SEX1_RACE1, style, MONK_SEX1_RACE1_FIRST, 1)
                .or_else(|| remap(&MONK_SEX1_RACE2, style, MONK_SEX1_RACE2_FIRST, 2))
                .unwrap_or(own_race),
        ),
        _ => Some(split_flat_index(style, &counts).unwrap_or(own_race)),
    }
}

/// The colour fields' clamp: both old-lookup splits replace a value at or above
/// this with `0` (branch-free, as [`HAIR_STYLE_CLAMP`]).
pub const COLOUR_CLAMP: u32 = 32;

// Hair colour's race-1 remaps by profession: `(first raw colour, indices)`.
/// Mesmer (2): raw `7..=10`.
const HAIR_COLOUR_MESMER_RACE1: (u32, [u32; 4]) = (7, [0, 1, 6, 7]);
/// Necromancer (3): raw `5..=7`.
const HAIR_COLOUR_NECROMANCER_RACE1: (u32, [u32; 3]) = (5, [0, 1, 3]);
/// Monk (5): raw `8..=13`.
const HAIR_COLOUR_MONK_RACE1: (u32, [u32; 6]) = (8, [0, 2, 3, 5, 6, 7]);
/// Elementalist (6): raw `10..=13`.
const HAIR_COLOUR_ELEMENTALIST_RACE1: (u32, [u32; 4]) = (10, [0, 4, 5, 7]);
/// Ranger (4): raw `11` is race 1's colour 8.
const HAIR_COLOUR_RANGER_RACE1: (u32, u32) = (11, 8);
/// The race-2 range every profession 1–6 shares the width of.
const COLOUR_RACE2_SPAN: u32 = 16;

/// The clamped hair colour field to `(race,
/// index)`. Race 0 below Prophecies' count for the profession; then a
/// per-profession race-1 remap or offset and a race-2 offset; professions
/// 7–8 are race 1 and 9–10 race 2 as they stand; anything else keeps the
/// character's own race.
#[must_use]
pub fn split_hair_colour(appearance: &Appearance) -> StyleSplit {
    let c = clamp_colour(appearance.hair_colour);
    let own = StyleSplit {
        race: appearance.race.index(),
        index: c,
    };
    let n0 = option_count(
        AppearanceSlot::HairColour,
        0,
        appearance.sex,
        appearance.profession,
    );
    if c < n0 {
        return StyleSplit { race: 0, index: c };
    }
    let race2 = |base: u32| {
        let i = c.wrapping_sub(base);
        (i < COLOUR_RACE2_SPAN).then_some(StyleSplit { race: 2, index: i })
    };
    let listed = |(first, list): (u32, &[u32])| remap(list, c, first, 1);
    let split = match appearance.profession.index() {
        1 => race2(8),
        2 => {
            listed((HAIR_COLOUR_MESMER_RACE1.0, &HAIR_COLOUR_MESMER_RACE1.1)).or_else(|| race2(11))
        }
        3 => listed((
            HAIR_COLOUR_NECROMANCER_RACE1.0,
            &HAIR_COLOUR_NECROMANCER_RACE1.1,
        ))
        .or_else(|| race2(8)),
        4 => (c == HAIR_COLOUR_RANGER_RACE1.0)
            .then_some(StyleSplit {
                race: 1,
                index: HAIR_COLOUR_RANGER_RACE1.1,
            })
            .or_else(|| race2(12)),
        5 => listed((HAIR_COLOUR_MONK_RACE1.0, &HAIR_COLOUR_MONK_RACE1.1)).or_else(|| race2(14)),
        6 => listed((
            HAIR_COLOUR_ELEMENTALIST_RACE1.0,
            &HAIR_COLOUR_ELEMENTALIST_RACE1.1,
        ))
        .or_else(|| race2(14)),
        7 | 8 => Some(StyleSplit { race: 1, index: c }),
        9 | 10 => Some(StyleSplit { race: 2, index: c }),
        _ => None,
    };
    split.unwrap_or(own)
}

/// Skin colour: as [`split_hair_colour`], with plain offsets
/// for race 1 (Warrior and Mesmer map their last race-1 value to 6).
#[must_use]
pub fn split_skin_colour(appearance: &Appearance) -> StyleSplit {
    let c = clamp_colour(appearance.skin_colour);
    let own = StyleSplit {
        race: appearance.race.index(),
        index: c,
    };
    let n0 = option_count(
        AppearanceSlot::SkinColour,
        0,
        appearance.sex,
        appearance.profession,
    );
    if c < n0 {
        return StyleSplit { race: 0, index: c };
    }
    // `(race-1 base, race-1 span, the raw value mapped to 6, race-2 base,
    // race-2 span)` per profession 1–6.
    let ranges: Option<(u32, u32, Option<u32>, u32, u32)> = match appearance.profession.index() {
        1 => Some((8, 6, Some(13), 14, 8)),
        2 => Some((7, 6, Some(12), 13, 8)),
        3 | 4 => Some((7, 5, None, 12, 8)),
        5 => Some((6, 5, None, 11, 7)),
        6 => Some((9, 5, None, 14, 8)),
        _ => None,
    };
    let split = match (appearance.profession.index(), ranges) {
        (_, Some((b1, n1, six, b2, n2))) => {
            let i1 = c.wrapping_sub(b1);
            let i2 = c.wrapping_sub(b2);
            if i1 < n1 {
                let index = if six == Some(c) { SKIN_LAST_RACE1 } else { i1 };
                Some(StyleSplit { race: 1, index })
            } else {
                (i2 < n2).then_some(StyleSplit { race: 2, index: i2 })
            }
        }
        (7 | 8, None) => Some(StyleSplit { race: 1, index: c }),
        (9 | 10, None) => Some(StyleSplit { race: 2, index: c }),
        _ => None,
    };
    split.unwrap_or(own)
}

/// The index Warrior's raw 13 and Mesmer's raw 12 skin map to.
const SKIN_LAST_RACE1: u32 = 6;

// Both splits ask Prophecies' count; the colour tables' two sex rows are
// identical, so the character's own sex reads the same number as sex 0.

/// `c < 32 ? c : 0`.
fn clamp_colour(c: u32) -> u32 {
    if c < COLOUR_CLAMP { c } else { 0 }
}

#[cfg(test)]
mod tests;
