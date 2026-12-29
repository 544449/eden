//! The waiting clock: which tournament, what it says and its buttons.

#![allow(clippy::expect_used, clippy::indexing_slicing)]

use super::super::{ENTRY_VALUES, TournBook, TournEntry, TournUpdate, use_test_tickets};
use super::*;

/// A guild tournament (its name, the server's now, its next change and its
/// state) on round 2 of 5.
fn record(id: u32, left: u32, state: u32) -> TournUpdate {
    let mut values = [0; ENTRY_VALUES];
    (values[0], values[1], values[21]) = (KIND_GUILDS, 0x7100, state);
    (values[3], values[6]) = (1000, 1000_u32.saturating_add(left));
    (values[9], values[11]) = (2, 5);
    TournUpdate::Entry(TournEntry { id, values })
}

fn part(id: u32, state: u8) -> TournUpdate {
    TournUpdate::TakesPart {
        id,
        group: 1,
        update: false,
        state,
        name: "Others".encode_utf16().collect(),
    }
}

const HALL: WaitFacts = WaitFacts {
    map_type: Some(GUILD_HALL),
    entering: false,
    may_cancel: true,
};

fn starts_with(w: &Waiting, id: u32) -> bool {
    w.text.starts_with(&eden_text::encode_u32(id))
}

/// Taking part, the clock counts from the record's arrival, never under 0,
/// and only in the guild hall. Fails when the map is not asked for or the
/// arrival's time is not kept.
#[test]
fn a_registered_party_waits_in_its_guild_hall() {
    use_test_tickets();
    let mut book = TournBook::default();
    book.set_now(10_000);
    book.apply(record(3, 90, STATE_REGISTRATION));
    assert_eq!(book.waiting(&HALL), None, "not taking part");
    book.apply(part(3, 4));
    book.set_now(40_500);
    let w = book.waiting(&HALL).expect("the clock");
    assert_eq!((w.id, w.seconds, w.enter, w.cancel), (3, 60, false, false));
    assert!(starts_with(&w, REGISTRATION));
    book.set_now(200_000);
    assert_eq!(book.waiting(&HALL).expect("the clock").seconds, 0);
    for map_type in [None, Some(HERO_BATTLES), Some(10)] {
        assert_eq!(book.waiting(&WaitFacts { map_type, ..HALL }), None);
    }
    book.apply(part(3, 5));
    assert_eq!(book.waiting(&HALL), None, "a state without a clock");
}

/// Before a match: "Enter" until the party enters, then Cancel for who leads
/// the wait; a match against a known side has neither. Fails when Enter shows
/// while entering.
#[test]
fn a_match_to_come_is_entered_then_cancelled() {
    let mut book = TournBook::default();
    book.apply(record(3, 90, STATE_MATCH));
    book.apply(part(3, 4));
    let shown = |book: &TournBook, facts| {
        let w = book.waiting(&facts).expect("the clock");
        let text = [PAIRED, TO_ENTER, ENTERED, ROUND]
            .into_iter()
            .find(|&id| starts_with(&w, id));
        (text, w.enter, w.cancel)
    };
    assert_eq!(shown(&book, HALL), (Some(TO_ENTER), true, false));
    let entering = WaitFacts {
        entering: true,
        ..HALL
    };
    assert_eq!(shown(&book, entering), (Some(ENTERED), false, true));
    let member = WaitFacts {
        may_cancel: false,
        ..entering
    };
    assert_eq!(shown(&book, member), (Some(ENTERED), false, false));
    book.apply(part(3, PART_PAIRED));
    assert_eq!(shown(&book, HALL), (Some(PAIRED), false, false));
    book.apply(record(3, 90, STATE_ROUND));
    assert_eq!(shown(&book, HALL), (Some(ROUND), false, false));
    book.apply(record(3, 90, 4));
    assert_eq!(book.waiting(&HALL), None, "the end has no clock");
}

/// Of several tournaments the one that ends first. Fails when the last one is
/// kept.
#[test]
fn the_first_to_end_is_shown() {
    let mut book = TournBook::default();
    for (id, left) in [(3, 90), (4, 30), (5, 60)] {
        book.apply(record(id, left, STATE_ROUND));
        book.apply(part(id, 4));
    }
    assert_eq!(book.waiting(&HALL).map(|w| w.id), Some(4));
    book.apply(TournUpdate::LeavesOff { id: 4, group: 0 });
    assert_eq!(book.waiting(&HALL).map(|w| w.id), Some(5));
}
