//! A map's navmesh out of its container bytes: the `Path` chunk, with the Map
//! Parameters rect, as a [`PathMap`] ([`path_map_from_container`]), and the
//! live blocking a running view keeps beside it ([`Navmesh`], [`PropStates`]).
//! A map with no usable navmesh is a [`NavmeshError`]. Nothing here panics on
//! any input.
//!
//! **Chunk choice.** The last `Path` record that is not the variant-1 path
//! table, as eden-client's `map_content::geometry::load_map` picks `Terrain`; a last record that
//! will not decode is an error, not a fall back to an earlier one.
//! [`path_chunk`] is that selection, and the pick's plane bindings and
//! this crate's retail smoke call it too, so they cannot bind a different
//! record. For duplicates of **one** id `(tag, variant,
//! stage)` this is the client's lookup: it keeps the last record of a repeated
//! id (`MapChunks`' docs), so an earlier one is never read. Across
//! **different** non-table variants or stages the client keys each id
//! separately, and taking the last of them all is Eden's choice (the two agree
//! while a map has one non-table `Path` id). The rect comes from
//! [`map_parameters`], by the same rule and under the same caveat. Without a
//! rect the walk's final-point gate passes every point and the obstacle query
//! finds nothing ([`PathMap::with_rect`]).
//!
//! # Input limits
//!
//! The bytes are parsed by `eden_assets` (`MapChunks`, `PathChunk`,
//! `MapParameters`); this module adds no reading of its own. **Minimum
//! input**: a map container holding one decodable `Path` record. **Maximum
//! allocation**: the parsed chunk (bounded by `3 × input`, `path.rs`) plus
//! [`PathMap::new`]'s per-plane and per-portal tables. **Truncation, an
//! unknown version, an invalid offset**: each is a [`NavmeshError`] — the
//! container walk's, the chunk parser's, or the pairing pass's refusal.
//!
//! **Runtime blocking.** `StoC 273 PropState` closes and opens the planes
//! the map's props carry ([`PropStates`], [`Navmesh::sync_props`]), so the session's click, walk
//! and playback honour gates and doors.

use std::collections::BTreeMap;

use eden_assets::map::{
    ChunkTag, MapChunkError, MapChunks, MapParameters, PathChunk, PathError, WorldRect,
};

use crate::blocked::{blocked_planes, tag_table};
use crate::{BlockedPlanes, PathMap, PathMapError, PathQuery};

/// Why a map container has no navmesh.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum NavmeshError {
    /// The bytes are not an `ffna` chunk container.
    #[error("not a map container: {0}")]
    NotAContainer(#[from] MapChunkError),
    /// A container with no `Path` record.
    #[error("the map carries no Path chunk")]
    NoPathChunk,
    /// The record is there and is not a `Path` payload.
    #[error("the Path chunk would not decode: {0}")]
    Decode(#[from] PathError),
    /// The chunk decodes and its portals do not pair one-to-one.
    #[error("the Path chunk was refused: {0}")]
    Refused(#[from] PathMapError),
}

/// A map container's navmesh (see the module docs for which records).
///
/// # Errors
///
/// [`NavmeshError`].
pub fn path_map_from_container(bytes: &[u8]) -> Result<PathMap, NavmeshError> {
    let container = MapChunks::parse(bytes)?;
    let map = PathMap::new(path_chunk(&container)?)?;
    let rect: Option<WorldRect> = map_parameters(&container).map(|params| params.rect);
    Ok(match rect {
        Some(rect) => map.with_rect(rect),
        None => map,
    })
}

/// The container's navmesh record, parsed: the last `Path` record that is
/// not the path table (the module docs' chunk choice). The one selection the
/// navmesh ([`path_map_from_container`]), the pick's plane bindings
/// (eden-client's `MapPick::load`) and the retail smoke share, so they cannot bind
/// different records: a last record that will not decode is an error, never
/// a fall back to an earlier record.
///
/// # Errors
///
/// [`NavmeshError::NoPathChunk`] or [`NavmeshError::Decode`].
pub fn path_chunk(container: &MapChunks<'_>) -> Result<PathChunk, NavmeshError> {
    let record = container
        .by_tag(ChunkTag::Path)
        .filter(|chunk| !chunk.id.is_path_table())
        .last()
        .ok_or(NavmeshError::NoPathChunk)?;
    Ok(PathChunk::parse(record.bytes)?)
}

/// The container's Map Parameters, by [`path_chunk`]'s rule: the last
/// record that is not the path table, `None` when there is none or it will
/// not decode — never an earlier record. The navmesh's rect, the pick's map
/// and terrain rects and the retail smoke share it.
#[must_use]
pub fn map_parameters(container: &MapChunks<'_>) -> Option<MapParameters> {
    let record = container
        .by_tag(ChunkTag::MapParameters)
        .filter(|chunk| !chunk.id.is_path_table())
        .last()?;
    MapParameters::parse(record.bytes).ok()
}

/// The instance's `StoC 273 PropState` records, merged: each prop tag's
/// layer bits as the records left them (a set bit: that layer closed).
///
/// The client applies each record at once: for each bit of `changedMask` it opens or closes the
/// one plane bound to the tag's prop and that layer (a set `state` bit closes it). Every plane
/// is open at map load. So a plane's bit is the last changed value of its layer's bit since the
/// load, which is what [`PropStates::apply`] keeps per tag, and [`Navmesh::sync_props`] reads
/// it back through the same lookups ([`crate::blocked`]). Keeping the records rather than a
/// plane set is Eden's: the records outlive a navmesh loaded after them (the viewer's), where
/// the client always has its map before the first `273` (the server sends props only after
/// `CtoS 144`, which follows the map build).
///
/// Assumed: equal to the client's per-record writes except where two keys meet
/// one plane: two tags of one prop, or two planes with one `(prop, layer)`
/// binding; here every bound plane follows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PropStates {
    states: BTreeMap<u16, u32>,
    /// Grows on every change and every reset, never back: a navmesh synced
    /// at one version is current until it moves.
    version: u64,
}

impl PropStates {
    /// One `273 {tag, state, changedMask}`: the layers in `changed` take
    /// `state`'s bits, the rest keep theirs. `changed == 0` (each prop's
    /// load-time `273 {tag, 0, 0}`) changes nothing, as
    /// the client's loop never runs.
    pub fn apply(&mut self, tag: u16, state: u32, changed: u32) {
        if changed == 0 {
            return;
        }
        let bits = self.states.entry(tag).or_insert(0);
        *bits = (*bits & !changed) | (state & changed);
        self.version = self.version.wrapping_add(1);
    }

    /// A map load: every layer open.
    pub fn reset(&mut self) {
        self.states.clear();
        self.version = self.version.wrapping_add(1);
    }

    /// Each tag's merged bits.
    #[must_use]
    pub const fn states(&self) -> &BTreeMap<u16, u32> {
        &self.states
    }

    /// The change counter ([`Navmesh::sync_props`]).
    #[must_use]
    pub const fn version(&self) -> u64 {
        self.version
    }
}

/// A map's static navmesh and the live blocking beside it: what a running
/// view hands the world's path queries.
///
/// The two stay separate values (`eden_assets::map::path`: *"must not bake
/// the two together at load"*); the blocking starts empty and is the
/// server's to change: `StoC 273`, kept as [`PropStates`] and read here by
/// [`Navmesh::sync_props`] through the map's prop tags
/// ([`Navmesh::with_prop_tags`]). Both readers honour it — the search's
/// portal expansion and the walk's plane crossings ([`crate::search`],
/// "Runtime blocking").
#[derive(Clone, Debug)]
pub struct Navmesh {
    map: PathMap,
    blocked: BlockedPlanes,
    /// The prop tag table: tag → prop index.
    tags: BTreeMap<u16, u16>,
    /// The [`PropStates::version`] `blocked` was read at; `None`: never.
    synced: Option<u64>,
}

impl Navmesh {
    /// `map`, nothing blocked, no prop tags (every `273` blocks nothing).
    #[must_use]
    pub fn new(map: PathMap) -> Self {
        Self {
            map,
            blocked: BlockedPlanes::default(),
            tags: BTreeMap::new(),
            synced: None,
        }
    }

    /// The map's prop tags, `(tag, prop index)` in file order
    /// (`MapLoader::prop_tags`), as the prop tag lookup's table
    /// ([`crate::blocked::tag_table`]).
    #[must_use]
    pub fn with_prop_tags(mut self, tags: impl IntoIterator<Item = (u16, usize)>) -> Self {
        self.tags = tag_table(tags);
        self.synced = None;
        self
    }

    /// The blocked planes as `props` leave them, re-read only when `props`
    /// changed since the last call: a closed layer blocks the plane bound to
    /// its tag's prop and that layer; an unknown tag, an unbound layer and
    /// the ground plane block nothing ([`crate::blocked::blocked_planes`]).
    pub fn sync_props(&mut self, props: &PropStates) {
        if self.synced == Some(props.version()) {
            return;
        }
        self.blocked = blocked_planes(&self.map, &self.tags, props.states());
        self.synced = Some(props.version());
    }

    /// The static geometry.
    #[must_use]
    pub const fn map(&self) -> &PathMap {
        &self.map
    }

    /// The server's blocked planes.
    #[must_use]
    pub const fn blocked(&self) -> &BlockedPlanes {
        &self.blocked
    }

    /// The query the world asks (`World::advance_view_with`,
    /// `World::apply_with`).
    #[must_use]
    pub const fn query(&self) -> PathQuery<'_> {
        PathQuery {
            map: &self.map,
            blocked: &self.blocked,
        }
    }
}

#[cfg(test)]
mod tests;
