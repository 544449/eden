use super::*;
use crate::inventory::tools::item_type;
use crate::inventory::{BagId, HighDetail, InventoryUpdate, ItemData, PLAYER_INVENTORY_KIND};

const INV: u16 = 1;
const BAG: BagId = BagId(5);

/// A value-lookup code word: `id` in bits 20..30, `value` in 8..18.
const fn code(id: u32, value: u32) -> u32 {
    (id << 20) | (value << 8)
}

fn put(
    store: &mut InventoryStore,
    id: u32,
    item_type: u8,
    flags: u32,
    formula: u16,
    codes: Vec<u32>,
) {
    assert!(store.apply(InventoryUpdate::Detail {
        item: id,
        data: ItemData {
            file_id: 1,
            item_type,
            material: 0,
            color: 0,
            value: 0,
            flags,
        },
        formula,
        salvageable: 0,
        high: Some(HighDetail {
            model_id: 0,
            count: 1,
            name: None,
            codes,
        }),
    }));
    let slot = u8::try_from(id).expect("small id");
    assert!(store.apply(InventoryUpdate::Place {
        inventory: INV,
        item: id,
        bag: BAG,
        slot,
    }));
}

fn store() -> InventoryStore {
    let mut s = InventoryStore::default();
    assert!(s.apply(InventoryUpdate::Create {
        inventory: INV,
        kind: PLAYER_INVENTORY_KIND,
    }));
    assert!(s.apply(InventoryUpdate::AddBag {
        inventory: INV,
        bag_type: crate::inventory::bag_type::INVENTORY,
        index: 0,
        bag: BAG,
        slots: 20,
        item: 0,
    }));
    s
}

fn kit(s: &mut InventoryStore, id: u32, tool: u32) {
    put(
        s,
        id,
        KIT_TYPE,
        0x100_0000,
        0,
        vec![code(TOOL_CODE, tool), CODE_END],
    );
}

/// The item's tool reads the value of code `0x25e` (default 10): the code's value, the
/// default without one, and nothing past the stream's end.
#[test]
fn the_tool_is_the_kits_code_value() {
    let mut s = store();
    kit(&mut s, 1, 3);
    put(
        &mut s,
        2,
        KIT_TYPE,
        0,
        0,
        vec![CODE_END, code(TOOL_CODE, 2)],
    );
    assert_eq!(s.item(1).map(tool), Some(3));
    assert_eq!(s.item(2).map(tool), Some(TOOL_NONE));
}

/// The formula is the wire's minus one; a wire formula of 0 is "no formula".
#[test]
fn the_formula_is_the_wires_minus_one_or_none() {
    let mut s = store();
    put(&mut s, 1, 2, 0, 0, vec![]);
    put(&mut s, 2, 2, 0, 0x101, vec![]);
    put(&mut s, 3, 2, 0, 1, vec![]);
    assert_eq!(s.item(1).map(formula), Some(None));
    assert_eq!(s.item(2).map(formula), Some(Some(0x100)));
    assert_eq!(s.item(3).map(formula), Some(Some(0)));
}

/// The use: tool 1 and unknown tools are generic (kind `0xd`), 2/3/6
/// salvage (`0xe`), 7 orders a use; a non-kit is not a tool.
/// The refusal's sign lies on top only where the tool does nothing, over the
/// kit's own picture on the arrow.
#[test]
fn the_cursor_shows_the_tool_and_the_refusal() {
    let id_kit = ToolMode::Generic {
        overlay: IDENTIFY_OVERLAY,
    };
    let refused = [
        (id_kit, [9085, 152_353, 89_820]),
        (ToolMode::Upgrade, [9085, 111_825, 89_820]),
        (ToolMode::Salvage, [111_825, 89_820, 0]),
    ];
    for (mode, files) in refused {
        assert_eq!(mode.cursor(effect::NONE), files, "{mode:?}");
    }
    assert_eq!(id_kit.cursor(effect::GENERIC), [9085, 152_353, 0]);
    let ask = ToolMode::Salvage.cursor(effect::SALVAGE_ASK);
    assert_eq!(ask, [200_254, 0, 0]);
}

#[test]
fn a_kit_starts_its_tool_drag() {
    let mut s = store();
    for (id, t) in [(1, 1), (2, 2), (3, 3), (4, 6), (5, 7), (6, 4)] {
        kit(&mut s, id, t);
    }
    put(&mut s, 7, 9, 0x100_0000, 0, vec![]);
    put(&mut s, 8, item_type::QUEST_ITEM, 0x100_0000, 0, vec![]);
    let use_of = |id: u32| s.item(id).and_then(|i| on_use(i, id, &[9]));
    assert_eq!(
        use_of(1),
        Some(UseAction::Tool(ToolMode::Generic {
            overlay: IDENTIFY_OVERLAY
        }))
    );
    for id in [2, 3, 4] {
        assert_eq!(use_of(id), Some(UseAction::Tool(ToolMode::Salvage)));
    }
    assert_eq!(
        use_of(5),
        Some(UseAction::Order(ItemOrder::Use { item: 5 }))
    );
    assert_eq!(
        use_of(6),
        Some(UseAction::Tool(ToolMode::Generic { overlay: TOOL_ART }))
    );
    assert_eq!(
        use_of(7),
        Some(UseAction::Order(ItemOrder::Use { item: 7 }))
    );
    assert_eq!(use_of(8), None);
}

/// The salvage mouse-op effect's refusals and answers.
#[test]
fn the_salvage_effect_follows_the_client() {
    let mut s = store();
    kit(&mut s, 1, 2);
    kit(&mut s, 2, 3);
    // An upgradeable weapon (formula present), plain.
    put(&mut s, 3, 2, 0, 0x10, vec![]);
    // The same, gold (`0x20000`: the ask bits `0x420000`).
    put(&mut s, 4, 2, 0x2_0000, 0x10, vec![]);
    // No formula and no window bit: nothing to salvage.
    put(&mut s, 5, 2, 0, 0, vec![]);
    // Never salvaged.
    put(&mut s, 6, 2, flag::NO_SALVAGE, 0x10, vec![]);
    // A window bit (`0x10000`), with and without a formula.
    put(&mut s, 7, 2, 0x1_0000, 0x10, vec![]);
    put(&mut s, 8, 2, 0x1_0000, 0, vec![]);
    // Asks first (`0x800000`) and nothing to remove: refused.
    put(&mut s, 9, 2, flag::CONFIRM | 0x1_0000, 0, vec![]);
    // An upgrade component with a target type.
    put(
        &mut s,
        10,
        8,
        0,
        0x10,
        vec![code(COMPONENT_TARGET_CODE, 3), CODE_END],
    );
    assert_eq!(salvage_effect(&s, 3, 1), effect::SALVAGE_PLAIN);
    assert_eq!(salvage_effect(&s, 4, 1), effect::SALVAGE_ASK);
    assert_eq!(salvage_effect(&s, 5, 1), effect::NONE);
    assert_eq!(salvage_effect(&s, 2, 1), effect::NONE, "a kit");
    assert_eq!(salvage_effect(&s, 1, 1), effect::NONE, "the kit itself");
    assert_eq!(salvage_effect(&s, 6, 1), effect::NONE);
    assert_eq!(salvage_effect(&s, 7, 1), effect::SALVAGE_ASK);
    assert_eq!(salvage_effect(&s, 8, 1), effect::SALVAGE_ASK);
    assert_eq!(salvage_effect(&s, 9, 1), effect::NONE);
    assert_eq!(salvage_effect(&s, 10, 1), effect::NONE);
    // The basic kit answers plain for anything it takes.
    assert_eq!(salvage_effect(&s, 4, 2), effect::SALVAGE_PLAIN);
    assert_eq!(salvage_effect(&s, 5, 2), effect::NONE);
}

/// The click: a salvage kit begins the session (`CtoS 119`), a generic
/// tool interacts (`CtoS 108`); the kit itself and an equipped bag take
/// nothing.
#[test]
fn a_click_applies_the_tool() {
    let mut s = store();
    kit(&mut s, 1, 2);
    put(&mut s, 3, 2, 0, 0x10, vec![]);
    assert_eq!(
        apply(&s, ToolMode::Salvage, 3, 1, effect::SALVAGE_PLAIN),
        Some(ItemOrder::SalvageBegin {
            inventory: INV,
            kit: 1,
            item: 3
        })
    );
    let generic = ToolMode::Generic {
        overlay: IDENTIFY_OVERLAY,
    };
    assert_eq!(
        apply(&s, generic, 3, 1, effect::GENERIC),
        Some(ItemOrder::Interact { tool: 1, item: 3 })
    );
    assert_eq!(apply(&s, ToolMode::Salvage, 1, 1, effect::NONE), None);
    assert_eq!(apply(&s, ToolMode::Salvage, 3, 1, effect::BAG), None);
    assert_eq!(target_effect(&s, generic, 3, 1), effect::GENERIC);
    assert_eq!(target_effect(&s, generic, 1, 1), effect::NONE);
}

/// The client's item type words: an axe takes group `0x28` and all three kinds;
/// a chest piece and boots a prefix and a suffix and no inscription; type `0xc`
/// no prefix and a suffix only strict; four types are named by the "no string"
/// id. Catches a row shifted or a word out of place.
#[test]
fn the_item_type_words_are_the_clients() {
    use type_bit as b;
    let has = |t: u8, bit: u32| item_type_word(t) >> bit & 1 == 1;
    assert!(has(item_type::AXE, b::TARGET_28) && has(item_type::AXE, b::INSCRIPTION));
    for t in [item_type::AXE, item_type::CHESTPIECE, item_type::BOOTS] {
        assert!(has(t, b::PREFIX) && has(t, b::SUFFIX), "type {t}");
    }
    assert!(!has(item_type::CHESTPIECE, b::INSCRIPTION));
    assert!(!has(item_type::BOOTS, b::INSCRIPTION));
    assert!(!has(0xc, b::PREFIX) && has(0xc, b::SUFFIX) && has(0xc, b::SUFFIX_NEEDS_BASE));
    let unnamed: Vec<usize> = (0..ITEM_TYPE_ROWS)
        .filter(|&t| ITEM_TYPES[t][1] == crate::ui_strings::NO_STRING)
        .collect();
    assert_eq!(unnamed, [1, 6, 25, 33]);
    assert_eq!(ITEM_TYPES[45], [0x8, 0x1_5bc8, 0x2, 0x2]);
    assert_eq!(item_type_word(46), 0, "past the table");
}

/// An axe (type 2) and a chest piece (type 7); a component targeting
/// group `0x28` (the axe's bit 0) or the chest's own type.
fn upgrade_store() -> InventoryStore {
    use upgrade_flag as f;
    let mut s = store();
    put(&mut s, 1, item_type::AXE, f::INSCRIBABLE, 0x10, vec![]);
    put(&mut s, 2, item_type::AXE, 0, 0x10, vec![]);
    put(&mut s, 3, item_type::CHESTPIECE, 0, 0x10, vec![]);
    let axe_part = vec![code(COMPONENT_TARGET_CODE, 0x28), CODE_END];
    // An axe prefix, suffix and inscription.
    put(&mut s, 4, COMPONENT_TYPE, f::PREFIX, 0, axe_part.clone());
    put(&mut s, 5, COMPONENT_TYPE, f::SUFFIX, 0, axe_part.clone());
    put(&mut s, 6, COMPONENT_TYPE, f::INSCRIPTION, 0, axe_part);
    // A rune for the chest's own type, a suffix.
    put(
        &mut s,
        8,
        COMPONENT_TYPE,
        f::SUFFIX,
        0,
        vec![
            code(COMPONENT_TARGET_CODE, u32::from(item_type::CHESTPIECE)),
            CODE_END,
        ],
    );
    s
}

/// The upgrade validation + the inscription rule: an inscription only
/// onto an inscribable item; a component only onto its target type; the
/// component itself and a missing item refuse.
#[test]
fn an_upgrade_lights_only_a_target_that_takes_it() {
    let s = upgrade_store();
    assert_eq!(upgrade_effect(&s, 1, 4), effect::UPGRADE);
    assert_eq!(upgrade_effect(&s, 2, 5), effect::UPGRADE);
    assert_eq!(upgrade_effect(&s, 1, 6), effect::UPGRADE);
    assert_eq!(upgrade_effect(&s, 2, 6), effect::NONE, "not inscribable");
    assert_eq!(upgrade_effect(&s, 3, 4), effect::NONE, "chest: no 0x28");
    assert_eq!(upgrade_effect(&s, 3, 8), effect::UPGRADE, "its own type");
    assert_eq!(upgrade_effect(&s, 2, 8), effect::NONE);
    assert_eq!(upgrade_effect(&s, 4, 4), effect::NONE, "itself");
    assert_eq!(upgrade_effect(&s, 99, 4), effect::NONE);
    assert_eq!(target_effect(&s, ToolMode::Upgrade, 1, 4), effect::UPGRADE);
    assert_eq!(apply(&s, ToolMode::Upgrade, 1, 4, effect::UPGRADE), None);
}

/// A component for one profession fits only that profession's item; 0xb
/// fits any.
#[test]
fn a_profession_component_needs_the_same_profession() {
    /// Profession id 1, Warrior.
    const WARRIOR: u8 = 1;
    let mut s = upgrade_store();
    assert!(s.apply(InventoryUpdate::Profession {
        item: 4,
        profession: WARRIOR,
    }));
    assert_eq!(upgrade_effect(&s, 1, 4), effect::NONE);
    assert!(s.apply(InventoryUpdate::Profession {
        item: 1,
        profession: WARRIOR,
    }));
    assert_eq!(upgrade_effect(&s, 1, 4), effect::UPGRADE);
}

/// The upgrade compatibility test: exactly one kind; the base's refusals; the
/// strict suffix rule of the `0x200` types (type `0xc`).
#[test]
fn compatibility_follows_the_type_word() {
    use upgrade_flag as f;
    assert!(upgrade_compatible(f::PREFIX, item_type::AXE, 0, true));
    assert!(!upgrade_compatible(
        f::PREFIX | f::SUFFIX,
        item_type::AXE,
        0,
        true
    ));
    assert!(!upgrade_compatible(0, item_type::AXE, 0, true));
    assert!(!upgrade_compatible(
        f::PREFIX,
        item_type::AXE,
        f::NO_PREFIX,
        true
    ));
    assert!(!upgrade_compatible(f::PREFIX, item_type::AXE, 0x42, true));
    assert!(upgrade_compatible(f::PREFIX, item_type::AXE, 0x42, false));
    assert!(!upgrade_compatible(
        f::SUFFIX,
        item_type::AXE,
        f::NO_SUFFIX,
        true
    ));
    assert!(!upgrade_compatible(f::INSCRIPTION, item_type::AXE, 0, true));
    // Type `0xc` takes no prefix, and a suffix only with `0x400` (strict).
    assert!(!upgrade_compatible(f::PREFIX, 0xc, 0, true));
    assert!(!upgrade_compatible(f::SUFFIX, 0xc, 0, true));
    assert!(upgrade_compatible(f::SUFFIX, 0xc, f::SUFFIX_BASE, true));
    assert!(upgrade_compatible(f::SUFFIX, 0xc, 0, false));
    // Boots (no inscription bit) take no inscription.
    assert!(!upgrade_compatible(
        f::INSCRIPTION,
        item_type::BOOTS,
        f::INSCRIBABLE,
        true
    ));
}

/// The component apply: a prefix goes to slot 0, a suffix to 1, an
/// inscription to 2; the sound by target type (an axe's `0x28` group has
/// none of its own; type 2 does).
#[test]
fn a_drop_gives_the_slot_and_the_sound() {
    use upgrade_flag as f;
    let mut s = upgrade_store();
    let slot = |s: &InventoryStore, id| apply_component(s, id, 1).map(|a| a.slot);
    assert_eq!(slot(&s, 4), Some(upgrade_slot::PREFIX));
    assert_eq!(slot(&s, 5), Some(upgrade_slot::SUFFIX));
    assert_eq!(slot(&s, 6), Some(upgrade_slot::INSCRIPTION));
    assert_eq!(
        apply_component(&s, 4, 1).map(|a| a.sound),
        Some(UPGRADE_SOUND)
    );
    let typed = vec![code(COMPONENT_TARGET_CODE, 2), CODE_END];
    put(&mut s, 10, COMPONENT_TYPE, f::PREFIX, 0, typed.clone());
    put(&mut s, 11, COMPONENT_TYPE, f::SUFFIX, 0, typed.clone());
    put(&mut s, 12, COMPONENT_TYPE, f::INSCRIPTION, 0, typed);
    let sound = |id| apply_component(&s, id, 1).map(|a| a.sound);
    assert_eq!(sound(10), Some(144_763));
    assert_eq!(sound(11), Some(144_764));
    assert_eq!(sound(12), Some(UPGRADE_SOUND));
}

/// The use: an upgrade component starts drag kind `0xb`.
#[test]
fn a_component_starts_the_upgrade_drag() {
    let s = upgrade_store();
    let action = s.item(4).and_then(|i| on_use(i, 4, &[9]));
    assert_eq!(action, Some(UseAction::Tool(ToolMode::Upgrade)));
    assert_eq!(ToolMode::Upgrade.kind(), 0xb);
}

/// A suffix on target type `0x20` plays 144 772; a type without its own
/// sounds (3) and an inscription on a listed type play the default.
#[test]
fn the_apply_sound_follows_the_target_type_and_slot() {
    assert_eq!(upgrade_sound(0x20, upgrade_slot::SUFFIX), 144_772);
    assert_eq!(upgrade_sound(0x20, upgrade_slot::PREFIX), 144_771);
    assert_eq!(upgrade_sound(3, upgrade_slot::SUFFIX), UPGRADE_SOUND);
    assert_eq!(
        upgrade_sound(0x02, upgrade_slot::INSCRIPTION),
        UPGRADE_SOUND
    );
    assert_eq!(UPGRADE_SOUND, 144_762);
}
