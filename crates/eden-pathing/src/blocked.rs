//! The planner's blocked planes from the server's prop states, so the
//! quest path honours gates as the game's own walking does (GWToolbox ignores
//! them on DAT maps).
//!
//! Each set bit of a prop's state closes one layer (the bit's index), and the
//! plane whose [`PlaneBinding`](eden_assets::map::path::PlaneBinding) is
//! `(prop, layer)` is blocked. A tag or plane the map does not have closes
//! nothing, and **the ground plane is never blocked**.
//!
//! Two readers share this rule: the planner's copy (`maps_hud::quest_route`) and the session's
//! movement navmesh (`crate::navmesh::Navmesh::sync_props`), so the quest line and the player's
//! own click and walk agree on which gates are shut.

use std::collections::{BTreeMap, BTreeSet};

use crate::{BlockedPlanes, PathMap};

/// The map's prop tag table from its section-4 records, `(tag, prop index)` in file order
/// (`MapLoader::prop_tags`): a tag's **first** record names its prop (Eden's rule for a repeated
/// tag), and a prop index past `u16` is
/// dropped (a plane binding's prop is a `u16`, so it could bind no plane).
#[must_use]
pub fn tag_table(tags: impl IntoIterator<Item = (u16, usize)>) -> BTreeMap<u16, u16> {
    let mut by_tag = BTreeMap::new();
    for (tag, prop) in tags {
        if let Ok(prop) = u16::try_from(prop) {
            by_tag.entry(tag).or_insert(prop);
        }
    }
    by_tag
}

/// The `(prop, layer)` pairs the props' states close: each tag's set bits on
/// its prop (each bit's index is the layer). A tag the
/// map does not have closes nothing.
#[must_use]
pub fn closed_layers(
    tags: &BTreeMap<u16, u16>,
    states: &BTreeMap<u16, u32>,
) -> BTreeSet<(u16, u32)> {
    let mut closed = BTreeSet::new();
    for (tag, &state) in states {
        let Some(&prop) = tags.get(tag) else {
            continue;
        };
        let mut bits = state;
        while bits != 0 {
            closed.insert((prop, bits.trailing_zeros()));
            bits &= bits.wrapping_sub(1);
        }
    }
    closed
}

/// The planes the props' states close. `tags` is the map's section-4 table ([`tag_table`]);
/// `states` each tag's merged `state` bits (a set bit: that layer closed). A tag the map does
/// not have, a `(prop, layer)` no plane is bound to, and plane 0 close nothing.
#[must_use]
pub fn blocked_planes(
    map: &PathMap,
    tags: &BTreeMap<u16, u16>,
    states: &BTreeMap<u16, u32>,
) -> BlockedPlanes {
    let closed = closed_layers(tags, states);
    let mut planes = BTreeSet::new();
    if closed.is_empty() {
        return BlockedPlanes(planes);
    }
    // Plane 0 is the ground: the parser never binds it, and it stays open
    // even when a map binds it.
    for (plane, p) in (1u32..).map_while(|i| map.plane(i).map(|p| (i, p))) {
        if let Some(b) = p.binding
            && closed.contains(&(b.prop, b.layer))
        {
            planes.insert(plane);
        }
    }
    BlockedPlanes(planes)
}

#[cfg(test)]
mod tests {
    use eden_assets::map::path::PlaneBinding;

    use super::*;
    use crate::testing::{map, plane, rect};

    fn bound(prop: u16, layer: u32) -> eden_assets::map::path::Plane {
        let mut p = plane(&[rect(0.0, 10.0, 0.0, 10.0)], &[]);
        p.binding = Some(PlaneBinding { prop, layer });
        p
    }

    /// A closed layer blocks the plane bound to its prop and layer; an open
    /// one, an unknown tag and an unbound layer block nothing; the ground
    /// never.
    #[test]
    fn a_closed_layer_blocks_its_bound_plane() {
        let m = map(vec![
            plane(&[rect(0.0, 10.0, 0.0, 10.0)], &[]),
            bound(7, 0),
            bound(7, 1),
            bound(9, 0),
        ]);
        let tags = BTreeMap::from([(0x10, 7), (0x20, 9)]);
        let states = BTreeMap::from([(0x10, 0b10), (0x20, 0), (0x99, 1)]);
        assert_eq!(blocked_planes(&m, &tags, &states).0, BTreeSet::from([2]));
        let states = BTreeMap::from([(0x10, 0b111), (0x20, 1)]);
        assert_eq!(
            blocked_planes(&m, &tags, &states).0,
            BTreeSet::from([1, 2, 3])
        );
        assert!(blocked_planes(&m, &tags, &BTreeMap::new()).0.is_empty());
    }

    /// Plane 0 is never blocked, even bound.
    ///
    /// Fails when the planes are walked from 0: plane 0 is blocked.
    #[test]
    fn the_ground_plane_is_never_blocked() {
        let m = map(vec![bound(7, 0), bound(7, 1)]);
        let tags = BTreeMap::from([(0x10, 7)]);
        let states = BTreeMap::from([(0x10, 0b11)]);
        assert_eq!(blocked_planes(&m, &tags, &states).0, BTreeSet::from([1]));
    }

    /// A tag's first record names its prop; a prop index past `u16` binds nothing.
    ///
    /// Fails when the last record wins: tag `0x10` names prop 9.
    #[test]
    fn a_tags_first_record_names_its_prop() {
        let table = tag_table([(0x10, 7), (0x10, 9), (0x20, 70_000), (0x30, 3)]);
        assert_eq!(table, BTreeMap::from([(0x10, 7), (0x30, 3)]));
    }
}
