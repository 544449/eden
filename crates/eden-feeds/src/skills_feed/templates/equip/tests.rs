//! The equipment templates' preview and Load over a synthetic pair of item
//! tables, on an equipment code of six pieces, the armour a
//! Mesmer's, the leggings in three slots.
#![allow(clippy::arithmetic_side_effects, reason = "fixture table offsets")]

use std::sync::Arc;

use eden_client::game_order::GameOrder;
use eden_client::inventory::ItemOrder;
use eden_client::pvp_catalogue::{
    ANY_PROFESSION, ITEM_COUNT, ITEM_STRIDE, PvpCatalogue, UNLOCK_COUNT, UNLOCK_STRIDE,
};
use eden_client::skill::SkillData;
use eden_client::template::apply::Equipped;
use eden_client::template::{EquipItem, decode_equip, encode_equip};
use eden_client::ui_art::ItemDye;
use eden_client::ui_strings::StringKey;
use eden_ui::game::inspect::{self, Enabled};
use eden_ui::game::templates::{TYPE_EQUIPMENT, TemplatesDialog, text};
use eden_ui::game::{
    FaceHeights, FrameId, Notify, ScaleInputs, TextSource, Tree, UiScale, UiScaleLevel,
};

use super::super::{Character, EquipmentView, Own, TemplatesHost};
use crate::world_request::WorldRequest;

/// A six-piece equipment code.
const CODE: &str = "PkphnOXjkSa2CpsA52CZDAp3CJA";
/// Its pieces: `(slot, item)`, in its order.
const PIECES: [(u32, u32); 6] = [
    (0, 0x9e),
    (1, 0x5b),
    (2, 0x16),
    (3, 0x5b),
    (5, 0x1),
    (6, 0x5b),
];
/// The sword's upgrades.
const UPGRADES: [u32; 3] = [0x6b, 0x92, 0x149];
/// Every piece's dye.
const DYE: u16 = 9;
const WARRIOR: u8 = 1;
const MESMER: u8 = 5;
const AGENT: u32 = 11;
const INVENTORY: u16 = 7;
const RED: [u8; 4] = [0xed, 0, 2, 0xff];

fn tree() -> Tree {
    let heights = FaceHeights {
        per_step: vec![12, 14, 16, 22, 26],
        base: 12,
    };
    Tree::new(UiScale::new(
        ScaleInputs::desktop(UiScaleLevel::Normal),
        &heights,
        [1280, 800],
    ))
}

/// Item `i`'s model is `1000 + i` and unlock `i`'s `2000 + i`; the armour is
/// a Mesmer's, all else anyone's. Item 2 has no model.
fn tables() -> Arc<PvpCatalogue> {
    let mut items = vec![0u8; ITEM_COUNT * ITEM_STRIDE];
    let mut unlocks = vec![0u8; UNLOCK_COUNT * UNLOCK_STRIDE];
    let put = |t: &mut Vec<u8>, at: usize, v: u32| t[at..at + 4].copy_from_slice(&v.to_le_bytes());
    for i in 0..ITEM_COUNT {
        let id = u32::try_from(i).expect("a row");
        let own = [0x5b, 0x16, 0x1].contains(&id);
        put(
            &mut items,
            i * ITEM_STRIDE,
            if id == 2 { 0 } else { 1000 + id },
        );
        put(
            &mut items,
            i * ITEM_STRIDE + 0x10,
            if own {
                u32::from(MESMER)
            } else {
                ANY_PROFESSION
            },
        );
    }
    for i in 0..UNLOCK_COUNT {
        let id = u32::try_from(i).expect("a row");
        put(&mut unlocks, i * UNLOCK_STRIDE, 2000 + id);
        put(&mut unlocks, i * UNLOCK_STRIDE + 0x18, ANY_PROFESSION);
    }
    Arc::new(PvpCatalogue::from_bytes(&items, &unlocks).expect("the synthetic tables"))
}

/// A `PvP` character of `primary` in an outpost.
fn who(primary: u8) -> Character {
    Character {
        observer: false,
        agent: AGENT,
        controlled: AGENT,
        map: 0,
        prebuilt: true,
        primary,
        secondary_bits: 0,
        own: (primary, 0),
    }
}

fn units(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

/// The storage menu's value for Code.
const CODE_DIALOG: u32 = 0;

/// The Code dialog a chat link opens on `code` for a player who wears
/// something, the tables read when `ready`. It asks for nothing.
fn linked(tree: &mut Tree, code: &[u16], who: Character, ready: bool) -> TemplatesHost {
    let mut host = TemplatesHost::default();
    host.set_equipment(Some(EquipmentView {
        inventory: INVENTORY,
        ..EquipmentView::default()
    }));
    let name = units("Synthetic Kit");
    let own = Own::Given { code, name: &name };
    host.open(tree, CODE_DIALOG, TYPE_EQUIPMENT, who, own, None);
    if ready {
        host.set_pvp_tables(tree, Some(tables()), who, &|_| None);
    }
    assert!(host.take_requests().is_empty(), "a link asks for nothing");
    host
}

/// The button that shows client string `id`, and whether it is active.
fn button(tree: &Tree, id: u32) -> (FrameId, bool) {
    let row = inspect::snapshot(tree)
        .rows
        .into_iter()
        .find(|r| r.kind == "button" && r.text == TextSource::Authored(id))
        .expect("the button");
    (row.id, row.enabled == Enabled::On)
}

/// Whether Load, Save and Send to chat are active.
fn active(tree: &Tree) -> [bool; 3] {
    [text::LOAD, text::SAVE, text::SEND].map(|id| button(tree, id).1)
}

/// Load pressed (the notify even a grey button's press would have to bring):
/// the creates sent, `(inventory, slot, item, colour)`.
fn load(host: &mut TemplatesHost, tree: &mut Tree, who: Character) -> Vec<(u16, u8, u16, u8)> {
    let press = Notify::Activated(button(tree, text::LOAD).0);
    let done = host.notify(tree, press, &SkillData::default(), who, &|_| None);
    assert_eq!(done, Ok(None));
    host.take_requests()
        .into_iter()
        .map(|r| match r {
            WorldRequest::Item(ItemOrder::Game(GameOrder::PvpItemCreate {
                inventory,
                slot,
                item,
                color,
                ..
            })) => (inventory, slot, item, color),
            other => panic!("not a create: {other:?}"),
        })
        .collect()
}

/// Six pieces in the code's order and dye, whatever their slot, the sword's
/// three upgrades under it, over the profession the armour needs. Catches a
/// piece dropped for not fitting its slot, or sorted by it.
#[test]
fn a_codes_six_pieces_show_in_its_order() {
    let code = units(CODE);
    let t = decode_equip(&code).expect("the code");
    let slots: Vec<_> = t.used().map(|i| (i.slot, i.item)).collect();
    assert_eq!(slots, PIECES);
    let mut tree = tree();
    let host = linked(&mut tree, &code, who(WARRIOR), true);
    let (profession, summary) = host.preview.summary(RED).expect("shown");
    let dye = |color| ItemDye {
        flags: 0x2000_0000,
        color,
        material: 0,
    };
    let items: Vec<_> = summary.pieces.iter().map(|p| p.item).collect();
    let want: Vec<_> = PIECES.map(|(_, i)| Some((1000 + i, dye(DYE)))).to_vec();
    assert_eq!(items, want);
    let upgrades: Vec<_> = summary.pieces.iter().map(|p| p.upgrades.len()).collect();
    assert_eq!(upgrades, [3, 0, 0, 0, 0, 0]);
    let sword = summary.pieces.first().map(|p| p.upgrades.clone());
    assert_eq!(
        sword,
        Some(UPGRADES.map(|m| Some((2000 + m, dye(0)))).to_vec())
    );
    let name = eden_client::labels::profession_string_id(MESMER).map(StringKey::Id);
    assert!(name.is_some());
    assert_eq!(profession, name);
}

/// Another primary: the profession red, Load grey, Save and Send to chat
/// active, and nothing sent; the right one: Load active, six creates.
/// Catches the check that took every profession for "any".
#[test]
fn only_the_armours_profession_may_load_it() {
    let code = units(CODE);
    let mut tree = tree();
    let mut host = linked(&mut tree, &code, who(WARRIOR), true);
    let refused = |h: &TemplatesHost| h.preview.summary(RED).expect("shown").1.refused;
    assert_eq!(refused(&host), Some(RED));
    assert_eq!(active(&tree), [false, true, true]);
    assert_eq!(load(&mut host, &mut tree, who(WARRIOR)), []);
    host.close(&mut tree);

    let mut host = linked(&mut tree, &code, who(MESMER), true);
    assert_eq!(refused(&host), None);
    assert_eq!(active(&tree), [true; 3]);
    let sent = load(&mut host, &mut tree, who(MESMER));
    let want: Vec<_> = PIECES
        .iter()
        .map(|&(slot, item)| {
            let byte = |v| u8::try_from(v).expect("a byte");
            (
                INVENTORY,
                byte(slot),
                u16::try_from(item).expect("an item"),
                byte(u32::from(DYE)),
            )
        })
        .collect();
    assert_eq!(sent, want);
}

/// The refusals before the armour: no `PvP` character, observing (both name
/// profession 0, not red), another map (the Mesmer's still named).
#[test]
fn a_roleplayer_an_observer_and_another_map_load_nothing() {
    let mesmer = who(MESMER);
    let none = eden_client::labels::profession_string_id(0).map(StringKey::Id);
    let own = eden_client::labels::profession_string_id(MESMER).map(StringKey::Id);
    for (who, name) in [
        (
            Character {
                prebuilt: false,
                ..mesmer
            },
            none,
        ),
        (
            Character {
                observer: true,
                ..mesmer
            },
            none,
        ),
        (Character { map: 1, ..mesmer }, own),
    ] {
        let mut tree = tree();
        let mut host = linked(&mut tree, &units(CODE), who, true);
        assert_eq!(active(&tree), [false, true, true], "{who:?}");
        let (profession, summary) = host.preview.summary(RED).expect("shown");
        assert_eq!((profession, summary.refused), (name, None), "{who:?}");
        assert_eq!(load(&mut host, &mut tree, who), [], "{who:?}");
    }
}

/// Before the tables are read, and when they do not read: nothing shown,
/// Load grey, nothing sent; they are asked for once.
#[test]
fn nothing_loads_before_the_tables_are_read() {
    let mut tree = tree();
    let who = who(MESMER);
    let mut host = linked(&mut tree, &units(CODE), who, false);
    assert!(host.wants_pvp_tables());
    assert_eq!(active(&tree), [false, true, true]);
    assert_eq!(host.preview.summary(RED), None);
    assert_eq!(load(&mut host, &mut tree, who), []);
    host.set_pvp_tables(&mut tree, None, who, &|_| None);
    assert!(!host.wants_pvp_tables(), "asked once");
    assert_eq!(active(&tree), [false, true, true]);
    host.set_pvp_tables(&mut tree, Some(tables()), who, &|_| None);
    assert_eq!(active(&tree), [true; 3], "judged again");
}

/// The dialog's rows are made when the template changes, not each frame,
/// nor when the same code is set again. Catches a rebuild a frame.
#[test]
fn the_preview_is_built_only_when_the_template_changes() {
    let mut tree = tree();
    let who = who(MESMER);
    let mut host = linked(&mut tree, &units(CODE), who, true);
    let place = |host: &mut TemplatesHost, tree: &mut Tree| {
        let TemplatesHost {
            dialog, preview, ..
        } = host;
        let d: &TemplatesDialog = dialog.as_ref().expect("open");
        preview.place(tree, d, RED)
    };
    assert!(place(&mut host, &mut tree), "the first frame");
    assert!(!place(&mut host, &mut tree), "the next one");
    host.show_code(&mut tree, &units(CODE), &units("Synthetic Kit"), who);
    assert!(!place(&mut host, &mut tree), "the same code");
    host.show_code(&mut tree, &units("PkJA"), &units("Synthetic Kit"), who);
    assert!(place(&mut host, &mut tree), "another code");
}

/// The player's own equipment (`348`) never replaces a code that was given
/// or typed; the plain Code button asks for it (`133`) and shows it.
/// Catches a chat link that shows what the player wears.
#[test]
fn the_players_own_equipment_never_replaces_a_given_code() {
    let mut tree = tree();
    let who = who(MESMER);
    let worn = [EquipItem {
        slot: 2,
        item: 0x16,
        color: 9,
        ..EquipItem::default()
    }];
    let answer = |host: &mut TemplatesHost, tree: &mut Tree| {
        host.equip_spec(tree, INVENTORY, &worn, who);
        let code = host.dialog.as_ref().expect("open").code(tree);
        let pieces = host.preview.summary(RED).map_or(0, |s| s.1.pieces.len());
        (String::from_utf16_lossy(&code), pieces)
    };
    let given = (CODE.to_string(), PIECES.len());
    let mut host = linked(&mut tree, &units(CODE), who, true);
    assert_eq!(answer(&mut host, &mut tree), given, "a link");

    let ask = |host: &mut TemplatesHost, tree: &mut Tree| {
        let own = Own::Agent(None);
        host.open(tree, CODE_DIALOG, TYPE_EQUIPMENT, who, own, None);
        let sent = host.take_requests();
        let [WorldRequest::Item(ItemOrder::Game(GameOrder::PvpEquipSpecRequest { inventory }))] =
            sent.as_slice()
        else {
            panic!("not one request: {sent:?}");
        };
        assert_eq!(*inventory, INVENTORY);
    };
    ask(&mut host, &mut tree);
    let (code, pieces) = answer(&mut host, &mut tree);
    let t = decode_equip(&units(&code)).expect("the player's code");
    let slots: Vec<_> = t.used().map(|i| (i.slot, i.item)).collect();
    assert_eq!((slots, pieces), (vec![(2, 0x16)], 1), "the plain Code");

    ask(&mut host, &mut tree);
    host.show_code(&mut tree, &units(CODE), &units("Synthetic Kit"), who);
    assert_eq!(answer(&mut host, &mut tree), given, "given while it waits");

    ask(&mut host, &mut tree);
    let d = host.dialog.as_ref().expect("open");
    d.set_code(&mut tree, &units(CODE));
    host.set_data_from_code(&mut tree, &SkillData::default(), who);
    assert_eq!(answer(&mut host, &mut tree), given, "typed while it waits");
}

/// A piece with item 0 has no picture, and its Load keeps the slot's own
/// `PvP` item: that item's index is sent. One without an index, one whose
/// row has no model and an empty slot send nothing.
#[test]
fn an_item_0_keeps_the_slots_own_pvp_item() {
    let mut t = decode_equip(&units(CODE)).expect("the code");
    for (i, slot) in t.items.iter_mut().zip([2, 3, 4, 5]) {
        *i = EquipItem {
            slot,
            color: 9,
            ..EquipItem::default()
        };
    }
    t.count = 4;
    let mut view = EquipmentView {
        inventory: INVENTORY,
        ..EquipmentView::default()
    };
    let own = |pvp_index| {
        Some(Equipped {
            pvp: true,
            pvp_index,
        })
    };
    view.slots[2] = own(0x40);
    view.slots[3] = own(0);
    view.slots[4] = own(2);
    let mut tree = tree();
    let who = who(MESMER);
    let mut host = linked(&mut tree, &encode_equip(&t), who, true);
    host.set_equipment(Some(view));
    let (_, summary) = host.preview.summary(RED).expect("shown");
    assert_eq!(summary.pieces, []);
    assert_eq!(load(&mut host, &mut tree, who), [(INVENTORY, 2, 0x40, 9)]);
}
