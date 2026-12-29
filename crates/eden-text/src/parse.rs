//! The encoded-string grammar: a position-directed recursive-descent parser.
//!
//! # Why this is not a tokenizer
//!
//! The encoding is **context-sensitive**. Code
//! units `0x0101`–`0x010F` are parameter introducers *only in parameter
//! position*. Inside a literal run the same units are ordinary Latin
//! Extended-A characters. In value position they are value words — `0x0101` is
//! also "digit 1" and `0x010A` is also "digit 10".
//!
//! So a scan for a magic unit is wrong by construction, and that single mistake
//! accounts for most of the defects in the reference projects: GWToolbox's
//! `ChatFilter::GetSegment` does `wcschr(encoded_string, 0x10a)`, which also
//! matches the value word for digit 10 and any literal `U+010A`; `Py4GW` treats
//! `0x0107`–`0x0109` as numeric and carries a hand-written "ambiguous case"
//! recovery for the corruption that causes. **There is no ambiguity in the
//! format — the distinction is positional**, and this parser is driven by what
//! it expects, never by what it sees.
//!
//! The structure is segments, string ids, parameters and literal runs. Where GWCA
//! disagrees, the game's behaviour is followed. `tests::expected_verdicts` pins what
//! is accepted.
//!
//! # Parser bounds
//!
//! **Minimum valid input.** Four bytes — two code units: one value word and
//! `TERM_FINAL`, e.g. `0x0100 0x0000`, which is string id 0 with no parameters.
//! Anything shorter is [`EncStrError::UnexpectedEnd`]. The empty slice is
//! rejected, not treated as an empty string.
//!
//! **Maximum allocation.** `O(input)`, with a small constant and no
//! input-derived count anywhere. Every `Vec` element this parser pushes — a
//! piece, a parameter, a literal code unit — consumes at least one code unit of
//! input first, so the total element count across the whole tree is bounded by
//! `input.len() / 2`. There is no length field to lie about, so
//! `Cursor::bounded_count` has nothing to guard here; the bound comes from the
//! input being consumed, not from a claim being believed. Recursion depth is
//! capped separately at [`crate::MAX_NESTING_DEPTH`].
//!
//! **Truncation, unknown version, invalid offset.** Truncation at any offset
//! returns [`EncStrError::UnexpectedEnd`] naming the production that wanted
//! another unit; the fuzz target and a property test both sweep truncation at
//! every offset. The format carries **no version field**, so there is no
//! unknown-version case — the terminator and control-code vocabulary are fixed
//! and a unit outside them is a typed error, not a version guess. There are no
//! offsets in the format: it is a pure sequence with no back-references, so
//! there is no invalid-offset case either. Every read goes through a
//! bounds-checked cursor, so a hostile input cannot induce an out-of-bounds
//! read; the retail client aborts the process on all of these
//! and Eden returns `Err`.

use crate::cursor::UnitCursor;
use crate::error::{EncStrError, Production};
use crate::value;
use crate::{
    CONCAT_CODED, CONCAT_LITERAL, MAX_NESTING_DEPTH, PARAM_FIRST, PARAM_LAST, PARAM_LITERAL_FIRST,
    PARAM_LITERAL_LAST, PARAM_SEGMENT_FIRST, PARAM_SEGMENT_LAST, STRING_CHAR_FIRST, TERM_FINAL,
    TERM_INTERMEDIATE, WORD_BIT_MORE, WORD_VALUE_BASE,
};

/// A parsed encoded string: a sequence of concatenated pieces.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct CodedString {
    /// The concatenated pieces, in wire order.
    pub pieces: Vec<Piece>,
}

/// One concatenated piece of a segment.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Piece {
    /// A run of raw code units, introduced by `CONCAT_LITERAL`.
    Literal(Vec<u16>),
    /// A localized-template reference with its parameters.
    Coded(Coded),
}

/// A reference to a localized template, plus the arguments to fill it with.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Coded {
    /// The string id — an index into the per-language text table.
    ///
    /// **Structural validity does not imply a usable id**: an out-of-range id
    /// crashes the retail client, and GWCA range-checks before every
    /// `AsyncDecodeStr` for exactly that reason. Range-checking belongs to the
    /// string-table layer, which this crate deliberately does not depend on.
    pub id: u32,
    /// The optional 64-bit security field ("password") for an encrypted entry.
    ///
    /// Opaque at parse time; decryption belongs to the string-table layer.
    ///
    /// **This is key material, and it is attacker-reachable.** A non-zero field
    /// is the key of an encrypted string-table entry: it travels *inside the
    /// encoded string*, which for a server-sent string means it arrives from
    /// the network. Two consequences for whoever implements the decryption:
    ///
    /// - The encrypted subset of the string table **cannot be decoded from
    ///   the archive alone** — the ciphertext is in the archive but the key never
    ///   is. Any offline "decode every string" goal is unreachable for those
    ///   ids; the unencrypted path (`baseChar`/`bitsPerChar` unpacking, and the
    ///   raw-UTF-16 special case) is verifiable offline, the end-to-end
    ///   decrypt is not.
    /// - Treat the value as untrusted input to a cryptographic routine, not as
    ///   a trusted constant.
    ///
    /// Its presence is detected purely by the unit after the id chain having
    /// bit `0x8000` — a parameter code (`0x0101`–`0x010F`) never does. A parser
    /// that assumes a parameter follows the id mis-parses every encrypted
    /// string.
    pub security: Option<u64>,
    /// The parameters, in wire order.
    pub params: Vec<Param>,
}

/// One parameter of a coded piece.
///
/// `slot` is the **logical** slot the localized template refers to:
/// `%num1%`–`%num6%` are slots 1–6, `%str1%`–`%str3%` are slots 7–9. Slots
/// 13–15 have no template token at all — only their wire shape is known.
///
/// Slots 7–9 have **two wire flavours** for one logical slot: `0x0107`–`0x0109`
/// carry literal text and `0x010A`–`0x010C` carry a nested coded segment. The
/// variant is that flag, so the distinction survives a round trip rather than
/// being flattened away.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Param {
    /// A numeric parameter: slots 1–6 and 13–15.
    Number {
        /// Logical slot, `w - 0x0100`.
        slot: u8,
        /// The decoded value.
        value: u32,
    },
    /// A literal-text parameter: slots 7–9, wire codes `0x0107`–`0x0109`.
    Literal {
        /// Logical slot, `w - 0x0100`.
        slot: u8,
        /// The raw code units, terminator excluded.
        text: Vec<u16>,
    },
    /// A nested coded parameter: slots 7–9, wire codes `0x010A`–`0x010C`.
    Segment {
        /// Logical slot, `w - 0x0103`.
        slot: u8,
        /// The nested segment.
        inner: CodedString,
    },
}

/// Whether a coded piece's parameter loop ended the segment or handed control
/// back to the piece loop.
///
/// `1`/`0` terminate the segment, while `2`/`3` go back to the piece loop
/// *without being consumed*.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum PieceEnd {
    /// A `TERM_*` unit closed the whole segment.
    SegmentClosed,
    /// A `CONCAT_*` unit starts another piece; it has not been consumed.
    MorePieces,
}

/// Parses an encoded string from its little-endian UTF-16 bytes.
///
/// `bytes` must be **exactly** the encoded string including its terminating
/// `0x0000`, which is a grammar token and not merely a sentinel. Trailing bytes
/// are therefore an error, not ignored padding.
///
/// # Errors
///
/// Every variant of [`EncStrError`]; see that type.
pub fn parse(bytes: &[u8]) -> Result<CodedString, EncStrError> {
    let mut cur = UnitCursor::new(bytes)?;

    // The API door, not part of the grammar. A string beginning with a control
    // unit is grammatical but is rejected here, because the retail client
    // crashes decoding it. GWCA refuses it too.
    let first = cur.peek(Production::Segment)?;
    if u32::from(first & !WORD_BIT_MORE) < u32::from(WORD_VALUE_BASE) {
        return Err(EncStrError::LeadingUnitNotValueWord { unit: first });
    }

    let parsed = parse_segment(&mut cur, 0)?;

    // The API door: the whole input must be consumed. A segment can close early
    // (a top-level TERM_INTERMEDIATE) and leave a tail behind, which is
    // refused.
    if cur.index() != cur.len() {
        return Err(EncStrError::TrailingUnits {
            at: cur.index(),
            len: cur.len(),
        });
    }
    Ok(parsed)
}

/// The piece loop: one segment.
fn parse_segment(cur: &mut UnitCursor<'_>, depth: u32) -> Result<CodedString, EncStrError> {
    if depth > MAX_NESTING_DEPTH {
        return Err(EncStrError::NestingTooDeep {
            at: cur.index(),
            limit: MAX_NESTING_DEPTH,
        });
    }

    let mut pieces = Vec::new();
    loop {
        let at = cur.index();
        let unit = cur.peek(Production::Segment)?;

        if unit == TERM_FINAL || unit == TERM_INTERMEDIATE {
            cur.read(Production::Segment)?;
            close_segment(cur, at, unit)?;
            return Ok(CodedString { pieces });
        }

        if unit == CONCAT_LITERAL {
            cur.read(Production::Segment)?;
            pieces.push(Piece::Literal(parse_literal_run(cur)?));
            continue;
        }

        // `2` is skipped; anything else falls through to the string-id head
        // without being consumed.
        if unit == CONCAT_CODED {
            cur.read(Production::Segment)?;
        }

        let (coded, end) = parse_coded_piece(cur, depth)?;
        pieces.push(Piece::Coded(coded));
        if end == PieceEnd::SegmentClosed {
            return Ok(CodedString { pieces });
        }
    }
}

/// Validates a `TERM_*` unit's position. `at` is the terminator's own index,
/// so the cursor now sits at `at + 1`.
fn close_segment(cur: &UnitCursor<'_>, at: usize, unit: u16) -> Result<(), EncStrError> {
    if unit == TERM_INTERMEDIATE {
        if cur.index() >= cur.len() {
            return Err(EncStrError::TermIntermediateAtEnd { at });
        }
    } else if cur.index() != cur.len() {
        return Err(EncStrError::TermFinalNotLast { at, len: cur.len() });
    }
    Ok(())
}

/// The string-id head plus the parameter loop.
fn parse_coded_piece(
    cur: &mut UnitCursor<'_>,
    depth: u32,
) -> Result<(Coded, PieceEnd), EncStrError> {
    let id = value::read_u32(cur)?;

    // The end check happens before the MORE-bit test, so a string ending right
    // after its id is truncation.
    let after_id = cur.peek(Production::StringId)?;
    let security = if after_id & WORD_BIT_MORE != 0 {
        Some(value::read_u64(cur)?)
    } else {
        None
    };

    let mut params = Vec::new();
    loop {
        let at = cur.index();
        let unit = cur.peek(Production::Segment)?;

        if unit == TERM_FINAL || unit == TERM_INTERMEDIATE {
            cur.read(Production::Segment)?;
            close_segment(cur, at, unit)?;
            return Ok((
                Coded {
                    id,
                    security,
                    params,
                },
                PieceEnd::SegmentClosed,
            ));
        }

        // Deliberately not consumed: the piece loop re-reads this unit.
        if unit == CONCAT_CODED || unit == CONCAT_LITERAL {
            return Ok((
                Coded {
                    id,
                    security,
                    params,
                },
                PieceEnd::MorePieces,
            ));
        }

        if (PARAM_SEGMENT_FIRST..=PARAM_SEGMENT_LAST).contains(&unit) {
            cur.read(Production::Segment)?;
            let inner = parse_segment(cur, depth.saturating_add(1))?;
            params.push(Param::Segment {
                // 0x010A..0x010C map to slots 7..9: `w - 0x0103`.
                slot: slot_u8(unit.wrapping_sub(0x0103)),
                inner,
            });
            continue;
        }

        params.push(parse_param(cur)?);
    }
}

/// One parameter.
///
/// The caller has already handled `0x010A`–`0x010C`, so that state is
/// unreachable here.
fn parse_param(cur: &mut UnitCursor<'_>) -> Result<Param, EncStrError> {
    let at = cur.index();
    let unit = cur.read(Production::Param)?;

    if !(PARAM_FIRST..=PARAM_LAST).contains(&unit) {
        return Err(EncStrError::ExpectedParam { at, unit });
    }

    let slot = slot_u8(unit.wrapping_sub(WORD_VALUE_BASE));
    if (PARAM_LITERAL_FIRST..=PARAM_LITERAL_LAST).contains(&unit) {
        Ok(Param::Literal {
            slot,
            text: parse_literal_run(cur)?,
        })
    } else {
        Ok(Param::Number {
            slot,
            value: value::read_u32(cur)?,
        })
    }
}

/// A run of raw code units terminated by `TERM_INTERMEDIATE`.
///
/// Accepts **anything** `>= STRING_CHAR_FIRST` (`0x000A`), including a
/// newline, a lone surrogate and `0xFFFE`/`0xFFFF`. GWCA uses `0x0010` here and
/// so rejects `U+000A`–`U+000F` — including a plain newline — that the game
/// accepts.
fn parse_literal_run(cur: &mut UnitCursor<'_>) -> Result<Vec<u16>, EncStrError> {
    let mut text = Vec::new();
    loop {
        let at = cur.index();
        let unit = cur.read(Production::LiteralRun)?;
        if unit == TERM_INTERMEDIATE {
            return Ok(text);
        }
        if unit < STRING_CHAR_FIRST {
            return Err(EncStrError::InvalidLiteralChar { at, unit });
        }
        text.push(unit);
    }
}

/// Narrows a slot number that is `<= 0x0F` by construction.
///
/// Both call sites subtract from a unit already range-checked into
/// `0x0101..=0x010F`, so the value always fits; the fallback keeps the
/// narrowing total without an `unwrap` on a production path.
fn slot_u8(slot: u16) -> u8 {
    u8::try_from(slot).unwrap_or(u8::MAX)
}
