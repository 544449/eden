//! The quest path on the ground (`eden_client::quest_path::drape`, "World ribbon"; GWToolbox's
//! line). The quest route's current-map lines are draped on the map's pick, each sample on the
//! walkable surface nearest the last height among the navmesh planes holding it
//! (`drape::drape_height_at`, GWToolbox's `DrapeHeightAt`), and each frame drawn as GWToolbox's
//! dashed, fading line facing the camera (`drape::line_triangles`), handed to the agent view as one
//! more particle batch beside the weapon streaks (`agent_view::overlays::batch`): world-space
//! triangles, depth tested, no new pass. With `EdenPref::QuestPathTerrain` (or the mod) off nothing
//! is built and the agent view is handed nothing.
//!
//! The colour is the quest line's (`EdenPref::QuestLineColour`, GWToolbox's
//! `color_quest_line`, default `quest_path::ACTIVE_RGBA`), faded with distance as the shader's
//! lerp to `(0, 0, 0, 0)` past `EdenPref::QuestLineFog` of `EdenPref::QuestLineDistance`; a
//! line whose alpha is 0 (another quest's, `OTHERS_RGBA`) is not draped. Drawn over the world
//! unless `EdenPref::QuestLineOcclude` (GWToolbox's `occlude_behind_terrain`, off:
//! `D3DRS_ZENABLE FALSE`, `GameWorldRenderer.cpp` 532).
//!
//! A width in game units is a strip that wide on the ground ([`super::strip`], `SyncWorldRoutes`),
//! at least 1. As there, each hop of the route is its own strip, its heights from its own first
//! point (the player's height for the first), so a step rebuilds the first hop alone. A width in
//! pixels is the camera-facing line, that many pixels wide (GWToolbox draws it 1 unit wide on
//! the ground).
//!
//! It fades in over the first steps from the player ([`near_share`]; GWToolbox's starts at full
//! strength under the character).
//!
//! Untextured: the stage mapper's white, modulated by the vertex colour.
//!
//! Eden-original wiring; the drape's rules are `eden_client::quest_path::drape`'s
//! (GWToolbox-derived).

use std::borrow::Cow;
#[cfg(any(test, feature = "test-support"))]
use std::collections::BTreeMap;

use eden_client::maps::overlay::{OverlayPrim, Polyline, Space};
use eden_client::options::QuestPathPrefs;
use eden_client::pick::{MapPick, POINT_RADIUS};
use eden_client::quest_path::drape::{self, Drape, Lattice, LineStyle, LineView};
use eden_pathing::{MapPoint, PathMap};
use eden_render::scene::particles::ParticleVertex;

use super::strip::{Strip, drape_strip, faded_alpha, rgba_bytes};
use eden_base::world_types::TagView;

/// Nothing of the line shows this near the player (game units, on the ground).
const NEAR_CLEAR: f32 = 15.0;
/// The whole of it shows from here on.
const NEAR_WHOLE: f32 = 90.0;

/// How much of the line shows at `p` with the player at `me`: none at their feet, all of it
/// [`NEAR_WHOLE`] away.
fn near_share(p: [f32; 3], me: [f32; 3]) -> f32 {
    let distance = (p[0] - me[0]).hypot(p[1] - me[1]);
    ((distance - NEAR_CLEAR) / (NEAR_WHOLE - NEAR_CLEAR)).clamp(0.0, 1.0)
}

/// The draped lines and this frame's vertices.
#[derive(Debug, Default)]
pub struct QuestRibbon {
    drapes: Vec<Drape>,
    /// A width in game units: the route's hops, in order, and what they were built with.
    hops: Vec<(HopKey, Strip)>,
    hops_with: Option<HopsWith>,
    vertices: Vec<ParticleVertex>,
}

/// A hop's ends and their planes, and the height it starts from (float bits).
type HopKey = ([[u32; 2]; 2], [u32; 2], Option<u32>);

/// What every hop was built with: the width, the lift, the lerp steps, whether there was a
/// navmesh, and the terrain's corner.
type HopsWith = (u32, u32, u32, bool, Option<[u32; 2]>);

/// The terrain's triangle lattice under `pick` (`drape::Lattice`): its heightfield's west and
/// north edges.
pub(super) fn lattice(pick: &MapPick) -> Option<Lattice> {
    let [min_x, _, _, max_y] = pick.camera_ground()?.grid.rect();
    Some(Lattice { min_x, max_y })
}

/// How far off the walkable area a point still takes its height (game units).
const EDGE: f32 = 4.0;

/// `NavMesh::DrapeHeightAt` over Eden's navmesh and pick: the surface nearest `prev` among the
/// planes of `map` whose trapezoid holds the point (`find_trapezoid`), or, just off the walkable
/// area, at a point beside it ([`EDGE`]: a route runs along its edges); without a navmesh, the
/// point's own plane.
pub(super) fn surface(
    map: Option<&PathMap>,
    pick: &MapPick,
    p: MapPoint,
    prev: Option<f32>,
) -> Option<f32> {
    let mut alt = |q| pick.altitude_known(q, POINT_RADIUS);
    let Some(map) = map else {
        return alt(p);
    };
    let count = u32::try_from(map.chunk().planes.len()).unwrap_or(u32::MAX);
    let mut nearest = |q: MapPoint| {
        let holds =
            |&plane: &u32| eden_pathing::locate::find_trapezoid(map, q.x, q.y, plane).is_some();
        drape::drape_height_at(q, prev, (0..count).filter(holds), &mut alt)
    };
    let here = nearest(p);
    let Some(last) = prev.filter(|_| here.is_none()) else {
        return here;
    };
    // At the point beside, not here: a bridge's or stairs' floor ends at its edge too.
    [(EDGE, 0.0), (-EDGE, 0.0), (0.0, EDGE), (0.0, -EDGE)]
        .into_iter()
        .filter_map(|(dx, dy)| nearest(MapPoint::new(p.x + dx, p.y + dy, p.plane)))
        .min_by(|a, b| (a - last).abs().total_cmp(&(b - last).abs()))
}

/// GWToolbox's `TerrainDrape::SurfaceZ`, the highest surface at the point
/// (game up is −z: the least height) among the planes of `map` whose trapezoid holds it; off
/// the navmesh, or without one, the point's own plane.
pub(super) fn highest(map: Option<&PathMap>, pick: &MapPick, p: MapPoint) -> Option<f32> {
    let alt = |q| pick.altitude_known(q, POINT_RADIUS);
    let Some(map) = map else {
        return alt(p);
    };
    let count = u32::try_from(map.chunk().planes.len()).unwrap_or(u32::MAX);
    (0..count)
        .filter(|&plane| eden_pathing::locate::find_trapezoid(map, p.x, p.y, plane).is_some())
        .filter_map(|plane| alt(MapPoint::new(p.x, p.y, plane)))
        .min_by(f32::total_cmp)
        .or_else(|| alt(p))
}

impl QuestRibbon {
    /// One frame: drapes each visible current-map line of `prims` on `pick` and `map` and
    /// returns the line's vertices for `view`, faded in from the player at `me`, whose height
    /// it starts from. Off, or without a pick: nothing is built and the drapes are dropped;
    /// without a view nothing is drawn.
    pub fn frame(
        &mut self,
        prefs: QuestPathPrefs,
        prims: &[OverlayPrim],
        ground: (Option<&MapPick>, Option<&PathMap>),
        me: Option<[f32; 3]>,
        view: Option<&LineView>,
    ) -> &[ParticleVertex] {
        self.build(prefs, prims, ground, me.map(|[_, _, z]| z), view);
        if let Some(me) = me {
            for v in &mut self.vertices {
                v.colour = faded_alpha(v.colour, near_share(v.position, me));
            }
        }
        &self.vertices
    }

    /// [`Self::frame`]'s vertices at full strength near the player, `seed` their height.
    fn build(
        &mut self,
        prefs: QuestPathPrefs,
        prims: &[OverlayPrim],
        (pick, map): (Option<&MapPick>, Option<&PathMap>),
        seed: Option<f32>,
        view: Option<&LineView>,
    ) {
        let Some(pick) = pick.filter(|_| prefs.enabled && prefs.terrain) else {
            self.drapes.clear();
            self.hops.clear();
            self.vertices.clear();
            return;
        };
        let lines: Vec<&Polyline> = prims
            .iter()
            .filter_map(OverlayPrim::polyline)
            .filter(|line| line.space == Space::Game && rgba_bytes(line.rgba)[3] != 0)
            .collect();
        if prefs.width().in_gwinches {
            self.drapes.clear();
            self.vertices.clear();
            self.update_hops(prefs, &lines, (pick, map), seed);
            if let Some(view) = view {
                let style = line_style(prefs);
                for (_, strip) in &self.hops {
                    let colour = rgba_bytes(prefs.line_colour);
                    strip.push(&mut self.vertices, colour, (view, &style));
                }
            }
            return;
        }
        self.hops.clear();
        self.drapes.resize_with(lines.len(), Drape::default);
        let lattice = lattice(pick);
        let mut alt = |p, prev| surface(map, pick, p, prev);
        #[allow(clippy::cast_precision_loss, reason = "0..=200")]
        let lift = prefs.line_lift as f32;
        for (drape, line) in self.drapes.iter_mut().zip(&lines) {
            // GWToolbox's `z_lift` from the Options.
            drape.set_lift(lift);
            // Its "Interpolation granularity".
            drape.set_lerp_steps(prefs.line_lerp);
            drape.update(line, lattice, seed, &mut alt);
        }
        self.vertices.clear();
        let Some(view) = view else {
            return;
        };
        let style = line_style(prefs);
        for drape in &self.drapes {
            // The pref's colour for every drawn line (GWToolbox's
            // `GetQuestLineColor`: `color_quest_line` for the active quest).
            let colour = rgba_bytes(prefs.line_colour);
            let faded = |f: f32| {
                #[allow(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "a byte times a factor in 0..=1"
                )]
                colour.map(|c| (f32::from(c) * f).round() as u8)
            };
            self.vertices.extend(
                drape::line_triangles(drape.line(), view, &style)
                    .into_iter()
                    .map(|(position, f)| ParticleVertex {
                        position,
                        colour: faded(f),
                        uv: [0.0, 0.0],
                    }),
            );
        }
    }

    /// Each hop of `lines` as a strip on the ground, one already built kept.
    fn update_hops(
        &mut self,
        prefs: QuestPathPrefs,
        lines: &[&Polyline],
        (pick, map): (&MapPick, Option<&PathMap>),
        seed: Option<f32>,
    ) {
        let width = ground_thickness(prefs.width());
        let looks = (
            width.to_bits(),
            prefs.line_lift,
            prefs.line_lerp,
            map.is_some(),
            lattice(pick).map(|l| [l.min_x.to_bits(), l.max_y.to_bits()]),
        );
        if self.hops_with != Some(looks) {
            self.hops.clear();
            self.hops_with = Some(looks);
        }
        #[allow(clippy::cast_precision_loss, reason = "0..=200")]
        let lift = prefs.line_lift as f32;
        // The hops keep their order, so each is sought from the last one found.
        let mut old: Vec<_> = std::mem::take(&mut self.hops)
            .into_iter()
            .map(Some)
            .collect();
        let mut next = 0_usize;
        let mut kept: Vec<(HopKey, Strip)> = Vec::new();
        for line in lines {
            for (i, ends) in line.points.windows(2).enumerate() {
                let &[a, b] = ends else {
                    continue;
                };
                let plane = |i: usize| line.planes.get(i).copied().unwrap_or(0);
                let planes = [plane(i), plane(i.saturating_add(1))];
                let seed = seed.filter(|_| i == 0);
                let key = (
                    [a.map(f32::to_bits), b.map(f32::to_bits)],
                    planes,
                    seed.map(f32::to_bits),
                );
                let found = old
                    .iter_mut()
                    .enumerate()
                    .skip(next)
                    .find(|(_, hop)| hop.as_ref().is_some_and(|(k, _)| *k == key));
                let hop = found.and_then(|(at, hop)| {
                    next = at.saturating_add(1);
                    hop.take()
                });
                kept.push(hop.unwrap_or_else(|| {
                    let from = (seed, lift, prefs.line_lerp);
                    (key, drape_strip((ends, &planes), width, from, (pick, map)))
                }));
            }
        }
        self.hops = kept;
    }
}

/// What [`super::MapsHud::feed_ribbon`] hands the agent view.
pub struct GroundFeed<'a> {
    /// The quest line's batch, with the terrain shapes and the navmesh's edges.
    pub line: Cow<'a, [ParticleVertex]>,
    /// Whether it is depth tested.
    pub occludes: bool,
    /// The skill rings' and the AoE discs' triangles.
    pub rings: Cow<'a, [ParticleVertex]>,
}

impl super::MapsHud {
    /// The line's per-frame feed (`crate::map_view`'s world draw, after [`Self::frame`]):
    /// this frame's quest lines draped on `pick` (the loaded map's), seeded with the player's
    /// height, drawn for the camera on a viewport `viewport_h` pixels tall, for the agent view;
    /// with the hovered skill's rings (`super::skill_rings`) and the AoE effects' discs
    /// (`super::danger_rings`).
    pub fn feed_ribbon(
        &mut self,
        pick: Option<&MapPick>,
        view: Option<&TagView>,
        viewport_h: u32,
    ) -> GroundFeed<'_> {
        let seed = view.and_then(|v| v.viewpoint).map(|[_, _, z]| z);
        let line = view.map(|v| {
            let c = &v.camera;
            shot_view(c.eye, c.target, c.fov_y_radians, viewport_h)
        });
        let shapes = self.ground_shape_list();
        let vertices = self.ribbon.frame(
            self.prefs.quest_path,
            &self.quest_route.prims,
            (pick, self.quest_route.navmesh_map()),
            view.and_then(|v| v.viewpoint),
            line.as_ref(),
        );
        // The hovered skill's rings, with the line.
        let me = view.and_then(|v| v.viewpoint);
        let target = view.and_then(|v| {
            let t = v
                .agents
                .iter()
                .find(|a| a.selected && Some(a.id) != v.own)?;
            Some(t.position)
        });
        let rings = self.skill_rings.frame(
            self.prefs.skill_rings,
            self.ring_skill.as_ref(),
            (me, target),
            (pick, self.quest_route.navmesh_map()),
            line.as_ref(),
        );
        // The AoE effects' discs, with the line.
        let discs = self.danger_rings.frame(
            self.prefs.danger_rings,
            (&self.danger.0, self.danger.1),
            (pick, self.quest_route.navmesh_map()),
            line.as_ref(),
        );
        // The markers file's "draw on terrain"
        // shapes, in the quest line's batch (one pipeline in GWToolbox).
        let ground = self.ground_shapes.frame(
            self.prefs.quest_path,
            shapes,
            (pick, self.quest_route.navmesh_map()),
            seed,
            line.as_ref(),
        );
        // The navmesh overlay's edges, in the same batch (GWToolbox draws
        // them in the shared pipeline).
        let navmesh = self.navmesh_overlay.frame(
            (self.prefs.navmesh_overlay, self.prefs.quest_path),
            (
                pick,
                self.quest_route.navmesh_map(),
                self.quest_route.navmesh_file(),
            ),
            me,
            line.as_ref(),
        );
        let occludes = self.prefs.quest_path.line_occlude;
        let line = if ground.is_empty() && navmesh.is_empty() {
            Cow::Borrowed(vertices)
        } else {
            let all: Vec<_> = vertices
                .iter()
                .chain(ground)
                .chain(navmesh)
                .copied()
                .collect();
            Cow::Owned(all)
        };
        let rings = if discs.is_empty() {
            Cow::Borrowed(rings)
        } else {
            let all: Vec<_> = rings.iter().chain(discs).copied().collect();
            Cow::Owned(all)
        };
        GroundFeed {
            line,
            occludes,
            rings,
        }
    }
}

/// The ground line's width in its own unit, at least 1 (`SyncWorldRoutes`'
/// `renderable.thickness` for gwinches; Eden's own for pixels: GWToolbox draws
/// it 1 unit wide).
fn ground_thickness(width: eden_client::maps::line_width::LineWidth) -> f32 {
    width.value.max(1.0)
}

/// The line's style from the Options (width, dashes, distance, fog).
pub(super) fn line_style(prefs: QuestPathPrefs) -> LineStyle {
    #[allow(
        clippy::cast_precision_loss,
        reason = "a distance under 2^24, a percent"
    )]
    LineStyle {
        thickness_px: ground_thickness(prefs.width()),
        dotted: prefs.dotted,
        max_distance: prefs.line_distance as f32,
        fog_factor: prefs.line_fog_percent as f32 / 100.0,
    }
}

/// The planner's route ends on `map`: the ground cell nearest the map's centre, and the farthest
/// ground cell within 7000 units of it (the world map shot's fixture).
#[cfg(any(test, feature = "test-support"))]
pub fn route_ends(map: &PathMap) -> Option<([f32; 2], [f32; 2])> {
    /// The goal's reach from the start.
    const REACH: f32 = 7000.0;
    let r = map.rect()?;
    let centres: Vec<[f32; 2]> = map
        .plane(0)?
        .trapezoids
        .iter()
        .map(|t| {
            [
                (t.x_top_left + t.x_top_right + t.x_bottom_left + t.x_bottom_right) * 0.25,
                f32::midpoint(t.y_top, t.y_bottom),
            ]
        })
        .collect();
    let d2 = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2);
    let mid = [
        f32::midpoint(r.min_x, r.max_x),
        f32::midpoint(r.min_y, r.max_y),
    ];
    let me = *centres
        .iter()
        .min_by(|a, b| d2(**a, mid).total_cmp(&d2(**b, mid)))?;
    let goal = *centres
        .iter()
        .filter(|&&c| d2(c, me) < REACH * REACH)
        .max_by(|a, b| d2(**a, me).total_cmp(&d2(**b, me)))?;
    Some((me, goal))
}

/// Quest 101's route from `from` to `goal` on `map` (file `file_id`) through the real
/// `MilePlanner` thread and `super::quest_route`: frames every 40 ms until it lands, at most
/// 10 s. The primitives (empty when none landed) and the milliseconds it took (the world
/// map shot's fixture).
#[cfg(any(test, feature = "test-support"))]
pub fn plan(file_id: u32, map: PathMap, from: [f32; 2], goal: [f32; 2]) -> (Vec<OverlayPrim>, u64) {
    /// The frames' step.
    const FRAME_MS: u64 = 40;
    /// The most frames waited.
    const FRAMES: u64 = 250;
    /// The shot's quest and mission (any ids; the planner keys on them only).
    const QUEST: u32 = 101;
    const MISSION: u32 = 10;
    let points = BTreeMap::from([(QUEST, goal)]);
    let maps = BTreeMap::from([(QUEST, MISSION)]);
    let props = BTreeMap::new();
    let prefs = QuestPathPrefs {
        enabled: true,
        ..eden_client::options::OptionsPrefs::new().quest_path()
    };
    let mut route = super::quest_route::QuestRoute::default();
    route.set_navmesh(Some(super::quest_route::Navmesh {
        file_id,
        map: std::sync::Arc::new(map),
        tags: BTreeMap::new(),
    }));
    let player = MapPoint::new(from[0], from[1], 0);
    for t in 0..FRAMES {
        let now = t.saturating_mul(FRAME_MS);
        route.frame(
            prefs,
            now,
            super::quest_route::QuestInputs {
                mission: Some(MISSION),
                player: Some(player),
                points: &points,
                maps: &maps,
                active: Some(QUEST),
                marker: None,
                prop_states: &props,
                prop_version: 0,
            },
        );
        if !route.prims.is_empty() {
            return (std::mem::take(&mut route.prims), now);
        }
        std::thread::sleep(std::time::Duration::from_millis(FRAME_MS));
    }
    (Vec::new(), FRAMES.saturating_mul(FRAME_MS))
}

/// A camera's line view (the window's each frame, a shot's once): `eye` looking at `target`
/// with a vertical field of view of `fov_y` radians on an image `height_px` tall.
pub fn shot_view(eye: [f32; 3], target: [f32; 3], fov_y: f32, height_px: u32) -> LineView {
    #[allow(clippy::cast_precision_loss, reason = "an image height")]
    let h = height_px.max(1) as f32;
    LineView {
        eye,
        target,
        px_per_distance: 2.0 * (fov_y * 0.5).tan() / h,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eden_client::quest_path::ACTIVE_RGBA;
    use eden_pathing::MapPoint;

    fn flat_pick() -> MapPick {
        let rect = [0.0, 0.0, 3072.0, 3072.0];
        MapPick::new(rect).with_terrain(vec![-100.0; 33 * 33], 33, 33, rect, false)
    }

    fn route(rgba: u32) -> Vec<OverlayPrim> {
        vec![OverlayPrim::Polyline(Polyline {
            points: vec![[100.0, 100.0], [1100.0, 100.0]],
            planes: vec![0, 0],
            space: Space::Game,
            width: eden_client::maps::line_width::LineWidth::pixels(1.5),
            rgba,
        })]
    }

    fn on() -> QuestPathPrefs {
        QuestPathPrefs {
            enabled: true,
            terrain: true,
            ..eden_client::options::OptionsPrefs::new().quest_path()
        }
    }

    /// Off (a fresh profile, or the mod off under it): nothing is built and nothing is fed; on,
    /// the active line lies on the ground in its colour, and another quest's invisible line is
    /// not draped. **Fails if** the switch is not read.
    #[test]
    fn the_ribbon_is_built_only_with_its_switch_on() {
        let pick = flat_pick();
        let mut ribbon = QuestRibbon::default();
        let fresh = eden_client::options::OptionsPrefs::new().quest_path();
        assert!(!fresh.terrain, "GWToolbox's default: off");
        let mod_off = QuestPathPrefs {
            enabled: false,
            ..on()
        };
        let terrain_off = QuestPathPrefs {
            terrain: false,
            ..on()
        };
        let active = route(ACTIVE_RGBA);
        // Looking down at the line's middle: every piece is well inside the fog start.
        let view = shot_view([600.0, 100.0, -1100.0], [600.0, 100.0, -100.0], 1.0, 800);
        let with = |pick| (Some(pick), None);
        for prefs in [fresh, mod_off, terrain_off] {
            assert_eq!(
                ribbon.frame(prefs, &active, with(&pick), None, Some(&view)),
                []
            );
            assert_eq!(ribbon.drapes.len(), 0, "nothing built");
        }
        let v = ribbon
            .frame(on(), &active, with(&pick), None, Some(&view))
            .to_vec();
        assert!(v.len() >= 6, "at least one quad");
        assert!(v.iter().all(|v| v.colour.starts_with(&[0x22, 0xEF, 0x22])));
        let lift = eden_client::quest_path::drape::Z_LIFT;
        assert!(
            v.iter()
                .all(|v| (v.position[2] - (-100.0 - lift)).abs() < 1e-3),
            "on the ground"
        );
        let others = route(eden_client::quest_path::OTHERS_RGBA);
        assert_eq!(
            ribbon.frame(on(), &others, with(&pick), None, Some(&view)),
            []
        );
        assert_eq!(
            ribbon.frame(on(), &active, (None, None), None, Some(&view)),
            [],
            "no pick"
        );
        // The pick answers the drape's points on their plane.
        let at = MapPoint::new(100.0, 100.0, 0);
        assert_eq!(
            pick.altitude_known(at, POINT_RADIUS).map(f32::to_bits),
            Some((-100.0_f32).to_bits())
        );
    }

    /// The Options' colour, distance and fog shape the line, and by default
    /// (GWToolbox's `occlude_behind_terrain` off) its batch is not depth tested. **Fails if**
    /// the colour is the route's, the distance or fog prefs are not read, or the batch is
    /// tested by default.
    #[test]
    fn the_options_colour_distance_fog_and_occlusion_reach_the_line() {
        let fresh = eden_client::options::OptionsPrefs::new().quest_path();
        assert_eq!(
            fresh.line_colour, ACTIVE_RGBA,
            "GWToolbox's color_quest_line"
        );
        assert_eq!((fresh.line_distance, fresh.line_fog_percent), (5000, 50));
        assert!(!fresh.line_occlude, "draws over the world by default");
        let pick = flat_pick();
        let mut ribbon = QuestRibbon::default();
        let active = route(ACTIVE_RGBA);
        let view = shot_view([600.0, 100.0, -1100.0], [600.0, 100.0, -100.0], 1.0, 800);
        let red = QuestPathPrefs {
            line_colour: 0xFFFF_0000,
            dotted: false,
            ..on()
        };
        let v = ribbon
            .frame(red, &active, (Some(&pick), None), None, Some(&view))
            .to_vec();
        assert!(!v.is_empty() && v.iter().all(|v| v.colour.starts_with(&[0xFF, 0, 0])));
        // 300 units: the line's ends (500 from the target) are dropped.
        let near = QuestPathPrefs {
            line_distance: 300,
            line_fog_percent: 0,
            ..red
        };
        let v = ribbon
            .frame(near, &active, (Some(&pick), None), None, Some(&view))
            .to_vec();
        assert!(!v.is_empty(), "the ribbon has vertices");
        assert!(
            v.iter().all(|v| (v.position[0] - 600.0).abs() <= 301.0),
            "past 300 dropped"
        );
        assert_eq!(line_style(fresh).fog_start(), 2500.0);
        assert_eq!(line_style(near).fog_start(), 300.0);
    }

    /// A width in game units is that wide on the ground, whatever the camera's distance and at
    /// least 1; one in pixels is the camera-facing line, that many pixels wide. **Fails if** a
    /// width in game units is drawn in pixels, or one in pixels as a strip.
    #[test]
    fn a_width_in_game_units_is_that_wide_on_the_ground() {
        let pick = flat_pick();
        let mut ribbon = QuestRibbon::default();
        let active = route(ACTIVE_RGBA);
        let prefs = |width: f32, pixels| QuestPathPrefs {
            dotted: false,
            width_bits: width.to_bits(),
            width_pixels: pixels,
            ..on()
        };
        let mut across = |prefs, height: f32| {
            let eye = [600.0, 100.0, -100.0 - height];
            let view = shot_view(eye, [600.0, 100.0, -100.0], 1.0, 800);
            let v = ribbon.frame(prefs, &active, (Some(&pick), None), None, Some(&view));
            // The strip itself, not the fainter centre line.
            let y = v.iter().filter(|v| v.colour[3] == 0xFF);
            let y = y.map(|v| v.position[1]);
            y.clone().fold(f32::MIN, f32::max) - y.fold(f32::MAX, f32::min)
        };
        for height in [300.0, 1000.0, 2000.0] {
            for (width, wide) in [(40.0, 40.0), (0.2, 1.0)] {
                let got = across(prefs(width, false), height);
                assert!((got - wide).abs() < 1e-2, "{width} at {height}: {got}");
            }
        }
        let [near, far] = [500.0, 1000.0].map(|height| across(prefs(4.0, true), height));
        assert!(near > 1.0 && far > near * 1.5, "pixels: {near}, {far}");
    }

    /// A step rebuilds the first hop alone, and a waypoint passed none of the others; another
    /// width rebuilds them all. **Fails if** the hops are built again each frame.
    #[test]
    fn a_step_rebuilds_the_first_hop_alone() {
        let pick = flat_pick();
        let mut ribbon = QuestRibbon::default();
        let mut step = |points: &[[f32; 2]], seed: f32, width: f32| -> Vec<*const [f32; 3]> {
            let line = [OverlayPrim::Polyline(Polyline {
                points: points.to_vec(),
                planes: vec![0; points.len()],
                space: Space::Game,
                width: eden_client::maps::line_width::LineWidth::gwinches(width),
                rgba: ACTIVE_RGBA,
            })];
            let prefs = QuestPathPrefs {
                width_bits: width.to_bits(),
                width_pixels: false,
                ..on()
            };
            ribbon.frame(
                prefs,
                &line,
                (Some(&pick), None),
                Some([0.0, 0.0, seed]),
                None,
            );
            let hops = ribbon.hops.iter();
            hops.map(|(_, strip)| strip.corners.as_ptr()).collect()
        };
        let [b, c, d] = [[500.0, 100.0], [500.0, 900.0], [1200.0, 900.0]];
        let first = step(&[[100.0, 100.0], b, c, d], -100.0, 8.0);
        assert_eq!(first.len(), 3);
        let walked = step(&[[140.0, 100.0], b, c, d], -101.0, 8.0);
        assert_eq!(walked[1..], first[1..], "the hops ahead are kept");
        let passed = step(&[[500.0, 140.0], c, d], -100.0, 8.0);
        assert_eq!(passed[1..], first[2..], "and after a waypoint");
        let wider = step(&[[500.0, 140.0], c, d], -100.0, 9.0);
        assert_eq!(wider.len(), 2);
        let mut widths = ribbon.hops.iter().map(|(_, strip)| strip.width.to_bits());
        assert!(widths.all(|width| width == 9.0_f32.to_bits()));
    }

    /// A floor rising and falling 300 units every 96, across a line along x.
    fn ribbed_pick() -> MapPick {
        let rect = [0.0, 0.0, 3072.0, 3072.0];
        let heights = (0..33 * 33_u32)
            .map(|i| {
                if i.div_euclid(33) & 1 == 0 {
                    -100.0
                } else {
                    -400.0
                }
            })
            .collect();
        MapPick::new(rect).with_terrain(heights, 33, 33, rect, false)
    }

    /// On a floor steep across the line, a narrow line lies level: both its edges at the centre's
    /// height, so it looks as thick as on the flat. A wide one leans at most 45 degrees.
    /// **Fails if** each edge takes the height of the ground under it.
    #[test]
    fn a_steep_floor_does_not_stand_the_line_on_its_side() {
        let pick = ribbed_pick();
        let ends = [[100.0, 150.0], [1100.0, 150.0]];
        let rise = |width: f32| {
            let strip = drape_strip((&ends, &[0, 0]), width, (None, 2.0, 10), (&pick, None));
            assert_ne!(strip.corners.len(), 0);
            let z = strip.corners.iter().map(|p| p[2]);
            z.clone().fold(f32::MIN, f32::max) - z.fold(f32::MAX, f32::min)
        };
        assert!(rise(1.0) < 1e-2, "{}", rise(1.0));
        assert!((rise(40.0) - 40.0).abs() < 0.1, "{}", rise(40.0));
    }

    /// A route a hair off the walkable area still lies on the slope beside it. **Fails if** it
    /// keeps the last height it knew, level over the falling ground.
    #[test]
    fn a_line_just_off_the_walkable_edge_follows_the_ground() {
        use eden_pathing::testing::{map, plane, rect};
        let area = [0.0, 0.0, 3072.0, 3072.0];
        let heights = (0..33 * 33_u16).map(|i| -100.0 - 20.0 * f32::from(i.rem_euclid(33)));
        let pick = MapPick::new(area).with_terrain(heights.collect(), 33, 33, area, false);
        let walkable = map(vec![plane(&[rect(0.0, 3000.0, 0.0, 100.0)], &[])]);
        let at = |x: f32, y: f32| {
            let p = MapPoint::new(x, y, 0);
            surface(Some(&walkable), &pick, p, Some(-100.0))
        };
        let on = at(1000.0, 50.0).expect("walkable");
        assert!(on < -300.0, "{on}");
        assert_eq!(at(1000.0, 102.0), Some(on));
        assert_eq!(at(1000.0, 110.0), None);
    }

    /// The line is invisible at the player's feet and whole a few steps on, either width.
    /// **Fails if** it starts at full strength under the character.
    #[test]
    fn the_line_fades_in_from_the_player() {
        let pick = flat_pick();
        let mut ribbon = QuestRibbon::default();
        let me = [100.0, 100.0, -100.0];
        let view = shot_view([600.0, 100.0, -1100.0], [600.0, 100.0, -100.0], 1.0, 800);
        for pixels in [false, true] {
            let prefs = QuestPathPrefs {
                dotted: false,
                width_bits: 8.0_f32.to_bits(),
                width_pixels: pixels,
                ..on()
            };
            let active = route(ACTIVE_RGBA);
            let v = ribbon.frame(prefs, &active, (Some(&pick), None), Some(me), Some(&view));
            let alpha = |from: f32, to: f32| -> Vec<u8> {
                v.iter()
                    .filter(|v| (from..=to).contains(&(v.position[0] - me[0])))
                    .map(|v| v.colour[3])
                    .collect()
            };
            let (feet, near, far) = (alpha(-1.0, 14.0), alpha(20.0, 85.0), alpha(95.0, 900.0));
            assert!(!feet.is_empty() && feet.iter().all(|&a| a == 0), "{feet:?}");
            assert!(!near.is_empty() && near.iter().all(|a| (1..0xFF).contains(a)));
            assert!(!far.is_empty() && far.iter().all(|&a| a == 0xFF));
        }
    }
}
