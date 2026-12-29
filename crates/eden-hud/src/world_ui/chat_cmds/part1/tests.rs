//! Chat commands part 1 in the world.

use eden_client::agent_text::filter::MissionMap;
use eden_client::chat::ChatTab;
use eden_client::options::{EdenPref, PrefId};
use eden_client::ui_strings::StringService;
use eden_ui::game::Tree;

use super::super::super::WorldUi;
use crate::world_ui::test_support::on_1280x800 as tree;
use eden_ui::game::test_support::resources as res;

fn u(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

/// The offline party (the controlled player leads it).
fn world(tree: &mut Tree) -> WorldUi {
    let mut ui = WorldUi::default();
    let player = eden_client::session::flow::mock::MOCK_PLAYER_AGENT.0;
    ui.party_host
        .pump(tree, eden_feeds::party_feed::mock_party(player));
    ui
}

fn sent(ui: &mut WorldUi) -> Vec<String> {
    ui.requests.drain(..).map(|r| format!("{r:?}")).collect()
}

/// `/tb` flips Eden's GWToolbox main window, `/tb <name> show|hide` sets
/// the matching windows, the GWToolbox-only arms and the syntax line change
/// nothing; none sends. Catches `/tb` writing the wrong switch or sending.
#[test]
fn tb_sets_edens_switches_and_sends_nothing() {
    let res = res();
    let mut tree = tree(&res);
    let mut ui = world(&mut tree);
    let main = PrefId::Eden(EdenPref::MainWindow);
    let pcons = PrefId::Eden(EdenPref::PconsWindow);
    let before = ui.options.prefs().get(main);
    assert!(ui.chat_command(&u("/tb")));
    assert_ne!(ui.options.prefs().get(main), before, "flipped");
    assert!(ui.chat_command(&u("/tb hide")));
    assert_eq!(ui.options.prefs().get(main), 0);
    assert!(ui.chat_command(&u("/tb pcons show")));
    assert_eq!(ui.options.prefs().get(pcons), 1);
    assert!(ui.chat_command(&u("/tb Pcons")));
    assert_eq!(ui.options.prefs().get(pcons), 0, "one word flips");
    for line in ["/tb quit", "/tb save pure", "/tb pcons pure"] {
        assert!(ui.chat_command(&u(line)), "{line}");
    }
    assert_eq!(ui.options.prefs().get(main), 0);
    assert_eq!(ui.options.prefs().get(pcons), 0);
    assert!(sent(&mut ui).is_empty(), "expected none");
}

/// `/enter` outside an outpost and with no enter button says its line and
/// sends nothing; in an outpost with the button the next frame sends the
/// button's `CtoS 165 {1}` (`PartyCommand::EnterMission`); in a scroll
/// outpost with no scroll nothing is sent. Catches `/enter` sending from the
/// line itself, or past GWToolbox's guards.
#[test]
fn enter_presses_the_mission_button_only_under_its_guards() {
    let mut res = res();
    let mut tree = tree(&res);
    let mut service = StringService::unavailable();
    let mut ui = world(&mut tree);
    ui.name_context.map = Some(MissionMap::Explorable);
    assert!(ui.chat_command(&u("/enter")));
    ui.chat_cmds_part1_frame(&mut tree, &mut res, &mut service);
    assert!(sent(&mut ui).is_empty(), "explorable");
    ui.name_context.map = Some(MissionMap::Outpost);
    ui.alcohol.set_mission(Some(55));
    assert!(ui.chat_command(&u("/enter")));
    ui.chat_cmds_part1_frame(&mut tree, &mut res, &mut service);
    assert!(sent(&mut ui).is_empty(), "no mission flags: no button");
    ui.party_host.pump(
        &mut tree,
        vec![eden_feeds::party_feed::PartyFeedItem::Mission {
            kind: 2,
            flags: 0x100,
        }],
    );
    assert!(ui.chat_command(&u("/enter")));
    assert!(sent(&mut ui).is_empty(), "not from the line itself");
    ui.chat_cmds_part1_frame(&mut tree, &mut res, &mut service);
    let out = sent(&mut ui);
    assert_eq!(out.len(), 1, "{out:?}");
    assert!(out[0].contains("EnterMission"), "{out:?}");
    ui.alcohol.set_mission(Some(857));
    assert!(ui.chat_command(&u("/enter fow")));
    ui.chat_cmds_part1_frame(&mut tree, &mut res, &mut service);
    assert!(sent(&mut ui).is_empty(), "no scroll carried");
}

/// `/chat <tab>` and `/button <label>` are held for the next frame, which
/// takes them; an unknown tab word or no label leaves nothing; a label no
/// frame carries clicks nothing. None sends. Catches a command acting before
/// the frame or a lookup clicking a wrong frame.
#[test]
fn chat_and_button_wait_for_the_frame() {
    let mut res = res();
    let mut tree = tree(&res);
    let mut service = StringService::unavailable();
    let mut ui = world(&mut tree);
    assert!(ui.chat_command(&u("/chat Team")));
    assert_eq!(ui.chat_cmds_part1.tab, None, "wcscmp");
    assert!(ui.chat_command(&u("/chat team")));
    assert_eq!(ui.chat_cmds_part1.tab, Some(ChatTab::Party));
    assert!(ui.chat_command(&u("/button")));
    assert!(ui.chat_cmds_part1.buttons.is_empty(), "expected none");
    assert!(ui.chat_command(&u("/button \"EdenNoSuchLabel\"")));
    assert_eq!(ui.chat_cmds_part1.buttons, ["EdenNoSuchLabel"]);
    ui.chat_cmds_part1_frame(&mut tree, &mut res, &mut service);
    assert_eq!(ui.chat_cmds_part1.tab, None);
    assert!(ui.chat_cmds_part1.buttons.is_empty(), "expected none");
    assert!(sent(&mut ui).is_empty(), "expected none");
}

/// `/duncan` sends nothing from the line; the frame submits its texts and,
/// once they decode, sends at most one party line. Catches a send from the line
/// itself or more than one line.
#[test]
fn duncan_sends_one_party_line_after_the_decode() {
    let mut res = res();
    let mut tree = tree(&res);
    let mut service = StringService::unavailable();
    let mut ui = world(&mut tree);
    assert!(ui.chat_command(&u("/duncan")));
    assert!(sent(&mut ui).is_empty(), "expected none");
    let mut chats = 0;
    for _ in 0..4 {
        ui.chat_cmds_part1_frame(&mut tree, &mut res, &mut service);
        chats += sent(&mut ui)
            .iter()
            .filter(|r| r.starts_with("Chat"))
            .count();
    }
    assert!(chats <= 1, "{chats}");
    assert!(chats == 1 || ui.chat_cmds_part1.duncan_wait.is_some());
}
