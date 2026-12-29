//! A loaded map's navmesh, fetched: map file id in, an
//! [`eden_pathing::PathMap`] out ([`load_path_map`]), and the running views'
//! one choice between that navmesh ([`Navmesh`]) and the straight line
//! ([`apply_on`], [`advance_view_on`]).
//!
//! [`crate::map_content::sky`]'s sibling and the same shape: one map file id in, one
//! answer out, total. A map with no usable navmesh is an [`MapPathError`] the
//! caller reports, and **the documented fallback is the straight line**
//! ([`eden_pathing::StraightLine`]): the world's playback and the synthetic
//! agents then run as they did before a map was available. Nothing here
//! panics on any input. Which records the navmesh is read from, and the
//! byte-level answers, are [`eden_pathing::navmesh`]'s.
//!
//! **Map geometry comes from the archive**: Eden's container cannot serve map
//! containers yet, so callers hand this a legacy-archive source.

use eden_assets::map::MapChunks;
use eden_pathing::PathMap;
use eden_pathing::navmesh::{Navmesh, NavmeshError, map_parameters, path_map_from_container};
use eden_store::{AssetSource, StoreError};

use crate::geometry::fetch;
use crate::world::{StallNotice, World, WorldError, WorldEvent};

/// Why a map has no navmesh.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum MapPathError {
    /// The store has no such id, or would not read it.
    #[error("map fetch failed: {0}")]
    Fetch(#[from] StoreError),
    /// The bytes are there and hold no usable navmesh.
    #[error(transparent)]
    Navmesh(#[from] NavmeshError),
}

/// Map `file_id`'s navmesh out of `source`.
///
/// # Errors
///
/// [`MapPathError`]; the caller falls back to the straight line.
pub fn load_path_map(source: &dyn AssetSource, file_id: u32) -> Result<PathMap, MapPathError> {
    let bytes = fetch(source, file_id)?;
    Ok(path_map_from_container(&bytes)?)
}

/// Map `file_id`'s navmesh and its game rect (the rect, the
/// parameters record's `x0, y0, x1, y1`) out of one fetch.
///
/// # Errors
///
/// [`MapPathError`] from the fetch or the navmesh; a container without a
/// parameters record gives the navmesh with no rect.
pub fn load_path_map_and_rect(
    source: &dyn AssetSource,
    file_id: u32,
) -> Result<(PathMap, Option<[f32; 4]>), MapPathError> {
    let bytes = fetch(source, file_id)?;
    let rect = MapChunks::parse(&bytes)
        .ok()
        .and_then(|c| map_parameters(&c))
        .map(|p| [p.rect.min_x, p.rect.min_y, p.rect.max_x, p.rect.max_y]);
    Ok((path_map_from_container(&bytes)?, rect))
}

/// One message into `world`, its path questions asked of `navmesh` when
/// there is one (`World::apply_with`), else of the straight line
/// (`World::apply`). The running views' one copy of that choice.
///
/// # Errors
///
/// As `World::apply`.
pub fn apply_on(
    world: &mut World,
    navmesh: Option<&Navmesh>,
    event: WorldEvent,
) -> Result<(), WorldError> {
    match navmesh {
        Some(nav) => world.apply_with(event, &nav.query()),
        None => world.apply(event),
    }
}

/// One frame of `world`'s drawn copies, the playback's 25-unit test asked of
/// `navmesh` when there is one (`World::advance_view_with`), else of the
/// straight line (`World::advance_view`).
///
/// # Errors
///
/// As `World::advance_view`.
pub fn advance_view_on(
    world: &mut World,
    navmesh: Option<&Navmesh>,
    elapsed_ms: u32,
) -> Result<Option<StallNotice>, WorldError> {
    match navmesh {
        Some(nav) => world.advance_view_with(elapsed_ms, &nav.query()),
        None => world.advance_view(elapsed_ms),
    }
}

#[cfg(test)]
mod tests;
