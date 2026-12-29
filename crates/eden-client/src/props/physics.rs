//! A map prop's physical side, for the explorer.
//!
//! For one prop instance, in world space:
//! - **Cylinders**: every bounding-cylinder record of its model's skeleton
//!   (`0x0FA1` `+0x14` count, records at `+0x58`: `{u32 kind, f32 radius,
//!   f32 top, f32 bottom}`). Placed as the client tests one: a vertical circle
//!   at the prop's `x, y`, radius `radius · scale`, from world `z − top · scale`
//!   to `z − bottom · scale` (z grows down).
//! - **Collision mesh**: the model's collision geosets (`0x0FA0`,
//!   `eden_assets::model::collision`), the triangles the walk pick and the
//!   prop floors use, through the prop's world matrix
//!   (`eden_compat::pick::geoset::prop_world`), as unique edges.
//! - **Pathing**: the `Path` chunk's trapezoids of every plane bound to this
//!   prop (`PlaneBinding::prop`), lifted onto the bound collision geoset
//!   (`layer`); and the ground plane's (plane 0) trapezoids under the prop's
//!   footprint, lifted onto the terrain (`MapPick::altitude`).
//! - **Obstacle circles**: the `Path` chunk's tag-13 obstacles (the runtime
//!   circles path finding tests) under the footprint, on the terrain.
//!
//! - **Collision walls**: component `0xB`'s `0xFA4` points (the walls the bloat turns
//!   into trapezoid edges), read from the model's stream 11, else from the download
//!   form the source serves (`ModelCollision::from_download_form`). Placed as
//!   `eden_assets`' bloat `props.rs` `transform` places them; a wall runs from a
//!   point to the next unless the point is a flood seed (bit 0) or a break (bit 1), a
//!   portal when bit 2 or a portal number is set (bloat `path.rs`).
//!
//! [`MapPhysics::load`] reads one map on the caller's thread (a worker: it
//! fetches every prop model); [`MapPhysics::prop_physics`] is cheap.
//!
//! Eden-original (OURS) presentation of the client's data.

use std::collections::BTreeMap;

use eden_assets::map::path::{Obstacle, PathChunk, Trapezoid};
use eden_assets::model::collision::CollisionGeoset;
use eden_compat::Mat3x4;
use eden_compat::pick::geoset::{prop_world, transform_point};
use eden_pathing::MapPoint;
use eden_store::AssetSource;

use crate::pick::MapPick;

#[cfg(test)]
mod tests;

/// Bytes of one cylinder record (`eden_assets::model::skeleton::LOD_BAND_LEN`).
const CYLINDER_RECORD_LEN: usize = eden_assets::model::skeleton::LOD_BAND_LEN;
/// The longest straight piece of a lifted trapezoid edge, world units: one
/// terrain cell, so an edge follows the ground it crosses.
pub const EDGE_STEP: f32 = eden_compat::intersect::CELL_SIZE;
/// The most pieces one edge is cut into (a malformed huge trapezoid).
const MAX_EDGE_PIECES: usize = 64;
/// The altitude's point radius for the lifted ground.
const GROUND_RADIUS: f32 = crate::pick::POINT_RADIUS;

/// One bounding-cylinder record, model space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CylinderRecord {
    /// The record kind (0, 1, 2).
    pub kind: u32,
    /// The radius, model units.
    pub radius: f32,
    /// The top, model units (the larger).
    pub top: f32,
    /// The bottom, model units.
    pub bottom: f32,
}

/// Every cylinder record of a runtime-form skeleton chunk (`0x0FA1`): the
/// `u32` count at `+0x14`, records at `+0x58`.
///
/// Malformed input: a chunk shorter than the count word, or a count whose
/// records overrun the chunk, yields none (the client takes none); the
/// allocation is at most one record per 16 chunk bytes. The version is not
/// checked (the client takes the records before it validates the skeleton).
#[must_use]
pub fn cylinder_records(chunk: &[u8]) -> Vec<CylinderRecord> {
    let at = eden_assets::model::collision::CYLINDER_COUNT_OFFSET;
    let count = chunk
        .get(at..at.saturating_add(4))
        .and_then(|bytes| <[u8; 4]>::try_from(bytes).ok())
        .map(u32::from_le_bytes)
        .and_then(|n| usize::try_from(n).ok());
    let start = eden_assets::model::SKELETON_HEADER_LEN;
    let Some(body) = count
        .and_then(|n| n.checked_mul(CYLINDER_RECORD_LEN))
        .and_then(|len| chunk.get(start..start.checked_add(len)?))
    else {
        return Vec::new();
    };
    body.as_chunks::<CYLINDER_RECORD_LEN>()
        .0
        .iter()
        .map(|record| {
            let word = |k: usize| -> [u8; 4] {
                let at = k.saturating_mul(4);
                record
                    .get(at..at.saturating_add(4))
                    .and_then(|w| w.try_into().ok())
                    .unwrap_or_default()
            };
            CylinderRecord {
                kind: u32::from_le_bytes(word(0)),
                radius: f32::from_le_bytes(word(1)),
                top: f32::from_le_bytes(word(2)),
                bottom: f32::from_le_bytes(word(3)),
            }
        })
        .collect()
}

/// One prop model's physical data.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ModelPhysics {
    /// Every skeleton cylinder record ([`cylinder_records`]).
    pub cylinders: Vec<CylinderRecord>,
    /// The collision geosets.
    pub collision: Vec<CollisionGeoset>,
    /// Component `0xB`'s collision points, model space, in file order.
    pub walls: Vec<eden_assets::map::bloat::CollisionPoint>,
}

/// The stream a model's collision component `0xB` lives in.
pub const COLLISION_STREAM: u16 = 0xB;
/// `0xFA4` point flag: a flood seed, not a wall.
const POINT_FLOOD: u8 = 0x01;
/// `0xFA4` point flag: no wall to the next point.
const POINT_BREAK: u8 = 0x02;
/// `0xFA4` point flag: the wall to the next point is a portal.
const POINT_PORTAL: u8 = 0x04;

/// One collision wall segment, world space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CollisionWall {
    /// Its first point.
    pub from: [f32; 3],
    /// Its second point.
    pub to: [f32; 3],
    /// A portal (passable), not a blocking wall.
    pub portal: bool,
}

/// One cylinder, world space: vertical, at the prop's `x, y`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PropCylinder {
    /// The record kind.
    pub kind: u32,
    /// The prop's `x, y`.
    pub centre: [f32; 2],
    /// `z − top · scale` (the higher end: z grows down).
    pub z_top: f32,
    /// `z − bottom · scale`.
    pub z_bottom: f32,
    /// `radius · scale`.
    pub radius: f32,
}

/// A trapezoid's outline lifted onto its floor: a closed polyline, world space.
#[derive(Clone, Debug, PartialEq)]
pub struct PathOutline {
    /// The path plane (0: the ground).
    pub plane: u32,
    /// The points in order; the last joins the first.
    pub points: Vec<[f32; 3]>,
}

/// An obstacle circle on the terrain.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ObstacleCircle {
    /// Its centre on the terrain.
    pub centre: [f32; 3],
    /// Its radius.
    pub radius: f32,
}

/// A prop instance's physical side, world space ([`MapPhysics::prop_physics`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PropPhysics {
    /// Its index in the map's `Props` array.
    pub prop_index: usize,
    /// Its model's file id.
    pub model: u32,
    /// Its position.
    pub position: [f32; 3],
    /// Its model's cylinders, placed.
    pub cylinders: Vec<PropCylinder>,
    /// The collision geosets' unique edges.
    pub collision_edges: Vec<[[f32; 3]; 2]>,
    /// Collision triangles, for the window's count.
    pub collision_triangles: usize,
    /// Component `0xB`'s walls ([`CollisionWall`]).
    pub collision_walls: Vec<CollisionWall>,
    /// The trapezoids of the planes bound to this prop.
    pub prop_planes: Vec<PathOutline>,
    /// Plane 0's trapezoids under its footprint.
    pub ground: Vec<PathOutline>,
    /// The obstacle circles under its footprint.
    pub obstacles: Vec<ObstacleCircle>,
    /// What could not be read for it.
    pub missing: Option<&'static str>,
}

/// One placed prop, as the map's `Props` chunk places it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Placed {
    model: u32,
    position: [f32; 3],
    world: Mat3x4,
    scale: f32,
    /// Basis `B`'s `x, y`: the wall points' direction.
    basis_xy: [f32; 2],
}

/// One map's physical data: the props, their models', the path planes and the
/// ground ([`MapPhysics::load`]).
#[derive(Debug)]
pub struct MapPhysics {
    map: u32,
    props: Vec<Option<Placed>>,
    models: BTreeMap<u32, Result<ModelPhysics, &'static str>>,
    path: Option<PathChunk>,
    /// Plane `p`'s binding, `(prop, layer)`.
    bindings: BTreeMap<u32, (usize, u32)>,
    /// The terrain and map rect, for the ground's heights (no props).
    ground: Option<MapPick>,
    /// The tag-to-prop table (`eden_pathing::blocked::tag_table`).
    tags: BTreeMap<u16, u16>,
}

impl MapPhysics {
    /// Reads map `map`: the props and their path table, every prop model's
    /// cylinders and collision geosets, the `Path` chunk and the terrain.
    ///
    /// # Errors
    ///
    /// The map's props will not read (the map load's reasons) and it has no
    /// `Path` chunk; with one, it reads with no props. A model, the
    /// path or the terrain that will not read is kept as a gap, and
    /// [`PropPhysics::missing`] says which.
    pub fn load(source: &dyn AssetSource, map: u32) -> Result<Self, &'static str> {
        let props = crate::map_content::geometry::props_table_and_tags(source, map);
        let path = crate::geometry::fetch(source, map).ok().and_then(|bytes| {
            let container = eden_assets::map::MapChunks::parse(&bytes).ok()?;
            eden_pathing::navmesh::path_chunk(&container).ok()
        });
        // 3 retail maps carry no props path table but do carry a `Path`
        // chunk: they read with no props.
        let (props, table, tags) = match props {
            Ok((props, table, tags)) => (props.props, table, tags),
            Err(why) if path.is_none() => return Err(why),
            Err(_) => (Vec::new(), Vec::new(), Vec::new()),
        };
        let mut models: BTreeMap<u32, Result<ModelPhysics, &'static str>> = BTreeMap::new();
        let placed: Vec<Option<Placed>> = props
            .iter()
            .map(|prop| {
                let model = table
                    .get(usize::from(prop.filename_index))
                    .copied()
                    .flatten()?;
                models
                    .entry(model)
                    .or_insert_with(|| crate::geometry::load_model_physics(source, model));
                let [up, forward] = prop.basis;
                Some(Placed {
                    model,
                    position: prop.position,
                    world: prop_world(prop.position, forward, up, prop.scale),
                    scale: prop.scale,
                    basis_xy: [forward[0], forward[1]],
                })
            })
            .collect();
        let bindings = path
            .iter()
            .flat_map(|p| p.planes.iter().enumerate())
            .filter_map(|(plane, data)| {
                let binding = data.binding?;
                Some((
                    u32::try_from(plane).ok()?,
                    (usize::from(binding.prop), binding.layer),
                ))
            })
            .collect();
        let ground = MapPick::load(source, map, None).ok();
        Ok(Self {
            map,
            props: placed,
            models,
            path,
            bindings,
            ground,
            tags: eden_pathing::blocked::tag_table(tags),
        })
    }

    /// The terrain read (the ground has heights).
    #[must_use]
    pub const fn has_terrain(&self) -> bool {
        self.ground.is_some()
    }

    /// The tag-to-prop table: tag to prop index.
    #[must_use]
    pub const fn tags(&self) -> &BTreeMap<u16, u16> {
        &self.tags
    }

    /// The map's file id.
    #[must_use]
    pub const fn map(&self) -> u32 {
        self.map
    }

    /// How many props the map places.
    #[must_use]
    pub fn len(&self) -> usize {
        self.props.len()
    }

    /// No props.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.props.is_empty()
    }

    /// Prop `prop_index`'s position, for a caller's distance cull.
    #[must_use]
    pub fn position(&self, prop_index: usize) -> Option<[f32; 3]> {
        Some(self.props.get(prop_index).copied().flatten()?.position)
    }

    /// Prop `prop_index`'s physical side; `ground` adds plane 0's trapezoids
    /// and the obstacle circles under its footprint (a selection wants them;
    /// a viewer-wide pass draws the ground once instead). `None` for an
    /// index past the array or an instance naming no model.
    #[must_use]
    pub fn prop_physics(&self, prop_index: usize, ground: bool) -> Option<PropPhysics> {
        let placed = self.props.get(prop_index).copied().flatten()?;
        let mut out = PropPhysics {
            prop_index,
            model: placed.model,
            position: placed.position,
            ..PropPhysics::default()
        };
        let model = match self.models.get(&placed.model) {
            Some(Ok(model)) => Some(model),
            Some(Err(why)) => {
                out.missing = Some(why);
                None
            }
            None => None,
        };
        if let Some(model) = model {
            out.cylinders = model
                .cylinders
                .iter()
                .map(|c| world_cylinder(c, placed.position, placed.scale))
                .collect();
            let (edges, triangles) = collision_edges(&model.collision, &placed.world);
            out.collision_edges = edges;
            out.collision_triangles = triangles;
            out.collision_walls = walls(&model.walls, &placed);
        }
        if self.path.is_none() {
            out.missing = out.missing.or(Some("no Path chunk"));
        }
        out.prop_planes = self.prop_planes(prop_index);
        if ground {
            let footprint = footprint(&out);
            out.ground = self.ground_under(footprint);
            out.obstacles = self.obstacles_under(footprint);
        }
        Some(out)
    }

    /// Plane 0's trapezoids within `radius` of `centre` (x, y), lifted onto
    /// the terrain: the viewer-wide pathing pass.
    #[must_use]
    pub fn ground_near(&self, centre: [f32; 2], radius: f32) -> Vec<PathOutline> {
        self.ground_under(Some([
            centre[0] - radius,
            centre[1] - radius,
            centre[0] + radius,
            centre[1] + radius,
        ]))
    }

    /// The map's `Path` chunk, when it read.
    #[must_use]
    pub const fn path(&self) -> Option<&PathChunk> {
        self.path.as_ref()
    }

    /// Bound plane `plane`'s floor: its prop's collision geoset `layer`
    /// through the prop's world matrix (empty when the model or the geoset
    /// did not read), and the prop's height. `None` for an unbound plane or
    /// a prop naming no model.
    #[must_use]
    pub fn plane_floor(&self, plane: u32) -> Option<(Vec<[[f32; 3]; 3]>, f32)> {
        let &(prop, layer) = self.bindings.get(&plane)?;
        let placed = self.props.get(prop).copied().flatten()?;
        let floor = match self.models.get(&placed.model) {
            Some(Ok(model)) => usize::try_from(layer)
                .ok()
                .and_then(|layer| model.collision.get(layer))
                .map_or_default(|g| world_triangles(g, &placed.world)),
            _ => Vec::new(),
        };
        Some((floor, placed.world[2][3]))
    }

    /// The planes bound to `prop_index`, each lifted onto its collision
    /// geoset (`layer`), or flat at the prop's height without one.
    fn prop_planes(&self, prop_index: usize) -> Vec<PathOutline> {
        let Some(path) = self.path.as_ref() else {
            return Vec::new();
        };
        self.bindings
            .iter()
            .filter(|(_, (prop, _))| *prop == prop_index)
            .filter_map(|(&plane, _)| {
                let data = path.planes.get(usize::try_from(plane).ok()?)?;
                let (floor, prop_z) = self.plane_floor(plane)?;
                let lift = |x: f32, y: f32| height_on(&floor, x, y).unwrap_or(prop_z);
                Some(
                    data.trapezoids
                        .iter()
                        .map(|t| outline(plane, t, &lift))
                        .collect::<Vec<_>>(),
                )
            })
            .flatten()
            .collect()
    }

    /// Plane 0's trapezoids overlapping `area` (`[x0, y0, x1, y1]`), on the
    /// terrain.
    fn ground_under(&self, area: Option<[f32; 4]>) -> Vec<PathOutline> {
        let (Some(area), Some(path)) = (area, self.path.as_ref()) else {
            return Vec::new();
        };
        let Some(plane) = path.planes.first() else {
            return Vec::new();
        };
        let lift = |x: f32, y: f32| self.terrain_height(x, y);
        plane
            .trapezoids
            .iter()
            .filter(|t| overlaps(trapezoid_box(t), area))
            .map(|t| outline(0, t, &lift))
            .collect()
    }

    /// The obstacle circles overlapping `area`, on the terrain.
    fn obstacles_under(&self, area: Option<[f32; 4]>) -> Vec<ObstacleCircle> {
        let (Some(area), Some(path)) = (area, self.path.as_ref()) else {
            return Vec::new();
        };
        path.obstacles
            .obstacles
            .iter()
            .filter(|o| overlaps(circle_box(o), area))
            .map(|o| ObstacleCircle {
                centre: [o.x, o.y, self.terrain_height(o.x, o.y)],
                radius: o.radius,
            })
            .collect()
    }

    /// The terrain under `(x, y)`, `0` without one (the client's miss).
    #[must_use]
    pub fn terrain_height(&self, x: f32, y: f32) -> f32 {
        self.ground.as_ref().map_or(0.0, |pick| {
            pick.altitude(MapPoint { x, y, plane: 0 }, GROUND_RADIUS)
        })
    }
}

/// `points` placed, with `(dx, dy)` basis `B`'s `x, y`: `x = (dy·qx +
/// dx·qy)·s + px`, `y = (dy·qy − dx·qx)·s + py`, `z = qz·s + pz`; a wall from each point
/// to the next unless the point is a flood seed or a break.
fn walls(points: &[eden_assets::map::bloat::CollisionPoint], at: &Placed) -> Vec<CollisionWall> {
    let [dx, dy] = at.basis_xy;
    let s = at.scale;
    let [px, py, pz] = at.position;
    let place = |q: [f32; 3]| {
        [
            (dy * q[0] + dx * q[1]) * s + px,
            (dy * q[1] - dx * q[0]) * s + py,
            q[2] * s + pz,
        ]
    };
    points
        .iter()
        .zip(points.iter().skip(1))
        .filter(|(p, _)| p.flags & (POINT_FLOOD | POINT_BREAK) == 0)
        .map(|(p, q)| CollisionWall {
            from: place(p.position),
            to: place(q.position),
            portal: p.flags & POINT_PORTAL != 0 || p.portal != 0,
        })
        .collect()
}

/// A model-space cylinder record placed at `position` and `scale`.
fn world_cylinder(c: &CylinderRecord, position: [f32; 3], scale: f32) -> PropCylinder {
    PropCylinder {
        kind: c.kind,
        centre: [position[0], position[1]],
        z_top: position[2] - c.top * scale,
        z_bottom: position[2] - c.bottom * scale,
        radius: c.radius * scale,
    }
}

/// A geoset's triangles through `world`; a triangle naming a vertex past the
/// array is dropped.
fn world_triangles(g: &CollisionGeoset, world: &Mat3x4) -> Vec<[[f32; 3]; 3]> {
    let at = |i: u16| {
        g.vertices
            .get(usize::from(i))
            .map(|&v| transform_point(world, v))
    };
    g.indices
        .as_chunks::<3>()
        .0
        .iter()
        .filter_map(|t| Some([at(t[0])?, at(t[1])?, at(t[2])?]))
        .collect()
}

/// The geosets' unique edges (by index pair) through `world`, and the
/// triangle count.
pub(crate) fn collision_edges(
    geosets: &[CollisionGeoset],
    world: &Mat3x4,
) -> (Vec<[[f32; 3]; 2]>, usize) {
    let mut edges = Vec::new();
    let mut triangles = 0_usize;
    for g in geosets {
        let mut seen = std::collections::BTreeSet::new();
        for t in g.indices.as_chunks::<3>().0 {
            triangles = triangles.saturating_add(1);
            for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                let key = (a.min(b), a.max(b));
                if !seen.insert(key) {
                    continue;
                }
                let (Some(&va), Some(&vb)) = (
                    g.vertices.get(usize::from(a)),
                    g.vertices.get(usize::from(b)),
                ) else {
                    continue;
                };
                edges.push([transform_point(world, va), transform_point(world, vb)]);
            }
        }
    }
    (edges, triangles)
}

/// The height of the triangle under `(x, y)`: the one the point lies most
/// inside (2-D barycentric), its weights clamped. `None` with no triangles
/// or only degenerate ones.
#[allow(clippy::many_single_char_names, reason = "barycentric terms")]
pub(crate) fn height_on(triangles: &[[[f32; 3]; 3]], x: f32, y: f32) -> Option<f32> {
    let mut best: Option<(f32, f32)> = None;
    for [a, b, c] in triangles {
        let det = (b[1] - c[1]) * (a[0] - c[0]) + (c[0] - b[0]) * (a[1] - c[1]);
        if det.abs() <= f32::EPSILON {
            continue;
        }
        let u = ((b[1] - c[1]) * (x - c[0]) + (c[0] - b[0]) * (y - c[1])) / det;
        let v = ((c[1] - a[1]) * (x - c[0]) + (a[0] - c[0]) * (y - c[1])) / det;
        let w = 1.0 - u - v;
        let inside = u.min(v).min(w);
        if best.is_some_and(|(score, _)| score >= inside) {
            continue;
        }
        let (u, v, w) = (u.max(0.0), v.max(0.0), w.max(0.0));
        let sum = u + v + w;
        if sum <= 0.0 {
            continue;
        }
        let z = (u * a[2] + v * b[2] + w * c[2]) / sum;
        best = Some((inside, z));
    }
    best.map(|(_, z)| z)
}

/// A trapezoid's outline (top-left, top-right, bottom-right, bottom-left),
/// each edge cut into pieces of at most [`EDGE_STEP`] and lifted by `lift`.
#[allow(clippy::many_single_char_names, reason = "the edge's points")]
pub(crate) fn outline(plane: u32, t: &Trapezoid, lift: &dyn Fn(f32, f32) -> f32) -> PathOutline {
    let corners = [
        [t.x_top_left, t.y_top],
        [t.x_top_right, t.y_top],
        [t.x_bottom_right, t.y_bottom],
        [t.x_bottom_left, t.y_bottom],
    ];
    let mut points = Vec::new();
    // Each corner to the next, the last back to the first.
    for (&a, &b) in corners.iter().zip(corners.iter().cycle().skip(1)) {
        let length = (b[0] - a[0]).hypot(b[1] - a[1]);
        let pieces = if length.is_finite() {
            // Saturating: a NaN or huge length is capped.
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "a non-negative finite quotient, capped below"
            )]
            let n = (length / EDGE_STEP).ceil() as usize;
            n.clamp(1, MAX_EDGE_PIECES)
        } else {
            1
        };
        for i in 0..pieces {
            #[allow(clippy::cast_precision_loss, reason = "at most MAX_EDGE_PIECES")]
            let s = i as f32 / pieces as f32;
            let x = a[0] + (b[0] - a[0]) * s;
            let y = a[1] + (b[1] - a[1]) * s;
            points.push([x, y, lift(x, y)]);
        }
    }
    PathOutline { plane, points }
}

/// A trapezoid's `[x0, y0, x1, y1]`.
fn trapezoid_box(t: &Trapezoid) -> [f32; 4] {
    [
        t.x_top_left.min(t.x_bottom_left),
        t.y_bottom.min(t.y_top),
        t.x_top_right.max(t.x_bottom_right),
        t.y_top.max(t.y_bottom),
    ]
}

/// An obstacle's `[x0, y0, x1, y1]`.
fn circle_box(o: &Obstacle) -> [f32; 4] {
    [
        o.x - o.radius,
        o.y - o.radius,
        o.x + o.radius,
        o.y + o.radius,
    ]
}

/// Two `[x0, y0, x1, y1]` boxes overlap (a NaN never does).
fn overlaps(a: [f32; 4], b: [f32; 4]) -> bool {
    a[0] <= b[2] && b[0] <= a[2] && a[1] <= b[3] && b[1] <= a[3]
}

/// The prop's footprint, `[x0, y0, x1, y1]`: its collision edges' extent and
/// its widest cylinder around its position. `None` with neither.
fn footprint(p: &PropPhysics) -> Option<[f32; 4]> {
    let mut area: Option<[f32; 4]> = None;
    let mut grow = |x: f32, y: f32| {
        let a = area.get_or_insert([x, y, x, y]);
        *a = [a[0].min(x), a[1].min(y), a[2].max(x), a[3].max(y)];
    };
    for [a, b] in &p.collision_edges {
        grow(a[0], a[1]);
        grow(b[0], b[1]);
    }
    for w in &p.collision_walls {
        grow(w.from[0], w.from[1]);
        grow(w.to[0], w.to[1]);
    }
    let widest = p.cylinders.iter().map(|c| c.radius).fold(0.0_f32, f32::max);
    if widest > 0.0 {
        grow(p.position[0] - widest, p.position[1] - widest);
        grow(p.position[0] + widest, p.position[1] + widest);
    }
    area
}
