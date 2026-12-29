//! The explorer's prop physics overlay.
//!
//! Lines over the 3D view, under every egui window, projected through the
//! frame's camera as the selection wireframe is (`select.rs`
//! `MapView::select_wireframe`), each kind in its own colour:
//! - **cylinders** (amber): every bounding-cylinder record of the prop's
//!   model, as the client's prop cylinder intersection stands one;
//! - **collision** (cyan): the collision geosets' edges, and component
//!   `0xB`'s walls (magenta; portals pale violet);
//! - **pathing**: the trapezoids of the planes the prop carries (green), the
//!   ground trapezoids under it (grey-green) and the obstacle circles there
//!   (red).
//!
//! The selected prop's lines draw whenever a kind is on. **All props**
//! ([`PhysicsOverlay::all_props`]) adds every prop within [`ALL_RADIUS`] of
//! the camera focus, nearest first, up to [`MAX_PROPS`] props and
//! [`MAX_SEGMENTS`] segments a frame, and the ground trapezoids within the
//! same radius once per focus move.
//!
//! The map's data ([`eden_client::props::physics::MapPhysics`]) is read on a
//! worker the first time a kind is on for a map; nothing draws until it
//! arrives.

use std::collections::HashMap;
use std::sync::mpsc;

use eden_client::props::physics::{MapPhysics, PathOutline, PropPhysics};

#[cfg(test)]
mod tests;

/// The cylinders' colour.
const CYLINDER_COLOUR: egui::Color32 = egui::Color32::from_rgb(255, 176, 32);
/// The collision edges' colour.
const COLLISION_COLOUR: egui::Color32 = egui::Color32::from_rgb(64, 224, 255);
/// Component `0xB`'s blocking walls' colour.
const WALL_COLOUR: egui::Color32 = egui::Color32::from_rgb(255, 64, 255);
/// Component `0xB`'s portal (passable) walls' colour.
const PORTAL_WALL_COLOUR: egui::Color32 = egui::Color32::from_rgb(200, 170, 255);
/// The prop planes' trapezoids' colour.
const PLANE_COLOUR: egui::Color32 = egui::Color32::from_rgb(96, 255, 96);
/// The ground trapezoids' colour.
const GROUND_COLOUR: egui::Color32 = egui::Color32::from_rgb(140, 170, 120);
/// The obstacle circles' colour.
const OBSTACLE_COLOUR: egui::Color32 = egui::Color32::from_rgb(255, 72, 72);
/// Line width, points.
const LINE_WIDTH: f32 = 1.0;
/// Segments of a drawn circle.
const CIRCLE_SEGMENTS: usize = 24;
/// The all-props pass's radius around the camera focus, world units.
pub(super) const ALL_RADIUS: f32 = 3000.0;
/// The most props the all-props pass draws a frame.
pub(super) const MAX_PROPS: usize = 300;
/// The most segments the overlay draws a frame (the selected prop first).
pub(super) const MAX_SEGMENTS: usize = 20_000;
/// How far the focus may move before the all-props ground is gathered again.
const GROUND_REFRESH: f32 = ALL_RADIUS / 4.0;
/// The nearest clip-space `w` a segment end may have (in front of the eye).
const MIN_W: f32 = 1e-4;

/// The overlay's switches: what draws, and for which props.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools, reason = "independent overlay layers")]
pub(crate) struct PhysicsOverlay {
    /// The model's bounding cylinders.
    pub(crate) cylinders: bool,
    /// The collision geosets' edges.
    pub(crate) collision: bool,
    /// The path trapezoids and obstacle circles.
    pub(crate) pathing: bool,
    /// Every prop near the camera focus, not only the selected one.
    pub(crate) all_props: bool,
}

impl PhysicsOverlay {
    /// Some kind is on.
    pub(crate) const fn any(self) -> bool {
        self.cylinders || self.collision || self.pathing
    }
}

/// One world-space segment and its colour.
pub(super) type Segment = ([f32; 3], [f32; 3], egui::Color32);

/// `p`'s segments for the kinds `overlay` has on, appended to `out` until it
/// holds `cap`.
pub(super) fn segments_of(
    p: &PropPhysics,
    overlay: PhysicsOverlay,
    out: &mut Vec<Segment>,
    cap: usize,
) {
    let mut push = |a: [f32; 3], b: [f32; 3], colour| {
        if out.len() < cap {
            out.push((a, b, colour));
        }
    };
    if overlay.cylinders {
        for c in &p.cylinders {
            let at = |k: usize, z: f32| {
                #[allow(clippy::cast_precision_loss, reason = "k < CIRCLE_SEGMENTS")]
                let angle = std::f32::consts::TAU * k as f32 / CIRCLE_SEGMENTS as f32;
                [
                    c.centre[0] + c.radius * angle.cos(),
                    c.centre[1] + c.radius * angle.sin(),
                    z,
                ]
            };
            for k in 0..CIRCLE_SEGMENTS {
                let next = k.saturating_add(1);
                push(at(k, c.z_top), at(next, c.z_top), CYLINDER_COLOUR);
                push(at(k, c.z_bottom), at(next, c.z_bottom), CYLINDER_COLOUR);
            }
            for k in (0..CIRCLE_SEGMENTS).step_by(CIRCLE_SEGMENTS >> 2) {
                push(at(k, c.z_top), at(k, c.z_bottom), CYLINDER_COLOUR);
            }
        }
    }
    if overlay.collision {
        for &[a, b] in &p.collision_edges {
            push(a, b, COLLISION_COLOUR);
        }
        for w in &p.collision_walls {
            push(
                w.from,
                w.to,
                if w.portal {
                    PORTAL_WALL_COLOUR
                } else {
                    WALL_COLOUR
                },
            );
        }
    }
    if overlay.pathing {
        for o in &p.prop_planes {
            outline_segments(o, PLANE_COLOUR, &mut push);
        }
        for o in &p.ground {
            outline_segments(o, GROUND_COLOUR, &mut push);
        }
        for o in &p.obstacles {
            let at = |k: usize| {
                #[allow(clippy::cast_precision_loss, reason = "k < CIRCLE_SEGMENTS")]
                let angle = std::f32::consts::TAU * k as f32 / CIRCLE_SEGMENTS as f32;
                [
                    o.centre[0] + o.radius * angle.cos(),
                    o.centre[1] + o.radius * angle.sin(),
                    o.centre[2],
                ]
            };
            for k in 0..CIRCLE_SEGMENTS {
                push(at(k), at(k.saturating_add(1)), OBSTACLE_COLOUR);
            }
        }
    }
}

/// A closed outline's segments.
fn outline_segments(
    o: &PathOutline,
    colour: egui::Color32,
    push: &mut impl FnMut([f32; 3], [f32; 3], egui::Color32),
) {
    // Each point to the next, the last back to the first.
    for (&a, &b) in o.points.iter().zip(o.points.iter().cycle().skip(1)) {
        push(a, b, colour);
    }
}

/// `point` through the column-major `view_proj` to window points (`size`),
/// `None` behind the eye. The selection wireframe's projection.
pub(super) fn project(
    view_proj: &[f32; 16],
    point: [f32; 3],
    size: egui::Vec2,
) -> Option<egui::Pos2> {
    let v = [point[0], point[1], point[2], 1.0];
    // Column-major: column `c`'s row `r` times `v[c]`, summed over `c`.
    let row = |r: usize| {
        view_proj
            .as_chunks::<4>()
            .0
            .iter()
            .zip(v)
            .map(|(col, x)| col.get(r).copied().unwrap_or(0.0) * x)
            .sum::<f32>()
    };
    let w = row(3);
    if w <= MIN_W {
        return None;
    }
    let (x, y) = (row(0) / w, row(1) / w);
    Some(egui::pos2(
        f32::midpoint(x, 1.0) * size.x,
        f32::midpoint(y, 1.0) * size.y,
    ))
}

/// The all-props pass's props: those within `radius` of `focus` (x, y),
/// nearest first, at most `cap`.
pub(super) fn nearest_props(
    physics: &MapPhysics,
    focus: [f32; 3],
    radius: f32,
    cap: usize,
) -> Vec<usize> {
    let mut near: Vec<(f32, usize)> = (0..physics.len())
        .filter_map(|i| {
            let p = physics.position(i)?;
            let d = (p[0] - focus[0]).hypot(p[1] - focus[1]);
            (d <= radius).then_some((d, i))
        })
        .collect();
    near.sort_by(|a, b| a.0.total_cmp(&b.0));
    near.into_iter().take(cap).map(|(_, i)| i).collect()
}

/// The all-props pass's per-prop physics (ground left out) and its ground
/// with the focus it was gathered at.
type GatherCache<'a> = (
    &'a mut HashMap<usize, Option<PropPhysics>>,
    &'a mut Option<([f32; 3], Vec<PathOutline>)>,
);

/// The frame's segments: the selected prop's, then (all props on) the props
/// nearest `focus` and the ground around it, to [`MAX_SEGMENTS`].
pub(super) fn gather(
    physics: &MapPhysics,
    overlay: PhysicsOverlay,
    selected: Option<&PropPhysics>,
    focus: [f32; 3],
    (cache, ground): GatherCache<'_>,
) -> Vec<Segment> {
    let mut segments = Vec::new();
    if let Some(p) = selected {
        segments_of(p, overlay, &mut segments, MAX_SEGMENTS);
    }
    if !overlay.all_props {
        return segments;
    }
    let skip = selected.map(|p| p.prop_index);
    for i in nearest_props(physics, focus, ALL_RADIUS, MAX_PROPS) {
        if Some(i) == skip {
            continue;
        }
        let entry = cache
            .entry(i)
            .or_insert_with(|| physics.prop_physics(i, false));
        if let Some(p) = entry.as_ref() {
            segments_of(p, overlay, &mut segments, MAX_SEGMENTS);
        }
    }
    if overlay.pathing {
        let stale = ground
            .as_ref()
            .is_none_or(|(at, _)| (at[0] - focus[0]).hypot(at[1] - focus[1]) > GROUND_REFRESH);
        if stale {
            *ground = Some((focus, physics.ground_near([focus[0], focus[1]], ALL_RADIUS)));
        }
        if let Some((_, outlines)) = ground.as_ref() {
            let mut push = |a, b, colour| {
                if segments.len() < MAX_SEGMENTS {
                    segments.push((a, b, colour));
                }
            };
            for o in outlines {
                outline_segments(o, GROUND_COLOUR, &mut push);
            }
        }
    }
    segments
}

/// The column-major view-projection of the camera `drawn_with` at `fov_y`
/// and the window's size in points, for a window of `extent` physical pixels
/// at `ppp`; `None` when the camera will not build.
pub(super) fn projection(
    (drawn_with, fov_y): (&eden_render::controls::Orbit, f32),
    extent: [u32; 2],
    ppp: f32,
) -> Option<([f32; 16], egui::Vec2)> {
    let viewport = crate::map_controls::viewport_at(extent, fov_y).ok()?;
    let [near, far] = eden_render::camera::CLIENT_NEAR_FAR;
    let camera = drawn_with.camera(&viewport, near, far).ok()?;
    let size = egui::vec2(
        crate::map_controls::pixels(extent[0]) / ppp,
        crate::map_controls::pixels(extent[1]) / ppp,
    );
    Some((camera.to_col_major_array(), size))
}

/// `segments` as egui line shapes through the camera `drawn_with` at
/// `fov_y`, for a window of `extent` physical pixels at `ppp`; a segment with
/// an end behind the eye is left out. `None` when the camera will not build.
pub(super) fn shapes_for(
    segments: &[Segment],
    (drawn_with, fov_y): (&eden_render::controls::Orbit, f32),
    extent: [u32; 2],
    ppp: f32,
) -> Option<Vec<egui::epaint::ClippedShape>> {
    let (view_proj, size) = projection((drawn_with, fov_y), extent, ppp)?;
    let clip_rect = egui::Rect::from_min_size(egui::Pos2::ZERO, size);
    Some(
        segments
            .iter()
            .filter_map(|&(a, b, colour)| {
                let line = [project(&view_proj, a, size)?, project(&view_proj, b, size)?];
                Some(egui::epaint::ClippedShape::new(
                    clip_rect,
                    egui::Shape::line_segment(line, egui::Stroke::new(LINE_WIDTH, colour)),
                ))
            })
            .collect(),
    )
}

/// The overlay's state for the window's life.
#[derive(Debug, Default)]
pub(crate) struct PhysicsHost {
    /// The switches (the Props window and the properties window set them).
    pub(crate) overlay: PhysicsOverlay,
    /// The map the data is for (or being read for).
    map: Option<u32>,
    building: Option<mpsc::Receiver<Result<MapPhysics, &'static str>>>,
    physics: Option<MapPhysics>,
    failed: Option<&'static str>,
    /// The selected prop's physics, ground included.
    selected: Option<PropPhysics>,
    /// The all-props pass's per-prop physics, ground left out.
    cache: HashMap<usize, Option<PropPhysics>>,
    /// The all-props ground and the focus it was gathered at.
    ground: Option<([f32; 3], Vec<PathOutline>)>,
    /// Last frame's segment count and CPU time (gather + project).
    pub(crate) cost: (usize, std::time::Duration),
}

impl PhysicsHost {
    /// The selected prop's physics, when read.
    pub(crate) const fn selected(&self) -> Option<&PropPhysics> {
        self.selected.as_ref()
    }

    /// A line for the window: reading, failed, or nothing.
    pub(crate) fn status(&self) -> Option<String> {
        if self.building.is_some() {
            return Some("reading the map's physics...".to_owned());
        }
        self.failed.map(|why| format!("no physics: {why}"))
    }
}

impl super::MapView {
    /// The overlay's switches, for the properties window's rows.
    pub(crate) fn physics_overlay_mut(&mut self) -> &mut PhysicsOverlay {
        &mut self.physics.overlay
    }

    /// After the frame's camera is set: the overlay's lines under every egui
    /// shape. Starts and takes the map's read.
    pub(super) fn physics_wireframe(&mut self, output: &mut egui::FullOutput) {
        let started = std::time::Instant::now();
        let overlay = self.physics.overlay;
        let map = self
            .content
            .as_ref()
            .filter(|_| self.session_world.is_none())
            .map(|c| c.file_id);
        if !overlay.any() || map.is_none() {
            self.physics.cost = (0, std::time::Duration::ZERO);
            return;
        }
        self.physics_read(map);
        let selected = self.selected_prop();
        let host = &mut self.physics;
        let Some(physics) = host.physics.as_ref() else {
            return;
        };
        if host.selected.as_ref().map(|p| p.prop_index) != selected {
            host.selected = selected.and_then(|i| physics.prop_physics(i, true));
        }
        let Some(orbit) = self.orbit else {
            return;
        };
        let segments = gather(
            physics,
            overlay,
            host.selected.as_ref(),
            orbit.focus(),
            (&mut host.cache, &mut host.ground),
        );
        let ppp = output.pixels_per_point;
        let Some(shapes) = shapes_for(
            &segments,
            (&orbit, self.fov_y),
            [self.size.width, self.size.height],
            ppp,
        ) else {
            return;
        };
        self.physics.cost = (shapes.len(), started.elapsed());
        output.shapes.splice(0..0, shapes);
    }

    /// Starts map `map`'s read when the map changed; takes it when done.
    fn physics_read(&mut self, map: Option<u32>) {
        let host = &mut self.physics;
        if host.map != map {
            *host = PhysicsHost {
                overlay: host.overlay,
                map,
                ..PhysicsHost::default()
            };
            if let Some(map) = map {
                let (send, receive) = mpsc::channel();
                let loaders = std::sync::Arc::clone(&self.loaders);
                let spawned = std::thread::Builder::new()
                    .name("prop-physics".to_owned())
                    .spawn(move || {
                        let started = std::time::Instant::now();
                        let read = loaders.loader.map_physics(map);
                        crate::report(&format_args!(
                            "map {map}: prop physics read in {:.0} ms",
                            started.elapsed().as_secs_f64() * 1e3
                        ));
                        _ = send.send(read);
                    });
                match spawned {
                    Ok(_) => host.building = Some(receive),
                    Err(_) => host.failed = Some("no thread could start"),
                }
            }
        }
        let Some(receive) = host.building.as_ref() else {
            return;
        };
        match receive.try_recv() {
            Ok(Ok(physics)) => {
                host.physics = Some(physics);
                host.building = None;
            }
            Ok(Err(why)) => {
                host.failed = Some(why);
                host.building = None;
            }
            Err(mpsc::TryRecvError::Empty) => self
                .ctx
                .request_repaint_after(std::time::Duration::from_millis(250)),
            Err(mpsc::TryRecvError::Disconnected) => {
                host.failed = Some("the read stopped");
                host.building = None;
            }
        }
    }
}
