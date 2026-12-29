use eden_client::inventory::trade::TradeOrder;
use eden_client::inventory::{BagId, ItemOrder, PLAYER_INVENTORY_KIND, bag_type};
use eden_client::options::{EdenPref, PrefId};
use eden_link::game::{ItemDetailHigh, ItemDetailLow, ItemMessage, MiscMessage, TradeMessage};
use eden_ui::game::Tree;

use super::super::WorldUi;
use super::{MATERIAL_STORAGE_FEATURE, MissionMap, SHIFT};
use crate::world_ui::test_support::plain_1280x800 as tree;

const INV: u16 = 1;
const STACK: u32 = 300;
const KIT: u32 = 301;
const BACKPACK_BAG: u16 = 1;
const STORAGE_BAG: u16 = 8;
/// `GetIsStackable`'s bit.
const STACKABLE: u32 = 0x8_0000;
/// The kit modifier `0x25e8` with `arg1` 1 (identification).
const ID_KIT_CODE: u32 = 0x25e8 << 16 | 1 << 8;

fn low(item: u32, flags: u32) -> ItemDetailLow {
    ItemDetailLow {
        item,
        file_id: 5,
        item_type: 0,
        material: 0,
        field_22: 0,
        formula: 0,
        salvageable: 0,
        flags,
        value: 10,
    }
}

/// A backpack with a stack of 10 and an identification kit, and one
/// storage pane, in an outpost.
fn world(tree: &mut Tree) -> WorldUi {
    let mut ui = WorldUi::default();
    let add_bag = |bag_type, index, bag_id| ItemMessage::AddBag {
        inventory: INV,
        bag_type,
        index,
        bag_id,
        slots: 4,
        item: 0,
    };
    let place = |item, slot| ItemMessage::Place {
        moved: false,
        inventory: INV,
        item,
        bag_id: BACKPACK_BAG,
        slot,
    };
    ui.inventory_host.pump(
        tree,
        None,
        vec![
            ItemMessage::Create {
                inventory: INV,
                kind: PLAYER_INVENTORY_KIND,
            },
            add_bag(bag_type::INVENTORY, 0, BACKPACK_BAG),
            add_bag(bag_type::STORAGE, 7, STORAGE_BAG),
            ItemMessage::DetailLow(low(STACK, STACKABLE)),
            ItemMessage::Count {
                item: STACK,
                quantity: 10,
            },
            ItemMessage::DetailAll(
                low(KIT, 0),
                ItemDetailHigh {
                    field_28: 0,
                    field_2c: 0,
                    name: Vec::new(),
                    codes: vec![ID_KIT_CODE],
                },
            ),
            place(STACK, 0),
            place(KIT, 1),
        ],
    );
    let _ = ui.inventory_host.take_commands();
    ui.name_context.map = Some(MissionMap::Outpost);
    ui
}

fn on(ui: &mut WorldUi, pref: EdenPref) {
    ui.set_option_pref(PrefId::Eden(pref), 1);
}

/// `StoC 15`'s feature `0x83` sizes the material slots: one
/// upgrade, 500. Catches another feature read, or the rows not reaching the size.
#[test]
fn the_material_storage_upgrade_sizes_the_material_slots() {
    let mut tree = tree();
    let mut ui = WorldUi::default();
    assert_eq!(ui.storage_sizing(1).material_max, 250);
    let feature = |feature, a| {
        ItemMessage::Account(MiscMessage::AccountFeature {
            feature,
            values: [a, 0],
        })
    };
    let other = u16::try_from(MATERIAL_STORAGE_FEATURE + 1).unwrap_or(0);
    let ours = u16::try_from(MATERIAL_STORAGE_FEATURE).unwrap_or(0);
    ui.pump_items(vec![feature(other, 5), feature(ours, 1)], &mut tree);
    assert_eq!(
        ui.storage_sizing(7),
        super::Sizing {
            quantity: 7,
            material_max: 500
        }
    );
}

/// Ctrl+Shift on a stack asks how many and sends nothing; OK moves that
/// many (`CtoS 117`); Ctrl alone moves the whole stack. Catches Shift ignored,
/// a send before OK, or the quantity ignored.
#[test]
fn ctrl_shift_asks_then_moves_the_part() {
    let mut tree = tree();
    let mut ui = world(&mut tree);
    on(&mut ui, EdenPref::StorageCtrlClick);
    ui.alert_keys.insert(1);
    ui.held_mods.key(SHIFT, true);
    ui.inventory_host.push_click(STACK);
    ui.storage_clicks(&mut tree);
    assert_eq!(ui.inventory_host.split_item(), Some(STACK));
    assert!(ui.inventory_host.take_commands().is_empty(), "asks first");
    ui.inventory_host.accept_split(&mut tree, 4);
    ui.storage_clicks(&mut tree);
    assert_eq!(
        ui.inventory_host.take_commands(),
        vec![ItemOrder::MoveQuantity {
            item: STACK,
            quantity: 4,
            bag: BagId(STORAGE_BAG),
            slot: 0
        }]
    );
    ui.held_mods.key(SHIFT, false);
    ui.inventory_host.push_click(STACK);
    ui.storage_clicks(&mut tree);
    assert_eq!(
        ui.inventory_host.take_commands(),
        vec![ItemOrder::Move {
            item: STACK,
            bag: BagId(STORAGE_BAG),
            slot: 0
        }]
    );
}

/// Ctrl on an identification kit starts Identify All only with its
/// switch (off by default), and never moves the kit then. Catches the job
/// without the switch, or the kit moved instead.
#[test]
fn ctrl_on_an_identification_kit_identifies_all_with_its_switch() {
    let mut tree = tree();
    let mut ui = world(&mut tree);
    ui.alert_keys.insert(1);
    ui.inventory_host.push_click(KIT);
    ui.storage_clicks(&mut tree);
    assert!(!ui.inventory_host.identifying(), "off by default");
    on(&mut ui, EdenPref::StorageCtrlClick);
    on(&mut ui, EdenPref::IdentifyAllCtrlClick);
    ui.inventory_host.push_click(KIT);
    ui.storage_clicks(&mut tree);
    assert!(ui.inventory_host.identifying());
    assert!(ui.inventory_host.take_commands().is_empty(), "not moved");
}

/// Ctrl on a salvage kit opens GWToolbox's "Salvage All?" prompt over the
/// items, each ticked: Cancel starts nothing; Escape with an item ticked
/// unticks every item and hides OK, Escape then cancels; "Select All"
/// ticks them again; OK salvages the ticked ones and the prompt turns to
/// "Salvaging items...", whose Cancel stops the job and closes the session;
/// a ticked item's "Wiki" opens its page.
/// Catches the prompt skipped, an unticked item salvaged, OK shown with nothing
/// ticked, or Cancel leaving the job running.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "one salvage-all session, step by step"
)]
fn ctrl_on_a_kit_opens_the_salvage_all_prompt() {
    use eden_client::inventory::ItemOrder;
    use eden_ui::game::Notify;

    const SALVAGE_KIT: u32 = 303;
    const LOOT: u32 = 304;
    const SALVAGE_KIT_CODE: u32 = 0x25e8 << 16 | 3 << 8;
    let mut tree = tree();
    let mut ui = world(&mut tree);
    ui.inventory_host.pump(
        &mut tree,
        None,
        vec![
            ItemMessage::DetailAll(
                low(SALVAGE_KIT, 0),
                ItemDetailHigh {
                    field_28: 0,
                    field_2c: 0,
                    name: Vec::new(),
                    codes: vec![SALVAGE_KIT_CODE],
                },
            ),
            ItemMessage::Place {
                moved: false,
                inventory: INV,
                item: SALVAGE_KIT,
                bag_id: STORAGE_BAG,
                slot: 0,
            },
            ItemMessage::DetailLow(ItemDetailLow {
                formula: 1,
                ..low(LOOT, 1)
            }),
            ItemMessage::Place {
                moved: false,
                inventory: INV,
                item: LOOT,
                bag_id: BACKPACK_BAG,
                slot: 2,
            },
        ],
    );
    let _ = ui.inventory_host.take_commands();
    on(&mut ui, EdenPref::SalvageAllCtrlClick);
    ui.alert_keys.insert(1);
    let open = |ui: &mut WorldUi, tree: &mut Tree| {
        ui.inventory_host.push_click(SALVAGE_KIT);
        ui.storage_clicks(tree);
        let p = ui.inventory_host.salvage_prompt().expect("the prompt");
        let rows = p.rows();
        assert_eq!(
            rows.iter().map(|r| r.0).collect::<Vec<_>>(),
            [LOOT],
            "the items"
        );
        let (select_all, ok, cancel) = p.buttons();
        (
            rows[0],
            select_all.expect("select all"),
            ok.expect("ok"),
            cancel,
            p.window,
        )
    };
    let send = |ui: &mut WorldUi, tree: &mut Tree, n| {
        let _ = ui.inventory_host.on_notify(tree, None, n);
    };
    // Cancel.
    let (_, _, _, cancel, _) = open(&mut ui, &mut tree);
    send(&mut ui, &mut tree, Notify::Activated(cancel));
    assert!(ui.inventory_host.salvage_prompt().is_none(), "closed");
    assert!(!ui.inventory_host.salvaging(), "cancel");
    // Escape unticks, then cancels; "Select All" ticks again; "Wiki".
    let ((_, check, wiki), select_all, ok, _, window) = open(&mut ui, &mut tree);
    send(&mut ui, &mut tree, Notify::CloseClicked(window));
    assert!(ui.inventory_host.salvage_prompt().is_some(), "kept");
    assert!(!tree.visible(ok), "nothing ticked: no OK");
    let ticked =
        |ui: &WorldUi, tree: &mut Tree| ui.inventory_host.salvage_prompt().map(|p| p.ticked(tree));
    assert_eq!(ticked(&ui, &mut tree), Some(vec![]), "unticked");
    if let Some(c) = tree.control_mut::<eden_ui::game::widgets::check_box::CheckBox>(select_all) {
        c.set_checked(true);
    }
    send(&mut ui, &mut tree, Notify::CheckedOn(select_all));
    assert_eq!(ticked(&ui, &mut tree), Some(vec![LOOT]), "select all");
    assert!(tree.visible(ok), "OK again");
    send(&mut ui, &mut tree, Notify::Activated(wiki));
    assert!(ui.inventory_host.take_wiki().is_some(), "wiki");
    if let Some(c) = tree.control_mut::<eden_ui::game::widgets::check_box::CheckBox>(check) {
        c.set_checked(false);
    }
    send(&mut ui, &mut tree, Notify::CheckedOff(check));
    send(&mut ui, &mut tree, Notify::CloseClicked(window));
    assert!(
        ui.inventory_host.salvage_prompt().is_none(),
        "escape cancels"
    );
    // OK, then the running prompt's Cancel.
    let (_, _, ok, _, _) = open(&mut ui, &mut tree);
    send(&mut ui, &mut tree, Notify::Activated(ok));
    assert!(ui.inventory_host.salvaging(), "ok");
    let running = ui.inventory_host.salvage_prompt().expect("running");
    assert!(running.running());
    let (_, _, cancel) = running.buttons();
    let _ = ui.inventory_host.take_commands();
    send(&mut ui, &mut tree, Notify::Activated(cancel));
    assert!(!ui.inventory_host.salvaging(), "stopped");
    assert!(ui.inventory_host.salvage_prompt().is_none(), "closed");
    assert!(
        ui.inventory_host
            .take_commands()
            .contains(&ItemOrder::SalvageCancel),
        "the session closed"
    );
}

/// With a trade open in an outpost, a double click offers the item (on
/// by default) instead of using it; without a trade it is the client's.
/// Catches the double click taken without a trade, or not offered.
#[test]
fn a_double_click_offers_to_an_open_trade() {
    let mut tree = tree();
    let mut ui = world(&mut tree);
    ui.storage_clicks(&mut tree);
    assert!(!ui.inventory_host.double_click(KIT), "no trade: the use's");
    ui.inventory_host.pump(
        &mut tree,
        None,
        vec![ItemMessage::Trade(TradeMessage::Request { player: 9 })],
    );
    let _ = ui.inventory_host.take_commands();
    ui.storage_clicks(&mut tree);
    assert!(ui.inventory_host.double_click(KIT));
    ui.storage_clicks(&mut tree);
    assert_eq!(
        ui.inventory_host.take_commands(),
        vec![ItemOrder::Trade(TradeOrder::OfferItem {
            item: KIT,
            quantity: 1
        })]
    );
}

/// `trade_whole_stacks`: the stack goes whole to the trade
/// without the quantity prompt; with Shift held it asks (nothing sent).
/// Fails when the Shift test is dropped from `offers_whole_stack`.
#[test]
fn whole_stacks_skip_the_offers_prompt_unless_shift() {
    let mut tree = tree();
    let mut ui = world(&mut tree);
    on(&mut ui, EdenPref::InventoryWholeStacks);
    let features = ui.options.prefs().inventory();
    ui.inventory_host.set_features(&mut tree, None, features);
    ui.inventory_host.pump(
        &mut tree,
        None,
        vec![ItemMessage::Trade(TradeMessage::Request { player: 9 })],
    );
    let _ = ui.inventory_host.take_commands();
    ui.held_mods.key(SHIFT, true);
    ui.storage_clicks(&mut tree);
    assert!(ui.inventory_host.double_click(STACK));
    ui.storage_clicks(&mut tree);
    assert!(ui.inventory_host.take_commands().is_empty(), "Shift asks");
    ui.held_mods.key(SHIFT, false);
    ui.storage_clicks(&mut tree);
    assert!(ui.inventory_host.double_click(STACK));
    ui.storage_clicks(&mut tree);
    assert_eq!(
        ui.inventory_host.take_commands(),
        vec![ItemOrder::Trade(TradeOrder::OfferItem {
            item: STACK,
            quantity: 10
        })]
    );
}

/// `CanOfferToTrade`: an item with the interaction word's
/// `0x100` is not offered (its double click still kept from the use),
/// and nor is one already offered. Catches the `IsTradable` check dropped from
/// the click.
#[test]
fn an_untradable_or_offered_item_is_not_offered() {
    const BOUND: u32 = 302;
    let mut tree = tree();
    let mut ui = world(&mut tree);
    ui.inventory_host.pump(
        &mut tree,
        None,
        vec![
            ItemMessage::DetailLow(low(BOUND, eden_client::qol::storage_move::NOT_TRADABLE)),
            ItemMessage::Place {
                moved: false,
                inventory: INV,
                item: BOUND,
                bag_id: BACKPACK_BAG,
                slot: 2,
            },
            ItemMessage::Trade(TradeMessage::Request { player: 9 }),
        ],
    );
    let _ = ui.inventory_host.take_commands();
    ui.storage_clicks(&mut tree);
    assert!(
        ui.inventory_host.double_click(BOUND),
        "the use is kept back"
    );
    ui.storage_clicks(&mut tree);
    assert_eq!(
        ui.inventory_host.take_commands(),
        Vec::new(),
        "not tradable"
    );
    assert!(ui.inventory_host.double_click(KIT));
    ui.storage_clicks(&mut tree);
    assert_eq!(ui.inventory_host.take_commands().len(), 1, "offered");
    ui.inventory_host.pump(
        &mut tree,
        None,
        vec![ItemMessage::Trade(TradeMessage::Ack { code: 0 })],
    );
    let _ = ui.inventory_host.take_commands();
    assert!(ui.inventory_host.double_click(KIT));
    ui.storage_clicks(&mut tree);
    assert_eq!(
        ui.inventory_host.take_commands(),
        Vec::new(),
        "already offered"
    );
}

/// A clicked backpack item moves to
/// the first empty storage slot with the client's `CtoS 114`, only with
/// the switch on (off by default), the Alert (Ctrl) hold, in an outpost.
#[test]
fn a_ctrl_click_moves_a_backpack_item_to_storage_in_an_outpost() {
    use eden_client::qol::drops::item_type;
    const SWORD: u32 = 300;
    let mut tree = tree();
    let mut ui = WorldUi::default();
    let add_bag = |bag_type, index, bag_id| ItemMessage::AddBag {
        inventory: INV,
        bag_type,
        index,
        bag_id,
        slots: 4,
        item: 0,
    };
    ui.inventory_host.pump(
        &mut tree,
        None,
        vec![
            ItemMessage::Create {
                inventory: INV,
                kind: PLAYER_INVENTORY_KIND,
            },
            add_bag(bag_type::INVENTORY, 0, 1),
            add_bag(bag_type::STORAGE, 7, STORAGE_BAG),
            ItemMessage::DetailLow(ItemDetailLow {
                item: SWORD,
                file_id: 5,
                item_type: item_type::SWORD,
                material: 0,
                field_22: 0,
                formula: 0,
                salvageable: 0,
                flags: 0,
                value: 10,
            }),
            ItemMessage::Place {
                moved: false,
                inventory: INV,
                item: SWORD,
                bag_id: 1,
                slot: 0,
            },
        ],
    );
    let _ = ui.inventory_host.take_commands();
    ui.name_context.map = Some(MissionMap::Outpost);
    ui.alert_keys.insert(1);
    ui.qol_move_items(&[SWORD]);
    assert!(
        ui.inventory_host.take_commands().is_empty(),
        "off by default"
    );
    on(&mut ui, EdenPref::StorageCtrlClick);
    ui.qol_move_items(&[SWORD]);
    assert_eq!(
        ui.inventory_host.take_commands(),
        vec![ItemOrder::Move {
            item: SWORD,
            bag: BagId(STORAGE_BAG),
            slot: 0
        }]
    );
    ui.alert_keys.clear();
    ui.qol_move_items(&[SWORD]);
    assert!(ui.inventory_host.take_commands().is_empty(), "no Ctrl");
    ui.alert_keys.insert(1);
    ui.name_context.map = Some(MissionMap::Explorable);
    ui.qol_move_items(&[SWORD]);
    assert!(ui.inventory_host.take_commands().is_empty(), "explorable");
}
