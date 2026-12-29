//! The kept consumable names: the file, and a fixture item name decoded.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    reason = "test fixtures"
)]

use std::time::{Duration, Instant};

use super::{FILE_NAME, LiveNames, MAX_NAME_CHARS, refiller_of_model};
use crate::pcons::Refiller;
use crate::ui_strings::{Language, NotServed, StringService, TextFiles, WireText};

const GERMAN: Language = Language(3);

/// One file per language holding ids `0..2`: German has the cookie's name
/// at id 1.
struct Files;

impl TextFiles for Files {
    fn file(&self, language: Language, file_index: u32) -> Result<Option<Vec<u8>>, NotServed> {
        let names: [&str; 2] = match (language.0, file_index) {
            (0, 0) => ["Cancel", "Pumpkin Cookie"],
            (3, 0) => ["Abbrechen", "K\u{fc}rbiskeks"],
            _ => return Ok(None),
        };
        let mut out = Vec::new();
        for name in names {
            let payload: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
            let size = u16::try_from(payload.len().saturating_add(6)).unwrap();
            out.extend_from_slice(&size.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&[16, 0]);
            out.extend_from_slice(&payload);
        }
        out.extend_from_slice(&[language.0, 0]);
        Ok(Some(out))
    }
}

fn german_service() -> StringService {
    StringService::spawn(Files, 2, 1, GERMAN, vec![Language(0), GERMAN]).expect("a thread")
}

/// Polls until a name is kept, or fails after a while (the service's own
/// poll moves named-language results to `poll_in`, as the frame's does).
fn wait(names: &mut LiveNames, s: &mut StringService) -> Vec<(Refiller, Language, String)> {
    let deadline = Instant::now()
        .checked_add(Duration::from_secs(10))
        .expect("a deadline");
    loop {
        assert!(
            s.poll().is_empty(),
            "nothing was asked in the current language"
        );
        let got = names.poll(s);
        if !got.is_empty() {
            return got;
        }
        assert!(Instant::now() < deadline, "nothing landed");
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn a_refillers_item_name_is_decoded_in_the_ui_language_and_kept() {
    let mut s = german_service();
    let mut names = LiveNames::default();
    let model = Refiller::PumpkinCookie.model();
    // The item's coded name: string id 1, as the wire writes it.
    let coded = WireText::from_wire(vec![0x101, 0x0]);
    names.see(&mut s, model + 1_000_000, &coded);
    assert!(
        names.pending.is_empty(),
        "not a refiller's model: nothing asked"
    );
    names.see(&mut s, model, &coded);
    names.see(&mut s, model, &coded);
    assert_eq!(names.pending.len(), 1, "asked once");
    let got = wait(&mut names, &mut s);
    assert_eq!(
        got,
        vec![(
            Refiller::PumpkinCookie,
            GERMAN,
            "K\u{fc}rbiskeks".to_owned()
        )]
    );
    assert_eq!(s.wires(), 0, "the name's handle is let go");
    assert_eq!(
        names.get(Refiller::PumpkinCookie, GERMAN),
        Some("K\u{fc}rbiskeks")
    );
    assert_eq!(names.get(Refiller::PumpkinCookie, Language::ENGLISH), None);
    // Kept: seen again, nothing is asked.
    names.see(&mut s, model, &coded);
    assert!(names.pending.is_empty(), "{:?}", names.pending);
    // The file holds it and reads back the same.
    let file = names.to_file();
    assert_eq!(file, "3\tpumpkin_cookie\tK\u{fc}rbiskeks\n");
    let back = LiveNames::parse(&file);
    assert_eq!(
        back.iter().collect::<Vec<_>>(),
        names.iter().collect::<Vec<_>>()
    );
}

/// An item's model file is kept for its refiller and round-trips the file;
/// file 0 and other models keep nothing. Fails when the file lines are not
/// written.
#[test]
fn a_refillers_model_file_is_kept() {
    let mut names = LiveNames::default();
    let guard = Refiller::ImperialGuard;
    assert!(!names.see_file(guard.model(), 0), "no file");
    assert!(
        !names.see_file(guard.model() + 1_000_000, 0x1234),
        "not a refiller's"
    );
    assert!(names.see_file(guard.model(), 0x1234));
    assert!(!names.see_file(guard.model(), 0x1234), "already kept");
    assert_eq!(names.file(guard), Some(0x1234));
    assert!(names.insert(guard, GERMAN, "Verst\u{e4}rkung"));
    let file = names.to_file();
    let back = LiveNames::parse(&file);
    assert_eq!(back.file(guard), Some(0x1234), "{file}");
    assert_eq!(back.get(guard, GERMAN), Some("Verst\u{e4}rkung"));
    assert_eq!(
        LiveNames::parse("file\tzaishen_summoning_stone\tx\n").file(Refiller::Zaishen),
        None
    );
}

#[test]
fn the_file_skips_what_it_cannot_use() {
    let long = "x".repeat(MAX_NAME_CHARS + 1);
    let text = format!(
        "0\tpumpkin_cookie\tPumpkin Cookie\n\
         3\tno_such_key\tName\n\
         18\tpumpkin_cookie\tSlot past the last\n\
         x\tpumpkin_cookie\tNo slot\n\
         3\tpumpkin_cookie\t\n\
         3\tpumpkin_cookie\ttoo\tmany\n\
         3\tzaishen_summoning_stone\t{long}\n\
         3\tzaishen_summoning_stone\tZaishen-Herbeirufstein\r\n"
    );
    let names = LiveNames::parse(&text);
    assert_eq!(
        names.iter().collect::<Vec<_>>(),
        vec![
            (Refiller::PumpkinCookie, Language::ENGLISH, "Pumpkin Cookie"),
            (Refiller::Zaishen, GERMAN, "Zaishen-Herbeirufstein"),
        ]
    );
    assert_eq!(FILE_NAME, "pcon-names.tsv");
    assert_eq!(
        refiller_of_model(Refiller::Zaishen.model()),
        Some(Refiller::Zaishen)
    );
}
