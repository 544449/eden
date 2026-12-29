//! An equipped item dragged onto the docked bag orders the unequip
//! (`CtoS 79`) whatever the character's `PvP` state: the client has no prebuilt
//! lock on it.

use eden_client::game_order::GameOrder;
use eden_client::inventory::{
    BagId, HighDetail, InventoryUpdate, ItemData, ItemOrder, PLAYER_INVENTORY_KIND, bag_type,
};
use eden_client::ui_forms::UiForms;
use eden_ui::game::{
    FaceHeights, FrameId, GameInput, Resources, ScaleInputs, Tree, UiScale, UiScaleLevel,
};

use super::InventoryHost;

const INV: u16 = 1;
const BACKPACK: u16 = 5;
const EQUIPPED: u16 = 9;
const SWORD: u32 = 3;

fn tree() -> Tree {
    let res = Resources::synthetic(FaceHeights {
        per_step: vec![12, 14, 16, 22, 26],
        base: 12,
    });
    Tree::new(UiScale::new(
        ScaleInputs::desktop(UiScaleLevel::Normal),
        &res.heights(0),
        [1280, 800],
    ))
}

/// The frame named `name`, depth first from the root.
fn named(tree: &Tree, name: &str) -> Option<FrameId> {
    let mut stack = vec![tree.root()];
    while let Some(id) = stack.pop() {
        if tree.name(id) == Some(name) {
            return Some(id);
        }
        stack.extend(tree.children(id).iter().rev());
    }
    None
}

/// **A `PvE` character's drag is not stopped at a `PvP` gate: the drop
/// of the equipped lead on the docked backpack's first slot orders `CtoS 79
/// {0, backpack, 0}`, with the prebuilt flag set.** Needs the retail forms
/// (`EDEN_GAME_DAT`) for the pane's slot places. **Fails if** the gate is back,
/// or the drop is built as a bag move.
#[test]
#[ignore = "retail forms: needs EDEN_GAME_DAT"]
#[allow(clippy::many_single_char_names, reason = "fixture tree and hosts")]
fn retail_an_equipped_item_drops_into_a_bag_as_an_unequip() {
    let Some(dat) = std::env::var_os("EDEN_GAME_DAT") else {
        // `EDEN_REQUIRE_GAME_DAT=1` turns the skip into a failure.
        assert!(
            std::env::var_os("EDEN_REQUIRE_GAME_DAT").is_none_or(|v| v != "1"),
            "EDEN_REQUIRE_GAME_DAT=1 and the retail archive is not reachable"
        );
        println!("SKIPPED -- NOT A PASS: no EDEN_GAME_DAT");
        return;
    };
    let forms = UiForms::open(std::path::Path::new(&dat)).expect("the forms file");
    let mut t = tree();
    let mut h = InventoryHost::default();
    let s = &mut h.store;
    assert!(s.apply(InventoryUpdate::Create {
        inventory: INV,
        kind: PLAYER_INVENTORY_KIND,
    }));
    for (kind, index, bag, slots) in [
        (bag_type::INVENTORY, 0, BACKPACK, 20),
        (bag_type::EQUIPPED, 0, EQUIPPED, 9),
    ] {
        assert!(s.apply(InventoryUpdate::AddBag {
            inventory: INV,
            bag_type: kind,
            index,
            bag: BagId(bag),
            slots,
            item: 0,
        }));
    }
    assert!(s.apply(InventoryUpdate::Detail {
        item: SWORD,
        data: ItemData {
            file_id: 0x383e,
            item_type: eden_client::agent_model::wield::item_type::SWORD,
            ..ItemData::default()
        },
        formula: 0,
        salvageable: 0,
        high: Some(HighDetail::default()),
    }));
    assert!(s.apply(InventoryUpdate::Place {
        inventory: INV,
        item: SWORD,
        bag: BagId(EQUIPPED),
        slot: 0,
    }));
    h.set_template_context(&mut t, Some(&forms), true, None);
    h.toggle_equipment(&mut t, Some(&forms));
    h.toggle_docked(0);
    h.refresh_equip(&mut t, Some(&forms));
    let k = t.scale().px_per_unit;
    let centre = |t: &Tree, id: FrameId| {
        let r = t.abs_rect(id).expect("placed");
        [(r.x + r.w * 0.5) * k, (r.y + r.h * 0.5) * k]
    };
    let from = centre(&t, named(&t, "PrimaryHand").expect("the lead slot"));
    let page = h
        .equip
        .as_ref()
        .and_then(|e| e.docked_page(&t))
        .expect("the docked bag");
    let r = t.abs_rect(page).expect("placed");
    // The first slot's centre: the page's slots sit under its header band.
    let slot = eden_ui::game::inventory::slot_rect(0, eden_ui::game::inventory::columns(r.w));
    let to = [
        (r.x + slot.x + slot.w * 0.5) * k,
        (r.y + slot.y + slot.h * 0.5) * k,
    ];
    let mut notifies = Vec::new();
    notifies.extend(t.input(GameInput::PointerMoved(from)));
    notifies.extend(t.input(GameInput::PointerButton {
        pos: from,
        primary: true,
        pressed: true,
    }));
    notifies.extend(t.input(GameInput::PointerMoved(to)));
    notifies.extend(t.input(GameInput::PointerButton {
        pos: to,
        primary: true,
        pressed: false,
    }));
    for n in notifies {
        let _ = h.on_notify(&mut t, Some(&forms), n);
    }
    let commands = h.take_commands();
    assert!(
        commands.contains(&ItemOrder::Game(GameOrder::Unequip {
            equip_slot: 0,
            bag_id: BACKPACK,
            slot: 0,
        })),
        "{commands:?}"
    );
}
