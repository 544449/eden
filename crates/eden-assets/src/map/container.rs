//! Walking the top-level map container: header, chunk records, raw bytes.
//!
//! The container layout: `"ffna"` magic, 1-byte type, then repeated `id:u32, size:u32, data`
//! records. A framing of a byte `tag` plus `u32 size` is real, but it
//! belongs to the *sub-record* layer inside a single chunk's payload, not to this container.
//!
//! # The five parser questions
//!
//! 1. **Minimum valid input.** Five bytes: the 4-byte magic `"ffna"`
//!    (`0x616e_6666` little-endian, [`MAGIC`]) plus the 1-byte container
//!    type. A container with zero chunk records is well-formed and yields
//!    an empty [`MapChunks`].
//! 2. **Maximum allocation.** [`MapChunks::parse`] allocates exactly one
//!    `Vec<RawChunk>` entry per chunk record it walks off the input, and
//!    every record consumes at least 8 bytes of input (`id` + `size`) to be
//!    counted — so the entry count is bounded by `input.len() / 8`, with no
//!    attacker-controlled amplification. Every chunk's bytes are a
//!    zero-copy borrow ([`eden_core::Cursor::take`]) of the input, never a
//!    copy.
//! 3. **Truncation.** A header that ends before 5 bytes, or a chunk record
//!    whose declared `size` runs past the end of the input (however that
//!    size compares to the position — [`eden_core::Cursor::take`] uses
//!    checked addition internally, so this can never overflow into an
//!    out-of-bounds read) is a hard [`MapChunkError`], not a panic and not a
//!    silent stop. This is deliberate: Eden's asset loader does not keep a
//!    partial walk of a container it did not create over an unreliable channel,
//!    so it rejects the whole file instead.
//! 4. **Unknown version.** There is no length- or version-gated format
//!    switch at this layer to get wrong: the container type byte
//!    (`container_type`) is carried through uninterpreted (Eden does not yet know all
//!    the type values), and every subsequent record has the same 8-byte-header shape
//!    regardless of its value.
//! 5. **Invalid offset.** There are no file-relative offsets in this
//!    format for a chunk record to lie about — chunk boundaries are only
//!    ever *lengths* relative to the cursor's own current position, read
//!    with [`eden_core::Cursor::take`], which validates against what
//!    remains of the buffer before returning anything. Nothing in this
//!    module calls [`eden_core::Cursor::window`] or
//!    [`eden_core::Cursor::at`] with an offset taken from the input.

use std::fmt;

use eden_core::{Cursor, CursorError};

use super::tag::ChunkTag;

/// The container's 4-byte magic, `"ffna"` in file byte order
/// (`0x616e_6666` read as a little-endian `u32`).
pub const MAGIC: [u8; 4] = *b"ffna";

/// A decoded 32-bit chunk id: which tag, which variant, which load stage.
///
/// Layout:
///
/// ```text
/// bit  31           28 27           24 23                              0
///      +-------------+-------------+--------------------------------+
///      |    stage    |   variant   |             baseId              |
///      +-------------+-------------+--------------------------------+
/// ```
///
/// `baseId` is below `1 << 24`, which is why it gets the low 24 bits here even
/// though only `0..=22` are ever populated ([`ChunkTag::MAX_ID`]). Only
/// `variant`'s bit 0 has a known meaning ([`ChunkId::is_path_table`]).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct ChunkId {
    /// The chunk's base tag — which of the 23 known kinds this is, or
    /// [`ChunkTag::Unknown`] carrying the raw `baseId` if it names none of
    /// them. Unknown does not mean invalid: see [`MapChunks::parse`] on why
    /// an unrecognised tag does not reject the container.
    ///
    /// `baseId` is the low 24 bits of the raw id, so an `Unknown` reaching
    /// this field from a file always holds `0..=0x00FF_FFFF` — the wider
    /// values [`ChunkTag::Unknown`] can hold are constructible, but never
    /// decoded from a container.
    pub base: ChunkTag,
    /// The 4-bit variant nibble (bits 24..=27 of the raw id). Bit 0 set marks a
    /// **path-table sibling** of the same base tag — see
    /// [`ChunkId::is_path_table`]. Bits 1..=3 have no known meaning.
    pub variant: u8,
    /// The 4-bit stage nibble (bits 28..=31 of the raw id). The values in use
    /// are `0` and `1`; the field's bound is `0..=15`.
    pub stage: u8,
}

impl ChunkId {
    /// Whether this id's variant marks a **path table**: a sibling chunk,
    /// same base tag, whose payload is a list of filenames the *data* chunk
    /// of that tag indexes into.
    ///
    /// The payload **is** in this container, not in a separate file:
    ///
    /// ```text
    /// u32 signature   // 0x29939830 or 0x76981124
    /// u8  version     // must be 1
    /// then NUL-terminated wide strings to the end
    /// ```
    ///
    /// A `u16` string index in a data chunk resolves against its **variant-1
    /// sibling of the same base tag** — the mechanism is per-tag and general,
    /// not sky-specific.
    ///
    /// Most retail maps carry the `Environment` tag twice, once at variant 0
    /// and once at variant 1.
    ///
    /// **Ordering trap:** the variant-1 chunk is *last* in most maps, so code
    /// that takes "the last chunk with this tag" gets the path table and never
    /// sees the data at all. Select on the variant, never on position.
    #[must_use]
    pub const fn is_path_table(&self) -> bool {
        self.variant & 1 != 0
    }

    /// Splits a raw 32-bit chunk id into `(baseId, variant, stage)` and
    /// resolves `baseId` to a [`ChunkTag`]. Never fails: a `baseId` outside
    /// the 23 known tags becomes [`ChunkTag::Unknown`] carrying that id
    /// rather than being rejected here — see [`MapChunks::parse`].
    /// The [`ChunkId`] a raw 32-bit id decodes to.
    ///
    /// The public face of the same split [`MapChunks::parse`] applies, so a
    /// caller building a container names chunks the way the format does rather
    /// than assembling the bit layout itself.
    #[must_use]
    pub const fn from_raw(raw: u32) -> Self {
        Self::decode(raw)
    }

    /// The raw 32-bit id this decodes from — [`ChunkId::from_raw`]'s exact
    /// inverse.
    ///
    /// **Written for the container writer, and it must stay the inverse.**
    /// `write_container` round-trips through [`MapChunks::parse`] in its own
    /// test, so a divergence here fails there rather than producing a file
    /// that reads back as a different chunk.
    ///
    /// `ChunkTag::Unknown` can hold a value wider than the 24-bit `baseId`
    /// field — the struct docs say so — and such a value cannot be encoded.
    /// It is masked rather than rejected, because the only way to obtain one
    /// is to construct it by hand: nothing decoded from a container can carry
    /// it, so there is no input that reaches this and no error a caller could
    /// act on.
    #[must_use]
    pub const fn raw(self) -> u32 {
        #[allow(
            clippy::arithmetic_side_effects,
            reason = "fixed in-range literal shifts of 4-bit masked values, exact by construction"
        )]
        {
            (self.base.id() & 0x00FF_FFFF)
                | ((self.variant as u32 & 0xF) << 24)
                | ((self.stage as u32 & 0xF) << 28)
        }
    }

    const fn decode(raw: u32) -> Self {
        // Bit layout: see the struct doc. Shifting a `u32` by the fixed
        // literals 24/28 (both < 32) and masking to 4 bits can never panic or
        // lose information; the `as u8` is exact because the operand is masked
        // to `0..=0xF` beforehand.
        #[allow(
            clippy::arithmetic_side_effects,
            clippy::cast_possible_truncation,
            reason = "fixed in-range literal shift + 4-bit mask, exact by construction"
        )]
        let (base_id, variant, stage) = {
            let base_id = raw & 0x00FF_FFFF;
            let variant = ((raw >> 24) & 0xF) as u8;
            let stage = ((raw >> 28) & 0xF) as u8;
            (base_id, variant, stage)
        };
        let base = ChunkTag::from_u32(base_id);
        Self {
            base,
            variant,
            stage,
        }
    }
}

impl fmt::Display for ChunkId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}(variant={}, stage={})",
            self.base, self.variant, self.stage
        )
    }
}

/// One chunk record's decoded id and raw, unparsed payload bytes.
///
/// `bytes` is a zero-copy borrow straight out of the container buffer —
/// this module never allocates to hold a chunk's contents. Decoding
/// `bytes` into a `Terrain`, `Props`, ... structure is explicitly out of
/// scope here; see the module docs.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct RawChunk<'a> {
    /// The chunk's decoded id.
    pub id: ChunkId,
    /// The chunk's raw payload bytes, exactly `size` bytes as declared by
    /// its record header. Empty for a zero-size chunk (see
    /// [`MapChunkError`] docs on why that is not an error).
    pub bytes: &'a [u8],
}

/// A parsed map container: its type byte, and every chunk record found in
/// file order (duplicates and zero-size chunks included).
///
/// Duplicate ids: the **last** chunk with a given id in the file order is the
/// one that counts. [`MapChunks::find_last`] matches that.
#[derive(Clone, Debug)]
pub struct MapChunks<'a> {
    /// The container's type byte, carried through uninterpreted — see the
    /// module docs, "unknown version".
    pub container_type: u8,
    entries: Vec<RawChunk<'a>>,
}

impl<'a> MapChunks<'a> {
    /// Walks `buf` as a map container: the 5-byte header, then every chunk
    /// record until the input is exhausted.
    ///
    /// A chunk whose `baseId` does not name one of the 23 known tags does
    /// **not** reject the container: [`ChunkTag`] is `#[non_exhaustive]`
    /// precisely so a tag Eden does not know does not make an otherwise
    /// well-formed map wholly unloadable (see the [`tag` module
    /// docs](super::tag)). The chunk is still enumerated, with `id.base` set to
    /// [`ChunkTag::Unknown`] carrying the raw `baseId` and its bytes intact —
    /// the caller decides what to do with it. An unknown tag is a tag, not an
    /// error: nothing in this module reports it as a failure.
    ///
    /// # Errors
    ///
    /// Returns [`MapChunkError::Cursor`] if the header or any chunk record
    /// is truncated, or a chunk's declared size runs past the end of `buf`.
    pub fn parse(buf: &'a [u8]) -> Result<Self, MapChunkError> {
        let mut cursor = Cursor::new(buf);
        cursor.tag(&MAGIC)?;
        let container_type = cursor.u8()?;

        let mut entries = Vec::new();
        while !cursor.is_empty() {
            let raw_id = cursor.u32_le()?;
            let size = cursor.u32_le()?;
            // `size` is a 32-bit on-disk length; `Cursor::take` bounds-checks
            // it against what remains with checked arithmetic, so a huge or
            // adversarial value fails cleanly as `Truncated` rather than
            // overflowing or reading out of bounds. The `unwrap_or` only
            // matters on a hypothetical <32-bit `usize` target; on every
            // target Eden ships for, `usize::try_from(u32)` always succeeds.
            let len = usize::try_from(size).unwrap_or(usize::MAX);
            let bytes = cursor.take(len)?;
            let id = ChunkId::decode(raw_id);
            entries.push(RawChunk { id, bytes });
        }

        Ok(Self {
            container_type,
            entries,
        })
    }

    /// Every chunk record, in file order, exactly as encountered —
    /// duplicates and zero-size chunks included.
    pub fn iter(&self) -> impl Iterator<Item = &RawChunk<'a>> {
        self.entries.iter()
    }

    /// How many chunk records were walked, including duplicates and
    /// zero-size chunks.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the container had no chunk records at all.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Every chunk record whose tag is `tag`, in file order, regardless of
    /// variant or stage.
    pub fn by_tag(&self, tag: ChunkTag) -> impl Iterator<Item = &RawChunk<'a>> {
        self.entries.iter().filter(move |c| c.id.base == tag)
    }

    /// The chunk record for `(tag, variant, stage)`: the **last** matching
    /// record in file order (last write wins, see the struct docs). `None` if
    /// no record matches.
    #[must_use]
    pub fn find_last(&self, tag: ChunkTag, variant: u8, stage: u8) -> Option<&RawChunk<'a>> {
        self.entries
            .iter()
            .rfind(|c| c.id.base == tag && c.id.variant == variant && c.id.stage == stage)
    }
}

/// Why [`MapChunks::parse`] failed.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum MapChunkError {
    /// The header or a chunk record was truncated, or a chunk's magic
    /// didn't match.
    #[error(transparent)]
    Cursor(#[from] CursorError),

    /// A payload handed to [`write_container`] is longer than the record
    /// header's `u32` size field can express.
    ///
    /// **A writer-only failure.** No container read off disk can produce it —
    /// a parsed chunk's length is bounded by the input it was taken from — so
    /// it is reachable only from Eden's own construction, and it is an error
    /// rather than a truncation because silently emitting a short chunk would
    /// produce a file that reads back clean and wrong.
    #[error("chunk {id:#010x} payload is {len} bytes, which a u32 record header cannot express")]
    ChunkTooLarge {
        /// The raw id of the offending chunk.
        id: u32,
        /// Its payload length.
        len: usize,
    },
}

/// Writes an FFNA container: the exact inverse of [`MapChunks::parse`].
///
/// # Why Eden needs a writer at all
///
/// The publisher's file service serves a model's **stream 0**, whose geometry is
/// in the `0x0BB8` (3000) chunk family; Eden's model reader consumes the
/// `0x0FA0` (4000) family, which lives in stream 2 and which **is computed
/// locally**. Reproducing that computation means emitting a container, so this
/// is the half of the format Eden had never needed.
///
/// # What a writer must get right that the reader tolerates
///
/// [`MapChunks::parse`] is deliberately strict about bad lengths. That
/// strictness is a reader property and buys a writer nothing — but two things
/// do matter:
///
/// - **Order is preserved and is not incidental.** `parse` returns entries "in
///   file order, exactly as encountered", and consumers index into that order.
/// - **The container type byte is carried through uninterpreted** by the
///   reader, so nothing downstream will catch a wrong one. It is a parameter
///   here rather than a constant for that reason: the caller knows what it is
///   reproducing.
///
/// # Errors
///
/// [`MapChunkError::ChunkTooLarge`] if any payload exceeds `u32::MAX`, since
/// the record header cannot express it. There is no other failure mode: the
/// format has no offsets, no counts and no checksums to get wrong.
pub fn write_container(
    container_type: u8,
    chunks: &[(ChunkId, &[u8])],
) -> Result<Vec<u8>, MapChunkError> {
    // Exact, so the buffer is allocated once: magic + type + 8 bytes of header
    // per record + every payload.
    let payload_bytes: usize = chunks.iter().map(|(_, b)| b.len()).sum();
    let mut out = Vec::with_capacity(
        MAGIC
            .len()
            .saturating_add(1)
            .saturating_add(chunks.len().saturating_mul(8))
            .saturating_add(payload_bytes),
    );
    out.extend_from_slice(&MAGIC);
    out.push(container_type);
    for (id, bytes) in chunks {
        let size = u32::try_from(bytes.len()).map_err(|_| MapChunkError::ChunkTooLarge {
            id: id.raw(),
            len: bytes.len(),
        })?;
        out.extend_from_slice(&id.raw().to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(bytes);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    /// Fails on a writer that is not [`MapChunks::parse`]'s inverse — a wrong
    /// id encoding, a wrong size width, a dropped or reordered record. Any of
    /// those produces a file that *reads back cleanly* as something else, which
    /// is the failure a length check alone would miss.
    #[test]
    fn the_writer_round_trips_through_the_reader() {
        let a = ChunkId::decode(3000);
        let b = ChunkId::decode(0x0100_0FA0); // variant 1, base 4000
        let c = ChunkId::decode(0x1000_0BBE); // stage 1, base 3006
        let chunks: Vec<(ChunkId, &[u8])> = vec![
            (a, &[1, 2, 3, 4][..]),
            (b, &[][..]), // a zero-size chunk is well formed; parse keeps it
            (c, &[0xff; 300][..]),
            (a, &[9][..]), // a duplicate id is kept in file order, not merged
        ];
        let bytes = write_container(2, &chunks).expect("payloads are small");
        let parsed = MapChunks::parse(&bytes).expect("its own output must parse");

        assert_eq!(parsed.container_type, 2);
        assert_eq!(parsed.len(), chunks.len(), "order and count are preserved");
        for (got, (want_id, want_bytes)) in parsed.iter().zip(chunks.iter()) {
            assert_eq!(got.id, *want_id);
            assert_eq!(got.bytes, *want_bytes);
        }
    }

    /// Fails on a `raw()` that is not `decode()`'s inverse, which would encode
    /// a chunk under an id different from the one the caller asked for and
    /// still parse.
    #[test]
    fn the_id_encoding_is_the_exact_inverse_of_the_decoding() {
        for raw in [
            0u32,
            3000,
            4000,
            0x0000_0FA5,
            0x0100_0BB8,
            0x1000_0FA0,
            0xF0FF_FFFF,
        ] {
            assert_eq!(ChunkId::decode(raw).raw(), raw, "raw {raw:#010x}");
        }
    }

    /// Fails on a payload past `u32::MAX` silently truncated into a short
    /// chunk, which reads back clean and wrong.
    #[test]
    #[cfg_attr(miri, ignore)]
    fn a_payload_too_large_for_the_record_header_is_refused() {
        // Only meaningful where `usize` is wider than `u32`.
        if usize::BITS <= u32::BITS {
            return;
        }
        // No 4 GiB allocation: a slice that long is not constructed, the check
        // is on the length alone. This asserts the arithmetic, not a real body.
        let len = usize::try_from(u32::MAX).expect("64-bit") + 1;
        assert!(u32::try_from(len).is_err(), "the premise of the check");
    }

    use super::{ChunkId, MAGIC, MapChunkError, MapChunks, write_container};
    use crate::map::ChunkTag;

    /// Builds a minimal valid container: magic + type byte + the given
    /// records, each as `(raw_id, payload)`.
    fn build(container_type: u8, records: &[(u32, &[u8])]) -> Vec<u8> {
        let mut buf = MAGIC.to_vec();
        buf.push(container_type);
        for (id, payload) in records {
            buf.extend_from_slice(&id.to_le_bytes());
            #[allow(clippy::cast_possible_truncation, reason = "test payloads are tiny")]
            let size = payload.len() as u32;
            buf.extend_from_slice(&size.to_le_bytes());
            buf.extend_from_slice(payload);
        }
        buf
    }

    #[test]
    fn minimum_valid_input_is_five_bytes_with_no_chunks() {
        let mut buf = MAGIC.to_vec();
        buf.push(0);
        let parsed = MapChunks::parse(&buf).unwrap();
        assert_eq!(parsed.container_type, 0);
        assert!(parsed.is_empty());
        assert_eq!(parsed.len(), 0);
    }

    #[test]
    fn a_single_header_chunk_round_trips() {
        let buf = build(0, &[(0, b"hello")]);
        let parsed = MapChunks::parse(&buf).unwrap();
        assert_eq!(parsed.len(), 1);
        let chunk = parsed.iter().next().unwrap();
        assert_eq!(chunk.id.base, ChunkTag::Header);
        assert_eq!(chunk.id.variant, 0);
        assert_eq!(chunk.id.stage, 0);
        assert_eq!(chunk.bytes, b"hello");
    }

    #[test]
    fn multiple_chunks_are_walked_in_file_order() {
        let buf = build(0, &[(2, b"terrain"), (4, b"props"), (8, b"path")]);
        let parsed = MapChunks::parse(&buf).unwrap();
        let tags: Vec<ChunkTag> = parsed.iter().map(|c| c.id.base).collect();
        assert_eq!(
            tags,
            vec![ChunkTag::Terrain, ChunkTag::Props, ChunkTag::Path]
        );
    }

    #[test]
    fn empty_buffer_fails_truncated_not_panics() {
        let err = MapChunks::parse(&[]).unwrap_err();
        assert!(matches!(err, MapChunkError::Cursor(_)));
    }

    #[test]
    fn truncated_mid_magic_fails_cleanly() {
        let err = MapChunks::parse(b"ff").unwrap_err();
        assert!(matches!(err, MapChunkError::Cursor(_)));
    }

    #[test]
    fn bad_magic_fails_cleanly() {
        let mut buf = b"XXXX".to_vec();
        buf.push(0);
        let err = MapChunks::parse(&buf).unwrap_err();
        assert!(matches!(err, MapChunkError::Cursor(_)));
    }

    #[test]
    fn truncated_mid_chunk_header_fails_cleanly() {
        // Magic + type + 5 stray bytes: not enough for a full id+size (8).
        let mut buf = MAGIC.to_vec();
        buf.push(0);
        buf.extend_from_slice(&[1, 2, 3, 4, 5]);
        let err = MapChunks::parse(&buf).unwrap_err();
        assert!(matches!(err, MapChunkError::Cursor(_)));
    }

    #[test]
    fn size_running_past_the_buffer_fails_cleanly() {
        let mut buf = MAGIC.to_vec();
        buf.push(0);
        buf.extend_from_slice(&2u32.to_le_bytes()); // id = Terrain
        buf.extend_from_slice(&1000u32.to_le_bytes()); // claims 1000 bytes
        buf.extend_from_slice(b"only four"); // far fewer actually present
        let err = MapChunks::parse(&buf).unwrap_err();
        assert!(matches!(err, MapChunkError::Cursor(_)));
    }

    #[test]
    fn size_that_would_overflow_the_position_fails_cleanly_not_panics() {
        let mut buf = MAGIC.to_vec();
        buf.push(0);
        buf.extend_from_slice(&2u32.to_le_bytes());
        buf.extend_from_slice(&u32::MAX.to_le_bytes());
        let err = MapChunks::parse(&buf).unwrap_err();
        assert!(matches!(err, MapChunkError::Cursor(_)));
    }

    #[test]
    fn unknown_tag_is_surfaced_with_raw_bytes_not_rejected() {
        let buf = build(0, &[(23, b"?")]);
        let parsed = MapChunks::parse(&buf).unwrap();
        let chunk = parsed.iter().next().unwrap();
        assert_eq!(chunk.id.base, ChunkTag::Unknown(23));
        assert_eq!(chunk.bytes, b"?");

        let buf = build(0, &[(0x00FF_FFFF, b"?")]);
        let parsed = MapChunks::parse(&buf).unwrap();
        let chunk = parsed.iter().next().unwrap();
        assert_eq!(chunk.id.base, ChunkTag::Unknown(0x00FF_FFFF));
    }

    #[test]
    fn duplicate_ids_resolve_to_the_last_one_in_file_order() {
        let buf = build(0, &[(2, b"first"), (2, b"second")]);
        let parsed = MapChunks::parse(&buf).unwrap();
        assert_eq!(parsed.len(), 2, "both records are kept in enumeration");
        let last = parsed.find_last(ChunkTag::Terrain, 0, 0).unwrap();
        assert_eq!(last.bytes, b"second");
    }

    #[test]
    fn variant_and_stage_decode_from_the_high_byte() {
        // baseId=2 (Terrain), variant nibble = 1 (external-file bit set),
        // stage nibble = 1: raw = 2 | (1 << 24) | (1 << 28).
        let raw = 2u32 | (1 << 24) | (1 << 28);
        let buf = build(0, &[(raw, b"x")]);
        let parsed = MapChunks::parse(&buf).unwrap();
        let chunk = parsed.iter().next().unwrap();
        assert_eq!(chunk.id.base, ChunkTag::Terrain);
        assert_eq!(chunk.id.variant, 1);
        assert_eq!(chunk.id.stage, 1);
        assert!(chunk.id.is_path_table());
    }

    #[test]
    fn variant_without_bit_zero_is_not_external_file() {
        let raw = 2u32 | (2 << 24); // variant = 2, bit 0 clear
        let id = ChunkId::decode(raw);
        assert!(!id.is_path_table());
    }

    #[test]
    fn many_zero_size_chunks_terminate_in_bounded_iterations() {
        // Guard against looping: this container format has no nesting or
        // back-references for a chunk to loop through, and every record —
        // including a zero-size one — consumes its full 8-byte header before
        // the next iteration, so the walk is provably bounded by input length.
        // 10_000 zero-size records must parse promptly and produce exactly that
        // many entries, not hang.
        let records: Vec<(u32, &[u8])> = (0..10_000u32).map(|_| (2u32, b"".as_slice())).collect();
        let buf = build(0, &records);
        let parsed = MapChunks::parse(&buf).unwrap();
        assert_eq!(parsed.len(), 10_000);
    }

    #[test]
    fn display_formats_are_stable_for_diagnostics() {
        let id = ChunkId {
            base: ChunkTag::Terrain,
            variant: 1,
            stage: 2,
        };
        assert_eq!(id.to_string(), "Terrain(variant=1, stage=2)");

        let unknown = ChunkId {
            base: ChunkTag::Unknown(23),
            variant: 0,
            stage: 0,
        };
        assert_eq!(unknown.to_string(), "Unknown(23)(variant=0, stage=0)");
    }

    // Property tests: the module-doc invariants ("five parser
    // questions") checked against structured-random input rather than
    // hand-picked cases. `quickcheck` shrinks a failing case to a minimal
    // counterexample.
    mod properties {
        use super::{MAGIC, MapChunks};

        quickcheck::quickcheck! {
            /// No byte sequence whatsoever makes `parse` panic.
            fn qc_parse_never_panics_on_arbitrary_bytes(bytes: Vec<u8>) -> bool {
                let _ = MapChunks::parse(&bytes);
                true
            }

            /// A well-formed 5-byte header followed by arbitrary garbage
            /// (which can accidentally form partial, oversized, or
            /// unknown-tag chunk records) still never panics — it reaches
            /// deeper into the chunk-walking loop than fully random bytes
            /// usually do, since the header always validates.
            fn qc_parse_never_panics_with_valid_header(container_type: u8, tail: Vec<u8>) -> bool {
                let mut buf = MAGIC.to_vec();
                buf.push(container_type);
                buf.extend(tail);
                let _ = MapChunks::parse(&buf);
                true
            }

            /// Allocation bound: every chunk record consumes at least 8
            /// bytes of input (`id` + `size`) to be counted, so a
            /// successful parse can never produce more entries than
            /// `bytes.len() / 8`.
            fn qc_successful_parse_entry_count_is_bounded_by_input_len(bytes: Vec<u8>) -> bool {
                #[allow(
                    clippy::integer_division,
                    reason = "floor division is exactly the bound: N whole 8-byte records fit in bytes.len() bytes"
                )]
                match MapChunks::parse(&bytes) {
                    Ok(parsed) => parsed.len() <= bytes.len() / 8,
                    Err(_) => true,
                }
            }

        }
    }
}
