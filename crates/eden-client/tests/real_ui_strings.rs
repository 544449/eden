//! `eden_client::ui_strings::StringService` against the **real retail
//! archive and the game executable**: the file-id table located by anchor, text files loaded on
//! the worker, ids resolved.
//!
//! ```text
//! EDEN_GAME_DAT=<archive> cargo test -p eden-client --test all -- real_ui_strings:: --ignored --nocapture
//! ```
//!
//! `EDEN_GAME_EXE` defaults to the game executable beside the archive. This
//! commits **one** worked value, profession id 1, and asserts everything else
//! structurally.

#![allow(
    clippy::expect_used,
    clippy::panic,
    clippy::arithmetic_side_effects,
    reason = "a retail-gated test: a panic names the broken fixture"
)]

use std::path::PathBuf;
use std::time::{Duration, Instant};

use eden_client::ui_art::RunContent;
use eden_client::ui_strings::{Landed, Language, StringKey, StringService};
use eden_client::{PROFESSION_COUNT, PregameButton, profession_string_id};

/// Set to `1` to turn a skipped retail run into a failure.
const REQUIRE_ENV: &str = "EDEN_REQUIRE_GAME_DAT";

/// The one committed expectation: it pins the order of the profession ids,
/// which a rotated table would get wrong while every id still resolved.
const PROFESSION_1: &str = "Warrior";

#[test]
#[ignore = "requires the real Gw.dat and Gw.exe"]
fn pregame_ids_resolve_through_the_service() {
    let Some(mut service) = open() else {
        return;
    };
    assert_eq!(
        service.languages().len(),
        12,
        "the file-id table's populated rows"
    );

    let mut keys: Vec<StringKey> = PregameButton::ALL
        .iter()
        .map(|b| StringKey::Id(b.string_id()))
        .collect();
    let professions = u8::try_from(PROFESSION_COUNT).expect("11 fits in a u8");
    keys.extend((0..professions).map(|p| {
        StringKey::Id(profession_string_id(p).unwrap_or_else(|| panic!("profession {p}")))
    }));
    assert_eq!(
        profession_string_id(professions),
        None,
        "the client's table is eleven entries"
    );
    let warrior = profession_string_id(1).expect("profession 1 has an id");
    for &key in &keys {
        service.request(key);
    }
    let landed = wait(&mut service, keys.len());
    for l in &landed {
        let text = l
            .result
            .as_ref()
            .unwrap_or_else(|e| panic!("{:?}: {e}", l.key));
        assert!(!plain(text.rich()).is_empty(), "{:?} is empty", l.key);
    }
    // Two buttons on one record would still resolve: a mistyped id shows as
    // two equal texts.
    let mut texts: Vec<String> = PregameButton::ALL
        .iter()
        .map(|b| {
            let l = landed
                .iter()
                .find(|l| l.key == StringKey::Id(b.string_id()))
                .unwrap_or_else(|| panic!("{b:?} landed"));
            plain(l.result.as_ref().expect("ok").rich())
        })
        .collect();
    texts.sort_unstable();
    texts.dedup();
    assert_eq!(
        texts.len(),
        PregameButton::COUNT,
        "two buttons resolved to the same string"
    );
    let w = landed
        .iter()
        .find(|l| l.key == StringKey::Id(warrior))
        .expect("landed");
    assert_eq!(plain(w.result.as_ref().expect("ok").rich()), PROFESSION_1);

    // Another language: the same id, a different word, a new epoch.
    let next = service.next_language();
    assert_ne!(next, Language::ENGLISH);
    service.set_language(next);
    service.request(StringKey::Id(warrior));
    let other = wait(&mut service, 1);
    assert_eq!(other[0].epoch, 1);
    let text = other[0]
        .result
        .as_ref()
        .expect("resolves in the next language");
    assert_ne!(plain(text.rich()), PROFESSION_1);
}

/// Every parameterless id the login and character-select screens draw
/// (the buttons, the labels and the droplists). Each must resolve to non-empty text.
const SCREEN_IDS: [u32; 44] = [
    // Login, its territory list and the authentication dialog.
    0xab, 0xac, 0xad, 0xae, 0xaf, 0xb1, 0xb904, 0xb909, 0xb908, 0xba8f, 0x136cf, 0x14352, 0x157,
    0x158, 0x159, //
    // Options button, hide-UI, dialog titles, caps-lock tip, page item.
    0x541, 0xc551, 0x124, 0xe588, 0x137, 0x14d, 0x2a, 0x15c82, //
    // Character select: buttons, Sort (+ label), status override.
    0x1c2, 0x1c3, 0x1bf, 0x1c0, 0x1c1, 0x155ed, 0x846d, 0x846f, 0x87cf, 0x8d75, 0x11923, 0x11920,
    0x11921, 0x11922, //
    // Delete dialog's Cancel; rename dialog; character info labels.
    0x18, 0x1bc, 0x1bd, 0x1c8, 0x1c9, 0x1cc, 0x1ff,
];

/// The slot line (`0xa373`: num1 = the slot total, num2 = the character count)
/// and the level line (`0x1ca`) are `Numbered` keys: the digits land and the
/// plural follows `%num1%`. Asserted structurally.
#[test]
#[ignore = "requires the real Gw.dat and Gw.exe"]
fn the_screens_ids_and_numbered_lines_resolve() {
    let Some(mut service) = open() else {
        return;
    };
    for &id in &SCREEN_IDS {
        service.request(StringKey::Id(id));
    }
    for l in wait(&mut service, SCREEN_IDS.len()) {
        let text = l
            .result
            .as_ref()
            .unwrap_or_else(|e| panic!("{:?}: {e}", l.key));
        assert!(!plain(text.rich()).is_empty(), "{:?} is empty", l.key);
    }

    let mut line = |id: u32, nums: &[u32]| {
        service.request(StringKey::numbered(id, nums).expect("<= 6 values"));
        let got = wait(&mut service, 1);
        plain(got[0].result.as_ref().expect("resolves").rich())
    };
    let words = |s: &str| s.replace(|c: char| c.is_ascii_digit(), "");
    let (one, two, twelve) = (
        line(0xa373, &[1, 1]),
        line(0xa373, &[2, 2]),
        line(0xa373, &[12, 7]),
    );
    assert!(
        twelve.contains("12") && twelve.contains('7'),
        "both numbers land"
    );
    assert_ne!(words(&one), words(&two), "singular and plural differ");
    assert_eq!(
        words(&two),
        words(&line(0xa373, &[3, 1])),
        "the plural is num1's"
    );
    assert!(line(0x1ca, &[20]).contains("20"));

    // The delete prompt's %str1% (the character name) is one slot for eden-ui;
    // the location and profession lines take nested table ids.
    let mut resolve = |key: StringKey| {
        service.request(key);
        let got = wait(&mut service, 1);
        got[0].result.clone().expect("resolves")
    };
    let prompt = resolve(StringKey::Id(0x1d5));
    let slots: Vec<_> = prompt
        .rich()
        .runs
        .iter()
        .filter_map(|r| match r.content {
            RunContent::Slot(n) => Some(n),
            RunContent::Text(_) => None,
        })
        .collect();
    assert_eq!(slots, [0], "0x1d5 has one %str1% slot");
    let warrior = profession_string_id(1).expect("profession 1");
    let pair = resolve(StringKey::nested(0x2ff, &[warrior, warrior]).expect("two ids"));
    assert_eq!(plain(pair.rich()), format!("{PROFESSION_1}/{PROFESSION_1}"));
    // HideUi's countdown: label 0xc551, a space, then the timer's "MM:SS".
    let hide = resolve(StringKey::clock(Some(0xc551), 10));
    assert!(plain(hide.rich()).ends_with(" 00:10"));
    assert!(
        hide.rich()
            .runs
            .iter()
            .all(|r| matches!(r.content, RunContent::Text(_)))
    );
    let location = resolve(StringKey::nested(0x1c7, &[0x1ff]).expect("one id"));
    assert!(
        location
            .rich()
            .runs
            .iter()
            .all(|r| matches!(r.content, RunContent::Text(_)))
    );
}

fn open() -> Option<StringService> {
    let dat = std::env::var_os("EDEN_GAME_DAT").map(PathBuf::from);
    let Some(dat) = dat.filter(|p| p.exists()) else {
        announce_skip("EDEN_GAME_DAT is not set to an archive on this machine");
        return None;
    };
    let exe = std::env::var_os("EDEN_GAME_EXE")
        .map_or_else(|| dat.with_file_name("Gw.exe"), PathBuf::from);
    Some(StringService::open(&dat, &exe, Language::ENGLISH).expect("the service opens"))
}

fn wait(service: &mut StringService, n: usize) -> Vec<Landed> {
    let deadline = Instant::now() + Duration::from_mins(1);
    let mut got = Vec::new();
    while got.len() < n {
        got.extend(service.poll());
        assert!(
            Instant::now() < deadline,
            "only {} of {n} landed",
            got.len()
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    got
}

fn plain(rich: &eden_client::ui_art::RichText) -> String {
    rich.runs
        .iter()
        .filter_map(|r| match &r.content {
            RunContent::Text(c) => Some(c.iter().collect::<String>()),
            RunContent::Slot(_) => None,
        })
        .collect()
}

fn announce_skip(reason: &str) {
    let required = std::env::var_os(REQUIRE_ENV).is_some_and(|value| value == "1");
    assert!(!required, "{REQUIRE_ENV}=1 but: {reason}");
    println!("SKIPPED -- NOT A PASS: {reason}");
}
