//! `EDEN_LIVE_JOURNAL=<path>`: the live run's message journal, opt-in.
//!
//! One line per game or auth message in both directions, appended to the
//! file as it happens: the time since the journal opened, then
//! `eden_core::journal::JournalEntry`'s line (link, direction, family,
//! opcode, wire length, what Eden did with it). **No name, no chat, no
//! account data** can reach it. The one payload is the closed item
//! / inventory / attribute opcode set of `eden_core::journal::payload_limit`
//! (item ids, bags, slots, ranks; `352`–`354` cut before the item name), as
//! ` hex=…`, so a live equip can be replayed. Each line is written whole
//! and unbuffered, so a run that ends abruptly keeps every line before the
//! end.
//!
//! Eden-original; no reference-project provenance.

use std::fs::{File, OpenOptions};
use std::io::Write as _;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eden_core::journal::{JournalEntry, JournalSink};

/// The variable naming the journal file.
pub(crate) const LIVE_JOURNAL_ENV: &str = "EDEN_LIVE_JOURNAL";

/// The journal's sink, when `EDEN_LIVE_JOURNAL` names a file that opens for
/// append; `None` when unset or empty. A file that does not open is said
/// once (the kind only: the path may name the user) and the run goes on.
pub(crate) fn from_env() -> Option<JournalSink> {
    let path = std::env::var_os(LIVE_JOURNAL_ENV).filter(|value| !value.is_empty())?;
    match open(Path::new(&path)) {
        Ok(sink) => {
            tracing::info!("live journal: on (EDEN_LIVE_JOURNAL)");
            Some(sink)
        }
        Err(error) => {
            tracing::warn!(kind = ?error.kind(), "live journal: the file did not open; off");
            None
        }
    }
}

/// A sink appending to `path`, the entries' item bytes kept.
fn open(path: &Path) -> std::io::Result<JournalSink> {
    let file = OpenOptions::new().create(true).append(true).open(path)?;
    let started = Instant::now();
    let file = Mutex::new(file);
    Ok(Arc::new(move |entry: JournalEntry| {
        let mut file = file
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        // A failed write loses one line; the link never waits on the journal.
        let _ = write_line(&mut file, started.elapsed(), entry);
    }))
}

/// One line: `<s.ms since open> <entry>`.
fn write_line(file: &mut File, since: Duration, entry: JournalEntry) -> std::io::Result<()> {
    file.write_all(line(since, entry).as_bytes())
}

/// The text of one line, newline included.
fn line(since: Duration, entry: JournalEntry) -> String {
    format!("{}.{:03} {entry}\n", since.as_secs(), since.subsec_millis())
}

#[cfg(test)]
mod tests {
    use eden_core::journal::{JournalDirection, JournalEntry, JournalHandling, JournalLink};

    /// The time leads, in seconds with milliseconds, then the entry's own
    /// line; one line per entry.
    #[test]
    fn a_line_is_the_time_then_the_entry() {
        let entry = JournalEntry {
            link: JournalLink::Game,
            direction: JournalDirection::Out,
            opcode: 62,
            len: 16,
            handling: JournalHandling::Sent,
            value: None,
            payload: None,
        };
        let ms = std::time::Duration::from_millis;
        assert_eq!(
            super::line(ms(12_345), entry),
            "12.345 game out CtoS 62 len=16 sent\n"
        );
        assert_eq!(
            super::line(ms(7), entry),
            "0.007 game out CtoS 62 len=16 sent\n"
        );
    }

    /// An equip's line carries its bytes. Fails when the payload is dropped.
    #[test]
    fn an_equip_line_carries_its_bytes() {
        use eden_core::journal::JournalPayload;
        let equip = [0x30, 0x00, 0x37, 0x00, 0x00, 0x00];
        let entry = JournalEntry {
            link: JournalLink::Game,
            direction: JournalDirection::Out,
            opcode: 48,
            len: equip.len(),
            handling: JournalHandling::Sent,
            value: None,
            payload: JournalPayload::for_message(
                JournalLink::Game,
                JournalDirection::Out,
                48,
                &equip,
            ),
        };
        assert_eq!(
            super::line(std::time::Duration::from_millis(93_426), entry),
            "93.426 game out CtoS 48 len=6 sent hex=300037000000\n"
        );
    }
}
