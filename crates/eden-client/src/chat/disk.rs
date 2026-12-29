//! The chat on disk (the opt-in local chat log;
//! Eden pref `EdenSaveChat`, off by default): one account's kept rows, sent
//! log and unsent fragment as a small text file the composition root reads
//! and writes (`eden-cli`'s `chat_feed::disk`). This module only encodes and
//! decodes; it touches no file and logs nothing (the units are private
//! correspondence).
//!
//! # Format (version 1)
//!
//! ```text
//! eden-chat 1
//! L <comm> <received> <units hex> a row: chat channel, FILETIME, its composed coded units
//! S <units hex> a sent-log entry, oldest first
//! D <units hex> the fragment
//! ```
//!
//! `<units hex>` is the UTF-16 units as 4-digit lower-case hex, no separator.
//!
//! # Untrusted input
//!
//! The file is the user's to edit, so it is parsed as untrusted:
//! - **Minimum valid input**: the header line alone (an empty keep).
//! - **Maximum allocation**: [`MAX_FILE_BYTES`] is refused before parsing;
//!   rows past [`crate::chat::CHAT_LOG_SIZE`] and sent entries past
//!   [`super::sent::SENT_LOG_SIZE`] keep only the newest; a unit run past
//!   [`MAX_UNITS`] drops its line.
//! - **Truncation / bad lines**: a line that does not parse (unknown tag,
//!   channel past `COMM_TYPES`, odd hex, a row whose units fail
//!   the coded-text validation) is skipped and counted in [`Decoded::skipped`]; an
//!   unknown header (another version) yields [`DiskError::Version`].

use std::fmt::Write as _;

use super::sent::{SENT_LOG_SIZE, SentLog};
use super::{CHAT_LOG_SIZE, CommType, KeptLine, line};

/// The first line.
pub const HEADER: &str = "eden-chat 1";
/// A file larger than this is not read.
pub const MAX_FILE_BYTES: usize = 4 * 1024 * 1024;
/// A unit run longer than this drops its line (far above any composed row).
pub const MAX_UNITS: usize = 4096;

/// Hex digits per unit.
const HEX_PER_UNIT: usize = 4;

/// Why a file was not taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum DiskError {
    /// Past [`MAX_FILE_BYTES`].
    #[error("the chat file is larger than {MAX_FILE_BYTES} bytes")]
    TooLarge,
    /// The first line is not [`HEADER`].
    #[error("the chat file is not version 1")]
    Version,
}

/// A decoded file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Decoded {
    /// The rows, oldest first.
    pub lines: Vec<KeptLine>,
    /// The sent log.
    pub sent: SentLog,
    /// The fragment.
    pub draft: Vec<u16>,
    /// Lines that did not parse (counts only).
    pub skipped: usize,
}

/// The file for a keep.
#[must_use]
pub fn encode(lines: &[KeptLine], sent: &SentLog, draft: &[u16]) -> String {
    let mut out = String::from(HEADER);
    out.push('\n');
    for l in lines {
        let _ = write!(out, "L {} {} ", l.comm.wire(), l.received);
        push_hex(&mut out, &l.units);
        out.push('\n');
    }
    for e in sent.entries() {
        out.push_str("S ");
        push_hex(&mut out, e);
        out.push('\n');
    }
    if !draft.is_empty() {
        out.push_str("D ");
        push_hex(&mut out, draft);
        out.push('\n');
    }
    out
}

/// The keep in a file's text (see the module docs).
///
/// # Errors
///
/// [`DiskError`] for an oversized file or another version.
pub fn decode(text: &str) -> Result<Decoded, DiskError> {
    if text.len() > MAX_FILE_BYTES {
        return Err(DiskError::TooLarge);
    }
    let mut lines = text.lines();
    if lines.next().map(str::trim_end) != Some(HEADER) {
        return Err(DiskError::Version);
    }
    let mut out = Decoded::default();
    let mut sent = Vec::new();
    for raw in lines {
        let ok = match raw.split_once(' ') {
            Some(("L", rest)) => row(rest).map(|r| out.lines.push(r)),
            Some(("S", hex)) => units(hex).map(|u| sent.push(u)),
            Some(("D", hex)) => units(hex).map(|u| out.draft = u),
            _ => None,
        };
        if ok.is_none() && !raw.is_empty() {
            out.skipped = out.skipped.saturating_add(1);
        }
    }
    let drop_rows = out.lines.len().saturating_sub(CHAT_LOG_SIZE);
    out.lines.drain(..drop_rows);
    let drop_sent = sent.len().saturating_sub(SENT_LOG_SIZE);
    out.sent = SentLog::from_entries(sent.into_iter().skip(drop_sent));
    Ok(out)
}

/// `<comm> <received> <hex>`, its units a valid coded string.
fn row(rest: &str) -> Option<KeptLine> {
    let mut parts = rest.splitn(3, ' ');
    let comm = CommType::from_wire(parts.next()?.parse().ok()?)?;
    let received = parts.next()?.parse().ok()?;
    let units = units(parts.next()?)?;
    line::valid(&units).then_some(KeptLine {
        comm,
        units,
        received,
    })
}

/// A hex unit run, bounded.
fn units(hex: &str) -> Option<Vec<u16>> {
    let hex = hex.trim_end();
    if !hex.len().is_multiple_of(HEX_PER_UNIT) || hex.len() > MAX_UNITS.saturating_mul(HEX_PER_UNIT)
    {
        return None;
    }
    hex.as_bytes()
        .chunks(HEX_PER_UNIT)
        .map(|c| u16::from_str_radix(std::str::from_utf8(c).ok()?, 16).ok())
        .collect()
}

fn push_hex(out: &mut String, units: &[u16]) {
    for u in units {
        let _ = write!(out, "{u:04x}");
    }
}

#[cfg(test)]
mod tests;
