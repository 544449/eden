//! **The air's
//! fog**. It is one full-screen pass that reads the depth of
//! the camera prepass ([`crate::shadow`]'s contact prepass,
//! drawn before the main pass). It never splits the scene pass and copies no
//! depth of its own.
//!
//! **Where it is recorded: after every band and the
//! OIT composite**, before the markers and the post pass. An earlier order,
//! after the opaque bands and the sky and before the translucents, was built
//! and dropped: the blended grass cards, drawn after the fog, stood unfogged
//! and bright over a white meadow. In this order a translucent pixel is fogged
//! by the depth behind it. That is close for ground-hugging cards. It overfogs
//! a translucent far in front of its background, such as a portal's glow or a
//! raindrop against the sky.
//!
//! **Per-vertex analytic fog,
//! back at the end of the opaque group**, a splice after the sky bracket
//! (`world_order::fog_splice`), over the prepass alone; and every draw after
//! it fogs itself at its own point, as the client fogs each draw: the mesh, particle and
//! translated vertex stages take `(T, glow)` from `air_fog.glsl`
//! (`FogPass::air_terms`), the water and the shore per pixel. The grass
//! cards that sank the first early order now fog themselves.
//!
//! **Removed with that order:** the late order's
//! scene-depth reads that fogged a blended part that writes depth at its own
//! depth: the OIT pair's depth copy, the pair layer and
//! a MSAA world's own depth copy (`fog_ms` / `fog_apply_ms`). At
//! the end of the opaque group the prepass is the right depth, and those parts
//! now fog themselves.
//! Per pixel, `fog.frag` rebuilds the point and integrates an exponential
//! height fog between it and the eye, analytically. The density is varied by a
//! wind-scrolled 3-D noise, the colour is the condition's over the zone haze,
//! and the light is the zone's key light, dimmed.
//!
//! **The froxel apply.** While the terms ask for the volume
//! ([`FogTerms::volumetric`]) and the device holds it ([`crate::fog::volume`]),
//! the same place draws `fog_apply.frag` instead: one trilinear tap of the
//! integrated volume at the pixel's column and depth slice, blended
//! `dst·T + S`. Otherwise `fog.frag` draws, exactly as before.
//!
//! **Off is free and 0 px.** No pass exists until a host is handed
//! [`FogTerms`]. With none, the hosts record nothing more.
//!
//! **No prepass, no fog.** Without the prepass the pass does not draw (its
//! camera and extent rebuild the point from either depth). Where the contact
//! pass draws none (shadow mode Baked or Off, `EDEN_CONTACT=0`, no sun) the fog
//! has its own (`shadow::frame`).
//!
//! Eden-original (the client has no weather; GWToolbox's is a billboard
//! band, `weather::band`).
//!
//! # The fog's parts
//!
//! [`volume`] is the froxel volume: its grid, its depth slices and its inject.

pub mod volume;

use std::sync::Arc;

use vulkano::{
    buffer::{BufferContents, BufferUsage, Subbuffer},
    command_buffer::AutoCommandBufferBuilder,
    descriptor_set::{DescriptorSet, WriteDescriptorSet},
    image::{sampler::Sampler, view::ImageView},
    pipeline::{
        DynamicState, PipelineBindPoint, PipelineLayout, PipelineShaderStageCreateInfo,
        graphics::{
            GraphicsPipelineCreateInfo,
            color_blend::{
                AttachmentBlend, BlendFactor, BlendOp, ColorBlendAttachmentState, ColorBlendState,
            },
            depth_stencil::DepthStencilState,
            input_assembly::InputAssemblyState,
            rasterization::{CullMode, RasterizationState},
            vertex_input::VertexInputState,
            viewport::{Viewport, ViewportState},
        },
    },
    render_pass::Subpass,
};

use crate::{
    antialias::WorldPipeline, device::RenderDevice, error::RenderError, light::TerrainEnv,
    terrain::pass::CameraRelative,
};

/// A sky pixel's ray, world units: the fog a pixel with no prepass surface
/// sees (`untuned`).
pub const SKY_DISTANCE: f32 = 12_000.0;
/// The noise's feature size, world units (`untuned`).
pub const NOISE_SCALE: f32 = 420.0;

/// The weather's fog this frame, renderer-neutral.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FogTerms {
    /// The extinction at the base height, per world unit (`3 / visibility`).
    pub density: f32,
    /// The height over which the density falls by `e`, world units.
    pub falloff: f32,
    /// The base's world `z` (the game's up is `-Z`): the ground about the focus.
    pub base_z: f32,
    /// The condition's colour, RGB `0..=1`.
    pub tint: [f32; 3],
    /// How much of `tint` over the zone haze, `0..=1`.
    pub tint_mix: f32,
    /// How much the noise varies the density, `0..=1`.
    pub noise: f32,
    /// The noise's drift, world units a second, `x, y`.
    pub wind: [f32; 2],
    /// Shared wind: the wind's travel, seconds of drift with the gusts
    /// integrated (`eden_client::weather::wind::SharedWind::travel`; still
    /// on a held shot). Both fogs scroll their noise by `wind` × it, carried
    /// from frame to frame ([`crate::fog::volume::FogDrift`]).
    pub time: f32,
    /// How much of the key light reaches the fog, `0..=1`.
    pub sun: f32,
    /// The key light's share of the froxel volume's light, `0..=1`
    /// (the volume only; the analytic pass reads [`FogTerms::sun`]).
    pub volume_sun: f32,
    /// The wind's strength, `0..=1` (`sin(tilt)` × intensity): how
    /// fast the volume's billows drift (the volume only; the analytic pass
    /// drifts at [`FogTerms::wind`]).
    pub wind_strength: f32,
    /// Held as a froxel volume ([`crate::fog::volume`]) where the
    /// device can; else, and when `false`, the analytic integral.
    pub volumetric: bool,
    /// The froxel billows' warp, world units (the volume
    /// only; `eden_client::weather::air::Air::billow_warp`).
    pub billow_warp: f32,
    /// Their contrast, 1 as before (the volume only).
    pub billow_contrast: f32,
    /// Their rise, world units a second of [`FogTerms::time`] (the volume
    /// only).
    pub billow_rise: f32,
}

/// `Fog` in `fog.frag`, std140: a `mat4` and seven `vec4`s.
#[derive(Debug, Clone, Copy, PartialEq, BufferContents)]
#[repr(C)]
pub struct FogUniform {
    inv_view_proj: [[f32; 4]; 4],
    eye: [f32; 4],
    size: [f32; 4],
    air: [f32; 4],
    colour: [f32; 4],
    sun_dir: [f32; 4],
    sun: [f32; 4],
    wind: [f32; 4],
}

impl FogUniform {
    /// The block for `terms` over the prepass (`inverse` its clip to
    /// camera-relative world) in a frame of `size` pixels, seen from `camera` in
    /// `env` (its haze and key light).
    #[must_use]
    pub fn new(
        terms: &FogTerms,
        (inverse, size): ([[f32; 4]; 4], [f32; 2]),
        camera: &CameraRelative,
        env: &TerrainEnv,
    ) -> Self {
        let [hr, hg, hb] = crate::light::far_haze(env.fog_colour);
        let t = terms.tint_mix.clamp(0.0, 1.0);
        // The weather fog takes the map fog's colour: the shaders light the colour by
        // `0.7 + 0.3 · colour.w` (`fog.frag`, `fog_inject.comp`), so the
        // haze's part is divided by that level, and a fog at full opacity
        // ends on the zone haze itself (the game's only fog, the map's haze), where
        // the map's own distance fog ends too: no seam at the horizon.
        let level = 0.7 + 0.3 * terms.sun.clamp(0.0, 1.0);
        let colour = [hr, hg, hb]
            .iter()
            .zip(terms.tint)
            .map(|(&h, c)| {
                let h = h / level;
                h + (c - h) * t
            })
            .collect::<Vec<_>>();
        // The shadow fit's rule (`terrain.frag`): the sun's travel turned to
        // point down, and the way to the sun its opposite.
        let [dx, dy, dz, _] = env.sun_direction;
        let travel = if dz < 0.0 {
            [-dx, -dy, -dz]
        } else {
            [dx, dy, dz]
        };
        let len = travel.iter().map(|v| v * v).sum::<f32>().sqrt();
        let to_sun = if len > 0.0 {
            travel.map(|v| -v / len)
        } else {
            [0.0, 0.0, -1.0]
        };
        let [sr, sg, sb, _] = env.sun_colour;
        let [ex, ey, ez] = camera.camera_pos;
        Self {
            inv_view_proj: inverse,
            eye: [ex, ey, ez, SKY_DISTANCE],
            size: [
                size[0],
                size[1],
                1.0 / size[0].max(1.0),
                1.0 / size[1].max(1.0),
            ],
            air: [
                terms.density.max(0.0),
                1.0 / terms.falloff.max(1.0),
                terms.base_z,
                terms.noise.clamp(0.0, 1.0),
            ],
            colour: [
                colour.first().copied().unwrap_or(hr),
                colour.get(1).copied().unwrap_or(hg),
                colour.get(2).copied().unwrap_or(hb),
                terms.sun.clamp(0.0, 1.0),
            ],
            sun_dir: [to_sun[0], to_sun[1], to_sun[2], terms.time],
            sun: [sr, sg, sb, 0.0],
            wind: [terms.wind[0], terms.wind[1], 1.0 / NOISE_SCALE, 0.0],
        }
    }

    /// This block as the world's vertex stages take it
    /// (`air_fog.glsl` `air_vertex`, `mesh::CameraUniform::air`): the eye
    /// with `w` 1 (on), then `air`, `colour`, `sun_dir`, `sun`, `wind`.
    #[must_use]
    pub(crate) const fn air_terms(&self) -> [[f32; 4]; 6] {
        let [x, y, z, _] = self.eye;
        [
            [x, y, z, 1.0],
            self.air,
            self.colour,
            self.sun_dir,
            self.sun,
            self.wind,
        ]
    }

    /// [`Self::air_terms`] for a frame the froxel volume fogs the opaque
    /// world, so the draws that fog themselves take the volume's light (its
    /// lobe toward the sun, unshadowed; `air_fog.glsl` `air_volume_glow`)
    /// rather than the analytic pass's: the eye's `w` is 2 plus the volume's
    /// key light share `volume_sun`, `sun` the fog's light in the sun's hue
    /// (`fog_inject.comp`'s `colour level hue`) and `wind.w` the phase's
    /// normaliser. Without it a grass card in the distance stood out darker
    /// than the volume-fogged ground behind it.
    #[must_use]
    pub(crate) fn air_terms_volume(&self, volume_sun: f32) -> [[f32; 4]; 6] {
        let [x, y, z, _] = self.eye;
        let level = 0.7 + 0.3 * self.colour[3];
        let [sr, sg, sb, _] = self.sun;
        let luma = 0.299 * sr + 0.587 * sg + 0.114 * sb;
        let hue = [sr, sg, sb].map(|c| {
            let full = if luma > 1e-3 {
                (c / luma).clamp(0.0, 2.0)
            } else {
                1.0
            };
            1.0 + (full - 1.0) * crate::fog::volume::SUN_HUE_MIX
        });
        let [cr, cg, cb, _] = self.colour;
        let norm = crate::fog::volume::phase_norm(
            crate::fog::volume::PHASE_G,
            crate::fog::volume::PHASE_ISOTROPIC,
            -self.sun_dir[2],
        );
        let [wx, wy, wz, _] = self.wind;
        [
            [x, y, z, 2.0 + volume_sun.clamp(0.0, 1.0)],
            self.air,
            self.colour,
            self.sun_dir,
            [
                cr * level * hue[0],
                cg * level * hue[1],
                cb * level * hue[2],
                0.0,
            ],
            [wx, wy, wz, norm],
        ]
    }
}

/// The prepass's depth and what rebuilds a point from it: its view and
/// sampler, its clip to camera-relative world, and its extent; and the
/// sun shadow's receiver, which the froxel inject samples.
pub(crate) struct FogDepth {
    pub(crate) view: Arc<ImageView>,
    pub(crate) sampler: Arc<Sampler>,
    pub(crate) inverse: [[f32; 4]; 4],
    /// Its camera-relative world to clip (the froxel volume's
    /// history is reprojected by it the next frame).
    pub(crate) view_proj: [[f32; 4]; 4],
    pub(crate) size: [f32; 2],
    pub(crate) shadow: crate::shadow::receiver::ShadowReceiver,
}

/// The pass for one world subpass, its block and its set.
#[derive(Debug)]
pub struct FogPass {
    pipeline: WorldPipeline,
    layout: Arc<PipelineLayout>,
    uniform: Subbuffer<FogUniform>,
    /// The set and the depth view it was built over.
    set: Option<(Arc<ImageView>, Arc<DescriptorSet>)>,
    device: RenderDevice,
    /// The terms, `None` while off.
    terms: Option<FogTerms>,
    /// The noise offsets carried across frames, `None`
    /// while off.
    drift: Option<crate::fog::volume::FogDrift>,
    /// Whether this frame's [`FogPass::prepare`] found a prepass.
    ready: bool,
    /// The froxel volume, while the terms ask for it.
    volume: Option<crate::fog::volume::FogVolume>,
    /// The device cannot hold the volume; asked once.
    volume_unsupported: bool,
    /// The apply's pipeline and layout (`fog_apply.frag`).
    apply: WorldPipeline,
    apply_layout: Arc<PipelineLayout>,
    /// Its set and the depth and volume views it was built over, while the
    /// volume exists.
    apply_set: Option<(Arc<ImageView>, Arc<ImageView>, Arc<DescriptorSet>)>,
    /// This frame's terms for the draws that fog
    /// themselves ([`FogUniform::air_terms`]), `None` while the pass draws
    /// nothing.
    air: Option<[[f32; 4]; 6]>,
}

/// A fog set over `uniform`, the depth `depth` at binding 1 and (the apply's)
/// the integrated `volume` at binding 2, for set 0 of `layout`.
fn depth_set(
    device: &RenderDevice,
    (layout, uniform): (&Arc<PipelineLayout>, &Subbuffer<FogUniform>),
    (depth, sampler): (&Arc<ImageView>, &Arc<Sampler>),
    volume: Option<(&Arc<ImageView>, &Arc<Sampler>)>,
) -> Result<Arc<DescriptorSet>, RenderError> {
    let set_layout = layout.set_layouts().first().ok_or(RenderError::Vulkan {
        context: "take the fog set layout",
        source: "the fog shader declares no set 0".into(),
    })?;
    let mut writes = vec![
        WriteDescriptorSet::buffer(0, uniform.clone()),
        WriteDescriptorSet::image_view_sampler(1, Arc::clone(depth), Arc::clone(sampler)),
    ];
    if let Some((view, sampler)) = volume {
        writes.push(WriteDescriptorSet::image_view_sampler(
            2,
            Arc::clone(view),
            Arc::clone(sampler),
        ));
    }
    DescriptorSet::new(
        device.descriptor_set_allocator(),
        Arc::clone(set_layout),
        writes,
        [],
    )
    .map_err(RenderError::vulkan("create the fog set"))
}

/// A full-screen pass for `subpass`: `post.vert` and `fragment` (its name and
/// SPIR-V), no depth test, the colour blended `src·source + dst·destination`
/// and the destination's alpha kept.
fn fullscreen(
    device: &RenderDevice,
    subpass: &Subpass,
    (name, spirv): (&'static str, &[u8]),
    (src, dst): (BlendFactor, BlendFactor),
) -> Result<(WorldPipeline, Arc<PipelineLayout>), RenderError> {
    let vk = device.device();
    let vertex = crate::shaders::shader!(vk, "post.vert")?;
    let fragment = crate::shaders::entry_point(vk, name, spirv)?;
    let stages = [
        PipelineShaderStageCreateInfo::new(vertex),
        PipelineShaderStageCreateInfo::new(fragment),
    ];
    let layout = crate::pipeline_util::derived_layout(
        vk,
        &stages,
        [
            "derive the fog pipeline layout",
            "create the fog pipeline layout",
        ],
    )?;
    let pipeline = WorldPipeline::new(
        vk,
        GraphicsPipelineCreateInfo {
            stages: stages.into_iter().collect(),
            vertex_input_state: Some(VertexInputState::new()),
            input_assembly_state: Some(InputAssemblyState::default()),
            viewport_state: Some(ViewportState::default()),
            rasterization_state: Some(RasterizationState {
                cull_mode: CullMode::None,
                ..Default::default()
            }),
            // Depth off: the prepass is the depth.
            depth_stencil_state: Some(DepthStencilState::default()),
            color_blend_state: Some(ColorBlendState::with_attachment_states(
                subpass.num_color_attachments(),
                ColorBlendAttachmentState {
                    blend: Some(AttachmentBlend {
                        src_color_blend_factor: src,
                        dst_color_blend_factor: dst,
                        color_blend_op: BlendOp::Add,
                        src_alpha_blend_factor: BlendFactor::Zero,
                        dst_alpha_blend_factor: BlendFactor::One,
                        alpha_blend_op: BlendOp::Add,
                    }),
                    ..Default::default()
                },
            )),
            dynamic_state: [DynamicState::Viewport].into_iter().collect(),
            subpass: Some(subpass.clone().into()),
            ..GraphicsPipelineCreateInfo::layout(Arc::clone(&layout))
        },
    )
    .map_err(RenderError::vulkan("create the fog pipeline"))?;
    Ok((pipeline, layout))
}

impl FogPass {
    /// Builds the pipeline for `subpass`: the full-screen triangle
    /// (`post.vert`), no depth test, `SRC_ALPHA / INV_SRC_ALPHA` over the
    /// colour and the destination's alpha kept. The apply's
    /// twin, `ONE / SRC_ALPHA`, beside it.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for a shader, layout, pipeline or buffer
    /// failure.
    pub fn new(device: &RenderDevice, subpass: &Subpass) -> Result<Self, RenderError> {
        // Its sets' pools, and its volume's, go with it: made again each
        // time fog starts.
        let device = &device.with_own_descriptor_sets();
        let (pipeline, layout) = fullscreen(
            device,
            subpass,
            ("fog.frag", include_bytes!("../shaders/fog.frag.spv")),
            (BlendFactor::SrcAlpha, BlendFactor::OneMinusSrcAlpha),
        )?;
        let (apply, apply_layout) = fullscreen(
            device,
            subpass,
            (
                "fog_apply.frag",
                include_bytes!("../shaders/fog_apply.frag.spv"),
            ),
            (BlendFactor::One, BlendFactor::SrcAlpha),
        )?;
        let uniform = crate::host_buffer::written_one(
            device.memory_allocator(),
            BufferUsage::UNIFORM_BUFFER,
            FogUniform {
                inv_view_proj: [[0.0; 4]; 4],
                eye: [0.0; 4],
                size: [1.0; 4],
                air: [0.0; 4],
                colour: [0.0; 4],
                sun_dir: [0.0; 4],
                sun: [0.0; 4],
                wind: [0.0; 4],
            },
            "allocate the fog uniform",
        )?;
        Ok(Self {
            pipeline,
            layout,
            uniform,
            set: None,
            device: device.clone(),
            terms: None,
            drift: None,
            ready: false,
            volume: None,
            volume_unsupported: false,
            apply,
            apply_layout,
            apply_set: None,
            air: None,
        })
    }

    /// The same pass for another world subpass (an anti-aliasing change).
    ///
    /// # Errors
    ///
    /// As [`FogPass::new`].
    pub fn set_subpass(&mut self, subpass: &Subpass) -> Result<(), RenderError> {
        self.pipeline = self
            .pipeline
            .rebuilt(subpass)
            .map_err(RenderError::vulkan("rebuild the fog pipeline"))?;
        self.apply = self
            .apply
            .rebuilt(subpass)
            .map_err(RenderError::vulkan("rebuild the fog apply pipeline"))?;
        Ok(())
    }

    /// This frame's terms (`None`: the pass draws nothing). The
    /// noise offsets move on by the terms' travel since the
    /// last terms ([`crate::fog::volume::FogDrift`]).
    pub fn set_terms(&mut self, terms: Option<FogTerms>) {
        self.drift = terms.as_ref().map(|t| {
            self.drift
                .map_or_else(|| crate::fog::volume::FogDrift::settled(t), |d| d.next(t))
        });
        self.terms = terms;
    }

    /// This frame's terms for the draws after the apply
    /// ([`FogUniform::air_terms`]); `None` while the pass draws nothing.
    pub(crate) const fn air_terms(&self) -> Option<[[f32; 4]; 6]> {
        self.air
    }

    /// The froxel volume those draws read in a picture of `frame` pixels;
    /// `None` while it does not draw.
    pub(crate) fn air_volume(&self, frame: [u32; 2]) -> Option<volume::AirVolume> {
        let held = self.volume.as_ref().filter(|_| self.ready)?;
        Some(volume::AirVolume {
            view: Arc::clone(held.integrated()),
            sampler: Arc::clone(held.sampler()),
            at: volume::air_volume_at(frame),
        })
    }

    /// Whether this frame's terms ask for the prepass depth
    /// ([`crate::shadow::frame::record_frame`]'s `fog_wanted`).
    pub(crate) const fn wants_depth(&self) -> bool {
        self.terms.is_some()
    }

    /// Writes this frame's block over `depth` (the prepass, `None` when none
    /// was drawn) for a world of `frame` pixels, seen from `camera` in `env`, and records the
    /// froxel volume's inject into `builder` while the terms ask for it, the
    /// device can and the pass is outside any render pass. Returns whether
    /// [`FogPass::draw`] will draw.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if the block cannot be written, the set built
    /// or the volume built or recorded.
    pub(crate) fn prepare<L>(
        &mut self,
        builder: &mut AutoCommandBufferBuilder<L>,
        depth: Option<FogDepth>,
        frame: [u32; 2],
        camera: &CameraRelative,
        env: &TerrainEnv,
    ) -> Result<bool, RenderError> {
        self.ready = false;
        self.air = None;
        let (Some(terms), Some(depth)) = (self.terms, depth) else {
            // Allocated only while used.
            self.volume = None;
            self.apply_set = None;
            return Ok(false);
        };
        if self
            .set
            .as_ref()
            .is_none_or(|(kept, _)| !Arc::ptr_eq(kept, &depth.view))
        {
            let set = depth_set(
                &self.device,
                (&self.layout, &self.uniform),
                (&depth.view, &depth.sampler),
                None,
            )?;
            self.set = Some((Arc::clone(&depth.view), set));
        }
        let mut block = FogUniform::new(
            &terms,
            (depth.inverse, frame.map(crate::shadow::extent_f32)),
            camera,
            env,
        );
        self.record_volume(
            builder,
            &terms,
            &block,
            (depth.size, depth.view_proj, &depth.shadow),
        )?;
        // `fog.frag` scrolls by `wind.xy × sun_dir.w`:
        // the carried offset times 1 (the volume above read `wind.xy` as the
        // drift's velocity, its stretch).
        if let Some(drift) = self.drift {
            block.sun_dir[3] = 1.0;
            block.wind[0] = drift.analytic[0];
            block.wind[1] = drift.analytic[1];
        }
        // Before the apply's block takes its slice terms.
        self.air = Some(if self.volume.is_some() {
            block.air_terms_volume(terms.volume_sun)
        } else {
            block.air_terms()
        });
        self.prepare_apply((&depth.view, &depth.sampler), &mut block)?;
        // Behind the frame gate.
        self.device
            .frame_gate()
            .write_value(&self.uniform, block, "write the fog uniform")?;
        self.ready = true;
        Ok(true)
    }

    /// The froxel volume's inject while `terms` ask for it
    /// (built on first use and on a new grid, dropped otherwise; an
    /// unsupported device is told once and keeps the analytic pass), over a
    /// `size`-texel prepass seen through `view_proj` (the history's
    /// reprojection), shadowed by `shadow`.
    fn record_volume<L>(
        &mut self,
        builder: &mut AutoCommandBufferBuilder<L>,
        terms: &FogTerms,
        block: &FogUniform,
        (size, view_proj, shadow): (
            [f32; 2],
            [[f32; 4]; 4],
            &crate::shadow::receiver::ShadowReceiver,
        ),
    ) -> Result<(), RenderError> {
        if !terms.volumetric || self.volume_unsupported {
            self.volume = None;
            return Ok(());
        }
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a prepass extent in texels"
        )]
        let grid = crate::fog::volume::grid(size.map(|v| v.max(1.0) as u32));
        if self.volume.as_ref().is_none_or(|v| v.grid() != grid) {
            settle_volume(
                &mut self.volume,
                &mut self.volume_unsupported,
                crate::fog::volume::FogVolume::new(&self.device, grid),
            );
            if self.volume.is_none() {
                return Ok(());
            }
        }
        let Some(volume) = self.volume.as_mut() else {
            return Ok(());
        };
        // The carried offsets (`set_terms`).
        let drift = self
            .drift
            .unwrap_or_else(|| crate::fog::volume::FogDrift::settled(terms));
        // The view's forward axis: the inverse through the screen's centre.
        let m = block.inv_view_proj;
        let at = |k: usize, r: usize| m.get(k).and_then(|col| col.get(r)).copied().unwrap_or(0.0);
        let w = |r: usize| at(2, r) + at(3, r);
        let far = [w(0), w(1), w(2)].map(|v| v / w(3).abs().max(f32::EPSILON) * w(3).signum());
        let len = far
            .iter()
            .map(|v| v * v)
            .sum::<f32>()
            .sqrt()
            .max(f32::EPSILON);
        #[allow(clippy::cast_precision_loss, reason = "a small grid")]
        let g = grid.map(|v| v as f32);
        volume.record(
            builder,
            crate::fog::volume::InjectUniform {
                inv_view_proj: block.inv_view_proj,
                eye: [
                    block.eye[0],
                    block.eye[1],
                    block.eye[2],
                    terms.volume_sun.clamp(0.0, 1.0),
                ],
                size: [g[0], g[1], g[2], crate::fog::volume::PHASE_G],
                slices: [
                    crate::fog::volume::NEAR,
                    crate::fog::volume::FAR,
                    g[2],
                    crate::fog::volume::PHASE_MAX,
                ],
                fwd: [
                    far[0] / len,
                    far[1] / len,
                    far[2] / len,
                    crate::fog::volume::phase_norm(
                        crate::fog::volume::PHASE_G,
                        crate::fog::volume::PHASE_ISOTROPIC,
                        -block.sun_dir[2],
                    ),
                ],
                air: block.air,
                colour: block.colour,
                sun_dir: block.sun_dir,
                sun: [
                    block.sun[0],
                    block.sun[1],
                    block.sun[2],
                    crate::fog::volume::PHASE_ISOTROPIC,
                ],
                wind: [
                    block.wind[0],
                    block.wind[1],
                    block.wind[2],
                    crate::fog::volume::WIND_STRETCH,
                ],
                drift: drift.volume,
                shafts: [
                    crate::fog::volume::SHAFT_FROM,
                    crate::fog::volume::SHAFT_FULL,
                    crate::fog::volume::SHADOW_FLOOR,
                    crate::fog::volume::SHADOW_SPREAD,
                ],
                tone: [crate::fog::volume::SUN_HUE_MIX, 0.0, 0.0, 0.0],
                billow: drift.billow,
            },
            view_proj,
            shadow,
        )
    }

    /// While the volume exists, the apply's set over `depth`
    /// and the integrated volume, and the block's spare slots the apply reads
    /// (`sun.w` [`crate::fog::volume::NEAR`], `wind.w` the slice count; `eye.w`
    /// is already [`crate::fog::volume::FAR`]). Without it, neither (the
    /// analytic block unchanged). `depth` is the prepass's view and sampler.
    fn prepare_apply(
        &mut self,
        (depth, sampler): (&Arc<ImageView>, &Arc<Sampler>),
        block: &mut FogUniform,
    ) -> Result<(), RenderError> {
        let Some(volume) = self.volume.as_ref() else {
            self.apply_set = None;
            return Ok(());
        };
        block.sun[3] = crate::fog::volume::NEAR;
        #[allow(clippy::cast_precision_loss, reason = "a small slice count")]
        let slices = crate::fog::volume::SLICES as f32;
        block.wind[3] = slices;
        let integrated = volume.integrated();
        let stale = self
            .apply_set
            .as_ref()
            .is_none_or(|(d, v, _)| !Arc::ptr_eq(d, depth) || !Arc::ptr_eq(v, integrated));
        if stale {
            let set = depth_set(
                &self.device,
                (&self.apply_layout, &self.uniform),
                (depth, sampler),
                Some((integrated, volume.sampler())),
            )?;
            self.apply_set = Some((Arc::clone(depth), Arc::clone(integrated), set));
        }
        Ok(())
    }

    /// Records the fog over an `extent`-pixel world, when this frame's
    /// [`FogPass::prepare`] found a prepass; `gpu` stamps its end ("air
    /// fog").
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for a recording failure.
    pub(crate) fn draw<L>(
        &self,
        builder: &mut AutoCommandBufferBuilder<L>,
        extent: [u32; 2],
        gpu: Option<&crate::gpu_timing::GpuTimer>,
    ) -> Result<(), RenderError> {
        let Some((_, set)) = self.set.as_ref().filter(|_| self.ready) else {
            return Ok(());
        };
        // The volume's apply while it exists, else the
        // analytic pass.
        let (pipeline, layout, set) = match self.apply_set.as_ref() {
            Some((_, _, apply)) => (&self.apply, &self.apply_layout, apply),
            None => (&self.pipeline, &self.layout, set),
        };
        let side = |v: u32| f32::from(u16::try_from(v).unwrap_or(u16::MAX));
        builder
            .set_viewport(
                0,
                [Viewport {
                    offset: [0.0, 0.0],
                    extent: [side(extent[0]), side(extent[1])],
                    depth_range: 0.0..=1.0,
                }]
                .into_iter()
                .collect(),
            )
            .map_err(RenderError::vulkan("set the fog viewport"))?
            .bind_pipeline_graphics(Arc::clone(pipeline))
            .map_err(RenderError::vulkan("bind the fog pipeline"))?
            .bind_descriptor_sets(
                PipelineBindPoint::Graphics,
                Arc::clone(layout),
                0,
                Arc::clone(set),
            )
            .map_err(RenderError::vulkan("bind the fog set"))?;
        // SAFETY: the draw reads no vertex or index buffer (`post.vert` builds
        // its three positions from `gl_VertexIndex`), and the set bound above
        // is set 0 of the bound pipeline's fragment shader (`fog.frag` or
        // `fog_apply.frag`), built against that pipeline's layout.
        unsafe { builder.draw(3, 1, 0, 0) }.map_err(RenderError::vulkan("record the fog"))?;
        crate::gpu_timing::stamp(gpu, builder, "air fog")
    }
}

/// Takes a volume build's outcome into `slot`. A device that cannot hold the
/// volume (`Ok(None)`) and a build that failed both keep the analytic fog for
/// the session (`unsupported`), each told once: a failed build fails neither
/// this frame nor every frame after it.
fn settle_volume(
    slot: &mut Option<crate::fog::volume::FogVolume>,
    unsupported: &mut bool,
    built: Result<Option<crate::fog::volume::FogVolume>, RenderError>,
) {
    match built {
        Ok(Some(volume)) => *slot = Some(volume),
        Ok(None) => {
            *slot = None;
            *unsupported = true;
            tracing::warn!(
                "volumetric fog: this device cannot hold an RGBA16F storage volume; \
                 the analytic fog is kept"
            );
        }
        Err(error) => {
            *slot = None;
            *unsupported = true;
            tracing::warn!(
                %error,
                "volumetric fog: the volume could not be built; the analytic fog is kept"
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vulkano::memory::allocator::AllocationCreateInfo;

    /// A volume that cannot be built leaves the analytic fog in force for the
    /// session instead of failing the frame and being rebuilt every frame.
    #[test]
    fn a_failed_volume_build_keeps_the_analytic_fog() {
        let mut slot = None;
        let mut unsupported = false;
        settle_volume(
            &mut slot,
            &mut unsupported,
            Err(RenderError::NoPhysicalDevice),
        );
        assert!(slot.is_none());
        assert!(unsupported, "not rebuilt next frame");

        let mut unsupported = false;
        settle_volume(&mut slot, &mut unsupported, Ok(None));
        assert!(slot.is_none() && unsupported);
    }

    /// The block is the shader's: a `mat4` and seven `vec4`s; the colour is
    /// the haze (over the shaders' light level, so a full fog lights to the
    /// haze itself) moved `tint_mix` toward the tint, the sun points up (the game's
    /// up is `-Z`) for a sun travelling down, and the falloff is inverted.
    ///
    /// Fails when the sun's travel is taken as the way to it (`z` positive).
    #[test]
    #[allow(clippy::float_cmp, reason = "exact binary fractions")]
    fn the_block_mixes_the_tint_over_the_haze_and_points_at_the_sun() {
        assert_eq!(std::mem::size_of::<FogUniform>(), 176);
        let terms = FogTerms {
            density: 0.002,
            falloff: 500.0,
            base_z: 100.0,
            tint: [1.0, 0.5, 0.0],
            tint_mix: 0.5,
            noise: 0.5,
            wind: [10.0, 0.0],
            time: 2.0,
            sun: 0.25,
            volume_sun: 0.5,
            wind_strength: 0.0,
            volumetric: false,
            billow_warp: 0.0,
            billow_contrast: 1.0,
            billow_rise: 0.0,
        };
        let env = TerrainEnv {
            fog_colour: [0.0, 0.5, 1.0, 0.0],
            sun_direction: [0.0, 0.0, 1.0, 0.0],
            ..TerrainEnv::UNLIT
        };
        let camera = CameraRelative::new([[0.0; 4]; 4], [1.0, 2.0, 3.0]);
        let block = FogUniform::new(&terms, ([[0.0; 4]; 4], [640.0, 360.0]), &camera, &env);
        // The haze over the shaders' level `0.7 + 0.3 · 0.25`, then
        // half way to the tint.
        let level = 0.775_f32;
        let want = [0.0_f32, 0.5, 1.0]
            .iter()
            .zip([1.0_f32, 0.5, 0.0])
            .map(|(&h, c)| f32::midpoint(h / level, c));
        for (got, want) in block.colour[..3].iter().zip(want) {
            assert!((got - want).abs() < 1e-6, "{got} vs {want}");
        }
        assert_eq!(block.sun_dir[..3], [0.0, 0.0, -1.0]);
        assert_eq!(block.air, [0.002, 1.0 / 500.0, 100.0, 0.5]);
        assert_eq!(block.eye, [1.0, 2.0, 3.0, SKY_DISTANCE]);
        assert_eq!(block.size[0], 640.0);
    }

    /// With the volume on, the self-fogging draws' terms carry the volume's
    /// light: the eye's `w` is 2 plus the key share (`air_fog.glsl` reads
    /// that as the volume's glow), `wind.w` the phase's normaliser, and the
    /// `sun` slot the fog's lit colour in the sun's hue (a white sun: the
    /// colour times the level). The analytic terms keep `w` 1.
    ///
    /// Fails when volume mode hands the analytic terms (eye `w` 1).
    #[test]
    #[allow(clippy::float_cmp, reason = "exact binary fractions")]
    fn the_volume_terms_carry_the_volumes_light_for_self_fogging_draws() {
        let terms = FogTerms {
            density: 0.002,
            falloff: 500.0,
            base_z: 100.0,
            tint: [1.0, 1.0, 1.0],
            tint_mix: 1.0,
            noise: 0.0,
            wind: [0.0, 0.0],
            time: 0.0,
            sun: 1.0,
            volume_sun: 0.7,
            wind_strength: 0.0,
            volumetric: true,
            billow_warp: 0.0,
            billow_contrast: 1.0,
            billow_rise: 0.0,
        };
        let env = TerrainEnv {
            sun_colour: [1.0, 1.0, 1.0, 0.0],
            sun_direction: [0.0, 0.0, 1.0, 0.0],
            ..TerrainEnv::UNLIT
        };
        let camera = CameraRelative::new([[0.0; 4]; 4], [1.0, 2.0, 3.0]);
        let block = FogUniform::new(&terms, ([[0.0; 4]; 4], [640.0, 360.0]), &camera, &env);
        assert_eq!(block.air_terms()[0][3], 1.0);
        let air = block.air_terms_volume(terms.volume_sun);
        assert!((air[0][3] - 2.7).abs() < 1e-6, "{}", air[0][3]);
        assert_eq!(air[0][..3], [1.0, 2.0, 3.0]);
        for got in &air[4][..3] {
            assert!((got - 1.0).abs() < 1e-6, "{got}");
        }
        let norm = volume::phase_norm(volume::PHASE_G, volume::PHASE_ISOTROPIC, 1.0);
        assert!((air[5][3] - norm).abs() < 1e-6, "{} vs {norm}", air[5][3]);
        assert_eq!(air[1..4], block.air_terms()[1..4]);
    }

    /// A 32 x 32 depth, `z` 20 in its left half and sky in its right.
    fn half_near(device: &RenderDevice, (scale, offset): (f32, f32)) -> Arc<ImageView> {
        use vulkano::command_buffer::{
            CommandBufferUsage, CopyBufferToImageInfo, PrimaryCommandBufferAbstract as _,
        };
        use vulkano::image::{Image, ImageCreateInfo, ImageUsage};
        use vulkano::sync::GpuFuture as _;
        let image = Image::new(
            device.memory_allocator(),
            ImageCreateInfo {
                format: vulkano::format::Format::R32_SFLOAT,
                extent: [32, 32, 1],
                usage: ImageUsage::SAMPLED | ImageUsage::TRANSFER_DST,
                ..Default::default()
            },
            AllocationCreateInfo::default(),
        )
        .expect("a depth image");
        let near = scale + offset / 20.0;
        let texels = (0..32 * 32).map(|i| if i % 32 < 16 { near } else { 1.0 });
        let data = crate::host_buffer::staged(device.memory_allocator(), texels, "the texels")
            .expect("the texels");
        let mut builder = AutoCommandBufferBuilder::primary(
            device.command_buffer_allocator(),
            device.queue().queue_family_index(),
            CommandBufferUsage::OneTimeSubmit,
        )
        .expect("a command buffer");
        builder
            .copy_buffer_to_image(CopyBufferToImageInfo::buffer_image(
                data,
                Arc::clone(&image),
            ))
            .expect("the copy");
        builder
            .build()
            .expect("the commands")
            .execute(Arc::clone(device.queue()))
            .expect("the submission")
            .then_signal_fence_and_flush()
            .expect("the fence")
            .wait(None)
            .expect("the copy is done");
        ImageView::new_default(image).expect("a view")
    }

    /// Both fogs find their pixel's own depth in a prepass smaller than the
    /// frame (squeezed to its side) and in one larger (drawn into its
    /// corner): the fog starts where the near half ends.
    ///
    /// Fails when `prepass_texel.glsl` reads the texel of the pixel's own
    /// number (the edge at 16 of 40).
    #[test]
    fn the_fog_of_a_frame_larger_than_the_prepass_stays_on_its_pixels() {
        let Some(device) = crate::gpu_tests::device_or_skip("the fog of a large frame") else {
            return;
        };
        // `z` to depth, 1 to 10,000 units: `scale + offset / z`.
        let (scale, offset) = (10_000.0 / 9_999.0, -10_000.0 / 9_999.0);
        let view = half_near(&device, (scale, offset));
        let inverse = [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 0.0, 1.0 / offset],
            [0.0, 0.0, 1.0, -scale / offset],
        ];
        let forward = [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, scale, 1.0],
            [0.0, 0.0, offset, 0.0],
        ];
        let shadow =
            crate::shadow::receiver::ShadowReceiver::placeholder(&device).expect("a receiver");
        for (volumetric, [width, height], edge) in [
            (false, [40, 8], 20),
            (true, [40, 8], 20),
            (false, [24, 40], 16),
            (true, [24, 40], 16),
        ] {
            let terms = FogTerms {
                density: 0.002,
                falloff: 500.0,
                base_z: 0.0,
                tint: [1.0; 3],
                tint_mix: 1.0,
                noise: 0.0,
                wind: [0.0; 2],
                time: 0.0,
                sun: 1.0,
                volume_sun: 0.0,
                wind_strength: 0.0,
                volumetric,
                billow_warp: 0.0,
                billow_contrast: 1.0,
                billow_rise: 0.0,
            };
            let target =
                crate::OffscreenTarget::with_depth(&device, [width, height]).expect("a target");
            let mut pass = FogPass::new(&device, target.subpass()).expect("the fog");
            pass.set_terms(Some(terms));
            let mut builder = target.begin_command_buffer().expect("a command buffer");
            let depth = FogDepth {
                view: Arc::clone(&view),
                sampler: crate::texture::linear_clamped_sampler(&device).expect("a sampler"),
                inverse,
                view_proj: forward,
                size: [32.0, 32.0],
                shadow: shadow.clone(),
            };
            let drawn = pass
                .prepare(
                    &mut builder,
                    Some(depth),
                    [width, height],
                    &CameraRelative::new(forward, [0.0; 3]),
                    &TerrainEnv::UNLIT,
                )
                .expect("the block");
            assert!(drawn);
            target
                .begin(&mut builder, [0.0, 0.0, 0.0, 1.0])
                .expect("the pass begins");
            pass.draw(&mut builder, [width, height], None)
                .expect("the fog records");
            let pixels = target.finish(builder).expect("read back");
            for (x, texel) in (0..width).zip(pixels.as_chunks::<4>().0) {
                let fogged = texel[0] > 128;
                assert_eq!(
                    fogged,
                    x >= edge,
                    "volumetric {volumetric}, {width} wide: pixel {x} is {texel:?}"
                );
            }
        }
    }
}
