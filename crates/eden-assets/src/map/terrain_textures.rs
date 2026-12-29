//! The terrain texture table — chunk `0x2100_0002`, the `Terrain` tag's
//! variant-1 sibling.
//!
//! This is the last link in the chain that takes a terrain cell to a picture:
//!
//! ```text
//! tag 2 byte at cell (x, y)        -- per-cell tile-type index, 0 .. count-1
//!       |
//!       +--> tag 4 array[index]    -- u8 blend priority        (crate::map::terrain)
//!       +--> tag 5 array[index]    -- u32 flags, water/land    (crate::map::terrain)
//!       +--> THIS TABLE  [index]   -- the texture FILE for that tile type
//!                  |
//!                  +--> FileId --> a `.dat` file id
//! ```
//!
//! [`crate::map::terrain`] owns everything above the last row —
//! [`TerrainChunk::tile_type`](crate::map::TerrainChunk::tile_type),
//! [`blend_priority`](crate::map::TerrainChunk::blend_priority) and
//! [`tile_flags`](crate::map::TerrainChunk::tile_flags). This module owns the
//! last row and nothing else.
//!
//! # It is the general path table, not a format of its own
//!
//! The chunk id decodes to `base = Terrain`, **`variant = 1`**, `stage = 2`, and
//! [`ChunkId::is_path_table`](crate::map::ChunkId::is_path_table) is therefore
//! true of it. That predicate's docs already describe the mechanism as *per-tag
//! and general*, and this chunk is that mechanism applied to the `Terrain` tag:
//! a `u32` signature, a `u8` version, then NUL-terminated UTF-16LE names.
//!
//! So this module contributes **no second parser**. It reuses
//! [`super::water_shore`]'s walk and its [`FileId`], because two copies of one
//! format is an un-instrumented drift: nothing
//! in this repository can see two readers of one layout disagreeing.
//!
//! ## ⚠ The entries are names, not fixed 6-byte records
//!
//! Every retail entry is 6 bytes, `{u16 n0; u16 n1; u16 zero}`, but that is not
//! the framing: a name is a NUL-terminated UTF-16LE string, and every terrain
//! texture name happens to be two code units. A fixed stride is right on retail
//! and wrong on the format, which is why the walk is shared rather than
//! reimplemented at stride 6.
//!
//! # Resolving a cell's texture: bound on the TILE-TYPE COUNT, not on this table
//!
//! [`TerrainTextureTable::texture_for`] takes the tile-type count as an
//! argument rather than using its own length, and that is deliberate. The table
//! **may carry one entry more than there are tile types**. The tag-4 count is
//! the tighter bound and is the one the per-cell index is valid against, so a
//! caller that range-checks against this table's length accepts an index the
//! terrain chunk itself would refuse.
//!
//! The maps with the extra entry are the ones carrying the optional second
//! tag-3 record.
//!
//! # What the ids point at, and the four that are not ATEX
//!
//! Retail tile textures are `ATTX`/`DXT3` at 256×256 with 9 mip levels, apart
//! from a few `ATEX`/`DXT1` and four `DDS ` files — ids `167708`, `189979`,
//! `292250` and `292296`, referenced by 16 maps.
//! [`crate::texture::AtexImage::parse`] correctly refuses those four with
//! `BadMagic`. **A loader that assumes every tile texture is an ATEX container
//! fails on those 16 maps**.
//!
//! # Decoding a tile texture
//!
//! The ATEX-family tile textures (`flags` `0x12` and `0x1a`) need ATEX sub-code
//! stage `0x10` — the terrain border mirror, `TERRAIN_BORDERS` — which
//! [`crate::texture::subcode`] implements.
//! `tests/real_terrain_textures.rs::every_tile_texture_decodes_at_every_level`
//! decodes every level of every tile texture the player's maps name.
//!
//! # The three parser questions
//!
//! **What is the minimum valid input?** [`PATH_TABLE_HEADER_LEN`] — 5 bytes, a
//! signature and a version, with no entries. An empty table parses to an empty
//! [`TerrainTextureTable`]; it is a map with no terrain textures, which no
//! retail map is but the format permits, and refusing it here would reject a
//! loadable file.
//!
//! **What is the maximum allocation it can be induced to make?** One
//! `Vec<FileId>` whose length is bounded by `payload.len() /
//! ENCODED_NAME_LEN`, because every entry consumes at least
//! [`ENCODED_NAME_LEN`] bytes of payload and the walk never rewinds. There is
//! no count field to inflate and no arbitrary cap: a cap below the format's
//! true bound would be a silent capability loss, and the payload length is
//! already the real bound.
//!
//! **What happens on truncation, unknown version, invalid offset?** A short or
//! truncated payload fails the header read as [`TerrainTextureError::Cursor`].
//! A wrong signature or version is refused
//! ([`BadSignature`](TerrainTextureError::BadSignature),
//! [`BadVersion`](TerrainTextureError::BadVersion)). A name that is not exactly
//! two code units, or a pair below the path-to-id conversion's encoding floor,
//! is reported with its index rather than silently skipped — the index is what
//! lets a caller say *which* tile type is unresolvable.
//!
//! # Sources
//!
//! The id encoding and the table walk are [`super::water_shore`]'s. The tile
//! files are `ATTX`/DXT3 256×256 with an embedded 128×128 `LoRes` level.

use super::water_shore::{
    ENCODED_NAME_LEN, FileId, PATH_TABLE_HEADER_LEN, PathTableWalk, TableFault,
};
use eden_core::CursorError;

/// `MapParameters::flags` bit 3: the table's first entry is the terrain
/// shiny bump plate, not a tile texture
/// ([`TerrainTextureTable::split_shiny_plate`]).
pub const MAP_FLAG_SHINY_PLATE: u32 = 0x8;

/// The terrain texture table: one `.dat` file id per terrain tile type.
///
/// Built by [`TerrainTextureTable::parse`] from the payload of chunk
/// `0x2100_0002`. Resolve a cell through
/// [`texture_for`](TerrainTextureTable::texture_for) rather than indexing
/// [`ids`](TerrainTextureTable::ids) directly — see the module docs on why the
/// bound is the tile-type count and not this table's length.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct TerrainTextureTable {
    ids: Vec<FileId>,
}

impl TerrainTextureTable {
    /// Walks the chunk `0x2100_0002` payload.
    ///
    /// # Errors
    ///
    /// [`TerrainTextureError`] on a truncated payload, an unsupported
    /// signature or version, or an entry that is not an encoded id pair.
    pub fn parse(payload: &[u8]) -> Result<Self, TerrainTextureError> {
        let mut walk = PathTableWalk::open(payload).map_err(TerrainTextureError::from_table)?;

        // Every entry consumes at least `ENCODED_NAME_LEN` bytes and the walk
        // never rewinds, so this is the exact upper bound on the entry count.
        // Reserving it costs one allocation and cannot be inflated by the file:
        // there is no count field to lie.
        #[allow(
            clippy::integer_division,
            reason = "a floor is exactly what a capacity bound wants: the                       remainder cannot hold another entry"
        )]
        let capacity = payload.len() / ENCODED_NAME_LEN;
        let mut ids = Vec::with_capacity(capacity);

        let mut index = 0_usize;
        while let Some(id) = walk
            .next_id(index)
            .map_err(TerrainTextureError::from_table)?
        {
            ids.push(id);
            index = index.saturating_add(1);
        }
        Ok(Self { ids })
    }

    /// Every id in the table, in tile-type order.
    #[must_use]
    pub fn ids(&self) -> &[FileId] {
        &self.ids
    }

    /// Takes the terrain shiny bump plate off the FRONT of the table when
    /// the map's flags carry [`MAP_FLAG_SHINY_PLATE`], leaving the tile
    /// textures in tile-type order.
    ///
    /// With `flags & 8` the first entry names the bump plate and the rest are
    /// the tiles. `flags` is `MapParameters::flags`. Such a table is one entry
    /// longer than the tile-type count, and the leading id is the plate.
    #[must_use]
    pub fn split_shiny_plate(mut self, map_flags: u32) -> (Option<FileId>, Self) {
        if map_flags & MAP_FLAG_SHINY_PLATE == 0 || self.ids.is_empty() {
            return (None, self);
        }
        let plate = self.ids.remove(0);
        (Some(plate), self)
    }

    /// How many entries the table holds.
    ///
    /// ⚠ **Not the tile-type count**, and not the bound to range-check a
    /// per-cell index against — see [`texture_for`](Self::texture_for).
    #[must_use]
    pub fn len(&self) -> usize {
        self.ids.len()
    }

    /// Whether the table is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    /// The texture for `tile_type`, range-checked against the terrain chunk's
    /// **tile-type count**.
    ///
    /// `tile_type` is the per-cell byte from
    /// [`TerrainChunk::tile_type`](crate::map::TerrainChunk::tile_type), and
    /// `tile_type_count` is
    /// [`TerrainChunk::tile_type_count`](crate::map::TerrainChunk::tile_type_count).
    ///
    /// Returns `None` when `tile_type` is at or past `tile_type_count` — the
    /// index the terrain chunk itself would refuse — and also when the table is
    /// shorter than the tile-type count, which no retail map is but which a
    /// malformed one could be. **Both bounds are applied**: checking only the
    /// table's length would accept an index the terrain chunk rejects, and
    /// checking only the count would index past a short table.
    #[must_use]
    pub fn texture_for(&self, tile_type: u8, tile_type_count: usize) -> Option<FileId> {
        let index = usize::from(tile_type);
        if index >= tile_type_count {
            return None;
        }
        self.ids.get(index).copied()
    }

    /// Whether this table carries the extra entry (the LEADING shiny bump
    /// plate, [`Self::split_shiny_plate`]).
    ///
    /// `true` when `len() == tile_type_count + 1`, and `false` when the two are
    /// equal. Any other relation is neither, and is reported as `None` — a
    /// table shorter than the tile-type count is malformed, and one longer by
    /// more than a single entry is a shape no retail map has.
    #[must_use]
    pub fn extra_entry(&self, tile_type_count: usize) -> Option<bool> {
        match self.ids.len().checked_sub(tile_type_count) {
            Some(0) => Some(false),
            Some(1) => Some(true),
            _ => None,
        }
    }
}

/// Why chunk `0x2100_0002` could not be read.
///
/// Its own enum rather than a shared one: one error
/// type per format, flattened rather than nested, so the first variant stays
/// reachable.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum TerrainTextureError {
    /// A read ran past the end of the payload.
    #[error(transparent)]
    Cursor(#[from] CursorError),
    /// The signature is neither accepted value.
    #[error(
        "terrain texture table signature {found:#010x}, expected \
         {sig_a:#010x} or {sig_b:#010x}",
        sig_a = super::water_shore::PATH_TABLE_SIGNATURE_A,
        sig_b = super::water_shore::PATH_TABLE_SIGNATURE_B
    )]
    BadSignature {
        /// The `u32` actually present.
        found: u32,
    },
    /// The version byte is not the supported one.
    #[error(
        "unsupported terrain texture table version {found}: only {expected} is known",
        expected = super::water_shore::PATH_TABLE_VERSION
    )]
    BadVersion {
        /// The version actually present.
        found: u8,
    },
    /// An entry's name is not exactly two UTF-16 code units, so it cannot be an
    /// encoded id pair.
    #[error("terrain texture table entry {index} is a {units}-unit name, not an encoded pair")]
    NotAnEncodedPair {
        /// Which entry, counting from zero — i.e. which tile type.
        index: usize,
        /// How many code units the name actually held.
        units: u32,
    },
    /// An entry is a two-unit name but below the path-to-id conversion's
    /// encoding floor (`n0 > 0xff && n1 > 0xff`), so it names no file.
    #[error("terrain texture table entry {index} pair ({n0:#06x}, {n1:#06x}) is not encodable")]
    Unencodable {
        /// Which entry, counting from zero.
        index: usize,
        /// The first code unit.
        n0: u16,
        /// The second code unit.
        n1: u16,
    },
}

impl TerrainTextureError {
    /// Flattens the shared walk's fault into this format's own enum.
    fn from_table(fault: TableFault) -> Self {
        match fault {
            TableFault::Cursor(err) => Self::Cursor(err),
            TableFault::BadSignature { found } => Self::BadSignature { found },
            TableFault::BadVersion { found } => Self::BadVersion { found },
            TableFault::NotAnEncodedPair { index, units } => {
                Self::NotAnEncodedPair { index, units }
            }
            TableFault::Unencodable { index, n0, n1 } => Self::Unencodable { index, n0, n1 },
        }
    }
}

/// The smallest payload this module accepts: a header and no entries.
pub const MIN_PAYLOAD_LEN: usize = PATH_TABLE_HEADER_LEN;

#[cfg(test)]
mod tests {
    // Fixture construction over known-small constants; the checked forms the
    // parser itself uses would only obscure what the fixture is.
    #![allow(clippy::arithmetic_side_effects, clippy::integer_division)]

    use super::{MIN_PAYLOAD_LEN, TerrainTextureError, TerrainTextureTable};
    use crate::map::water_shore::tests::{encode, path_table as table, table_with};
    use crate::map::water_shore::{
        ENCODED_NAME_LEN, FileId, PATH_TABLE_HEADER_LEN, PATH_TABLE_SIGNATURE_A,
        PATH_TABLE_SIGNATURE_B, PATH_TABLE_VERSION,
    };

    #[test]
    fn the_fixture_encoder_is_the_parsers_inverse() {
        // A fixture builder that is not the exact inverse would let every test
        // below pass against a wrong reader, so it is checked first and against
        // values that exercise the `n0 <= 0xff` borrow.
        //
        // `1` is the FLOOR, not an arbitrary small case: the encoding needs
        // `n0 > 0xff && n1 > 0xff`, and the smallest pair clearing both is
        // `(0x100, 0x100)`, which is `0x100 + 0x100 * 0xff00 - 0xff00ff == 1`.
        for id in [
            1u32, 2, 0xfe, 0xff, 0x100, 10_052, 35_826, 292_296, 0xff_ff00,
        ] {
            let (n0, n1) = encode(id);
            assert_eq!(
                FileId::from_encoded_pair(n0, n1).map(FileId::get),
                Some(id),
                "id {id} did not round-trip through ({n0:#06x}, {n1:#06x})"
            );
        }
    }

    #[test]
    fn a_header_with_no_entries_is_an_empty_table() {
        // The format permits it, so refusing it here would reject a loadable
        // file.
        let t = TerrainTextureTable::parse(&table(&[])).expect("header-only table");
        assert!(t.is_empty());
        assert_eq!(t.len(), 0);
        assert_eq!(MIN_PAYLOAD_LEN, PATH_TABLE_HEADER_LEN);
    }

    #[test]
    fn entries_decode_in_tile_type_order() {
        let ids = [10_052u32, 35_826, 292_296];
        let t = TerrainTextureTable::parse(&table(&ids)).expect("parse");
        assert_eq!(
            t.ids().iter().map(|f| f.get()).collect::<Vec<_>>(),
            ids.to_vec()
        );
    }

    #[test]
    fn the_second_signature_is_accepted_too() {
        // Both signatures are valid; no retail terrain table uses B.
        let payload = table_with(PATH_TABLE_SIGNATURE_B, PATH_TABLE_VERSION, &[10_052]);
        assert_eq!(
            TerrainTextureTable::parse(&payload).expect("parse").len(),
            1
        );
    }

    #[test]
    fn a_wrong_signature_is_refused_with_the_value_found() {
        let payload = table_with(0xdead_beef, PATH_TABLE_VERSION, &[10_052]);
        assert_eq!(
            TerrainTextureTable::parse(&payload).unwrap_err(),
            TerrainTextureError::BadSignature { found: 0xdead_beef }
        );
    }

    #[test]
    fn a_wrong_version_is_refused_with_the_value_found() {
        let payload = table_with(PATH_TABLE_SIGNATURE_A, 2, &[10_052]);
        assert_eq!(
            TerrainTextureTable::parse(&payload).unwrap_err(),
            TerrainTextureError::BadVersion { found: 2 }
        );
    }

    #[test]
    fn a_truncated_header_is_a_cursor_error_not_a_panic() {
        for len in 0..PATH_TABLE_HEADER_LEN {
            let payload = table(&[10_052]);
            let err = TerrainTextureTable::parse(&payload[..len]).unwrap_err();
            assert!(
                matches!(err, TerrainTextureError::Cursor(_)),
                "len {len} gave {err:?}"
            );
        }
    }

    #[test]
    fn a_name_longer_than_two_units_is_reported_with_its_index() {
        // Three units then a NUL: a real string, not an encoded pair. The index
        // is what tells a caller which tile type is unresolvable.
        let mut payload = table(&[10_052]);
        for unit in [0x0141u16, 0x0142, 0x0143, 0x0000] {
            payload.extend_from_slice(&unit.to_le_bytes());
        }
        assert_eq!(
            TerrainTextureTable::parse(&payload).unwrap_err(),
            TerrainTextureError::NotAnEncodedPair { index: 1, units: 3 }
        );
    }

    #[test]
    fn a_pair_below_the_encoding_floor_is_reported_rather_than_decoded() {
        // `n1 <= 0xff` fails the path-to-id conversion's own validity rule. Writing
        // it by hand rather than through `encode`, which cannot produce one.
        let mut payload = Vec::new();
        payload.extend_from_slice(&PATH_TABLE_SIGNATURE_A.to_le_bytes());
        payload.push(PATH_TABLE_VERSION);
        payload.extend_from_slice(&0x0100u16.to_le_bytes());
        payload.extend_from_slice(&0x0042u16.to_le_bytes());
        payload.extend_from_slice(&0u16.to_le_bytes());
        assert_eq!(
            TerrainTextureTable::parse(&payload).unwrap_err(),
            TerrainTextureError::Unencodable {
                index: 0,
                n0: 0x0100,
                n1: 0x0042
            }
        );
    }

    #[test]
    fn texture_for_bounds_on_the_tile_type_count_not_the_table_length() {
        // The plus-one shape: one entry more than there are tile types.
        // Index 3 is inside the TABLE and outside the tile types, and the whole
        // point of the signature is that it must be refused.
        let t =
            TerrainTextureTable::parse(&table(&[10_052, 10_054, 10_056, 10_058])).expect("parse");
        assert_eq!(t.len(), 4);

        let count = 3;
        assert_eq!(t.texture_for(0, count).map(FileId::get), Some(10_052));
        assert_eq!(t.texture_for(2, count).map(FileId::get), Some(10_056));
        assert_eq!(
            t.texture_for(3, count),
            None,
            "index 3 is within the table but past the tile-type count, and the \
             terrain chunk would refuse it"
        );
    }

    #[test]
    fn texture_for_also_bounds_on_a_short_table() {
        // No retail map is short, but a malformed one could be, and checking
        // only the count would index past the end.
        let t = TerrainTextureTable::parse(&table(&[10_052])).expect("parse");
        assert_eq!(t.texture_for(0, 4).map(FileId::get), Some(10_052));
        assert_eq!(t.texture_for(1, 4), None);
    }

    #[test]
    fn extra_entry_distinguishes_the_two_retail_shapes() {
        let exact = TerrainTextureTable::parse(&table(&[10_052, 10_054])).expect("parse");
        assert_eq!(exact.extra_entry(2), Some(false));

        let plus_one =
            TerrainTextureTable::parse(&table(&[10_052, 10_054, 10_056])).expect("parse");
        assert_eq!(plus_one.extra_entry(2), Some(true));

        // Neither shape: reported as neither rather than guessed.
        assert_eq!(plus_one.extra_entry(9), None, "shorter than the count");
        assert_eq!(plus_one.extra_entry(0), None, "longer by more than one");
    }

    #[test]
    fn the_allocation_is_bounded_by_the_payload_length() {
        // There is no count field, so the only bound is the payload — and a
        // caller must be able to rely on that rather than on a cap.
        let payload = table(&[10_052; 64]);
        let t = TerrainTextureTable::parse(&payload).expect("parse");
        assert_eq!(t.len(), 64);
        assert!(t.len() <= payload.len() / ENCODED_NAME_LEN);
    }
}
