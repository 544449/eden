//! The model's **texture-reference table** — FFNA chunk `0x0000_0FA5`, the
//! thing `texPathIndex` indexes.
//!
//! # What it is for
//!
//! [`crate::material`] decodes a per-layer
//! [`TextureIndex`](crate::material::TextureIndex) and bounds-checks it
//! against a `texture_name_count` its caller supplies, and this module reads
//! the table that count describes, which is where a model without a composite
//! atlas gets its textures.
//!
//! The texture a layer draws with:
//!
//! 1. The slot is the layer's combine-op byte `& 0x1F` (0..5 a blit slot); the
//!    index is its texture-index byte `& 0x7F`.
//! 2. An index at or past the table's count draws white.
//! 3. Otherwise a slot below 6 with a composite texture draws that; else the
//!    loaded texture at the index, which must exist.
//!
//! **The draw's texture count is this table's entry count.** The other string
//! table, `0x0FAD`, is not used for drawing. So a
//! layer's texture index indexes **`0x0FA5` and only `0x0FA5`**.
//!
//! # The chunk's layout
//!
//! ```text
//! u32 count
//! count x { u16 code units, ... , u16 0 }        // NUL-terminated UTF-16LE
//! ```
//!
//! Each entry is read by scanning 16-bit units up to a zero, never past the end
//! of the chunk. There is **no stride, no offset table and no length prefix per
//! entry** — an entry's length is discovered by reading it.
//!
//! > **This is why [`TextureTable`] walks rather than indexes.** A fixed 6-byte
//! > stride works for retail's two-unit entries, and it is still the wrong
//! > *mechanism*: the third `u16` is the terminator, and an entry of any other
//! > length silently shifts every entry after it. Eden reads the terminator.
//!
//! # What an entry is
//!
//! Two forms occur in retail (`tests/real_model_textures.rs`):
//!
//! * **two code units** — an *encoded `.dat` file id*, not text. It resolves
//!   through the path-to-id conversion's arithmetic,
//!   `id = n0 + n1 * 0xff00 - 0xff00ff`, valid only when both units clear
//!   `0xff`. This is the same encoding [`crate::map::FileId`] already decodes
//!   for the map's `Water`/`Shore` path tables, and [`TextureRef::file_id`]
//!   reuses that type rather than restating the arithmetic.
//! * **zero code units** — an empty string, common in retail. It is *not* an
//!   error and *not* a decode failure: it is a hole in the table. No texture is
//!   loaded for such an entry and no material may name one, so a material
//!   naming one is a defect in the model, not in this parser.
//!   [`TextureRef::file_id`] returns `None`.
//!
//! A **literal path** is expressible — the format admits any length — and
//! **does not occur in retail**. [`TextureRef::code_units`] carries the raw
//! bytes for any length, so nothing is lost and nothing is invented.
//!
//! # This module resolves nothing
//!
//! It yields file ids. Turning one into bytes is `eden-store`'s job and
//! turning those bytes into texels is [`crate::texture`]'s
//! ([`AtexImage`](crate::texture::AtexImage) already exists). Keeping the
//! three apart is what lets a caller discover that an id resolves to
//! something that is not a texture — which happens, see the test module.
//!
//! # The three parser questions
//!
//! 1. **Minimum valid input.** Four bytes: a `count` of zero. A `count` of
//!    `n` needs `4 + 2n` bytes at the very least, since the NUL alone is two.
//!
//! 2. **Maximum allocation.** **`chunk.len() / 2 * size_of::<TextureRef>()`,
//!    and nothing else.** The code units are **borrowed**, never copied; the
//!    only `Vec` is the entry index, and its length goes through
//!    [`Cursor::bounded_count`] against the bytes actually remaining at
//!    stride `2` *before* it is reserved. A `count` of `u32::MAX` over a
//!    16-byte chunk is refused at that call, not after allocating.
//!
//! 3. **Truncation, unknown version, invalid offset.**
//!    * *Truncation* — an entry whose NUL is not present before the end of
//!      the chunk — is [`TextureTableError::Cursor`] and the whole table is
//!      refused; a partly-read table is discarded entirely.
//!    * *Unknown version* — **this chunk has no version field.** The model's
//!      version gate is the geometry chunk's leading `0x26`
//!      ([`crate::material::GEOMETRY_VERSION`]), checked by
//!      [`super::geoset_count`]; a model whose geometry is refused never
//!      reaches this table.
//!    * *Invalid offset* — **there are none in this format**, for the same
//!      reason [`super::geoset`] gives: every position is the sum of the
//!      lengths before it. The lying is done with the count, which answer 2
//!      covers, and with the terminator, which answer 1 does.

use eden_core::{Cursor, CursorError};

use crate::map::FileId;

/// FFNA chunk id of a model's texture-reference table.
pub const TEXTURE_TABLE_CHUNK_ID: u32 = 0x0000_0FA5;

/// FFNA chunk id of the model's **second** string table.
///
/// Named here **only so that nobody indexes it with a texture index.** A
/// texture index is bounded by the `0x0FA5` count, so it is not what a material
/// layer names. Its entries are the same two-unit encoded ids, which is exactly
/// what would make a mix-up produce a plausible wrong texture rather than a
/// failure.
pub const MATERIAL_TABLE_CHUNK_ID: u32 = 0x0000_0FAD;

/// Bytes an entry occupies at minimum: the NUL terminator alone.
pub const MIN_ENTRY_LEN: usize = 2;

/// Bytes the count field occupies, ahead of the first entry.
pub const TABLE_HEADER_LEN: usize = 4;

/// One entry of a model's [`TEXTURE_TABLE_CHUNK_ID`] table.
///
/// Borrowed from the chunk, `Copy`, and **not** a seam type — like every
/// other parser output in this crate it stops at `eden-assets`'
/// edge. What crosses to a renderer is the scalar [`FileId::get`] yields.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct TextureRef<'a> {
    /// The entry's UTF-16LE code units, terminator excluded. Always an even
    /// number of bytes.
    units: &'a [u8],
}

impl<'a> TextureRef<'a> {
    /// The entry's raw UTF-16LE code units, **without** the terminator.
    ///
    /// Empty for the empty entry. Carried so that a literal path — which the
    /// format admits and retail never uses — is not silently discarded by a
    /// parser that only understands ids.
    #[must_use]
    pub const fn code_units(&self) -> &'a [u8] {
        self.units
    }

    /// How many UTF-16 code units this entry holds, terminator excluded.
    #[must_use]
    #[allow(
        clippy::integer_division,
        reason = "the walk borrows from one even cursor position to another -- every read is a `u16` from an offset of 4 -- so `units.len()` is even and the halving is exact"
    )]
    pub const fn len(&self) -> usize {
        self.units.len() / 2
    }

    /// Whether this entry is the empty string — a hole in the table.
    ///
    /// **Not an error.** Many retail entries are empty; no texture is loaded
    /// for one and no material names it.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.units.is_empty()
    }

    /// The `.dat` file id this entry encodes, or `None`.
    ///
    /// `None` for the empty entry, for a literal path (any length but two),
    /// and for a two-unit pair below the path-to-id conversion's encoding floor
    /// — [`FileId::from_encoded_pair`] applies that rule and this function
    /// does not restate it.
    #[must_use]
    pub fn file_id(&self) -> Option<FileId> {
        let [a, b, c, d] = <[u8; 4]>::try_from(self.units).ok()?;
        FileId::from_encoded_pair(u16::from_le_bytes([a, b]), u16::from_le_bytes([c, d]))
    }
}

/// A model's parsed texture-reference table.
///
/// [`len`](TextureTable::len) is the texture count, so
/// [`get`](TextureTable::get) applied to a decoded
/// [`TextureIndex`](crate::material::TextureIndex) reproduces the draw's own
/// bound test: `None` is exactly the case in which the white texture is drawn.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct TextureTable<'a> {
    entries: Vec<TextureRef<'a>>,
}

impl<'a> TextureTable<'a> {
    /// Parses the whole payload of chunk [`TEXTURE_TABLE_CHUNK_ID`],
    /// starting at its `u32` count.
    ///
    /// The count is honoured exactly: trailing bytes past the last entry are
    /// **not** an error, because the walk stops at the count. Retail nonetheless
    /// consumes the payload exactly, on every retail model.
    ///
    /// # Errors
    ///
    /// [`TextureTableError::Cursor`] when the chunk cannot hold its count
    /// field, when the declared count cannot fit in the bytes remaining even
    /// at the minimum two bytes per entry
    /// ([`Cursor::bounded_count`]), or when an entry's terminator is not
    /// present before the end of the chunk. Nothing partial is returned — the
    /// table is discarded whole on any of these.
    pub fn parse(chunk: &'a [u8]) -> Result<Self, TextureTableError> {
        let mut cur = Cursor::new(chunk);
        let declared = cur.u32_le()?;

        // Every entry costs at least its terminator, so the declared count is
        // bounded against the bytes remaining at stride 2 *before* anything is
        // reserved. This is the only allocation this parser makes.
        let count = cur.bounded_count(
            usize::try_from(declared).unwrap_or(usize::MAX),
            MIN_ENTRY_LEN,
        )?;

        let mut entries = Vec::with_capacity(count);
        for _ in 0..count {
            entries.push(read_entry(chunk, &mut cur)?);
        }
        Ok(Self { entries })
    }

    /// The number of entries, which is the texture count.
    ///
    /// This is the value [`crate::material::MaterialSection::parse`] takes as
    /// `texture_name_count`.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the table holds no entries. A model may legitimately have one
    /// (or no `0x0FA5` chunk at all); every layer then falls through to the
    /// white texture.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Every entry, in table order.
    #[must_use]
    pub fn entries(&self) -> &[TextureRef<'a>] {
        &self.entries
    }

    /// The entry a texture index names, or `None` when the index is at or past
    /// [`len`](TextureTable::len).
    ///
    /// **`None` is the white-texture case, not an error.** Pass
    /// [`TextureIndex::index`](crate::material::TextureIndex::index)
    /// unchanged: it is already masked to seven bits, which is the same `&
    /// 0x7F` the draw applies.
    #[must_use]
    pub fn get(&self, tex_path_index: u8) -> Option<TextureRef<'a>> {
        self.entries.get(usize::from(tex_path_index)).copied()
    }

    /// The `.dat` file id a texture index names.
    ///
    /// `None` covers three distinct cases that a caller almost never needs to
    /// distinguish — index out of range, an empty entry, and an entry that is
    /// not id-encoded. Use [`get`](TextureTable::get) when the distinction
    /// matters; a diagnostic is the usual reason it does.
    #[must_use]
    pub fn file_id(&self, tex_path_index: u8) -> Option<FileId> {
        self.get(tex_path_index)?.file_id()
    }
}

/// Reads one NUL-terminated UTF-16LE entry.
fn read_entry<'a>(chunk: &'a [u8], cur: &mut Cursor<'a>) -> Result<TextureRef<'a>, CursorError> {
    let start = cur.position();
    loop {
        // A unit that would run past the end is a `Cursor` error, which
        // discards the table.
        if cur.u16_le()? == 0 {
            break;
        }
    }
    // `start <= end <= cur.position() <= chunk.len()`: the loop read at least
    // the two terminator bytes before it could break, and a cursor's position
    // never passes the end of the buffer it was built over. The fallback is
    // therefore unreachable, and is written rather than `[start..end]`
    // because nothing in this crate indexes a slice.
    let end = cur.position().saturating_sub(MIN_ENTRY_LEN);
    Ok(TextureRef {
        units: chunk.get(start..end).unwrap_or(&[]),
    })
}

/// Why parsing a model's texture-reference table failed.
///
/// One variant, and it is not a placeholder: this format has exactly one way
/// to be wrong — it runs out of bytes — because it has no version word, no
/// offsets, and no field whose value can be out of range. Each format
/// has its own error type and they are not merged, so this
/// exists rather than the parse borrowing [`super::GeosetError`].
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum TextureTableError {
    /// A read ran past the end of the chunk, or the declared count could not
    /// fit in the bytes remaining even at two bytes per entry.
    #[error(transparent)]
    Cursor(#[from] CursorError),
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::arithmetic_side_effects,
        clippy::cast_possible_truncation,
        clippy::integer_division,
        reason = "test scaffolding inverts the id encoding over small literal values"
    )]

    use eden_core::CursorErrorKind;

    use super::{TextureTable, TextureTableError};
    use crate::map::FileId;

    /// Builds a table payload: a declared count, then the given entries as
    /// NUL-terminated UTF-16LE.
    fn table(declared: u32, entries: &[&[u16]]) -> Vec<u8> {
        let mut b = declared.to_le_bytes().to_vec();
        for e in entries {
            for u in *e {
                b.extend_from_slice(&u.to_le_bytes());
            }
            b.extend_from_slice(&0u16.to_le_bytes());
        }
        b
    }

    /// The encoded pair for a `.dat` file id, the path-to-id conversion inverted.
    fn encode(id: u32) -> [u16; 2] {
        let n1 = (id - 1) / 0xff00 + 0x100;
        let n0 = (id - 1) % 0xff00 + 0x100;
        [n0 as u16, n1 as u16]
    }

    fn cursor_kind(e: TextureTableError) -> CursorErrorKind {
        let TextureTableError::Cursor(c) = e;
        c.kind
    }

    /// **The identity this module exists for**: entry `i` of the `0x0FA5`
    /// table is the draw's texture `i`, so a texture index reads straight
    /// through to a `.dat` file id.
    ///
    /// Fails on an off-by-one in the walk, on a fixed-stride reader that
    /// mistakes the terminator for a third field, and on a `get` that does not
    /// bound-check.
    #[test]
    fn a_tex_path_index_reads_through_to_a_file_id() {
        let bytes = table(3, &[&encode(386_689), &encode(13_167), &encode(386_731)]);
        let t = TextureTable::parse(&bytes).unwrap();
        assert_eq!(t.len(), 3);
        assert_eq!(t.file_id(0).map(FileId::get), Some(386_689));
        assert_eq!(t.file_id(1).map(FileId::get), Some(13_167));
        assert_eq!(t.file_id(2).map(FileId::get), Some(386_731));
        // At or past the count is the white-texture case, and it is `None`
        // rather than a wrapped or clamped index.
        assert_eq!(t.get(3), None);
        assert_eq!(t.file_id(3), None);
        assert_eq!(t.file_id(0x7F), None);
    }

    /// The **empty entry**, which is common in retail and is not an error.
    ///
    /// Fails on a walk that treats a zero-length entry as truncation, and on
    /// one that skips it — the latter silently renumbers every entry after it,
    /// which is the uniform defect no picture would show.
    #[test]
    fn an_empty_entry_holds_its_slot() {
        let bytes = table(3, &[&encode(100), &[], &encode(200)]);
        let t = TextureTable::parse(&bytes).unwrap();
        assert_eq!(t.len(), 3);
        assert_eq!(t.file_id(0).map(FileId::get), Some(100));
        assert!(t.get(1).unwrap().is_empty());
        assert_eq!(t.get(1).unwrap().len(), 0);
        assert_eq!(t.file_id(1), None, "an empty entry names no file");
        assert_eq!(
            t.file_id(2).map(FileId::get),
            Some(200),
            "the empty entry must not renumber what follows it"
        );
    }

    /// An entry of any other length is carried, not decoded and not refused.
    ///
    /// Fails on a fixed six-byte stride, which would read this entry's third
    /// unit as a terminator and desynchronise the rest of the table.
    #[test]
    fn a_longer_entry_is_carried_verbatim_and_names_no_id() {
        let path = [0x0041u16, 0x0042, 0x0043, 0x0044];
        let bytes = table(2, &[&path, &encode(7)]);
        let t = TextureTable::parse(&bytes).unwrap();
        assert_eq!(t.len(), 2);
        assert_eq!(t.get(0).unwrap().len(), 4);
        assert_eq!(t.file_id(0), None);
        assert_eq!(
            t.get(0).unwrap().code_units(),
            &[0x41, 0x00, 0x42, 0x00, 0x43, 0x00, 0x44, 0x00]
        );
        assert_eq!(
            t.file_id(1).map(FileId::get),
            Some(7),
            "a four-unit entry must not consume the entry after it"
        );
    }

    /// A two-unit pair below the path-to-id conversion's floor is not an id.
    ///
    /// Fails on a `file_id` that applies the arithmetic unconditionally — which
    /// would return a plausible small number for a pair that names no file.
    #[test]
    fn a_pair_below_the_encoding_floor_names_no_id() {
        let bytes = table(2, &[&[0x00FF, 0x0200], &[0x0200, 0x00FF]]);
        let t = TextureTable::parse(&bytes).unwrap();
        assert_eq!(t.file_id(0), None);
        assert_eq!(t.file_id(1), None);
        assert_eq!(t.get(0).unwrap().len(), 2, "it is still a two-unit entry");
    }

    /// **Truncation is terminal**: the whole table is refused.
    #[test]
    fn every_truncation_of_a_valid_table_is_refused() {
        let bytes = table(2, &[&encode(100), &encode(200)]);
        assert!(TextureTable::parse(&bytes).is_ok());
        for cut in 0..bytes.len() {
            let err = TextureTable::parse(&bytes[..cut]).unwrap_err();
            assert!(
                matches!(
                    cursor_kind(err),
                    CursorErrorKind::Truncated { .. }
                        | CursorErrorKind::ImplausibleCount { .. }
                        | CursorErrorKind::BadWindow { .. }
                ),
                "prefix of {cut} bytes gave {err:?}"
            );
        }
    }

    /// An entry with no terminator before the end of the chunk is refused
    /// rather than treated as running to the end.
    #[test]
    fn an_unterminated_entry_is_refused() {
        let mut bytes = 1u32.to_le_bytes().to_vec();
        bytes.extend_from_slice(&[0x41, 0x00, 0x42, 0x00]);
        let err = TextureTable::parse(&bytes).unwrap_err();
        assert!(matches!(
            cursor_kind(err),
            CursorErrorKind::Truncated { .. }
        ));
    }

    /// **The allocation bound, as a test.** A declared count that the payload
    /// cannot hold even at two bytes per entry is refused *before* a `Vec` is
    /// reserved — the hostile input this format has.
    #[test]
    fn an_implausible_count_is_refused_before_allocating() {
        for declared in [5u32, 1_000, u32::MAX] {
            let mut bytes = declared.to_le_bytes().to_vec();
            bytes.extend_from_slice(&[0x00, 0x00, 0x00, 0x00]); // room for two entries
            let err = TextureTable::parse(&bytes).unwrap_err();
            assert!(
                matches!(cursor_kind(err), CursorErrorKind::ImplausibleCount { .. }),
                "declared {declared} gave {err:?}"
            );
        }
    }

    /// A table longer than any geoset can name is still parsed: the 7-bit
    /// texture index cannot reach past 127, but the count is a `u32` and
    /// nothing in the format caps it. Refusing the tail would be inventing a
    /// rule the format does not have.
    #[test]
    fn a_table_longer_than_a_seven_bit_index_can_reach_is_still_parsed() {
        let ids: Vec<[u16; 2]> = (1..=200u32).map(encode).collect();
        let refs: Vec<&[u16]> = ids.iter().map(<[u16; 2]>::as_slice).collect();
        let bytes = table(200, &refs);
        let t = TextureTable::parse(&bytes).unwrap();
        assert_eq!(t.len(), 200);
        assert_eq!(t.file_id(127).map(FileId::get), Some(128));
        assert_eq!(t.entries().len(), 200);
    }

    /// A zero count is valid and yields an empty table, not an error. The
    /// minimum valid input is those four bytes.
    #[test]
    fn a_zero_count_is_an_empty_table() {
        let empty = 0u32.to_le_bytes();
        let t = TextureTable::parse(&empty).unwrap();
        assert!(t.is_empty());
        assert_eq!(t.len(), 0);
        assert_eq!(t.get(0), None);
    }

    /// A declared count *smaller* than the entries present stops at the
    /// count. The opposite reading — run to exhaustion — would give a
    /// different table for the same bytes.
    #[test]
    fn the_walk_stops_at_the_declared_count() {
        let bytes = table(3, &[&encode(1), &encode(2), &encode(3), &encode(4)]);
        let t = TextureTable::parse(&bytes).unwrap();
        assert_eq!(t.len(), 3);
        assert_eq!(t.file_id(2).map(FileId::get), Some(3));
        assert_eq!(t.get(3), None);
    }
}
