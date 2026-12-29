//! A map's authored **start points** (its `Mission` chunk, `baseId` 7), and
//! the map explorer's choice of one of them as the spawn.
//!
//! **Who places the player in the live game is the server**: `StoC`
//! `INSTANCE_LOAD_SPAWN_POINT`, which the
//! session and replay legs already pass. A map opened from the explorer list
//! has no server, so it stands the player on one of the points the map file
//! itself carries instead.
//!
//! The lists' roles are unknown: three lists, 0 and 1 oriented and labelled, 2 bare coordinates;
//! every retail point lies inside its map's `MapParameters` rect. **Which list the explorer uses
//! is Eden's choice**: [`explorer_start`] takes list 0's first record (present in all 370 maps),
//! else list 1's first — not a client rule.
//!
//! **Chunk choice**: [`eden_pathing::navmesh::map_parameters`]' rule — the last
//! `Mission` record that is not the path table, `None` when it will not
//! decode, never an earlier record.
//!
//! # Parsing bounds
//!
//! The bytes are parsed by `eden_assets` (`MapChunks`, `Mission`); this
//! module adds no reading of its own. Minimum input, maximum allocation and
//! truncation are `eden_assets::map::metadata`'s answers (`Mission` peaks at
//! 2x its payload); every failure here is `None`.

use eden_assets::map::{ChunkTag, MapChunks, Mission, StartPoint};
use eden_store::AssetSource;

use crate::geometry::fetch;

/// Map `file_id`'s `Mission` chunk out of `source`, or `None` when the map
/// will not fetch, is not a container, or carries no decodable record.
#[must_use]
pub fn load_map_mission(source: &dyn AssetSource, file_id: u32) -> Option<Mission> {
    let bytes = fetch(source, file_id).ok()?;
    let container = MapChunks::parse(&bytes).ok()?;
    mission(&container)
}

/// The container's `Mission` chunk, by the module docs' chunk choice.
#[must_use]
pub fn mission(container: &MapChunks<'_>) -> Option<Mission> {
    let record = container
        .by_tag(ChunkTag::Mission)
        .filter(|chunk| !chunk.id.is_path_table())
        .last()?;
    Mission::parse(record.bytes).ok()
}

/// One start point and where it sits in the chunk.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct ChosenStart {
    /// The list (the mission start type, 0..3; roles UNKNOWN).
    pub list: usize,
    /// The record's index in that list.
    pub index: usize,
    /// The record.
    pub point: StartPoint,
}

/// The explorer's start point: `pick` (`(list, index)`) exactly when given,
/// else list 0's first record, else list 1's first. `None` when the chosen
/// record does not exist.
#[must_use]
pub fn explorer_start(mission: &Mission, pick: Option<(usize, usize)>) -> Option<ChosenStart> {
    let at = |list: usize, index: usize| {
        let point = *mission.starts.get(list)?.get(index)?;
        Some(ChosenStart { list, index, point })
    };
    match pick {
        Some((list, index)) => at(list, index),
        None => at(0, 0).or_else(|| at(1, 0)),
    }
}
