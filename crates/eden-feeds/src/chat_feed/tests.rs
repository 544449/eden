//! The chat feed on synthetic messages and synthetic forms.

#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test fixtures"
)]

use eden_client::chat::{ChatUnits, Incoming, Sender};
use eden_client::ui_forms::UiForms;
use std::sync::Arc;

use eden_client::ui_art::RichText;
use eden_client::ui_strings::{Landed, StringKey, StringService, UiText};
use eden_ui::game::chat::ChatLogView;
use eden_ui::game::strings::{StringState, Strings};
use eden_ui::game::test_support::CHAT_FORMS;
use eden_ui::game::{Notify, Tree};

use super::{ChatHost, MAX_INBOX, Sinks};

fn tree() -> Tree {
    eden_ui::game::test_support::tree([1024, 768])
}

fn message(channel: u8) -> Incoming {
    Incoming {
        channel,
        sender: Sender::System,
        text: ChatUnits::from_wire(vec![0x108, 0x107, 0x41, 0x1]),
    }
}

#[test]
fn messages_reach_the_log_and_a_filter_hides_them() {
    let mut t = tree();
    let mut host = ChatHost::default();
    host.open(&mut t, &UiForms::parse(CHAT_FORMS.as_bytes()).unwrap());
    let mut service = StringService::unavailable();
    let mut strings = Strings::default();
    for channel in [3, 12, 3, 99] {
        host.push_incoming(message(channel));
    }
    let mut sinks = Sinks {
        service: &mut service,
        strings: &mut strings,
    };
    host.pump(&mut t, &mut sinks);
    assert_eq!(host.model().lines().len(), 3);
    assert_eq!(host.model().dropped().unknown_channel, 1);
    let log = host.window.as_ref().unwrap().log;
    assert_eq!(t.control_mut::<ChatLogView>(log).unwrap().len(), 3);
    // The All filter box (first) unticked: two rows hide.
    let all = host.window.as_ref().unwrap().filters.1[0];
    host.on_notify(&mut t, Notify::CheckedOff(all));
    assert_eq!(t.control_mut::<ChatLogView>(log).unwrap().len(), 1);
    assert_eq!(service.wires(), 3);
}

#[test]
fn closing_releases_every_line_from_both_stores() {
    let mut t = tree();
    let mut host = ChatHost::default();
    host.open(&mut t, &UiForms::parse(CHAT_FORMS.as_bytes()).unwrap());
    let mut service = StringService::unavailable();
    let mut strings = Strings::default();
    host.push_incoming(message(3));
    let mut sinks = Sinks {
        service: &mut service,
        strings: &mut strings,
    };
    host.pump(&mut t, &mut sinks);
    let key = host.model().lines().next().unwrap().key();
    // The UI asked for it, and it landed.
    assert!(matches!(sinks.strings.get(key), StringState::Pending));
    sinks.strings.land(Landed {
        key,
        epoch: 0,
        result: Ok(Arc::new(UiText::from_rich(RichText::plain("x")))),
    });
    assert_eq!(sinks.strings.version(key), 1);
    host.close(&mut t, &mut sinks);
    assert_eq!(service.wires(), 0);
    assert_eq!(strings.version(key), 0);
    assert!(matches!(key, StringKey::Wire(_)));
    assert_eq!(t.children(t.root()).len(), 0);
}

/// Guild chat with coded words waits for its received line to
/// resolve, then taps the decoded line (GWToolbox's `AsyncDecodeStr`); a
/// line that fails taps nothing and is not kept. Catches a coded line dropped,
/// tapped before it resolves, or kept after it failed.
#[test]
fn coded_chat_toasts_the_decoded_line() {
    use eden_client::qol::toast::{ChatBody, Trigger};
    use eden_client::ui_strings::StringError;
    /// A template id as one coded word (`0x66b`): words that are not a
    /// literal.
    const CODED: u16 = 0x76b;
    let mut t = tree();
    let mut host = ChatHost::default();
    let mut service = StringService::unavailable();
    let mut strings = Strings::default();
    let guild = |name: &str| Incoming {
        channel: 9,
        sender: Sender::External {
            name: ChatUnits::from_wire(name.encode_utf16().collect()),
            guild_tag: ChatUnits::from_wire(Vec::new()),
        },
        text: ChatUnits::from_wire(vec![CODED]),
    };
    host.push_incoming(guild("Ann"));
    host.push_incoming(guild("Bo"));
    let mut sinks = Sinks {
        service: &mut service,
        strings: &mut strings,
    };
    host.pump(&mut t, &mut sinks);
    assert!(host.take_toast_taps().is_empty(), "not resolved yet");
    let keys: Vec<StringKey> = host
        .model()
        .lines()
        .map(eden_client::chat::ChatLine::key)
        .collect();
    sinks.strings.land(Landed {
        key: keys[0],
        epoch: 0,
        result: Ok(Arc::new(UiText::from_rich(RichText::plain("Ann: hi")))),
    });
    sinks.strings.land(Landed {
        key: keys[1],
        epoch: 0,
        result: Err(StringError::Malformed),
    });
    host.pump(&mut t, &mut sinks);
    let taps = host.take_toast_taps();
    let taps: Vec<_> = taps.iter().map(|t| (t.trigger, &t.text)).collect();
    let decoded = ChatBody::Decoded("Ann: hi".to_owned());
    assert_eq!(taps, [(Trigger::Guild, &decoded)]);
    assert!(host.toast_coded.is_empty(), "the failed line is not kept");
}

/// The shared inbox's two ends see one queue, and its `Debug` is counts
/// only.
#[test]
fn the_shared_inbox_is_one_queue_and_debugs_counts() {
    let inbox = super::ChatInbox::default();
    let ui_side = inbox.clone();
    assert_eq!(ui_side.take(), []);
    assert_eq!(inbox.overflowed(), 0);
    assert_eq!(
        format!("{inbox:?}"),
        "ChatInbox { queued: 0, overflowed: 0 }"
    );
}

/// Link messages (built by `eden-network`'s accumulator)
/// cross from the session end to the UI end in order; a take drains, so a
/// line is delivered once; past [`MAX_INBOX`] the oldest go and are counted.
#[test]
fn the_shared_inbox_bounds_and_drains_link_messages() {
    /// A message's distinguishing unit (its index).
    const BASE: u16 = 0x100;
    /// Messages past the bound.
    const OVER: usize = 3;
    let inbox = super::ChatInbox::default();
    let ui_side = inbox.clone();
    inbox.extend([
        super::link_message(3, &[BASE]),
        super::link_message(3, &[BASE + 1]),
    ]);
    let taken = ui_side.take();
    assert_eq!(
        taken.iter().map(|m| m.text.0.clone()).collect::<Vec<_>>(),
        [vec![BASE], vec![BASE + 1]],
        "both, in order"
    );
    assert!(ui_side.take().is_empty(), "a take drains");

    let all = MAX_INBOX + OVER;
    inbox.extend((0..all).map(|i| super::link_message(3, &[BASE + u16::try_from(i).unwrap()])));
    let kept = ui_side.take();
    assert_eq!(kept.len(), MAX_INBOX);
    assert_eq!(inbox.overflowed(), u64::try_from(OVER).unwrap());
    assert_eq!(
        kept.first().map(|m| m.text.0.clone()),
        Some(vec![BASE + u16::try_from(OVER).unwrap()]),
        "the oldest went"
    );
}

/// Link messages pushed as the world pumps
/// them reach the log.
#[test]
fn link_messages_reach_the_log() {
    let mut t = tree();
    let mut host = ChatHost::default();
    host.open(&mut t, &UiForms::parse(CHAT_FORMS.as_bytes()).unwrap());
    let mut service = StringService::unavailable();
    let mut strings = Strings::default();
    let line = super::link_message(3, &[0x108, 0x107, 0x41, 0x1]);
    host.push([line.clone(), line]);
    let mut sinks = Sinks {
        service: &mut service,
        strings: &mut strings,
    };
    host.pump(&mut t, &mut sinks);
    assert_eq!(host.model().lines().len(), 2);
    let log = host.window.as_ref().unwrap().log;
    assert_eq!(t.control_mut::<ChatLogView>(log).unwrap().len(), 2);
}

/// GWToolbox's chat filter drops a blocked message before the
/// inbox: by default a `PvP` update goes and a guild announcement stays;
/// with the guild switch on, the announcement goes too; a player's text
/// always stays.
#[test]
fn the_qol_chat_filter_drops_blocked_messages() {
    use eden_client::qol::chat_filter::ChatFilterPrefs;
    let pvp = super::link_message(0, &[0x8102, 0x4650, 0x1]);
    let guild = super::link_message(0, &[0x314, 0x10a, 0x2001, 0x1, 0x1]);
    let text = super::link_message(3, &[0x108, 0x107, 0x41, 0x1]);
    let mut host = ChatHost::default();
    host.push([pvp.clone(), guild.clone(), text.clone()]);
    assert_eq!(host.inbox.len(), 2, "the PvP update went");
    let mut host = ChatHost::default();
    let prefs = ChatFilterPrefs {
        guild_announcement: true,
        ..ChatFilterPrefs::default()
    };
    host.set_qol_filter(crate::chat_feed::qol_filter::QolChatFilter::new(
        prefs,
        Some(5),
        None,
    ));
    host.push([pvp, guild, text]);
    assert_eq!(host.inbox.len(), 1, "only the player's text");
}

#[test]
fn the_inbox_is_bounded() {
    let mut host = ChatHost::default();
    for _ in 0..MAX_INBOX + 3 {
        host.push_incoming(message(3));
    }
    assert_eq!(host.inbox.len(), MAX_INBOX);
    assert_eq!(host.overflowed(), 3);
}

/// The chat state's round trip: the state button's change is saved as `ChatState`,
/// and the next window opens in it (pref value 1 at create).
/// Without a store nothing is kept and the window opens.
#[test]
fn the_chat_state_is_saved_and_the_next_window_opens_in_it() {
    use eden_ui::game::chat::ChatState;

    let dir = std::env::temp_dir().join(format!("eden-chat-state-{}", std::process::id()));
    let store = dir.join("prefs.toml");
    let forms = UiForms::parse(CHAT_FORMS.as_bytes()).unwrap();
    let mut t = tree();
    let mut host = ChatHost::with_store(Some(store.clone()));
    host.open(&mut t, &forms);
    let button = host.window().unwrap().button;
    host.on_notify(&mut t, Notify::Activated(button));
    assert_eq!(super::prefs::load(&store), Some(ChatState::Closed));

    let mut t2 = tree();
    let mut next = ChatHost::with_store(Some(store.clone()));
    next.open(&mut t2, &forms);
    assert_eq!(next.window().unwrap().state(), ChatState::Closed);
    let _ = std::fs::remove_dir_all(&dir);

    let mut t3 = tree();
    let mut none = ChatHost::default();
    none.open(&mut t3, &forms);
    assert_eq!(none.window().unwrap().state(), ChatState::Open);
}

/// The tab the player chose opens next time; a tab shut meanwhile gives way
/// without being forgotten, also when the guild is known only after the
/// opening. A whisper tab comes back only with its kept name.
/// **Fails if** the next window opens on All, a fallback is saved, or the
/// whisper tab opens to nobody.
#[test]
fn the_chosen_tab_opens_next_time() {
    use eden_client::chat::ChatTab;

    use super::tab_pref;

    let dir = std::env::temp_dir().join(format!("eden-chat-tab-{}", std::process::id()));
    let store = dir.join("prefs.toml");
    let forms = UiForms::parse(CHAT_FORMS.as_bytes()).unwrap();
    let mut service = StringService::unavailable();
    let mut strings = Strings::default();
    let mut pump = |host: &mut ChatHost, t: &mut Tree| {
        let mut sinks = Sinks {
            service: &mut service,
            strings: &mut strings,
        };
        host.pump(t, &mut sinks);
        host.window().unwrap().tab()
    };
    let open = |t: &mut Tree| {
        let mut host = ChatHost::with_store(Some(store.clone()));
        host.open(t, &forms);
        host
    };
    let mut t = tree();
    let mut host = open(&mut t);
    assert_eq!(pump(&mut host, &mut t), ChatTab::All, "nothing kept");
    // The second tab in display order.
    let guild = host.window().unwrap().tabs.1[1];
    host.on_notify(&mut t, Notify::CheckedOn(guild));
    assert_eq!(tab_pref::load(&store), Some(ChatTab::Guild));

    let mut t = tree();
    let mut host = open(&mut t);
    assert_eq!(pump(&mut host, &mut t), ChatTab::Guild);
    host.set_guildless(true);
    assert_eq!(pump(&mut host, &mut t), ChatTab::All, "shut");
    assert_eq!(tab_pref::load(&store), Some(ChatTab::Guild), "still kept");
    host.set_guildless(false);
    assert_eq!(pump(&mut host, &mut t), ChatTab::Guild, "a guild after all");

    // An invented name.
    let name: Vec<u16> = "Ann Whisperer".encode_utf16().collect();
    host.start_whisper(&mut t, &name);
    assert_eq!(tab_pref::load(&store), Some(ChatTab::Whisper));
    let kept = host.keep(&mut t);
    let mut t = tree();
    let mut host = open(&mut t);
    assert_eq!(pump(&mut host, &mut t), ChatTab::All, "to nobody");
    host.restore(&mut t, kept);
    assert_eq!(pump(&mut host, &mut t), ChatTab::Whisper);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The chat frame's send composition on a sent line: the tab's designator, a `/`
/// line's selection, a local command and a nameless whisper sending nothing,
/// and a whisper typed with its own `"Name,` going out verbatim.
#[test]
fn a_sent_line_is_composed_as_send_message_does() {
    use eden_client::chat::ChatTab;
    use eden_ui::game::chat::SentLine;

    use super::compose_line;

    let line = |tab, s: &str| SentLine {
        tab,
        typed: s.encode_utf16().collect(),
        name: Vec::new(),
    };
    let units = |s: &str| s.encode_utf16().collect::<Vec<u16>>();
    assert_eq!(
        compose_line(&line(ChatTab::Party, "hi"), Some(4)),
        Some((0, units("#hi")))
    );
    assert_eq!(
        compose_line(&line(ChatTab::All, "/age"), Some(4)),
        Some((4, units("/age")))
    );
    assert_eq!(compose_line(&line(ChatTab::All, "/help"), None), None);
    assert_eq!(compose_line(&line(ChatTab::Whisper, "hi"), None), None);
    assert_eq!(
        compose_line(&line(ChatTab::Whisper, "\"Ab Cd,hi"), None),
        Some((0, units("\"Ab Cd,hi")))
    );
}

/// GWToolbox's Chat Log across a character change: the rows (their arrival
/// times kept), the sent log and the typed fragment reach the next world's
/// chat.
#[test]
fn a_keep_carries_the_rows_the_sent_log_and_the_fragment() {
    use eden_client::chat::sent::SentLog;
    let forms = UiForms::parse(CHAT_FORMS.as_bytes()).unwrap();
    let mut t = tree();
    let mut host = ChatHost::default();
    host.open(&mut t, &forms);
    let mut service = StringService::unavailable();
    let mut strings = Strings::default();
    for channel in [3, 12] {
        host.push_incoming(message(channel));
    }
    let mut sinks = Sinks {
        service: &mut service,
        strings: &mut strings,
    };
    host.pump(&mut t, &mut sinks);
    let sent = SentLog::from_entries([vec![0x61], vec![0x62]]);
    host.window.as_mut().unwrap().set_sent_log(sent.clone());
    host.add_text(&mut t, &[0x68, 0x69]);
    let kept = host.keep(&mut t);

    let mut t2 = tree();
    let mut next = ChatHost::default();
    next.open(&mut t2, &forms);
    next.restore(&mut t2, kept);
    assert_eq!(next.model().lines().len(), 0, "rows wait for the pump");
    next.pump(&mut t2, &mut sinks);
    let times = |h: &ChatHost| -> Vec<(u64, eden_client::chat::CommType)> {
        h.model().lines().map(|l| (l.received, l.comm)).collect()
    };
    assert_eq!(times(&next), times(&host));
    let w = next.window.as_ref().unwrap();
    assert_eq!(
        w.sent_log().entries().collect::<Vec<_>>(),
        sent.entries().collect::<Vec<_>>()
    );
    assert_eq!(w.draft(&mut t2), vec![0x68, 0x69]);
}

/// A system line said in the world's last frame, after its last pump, is
/// shown in the next world; a player's is not, as its sender is a slot of the
/// old world's table. **Fails if** the keep holds only the rows shown.
#[test]
fn a_keep_carries_the_system_lines_not_shown_yet() {
    let mut t = tree();
    let mut host = ChatHost::default();
    let own = Incoming {
        sender: Sender::System,
        ..message(3)
    };
    let players = Incoming {
        sender: Sender::PlayerSlot(1),
        ..message(3)
    };
    host.push_incoming(players);
    host.push_incoming(own.clone());
    let kept = host.keep(&mut t);
    let mut next = ChatHost::default();
    next.restore(&mut t, kept);
    assert_eq!(next.queued_texts(), [own.text]);
}

/// A system line about the player in slot 4, as the server words it: an
/// invented string id, then the slot as `%str1%`'s number.
fn line_of_slot_4() -> Incoming {
    Incoming {
        text: ChatUnits::from_wire(vec![0x877, 0x10D, 0x104]),
        ..message(10)
    }
}

/// `host`'s one row once its queue is taken in, its arrival time left out.
fn pumped(mut host: ChatHost) -> Vec<eden_client::chat::KeptLine> {
    let (mut service, mut strings) = (StringService::unavailable(), Strings::default());
    let mut sinks = Sinks {
        service: &mut service,
        strings: &mut strings,
    };
    host.pump(&mut tree(), &mut sinks);
    let mut kept = host.model().kept();
    assert_eq!(kept.len(), 1);
    kept[0].received = 0;
    kept
}

/// [`line_of_slot_4`] after the player-table `rows`.
fn after(rows: Vec<super::ChatFeedItem>) -> ChatHost {
    let mut host = ChatHost::default();
    host.push(rows);
    host.push_incoming(line_of_slot_4());
    host
}

/// Slot 4's row, an invented name.
fn row_4() -> super::ChatFeedItem {
    super::ChatFeedItem::Player {
        slot: 4,
        name: "Ab Cd".encode_utf16().collect(),
    }
}

/// The line that a player left names them although their row is blanked
/// first: a poll's rows are queued before its messages. **Fails if** a blank
/// takes the name out of the table.
#[test]
fn a_line_after_the_blank_still_names_the_player() {
    let named = pumped(after(vec![row_4()]));
    assert_ne!(named, pumped(after(vec![])), "the row names the line");
    let blank = super::ChatFeedItem::Blank { slot: 4 };
    assert_eq!(named, pumped(after(vec![row_4(), blank])));
}

/// A line not shown yet when its world goes is named from that world's
/// table. **Fails if** the keep holds the slot number: the next world's table
/// has no such player.
#[test]
fn a_keep_names_the_players_of_the_lines_not_shown_yet() {
    let mut host = ChatHost::default();
    let name = "Ab Cd".encode_utf16().collect();
    host.model.set_player(4, ChatUnits::from_wire(name));
    host.push_incoming(line_of_slot_4());
    let kept = host.keep(&mut tree());
    let mut next = ChatHost::default();
    next.restore(&mut tree(), kept);
    assert_eq!(pumped(next), pumped(after(vec![row_4()])));
}

/// An `AtoC 12` whisper: the line lands on chat channel 14 with the whisper
/// sound asked for, the sender becomes the reply name (the whisper add), and
/// the keep carries it to the next world.
#[test]
fn an_account_whisper_lands_and_becomes_the_reply_name() {
    use eden_client::chat::CommType;
    use eden_client::friends::whisper::{IncomingWhisper, line};
    let forms = UiForms::parse(CHAT_FORMS.as_bytes()).unwrap();
    let mut t = tree();
    let mut host = ChatHost::default();
    host.open(&mut t, &forms);
    let mut service = StringService::unavailable();
    let mut strings = Strings::default();
    let w = IncomingWhisper {
        sender: "Ab Cd".encode_utf16().collect(),
        text: "hi".encode_utf16().collect(),
    };
    host.push_whisper(&w.sender, line(&w).unwrap());
    let mut sinks = Sinks {
        service: &mut service,
        strings: &mut strings,
    };
    host.pump(&mut t, &mut sinks);
    let comms: Vec<CommType> = host.model().lines().map(|l| l.comm).collect();
    assert_eq!(comms, [CommType::Whisper]);
    let window = host.window.as_ref().unwrap();
    assert_eq!(window.whispers().most_recent(), Some(w.sender.as_slice()));

    let kept = host.keep(&mut t);
    let mut t2 = tree();
    let mut next = ChatHost::default();
    next.open(&mut t2, &forms);
    next.restore(&mut t2, kept);
    let window = next.window.as_ref().unwrap();
    assert_eq!(window.whispers().most_recent(), Some(w.sender.as_slice()));
}

/// **AN `/armory` LINE IS NOT SENT AND IS HANDED TO THE ARMORY**: no
/// `CtoS 100` for it on any tab, and [`super::armory_line`] gives its text;
/// any other line gives none. Fails when `armory_line` is keyed on the wrong
/// token, or the line is composed for sending.
#[test]
fn an_armory_line_is_kept_off_the_wire() {
    use eden_client::chat::ChatTab;
    use eden_ui::game::chat::SentLine;

    use super::{armory_line, compose_line};

    let line = |tab, s: &str| SentLine {
        tab,
        typed: s.encode_utf16().collect(),
        name: s.encode_utf16().take(2).collect(),
    };
    for tab in [ChatTab::All, ChatTab::Whisper, ChatTab::Party] {
        let typed = line(tab, "/armory \"Dapper Tuxedo\" 2");
        assert_eq!(compose_line(&typed, Some(4)), None, "{tab:?}");
        assert_eq!(
            armory_line(&typed).as_deref(),
            Some("/armory \"Dapper Tuxedo\" 2")
        );
    }
    assert_eq!(armory_line(&line(ChatTab::All, "/age")), None);
    assert_eq!(armory_line(&line(ChatTab::All, "armory")), None);
}

/// `/wiki` opens the wiki's main page and `/wiki <term>` a wiki search, both
/// pages the wiki opener takes, and neither is sent. Catches the line dropped
/// or sent, or the term lost.
#[test]
fn a_wiki_line_opens_its_page_and_is_not_sent() {
    use eden_client::chat::ChatTab;
    use eden_client::quest_path::qol::is_wiki_url;
    use eden_ui::game::chat::SentLine;

    use super::{compose_line, wiki_line};

    for (typed, page) in [
        ("/wiki", "https://wiki.guildwars.com/wiki/Main_Page"),
        ("/wiki  ", "https://wiki.guildwars.com/wiki/Main_Page"),
        (
            "/wiki  rune of vigor",
            "https://wiki.guildwars.com/wiki/?search=rune+of+vigor",
        ),
    ] {
        let line = SentLine {
            tab: ChatTab::All,
            typed: typed.encode_utf16().collect(),
            name: Vec::new(),
        };
        assert_eq!(wiki_line(&line).as_deref(), Some(page));
        assert!(is_wiki_url(page), "{page}");
        assert_eq!(compose_line(&line, Some(4)), None, "{typed}");
    }
    let other = SentLine {
        tab: ChatTab::All,
        typed: "/age".encode_utf16().collect(),
        name: Vec::new(),
    };
    assert_eq!(wiki_line(&other), None);
}

/// With the switch, closing the window (the state button)
/// empties the typed message at the next pump; off, the message stays.
/// Catches the switch not read, or the draft cleared while open.
#[test]
fn closing_the_chat_clears_the_draft_only_with_the_switch() {
    let forms = UiForms::parse(CHAT_FORMS.as_bytes()).unwrap();
    let draft: Vec<u16> = "half a line".encode_utf16().collect();
    for on in [false, true] {
        let mut t = tree();
        let mut host = ChatHost::default();
        host.open(&mut t, &forms);
        host.set_clear_on_hide(on);
        let mut service = StringService::unavailable();
        let mut strings = Strings::default();
        let mut pump = |host: &mut ChatHost, t: &mut Tree| {
            let mut sinks = Sinks {
                service: &mut service,
                strings: &mut strings,
            };
            host.pump(t, &mut sinks);
        };
        pump(&mut host, &mut t);
        host.window().unwrap().set_draft(&mut t, &draft);
        pump(&mut host, &mut t);
        assert_eq!(host.window().unwrap().draft(&mut t), draft, "open: kept");
        let button = host.window().unwrap().button;
        host.on_notify(&mut t, Notify::Activated(button));
        pump(&mut host, &mut t);
        let left = host.window().unwrap().draft(&mut t);
        if on {
            assert!(left.is_empty(), "cleared on close");
        } else {
            assert_eq!(left, draft, "off: kept");
        }
    }
}
