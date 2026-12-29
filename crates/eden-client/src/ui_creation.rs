//! Character creation's client tables, for `eden-ui`'s creation screen (which
//! may not name `eden-assets`): the appearance option counts, the
//! index → stored-value maps, the random-default candidates, the appearance
//! word, and the starter clothing the offline preview wears.
//!
//! | Here | Client |
//! |---|---|
//! | [`option_count`] | How many options a property has (`eden_assets`' character tables) |
//! | [`stored_value`] | The stored value of a picker index, per race |
//! | [`random_candidates`] | The indices randomizing may pick |
//! | [`appearance_word`] | The packed appearance word (`eden_assets::composite::Appearance::to_word`) |
//! | [`starter_clothing`] | Starter composite items, types 0..=3 |
//! | [`STARTER_DYES`] | The eight starter dyes |
//!
//! **Compiled-in values**: the running game's may differ. The starter clothing
//! is a **stand-in**: client starter clothing, not the server's creation items.

use eden_assets::composite::{Appearance, AppearanceSlot, PieceDye, Profession, Race, Sex};

/// The four picker properties (appearance slots 0, 1, 2, 7).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AppearanceProperty {
    /// Slot 0, the face type.
    Face,
    /// Slot 1, the hair color.
    HairColour,
    /// Slot 2, `HairStyle`.
    HairStyle,
    /// Slot 7, the skin color.
    SkinColour,
}

impl AppearanceProperty {
    /// The pickers in child-code order 0..=3: hair style, hair colour, face,
    /// skin colour.
    pub const PICKERS: [Self; 4] = [
        Self::HairStyle,
        Self::HairColour,
        Self::Face,
        Self::SkinColour,
    ];

    /// The appearance slot.
    pub const fn slot(self) -> AppearanceSlot {
        match self {
            Self::Face => AppearanceSlot::FaceStyle,
            Self::HairColour => AppearanceSlot::HairColour,
            Self::HairStyle => AppearanceSlot::HairStyle,
            Self::SkinColour => AppearanceSlot::SkinColour,
        }
    }
}

/// Profession ids the maps special-case (and the mock flow's
/// player, `session::flow::mock`).
pub(crate) mod prof {
    pub(crate) const WARRIOR: u8 = 1;
    pub(crate) const RANGER: u8 = 2;
    pub(crate) const MONK: u8 = 3;
    pub(crate) const NECROMANCER: u8 = 4;
    pub(crate) const MESMER: u8 = 5;
    pub(crate) const ELEMENTALIST: u8 = 6;
}

/// The appearance races (campaign index): Prophecies, Factions, Nightfall.
pub const RACES: u8 = 3;

/// How many options a picker shows for `(race, sex, profession, property)`. 0 for
/// a race, sex or profession out of range.
pub fn option_count(race: u8, sex: u8, profession: u8, property: AppearanceProperty) -> u8 {
    let (Some(sex), Some(profession)) = (Sex::new(sex), Profession::new(profession)) else {
        return 0;
    };
    let n = eden_assets::composite::option_count(property.slot(), race, sex, profession);
    u8::try_from(n).unwrap_or(u8::MAX)
}

/// Race-1 hair colour: index → stored value, by profession − 1
/// (Warrior..Elementalist). An index past a list is passed through (Eden's
/// own guard; the client does not bound it).
const HAIR_COLOUR_RACE1: [&[u8]; 6] = [
    &[5, 2, 0, 6, 3, 1, 4, 7],
    &[7, 8, 4, 0, 2, 3, 9, 10],
    &[5, 6, 3, 7, 1],
    &[3, 2, 4, 8, 6, 1, 7, 0, 11, 10, 9],
    &[8, 7, 9, 10, 5, 11, 12, 13],
    &[10, 0, 4, 2, 11, 12, 1, 13, 6, 5],
];

/// Race-2 hair colour: the offset added, by profession − 1
/// (Warrior..Elementalist).
const HAIR_COLOUR_RACE2: [u32; 6] = [8, 11, 8, 12, 14, 14];

/// The sex field (0 male) of an appearance word; it picks the slot's silhouette
/// sheet.
#[must_use]
pub fn appearance_sex(appearance: u32) -> u32 {
    eden_assets::composite::appearance::unpack(AppearanceSlot::Sex, appearance)
}

/// The UI index → the value the appearance word stores. Race 0 is the identity.
pub fn stored_value(
    property: AppearanceProperty,
    index: u8,
    race: u8,
    sex: u8,
    profession: u8,
) -> u32 {
    let i = u32::from(index);
    if race == 0 {
        return i;
    }
    match property {
        AppearanceProperty::Face => {
            let n0 = u32::from(option_count(0, sex, profession, property));
            let n1 = u32::from(option_count(1, sex, profession, property));
            let before = if race >= 2 { n0.saturating_add(n1) } else { n0 };
            i.saturating_add(before)
        }
        AppearanceProperty::HairStyle => hair_style_updated(i, race, profession, sex),
        AppearanceProperty::HairColour => hair_colour_updated(i, race, profession),
        AppearanceProperty::SkinColour => skin_colour_updated(i, race, profession),
    }
}

/// The stored hair style of index `i`, race ≥ 1.
fn hair_style_updated(i: u32, race: u8, profession: u8, sex: u8) -> u32 {
    let female = sex != 0;
    match (profession, race, female) {
        (prof::MONK, 1, false) => {
            if i == 0 {
                0
            } else {
                i.saturating_add(11)
            }
        }
        (prof::MONK, 1, true) => match i {
            0..=5 => i.saturating_add(10),
            6 => 4,
            _ => i.saturating_add(9),
        },
        (prof::MONK, _, false) => {
            if i == 0 {
                0
            } else {
                i.saturating_add(18)
            }
        }
        (prof::MONK, _, true) => match i {
            0..=2 => i.saturating_add(19),
            3 => 4,
            _ => i.saturating_add(18),
        },
        (prof::WARRIOR, 2, false) => match i {
            0 => 18,
            1 => 0,
            _ => i.saturating_add(17),
        },
        _ => {
            // `A[sex][prof]` and `B[sex][prof]` are the race-0 and race-1
            // hair-style counts.
            let a = u32::from(option_count(
                0,
                sex,
                profession,
                AppearanceProperty::HairStyle,
            ));
            let b = u32::from(option_count(
                1,
                sex,
                profession,
                AppearanceProperty::HairStyle,
            ));
            if race == 1 {
                i.saturating_add(a)
            } else {
                i.saturating_add(a).saturating_add(b)
            }
        }
    }
}

/// The stored hair colour of index `i`, race ≥ 1.
fn hair_colour_updated(i: u32, race: u8, profession: u8) -> u32 {
    let Some(p) = usize::from(profession).checked_sub(1) else {
        return i;
    };
    if race == 1 {
        HAIR_COLOUR_RACE1
            .get(p)
            .and_then(|t| t.get(usize::try_from(i).ok()?))
            .map_or(i, |&v| u32::from(v))
    } else {
        HAIR_COLOUR_RACE2
            .get(p)
            .map_or(i, |&off| i.saturating_add(off))
    }
}

/// The stored skin colour of index `i`, race ≥ 1.
fn skin_colour_updated(i: u32, race: u8, profession: u8) -> u32 {
    // `i == 5 ? 0 : i + k`, the race-1 shape most professions share.
    let five_to_zero = |k: u32| if i == 5 { 0 } else { i.saturating_add(k) };
    if race == 1 {
        match profession {
            prof::WARRIOR if i <= 4 => i.saturating_add(8),
            prof::RANGER if i <= 4 => i.saturating_add(7),
            prof::WARRIOR | prof::MONK | prof::NECROMANCER => five_to_zero(7),
            prof::RANGER | prof::MESMER => five_to_zero(6),
            prof::ELEMENTALIST => five_to_zero(9),
            _ => i,
        }
    } else {
        match profession {
            prof::WARRIOR | prof::ELEMENTALIST => i.saturating_add(14),
            prof::RANGER => i.saturating_add(13),
            prof::MONK | prof::NECROMANCER => i.saturating_add(12),
            prof::MESMER if i == 7 => 6,
            prof::MESMER => i.saturating_add(11),
            _ => i,
        }
    }
}

/// The UI indices randomizing may pick for a colour property: the flagged
/// entries, read by the local index (assumed a client bug, copied). Face and
/// hair style draw from every option: empty here. Callers keep only `i <
/// option_count`.
pub fn random_candidates(race: u8, profession: u8, property: AppearanceProperty) -> &'static [u8] {
    match property {
        AppearanceProperty::HairColour if race >= 2 => &[0, 8, 15],
        AppearanceProperty::HairColour
            if matches!(profession, prof::NECROMANCER | prof::ELEMENTALIST) =>
        {
            &[0, 8]
        }
        AppearanceProperty::SkinColour if race == 0 && profession == prof::ELEMENTALIST => &[0, 8],
        AppearanceProperty::HairColour | AppearanceProperty::SkinColour => &[0],
        AppearanceProperty::Face | AppearanceProperty::HairStyle => &[],
    }
}

/// One look in UI indices, as the pickers show it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct AppearanceChoice {
    /// The face type index.
    pub face: u8,
    /// `HairStyle` index.
    pub hair_style: u8,
    /// The hair color index.
    pub hair_colour: u8,
    /// The skin color index.
    pub skin_colour: u8,
    /// Slot 5, −8..=7.
    pub height: i8,
}

impl AppearanceChoice {
    /// The index for `property`.
    pub const fn get(&self, property: AppearanceProperty) -> u8 {
        match property {
            AppearanceProperty::Face => self.face,
            AppearanceProperty::HairColour => self.hair_colour,
            AppearanceProperty::HairStyle => self.hair_style,
            AppearanceProperty::SkinColour => self.skin_colour,
        }
    }

    /// Sets the index for `property`.
    pub fn set(&mut self, property: AppearanceProperty, index: u8) {
        match property {
            AppearanceProperty::Face => self.face = index,
            AppearanceProperty::HairColour => self.hair_colour = index,
            AppearanceProperty::HairStyle => self.hair_style = index,
            AppearanceProperty::SkinColour => self.skin_colour = index,
        }
    }
}

/// The lowest height.
pub const HEIGHT_MIN: i8 = -8;
/// The highest height.
pub const HEIGHT_MAX: i8 = 7;

/// The appearance word of `choice` for `(race, sex, profession)`, each index
/// through [`stored_value`]. `None` for a field that does not fit.
pub fn appearance_word(
    race: u8,
    sex: u8,
    profession: u8,
    choice: &AppearanceChoice,
) -> Option<u32> {
    let stored = |p| stored_value(p, choice.get(p), race, sex, profession);
    Appearance {
        face_style: stored(AppearanceProperty::Face),
        hair_colour: stored(AppearanceProperty::HairColour),
        hair_style: stored(AppearanceProperty::HairStyle),
        profession: Profession::new(profession)?,
        race: Race::new(race)?,
        height: choice.height,
        sex: Sex::new(sex)?,
        skin_colour: stored(AppearanceProperty::SkinColour),
    }
    .to_word()
    .ok()
}

/// The eight starter dyes (dye colour ids).
pub const STARTER_DYES: [u8; 8] = [9, 2, 3, 4, 5, 6, 7, 8];

/// A profession with no starter pieces.
const NO_PIECES: [u16; 4] = [0; 4];

/// Starter composite items, the four clothing types 0..=3, by
/// `[chapter − 1][profession]` (zero: none). Chapters past 3 have none.
const STARTER_ITEMS: [[[u16; 4]; 11]; 3] = [
    [
        NO_PIECES,
        [91, 94, 90, 92],
        [149, 151, 148, 150],
        [231, 233, 230, 232],
        [320, 322, 319, 321],
        [411, 413, 410, 412],
        [497, 499, 496, 498],
        NO_PIECES,
        NO_PIECES,
        NO_PIECES,
        NO_PIECES,
    ],
    [
        NO_PIECES,
        [178, 181, 177, 179],
        [368, 439, 367, 438],
        [782, 784, 781, 783],
        [817, 819, 816, 818],
        [853, 855, 852, 854],
        [888, 890, 887, 889],
        [946, 948, 945, 947],
        [1029, 1031, 1028, 1030],
        NO_PIECES,
        NO_PIECES,
    ],
    [
        NO_PIECES,
        [1345, 1347, 1344, 1346],
        [1394, 1396, 1393, 1395],
        [1440, 1442, 1439, 1441],
        [1487, 1489, 1486, 1488],
        [1739, 1741, 1738, 1740],
        [1553, 1555, 1552, 1554],
        NO_PIECES,
        NO_PIECES,
        [1600, 1602, 1599, 1601],
        [1653, 1655, 1652, 1654],
    ],
];

/// The starter items' material ids by `[chapter − 1][profession]`
/// (the same for types 0..=3).
const STARTER_MATERIALS: [[u8; 11]; 3] = [
    [0, 19, 7, 1, 20, 33, 8, 0, 0, 0, 0],
    [0, 3, 22, 16, 20, 32, 29, 11, 12, 0, 0],
    [0, 19, 23, 5, 6, 9, 8, 0, 0, 13, 14],
];

/// The starter pieces of `(chapter, dye)`: the non-zero starter items of types
/// 0..=3 as `(worn ids, dyes)`, the card's two parallel arrays, each dyed `dye` in
/// the item's material. Chapters past 3 are empty. `// Stand-in: client starter
/// clothing, not the server's creation items`.
pub fn starter_clothing(chapter: u8, profession: u8, dye: u8) -> (Vec<u16>, Vec<PieceDye>) {
    let row = usize::from(chapter).checked_sub(1);
    let p = usize::from(profession);
    let items = row
        .and_then(|r| STARTER_ITEMS.get(r))
        .and_then(|r| r.get(p))
        .copied()
        .unwrap_or_default();
    let material = row
        .and_then(|r| STARTER_MATERIALS.get(r))
        .and_then(|r| r.get(p))
        .copied()
        .unwrap_or(0);
    let worn: Vec<u16> = items.into_iter().filter(|&id| id != 0).collect();
    let dyes = worn
        .iter()
        .map(|_| PieceDye {
            color: u16::from(dye & 0xf),
            material,
        })
        .collect();
    (worn, dyes)
}

/// The starter items' material id for `(chapter, profession)`; 0 for none.
pub fn starter_material(chapter: u8, profession: u8) -> u8 {
    usize::from(chapter)
        .checked_sub(1)
        .and_then(|r| STARTER_MATERIALS.get(r))
        .and_then(|r| r.get(usize::from(profession)))
        .copied()
        .unwrap_or(0)
}

/// One colour picker swatch: `cell` (straight RGBA, the swatch image list's
/// cell 3) recoloured by `dye`'s shift in material 0's palette row. Alpha is
/// kept. A dye the palette refuses leaves the cell as it is.
pub fn dye_swatch(dye: u8, cell: &[u8]) -> Vec<u8> {
    mix_swatch(u16::from(dye), cell)
}

/// [`dye_swatch`] for a colour word of up to four dyes (one per nibble; a
/// zero nibble is skipped): the word's blended shift (`blend_dyes`: the CMY
/// mean of the dyes' palette colours, as the preview doll mixes them) in row 0.
/// The Armory's mix ("Result") swatch is Eden's own: the client shows a mix on
/// its preview doll only.
pub fn mix_swatch(color: u16, cell: &[u8]) -> Vec<u8> {
    /// The swatches' material: the palette's row 0.
    const SWATCH_MATERIAL: u8 = 0;
    let Some(matrix) = eden_assets::composite::dye_color_shift(color, SWATCH_MATERIAL)
        .map(|s| s.matrix().to_fixed())
    else {
        return cell.to_vec();
    };
    cell.as_chunks::<4>()
        .0
        .iter()
        .flat_map(|p| {
            let [r, g, b, a] = *p;
            let argb = u32::from_be_bytes([a, r, g, b]);
            let [a, r, g, b] = matrix.adjust_argb8888(argb).to_be_bytes();
            [r, g, b, a]
        })
        .collect()
}

/// The client's profession base scales, one per profession.
const SCALE_BASE: [f32; 11] = [1.0, 1.05, 1.0, 0.95, 1.03, 1.05, 1.05, 1.0, 1.03, 1.0, 1.0];

thread_local! {
    /// A test's made-up base scales ([`use_test_scale_base`]), this thread only.
    static TEST_SCALE_BASE: std::cell::Cell<Option<&'static [f32]>> =
        const { std::cell::Cell::new(None) };
}

/// The profession base scales: this thread's test values, else the client's.
fn scale_base() -> &'static [f32] {
    TEST_SCALE_BASE.get().unwrap_or(&SCALE_BASE)
}

/// Profession `profession`'s chapter (0 core, else its campaign), `None`
/// past the table; the one table every crate reads.
#[must_use]
pub fn profession_chapter(profession: u8) -> Option<u8> {
    eden_assets::composite::profession_chapter(usize::from(profession))
}

/// Profession `profession`'s chapter as character creation reads it, from
/// the appearance option counts: a profession with faces in every race is
/// core (0); one with faces in exactly one race belongs to that race's
/// campaign, chapter `race + 1` (the inverse of the armour fallback's
/// `race = chapter - 1`). 0 for a profession out of range.
#[must_use]
pub fn creation_chapter(profession: u8) -> u8 {
    let races: Vec<u8> = (0..RACES)
        .filter(|&race| option_count(race, 0, profession, AppearanceProperty::Face) != 0)
        .collect();
    match races[..] {
        [race] => race.saturating_add(1),
        _ => 0,
    }
}

/// Made-up profession chapters for this thread's tests (here and in other
/// crates): `eden_assets::composite::use_test_profession_chapters`.
#[doc(hidden)]
pub use eden_assets::composite::use_test_profession_chapters;

/// Makes made-up base scales this thread's: for tests (here and in other
/// crates). Not the client's values: 1.2 for profession
/// 1, 0.9 for 2, 1.0 for the rest of 11.
#[doc(hidden)]
pub fn use_test_scale_base() {
    static MADE_UP: [f32; 11] = [1.0, 1.2, 0.9, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0];
    TEST_SCALE_BASE.set(Some(&MADE_UP));
}

/// The model scale an appearance word asks for :
/// `scale_base[prof] ± 0.08`, less 0.06 for sex 1,
/// linear over the height −8..=7. 1 for a word that does not unpack.
pub fn appearance_scale(word: u32) -> f32 {
    Appearance::from_word(word).map_or(1.0, |a| appearance_scale_at(word, a.height))
}

/// [`appearance_scale`] of `word` with its height replaced by `height`
/// (as the character model's height range asks for −8 and 7). 1 for a word that
/// does not unpack.
pub fn appearance_scale_at(word: u32, height: i8) -> f32 {
    /// The ± range around the base.
    const SPREAD: f32 = 0.08;
    /// Sex 1's offset.
    const FEMALE: f32 = 0.06;
    /// The height steps (−8..=7).
    const STEPS: f32 = 15.0;
    let Ok(a) = Appearance::from_word(word) else {
        return 1.0;
    };
    let height = height.clamp(HEIGHT_MIN, HEIGHT_MAX);
    // No base for the profession (a test table's short rows): scale 1.
    let Some(&base) = scale_base().get(usize::from(a.profession.index())) else {
        return 1.0;
    };
    let female = if a.sex.index() == 1 { FEMALE } else { 0.0 };
    let lo = base - SPREAD - female;
    let hi = base + SPREAD - female;
    lo + ((hi - lo) / STEPS) * f32::from(height.saturating_sub(HEIGHT_MIN))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Chapter 2's Ranger wears composite 439 as its type-1 piece; race-1
    /// Monk hair index 4 stores 1, and an index past the list passes through.
    #[test]
    fn starter_pieces_and_hair_rows_read_by_their_layouts() {
        let (worn, dyes) = starter_clothing(2, prof::RANGER, 3);
        assert_eq!(worn.get(1), Some(&439));
        assert!(dyes.iter().all(|d| d.material == 22));
        assert_eq!(hair_colour_updated(4, 1, prof::MONK), 1);
        assert_eq!(hair_colour_updated(5, 1, prof::MONK), 5);
        assert_eq!(hair_colour_updated(2, 2, prof::MONK), 10);
        assert_eq!(starter_clothing(4, prof::RANGER, 3).0, []);
    }

    #[test]
    fn counts_match_the_client_table() {
        // Prophecies Elementalist male 10 hair colours; Factions Assassin
        // female 7 hair, 6 skin colours.
        assert_eq!(option_count(0, 0, 6, AppearanceProperty::HairColour), 10);
        assert_eq!(option_count(1, 1, 7, AppearanceProperty::HairColour), 7);
        assert_eq!(option_count(1, 1, 7, AppearanceProperty::SkinColour), 6);
        assert_eq!(option_count(2, 0, 9, AppearanceProperty::HairColour), 16);
        assert_eq!(option_count(0, 0, 0, AppearanceProperty::Face), 0);
        assert_eq!(option_count(0, 2, 1, AppearanceProperty::Face), 0);
    }

    #[test]
    fn race_zero_is_the_identity() {
        for p in AppearanceProperty::PICKERS {
            for i in 0..16 {
                assert_eq!(stored_value(p, i, 0, 1, 3), u32::from(i));
            }
        }
    }

    #[test]
    fn faces_and_hair_flatten_past_the_earlier_races() {
        // Warrior male faces 9 (race 0), 7 (race 1).
        assert_eq!(stored_value(AppearanceProperty::Face, 2, 1, 0, 1), 11);
        assert_eq!(stored_value(AppearanceProperty::Face, 2, 2, 0, 1), 18);
        // Ranger male hair: A 10, B 8.
        assert_eq!(stored_value(AppearanceProperty::HairStyle, 1, 1, 0, 2), 11);
        assert_eq!(stored_value(AppearanceProperty::HairStyle, 1, 2, 0, 2), 19);
        assert_eq!(stored_value(AppearanceProperty::HairStyle, 0, 2, 0, 1), 18);
        assert_eq!(stored_value(AppearanceProperty::HairStyle, 6, 1, 1, 3), 4);
        assert_eq!(stored_value(AppearanceProperty::HairColour, 2, 1, 0, 2), 4);
        assert_eq!(stored_value(AppearanceProperty::SkinColour, 5, 1, 0, 5), 0);
        assert_eq!(stored_value(AppearanceProperty::SkinColour, 7, 2, 0, 5), 6);
    }

    #[test]
    fn colour_candidates_are_the_local_flagged_indices() {
        assert_eq!(
            random_candidates(2, 1, AppearanceProperty::HairColour),
            &[0, 8, 15]
        );
        assert_eq!(
            random_candidates(0, 6, AppearanceProperty::HairColour),
            &[0, 8]
        );
        assert_eq!(
            random_candidates(1, 1, AppearanceProperty::HairColour),
            &[0]
        );
        assert_eq!(
            random_candidates(0, 6, AppearanceProperty::SkinColour),
            &[0, 8]
        );
        assert_eq!(
            random_candidates(1, 6, AppearanceProperty::SkinColour),
            &[0]
        );
    }

    #[test]
    fn the_word_round_trips_its_identity_fields() {
        let choice = AppearanceChoice {
            height: -3,
            ..AppearanceChoice::default()
        };
        let word = appearance_word(2, 1, 10, &choice).unwrap_or(0);
        let back = Appearance::from_word(word).ok();
        assert_eq!(
            back.map(|a| (
                a.race.index(),
                a.sex.index(),
                a.profession.index(),
                a.height
            )),
            Some((2, 1, 10, -3))
        );
    }

    #[test]
    fn the_scale_spans_the_profession_base_and_dyes_differ() {
        eden_assets::composite::use_test_item_colours();
        let word = |h: i8, sex: u8| {
            let c = AppearanceChoice {
                height: h,
                ..AppearanceChoice::default()
            };
            appearance_word(0, sex, 1, &c).unwrap_or(0)
        };
        // The made-up base 1.2 for profession 1.
        use_test_scale_base();
        assert!((appearance_scale(word(-8, 0)) - 1.12).abs() < 1e-5);
        assert!((appearance_scale(word(7, 0)) - 1.28).abs() < 1e-5);
        assert!((appearance_scale(word(7, 1)) - 1.22).abs() < 1e-5);
        let any = word(0, 0);
        assert!((appearance_scale_at(any, -8) - appearance_scale(word(-8, 0))).abs() < 1e-6);
        assert!((appearance_scale_at(any, 7) - appearance_scale(word(7, 0))).abs() < 1e-6);
        // The swatch image's red cell, one texel.
        let red = [0xc8, 0x20, 0x20, 0xff];
        let swatches: std::collections::BTreeSet<Vec<u8>> =
            STARTER_DYES.iter().map(|&d| dye_swatch(d, &red)).collect();
        assert_eq!(swatches.len(), 8, "eight distinct swatches");
        assert!(
            swatches.iter().all(|s| s.len() == 4 && s[3] == 0xff),
            "alpha kept"
        );
    }

    #[test]
    fn starter_clothing_is_four_dyed_pieces_per_campaign_profession() {
        let (worn, dyes) = starter_clothing(1, 1, 9);
        assert_eq!(worn, vec![91, 94, 90, 92]);
        assert!(dyes.iter().all(|d| *d
            == PieceDye {
                color: 9,
                material: 19
            }));
        assert_eq!(starter_clothing(3, 10, 2).0, vec![1653, 1655, 1652, 1654]);
        assert!(
            starter_clothing(1, 7, 2).0.is_empty(),
            "no Prophecies Assassin"
        );
        assert_eq!(starter_clothing(0, 1, 2).0, []);
        assert_eq!(starter_clothing(4, 1, 2).0, []);
    }

    /// The client's profession chapters are the ones character creation
    /// derives from the appearance option counts.
    #[test]
    fn the_chapters_agree_with_the_creation_options() {
        let chapters: Vec<u8> = (0..=u8::MAX).map_while(profession_chapter).collect();
        let derived: Vec<u8> = (0..=10).map(creation_chapter).collect();
        assert_eq!(chapters, derived);
    }

    /// Without test scales the client's stand: a profession-3 male of the
    /// shortest height is the smallest, a profession-1 male of the tallest
    /// the largest.
    #[test]
    fn the_client_scales_stand_without_test_scales() {
        let word = |profession: u8, h: i8| {
            let c = AppearanceChoice {
                height: h,
                ..AppearanceChoice::default()
            };
            appearance_word(0, 0, profession, &c).unwrap_or(0)
        };
        assert!((appearance_scale(word(3, -8)) - 0.87).abs() < 1e-5);
        assert!((appearance_scale(word(1, 7)) - 1.13).abs() < 1e-5);
    }
}
