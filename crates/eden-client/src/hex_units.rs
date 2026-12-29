//! UTF-16 code units as four hex digits each: a character name in one of
//! Eden's text files.

use std::fmt::Write as _;

/// Hex digits per unit.
const DIGITS: usize = 4;

/// `units` as 4-hex code units.
pub(crate) fn encode(units: &[u16]) -> String {
    let mut s = String::with_capacity(units.len().saturating_mul(DIGITS));
    for u in units {
        let _ = write!(s, "{u:04x}");
    }
    s
}

/// 4-hex code units back; `None` for a bad length or digit, or more than
/// `max` units. An empty `s` is no units.
pub(crate) fn decode(s: &str, max: usize) -> Option<Vec<u16>> {
    if !s.len().is_multiple_of(DIGITS) || s.len().div_euclid(DIGITS) > max {
        return None;
    }
    (0..s.len())
        .step_by(DIGITS)
        .map(|i| u16::from_str_radix(s.get(i..i.saturating_add(DIGITS))?, 16).ok())
        .collect()
}

/// [`decode`] for a name: `None` also for no units.
pub(crate) fn decode_name(s: &str, max: usize) -> Option<Vec<u16>> {
    decode(s, max).filter(|units| !units.is_empty())
}
