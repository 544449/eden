//! The failure set of the encoded-string parser.
//!
//! The retail client aborts on a malformed string. **Eden returns `Err` where
//! the client aborts.** That divergence is deliberate and is the reason this
//! type exists: a coded string can arrive from the network, and a process
//! abort on hostile input is not an acceptable behaviour to be compatible with.
//!
//! Positions are **unit indices**, not byte offsets: the encoding is a sequence
//! of 16-bit code units.

/// Which production the parser was in when the input ran out.
///
/// This keeps the places where the data can end early apart, so a truncation
/// report names the production that wanted more input.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[non_exhaustive]
pub enum Production {
    /// A segment's piece loop or parameter loop.
    Segment,
    /// The string-id head.
    StringId,
    /// A base-`0x7F00` value chain.
    ValueChain,
    /// A run of literal code units.
    LiteralRun,
    /// A parameter introducer.
    Param,
}

impl core::fmt::Display for Production {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let name = match *self {
            Self::Segment => "segment",
            Self::StringId => "string id",
            Self::ValueChain => "value chain",
            Self::LiteralRun => "literal run",
            Self::Param => "parameter",
        };
        f.write_str(name)
    }
}

/// Why an encoded string could not be parsed.
///
/// Allocation-free: every variant is `Copy` and carries plain scalars, so
/// constructing one on a hot rejection path (the fuzz target rejects millions)
/// costs nothing.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum EncStrError {
    /// The input was not a whole number of UTF-16 code units.
    ///
    /// The client is handed a `wchar_t const*` and cannot observe a half unit.
    /// Eden takes bytes, so it can, and rejects them rather than silently
    /// dropping the odd byte.
    #[error("input is {len} bytes, which is not a whole number of 16-bit code units")]
    OddByteLength {
        /// Length of the input in bytes.
        len: usize,
    },

    /// The first code unit was not a value word.
    ///
    /// This rule lives at the API door, not in the grammar: a string starting
    /// with `CONCAT_LITERAL` is grammatical but is rejected before decoding.
    #[error("leading unit {unit:#06x} is not a value word")]
    LeadingUnitNotValueWord {
        /// The offending first unit.
        unit: u16,
    },

    /// The input ended while `while_parsing` still needed units.
    #[error("at unit {at}: input ended while parsing a {while_parsing}")]
    UnexpectedEnd {
        /// Unit index the parser had reached.
        at: usize,
        /// The production that wanted another unit.
        while_parsing: Production,
    },

    /// `TERM_FINAL` (`0x0000`) appeared somewhere other than the last unit.
    #[error("at unit {at}: TERM_FINAL is not the last unit ({len} units total)")]
    TermFinalNotLast {
        /// Unit index of the offending `0x0000`.
        at: usize,
        /// Total units in the input.
        len: usize,
    },

    /// `TERM_INTERMEDIATE` (`0x0001`) was the last unit.
    ///
    /// A nested segment or literal run must be followed by something.
    #[error("at unit {at}: TERM_INTERMEDIATE is the last unit, nothing follows it")]
    TermIntermediateAtEnd {
        /// Unit index of the offending `0x0001`.
        at: usize,
    },

    /// The segment closed before the end of the input, leaving a tail.
    ///
    /// At the API door: the grammar accepts a segment closed by a top-level
    /// `TERM_INTERMEDIATE`, and the door then rejects it because units are left
    /// over.
    #[error("at unit {at}: segment closed with {} units left of {len}", len.saturating_sub(*at))]
    TrailingUnits {
        /// Unit index where the segment closed.
        at: usize,
        /// Total units in the input.
        len: usize,
    },

    /// A code unit below `STRING_CHAR_FIRST` appeared inside a literal run.
    ///
    /// `STRING_CHAR_FIRST` is `0x000A`, so `U+000A` (newline) through `U+000F`
    /// are *accepted*; only `0x0002`-`0x0009` fail.
    #[error("at unit {at}: {unit:#06x} is not a legal literal character")]
    InvalidLiteralChar {
        /// Unit index of the offending unit.
        at: usize,
        /// The offending unit.
        unit: u16,
    },

    /// A value word was required and the unit present was not one.
    #[error("at unit {at}: expected a value word, found {unit:#06x}")]
    ExpectedValueWord {
        /// Unit index of the offending unit.
        at: usize,
        /// The offending unit.
        unit: u16,
    },

    /// A parameter introducer was required and the unit present was not one.
    ///
    /// A parameter introducer is `0x0101 <= w <= 0x010F`.
    #[error("at unit {at}: expected a parameter introducer, found {unit:#06x}")]
    ExpectedParam {
        /// Unit index of the offending unit.
        at: usize,
        /// The offending unit.
        unit: u16,
    },

    /// Nesting exceeded [`crate::MAX_NESTING_DEPTH`].
    ///
    /// **Eden-only — a deliberate incompatibility.** The client's validator,
    /// its substitution and GWCA's `EncStr_Validate` all recurse with no
    /// depth counter, so a crafted
    /// string is a stack-overflow vector in every existing implementation.
    /// Eden refuses instead. No real string comes close to the cap.
    #[error("at unit {at}: nesting deeper than the {limit}-level cap")]
    NestingTooDeep {
        /// Unit index where the cap was hit.
        at: usize,
        /// The cap that was exceeded.
        limit: u32,
    },
}
