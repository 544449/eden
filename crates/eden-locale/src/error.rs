//! The failure set of the text-table record walk.
//!
//! Six of the seven variants are the walk refusing a malformed file. Three of
//! them correspond to a check the retail client makes and logs;
//! **two correspond to a check the client does NOT make**, and those two are
//! deliberate incompatibilities — see [`TextTableError::BitsPerCharZero`] and
//! [`TextTableError::RecordTooSmall`].
//!
//! Positions are byte offsets into the one decompressed text file being
//! walked, and `record` is the index within that file (`id % strings_per_file`),
//! not a string id: this crate is handed a payload and is not told which file
//! it is until [`crate::TextTable::insert`] says so.

/// Why a text file could not be walked, or could not be accepted as the file
/// it claimed to be.
///
/// Allocation-free and `Copy`: every field is a scalar, so constructing one on
/// a hot rejection path (the fuzz target rejects millions) costs nothing. Same
/// posture as [`eden_text::EncStrError`].
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum TextTableError {
    /// `strings_per_file` was zero.
    ///
    /// The client asserts the strings-per-file count before dividing by it,
    /// so this
    /// is the client's own precondition. Zero would also make
    /// `id / strings_per_file` a divide by zero here.
    #[error("strings_per_file is zero")]
    StringsPerFileZero,

    /// `files_per_language` was zero.
    ///
    /// The count the client registers per language. Zero would make
    /// the language's id space empty, so every lookup would be out of range.
    #[error("files_per_language is zero")]
    FilesPerLanguageZero,

    /// A file was filed under an index past the count the table declares.
    ///
    /// The client's bounds check on the index, reached when a string
    /// is loaded.
    #[error("file index {file_index} is past the {files_per_language} files this language has")]
    FileIndexOutOfRange {
        /// The index the caller asked for.
        file_index: u32,
        /// The count the table was constructed with.
        files_per_language: u32,
    },

    /// `strings_per_file` records of the minimum size cannot fit in the file.
    ///
    /// Checked **before** the offset table is allocated, so a caller passing
    /// `u32::MAX` cannot induce a 32 GiB `Vec` from a 6-byte input. The record
    /// walk would reject such an input anyway, one record at a time; this
    /// check is what stops the *allocation* rather than the walk.
    #[error("{strings_per_file} records need at least {needed} bytes, file has {available}")]
    StringsPerFileTooLarge {
        /// The parameter that did not fit.
        strings_per_file: u32,
        /// `strings_per_file * 6`, or `usize::MAX` if that overflowed.
        needed: usize,
        /// Bytes actually in the file.
        available: usize,
    },

    /// A record's 6-byte header runs past the end of the file.
    ///
    /// The client's first bounds check. It logs and stops; Eden rejects the
    /// whole file, because the client also skips its fill for every id in a
    /// file that failed, so a partial walk delivers nothing either way.
    #[error("record {record} at {at}: header runs past the end ({available} bytes left)")]
    HeaderPastEnd {
        /// Index of the record within the file.
        record: u32,
        /// Byte offset the record started at.
        at: usize,
        /// Bytes left in the file at `at`.
        available: usize,
    },

    /// A record's body runs past the end of the file.
    ///
    /// The client's second bounds check.
    #[error("record {record} at {at}: size {size} runs past the end ({available} bytes left)")]
    RecordPastEnd {
        /// Index of the record within the file.
        record: u32,
        /// Byte offset the record started at.
        at: usize,
        /// The record's own `size` field, in bytes, header included.
        size: u16,
        /// Bytes left in the file at `at`.
        available: usize,
    },

    /// `size < 6` — smaller than the header it is supposed to contain.
    ///
    /// **A deliberate incompatibility, and the second of the two the client
    /// does not check.** The client's pending load advances by `p += size` with
    /// no lower bound; its decrypt requires 6 bytes only when the string is later
    /// *used*. So `size == 5` walks backwards into the previous record and `size
    /// == 0` does not advance at all, which makes the walk emit 1024
    /// **overlapping** records off one 6-byte header. Eden refuses the file.
    ///
    /// The precedent is [`eden_text::MAX_NESTING_DEPTH`], which is the same
    /// shape: the retail client has no counter, a crafted input is a
    /// stack-overflow vector in every existing implementation, and Eden caps
    /// it rather than reproducing the defect. Reachable from a malformed
    /// archive, which is untrusted input.
    #[error("record {record} at {at}: size {size} is smaller than the 6-byte header")]
    RecordTooSmall {
        /// Index of the record within the file.
        record: u32,
        /// Byte offset the record started at.
        at: usize,
        /// The record's own `size` field.
        size: u16,
    },

    /// `bitsPerChar == 0`.
    ///
    /// **A deliberate incompatibility, and the first of the two the client
    /// does not check.** The client's pending load checks only `bitsPerChar > 0x10`,
    /// and its decrypt then computes
    /// `(payloadBytes << 3) / bitsPerChar` — **a divide by zero in the retail
    /// client**. Eden rejects it at walk time, which is earlier than the
    /// client would have crashed, so no caller can reach the division.
    #[error("record {record} at {at}: bitsPerChar is zero")]
    BitsPerCharZero {
        /// Index of the record within the file.
        record: u32,
        /// Byte offset the record started at.
        at: usize,
    },

    /// `bitsPerChar > 16`.
    ///
    /// The client's third check, and the only one of its three that is about
    /// the record's content rather than its length.
    #[error("record {record} at {at}: bitsPerChar {bits} exceeds 16")]
    BitsPerCharTooLarge {
        /// Index of the record within the file.
        record: u32,
        /// Byte offset the record started at.
        at: usize,
        /// The offending `bitsPerChar`.
        bits: u8,
    },

    /// The file's trailer does not carry the index the caller filed it under.
    ///
    /// The trailer is the only self-describing field in the format
    /// ([`crate::Trailer`]) and the client never reads it. It is checked
    /// because it is the free validation of `strings_per_file`: a walk of the wrong number of
    /// records lands the cursor somewhere other than `len - 2`, and the byte
    /// there is then not the file's index.
    #[error("file {expected}: trailer is {found:?}, not this file's index")]
    TrailerMismatch {
        /// The index the caller filed the payload under.
        expected: u32,
        /// What the trailer actually said, or `None` if the walk did not end
        /// exactly two bytes short of the end of the file.
        found: Option<crate::Trailer>,
    },
}
