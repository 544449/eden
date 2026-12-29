//! The battle list, the registration and the senders' refusals.

use super::{
    Battle, BattleChange, BattleUpdate, Battles, ERROR_NOT_LEADER, ERROR_PENDING, ERROR_STATE,
    party_error_text,
};
use crate::auto_tourn::{ENTRY_VALUES, TournBook, TournEntry, TournUpdate};

fn entry(id: u8, kind: u8) -> BattleUpdate {
    of_tournament(id, kind, 0)
}

fn of_tournament(id: u8, kind: u8, tournament: u32) -> BattleUpdate {
    BattleUpdate::Entry {
        battle: Battle {
            id,
            kind,
            name: vec![0x41],
            party_size: 8,
            tournament,
        },
        shown: false,
    }
}

/// Registered: the request, three entries, the list's end, the registration.
fn registered() -> Battles {
    let mut b = Battles::default();
    assert_eq!(b.register(true), Ok(()));
    for e in [entry(1, 0), entry(2, 5), entry(3, 3)] {
        assert_eq!(b.apply(e), BattleChange::None, "437 is silent");
    }
    assert_eq!(b.apply(BattleUpdate::Finalize), BattleChange::List);
    assert_eq!(b.apply(BattleUpdate::Registered), BattleChange::Registered);
    b
}

fn ids(b: &Battles) -> Vec<u8> {
    listed(b, &TournBook::default())
}

fn listed(b: &Battles, book: &TournBook) -> Vec<u8> {
    b.sorted(book).iter().map(|e| e.id).collect()
}

/// Register, then withdraw. Fails when `442` keeps the list.
#[test]
fn a_registration_opens_and_closes() {
    let mut b = registered();
    assert!(b.registered() && b.locked() && !b.registering());
    assert_eq!(b.unregister(true), Ok(()));
    assert!(
        b.registering() && b.registered(),
        "until the server answers"
    );
    assert_eq!(
        b.apply(BattleUpdate::Unregistered),
        BattleChange::Unregistered
    );
    assert_eq!(b, Battles::default(), "nothing left");
}

/// The rows: automatic, new challenge, challenge, new scrimmage, scrimmage;
/// no tournament, no index 0. Fails when the weights' order is wrong.
#[test]
fn the_rows_are_sorted_by_kind() {
    let mut b = Battles::default();
    for e in [
        entry(0, 0),
        entry(1, 4),
        entry(2, 5),
        entry(3, 6),
        entry(4, 2),
        entry(5, 3),
        entry(6, 0),
        entry(7, 4),
        entry(8, 9),
    ] {
        b.apply(e);
    }
    assert_eq!(ids(&b), [6, 5, 4, 2, 1, 7]);
    assert_eq!(b.apply(BattleUpdate::Remove(5)), BattleChange::List);
    assert_eq!(ids(&b), [6, 4, 2, 1, 7]);
    assert_eq!(b.apply(BattleUpdate::Clear), BattleChange::List);
    assert_eq!(ids(&b), Vec::<u8>::new());
}

/// The list has a tournament's registration and its withdrawal: one of them
/// shows, first in the list, by whether the party takes part, and none before
/// the tournament's record. "No tournament" (10) sorts with the registrations;
/// 8 and 9 never show.
#[test]
fn a_tournament_shows_its_registration_or_its_withdrawal() {
    let mut b = Battles::default();
    for e in [
        entry(1, 5),
        entry(2, 3),
        entry(3, 0),
        of_tournament(4, 6, 3),
        of_tournament(5, 7, 3),
        entry(6, 10),
        of_tournament(7, 8, 3),
        entry(8, 9),
        entry(9, 6),
        entry(10, 7),
    ] {
        b.apply(e);
    }
    let mut book = TournBook::default();
    assert_eq!(listed(&b, &book), [6, 3, 2, 1], "no record yet");
    book.apply(TournUpdate::Entry(TournEntry {
        id: 3,
        values: [0; ENTRY_VALUES],
    }));
    assert_eq!(listed(&b, &book), [4, 6, 3, 2, 1]);
    let takes = |group, update| TournUpdate::TakesPart {
        id: 3,
        group,
        update,
        state: 1,
        name: Vec::new(),
    };
    book.apply(takes(1, true));
    assert_eq!(listed(&b, &book), [4, 6, 3, 2, 1], "375 starts nothing");
    book.apply(takes(1, false));
    assert_eq!(listed(&b, &book), [6, 5, 3, 2, 1]);
    book.apply(takes(2, true));
    book.apply(TournUpdate::LeavesOff { id: 3, group: 1 });
    assert!(book.takes_part(3), "another group's");
    book.apply(TournUpdate::LeavesOff { id: 3, group: 2 });
    assert_eq!(listed(&b, &book), [4, 6, 3, 2, 1]);
    book.apply(takes(1, false));
    book.forget_participation();
    assert_eq!(listed(&b, &book), [4, 6, 3, 2, 1], "a map load");
    book.apply(takes(1, false));
    book.apply(TournUpdate::Remove(3));
    assert!(!book.takes_part(3));
    assert_eq!(listed(&b, &book), [6, 3, 2, 1], "the record went");
}

/// `435` draws the list; an entry replaces the one at its index; at twenty
/// the list takes no more until it is emptied. Fails without the limit.
#[test]
fn the_list_holds_twenty() {
    let mut b = Battles::default();
    let shown = |id| {
        let BattleUpdate::Entry { battle, .. } = entry(id, 0) else {
            unreachable!()
        };
        BattleUpdate::Entry {
            battle,
            shown: true,
        }
    };
    assert_eq!(b.apply(shown(4)), BattleChange::List);
    b.apply(entry(4, 3));
    assert_eq!(b.get(4).map(|e| e.kind), Some(3), "replaced");
    b.apply(entry(19, 0));
    b.apply(entry(5, 0));
    assert_eq!(b.get(5), None, "full");
    b.apply(BattleUpdate::Clear);
    b.apply(entry(5, 0));
    assert!(b.get(5).is_some(), "room again");
}

/// The refusals, a request in flight before the state before the lead.
/// Fails when any of the three tests is removed.
#[test]
fn the_senders_refuse_as_the_client() {
    let mut b = Battles::default();
    assert_eq!(b.register(false), Err(ERROR_NOT_LEADER));
    assert_eq!(b.unregister(true), Err(ERROR_STATE));
    assert_eq!(b.unregister(false), Err(ERROR_STATE), "before the lead");
    assert_eq!(b.select(true, 1), Err(ERROR_STATE));
    assert!(!b.registering(), "a refusal marks nothing");
    assert_eq!(b.register(true), Ok(()));
    assert_eq!(b.register(false), Err(ERROR_PENDING), "one at a time");
    assert_eq!(
        b.apply(BattleUpdate::RegisterError(0x4f)),
        BattleChange::Refused(0x4f)
    );
    assert!(!b.registering() && !b.registered(), "usable again");

    let mut b = registered();
    assert_eq!(b.register(true), Err(ERROR_STATE));
    assert_eq!(b.select(true, 9), Err(ERROR_STATE), "no such row");
    assert_eq!(b.select(false, 1), Err(ERROR_NOT_LEADER));
    assert_eq!(b.select(true, 1), Ok(()));
    assert_eq!(b.unregister(true), Err(ERROR_PENDING));
    assert_eq!(b.select(true, 1), Err(ERROR_PENDING));
    assert_eq!(b.select(true, 1), Ok(()), "the refusal forgot the first");
    b.apply(BattleUpdate::SelectAnswered);
    assert_eq!(b.unregister(true), Ok(()));
}

/// A pick makes the party wait; when the wait ends with the party still
/// registered, the guide opens again. Fails when `Reopened` is never returned.
#[test]
fn an_ended_wait_opens_the_guide_again() {
    let mut b = registered();
    assert_eq!(b.select(true, 2), Ok(()));
    assert_eq!(b.apply(BattleUpdate::Redirect(true)), BattleChange::None);
    assert!(b.redirecting());
    assert_eq!(b.select(true, 1), Err(ERROR_STATE), "already waiting");
    assert_eq!(
        b.apply(BattleUpdate::Redirect(false)),
        BattleChange::Reopened
    );
    assert_eq!(b.select(true, 1), Ok(()), "a new pick");
    assert_eq!(
        b.apply(BattleUpdate::Redirect(false)),
        BattleChange::None,
        "no wait to end"
    );

    let mut b = Battles::default();
    b.apply(BattleUpdate::Redirect(true));
    assert!(b.locked(), "a mission's wait locks too");
    assert_eq!(b.apply(BattleUpdate::Redirect(false)), BattleChange::None);
    assert!(!b.locked());
}

/// A map load forgets all; a new party only what is in flight.
#[test]
fn a_map_load_forgets_the_registration() {
    let mut b = registered();
    assert_eq!(b.unregister(true), Ok(()));
    b.apply(BattleUpdate::Assigned);
    assert!(!b.registering() && b.registered());
    b.reset();
    assert_eq!(b, Battles::default());
}

/// Rows of the error table, and the general text for the rest.
#[test]
fn a_party_error_has_its_text() {
    for (code, text) in [
        (3, 0xa16),
        (0x2b, 0xa27),
        (0x38, 0xa32),
        (0x4f, 0x0001_5c43),
        (0x50, 0x0001_5c44),
        (ERROR_PENDING, 0xa27),
        (0x51, 0xa27),
    ] {
        assert_eq!(party_error_text(code), text, "{code:#x}");
    }
}

/// The button's withdrawal does not wait for a pick without an answer; it
/// still needs the lead and a registration. Fails with the plain withdrawal.
#[test]
fn a_withdrawal_can_overtake_a_pick() {
    let mut b = registered();
    assert_eq!(b.select(true, 1), Ok(()));
    assert_eq!(b.withdraw(false), Err(ERROR_PENDING));
    assert_eq!(b.withdraw(true), Ok(()));
    assert!(b.registering());
    b.apply(BattleUpdate::SelectAnswered);
    assert!(
        b.waiting(),
        "the pick's late answer is not the withdrawal's"
    );
    b.apply(BattleUpdate::Unregistered);
    assert!(!b.waiting());
    assert_eq!(b.withdraw(true), Err(ERROR_STATE));
}

/// The waiting clock's pick: the first battle of the tournament that can be
/// used now, one the guide leaves out too. Fails when only the guide's rows are
/// asked.
#[test]
fn a_tournaments_battle_is_found_by_its_id() {
    let mut b = Battles::default();
    for e in [
        entry(1, 0),
        of_tournament(2, 6, 3),
        of_tournament(3, 8, 3),
        of_tournament(4, 7, 3),
    ] {
        b.apply(e);
    }
    let mut book = TournBook::default();
    let found = |b: &Battles, book: &TournBook| b.of_tournament(3, book).map(|e| e.id);
    assert_eq!(found(&b, &book), None, "no record");
    book.apply(TournUpdate::Entry(TournEntry {
        id: 3,
        values: [0; ENTRY_VALUES],
    }));
    assert_eq!(found(&b, &book), Some(2), "to register for");
    book.apply(TournUpdate::TakesPart {
        id: 3,
        group: 1,
        update: false,
        state: 1,
        name: Vec::new(),
    });
    assert_eq!(found(&b, &book), Some(3), "the match");
}
