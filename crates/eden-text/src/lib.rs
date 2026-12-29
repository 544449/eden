//! The game's encoded-string decoding.
//!
//! Parses to a structured tree; flattening to plain text is a separate step so
//! UI-relevant structure is not discarded at parse time. [`fn@substitute`] is that
//! second step: it fills templates supplied by a [`TemplateSource`] and returns
//! text that still carries the provenance of every run, which is the
//! information retail destroys.

pub mod cursor;
pub mod error;
pub mod fixup;
pub mod markup;
pub mod parse;
pub mod substitute;
pub mod value;

#[cfg(test)]
mod test_support;
#[cfg(test)]
mod tests;

pub use error::{EncStrError, Production};
pub use parse::{Coded, CodedString, Param, Piece, parse};
pub use substitute::{
    MAX_EXPANDED_UNITS, MAX_TEMPLATE_EXPANSIONS, MarkupSource, Origin, Resolved, Run,
    SubstituteError, TemplateSource, substitute,
};
pub use value::{encode_u32, encode_u64};

/// Maximum segment nesting this parser will follow.
///
/// **A deliberate incompatibility.** The client's validator, its
/// substitution and GWCA's `EncStr_Validate` all recurse with no depth
/// counter, so a crafted string is a stack-overflow vector in every existing
/// implementation. Each nesting
/// level costs at least one code unit of input, so without a cap a 1 MB input
/// buys half a million stack frames.
///
/// No real string comes close: the deepest known is a loot message at two
/// levels.
pub const MAX_NESTING_DEPTH: u32 = 64;

/// `TERM_FINAL` — ends the outermost segment; must be the final code unit.
pub const TERM_FINAL: u16 = 0x0000;
/// `TERM_INTERMEDIATE` — ends a nested segment or a literal run.
pub const TERM_INTERMEDIATE: u16 = 0x0001;
/// `CONCAT_CODED` — separator before the next coded piece.
pub const CONCAT_CODED: u16 = 0x0002;
/// `CONCAT_LITERAL` — introduces a raw text run.
pub const CONCAT_LITERAL: u16 = 0x0003;
/// Lowest code unit legal inside a literal run.
pub const STRING_CHAR_FIRST: u16 = 0x000A;
/// Value words are `WORD_VALUE_BASE + digit`.
pub const WORD_VALUE_BASE: u16 = 0x0100;
/// Continuation bit on a value word.
pub const WORD_BIT_MORE: u16 = 0x8000;
/// Lowest unit that introduces a parameter.
pub const PARAM_FIRST: u16 = 0x0101;
/// Highest unit that introduces a parameter.
pub const PARAM_LAST: u16 = 0x010F;
/// Lowest unit that introduces a *literal-text* parameter (slots 7–9).
pub const PARAM_LITERAL_FIRST: u16 = 0x0107;
/// Highest unit that introduces a literal-text parameter.
pub const PARAM_LITERAL_LAST: u16 = 0x0109;
/// Lowest unit that introduces a *nested coded* parameter (slots 7–9): the
/// first argument segment (`%str1%`).
pub const PARAM_SEGMENT_FIRST: u16 = 0x010A;
/// Highest unit that introduces a nested coded parameter.
pub const PARAM_SEGMENT_LAST: u16 = 0x010C;
