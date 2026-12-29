//! The hotkeys in the world: keys fire, block, the capture, and nothing
//! sends on its own while the automatic switch is off.

#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    reason = "test fixtures"
)]

use eden_client::agent_text::filter::MissionMap;
use eden_client::options::{EdenPref, PrefId};
use eden_client::qol::hotkeys::{Hotkey, Kind};
use eden_ui::game::{KeyEvent, Modifiers, Tree, UiKey};

use super::super::super::{NameContext, WorldRequest, WorldUi};
use super::{Flag, HotkeysAction, HotkeysHost};
use crate::world_ui::test_support::stepped_1280x800 as tree;

/// Three Eden key codes.
const KEY_F: u8 = 0x46;
const KEY_G: u8 = 0x47;
const KEY_H: u8 = 0x48;

fn world(tree: &mut Tree) -> WorldUi {
    let mut ui = WorldUi::default();
    ui.pump_party(eden_feeds::party_feed::mock_party(7), None, tree);
    ui.set_name_context(NameContext {
        map: Some(MissionMap::Explorable),
        ..NameContext::default()
    });
    ui
}

fn key(code: u8, pressed: bool) -> KeyEvent {
    KeyEvent {
        key: UiKey::Other(u32::from(code)),
        pressed,
        repeat: false,
        mods: Modifiers::default(),
    }
}

fn chat(code: u8, message: &str) -> Hotkey {
    let mut hk = Hotkey::new(Kind::SendChat {
        channel: '#',
        message: message.to_owned(),
    });
    hk.set_combo([code]);
    hk
}

fn chats(ui: &mut WorldUi) -> usize {
    ui.take_requests()
        .iter()
        .filter(|r| matches!(r, WorldRequest::Chat { .. }))
        .count()
}

/// A key press fires its hotkey's chat line once (`CtoS 100` as the
/// player's line), blocks the key only with `block_gw`, and fires nothing
/// while a text field has the focus. Catches no send, a block without its
/// switch, or a send while typing.
#[test]
fn a_key_press_sends_its_line_and_blocks_only_with_its_switch() {
    let mut tree = tree();
    let mut ui = world(&mut tree);
    let mut blocking = chat(KEY_G, "g");
    blocking.block_key = true;
    ui.qol_hotkeys_set(vec![chat(KEY_F, "hello"), blocking]);
    assert!(!ui.qol_hotkey_key(&mut tree, &key(KEY_F, true), Some(KEY_F)));
    assert_eq!(chats(&mut ui), 1);
    let _ = ui.qol_hotkey_key(&mut tree, &key(KEY_F, false), Some(KEY_F));
    assert!(
        ui.qol_hotkey_key(&mut tree, &key(KEY_G, true), Some(KEY_G)),
        "blocked"
    );
    assert_eq!(chats(&mut ui), 1);
    let _ = ui.qol_hotkey_key(&mut tree, &key(KEY_G, false), Some(KEY_G));
    // While loading nothing fires (`CanUse`).
    ui.set_name_context(NameContext {
        map: Some(MissionMap::Loading),
        ..NameContext::default()
    });
    let _ = ui.qol_hotkey_key(&mut tree, &key(KEY_F, true), Some(KEY_F));
    assert_eq!(chats(&mut ui), 0, "loading");
}

/// The automatic-send rule: a hotkey whose map trigger is on sends
/// nothing on entering a map while `HotkeyAutoTriggers` is off (its
/// default), and sends once per map entered with it on. Catches an automatic
/// send while the switch is off.
#[test]
fn nothing_is_sent_on_its_own_while_the_switch_is_off() {
    let mut tree = tree();
    let mut ui = world(&mut tree);
    let mut auto = chat(KEY_F, "entered");
    auto.on_explorable = true;
    ui.qol_hotkeys_set(vec![auto]);
    ui.qol_hotkeys_frame(&mut tree);
    ui.qol_hotkeys_frame(&mut tree);
    assert_eq!(chats(&mut ui), 0, "off by default");
    ui.set_option_pref(PrefId::Eden(EdenPref::HotkeyAutoTriggers), 1);
    ui.set_name_context(NameContext {
        map: Some(MissionMap::Loading),
        ..NameContext::default()
    });
    ui.qol_hotkeys_frame(&mut tree);
    ui.set_name_context(NameContext {
        map: Some(MissionMap::Explorable),
        ..NameContext::default()
    });
    ui.qol_hotkeys_frame(&mut tree);
    ui.qol_hotkeys_frame(&mut tree);
    assert_eq!(chats(&mut ui), 1, "once per map entered");
}

/// A map whose kind arrives before the controlled agent still fires its
/// automatic hotkey once the agent is there. Fails if the place is taken
/// as entered while hotkeys cannot run: the one map change is spent.
#[test]
fn a_map_entered_before_the_agent_arrives_still_fires() {
    let mut tree = tree();
    let mut ui = WorldUi::default();
    ui.set_name_context(NameContext {
        map: Some(MissionMap::Explorable),
        ..NameContext::default()
    });
    ui.set_option_pref(PrefId::Eden(EdenPref::HotkeyAutoTriggers), 1);
    let mut auto = chat(KEY_F, "entered");
    auto.on_explorable = true;
    ui.qol_hotkeys_set(vec![auto]);
    ui.qol_hotkeys_frame(&mut tree);
    assert_eq!(chats(&mut ui), 0, "no agent yet");
    ui.pump_party(eden_feeds::party_feed::mock_party(7), None, &mut tree);
    ui.qol_hotkeys_frame(&mut tree);
    ui.qol_hotkeys_frame(&mut tree);
    assert_eq!(chats(&mut ui), 1, "once, with the agent");
}

/// The window: Add makes and selects a hotkey; the capture takes the keys
/// pressed (they reach nothing else) and Save sets them as its combo,
/// which then fires. Catches the capture's keys leaking or not saved.
#[test]
fn the_window_adds_a_hotkey_and_captures_its_keys() {
    let mut tree = tree();
    let mut ui = world(&mut tree);
    ui.qol_hotkeys_set(Vec::new());
    ui.set_option_pref(PrefId::Eden(EdenPref::HotkeysWindow), 1);
    let host = &mut ui.hud.qol.hotkeys;
    // "Toggle..." (Clicker), then the combo's Tick.
    host.actions
        .push(HotkeysAction::Add(super::AddKind::Toggle));
    host.actions.push(HotkeysAction::ToggleTarget(2));
    host.actions.push(HotkeysAction::Capture);
    ui.qol_hotkeys_frame(&mut tree);
    assert!(ui.hud.qol.hotkeys.window.is_some(), "the window opened");
    assert!(
        ui.qol_hotkey_key(&mut tree, &key(KEY_G, true), Some(KEY_G)),
        "captured"
    );
    let _ = ui.qol_hotkey_key(&mut tree, &key(KEY_G, false), Some(KEY_G));
    ui.hud.qol.hotkeys.actions.push(HotkeysAction::Capture);
    ui.qol_hotkeys_frame(&mut tree);
    assert_eq!(ui.hud.qol.hotkeys.list[0].combo, [KEY_G]);
    let _ = ui.take_requests();
    let _ = ui.qol_hotkey_key(&mut tree, &key(KEY_G, true), Some(KEY_G));
    // `/tick` is the chat command's: a party signal, not a chat line.
    let requests = ui.take_requests();
    assert!(
        requests.iter().any(|r| matches!(r, WorldRequest::Party(_))),
        "{requests:?}"
    );
    ui.hud.qol.hotkeys.actions.push(HotkeysAction::Closed);
    ui.qol_hotkeys_frame(&mut tree);
    assert!(ui.hud.qol.hotkeys.window.is_none(), "closed");
    assert_eq!(
        ui.options
            .prefs()
            .get(PrefId::Eden(EdenPref::HotkeysWindow)),
        0
    );
}

/// The automatic `Toggle` targets, behind their own switches
/// (off): pressing a Clicker or a `CoinDrop` hotkey clicks nothing and drops
/// no gold over any number of frames; with `CoinDrop`'s switch on the same
/// press drops 1 gold (`CtoS 47`). Fails without the switch in
/// `Toggles::toggle`.
#[test]
fn the_automatic_toggles_fire_nothing_while_their_switches_are_off() {
    use eden_client::inventory::ItemOrder;
    use eden_client::qol::toggle_hotkey::Target;
    let drops = |ui: &mut WorldUi| {
        ui.take_requests()
            .iter()
            .filter(|r| matches!(r, WorldRequest::Item(ItemOrder::DropGold { amount: 1 })))
            .count()
    };
    let mut tree = tree();
    let mut ui = world(&mut tree);
    let mut clicker = Hotkey::new(Kind::Toggle(Target::Clicker));
    clicker.set_combo([KEY_F]);
    let mut coins = Hotkey::new(Kind::Toggle(Target::CoinDrop));
    coins.set_combo([KEY_G]);
    ui.qol_hotkeys_set(vec![clicker, coins]);
    for code in [KEY_F, KEY_G] {
        let _ = ui.qol_hotkey_key(&mut tree, &key(code, true), Some(code));
        let _ = ui.qol_hotkey_key(&mut tree, &key(code, false), Some(code));
    }
    for _ in 0..5 {
        ui.qol_hotkeys_frame(&mut tree);
    }
    assert_eq!(ui.take_clicker_clicks(), 0);
    assert_eq!(drops(&mut ui), 0);
    ui.set_option_pref(PrefId::Eden(EdenPref::HotkeyCoinDrop), 1);
    let _ = ui.qol_hotkey_key(&mut tree, &key(KEY_G, true), Some(KEY_G));
    ui.qol_hotkeys_frame(&mut tree);
    assert_eq!(drops(&mut ui), 1);
    assert_eq!(ui.take_clicker_clicks(), 0);
}

/// Every "Create Hotkey" entry's kind makes its hotkey, as
/// GWToolbox's `new Hotkey…(nullptr, nullptr)` does; "Toggle..." is a
/// Clicker toggle whose combo picks Coin Drop or Tick. Fails when `Toggle` is
/// mapped to `ToggleTick`.
#[test]
fn each_create_entry_adds_its_kind() {
    use eden_client::qol::hotkeys::Kind;
    use eden_client::qol::toggle_hotkey::Target;
    let mut tree = tree();
    let mut ui = world(&mut tree);
    ui.qol_hotkeys_set(Vec::new());
    let host = &mut ui.hud.qol.hotkeys;
    for (kind, _) in eden_ui::game::hotkeys_window::CREATE {
        assert!(host.apply(HotkeysAction::Add(kind)), "{kind:?}");
    }
    assert_eq!(host.list.len(), eden_ui::game::hotkeys_window::CREATE.len());
    assert!(matches!(host.list[0].kind, Kind::SendChat { .. }));
    assert!(matches!(host.list[1].kind, Kind::UseItem { .. }));
    assert!(matches!(host.list[2].kind, Kind::DropUseBuff { .. }));
    assert_eq!(host.list[3].kind, Kind::Toggle(Target::Clicker));
    assert_eq!(
        host.list[4].kind,
        Kind::Action {
            action: eden_client::qol::hotkeys::ACTION_CHEST
        }
    );
    assert!(matches!(host.list[5].kind, Kind::UiKey { .. }));
    assert!(matches!(host.list[6].kind, Kind::Target { .. }));
    assert!(matches!(host.list[7].kind, Kind::Move { .. }));
    assert!(matches!(host.list[8].kind, Kind::Dialog { .. }));
    assert!(matches!(host.list[9].kind, Kind::EquipItem { .. }));
    assert!(matches!(host.list[10].kind, Kind::FlagHero { .. }));
    assert!(matches!(host.list[11].kind, Kind::CommandPet { .. }));
    // The Actions row and Use By pick their values.
    host.selected = Some(4);
    assert!(host.apply(HotkeysAction::ActionRow(3)));
    assert_eq!(
        host.list[4].kind,
        Kind::Action {
            action: eden_client::qol::hotkeys::ACTION_ENTER
        }
    );
    host.selected = Some(1);
    assert!(host.apply(HotkeysAction::UseBy(true)));
    assert!(matches!(
        host.list[1].kind,
        Kind::UseItem { by_slot: true, .. }
    ));
    host.selected = Some(3);
    assert!(host.apply(HotkeysAction::ToggleTarget(1)));
    assert_eq!(host.list[3].kind, Kind::Toggle(Target::CoinDrop));
    assert!(host.apply(HotkeysAction::ToggleTarget(2)));
    assert_eq!(host.list[3].kind, Kind::ToggleTick);
}

/// Drop/Use Buff's "Skill" combo sets the
/// preset's skill (Holy Veil 309; Other 0), and a Dialog's name edit keeps
/// the name (GWToolbox's Dialog Name). Fails without the `BuffPreset` arm.
#[test]
fn the_buff_presets_and_a_kinds_name_edit_the_hotkey() {
    let mut tree = tree();
    let mut ui = world(&mut tree);
    ui.qol_hotkeys_set(Vec::new());
    ui.set_option_pref(PrefId::Eden(EdenPref::HotkeysWindow), 1);
    let host = &mut ui.hud.qol.hotkeys;
    host.actions
        .push(HotkeysAction::Add(super::AddKind::DropUseBuff));
    host.actions.push(HotkeysAction::BuffPreset(2));
    ui.qol_hotkeys_frame(&mut tree);
    assert_eq!(
        ui.hud.qol.hotkeys.list[0].kind,
        eden_client::qol::hotkeys::Kind::DropUseBuff { skill: 309 }
    );
    ui.hud
        .qol
        .hotkeys
        .actions
        .push(HotkeysAction::BuffPreset(3));
    ui.qol_hotkeys_frame(&mut tree);
    assert_eq!(
        ui.hud.qol.hotkeys.list[0].kind,
        eden_client::qol::hotkeys::Kind::DropUseBuff { skill: 0 }
    );
    let host = &mut ui.hud.qol.hotkeys;
    host.actions
        .push(HotkeysAction::Add(super::AddKind::Dialog));
    host.actions.push(HotkeysAction::Text(
        eden_ui::game::hotkeys_window::Field::Name,
        "Take quest".to_owned(),
    ));
    ui.qol_hotkeys_frame(&mut tree);
    let dialog = ui
        .hud
        .qol
        .hotkeys
        .list
        .iter()
        .find(|h| matches!(h.kind, eden_client::qol::hotkeys::Kind::Dialog { .. }))
        .expect("the dialog hotkey");
    assert_eq!(dialog.name, "Take quest");
}

/// A Hotkey Group's key toggles its active members (`HotkeyGroup::Toggle`):
/// the active member's line goes, the inactive member's does not, the group
/// sends nothing of its own. Catches the group's key doing nothing, or an
/// inactive member firing.
#[test]
fn a_groups_key_toggles_its_active_members() {
    let mut tree = tree();
    let mut ui = world(&mut tree);
    let mut group = Hotkey::new(Kind::Group);
    group.label = "Farm".to_owned();
    group.set_combo([KEY_G]);
    let mut on = chat(KEY_F, "on");
    on.depth = 1;
    let mut off = chat(KEY_F, "off");
    off.depth = 1;
    off.active = false;
    ui.qol_hotkeys_set(vec![group, on, off]);
    let _ = ui.qol_hotkey_key(&mut tree, &key(KEY_G, true), Some(KEY_G));
    assert_eq!(chats(&mut ui), 1, "the active member only");
    let _ = ui.qol_hotkey_key(&mut tree, &key(KEY_G, false), Some(KEY_G));
}

/// `TBHotkey::Draw`'s Shift+Click: a group's Active box (the editor's or
/// the row's) sets its members alike with Shift held, the group alone
/// without; a plain hotkey's sets itself only. Catches the cascade lost or
/// applied without Shift.
#[test]
fn shift_click_on_a_groups_active_box_sets_its_members() {
    let mut tree = tree();
    let mut ui = world(&mut tree);
    let group = Hotkey::new(Kind::Group);
    let (mut a, mut b) = (chat(KEY_F, "a"), chat(KEY_G, "b"));
    (a.depth, b.depth) = (1, 1);
    ui.qol_hotkeys_set(vec![group, a, b, chat(KEY_H, "c")]);
    let host = &mut ui.hud.qol.hotkeys;
    let actives = |h: &HotkeysHost| h.list.iter().map(|k| k.active).collect::<Vec<_>>();
    // A plain click: the group alone.
    host.selected = Some(0);
    assert!(host.apply(HotkeysAction::Flag(Flag::Active, false)));
    assert_eq!(actives(host), [false, true, true, true]);
    // Shift held: the members follow, the hotkey outside does not.
    host.shift = true;
    assert!(host.apply(HotkeysAction::Flag(Flag::Active, true)));
    assert!(host.apply(HotkeysAction::ActiveRow(0, false)));
    assert_eq!(actives(host), [false, false, false, true]);
    // Shift on a plain hotkey (row 1: the closed group hides its members):
    // itself only.
    assert!(host.apply(HotkeysAction::ActiveRow(1, false)));
    assert_eq!(actives(host), [false, false, false, false]);
}

/// The window's group actions: "New Group" makes "Group 0" holding the
/// selected (open, so its row shows); the combo moves a hotkey into a group
/// and back out; folding the group hides its members' rows and moves a
/// selection inside it to the group; a group's row is its label. Catches a
/// member left at the top, or rows of a closed group shown.
#[test]
fn new_group_the_group_combo_and_folding() {
    let mut tree = tree();
    let mut ui = world(&mut tree);
    ui.qol_hotkeys_set(vec![chat(KEY_F, "a"), chat(KEY_G, "b")]);
    let host = &mut ui.hud.qol.hotkeys;
    host.selected = Some(0);
    assert!(host.apply(HotkeysAction::NewGroup));
    assert_eq!(host.list.len(), 3);
    assert!(host.list[1].is_group() && host.list[1].label == "Group 0");
    assert_eq!((host.list[2].depth, host.selected), (1, Some(2)));
    let view = host.view();
    assert_eq!(view.nest, vec![(0, None), (0, Some(true)), (1, None)]);
    let (row, editor) = view.selected.expect("the member");
    assert_eq!((row, editor.group), (2, 1));
    assert_eq!(editor.groups, vec![Some("Group 0".to_owned())]);
    // "b" (row 0) into the group, then back out.
    assert!(
        !host.apply(HotkeysAction::Select(0)),
        "a selection is not saved"
    );
    assert_eq!(host.selected, Some(0));
    assert!(host.apply(HotkeysAction::Group(1)));
    assert_eq!(
        host.list.iter().map(|h| h.depth).collect::<Vec<_>>(),
        [0, 1, 1]
    );
    assert!(host.apply(HotkeysAction::Group(0)));
    assert_eq!(
        host.list.iter().map(|h| h.depth).collect::<Vec<_>>(),
        [0, 1, 0]
    );
    host.selected = Some(1);
    assert!(!host.apply(HotkeysAction::Fold(0)), "folding is not saved");
    assert_eq!(host.view().rows.len(), 2, "the member's row hidden");
    assert_eq!(host.selected, Some(0), "to the group");
}

/// A hotkey file that does not read (here not UTF-8) is not saved over by
/// the next edit; with no file, the edit creates one. Catches an unreadable
/// file loaded as no hotkeys and overwritten.
#[test]
fn an_unreadable_hotkey_file_is_kept_and_an_absent_one_is_created() {
    use eden_base::account_store::TEST_ROOT;

    use eden_base::account_store::set_test_root;
    let dir = set_test_root("hotkeys-held");
    let path = dir.join(super::STORE_FILE);
    let bytes = [0xFF, 0xFE, 0x00, 0x5B];
    std::fs::write(&path, bytes).expect("write");
    let mut host = HotkeysHost::default();
    host.load();
    host.list.push(chat(KEY_F, "hello"));
    host.save();
    assert_eq!(std::fs::read(&path).expect("read"), bytes);

    std::fs::remove_file(&path).expect("remove");
    let mut host = HotkeysHost::default();
    host.load();
    host.list.push(chat(KEY_F, "hello"));
    host.save();
    let text = std::fs::read_to_string(&path).expect("created");
    assert_eq!(eden_client::qol::hotkeys::decode(&text).0.len(), 1);
    TEST_ROOT.set(None);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The middle mouse button: the window's capture takes it, then it fires the
/// hotkey. A press that the hotkey blocks goes no further; its release, a free
/// one and every other button's go on. A bind on its code in Options > Control
/// is not asked. None fires while an egui field takes the text, and one held
/// when the window loses the focus is forgotten.
///
/// Fails when the middle button is not read, the events are kept when taken, or
/// the focus loss is not read.
#[test]
fn the_middle_mouse_button_is_a_key_for_the_hotkeys_alone() {
    let button = |button, pressed| egui::Event::PointerButton {
        pos: egui::Pos2::ZERO,
        button,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    let middle = |pressed| button(egui::PointerButton::Middle, pressed);
    let mut tree = tree();
    let mut ui = world(&mut tree);
    let mut left = |ui: &mut WorldUi, events: &[egui::Event], typing| {
        let mut events = events.to_vec();
        ui.qol_middle_button(&mut tree, &mut events, typing);
        events
    };
    let blocking = |code| {
        let mut hk = chat(code, "hello");
        hk.block_key = true;
        hk
    };
    ui.qol_hotkeys_set(vec![blocking(KEY_F)]);
    ui.hud.qol.hotkeys.capturing = Some(Vec::new());
    assert_eq!(left(&mut ui, &[middle(true), middle(false)], false), []);
    let code = eden_client::qol::hotkeys::MIDDLE_BUTTON;
    assert_eq!(ui.hud.qol.hotkeys.capturing.take(), Some(vec![code]));

    ui.qol_hotkeys_set(vec![blocking(code)]);
    let right = button(egui::PointerButton::Secondary, true);
    let events = [middle(true), right.clone(), middle(false)];
    assert_eq!(left(&mut ui, &events, false), [right, middle(false)]);
    assert_eq!(chats(&mut ui), 1);
    assert_eq!(left(&mut ui, &[middle(true)], true), [middle(true)]);
    assert_eq!(chats(&mut ui), 0, "typing");

    let mut both = blocking(code);
    both.set_combo([code, KEY_G]);
    ui.qol_hotkeys_set(vec![both]);
    let lost = egui::Event::WindowFocused(false);
    let events = [middle(true), lost.clone()];
    assert_eq!(left(&mut ui, &events, false), events);
    let mut tree = self::tree();
    assert!(!ui.qol_hotkey_key(&mut tree, &key(KEY_G, true), Some(KEY_G)));
    assert_eq!(chats(&mut ui), 0, "let go with the focus");
}

/// A hotkey deleted while its keys are being set ends that: the next key
/// reaches the game. **Fails if** the capture outlives its hotkey, which
/// swallows every key.
#[test]
fn a_hotkey_deleted_while_its_keys_are_set_gives_the_keys_back() {
    let mut tree = tree();
    let mut ui = world(&mut tree);
    ui.qol_hotkeys_set(Vec::new());
    ui.set_option_pref(PrefId::Eden(EdenPref::HotkeysWindow), 1);
    for (action, taken) in [
        (HotkeysAction::Capture, true),
        (HotkeysAction::Delete, false),
    ] {
        let host = &mut ui.hud.qol.hotkeys;
        if taken {
            host.actions
                .push(HotkeysAction::Add(super::AddKind::Toggle));
        }
        host.actions.push(action);
        ui.qol_hotkeys_frame(&mut tree);
        assert_eq!(
            ui.qol_hotkey_key(&mut tree, &key(KEY_G, true), Some(KEY_G)),
            taken
        );
    }
}
