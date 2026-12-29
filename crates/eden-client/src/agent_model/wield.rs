//! The agent's wield id from its two wielded items: which slot row every
//! animation state resolves through ([`super::sequences`]).
//!
//! **The client's road**: `110 EquipInitPlayer` / `111
//! EquipUpdate` (and `109 EquipInitMonster`'s two items) → the view's equip:
//! slot 0 is the lead item, slot 1 the off hand. The wield step `(lead, off)`:
//!
//! ```text
//! type = 0x2e for an empty or unknown item, else the item's type
//! lead type                       wield    sound
//!   2 axe, 27 sword               2 'w'    2 / 7
//!   5 bow                         4 'b'    1
//!   6 bundle, item param != 0     3 'h'    0
//!   6 bundle, else                6 'p'    0
//!   15 hammer                     3 'h'    3
//!   22 wand                       7 'r'    the sound source(damage type)
//!   26 staff                      8 'c'    the sound source(damage type)
//!   28, 42                        5 't'    0
//!   32 daggers                    9 'd'    4
//!   35 scythe                     10 'y'   5
//!   36 spear                      11 'a'   6
//!   anything else                 0 'u'    0
//! off type 24 (shield) and lead not 22 / 36: wield 1 's'
//! ```
//!
//! The item param is the item's value for code `0x256` (default 0): the low 18
//! bits of the first code with opcode `0x256`, the stream ending at
//! `0xc0000000`.
//!
//! The characters are the wield records' (read from
//! the game executable at runtime by [`super::AnimationTables`]); this module carries only
//! the switch.
//!
//! The sound column is [`weapon_sound`] (the contact hit's source,
//! [`crate::footstep_sound::contact_source`]): wand and staff read
//! the sound source of the lead's damage type (the item's value
//! for code `0x24b`, default `0xe`, [`find_rval2`]); the shield's override
//! leaves it alone.
//!
//! **Not here**: the weapon models themselves: the equip hands slots 0 and 1 to the composite
//! too, and an item without the composite flag becomes a model linked at an
//! action point ([`super::link`]).

/// Wield id0, `'u'`: nothing in hand (also the initial value).
pub const WIELD_UNARMED: u8 = 0;
/// Wield id1, `'s'`: a shield in the off hand.
pub const WIELD_SHIELD: u8 = 1;
/// Wield id2, `'w'`: an axe or a sword.
pub const WIELD_WEAPON: u8 = 2;
/// Wield id3, `'h'`: a hammer, or a bundle with a param.
pub const WIELD_HAMMER: u8 = 3;
/// Wield id4, `'b'`: a bow.
pub const WIELD_BOW: u8 = 4;
/// Wield id5, `'t'`: item types 28 and 42.
pub const WIELD_T: u8 = 5;
/// Wield id6, `'p'`: a bundle without a param.
pub const WIELD_BUNDLE: u8 = 6;
/// Wield id7, `'r'`: a wand.
pub const WIELD_WAND: u8 = 7;
/// Wield id8, `'c'`: a staff.
pub const WIELD_STAFF: u8 = 8;
/// Wield id9, `'d'`: daggers.
pub const WIELD_DAGGERS: u8 = 9;
/// Wield id10, `'y'`: a scythe.
pub const WIELD_SCYTHE: u8 = 10;
/// Wield id11, `'a'`: a spear.
pub const WIELD_SPEAR: u8 = 11;

/// The item-type values the wield step switches on.
pub mod item_type {
    /// Type 1 (linked as a lead).
    pub const TYPE_1: u8 = 1;
    /// An axe.
    pub const AXE: u8 = 2;
    /// A bow.
    pub const BOW: u8 = 5;
    /// A bundle (a carried item).
    pub const BUNDLE: u8 = 6;
    /// An offhand (a focus item).
    pub const OFFHAND: u8 = 12;
    /// A hammer.
    pub const HAMMER: u8 = 15;
    /// A headpiece.
    pub const HEADPIECE: u8 = 16;
    /// A wand.
    pub const WAND: u8 = 22;
    /// A shield.
    pub const SHIELD: u8 = 24;
    /// A staff.
    pub const STAFF: u8 = 26;
    /// A sword.
    pub const SWORD: u8 = 27;
    /// Type 28.
    pub const TYPE_28: u8 = 28;
    /// Daggers.
    pub const DAGGERS: u8 = 32;
    /// A scythe.
    pub const SCYTHE: u8 = 35;
    /// A spear.
    pub const SPEAR: u8 = 36;
    /// Type 42.
    pub const TYPE_42: u8 = 42;
    /// The wield step's type for an empty slot or an item the client refuses.
    pub const NONE: u8 = 0x2e;
}

/// Item code opcode `0x256`: the code the item param looks up.
pub const PARAM_OPCODE: u32 = 0x256;
/// The item values' end of the code stream.
const CODES_END: u32 = 0xc000_0000;
/// A code's opcode: `code >> 20 & 0x3ff`.
const OPCODE_SHIFT: u32 = 20;
const OPCODE_MASK: u32 = 0x3ff;
/// The item values' answer: `code & 0x3ffff`.
const RVALS_MASK: u32 = 0x3_ffff;

/// The item values for `(opcode, default)`: the low 18 bits of the first code
/// with `opcode`, `default` at the end marker or the stream's end.
#[must_use]
pub fn find_rvals(codes: &[u32], opcode: u32, default: u32) -> u32 {
    codes
        .iter()
        .take_while(|&&c| c != CODES_END)
        .find(|&&c| c >> OPCODE_SHIFT & OPCODE_MASK == opcode)
        .map_or(default, |&c| c & RVALS_MASK)
}

/// Item code opcode `0x24b`: the code the damage type looks up
/// (default [`DAMAGE_TYPE_DEFAULT`]).
pub const DAMAGE_TYPE_OPCODE: u32 = 0x24b;
/// The damage type's answer without the code.
pub const DAMAGE_TYPE_DEFAULT: u32 = 0xe;
/// The single item value's answer: `code >> 8 & 0x3ff`.
const RVAL2_SHIFT: u32 = 8;
const RVAL2_MASK: u32 = 0x3ff;

/// The single item value for `(opcode, default)`: bits 8..18 of
/// the first code with `opcode`, `default` at the end marker or the
/// stream's end.
#[must_use]
pub fn find_rval2(codes: &[u32], opcode: u32, default: u32) -> u32 {
    codes
        .iter()
        .take_while(|&&c| c != CODES_END)
        .find(|&&c| c >> OPCODE_SHIFT & OPCODE_MASK == opcode)
        .map_or(default, |&c| c >> RVAL2_SHIFT & RVAL2_MASK)
}

/// The wield step's sound source (module docs): by the lead item's type alone —
/// axe 2, sword 7, bow 1, hammer 3, daggers 4, scythe 5, spear 6, wand and
/// staff the sound source of `damage` (the lead's damage type, [`find_rval2`]
/// for [`DAMAGE_TYPE_OPCODE`]), anything else (a bundle, types 28/42, no item)
/// 0.
#[must_use]
pub fn weapon_sound(lead: Option<WieldItem>, damage: u32) -> u8 {
    use item_type as t;
    match lead.map_or(t::NONE, |i| i.item_type) {
        t::AXE => 2,
        t::SWORD => 7,
        t::BOW => 1,
        t::HAMMER => 3,
        t::DAGGERS => 4,
        t::SCYTHE => 5,
        t::SPEAR => 6,
        t::WAND | t::STAFF => {
            u8::try_from(crate::footstep_sound::contact_source_of_damage(damage)).unwrap_or(0)
        }
        _ => 0,
    }
}

/// What the wield step reads of one wielded item: its item type and, for a
/// bundle, the item param.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WieldItem {
    /// The item's type.
    pub item_type: u8,
    /// The item param ([`find_rvals`] for [`PARAM_OPCODE`]); `0` when the
    /// item's codes are not known.
    pub param: u32,
}

/// The wield step `(lead, off)`'s wield id (module docs): `None` for an
/// empty slot or an item whose data is not known (type `0x2e`).
#[must_use]
pub fn wield_of(lead: Option<WieldItem>, off: Option<WieldItem>) -> u8 {
    use item_type as t;
    let lead_type = lead.map_or(t::NONE, |i| i.item_type);
    let off_type = off.map_or(t::NONE, |i| i.item_type);
    let wield = match lead_type {
        t::AXE | t::SWORD => WIELD_WEAPON,
        t::BOW => WIELD_BOW,
        t::BUNDLE if lead.is_some_and(|i| i.param != 0) => WIELD_HAMMER,
        t::BUNDLE => WIELD_BUNDLE,
        t::HAMMER => WIELD_HAMMER,
        t::WAND => WIELD_WAND,
        t::STAFF => WIELD_STAFF,
        t::TYPE_28 | t::TYPE_42 => WIELD_T,
        t::DAGGERS => WIELD_DAGGERS,
        t::SCYTHE => WIELD_SCYTHE,
        t::SPEAR => WIELD_SPEAR,
        _ => WIELD_UNARMED,
    };
    // A shield overrides every lead but a wand or a spear.
    if off_type == t::SHIELD && !matches!(lead_type, t::WAND | t::SPEAR) {
        WIELD_SHIELD
    } else {
        wield
    }
}

#[cfg(test)]
mod tests {
    use super::{
        DAMAGE_TYPE_DEFAULT, DAMAGE_TYPE_OPCODE, PARAM_OPCODE, WIELD_BOW, WIELD_BUNDLE,
        WIELD_DAGGERS, WIELD_HAMMER, WIELD_SCYTHE, WIELD_SHIELD, WIELD_SPEAR, WIELD_STAFF, WIELD_T,
        WIELD_UNARMED, WIELD_WAND, WIELD_WEAPON, WieldItem, find_rval2, find_rvals, item_type as t,
        weapon_sound, wield_of,
    };

    fn item(item_type: u8) -> WieldItem {
        WieldItem {
            item_type,
            param: 0,
        }
    }

    /// **EVERY ARM OF THE WIELD SWITCH.** Fails on a bow on wield 1, a sword
    /// left on unarmed, or the bundle's param ignored.
    #[test]
    fn the_lead_items_type_picks_the_wield() {
        let cases = [
            (t::AXE, WIELD_WEAPON),
            (t::SWORD, WIELD_WEAPON),
            (t::BOW, WIELD_BOW),
            (t::BUNDLE, WIELD_BUNDLE),
            (t::HAMMER, WIELD_HAMMER),
            (t::WAND, WIELD_WAND),
            (t::STAFF, WIELD_STAFF),
            (t::TYPE_28, WIELD_T),
            (t::TYPE_42, WIELD_T),
            (t::DAGGERS, WIELD_DAGGERS),
            (t::SCYTHE, WIELD_SCYTHE),
            (t::SPEAR, WIELD_SPEAR),
            (t::SHIELD, WIELD_UNARMED),
            (3, WIELD_UNARMED),
            (t::NONE, WIELD_UNARMED),
        ];
        for (lead, wield) in cases {
            assert_eq!(wield_of(Some(item(lead)), None), wield, "type {lead}");
        }
        assert_eq!(wield_of(None, None), WIELD_UNARMED);
        let carried = Some(WieldItem {
            item_type: t::BUNDLE,
            param: 1,
        });
        assert_eq!(wield_of(carried, None), WIELD_HAMMER);
    }

    /// **A SHIELD WINS OVER EVERY LEAD BUT A WAND OR A SPEAR**. Fails on the
    /// shield ignored, or applied to the wand / spear.
    #[test]
    fn a_shield_in_the_off_hand_is_wield_one() {
        let shield = Some(item(t::SHIELD));
        assert_eq!(wield_of(Some(item(t::SWORD)), shield), WIELD_SHIELD);
        assert_eq!(wield_of(Some(item(t::AXE)), shield), WIELD_SHIELD);
        assert_eq!(wield_of(None, shield), WIELD_SHIELD);
        assert_eq!(wield_of(Some(item(t::WAND)), shield), WIELD_WAND);
        assert_eq!(wield_of(Some(item(t::SPEAR)), shield), WIELD_SPEAR);
        assert_eq!(
            wield_of(Some(item(t::SWORD)), Some(item(t::WAND))),
            WIELD_WEAPON
        );
    }

    /// **THE WIELD STEP'S SOUND SOURCE**: per lead type, a wand or staff by its
    /// damage type (the sound source), a shield not overriding it. Fails on the
    /// wield character stored as the sound, a wand silent, the shield's 0.
    #[test]
    fn the_lead_items_type_picks_the_weapon_sound() {
        let cases = [
            (t::AXE, 2),
            (t::SWORD, 7),
            (t::BOW, 1),
            (t::HAMMER, 3),
            (t::DAGGERS, 4),
            (t::SCYTHE, 5),
            (t::SPEAR, 6),
            (t::BUNDLE, 0),
            (t::TYPE_28, 0),
            (t::NONE, 0),
        ];
        for (lead, sound) in cases {
            assert_eq!(weapon_sound(Some(item(lead)), 5), sound, "type {lead}");
        }
        assert_eq!(weapon_sound(None, 5), 0);
        // Fire (5) → source 0xd; an unknown damage type → 3.
        assert_eq!(weapon_sound(Some(item(t::WAND)), 5), 0xd);
        assert_eq!(weapon_sound(Some(item(t::STAFF)), DAMAGE_TYPE_DEFAULT), 3);
    }

    /// The single item value: bits 8..18 of the first matching code; the end marker
    /// stops the search.
    #[test]
    fn find_rval2_answers_bits_8_to_18() {
        let code = |op: u32, v: u32| op << 20 | v;
        let codes = [code(7, 5), code(DAMAGE_TYPE_OPCODE, 0x0503)];
        assert_eq!(
            find_rval2(&codes, DAMAGE_TYPE_OPCODE, DAMAGE_TYPE_DEFAULT),
            5
        );
        let ended = [0xc000_0000, code(DAMAGE_TYPE_OPCODE, 0x0503)];
        assert_eq!(
            find_rval2(&ended, DAMAGE_TYPE_OPCODE, DAMAGE_TYPE_DEFAULT),
            DAMAGE_TYPE_DEFAULT
        );
    }

    /// The item values: the first matching code's low 18 bits; the end marker
    /// stops the search; the default otherwise.
    #[test]
    fn find_rvals_answers_the_first_matching_code() {
        let code = |op: u32, v: u32| op << 20 | v;
        let codes = [
            code(7, 5),
            code(PARAM_OPCODE, 0x2_0001),
            code(PARAM_OPCODE, 9),
        ];
        assert_eq!(find_rvals(&codes, PARAM_OPCODE, 0), 0x2_0001);
        let ended = [code(7, 5), 0xc000_0000, code(PARAM_OPCODE, 9)];
        assert_eq!(find_rvals(&ended, PARAM_OPCODE, 3), 3);
        assert_eq!(find_rvals(&[], PARAM_OPCODE, 0), 0);
    }
}
