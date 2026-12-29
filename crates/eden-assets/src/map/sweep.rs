//! The map-container sweep predicate: which archive records are maps, which
//! of them are the same map, and each one's declared grid.
//!
//! **One implementation.** `eden_client::map_content::sweep` runs it over a retail
//! archive and the explorer's map list is its result.
//!
//! # The predicate
//!
//! *Every live directory record whose **head stream** decompresses to a
//! payload beginning `ffna` with type byte `3`, deduplicated by a digest of
//! that payload.* The lowest id naming a payload is its `file_id`, the second
//! its `alt_file_id`.
//!
//! # Why the archive walk is not here
//!
//! This crate may not name `eden-container` outside its tests (the boundary rule:
//! asset semantics may not reach storage internals; `Cargo.toml`'s dev-edge
//! note), and `eden-container` may not learn what `ffna` means (storage →
//! asset semantics is forbidden too). So the walk belongs to the caller and
//! this module takes `(file id, head bytes)` pairs: [`MapSweep::offer`] one
//! record at a time, [`MapSweep::finish`] for the rows.
//!
//! # The three parser questions
//!
//! - **Minimum valid input:** five bytes, `ffna` and `3`. Anything shorter, or
//!   with another magic or type byte, is not a map and is not an error.
//! - **Maximum allocation:** one `u32` per offered id that is a map, plus one
//!   map entry per distinct payload — bounded by what the caller offers, never
//!   by a length read out of the bytes. The grid read is
//!   [`MapChunks::parse`] and [`TerrainChunk::parse`], whose own module docs
//!   answer for theirs; both are fuzzed (`fuzz_target_1`, `map_terrain`).
//! - **Truncation, unknown version, invalid offset:** a container that will
//!   not walk, or a `Terrain` that will not parse, is still a map — its grid
//!   is `(0, 0)`. Nothing here panics.

use std::collections::BTreeMap;

use super::{ChunkTag, MAGIC, MapChunks, TerrainChunk};

/// The container type byte a map carries.
const MAP_CONTAINER_TYPE: u8 = 3;

/// One distinct map payload in an archive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SweptMap {
    /// The lowest directory id naming the payload.
    pub file_id: u32,
    /// The second id naming the same bytes, where there is one.
    pub alt_file_id: Option<u32>,
    /// The `Terrain` chunk's declared grid width in cells, or `0`.
    pub cells_x: u32,
    /// The `Terrain` chunk's declared grid height in cells, or `0`.
    pub cells_y: u32,
}

/// The bytes [`is_map_container`] reads: the magic and the type byte. A walk
/// may decode only this much of a record to decide whether to offer it.
pub const MAP_HEAD_LEN: usize = MAGIC.len() + 1;

/// Whether `head` is a map container: `ffna`, then type byte `3`.
#[must_use]
pub fn is_map_container(head: &[u8]) -> bool {
    head.get(0..4) == Some(MAGIC.as_slice()) && head.get(4) == Some(&MAP_CONTAINER_TYPE)
}

/// The sweep's state: every map payload offered so far, by digest.
#[derive(Debug, Default)]
pub struct MapSweep {
    /// digest -> (ids naming it, its grid).
    found: BTreeMap<u64, (Vec<u32>, (u32, u32))>,
    /// Map-container head streams offered, counting both ids of a pair.
    heads: u32,
}

impl MapSweep {
    /// An empty sweep.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Offers one record's head-stream plaintext. `true` when it is a map.
    ///
    /// **An id offered twice counts once**: a caller that walks a directory
    /// naming one id twice would otherwise produce a row whose `alt_file_id`
    /// is its own `file_id`.
    pub fn offer(&mut self, file_id: u32, head: &[u8]) -> bool {
        if !is_map_container(head) {
            return false;
        }
        let entry = self.found.entry(digest(head)).or_insert_with(|| {
            // Computed once per distinct payload, not once per id: the second
            // id naming a payload parses to the same grid by construction.
            (Vec::new(), grid_of(head))
        });
        if !entry.0.contains(&file_id) {
            entry.0.push(file_id);
            self.heads = self.heads.saturating_add(1);
        }
        true
    }

    /// Map-container head streams offered so far (both ids of a pair).
    #[must_use]
    pub const fn heads(&self) -> u32 {
        self.heads
    }

    /// Distinct map payloads offered so far.
    #[must_use]
    pub fn distinct(&self) -> usize {
        self.found.len()
    }

    /// One row per distinct payload, ascending by `file_id`.
    #[must_use]
    pub fn finish(self) -> Vec<SweptMap> {
        let mut rows: Vec<SweptMap> = self
            .found
            .into_values()
            .filter_map(|(mut ids, (cells_x, cells_y))| {
                ids.sort_unstable();
                Some(SweptMap {
                    file_id: ids.first().copied()?,
                    alt_file_id: ids.get(1).copied(),
                    cells_x,
                    cells_y,
                })
            })
            .collect();
        rows.sort_by_key(|row| row.file_id);
        rows
    }
}

/// FNV-1a over the whole payload.
///
/// A **content key for grouping**, not a security claim: the two ids naming one
/// map read the same bytes, so any function that separates different payloads
/// will do.
fn digest(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// The container's `Terrain` grid, or `(0, 0)` when it carries none.
///
/// The same selection rule `eden_client::map_content::geometry::load_map` uses — the
/// last `Terrain` record that is not a path-table sibling — so a dimension here
/// is the dimension the explorer will draw.
fn grid_of(bytes: &[u8]) -> (u32, u32) {
    let Ok(container) = MapChunks::parse(bytes) else {
        return (0, 0);
    };
    let Some(chunk) = container
        .by_tag(ChunkTag::Terrain)
        .filter(|chunk| !chunk.id.is_path_table())
        .last()
    else {
        return (0, 0);
    };
    TerrainChunk::parse(chunk.bytes).map_or((0, 0), |t| (t.dim_x.get(), t.dim_y.get()))
}

#[cfg(test)]
mod tests {
    use super::{MapSweep, SweptMap, is_map_container};

    /// A map container with no chunks, tagged so two differ.
    fn map(tag: u8) -> Vec<u8> {
        let mut bytes = b"ffna\x03".to_vec();
        bytes.push(tag);
        bytes
    }

    /// Fails on a predicate that takes any `ffna` (a model is `ffna` type 2),
    /// that reads past a 4-byte payload, or that keys on the id rather than the
    /// payload (two ids naming one map would become two rows).
    #[test]
    fn one_row_per_distinct_map_payload_lowest_id_first() {
        let mut sweep = MapSweep::new();
        assert!(sweep.offer(900, &map(1)));
        assert!(sweep.offer(14, &map(1)), "the same bytes under a second id");
        assert!(sweep.offer(50, &map(2)));
        assert!(!sweep.offer(60, b"ffna\x02model"), "type 2 is a model");
        assert!(!sweep.offer(61, b"ffn"), "truncated");
        assert!(!sweep.offer(62, b"ATEXDXT1"), "another magic");
        assert!(!sweep.offer(63, &[]), "empty");
        assert_eq!(sweep.heads(), 3);
        assert_eq!(sweep.distinct(), 2);
        assert_eq!(
            sweep.finish(),
            vec![
                SweptMap {
                    file_id: 14,
                    alt_file_id: Some(900),
                    cells_x: 0,
                    cells_y: 0,
                },
                SweptMap {
                    file_id: 50,
                    alt_file_id: None,
                    cells_x: 0,
                    cells_y: 0,
                },
            ]
        );
    }

    /// Fails on an id offered twice becoming its own alt, or a chunk-less
    /// container panicking instead of drawing a `(0, 0)` grid.
    #[test]
    fn an_id_offered_twice_is_one_id_and_no_terrain_is_a_zero_grid() {
        let mut sweep = MapSweep::new();
        sweep.offer(7, &map(9));
        sweep.offer(7, &map(9));
        assert_eq!(sweep.heads(), 1);
        let rows = sweep.finish();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows.first().and_then(|r| r.alt_file_id), None);
        assert!(is_map_container(b"ffna\x03"), "five bytes is the minimum");
    }
}
