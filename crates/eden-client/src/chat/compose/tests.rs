//! The send side's composition on synthetic text.
//! Offline: nothing here reaches a connection.

#![allow(clippy::unwrap_used, clippy::panic, reason = "test fixtures")]

use super::*;

fn u(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

fn sent(out: Result<Outgoing, ComposeError>) -> (u32, String) {
    match out.unwrap() {
        Outgoing::Send { agent, text } => (agent, String::from_utf16(&text).unwrap()),
        Outgoing::Local(c) => panic!("local {c:?}"),
    }
}

#[test]
fn each_tab_prefixes_its_designator() {
    let want = [
        (ChatTab::All, "!hi"),
        (ChatTab::Alliance, "%hi"),
        (ChatTab::Guild, "@hi"),
        (ChatTab::Party, "#hi"),
        (ChatTab::Trade, "$hi"),
        (ChatTab::Whisper, "\"Ab Cd,hi"),
    ];
    for (tab, line) in want {
        assert_eq!(
            sent(compose(tab, &u("hi"), &u("Ab Cd"), None)).1,
            line,
            "{tab:?}"
        );
    }
}

#[test]
fn the_seven_bypass_characters_are_sent_verbatim() {
    for c in ['!', '"', '#', '$', '%', '/', '@'] {
        let typed = format!("{c}x y");
        for tab in [ChatTab::All, ChatTab::Whisper] {
            assert_eq!(sent(compose(tab, &u(&typed), &u("N"), None)).1, typed);
        }
    }
    // Any other first character is prefixed.
    assert_eq!(sent(compose(ChatTab::Trade, &u("&x"), &[], None)).1, "$&x");
}

/// `/stuck` is a server command: neither client token table holds it,
/// so it goes out as typed, on any tab,
/// with the manual selection (`CtoS 100`).
#[test]
fn stuck_is_sent_to_the_server_as_typed() {
    for tab in [ChatTab::All, ChatTab::Party, ChatTab::Whisper] {
        assert_eq!(
            sent(compose(tab, &u("/stuck"), &u("N"), Some(3))),
            (3, String::from("/stuck"))
        );
    }
    assert_eq!(local_command(&u("/stuck"), ChatTab::All), None);
}

#[test]
fn only_a_slash_line_carries_the_selected_agent() {
    assert_eq!(sent(compose(ChatTab::All, &u("/age"), &[], Some(7))).0, 7);
    assert_eq!(sent(compose(ChatTab::All, &u("/age"), &[], None)).0, 0);
    assert_eq!(sent(compose(ChatTab::All, &u("hi"), &[], Some(7))).0, 0);
    assert_eq!(sent(compose(ChatTab::All, &u("!hi"), &[], Some(7))).0, 0);
}

#[test]
fn the_three_local_commands_and_their_rules() {
    let local = |typed: &str, tab| local_command(&u(typed), tab);
    assert_eq!(local("/wiki", ChatTab::All), Some(LocalCommand::Wiki));
    assert_eq!(local("/wiki gw", ChatTab::All), Some(LocalCommand::Wiki));
    assert_eq!(local("/help", ChatTab::Trade), Some(LocalCommand::Help));
    assert_eq!(local("/hilfe   x", ChatTab::All), Some(LocalCommand::Help));
    assert_eq!(local("/ヘルプ", ChatTab::All), Some(LocalCommand::Help));
    // /report: only empty, only on the whisper tab; else it is a server line.
    assert_eq!(
        local("/report", ChatTab::Whisper),
        Some(LocalCommand::Report)
    );
    assert_eq!(
        local("/report   ", ChatTab::Whisper),
        Some(LocalCommand::Report)
    );
    assert_eq!(local("/report x", ChatTab::Whisper), None);
    assert_eq!(local("/report", ChatTab::All), None);
    // Not commands: no slash, an unknown token, a token cut at a space only.
    assert_eq!(local("help", ChatTab::All), None);
    assert_eq!(local("/age", ChatTab::All), None);
    assert_eq!(local("/helpx", ChatTab::All), None);
    assert_eq!(
        local("/help\tx", ChatTab::All),
        None,
        "only U+0020 cuts a token"
    );
    // A wiki line never reaches the wire.
    assert_eq!(
        compose(ChatTab::All, &u("/wiki x"), &[], Some(1)),
        Ok(Outgoing::Local(LocalCommand::Wiki))
    );
}

#[test]
fn a_token_past_the_buffer_cannot_match() {
    let mut long = String::from("/help");
    long.push_str(&"p".repeat(TOKEN_MAX_UNITS));
    assert_eq!(local_command(&u(&long), ChatTab::All), None);
}

#[test]
fn the_caps_are_the_clients_exactly() {
    let n = |len: usize| vec![u16::from(b'a'); len];
    // Off the whisper tab: 121 units fit, 122 do not.
    assert!(compose(ChatTab::All, &n(INPUT_MAX_UNITS), &[], None).is_ok());
    assert_eq!(
        compose(ChatTab::All, &n(INPUT_MAX_UNITS + 1), &[], None),
        Err(ComposeError::TooLong)
    );
    // On it: 120 less the name.
    let name = n(5);
    assert!(
        compose(
            ChatTab::Whisper,
            &n(WHISPER_INPUT_MAX_UNITS - 5),
            &name,
            None
        )
        .is_ok()
    );
    assert_eq!(
        compose(
            ChatTab::Whisper,
            &n(WHISPER_INPUT_MAX_UNITS - 4),
            &name,
            None
        ),
        Err(ComposeError::TooLong)
    );
    assert_eq!(
        compose(ChatTab::Whisper, &n(1), &n(NAME_MAX_UNITS + 1), None),
        Err(ComposeError::TooLong)
    );
    assert_eq!(
        compose(ChatTab::All, &[], &[], None),
        Err(ComposeError::Empty)
    );
    // The composed line always fits CtoS 100's field under the input caps.
    let longest = compose(
        ChatTab::Whisper,
        &n(WHISPER_INPUT_MAX_UNITS - 20),
        &n(20),
        None,
    );
    let Ok(Outgoing::Send { text, .. }) = longest else {
        panic!("sends");
    };
    assert!(text.len() < WIRE_MAX_UNITS);
}

#[test]
fn outgoing_debug_holds_no_text() {
    let out = compose(ChatTab::Whisper, &u("Zq9body"), &u("Zq9name"), None).unwrap();
    let shown = format!("{out:?} {:?}", ComposeError::TooLong);
    assert!(!shown.contains("Zq9"), "{shown}");
}

/// **`/armory` NEVER GOES OUT** (OURS, the Armory's command): on every tab,
/// with or without arguments, it composes to a local command, not a
/// `CtoS 100`; `/armoryx` is an ordinary server line. Fails when the token is
/// dropped from `local_command` (the line is sent).
#[test]
fn the_armory_command_is_local() {
    for tab in [
        ChatTab::All,
        ChatTab::Party,
        ChatTab::Whisper,
        ChatTab::Guild,
    ] {
        for typed in ["/armory", "/armory reset", "/armory \"Obsidian Helm\" 2 3"] {
            assert_eq!(
                compose(tab, &u(typed), &u("Ab"), Some(7)),
                Ok(Outgoing::Local(LocalCommand::Armory)),
                "{typed}"
            );
        }
    }
    assert_eq!(local_command(&u("/armoryx"), ChatTab::All), None);
}
