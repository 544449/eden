use super::{ADD_TIMEOUT_MS, Action, OfflineWhisper};
use crate::friends::{FriendEvent, FriendTable, status};

fn u(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

/// A friend `account` playing `character` with `st`.
fn table_with(account: &str, character: &str, st: u8) -> FriendTable {
    let mut t = FriendTable::new();
    t.apply(&FriendEvent::Data {
        state: 1,
        guid: [7; 16],
        friend_name: u(account),
    });
    t.apply(&FriendEvent::Notify {
        status: u32::from(st),
        guid: [7; 16],
        friend_name: u(account),
        character_name: u(character),
    });
    t
}

/// A friend online on another character: the whisper goes there and the
/// line is held back, switch or not. Fails when the friend branch is behind the
/// switch.
#[test]
fn a_friend_on_another_character_gets_the_whisper() {
    let table = table_with("Qz Old", "Qz Now", status::ONLINE);
    let mut w = OfflineWhisper::default();
    w.sent(&u("Qz Old"), &u("hi"));
    let mut out = Vec::new();
    assert!(w.not_online(&u("Qz Old"), false, &table, 0, &mut out));
    assert_eq!(
        out,
        [Action::Resend {
            to: u("Qz Now"),
            text: u("hi")
        }]
    );
}

/// Not a friend, switch on: added; once the added friend's record and its
/// status land, the whisper goes to its character and the friend is
/// removed. Switch off: nothing. Fails when the friend is not removed.
#[test]
fn an_offline_recipient_is_added_then_whispered_and_removed() {
    let mut w = OfflineWhisper::default();
    let empty = FriendTable::new();
    let mut out = Vec::new();
    w.sent(&u("Qz Alt"), &u("hi"));
    assert!(
        !w.not_online(&u("Qz Alt"), false, &empty, 0, &mut out),
        "off"
    );
    assert_eq!(out, Vec::<crate::qol::offline_whisper::Action>::new());
    assert!(w.not_online(&u("Qz Alt"), true, &empty, 10, &mut out));
    assert_eq!(out, [Action::AddFriend(u("Qz Alt"))]);
    out.clear();
    w.update(&empty, 20, &mut out);
    assert!(out.is_empty(), "not added yet");
    let table = table_with("Qz Alt", "Qz Main", status::ONLINE);
    let id = table
        .find_friend(&u("Qz Alt"))
        .map(|f| f.id)
        .expect("added");
    w.update(&table, 30, &mut out);
    assert_eq!(
        out,
        [
            Action::Resend {
                to: u("Qz Main"),
                text: u("hi")
            },
            Action::RemoveFriend(id)
        ]
    );
}

/// The added friend offline: the "not online" line; a refused add: the
/// line; past the timeout: nothing. Fails when the timeout is not checked.
#[test]
fn offline_refused_and_timed_out_adds() {
    let mut out = Vec::new();
    let mut w = OfflineWhisper::default();
    w.sent(&u("Qz Alt"), &u("hi"));
    w.not_online(&u("Qz Alt"), true, &FriendTable::new(), 0, &mut out);
    out.clear();
    let table = table_with("Qz Alt", "Qz Alt", status::OFFLINE);
    w.update(&table, 1, &mut out);
    assert_eq!(out.first(), Some(&Action::NotOnline(u("Qz Alt"))));
    out.clear();
    w.sent(&u("Qz B"), &u("x"));
    w.not_online(&u("Qz B"), true, &FriendTable::new(), 0, &mut out);
    out.clear();
    assert!(w.add_failed(&mut out));
    assert_eq!(out, [Action::NotOnline(u("Qz B"))]);
    out.clear();
    w.sent(&u("Qz C"), &u("x"));
    w.not_online(&u("Qz C"), true, &FriendTable::new(), 0, &mut out);
    out.clear();
    w.update(
        &table_with("Qz C", "Qz C", status::ONLINE),
        ADD_TIMEOUT_MS + 1,
        &mut out,
    );
    assert!(out.is_empty(), "timed out");
    w.echoed();
    assert!(!w.add_failed(&mut out), "nothing pending");
}

/// A reply about one recipient resends only the whisper sent to that name:
/// a later whisper to another player is not sent to the friend, and with
/// nothing pending no empty whisper goes.
#[test]
fn a_reply_resends_only_its_own_whisper() {
    let table = table_with("Qz Old", "Qz Now", status::ONLINE);
    let mut w = OfflineWhisper::default();
    let mut out = Vec::new();
    w.sent(&u("Qz Old"), &u("for old"));
    w.sent(&u("Qz Other"), &u("for other"));
    assert!(!w.not_online(&u("Qz Old"), true, &table, 0, &mut out));
    assert!(out.is_empty(), "{out:?}");
    let mut idle = OfflineWhisper::default();
    assert!(!idle.not_online(&u("Qz Old"), true, &table, 0, &mut out));
    assert!(out.is_empty(), "{out:?}");
}
