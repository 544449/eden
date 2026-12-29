//! What the login screen's message of the day lists.
//! The frame is `eden_ui::game::screens::login`'s `Motd`.
//!
//! The client builds the list itself; no server sends it. In order:
//!
//! 1. the archive's MOTD file (fileId 10, an INI profile: one item per
//!    section, filtered by territory and language flag tokens):
//!    [`file_items`] (the tokens, [`LANGUAGE_TOKENS`] and
//!    [`LOCATION_TOKENS`]). The server keeps it current (`session::motd`);
//!    no server item text is a string id, so these are literal;
//! 2. [`YEARLY`]: fourteen windows built into the code, one item while
//!    `start < now < end`;
//! 3. This week's `PvE` and `PvP` bonuses ([`weekly_pve`], [`weekly_pvp`]).
//!
//! Only the first item starts expanded. An empty list shows nothing.
//!
//! | Here | What it is |
//! |---|---|
//! | [`YEARLY`] | 14 × `{start, end, header, text}`; row 3 ends in the next year |
//! | [`weekly_pve`] | The current weekly event: `table[((minutes − epoch) / week) % 9]` |
//! | [`weekly_pvp`] | The current weekly `PvP` event: the same, `% 6` |
//! | [`event_item`] | The `{event, header, text}` rows |
//! | [`text::ANNOUNCE`] | The announcement title, string `0x81e2`, text style 8 |

#[cfg(test)]
mod retail;
#[cfg(test)]
mod tests;

use crate::ui_strings::Language;

/// The frame's own string ids.
pub mod text {
    /// The announcement title.
    pub const ANNOUNCE: u32 = 0x81e2;
}

/// One item: its header and body string ids.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MotdItem {
    /// The header (markup text).
    pub header: u32,
    /// The body (markup text).
    pub text: u32,
}

/// A UTC date less the year: `{month, day, hour, minute}` (every row's seconds are 0).
type When = (u32, u32, u32, u32);

/// One yearly window: start and end (the end's year is the start's, or the
/// next year's when `next_year`), and its item.
#[derive(Clone, Copy, Debug)]
pub struct Window {
    start: When,
    end: When,
    next_year: bool,
    item: MotdItem,
}

const fn window(start: When, end: When, next_year: bool, header: u32, text: u32) -> Window {
    Window {
        start,
        end,
        next_year,
        item: MotdItem { header, text },
    }
}

/// The client's fourteen yearly windows, in the client's order.
#[rustfmt::skip]
pub const YEARLY: [Window; 14] = [
    window((1, 24, 20, 0), (2, 7, 20, 0), false, 0x1_85fb, 0x1_85fc),
    window((6, 20, 19, 0), (7, 4, 19, 0), false, 0x1_8605, 0x1_8606),
    window((10, 11, 19, 0), (11, 2, 20, 0), false, 0x1_860f, 0x1_8610),
    window((12, 12, 20, 0), (1, 2, 20, 0), true, 0x1_8613, 0x1_8614),
    window((1, 1, 0, 0), (1, 2, 20, 0), false, 0x1_8613, 0x1_8614),
    window((3, 7, 19, 0), (3, 21, 19, 0), false, 0x1_85fd, 0x1_85fe),
    window((4, 1, 7, 0), (4, 2, 7, 0), false, 0x1_85ff, 0x1_8600),
    window((4, 3, 19, 0), (4, 17, 19, 0), false, 0x1_8601, 0x1_8602),
    window((4, 22, 19, 0), (5, 6, 19, 0), false, 0x1_8603, 0x1_8604),
    window((7, 17, 19, 0), (7, 31, 19, 0), false, 0x1_8607, 0x1_8608),
    window((8, 18, 19, 0), (9, 1, 19, 0), false, 0x1_8609, 0x1_860a),
    window((9, 6, 19, 0), (9, 20, 19, 0), false, 0x1_860b, 0x1_860c),
    window((10, 1, 7, 0), (11, 1, 8, 0), false, 0x1_860d, 0x1_860e),
    window((11, 14, 20, 0), (11, 28, 20, 0), false, 0x1_8611, 0x1_8612),
];

/// The weekly `PvE` bonus events, in rotation order.
const WEEKLY_PVE: [u32; 9] = [12, 130, 25, 24, 131, 129, 23, 132, 128];
/// The weekly `PvP` bonus events, in rotation order.
const WEEKLY_PVP: [u32; 6] = [28, 9, 14, 92, 6, 30];
/// The rotation's epoch: minutes after 2001-01-01 00:00 UTC.
const WEEK_ORIGIN: u64 = 222_660;
/// One week in minutes.
const WEEK: u64 = 7 * 24 * 60;

/// Each bonus event's item: `(event, header, text)`.
#[rustfmt::skip]
const EVENTS: [(u32, u32, u32); 15] = [
    (24, 0x1_86eb, 0x1_86ec),
    (12, 0x1_86e5, 0x1_86e6),
    (25, 0x1_86e9, 0x1_86ea),
    (23, 0x1_86f1, 0x1_86f2),
    (128, 0x1_86f5, 0x1_86f6),
    (129, 0x1_86ef, 0x1_86f0),
    (130, 0x1_86e7, 0x1_86e8),
    (131, 0x1_86ed, 0x1_86ee),
    (132, 0x1_86f3, 0x1_86f4),
    (28, 0x1_86d9, 0x1_86da),
    (9, 0x1_86e1, 0x1_86e2),
    (14, 0x1_86df, 0x1_86e0),
    (92, 0x1_86e3, 0x1_86e4),
    (6, 0x1_86db, 0x1_86dc),
    (30, 0x1_86dd, 0x1_86de),
];

/// Days from 1970-01-01 to 2001-01-01: 31 years, 8 of them leap
/// (1972 … 2000).
const DAYS_1970_TO_2001: u64 = 31 * 365 + 8;
/// Seconds from the Unix epoch to 2001-01-01 00:00 UTC.
const UNIX_2001: u64 = DAYS_1970_TO_2001 * 24 * 60 * 60;

/// The client's week number at Unix time `unix`:
/// (minutes since 2001 UTC − [`WEEK_ORIGIN`]) / [`WEEK`], the subtraction
/// unsigned (it wraps before the epoch, as the client's does).
#[allow(
    clippy::integer_division,
    reason = "whole minutes and whole weeks, as the client divides"
)]
const fn week(unix: u64) -> u64 {
    (unix.saturating_sub(UNIX_2001) / 60).wrapping_sub(WEEK_ORIGIN) / WEEK
}

/// The entry of `table` for week `week` (`table[week % len]`).
fn rotate(table: &[u32], week: u64) -> u32 {
    let len = u64::try_from(table.len()).unwrap_or(1);
    usize::try_from(week.checked_rem(len).unwrap_or(0))
        .ok()
        .and_then(|i| table.get(i))
        .copied()
        .unwrap_or_default()
}

/// This week's `PvE` bonus event at Unix time `unix`.
#[must_use]
pub fn weekly_pve(unix: u64) -> u32 {
    rotate(&WEEKLY_PVE, week(unix))
}

/// This week's `PvP` bonus event at Unix time `unix`.
#[must_use]
pub fn weekly_pvp(unix: u64) -> u32 {
    rotate(&WEEKLY_PVP, week(unix))
}

/// The item a weekly event shows, if it has a row.
#[must_use]
pub fn event_item(event: u32) -> Option<MotdItem> {
    EVENTS
        .iter()
        .find(|&&(e, _, _)| e == event)
        .map(|&(_, header, text)| MotdItem { header, text })
}

/// Days from 1970-01-01 to `year-month-day` (proleptic Gregorian).
#[allow(
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    clippy::integer_division,
    clippy::arithmetic_side_effects,
    reason = "the proleptic Gregorian day count on years 1970..10000: no overflow, non-zero divisors"
)]
const fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let m = month as i64;
    let mp = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * mp + 2) / 5 + day as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The UTC year of Unix time `unix`.
#[allow(
    clippy::cast_possible_wrap,
    clippy::integer_division,
    clippy::arithmetic_side_effects,
    reason = "a Unix time in seconds: whole days and years, far inside i64"
)]
fn year_of(unix: u64) -> i64 {
    let days = (unix / 86_400) as i64;
    let mut year = 1970 + days / 366;
    while days_from_civil(year + 1, 1, 1) <= days {
        year += 1;
    }
    year
}

/// Unix seconds of `when` in `year`.
#[allow(
    clippy::cast_sign_loss,
    clippy::arithmetic_side_effects,
    reason = "post-1970 dates: seconds far inside u64"
)]
fn unix_of(year: i64, (month, day, hour, minute): When) -> u64 {
    let days = days_from_civil(year, month, day).max(0) as u64;
    days * 86_400 + u64::from(hour) * 3_600 + u64::from(minute) * 60
}

/// The yearly windows open at Unix time `unix` (`start < now < end`), in
/// the client's order.
#[must_use]
#[allow(clippy::arithmetic_side_effects, reason = "a year plus 0 or 1")]
pub fn yearly(unix: u64) -> Vec<MotdItem> {
    let year = year_of(unix);
    YEARLY
        .iter()
        .filter(|w| {
            let start = unix_of(year, w.start);
            let end = unix_of(year + i64::from(w.next_year), w.end);
            start < unix && unix < end
        })
        .map(|w| w.item)
        .collect()
}

/// The client's list at Unix time `unix`, less the archive file's items: the
/// open yearly windows, then this week's `PvE` bonus, then its `PvP` bonus. The
/// first is the one that starts expanded.
#[must_use]
pub fn items(unix: u64) -> Vec<MotdItem> {
    let mut out = yearly(unix);
    out.extend(event_item(weekly_pve(unix)));
    out.extend(event_item(weekly_pvp(unix)));
    out
}

/// One item of the archive's MOTD file (fileId 10, `AuthMotd.ini`): its
/// `header` and `text` values. **The markup is dropped** (`<a=1>…</a>` keeps
/// its inner text): the file is server data, and `ui_art::Template` keeps
/// wire text out of the markup parser, so the client's links show as
/// plain text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileItem {
    /// `header=`.
    pub header: String,
    /// `text=`.
    pub text: String,
}

/// The MOTD file's language tokens: each names a text language, and its bit
/// is `1 << language`.
pub const LANGUAGE_TOKENS: [(&str, Language); 11] = [
    ("LangEnglish", Language(0)),
    ("LangKorean", Language(1)),
    ("LangFrench", Language(2)),
    ("LangGerman", Language(3)),
    ("LangItalian", Language(4)),
    ("LangSpanish", Language(5)),
    ("LangCHT", Language(6)),
    ("LangCHS", Language(7)),
    ("LangJPN", Language(8)),
    ("LangPolish", Language(9)),
    ("LangRussian", Language(10)),
];

/// The MOTD file's location tokens: each names a territory id, and its bit
/// is `0x10000 << territory`.
pub const LOCATION_TOKENS: [(&str, u32); 7] = [
    ("LocAmerica", 0),
    ("LocKorea", 1),
    ("LocEurope", 2),
    ("LocCHT", 3),
    ("LocJPN", 4),
    ("LocCHS", 5),
    ("LocCHN", 6),
];

/// One token's bit, `None` for a name that is not a token. Names compare
/// ASCII case-insensitively.
fn token_bit(token: &str) -> Option<u32> {
    let language = LANGUAGE_TOKENS
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(token))
        .map(|&(_, Language(id))| 1u32.checked_shl(u32::from(id)).unwrap_or(0));
    language.or_else(|| {
        LOCATION_TOKENS
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(token))
            .map(|&(_, territory)| 0x1_0000u32.checked_shl(territory).unwrap_or(0))
    })
}

/// A token list's bits, `None` when a token is not a token (the client skips
/// the section). Tokens are separated by spaces and tabs.
fn token_bits(list: &str) -> Option<u32> {
    let mut bits = 0;
    for token in list.split([' ', '\t']).filter(|t| !t.is_empty()) {
        bits |= token_bit(token)?;
    }
    Some(bits)
}

/// The MOTD file's items for text language `language` and
/// territory `territory`: every section but `ChatFilter`, in file order, whose
/// `exact` tokens all match (`exact & mask == exact`) and whose `partial`
/// tokens, if any, match one (`partial & mask != 0`), where `mask = (0x10000 <<
/// territory) | (1 << language)`; its `header` and `text`. A section with an
/// unknown token is skipped. The file is UTF-16LE with a byte-order mark; `;`
/// starts a comment line. Assumed: `key=value`, the value trimmed and one pair
/// of surrounding double quotes removed; a repeated section name starts a new
/// section.
#[must_use]
pub fn file_items(file: &[u8], language: u32, territory: u32) -> Vec<FileItem> {
    let units: Vec<u16> = file
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&p| u16::from_le_bytes(p))
        .collect();
    let text = String::from_utf16_lossy(&units);
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    let mask =
        0x1_0000u32.checked_shl(territory).unwrap_or(0) | 1u32.checked_shl(language).unwrap_or(0);
    let mut sections: Vec<(String, Vec<(String, String)>)> = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with(';') {
            continue;
        }
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            sections.push((name.trim().to_owned(), Vec::new()));
        } else if let (Some((key, value)), Some((_, keys))) =
            (line.split_once('='), sections.last_mut())
        {
            let value = value.trim();
            let value = value
                .strip_prefix('"')
                .and_then(|v| v.strip_suffix('"'))
                .unwrap_or(value);
            keys.push((key.trim().to_ascii_lowercase(), value.to_owned()));
        }
    }
    let get = |keys: &[(String, String)], key: &str| {
        keys.iter()
            .find(|(k, _)| k == key)
            .map_or(String::new(), |(_, v)| v.clone())
    };
    sections
        .iter()
        .filter(|(name, _)| !name.eq_ignore_ascii_case("ChatFilter"))
        .filter(|(_, keys)| {
            let (Some(exact), Some(partial)) = (
                token_bits(&get(keys, "exact")),
                token_bits(&get(keys, "partial")),
            ) else {
                return false;
            };
            exact & mask == exact && (partial == 0 || partial & mask != 0)
        })
        .map(|(_, keys)| FileItem {
            header: strip_markup(&get(keys, "header")),
            text: strip_markup(&get(keys, "text")),
        })
        .collect()
}

/// `s` without its `<…>` tags (see [`FileItem`]).
fn strip_markup(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out
}
