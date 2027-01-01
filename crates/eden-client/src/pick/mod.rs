//! Click-to-move, **offline**: the click's ray, what it hits, the walk-target
//! marker, and the walk target the click records.
//!
//! ```text
//! PickCamera::ray(ndc) frustum_point ×2, normalise
//!   WalkClick::click
//!     1. an agent? the agent find, ray clipped by the terrain at 5000
//!     2. The ground MapPick::intersection, the map query intersection: props, then terrain
//!        marker WalkTargetMarker BEFORE the dedup and the map-rect gate
//!                    map_altitude(hit, 1) clamp, terrain, the bridge on a prop plane
//!        dedup last walk == dest (x, y, plane), float == -> Order::Send: the caller
//!        calls World::order_move (the player move order: rect gate, prediction, CtoS
//!        62 to send)
//! ```
//!
//! Every client-exact routine is `eden_compat::pick`'s (one copy);
//! this module holds the state and the data.
//!
//! # What is Eden's and not the client's
//!
//! - **The camera matrices.** The client's frustum and view stacks are its
//!   own camera's; Eden builds them from the viewer's camera
//!   ([`PickCamera`]). Everything after them is the client's arithmetic.
//! - **The walkable set is every prop with collision geosets**, not the
//!   client's per-frame visible set (the cull is not
//!   transcribed). It differs only for a prop the client has
//!   culled, and on exact ties.
//! - **The marker's altitude** is the altitude without its path-engine
//!   short-circuit, which is dead on retail (`eden_compat::pick::altitude`): the
//!   clamp, the terrain, and on a prop plane the bridge deck.
//! - **The agent model fallback** (the intersect cone, a cone of radius
//!   `0.01` over the posed render geosets) runs on a
//!   CPU pose made at the click ([`model::PosedModel`]); Eden draws it on the
//!   GPU. It decides a click only where no cylinder band is hit. The
//!   mouse-over pass (every frame) is not built.
//! - **No overlay targets**: the client's agent name tags, health bars and
//!   "V" markers are click targets too; none of them is a target here.
//! - **No player of our own**: the floor is the client's no-self `500`.

pub mod camera;
pub mod marker;
pub mod model;
pub mod surfaces;
pub mod walk;

mod load;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;

use eden_assets::model::collision::CollisionGeoset;
use eden_compat::Mat3x4;
use eden_compat::intersect::{HeightGrid, query_altitude};
use eden_compat::pick::altitude::{PropFloor, clamp_to_rect, intersect_floor, map_altitude_at};
use eden_compat::pick::geoset::{Geoset, Scratch, prop_world};
use eden_compat::pick::map::{GROUND_PLANE, Ground, WalkableProp, map_query_intersection};
use eden_compat::pick::terrain::{ChunkBounds, ray_on_terrain};
use eden_pathing::MapPoint;

pub use camera::PickCamera;
pub use marker::{
    GhostView, WALK_MARKER_MODEL, WALK_MARKER_NAME, WALK_MARKER_SEQUENCE, WalkTargetMarker,
};
pub use walk::{AgentTarget, ClickOutcome, Order, WalkClick};

/// The altitude's radius for a point subject: the marker's `1.0`.
pub const POINT_RADIUS: f32 = 1.0;

/// One map's static pick world: the heightfield, the walkable props and the
/// prop-plane table.
#[derive(Debug, Clone, Default)]
pub struct MapPick {
    terrain: Option<Terrain>,
    /// The rect: the Map Parameters rect, `{x0, y0, x1, y1}`.
    map_rect: [f32; 4],
    props: Vec<Prop>,
    /// Collision geosets per distinct model.
    models: Vec<Vec<CollisionGeoset>>,
    /// The path map lookup: `(prop index, geoset index) → plane`.
    planes: BTreeMap<(u32, u32), u32>,
    /// `plane → (prop index, geoset index)`.
    props_by_plane: BTreeMap<u32, (u32, u32)>,
    /// The map's `Sight` chunk: the camera's occlusion pull-in
    /// (`walk::camera::sight`).
    sight: Option<eden_assets::map::SightChunk>,
}

/// The heightfield as the terrain query intersection reads it.
#[derive(Debug, Clone)]
struct Terrain {
    heights: Vec<f32>,
    columns: u32,
    rows: u32,
    /// The terrain rect, not the map rect.
    rect: [f32; 4],
    /// Each cell's land type (`TileFlags::land_type`), row by row,
    /// `columns - 1` a row; empty when the map has none.
    land: Vec<u8>,
    /// The sea clamp and the sea plane.
    has_water: bool,
    /// `None` for a grid that is not whole chunks, which no retail map is.
    bounds: Option<ChunkBounds>,
}

impl Terrain {
    fn grid(&self) -> Option<HeightGrid<'_>> {
        HeightGrid::new(
            &self.heights,
            self.columns,
            self.rows,
            self.rect,
            self.has_water,
        )
    }
}

/// One walkable prop.
#[derive(Debug, Clone, Copy)]
struct Prop {
    index: u32,
    world: Mat3x4,
    model: usize,
}

/// What a [`MapPick`] holds, for a log line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PickStats {
    /// Props with collision geosets.
    pub props: usize,
    /// Distinct models among them.
    pub models: usize,
    /// Prop planes the path map lookup can answer.
    pub planes: usize,
    /// Whether the terrain can be queried.
    pub terrain: bool,
}

impl MapPick {
    /// An empty world inside `map_rect`: nothing to hit yet.
    #[must_use]
    pub fn new(map_rect: [f32; 4]) -> Self {
        Self {
            map_rect,
            ..Self::default()
        }
    }

    /// Adds the heightfield: `columns × rows` bordered heights, row-major,
    /// row 0 at `rect`'s `y1`. The chunk bounds are computed here.
    #[must_use]
    pub fn with_terrain(
        mut self,
        heights: Vec<f32>,
        columns: u32,
        rows: u32,
        rect: [f32; 4],
        has_water: bool,
    ) -> Self {
        let mut terrain = Terrain {
            heights,
            columns,
            rows,
            rect,
            land: Vec::new(),
            has_water,
            bounds: None,
        };
        terrain.bounds = terrain.grid().as_ref().and_then(ChunkBounds::compute);
        self.terrain = Some(terrain);
        self
    }

    /// The terrain's land types, one a cell, row by row from the top.
    #[must_use]
    pub fn with_land(mut self, land: Vec<u8>) -> Self {
        if let Some(terrain) = self.terrain.as_mut() {
            terrain.land = land;
        }
        self
    }

    /// Adds a model's collision geosets; the index [`Self::add_prop`] takes.
    /// A model with none is kept (it can never be hit).
    pub fn add_model(&mut self, geosets: Vec<CollisionGeoset>) -> usize {
        self.models.push(geosets);
        self.models.len().saturating_sub(1)
    }

    /// Places `model` as Props record `index`: position, forward, up, uniform
    /// scale.
    pub fn add_prop(
        &mut self,
        index: u32,
        model: usize,
        position: [f32; 3],
        forward: [f32; 3],
        up: [f32; 3],
        scale: f32,
    ) {
        if self.models.get(model).is_none_or(Vec::is_empty) {
            return;
        }
        self.props.push(Prop {
            index,
            world: prop_world(position, forward, up, scale),
            model,
        });
    }

    /// Binds `(prop, geoset index)` to path plane `plane` (the path map lookup's
    /// table, from the Path chunk's plane bindings) and back (a plane's prop,
    /// the same table read by plane).
    pub fn bind_plane(&mut self, prop: u32, layer: u32, plane: u32) {
        self.planes.insert((prop, layer), plane);
        self.props_by_plane.insert(plane, (prop, layer));
    }

    /// The rect.
    #[must_use]
    pub const fn map_rect(&self) -> [f32; 4] {
        self.map_rect
    }

    /// The ground the follow camera keeps its eye clear of (the terrain clearance,
    /// [`crate::walk::camera::terrain`]): the heightfield and the map rect,
    /// and the `Sight` chunk its eye is pulled in front of
    /// ([`crate::walk::camera::sight`]), every instance state `0` (the map's
    /// load). `None` without a heightfield.
    #[must_use]
    pub fn camera_ground(&self) -> Option<crate::walk::camera::CameraGround<'_>> {
        self.camera_ground_with(&[])
    }

    /// [`MapPick::camera_ground`], the `Sight` instances in `state`
    /// ([`crate::walk::camera::sight::state::SightState::states`]).
    #[must_use]
    pub fn camera_ground_with<'a>(
        &'a self,
        state: &'a [u32],
    ) -> Option<crate::walk::camera::CameraGround<'a>> {
        let grid = self.terrain.as_ref()?.grid()?;
        Some(crate::walk::camera::CameraGround {
            grid,
            map_rect: self.map_rect,
            sight: self
                .sight
                .as_ref()
                .map(|chunk| crate::walk::camera::sight::CameraSight { chunk, state }),
        })
    }

    /// Adds the map's `Sight` chunk (the camera's pull-in).
    pub fn set_sight(&mut self, sight: eden_assets::map::SightChunk) {
        self.sight = Some(sight);
    }

    /// The map's `Sight` chunk, the source of its instance states
    /// (`crate::walk::camera::sight::state::SightState::new`).
    #[must_use]
    pub const fn sight(&self) -> Option<&eden_assets::map::SightChunk> {
        self.sight.as_ref()
    }

    /// What is loaded.
    #[must_use]
    pub fn stats(&self) -> PickStats {
        let models: std::collections::BTreeSet<usize> =
            self.props.iter().map(|p| p.model).collect();
        PickStats {
            props: self.props.len(),
            models: models.len(),
            planes: self.planes.len(),
            terrain: self.terrain.as_ref().is_some_and(|t| t.bounds.is_some()),
        }
    }

    /// Where the ray `(o, d)` hits: the hit and its plane, or `None`.
    #[must_use]
    pub fn intersection(&self, o: [f32; 3], d: [f32; 3]) -> Option<([f32; 3], u32)> {
        let views: Vec<Vec<Geoset<'_>>> = self
            .models
            .iter()
            .map(|geosets| {
                geosets
                    .iter()
                    .map(|g| Geoset {
                        vertices: &g.vertices,
                        indices: &g.indices,
                    })
                    .collect()
            })
            .collect();
        let props: Vec<WalkableProp<'_>> = self
            .props
            .iter()
            .filter_map(|p| {
                Some(WalkableProp {
                    index: p.index,
                    world: p.world,
                    geosets: views.get(p.model)?,
                })
            })
            .collect();
        let grid = self.terrain.as_ref().and_then(Terrain::grid);
        let bounds = self.terrain.as_ref().and_then(|t| t.bounds.as_ref());
        let ground = grid
            .as_ref()
            .zip(bounds)
            .map(|(grid, bounds)| Ground { grid, bounds });
        let plane_of =
            |prop: u32, layer: u32| self.planes.get(&(prop, layer)).copied().unwrap_or(0);
        map_query_intersection(&props, ground, plane_of, o, d, &mut Scratch::default())
    }

    /// Every prop plane's collision-path triangles in world space, by plane:
    /// `plane`'s prop and its model's collision geoset `layer`
    /// (that one geoset, under the prop's world transform). What a selection ring
    /// on a prop plane is drawn on.
    #[must_use]
    pub fn plane_triangles(&self) -> Vec<(u32, Vec<[f32; 3]>)> {
        self.props_by_plane
            .iter()
            .filter_map(|(&plane, &(index, layer))| {
                let prop = self.props.iter().find(|p| p.index == index)?;
                let geoset = self
                    .models
                    .get(prop.model)?
                    .get(usize::try_from(layer).ok()?)?;
                let corners = geoset
                    .indices
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .filter_map(|tri| {
                        let at = |i: u16| geoset.vertices.get(usize::from(i)).copied();
                        Some([at(tri[0])?, at(tri[1])?, at(tri[2])?])
                    })
                    .flatten()
                    .map(|v| eden_compat::pick::geoset::transform_point(&prop.world, v))
                    .collect();
                Some((plane, corners))
            })
            .collect()
    }

    /// The ray `(o, d, &t)` against the terrain alone: `*t` shortened on a hit.
    pub fn ground_clip(&self, o: [f32; 3], d: [f32; 3], t: &mut f32) -> bool {
        let Some(terrain) = self.terrain.as_ref() else {
            return false;
        };
        let (Some(grid), Some(bounds)) = (terrain.grid(), terrain.bounds.as_ref()) else {
            return false;
        };
        ray_on_terrain(&grid, bounds, o, d, t)
    }

    /// The altitude `(point, radius)` ([`map_altitude_at`]): the
    /// map-rect clamp, the terrain (`0` on a miss), and on a prop plane the
    /// bridge under the point when it is higher.
    #[must_use]
    pub fn altitude(&self, point: MapPoint, radius: f32) -> f32 {
        let grid = self.terrain.as_ref().and_then(Terrain::grid);
        let bound = self.floor(point.plane);
        if point.plane != GROUND_PLANE && bound.is_none() {
            tracing::debug!(plane = point.plane, "altitude: no prop on this plane");
        }
        map_altitude_at(
            self.map_rect,
            grid.as_ref(),
            (point.x, point.y, point.plane),
            radius,
            |_| {
                bound.as_ref().map(|(world, geosets, layer)| {
                    let prop = PropFloor {
                        world: *world,
                        geosets,
                    };
                    (prop, *layer)
                })
            },
            &mut Scratch::default(),
        )
    }

    /// [`Self::altitude`], or `None` where that answer is the client's miss
    /// `0`: the terrain leg misses and no bridge deck on `point`'s plane is
    /// hit. What the quest path's drape holds its last height over
    /// (`crate::quest_path::drape`).
    #[must_use]
    pub fn altitude_known(&self, point: MapPoint, radius: f32) -> Option<f32> {
        let [x, y] = clamp_to_rect(self.map_rect, point.x, point.y);
        let grid = self.terrain.as_ref().and_then(Terrain::grid);
        let terrain = grid
            .as_ref()
            .and_then(|grid| query_altitude(grid, [x, y], radius, false))
            .is_some();
        // A missed terrain leg reads 0, and the deck's ray starts above that.
        let deck = || {
            point.plane != GROUND_PLANE
                && self
                    .floor(point.plane)
                    .is_some_and(|(world, geosets, layer)| {
                        let prop = PropFloor {
                            world,
                            geosets: &geosets,
                        };
                        let at = [x, y, 0.0];
                        intersect_floor(prop, at, layer, radius, &mut Scratch::default()).is_some()
                    })
        };
        (terrain || deck()).then(|| self.altitude(point, radius))
    }

    /// For `plane`: the prop's world matrix, its model's geosets and
    /// the bound layer.
    fn floor(&self, plane: u32) -> Option<(Mat3x4, Vec<Geoset<'_>>, u32)> {
        let &(index, layer) = self.props_by_plane.get(&plane)?;
        let prop = self.props.iter().find(|p| p.index == index)?;
        let geosets: Vec<Geoset<'_>> = self
            .models
            .get(prop.model)?
            .iter()
            .map(|g| Geoset {
                vertices: &g.vertices,
                indices: &g.indices,
            })
            .collect();
        Some((prop.world, geosets, layer))
    }
}
