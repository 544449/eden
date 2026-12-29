//! Player names in a `94` line, which carries them only as player-table slots (template
//! arguments 13 to 15).
//!
//! It runs on every `94` text, slot 0 and player slot alike, after the
//! coded-text validation, over the whole string, nested segments included:
//! each **numeric** parameter of slot 13–15 (`0x10D`–`0x10F`, value `v`)
//! becomes
//!
//! - `resolver(v)` non-null: a nested segment of the same rank, word
//!   `0x10A + (slot − 13)`, holding the resolver's coded string up to its NUL,
//!   then `TERM_INTERMEDIATE`;
//! - null: an empty literal of that rank, `0x107 + (slot − 13)`,
//!   `TERM_INTERMEDIATE`.
//!
//! The resolver answers the player's coded name (template `0xaa9`), or the own override name
//! for the own slot (not done), or null for a slot past the table. A value at or past
//! `0x10000000` resolves to null.
//!
//! Eden walks the parsed string ([`fn@eden_text::parse`]) rather than the units,
//! so a `0x10D` inside literal text or a value chain is never mistaken for a
//! parameter (the grammar is positional, `eden_text::parse`'s module docs),
//! and writes it back in canonical form: a value chain re-encodes with the
//! fewest words (`eden_text::encode_u32`), and a nested segment's leading
//! `CONCAT_CODED` is not kept — both are the same string to the parser. A
//! security field (an encrypted id) is written back with
//! [`eden_text::encode_u64`]: the observer join line carries one
//! (`0x706` + a password, then `0x10D` the player). One whose re-encoding would
//! lose its `MORE` bit (a value below `0x7F00`, which would read as a
//! parameter) leaves the string as it is.

use eden_text::{
    CONCAT_CODED, CONCAT_LITERAL, CodedString, Param, Piece, TERM_FINAL, TERM_INTERMEDIATE,
    WORD_BIT_MORE, encode_u32, encode_u64,
};

/// The first and last parameter slot replaced (text parameters 13 and 15).
const FIRST_SLOT: u8 = 13;
/// See [`FIRST_SLOT`].
const LAST_SLOT: u8 = 15;

/// A parameter word: `0x100 + slot`; a nested segment's: `0x103 + slot`.
const PARAM_BASE: u16 = 0x100;
/// See [`PARAM_BASE`].
const SEGMENT_BASE: u16 = 0x103;
/// `0x107`: the first literal parameter (`%str1%`).
const STR1_LITERAL: u16 = 0x107;

/// `text` (coded units, terminated) with every slot-13–15 number replaced
/// by `resolve(value)`'s coded string (terminated or not), or by an empty
/// literal where it answers `None`. `None`: `text` does not parse, carries a
/// security field that would not re-encode, or the result does not validate.
pub fn affix_names(text: &[u16], resolve: impl Fn(u32) -> Option<Vec<u16>>) -> Option<Vec<u16>> {
    let parsed = eden_text::parse(&bytes(text)).ok()?;
    let mut out = Vec::with_capacity(text.len());
    write_segment(&parsed, &resolve, &mut out, TERM_FINAL)?;
    eden_text::parse(&bytes(&out)).is_ok().then_some(out)
}

fn bytes(units: &[u16]) -> Vec<u8> {
    units.iter().flat_map(|u| u.to_le_bytes()).collect()
}

/// One segment, closed by `term`.
fn write_segment(
    segment: &CodedString,
    resolve: &impl Fn(u32) -> Option<Vec<u16>>,
    out: &mut Vec<u16>,
    term: u16,
) -> Option<()> {
    for (index, piece) in segment.pieces.iter().enumerate() {
        match piece {
            Piece::Literal(run) => {
                out.push(CONCAT_LITERAL);
                out.extend_from_slice(run);
                out.push(TERM_INTERMEDIATE);
            }
            Piece::Coded(coded) => {
                if index > 0 {
                    out.push(CONCAT_CODED);
                }
                out.extend(encode_u32(coded.id));
                if let Some(security) = coded.security {
                    let chain = encode_u64(security);
                    // The parser finds the field by its first word's MORE bit.
                    if chain.first().is_none_or(|&w| w & WORD_BIT_MORE == 0) {
                        return None;
                    }
                    out.extend(chain);
                }
                for param in &coded.params {
                    write_param(param, resolve, out)?;
                }
            }
        }
    }
    out.push(term);
    Some(())
}

fn write_param(
    param: &Param,
    resolve: &impl Fn(u32) -> Option<Vec<u16>>,
    out: &mut Vec<u16>,
) -> Option<()> {
    match param {
        Param::Number { slot, value } if (FIRST_SLOT..=LAST_SLOT).contains(slot) => {
            // In range by the guard: 0..=2.
            let rank = u16::from(slot.wrapping_sub(FIRST_SLOT));
            match resolve(*value) {
                Some(coded) => {
                    out.push(eden_text::PARAM_SEGMENT_FIRST.wrapping_add(rank));
                    // Up to its NUL.
                    let name = coded.split(|&u| u == TERM_FINAL).next().unwrap_or(&[]);
                    out.extend_from_slice(name);
                }
                None => out.push(STR1_LITERAL.wrapping_add(rank)),
            }
            out.push(TERM_INTERMEDIATE);
        }
        Param::Number { slot, value } => {
            out.push(PARAM_BASE.wrapping_add(u16::from(*slot)));
            out.extend(encode_u32(*value));
        }
        Param::Literal { slot, text } => {
            out.push(PARAM_BASE.wrapping_add(u16::from(*slot)));
            out.extend_from_slice(text);
            out.push(TERM_INTERMEDIATE);
        }
        Param::Segment { slot, inner } => {
            out.push(SEGMENT_BASE.wrapping_add(u16::from(*slot)));
            write_segment(inner, resolve, out, TERM_INTERMEDIATE)?;
        }
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::affix_names;
    use eden_text::encode_u32;

    /// `id` with the given parameter units, terminated.
    fn coded(id: u32, params: &[u16]) -> Vec<u16> {
        let mut units = encode_u32(id);
        units.extend_from_slice(params);
        units.push(0);
        units
    }

    /// A slot's coded name: `0xaa9(7 name)`.
    fn name(text: &str) -> Vec<u16> {
        let mut units = encode_u32(0xaa9);
        units.push(0x107);
        units.extend(text.encode_utf16());
        units.extend([1, 0]);
        units
    }

    fn resolver(slot: u32) -> Option<Vec<u16>> {
        (slot == 6).then(|| name("Ab Cd"))
    }

    /// `units` without its terminator.
    fn inner(units: &[u16]) -> &[u16] {
        units.split_last().map_or(units, |(_, rest)| rest)
    }

    /// `0x10D v` becomes `0x10A <name> 1`; an unknown slot an empty
    /// `0x107 1`; slot 15 keeps its rank (`0x10C`); other numbers stay.
    #[test]
    fn numbers_13_to_15_become_the_slots_names() {
        let mut params = vec![0x101];
        params.extend(encode_u32(5));
        params.push(0x10D);
        params.extend(encode_u32(6));
        params.push(0x10E);
        params.extend(encode_u32(9));
        params.push(0x10F);
        params.extend(encode_u32(6));
        let out = affix_names(&coded(0x1234, &params), resolver).expect("valid");
        let n = name("Ab Cd");
        let inner = inner(&n);
        let mut want = vec![0x101];
        want.extend(encode_u32(5));
        want.push(0x10A);
        want.extend_from_slice(inner);
        want.extend([1, 0x108, 1, 0x10C]);
        want.extend_from_slice(inner);
        want.push(1);
        let want = coded(0x1234, &want);
        assert_eq!(out, want);
    }

    /// The walk is positional: a literal `U+010D` and a value word `0x10D`
    /// are not parameters; nested segments are walked; a string without a
    /// slot number comes back unchanged.
    #[test]
    fn only_parameter_position_is_replaced_and_segments_are_walked() {
        // 0x55(7 "č", 10 0x66(13 6)): the literal keeps its U+010D.
        let mut nested = encode_u32(0x66);
        nested.push(0x10D);
        nested.extend(encode_u32(6));
        nested.push(1);
        let mut params = vec![0x107, 0x10D, 1, 0x10A];
        params.extend_from_slice(&nested);
        let out = affix_names(&coded(0x55, &params), resolver).expect("valid");
        let n = name("Ab Cd");
        let mut want_nested = encode_u32(0x66);
        want_nested.push(0x10A);
        want_nested.extend_from_slice(inner(&n));
        want_nested.extend([1, 1]);
        let mut want = vec![0x107, 0x10D, 1, 0x10A];
        want.extend_from_slice(&want_nested);
        assert_eq!(out, coded(0x55, &want));
        // String id 0x10D (a value word) with no parameters: unchanged.
        let plain = coded(0x0D, &[]);
        assert_eq!(affix_names(&plain, resolver), Some(plain.clone()));
        // A literal piece and a concatenation round-trip.
        let mut cat = encode_u32(0x77);
        cat.extend([2]);
        cat.extend(encode_u32(0x78));
        cat.extend([3, 0x41, 1, 0]);
        assert_eq!(affix_names(&cat, resolver), Some(cat.clone()));
    }

    /// An encrypted id keeps its security field and still has its player
    /// named — the observer join line's shape (`0x706` + a password, then
    /// `0x10D` the player; the password here is invented).
    #[test]
    fn a_security_field_is_kept_and_its_slot_named() {
        let password = eden_text::encode_u64(0x0123_4567_89AB);
        let mut head = encode_u32(0x706);
        head.extend_from_slice(&password);
        let mut text = head.clone();
        text.push(0x10D);
        text.extend(encode_u32(6));
        text.push(0);
        let out = affix_names(&text, resolver).expect("re-encoded");
        let mut want = head;
        want.push(0x10A);
        want.extend_from_slice(inner(&name("Ab Cd")));
        want.extend([1, 0]);
        assert_eq!(out, want);
        // A password that would lose its MORE bit is left alone.
        let mut small = encode_u32(0x706);
        small.extend([0x8100, 0x0105, 0x10D]);
        small.extend(encode_u32(6));
        small.push(0);
        assert_eq!(affix_names(&small, resolver), None);
    }

    /// Malformed input is refused, not repaired.
    #[test]
    fn a_string_that_does_not_parse_is_refused() {
        assert_eq!(
            affix_names(&[0x5, 0], resolver),
            None,
            "a control unit first"
        );
        assert_eq!(affix_names(&[0x101], resolver), None, "no terminator");
        assert_eq!(affix_names(&[], resolver), None);
    }
}
