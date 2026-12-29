//! The map's caster pass: the cascades, the terrain and the casters recorded
//! into the map.

use std::sync::Arc;

use vulkano::{
    command_buffer::{
        AutoCommandBufferBuilder, PrimaryAutoCommandBuffer, RenderPassBeginInfo, SubpassBeginInfo,
        SubpassContents, SubpassEndInfo,
    },
    format::{ClearValue, Format},
    pipeline::{Pipeline, graphics::viewport::Viewport},
};

use crate::{error::RenderError, gpu_timing::GpuTimer, terrain::pass::TerrainScene};

use super::{
    ShadowMap,
    caster::{
        CasterPush, IN_VIEW, NO_ROTATION, NrmPush, ShadowCaster, ShadowStats, TakenCasters, Takers,
        TranslucentGroup, box_bit, count_casters, terrain_key,
    },
    cull::{FrameTest, WideBox},
    fit::MAX_CASCADES,
    frame::{CascadePass, begin_cascade, cascade_lists},
    indirect,
    resources::{caster_constant_bias, extent_f32},
    settings::agent_cut,
    transmit::{self, TexelRect},
    uniform::{ShadowFrame, ShadowUniform, TRANSMIT_COLOURED},
};

/// `EDEN_FRAME_TIMING`'s stamp after each cascade's pass: its casters and
/// terrain into its layer (`crate::gpu_timing`).
const CASCADE_STAMPS: [&str; MAX_CASCADES] = [
    "shadow c0 pass",
    "shadow c1 pass",
    "shadow c2 pass",
    "shadow c3 pass",
];

/// A caster whose vertex slice does not start on a
/// stride multiple cannot draw indirect (`indirect::geometry`); it casts
/// nothing, and the first one warns.
fn refuse_caster(caster: &ShadowCaster<'_>) {
    static WARNED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if !WARNED.swap(true, std::sync::atomic::Ordering::Relaxed) {
        // The asset in debug builds only.
        #[cfg(debug_assertions)]
        tracing::warn!(
            model_file = ?caster.model_file,
            stride = caster.stride,
            vertex_offset = caster.vertices.offset(),
            index_offset = caster.indices.offset(),
            "shadow: a caster's geometry is not page-addressable; it casts no shadow"
        );
        #[cfg(not(debug_assertions))]
        tracing::warn!(
            stride = caster.stride,
            vertex_offset = caster.vertices.offset(),
            index_offset = caster.indices.offset(),
            "shadow: a caster's geometry is not page-addressable; it casts no shadow"
        );
    }
}

/// The opaque casters' reuse key (`transmit::PlanKey`, `None`: rebuild) and
/// the scene's left-out placements, rigid and posed.
type Opaque = (Option<transmit::PlanKey>, [u32; 2]);

/// Whether `caster` draws through a palette.
const fn posed_caster(caster: &ShadowCaster<'_>) -> bool {
    caster.posed.is_some()
}

impl ShadowMap {
    /// Records the caster pass: `terrain`'s patches and `casters`, culled
    /// against the box. Must be recorded **outside** a render pass and before
    /// the receivers draw. A no-op without a fitted box.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for any pipeline, descriptor or recording
    /// failure.
    pub fn record(
        &mut self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        terrain: Option<&TerrainScene>,
        casters: &[ShadowCaster<'_>],
    ) -> Result<ShadowStats, RenderError> {
        let passes = self.cascade_passes();
        let takers: Vec<Takers> = casters
            .iter()
            .map(|caster| {
                let (min, max) = caster.bounds;
                let boxed = WideBox::of(min, max);
                let takes = |pass: &&CascadePass| !caster.cullable || pass.test.keeps(&boxed);
                (passes.iter().filter(takes)).fold(0, |bits, pass| bits | pass.taker)
            })
            .collect();
        // Counted here: what no box takes is no pass's to count.
        let nowhere = takers.iter().map(|&taken| u32::from(taken == 0)).sum();
        let culled = [nowhere, 0];
        self.record_with(
            builder,
            terrain,
            ((casters, &takers), (None, culled)),
            (&[], None),
            None,
        )
    }

    /// [`ShadowMap::record`] with the `translucent` casters,
    /// which write the transmittance map (when this map has one) rather than
    /// depth. With `reuse`, the rigid ones' per-cascade lists are kept under
    /// it (`transmit::PlanKey`), and a later frame with the same key may hand
    /// over only the posed groups. `gpu` stamps each cascade's pass and the transmit pass
    /// (`EDEN_FRAME_TIMING`, [`CASCADE_STAMPS`]).
    ///
    /// # Errors
    ///
    /// As [`ShadowMap::record`].
    pub(super) fn record_with(
        &mut self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        terrain: Option<&TerrainScene>,
        (casters, opaque): (TakenCasters<'_>, Opaque),
        (translucent, reuse): (&[TranslucentGroup<'_>], Option<transmit::PlanKey>),
        gpu: Option<&GpuTimer>,
    ) -> Result<ShadowStats, RenderError> {
        if self.frame.is_none() || self.cascades.is_empty() {
            return Ok(ShadowStats::default());
        }
        let mut passes = self.cascade_passes();
        if let Some(last) = passes.last_mut() {
            last.kept = self.far_kept;
        }
        let translucent = if self.transmit.is_some() {
            translucent
        } else {
            &[]
        };
        let (stats, transmitted) = self.record_passes(
            builder,
            &passes,
            terrain,
            ((casters, opaque), (translucent, reuse)),
            |pass: &CascadePass, (min, max)| pass.test.keeps(&WideBox::of(min, max)),
            gpu.map(|gpu| (gpu, &CASCADE_STAMPS[..])),
        )?;
        if self.keep_far && !self.far_kept {
            let last = self.cascades.last().copied();
            self.far_drawn = last.map(|cascade| (std::time::Instant::now(), cascade));
        }
        let mut uniform = ShadowUniform::active(&self.cascades, self.view, &self.settings);
        // `× 1.0` while no overcast is set, and `params2.w`
        // left 0 (read as one texel) unless the taps spread.
        uniform.params[3] *= self.weather.strength_scale;
        if self.weather.pcf_spacing > 1.0 {
            uniform.params2[3] = self.weather.pcf_spacing;
        }
        if let Some([least, spread]) = self.soft {
            uniform.origin_mode[0] = least;
            uniform.origin_mode[1] = spread;
        }
        uniform.set_contact(self.contact_frame.as_ref());
        if transmitted > 0 {
            uniform.params2[2] = TRANSMIT_COLOURED;
        }
        self.write_uniform(&uniform)?;
        Ok(stats)
    }

    /// Records `casters` (and `terrain`) into this map, one render pass per
    /// pass, pass `c` into layer `c`, each drawing the terrain patches whose
    /// world box `visible` keeps and the casters it takes; then the
    /// `translucent` casters into the map. A caster none of the `passes`
    /// takes is another map's, and not counted. Returns the
    /// stats and the translucent draws recorded.
    ///
    /// With `opaque`'s key, the rigid casters' indirect lists are kept under
    /// it when every one of them went indirect; a frame repeating it hands
    /// over only the posed casters (`Indirect::kept_counts`). With `stamps`,
    /// each pass ends at its label, then the transmit pass (`EDEN_FRAME_TIMING`).
    #[allow(
        clippy::too_many_lines,
        clippy::type_complexity,
        reason = "one recording pass over every cascade; its inputs are named in the docs"
    )]
    fn record_passes(
        &mut self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        passes: &[CascadePass],
        terrain: Option<&TerrainScene>,
        (((casters, takers), (opaque_key, scene_culled)), (translucent, reuse)): (
            (TakenCasters<'_>, Opaque),
            (&[TranslucentGroup<'_>], Option<transmit::PlanKey>),
        ),
        visible: impl Fn(&CascadePass, ([f32; 3], [f32; 3])) -> bool,
        stamps: Option<(&GpuTimer, &[&'static str])>,
    ) -> Result<(ShadowStats, u32), RenderError> {
        let kind = self.kind();
        let kept = opaque_key
            .as_ref()
            .and_then(|key| self.indirect.as_ref()?.kept_counts(key));
        let mut stats = ShadowStats::default();
        // Each cascade's casters (its own box, a per-slice cull), and
        // their union: the indirect records are uploaded ONCE for the
        // frame, so no cascade's upload overwrites another's.
        let (seen, union) = cascade_lists(passes, (casters, takers));
        // Of a box here, whether or not the pass then takes it.
        let ours = passes.iter().fold(0, |bits, pass| bits | pass.taker);
        let is_ours = |at: usize| takers.get(at).is_some_and(|taken| taken & ours != 0);
        let gathered = (0..casters.len()).filter(|&at| is_ours(at)).count();
        stats.culled = u32::try_from(gathered.saturating_sub(union.len())).unwrap_or(u32::MAX);
        let union_refs: Vec<&ShadowCaster<'_>> =
            union.iter().filter_map(|&at| casters.get(at)).collect();
        // The buffer the posed casters' palettes are in, the translucent
        // groups' too.
        let palettes = union_refs
            .iter()
            .copied()
            .chain(translucent.iter().map(|group| &group.caster))
            .map(|caster| caster.posed.map(|posed| posed.window));
        if let Some(rows) = crate::mesh::palette::shared_rows(palettes)? {
            self.posed_rows = Some(rows.clone());
        }
        let window = |caster: &ShadowCaster<'_>| caster.posed.map(|posed| posed.window.unbiased());
        // The posed translucent groups' placements go
        // through the indirect records and palette too: one entry per group,
        // and per pass one per placement it keeps (scene order).
        let mut tr_batch = Vec::new();
        let mut tr_coloured = Vec::new();
        let mut tr_per_pass: Vec<Vec<usize>> = vec![Vec::new(); passes.len()];
        for group in translucent {
            let (Some(window), Some(geometry)) = (
                window(&group.caster),
                indirect::geometry(&group.caster).filter(|_| group.caster.cutout.is_some()),
            ) else {
                continue;
            };
            for (pass, list) in passes.iter().zip(tr_per_pass.iter_mut()) {
                let kept = group
                    .places
                    .iter()
                    .filter(|&&(_, bounds)| transmit::keeps(pass, &group.caster, bounds));
                list.extend(kept.map(|_| tr_batch.len()));
            }
            tr_batch.push((&group.caster, geometry, Some(window)));
            tr_coloured.push(group.coloured);
        }
        // Rigid and posed casters go indirect (there is no
        // per-caster path; a caster whose geometry is not
        // page-addressable is refused, once, and casts nothing).
        let mut window_of: Vec<indirect::Window> = vec![None; casters.len()];
        let mut batch_at: Vec<Option<usize>> = vec![None; casters.len()];
        let mut batch = Vec::new();
        for (&at, caster) in union.iter().zip(&union_refs) {
            let window = window(caster);
            if let Some(slot) = window_of.get_mut(at) {
                *slot = window;
            }
            let Some(geometry) = indirect::geometry(caster) else {
                refuse_caster(caster);
                continue;
            };
            if let Some(slot) = batch_at.get_mut(at) {
                *slot = Some(batch.len());
            }
            batch.push((*caster, geometry, window));
        }
        let mut runs = None;
        if let Some(indirect) = self.indirect.as_mut() {
            let per_pass: Vec<Vec<usize>> = seen
                .iter()
                .map(|list| {
                    list.iter()
                        .filter_map(|&at| batch_at.get(at).copied().flatten())
                        .collect()
                })
                .collect();
            let target = indirect::Target {
                device: &self.device,
                subpass: &self.subpass,
                settings: &self.settings,
                kind,
            };
            // A frame repeating the key hands over the posed ones alone.
            let rigid = |at: &usize| window_of.get(*at).copied().flatten().is_none();
            let keep = opaque_key.map(|key| {
                let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
                let casters_now = union.iter().filter(|at| rigid(at));
                let cutouts = casters_now
                    .clone()
                    .filter(|&&at| casters.get(at).is_some_and(|c| c.cutout.is_some()))
                    .count();
                let culled = casters
                    .iter()
                    .enumerate()
                    .filter(|&(at, caster)| {
                        is_ours(at) && !posed_caster(caster) && union.binary_search(&at).is_err()
                    })
                    .count();
                let counts = [
                    count(casters_now.count()),
                    count(cutouts),
                    count(culled).saturating_add(scene_culled[0]),
                ];
                (key, counts)
            });
            let trans = (&tr_batch[..], &tr_coloured[..], &tr_per_pass[..]);
            runs = indirect.prepare(
                &target,
                (&batch, trans),
                (passes, &per_pass),
                (&mut stats, keep),
            )?;
        }
        let gpu = stamps.map(|(gpu, _)| gpu);
        let labels = stamps.map_or(&[][..], |(_, labels)| labels);
        for (c, pass) in passes.iter().enumerate() {
            if pass.kept {
                begin_cascade(builder, pass)?;
                continue;
            }
            let framebuffer = self
                .framebuffers
                .get(c)
                .or_else(|| self.framebuffers.first())
                .ok_or(RenderError::Vulkan {
                    context: "begin a shadow pass",
                    source: "the map has no framebuffer".into(),
                })?;
            // A cascade whose casters all draw indirect records
            // into an untracked secondary (its runs and the terrain).
            let secondary =
                self.indirect.as_ref().is_some_and(|held| !held.direct()) && runs.is_some();
            builder
                .begin_render_pass(
                    RenderPassBeginInfo {
                        clear_values: self
                            .normals
                            .iter()
                            .map(|_| Some(ClearValue::Float([0.0; 4])))
                            .chain(std::iter::once(Some(ClearValue::Depth(1.0))))
                            .collect(),
                        // Receivers read no texel outside the viewport.
                        render_area_extent: TexelRect::of_viewport(&pass.viewport)
                            .map_or(framebuffer.extent(), TexelRect::extent),
                        ..RenderPassBeginInfo::framebuffer(Arc::clone(framebuffer))
                    },
                    SubpassBeginInfo {
                        contents: if secondary {
                            SubpassContents::SecondaryCommandBuffers
                        } else {
                            SubpassContents::Inline
                        },
                        ..SubpassBeginInfo::default()
                    },
                )
                .map_err(RenderError::vulkan("begin the shadow pass"))?;
            if secondary {
                let mut rec = crate::untracked::Recorder::new(
                    &self.device,
                    &self.subpass,
                    pass.viewport.clone(),
                )?;
                rec.set_depth_bias(pass.bias[0], 0.0, pass.bias[1])?;
                if let (Some(indirect), Some(runs)) = (self.indirect.as_mut(), runs.as_ref()) {
                    let target = indirect::Target {
                        device: &self.device,
                        subpass: &self.subpass,
                        settings: &self.settings,
                        kind,
                    };
                    let rows = self.posed_rows.as_ref();
                    indirect.record_pass_untracked(
                        &target,
                        &mut rec,
                        (&batch, rows),
                        c,
                        runs,
                        &mut stats,
                    )?;
                }
                if let Some(terrain) = terrain {
                    let drawn =
                        self.record_terrain_untracked(&mut rec, &pass.frame, terrain, |bounds| {
                            visible(pass, bounds)
                        })?;
                    stats.terrain_patches = stats.terrain_patches.saturating_add(drawn);
                }
                if rec.draws() > 0 {
                    builder
                        .execute_commands(rec.finish()?)
                        .map_err(RenderError::vulkan("execute a cascade's untracked casters"))?;
                }
                builder
                    .end_render_pass(SubpassEndInfo::default())
                    .map_err(RenderError::vulkan("end the shadow pass"))?;
                // The primary keeps the cascade's viewport and bias as its
                // inline twin leaves them: later passes (the contact march)
                // read that dynamic state, and executing a secondary resets
                // it. Set after the pass: a subpass of secondary contents
                // takes nothing but `execute_commands`.
                begin_cascade(builder, pass)?;
                if let (Some(gpu), Some(label)) = (gpu, labels.get(c)) {
                    gpu.stamp(builder, label)?;
                }
                continue;
            }
            if let (Some(indirect), Some(runs)) = (self.indirect.as_mut(), runs.as_ref()) {
                let target = indirect::Target {
                    device: &self.device,
                    subpass: &self.subpass,
                    settings: &self.settings,
                    kind,
                };
                let rows = self.posed_rows.as_ref();
                indirect.record_pass(
                    &target,
                    builder,
                    (&batch, rows),
                    (c, pass),
                    runs,
                    &mut stats,
                )?;
            }
            begin_cascade(builder, pass)?;
            if let Some(terrain) = terrain {
                let drawn = self.record_terrain(builder, &pass.frame, terrain, |bounds| {
                    visible(pass, bounds)
                })?;
                stats.terrain_patches = stats.terrain_patches.saturating_add(drawn);
            }
            builder
                .end_render_pass(SubpassEndInfo::default())
                .map_err(RenderError::vulkan("end the shadow pass"))?;
            if let (Some(gpu), Some(label)) = (gpu, labels.get(c)) {
                gpu.stamp(builder, label)?;
            }
        }
        count_casters(&mut stats, &union_refs, &union, &window_of);
        // The scene's left-out placements, and on a repeated frame the kept
        // rigid share (its casters, cut-outs and culled, scene's included).
        let [rigid_culled, posed_culled] = scene_culled;
        let [kept_casters, kept_cutouts, kept_culled] = kept.unwrap_or([0, 0, rigid_culled]);
        stats.casters = stats.casters.saturating_add(kept_casters);
        stats.cutouts = stats.cutouts.saturating_add(kept_cutouts);
        stats.culled = stats
            .culled
            .saturating_add(kept_culled)
            .saturating_add(posed_culled);

        let posed = match (self.indirect.as_mut(), runs.as_ref()) {
            (Some(indirect), Some(runs)) => Some((indirect, runs, self.posed_rows.as_ref())),
            _ => None,
        };
        let transmitted = match self.transmit.as_mut() {
            Some(transmit) => {
                transmit.record(&self.device, builder, (passes, translucent, reuse), posed)?
            }
            None => 0,
        };
        crate::gpu_timing::stamp(gpu, builder, "shadow transmit")?;
        Ok((stats, transmitted))
    }

    /// Records `casters` and `terrain` into this map with one externally
    /// fitted `frame` over `extent` texels, no bias, keeping the patches
    /// whose world box `visible` keeps: the camera depth prepass, which takes
    /// the `casters` gathered as [`IN_VIEW`]. Under a `key` the rigid
    /// casters' plan is kept as the cascades' is ([`ShadowMap::record_passes`]).
    pub(super) fn record_view(
        &mut self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        frame: &ShadowFrame,
        extent: [u32; 2],
        terrain: Option<&TerrainScene>,
        (casters, key): (TakenCasters<'_>, Option<transmit::PlanKey>),
        visible: impl Fn(([f32; 3], [f32; 3])) -> bool,
    ) -> Result<ShadowStats, RenderError> {
        let pass = CascadePass {
            agents: true,
            kept: false,
            frame: *frame,
            test: FrameTest::of(frame),
            viewport: Viewport {
                offset: [0.0, 0.0],
                extent: [extent_f32(extent[0]), extent_f32(extent[1])],
                depth_range: 0.0..=1.0,
            },
            bias: [0.0, 0.0],
            taker: IN_VIEW,
        };
        self.record_passes(
            builder,
            &[pass],
            terrain,
            ((casters, (key, [0, 0])), (&[], None)),
            |_: &CascadePass, bounds| visible(bounds),
            None,
        )
        .map(|(stats, _)| stats)
    }

    /// This frame's cascades as recording passes: box, layer viewport, bias.
    pub(super) fn cascade_passes(&self) -> Vec<CascadePass> {
        let format = self
            .subpass
            .render_pass()
            .attachments()
            .last()
            .map_or(Format::D32_SFLOAT, |attachment| attachment.format);
        // A slice starts at its predecessor's blend band. The caller's own
        // reach is not measured from the camera: its agents were tested one by
        // one, and one near may shade far off under a low sun.
        let cut = agent_cut().filter(|_| self.reach.is_none());
        let nears: Vec<f32> = std::iter::once(0.0)
            .chain(self.cascades.iter().map(|cascade| cascade.band))
            .collect();
        self.cascades
            .iter()
            .zip(nears)
            .enumerate()
            .map(|(c, (cascade, near))| {
                // Its own side (half for a far cascade).
                let size = extent_f32(self.settings.cascade_size(c).max(1));
                // Its own layer, from the origin (`framebuffers`).
                CascadePass {
                    agents: cut.is_none_or(|cut| near <= cut),
                    kept: false,
                    frame: cascade.frame,
                    test: FrameTest::of(&cascade.frame),
                    viewport: Viewport {
                        offset: [0.0, 0.0],
                        extent: [size, size],
                        depth_range: 0.0..=1.0,
                    },
                    bias: [
                        caster_constant_bias(format, self.settings.depth_bias * cascade.bias_scale),
                        self.settings.slope_bias,
                    ],
                    taker: box_bit(c),
                }
            })
            .collect()
    }

    /// The terrain's patches whose world box `visible` keeps: world
    /// positions, the receiver's own expression.
    fn record_terrain(
        &mut self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        frame: &ShadowFrame,
        terrain: &TerrainScene,
        visible: impl Fn(([f32; 3], [f32; 3])) -> bool,
    ) -> Result<u32, RenderError> {
        let key = terrain_key(self.kind());
        // Still building on a worker: the terrain casts from the next frame.
        let Some(pipeline) = self.pipeline(key)? else {
            return Ok(0);
        };
        builder
            .bind_pipeline_graphics(Arc::clone(&pipeline))
            .map_err(RenderError::vulkan("bind the terrain caster"))?;
        let (mvp, offset) = (
            frame.view_proj,
            [frame.origin[0], frame.origin[1], frame.origin[2], 0.0],
        );
        if self.normals.is_some() {
            builder.push_constants(
                Arc::clone(pipeline.layout()),
                0,
                NrmPush {
                    mvp,
                    offset,
                    cutout: [0.0; 4],
                    rot: NO_ROTATION,
                },
            )
        } else {
            builder.push_constants(
                Arc::clone(pipeline.layout()),
                0,
                CasterPush {
                    mvp,
                    offset,
                    cutout: [0.0; 4],
                },
            )
        }
        .map_err(RenderError::vulkan("push the terrain caster"))?;
        let mut drawn = 0_u32;
        // Per cascade, a chunk the light box does not overlap casts
        // nothing; the prepass keeps the camera's chunks.
        for (vertices, indices, count, _) in terrain
            .caster_patches()
            .filter(|&(_, _, _, bounds)| visible(bounds))
        {
            builder
                .bind_vertex_buffers(0, vertices.clone())
                .map_err(RenderError::vulkan("bind a terrain caster patch"))?
                .bind_index_buffer(indices.clone())
                .map_err(RenderError::vulkan("bind a terrain caster index"))?;
            // SAFETY: the patch's index count came from the same upload as its
            // buffers, so every index is inside the vertex buffer.
            unsafe { builder.draw_indexed(count, 1, 0, 0, 0) }
                .map_err(RenderError::vulkan("record a terrain caster"))?;
            drawn = drawn.saturating_add(1);
        }
        Ok(drawn)
    }

    /// [`ShadowMap::record_terrain`] into an untracked
    /// secondary: the same pipeline, push block and patches in the same
    /// order (load-time buffers, `crate::untracked` I4).
    fn record_terrain_untracked(
        &mut self,
        rec: &mut crate::untracked::Recorder,
        frame: &ShadowFrame,
        terrain: &TerrainScene,
        visible: impl Fn(([f32; 3], [f32; 3])) -> bool,
    ) -> Result<u32, RenderError> {
        let key = terrain_key(self.kind());
        let Some(pipeline) = self.pipeline(key)? else {
            return Ok(0);
        };
        let layout = Arc::clone(pipeline.layout());
        let (mvp, offset) = (
            frame.view_proj,
            [frame.origin[0], frame.origin[1], frame.origin[2], 0.0],
        );
        let nrm = NrmPush {
            mvp,
            offset,
            cutout: [0.0; 4],
            rot: NO_ROTATION,
        };
        let plain = CasterPush {
            mvp,
            offset,
            cutout: [0.0; 4],
        };
        let mut drawn = 0_u32;
        for (vertices, indices, count, _) in terrain
            .caster_patches()
            .filter(|&(_, _, _, bounds)| visible(bounds))
        {
            // As `record_terrain`'s SAFETY argument: the patch's index count
            // came from the same upload as its buffers.
            if self.normals.is_some() {
                rec.draw_sets(&crate::untracked::SetsDraw {
                    pipeline: &pipeline,
                    layout: &layout,
                    sets: &[],
                    vertices,
                    indices,
                    index_count: count,
                    push: &nrm,
                })?;
            } else {
                rec.draw_sets(&crate::untracked::SetsDraw {
                    pipeline: &pipeline,
                    layout: &layout,
                    sets: &[],
                    vertices,
                    indices,
                    index_count: count,
                    push: &plain,
                })?;
            }
            drawn = drawn.saturating_add(1);
        }
        Ok(drawn)
    }
}
