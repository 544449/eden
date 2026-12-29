//! `/exportskills`' rules.

use super::{Texts, casting_range, export_json, filled, skill_json, text_wire, type_label};
use crate::skill::RECORD_LEN;

/// A row with `(offset, word)`s set.
fn row(words: &[(usize, u32)]) -> [u8; RECORD_LEN] {
    let mut r = [0u8; RECORD_LEN];
    for &(at, v) in words {
        if let Some(slot) = r.get_mut(at..at.saturating_add(4)) {
            slot.copy_from_slice(&v.to_le_bytes());
        }
    }
    r
}

/// The description's coded string: the id, then the three parameters, a
/// differing pair as 991 / 992 / 993 and an agreeing one as its value,
/// each `0x100 +` it in one unit; id 0 asks nothing. Fails on the value of a
/// differing pair, or no `0x100` offset.
#[test]
fn the_description_is_asked_with_gwtoolbox_s_three_parameters() {
    // scale 10..50, bonus 5..5, duration 0x20000..0x20000 (wraps to 0x100).
    let r = row(&[
        (0x5C, 10),
        (0x60, 50),
        (0x64, 5),
        (0x68, 5),
        (0x44, 0x2_0000),
        (0x48, 0x2_0000),
    ]);
    let wire = text_wire(&r, 0x1234).expect("a description");
    let mut want = eden_text::encode_u32(0x1234);
    want.extend([0x10A, 0x104, 0x101, 0x100 + 991, 0x1]);
    want.extend([0x10B, 0x104, 0x101, 0x105, 0x1]);
    want.extend([0x10C, 0x104, 0x101, 0x100, 0x1]);
    want.push(0);
    assert_eq!(wire, want);
    assert!(text_wire(&r, 0).is_none());
}

/// `GetSkillType`, the GWW range fill and the casting range: an elite
/// flash enchantment, a dual attack (dagger, combo 3), a ranger ritual;
/// `991` becomes `10..50` once; touch range 144. Fails on the flash bit
/// ignored, the combo ignored, or the fill re-reading its own output.
#[test]
fn the_type_label_fill_and_range_are_gwtoolbox_s() {
    let flash = row(&[(0x0C, 6), (0x10, 0x80_0004)]);
    assert_eq!(type_label(&flash), "Elite Flash Enchantment Spell");
    let mut dual = row(&[(0x0C, 14), (0x24, 8)]);
    dual[0x30] = 3;
    assert_eq!(type_label(&dual), "Dual Attack");
    let mut nature = row(&[(0x0C, 22)]);
    nature[0x28] = 2;
    assert_eq!(type_label(&nature), "Nature Ritual");
    let r = row(&[(0x0C, 5), (0x5C, 10), (0x60, 991)]);
    assert_eq!(
        filled(&r, "Deals 991 damage."),
        "Spell. Deals 10..991 damage."
    );
    assert_eq!(filled(&r, ""), "");
    let mut touch = row(&[(0x10, 0x2)]);
    touch[0x31] = 5;
    assert!((casting_range(&touch) - 144.0).abs() < f32::EPSILON);
    assert!(casting_range(&row(&[])).abs() < f32::EPSILON, "no target");
}

/// The document: `meta` first with its six keys, then `skills`; a skill
/// object starts with `id` and ends with `flags`, strings escaped. Fails on
/// keys out of `SkillJson`'s order or an unescaped quote.
#[test]
fn the_document_is_schema_2() {
    let r = row(&[(0x00, 7)]);
    let texts = Texts {
        name: "A \"quoted\" name".to_owned(),
        description: String::new(),
        concise: String::new(),
        complete: true,
    };
    let skill = skill_json(&r, &texts);
    assert!(skill.starts_with("{\"id\":7,\"pvp_id\":0,"), "{skill}");
    assert!(skill.contains("\"name\":\"A \\\"quoted\\\" name\""));
    assert!(skill.contains("\"decode_complete\":true"));
    assert!(skill.ends_with("\"is_unused\":false}}"), "{skill}");
    let doc = export_json(&[skill], 10, 0, 5);
    assert!(doc.starts_with(
        "{\"meta\":{\"schema_version\":2,\"generator\":\"Eden/exportskills\",\"timestamp_unix\":5,\
         \"total_skill_slots\":10,\"exported_count\":1,\"incomplete_decode_count\":0},\"skills\":[{"
    ));
}

/// The chat line names the file and, when any, the incomplete count, in
/// the chat's language. Catches the counts swapped and a line left English in
/// German.
#[test]
fn the_done_line_is_in_the_chats_language() {
    use crate::ui_strings::Language;
    assert_eq!(
        super::done_line("x.json", 0, 3, Language::ENGLISH),
        "Skills exported to x.json"
    );
    assert_eq!(
        super::done_line("x.json", 1, 3, Language::ENGLISH),
        "Skills exported to x.json (1 of 3 had incomplete decode)"
    );
    assert_eq!(
        super::done_line("x.json", 1, 3, Language(3)),
        "Fertigkeiten exportiert nach x.json (1 von 3 unvollständig entschlüsselt)"
    );
}
