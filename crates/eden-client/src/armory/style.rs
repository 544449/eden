//! The Armory's restyle (**OURS**: remaking a character's
//! appearance as on the character creation screen, the
//! profession included): the controlled player drawn with another
//! appearance word, locally only — never sent (no makeover `CtoS`, no
//! sends); the Armory's Reset restores the server's word.
//!
//! What the client's own makeover changes: hair style (appearance slot 2, `<
//! 0x40`), hair colour (1, `< 0x20`), skin (7, `< 0x20`), face (0, `< 0x20`),
//! height (5, `value − 8` for `value < 16`), and in the extreme makeover the
//! sex bit (6) flipped. Profession and race are not the makeover's: the
//! profession is Eden's addition here, the race stays.
//!
//! The makeover's own limits: for the word's profession and sex (the sex
//! flipped for the extreme makeover), hair style `0..` the hair style total
//! `(prof, sex)`, hair colour `0..` the hair colour total `(prof)`, skin `0..`
//! the skin colour total `(prof)`, face `0..` the three races' face counts
//! summed, height `0..=15`: stored values of every race. **The Armory offers
//! these ranges**: [`style_view`] reads a word as the makeover does (an option
//! is the stored value), [`pick`] writes one back; the controls are the
//! creation screen's (its pickers, slider, texts).
//!
//! A previewed profession other than the real one cannot draw the real
//! armour (each composite armour piece is one profession's). As the client's
//! creation screen dresses a profession on pick (the starter clothing apply,
//! `ui_creation::starter_clothing`), [`styled_worn`] draws that profession's
//! starter clothing, with the Armory's previewed pieces over it (a later
//! piece of the same component wins) and the real armour slots left out;
//! costumes and weapons stay.

use eden_assets::composite::{Appearance, PieceDye, Profession, Sex, WornPiece};

use super::{CostumeSets, EquipSlot, MAX_PROFESSION, Preview, Slots, appearance_profession};
use crate::agent_model::dress::dressed_pieces;
use crate::ui_creation::{AppearanceProperty, option_count, starter_clothing};

/// The armour slots a profession switch takes off (the costume slots and
/// the weapons stay).
pub const ARMOUR_SLOTS: [EquipSlot; 5] = [
    EquipSlot::Head,
    EquipSlot::Chest,
    EquipSlot::Gloves,
    EquipSlot::Legs,
    EquipSlot::Boots,
];

/// The starter clothing's dye: undyed (the starter clothing apply's card dye 0).
const STARTER_DYE: u8 = 0;

/// One makeover change (the client's makeover fields, and Eden's profession).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StyleChange {
    /// Appearance slot 0, the flat face index.
    Face(u32),
    /// 1.
    HairColour(u32),
    /// 2.
    HairStyle(u32),
    /// 7.
    SkinColour(u32),
    /// 5, `-8..=7`.
    Height(i8),
    /// 6 (the extreme makeover), 0 or 1.
    Sex(u8),
    /// 3 (**OURS**), profession ids 1..=10.
    Profession(u8),
}

/// `word` with `change` applied; `None` when the word does not unpack or the
/// value does not fit its field (the word is then left as it was). After a
/// sex or profession change, a picker the new one cannot show takes its
/// first option.
#[must_use]
pub fn restyle(word: u32, change: StyleChange) -> Option<u32> {
    let changed = restyle_field(word, change)?;
    Some(match change {
        StyleChange::Sex(_) | StyleChange::Profession(_) => fit_picks(changed),
        _ => changed,
    })
}

/// `word` with `change`'s field set, nothing else.
fn restyle_field(word: u32, change: StyleChange) -> Option<u32> {
    let mut look = Appearance::from_word(word).ok()?;
    match change {
        StyleChange::Face(v) => look.face_style = v,
        StyleChange::HairColour(v) => look.hair_colour = v,
        StyleChange::HairStyle(v) => look.hair_style = v,
        StyleChange::SkinColour(v) => look.skin_colour = v,
        StyleChange::Height(v) => look.height = v,
        StyleChange::Sex(v) => look.sex = Sex::new(v)?,
        StyleChange::Profession(v) => {
            if !(1..=MAX_PROFESSION).contains(&v) {
                return None;
            }
            look.profession = Profession::new(v)?;
        }
    }
    look.to_word().ok()
}

/// The hair style total `(prof, sex)`: a table
/// read as `[sex × 10 + prof]`, professions 1..=10 of sex 0 then of sex 1.
const HAIR_STYLE_TOTAL: [u8; 21] = [
    0, 26, 27, 28, 27, 25, 27, 8, 9, 11, 12, 29, 29, 26, 32, 29, 28, 10, 10, 13, 11,
];
/// The hair colour total `(prof)`: a table
/// by profession id.
const HAIR_COLOUR_TOTAL: [u8; 11] = [7, 24, 27, 24, 28, 30, 30, 7, 7, 16, 16];
/// The skin colour total `(prof)`: a table
/// by profession id.
const SKIN_COLOUR_TOTAL: [u8; 11] = [11, 22, 21, 20, 20, 18, 22, 6, 7, 8, 8];
/// The professions per sex row of [`HAIR_STYLE_TOTAL`].
const STYLE_ROW: usize = 10;

/// The makeover's option count for `property`: every race's stored values of
/// `profession` and `sex`. Face: the three races' face counts summed.
fn makeover_count(property: AppearanceProperty, sex: u8, profession: u8) -> u8 {
    if !(1..=MAX_PROFESSION).contains(&profession) {
        return 0;
    }
    let p = usize::from(profession);
    let total = match property {
        AppearanceProperty::HairStyle => usize::from(sex)
            .checked_mul(STYLE_ROW)
            .and_then(|row| HAIR_STYLE_TOTAL.get(row.checked_add(p)?))
            .copied(),
        AppearanceProperty::HairColour => HAIR_COLOUR_TOTAL.get(p).copied(),
        AppearanceProperty::SkinColour => SKIN_COLOUR_TOTAL.get(p).copied(),
        AppearanceProperty::Face => Some(
            (0..crate::ui_creation::RACES)
                .map(|race| option_count(race, sex, profession, property))
                .fold(0u8, u8::saturating_add),
        ),
    };
    total.unwrap_or(0)
}

/// One makeover picker on a word: how many options it shows, and which one
/// the word holds (`None`: a value past the makeover's range).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PickOptions {
    /// The makeover's count (`makeover_count`).
    pub count: u8,
    /// The word's option: its stored value.
    pub selected: Option<u8>,
}

/// A word as the makeover's controls show it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StyleView {
    /// The four pickers, in [`AppearanceProperty::PICKERS`] order.
    pub picks: [PickOptions; 4],
    /// Slot 5, `-8..=7`.
    pub height: i8,
    /// Slot 6.
    pub sex: u8,
    /// Slot 3, the profession id.
    pub profession: u8,
    /// The race, a campaign index (its starter clothing's chapter − 1).
    pub race: u8,
}

/// `property`'s stored value in `look`.
const fn stored(look: &Appearance, property: AppearanceProperty) -> u32 {
    match property {
        AppearanceProperty::Face => look.face_style,
        AppearanceProperty::HairColour => look.hair_colour,
        AppearanceProperty::HairStyle => look.hair_style,
        AppearanceProperty::SkinColour => look.skin_colour,
    }
}

/// `look`'s options for `property`: the makeover's count for its sex and
/// profession; an option is the stored value itself (the makeover's
/// sliders run over stored values, every race's).
fn pick_options(look: &Appearance, property: AppearanceProperty) -> PickOptions {
    let count = makeover_count(property, look.sex.index(), look.profession.index());
    let value = stored(look, property);
    PickOptions {
        count,
        selected: u8::try_from(value).ok().filter(|&v| v < count),
    }
}

/// `word` as the makeover shows it; `None` when it does not unpack.
#[must_use]
pub fn style_view(word: u32) -> Option<StyleView> {
    let look = Appearance::from_word(word).ok()?;
    Some(StyleView {
        picks: AppearanceProperty::PICKERS.map(|p| pick_options(&look, p)),
        height: look.height,
        sex: look.sex.index(),
        profession: look.profession.index(),
        race: look.race.index(),
    })
}

/// The change that puts option `index` (a stored value) of `property` on
/// `word`; `None` past the makeover's count or for a word that does not
/// unpack.
#[must_use]
pub fn pick(word: u32, property: AppearanceProperty, index: u8) -> Option<StyleChange> {
    let look = Appearance::from_word(word).ok()?;
    if index >= makeover_count(property, look.sex.index(), look.profession.index()) {
        return None;
    }
    let value = u32::from(index);
    Some(match property {
        AppearanceProperty::Face => StyleChange::Face(value),
        AppearanceProperty::HairColour => StyleChange::HairColour(value),
        AppearanceProperty::HairStyle => StyleChange::HairStyle(value),
        AppearanceProperty::SkinColour => StyleChange::SkinColour(value),
    })
}

/// `word` after a sex or profession change, each value past the new sex's or
/// profession's makeover range set to option 0.
fn fit_picks(word: u32) -> u32 {
    AppearanceProperty::PICKERS
        .into_iter()
        .fold(word, |word, property| {
            let shown = Appearance::from_word(word)
                .is_ok_and(|look| pick_options(&look, property).selected.is_some());
            if shown {
                return word;
            }
            pick(word, property, 0)
                .and_then(|change| restyle_field(word, change))
                .unwrap_or(word)
        })
}

/// The chapter whose starter clothing a `profession` of `race` wears: its
/// own race's (`race + 1`) when that chapter dresses it, else the first
/// chapter that does (Factions for the Assassin and Ritualist, Nightfall for
/// the Paragon and Dervish).
fn starter_chapter(race: u8, profession: u8) -> u8 {
    /// The chapters with starter clothing (`STARTER_ITEMS`' rows).
    const CHAPTERS: [u8; 3] = [1, 2, 3];
    let own = race.saturating_add(1);
    std::iter::once(own)
        .chain(CHAPTERS)
        .find(|&c| !starter_clothing(c, profession, STARTER_DYE).0.is_empty())
        .unwrap_or(own)
}

/// What the controlled player wears under `preview`'s restyle: its drawn
/// appearance word and pieces. `slots` are the effective slots (the
/// preview's pieces over the real ones), `real` the server's word. With the
/// real profession this is `dressed_pieces`; with another, that
/// profession's starter clothing, then the previewed pieces, the real
/// armour left out (module docs).
#[must_use]
pub fn styled_worn(
    real: u32,
    slots: &Slots,
    preview: &Preview,
    costumes: &CostumeSets,
) -> (u32, Vec<WornPiece>) {
    let appearance = preview.appearance(real);
    let profession = appearance_profession(appearance);
    if profession == appearance_profession(real) {
        return (appearance, dressed_pieces(slots, profession, costumes));
    }
    let mut kept = *slots;
    for slot in ARMOUR_SLOTS {
        if preview.slot(slot).is_none()
            && let Some(held) = kept.get_mut(slot.index())
        {
            *held = None;
        }
    }
    let race = Appearance::from_word(appearance).map_or(0, |a| a.race.index());
    let (ids, dyes) = starter_clothing(starter_chapter(race, profession), profession, STARTER_DYE);
    let mut worn: Vec<WornPiece> = ids
        .into_iter()
        .zip(dyes)
        .map(|(item_id, dye): (u16, PieceDye)| WornPiece {
            item_id,
            dye: Some(dye),
        })
        .collect();
    worn.extend(dressed_pieces(&kept, profession, costumes));
    (appearance, worn)
}

#[cfg(test)]
mod tests;
