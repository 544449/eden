//! Dynamic **sun shadows**: one depth map rendered from the map's sun, sampled
//! by the receivers with 3x3 hardware PCF. **A deliberate deviation from the
//! client**, selected by `EDEN_SHADOWS`.
//!
//! # What the client does, and what this is instead
//!
//! The client shades with BAKED occlusion only: the terrain plate
//! (`1 - lm.a`) and each prop's own lightmap layer (texture slot 3).
//! [`ShadowMode::Baked`] is that picture and stays client-accurate.
//! [`ShadowMode::Dynamic`], the default, is Eden's own sun shadow:
//!
//! - **Cascades** (default ON): 4 slices, PSSM splits (lambda 0.85) over the range, each
//!   `4096²` `D32_SFLOAT`, a layer of one array, cleared to 1.0; a 10 % blend band before each
//!   split; per-slice caster bias scaled by texel and depth range. `cascades: 1` is the single
//!   map.
//! - **Depth compare + PCF, NOT ESM.** A comparison sampler (`LESS_OR_EQUAL`,
//!   linear, border white) and a 3x3 kernel of 1-texel steps, equal weights:
//!   each tap is a bilinear of four compares. ESM is rejected: its one real
//!   downside, contact light-leak, grows with the depth range.
//! - **Bias in the caster**: rasterizer depth bias 300 (300/256 on the
//!   `D16_UNORM` fallback, the same offset: `resources::caster_constant_bias`)
//!   and slope 3.0, plus a receiver bias of 0.0009 in NDC depth. Slope-scaled bias tracks each
//!   primitive's gradient; a receiver constant big enough for the steepest
//!   surface over-biases the rest.
//! - **Caster cull NONE**: the game's terrain is single-sided, so back-face culling
//!   in the caster removes it from the map and it can never self-shadow.
//! - **The box is fitted to the visible receiver set** (see [`fit_sun_box`]):
//!   the camera frustum's bounding sphere from the near plane to 6000 units,
//!   snapped to the texel grid in light space, with the depth range pulled 4000
//!   units toward the sun for off-screen casters. Never fitted to the map, so
//!   buried geometry cannot stretch it.
//! - **Eden's own: casters past the near plane are clamped, not clipped**
//!   ([`ShadowSettings::pancake`]). Clipped at `pull` past the view sphere, a far
//!   terrain prop toward the sun cast in one cascade and not the next, and popped as
//!   the camera turned and the planes slid (map 389122). Depth clamp draws it at the
//!   near plane, in front of every receiver — exact for an orthographic sun — and the
//!   cull keeps the box extruded toward the sun. Biases are untouched: the depth range
//!   is unchanged.
//! - **Receivers attenuate the SUN term only** — never ambient, point lights or
//!   the stage result. Every failure path samples as lit; the box's outer ~4 %
//!   fades to lit.
//!
//! What casts: terrain; props whose material is opaque,
//! or blended non-additively over an opaque plate; cut-outs through
//! [`ShadowCutout`](caster::ShadowCutout)'s alpha-tested caster — including the alpha-test rows'
//! identity `ONE / ZERO` "blend", which is not blending
//! ([`crate::Blend::is_identity`]). Billboards, additive
//! rows, and props wholly below the ground do not. **Foliage casts by the same rule**: mip >= 1,
//! which the client creates as props, casts as a prop; the
//! mip-0 grass draws in the cluster material's `SRCALPHA` blend and so casts
//! nothing. Posed casters take the colour pass's palette
//! ([`ShadowPalette`](caster::ShadowPalette), `shadow_posed.vert`).
//!
//! GPU cost. Rigid casters
//! record through `indirect` (one command per run) on a bindless device.

use std::sync::Arc;

use vulkano::{
    buffer::Subbuffer,
    command_buffer::{AutoCommandBufferBuilder, PrimaryAutoCommandBuffer},
    descriptor_set::DescriptorSet,
    image::{sampler::Sampler, view::ImageView},
    pipeline::GraphicsPipeline,
    render_pass::{Framebuffer, FramebufferCreateInfo, Subpass},
};

use crate::point_lights::{LightBinding, LightFade, PointLightUniform, PointLights};
use crate::{device::RenderDevice, error::RenderError, terrain::pass::CameraRelative};

pub mod caster;
pub mod contact;
pub(crate) mod cull;
mod fit;
pub(crate) mod frame;
mod indirect;
mod math;
pub mod occlusion;
pub(crate) mod pipelines;
pub mod receiver;
mod record;
mod resources;
pub mod settings;
pub(crate) mod store;
pub mod surface;
mod transmit;
pub mod uniform;

use caster::{CasterKey, MapKind, ShadowCaster, terrain_key};
pub use fit::{Cascade, MAX_CASCADES, SunGrid, fit_cascades, fit_sun_box};
use frame::view_forward;
use pipelines::caster_pipeline;
use receiver::ShadowReceiver;
pub(crate) use resources::extent_f32;
use resources::{
    clear_once, compare_sampler, depth_layers, plain_sampler, shadow_format, uniform_buffer,
};
use settings::{ShadowMode, ShadowSettings};
use uniform::{ShadowFrame, ShadowUniform};

/// The posed casters' palette rows for one frame (set 1 is
/// `indirect::Indirect`'s).
type PosedRows = Subbuffer<[[f32; 4]]>;

/// A cut-out's cached set, holding its texture and sampler alive so the
/// pointer key stays unique.
type CutoutEntry = (Arc<ImageView>, Arc<Sampler>, Arc<DescriptorSet>);

/// The sun shadow map, its caster pipelines and its receiver uniform.
///
/// Per frame: [`ShadowMap::update`] fits the box to the camera, then
/// [`ShadowMap::record`] draws the casters **outside any render pass, before
/// the main one**, and marks the uniform active. A frame that skips `record`
/// samples as lit — never a stale map.
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent switches, not a mode"
)]
pub struct ShadowMap {
    device: RenderDevice,
    mode: ShadowMode,
    settings: ShadowSettings,
    receiver: ShadowReceiver,
    /// One per layer: cascade `c` renders into `framebuffers[c]` (the single
    /// map and the prepass have one).
    framebuffers: Vec<Arc<Framebuffer>>,
    subpass: Subpass,
    /// The prepass normal target (`prepass_nrm.frag`): the world
    /// normal `* 0.5 + 0.5`, `a = 1` where a caster wrote it (cleared to 0).
    /// Only the camera prepass carries one.
    normals: Option<Arc<ImageView>>,
    /// A camera's prepass: it discards the faces its picture does.
    culls: bool,
    pipelines: crate::lazy_pipelines::LazyPipelines<CasterKey>,
    /// The last posed casters' palette rows (`PaletteRows`); `None` until one
    /// casts.
    posed_rows: Option<PosedRows>,
    /// The indirect caster path: a dynamic map's, unless the device's limits
    /// leave no cut-out array.
    indirect: Option<indirect::Indirect>,
    /// The whole-range box (the casters' pre-cull uses it with the cascades).
    frame: Option<ShadowFrame>,
    /// This frame's cascades; one is the single map.
    cascades: Vec<Cascade>,
    /// Where their texel grids stand.
    grid: SunGrid,
    /// [`ShadowMap::set_keep_far`].
    keep_far: bool,
    /// The last cascade as it was last drawn, and when.
    far_drawn: Option<(std::time::Instant, Cascade)>,
    /// This frame's last cascade is [`Self::far_drawn`]'s.
    far_kept: bool,
    /// The eye and the view's forward axis the cascades were split along.
    view: ([f32; 3], [f32; 3]),
    /// The contact prepass, mask and march (dynamic mode only).
    contact: Option<Box<contact::Contact>>,
    /// This frame's recorded mask, for the receivers' uniform.
    contact_frame: Option<contact::ContactFrame>,
    /// The camera depth prepass the air's fog reads when the
    /// contact pass drew none ([`record_frame`](frame::record_frame)'s `fog_wanted`), built on
    /// first use, or with the load for the finish ([`frame::prepare_depths`]),
    /// and dropped when neither asks.
    fog_prepass: Option<Box<contact::FogPrepass>>,
    /// ... and this frame's: the prepass's clip from `world - eye` and the
    /// extent drawn.
    fog_frame: Option<([[f32; 4]; 4], [f32; 2])>,
    /// Day and Night's finish paints, so a camera prepass is drawn for it as
    /// for the fog.
    pub(crate) finish_paints: bool,
    /// Day and Night's glow is on, set for each frame.
    pub(crate) glows: bool,
    /// The see-through parts' own camera depth ([`ShadowMap::cloth_depth`]),
    /// kept while the finish paints or the glow is on.
    cloth_prepass: Option<Box<contact::FogPrepass>>,
    /// ... and whether this frame drew any.
    cloth_drawn: bool,
    /// The transmittance map (dynamic cascades only, on a device
    /// that can MIN-blend R32F).
    transmit: Option<transmit::Transmit>,
    /// The caller's softening ([`ShadowMap::set_weather`]).
    weather: ShadowWeather,
    /// The caller's reach ([`ShadowMap::set_reach`]).
    reach: Option<ShadowReach>,
    /// The precipitation occlusion map, while the weather asks for one
    /// ([`ShadowMap::set_occlusion`]).
    occlusion: Option<Box<occlusion::Occlusion>>,
    /// The weather's levels on surfaces ([`ShadowMap::set_surface_terms`]).
    surface_terms: surface::SurfaceTerms,
    /// [`surface::SurfaceUniform::OFF`] is owed to
    /// the receivers' block at the next record (the map was dropped).
    surface_off_owed: bool,
    /// The translated props' share of the levels.
    prop_fade: surface::PropFade,
    /// And of the light of fires.
    light_fade: LightFade,
    /// The light of fires ([`ShadowMap::set_point_lights`]).
    point_lights: Option<PointLights>,
    /// The soft edge ([`ShadowMap::set_soft`]).
    soft: Option<[f32; 2]>,
}

/// How long the last cascade's layer serves ([`ShadowMap::set_keep_far`]):
/// two draws in three are saved at 144 frames a second, one in two at 60,
/// none under 50.
const FAR_KEPT_FOR: std::time::Duration = std::time::Duration::from_millis(20);

/// How the overcast softens the sun's shadows, set by the caller and applied to
/// the receivers' uniform at each record.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShadowWeather {
    /// The scale on [`ShadowSettings::strength`] (`1.0`: as set).
    pub strength_scale: f32,
    /// The 3x3 PCF taps' spacing in texels, at least 1 (`params2.w`; `1.0`:
    /// one texel apart, as without weather).
    pub pcf_spacing: f32,
}

impl ShadowWeather {
    /// No weather: the uniform is written exactly as before.
    pub const NONE: Self = Self {
        strength_scale: 1.0,
        pcf_spacing: 1.0,
    };
}

/// How far the sun's shadows go while the caller decides it, not
/// [`ShadowSettings`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShadowReach {
    /// The cascades' range from the camera ([`ShadowSettings::distance`]).
    pub distance: f32,
    /// How far the last cascade goes on ([`ShadowSettings::last_distance`]).
    pub last_distance: f32,
    /// What the camera looks at: the living agents' reach is measured from it.
    pub focus: [f32; 3],
    /// Living agents cast within this of `focus`; `None`: none of them casts.
    pub agents: Option<f32>,
}

impl std::fmt::Debug for ShadowMap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ShadowMap")
            .field("mode", &self.mode)
            .field("settings", &self.settings)
            .field("frame", &self.frame)
            .finish_non_exhaustive()
    }
}

impl ShadowMap {
    /// Allocates a `settings.size²` map (1x1 unless `mode` is dynamic).
    ///
    /// # Errors
    ///
    /// [`RenderError::NoDepthFormat`] with no sampleable depth format, and
    /// [`RenderError::Vulkan`] for any allocation or pipeline failure.
    pub fn new(
        device: &RenderDevice,
        mode: ShadowMode,
        settings: ShadowSettings,
    ) -> Result<Self, RenderError> {
        // The prepass in every mode while the AO is
        // on (the AO alone needs it), not only under dynamic
        // shadows.
        let with_contact = mode == ShadowMode::Dynamic || contact::ao_enabled();
        Self::new_inner(device, mode, settings, with_contact, false, false)
    }

    /// [`ShadowMap::new`], with or without the prepass and mask
    /// (`contact::Contact` holds a map of its own, without one).
    #[allow(
        clippy::too_many_lines,
        clippy::single_match_else,
        reason = "one setup sequence; the two render-pass shapes read as one match"
    )]
    fn new_inner(
        device: &RenderDevice,
        mode: ShadowMode,
        settings: ShadowSettings,
        with_contact: bool,
        with_normals: bool,
        readback: bool,
    ) -> Result<Self, RenderError> {
        let mut settings = settings;
        // The camera prepass (`with_normals`) keeps its clip: a camera
        // has no "toward the sun" side to clamp onto.
        settings.pancake &= !with_normals && device.device().enabled_features().depth_clamp;
        let (format, linear) = shadow_format(device)?;
        let side = if mode == ShadowMode::Dynamic {
            settings.size.max(1)
        } else {
            1
        };
        // A layer per cascade.
        let layer_count = if mode == ShadowMode::Dynamic && settings.cascades > 1 && !with_normals {
            settings
                .cascades
                .min(u32::try_from(MAX_CASCADES).unwrap_or(u32::MAX))
        } else {
            1
        };
        let (array, layers) = depth_layers(device, format, (side, layer_count), readback)?;
        let layer = layers
            .first()
            .cloned()
            .unwrap_or_else(|| Arc::clone(&array));
        // The receivers sample the array; the prepass's own readers (the
        // march, the AO) sample its one layer.
        let view = if with_normals {
            Arc::clone(&layer)
        } else {
            Arc::clone(&array)
        };
        let normals = if with_normals {
            Some(resources::normal_image(device, side)?)
        } else {
            None
        };
        let render_pass = match normals.as_ref() {
            None => vulkano::single_pass_renderpass!(
                Arc::clone(device.device()),
                attachments: {
                    depth: {
                        format: format,
                        samples: 1,
                        load_op: Clear,
                        store_op: Store,
                    },
                },
                pass: { color: [], depth_stencil: {depth} },
            ),
            Some(_) => vulkano::single_pass_renderpass!(
                Arc::clone(device.device()),
                attachments: {
                    normal: {
                        format: resources::NORMAL_FORMAT,
                        samples: 1,
                        load_op: Clear,
                        store_op: Store,
                    },
                    depth: {
                        format: format,
                        samples: 1,
                        load_op: Clear,
                        store_op: Store,
                    },
                },
                pass: { color: [normal], depth_stencil: {depth} },
            ),
        }
        .map_err(RenderError::vulkan("create the shadow render pass"))?;
        let framebuffers = layers
            .iter()
            .map(|layer| {
                Framebuffer::new(
                    Arc::clone(&render_pass),
                    FramebufferCreateInfo {
                        attachments: normals
                            .iter()
                            .cloned()
                            .chain(std::iter::once(Arc::clone(layer)))
                            .collect(),
                        ..Default::default()
                    },
                )
                .map_err(RenderError::vulkan("create the shadow framebuffer"))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let subpass = Subpass::from(render_pass, 0).ok_or(RenderError::Vulkan {
            context: "take the shadow subpass",
            source: "the shadow render pass has no subpass 0".into(),
        })?;
        // Cleared once so a receiver bound before the first `record` reads a
        // defined image (it samples as lit: the uniform starts inactive).
        clear_once(device, &view)?;
        let contact = if with_contact {
            Some(Box::new(contact::Contact::new(device)?))
        } else {
            None
        };
        // The transmittance map rides the cascades (cascades only),
        // in its own 2x2 atlases.
        let transmit = if with_contact && mode == ShadowMode::Dynamic && settings.cascades > 1 {
            transmit::Transmit::new(device, side.saturating_mul(2), settings.pancake)?
        } else {
            None
        };
        let plain = plain_sampler(device)?;
        let sampler = compare_sampler(device, linear)?;
        let receiver = ShadowReceiver {
            surface: surface::SurfaceBinding::off(
                device,
                Arc::clone(&layer),
                Arc::clone(&sampler),
            )?,
            lights: LightBinding::off(device)?,
            soft: false,
            contact: match contact.as_ref() {
                Some(held) => held.mask(),
                None => (Arc::clone(&layer), Arc::clone(&plain)),
            },
            transmit: match transmit.as_ref() {
                Some(held) => {
                    let (map, depth) = held.views();
                    (map, depth, plain)
                }
                None => (Arc::clone(&layer), Arc::clone(&layer), plain),
            },
            view,
            sampler,
            uniform: uniform_buffer(device, &ShadowUniform::inactive(mode))?,
            faces_uniform: Some(uniform_buffer(device, &ShadowUniform::inactive(mode))?),
        };
        Ok(Self {
            device: device.clone(),
            mode,
            settings,
            receiver,
            framebuffers,
            subpass,
            normals,
            culls: false,
            // The device's cache for this family, so a toggle
            // back to this mode builds none of them again.
            pipelines: device
                .shadow_pipelines()
                .casters(store::Family::of(&settings, with_normals)),
            posed_rows: None,
            // Dynamic casters draw indirect only; a
            // device with no room for the cut-out array is refused.
            indirect: if mode == ShadowMode::Dynamic {
                Some(
                    indirect::Indirect::new(device, store::Family::of(&settings, with_normals))?
                        .ok_or(RenderError::Vulkan {
                            context: "create the indirect shadow casters",
                            source: "the device's descriptor limits leave no room for the \
                                     cut-out array"
                                .into(),
                        })?,
                )
            } else {
                None
            },
            frame: None,
            cascades: Vec::new(),
            grid: SunGrid::default(),
            keep_far: false,
            far_drawn: None,
            far_kept: false,
            view: ([0.0; 3], [0.0; 3]),
            contact,
            contact_frame: None,
            fog_prepass: None,
            fog_frame: None,
            finish_paints: false,
            glows: false,
            cloth_prepass: None,
            cloth_drawn: false,
            transmit,
            weather: ShadowWeather::NONE,
            reach: None,
            occlusion: None,
            surface_terms: surface::SurfaceTerms::default(),
            surface_off_owed: false,
            prop_fade: surface::PropFade::default(),
            light_fade: LightFade::default(),
            point_lights: None,
            soft: None,
        })
    }

    /// Test-only: the indirect casters' commands drawn
    /// as one `draw_indexed` each, the picture tests' reference for the
    /// indirect record. Returns whether this map has the indirect path.
    #[doc(hidden)]
    pub fn set_direct_record(&mut self, on: bool) -> bool {
        self.indirect
            .as_mut()
            .map(|held| held.set_direct(on))
            .is_some()
    }

    /// Test-only: at most `capacity` (at least 1) distinct cut-out textures
    /// in one set 0, so a small frame splits as a frame past the device's
    /// room does. Returns whether this map has the indirect path.
    #[doc(hidden)]
    pub fn set_cutout_capacity(&mut self, capacity: u32) -> bool {
        self.indirect
            .as_mut()
            .map(|held| held.set_texture_capacity(capacity))
            .is_some()
    }

    /// The prepass normal target, when this map carries one.
    pub(super) const fn normal_view(&self) -> Option<&Arc<ImageView>> {
        self.normals.as_ref()
    }

    /// The mode this map was built for.
    #[must_use]
    pub const fn mode(&self) -> ShadowMode {
        self.mode
    }

    /// The tunables.
    #[must_use]
    pub const fn settings(&self) -> &ShadowSettings {
        &self.settings
    }

    /// The last fitted box, when [`ShadowMap::update`] produced one.
    #[must_use]
    pub const fn frame(&self) -> Option<&ShadowFrame> {
        self.frame.as_ref()
    }

    /// What receivers bind.
    #[must_use]
    pub fn receiver(&self) -> ShadowReceiver {
        self.receiver.clone()
    }

    /// Fits this frame's box and writes the uniform **inactive**; `record`
    /// activates it. Outside [`ShadowMode::Dynamic`], and with no strength
    /// left ([`ShadowMap::set_weather`]), no box is fitted.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if the uniform cannot be mapped.
    pub fn update(
        &mut self,
        camera: &CameraRelative,
        sun_travel: [f32; 3],
    ) -> Result<Option<ShadowFrame>, RenderError> {
        // No strength, no shadow: nothing to draw one for.
        let fitted = if self.mode == ShadowMode::Dynamic && self.weather.strength_scale > 0.0 {
            let settings = self.fit_settings();
            fit_cascades(
                camera,
                crate::camera::CLIENT_Z_NEAR,
                (sun_travel, &mut self.grid),
                &settings,
            )
        } else {
            None
        };
        let (frame, mut cascades) = fitted.map_or((None, Vec::new()), |(f, c)| (Some(f), c));
        self.far_kept = false;
        if let (true, [_, .., last], Some((at, drawn))) =
            (self.keep_far, cascades.as_mut_slice(), self.far_drawn)
            && at.elapsed() < FAR_KEPT_FOR
            && drawn.frame.serves(&last.frame)
        {
            *last = drawn;
            self.far_kept = true;
        }
        self.frame = frame;
        self.cascades = cascades;
        self.view = (camera.camera_pos, view_forward(camera));
        self.write_uniform(&ShadowUniform::inactive(self.mode))?;
        Ok(self.frame)
    }

    /// While `on`, the last cascade's layer is drawn at most once in
    /// [`FAR_KEPT_FOR`], and kept while the view stays where it serves (far
    /// off, a swaying tree's or a walker's shadow then moves in steps of that).
    /// For a window: a picture drawn once wants every layer now.
    pub const fn set_keep_far(&mut self, on: bool) {
        self.keep_far = on;
    }

    /// The receivers' uniform from the next record on takes `weather`'s
    /// strength scale and PCF spacing ([`ShadowWeather::NONE`]: unchanged, bit
    /// for bit). Kept when the map is rebuilt in another mode (the owners carry
    /// it over).
    pub const fn set_weather(&mut self, weather: ShadowWeather) {
        self.weather = weather;
    }

    /// What [`ShadowMap::set_weather`] last set.
    #[must_use]
    pub const fn weather(&self) -> ShadowWeather {
        self.weather
    }

    /// The cascades and the living agents reach as far as `reach` says from the
    /// next update on; `None`: as [`ShadowMap::settings`] and
    /// [`settings::agent_cut`] say. Kept when the map is rebuilt, as the
    /// weather.
    pub const fn set_reach(&mut self, reach: Option<ShadowReach>) {
        self.reach = reach;
    }

    /// What [`ShadowMap::set_reach`] last set.
    #[must_use]
    pub const fn reach(&self) -> Option<ShadowReach> {
        self.reach
    }

    /// The settings the cascades are fitted by: the caller's reach over the
    /// map's own.
    fn fit_settings(&self) -> ShadowSettings {
        match self.reach {
            Some(reach) => ShadowSettings {
                distance: reach.distance,
                last_distance: reach.last_distance,
                ..self.settings
            },
            None => self.settings,
        }
    }

    /// How far living agents cast in a view from `eye`; `None`: everywhere.
    pub(crate) fn agent_cut(&self, eye: [f32; 3]) -> Option<cull::AgentCut> {
        match self.reach {
            Some(reach) => Some(cull::AgentCut {
                from: reach.focus,
                reach: reach.agents,
            }),
            None => settings::agent_cut().map(|cut| cull::AgentCut {
                from: eye,
                reach: Some(cut),
            }),
        }
    }

    /// The frame recorded last was not submitted: the occlusion maps it drew
    /// are drawn again.
    pub(crate) fn frame_lost(&mut self) {
        if let Some(held) = self.occlusion.as_mut() {
            held.frame_lost();
        }
    }

    /// Keeps the precipitation occlusion map ([`occlusion`]) while `on`, drawn
    /// by each `record_frame` from then on; off drops it (nothing is recorded
    /// or held). Returns whether the map came or went. The owners carry it over
    /// a rebuild, as the weather.
    ///
    /// # Errors
    ///
    /// As [`ShadowMap::new`], for the map's own.
    pub fn set_occlusion(&mut self, on: bool) -> Result<bool, RenderError> {
        if on == self.occlusion.is_some() {
            return Ok(false);
        }
        self.occlusion = if on {
            Some(Box::new(occlusion::Occlusion::new(
                &self.device,
                &self.settings,
                self.pipelines.background(),
            )?))
        } else {
            None
        };
        // The receivers sample the map, and draw their surface
        // pipelines, while it exists; the owners rebind them on `true`.
        // Without it, the depth layer the binding was
        // built over, never the contact mask (colour, under a compare
        // sampler: every descriptor set built after failed).
        match self.occlusion.as_ref() {
            Some(held) => {
                let surface = &mut self.receiver.surface;
                (surface.map, surface.coarse) = (held.fine.view(), held.coarse.view());
                // The canopies, as the maps.
                surface.canopy = [held.fine.canopy_view(), held.coarse.canopy_view()];
            }
            None => self.receiver.surface.rest_maps(),
        }
        self.receiver.surface.on = on;
        // The OFF block is written at the next
        // record, not here: a frame in flight still reads the block, so a
        // write now fails and returned before the owners rebound.
        self.surface_off_owed = !on;
        Ok(true)
    }

    /// Binds the probe's cube view to the receivers'
    /// surface slot (`None`: the placeholder). Returns whether it changed; the
    /// owners then rebind the receivers, as after [`ShadowMap::set_occlusion`].
    pub fn set_probe(&mut self, view: Option<Arc<ImageView>>) -> bool {
        let same = match (&self.receiver.surface.probe, &view) {
            (None, None) => true,
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            _ => false,
        };
        if !same {
            tracing::info!(
                bound = view.is_some(),
                "env probe: the surfaces' probe slot changed"
            );
            self.receiver.surface.probe = view;
        }
        !same
    }

    /// The weather's levels on surfaces, written to the receivers' block at
    /// each `record_frame` while the occlusion map is kept.
    pub const fn set_surface_terms(&mut self, terms: surface::SurfaceTerms) {
        self.surface_terms = terms;
    }

    /// Whether the ground's snow is to glint: the option, while the weather's
    /// snow lies.
    pub(crate) fn snow_glints(&self) -> bool {
        self.surface_terms.snow > 0.0 && surface::snow_glint_wanted()
    }

    /// Writes the receivers' surface block, and the translated props' with
    /// its levels at `props`.
    fn write_surface(
        &self,
        value: &surface::SurfaceUniform,
        props: f32,
    ) -> Result<(), RenderError> {
        let surface = &self.receiver.surface;
        // Behind the frame gate.
        let gate = self.device.frame_gate();
        for (block, value) in [
            (&surface.uniform, *value),
            (&surface.props, value.for_props(props)),
        ] {
            gate.write_value(block, value, "map the surface uniform")?;
        }
        Ok(())
    }

    /// The light of fires on the receivers from the next record on; `None`:
    /// they are drawn without it. Returns whether that came or went: the owners
    /// then rebind the receivers, as after [`ShadowMap::set_occlusion`]. A list
    /// without lights stays on, so nothing is rebuilt when a fire comes into
    /// view.
    pub fn set_point_lights(&mut self, lights: Option<PointLights>) -> bool {
        let on = lights.is_some();
        self.point_lights = lights;
        std::mem::replace(&mut self.receiver.lights.on, on) != on
    }

    /// What [`ShadowMap::set_point_lights`] last set.
    pub(crate) const fn point_lights(&self) -> Option<&PointLights> {
        self.point_lights.as_ref()
    }

    /// This frame's lights as the receivers have them, and the mask that says
    /// what their shadows leave; `None` where none is listed.
    pub(crate) fn lit_by(&self) -> Option<(Subbuffer<PointLightUniform>, Option<Arc<ImageView>>)> {
        let lights = self.point_lights.as_ref()?;
        let mask = self.contact.as_ref().filter(|_| lights.shadows);
        (!lights.lights.is_empty()).then(|| {
            let block = self.receiver.lights.uniform.clone();
            (block, mask.map(|contact| contact.mask().0))
        })
    }

    /// The edges of the shadows on the ground and on models are soft from the
    /// next record on: `[least, spread]`, the least radius in world units and
    /// what it grows by per unit between a surface and what shades it. `None`,
    /// or no spread: the 3x3 taps, as ever. Returns whether that came or went:
    /// the owners then rebind the receivers, as after
    /// [`ShadowMap::set_occlusion`].
    pub fn set_soft(&mut self, soft: Option<[f32; 2]>) -> bool {
        self.soft = soft.filter(|[_, spread]| *spread > 0.0);
        let on = self.soft.is_some();
        std::mem::replace(&mut self.receiver.soft, on) != on
    }

    /// What [`ShadowMap::set_soft`] last set.
    pub(crate) const fn soft(&self) -> Option<[f32; 2]> {
        self.soft
    }

    /// Writes the receivers' lights for a frame `view`'s camera sees, itself
    /// and mirrored in the sea at `view`'s z, on a map that doubles its light
    /// `doubling` times, and records the shadows in their light behind this
    /// frame's contact mask. Without lights only the soft edges' pipelines read
    /// them, and find none.
    fn record_point_lights(
        &mut self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        view: (&CameraRelative, Option<f32>),
        (doubling, props): (f32, f32),
        gpu: Option<&crate::gpu_timing::GpuTimer>,
    ) -> Result<(), RenderError> {
        let shadows = self.point_lights.as_ref().is_some_and(|l| l.shadows);
        if let Some(contact) = self.contact.as_mut() {
            if shadows {
                contact.fires_ahead()?;
            } else {
                contact.drop_fires();
            }
        }
        let none = PointLights::default();
        let Some(lights) = self.point_lights.as_ref().or(self.soft.map(|_| &none)) else {
            return Ok(());
        };
        let mut block = PointLightUniform::new(lights, view, doubling);
        if shadows
            && block.lights_any()
            && let (Some(contact), Some(frame)) = (self.contact.as_mut(), &self.contact_frame)
            && contact.record_fires(builder, view.0, frame, &self.receiver.lights.uniform, gpu)?
        {
            block.shade(frame, view.0.camera_pos);
        }
        self.receiver.lights.fill(&self.device, &block, props)
    }

    /// Whether the passes of the shadows in the light of fires are held.
    #[cfg(test)]
    pub(crate) fn holds_fire_shadows(&self) -> bool {
        self.contact.as_ref().is_some_and(|c| c.holds_fires())
    }

    /// Whether their pipelines are built.
    #[cfg(test)]
    pub(crate) fn built_fire_shadows(&self) -> bool {
        self.contact.as_ref().is_some_and(|c| c.built_fires())
    }

    /// As with contact shadows and ambient occlusion off.
    #[cfg(test)]
    pub(crate) fn drop_contact(&mut self) {
        self.contact = None;
    }

    /// This frame's camera prepass, for the air's fog
    /// ([`crate::fog`]): its depth, its clip to camera-relative world and its
    /// extent. `None` when neither the contact pass nor the fog drew one this
    /// frame.
    pub(crate) fn fog_depth(&self) -> Option<crate::fog::FogDepth> {
        // The contact pass's prepass, else the fog's own.
        let ((view, sampler), (view_proj, size)) = match self.contact_frame {
            Some(frame) => (
                self.contact.as_ref()?.prepass_depth(),
                (frame.view_proj, frame.extent),
            ),
            None => (self.fog_prepass.as_ref()?.depth(), self.fog_frame?),
        };
        let inverse = math::invert(math::widen_matrix(view_proj))?;
        Some(crate::fog::FogDepth {
            view,
            sampler,
            inverse: inverse.map(|column| column.map(math::narrow)),
            view_proj,
            size,
            shadow: self.receiver(),
        })
    }

    /// This frame's depth of the see-through parts alone, which
    /// [`ShadowMap::fog_depth`]'s solid world leaves out: as many pixels of an
    /// image as large. `None` when none is in view, or neither Day and Night's
    /// finish, its glow nor the weather's dust asks.
    pub(crate) fn cloth_depth(&self) -> Option<Arc<ImageView>> {
        let prepass = self.cloth_prepass.as_ref().filter(|_| self.cloth_drawn)?;
        Some(prepass.depth().0)
    }

    /// Whether the occlusion map is kept ([`ShadowMap::set_occlusion`]).
    #[must_use]
    pub fn occlusion_on(&self) -> bool {
        self.occlusion.is_some()
    }

    /// The occlusion maps' heights last read back, the fine map's first
    /// (none while off, and until the first draws' readbacks are done).
    #[must_use]
    pub fn occlusion_heights(&self) -> Vec<Arc<occlusion::OcclusionHeights>> {
        self.occlusion
            .as_ref()
            .map_or_else(Vec::new, |held| held.heights())
    }

    /// This frame's cascades (empty without a fitted box).
    #[must_use]
    pub fn cascades(&self) -> &[Cascade] {
        &self.cascades
    }

    fn write_uniform(&self, value: &ShadowUniform) -> Result<(), RenderError> {
        // Behind the frame gate.
        let gate = self.device.frame_gate();
        gate.write_value(&self.receiver.uniform, *value, "map the shadow uniform")?;
        // The probe faces' copy, untinted.
        if let Some(faces) = self.receiver.faces_uniform.as_ref() {
            gate.write_value(
                faces,
                ShadowUniform {
                    params2: [value.params2[0], value.params2[1], 0.0, value.params2[3]],
                    ..*value
                },
                "map the probe faces' shadow uniform",
            )?;
        }
        Ok(())
    }

    /// What this map takes of its casters.
    const fn kind(&self) -> MapKind {
        MapKind {
            normals: self.normals.is_some(),
            culls: self.culls,
        }
    }

    /// The caster pipeline for one vertex layout, built once. A build here is
    /// a record-time build (`mesh::registry`'s counter)
    /// unless [`ShadowMap::prepare_pipelines`] asked first; with
    /// [`ShadowMap::set_async_pipelines`] it runs on a worker and the caster
    /// waits (`None`).
    fn pipeline(&mut self, key: CasterKey) -> Result<Option<Arc<GraphicsPipeline>>, RenderError> {
        self.pipeline_at(key, crate::mesh::registry::BuildSite::Record)
    }

    fn pipeline_at(
        &mut self,
        key: CasterKey,
        site: crate::mesh::registry::BuildSite,
    ) -> Result<Option<Arc<GraphicsPipeline>>, RenderError> {
        let (device, subpass, settings) =
            (self.device.clone(), self.subpass.clone(), self.settings);
        self.pipelines.get_or_build(
            key,
            (self.device.mesh_pipelines_shared(), site),
            Box::new(move || caster_pipeline(&device, &subpass, &settings, key)),
        )
    }

    /// Builds a record's missing caster pipelines on a worker, the caster
    /// waiting, rather than inside the record (the window).
    pub fn set_async_pipelines(&mut self, on: bool) {
        self.pipelines.set_background(on);
        if let Some(indirect) = self.indirect.as_mut() {
            indirect.set_async_pipelines(on);
        }
        if let Some(transmit) = self.transmit.as_mut() {
            transmit.set_background(on);
        }
        if let Some(contact) = self.contact.as_mut() {
            contact.set_async_fires(on);
        }
    }

    /// The world's pixels per frame pixel (`crate::render_scale`),
    /// which the AO's far fade (frame pixels) takes.
    pub fn set_render_scale(&mut self, px: f32) {
        if let Some(contact) = self.contact.as_mut() {
            contact.px_scale = px;
        }
    }

    /// Builds now every caster pipeline a record can ask for: the terrain's
    /// (when `terrain`) and every caster's indirect one in `casters`, culled
    /// or not, posed or not, keyed exactly as [`ShadowMap::record`] keys
    /// them. Returns the distinct keys.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if a pipeline cannot be built.
    pub(crate) fn prepare_pipelines(
        &mut self,
        terrain: bool,
        casters: &[ShadowCaster<'_>],
    ) -> Result<usize, RenderError> {
        let mut keys: Vec<CasterKey> = Vec::new();
        let kind = self.kind();
        if terrain {
            keys.push(terrain_key(kind));
        }
        // Side by side, as the mesh pipelines (`registry::build_side_by_side`).
        let (pipelines, device, subpass, settings) =
            (&self.pipelines, &self.device, &self.subpass, self.settings);
        crate::mesh::registry::build_side_by_side(&keys, |&key| {
            let (device_c, subpass_c) = (device.clone(), subpass.clone());
            pipelines
                .get_or_build(
                    key,
                    (
                        device.mesh_pipelines_shared(),
                        crate::mesh::registry::BuildSite::Load,
                    ),
                    Box::new(move || caster_pipeline(&device_c, &subpass_c, &settings, key)),
                )
                .map(drop)
        })?;
        let mut indirect_keys: Vec<indirect::IndirectKey> = Vec::new();
        if let Some(held) = self.indirect.as_mut() {
            for caster in casters {
                // A posed caster draws rigid on a frame whose palette is
                // empty, so it can ask for either key.
                indirect_keys.push(indirect::indirect_key(caster, false, kind));
                if caster.posed.is_some() {
                    indirect_keys.push(indirect::indirect_key(caster, true, kind));
                }
            }
            indirect_keys.sort_unstable();
            indirect_keys.dedup();
            let target = indirect::Target {
                device: &self.device,
                subpass: &self.subpass,
                settings: &self.settings,
                kind,
            };
            for &key in &indirect_keys {
                held.pipeline_at(&target, key, crate::mesh::registry::BuildSite::Load)?;
            }
        }
        // The prepass draws the same
        // casters through its own map (normals on).
        let prepass = match self.contact.as_mut() {
            Some(contact) => contact.prepare_pipelines(terrain, casters)?,
            None => 0,
        };
        Ok(keys
            .len()
            .saturating_add(indirect_keys.len())
            .saturating_add(prepass))
    }
}

#[cfg(test)]
mod posed_rows_tests;
#[cfg(test)]
mod tests;
