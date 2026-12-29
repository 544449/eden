//! GWToolbox's String Decoder rules
//! (`Windows/StringDecoderWindow.cpp`, `upstream/dev`): the "Encoded string"
//! text read as code units, an "Encoded string id" written into it, and a
//! map's name id. The host prints the units into the chat, as GWToolbox's
//! `WriteChat(CHANNEL_GLOBAL, decoded)`: Eden's chat decodes them with its
//! one encoded-string decoder (`eden_text`, through the string service), so
//! nothing here decodes.
//!
//! | here | GWToolbox |
//! |---|---|
//! | [`units_of`] | `GetEncodedString`: `\xHHHH` escapes become `0xHHHH` tokens; whitespace-separated tokens, `0x`-prefixed or bare hex, each below `0xffff`; any other token refuses the whole text (`Log::Error`, an empty string) |
//! | [`id_text`] | `Draw`: a non-zero id through `UInt32ToEncStr`, each unit `0x%04x`, space-separated, into the text box |
//! | [`map_name_id`] | "Decode Map Name": `GetMapInfo(map_id)->name_id` |
//!
//! **OURS:** the id's units are Eden's encoder's (`eden_text::encode_u32`,
//! the client's logarithmic form; GWCA's linear one fails above
//! `0x37B00`). Units the chat's validator refuses print nothing.
//!
//! Source: behaviour transcribed from GWToolbox++
//! `StringDecoderWindow.cpp` (`upstream/dev`, MIT). The encoder is the
//! client's form; GWCA is named only where its encoder fails.

use std::fmt::Write as _;

use crate::maps::world_map::tables::MapTables;

/// `GetEncodedString`: `text`'s code units, or `None` when a token is not a
/// unit below `0xffff` or the units are not a valid coded string (the
/// chat's validator, the terminator added).
#[must_use]
pub fn units_of(text: &str) -> Option<Vec<u16>> {
    let text = unescape(text);
    let mut units = Vec::new();
    for token in text.split_whitespace() {
        let (digits, radix) = token
            .strip_prefix("0x")
            .or_else(|| token.strip_prefix("0X"))
            .map_or((token, 16), |d| (d, 16));
        let v = u32::from_str_radix(digits, radix).ok()?;
        if v >= 0xffff {
            return None;
        }
        units.push(u16::try_from(v).ok()?);
    }
    if units.is_empty() {
        return None;
    }
    let mut terminated = units.clone();
    terminated.push(eden_text::TERM_FINAL);
    crate::chat::line::valid(&terminated).then_some(units)
}

/// `\x` followed by one to four hex digits becomes `0x<digits> ` (the
/// regex `\\x([0-9a-fA-F]{1,4})` → `0x$1 `).
fn unescape(text: &str) -> String {
    if !text.contains("\\x") {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("\\x") {
        out.push_str(rest.get(..at).unwrap_or_default());
        let after = rest.get(at.saturating_add(2)..).unwrap_or_default();
        let n = after
            .chars()
            .take(4)
            .take_while(char::is_ascii_hexdigit)
            .count();
        if n == 0 {
            out.push_str("\\x");
        } else {
            out.push_str("0x");
            out.push_str(after.get(..n).unwrap_or_default());
            out.push(' ');
        }
        rest = after.get(n..).unwrap_or_default();
    }
    out.push_str(rest);
    out
}

/// `units` (from [`units_of`], so valid) as a wire text for the
/// string service, to decode in a chosen language
/// (`StringService::request_in`): terminated as a coded string on the wire
/// is (`TERM_FINAL`), which the decode requires.
#[must_use]
pub fn wire_of(mut units: Vec<u16>) -> crate::ui_strings::WireText {
    if units.last() != Some(&eden_text::TERM_FINAL) {
        units.push(eden_text::TERM_FINAL);
    }
    crate::ui_strings::WireText::from_wire(units)
}

/// The id's units as GWToolbox writes them into the text box: `0x%04x`,
/// space-separated; `None` for id 0 (left as it was).
#[must_use]
pub fn id_text(id: u32) -> Option<String> {
    if id == 0 {
        return None;
    }
    let mut s = String::new();
    for (i, u) in eden_text::encode_u32(id).into_iter().enumerate() {
        if i > 0 {
            s.push(' ');
        }
        let _ = write!(s, "0x{u:04x}");
    }
    Some(s)
}

/// A map's name id; `None` past the table or for a map without one.
#[must_use]
pub fn map_name_id(tables: &MapTables, map_id: u32) -> Option<u32> {
    let row = tables.outposts.get(usize::try_from(map_id).ok()?)?;
    Some(row[2]).filter(|&id| id != 0)
}

#[cfg(test)]
mod tests {
    use super::{units_of, wire_of};

    /// The typed units go to the decoder terminated, once: unterminated,
    /// every decode failed, so "Decode as" showed nothing and Copy had
    /// nothing to copy. Catches the terminator dropped.
    #[test]
    fn a_typed_string_reaches_the_decoder_terminated() {
        let units = units_of("0x8101 0x2c3e").expect("valid");
        assert_eq!(units.last(), Some(&0x2c3e));
        let wire = wire_of(units);
        assert_eq!(wire.units(), [0x8101, 0x2c3e, eden_text::TERM_FINAL]);
        let again = wire_of(wire.units().to_vec());
        assert_eq!(again.units(), wire.units(), "not twice");
    }
}
