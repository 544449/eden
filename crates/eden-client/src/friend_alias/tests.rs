//! `AddFriendAliasToMessage` and the store.

use super::{AliasStore, DecodeError, HEADER, alias_for, apply, mode};
use crate::friends::FriendTable;
use crate::friends::whisper::{IncomingWhisper, line};

fn units(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

/// A whisper line from `sender` (the encoding `(0x66d, 7 sender, 8 text)`).
fn whisper(sender: &str) -> Vec<u16> {
    line(&IncomingWhisper {
        sender: units(sender),
        text: units("hi Mia"),
    })
    .expect("a line")
}

/// The sender's literal of a line.
#[allow(clippy::arithmetic_side_effects, reason = "test helper")]
fn sender(line: &[u16]) -> String {
    let start = line.iter().position(|&u| u == 0x107).expect("a literal") + 1;
    let end = start + line[start..].iter().position(|&u| u == 1).expect("its end");
    String::from_utf16_lossy(&line[start..end])
}

/// Fails on the alias shown with the option off (GWToolbox's default), appended
/// outside the name's literal, the replace missing, or a change when the alias
/// is the name.
#[test]
fn the_alias_is_appended_or_replaces_the_name() {
    let w = whisper("Mia Stone");
    let alias = units("Mimi");
    assert_eq!(apply(&w, &alias, mode::NONE), None);
    let appended = apply(&w, &alias, mode::APPEND).expect("appended");
    assert_eq!(sender(&appended), "Mia Stone (Mimi)");
    let replaced = apply(&w, &alias, mode::REPLACE).expect("replaced");
    assert_eq!(sender(&replaced), "Mimi");
    // The whisper's own text is untouched by a replace (the first
    // occurrence is the name's).
    assert!(crate::chat::line::valid(&replaced));
    assert_eq!(apply(&w, &units("Mia Stone"), mode::APPEND), None);
    assert_eq!(apply(&w, &alias, 7), None);
    assert_eq!(apply(&[0x76d, 0], &alias, mode::APPEND), None, "no literal");
}

/// Fails on a stored friend not found by a character seen on them, or the store
/// losing a field on disk.
#[test]
fn the_store_finds_a_friend_by_a_character_seen_on_them() {
    let mut table = FriendTable::default();
    let id = table.add(
        crate::friends::category::FRIEND,
        crate::friends::status::ONLINE,
        [7; 16],
        &units("Mimi"),
        &units("Mia Stone"),
    );
    let mut store = AliasStore::default();
    assert!(store.observe(&table));
    assert!(!store.observe(&table), "nothing new");
    table.remove(id);
    let empty = FriendTable::default();
    assert_eq!(
        alias_for(&empty, &store, &units("Mia Stone")),
        Some(units("Mimi").as_slice())
    );
    assert_eq!(alias_for(&empty, &store, &units("Other")), None);
    let text = store.encode();
    assert!(text.starts_with(HEADER));
    assert_eq!(AliasStore::decode(&text), Ok(store));
}

/// Fails on another format read as this one, or a bad line failing the file.
#[test]
fn a_bad_alias_file_is_refused_and_bad_lines_are_skipped() {
    assert_eq!(AliasStore::decode("[]"), Err(DecodeError::Header));
    let text = format!(
        "{HEADER}\nzz 1 0041\n{g} x 0041\n{g} 1 0041 004 0042\n",
        g = "07".repeat(16)
    );
    let store = AliasStore::decode(&text).expect("the header");
    let found = store.by_character(&units("B")).expect("one friend");
    assert_eq!(found.alias, units("A"));
    assert_eq!(found.characters.len(), 1, "the bad name skipped");
}
