use eden_client::chat::ChatTab;
use eden_client::game_order::GameOrder;
use eden_client::inventory::ItemOrder;
use eden_ui::game::chat::SentLine;
use eden_ui::game::test_support::{resources, tree};

use super::*;

fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

fn frame(ui: &mut WorldUi, tree: &mut Tree) {
    ui.report_frame(tree, &mut resources(), &mut StringService::unavailable());
}

/// The window's "Report" and "Cancel".
fn buttons(ui: &WorldUi) -> [Notify; 2] {
    let window = ui.report.window.as_ref().expect("open");
    window.buttons().map(Notify::Activated)
}

/// Ticks `reason`.
fn pick(ui: &mut WorldUi, tree: &mut Tree, reason: Reason) {
    let row = ui.report.window.as_ref().and_then(|w| w.row(reason));
    let n = Notify::CheckedOn(row.expect("a row"));
    assert!(ui.report_notify(tree, n));
    frame(ui, tree);
}

/// Opening the window, picking every reason and "Cancel" send nothing.
/// **Fails if** anything but "Report" sends.
#[test]
fn looking_and_cancelling_send_nothing() {
    let mut tree = tree([1280, 800]);
    let mut ui = WorldUi::default();
    ui.report_open(&units("Invented Name"), true);
    frame(&mut ui, &mut tree);
    for reason in Reason::ROWS {
        pick(&mut ui, &mut tree, reason);
    }
    let [_, cancel] = buttons(&ui);
    assert!(ui.report_notify(&mut tree, cancel));
    frame(&mut ui, &mut tree);
    assert!(ui.report.window.is_none() && ui.report.about.is_none());
    assert_eq!(ui.take_requests().len(), 0);
}

/// "Report" sends the name and the ticked reason once and closes the
/// window; the same press again finds nothing. The next window starts at
/// that reason. **Fails if** a report goes out twice or with another reason.
#[test]
fn report_sends_once_and_closes() {
    let mut tree = tree([1280, 800]);
    let mut ui = WorldUi::default();
    ui.report_open(&units("Invented Name"), false);
    frame(&mut ui, &mut tree);
    pick(&mut ui, &mut tree, Reason::Spamming);
    let [report, _] = buttons(&ui);
    assert!(ui.report_notify(&mut tree, report));
    assert!(!ui.report_notify(&mut tree, report), "closed");
    let sent = ui.take_requests();
    let [WorldRequest::Item(ItemOrder::Game(GameOrder::VoteCast { name, vote }))] = &sent[..]
    else {
        panic!("{} orders, one report expected", sent.len());
    };
    assert_eq!((name.used(), *vote), (&units("Invented Name")[..], 4));
    frame(&mut ui, &mut tree);
    assert!(ui.report.window.is_none());
    assert_eq!(ui.report_picked(), Reason::Spamming);
}

/// The server's message opens the window with its name and its leave to pick
/// Leeching; without it a kept Leeching shows Botting. An empty name opens
/// nothing. **Fails if** the message is dropped or its flag ignored.
#[test]
fn the_server_opens_it_with_its_flag() {
    let mut tree = tree([1280, 800]);
    let mut ui = WorldUi::default();
    ui.set_report_picked(Reason::Leeching);
    let begin = |name: &str, flag| {
        let text = eden_network::game::typed::EncodedText(units(name));
        ItemMessage::Service(CharacterMisc::VoteBegin { text, flag })
    };
    ui.report_item(&begin("", 1));
    frame(&mut ui, &mut tree);
    assert!(ui.report.window.is_none());
    for (flag, shown) in [(1, Reason::Leeching), (0, Reason::Botting)] {
        ui.report_item(&begin("Invented Name", flag));
        frame(&mut ui, &mut tree);
        let about = ui.report.about.expect("a player");
        assert_eq!(about.shown(ui.report.picked), shown);
        let window = ui.report.window.as_ref().expect("open");
        let row = window.row(Reason::Leeching).expect("a row");
        assert_eq!(tree.is_enabled(row), flag != 0);
    }
    assert_eq!(ui.take_requests().len(), 0);
}

/// `/report` is the whisper tab's, alone on its line; the name is the one
/// the line goes to. It never goes to the server. **Fails if** another tab
/// or an argument opens the window.
#[test]
fn the_command_takes_the_whisper_tabs_name() {
    let line = |tab, typed: &str| SentLine {
        tab,
        typed: units(typed),
        name: units("Invented Name"),
    };
    let on = |line: &SentLine| eden_feeds::chat_feed::report_line(line).map(<[u16]>::to_vec);
    let typed = line(ChatTab::Whisper, "/report");
    assert_eq!(on(&typed), Some(units("Invented Name")));
    assert_eq!(eden_feeds::chat_feed::compose_line(&typed, None), None);
    assert_eq!(on(&line(ChatTab::All, "/report")), None);
    assert_eq!(on(&line(ChatTab::Whisper, "/report x")), None);
}
