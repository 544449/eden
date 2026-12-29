//! The name step's affixes and type 8's own name, over
//! a rune table that names rune `r` as string `0x5000 + r`.

use eden_text::{TERM_FINAL, TERM_INTERMEDIATE, encode_u32};

use super::*;
use crate::inventory::{HighDetail, ItemData, NO_PROFESSION};
use crate::skill::SkillRecord;

/// Rune `r`'s name is `0x5000 + r`.
struct Runes;

impl ItemTables for Runes {
    fn attribute_name(&self, _: u32) -> Option<u32> {
        None
    }
    fn skill(&self, _: u32) -> Option<&SkillRecord> {
        None
    }
    fn rune_name(&self, rune: u32) -> Option<u32> {
        0x5000_u32.checked_add(rune)
    }
}

const BASE: u32 = 0x1234;
/// A rune code: opcode 7, rune `r`, the suffix bit and the slot bit.
const fn rune(r: u32, suffix: bool, slot_b: bool) -> u32 {
    7 << 20 | r << 1 | if suffix { 0x2_0000 } else { 0 } | if slot_b { 1 } else { 0 }
}

fn item(item_type: u8, flags: u32, codes: Vec<u32>) -> Item {
    Item {
        data: ItemData {
            item_type,
            flags,
            ..ItemData::default()
        },
        quantity: 1,
        formula: 0,
        salvageable: 0,
        high: Some(HighDetail {
            name: text_id(BASE),
            codes,
            ..HighDetail::default()
        }),
        at: None,
        profession: NO_PROFESSION,
        customized: false,
    }
}

/// `%strN%` of a nested id.
fn nested(tag: u16, id: u32) -> Vec<u16> {
    let mut u = vec![tag];
    u.extend(encode_u32(id));
    u.push(TERM_INTERMEDIATE);
    u
}

fn wire(template: u32, parts: &[Vec<u16>]) -> WireText {
    let mut u = encode_u32(template);
    for p in parts {
        u.extend(p);
    }
    u.push(TERM_FINAL);
    WireText::from_wire(u)
}

/// Type 8 is named by its suffix rune: `0xdbc5` over the rune's name
/// ("Inscription: …"), not its base name.
///
/// Fails when the type-8 branch is dropped (the base name).
#[test]
fn an_upgrade_is_named_by_its_suffix_rune() {
    let upgrade = item(TYPE_UPGRADE, 0, vec![rune(5, true, false)]);
    assert_eq!(
        coded_name_with(&upgrade, flag::NONE, 0, &Runes),
        Some(wire(affix::UPGRADE, &[nested(0x10a, 0x5005)]))
    );
}

/// A weapon's prefix rune goes to the A affix (`%str2%`), its slot-B rune to
/// the B affix (`%str3%`) in `0x931`; one alone takes `0x930` / `0x933`; a
/// non-`PvP` unique takes none.
///
/// Fails when the two slots are swapped.
#[test]
fn affixes_take_gwtoolbox_s_name_templates() {
    let base = nested(0x10a, BASE);
    let both = item(0x1a, 0, vec![rune(3, false, false), rune(4, false, true)]);
    assert_eq!(
        coded_name_with(&both, flag::NONE, 0, &Runes),
        Some(wire(
            affix::AB[0],
            &[base.clone(), nested(0x10b, 0x5003), nested(0x10c, 0x5004)]
        ))
    );
    let a = item(0x1a, 0, vec![rune(3, false, false)]);
    assert_eq!(
        coded_name_with(&a, flag::NONE, 0, &Runes),
        Some(wire(affix::A, &[base.clone(), nested(0x10b, 0x5003)]))
    );
    let b = item(0x1a, 0, vec![rune(4, false, true)]);
    assert_eq!(
        coded_name_with(&b, flag::NONE, 0, &Runes),
        Some(wire(affix::B[0], &[base, nested(0x10b, 0x5004)]))
    );
    let unique = item(0x1a, 0x10, vec![rune(3, false, false)]);
    assert_eq!(
        coded_name_with(&unique, flag::NONE, 0, &Runes),
        text_id(BASE),
        "green: no affix"
    );
    // Through `NoTables`, not the global `coded_name`, whose
    // tables any `StringService::set_skills` in the test process sets.
    assert_eq!(
        coded_name_with(&both, flag::NONE, 0, &NoTables),
        text_id(BASE),
        "no tables: the base name"
    );
}
