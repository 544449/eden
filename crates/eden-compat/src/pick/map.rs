//! The walk pick's composition: the map intersection query, walkable props
//! first and the terrain against the shortened ray.
//!
//! | here | client |
//! |---|---|
//! | [`walkable_prop_hit`] | the props' walkable intersect |
//! | [`map_query_intersection`] | the map intersection query |
//!
//!
//! # The walkable list
//!
//! The client tests the props on its **per-frame visible set** (the props that
//! pass the cull, then every prop flagged `0x02` "always"), in that list's
//! order. The cull is not here; the caller passes the props it has, in
//! its own order, and the order matters only on an exact tie, which the
//! **earlier** prop keeps.

use super::Vec3;
use super::geoset::{Geoset, Scratch, first_geoset_hit};
use super::terrain::{ChunkBounds, ray_on_terrain};
use crate::Mat3x4;
use crate::intersect::HeightGrid;

/// The map intersection query's ray length: the dword `25000.0`.
pub const WALK_RAY_LENGTH: f32 = 25_000.0;

/// The plane a hit on the terrain (or on nothing the prop-to-plane lookup knows) lands
/// on: the ground navmesh.
pub const GROUND_PLANE: u32 = 0;

/// One prop as the walkable intersect sees it.
#[derive(Clone, Copy, Debug)]
pub struct WalkableProp<'a> {
    /// The Props-chunk record index.
    pub index: u32,
    /// Its world matrix ([`super::geoset::prop_world`]).
    pub world: Mat3x4,
    /// Its model's collision geosets, in file order.
    pub geosets: &'a [Geoset<'a>],
}

/// The heightfield and its chunk bounds, as the terrain intersection reads
/// them.
#[derive(Clone, Copy, Debug)]
pub struct Ground<'a> {
    /// The terrain.
    pub grid: &'a HeightGrid<'a>,
    /// Its stored per-chunk `z` pairs.
    pub bounds: &'a ChunkBounds,
}

/// The props' walkable intersect: every prop, `*t` threaded
/// through, and the **last** prop that shortens it wins. `Some((index,
/// layer))` with the 1-based geoset layer.
pub fn walkable_prop_hit(
    props: &[WalkableProp<'_>],
    o: Vec3,
    d: Vec3,
    t: &mut f32,
    scratch: &mut Scratch,
) -> Option<(u32, u32)> {
    let mut found = None;
    for prop in props {
        if let Some(layer) = first_geoset_hit(prop.geosets, &prop.world, o, d, t, scratch) {
            found = Some((prop.index, layer));
        }
    }
    found
}

/// The map intersection query: `t` starts at [`WALK_RAY_LENGTH`]; a prop hit
/// takes its plane from `plane_of(prop index, layer − 1)` (the prop-to-plane
/// lookup, which answers [`GROUND_PLANE`] on a miss); the terrain is then
/// queried with the shortened `t` and a hit there sets the plane back to
/// [`GROUND_PLANE`]. The point is `(d·t) + o` per component (`t·d.z` for `z`).
///
/// `None` when neither hit: the client then zeroes its out-parameters and
/// returns `0`, and every caller returns at once.
pub fn map_query_intersection(
    props: &[WalkableProp<'_>],
    ground: Option<Ground<'_>>,
    plane_of: impl Fn(u32, u32) -> u32,
    o: Vec3,
    d: Vec3,
    scratch: &mut Scratch,
) -> Option<(Vec3, u32)> {
    let mut t = WALK_RAY_LENGTH;
    let mut plane = GROUND_PLANE;
    let prop_hit = walkable_prop_hit(props, o, d, &mut t, scratch);
    if let Some((index, layer)) = prop_hit {
        // The layer is 1-based and the prop-to-plane lookup takes the index.
        plane = plane_of(index, layer.wrapping_sub(1));
    }
    let terrain_hit = ground.is_some_and(|g| ray_on_terrain(g.grid, g.bounds, o, d, &mut t));
    if terrain_hit {
        plane = GROUND_PLANE;
    }
    if !terrain_hit && prop_hit.is_none() {
        return None;
    }
    let out = [(d[0] * t) + o[0], (d[1] * t) + o[1], (t * d[2]) + o[2]];
    Some((out, plane))
}
