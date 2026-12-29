//! Why a decode failed.
//!
//! `eden-compress` has no `tracing`: a codec with no I/O and no
//! policy holds no context worth logging, so its diagnostics *are* its error
//! type. Every variant therefore carries the numbers a caller would otherwise
//! have to reconstruct, as named fields rather than formatted into a message —
//! the same rule `eden_core::CursorError` follows.

/// A decompression failure.
///
/// Allocation-free: no `String`, no `format!`, no `Box`. Constructing one on a
/// hot rejection path costs a few register writes.
///
/// `#[non_exhaustive]`, so a new variant stays additive for downstream crates.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum CompressError {
    /// The compressed input is longer than the destination.
    ///
    /// A single hostile `FileInfoResponse` with `compressedBytes > outputBytes`
    /// reaches this, so Eden returns an error.
    #[error("compressed input is {compressed_len} bytes but the destination is only {output_len}")]
    CompressedLongerThanOutput {
        /// Length of the compressed input.
        compressed_len: u32,
        /// Length of the destination the caller supplied.
        output_len: u32,
    },

    /// Format nibble `1`: delta against an existing local copy.
    ///
    /// **No longer reachable for well-formed input** — the delta branch is
    /// implemented (and see
    /// [`crate::CompressError::DeltaBaseMissing`] for the case that replaced
    /// it). The variant is retained rather than removed because it is public
    /// API and `eden-network` names it in its own documentation; nothing in
    /// this crate constructs it.
    #[error("format nibble 1 (delta against an old source) is not implemented")]
    DeltaFormatUnsupported,

    /// Format nibble `1` arrived with no delta base to apply it to.
    ///
    /// The stream is a patch against a specific older copy of the same file,
    /// and there is no way to guess or reconstruct it: the format carries no
    /// hash, no length echo and no id. A caller that asks for a version must supply the bytes for it,
    /// which the request path makes structural.
    #[error("format nibble 1 needs a delta base and none was supplied")]
    DeltaBaseMissing,

    /// A delta reference points outside the old source.
    ///
    /// **Bounded at both ends.** The position is signed, and Eden checks
    /// `0 <= src_pos && src_pos + count <= source_len`.
    #[error(
        "delta reference of {count} bytes at old-source position {src_pos} is outside \
         the {source_len}-byte base"
    )]
    DeltaSourceOutOfRange {
        /// Where in the old source the copy would start. Signed, and a
        /// negative position is refused.
        src_pos: i64,
        /// Number of bytes the copy would read.
        count: u32,
        /// Length of the base the caller supplied.
        source_len: u32,
    },

    /// A delta copy would run past the end of the output.
    ///
    /// Separate from [`Self::BackReferenceOutOfRange`], which the window
    /// branch raises for the same physical condition, because the two say
    /// different things about *where* the decode went wrong: one is a
    /// reference into the output, the other a reference into the base, and a
    /// diagnosis that cannot tell them apart cannot tell a bad base from a
    /// desynchronised bitstream.
    #[error(
        "delta copy of {count} bytes runs past the end of the output \
         ({produced} bytes produced, {remaining} still wanted)"
    )]
    DeltaOutputOverrun {
        /// Number of bytes the copy would produce.
        count: u32,
        /// Bytes written so far.
        produced: u32,
        /// Bytes still to be written.
        remaining: u32,
    },

    /// Format nibble other than `0` or `1`: corrupt data.
    #[error("unknown compression format nibble {nibble}")]
    UnknownFormat {
        /// The top nibble of the first `u32` of the stream.
        nibble: u8,
    },

    /// The stream declared an alphabet larger than
    /// [`MAX_SYMBOL_COUNT`](crate::MAX_SYMBOL_COUNT).
    ///
    /// The alphabet size is a 16-bit field a remote peer controls. Eden fixes
    /// the scratch at compile time and rejects anything that would not fit.
    #[error("declared alphabet of {count} symbols exceeds the {max} this decoder accepts")]
    SymbolCountTooLarge {
        /// The 16-bit alphabet size read from the stream.
        count: u32,
        /// The ceiling this decoder enforces.
        max: u32,
    },

    /// A Huffman code claimed to be 32 bits or wider.
    ///
    /// The bit reader cannot shift by 32, so this is a hard stop rather than a
    /// clamp.
    #[error("Huffman code length {len} is not below 32")]
    CodeLengthTooLarge {
        /// The claimed code length.
        len: u32,
    },

    /// The tree descriptor does not describe a usable prefix code: a code was
    /// assigned after the available encodings of its length ran out, or a
    /// record named more symbols than the alphabet has left.
    ///
    /// Eden refuses rather than decode garbage. No payload in the retail
    /// archive reaches this path (see the module docs).
    #[error("malformed Huffman tree descriptor")]
    MalformedTree,

    /// A decoded symbol falls outside the alphabet the tables define: a
    /// length symbol at or above `0x11D`, or a distance symbol at or above
    /// `30`.
    ///
    /// The length and distance tables are indexed by the symbol, so Eden
    /// bounds it first.
    #[error("decoded symbol {symbol} is outside the {alphabet} alphabet")]
    SymbolOutOfAlphabet {
        /// The symbol the Huffman tree produced.
        symbol: u32,
        /// Which alphabet it was looked up in.
        alphabet: Alphabet,
    },

    /// A long code did not match any entry in the tree's large-encoding table.
    ///
    /// Nothing matches the bits, so the walk of the table ends here.
    #[error("no large-encoding entry matches the current bits")]
    NoLargeEncoding,

    /// An LZ back-reference points before the start of the output, or its
    /// copy would run past the end of it.
    #[error(
        "back-reference of {count} bytes at distance {distance} is out of range \
         ({produced} bytes produced, {remaining} still wanted)"
    )]
    BackReferenceOutOfRange {
        /// Distance behind the write cursor the copy would start at.
        distance: u32,
        /// Number of bytes the copy would produce.
        count: u32,
        /// Bytes written so far.
        produced: u32,
        /// Bytes still to be written.
        remaining: u32,
    },

    /// The decoder ran more steps than the output length can justify.
    ///
    /// A backstop for the progress invariant: a hang
    /// is a denial of service on a path a remote peer drives, so termination
    /// is enforced rather than argued.
    #[error("decode step budget of {budget} exceeded")]
    StepBudgetExceeded {
        /// The budget, derived from the destination length.
        budget: u32,
    },

    /// A decode iteration produced no output.
    ///
    /// The progress invariant, stated as a check rather
    /// than as a comment. Unreachable by construction today; if it ever fires
    /// the loop structure has changed and the step budget alone would have
    /// let a crafted stream spin.
    #[error("decode iteration made no progress")]
    NoProgress,
}

impl CompressError {
    /// How many bytes had been decoded when the failure happened, when the
    /// decoder can say.
    ///
    /// The `Integrity` variant a caller builds from this carries an `offset`:
    /// what makes a decode failure diagnosable at all. This is the honest answer to that,
    /// and it is honestly partial: **only
    /// [`BackReferenceOutOfRange`](Self::BackReferenceOutOfRange) currently
    /// records a position.** Every other failure is detected while reading the
    /// bitstream, where the meaningful position is an input *bit* offset the
    /// error does not carry.
    ///
    /// Callers should render `None` as `0` rather than inventing a number.
    /// Making it total would mean threading the output cursor into every
    /// return path — worth doing if a real diagnosis ever needs it, and not
    /// worth guessing at now.
    #[must_use]
    pub const fn output_offset(&self) -> Option<u32> {
        match *self {
            Self::BackReferenceOutOfRange { produced, .. } => Some(produced),
            _ => None,
        }
    }

    /// A short, stable label for this failure, from a **closed set of
    /// literals**.
    ///
    /// Exists so a caller can name the cause without carrying this type or its
    /// `Display` across a boundary. Runtime payloads stay off user-visible
    /// surfaces, and a decompressor's internal error text is exactly that, so
    /// the corresponding field is `&'static str`. The match is exhaustive on
    /// purpose, so a new variant is a compile error here rather than a silent
    /// `"unknown"`.
    ///
    /// These are diagnostic labels, not user-facing strings.
    #[must_use]
    pub const fn reason(&self) -> &'static str {
        match *self {
            Self::CompressedLongerThanOutput { .. } => "compressed input longer than output",
            Self::DeltaFormatUnsupported => "delta format not implemented",
            Self::DeltaBaseMissing => "delta base not supplied",
            Self::DeltaSourceOutOfRange { .. } => "delta reference out of range",
            Self::DeltaOutputOverrun { .. } => "delta copy past end of output",
            Self::UnknownFormat { .. } => "unknown format nibble",
            Self::SymbolCountTooLarge { .. } => "alphabet too large",
            Self::CodeLengthTooLarge { .. } => "code length out of range",
            Self::MalformedTree => "malformed huffman tree",
            Self::SymbolOutOfAlphabet { .. } => "symbol outside alphabet",
            Self::NoLargeEncoding => "no matching long code",
            Self::BackReferenceOutOfRange { .. } => "back-reference out of range",
            Self::StepBudgetExceeded { .. } => "decode step budget exceeded",
            Self::NoProgress => "decode made no progress",
        }
    }
}

/// Which symbol alphabet a rejected symbol was looked up in.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[non_exhaustive]
pub enum Alphabet {
    /// Literals `0x00..=0xFF` plus length symbols `0x100..=0x11C`.
    LiteralLength,
    /// Distance symbols `0..=29`.
    Distance,
    /// Delta match-length symbols `0x11D..=0x139` — nibble 1's third region of
    /// the tree-1 alphabet, indexing the same length tables as
    /// [`Self::LiteralLength`] does.
    DeltaLength,
    /// Delta offset codes `0..=123`, from nibble 1's third tree. Bit 0 is the
    /// sign, so a code is not a magnitude.
    DeltaOffset,
}

impl core::fmt::Display for Alphabet {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match *self {
            Self::LiteralLength => "literal/length",
            Self::Distance => "distance",
            Self::DeltaLength => "delta length",
            Self::DeltaOffset => "delta offset",
        })
    }
}
