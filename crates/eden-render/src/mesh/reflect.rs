//! A second camera's record in the same command buffer: the water
//! reflection's target, which re-draws the props from the mirrored camera
//! before the main pass.
//!
//! **Why a spare and not a second call.** One [`MeshPass::record`] is one
//! camera: it writes the camera uniform, the packed palettes, the stage table,
//! and the lamp words on the host before anything is submitted, so a second record
//! into the same command buffer would leave the first reading the second's.
//! [`ReflectSpare`] is a second copy of exactly those buffers and the
//! descriptor sets built over them; [`MeshPass::record_reflection`] swaps it in
//! for the call and back out, so the main record that follows writes its own.

use std::sync::Arc;

use vulkano::{
    buffer::Subbuffer,
    command_buffer::{AutoCommandBufferBuilder, PrimaryAutoCommandBuffer},
    descriptor_set::DescriptorSet,
};

use super::{
    AIR_FOG_OFF, CameraUniform, IDENTITY_MAT4, IDENTITY_VIEW_ROWS, MeshDraw, MeshPass, NO_FOG,
    NO_LIGHTS, legacy_record, palette_buffer, stage_buffer, uniform_buffer,
};
use crate::{camera::Camera, error::RenderError};

/// The per-record buffers and sets of a [`MeshPass`] for the reflection's
/// camera.
#[derive(Debug)]
pub(crate) struct ReflectSpare {
    camera_buffer: Subbuffer<CameraUniform>,
    palette_buffer: Subbuffer<[[f32; 4]]>,
    palette_set: Arc<DescriptorSet>,
    /// The `MeshPass::shared_set_one` its set 1 was last built over. A set
    /// rebuilt every frame was a new handle every frame, so the reflection's
    /// kept untracked runs were never reused.
    shared_set_one: Option<u64>,
    stage_buffer: Subbuffer<[[u32; 4]]>,
    light_words: Subbuffer<[[u32; 4]]>,
    /// The bindless record's set 0 and buffers, built on
    /// the first bindless record through this spare.
    bindless: Option<super::bindless::BindlessSpare>,
    /// The bindless record's kept untracked runs (`crate::untracked::Reuse`),
    /// apart from the main record's.
    reuse: crate::untracked::Reuse,
}

impl MeshPass {
    /// Records `draws` from `camera` into a render pass the caller has begun
    /// (the water reflection's target), through `spare`'s buffers: the main
    /// pass's camera, palettes, stage table and lamp words are left as they
    /// were. `splices` and `live` (the scene's live atlases) as
    /// [`MeshPass::record_bindless_spliced`] takes them: the bindless record
    /// (the classic one is gone).
    /// Returns the draws recorded.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for an allocation, pipeline or recording
    /// failure.
    pub(crate) fn record_reflection(
        &mut self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        (extent, camera): ([u32; 2], &Camera),
        (draws, live): (&[MeshDraw<'_>], &[super::AtlasId]),
        (splices, spare, phase): (
            &mut [crate::world_order::Splice<'_>],
            &mut Option<ReflectSpare>,
            Option<&mut (dyn crate::oit::OitPhase + '_)>,
        ),
    ) -> Result<usize, RenderError> {
        if spare.is_none() {
            *spare = Some(self.reflect_spare()?);
        }
        let Some(spare) = spare.as_mut() else {
            return Ok(0);
        };
        let instances = vec![None; draws.len()];
        // The main state first, over the main camera: the spare's set 0 is
        // built below over the spare's.
        self.bindless_ready()?;
        // The froxel fog lies along the main camera's rays, not this one's.
        let volume = std::mem::take(&mut self.air_volume.at);
        self.swap_reflect(spare);
        let swapped = self.swap_bindless_spare(&mut spare.bindless);
        let seen = &mut spare.shared_set_one;
        let recorded = swapped.and_then(|()| {
            self.reflect_ready(seen)?;
            self.record_bindless_spliced(
                builder,
                (extent, camera),
                (draws, &instances),
                live.iter().copied(),
                (splices, phase),
            )
            .map(|()| self.stats.recorded)
        });
        let back = self.swap_bindless_spare(&mut spare.bindless);
        self.swap_reflect(spare);
        self.air_volume.at = volume;
        back.and(recorded)
    }

    /// [`MeshPass::record_reflection`] of what glows, from the main camera:
    /// with `lit` in that subpass, by the pipelines' twins for it
    /// ([`crate::glow::lit_subpass`]).
    ///
    /// # Errors
    ///
    /// As [`MeshPass::record_reflection`].
    pub(crate) fn record_glow(
        &mut self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        view: ([u32; 2], &Camera),
        draws: (&[MeshDraw<'_>], &[super::AtlasId]),
        (spare, lit): (
            &mut Option<ReflectSpare>,
            Option<&vulkano::render_pass::Subpass>,
        ),
    ) -> Result<usize, RenderError> {
        self.glow = lit.cloned();
        let recorded = self.record_reflection(builder, view, draws, (&mut [], spare, None));
        self.glow = None;
        recorded
    }

    /// A fresh spare: buffers at their constructor sizes.
    fn reflect_spare(&self) -> Result<ReflectSpare, RenderError> {
        let camera_buffer = uniform_buffer(
            &self.device,
            CameraUniform {
                view_proj: IDENTITY_MAT4,
                fog_params: NO_FOG,
                fog_colour: [0.0; 4],
                view_rows: IDENTITY_VIEW_ROWS,
                sway: [0.0; 4],
                air: AIR_FOG_OFF,
                air_volume: [0.0; 4],
            },
            "reflection camera",
        )?;
        let palette_buffer = palette_buffer(&self.device, &[[0.0; 4]])?;
        let light_words = stage_buffer(&self.device, &[NO_LIGHTS])?;
        let stage_table = stage_buffer(&self.device, &legacy_record(self.stage_clamp))?;
        let palette_set = super::palette_descriptor_set(
            &self.device,
            &self.layout,
            (&palette_buffer, &stage_table),
            (&self.map_lights, &light_words),
            (&self.shadow, &self.cluster, &self.device.no_air_volume()?),
        )?;
        Ok(ReflectSpare {
            camera_buffer,
            palette_buffer,
            palette_set,
            shared_set_one: None,
            stage_buffer: stage_table,
            light_words,
            bindless: None,
            reuse: crate::untracked::Reuse::default(),
        })
    }

    /// Exchanges this pass's per-record state with `spare`'s. Twice is the
    /// identity.
    fn swap_reflect(&mut self, spare: &mut ReflectSpare) {
        std::mem::swap(&mut self.camera_buffer, &mut spare.camera_buffer);
        std::mem::swap(&mut self.palette_buffer, &mut spare.palette_buffer);
        std::mem::swap(&mut self.palette_set, &mut spare.palette_set);
        std::mem::swap(&mut self.stage_buffer, &mut spare.stage_buffer);
        std::mem::swap(&mut self.light_words, &mut spare.light_words);
        std::mem::swap(&mut self.reuse, &mut spare.reuse);
    }

    /// With the spare swapped in: catches it up with what the main state
    /// gained since its last use -- set 1 over the map lamps, shadow and
    /// cluster light now bound, when they changed since `seen`, and the map's
    /// haze in the camera uniform ([`MeshPass::set_fog`] writes the main
    /// buffer only). The spare's own buffers rebuild its set 1 as they grow.
    fn reflect_ready(&mut self, seen: &mut Option<u64>) -> Result<(), RenderError> {
        if *seen != Some(self.shared_set_one) {
            self.rebuild_set_one()?;
            *seen = Some(self.shared_set_one);
        }
        let fog = self.fog;
        // Behind the frame gate.
        self.device.frame_gate().write_with(
            &self.camera_buffer,
            "write the reflection camera uniform",
            move |held| {
                held.fog_params = fog.0;
                held.fog_colour = fog.1;
            },
        )
    }
}
