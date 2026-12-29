//! The host's rules behind the window — the dye a Create sends, Equip
//! Immediately, the portraits and the captions — over a synthetic catalogue
//! (one staff, one staff head).
#![allow(clippy::arithmetic_side_effects, reason = "fixture table offsets")]

use std::sync::Arc;

use eden_client::game_order::GameOrder;
use eden_client::inventory::ItemOrder;
use eden_client::pvp_catalogue::{
    ANY_PROFESSION, ITEM_COUNT, ITEM_STRIDE, PvpCatalogue, UNLOCK_COUNT, UNLOCK_FAMILIES,
    UNLOCK_STRIDE,
};
use eden_ui::game::pvp_item::{DYES, PvpNotify};
use eden_ui::game::{FaceHeights, ScaleInputs, Tree, UiScale, UiScaleLevel};

use super::{EQUIP_NOW, LEAVE_UNEQUIPPED, NO_SLOT, PvpHost};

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

/// Item 1 a staff (`0x1a`, tab 0), unlock 1 a staff head (`0x25`, the
/// first upgrade list), both any profession, chapter 0.
fn catalogue() -> Arc<PvpCatalogue> {
    let mut items = vec![0u8; ITEM_COUNT * ITEM_STRIDE];
    let mut unlocks = vec![0u8; UNLOCK_COUNT * UNLOCK_STRIDE];
    let put = |t: &mut Vec<u8>, at: usize, v: u32| t[at..at + 4].copy_from_slice(&v.to_le_bytes());
    put(&mut items, ITEM_STRIDE, 100);
    put(&mut items, ITEM_STRIDE + 8, 0x1a);
    put(&mut items, ITEM_STRIDE + 0x10, ANY_PROFESSION);
    put(&mut unlocks, UNLOCK_STRIDE, 200);
    put(&mut unlocks, UNLOCK_STRIDE + 8, 0x25);
    put(&mut unlocks, UNLOCK_STRIDE + 0x10, UNLOCK_FAMILIES[0]);
    put(&mut unlocks, UNLOCK_STRIDE + 0x18, ANY_PROFESSION);
    Arc::new(PvpCatalogue::from_bytes(&items, &unlocks).expect("the synthetic tables"))
}

/// Open on the controlled agent 10 (inventory 5) with hero 11 (6), the
/// spec ready.
fn host(tree: &mut Tree) -> PvpHost {
    let mut h = PvpHost {
        catalogue: Some(catalogue()),
        chapter_mask: 0xff,
        profession: 6,
        ..PvpHost::default()
    };
    h.set_posse(tree, vec![(10, Some(5)), (11, Some(6))]);
    h.toggle(tree, Some(5));
    h.ready = true;
    h.take_orders();
    h
}

fn apply(h: &mut PvpHost, tree: &mut Tree, n: PvpNotify) {
    let _ = h.apply(tree, n, &[None; 9]);
}

/// The create sent: `(inventory, item, unlocks, count, color, slot, flag)`.
fn created(h: &mut PvpHost) -> Option<(u16, u16, u16, u8, u8, u8, u8)> {
    h.take_orders().into_iter().find_map(|o| match o {
        ItemOrder::Game(GameOrder::PvpItemCreate {
            inventory,
            item,
            count,
            unlocks,
            color,
            slot,
            flag,
        }) => Some((inventory, item, unlocks[0], count, color, slot, flag)),
        _ => None,
    })
}

/// Create sends the strip's colour; a pick reaches its tab and every later one,
/// not an earlier one.
///
/// Fails if colour 0 is sent.
#[test]
fn create_sends_the_picked_dye() {
    let mut tree = tree();
    let mut h = host(&mut tree);
    apply(&mut h, &mut tree, PvpNotify::Base(1));
    apply(&mut h, &mut tree, PvpNotify::Unlock { list: 0, row: 1 });
    apply(&mut h, &mut tree, PvpNotify::Dye(3));
    apply(&mut h, &mut tree, PvpNotify::Create);
    assert_eq!(created(&mut h), Some((5, 1, 1, 1, DYES[3], 0, EQUIP_NOW)));
    apply(&mut h, &mut tree, PvpNotify::Tab(2));
    apply(&mut h, &mut tree, PvpNotify::Dye(5));
    assert_eq!(h.dyes, [3, 3, 5, 5, 5, 5, 5, 5]);
    assert_eq!(h.view().dye, 5);
}

/// A hero's lists hold its own profession's items, as the controlled
/// agent's hold its own. **Fails if** the heroes' professions never arrive.
#[test]
fn a_heros_lists_are_of_its_profession() {
    let mut tree = tree();
    let mut h = host(&mut tree);
    let mut items = vec![0u8; ITEM_COUNT * ITEM_STRIDE];
    // Item 1 an Elementalist's staff (6), item 2 a Monk's (3).
    for (i, profession) in [(1, 6_u32), (2, 3)] {
        for (at, v) in [(0, 100_u32), (8, 0x1a), (0x10, profession)] {
            let at = i * ITEM_STRIDE + at;
            items[at..at + 4].copy_from_slice(&v.to_le_bytes());
        }
    }
    let unlocks = vec![0u8; UNLOCK_COUNT * UNLOCK_STRIDE];
    h.catalogue = Some(Arc::new(
        PvpCatalogue::from_bytes(&items, &unlocks).expect("the synthetic tables"),
    ));
    h.set_professions(&mut tree, 6, |a| (a == 11).then_some(3));
    assert_eq!(h.lists().0, [0, 1], "the controlled agent's");
    h.select_agent(Some(11));
    assert_eq!(h.lists().0, [0, 2], "the hero's");
}

/// The equip-now check off: the item is made unequipped (slot 9, flag
/// `0xff`); on, into the tab's slot.
///
/// Fails if the check is ignored.
#[test]
fn equip_immediately_off_leaves_it_unequipped() {
    let mut tree = tree();
    let mut h = host(&mut tree);
    apply(&mut h, &mut tree, PvpNotify::Base(1));
    apply(&mut h, &mut tree, PvpNotify::Equip(false));
    apply(&mut h, &mut tree, PvpNotify::Create);
    let c = created(&mut h).expect("sent");
    assert_eq!((c.5, c.6), (NO_SLOT, LEAVE_UNEQUIPPED));
    h.ready = true;
    apply(&mut h, &mut tree, PvpNotify::Equip(true));
    apply(&mut h, &mut tree, PvpNotify::Create);
    let c = created(&mut h).expect("sent");
    assert_eq!((c.5, c.6), (0, EQUIP_NOW));
}

/// A create turns Create off; the server answers with
/// `349`, never a new `348`, and the next pick turns it back on
/// (the spec stays ready across a create order), so a second craft sends.
///
/// Fails if a create clears the spec's readiness.
#[test]
fn crafts_twice() {
    let mut tree = tree();
    let mut h = host(&mut tree);
    apply(&mut h, &mut tree, PvpNotify::Base(1));
    assert!(h.view().create_enabled);
    apply(&mut h, &mut tree, PvpNotify::Create);
    assert!(created(&mut h).is_some(), "the first craft");
    assert!(!h.view().create_enabled, "off after the send");
    apply(&mut h, &mut tree, PvpNotify::Dye(2));
    assert!(
        !h.view().create_enabled,
        "the dye does not run the create-button enable"
    );
    apply(&mut h, &mut tree, PvpNotify::Unlock { list: 0, row: 1 });
    assert!(h.view().create_enabled, "a pick turns it back on");
    apply(&mut h, &mut tree, PvpNotify::Create);
    assert_eq!(
        created(&mut h).map(|c| (c.1, c.2)),
        Some((1, 1)),
        "the second craft"
    );
}

/// A portrait picks whose equipment is made: its inventory's spec is
/// asked, the check gives way to the note, Create goes to its inventory.
///
/// Fails if `select_agent` keeps the old inventory.
#[test]
fn a_portrait_picks_whose_equipment_is_made() {
    let mut tree = tree();
    let mut h = host(&mut tree);
    assert!(h.view().equip_shown);
    assert_eq!(h.view().posse.agents, [10, 11]);
    apply(&mut h, &mut tree, PvpNotify::Agent(11));
    let asked = h.take_orders().into_iter().any(|o| {
        matches!(
            o,
            ItemOrder::Game(GameOrder::PvpEquipSpecRequest { inventory: 6 })
        )
    });
    assert!(asked, "the hero's spec is asked");
    let v = h.view();
    assert_eq!(v.posse.selected, Some(11));
    assert!(!v.equip_shown, "the note for a hero");
    h.ready = true;
    apply(&mut h, &mut tree, PvpNotify::Base(1));
    apply(&mut h, &mut tree, PvpNotify::Create);
    assert_eq!(created(&mut h).map(|c| c.0), Some(6));
}

/// A staff picked: the upgrade lists take its captions (Staff Heads, Staff
/// Wrappings, Inscriptions); a list with no entry hides.
///
/// Fails if the headers come from `TYPE_UNSET`.
#[test]
fn a_staff_gives_its_captions() {
    let mut tree = tree();
    let mut h = host(&mut tree);
    assert_eq!(h.header_ids(), [None, None, Some(0x9be2)]);
    apply(&mut h, &mut tree, PvpNotify::Base(1));
    assert_eq!(h.header_ids(), [Some(0x21b3), Some(0x21bf), Some(0x9be2)]);
    let v = h.view();
    assert!(v.unlocks[0].shown);
    assert!(!v.unlocks[1].shown && !v.unlocks[2].shown);
}

/// `348` (the equipment spec) selects the agent's equipped piece and its upgrade on
/// the tab of its slot; a tab switch shows that tab's own pick, and another tab
/// without a piece starts on "(none)".
///
/// Fails if `pump` keeps the picks.
#[test]
fn the_spec_selects_each_tabs_piece() {
    use eden_link::game::{ItemMessage, PvpSpecEntry};
    let mut tree = tree();
    let mut h = host(&mut tree);
    assert_eq!(h.view().base.selected, Some(0), "(none) before the spec");
    let spec = ItemMessage::PvpEquipSpec {
        inventory: 5,
        entries: vec![PvpSpecEntry {
            a: 0,
            b: 1,
            c: 1,
            words: [1, 0, 0, 0],
        }],
    };
    h.pump(&mut tree, &[spec]);
    let v = h.view();
    assert_eq!(v.base.selected, Some(1), "the staff");
    assert_eq!(v.unlocks[0].selected, Some(1), "its head");
    apply(&mut h, &mut tree, PvpNotify::Tab(2));
    assert_eq!(h.view().base.selected, Some(0), "no piece on tab 2");
    apply(&mut h, &mut tree, PvpNotify::Tab(0));
    assert_eq!(h.view().base.selected, Some(1), "back on tab 0, the staff");
}

/// The hovered row's tip is its item's (the Items list's staff; an upgrade row
/// its unlock), keyed as the composed names are; "(none)" has none.
///
/// Fails if `tip_row` always reads the Items list.
#[test]
fn a_hovered_row_tips_its_item() {
    use eden_ui::game::GameInput;
    let mut tree = tree();
    let mut h = host(&mut tree);
    apply(&mut h, &mut tree, PvpNotify::Base(1));
    let w = h.window.as_ref().expect("open");
    let hover = |tree: &mut Tree, list: usize, row: usize| {
        let frame = w.row_frame(list, row).expect("a row");
        let r = tree.abs_rect(frame).expect("rect");
        tree.input(GameInput::PointerMoved([r.x + r.w / 2.0, r.y + r.h / 2.0]));
    };
    hover(&mut tree, 0, 1);
    assert_eq!(
        h.tip_row(&tree).map(|(k, _)| k),
        Some((false, 1)),
        "the staff"
    );
    hover(&mut tree, 1, 1);
    assert_eq!(
        h.tip_row(&tree).map(|(k, _)| k),
        Some((true, 1)),
        "the head"
    );
    hover(&mut tree, 0, 0);
    assert_eq!(h.tip_row(&tree), None, "(none)");
}

/// The page set from the equipment opens on the held weapon's tab: a staff
/// (`0x1a`) tab 0, a type `0x1b` only in the off hand tab 1, a focus (`0xc`) tab
/// 2, nothing tab 3.
///
/// Fails if the window always opens on tab 0.
#[test]
fn the_window_opens_on_the_held_weapons_tab() {
    assert_eq!(super::page_from_equipment([Some(0x1a), None]), 0);
    assert_eq!(super::page_from_equipment([None, Some(0x1b)]), 1);
    assert_eq!(super::page_from_equipment([None, Some(0xc)]), 2);
    assert_eq!(super::page_from_equipment([None, None]), 3);
    let mut tree = tree();
    let mut h = host(&mut tree);
    h.set_page_from_equipment(&mut tree, [None, Some(0xc)]);
    assert_eq!(h.view().tab, 2);
}

/// The Items list's first row is the slot's equipped item; with the spec's
/// staff in slot 0, a `PvP` equipped item (flags `0x10000010`) keeps the first
/// row selected (the spec's head still picked), another item lets the spec's
/// staff be selected.
///
/// Fails if the equipped item's flags are ignored.
#[test]
fn a_pvp_equipped_item_keeps_the_first_row() {
    use eden_client::ui_strings::{StringKey, WireHandle};
    use eden_link::game::{ItemMessage, PvpSpecEntry};
    let spec = || ItemMessage::PvpEquipSpec {
        inventory: 5,
        entries: vec![PvpSpecEntry {
            a: 0,
            b: 1,
            c: 1,
            words: [1, 0, 0, 0],
        }],
    };
    for (flags, base_row) in [(0x1000_0010, 0), (0, 1)] {
        let mut tree = tree();
        let mut h = host(&mut tree);
        h.equipped.insert(
            0,
            super::EquippedRow {
                item: 77,
                flags,
                item_type: 0x1a,
                icon: (9, eden_client::ui_art::ItemDye::default()),
                name: WireHandle(3),
                desc: None,
            },
        );
        h.pump(&mut tree, &[spec()]);
        let v = h.view();
        assert_eq!(v.base.selected, Some(base_row), "flags {flags:#x}");
        assert_eq!(
            v.base.rows[0].name,
            StringKey::Wire(WireHandle(3)),
            "the equipped row"
        );
        assert_eq!(v.unlocks[0].selected, Some(1), "the spec's head either way");
    }
}

/// The Items list's row 0 tips the slot's equipped item (its
/// composed name and description); without one, "(none)" has no tip.
#[test]
fn the_equipped_row_tips_the_equipped_item() {
    use eden_client::ui_strings::WireHandle;
    use eden_ui::game::GameInput;
    let mut tree = tree();
    let mut h = host(&mut tree);
    h.equipped.insert(
        0,
        super::EquippedRow {
            item: 77,
            flags: 0,
            item_type: 0x1a,
            icon: (9, eden_client::ui_art::ItemDye::default()),
            name: WireHandle(3),
            desc: Some(WireHandle(4)),
        },
    );
    let w = h.window.as_ref().expect("open");
    let frame = w.row_frame(0, 0).expect("row 0");
    let r = tree.abs_rect(frame).expect("rect");
    tree.input(GameInput::PointerMoved([r.x + r.w / 2.0, r.y + r.h / 2.0]));
    assert_eq!(h.tip_row(&tree).map(|(k, _)| k), Some((false, 0)));
    assert_eq!(
        h.tip_texts((false, 0)),
        Some((WireHandle(3), Some(WireHandle(4))))
    );
    h.equipped.clear();
    assert_eq!(h.tip_row(&tree), None, "(none)");
}

/// An equipped item whose name does not compose stays in the key the
/// window compares, so the same items again change nothing: the tabs' picks
/// survive. **Fails if** the key leaves that item out and every frame
/// re-runs the selection.
#[test]
fn an_unnamed_equipped_item_does_not_reset_the_picks_each_frame() {
    let mut t = tree();
    let mut h = host(&mut t);
    let mut service = eden_client::ui_strings::StringService::unavailable();
    // No high detail: no coded name.
    let item = eden_client::inventory::Item {
        data: eden_client::inventory::ItemData::default(),
        quantity: 1,
        formula: 0,
        salvageable: 0,
        high: None,
        at: None,
        profession: eden_client::inventory::NO_PROFESSION,
        customized: false,
    };
    let items = [(0, 77, &item)];
    h.set_equipped(&mut t, &mut service, &items);
    let picked = super::TabPick {
        base: 1,
        ..super::TabPick::default()
    };
    h.set_pick(0, picked);
    h.set_equipped(&mut t, &mut service, &items);
    assert_eq!(h.picks[0], picked, "the same items again leave the picks");
    let mut dyed = item.clone();
    dyed.data.color = 5;
    h.set_equipped(&mut t, &mut service, &[(0, 77, &dyed)]);
    assert_ne!(h.picks[0], picked, "the item changed under its id");
}

/// **A bow equipped shows under Two-Handed, not under One-Handed**: the two
/// weapon tabs share equip slot 0, and the slot's item is the first row (and
/// the pick, a `PvP` item) only on the tab its type belongs to. One-Handed
/// keeps "(none)" there. Fails while the first row is the slot's item on both
/// tabs.
#[test]
fn an_equipped_bow_is_two_handeds_row_and_not_one_handeds() {
    use eden_client::ui_strings::{StringKey, WireHandle};
    let mut t = tree();
    let mut h = host(&mut t);
    // A `PvP` bow (type 5, a Two-Handed type) in slot 0.
    h.equipped.insert(
        0,
        super::EquippedRow {
            item: 77,
            flags: 0x1000_0010,
            item_type: 5,
            icon: (1, eden_client::ui_art::ItemDye::default()),
            name: WireHandle(1),
            desc: None,
        },
    );
    h.init_selection();
    let bow = StringKey::Wire(WireHandle(1));
    h.tab = 0;
    let two = h.view();
    assert_eq!(two.base.rows[0].name, bow, "Two-Handed: the bow");
    assert_eq!(two.base.selected, Some(0), "picked there");
    h.tab = 1;
    let one = h.view();
    assert!(
        one.base.rows.iter().all(|r| r.name != bow),
        "no bow row under One-Handed"
    );
    assert_eq!(one.base.rows[0].index, 0, "its first row is (none)");
    assert_eq!(h.tip_texts((false, 0)), None, "no bow tip either");
}

/// On the mobile interface every pick, tab, dye, check and the close box sends
/// nothing, a portrait's press nothing but its one spec request (the query the
/// desktop window sends too, `a_portrait_picks_whose_equipment_is_made`): only
/// Create's press sends the create.
///
/// Fails if a pick sends the create.
#[test]
fn the_mobile_window_sends_nothing_but_create() {
    let mut tree = tree();
    tree.set_mobile_places(&[]);
    let mut h = host(&mut tree);
    h.relayout(&mut tree);
    let asks = [
        PvpNotify::Agent(11),
        PvpNotify::Agent(10),
        PvpNotify::Tab(2),
        PvpNotify::Tab(0),
        PvpNotify::Base(1),
        PvpNotify::Unlock { list: 0, row: 1 },
        PvpNotify::Dye(4),
        PvpNotify::Equip(false),
        PvpNotify::Equip(true),
    ];
    for asked in asks {
        apply(&mut h, &mut tree, asked);
        h.relayout(&mut tree);
        let mut sent = h.take_orders();
        // Only a portrait press may ask for its spec, once.
        if matches!(asked, PvpNotify::Agent(_)) && sent.len() == 1 {
            sent.retain(|o| !matches!(o, ItemOrder::Game(GameOrder::PvpEquipSpecRequest { .. })));
        }
        assert!(sent.is_empty(), "{asked:?}: {sent:?}");
    }
    apply(&mut h, &mut tree, PvpNotify::Create);
    assert!(created(&mut h).is_some(), "Create's press sends");
    apply(&mut h, &mut tree, PvpNotify::Close);
    assert!(h.take_orders().is_empty(), "the close box");
    assert!(!h.is_open());
}
