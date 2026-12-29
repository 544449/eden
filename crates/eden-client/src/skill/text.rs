//! The encoding and concatenation of coded text, as `eden_text` values rather
//! than wire units: the tree the client's encoder writes.
//!
//! The encoding `(id, parameter, value, …, 0)` is one coded piece; the wire code
//! of a parameter is `parameter + 0x100`, so `1`–`6` are `%num1%`–`%num6%`,
//! `7`–`9` literal `%str1%`–`%str3%`, `10`–`12` nested coded `%str1%`–`%str3%`
//! (`eden_text::Param`'s `slot` is the logical slot, 7–9, for both).
//! The encoding concat `(a, b)` pops `a`'s `TERM_FINAL` and writes `CONCAT_CODED`: one
//! string, `b`'s pieces after `a`'s. A coded parameter copies its source up to
//! its `TERM_FINAL`, so a multi-piece source nests whole.

use eden_text::{Coded, CodedString, Param, Piece};

/// The `%num1%` parameter.
pub const NUM1: u8 = 1;
/// The `%num2%` parameter.
pub const NUM2: u8 = 2;
/// A literal `%str1%` parameter.
pub const LITERAL1: u8 = 7;
/// A nested coded `%str1%` parameter.
pub const CODED1: u8 = 10;
/// A nested coded `%str2%` parameter.
pub const CODED2: u8 = 11;
/// A nested coded `%str3%` parameter.
pub const CODED3: u8 = 12;

/// A coded text parameter minus this is its logical slot (`0x10A` → 7).
const CODED_TO_SLOT: u8 = 3;

/// The unit the client's encoder writes before `[`, `]` or `\` in a literal
/// parameter.
const ESCAPE: u16 = 0x5C;
/// The literal units that get [`ESCAPE`] before them.
const ESCAPED: [u16; 3] = [0x5B, 0x5D, 0x5C];

/// The encoding `(id, params…)`.
#[must_use]
pub fn encode(id: u32, params: Vec<Param>) -> CodedString {
    CodedString {
        pieces: vec![Piece::Coded(Coded {
            id,
            security: None,
            params,
        })],
    }
}

/// The encoding concat `(out, tail)`: `tail`'s pieces after `out`'s. Onto an empty
/// `out` it is the string encoder, which is how a skill parameter's first append
/// behaves.
pub fn cat(out: &mut CodedString, tail: CodedString) {
    out.pieces.extend(tail.pieces);
}

/// A numeric parameter (`1`–`6`).
#[must_use]
pub fn num(param: u8, value: u32) -> Param {
    Param::Number { slot: param, value }
}

/// A literal parameter (`7`–`9`), escaped as the encoder escapes it.
#[must_use]
pub fn literal(param: u8, text: &str) -> Param {
    let mut units = Vec::with_capacity(text.len());
    for unit in text.encode_utf16() {
        if ESCAPED.contains(&unit) {
            units.push(ESCAPE);
        }
        units.push(unit);
    }
    Param::Literal {
        slot: param,
        text: units,
    }
}

/// A nested coded parameter (`10`–`12`).
#[must_use]
pub fn coded(param: u8, inner: CodedString) -> Param {
    Param::Segment {
        slot: param.saturating_sub(CODED_TO_SLOT),
        inner,
    }
}
