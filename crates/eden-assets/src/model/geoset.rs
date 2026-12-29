//! The geoset array: `0x24`-byte records, each immediately followed by its
//! own index, vertex, group and seam data, inline and sequential.
//!
//! There is **no offset table anywhere in this format**. Every position is
//! the sum of the lengths before it, which is why a single wrong size term
//! silently mislocates every geoset after the first rather than failing —
//! and why [`Geosets::remaining`] exists.

use std::ops::Range;

use eden_core::{Cursor, CursorError};

use super::fvf::{FvfError, VertexLayout, VertexSemantic};

/// Bytes of geoset record header, before its payload.
pub const GEOSET_RECORD_LEN: usize = 0x24;

/// Byte offset of the geoset count inside the geometry chunk's `0x54`-byte
/// header.
///
/// The count is stored, and the walk is count-driven rather than run until
/// the chunk window is exhausted; see the module docs on [`super`].
pub const GEOSET_COUNT_OFFSET: usize = 0x44;

/// The largest geoset count accepted: `count > 0xFE` is refused before anything
/// is allocated.
pub const GEOSET_COUNT_MAX: u32 = 0xFE;

/// The most transform ids one vertex group may name.
pub const MAX_TRANSFORMS_PER_GROUP: u32 = 4;

/// On-disk size of one trailing seam record. Not decoded here.
pub const SEAM_RECORD_LEN: usize = 12;

/// The smallest geoset a walk can accept: the record, one index, one
/// position-only vertex, one group count and one transform id.
///
/// `0x24 + 2 + 12 + 4 + 4`. All four of the record's guarded counts are
/// non-zero or the record is refused, so none of those four tables can be
/// empty — the minimum is forced by the format, not chosen.
pub const MIN_GEOSET_LEN: usize = GEOSET_RECORD_LEN + 2 + 12 + 4 + 4;

/// Which of the combined material array's entries a geoset draws with.
///
/// Not an index into any single array Eden holds: layered materials occupy
/// `[0, layered_count)` and binary materials
/// `[layered_count, layered_count + binary_count)` of one index space, and
/// **there is no modulo**. Inventing one produces a bug.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct MaterialIndex(pub u16);

/// A skeleton transform ("bone") id.
///
/// The same index space as the skeleton's world-transform slots, which is
/// what lets a billboard flag in chunk `0x0FA1` reach a vertex group.
/// A distinct type rather than a bare `u32` for exactly
/// that reason; **this crate does not parse the skeleton** and never resolves
/// one.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct TransformId(pub u32);

/// Index of a vertex group within one geoset.
///
/// The unit of rigid transform: each group names `1..=4` transform ids, which
/// collapse into **one** matrix per group by unweighted
/// arithmetic mean with no re-orthonormalisation. There are no per-vertex
/// weights and no bind-pose inverses in this format.
/// That collapse is a game quirk, reproduced in [`super::combine`].
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct GroupIndex(pub u32);

/// Which detail level's index range to draw.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Lod {
    /// Full detail.
    L0,
    /// First reduction.
    L1,
    /// Second reduction.
    L2,
}

/// The two group tables, decoded.
///
/// Small and bounded twice over, so these are owned rather than borrowed —
/// they are consulted repeatedly by index and an iterator would be a worse
/// API for no memory saving.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct GroupTable {
    /// One entry per group, each `1..=4`. Stored `u8` because
    /// [`MAX_TRANSFORMS_PER_GROUP`] is 4; on disk each is a `u32`.
    transform_counts: Vec<u8>,
    /// Flattened bone ids; group `g` owns the slice starting at the sum of
    /// the preceding counts.
    transform_ids: Vec<TransformId>,
}

impl GroupTable {
    /// A table from its two arrays as another record carries them (a cloth
    /// piece's `+0x00`/`+0x04` arrays): per-group counts `1..=4`, then the
    /// flattened ids. `None` when a count is out of range or the ids do not sum.
    #[must_use]
    pub fn from_parts(counts: &[u32], ids: &[u32]) -> Option<Self> {
        let transform_counts = counts
            .iter()
            .map(|&c| u8::try_from(c).ok().filter(|c| (1..=4).contains(c)))
            .collect::<Option<Vec<u8>>>()?;
        let sum: usize = transform_counts.iter().map(|&c| usize::from(c)).sum();
        (sum == ids.len() && !transform_counts.is_empty()).then(|| Self {
            transform_counts,
            transform_ids: ids.iter().copied().map(TransformId).collect(),
        })
    }

    /// How many vertex groups this geoset has. Always `>= 1`.
    #[must_use]
    pub fn group_count(&self) -> u32 {
        u32::try_from(self.transform_counts.len()).unwrap_or(u32::MAX)
    }

    /// The `1..=4` transform ids group `g` is bound to, or `None` when `g` is
    /// out of range.
    #[must_use]
    pub fn transforms_of(&self, g: GroupIndex) -> Option<&[TransformId]> {
        let g = usize::try_from(g.0).ok()?;
        let start = self
            .transform_counts
            .get(..g)?
            .iter()
            .try_fold(0usize, |acc, &c| acc.checked_add(usize::from(c)))?;
        let len = usize::from(*self.transform_counts.get(g)?);
        self.transform_ids.get(start..start.checked_add(len)?)
    }

    /// Per-group transform counts, in group order.
    #[must_use]
    pub fn transform_counts(&self) -> &[u8] {
        &self.transform_counts
    }

    /// Every transform id, flattened, in group order.
    #[must_use]
    pub fn transform_ids(&self) -> &[TransformId] {
        &self.transform_ids
    }
}

/// One geoset: a sub-mesh with its own material, vertex layout and groups.
///
/// Borrows the chunk it was parsed from. The vertex block, the index list and
/// the seam table are `&[u8]` views into the caller's buffer; only the
/// `0x24`-byte header and the two small group tables are decoded and owned.
/// That split is what gives a zero-copy path for
/// everything large, one bounded allocation per geoset, and no `unsafe`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Geoset<'a> {
    index: u32,
    material: MaterialIndex,
    exporter_flag: u16,
    lod_index_counts: [u32; 3],
    vertex_count: u32,
    layout: VertexLayout,
    vertices: &'a [u8],
    indices: &'a [u8],
    groups: GroupTable,
    seams: &'a [u8],
}

impl<'a> Geoset<'a> {
    /// This geoset's position in its chunk's geoset array.
    #[must_use]
    pub fn index(&self) -> u32 {
        self.index
    }

    /// Record `+0x00`. A `u16`.
    #[must_use]
    pub fn material(&self) -> MaterialIndex {
        self.material
    }

    /// Record `+0x02`: the exporter flag, `0`/`1`. **Bit 0 hides this geoset
    /// at the farthest distance level** ([`Lod::L2`]).
    ///
    /// The visibility is set again whenever the instance's distance level
    /// changes: shown unless the level is far. In the download form it is bit
    /// `0x20` of the geoset's flags.
    ///
    /// Eden hides such a geoset at [`Lod::L2`] where it selects LODs (the
    /// maximum detail option off).
    #[must_use]
    pub fn exporter_flag(&self) -> u16 {
        self.exporter_flag
    }

    /// Record `+0x04`, `+0x08`, `+0x0C` — the three declared LOD index
    /// counts, before the dedup rule is applied. Use [`Geoset::lod_range`] to
    /// draw one.
    #[must_use]
    pub fn lod_index_counts(&self) -> [u32; 3] {
        self.lod_index_counts
    }

    /// The vertex layout the vertex block is in.
    #[must_use]
    pub fn layout(&self) -> &VertexLayout {
        &self.layout
    }

    /// Record `+0x10`. Never zero.
    #[must_use]
    pub fn vertex_count(&self) -> u32 {
        self.vertex_count
    }

    /// `vertex_count * stride` bytes, in [`Geoset::layout`]'s layout.
    ///
    /// Already the runtime layout: the on-disk block is sized with the
    /// *runtime* stride, so there is no packed disk form to unpack.
    #[must_use]
    pub fn vertex_bytes(&self) -> &'a [u8] {
        self.vertices
    }

    /// The raw index bytes: `total_indices * 2`, little-endian.
    #[must_use]
    pub fn index_bytes(&self) -> &'a [u8] {
        self.indices
    }

    /// The vertex groups and their transform ids.
    #[must_use]
    pub fn groups(&self) -> &GroupTable {
        &self.groups
    }

    /// `seam_count * 12` bytes, **undecoded**.
    ///
    /// Record `+0x20` counts 12-byte records. The contents are
    /// `{vertex index, key_a, key_b}`, used when models combine and decoded
    /// by `eden_client::geometry::seams`.
    #[must_use]
    pub fn seam_bytes(&self) -> &'a [u8] {
        self.seams
    }

    /// Little-endian `u16` indices, in file order — **one** triangle list
    /// spanning every group.
    ///
    /// An iterator rather than a `&[u16]`: the chunk buffer is byte-aligned
    /// and the format guarantees no alignment, so a slice cast would need
    /// `unsafe`. `eden-core`'s cursor docs record the same decision, which is
    /// why `records::<N>` was left out of it.
    pub fn indices(&self) -> impl Iterator<Item = u16> + 'a {
        // `chunks_exact(2)` yields slices of exactly two bytes, so the
        // conversion always succeeds; `unwrap_or` keeps this total without an
        // index expression.
        self.indices
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u16::from_le_bytes(*pair))
    }

    /// The index range for one LOD, applying the dedup rule.
    ///
    /// An LOD whose index count equals the **previous** LOD's is not stored again and shares that
    /// LOD's range. Note the comparison chain — L1 against L0, **L2 against L1**, not against L0.
    ///
    /// The returned range indexes [`Geoset::indices`], not vertices.
    #[must_use]
    pub fn lod_range(&self, lod: Lod) -> Range<u32> {
        let [n0, n1, n2] = self.lod_index_counts;
        let start1 = if n1 == n0 { 0 } else { n0 };
        let stored_after_1 = if n1 == n0 { n0 } else { n0.saturating_add(n1) };
        match lod {
            Lod::L0 => 0..n0,
            Lod::L1 => start1..start1.saturating_add(n1),
            Lod::L2 => {
                if n2 == n1 {
                    start1..start1.saturating_add(n1)
                } else {
                    stored_after_1..stored_after_1.saturating_add(n2)
                }
            }
        }
    }

    /// Vertex `i`'s group index, or `None` when the layout carries no
    /// [`VertexSemantic::Group`] attribute or `i` is out of range.
    ///
    /// The absence is meaningful rather than a default: the attribute is
    /// required whenever there is more than one group, so no group attribute
    /// means **exactly one group** and the single-matrix case is `group_count
    /// == 1`, not a special path.
    ///
    /// The value is read straight off disk and is **not range-checked here**
    /// — run [`Geoset::check_group_indices`] before using one to index
    /// anything.
    #[must_use]
    pub fn group_of_vertex(&self, i: u32) -> Option<GroupIndex> {
        let attr = self.layout.attr(VertexSemantic::Group)?;
        let stride = usize::from(self.layout.stride().get());
        let base = usize::try_from(i)
            .ok()?
            .checked_mul(stride)?
            .checked_add(usize::from(attr.offset))?;
        let word = self.vertices.get(base..base.checked_add(4)?)?;
        Some(GroupIndex(u32::from_le_bytes(
            <[u8; 4]>::try_from(word).unwrap_or([0; 4]),
        )))
    }

    /// Validates every vertex's group index against the group tables.
    ///
    /// Two checks, and the second is free:
    ///
    /// 1. Every group index is `< group_count`.
    /// 2. The indices are **non-decreasing**. Vertices are stored contiguously
    ///    in group order. This costs nothing extra and it is **the check that
    ///    catches a wrong stride**, which is otherwise the hardest error in this
    ///    format to notice: a mis-strided walk still parses, still lands on
    ///    plausible bytes, and produces garbled geometry rather than an error.
    ///
    /// Not run at parse time, because it is `O(vertex_count)` over the block
    /// this parser exists to *avoid* touching. Returns `Ok(())` immediately
    /// when the layout has no group attribute.
    ///
    /// It does **not** require every group to be non-empty; nothing on record
    /// says a group must own a vertex.
    ///
    /// # Errors
    ///
    /// [`GeosetError::GroupIndexOutOfRange`] or
    /// [`GeosetError::GroupOrderNotContiguous`], naming the first offending
    /// vertex.
    pub fn check_group_indices(&self) -> Result<(), GeosetError> {
        if !self.layout.has(VertexSemantic::Group) {
            return Ok(());
        }
        let group_count = self.groups.group_count();
        let mut previous = 0u32;
        for vertex in 0..self.vertex_count {
            let Some(GroupIndex(group)) = self.group_of_vertex(vertex) else {
                break;
            };
            if group >= group_count {
                return Err(GeosetError::GroupIndexOutOfRange {
                    index: self.index,
                    vertex,
                    group,
                    group_count,
                });
            }
            if group < previous {
                return Err(GeosetError::GroupOrderNotContiguous {
                    index: self.index,
                    vertex,
                    group,
                    previous,
                });
            }
            previous = group;
        }
        Ok(())
    }

    /// Reads one record and its payload, leaving `cur` on the next record.
    fn read(cur: &mut Cursor<'a>, index: u32) -> Result<Self, GeosetError> {
        // Scalar by scalar: the record is 4-aligned in practice but nothing
        // in the format guarantees it.
        let material = MaterialIndex(cur.u16_le()?); // +0x00
        let exporter_flag = cur.u16_le()?; // +0x02
        let n0 = cur.u32_le()?; // +0x04
        let n1 = cur.u32_le()?; // +0x08
        let n2 = cur.u32_le()?; // +0x0C
        let vertex_count = cur.u32_le()?; // +0x10
        let dat_fvf = cur.u32_le()?; // +0x14
        let group_count = cur.u32_le()?; // +0x18
        let transform_id_count = cur.u32_le()?; // +0x1C
        let seam_count = cur.u32_le()?; // +0x20

        // A record with any of these zero is refused, so `group_count >= 1` and
        // `transform_id_count >= 1` always hold for an accepted geoset.
        //
        // **`seam_count` is deliberately NOT here, and adding it would refuse
        // most of the archive**: most retail geosets have `seam_count == 0`.
        for (value, field) in [
            (n0, "index_count_lod0"),
            (vertex_count, "vertex_count"),
            (group_count, "group_count"),
            (transform_id_count, "transform_id_count"),
        ] {
            if value == 0 {
                return Err(GeosetError::ZeroCount { index, field });
            }
        }

        let layout = VertexLayout::from_dat_fvf(dat_fvf)
            .map_err(|source| GeosetError::Fvf { index, source })?;
        if group_count > 1 && !layout.has(VertexSemantic::Group) {
            return Err(GeosetError::GroupsWithoutGroupAttribute { index, group_count });
        }

        // The dedup rule, in `u64` so three `u32` counts cannot wrap before
        // they are bounded against the buffer.
        let stored_1 = if n1 == n0 { 0 } else { n1 };
        let stored_2 = if n2 == n1 { 0 } else { n2 };
        let total_indices = u64::from(n0)
            .checked_add(u64::from(stored_1))
            .and_then(|sum| sum.checked_add(u64::from(stored_2)))
            .ok_or(GeosetError::SizeOverflow { index })?;

        // Order is the file's.
        let indices = take_records(cur, total_indices, 2, index)?;
        let vertices = take_records(
            cur,
            u64::from(vertex_count),
            usize::from(layout.stride().get()),
            index,
        )?;
        let groups = read_group_table(cur, index, group_count, transform_id_count)?;
        let seams = take_records(cur, u64::from(seam_count), SEAM_RECORD_LEN, index)?;

        Ok(Self {
            index,
            material,
            exporter_flag,
            lod_index_counts: [n0, n1, n2],
            vertex_count,
            layout,
            vertices,
            indices,
            groups,
            seams,
        })
    }
}

/// The geoset array of one geometry chunk, walked lazily.
///
/// Each [`Iterator::next`] decodes one record and its payload. The walk stops
/// after [`Geosets::declared_count`] records, or at the first error — a
/// failure is terminal, because the format has no offsets and there is no
/// position to resynchronise on.
#[derive(Clone, Debug)]
pub struct Geosets<'a> {
    cursor: Cursor<'a>,
    count: u32,
    next_index: u32,
    failed: bool,
}

impl<'a> Geosets<'a> {
    /// Walks `array` as `count` geoset records.
    ///
    /// `array` must begin at the first record. `count` is the geometry
    /// chunk header's `+0x44`; [`super::geoset_count`] reads it.
    ///
    /// The walk is **count-driven, not exhaustion-driven**: it reads exactly
    /// `count` records and stops, so trailing bytes are not an error here. What
    /// *is* an invariant, one level up, is that the chunk walk as a whole lands
    /// exactly on the chunk end. A caller
    /// holding the whole chunk can check its share of that with
    /// [`Geosets::remaining`].
    ///
    /// # Errors
    ///
    /// [`GeosetError::CountTooLarge`] when `count` exceeds
    /// [`GEOSET_COUNT_MAX`], rejected before allocating.
    pub fn new(array: &'a [u8], count: u32) -> Result<Self, GeosetError> {
        if count > GEOSET_COUNT_MAX {
            return Err(GeosetError::CountTooLarge { count });
        }
        Ok(Self {
            cursor: Cursor::new(array),
            count,
            next_index: 0,
            failed: false,
        })
    }

    /// The record count this walk was constructed with.
    #[must_use]
    pub fn declared_count(&self) -> u32 {
        self.count
    }

    /// Bytes of `array` consumed so far.
    #[must_use]
    pub fn consumed_bytes(&self) -> usize {
        self.cursor.position()
    }

    /// Bytes of `array` left unread.
    ///
    /// After a complete walk this is the highest-value check the format
    /// offers: the array is a pure sequential walk with no offset table, so
    /// an error in *any* size term — the LOD dedup rule, a stride table, the
    /// `× 12` seam records — leaves the walk finishing in the wrong place.
    #[must_use]
    pub fn remaining(&self) -> usize {
        self.cursor.remaining()
    }
}

impl<'a> Iterator for Geosets<'a> {
    type Item = Result<Geoset<'a>, GeosetError>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.failed || self.next_index >= self.count {
            return None;
        }
        match Geoset::read(&mut self.cursor, self.next_index) {
            Ok(geoset) => {
                self.next_index = self.next_index.saturating_add(1);
                Some(Ok(geoset))
            }
            Err(err) => {
                self.failed = true;
                Some(Err(err))
            }
        }
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        if self.failed {
            return (0, Some(0));
        }
        let left =
            usize::try_from(self.count.saturating_sub(self.next_index)).unwrap_or(usize::MAX);
        (0, Some(left))
    }
}

/// Bounds `count` records of `stride` bytes against what the window actually
/// holds, then borrows them as one block.
///
/// Every attacker-controlled count in this format goes through here before
/// anything is sized, against the buffer rather than a fixed cap.
fn take_records<'a>(
    cur: &mut Cursor<'a>,
    count: u64,
    stride: usize,
    index: u32,
) -> Result<&'a [u8], GeosetError> {
    let count = usize::try_from(count).map_err(|_| GeosetError::SizeOverflow { index })?;
    let count = cur.bounded_count(count, stride)?;
    // `bounded_count` has already proved this product fits in the remaining
    // bytes; `checked_mul` says so structurally rather than by argument.
    let bytes = count
        .checked_mul(stride)
        .ok_or(GeosetError::SizeOverflow { index })?;
    Ok(cur.take(bytes)?)
}

/// Reads `group_transform_count[group_count]` then
/// `transform_ids[transform_id_count]`, validating both.
fn read_group_table(
    cur: &mut Cursor<'_>,
    index: u32,
    group_count: u32,
    transform_id_count: u32,
) -> Result<GroupTable, GeosetError> {
    let groups = usize::try_from(group_count).map_err(|_| GeosetError::SizeOverflow { index })?;
    let groups = cur.bounded_count(groups, 4)?;
    let mut transform_counts = Vec::with_capacity(groups);
    let mut sum = 0u32;
    for group in 0..group_count {
        let raw = cur.u32_le()?;
        // One expression for one condition: the `u8` narrowing and the
        // `1..=4` bound have the same failure.
        let count = u8::try_from(raw)
            .ok()
            .filter(|c| (1..=4).contains(c))
            .ok_or(GeosetError::GroupTransformCount {
                index,
                group,
                count: raw,
            })?;
        sum = sum
            .checked_add(u32::from(count))
            .ok_or(GeosetError::SizeOverflow { index })?;
        transform_counts.push(count);
    }
    if sum != transform_id_count {
        return Err(GeosetError::TransformIdCountMismatch {
            index,
            sum,
            declared: transform_id_count,
        });
    }

    let ids =
        usize::try_from(transform_id_count).map_err(|_| GeosetError::SizeOverflow { index })?;
    let ids = cur.bounded_count(ids, 4)?;
    let mut transform_ids = Vec::with_capacity(ids);
    for _ in 0..transform_id_count {
        transform_ids.push(TransformId(cur.u32_le()?));
    }

    Ok(GroupTable {
        transform_counts,
        transform_ids,
    })
}

/// Why walking a geoset array failed.
///
/// Every number a diagnostic needs is a **named field**, readable without
/// first knowing the variant. `Copy`
/// and allocation-free, so validation-heavy code may return one freely.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum GeosetError {
    /// A read ran past the end of the window, or a count could not fit in the
    /// bytes remaining.
    #[error(transparent)]
    Cursor(#[from] CursorError),

    /// The geometry chunk's leading version word was not
    /// [`crate::material::GEOMETRY_VERSION`]; the whole model is discarded.
    /// Raised only by
    /// [`super::geoset_count`].
    #[error("unsupported geometry version {found:#x}, expected {expected:#x}")]
    Version {
        /// The word actually present.
        found: u32,
        /// The only accepted value.
        expected: u32,
    },

    /// The declared geoset count exceeds [`GEOSET_COUNT_MAX`].
    #[error("geoset count {count} exceeds the maximum of {GEOSET_COUNT_MAX}")]
    CountTooLarge {
        /// The count read from the chunk header.
        count: u32,
    },

    /// One of the four counts required to be non-zero was zero.
    #[error("geoset {index}: required count `{field}` is zero")]
    ZeroCount {
        /// Position in the geoset array.
        index: u32,
        /// Which of the four: `index_count_lod0`, `vertex_count`,
        /// `group_count` or `transform_id_count`.
        field: &'static str,
    },

    /// The record's vertex format word could not be decoded.
    #[error("geoset {index}: {source}")]
    Fvf {
        /// Position in the geoset array.
        index: u32,
        /// What was wrong with the format word.
        #[source]
        source: FvfError,
    },

    /// `group_count > 1` without a [`super::fvf::GR_FVF_GROUP`] attribute, which
    /// is required whenever there is more than one group.
    #[error("geoset {index}: {group_count} groups but no group attribute in the vertex format")]
    GroupsWithoutGroupAttribute {
        /// Position in the geoset array.
        index: u32,
        /// Record `+0x18`.
        group_count: u32,
    },

    /// `group_transform_count[g]` outside `1..=`[`MAX_TRANSFORMS_PER_GROUP`].
    #[error(
        "geoset {index}: group {group} names {count} transforms, max {MAX_TRANSFORMS_PER_GROUP}"
    )]
    GroupTransformCount {
        /// Position in the geoset array.
        index: u32,
        /// Which group.
        group: u32,
        /// The count read from the file.
        count: u32,
    },

    /// `Σ group_transform_count[] != transform_id_count`: the flattened
    /// table's length disagrees with the per-group counts.
    #[error("geoset {index}: group counts sum to {sum}, header declares {declared}")]
    TransformIdCountMismatch {
        /// Position in the geoset array.
        index: u32,
        /// Sum over the per-group counts.
        sum: u32,
        /// Record `+0x1C`.
        declared: u32,
    },

    /// A vertex names a group `>= group_count`. Raised only by
    /// [`Geoset::check_group_indices`], never by the walk.
    #[error("geoset {index}: vertex {vertex} names group {group}, count is {group_count}")]
    GroupIndexOutOfRange {
        /// Position in the geoset array.
        index: u32,
        /// Which vertex.
        vertex: u32,
        /// The group index read from the vertex.
        group: u32,
        /// The geoset's group count.
        group_count: u32,
    },

    /// A vertex's group index went backwards, so vertices are not stored
    /// contiguously in group order. Raised only by
    /// [`Geoset::check_group_indices`].
    #[error("geoset {index}: vertex {vertex} is in group {group} after group {previous}")]
    GroupOrderNotContiguous {
        /// Position in the geoset array.
        index: u32,
        /// Which vertex.
        vertex: u32,
        /// This vertex's group.
        group: u32,
        /// The previous vertex's group.
        previous: u32,
    },

    /// A size term overflowed `usize` on this target before it could be
    /// bounded. Unreachable on a 64-bit host for any real chunk; it exists so
    /// the arithmetic has no wrapping path at all.
    #[error("geoset {index}: a size term overflowed")]
    SizeOverflow {
        /// Position in the geoset array.
        index: u32,
    },
}

#[cfg(test)]
mod tests;
