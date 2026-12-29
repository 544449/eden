//! An item's coded strings as the item census log writes
//! them (`eden-cli`'s `item_census`, `EDEN_ITEM_LOG`): the raw words, every
//! literal run written as `<name>` (a customized item's name and an
//! inscription's "for X" carry a player name as a literal).
//!
//! The literals are found by parsing the string (`eden_text::parse`: the
//! `CONCAT_LITERAL` runs and the `0x0107`–`0x0109` literal parameters, at any
//! depth) and then replaced where their units stand in the raw words. A
//! literal's units may, in principle, also match a run of coded words: that
//! over-redacts, never under-redacts. A string that does not parse is not
//! written at all (it may hold anything).
//!
//! Eden-original (a diagnostics log).

use eden_text::{CodedString, Param, Piece};

use crate::ui_strings::WireText;

/// The marker written for a literal run.
pub const NAME_MARK: &str = "<name>";

/// `units` as space-separated 4-digit hex words with every literal run
/// written as [`NAME_MARK`]; `"<unparsed>"` when the string does not parse.
#[must_use]
pub fn redacted_words(units: &[u16]) -> String {
    let bytes: Vec<u8> = units.iter().flat_map(|u| u.to_le_bytes()).collect();
    let Ok(parsed) = eden_text::parse(&bytes) else {
        return "<unparsed>".to_owned();
    };
    let mut literals = Vec::new();
    collect_literals(&parsed, &mut literals);
    let mut out = Vec::new();
    let mut i = 0;
    while i < units.len() {
        let hit = literals
            .iter()
            .filter(|l| !l.is_empty())
            .find(|l| units.get(i..i.saturating_add(l.len())) == Some(l.as_slice()));
        if let Some(l) = hit {
            out.push(NAME_MARK.to_owned());
            i = i.saturating_add(l.len());
        } else {
            out.push(format!("{:04x}", units.get(i).copied().unwrap_or(0)));
            i = i.saturating_add(1);
        }
    }
    out.join(" ")
}

/// `text` with every literal run replaced by the characters of
/// [`NAME_MARK`], so it can be resolved and written down (the bug report's
/// item readout); `None` when it does not parse, or when a literal other than
/// the mark is still there afterwards.
#[must_use]
pub fn without_literals(text: &WireText) -> Option<WireText> {
    let literals_of = |units: &[u16]| {
        let bytes: Vec<u8> = units.iter().flat_map(|u| u.to_le_bytes()).collect();
        let mut found = Vec::new();
        collect_literals(&eden_text::parse(&bytes).ok()?, &mut found);
        Some(found)
    };
    let units = text.units();
    let mut literals = literals_of(units)?;
    literals.retain(|l| !l.is_empty());
    if literals.is_empty() {
        return Some(text.clone());
    }
    let mark: Vec<u16> = NAME_MARK.encode_utf16().collect();
    let mut out = Vec::with_capacity(units.len());
    let mut i = 0;
    while let Some(&unit) = units.get(i) {
        // A literal stands right behind the unit that opens it.
        let opened = out.last().is_some_and(|&u| {
            u == eden_text::CONCAT_LITERAL
                || (eden_text::PARAM_LITERAL_FIRST..=eden_text::PARAM_LITERAL_LAST).contains(&u)
        });
        let hit = literals.iter().filter(|_| opened).find(|l| {
            let end = i.saturating_add(l.len());
            units.get(i..end) == Some(l.as_slice())
                && units
                    .get(end)
                    .is_none_or(|&u| u <= eden_text::CONCAT_LITERAL)
        });
        if let Some(l) = hit {
            out.extend_from_slice(&mark);
            i = i.saturating_add(l.len());
        } else {
            out.push(unit);
            i = i.saturating_add(1);
        }
    }
    let clean = literals_of(&out)?
        .iter()
        .all(|l| l.is_empty() || *l == mark);
    clean.then(|| WireText::from_wire(out))
}

/// Every literal run's units in `s`, nested segments included.
fn collect_literals(s: &CodedString, out: &mut Vec<Vec<u16>>) {
    for piece in &s.pieces {
        match piece {
            Piece::Literal(text) => out.push(text.clone()),
            Piece::Coded(c) => {
                for p in &c.params {
                    match p {
                        Param::Literal { text, .. } => out.push(text.clone()),
                        Param::Segment { inner, .. } => collect_literals(inner, out),
                        Param::Number { .. } => {}
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{redacted_words, without_literals};
    use crate::ui_strings::WireText;

    /// A coded name is written word for word; a literal parameter's text (a
    /// customized item's "for <player>") is written as `<name>`, the words
    /// around it kept; an unparsable string is not written. Catches a literal
    /// written through, or the coded words dropped.
    #[test]
    fn literals_are_written_as_name_and_the_rest_word_for_word() {
        // `0x8102 0x1234`, terminated: a two-word id.
        assert_eq!(redacted_words(&[0x8102, 0x1234, 0]), "8102 1234 0000");
        // A template with `%str1%` = the literal "Abc" (0x107 … 0x1).
        let named = [0x0a35, 0x0107, 0x41, 0x62, 0x63, 0x0001, 0];
        let w = redacted_words(&named);
        assert_eq!(w, "0a35 0107 <name> 0001 0000");
        assert!(!w.contains("0041"));
        assert_eq!(redacted_words(&[0x0001]), "<unparsed>");
    }

    /// A literal is replaced where it stands, also inside a nested segment, and
    /// only there: the coded words around it stay, and a string without one is
    /// unchanged. Catches a name handed to the string service, and a coded
    /// string broken by the replacement.
    #[test]
    fn a_literal_is_replaced_before_the_string_is_resolved() {
        let without = |units: &[u16]| {
            without_literals(&WireText::from_wire(units.to_vec())).map(|w| w.units().to_vec())
        };
        let mark: Vec<u16> = "<name>".encode_utf16().collect();
        let around = |name: &[u16]| {
            let mut s = vec![0x0a35, 0x010a, 0x0a36, 0x0107];
            s.extend_from_slice(name);
            s.extend_from_slice(&[0x0001, 0x0001, 0]);
            s
        };
        // The literal's one unit is also a coded word of the string.
        for name in [&[0x41, 0x62, 0x63][..], &[0x0a36][..]] {
            assert_eq!(without(&around(name)), Some(around(&mark)));
        }
        let plain = [0x0a35, 0x010a, 0x0a36, 0x0001, 0];
        assert_eq!(without(&plain), Some(plain.to_vec()));
        assert_eq!(without(&[0x0001]), None);
    }
}
