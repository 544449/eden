//! The game's selection ring: the decal under a hovered or selected agent.
//!
//! The per-pixel maths (texgen, the two-pass fold, alpha test, fog) is Eden's;
//! the art constants, the `−0.5` lift, the consider colours and the float
//! precision are the client's.
//!
//! # The mechanism
//!
//! The client's map overlay draws the ground's own triangles under a
//! circle again, lifted `0.5` units, with a world-XY texture matrix per layer
//! animated by its layer transform. This module does the same: [`RingGround`]
//! hands back the triangles, [`SelectRingPass::draw`] draws them with
//! `select_ring.{vert,frag}` — blend row 7, depth tested, not written, cull
//! CCW ([`RING_CULL`]) — in band 4, before the water.
//!
//! # Renderer-neutral in
//!
//! A ring arrives as a [`SelectionRing`]: a centre, a radius, a facing, an ARGB
//! colour and a [`SelectArt`]. What an agent *is* — its class, allegiance and
//! selection state — is the caller's; [`select_colour`] and the `CONSIDER_*`
//! constants are the client's tables for it, as data.

mod ground;

use std::sync::Arc;

use vulkano::{
    buffer::{BufferUsage, Subbuffer},
    command_buffer::AutoCommandBufferBuilder,
    descriptor_set::{DescriptorSet, WriteDescriptorSet},
    format::Format,
    image::{
        sampler::{
            Filter, LOD_CLAMP_NONE, Sampler, SamplerAddressMode, SamplerCreateInfo,
            SamplerMipmapMode,
        },
        view::ImageView,
    },
    pipeline::{
        GraphicsPipeline, PipelineBindPoint, PipelineLayout,
        graphics::{
            GraphicsPipelineCreateInfo, vertex_input::VertexInputState, viewport::Viewport,
        },
    },
    render_pass::Subpass,
};

pub use ground::{GroundStats, RingGround};

use crate::{
    agent_markers::MARKER_BLEND, device::RenderDevice, error::RenderError,
    terrain::pass::CameraRelative, texture,
};

/// Bytes per ring vertex: `float3` position, `D3DCOLOR` colour.
pub const VERTEX_STRIDE: u32 = 16;
/// Byte offset of the colour in a ring vertex.
const COLOUR_OFFSET: u32 = 12;

/// Floats in the push block: a `mat4` and four `vec4`s, 128 bytes — the
/// guaranteed `maxPushConstantsSize`.
pub const PUSH_FLOATS: usize = 32;

/// Floats in the uniform block: the fog operands and colour.
pub const SHADING_FLOATS: usize = 8;

/// Fog operands that fog nothing: `f = 0 · depth + 1` (`TerrainEnv::unfogged`).
const UNFOGGED: [f32; 4] = [0.0, 1.0, 0.0, 0.0];

/// The overlay material's cull: CCW, the client's default for material flags
/// `0x40` (neither the no-cull `0x80` nor the CW `0x200000` bit).
pub const RING_CULL: crate::FaceCull = crate::FaceCull::Ccw;

/// The client's world translate on the overlay model, `(0, 0, −0.5)`. Up is
/// `−Z`, so the ring sits half a unit above the ground it
/// copies.
pub const CLIENT_Z_TRANSLATE: f32 = -0.5;

/// The smallest radius the client keeps.
pub const MIN_RADIUS: f32 = 1.0;

/// The layer transform's `2π`: the double `0x401921FB60000000`,
/// which is `6.2831855f` widened.
const TWO_PI: f32 = 6.283_185_5;
/// The layer transform's scale-pulse numerator and base, the double `2.0`
/// (a client constant).
const SCALE_PULSE_BASE: f32 = 2.0;
/// The layer transform's alpha-pulse half.
const ALPHA_PULSE_HALF: f32 = 0.5;
/// The uv scale numerator: `uv_scale = 0.5 / radius`.
const UV_SCALE_NUMERATOR: f32 = 0.5;
/// The most layers any selection art has (art 1).
pub const MAX_LAYERS: usize = 2;
/// Arts 0 and 2 have one layer.
const ONE_LAYER: usize = 1;
/// A byte channel's full scale.
const CHANNEL_MAX: f32 = 255.0;

/// Overlay layer flags bit: the alpha pulse runs.
pub const LAYER_ALPHA_PULSE: u32 = 0x01;
/// Overlay layer flags bit: MODULATE.
pub const LAYER_MODULATE: u32 = 0x02;
/// Overlay layer flags bit: the texture-scale pulse runs.
pub const LAYER_SCALE_PULSE: u32 = 0x04;
/// Overlay layer flags bit: OR'd into texop 7.
pub const LAYER_TEX_OP_BIT: u32 = 0x08;
/// Overlay layer flags bit: the texture matrix rotates at `rot_speed`.
pub const LAYER_ROTATE: u32 = 0x10;

/// One overlay layer's animation (the texture lives in [`RingArt::image`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RingLayer {
    /// `LAYER_*` bits.
    pub flags: u32,
    /// The alpha pulse's amplitude.
    pub alpha_amp: f32,
    /// The alpha pulse's phase.
    pub alpha_phase: f32,
    /// The alpha pulse's frequency, cycles per second.
    pub alpha_freq: f32,
    /// The scale pulse's amplitude.
    pub scale_amp: f32,
    /// The scale pulse's phase, seconds.
    pub scale_phase: f32,
    /// The scale pulse's frequency, cycles per second.
    pub scale_freq: f32,
    /// Rotation speed, radians per second.
    pub rot_speed: f32,
}

/// The defaults every layer starts from. `flags` is not one of them: Eden's 0.
const LAYER_DEFAULTS: RingLayer = RingLayer {
    flags: 0,
    alpha_amp: f32::from_bits(0x3f00_0000),
    alpha_phase: f32::from_bits(0x0000_0000),
    alpha_freq: f32::from_bits(0x3f00_0000),
    scale_amp: f32::from_bits(0x3dcc_cccd),
    scale_phase: f32::from_bits(0x0000_0000),
    scale_freq: f32::from_bits(0x4000_0000),
    rot_speed: f32::from_bits(0x3f49_0fdb),
};

/// Art 1's scale-pulse amplitude (`0x3E800000`).
const PULSE_SCALE_AMP: f32 = 0.25;
/// Art 1's scale-pulse frequency, `0x3EAAAAAB`: one cycle per 3 s.
const PULSE_SCALE_FREQ: f32 = 0.333_333_34;
/// Art 1's layer-1 phase, `0x3FC00000`: half a cycle behind layer 0.
const PULSE_LAYER1_PHASE: f32 = 1.5;
/// Art 0's rotation speed (`0x3F490FDB`): 8 s a turn.
const SPIN_ROT_SPEED: f32 = std::f32::consts::FRAC_PI_4;
/// Art 0's layer flags.
const SPIN_FLAGS: u32 = LAYER_ROTATE | LAYER_MODULATE;
/// Art 1's layer flags, both layers.
const PULSE_FLAGS: u32 = LAYER_SCALE_PULSE | LAYER_MODULATE;
/// Art 2's layer flags.
const STATIC_FLAGS: u32 = LAYER_MODULATE;

/// Which image an art samples. The caller decodes the `.dat` file named on
/// each variant and hands it to [`SelectRingPass::set_image`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RingImage {
    /// `.dat` 9091: art 0.
    Spin,
    /// `.dat` 9089: arts 1 and 2.
    Pulse,
}

/// The select art.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SelectArt {
    /// Art 0, one rotating layer of 9091 — a living enemy in the
    /// player-versus-player case.
    Spin,
    /// Art 1, two antiphase breathing layers of 9089 — everything else.
    Pulse,
    /// Art 2, one static layer of 9089 — the alpha-0 fallback.
    Static,
}

/// One art: its image and its layers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RingArt {
    /// The image every layer samples.
    pub image: RingImage,
    /// The layers; only the first `layer_count` are drawn.
    pub layers: [RingLayer; MAX_LAYERS],
    /// How many layers the art has.
    pub layer_count: usize,
}

impl SelectArt {
    /// The art, as data.
    #[must_use]
    pub const fn art(self) -> RingArt {
        match self {
            Self::Spin => RingArt {
                image: RingImage::Spin,
                layers: [
                    RingLayer {
                        flags: SPIN_FLAGS,
                        rot_speed: SPIN_ROT_SPEED,
                        ..LAYER_DEFAULTS
                    },
                    LAYER_DEFAULTS,
                ],
                layer_count: ONE_LAYER,
            },
            Self::Pulse => RingArt {
                image: RingImage::Pulse,
                layers: [
                    RingLayer {
                        flags: PULSE_FLAGS,
                        scale_amp: PULSE_SCALE_AMP,
                        scale_freq: PULSE_SCALE_FREQ,
                        ..LAYER_DEFAULTS
                    },
                    RingLayer {
                        flags: PULSE_FLAGS,
                        scale_amp: PULSE_SCALE_AMP,
                        scale_freq: PULSE_SCALE_FREQ,
                        scale_phase: PULSE_LAYER1_PHASE,
                        ..LAYER_DEFAULTS
                    },
                ],
                layer_count: MAX_LAYERS,
            },
            Self::Static => RingArt {
                image: RingImage::Pulse,
                layers: [
                    RingLayer {
                        flags: STATIC_FLAGS,
                        ..LAYER_DEFAULTS
                    },
                    LAYER_DEFAULTS,
                ],
                layer_count: ONE_LAYER,
            },
        }
    }
}

/// The consider colour, step 1, allegiance 3: red.
pub const CONSIDER_ENEMY: u32 = 0xFFFF_0000;
/// Step 1, allegiance 6.
pub const CONSIDER_ALLEGIANCE_6: u32 = 0xFFA0_FF00;
/// Step 1, any other allegiance: green.
pub const CONSIDER_FRIENDLY: u32 = 0xFF00_FF00;
/// Step 1 with character flag 8 set: grey.
pub const CONSIDER_GREY: u32 = 0xFFA0_A0A0;
/// Step 2, a player with character flag 4 set.
pub const CONSIDER_PLAYER_FLAG_4: u32 = 0xFF40_FF40;
/// Step 2, a player in a party of more than one.
pub const CONSIDER_PLAYER_PARTY: u32 = 0xFF60_60FF;
/// Step 2, a player alone.
pub const CONSIDER_PLAYER_ALONE: u32 = 0xFF9B_BEFF;
/// The gadget and item agents' select colour, both states.
pub const GADGET_ITEM_COLOUR: u32 = 0xFF00_FF00;

/// Alpha byte of a living's selected ring.
const LIVING_SELECTED_ALPHA: u32 = 0xC0;
/// Alpha byte of any hovered ring (living, gadget, item).
const HOVERED_ALPHA: u32 = 0x60;
/// Alpha byte of a selected gadget or item.
const GADGET_ITEM_SELECTED_ALPHA: u32 = 0xFF;
/// The colour's alpha byte: byte 3 of the ARGB `uint`.
const ALPHA_SHIFT: u32 = 24;
/// The colour's RGB bytes.
const RGB_MASK: u32 = 0x00FF_FFFF;

/// Why the ring exists. Selected beats hovered, so a caller with both passes
/// `Selected`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RingState {
    /// Under the pointer.
    Hovered,
    /// The primary selection.
    Selected,
}

/// Which kind of agent the colour is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RingSubject {
    /// A character, with its consider colour (a `CONSIDER_*` value).
    Living {
        /// ARGB; its alpha byte is replaced.
        consider: u32,
    },
    /// A gadget or an item agent.
    GadgetOrItem,
}

/// The ring's colour for `subject` in `state`, ARGB.
#[must_use]
pub const fn select_colour(subject: RingSubject, state: RingState) -> u32 {
    let (rgb, alpha) = match (subject, state) {
        (RingSubject::Living { consider }, RingState::Selected) => {
            (consider, LIVING_SELECTED_ALPHA)
        }
        (RingSubject::Living { consider }, RingState::Hovered) => (consider, HOVERED_ALPHA),
        (RingSubject::GadgetOrItem, RingState::Selected) => {
            (GADGET_ITEM_COLOUR, GADGET_ITEM_SELECTED_ALPHA)
        }
        (RingSubject::GadgetOrItem, RingState::Hovered) => (GADGET_ITEM_COLOUR, HOVERED_ALPHA),
    };
    (rgb & RGB_MASK) | (alpha << ALPHA_SHIFT)
}

/// One ring to draw this frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SelectionRing {
    /// The agent's world XY.
    pub centre: [f32; 2],
    /// The agent's radius; clamped to [`MIN_RADIUS`].
    pub radius: f32,
    /// The agent's facing `(cos, sin)`: the basis of a layer that does not
    /// rotate.
    pub facing: [f32; 2],
    /// ARGB, [`select_colour`]'s. Alpha `0` draws nothing, as the client.
    pub colour_argb: u32,
    /// The art.
    pub art: SelectArt,
    /// The agent's path plane: `0` draws on the terrain, any other on that prop
    /// plane's collision triangles alone ([`SelectRingPass::set_planes`]).
    pub plane: u32,
}

impl SelectionRing {
    /// The radius a new overlay keeps.
    #[must_use]
    pub fn clamped_radius(&self) -> f32 {
        self.radius.max(MIN_RADIUS)
    }
}

/// The rings' clock: seconds, advanced by every frame's `dt` and reset to `0`
/// while no overlay exists. An `f32` because the client sums it at `f32`
/// precision.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RingClock {
    seconds: f32,
}

impl RingClock {
    /// The clock gains `dt`, then resets to 0 when `any_overlay` is false.
    pub fn advance(&mut self, dt_seconds: f32, any_overlay: bool) {
        self.seconds += dt_seconds;
        if !any_overlay {
            self.seconds = 0.0;
        }
    }

    /// The clock, seconds.
    #[must_use]
    pub const fn seconds(&self) -> f32 {
        self.seconds
    }
}

/// The layer transform's scale factor `k` for `layer` at `t` (`1` when the layer
/// does not pulse). Computed in `f32`.
#[must_use]
pub fn scale_pulse(layer: &RingLayer, t: f32) -> f32 {
    if layer.flags & LAYER_SCALE_PULSE == 0 {
        return 1.0;
    }
    let theta = ((layer.scale_phase + t) * (layer.scale_freq * TWO_PI)).cos();
    SCALE_PULSE_BASE / (SCALE_PULSE_BASE - (theta + 1.0) * layer.scale_amp)
}

/// The layer transform's texture rows for one layer: `u = 0.5 + dot(.xy, d)`,
/// `v = 0.5 + dot(.zw, d)` with `d = world xy − centre`.
#[must_use]
pub fn layer_rows(ring: &SelectionRing, layer: &RingLayer, t: f32) -> [f32; 4] {
    let [cos_a, sin_a] = if layer.flags & LAYER_ROTATE == 0 {
        ring.facing
    } else {
        let angle = t * layer.rot_speed;
        [angle.cos(), angle.sin()]
    };
    let s = UV_SCALE_NUMERATOR / ring.clamped_radius() * scale_pulse(layer, t);
    // The transform basis rows (sinA, −cosA) and (cosA, sinA).
    [s * sin_a, -s * cos_a, s * cos_a, s * sin_a]
}

/// The overlay colour's alpha after the layer transform's alpha pulse, 0..=1. No
/// selection art sets the pulse; a layer that does replaces the alpha, the
/// last such layer winning.
#[must_use]
pub fn pulsed_alpha(art: &RingArt, colour_argb: u32, t: f32) -> f32 {
    let base = f32::from(alpha_byte(colour_argb)) / CHANNEL_MAX;
    art.layers
        .iter()
        .take(art.layer_count)
        .filter(|layer| layer.flags & LAYER_ALPHA_PULSE != 0)
        .fold(base, |_, layer| {
            let theta = ((layer.alpha_phase + t) * (layer.alpha_freq * TWO_PI)).cos();
            (1.0 - ALPHA_PULSE_HALF * layer.alpha_amp * (theta + 1.0)) * base
        })
}

fn alpha_byte(colour_argb: u32) -> u8 {
    colour_argb.to_be_bytes().first().copied().unwrap_or(0)
}

/// What one frame of rings is seen with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RingFrame {
    /// The terrain's camera: the lifted copy must project as the ground does.
    pub camera: CameraRelative,
    /// [`RingClock::seconds`].
    pub time: f32,
    /// The terrain's fog operands (`TerrainEnv::fog_params`).
    pub fog_params: [f32; 4],
    /// The terrain's fog colour (`TerrainEnv::fog_colour`).
    pub fog_colour: [f32; 4],
}

impl RingFrame {
    /// Seen with `camera` at `time`, fogged as the terrain under `env`.
    #[must_use]
    pub const fn new(camera: CameraRelative, time: f32, env: &crate::light::TerrainEnv) -> Self {
        Self {
            camera,
            time,
            fog_params: env.fog_params,
            fog_colour: env.fog_colour,
        }
    }
}

/// The push block both stages declare, for one ring.
#[must_use]
pub fn push_block(ring: &SelectionRing, frame: &RingFrame) -> [f32; PUSH_FLOATS] {
    let art = ring.art.art();
    let [l0, l1] = art.layers;
    let rows0 = layer_rows(ring, &l0, frame.time);
    let rows1 = if art.layer_count > 1 {
        layer_rows(ring, &l1, frame.time)
    } else {
        rows0
    };
    let [ex, ey, ez] = frame.camera.camera_pos;
    #[expect(
        clippy::cast_precision_loss,
        reason = "a layer count of at most MAX_LAYERS"
    )]
    let cam = [ex, ey, ez, art.layer_count as f32];
    let [cx, cy] = ring.centre;
    let geometry = [cx, cy, ring.clamped_radius(), 0.0];
    let mut values = frame
        .camera
        .view_proj
        .into_iter()
        .flatten()
        .chain(cam)
        .chain(geometry)
        .chain(rows0)
        .chain(rows1);
    core::array::from_fn(|_| values.next().unwrap_or(0.0))
}

/// The ring's vertex colour: the ARGB with the pulsed alpha, little-endian, so
/// `B8G8R8A8_UNORM` reads it back as R, G, B, A.
fn vertex_colour(ring: &SelectionRing, t: f32) -> [u8; 4] {
    let alpha = pulsed_alpha(&ring.art.art(), ring.colour_argb, t);
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to 0..=255 first; the client's own float-to-byte"
    )]
    let byte = (alpha.clamp(0.0, 1.0) * CHANNEL_MAX) as u8;
    let [b, g, r, _] = ring.colour_argb.to_le_bytes();
    [b, g, r, byte]
}

/// What the last [`SelectRingPass::draw`] did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RingStats {
    /// Rings drawn.
    pub drawn: usize,
    /// Alpha 0: the client skips these too.
    pub zero_alpha: usize,
    /// Their art's image was never set.
    pub no_image: usize,
    /// No ground triangle under the footprint (or no ground loaded).
    pub no_ground: usize,
    /// Triangles drawn, all rings.
    pub triangles: usize,
}

/// The rings of one frame.
#[derive(Debug)]
struct DrawnRings {
    vertices: Subbuffer<[u8]>,
    /// Each with its first vertex and how many it has.
    rings: Vec<(SelectionRing, u32, u32)>,
    /// The box round each one's ground.
    boxes: Vec<[[f32; 3]; 8]>,
    frame: RingFrame,
}

/// The ring pipeline, its images and the map's ground.
#[derive(Debug)]
pub struct SelectRingPass {
    device: RenderDevice,
    pipeline: crate::antialias::WorldPipeline,
    layout: Arc<PipelineLayout>,
    sampler: Arc<Sampler>,
    shading: Subbuffer<[f32]>,
    /// What `shading` holds.
    fog: [f32; SHADING_FLOATS],
    spin: Option<(Arc<ImageView>, Arc<DescriptorSet>)>,
    pulse: Option<(Arc<ImageView>, Arc<DescriptorSet>)>,
    ground: RingGround,
    stats: RingStats,
    /// What the last [`SelectRingPass::draw`] drew.
    drawn: Option<DrawnRings>,
    /// The client's character shadows, overlays on the same
    /// ground ([`crate::agent_shadow`]), drawn ahead of the rings.
    shadows: crate::agent_shadow::AgentShadowPass,
}

impl SelectRingPass {
    /// Builds the pipeline for `subpass`, unfogged, with no image and no
    /// ground.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for any device failure.
    pub fn new(device: &RenderDevice, subpass: &Subpass) -> Result<Self, RenderError> {
        let vk = device.device();
        let stages = [
            crate::shaders::stage!(vk, "select_ring.vert")?,
            crate::shaders::stage!(vk, "select_ring.frag")?,
        ];
        let layout = crate::pipeline_util::derived_layout(
            vk,
            &stages,
            [
                "derive the ring pipeline layout",
                "create the ring pipeline layout",
            ],
        )?;
        // Material flags `0x40`: neither the no-cull nor the CW bit, so the
        // client culls CCW, the default; the ground
        // triangles it redraws are wound as the terrain's, which culls CCW too.
        // Band 4, translucent: tested against the ground and anything
        // standing on it, never written.
        // Row 7 for every art: the shore's row, its alpha kept as coverage
        // ([`SelectRingPass::draw_again`]).
        let pipeline = crate::antialias::WorldPipeline::new(
            vk,
            GraphicsPipelineCreateInfo {
                rasterization_state: Some(RING_CULL.rasterization()),
                ..crate::pipeline_util::blended_overlay_info(
                    stages,
                    vertex_input_state(),
                    subpass,
                    &layout,
                    MARKER_BLEND,
                )
            },
        )
        .map_err(RenderError::vulkan("create the ring pipeline"))?;
        let sampler = ring_sampler(device)?;
        let fog = shading_block(UNFOGGED, [0.0; 4]);
        let shading = uniform(device, fog)?;
        Ok(Self {
            device: device.clone(),
            pipeline,
            layout,
            sampler,
            shading,
            fog,
            spin: None,
            pulse: None,
            ground: RingGround::default(),
            stats: RingStats::default(),
            drawn: None,
            shadows: crate::agent_shadow::AgentShadowPass::new(device, subpass)?,
        })
    }

    /// The character shadows drawn with the rings.
    pub fn agent_shadows(&mut self) -> &mut crate::agent_shadow::AgentShadowPass {
        &mut self.shadows
    }

    /// The pipeline, for state inspection.
    #[must_use]
    pub fn pipeline(&self) -> &Arc<GraphicsPipeline> {
        &self.pipeline
    }

    /// The pipeline for `subpass`'s sample count (`crate::antialias`).
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if it will not build.
    pub(crate) fn set_subpass(&mut self, subpass: &Subpass) -> Result<(), RenderError> {
        self.pipeline = self
            .pipeline
            .rebuilt(subpass)
            .map_err(RenderError::vulkan("rebuild the ring pipeline"))?;
        self.shadows.set_subpass(subpass)
    }

    /// Uploads `image` (RGBA8, level 0; mips are generated).
    ///
    /// # Errors
    ///
    /// [`RenderError::TextureSizeMismatch`] for a short buffer, and
    /// [`RenderError::Vulkan`] for any device failure.
    pub fn set_image(
        &mut self,
        image: RingImage,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) -> Result<(), RenderError> {
        texture::check_rgba8_len(width, height, rgba)?;
        let view = upload_texture(&self.device, width, height, rgba)?;
        let set = descriptor_set(
            &self.device,
            &self.layout,
            &self.shading,
            &self.sampler,
            &view,
        )?;
        *self.image_slot(image) = Some((view, set));
        Ok(())
    }

    /// Rewrites the fog block when `frame`'s differs from the one bound: a map
    /// change, or each frame while the zone's haze blends.
    fn sync_fog(&mut self, frame: &RingFrame) -> Result<(), RenderError> {
        let block = shading_block(frame.fog_params, frame.fog_colour);
        // Bit-exact on purpose: any change at all rebuilds the block.
        if block.map(f32::to_bits) == self.fog.map(f32::to_bits) {
            return Ok(());
        }
        self.shading = uniform(&self.device, block)?;
        self.fog = block;
        for image in [RingImage::Spin, RingImage::Pulse] {
            let view = self
                .image_slot(image)
                .as_ref()
                .map(|(view, _)| Arc::clone(view));
            if let Some(view) = view {
                let set = descriptor_set(
                    &self.device,
                    &self.layout,
                    &self.shading,
                    &self.sampler,
                    &view,
                )?;
                *self.image_slot(image) = Some((view, set));
            }
        }
        Ok(())
    }

    /// Replaces the ground (once per map); returns what it kept.
    pub fn set_ground(&mut self, mesh: &crate::terrain::TerrainMesh) -> GroundStats {
        let (ground, stats) = RingGround::from_terrain(mesh);
        self.ground = ground.with_planes_of(std::mem::take(&mut self.ground));
        stats
    }

    /// Replaces the prop planes' triangles (per path plane, world-space
    /// corners, three per triangle; `eden_client::pick::MapPick::
    /// plane_triangles`); returns how many triangles it kept. The terrain
    /// stays.
    pub fn set_planes(&mut self, planes: Vec<(u32, Vec<[f32; 3]>)>) -> usize {
        self.ground.set_planes(planes)
    }

    /// Drops the ground: a map change, or a map with no terrain.
    pub fn clear_ground(&mut self) {
        self.ground = RingGround::default();
    }

    /// What the last [`SelectRingPass::draw`] did.
    #[must_use]
    pub const fn last_stats(&self) -> RingStats {
        self.stats
    }

    fn image_slot(
        &mut self,
        image: RingImage,
    ) -> &mut Option<(Arc<ImageView>, Arc<DescriptorSet>)> {
        match image {
            RingImage::Spin => &mut self.spin,
            RingImage::Pulse => &mut self.pulse,
        }
    }

    fn set_for(&self, image: RingImage) -> Option<&Arc<DescriptorSet>> {
        match image {
            RingImage::Spin => self.spin.as_ref(),
            RingImage::Pulse => self.pulse.as_ref(),
        }
        .map(|(_, set)| set)
    }

    /// Records every ring into the render pass the caller has begun, over a
    /// full `extent` viewport; nothing is recorded when no ring can draw.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for any allocation or recording failure, or an
    /// extent past any viewport.
    pub fn draw<L>(
        &mut self,
        builder: &mut AutoCommandBufferBuilder<L>,
        extent: [u32; 2],
        rings: &[SelectionRing],
        frame: &RingFrame,
    ) -> Result<(), RenderError> {
        self.drawn = None;
        // The agents' shadows under the rings.
        self.shadows.draw(builder, extent, &self.ground, frame)?;
        self.sync_fog(frame)?;
        let mut stats = RingStats::default();
        let mut corners: Vec<[f32; 3]> = Vec::new();
        let mut vertices: Vec<u8> = Vec::new();
        let mut draws: Vec<(SelectionRing, u32, u32)> = Vec::new();
        let mut boxes = Vec::new();
        for ring in rings {
            if alpha_byte(ring.colour_argb) == 0 {
                stats.zero_alpha = stats.zero_alpha.saturating_add(1);
                continue;
            }
            if self.set_for(ring.art.art().image).is_none() {
                stats.no_image = stats.no_image.saturating_add(1);
                continue;
            }
            corners.clear();
            // The overlay's geometry query: a prop plane takes its own
            // triangles, never the terrain's.
            let triangles = if ring.plane == 0 {
                self.ground
                    .query(ring.centre, ring.clamped_radius(), &mut corners)
            } else {
                self.ground.query_plane(
                    ring.plane,
                    ring.centre,
                    ring.clamped_radius(),
                    &mut corners,
                )
            };
            if triangles == 0 {
                stats.no_ground = stats.no_ground.saturating_add(1);
                continue;
            }
            let first = vertex_count(&vertices);
            let colour = vertex_colour(ring, frame.time);
            for [x, y, z] in &corners {
                for value in [*x, *y, z + CLIENT_Z_TRANSLATE] {
                    vertices.extend_from_slice(&value.to_le_bytes());
                }
                vertices.extend_from_slice(&colour);
            }
            let count = vertex_count(&vertices).saturating_sub(first);
            draws.push((*ring, first, count));
            boxes.push(ground_box(ring, &corners));
            stats.drawn = stats.drawn.saturating_add(1);
            stats.triangles = stats.triangles.saturating_add(triangles);
        }
        self.stats = stats;
        if draws.is_empty() {
            return Ok(());
        }
        let buffer = crate::host_buffer::written(
            self.device.memory_allocator(),
            BufferUsage::VERTEX_BUFFER,
            vertices,
            "allocate the ring vertex buffer",
        )?;
        self.drawn = Some(DrawnRings {
            vertices: buffer,
            rings: draws,
            boxes,
            frame: *frame,
        });
        self.draw_again(builder, extent)
    }

    /// The pixels of a frame of `extent` that the rings of the last
    /// [`Self::draw`] can cover; `None`: none is on it.
    pub(crate) fn area(&self, extent: [u32; 2]) -> Option<crate::marker_layer::Area> {
        let drawn = self.drawn.as_ref()?;
        let boxes = drawn.boxes.iter().map(|corners| corners.iter().copied());
        crate::marker_layer::area_of(boxes, &drawn.frame.camera, extent)
    }

    /// Records the rings of the last [`Self::draw`] again, without the agents'
    /// shadows: in a clear picture its alpha is how much they cover.
    ///
    /// # Errors
    ///
    /// As [`Self::draw`].
    pub(crate) fn draw_again<L>(
        &self,
        builder: &mut AutoCommandBufferBuilder<L>,
        extent: [u32; 2],
    ) -> Result<(), RenderError> {
        let Some(drawn) = self.drawn.as_ref() else {
            return Ok(());
        };
        builder
            .set_viewport(0, [viewport(extent)?].into_iter().collect())
            .map_err(RenderError::vulkan("set the ring viewport"))?
            .bind_pipeline_graphics(Arc::clone(&self.pipeline))
            .map_err(RenderError::vulkan("bind the ring pipeline"))?
            .bind_vertex_buffers(0, drawn.vertices.clone())
            .map_err(RenderError::vulkan("bind the ring vertices"))?;
        for &(ring, first, count) in &drawn.rings {
            let Some(set) = self.set_for(ring.art.art().image) else {
                continue;
            };
            builder
                .bind_descriptor_sets(
                    PipelineBindPoint::Graphics,
                    Arc::clone(&self.layout),
                    0,
                    Arc::clone(set),
                )
                .map_err(RenderError::vulkan("bind the ring descriptor set"))?
                .push_constants(Arc::clone(&self.layout), 0, push_block(&ring, &drawn.frame))
                .map_err(RenderError::vulkan("push the ring constants"))?;
            // SAFETY: `first + count` vertices were written to the buffer
            // bound above for this ring, whole triangles each, and the
            // pipeline reads only binding 0 at `VERTEX_STRIDE`.
            unsafe { builder.draw(count, 1, first, 0) }
                .map_err(RenderError::vulkan("record a ring draw"))?;
        }
        Ok(())
    }
}

/// The box round what `ring` covers of the ground whose triangles have those
/// `corners`.
fn ground_box(ring: &SelectionRing, corners: &[[f32; 3]]) -> [[f32; 3]; 8] {
    let ([x, y], radius) = (ring.centre, ring.clamped_radius());
    let (low, high) = corners
        .iter()
        .map(|[.., z]| z + CLIENT_Z_TRANSLATE)
        .fold((f32::MAX, f32::MIN), |(low, high), z| {
            (low.min(z), high.max(z))
        });
    crate::marker_layer::corners_of((
        [x - radius, y - radius, low],
        [x + radius, y + radius, high],
    ))
}

/// A full-target viewport, in the shape [`crate::offscreen`] uses.
pub(crate) fn viewport(extent: [u32; 2]) -> Result<Viewport, RenderError> {
    let side = |value: u32| {
        u16::try_from(value)
            .map(f32::from)
            .map_err(|_| RenderError::Vulkan {
                context: "narrow the ring viewport extent",
                source: format!("extent {value} exceeds any supported viewport dimension").into(),
            })
    };
    let [width, height] = extent;
    Ok(Viewport {
        offset: [0.0, 0.0],
        extent: [side(width)?, side(height)?],
        depth_range: 0.0..=1.0,
    })
}

/// Whole vertices in `bytes`.
pub(crate) fn vertex_count(bytes: &[u8]) -> u32 {
    let stride = usize::try_from(VERTEX_STRIDE).unwrap_or(usize::MAX);
    bytes
        .len()
        .checked_div(stride)
        .and_then(|n| u32::try_from(n).ok())
        .unwrap_or(0)
}

/// The uniform block: fog operands, fog colour.
#[must_use]
pub fn shading_block(fog_params: [f32; 4], fog_colour: [f32; 4]) -> [f32; SHADING_FLOATS] {
    let mut values = fog_params.into_iter().chain(fog_colour);
    core::array::from_fn(|_| values.next().unwrap_or(0.0))
}

/// `pos` `R32G32B32_SFLOAT` @0, `D3DCOLOR` as `B8G8R8A8_UNORM` @12.
pub(crate) fn vertex_input_state() -> VertexInputState {
    crate::pipeline_util::vertex_input(
        VERTEX_STRIDE,
        &[
            (Format::R32G32B32_SFLOAT, 0),
            (Format::B8G8R8A8_UNORM, COLOUR_OFFSET),
        ],
    )
}

/// CLAMP on both axes, linear with mips: one image across the diameter, never a
/// tiled grid of rings.
pub(crate) fn ring_sampler(device: &RenderDevice) -> Result<Arc<Sampler>, RenderError> {
    Sampler::new(
        Arc::clone(device.device()),
        SamplerCreateInfo {
            mag_filter: Filter::Linear,
            min_filter: Filter::Linear,
            mipmap_mode: SamplerMipmapMode::Linear,
            lod: 0.0..=LOD_CLAMP_NONE,
            address_mode: [SamplerAddressMode::ClampToEdge; 3],
            ..Default::default()
        },
    )
    .map_err(RenderError::vulkan("create the ring sampler"))
}

pub(crate) fn uniform(
    device: &RenderDevice,
    block: [f32; SHADING_FLOATS],
) -> Result<Subbuffer<[f32]>, RenderError> {
    crate::host_buffer::written(
        device.memory_allocator(),
        BufferUsage::UNIFORM_BUFFER,
        block,
        "allocate the ring shading buffer",
    )
}

fn descriptor_set(
    device: &RenderDevice,
    layout: &Arc<PipelineLayout>,
    shading: &Subbuffer<[f32]>,
    sampler: &Arc<Sampler>,
    view: &Arc<ImageView>,
) -> Result<Arc<DescriptorSet>, RenderError> {
    let set_layout = layout.set_layouts().first().ok_or(RenderError::Vulkan {
        context: "find the ring descriptor set layout",
        source: "the ring pipeline declares no set 0".into(),
    })?;
    DescriptorSet::new(
        device.descriptor_set_allocator(),
        Arc::clone(set_layout),
        [
            WriteDescriptorSet::buffer(0, shading.clone()),
            WriteDescriptorSet::image_view_sampler(1, Arc::clone(view), Arc::clone(sampler)),
        ],
        [],
    )
    .map_err(RenderError::vulkan("create the ring descriptor set"))
}

/// Uploads one ring image with a generated mip chain and waits.
pub(crate) fn upload_texture(
    device: &RenderDevice,
    width: u32,
    height: u32,
    rgba: &[u8],
) -> Result<Arc<ImageView>, RenderError> {
    crate::submit::run_now(
        device,
        crate::submit::contexts!("the ring image upload"),
        |builder| {
            texture::upload_rgba8(
                device,
                builder,
                width,
                height,
                rgba,
                texture::MipChain::Generated,
            )
        },
    )
}

#[cfg(test)]
mod tests;
