//! The record: the camera, the frustum cull, render-queue order, and the
//! hand-off to the mesh pass.

mod batch;
mod cull;
mod fade;
mod instanced;
mod mirror;
mod oit;
mod painter;
mod passes;
mod pipelines;
mod queue;

pub use cull::{PartDrop, PartVerdict, outside_frustum};
#[cfg(test)]
pub(super) use cull::{all_within_keep, inside_frustum};
pub(super) use cull::{part_drop, within_keep};
pub(super) use fade::{model_opacity, part_opacity};
pub use instanced::InstancedCensus;
pub(super) use instanced::{SortedGroups, total_key};
pub(super) use painter::{PainterKey, far_first, overlaps};
#[cfg(test)]
pub(super) use passes::draw_lights;
pub(super) use passes::{Asked, band_after, pair_state, part_lights, stage_draw, stage_states};

use super::Scene;
use crate::error::RenderError;
use crate::mesh::{DepthRule, DrawBand, MeshDraw, Transform};
use fade::{FADE_BAND, FADE_BLEND, drawn_band, transparent_set, writes_whole};
use instanced::{Placement, SortedKey};
use oit::{OitRoute, first_oit_band, oit_split, order_around_wholes, phase_order};
use painter::{Footprint, Sight, own_key, painter_keys, part_print, queue_distance, tied_hazes};
use passes::{Pass0Depth, later_depth_func};
use queue::{Instances, Painter, Queued, plant_order, put_band, queue_order};
use vulkano::command_buffer::{AutoCommandBufferBuilder, PrimaryAutoCommandBuffer};

impl Scene {
    /// The last [`Scene::record`]'s CPU time building its draw list (the
    /// cull, the instanced parts' walk and sort, the splices), before the
    /// mesh pass records it.
    #[must_use]
    pub const fn last_list_cpu(&self) -> std::time::Duration {
        self.list_cpu
    }

    /// What the last [`Scene::record`] did: see [`crate::RecordStats`].
    #[must_use]
    pub const fn last_record_stats(&self) -> crate::RecordStats {
        let mut stats = self.pass.last_stats();
        stats.culled = self.culled;
        stats
    }

    /// Records the subject into a render pass the caller has already begun.
    ///
    /// Draws nothing and returns `Ok(())` when no subject is loaded, or when
    /// `extent` has a zero side — a framing derived from a zero aspect is not
    /// a camera, and a window in that state has nothing to show anyway.
    ///
    /// The camera is **derived** from [`Scene::frame_on`]'s bounding box, or
    /// **chosen** if [`Scene::set_pose`] has been given one. The two differ in
    /// where `near` and `far` come from and in nothing else: a derived camera
    /// takes the framed subject's `near` and widens `far` to the whole scene,
    /// a chosen one fits both to the union. `up` and the field of view are
    /// [`SceneCamera`](super::types::SceneCamera)'s on either path.
    ///
    /// # Errors
    ///
    /// [`RenderError::Framing`] if the framing does not describe a camera —
    /// on the derived path, an eye axis that is not perpendicular to `up` or a
    /// degenerate box; on the chosen path, an `eye` equal to its `target` or a
    /// view direction parallel to `up`. [`Scene::set_pose`] does not validate,
    /// so a bad pose surfaces here. [`RenderError::Vulkan`] for any recording
    /// failure.
    pub fn record(
        &mut self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        extent: [u32; 2],
    ) -> Result<(), RenderError> {
        self.record_with(builder, extent, &mut [])
    }

    /// [`Scene::record`] with `splices` recorded between bands (a UI
    /// viewport's water, `ui_viewport::scene_water`), the post grey last.
    ///
    /// # Errors
    ///
    /// As [`Scene::record`].
    pub(crate) fn record_with(
        &mut self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        extent: [u32; 2],
        splices: &mut [crate::world_order::Splice<'_>],
    ) -> Result<(), RenderError> {
        self.record_spliced(builder, extent, (splices, None))?;
        self.record_post(builder, extent)
    }

    /// [`Scene::set_post_grey`]'s quad over the `extent`-pixel viewport at
    /// the pass's origin, last; nothing without a grey.
    fn record_post(
        &mut self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        extent: [u32; 2],
    ) -> Result<(), RenderError> {
        let Some(grey) = self.post.0 else {
            return Ok(());
        };
        if self.post.1.is_none() {
            let pass = crate::post::PostPass::new(self.pass.device(), self.pass.subpass())?;
            self.post.1 = Some(pass);
        }
        match self.post.1.as_ref() {
            Some(pass) => pass.record_at(builder, (self.pass.viewport_origin(), extent), grey),
            None => Ok(()),
        }
    }

    /// [`Scene::record`] with the sky and water recorded between bands
    /// (`world_order`). Every splice runs, drawn or not.
    #[allow(
        clippy::too_many_lines,
        reason = "one draw list for both record paths; the prop program batch hand-over took it past 100"
    )]
    pub(crate) fn record_spliced(
        &mut self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        extent: [u32; 2],
        (splices, oit): (
            &mut [crate::world_order::Splice<'_>],
            Option<&mut (dyn crate::oit::OitPhase + '_)>,
        ),
    ) -> Result<(), RenderError> {
        let list_started = std::time::Instant::now();
        // A twin-only phase (MSAA, the reflection) executes untracked runs
        // and routes nothing to a pair.
        let oit_on = oit.as_ref().is_some_and(|phase| phase.has_pair());
        // The refraction passes need a scene copy: the pair's, or
        // an MSAA twin's.
        let copies = oit
            .as_ref()
            .is_some_and(|phase| phase.has_pair() || phase.copies());
        // Translated passes a worker finished since the last record.
        self.came_in = 0;
        self.poll_dx9s();
        self.poll_stage();
        // The parts outside the camera prepass, marked.
        self.mark_prepass();
        let sway = self.sway_constants();
        self.pass.set_sway(sway);
        let Some(camera) = self.record_camera(extent)? else {
            return crate::world_order::run_due(splices, &mut 0, None, builder).map(|_| ());
        };

        // **Frustum culling**: a part whose box lies wholly outside the view
        // cannot put a pixel on screen, so skipping it changes no picture and
        // saves its draw -- which is what costs: vulkano's command-buffer
        // build is ~11 us per draw (`tests/mesh_draw_bench.rs`),
        // and a map records thousands. A POSED part is never culled: its
        // palette moves vertices outside the box it was loaded with.
        let view_proj = camera.to_col_major_array();
        let before = self.parts.len();
        let eye = camera.eye();
        // Kept for `Scene::part_verdict` (the triage capture).
        self.last_view = Some((view_proj, eye));
        let (vis, cull) = (self.vis.as_ref(), self.cull);
        let visible =
            |part: &&super::SubjectPart| part_drop((vis, cull), part, (&view_proj, eye)).is_none();
        // Parts drawn by their translated `DX9S` passes (`scene::dx9s`) leave
        // the stage draws and come back as splices after their band.
        let dx9s_on = self.dx9s_on;
        // The particle sprites (`scene::particles`), placed for this camera,
        // follow their band's draws as the translated ones do.
        self.particles.prepare(&self.pass, &camera)?;
        // The visible parts, walked once for both lists below
        // (the walk over every part ran twice).
        let mut shown: Vec<&super::SubjectPart> = Vec::with_capacity(self.last_shown.0);
        shown.extend(self.parts.iter().filter(visible));
        let hazes = tied_hazes((eye, &view_proj), shown.iter().copied());
        let sight = Sight {
            eye,
            view_proj: &view_proj,
            hazes: &hazes,
        };
        // The visible parts drawn by their translated passes: placed among
        // their band's draws once those are ordered (below). A fading part
        // (`Scene::set_opacity`) leaves its translated passes, which carry no
        // fade, for the stage draw.
        let mut translated_parts: Vec<&super::SubjectPart> = Vec::with_capacity(self.last_shown.1);
        translated_parts.extend(shown.iter().copied().filter(|part| {
            model_opacity(eye, part) >= 1.0 && super::dx9s::translated(dx9s_on, part)
        }));
        let queued_before = self.last_shown.2;
        self.last_shown.0 = shown.len();
        self.last_shown.1 = translated_parts.len();
        let translated = if self.dx9s.is_some() {
            translated_parts.len()
        } else {
            0
        };
        let map_lights = self.map_lights.as_slice();
        let poses = self.poses.frame(self.pass.device(), &self.parts)?;
        let fade_in = self.fade_in_opacity;
        // The instanced parts (`Scene::add_instance`, the grass): their
        // visible instances, far to near, ONE draw of them per part. With
        // the pair on the rims are order-independent; without it
        // `plant_order` cuts the draws into the painter's order.
        // Built again only when the camera, the fade-in or a placement changed
        // since the last record (`SortedGroups`): a still camera reuses them.
        let key: SortedKey = (
            view_proj.map(f32::to_bits),
            eye.map(f32::to_bits),
            fade_in.to_bits(),
            self.cull,
        );
        if self.sorted.as_ref().is_none_or(|sorted| sorted.key != key) {
            let built = self.sorted_groups(key, &view_proj, eye);
            self.sorted = Some(built);
        }
        let (groups, lists): (Vec<_>, Vec<_>) = self
            .sorted
            .iter()
            .flat_map(|sorted| sorted.groups.iter())
            .filter_map(|(at, seen, bounds, list)| {
                self.parts
                    .get(*at)
                    .map(|part| ((part, seen.as_slice(), *bounds), list))
            })
            .unzip();
        let ungrouped = shown
            .iter()
            .copied()
            .filter(|part| {
                model_opacity(eye, part) < 1.0 || !super::dx9s::translated(dx9s_on, part)
            })
            .map(|part| {
                let place = Placement {
                    transform: part.transform,
                    bounds: part.bounds,
                    opacity: part_opacity(eye, part, fade_in),
                    distance: queue_distance((eye, &view_proj), drawn_band(eye, part), part),
                };
                (part, place, None)
            });
        let grouped = groups
            .iter()
            .zip(lists.clone())
            .map(|(&(part, seen, bounds), list)| {
                // One draw: its first instance's distance (the farthest, or the
                // nearest in the opaque group), the union box.
                // Each instance carries its own opacity (keep and fade-in).
                let place = Placement {
                    transform: Transform::IDENTITY,
                    bounds,
                    opacity: 1.0,
                    distance: seen.first().map_or(0.0, |p| p.distance),
                };
                (part, place, Some(list.as_slice()))
            });
        let mut draws: Vec<Queued<'_>> = Vec::with_capacity(queued_before);
        draws.extend(
            ungrouped
                .chain(grouped)
                .flat_map(|(part, place, instances)| {
                    // `Scene::set_opacity` (or `set_prop_fade`) below 1 on an
                    // unblended part: row 7 at the fade, in a
                    // sorted band.
                    let faded = model_opacity(eye, part) < 1.0;
                    let blend = part.appearance.blend;
                    // A faded part whose equation writes the
                    // source whole (none, or a cut-out's `ONE/ZERO`) takes the
                    // transparent set ([`transparent_set`]).
                    let swapped = faded && writes_whole(blend);
                    let (blend, band) = if swapped {
                        (Some(FADE_BLEND), FADE_BAND)
                    } else {
                        (blend, part.band)
                    };
                    // A swaying vertex leaves the box by up to the amplitude.
                    let reach = if part.mesh.sways {
                        super::sway::SWAY_AMPLITUDE
                    } else {
                        0.0
                    };
                    // The painter keys, read only in a painter-sorted band (an
                    // OIT split may move the draw to one).
                    let (distance, footprint) = painter_keys(
                        (band.sorted_by_distance() || oit_on, sight),
                        part,
                        (place.distance, place.bounds, reach),
                    );
                    let (alpha_test, from_texture) =
                        transparent_set(swapped, part.appearance.alpha_test);
                    // Its alpha is the fade alone unless it tests the texture's
                    // (`tex.a × fade` on a cut-out), sent as a NEGATIVE
                    // opacity (`mesh.frag`).
                    let opacity = if swapped && !from_texture {
                        -place.opacity
                    } else {
                        place.opacity
                    };
                    let mut first = (
                        MeshDraw {
                            mesh: &part.mesh,
                            // Every field below is the caller's, carried verbatim since
                            // `Scene::load`. Nothing in this module derives any of them.
                            //
                            // `base_colour` and `atlas` are the part's fields, not
                            // decisions made here: a colour derived from the part's
                            // position in the list would make its hue a function of load
                            // order (64 terrain patches followed by 3,084 props draw the
                            // ground as six repeating bands).
                            base_colour: part.appearance.base_colour,
                            transform: place.transform,
                            atlas: part.appearance.atlas,
                            blend,
                            alpha_test,
                            // The palette is per part AND per pose, so it is neither
                            // in `PartAppearance`
                            // (per load) nor a `Scene::load` parameter. It is set through
                            // `Scene::set_palette` against a `PartId`, which is what lets a
                            // pose be rewritten without re-uploading a vertex buffer.
                            //
                            // `None` here is still the ordinary case and still means the
                            // `pc.model` branch: terrain, props, the sky shell and every
                            // unskinned character part.
                            palette: poses.window(part),
                            stages: part.stages.as_ref(),
                            depth: part.depth,
                            band,
                            cull: part.cull,
                            pass: 0,
                            alpha: crate::DrawAlpha {
                                opacity,
                                ..crate::DrawAlpha::FULL
                            },
                            lights: part_lights(map_lights, part, place.bounds),
                        },
                        distance,
                        footprint,
                        instances,
                    );
                    // The split into the OIT pair (`crate::oit`).
                    let route = OitRoute::of(part, faded);
                    let edge = if oit_on {
                        oit_split(&mut first.0, route)
                    } else {
                        None
                    };
                    let edge = edge.map(|draw| (draw, distance, footprint, instances));
                    // Passes 1.. follow pass 0 with its band and distance, so the
                    // stable `queue_order` keeps them right behind it, in order;
                    // the bindless packer orders an opaque bucket by `pass`
                    // (`mesh::bindless::pack`).
                    let base = first.0;
                    let pass0 = Pass0Depth::of(&base);
                    let later = part.later.iter().zip(1_u8..).map(move |(pass, k)| {
                        let blended = pass.blend.is_some_and(|b| !b.is_identity());
                        let after = blended || base.alpha.phase == crate::DrawPhase::Late;
                        (
                            MeshDraw {
                                pass: k,
                                blend: pass.blend,
                                alpha_test: pass.alpha_test,
                                stages: Some(&pass.stages),
                                depth: DepthRule {
                                    func: later_depth_func(pass.depth_func, pass0),
                                    ..part.depth
                                },
                                // A blended later pass draws after the composite
                                // (its EQUAL test reads pass 0's depth), as does
                                // any behind a pass 0 that does.
                                // Its own alpha times the fade: only pass 0's
                                // is replaced by it (a negative opacity).
                                alpha: crate::DrawAlpha {
                                    opacity: base.alpha.opacity.abs(),
                                    ..crate::DrawAlpha::FULL
                                }
                                .late_if(oit_on && after),
                                ..base
                            },
                            distance,
                            footprint,
                            instances,
                        )
                    });
                    std::iter::once(first).chain(edge).chain(later)
                }),
        );

        self.culled = before.saturating_sub(draws.len().saturating_add(translated));
        // A translated part's later passes (a blob's hover
        // glow) draw on the
        // stage path right behind its DX9S splice, which `dx9s::splices`
        // places before band + 1: they take that band.
        draws.extend(
            translated_parts
                .iter()
                .copied()
                .filter(|part| !part.translated_later.is_empty())
                .flat_map(|part| {
                    let band = band_after(part.band);
                    let (distance, footprint) = painter_keys(
                        (band.sorted_by_distance() || oit_on, sight),
                        part,
                        (
                            queue_distance((eye, &view_proj), band, part),
                            part.bounds,
                            0.0,
                        ),
                    );
                    part.translated_later
                        .iter()
                        .zip(1_u8..)
                        .map(move |(pass, k)| {
                            let blended = pass.blend.is_some_and(|b| !b.is_identity());
                            let after = blended || super::dx9s::is_whole(part);
                            (
                                MeshDraw {
                                    blend: pass.blend,
                                    alpha_test: pass.alpha_test,
                                    stages: Some(&pass.stages),
                                    depth: DepthRule {
                                        func: pass.depth_func,
                                        ..part.depth
                                    },
                                    band,
                                    pass: k,
                                    alpha: crate::DrawAlpha::FULL.late_if(oit_on && after),
                                    ..stage_draw(part, (map_lights, poses))
                                },
                                distance,
                                footprint,
                                None,
                            )
                        })
                }),
        );
        self.list_cpu = list_started.elapsed();
        self.last_shown.2 = draws.len();
        // Without the pair the plants go in the client's order, each in its
        // own place. Not on an MSAA target: leaves are coverage there, which
        // needs no order.
        let one_sample = crate::antialias::subpass_samples(self.pass.subpass())
            == vulkano::image::SampleCount::Sample1;
        let plants = if oit_on || !one_sample {
            Vec::new()
        } else {
            let kinds: Vec<_> = groups
                .iter()
                .zip(&lists)
                // A later pass must stay right behind its pass 0.
                .filter(|((part, ..), _)| part.later.is_empty())
                .map(|(&(_, seen, _), list)| (seen, list.as_slice()))
                .collect();
            plant_order(&mut draws, &kinds)
        };
        let mut ordered = queue_order(&draws, self.pass.device().workers());
        put_band(&mut ordered, plants);
        let print = |part: &super::SubjectPart| part_print(&view_proj, part, part.bounds, 0.0);
        if oit_on {
            let wholes = translated_parts
                .iter()
                .filter(|part| self.dx9s.is_some() && super::dx9s::is_whole(part))
                .map(|part| {
                    let key = own_key(sight, part);
                    (part.band, (key, print(part)))
                })
                .collect();
            order_around_wholes(&mut ordered, wholes);
            phase_order(&mut ordered);
        }
        let (draws, extras): (Vec<MeshDraw<'_>>, Vec<(Instances<'_>, Painter)>) =
            ordered.into_iter().unzip();
        let (instances, painters): (Vec<Instances<'_>>, Vec<Painter>) = extras.into_iter().unzip();
        // The translated parts among their band's draws.
        let ranks = crate::world_order::queue_ranks(draws.iter().map(|d| (d.alpha.phase, d.band)));
        let first_oit = first_oit_band(draws.iter());
        // The draws' positions by (band, phase), queue order kept
        // within each; built on the first `rank` call, so `rank` scans its
        // own band's draws instead of the whole queue (a 100-player crowd:
        // ~400 translated parts, each asked twice).
        let by_band: std::cell::OnceCell<Vec<usize>> = std::cell::OnceCell::new();
        let queue = |band: DrawBand, late: bool| {
            // A late splice runs among the late draws while the frame has the
            // pair (`phase_order` folds them into the scene otherwise).
            let phase = if late && first_oit.is_some() {
                crate::DrawPhase::Late
            } else {
                crate::DrawPhase::Scene
            };
            let key = |at: usize| draws.get(at).map(|d| (d.band, d.alpha.phase));
            let index = by_band.get_or_init(|| {
                let mut index: Vec<usize> = (0..draws.len()).collect();
                index.sort_by_key(|&at| key(at));
                index
            });
            let from = index.partition_point(|&at| key(at) < Some((band, phase)));
            let to = index.partition_point(|&at| key(at) <= Some((band, phase)));
            index.get(from..to).unwrap_or_default()
        };
        let rank = |band: DrawBand, late: bool, at: PainterKey, print: Footprint| {
            queue(band, late)
                .iter()
                .find(|&&drawn| {
                    painters.get(drawn).is_some_and(|&(other, over)| {
                        far_first(at, other).is_lt() && overlaps(print, over)
                    })
                })
                .and_then(|&at| ranks.get(at).copied())
        };
        // The first draw of the lights a cloud stands in.
        let light = |under: &[super::types::PartId]| {
            let parts: Vec<_> = shown
                .iter()
                .filter(|part| under.contains(&part.id))
                .map(|part| &raw const part.mesh)
                .collect();
            if parts.is_empty() {
                return None;
            }
            let of = |draw: &MeshDraw<'_>| {
                draw.pass == 0 && parts.iter().any(|&mesh| std::ptr::eq(mesh, draw.mesh))
            };
            let at = draws.iter().position(of)?;
            Some(crate::world_order::QueueAt {
                band: draws.get(at)?.band,
                rank: ranks.get(at).copied()?,
            })
        };
        let particle_splices =
            self.particles
                .splices(&camera, (self.pass.viewport_origin(), extent), &light);
        // Whether nothing drawn between two places of a band is under or over
        // `print`: no draw that overlaps it, and no cloud at all.
        let clear =
            |band: DrawBand, late: bool, between: std::ops::Range<u32>, print: Footprint| {
                let rank_of = |at: usize| ranks.get(at).copied().unwrap_or(u32::MAX);
                !particle_splices
                    .iter()
                    .map(crate::world_order::Splice::at)
                    .any(|at| at.band == band && between.contains(&at.rank))
                    && queue(band, late)
                        .iter()
                        .skip_while(|&&at| rank_of(at) < between.start)
                        .take_while(|&&at| rank_of(at) < between.end)
                        .all(|&at| {
                            painters
                                .get(at)
                                .is_some_and(|&(_, over)| !overlaps(print, over))
                        })
            };
        let dx9s_splices = super::dx9s::splices(
            self.dx9s.as_ref(),
            translated_parts.iter().copied(),
            (&camera, extent, [oit_on, copies]),
            (self.map_lights.as_slice(), poses),
            &super::dx9s::InBand {
                first_oit,
                rank: &rank,
                clear: &clear,
                key: &|part| own_key(sight, part),
                print: &print,
                overlaps,
            },
        );
        let after_bands = dx9s_splices.into_iter().chain(particle_splices).collect();
        let mut merged = super::dx9s::merge(after_bands, splices);
        let splices = merged.as_mut_slice();
        // Every part's atlases, culled or not: the texture array follows the
        // scene, not the camera (`mesh::bindless`). Kept until the parts or
        // their textures change (`Scene::live_atlases`).
        let parts = &self.parts;
        let live = self.live_atlases.get_or_insert_with(|| live_atlases(parts));
        // A scene naming more textures than the device's
        // array holds splits them over several arrays
        // (`MeshPass::refresh_bindless_textures`).
        self.pass.record_bindless_spliced(
            builder,
            (extent, &camera),
            (&draws, &instances),
            live.iter().copied(),
            (splices, oit),
        )
    }
}

/// Every atlas `parts` name, culled or not (`Scene::live_atlases`: the
/// bindless array follows the scene, not the camera).
pub(super) fn live_atlases(
    parts: &[super::SubjectPart],
) -> std::collections::HashSet<crate::AtlasId> {
    parts
        .iter()
        .flat_map(|part| {
            std::iter::once(part.appearance.atlas)
                .chain(part.stages.iter().flat_map(|stages| stages.textures))
                .chain(part.later.iter().flat_map(|pass| pass.stages.textures))
                .chain(
                    part.translated_later
                        .iter()
                        .flat_map(|pass| pass.stages.textures),
                )
                .flatten()
        })
        .collect()
}

/// The live atlases a second camera's record (the water
/// reflection, a probe face, the glow) passes to the bindless path, the main record's
/// set (`Scene::live_atlases`, so the texture array is not rebuilt between
/// the two). A set over the device's capacity splits
/// (`MeshPass::refresh_bindless_textures`).
pub(super) fn bindless_live(
    slot: &mut Option<std::collections::HashSet<crate::AtlasId>>,
    parts: &[super::SubjectPart],
) -> Vec<crate::AtlasId> {
    slot.get_or_insert_with(|| live_atlases(parts))
        .iter()
        .copied()
        .collect()
}
