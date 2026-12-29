//! The content and author filters against
//! `ChatFilter.cpp`'s.

use super::*;
use crate::chat::CommType;

fn rows(words: &[&str]) -> Vec<crate::qol::lists::Row> {
    words.iter().map(|&w| vec![w.to_owned()]).collect()
}

/// A player's message `text` (`\x108\x107 text \x1`).
fn said(text: &str) -> Vec<u16> {
    let mut m = PLAYER_MESSAGE.to_vec();
    m.extend(text.encode_utf16());
    m.push(eden_text::TERM_INTERMEDIATE);
    m
}

fn u(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

const ON: ContentPrefs = ContentPrefs {
    by_content: true,
    local: true,
    guild: false,
    team: false,
    trade: true,
    alliance: false,
    emotes: false,
    by_author: true,
};

/// `ShouldIgnoreByContent`: a player's message in a ticked channel holding
/// a word (any case, diacritics folded) is hidden; an unticked channel, a
/// coded (non-player) message, or the switch off never. Fails when the channel
/// test or the diacritics fold is dropped.
#[test]
fn a_word_hides_a_players_message_in_a_ticked_channel() {
    let f = ContentFilter::new(ON, &rows(&["WTS", "cafe"]), &[]);
    let all = CommType::All as u8;
    assert!(f.blocks(&said("wts ecto"), all, None));
    assert!(f.blocks(&said("Le Café"), all, None), "é is e");
    assert!(f.blocks(&said("nice CAFE"), CommType::Trade as u8, None));
    assert!(
        !f.blocks(&said("wts ecto"), CommType::Guild as u8, None),
        "unticked"
    );
    assert!(!f.blocks(&said("hello"), all, None));
    assert!(!f.blocks(&[0x7c3e, 0x1], all, None), "a coded message");
    let off = ContentFilter::new(
        ContentPrefs {
            by_content: false,
            ..ON
        },
        &rows(&["wts"]),
        &[],
    );
    assert!(!off.blocks(&said("wts"), all, None));
}

/// `IsAuthorBlocked`: the sender's name, sanitised (`[...]`, `(...)` and
/// the unit before) and folded, equals a listed name; a `0x76b` message's
/// sender segment too; the switch off or another name never. Fails when the
/// sanitise is dropped ("Mo Bro (2)").
#[test]
fn a_listed_player_is_hidden_in_every_channel() {
    let f = ContentFilter::new(ON, &[], &rows(&["Mo Bro", "Ëve"]));
    let guild = CommType::Guild as u8;
    assert!(f.blocks(&said("hi"), guild, Some(&u("mo bro"))));
    assert!(f.blocks(&said("hi"), guild, Some(&u("Mo Bro (2)"))));
    assert!(f.author_blocked(&u("eve")), "Ë folds to E, lowered first");
    assert!(!f.blocks(&said("hi"), guild, Some(&u("Mo"))));
    let mut generic = vec![GENERIC_WITH_SENDER, 0x107];
    generic.extend(u("MO BRO"));
    generic.push(eden_text::TERM_INTERMEDIATE);
    assert!(f.blocks(&generic, guild, None));
    let off = ContentFilter::new(
        ContentPrefs {
            by_author: false,
            ..ON
        },
        &[],
        &rows(&["mo bro"]),
    );
    assert!(!off.author_blocked(&u("mo bro")));
}

/// A pattern row hides a player's message it finds
/// (`regex_search` on the diacritics-folded text, case kept), not one it
/// does not; `^...$` takes the whole message; `/.../i` ignores case; the
/// content switch and the channel still gate it. Fails when the patterns are
/// not searched, or the `i` flag is not read.
#[test]
fn a_pattern_hides_what_it_matches() {
    let trade = CommType::Trade as u8;
    let f = ContentFilter::new(ON, &[], &[]).with_patterns(&rows(&[
        r"^WT[SB] \d+ ecto",
        "/^lf(g|m)$/i",
        "cr[eé]me",
    ]));
    assert!(f.blocks(&said("WTS 250 ecto"), trade, None));
    assert!(!f.blocks(&said("wts 250 ecto"), trade, None), "case kept");
    assert!(!f.blocks(&said("I WTS 250 ecto"), trade, None), "^ anchors");
    assert!(f.blocks(&said("LFG"), trade, None), "the i flag");
    assert!(!f.blocks(&said("LFG now"), trade, None), "$ anchors");
    assert!(
        f.blocks(&said("crème brûlée"), trade, None),
        "folded: è → e"
    );
    assert!(!f.blocks(&said("WTS 250 ecto"), CommType::Guild as u8, None));
    let off = ContentFilter::new(
        ContentPrefs {
            by_content: false,
            ..ON
        },
        &[],
        &[],
    )
    .with_patterns(&rows(&["ecto"]));
    assert!(!off.blocks(&said("ecto"), trade, None));
}

/// A pattern `regex` rejects (a backreference, an unclosed group) or a
/// syntax flag Eden cannot honour is skipped, never a panic, and its error
/// is what the list cell shows; the other rows still work. Fails (a panic) when
/// an invalid row is not skipped.
#[test]
fn a_rejected_pattern_is_skipped_with_its_error() {
    assert_eq!(pattern_error(r"(a)\1"), Some(PatternError::Invalid));
    assert_eq!(pattern_error("(unclosed"), Some(PatternError::Invalid));
    assert_eq!(pattern_error("/abc/b"), Some(PatternError::Syntax('b')));
    assert_eq!(pattern_error("/abc/in"), None, "i and n are fine");
    assert_eq!(pattern_error(""), None);
    assert!(compile_pattern("").expect("empty").is_none());
    assert_eq!(
        pattern_error("a/b"),
        None,
        "no leading slash: the line is the pattern"
    );
    let trade = CommType::Trade as u8;
    let f = ContentFilter::new(ON, &[], &[]).with_patterns(&rows(&["(bad", "good"]));
    assert!(f.blocks(&said("a good one"), trade, None));
    assert!(!f.blocks(&said("(bad"), trade, None));
}
