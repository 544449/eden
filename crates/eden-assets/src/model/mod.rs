//! Model geometry: the FFNA geoset array, and the vertices, indices and
//! normals it yields.
//!
//! A model is an **FFNA container** — byte-for-byte the same framing
//! [`crate::map`] already walks, with a different type byte and a completely
//! different chunk-id space. Chunk `0x0000_0FA0` holds all of its geometry:
//! a header, materials ([`crate::material`]), some further sections, and then
//! an array of `0x24`-byte geoset records **each immediately followed by its
//! own index, vertex, group and seam data, inline and sequential**. There is
//! no offset table anywhere in the geoset array.
//!
//! This module decodes that array. [`Geosets`] walks it, [`Geoset`] is one
//! sub-mesh, and [`VertexLayout`] says where each attribute sits inside a
//! vertex. [`MeshDesc`] is the `Copy`, lifetime-free snapshot of one LOD of
//! one geoset — **the only geometry type `eden-render` may name**, and
//! [`mesh`]'s docs say why a `Geoset` must not cross in its place.
//!
//! # What this module is not
//!
//! Left to others:
//!
//! * **Skinning.** [`skeleton`] parses the chunk, [`pose`] turns it into the
//!   matrix palette a [`TransformId`] indexes, and
//!   [`Pose::matrix`](pose::Pose::matrix) resolves one. **Skinning is not a
//!   thing to do** — rendering is a rigid transform per vertex *group*, with
//!   no weights anywhere in the format — and [`Geoset`] carries
//!   [`TransformId`] opaquely.
//! * **The runtime mean-collapse of a group's `1..=4` transforms into one
//!   matrix, and the two billboard bases.** Game quirks that belong
//!   in `eden-compat`, and `eden-math`'s own module docs forbid
//!   bending it toward compatibility. **[`pose`] deliberately stops short of
//!   both**: it hands out one matrix per [`TransformId`] for a collapser to
//!   mean, and it *reports* the billboard slots
//!   ([`Pose::billboard_slots`](pose::Pose::billboard_slots)) rather than
//!   substituting a basis it would need a camera to build.
//! * **The model-file resolver** — which `.dat` file id a character's
//!   appearance maps to.
//! * **Materials, shaders and anything on a GPU.** [`Geoset::material`] is an
//!   index into a combined array this module does not hold, and nothing here
//!   names a GPU type or an axis convention.
//! * **Where the geoset array starts inside the chunk.** See below; it is the
//!   one thing standing between this parser and retail bytes.
//!
//! # The array's start offset
//!
//! Two of its three parts are known and the third is not:
//!
//! * **Closed — the count.** The geoset count is a `u32` at chunk-header
//!   `+0x44` ([`geoset::GEOSET_COUNT_OFFSET`]), capped at `254`, and the walk
//!   is count-driven rather than run to exhaustion.
//! * **Closed — everything up to the materials.** [`crate::material::MaterialSection`]
//!   parses the `0x54`-byte header, the two tables between it and the
//!   materials, and both material dialects, and reports
//!   [`crate::material::MaterialSection::consumed_bytes`].
//! * **Closed — the two sections between the materials and the geosets.**
//!   `section_flags` bit `0x20` introduces an 8-byte prologue and that many
//!   `0x2E`-stride records, bit `0x80` a table of header-`+0x52` records;
//!   [`chunk`] walks both.
//!   [`Geosets::new`]
//!   still takes the array bytes from its caller.
//!
//! # Not decoded
//!
//! Assumed: the `Diffuse` colour's byte order is BGRA. The 12 bytes of a seam
//!   record and `gr_fvf` bit 7 are carried and not decoded.
//!
//! # Untrusted input
//!
//! 1. **Minimum valid input.** For [`Geosets::new`] with a count of zero, the
//!    empty slice. For one geoset, [`geoset::MIN_GEOSET_LEN`] = **58 bytes**:
//!    the `0x24` record, one `u16` index, one 12-byte position-only vertex,
//!    one `u32` group count and one `u32` transform id. All four of the
//!    record's guarded counts are non-zero or the record is refused, so none
//!    of those tables can be empty — the minimum is forced by the format.
//!
//! 2. **Maximum allocation.** **`1.25 × array.len()`, plus at most 254 fixed
//!    headers.** The vertex block, the index list and the seam table are
//!    **borrowed**, never copied; only the two group tables are decoded. Each
//!    of the four attacker-controlled counts goes through
//!    [`eden_core::Cursor::bounded_count`] against the bytes actually
//!    remaining *before* anything is sized, so across a whole array
//!    `Σ group_count × 4 ≤ len` and `Σ transform_id_count × 4 ≤ len`, giving
//!    `len/4` bytes of `Vec<u8>` and `len` bytes of `Vec<TransformId>`. The
//!    per-geoset fixed part is bounded by [`geoset::GEOSET_COUNT_MAX`] and is
//!    pinned by `a_geoset_is_no_wider_than_its_pinned_size`, so a field added
//!    to [`Geoset`] moves that test before it moves this bound.
//!
//!    `stride == 0` is the one genuinely format-specific hazard — it would
//!    make `vertex_count` multiply out to nothing and therefore be unbounded.
//!    [`VertexLayout::from_dat_fvf`] rejects it by name before the vertex
//!    block is sized, and `bounded_count` rejects a zero stride
//!    unconditionally besides.
//!
//! 3. **Truncation, unknown version, invalid offset.**
//!    * *Truncation* is a hard [`GeosetError::Cursor`] and is never recovered
//!      from. A failed walk is terminal: a model is discarded whole on
//!      any parse failure, and a half-parsed mesh is
//!      worse than none.
//!    * *Unknown version*: the geometry chunk's leading word must be
//!      [`crate::material::GEOMETRY_VERSION`] (`0x26`, decimal 38).
//!      [`geoset_count`] enforces it; there is **no per-record version
//!      field**, so the `0x24` layout is fixed for that version and any other
//!      is refused.
//!    * *Invalid offset*: **there are none in this format.** Every position
//!      is the sum of the lengths before it, so nothing can lie
//!      positionally — the lying is done with counts, which is what answer 2
//!      covers. The cost is that a wrong size term mislocates every later
//!      geoset silently, which is what [`Geosets::remaining`] and
//!      [`Geoset::check_group_indices`] exist to make loud.
//!
//! # Fuzz coverage
//!
//! `fuzz/fuzz_targets/model_geoset.rs` drives [`Geosets`] over arbitrary
//! bytes and re-resolves the borrowed views and the group indices this module
//! documents as bounded, because that is where an out-of-range read would
//! surface rather than in the walk.
//!
//! The geoset count is at chunk-header `+0x44`, capped at `0xFE`.

pub mod action_points;
pub mod billboard;
pub mod bloat;
pub mod chunk;
pub mod cloth;
pub mod cloth_record;
pub mod collision;
pub mod combine;
pub mod director_camera;
pub mod explore;
pub mod fvf;
pub mod geoset;
pub mod lightning_record;
pub mod mesh;
pub mod palette;
pub mod pose;
pub mod reduce;
pub mod skeleton;
pub mod textures;

use eden_core::Cursor;

use crate::material::GEOMETRY_VERSION;

pub use action_points::{
    ActionCoords, ActionPointError, action_coords, light_owners, owners_from_flags,
    place_light_positions,
};
pub use bloat::{BloatError, MODEL_RIFF_TYPE, STREAM2_ORDER, bloat_model};
pub use chunk::{
    GeometryChunkError, GeosetArray, SECTION_FLAG_TABLE_2E, SECTION_FLAG_TABLE_30,
    TABLE_2E_PROLOGUE_LEN, TABLE_2E_STRIDE, TABLE_30_COUNT_OFFSET, TABLE_30_STRIDE,
    locate_geoset_array,
};
pub use director_camera::{
    DIRECTOR_CAMERA_CHUNK_ID, DirectorCamera, DirectorCameraError, parse_director_cameras,
};
pub use fvf::{FvfError, VertexAttr, VertexLayout, VertexSemantic, dat_fvf_to_gr_fvf};
pub use geoset::{
    GEOSET_COUNT_MAX, GEOSET_COUNT_OFFSET, GEOSET_RECORD_LEN, Geoset, GeosetError, Geosets,
    GroupIndex, GroupTable, Lod, MAX_TRANSFORMS_PER_GROUP, MIN_GEOSET_LEN, MaterialIndex,
    SEAM_RECORD_LEN, TransformId,
};
pub use mesh::MeshDesc;
pub use palette::{
    PaletteError, group_palette, group_palette_rows, group_palette_with, uncompacted_lookup,
};
pub use pose::{
    IDENTITY_ROTATION, IDENTITY_SCALE, LocalSample, NORMALISE_GUARD, PROP_DEFAULT_FLAGS,
    PROP_DEFAULT_SEQUENCE, Pose, PoseError, PoseMatrix, SEQUENCE_FLAG_FROZEN,
    SEQUENCE_FLAG_NO_CROSSFADE, SEQUENCE_FLAG_ONE_SHOT, SEQUENCE_FLAG_START_AT_END,
    SequencePlayback, nlerp_shortest, normalise_quaternion,
};
pub use skeleton::{
    ACTION_POINT_LEN, DeformerRecord, HierarchyByte, HierarchyEncoding, KeyTrack, LOD_BAND_LEN,
    PLACED_SOUND_RECORD_LEN, PayloadEnd, PlacedSound, SEQUENCE_RECORD_LEN, SKELETON_CHUNK_ID,
    SKELETON_FLAG_COMPOSITED, SKELETON_HEADER_LEN, SKELETON_VERSION, SOURCE_SKELETON_CHUNK_ID,
    Sequence, SequenceTable, Skeleton, SkeletonData, SkeletonError, TRACK_HEADER_LEN,
    TRANSFORM_FLAG_ANCESTOR_ONLY, TRANSFORM_FLAG_BILLBOARD, TRANSFORM_FLAG_LIGHT,
    TRANSFORM_HIERARCHY_MASK, TRANSFORM_RECORD_LEN, Table, Track, Transform,
};
pub use textures::{
    MATERIAL_TABLE_CHUNK_ID, MIN_ENTRY_LEN, TABLE_HEADER_LEN, TEXTURE_TABLE_CHUNK_ID, TextureRef,
    TextureTable, TextureTableError,
};

/// Reads the geoset count from a geometry chunk's header.
///
/// `chunk` is the whole payload of chunk `0x0000_0FA0`, starting at its
/// version word — the same slice [`crate::material::MaterialSection::parse`]
/// takes. The count is the `u32` at [`GEOSET_COUNT_OFFSET`].
///
/// This does **not** locate the array; see the module docs on why it cannot
/// yet. It answers the other half of [`Geosets::new`]'s arguments.
///
/// # Errors
///
/// [`GeosetError::Version`] when the chunk's leading word is not
/// [`GEOMETRY_VERSION`], [`GeosetError::CountTooLarge`] when the count
/// exceeds [`GEOSET_COUNT_MAX`], or
/// [`GeosetError::Cursor`] when the chunk is too short to hold either field.
pub fn geoset_count(chunk: &[u8]) -> Result<u32, GeosetError> {
    let base = Cursor::new(chunk);

    let mut head = base.at(0)?;
    let version = head.u32_le()?;
    if version != GEOMETRY_VERSION {
        return Err(GeosetError::Version {
            found: version,
            expected: GEOMETRY_VERSION,
        });
    }

    let mut at_count = base.at(GEOSET_COUNT_OFFSET)?;
    let count = at_count.u32_le()?;
    if count > GEOSET_COUNT_MAX {
        return Err(GeosetError::CountTooLarge { count });
    }
    Ok(count)
}

#[cfg(test)]
mod tests {
    use eden_core::CursorErrorKind;

    use super::{
        GEOMETRY_VERSION, GEOSET_COUNT_MAX, GEOSET_COUNT_OFFSET, Geoset, GeosetError, VertexAttr,
        geoset_count,
    };

    /// A geometry chunk header long enough to hold the count field.
    fn chunk_header(version: u32, count: u32) -> Vec<u8> {
        let mut b = vec![0u8; 0x54];
        b[0x00..0x04].copy_from_slice(&version.to_le_bytes());
        b[GEOSET_COUNT_OFFSET..GEOSET_COUNT_OFFSET + 4].copy_from_slice(&count.to_le_bytes());
        b
    }

    #[test]
    fn the_count_comes_from_offset_forty_four() {
        assert_eq!(GEOSET_COUNT_OFFSET, 0x44);
        assert_eq!(geoset_count(&chunk_header(GEOMETRY_VERSION, 0)).unwrap(), 0);
        assert_eq!(
            geoset_count(&chunk_header(GEOMETRY_VERSION, 254)).unwrap(),
            254
        );
    }

    #[test]
    fn a_wrong_version_word_is_refused() {
        assert_eq!(
            geoset_count(&chunk_header(0x25, 1)).unwrap_err(),
            GeosetError::Version {
                found: 0x25,
                expected: GEOMETRY_VERSION,
            }
        );
    }

    #[test]
    fn a_count_past_the_clients_cap_is_refused() {
        assert_eq!(
            geoset_count(&chunk_header(GEOMETRY_VERSION, 255)).unwrap_err(),
            GeosetError::CountTooLarge { count: 255 }
        );
        assert_eq!(GEOSET_COUNT_MAX, 254);
    }

    #[test]
    fn a_chunk_too_short_for_the_count_is_a_cursor_error() {
        let short = chunk_header(GEOMETRY_VERSION, 1);
        for cut in 0..GEOSET_COUNT_OFFSET + 4 {
            let err = geoset_count(&short[..cut]).unwrap_err();
            assert!(
                matches!(
                    err,
                    GeosetError::Cursor(c)
                        if matches!(c.kind, CursorErrorKind::Truncated { .. } | CursorErrorKind::BadWindow { .. })
                ),
                "prefix of {cut} bytes gave {err:?}"
            );
        }
    }

    /// The allocation bound in the module docs quotes a per-geoset fixed
    /// part. Pin it, so adding a field moves this test before it moves the
    /// bound silently.
    #[test]
    fn a_geoset_is_no_wider_than_its_pinned_size() {
        assert_eq!(size_of::<Geoset<'_>>(), 152);
        assert_eq!(size_of::<VertexAttr>(), 6);
    }
}
