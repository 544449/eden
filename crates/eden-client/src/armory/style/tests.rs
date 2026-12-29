//! The Armory's restyle: one field per change, the profession switch's
//! starter look, Reset.

use eden_assets::composite::Appearance;

use super::{ARMOUR_SLOTS, StyleChange, restyle, styled_worn};
use crate::armory::{CostumeSets, EQUIP_SLOTS, EquipSlot, Preview, Slots, appearance_profession};
use crate::inventory::ItemData;

/// A Prophecies Warrior's word (profession 1 at bit 20, race 0).
const WARRIOR: u32 = 0x10_0000;
/// Profession Monk, and its Prophecies starter clothing.
const MONK: u8 = 3;
const MONK_STARTER: [u16; 4] = [231, 233, 230, 232];
/// Profession Paragon: no Prophecies starter, Nightfall's instead.
const PARAGON: u8 = 9;

fn chest(file_id: u32) -> ItemData {
    ItemData {
        file_id,
        item_type: 7,
        material: 1,
        color: 5,
        value: 0,
        flags: 0x3000_1106,
    }
}

fn ids(worn: &[eden_assets::composite::WornPiece]) -> Vec<u16> {
    worn.iter().map(|w| w.item_id).collect()
}

/// Each change touches its own field only; a profession must be 1..=10 and
/// a sex 0 or 1. Catches a change written to the wrong field and profession 0
/// accepted.
#[test]
fn a_change_touches_its_field_only() {
    let base = Appearance::from_word(WARRIOR).expect("unpacks");
    let hair = restyle(WARRIOR, StyleChange::HairStyle(5)).expect("fits");
    let look = Appearance::from_word(hair).expect("unpacks");
    assert_eq!(look.hair_style, 5);
    assert_eq!(
        Appearance {
            hair_style: base.hair_style,
            ..look
        },
        base
    );
    let tall = restyle(WARRIOR, StyleChange::Height(7)).expect("fits");
    assert_eq!(Appearance::from_word(tall).map(|a| a.height).ok(), Some(7));
    let monk = restyle(WARRIOR, StyleChange::Profession(MONK)).expect("fits");
    assert_eq!(appearance_profession(monk), MONK);
    assert_eq!(restyle(WARRIOR, StyleChange::Profession(0)), None);
    assert_eq!(restyle(WARRIOR, StyleChange::Sex(2)), None);
    assert!(restyle(WARRIOR, StyleChange::Sex(1)).is_some());
}

/// The makeover's view of a word: each picker's count is the client's total for
/// the profession and sex (every race's styles), an option is the stored value;
/// a pick past the total is refused; a sex switch resets a style the new sex
/// has not. Catches the creation screen's per-race counts and a female Monk
/// left with a male-only style.
#[test]
fn the_pickers_span_the_makeovers_ranges() {
    use crate::ui_creation::{AppearanceProperty, RACES, option_count};
    /// The male Monk's totals,
    /// the female Monk's hair styles.
    const MALE_STYLES: u8 = 28;
    const HAIR_COLOURS: u8 = 24;
    const SKINS: u8 = 20;
    const FEMALE_STYLES: u8 = 26;
    const MALE: u8 = 0;
    let monk = restyle(WARRIOR, StyleChange::Profession(MONK)).expect("fits");
    let view = super::style_view(monk).expect("unpacks");
    assert_eq!((view.sex, view.profession), (MALE, MONK));
    let faces = (0..RACES)
        .map(|race| option_count(race, MALE, MONK, AppearanceProperty::Face))
        .sum::<u8>();
    let counts = view.picks.map(|p| p.count);
    assert_eq!(counts, [MALE_STYLES, HAIR_COLOURS, faces, SKINS]);
    let last = MALE_STYLES - 1;
    let change = super::pick(monk, AppearanceProperty::HairStyle, last).expect("in range");
    assert_eq!(
        change,
        StyleChange::HairStyle(u32::from(last)),
        "the stored value"
    );
    let styled = restyle(monk, change).expect("fits");
    assert_eq!(
        super::style_view(styled).map(|v| v.picks[0].selected),
        Some(Some(last))
    );
    assert_eq!(
        super::pick(monk, AppearanceProperty::HairStyle, MALE_STYLES),
        None
    );
    let female = restyle(styled, StyleChange::Sex(1)).expect("fits");
    let view = super::style_view(female).expect("unpacks");
    assert_eq!(view.picks[0].count, FEMALE_STYLES);
    assert_eq!(view.picks[0].selected, Some(0), "reset: no 28th style");
}

/// The real profession wears its slots; another wears its starter look, the
/// real armour left out, a previewed piece kept over it; a profession with
/// no starter in its race's chapter takes its own chapter's; Reset ends the
/// restyle. Catches real armour of another profession drawn, a previewed piece
/// dropped, and a restyle surviving Reset.
#[test]
fn a_profession_switch_wears_the_starter_look() {
    let costumes = CostumeSets::default();
    let mut slots: Slots = [None; EQUIP_SLOTS];
    if let Some(s) = slots.get_mut(EquipSlot::Chest.index()) {
        *s = Some(chest(0x294));
    }
    let mut preview = Preview::default();
    let (word, pieces) = styled_worn(WARRIOR, &slots, &preview, &costumes);
    assert_eq!((word, ids(&pieces)), (WARRIOR, vec![0x294]));

    preview.restyle(restyle(WARRIOR, StyleChange::Profession(MONK)).expect("fits"));
    assert!(preview.is_active());
    let (word, pieces) = styled_worn(WARRIOR, &slots, &preview, &costumes);
    assert_eq!(appearance_profession(word), MONK);
    assert_eq!(ids(&pieces), MONK_STARTER);

    // A previewed chest is worn over the starter look.
    preview.apply(chest(0x2a0), &slots, &costumes);
    let drawn = preview.effective(&slots);
    let (_, pieces) = styled_worn(WARRIOR, &drawn, &preview, &costumes);
    assert_eq!(ids(&pieces).last(), Some(&0x2a0));
    assert_eq!(ids(&pieces).get(..4), Some(&MONK_STARTER[..]));

    preview.restyle(restyle(WARRIOR, StyleChange::Profession(PARAGON)).expect("fits"));
    let (_, pieces) = styled_worn(WARRIOR, &drawn, &preview, &costumes);
    let nightfall = crate::ui_creation::starter_clothing(3, PARAGON, 0).0;
    assert_ne!(nightfall.len(), 0, "a Nightfall starter look");
    // The previewed chest stays over it.
    assert_eq!(ids(&pieces).get(..4), Some(&nightfall[..]));
    assert_eq!(ids(&pieces).last(), Some(&0x2a0));

    preview.reset();
    assert!(!preview.is_active());
    assert_eq!(preview.appearance(WARRIOR), WARRIOR);
    assert_eq!(ARMOUR_SLOTS.len(), 5);
}
