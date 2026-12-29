//! Props and foliage hidden behind others.

use std::collections::BTreeMap;
use std::time::Instant;

use eden_base::run_env::MAP_GAME_UP;
use eden_client::map_content::geometry::MapProps;
use eden_client::props::animation::{Bounds, PropAnimation};

use super::{PropClock, occ_fade_tests};

/// One scattered placement the prop opacity update tests
/// (mip 2..4, its model taller than 36 and fade-capable).
#[derive(Debug)]
pub(super) struct FolOcc {
    /// The placement's origin, XY.
    pub(super) centre: [f32; 2],
    /// Its layer's radius and mip, its model's def.
    pub(super) occluder: eden_client::props::occlusion::FoliageOccluder,
    /// `(start, end)`: the fade start and the keep radius, as the renderer's ramp takes
    /// them (`Scene::set_prop_fade`).
    pub(super) range: (f32, f32),
    /// Its parts: `MapFoliage::part` index and scene part, every geoset.
    pub(super) parts: Vec<(usize, eden_render::PartId)>,
    /// The parts' box, for the frustum test that stands in for the zones'
    /// chunk working set (the chunk cull, not wired here).
    pub(super) bounds: Bounds,
    pub(super) fade: eden_client::props::occlusion::FadeState,
    /// The opacity last handed to its parts (`1.0`: as loaded).
    pub(super) drawn: f32,
}

/// One baked prop instance the occluder fade tests (its model
/// tall enough and fade-capable, `eden_client::props::occlusion`).
#[derive(Debug)]
pub(super) struct OccProp {
    /// The instance's position, XY.
    pub(super) centre: [f32; 2],
    /// The model's slot-0 radius, unscaled.
    pub(super) radius: f32,
    /// Its baked parts: `MapProps::part` index and scene part.
    pub(super) parts: Vec<(usize, eden_render::PartId)>,
    /// Its map prop index: the client's working set decides whether its fade
    /// steps ([`PropClock::occlude`]).
    prop: usize,
    /// The parts' box at bind (the load report's z range).
    pub(super) bounds: Bounds,
    fade: eden_client::props::occlusion::FadeState,
    /// A posed instance (`PropAnimation`'s index): its
    /// parts are its model's templates, tested under this frame's palette.
    pub(super) posed: Option<usize>,
}

/// `EDEN_PROP_OCC_FADE=0`: no prop occludes (each fades back to opaque); the
/// A/B of the client's occluder fade (default on).
const OCC_FADE_ENV: &str = "EDEN_PROP_OCC_FADE";

pub(super) fn occ_fade_on() -> bool {
    eden_render::switches::on(OCC_FADE_ENV)
}

/// The baked prop instances the occluder fade tests: each part of `props`
/// (scene part `part_ids[i]`) that is not a posed model's template, grouped
/// by instance, when its model is tested (`PropOccluder::tested`: slot-0
/// top above 36, not `model_flags & 0x40`).
pub(super) fn occ_props(
    props: &MapProps,
    part_ids: &[eden_render::PartId],
    templates: &[Vec<usize>],
) -> Vec<OccProp> {
    let posed: std::collections::BTreeSet<usize> = templates.iter().flatten().copied().collect();
    let mut by_instance: BTreeMap<usize, OccProp> = BTreeMap::new();
    for (i, &id) in part_ids.iter().enumerate() {
        if posed.contains(&i) {
            continue;
        }
        let Some(origin) = props.part_origin(i) else {
            continue;
        };
        let Some(occluder) = props
            .occluder(origin.model_id)
            .filter(eden_client::props::occlusion::PropOccluder::tested)
        else {
            continue;
        };
        let (Some(bin), Some((_, _, _, min, max, _, _))) =
            (props.prop_bin(origin.instance), props.part(i))
        else {
            continue;
        };
        let prop = by_instance
            .entry(origin.instance)
            .or_insert_with(|| OccProp {
                centre: bin.position,
                radius: occluder.radius,
                prop: origin.instance,
                parts: Vec::new(),
                bounds: (min, max),
                fade: eden_client::props::occlusion::FadeState::default(),
                posed: None,
            });
        prop.parts.push((i, id));
        let (lo, hi) = &mut prop.bounds;
        for ((l, h), (a, b)) in lo
            .iter_mut()
            .zip(hi.iter_mut())
            .zip(min.into_iter().zip(max))
        {
            *l = l.min(a);
            *h = h.max(b);
        }
    }
    by_instance.into_values().collect()
}

/// The posed instances the occluder fade tests, as
/// [`occ_props`] for the baked ones (the opacity update runs over the whole
/// working set, posed or not): instance `at`'s scene parts `ids[at]` with
/// their templates `templates[at]`, centred on its map prop's position.
pub(super) fn occ_posed(
    props: &MapProps,
    animation: &PropAnimation,
    (ids, templates): (&[Vec<eden_render::PartId>], &[Vec<usize>]),
) -> Vec<OccProp> {
    (0..animation.instance_count())
        .filter_map(|at| {
            let occluder = animation
                .model_id(at)
                .and_then(|model| props.occluder(model))
                .filter(eden_client::props::occlusion::PropOccluder::tested)?;
            let prop = animation.prop_index(at)?;
            let bin = props.prop_bin(prop)?;
            let parts: Vec<_> = templates
                .get(at)?
                .iter()
                .copied()
                .zip(ids.get(at)?.iter().copied())
                .collect();
            (!parts.is_empty()).then(|| OccProp {
                centre: bin.position,
                radius: occluder.radius,
                prop,
                parts,
                bounds: animation.instance_bounds(at).unwrap_or_default(),
                fade: eden_client::props::occlusion::FadeState::default(),
                posed: Some(at),
            })
        })
        .collect()
}

/// Whether `bounds` lies wholly outside `view_proj`'s side planes or behind
/// the eye: the scene's own test, so an instance the scene would cull is the
/// one this pauses.
pub(super) fn outside_frustum(view_proj: &[f32; 16], (min, max): Bounds) -> bool {
    eden_render::outside_frustum(view_proj, min, max)
}

/// Whether a scattered cloud whose sprites all lie in `bounds` draws nothing
/// in `view`: its sprites need not be made. One without a box, or without a
/// view, may be seen.
pub(super) fn unseen(view: Option<&[f32; 16]>, bounds: Option<Bounds>) -> bool {
    view.zip(bounds)
        .is_some_and(|(view, bounds)| outside_frustum(view, bounds))
}

/// A prop batch for `template` from last frame's `spare` batches (a
/// new clone when none is left): `template`'s state over a recycled batch's
/// emptied sprite and triangle lists, their allocations kept. The templates
/// carry no sprites or triangles (`ModelBatches::new`), so it is what
/// `template.clone()` gave.
pub(super) fn refill_batch(
    spare: &mut Vec<eden_render::scene::particles::ParticleBatch>,
    template: &eden_render::scene::particles::ParticleBatch,
) -> eden_render::scene::particles::ParticleBatch {
    debug_assert!(template.sprites.is_empty() && template.triangles.is_empty());
    let mut out = spare.pop().unwrap_or_else(|| template.clone());
    let (mut sprites, mut triangles) = (
        std::mem::take(&mut out.sprites),
        std::mem::take(&mut out.triangles),
    );
    sprites.clear();
    triangles.clear();
    out.clone_from(template);
    out.sprites = sprites;
    out.triangles = triangles;
    out
}

impl PropClock {
    /// Hides and shows each posed part as its instance's visibility tracks
    /// say (`PropAnimation::part_hidden`, `None` leaves the part alone).
    pub(super) fn apply_vis(&self, scene: &mut eden_render::Scene) {
        for (instance, (ids, templates)) in self.ids.iter().zip(&self.templates).enumerate() {
            let Some((range, _)) = self.animation.instance_parts(instance) else {
                continue;
            };
            for (&id, &template) in ids.iter().zip(templates) {
                let hidden = template
                    .checked_sub(range.start)
                    .and_then(|part| self.animation.part_hidden(instance, part));
                if let Some(hidden) = hidden {
                    let _live = scene.set_hidden(id, hidden);
                }
            }
        }
    }

    /// The props' opacity update over the baked and posed props in the client's
    /// working set (`kept(map prop index)`, module docs; a posed one's
    /// triangles under this frame's palette): the drawn segment `eye → focus`
    /// against each one's unscaled XY circle, then its drawn front faces
    /// nearer than the look-at point (the first part hit ends the test); its
    /// fade steps, and a changed gate goes to its parts (`Scene::set_opacity`,
    /// the transparent-set route). A prop out of the set keeps its state:
    /// the opacity update runs inside the props' animate, over that set
    /// alone. The time counts into [`PropClock::last_costs`]' first.
    pub fn occlude(
        &mut self,
        scene: &mut eden_render::Scene,
        props: &MapProps,
        (eye, focus): ([f32; 3], [f32; 3]),
        kept: &dyn Fn(usize) -> bool,
    ) {
        use eden_client::props::occlusion::{
            CameraSegment, mesh_triangles, posed_triangles, ray_hits, segment_circle,
        };
        if self.occ.is_empty() {
            return;
        }
        let started = Instant::now();
        let dt = self
            .occ_last
            .filter(|_| !self.frozen)
            .map_or(0.0, |last| started.duration_since(last).as_secs_f32());
        self.occ_last = Some(started);
        let segment = CameraSegment::new(eye, focus).filter(|_| occ_fade_tests(self.cinematic));
        let animation = &self.animation;
        for prop in &mut self.occ {
            if !kept(prop.prop) {
                continue;
            }
            let occluding = segment.is_some_and(|seg| {
                if !segment_circle(
                    prop.centre,
                    prop.radius,
                    [seg.origin[0], seg.origin[1]],
                    [seg.delta[0], seg.delta[1]],
                ) {
                    return false;
                }
                let mut t = seg.len;
                // A posed instance's part `k` is template `first + k`.
                let first = prop
                    .posed
                    .and_then(|at| animation.instance_parts(at))
                    .map(|(templates, _)| templates.start);
                prop.parts.iter().any(|&(i, _)| {
                    props.part(i).is_some_and(|(desc, vertices, indices, ..)| {
                        let layout = (
                            usize::from(desc.stride.get()),
                            usize::from(desc.position_offset),
                        );
                        if desc.index_width != 2 {
                            return false;
                        }
                        match (prop.posed, first) {
                            (Some(at), Some(first)) => i
                                .checked_sub(first)
                                .and_then(|k| animation.part_pose(at, k))
                                .is_some_and(|(palette, _)| {
                                    let group = desc.group_offset.map(|g| usize::from(g.get()));
                                    ray_hits(
                                        &seg,
                                        posed_triangles(
                                            (vertices, indices),
                                            (layout.0, layout.1, group),
                                            palette,
                                        ),
                                        &mut t,
                                    )
                                }),
                            (Some(_), None) => false,
                            (None, _) => {
                                ray_hits(&seg, mesh_triangles(vertices, indices, layout), &mut t)
                            }
                        }
                    })
                })
            });
            if let Some(gate) = prop.fade.step(occluding, dt) {
                let opacity = f32::from(gate) / 255.0;
                for &(_, id) in &prop.parts {
                    let _live = scene.set_opacity(id, opacity);
                }
            }
        }
        self.spent.0 = self.spent.0.saturating_add(started.elapsed());
    }

    /// The prop opacity update over the tested placements in view. By the 2-D
    /// distance from the drawn eye to each origin: beyond the keep radius
    /// nothing runs; on the distance ramp its state takes the ramp and its parts
    /// stay at 1 (the renderer's `set_prop_fade` ramp is the whole opacity);
    /// inside the fade start the machine runs on the segment `eye → focus`
    /// against the LAYER's XY circle, then every part's front faces nearer than
    /// the look-at point (all parts are tested, the hits OR together). A changed
    /// opacity goes to its parts (`Scene::set_opacity`, which the ramp
    /// multiplies). A placement out of the view keeps its state: Eden's frustum
    /// test on its box, standing in for the client's chunk working set.
    /// `EDEN_PROP_OCC_FADE=0` turns it off with the props'. The time counts into
    /// [`PropClock::last_costs`]' first.
    pub fn occlude_foliage(
        &mut self,
        scene: &mut eden_render::Scene,
        foliage: &eden_client::map_content::foliage::draw::MapFoliage,
        (eye, focus): ([f32; 3], [f32; 3]),
        (aspect, fov_y): (f32, f32),
    ) {
        use eden_client::props::occlusion::{
            CameraSegment, FoliageZone, posed_triangles, ray_hits, segment_circle,
        };
        if self.fol.is_empty() {
            return;
        }
        let started = Instant::now();
        let dt = self
            .fol_last
            .filter(|_| !self.frozen)
            .map_or(0.0, |last| started.duration_since(last).as_secs_f32());
        self.fol_last = Some(started);
        let segment = CameraSegment::new(eye, focus).filter(|_| occ_fade_tests(self.cinematic));
        let [near, far] = eden_render::camera::CLIENT_NEAR_FAR;
        let view_proj =
            eden_render::camera::camera(eye, focus, MAP_GAME_UP, fov_y, aspect, near, far)
                .ok()
                .map(|camera| camera.to_col_major_array());
        for prop in &mut self.fol {
            if view_proj.is_some_and(|m| outside_frustum(&m, prop.bounds)) {
                continue;
            }
            let (dx, dy) = (eye[0] - prop.centre[0], eye[1] - prop.centre[1]);
            #[allow(clippy::suboptimal_flops, reason = "the client's unfused f32 sum")]
            let zone = FoliageZone::of(dx * dx + dy * dy, prop.range, prop.occluder.mip);
            let occluding = || {
                segment.is_some_and(|seg| {
                    if !segment_circle(
                        prop.centre,
                        prop.occluder.radius,
                        [seg.origin[0], seg.origin[1]],
                        [seg.delta[0], seg.delta[1]],
                    ) {
                        return false;
                    }
                    let mut t = seg.len;
                    let mut hit = false;
                    for &(i, _) in &prop.parts {
                        let (Some((desc, vertices, indices, ..)), Some(transform)) =
                            (foliage.part(i), foliage.part_transform(i))
                        else {
                            continue;
                        };
                        if desc.index_width != 2 {
                            continue;
                        }
                        // Model-space template vertices under the
                        // placement's rows: a one-slot palette.
                        let layout = (
                            usize::from(desc.stride.get()),
                            usize::from(desc.position_offset),
                            None,
                        );
                        hit |= ray_hits(
                            &seg,
                            posed_triangles((vertices, indices), layout, &[transform]),
                            &mut t,
                        );
                    }
                    hit
                })
            };
            let Some(opacity) = prop.fade.step_foliage_frame(zone, occluding, dt) else {
                continue;
            };
            #[allow(clippy::float_cmp, reason = "the value last set, compared exactly")]
            if opacity != prop.drawn {
                prop.drawn = opacity;
                for &(_, id) in &prop.parts {
                    let _live = scene.set_opacity(id, opacity);
                }
            }
        }
        self.spent.0 = self.spent.0.saturating_add(started.elapsed());
    }
}
