//! Chat commands part 2 in the world.

use eden_client::options::{PrefId, flag, value};
use eden_client::qol::cmds_part2::{PREFS, PrefLabel};
use eden_client::ui_strings::{StringKey, StringService};
use eden_ui::game::Resources;

use super::super::super::WorldUi;
use crate::world_ui::test_support::land;
use eden_ui::game::test_support::resources as res;

fn u(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

/// Every label landed (English is the service's language here): vertical
/// sync and music volume by their names, the rest as `Label <id>`.
fn labels(res: &mut Resources) {
    for row in PREFS {
        if let PrefLabel::Id(id) = row.label {
            let text = match id {
                0x559 => "Vertical Sync".to_owned(),
                0x585 => "Music Volume:".to_owned(),
                other => format!("Label {other}"),
            };
            land(res, StringKey::Id(id), &text);
        }
    }
}

/// `/pref` waits for its labels, then sets by the slug: a flag to 1, then
/// toggled; a value to its number; `list`, an unknown name and a value pref
/// with no number each print (the latter its current value and the syntax).
/// Nothing is answered before the labels land. Fails on a write before the
/// labels, the wrong pref written, or no line for an unknown name.
#[test]
fn pref_sets_eden_s_client_pref_by_its_label() {
    let mut res = res();
    let mut service = StringService::unavailable();
    let mut ui = WorldUi::default();
    let vsync = PrefId::Flag(flag::VERTICAL_SYNC);
    let music = PrefId::Value(value::VOL_MUSIC);
    ui.options.set_pref(vsync, 0);
    assert!(ui.chat_command(&u("/pref Vertical-Sync 1")));
    ui.chat_cmds_part2_frame(&mut res, &mut service);
    assert_eq!(ui.options.prefs().get(vsync), 0, "the labels are pending");
    labels(&mut res);
    ui.chat_cmds_part2_frame(&mut res, &mut service);
    assert_eq!(ui.options.prefs().get(vsync), 1);
    assert!(ui.chat_command(&u("/pref verticalsync toggle")));
    assert!(ui.chat_command(&u("/pref musicvolume 40")));
    ui.chat_cmds_part2_frame(&mut res, &mut service);
    assert_eq!(ui.options.prefs().get(vsync), 0);
    assert_eq!(ui.options.prefs().get(music), 40);
    let before = ui.chat.queued();
    for line in ["/pref list", "/pref nosuch 1", "/pref musicvolume"] {
        assert!(ui.chat_command(&u(line)), "{line}");
    }
    ui.chat_cmds_part2_frame(&mut res, &mut service);
    // list: 2; unknown: 1; current + 2 syntax: 3.
    assert_eq!(ui.chat.queued(), before + 6);
    assert_eq!(ui.options.prefs().get(music), 40, "no number: unchanged");
}

/// The countdown's cancel sends `CtoS 163` once; a second one
/// before the next `473` sends nothing and says the client's line.
/// Fails on two sends, or no line when busy.
#[test]
fn the_enter_cancel_sends_once_then_says_the_client_s_line() {
    use eden_client::game_order::GameOrder;
    use eden_client::inventory::ItemOrder;
    let mut ui = WorldUi::default();
    ui.auto_sends.defeat.redirect_state(1, 5);
    let before = ui.chat.queued();
    ui.cmd_enter_cancel();
    ui.cmd_enter_cancel();
    let sends: Vec<_> = ui
        .requests
        .drain(..)
        .filter(|r| {
            matches!(
                r,
                super::super::super::WorldRequest::Item(ItemOrder::Game(GameOrder::RedirectCancel))
            )
        })
        .collect();
    assert_eq!(sends.len(), 1);
    assert_eq!(ui.chat.queued(), before + 1, "the busy line");
}

/// `/custommarker` with a bad argument prints its two syntax lines; with
/// no player in a map a good one asks nothing of the maps. Fails on a marker
/// asked with no map, or a bad argument taken.
#[test]
fn custom_marker_waits_for_a_map_and_says_its_syntax() {
    let mut ui = WorldUi::default();
    let before = ui.chat.queued();
    assert!(ui.chat_command(&u("/custommarker 12")));
    assert_eq!(ui.chat.queued(), before + 2);
    assert!(ui.chat_command(&u("/custommarker 100 200")));
    assert!(ui.chat_command(&u("/custommarker clear")));
    assert!(ui.take_custom_markers().is_empty(), "no map yet");
}

/// The battle messages reach the guide through the item pump, the leader of
/// a registered party gets it, and a refusal is one line on channel 10.
/// Fails on the messages left out of the pump's list, or the line dropped.
#[test]
fn the_item_pump_opens_the_battle_guide() {
    use eden_link::game::{ItemMessage, MiscMessage};
    use eden_ui::game::{ScaleInputs, Tree, UiScale, UiScaleLevel};
    let mut res = res();
    let mut service = StringService::unavailable();
    let mut tree = Tree::new(UiScale::new(
        ScaleInputs::desktop(UiScaleLevel::Normal),
        &res.heights(0),
        [1280, 800],
    ));
    let mut ui = WorldUi::default();
    let player = eden_client::session::flow::mock::MOCK_PLAYER_AGENT.0;
    ui.party_host
        .pump(&mut tree, eden_feeds::party_feed::mock_party(player));
    let feed = |m| vec![ItemMessage::PartyBattle(m)];
    ui.pump_items(feed(MiscMessage::BattleRegistered), &mut tree);
    ui.battle_guide_frame(&mut tree, &mut res, &mut service);
    assert!(ui.party_host.battle_open());
    let before = ui.chat.queued();
    let refused = MiscMessage::BattleRegisterError { code: 0x2b };
    ui.pump_items(feed(refused), &mut tree);
    ui.battle_guide_frame(&mut tree, &mut res, &mut service);
    assert_eq!(ui.chat.queued(), before + 1);
    assert_eq!(ui.chat.queued_channels().last(), Some(&10));
    // A tournament's record and the party's part in it, by the same pump.
    let tournament = |m| vec![ItemMessage::AutoTourn(m)];
    let entry = eden_link::game::AutoTournEntry {
        id: 3,
        values: [0; eden_client::auto_tourn::ENTRY_VALUES],
    };
    let record = MiscMessage::AutoTournEntry {
        entry,
        update: false,
    };
    let part = MiscMessage::AutoTournParticipate {
        id: 3,
        sub: 1,
        state: 8,
        name: eden_link::kinds::EncodedText(Vec::new()),
        update: false,
    };
    ui.pump_items(tournament(record), &mut tree);
    ui.pump_items(tournament(part), &mut tree);
    assert!(ui.hud.auto_tourn.book().takes_part(3));
    ui.party_host.close_battle_shot(&mut tree);
}
