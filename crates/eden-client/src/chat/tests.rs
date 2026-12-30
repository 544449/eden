//! The chat model against synthetic coded strings only.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::arithmetic_side_effects,
    clippy::integer_division,
    clippy::unreadable_literal,
    reason = "test fixtures; the colour tables are written as the client's colour words"
)]

use std::collections::HashMap;
use std::time::{Duration, Instant};

use eden_text::{CodedString, Param, Piece};

use super::channel::{
    CHAT_TABS, COMM_TYPES, FILTER_ROWS, TAB_ROWS, TabGate, available_tab, colour, designator,
};
use super::line::{self, compose, template};
use super::*;
use crate::ui_art::RunContent;
use crate::ui_strings::{Language, NotServed, ParamText, StringError, TextFiles, UiText};

/// A marker that must never reach a `{:?}`, an error or a count.
const SENTINEL: &str = "Zq9Chat";

fn units(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

/// `0x108 0x107 <text> 0x1`: the literal wrapper a player's body arrives in
/// (template `0x8`, `%str1%`).
fn literal_body(s: &str) -> ChatUnits {
    let mut u = vec![0x108, 0x107];
    u.extend(units(s));
    u.push(0x1);
    ChatUnits::from_wire(u)
}

fn parsed(units: &[u16]) -> CodedString {
    let bytes: Vec<u8> = units.iter().flat_map(|u| u.to_le_bytes()).collect();
    eden_text::parse(&bytes).expect("composed lines parse")
}

/// A fake sink: hands out handles, records releases.
#[derive(Default)]
struct Sink {
    kept: HashMap<WireHandle, Vec<u16>>,
    next: u64,
    released: Vec<WireHandle>,
}

impl WireSink for Sink {
    fn submit(&mut self, text: WireText) -> WireHandle {
        let h = WireHandle(self.next);
        self.next += 1;
        self.kept.insert(h, text.units().to_vec());
        h
    }

    fn release(&mut self, handle: WireHandle) {
        self.kept.remove(&handle);
        self.released.push(handle);
    }
}

fn incoming(channel: u8, sender: Sender, text: ChatUnits) -> Incoming {
    Incoming {
        channel,
        sender,
        text,
    }
}

// --- the channel model -------------------

/// A template link's brackets take the client's own `@Quest`.
/// **Fails if** the constant drifts from the client's named colour table.
#[test]
fn the_link_brackets_are_the_client_s_quest_colour() {
    let name: Vec<u16> = "Quest".encode_utf16().collect();
    assert_eq!(eden_text::markup::named_colour(&name), Some(colour::QUEST));
}

#[test]
fn six_tabs_map_to_their_channels_and_designators() {
    let want = [
        (ChatTab::All, CommType::All, '!'),
        (ChatTab::Alliance, CommType::Alliance, '%'),
        (ChatTab::Guild, CommType::Guild, '@'),
        (ChatTab::Party, CommType::Group, '#'),
        (ChatTab::Trade, CommType::Trade, '$'),
        (ChatTab::Whisper, CommType::Whisper, '"'),
    ];
    for (i, (tab, comm, ch)) in want.into_iter().enumerate() {
        assert_eq!(ChatTab::from_index(u8::try_from(i).unwrap()), Some(tab));
        assert_eq!(tab.comm(), comm, "{tab:?}");
        assert_eq!(tab.comm().wire(), [3, 0, 9, 11, 12, 14][i]);
        assert_eq!(tab.designator(), u16::try_from(u32::from(ch)).unwrap());
    }
    assert_eq!(ChatTab::from_index(CHAT_TABS), None);
    assert_eq!(designator::COMMAND, u16::from(b'/'));
}

#[test]
fn fifteen_channels_round_trip_and_sixteen_is_refused() {
    for n in 0..COMM_TYPES {
        assert_eq!(CommType::from_wire(n).map(CommType::wire), Some(n));
    }
    assert_eq!(CommType::from_wire(COMM_TYPES), None);
    assert_eq!(CommType::from_wire(u8::MAX), None);
    assert!(!CommType::Warning.is_logged());
    assert_eq!(CommType::ALL.iter().filter(|c| !c.is_logged()).count(), 1);
}

#[test]
fn message_and_name_colours_are_the_clients() {
    let message: [u32; 15] = [
        0xFFE0E0E0, 0xFFE0E0E0, 0xFFC0D0FF, 0xFFFFFFFF, 0xFFB0B0B0, 0xFF50FFDF, 0xFFFFFFFF,
        0xFFCCCCCC, 0xFF50FFDF, 0xFFE0E0E0, 0xFF80FF80, 0xFFE0E0E0, 0xFFFFC4C0, 0xFFFF9020,
        0xFFE0E0E0,
    ];
    let name: [u32; 15] = [
        0xFFFFC060, 0xFF60A0FF, 0xFFC0D0FF, 0xFFFFFF80, 0xFFCCCCCC, 0xFF50FFDF, 0xFFFFFFFF,
        0xFFCCCCCC, 0xFFCCCCCC, 0xFF00FF60, 0xFF80FF80, 0xFF80C0FF, 0xFFFFC0C4, 0xFFFF9020,
        0xFF80C0FF,
    ];
    for c in CommType::ALL {
        let i = usize::from(c.wire());
        assert_eq!(c.message_colour(), message[i], "message {c:?}");
        assert_eq!(c.name_colour(), name[i], "name {c:?}");
    }
    // The input follows the tab: tabs 1-4 their channel's name colour, tab 5
    // the whisper message colour.
    for tab in [
        ChatTab::Alliance,
        ChatTab::Guild,
        ChatTab::Party,
        ChatTab::Trade,
    ] {
        assert_eq!(tab.input_colour(), tab.comm().name_colour());
    }
    assert_eq!(
        ChatTab::Whisper.input_colour(),
        CommType::Whisper.message_colour()
    );
    assert_eq!(colour::rgba(0xFF80_C0FF), [0x80, 0xC0, 0xFF, 0xFF]);
}

/// Seven filterable types, `0x1a4b`, six flags (1 and 11 share 9).
#[test]
fn the_filter_table_matches_the_filtered_types_mask() {
    let mask = CommType::ALL
        .iter()
        .filter(|c| c.filter_flag().is_some())
        .fold(0_u32, |m, c| m | 1 << c.wire());
    assert_eq!(mask, 0x1a4b);
    assert_eq!(
        CommType::Allies.filter_flag(),
        CommType::Group.filter_flag()
    );
    // Each Filters checkbox filters a filterable channel.
    assert!(FILTER_ROWS.iter().all(|r| r.comm.filter_flag().is_some()));
    // Each tab appears once in the display order.
    let mut tabs: Vec<u8> = TAB_ROWS.iter().map(|r| r.tab as u8).collect();
    tabs.sort_unstable();
    assert_eq!(tabs, vec![0, 1, 2, 3, 4, 5]);
}

/// **The Group filter reads 0x2d0 for a player and 0x2cf while observing**;
/// every other filter has one label. The Party tab alone has an observer
/// label.
#[test]
fn the_group_filter_label_depends_on_observing() {
    let group = FILTER_ROWS
        .iter()
        .find(|r| r.comm == CommType::Group)
        .expect("a Group filter");
    assert_eq!((group.label, group.observer_label), (0x2d0, 0x2cf));
    let differ: Vec<CommType> = FILTER_ROWS
        .iter()
        .filter(|r| r.label != r.observer_label)
        .map(|r| r.comm)
        .collect();
    assert_eq!(differ, [CommType::Group]);
    let observer_tabs = TAB_ROWS
        .iter()
        .filter(|r| r.observer_label.is_some())
        .count();
    assert_eq!(observer_tabs, 1);
    let party = TAB_ROWS
        .iter()
        .find(|r| r.tab == ChatTab::Party)
        .expect("a Party tab");
    assert_eq!((party.caption(false), party.caption(true)), (0x2d5, 0x2d4));
    assert_eq!((group.caption(false), group.caption(true)), (0x2d0, 0x2cf));
}

/// Observing shuts All and Trade, no guild shuts Guild and Alliance, and a
/// shut tab gives way to the first open one by number. **Fails if** a tab is
/// shut while the guild is not known yet, or the wrong ones are.
#[test]
fn observing_and_no_guild_shut_their_tabs() {
    let gate = |observing, guildless| TabGate {
        observing,
        guildless,
    };
    let shut = |g: TabGate| -> Vec<ChatTab> {
        let rows = TAB_ROWS.iter().filter(|r| !r.enabled(g));
        rows.map(|r| r.tab).collect()
    };
    assert!(
        shut(TabGate::default()).is_empty(),
        "nothing known: all open"
    );
    assert_eq!(shut(gate(true, false)), [ChatTab::All, ChatTab::Trade]);
    assert_eq!(shut(gate(false, true)), [ChatTab::Guild, ChatTab::Alliance]);
    let from = |tab, observing, guildless| available_tab(tab, gate(observing, guildless));
    assert_eq!(from(ChatTab::Guild, false, false), ChatTab::Guild);
    assert_eq!(from(ChatTab::Guild, false, true), ChatTab::All);
    assert_eq!(from(ChatTab::All, true, false), ChatTab::Alliance);
    assert_eq!(from(ChatTab::Trade, true, true), ChatTab::Party);
    assert_eq!(from(ChatTab::Whisper, true, true), ChatTab::Whisper);
}

// --- composition ----------------------------------------------

fn coded_head(s: &CodedString) -> (u32, &[Param]) {
    match s.pieces.as_slice() {
        [Piece::Coded(c)] => (c.id, c.params.as_slice()),
        other => panic!("one coded piece, got {}", other.len()),
    }
}

#[test]
fn a_system_line_is_its_text_and_type_13_is_quoted_whole() {
    let body = literal_body("hi");
    let line = compose(CommType::Global, &Sender::System, &body, None, false).unwrap();
    let mut want = body.units().to_vec();
    want.push(0);
    assert_eq!(line, want, "94: no wrapper");
    let line = compose(CommType::Advisory, &Sender::System, &body, None, false).unwrap();
    let s = parsed(&line);
    assert_eq!(s.pieces.len(), 2, "the encode concat (0xe188, text)");
    assert!(
        matches!(&s.pieces[0], Piece::Coded(c) if c.id == template::QUOTE && c.params.is_empty())
    );
}

#[test]
fn player_lines_wrap_the_body_in_the_clients_template() {
    let body = literal_body("hello");
    let name = ChatUnits::from_wire(units("Ab Cd"));
    // 97: 0x66b(7 name, 11 text).
    let line = compose(
        CommType::All,
        &Sender::PlayerSlot(3),
        &body,
        Some(&name),
        false,
    )
    .unwrap();
    let s = parsed(&line);
    let (id, params) = coded_head(&s);
    assert_eq!(id, template::PLAYER);
    assert!(matches!(&params[0], Param::Literal { slot: 7, text } if *text == units("Ab Cd")));
    assert!(matches!(&params[1], Param::Segment { slot: 8, .. }));
    // 96 with a tag: 0x66b(10 0x813(7 name, 8 tag), 11 text).
    let ext = Sender::External {
        name: name.clone(),
        guild_tag: ChatUnits::from_wire(units("TAG")),
    };
    let s = parsed(&compose(CommType::Guild, &ext, &body, None, false).unwrap());
    let (id, params) = coded_head(&s);
    assert_eq!(id, template::PLAYER);
    let Param::Segment { slot: 7, inner } = &params[0] else {
        panic!("a name segment");
    };
    assert_eq!(coded_head(inner).0, template::NAME_TAG);
    // 96 without a tag: 0x66b(7 name, 11 text).
    let ext = Sender::External {
        name,
        guild_tag: ChatUnits::default(),
    };
    let s = parsed(&compose(CommType::Guild, &ext, &body, None, false).unwrap());
    assert!(matches!(
        &coded_head(&s).1[0],
        Param::Literal { slot: 7, .. }
    ));
    // 95: the coded name as a segment.
    let agent = Sender::Agent {
        name: literal_body("Npc"),
    };
    let s = parsed(&compose(CommType::All, &agent, &body, None, false).unwrap());
    assert!(matches!(
        &coded_head(&s).1[0],
        Param::Segment { slot: 7, .. }
    ));
}

#[test]
fn a_player_line_picks_ally_or_observer_templates() {
    use line::player_template;
    assert_eq!(player_template(CommType::Allies, false), template::ALLY);
    assert_eq!(player_template(CommType::Allies, true), template::ALLY);
    assert_eq!(player_template(CommType::Group, true), template::OBSERVER);
    assert_eq!(player_template(CommType::Group, false), template::PLAYER);
    assert_eq!(player_template(CommType::All, true), template::PLAYER);
}

/// Malformed coded text, built from the grammar: each is dropped whole as
/// `Invalid(Body)`.
#[test]
fn malformed_bodies_are_dropped_by_category() {
    let mut deep = Vec::new();
    for _ in 0..=eden_text::MAX_NESTING_DEPTH {
        deep.extend([0x108, 0x10A]);
    }
    deep.extend([0x108, 0x107, 0x41, 0x1]);
    deep.extend(std::iter::repeat_n(0x1, 66));
    let cases: [Vec<u16>; 6] = [
        vec![],                             // nothing
        vec![0x41, 0x42],                   // a literal lead, not a value word
        vec![0x108, 0x107, 0x41],           // an unterminated literal
        vec![0x108, 0x107, 0x5, 0x1],       // a control unit in a literal
        vec![0x108, 0x107, 0x41, 0x1, 0x1], // a segment closed past its end
        deep,                               // past the nesting cap
    ];
    let mut model = ChatModel::new();
    let mut sink = Sink::default();
    for (i, text) in cases.into_iter().enumerate() {
        let got = model.receive(
            &incoming(3, Sender::System, ChatUnits::from_wire(text)),
            &mut sink,
        );
        assert_eq!(got, Err(Dropped::Invalid(Part::Body)), "case {i}");
    }
    assert_eq!(model.dropped().invalid, 6);
    assert!(sink.kept.is_empty() && model.lines().len() == 0);
}

#[test]
fn bad_names_unknown_channels_and_long_parts_are_dropped() {
    let mut model = ChatModel::new();
    let mut sink = Sink::default();
    let body = literal_body("x");
    let bad_name = Sender::Agent {
        name: ChatUnits::from_wire(vec![0x41]),
    };
    let control_in_name = Sender::External {
        name: ChatUnits::from_wire(vec![0x41, 0x2]),
        guild_tag: ChatUnits::default(),
    };
    let long_name = Sender::External {
        name: ChatUnits::from_wire(vec![0x41; MAX_NAME_UNITS + 1]),
        guild_tag: ChatUnits::default(),
    };
    let long_tag = Sender::External {
        name: ChatUnits::from_wire(units("A")),
        guild_tag: ChatUnits::from_wire(vec![0x41; MAX_TAG_UNITS + 1]),
    };
    let long_body = ChatUnits::from_wire(vec![0x41; MAX_BODY_UNITS + 1]);
    let mut drop =
        |channel, sender, text| model.receive(&incoming(channel, sender, text), &mut sink);
    assert_eq!(
        drop(3, bad_name, body.clone()),
        Err(Dropped::Invalid(Part::Name))
    );
    assert_eq!(
        drop(3, control_in_name, body.clone()),
        Err(Dropped::Invalid(Part::Composed))
    );
    assert_eq!(
        drop(15, Sender::System, body.clone()),
        Err(Dropped::UnknownChannel)
    );
    assert_eq!(drop(3, long_name, body.clone()), Err(Dropped::TooLong));
    assert_eq!(drop(3, long_tag, body.clone()), Err(Dropped::TooLong));
    assert_eq!(drop(3, Sender::System, long_body), Err(Dropped::TooLong));
    let d = model.dropped();
    assert_eq!((d.invalid, d.unknown_channel, d.too_long), (2, 1, 3));
}

#[test]
fn the_ignore_list_drops_on_receipt_except_the_system() {
    let mut model = ChatModel::new();
    let mut sink = Sink::default();
    let name = ChatUnits::from_wire(units("Ab Cd"));
    model.ignores_mut().add(name.clone());
    model.set_player(4, name.clone());
    let body = literal_body("x");
    let ext = Sender::External {
        name,
        guild_tag: ChatUnits::default(),
    };
    for sender in [ext, Sender::PlayerSlot(4), Sender::Slot(4)] {
        assert_eq!(
            model.receive(&incoming(3, sender, body.clone()), &mut sink),
            Err(Dropped::Ignored)
        );
    }
    assert!(
        model
            .receive(&incoming(10, Sender::System, body.clone()), &mut sink)
            .is_ok()
    );
    // Slot 4 is another player's: its lines come through again.
    model.set_player(4, ChatUnits::from_wire(units("Ef Gh")));
    assert!(
        model
            .receive(&incoming(3, Sender::PlayerSlot(4), body), &mut sink)
            .is_ok()
    );
    assert_eq!(model.dropped().ignored, 3);
}

#[test]
fn the_log_keeps_512_rows_and_releases_the_oldest() {
    let mut model = ChatModel::new();
    let mut sink = Sink::default();
    let body = literal_body("x");
    for _ in 0..600 {
        model
            .receive(&incoming(3, Sender::System, body.clone()), &mut sink)
            .unwrap();
    }
    assert_eq!(model.lines().len(), CHAT_LOG_SIZE);
    assert_eq!(
        sink.kept.len(),
        CHAT_LOG_SIZE,
        "service holds only live rows"
    );
    assert_eq!(sink.released.len(), 600 - CHAT_LOG_SIZE);
    assert_eq!(sink.released[0], WireHandle(0), "oldest first");
    assert_eq!(model.lines().next().map(|l| l.seq), Some(88));
    model.clear(&mut sink);
    assert!(sink.kept.is_empty() && model.lines().len() == 0);
}

#[test]
fn a_filtered_channel_is_hidden_not_removed() {
    let mut model = ChatModel::new();
    let mut sink = Sink::default();
    for channel in [3, 12, 3] {
        model
            .receive(
                &incoming(channel, Sender::System, literal_body("x")),
                &mut sink,
            )
            .unwrap();
    }
    model.set_filtered(CommType::All, true);
    assert_eq!(model.shown().count(), 1);
    assert_eq!(model.lines().len(), 3);
    model.set_filtered(CommType::All, false);
    assert_eq!(model.shown().count(), 3);
}

/// GWToolbox's `block_messages_from_inactive_channels`: with
/// it on, a line on a filtered channel is dropped on receipt (Allies by
/// Group's box, `ShouldBlockByChannel`), another channel's kept; off, the
/// filtered line is kept hidden. Fails when Allies does not share Group's flag.
#[test]
fn inactive_channels_are_blocked_with_the_switch() {
    let mut model = ChatModel::new();
    let mut sink = Sink::default();
    model.set_filtered(CommType::Group, true);
    model.set_block_inactive(true);
    let mut send = |model: &mut ChatModel, channel| {
        model.receive(
            &incoming(channel, Sender::System, literal_body("x")),
            &mut sink,
        )
    };
    assert_eq!(send(&mut model, 11), Err(Dropped::Inactive), "Group");
    assert_eq!(send(&mut model, 1), Err(Dropped::Inactive), "Allies");
    assert!(send(&mut model, 3).is_ok(), "All stays");
    assert_eq!(model.dropped().inactive, 2);
    model.set_block_inactive(false);
    assert!(send(&mut model, 11).is_ok(), "off: kept, hidden");
    assert_eq!((model.lines().len(), model.shown().count()), (2, 1));
}

#[test]
fn a_player_table_is_bounded() {
    let mut model = ChatModel::new();
    for slot in 0..u16::try_from(MAX_PLAYER_NAMES + 10).unwrap() {
        model.set_player(slot, ChatUnits::from_wire(units("A")));
    }
    model.set_player(1, ChatUnits::from_wire(vec![0x41; MAX_NAME_UNITS + 1]));
    assert!(format!("{model:?}").contains(&format!("players: {MAX_PLAYER_NAMES}")));
}

// --- redaction and the no-logging rule --------

#[test]
fn the_chat_module_never_names_the_logging_crate() {
    let forbidden = [
        ["tra", "cing"].concat(),
        ["print", "ln!"].concat(),
        ["dbg", "!"].concat(),
        ["log", "::"].concat(),
    ];
    for (file, source) in [
        ("chat.rs", include_str!("../chat.rs")),
        ("channel.rs", include_str!("channel.rs")),
        ("line.rs", include_str!("line.rs")),
        ("units.rs", include_str!("units.rs")),
    ] {
        for line in source.lines() {
            if line.trim_start().starts_with("//") {
                continue;
            }
            for needle in &forbidden {
                assert!(!line.contains(needle.as_str()), "{file} names {needle}");
            }
        }
    }
}

#[test]
fn no_debug_carries_a_name_or_a_body() {
    let mut model = ChatModel::new();
    let mut sink = Sink::default();
    let name = ChatUnits::from_wire(units(SENTINEL));
    model.set_player(1, name.clone());
    model
        .ignores_mut()
        .add(ChatUnits::from_wire(units("Other")));
    let msg = incoming(
        3,
        Sender::External {
            name: name.clone(),
            guild_tag: ChatUnits::from_wire(units("Zq9")),
        },
        literal_body(SENTINEL),
    );
    let mut line = model.receive(&msg, &mut sink).unwrap();
    // The wall-clock stamp's digits would hold the length's.
    line.received = 0;
    let bad = incoming(3, Sender::System, ChatUnits::from_wire(units(SENTINEL)));
    let err = model.receive(&bad, &mut sink).unwrap_err();
    let wire = WireText::from_wire(sink.kept[&line.handle].clone());
    let len = SENTINEL.len().to_string();
    for shown in [
        format!("{msg:?}"),
        format!("{model:?}"),
        format!("{line:?}"),
        format!("{err:?}"),
        format!("{wire:?}"),
        format!("{:?}", model.ignores_mut()),
    ] {
        assert!(
            !shown.contains(SENTINEL) && !shown.contains("Zq9"),
            "{shown}"
        );
        assert!(!shown.contains(&len), "{shown}");
    }
}

// --- end to end through the string service --------------------------

/// Retail's strings per text file.
const SPF: u32 = 1024;
/// Files per language: enough for `0xe188`.
const FILES: u32 = 64;

/// One text file: `SPF` records, `records` raw UTF-16 at their index, the
/// rest absent; trailer `[language, index]`.
fn text_file(index: u8, records: &[(u32, &str)]) -> Vec<u8> {
    let mut out = Vec::new();
    for i in 0..SPF {
        let payload: Vec<u8> = records
            .iter()
            .find(|(at, _)| at % SPF == i)
            .map_or_default(|(_, s)| s.encode_utf16().flat_map(u16::to_le_bytes).collect());
        out.extend_from_slice(&u16::try_from(6 + payload.len()).unwrap().to_le_bytes());
        out.extend_from_slice(&[0, 0, 16, 0]);
        out.extend_from_slice(&payload);
    }
    out.extend_from_slice(&[0, index]);
    out
}

/// The client's chat templates, verbatim, plus the
/// literal wrapper `0x8`.
struct Templates(HashMap<u32, Vec<u8>>);

impl Templates {
    fn new() -> Self {
        let all: [(u32, &str); 7] = [
            (0x8, "%str1%"),
            // The player name wrapper (stand-in text).
            (crate::agent_text::names::PLAYER_NAME_TEMPLATE, "%str1%"),
            // An invented server template naming two players.
            (SERVER_TWO_PLAYERS, "%str1% waves at %str2%."),
            (template::PLAYER, "<a=1>%str1%</a>: <quote>%str2%"),
            (template::NAME_TAG, "%str1% [%str2%]"),
            (template::QUOTE, "<quote>%str1%"),
            (template::ALLY, "<a=1>%str1%</a> (Ally): <quote>%str2%"),
        ];
        let mut files: HashMap<u32, Vec<(u32, &str)>> = HashMap::new();
        for (id, text) in all {
            files.entry(id / SPF).or_default().push((id, text));
        }
        Self(
            files
                .into_iter()
                .map(|(f, recs)| (f, text_file(u8::try_from(f).unwrap(), &recs)))
                .collect(),
        )
    }
}

impl TextFiles for Templates {
    fn file(&self, language: Language, file_index: u32) -> Result<Option<Vec<u8>>, NotServed> {
        Ok((language == Language::ENGLISH)
            .then(|| self.0.get(&file_index).cloned())
            .flatten())
    }
}

fn service() -> StringService {
    StringService::spawn(
        Templates::new(),
        SPF,
        FILES,
        Language::ENGLISH,
        vec![Language::ENGLISH],
    )
    .expect("a thread")
}

fn resolve(s: &mut StringService, key: StringKey) -> Result<std::sync::Arc<UiText>, StringError> {
    s.request(key);
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(l) = s.poll().into_iter().find(|l| l.key == key) {
            return l.result;
        }
        assert!(Instant::now() < deadline, "never landed");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Runs as text, a slot as `{n}`.
fn shape(t: &UiText) -> String {
    t.rich()
        .runs
        .iter()
        .map(|r| match &r.content {
            RunContent::Text(c) => c.iter().collect::<String>(),
            RunContent::Slot(n) => format!("{{{n}}}"),
        })
        .collect()
}

/// End to end: the template is markup (the name is an anchor),
/// the player's text is a slot, so `<c=#ff0000>` arrives as characters.
#[test]
fn a_player_line_resolves_with_the_name_and_body_in_literal_slots() {
    let mut s = service();
    let mut model = ChatModel::new();
    model.set_player(2, ChatUnits::from_wire(units("Ab Cd")));
    let line = model
        .receive(
            &incoming(3, Sender::PlayerSlot(2), literal_body("<c=#ff0000>x")),
            &mut s,
        )
        .unwrap();
    let t = resolve(&mut s, line.key()).expect("resolves");
    assert_eq!(shape(&t), "{0}: {1}");
    assert_eq!(
        t.params(),
        [
            ParamText::expected("Ab Cd"),
            ParamText::expected("<c=#ff0000>x")
        ]
    );
    let slot = |n: u8| {
        t.rich()
            .runs
            .iter()
            .find(|r| r.content == RunContent::Slot(n))
            .expect("a slot run")
    };
    assert!(slot(0).style.anchor.is_some(), "the name is the anchor");
    assert_eq!(slot(1).style.anchor, None);
    assert_eq!(slot(1).style.colour, None, "no tag applied");
    assert_eq!(format!("{t:?}"), "UiText { .. }");
    assert_eq!(format!("{:?}", t.params()[0]), "ParamText([redacted])");
    // A guild line: Name [TAG] inside the anchor.
    let ext = Sender::External {
        name: ChatUnits::from_wire(units("Ef")),
        guild_tag: ChatUnits::from_wire(units("GH")),
    };
    let line = model
        .receive(&incoming(9, ext, literal_body("y")), &mut s)
        .unwrap();
    let t = resolve(&mut s, line.key()).expect("resolves");
    assert_eq!(shape(&t), "{0} [{1}]: {2}");
    // Type 13 is quoted whole; its server text is a slot too.
    let line = model
        .receive(&incoming(13, Sender::System, literal_body("<b>z")), &mut s)
        .unwrap();
    assert_eq!(shape(&resolve(&mut s, line.key()).unwrap()), "{0}");
}

/// A wire literal holding U+FDD0..U+FDD2 stays text in its slot, never a
/// `%strN%` slot of its own.
#[test]
fn a_slot_marker_unit_on_the_wire_stays_text() {
    let mut s = service();
    let mut model = ChatModel::new();
    let line = model
        .receive(
            &incoming(10, Sender::System, literal_body("a\u{FDD0}\u{FDD1}b")),
            &mut s,
        )
        .unwrap();
    let t = resolve(&mut s, line.key()).unwrap();
    assert_eq!(shape(&t), "{0}");
    assert_eq!(t.params(), [ParamText::expected("a\u{FDD0}\u{FDD1}b")]);
}

/// An invented `94` template whose `%str1%`/`%str2%` the server fills with
/// player slots (`0x10D`/`0x10E`).
const SERVER_TWO_PLAYERS: u32 = 0x777;

/// `94`: the affix name encoding names the slots from the player table (`89`);
/// a slot with no row reads empty.
#[test]
fn a_system_line_names_its_slot_players() {
    let mut s = service();
    let mut model = ChatModel::new();
    model.set_player(6, ChatUnits::from_wire(units("Ab Cd")));
    let mut text = eden_text::encode_u32(SERVER_TWO_PLAYERS);
    text.push(0x10D);
    text.extend(eden_text::encode_u32(6));
    text.push(0x10E);
    text.extend(eden_text::encode_u32(9));
    let line = model
        .receive(
            &incoming(6, Sender::Slot(6), ChatUnits::from_wire(text)),
            &mut s,
        )
        .unwrap();
    let t = resolve(&mut s, line.key()).expect("resolves");
    // The empty literal fills `%str2%` with nothing (no slot run).
    assert_eq!(shape(&t), "{0} waves at .");
    assert_eq!(t.params()[0], ParamText::expected("Ab Cd"));
}

/// A released line is gone from the service; a wire string naming an id the
/// table lacks fails with its kind and no text.
#[test]
fn release_ends_retention_and_failures_carry_no_text() {
    let mut s = service();
    let mut model = ChatModel::new();
    let line = model
        .receive(
            &incoming(10, Sender::System, literal_body(SENTINEL)),
            &mut s,
        )
        .unwrap();
    assert_eq!(s.wires(), 1);
    model.clear(&mut s);
    assert_eq!(s.wires(), 0);
    s.request(line.key());
    std::thread::sleep(Duration::from_millis(20));
    assert!(s.poll().is_empty(), "a released handle resolves nothing");
    // Id 7 (value word 0x107), absent from the fixture, with a literal %str1%.
    let mut absent = vec![0x107, 0x107];
    absent.extend(units(SENTINEL));
    absent.extend([0x1]);
    let line = model
        .receive(
            &incoming(10, Sender::System, ChatUnits::from_wire(absent)),
            &mut s,
        )
        .unwrap();
    let err = resolve(&mut s, line.key()).unwrap_err();
    assert_eq!(err, StringError::Absent);
    for shown in [format!("{err}"), format!("{err:?}"), format!("{s:?}")] {
        assert!(!shown.contains(SENTINEL), "{shown}");
    }
}

/// The log's whisper sound: a sender sounds once, then not again until quiet
/// for 180 s; each whisper refreshes its time.
#[test]
fn a_whisper_sounds_once_per_quiet_sender() {
    let mut model = ChatModel::new();
    let a = ChatUnits::from_wire(units("Ab Cd"));
    let b = ChatUnits::from_wire(units("Ef Gh"));
    assert!(model.whisper_heard(&a, 1_000));
    assert!(!model.whisper_heard(&a, 1_000 + WHISPER_SOUND_QUIET_MS - 1));
    assert!(model.whisper_heard(&b, 2_000));
    // `a` was refreshed just above: still quiet 180 s after its first.
    assert!(!model.whisper_heard(&a, 1_000 + WHISPER_SOUND_QUIET_MS + 10));
    let last = 1_000 + WHISPER_SOUND_QUIET_MS + 10;
    assert!(model.whisper_heard(&a, last + WHISPER_SOUND_QUIET_MS));
}

/// The received whisper queues [`WHISPER_SOUND`]; other channels and a
/// repeat within the window do not.
#[test]
fn a_received_whisper_queues_the_sound() {
    let mut model = ChatModel::new();
    let mut sink = Sink::default();
    let ext = || Sender::External {
        name: ChatUnits::from_wire(units("Ab Cd")),
        guild_tag: ChatUnits::default(),
    };
    let whisper = CommType::Whisper.wire();
    let guild = CommType::Guild.wire();
    assert!(
        model
            .receive(&incoming(guild, ext(), literal_body("x")), &mut sink)
            .is_ok()
    );
    assert_eq!(model.take_sounds(), Vec::<u32>::new());
    for _ in 0..2 {
        assert!(
            model
                .receive(&incoming(whisper, ext(), literal_body("x")), &mut sink)
                .is_ok()
        );
    }
    assert_eq!(model.take_sounds(), [WHISPER_SOUND]);
}

/// `AtoC 12`: the composed `0x66d` line lands on Chat channel 14 with the sound
/// once per quiet sender; a line the grammar refuses and an overlong name are
/// dropped by category.
#[test]
fn an_account_whisper_lands_with_its_sound() {
    use crate::friends::whisper::{IncomingWhisper, line};
    let mut model = ChatModel::new();
    let mut sink = Sink::default();
    let w = IncomingWhisper {
        sender: units("Ab Cd"),
        text: units("hi"),
    };
    let sender = ChatUnits::from_wire(w.sender.clone());
    let composed = line(&w).expect("a whisper line");
    for _ in 0..2 {
        let row = model
            .receive_whisper(&sender, composed.clone(), &mut sink)
            .expect("kept");
        assert_eq!(row.comm, CommType::Whisper);
        assert_eq!(sink.kept[&row.handle], composed);
    }
    assert_eq!(model.take_sounds(), [WHISPER_SOUND]);
    assert_eq!(
        model.receive_whisper(&sender, vec![0x108], &mut sink),
        Err(Dropped::Invalid(Part::Composed))
    );
    let long = ChatUnits::from_wire(vec![u16::from(b'a'); MAX_NAME_UNITS + 1]);
    assert_eq!(
        model.receive_whisper(&long, composed, &mut sink),
        Err(Dropped::TooLong)
    );
    let d = model.dropped();
    assert_eq!((d.invalid, d.too_long), (1, 1));
}

/// The ignore list follows the friend table's copy: a replaced list drops
/// only its new names.
#[test]
fn a_replaced_ignore_list_drops_only_its_names() {
    let mut model = ChatModel::new();
    let mut sink = Sink::default();
    let ext = |n: &str| Sender::External {
        name: ChatUnits::from_wire(units(n)),
        guild_tag: ChatUnits::default(),
    };
    model
        .ignores_mut()
        .replace([ChatUnits::from_wire(units("Ab Cd"))]);
    assert_eq!(
        model.receive(&incoming(3, ext("Ab Cd"), literal_body("x")), &mut sink),
        Err(Dropped::Ignored)
    );
    model
        .ignores_mut()
        .replace([ChatUnits::from_wire(units("Ef Gh"))]);
    assert!(
        model
            .receive(&incoming(3, ext("Ab Cd"), literal_body("x")), &mut sink)
            .is_ok()
    );
    assert_eq!(
        model.receive(&incoming(3, ext("Ef Gh"), literal_body("x")), &mut sink),
        Err(Dropped::Ignored)
    );
}
