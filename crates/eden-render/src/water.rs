//! The game's open water, drawn.
//!
//! The values are the client's: its LEGACY water
//! material, the one a D3D9 device draws (`shaders/water.vert`,
//! `shaders/water.frag`): one pass, blend `SRC_ALPHA / INV_SRC_ALPHA` with an
//! alpha test `>= 1/255` ([`ALPHA_TEST_MIN`]), every sampler MAG/MIN LINEAR and
//! MIP POINT, sort order 5; the Fresnel ramp's generator ([`fresnel_ramp`],
//! nine levels) and the per-frame scale constants. Two easy mistakes are named
//! below; see "Two traps".
//!
//! # What this draws
//!
//! The disc [`crate::water::disc::build_water_disc`] builds, textured by the
//! map's authored pattern layer (not displaced: the pattern's bump matrix is
//! never set on D3D9), tinted by `waterPattern`, and made opaque at grazing
//! angles by a Fresnel ramp scaled by `waterAbsorption.a`. The haze is
//! clamped per vertex, as the client's vertex program does.
//!
//! The planar **reflection** is `crate::water::reflect`'s mirrored target (sky,
//! terrain and opaque props); without one its colour is the client's own
//! cleared black. The legacy material has no sun-glitter pass, so technique 4
//! draws none.
//!
//! # THE LIGHTING RULE, AND IT IS THE OPPOSITE OF FOLIAGE'S
//!
//! Water is a client model in the environment's **zone B**, whose flags word is
//! `1` — bit 0 being *"do not fall back to the default zone"*. So water sees
//! the environment sun and **not one point light**, where props and foliage
//! fall through a `NULL` model light zone to the *default* zone and pick up
//! every map point light and torch whose `[pos ± far]` box overlaps their
//! bound.
//!
//! **In this pass that rule is not a weight — it is the reason there is no
//! light input at all.** The sun reaches water through exactly one constant,
//! the specular colour `specular_intensity · sunRGB`, and the legacy material's
//! one pass does not read it. So the client's water is literally unlit on a
//! D3D9 device.
//!
//! [`WaterFrame`] therefore has no light field and [`WaterPass`] binds no light
//! buffer, and that is asserted rather than left to read right:
//! `the_push_block_is_the_layout_both_shader_stages_declare` fixes the push
//! block's width and every slot in it, and
//! `the_descriptor_set_carries_no_light_binding` fixes the bindings. A
//! water surface routed through [`MeshPass`](crate::MeshPass) instead would
//! pick up the default zone's omni slots and look *deliberate*.
//!
//! # Two traps
//!
//! * **The disc radius.** The drawn radius is
//!   [`crate::water::disc::WATER_DISC_RADIUS`] = 33941 and
//!   [`crate::water::disc::WATER_PLACEHOLDER_RADIUS`] never reaches a disc.
//! * **The bump offset on the pattern UV.** It is not added. The
//!   legacy material's pattern bump matrix is never set on D3D9, so the
//!   pattern is not displaced.
//!
//! # Why this module names no water record
//!
//! The crate boundary rules let this crate name `eden-assets` only for the
//! declared seam set, and `WaterRecord` is not in it. So
//! [`WaterPass::upload`] takes two byte blocks and a [`MeshDesc`], [`WaterFrame`]
//! and [`WaterShading`] are scalars, and `eden_client::map_content::water` is the crate
//! that names `eden_assets::map::sky::WaterRecord` — the same division
//! `crate::sky` and `eden_client::map_content::sky` already use.
//!
//! # The water's parts
//!
//! [`disc`] builds the water disc and its bob, `reflect` records the planar reflection
//! target, [`shore`] draws the shore foam, `day` is the disc as Day and
//! Night draws it (OURS, [`WaterPass::set_day`]), and `depth` the disc that
//! knows how deep it is (OURS, [`WaterPass::set_depth`]).

use std::sync::Arc;

use eden_assets::model::MeshDesc;
use vulkano::{
    buffer::{BufferUsage, Subbuffer},
    command_buffer::{AutoCommandBufferBuilder, CommandBufferUsage, PrimaryAutoCommandBuffer},
    descriptor_set::{DescriptorSet, WriteDescriptorSet},
    format::Format,
    image::{
        sampler::{Sampler, SamplerAddressMode, SamplerCreateInfo},
        view::ImageView,
    },
    pipeline::{
        DynamicState, GraphicsPipeline, PipelineBindPoint, PipelineLayout,
        PipelineShaderStageCreateInfo,
        graphics::{
            GraphicsPipelineCreateInfo,
            color_blend::{
                AttachmentBlend, BlendFactor, BlendOp, ColorBlendAttachmentState, ColorBlendState,
            },
            depth_stencil::{CompareOp, DepthState, DepthStencilState},
            input_assembly::InputAssemblyState,
            vertex_input::{
                VertexInputAttributeDescription, VertexInputBindingDescription, VertexInputRate,
                VertexInputState,
            },
            viewport::{Viewport, ViewportState},
        },
    },
    render_pass::Subpass,
};

use crate::submit::Submit as _;
use crate::{
    device::RenderDevice, error::RenderError, fog::volume::AirVolume,
    shadow::receiver::ShadowReceiver, texture,
};

mod day;
pub(crate) mod depth;
pub mod disc;
pub(crate) mod reflect;
pub mod shore;

use shore::{ShoreFrame, ShorePass, ShoreUpload};

/// Bytes in a `vec3` of `f32`, the only vertex attribute this pass reads.
const VEC3_BYTES: u16 = 12;

/// Floats in [`WaterFrame::push`]: a `mat4` and four `vec4`s.
///
/// 128 bytes, exactly the `maxPushConstantsSize` every conforming Vulkan
/// 1.0 device guarantees.
pub const PUSH_FLOATS: usize = 32;

/// Fog off: `f = z_view * 0 + 1 == 1` everywhere, so both of the client's uses
/// of the factor become identities.
///
/// **The client's own no-haze constant, not a sentinel this module invented.** The client
/// emits a constant 1.0 fog factor for a map with no haze rather than dropping the term. The
/// same pair `crate::light::TerrainEnv::unfogged` uses.
pub const NO_FOG: [f32; 4] = [0.0, 1.0, 0.0, 0.0];

/// Floats in [`WaterShading::uniform`]: **five** `vec4`s — the two authored
/// colours, the haze operands, the haze colour, then the rain.
pub const SHADING_FLOATS: usize = 20;

/// OURS: the air fog's six `vec4`s and its volume's after the shading
/// (`water.frag`'s and `shore.frag`'s `air_*`, `crate::fog::FogPass::
/// air_terms`), rewritten each frame by [`WaterPass::draw`]; zero is off.
pub(crate) const AIR_FLOATS: usize = 28;

/// The froxel volume's binding in the disc's and the shore's set 0.
pub(crate) const AIR_VOLUME_BINDING: u32 = 5;

/// `block` with the air fog's floats after it, zero (off).
pub(crate) fn with_air(block: &[f32]) -> Vec<f32> {
    let mut out = block.to_vec();
    out.resize(block.len().saturating_add(AIR_FLOATS), 0.0);
    out
}

/// Writes `air` after the first `at` floats of `buffer` (its
/// [`with_air`] tail).
pub(crate) fn write_air(
    device: &RenderDevice,
    buffer: &Subbuffer<[f32]>,
    at: usize,
    air: &[[f32; 4]; 7],
) -> Result<(), RenderError> {
    // Behind the frame gate.
    let air = *air;
    device
        .frame_gate()
        .write_with(buffer, "write the water air fog", move |held| {
            if let Some(tail) = held.get_mut(at..) {
                for (out, value) in tail.iter_mut().zip(air.iter().flatten()) {
                    *out = *value;
                }
            }
        })
}

/// Width of the Fresnel ramp the client's Fresnel texture generates.
///
/// 256 × 4, one byte per texel, full mip chain, rows identical.
pub const FRESNEL_RAMP_WIDTH: u32 = 256;

/// Height of the Fresnel ramp. Four identical rows; the shader samples `(u, u)`
/// and so reads whichever row `u` lands in.
pub const FRESNEL_RAMP_HEIGHT: u32 = 4;

/// The exponent in the ramp's generator, `texel(x) = 255 / (1 + x/width)^8`.
///
/// **Not a curve fit and not a taste.** It is the client's own literal, and it
/// is what makes the falloff violent: at the midpoint the ramp is already at
/// `255 / 1.5^8 ≈ 9.96`, where a linear ramp would be at 128. A gentler
/// exponent gives water that is uniformly half-opaque instead of opaque at the
/// horizon and clear underfoot.
pub const FRESNEL_RAMP_EXPONENT: i32 = 8;

/// The clamp the client's water advance applies to `waterAbsorption.a` before
/// upload: `if (a < 2) a = 1; if (a > 253) a = 254;`.
///
/// Fully opaque and fully transparent absorption are both unreachable in the
/// client, and skipping the clamp makes grazing water wrong.
pub const ABSORPTION_ALPHA_MIN: f32 = 1.0 / 255.0;

/// The upper half of the same clamp.
pub const ABSORPTION_ALPHA_MAX: f32 = 254.0 / 255.0;

/// Everything the water pass needs for one frame that is neither geometry nor
/// an authored colour.
///
/// A value type, `Copy`, so it can be built and asserted without a device —
/// which is what lets [`WaterFrame::push`] have a CPU test.
///
/// # There is no light here, as in the client
///
/// See the module docs. Water is zone B, flags `1`; the sun reaches it only
/// through its specular colour, which the legacy material's one pass does not
/// read.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WaterFrame {
    /// `projection * view`, column-major, **built with the camera at the
    /// origin** — the same matrix
    /// [`SkyFrame::view_proj`](crate::sky::SkyFrame) and
    /// [`TerrainDraw`](crate::terrain::pass::TerrainDraw) take.
    pub view_proj: [[f32; 4]; 4],
    /// The eye in game world space, all three components.
    ///
    /// Unlike the sky — which drops the eye's XY by construction — water needs
    /// the whole eye twice: the vertex stage subtracts it to get a
    /// camera-relative position, and the fragment stage adds it back to
    /// recover the world XY the scrolling UV is computed from.
    pub camera: [f32; 3],
    /// The live sea level: the plane's world `z` this frame.
    ///
    /// `WaterBob::sea_level(base_height, bob_amplitude)` produces it —
    /// `2·sum·amplitude − base_height`. **It does not come from the vertex
    /// buffer**, which is immutable and holds only the reference height it was
    /// built at; `shaders/water.vert` note 1 has the argument.
    pub plane_z: f32,
    /// The flow direction: a **unit** vector the environment update derives from the map's
    /// wind and hands to the water advance.
    ///
    /// It is **not** in the map's water record, so a caller holding only a
    /// `WaterRecord` cannot produce it and must supply the map's wind.
    pub flow: [f32; 2],
    /// Elapsed seconds. The client integrates a `dt`; a monotonic wall clock
    /// gives the same scroll because both layers are linear in `t`.
    pub time: f32,
    /// `pattern_speed`. Scrolls **along** `flow` at `t · 0.01 · v`; the
    /// perturbation layer's scrolls against it.
    pub pattern_scroll_speed: f32,
    /// `pattern_uv_scale`. The pattern layer's UV scale, multiplied by the
    /// client's `0.00025`.
    pub pattern_uv_scale: f32,
    /// `fresnel_const`, from the map's water.
    ///
    /// Also the technique selector: positive picks
    /// `WaterTechnique::Fresnel`/`FresnelGlitter`, which are the two techniques
    /// this pass's program belongs to.
    pub fresnel_const: f32,
    /// `perturb_uv_scale`: the du/dv layer's UV scale (x `0.0005`, or `0.001`
    /// for technique 1).
    pub perturb_uv_scale: f32,
    /// `perturb_scroll_speed`: the du/dv layer scrolls against `flow` at `t *
    /// 0.02 * v` (technique 2+ only).
    pub perturb_scroll_speed: f32,
    /// `bump_env_scale`: the du/dv offset's scale (x `0.04`).
    pub bump_env_scale: f32,
    /// The client's technique number, `1..=4` (`WaterTechnique`).
    pub technique: f32,
    /// Technique 1's noise frame (`0..32`, [`WaterPass::set_noise`]) that
    /// replaces the perturb layer this frame; `None` keeps the perturb layer.
    pub noise_frame: Option<u8>,
}

impl WaterFrame {
    /// The push block both shader stages declare: `mat4`, then four `vec4`s.
    ///
    /// Built by iterator rather than by offset arithmetic, for
    /// [`SkyFrame::push`](crate::sky::SkyFrame::push)'s reason: a hand-written
    /// offset here is a silent mis-push, not a compile error.
    #[must_use]
    pub fn push(&self) -> [f32; PUSH_FLOATS] {
        self.push_with([0.0; 2], false)
    }

    /// [`WaterFrame::push`] with the reflection target's `1 / extent` of the
    /// frame (zero: no reflection) and whether a du/dv layer is bound (none:
    /// no offset).
    #[must_use]
    pub fn push_with(&self, reflection: [f32; 2], bump: bool) -> [f32; PUSH_FLOATS] {
        let cam = [self.camera[0], self.camera[1], self.camera[2], self.plane_z];
        let anim = [
            self.flow[0],
            self.flow[1],
            self.time,
            self.pattern_scroll_speed,
        ];
        let params = [
            self.pattern_uv_scale,
            self.fresnel_const,
            reflection[0],
            reflection[1],
        ];
        let params2 = [
            self.perturb_uv_scale,
            self.perturb_scroll_speed,
            if bump { self.bump_env_scale } else { 0.0 },
            self.technique,
        ];
        let mut values = self
            .view_proj
            .into_iter()
            .flatten()
            .chain(cam)
            .chain(anim)
            .chain(params)
            .chain(params2);
        core::array::from_fn(|_| values.next().unwrap_or(0.0))
    }
}

/// The two authored colours, pattern and absorption.
///
/// Per-map rather than per-frame, so they travel in a uniform buffer
/// [`WaterPass::set_shading`] rewrites on demand — the same shape
/// [`SkyPass::set_ramp`](crate::sky::SkyPass::set_ramp) uses. That is what
/// keeps the push block inside the guaranteed 128 bytes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WaterShading {
    pattern: [f32; 4],
    absorption: [f32; 4],
    /// The game's haze operands, `f = z_view * x + y` clamped, `1` = clear. `zw` are
    /// written `0.0`.
    ///
    /// Defaults to [`NO_FOG`] — the client's own no-haze constant — so water
    /// built without a haze draws exactly as it did before fog existed, with no
    /// branch in the shader. Set it with [`WaterShading::with_fog`].
    fog_params: [f32; 4],
    /// The haze colour in `rgb`, `w` as
    /// [`crate::light::TerrainEnv::fog_colour`]'s. The same map sky haze colour
    /// the other three passes get; `eden-cli`'s `map_frame::scene_haze` owns
    /// why that matters.
    fog_colour: [f32; 4],
    /// OURS: the rain falling now, `0..=1`: `water.frag`'s rain rings. 0 while dry.
    rain: f32,
}

impl WaterShading {
    /// Both colours as straight RGBA in `0..=1`, with the client's clamp
    /// applied to the absorption alpha.
    ///
    /// **The clamp is applied here rather than left to the caller**, because a
    /// caller that forgets it gets water that is subtly wrong at grazing
    /// angles on every map whose authored alpha is `0` or `255` — a difference
    /// no still frame reads as a defect. See [`ABSORPTION_ALPHA_MIN`].
    ///
    /// The record's bytes are `B, G, R, A`; undoing that order is asset
    /// semantics and belongs on the caller's side of the seam.
    #[must_use]
    pub fn new(pattern: [f32; 4], mut absorption: [f32; 4]) -> Self {
        if let Some(alpha) = absorption.get_mut(3) {
            // `clamp` rather than two `if`s: the client's own form is
            // `if (a < 2) a = 1; if (a > 253) a = 254;`, which on the byte
            // domain is exactly this on the normalised one. A `NaN` alpha
            // would pass straight through `clamp`, so it is sent to the floor
            // instead -- a `NaN` reaching the shader makes the whole surface
            // vanish on some drivers and not on others.
            *alpha = if alpha.is_finite() {
                alpha.clamp(ABSORPTION_ALPHA_MIN, ABSORPTION_ALPHA_MAX)
            } else {
                ABSORPTION_ALPHA_MIN
            };
        }
        Self {
            pattern,
            absorption,
            // Fog OFF until a caller supplies one, and the colour black and
            // unread while it is: with `f == 1` the lerp never reaches it, so a
            // colour that IS read — because the params were set and this was not
            // — shows as water going dark with distance rather than as slightly
            // wrong water.
            fog_params: NO_FOG,
            fog_colour: [0.0; 4],
            rain: 0.0,
        }
    }

    /// The same shading with `rain` (`0..=1`) falling on it.
    #[must_use]
    pub const fn with_rain(mut self, rain: f32) -> Self {
        self.rain = rain;
        self
    }

    /// The rain set.
    #[must_use]
    pub const fn rain(&self) -> f32 {
        self.rain
    }

    /// The uniform block the fragment stage declares: `pattern` then
    /// `absorption`.
    ///
    /// **The order is load-bearing.** `pattern` is the BODY colour and
    /// `absorption` tints the reflection; swapping them tints the water with
    /// the reflection colour, an easy bug to ship.
    #[must_use]
    pub fn uniform(&self) -> [f32; SHADING_FLOATS] {
        let mut values = self
            .pattern
            .into_iter()
            .chain(self.absorption)
            .chain(self.fog_params)
            .chain(self.fog_colour)
            .chain([self.rain]);
        core::array::from_fn(|_| values.next().unwrap_or(0.0))
    }

    /// The same shading with the map's haze.
    ///
    /// `fog_params` is `HazeRecord::fog_params`' four and `fog_colour` the same
    /// `MapSky::haze_color` the terrain and the sky shell are handed — both as
    /// plain primitives, because no asset type may be named here.
    ///
    /// **All four are kept, the height haze (`zw`) included**, and
    /// `water.vert` / `shore.vert` take the terrain's whole factor
    /// (`world_fog.glsl`) at the plane's z. Assumed: the water takes the world
    /// fog factor, depth and height. With `zw` dropped, on a map whose height
    /// band covers the sea the distant water would stay clear where the ground
    /// beside it is hazed.
    ///
    /// **A builder rather than a second constructor**, so a caller that has no
    /// haze — a synthetic fixture, an interior — simply does not call it and gets
    /// [`NO_FOG`]. The client's water applies the factor TWICE (an rgb lerp and
    /// an alpha fold), and `water.frag` carries both; `NO_FOG` makes both
    /// identities.
    #[must_use]
    pub const fn with_fog(mut self, fog_params: [f32; 4], fog_colour: [f32; 4]) -> Self {
        self.fog_params = fog_params;
        self.fog_colour = fog_colour;
        self
    }

    /// The haze operands currently set (depth `xy`, height `zw`).
    #[must_use]
    pub const fn fog_params(&self) -> [f32; 4] {
        self.fog_params
    }

    /// The haze colour currently set, `w` the horizon.
    #[must_use]
    pub const fn fog_colour(&self) -> [f32; 4] {
        self.fog_colour
    }

    /// The body colour, after construction.
    #[must_use]
    pub const fn pattern(&self) -> [f32; 4] {
        self.pattern
    }

    /// The reflection tint and Fresnel coverage scale, after the clamp.
    #[must_use]
    pub const fn absorption(&self) -> [f32; 4] {
        self.absorption
    }
}

/// The Fresnel ramp the client generates rather than loads, as RGBA8 mip
/// levels, level 0 first.
///
/// 256 × 4, one byte per texel, with the full chain to `1 × 1` (the width and
/// the height halve, the height to at least 1): nine levels. **Every level is
/// computed from the formula**, not filtered from the level above; for a level
/// of width `w`, every row, texel `x` is (each step rounded to `f32`)
///
/// ```text
/// q = x / w ; p = (q + 1)^8 ; texel = trunc(255 / p)
/// ```
///
/// Only `.a` is sampled, so the value lands there and the colour channels are
/// zero; a reader who samples `.rgb` by mistake sees black rather than a
/// plausible grey.
///
/// Returned as bytes rather than uploaded so the curve has a CPU test.
#[must_use]
pub fn fresnel_ramp() -> Vec<Vec<u8>> {
    let mut levels = Vec::new();
    let (mut width, mut height) = (FRESNEL_RAMP_WIDTH, FRESNEL_RAMP_HEIGHT);
    loop {
        levels.push(fresnel_ramp_level(width, height));
        if width == 1 && height == 1 {
            return levels;
        }
        width = (width >> 1).max(1);
        height = (height >> 1).max(1);
    }
}

/// One level of [`fresnel_ramp`]: `height` identical rows of `width` texels.
fn fresnel_ramp_level(width: u32, height: u32) -> Vec<u8> {
    #[expect(clippy::cast_precision_loss, reason = "width is at most 256")]
    let w = width as f32;
    let row: Vec<u8> = (0..width)
        .flat_map(|x| {
            #[expect(clippy::cast_precision_loss, reason = "x is below 256")]
            let q = x as f32 / w;
            #[expect(clippy::cast_possible_truncation, reason = "the client's f32 power")]
            let p = f64::from(q + 1.0).powi(FRESNEL_RAMP_EXPONENT) as f32;
            // Truncating, as the client writes the byte: `255 / 1.5^8` is
            // 9.96 and the texel is 9.
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "the quotient is in (0, 255] for every x"
            )]
            let texel = (f32::from(u8::MAX) / p) as u8;
            [0, 0, 0, texel]
        })
        .collect();
    row.repeat(height as usize)
}

/// A water disc resident on the device.
#[derive(Debug)]
pub struct WaterMesh {
    vertices: Subbuffer<[u8]>,
    indices: Subbuffer<[u16]>,
    index_count: u32,
}

impl WaterMesh {
    /// How many indices the draw issues.
    #[must_use]
    pub const fn index_count(&self) -> u32 {
        self.index_count
    }
}

/// The water pipeline, its two texture slots, its shading buffer and its
/// descriptor set.
#[derive(Debug)]
pub struct WaterPass {
    device: RenderDevice,
    desc: MeshDesc,
    pipeline: Arc<GraphicsPipeline>,
    layout: Arc<PipelineLayout>,
    wrap: Arc<Sampler>,
    clamp: Arc<Sampler>,
    shading: Subbuffer<[f32]>,
    pattern: Arc<ImageView>,
    fresnel: Arc<ImageView>,
    /// The du/dv layer ([`WaterPass::set_perturb`]); a neutral 1x1 while none
    /// is bound (`has_perturb` false).
    perturb: Arc<ImageView>,
    has_perturb: bool,
    /// The mirrored-camera target (`crate::water::reflect`); a black 1x1 until
    /// one is bound (`has_reflection` false).
    reflection: Arc<ImageView>,
    has_reflection: bool,
    set: Arc<DescriptorSet>,
    /// Technique 1's noise frames ([`WaterPass::set_noise`]), and one set per
    /// frame with that frame in the perturb slot ([`WaterFrame::noise_frame`]).
    noise: Vec<Arc<ImageView>>,
    noise_sets: Vec<Arc<DescriptorSet>>,
    /// Kept so the shore pipeline can be built after the disc.
    subpass: Subpass,
    /// The last shading set; the shore shares its fog.
    shading_value: WaterShading,
    /// The air fog the disc and the shore take
    /// ([`WaterPass::set_air_fog`]), written into their blocks each frame.
    air: [[f32; 4]; 7],
    /// The froxel volume they read instead while there is one.
    air_volume: AirVolume,
    /// The map's foam ribbons (band 6), drawn right after the disc (band 5).
    shore: Option<ShorePass>,
    /// The sun shadow the foam receives ([`WaterPass::set_shadow`]); kept so
    /// a shore uploaded later binds it too.
    shadow: Option<ShadowReceiver>,
    /// The disc's stages, kept for [`WaterPass::set_subpass`].
    stages: [PipelineShaderStageCreateInfo; 2],
    /// Day and Night's disc, drawn in the client's place while it is set.
    day: Option<day::DayDisc>,
    /// The discs that know their depth, drawn in the place of the client's
    /// and the day's while they are set.
    depth: Option<depth::DepthDisc>,
}

/// What a disc draw goes through.
struct Look<'a> {
    pipeline: Arc<GraphicsPipeline>,
    layout: &'a Arc<PipelineLayout>,
    /// The sets after the client's, from set 1 on: the day's, the ground's.
    more: [Option<&'a Arc<DescriptorSet>>; 2],
}

/// The disc's pipeline for `subpass` ([`water_info`]).
fn water_pipeline(
    device: &RenderDevice,
    subpass: &Subpass,
    input: ([PipelineShaderStageCreateInfo; 2], VertexInputState),
    layout: &Arc<PipelineLayout>,
) -> Result<Arc<GraphicsPipeline>, RenderError> {
    GraphicsPipeline::new(
        Arc::clone(device.device()),
        crate::pipeline_cache::of(device.device()),
        water_info(subpass, input, layout, LEGACY_BLEND),
    )
    .map_err(RenderError::vulkan("create the water pipeline"))
}

/// What the disc's pipeline for `subpass` is made from: put over the picture by
/// `blend`, depth tested and written.
fn water_info(
    subpass: &Subpass,
    (stages, vertex_input_state): ([PipelineShaderStageCreateInfo; 2], VertexInputState),
    layout: &Arc<PipelineLayout>,
    blend: AttachmentBlend,
) -> GraphicsPipelineCreateInfo {
    GraphicsPipelineCreateInfo {
        stages: stages.into_iter().collect(),
        vertex_input_state: Some(vertex_input_state),
        input_assembly_state: Some(InputAssemblyState::default()),
        viewport_state: Some(ViewportState::default()),
        rasterization_state: Some(WATER_CULL.rasterization()),
        multisample_state: Some(crate::antialias::multisample(subpass, false)),
        depth_stencil_state: Some(DepthStencilState {
            depth: Some(DepthState {
                // The client's water writes depth: what is under the
                // surface and drawn after it stays hidden.
                write_enable: true,
                compare_op: CompareOp::LessOrEqual,
            }),
            ..Default::default()
        }),
        color_blend_state: Some(ColorBlendState::with_attachment_states(
            subpass.num_color_attachments(),
            ColorBlendAttachmentState {
                blend: Some(blend),
                ..Default::default()
            },
        )),
        dynamic_state: [DynamicState::Viewport].into_iter().collect(),
        subpass: Some(subpass.clone().into()),
        ..GraphicsPipelineCreateInfo::layout(Arc::clone(layout))
    }
}

/// The disc's two stages and their pipeline layout.
fn water_stages(
    device: &RenderDevice,
) -> Result<([PipelineShaderStageCreateInfo; 2], Arc<PipelineLayout>), RenderError> {
    let vk = device.device();
    let stages = [
        crate::shaders::stage!(vk, "water.vert")?,
        crate::shaders::stage!(vk, "water.frag")?,
    ];
    let layout = crate::pipeline_util::derived_layout(
        vk,
        &stages,
        [
            "derive the water pipeline layout",
            "create the water pipeline layout",
        ],
    )?;
    Ok((stages, layout))
}

/// What the water's pipelines for `subpass` are made from, each a build of its
/// own: the disc's, the foam's and, when `day`, the day's disc's.
///
/// # Errors
///
/// [`RenderError::Vulkan`] for a shader or layout failure.
pub(crate) fn pipeline_infos(
    device: &RenderDevice,
    subpass: &Subpass,
    day: bool,
) -> Result<Vec<GraphicsPipelineCreateInfo>, RenderError> {
    let input = vertex_input_state(disc::DESC)?;
    let (stages, layout) = water_stages(device)?;
    let mut infos = vec![
        water_info(
            subpass,
            (stages.clone(), input.clone()),
            &layout,
            LEGACY_BLEND,
        ),
        shore::pipeline_info(device, subpass)?.1,
    ];
    if day {
        let [vertex, _] = &stages;
        let (stages, layout) = day::day_stages(device, vertex)?;
        infos.push(water_info(subpass, (stages, input), &layout, LEGACY_BLEND));
    }
    Ok(infos)
}

impl WaterPass {
    /// Builds the pipeline for `subpass` against one disc layout.
    ///
    /// `desc` describes the disc's vertex block. Only the position is read —
    /// see `shaders/water.vert` — so a descriptor with no normal, no texcoord
    /// and no colour is accepted, which is the block
    /// [`crate::water::disc::build_water_disc`] produces minus the normal
    /// nothing consumes.
    ///
    /// # The three states that matter
    ///
    /// * **`SRC_ALPHA / ONE_MINUS_SRC_ALPHA`, alpha test `>= 1/255`.** The
    ///   legacy material's blend (`LEGACY_BLEND`): the program's rgb is
    ///   multiplied by its alpha once more at the blend, and the fragment
    ///   stage discards an alpha under [`ALPHA_TEST_MIN`].
    /// * **Depth test on, depth write on.** What is under the surface and
    ///   drawn after it (a later band) stays hidden, as in the client.
    /// * **Cull CCW** ([`WATER_CULL`]), the legacy material's render state: the
    ///   surface draws from above only, and vanishes from a camera below the
    ///   sea plane, as in the client.
    ///
    /// # Errors
    ///
    /// [`RenderError::AttributePastStride`] if the position does not fit the
    /// stride, [`RenderError::EmptyMesh`] for a descriptor with no vertices,
    /// and [`RenderError::Vulkan`] for any pipeline, texture, buffer or
    /// descriptor failure.
    pub fn new(
        device: &RenderDevice,
        subpass: &Subpass,
        desc: MeshDesc,
    ) -> Result<Self, RenderError> {
        let vertex_input_state = vertex_input_state(desc)?;

        let (stages, layout) = water_stages(device)?;
        let pipeline = water_pipeline(
            device,
            subpass,
            (stages.clone(), vertex_input_state),
            &layout,
        )?;

        let wrap = water_sampler(device, SamplerAddressMode::Repeat)?;
        let clamp = water_sampler(device, SamplerAddressMode::ClampToEdge)?;
        let pattern = fallback_pattern(device)?;
        let fresnel = upload_with(device, |builder| {
            texture::upload_rgba8_levels(
                device,
                builder,
                (FRESNEL_RAMP_WIDTH, FRESNEL_RAMP_HEIGHT),
                &fresnel_ramp(),
            )
        })?;
        let shading_value = WaterShading::new([1.0; 4], [1.0; 4]);
        let shading = shading_buffer(device, shading_value)?;
        let perturb = neutral_perturb(device)?;
        let reflection = fallback_pattern(device)?;
        let air_volume = device.no_air_volume()?;
        let set = descriptor_set(
            device,
            &layout,
            (&shading, &air_volume),
            (&wrap, &clamp),
            [&pattern, &fresnel, &perturb, &reflection],
        )?;

        Ok(Self {
            device: device.clone(),
            desc,
            pipeline,
            layout,
            wrap,
            clamp,
            shading,
            pattern,
            fresnel,
            perturb,
            has_perturb: false,
            reflection,
            has_reflection: false,
            set,
            noise: Vec::new(),
            noise_sets: Vec::new(),
            subpass: subpass.clone(),
            shading_value,
            air: [[0.0; 4]; 7],
            air_volume,
            shore: None,
            shadow: None,
            stages,
            day: None,
            depth: None,
        })
    }

    /// The subpass the disc's pipeline is built for.
    pub(crate) const fn subpass(&self) -> &Subpass {
        &self.subpass
    }

    /// The disc's and the shore's pipelines for `subpass`'s sample count
    /// (`crate::antialias`); a shore uploaded later is built for it too.
    ///
    /// # Errors
    ///
    /// As [`WaterPass::new`].
    pub(crate) fn set_subpass(&mut self, subpass: &Subpass) -> Result<(), RenderError> {
        self.pipeline = water_pipeline(
            &self.device,
            subpass,
            (self.stages.clone(), vertex_input_state(self.desc)?),
            &self.layout,
        )?;
        if let Some(day) = self.day.as_mut() {
            day.set_subpass(subpass, self.desc)?;
        }
        if let Some(depth) = self.depth.as_mut() {
            depth.leave_subpass();
        }
        if let Some(shore) = self.shore.as_mut() {
            shore.set_subpass(subpass)?;
        }
        self.subpass = subpass.clone();
        Ok(())
    }

    /// Uploads one disc's vertex and index blocks.
    ///
    /// # Errors
    ///
    /// [`RenderError::UnsupportedIndexWidth`], [`RenderError::EmptyMesh`],
    /// [`RenderError::MeshBufferTooSmall`] or
    /// [`RenderError::MeshIndexOutOfRange`] for a descriptor the bytes do not
    /// match, and [`RenderError::Vulkan`] for an allocation failure.
    pub fn upload(&self, vertices: &[u8], indices: &[u8]) -> Result<WaterMesh, RenderError> {
        let decoded = validate_disc(self.desc, vertices, indices)?;
        let index_count = u32::try_from(decoded.len()).unwrap_or(u32::MAX);

        let vertex_buffer = crate::host_buffer::written(
            self.device.memory_allocator(),
            BufferUsage::VERTEX_BUFFER,
            vertices.iter().copied(),
            "allocate the water vertex buffer",
        )?;

        let index_buffer = crate::host_buffer::written(
            self.device.memory_allocator(),
            BufferUsage::INDEX_BUFFER,
            decoded,
            "allocate the water index buffer",
        )?;

        Ok(WaterMesh {
            vertices: vertex_buffer,
            indices: index_buffer,
            index_count,
        })
    }

    /// Binds the map's pattern layer, replacing the fallback.
    ///
    /// # Errors
    ///
    /// [`RenderError::TextureSizeMismatch`] if `pixels` does not match the
    /// extent, and [`RenderError::Vulkan`] for any upload failure.
    pub fn set_pattern(
        &mut self,
        width: u32,
        height: u32,
        pixels: &[u8],
    ) -> Result<(), RenderError> {
        self.pattern = upload_texture(
            &self.device,
            width,
            height,
            pixels,
            texture::MipChain::Generated,
        )?;
        self.rebuild_set()
    }

    /// Rewrites the two authored colours.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if the shading buffer cannot be mapped.
    pub fn set_shading(&mut self, shading: WaterShading) -> Result<(), RenderError> {
        // Written in place behind the frame gate, as the air tail is: the
        // zone blends call this every frame a haze or colour moves, so a new
        // buffer and set per call would allocate per frame. The set already
        // names this buffer.
        let values = with_air(&shading.uniform());
        self.device.frame_gate().write_with(
            &self.shading,
            "write the water shading",
            move |held| {
                for (out, value) in held.iter_mut().zip(values) {
                    *out = value;
                }
            },
        )?;
        self.shading_value = shading;
        if let Some(shore) = self.shore.as_mut() {
            shore.set_fog(shading.fog_params(), shading.fog_colour())?;
        }
        Ok(())
    }

    /// Rewrites the haze the water (and its shore) fogs to, keeping the two
    /// authored colours: the per-frame zone blend's sink
    /// (`eden_client::map_content::sky::HazeZones`), called only when it changed.
    ///
    /// # Errors
    ///
    /// As [`WaterPass::set_shading`].
    pub fn set_fog(
        &mut self,
        fog_params: [f32; 4],
        fog_colour: [f32; 4],
    ) -> Result<(), RenderError> {
        self.set_shading(self.shading_value.with_fog(fog_params, fog_colour))
    }

    /// Rewrites the two authored colours, keeping the haze: the per-frame
    /// zone blend's sink (`eden_client::map_content::water::WaterZones`), called only
    /// when they changed. [`WaterShading::new`] clamps the absorption alpha.
    ///
    /// # Errors
    ///
    /// As [`WaterPass::set_shading`].
    pub fn set_colours(
        &mut self,
        pattern: [f32; 4],
        absorption: [f32; 4],
    ) -> Result<(), RenderError> {
        let held = self.shading_value;
        self.set_shading(
            WaterShading::new(pattern, absorption)
                .with_fog(held.fog_params(), held.fog_colour())
                .with_rain(held.rain()),
        )
    }

    /// OURS: the rain falling on the water, `0..=1` (`water.frag`'s
    /// rings), rewritten only when it moves by a 64th (the block is
    /// per-map and rebuilt on a change, not mapped per frame); the rings
    /// animate on the pass's own clock.
    ///
    /// # Errors
    ///
    /// As [`WaterPass::set_shading`].
    pub fn set_rain(&mut self, rain: f32) -> Result<(), RenderError> {
        let rain = (rain.clamp(0.0, 1.0) * 64.0).round() / 64.0;
        #[allow(clippy::float_cmp, reason = "the quantised value, compared exactly")]
        if rain == self.shading_value.rain() {
            return Ok(());
        }
        self.set_shading(self.shading_value.with_rain(rain))
    }

    /// OURS: the next frames' disc is Day and Night's with these numbers and
    /// the sheet its sky's clouds are drawn from; `None` is the client's. The
    /// first call builds it.
    ///
    /// The shore's foam is drawn once: by the map's ribbons, else by the disc.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for a pipeline, buffer or set failure.
    pub(crate) fn set_day(
        &mut self,
        terms: Option<crate::day_water::DayWater>,
        sheet: Option<&Arc<ImageView>>,
    ) -> Result<(), RenderError> {
        let Some(mut terms) = terms else {
            self.day = None;
            return Ok(());
        };
        let [.., foam] = &mut terms.cloud_shape;
        *foam = if self.shore.is_some() { 0.0 } else { 1.0 };
        let disc = if let Some(disc) = self.day.as_mut() {
            disc
        } else {
            let [vertex, _] = &self.stages;
            let input = (self.desc, vertex);
            let disc = day::DayDisc::new(&self.device, &self.subpass, input, sheet)?;
            self.day.insert(disc)
        };
        disc.set(terms, sheet)
    }

    /// OURS: the next frames' disc, the client's or the day's, knows how deep
    /// it is over `ground`; `None` is the disc without. Called after
    /// [`WaterPass::set_day`]. The first call for a ground uploads its heights,
    /// and the disc is drawn without its depth until the pipeline is built.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for an upload, pipeline or set failure.
    pub(crate) fn set_depth(
        &mut self,
        ground: Option<&Arc<crate::terrain::pool::Grid>>,
    ) -> Result<(), RenderError> {
        let Some(grid) = ground else {
            self.depth = None;
            return Ok(());
        };
        let held = self.depth.take().filter(|held| held.is_over(grid));
        let disc = if let Some(held) = held {
            held
        } else {
            let [vertex, _] = &self.stages;
            depth::DepthDisc::new(&self.device, (self.desc, vertex), grid)?
        };
        disc.ask(&self.subpass, self.day.is_some())?;
        self.depth = Some(disc);
        Ok(())
    }

    /// Uploads the map's shore ribbons, or drops them with `None`.
    ///
    /// They ride on this pass because they ride the same sea level;
    /// they draw in band 6, after the band-5
    /// ([`WaterPass::draw_shore`]).
    ///
    /// # Errors
    ///
    /// As [`ShorePass::new`].
    pub fn set_shore(&mut self, upload: Option<&ShoreUpload<'_>>) -> Result<(), RenderError> {
        self.shore = match upload {
            Some(upload) => {
                let mut shore = ShorePass::new(
                    &self.device,
                    &self.subpass,
                    upload,
                    self.shading_value.fog_params(),
                    self.shading_value.fog_colour(),
                )?;
                if let Some(shadow) = self.shadow.as_ref() {
                    shore.set_shadow(shadow.clone())?;
                }
                Some(shore)
            }
            None => None,
        };
        Ok(())
    }

    /// Binds the sun shadow map the foam receives (`shore` module docs: OURS,
    /// DYNAMIC only), now and for any shore uploaded later. The disc itself
    /// takes no shadow.
    ///
    /// # Errors
    ///
    /// As [`ShorePass::set_shadow`].
    pub fn set_shadow(&mut self, shadow: ShadowReceiver) -> Result<(), RenderError> {
        if let Some(shore) = self.shore.as_mut() {
            shore.set_shadow(shadow.clone())?;
        }
        self.shadow = Some(shadow);
        Ok(())
    }

    /// The light on the shore foam, as the ground's moves
    /// ([`ShorePass::set_light`]); a no-op with no shore.
    ///
    /// # Errors
    ///
    /// As [`ShorePass::set_light`].
    pub fn set_shore_light(
        &mut self,
        tint: [f32; 3],
        ambient: [f32; 3],
    ) -> Result<(), RenderError> {
        self.shore
            .as_mut()
            .map_or(Ok(()), |shore| shore.set_light(tint, ambient))
    }

    /// The resident shore, if any.
    #[must_use]
    pub fn shore(&self) -> Option<&ShorePass> {
        self.shore.as_ref()
    }

    /// Records one disc draw over the whole of a target of `extent`.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if `extent` exceeds any supported viewport
    /// dimension, or for any recording failure.
    pub fn draw<L>(
        &self,
        builder: &mut AutoCommandBufferBuilder<L>,
        extent: [u32; 2],
        mesh: &WaterMesh,
        frame: &WaterFrame,
    ) -> Result<(), RenderError> {
        // Drawn after the air fog's apply, so it fogs
        // itself (`water.frag`).
        write_air(&self.device, &self.shading, SHADING_FLOATS, &self.air)?;
        let day = self.day.as_ref();
        let deep = self
            .depth
            .as_ref()
            .and_then(|depth| depth.look(day.map(|day| &day.set)));
        let look = deep.unwrap_or_else(|| match day {
            Some(day) => Look {
                pipeline: Arc::clone(&day.pipeline),
                layout: &day.layout,
                more: [Some(&day.set), None],
            },
            None => self.look(),
        });
        self.record(builder, ([0.0; 2], extent, look), mesh, frame)
    }

    /// The client's disc.
    fn look(&self) -> Look<'_> {
        Look {
            pipeline: Arc::clone(&self.pipeline),
            layout: &self.layout,
            more: [None; 2],
        }
    }

    /// The next frames' air fog for the disc and the shore
    /// (`crate::fog::FogPass::air_terms`); `None` is off.
    /// `volume`: the froxel volume they read instead while there is one.
    pub(crate) fn set_air_fog(
        &mut self,
        air: Option<[[f32; 4]; 6]>,
        volume: Option<AirVolume>,
    ) -> Result<(), RenderError> {
        let volume = match volume {
            Some(volume) => volume,
            None => self.device.no_air_volume()?,
        };
        let [eye, terms, colour, sun_dir, sun, wind] = air.unwrap_or_default();
        self.air = [eye, terms, colour, sun_dir, sun, wind, volume.at];
        if let Some(shore) = self.shore.as_mut() {
            shore.set_air_volume(&volume)?;
        }
        let same = Arc::ptr_eq(&volume.view, &self.air_volume.view);
        self.air_volume = volume;
        if same { Ok(()) } else { self.rebuild_set() }
    }

    /// [`WaterPass::draw`] into a viewport whose top-left is
    /// `origin` (a UI viewport's slot drawn inside the UI pass,
    /// `crate::ui_viewport`).
    ///
    /// # Errors
    ///
    /// As [`WaterPass::draw`].
    pub(crate) fn draw_at<L>(
        &self,
        builder: &mut AutoCommandBufferBuilder<L>,
        (origin, extent): ([f32; 2], [u32; 2]),
        mesh: &WaterMesh,
        frame: &WaterFrame,
    ) -> Result<(), RenderError> {
        let look = self.look();
        self.record(builder, (origin, extent, look), mesh, frame)
    }

    /// One disc draw through `look` (a colour one, or the OIT depth one).
    fn record<L>(
        &self,
        builder: &mut AutoCommandBufferBuilder<L>,
        (origin, extent, look): ([f32; 2], [u32; 2], Look<'_>),
        mesh: &WaterMesh,
        frame: &WaterFrame,
    ) -> Result<(), RenderError> {
        let mut at = viewport(extent)?;
        at.offset = origin;
        // Technique 1: the noise frame in the perturb slot, sampled as the
        // perturb layer is.
        let (set, bump) = match frame
            .noise_frame
            .and_then(|n| self.noise_sets.get(usize::from(n)))
        {
            Some(set) => (set, true),
            None => (&self.set, self.has_perturb),
        };
        builder
            .set_viewport(0, [at].into_iter().collect())
            .map_err(RenderError::vulkan("set the water viewport"))?
            .bind_pipeline_graphics(look.pipeline)
            .map_err(RenderError::vulkan("bind the water pipeline"))?
            .bind_descriptor_sets(
                PipelineBindPoint::Graphics,
                Arc::clone(look.layout),
                0,
                Arc::clone(set),
            )
            .map_err(RenderError::vulkan("bind the water descriptor set"))?
            .push_constants(
                Arc::clone(look.layout),
                0,
                frame.push_with(self.reflection_scale(extent), bump),
            )
            .map_err(RenderError::vulkan("push the water constants"))?
            .bind_vertex_buffers(0, mesh.vertices.clone())
            .map_err(RenderError::vulkan("bind the water vertices"))?
            .bind_index_buffer(mesh.indices.clone())
            .map_err(RenderError::vulkan("bind the water indices"))?;
        for (at, set) in (1..).zip(look.more.into_iter().flatten()) {
            let (layout, set) = (Arc::clone(look.layout), Arc::clone(set));
            builder
                .bind_descriptor_sets(PipelineBindPoint::Graphics, layout, at, set)
                .map_err(RenderError::vulkan("bind the water's further sets"))?;
        }

        // SAFETY: the draw reads only the buffers bound above. `validate_disc`
        // proved every index is inside the vertex count the same descriptor
        // declares, and that the vertex buffer is long enough for that count at
        // that stride, so the index range cannot leave the vertex buffer.
        unsafe { builder.draw_indexed(mesh.index_count, 1, 0, 0, 0) }
            .map_err(RenderError::vulkan("record the water draw"))?;
        Ok(())
    }

    /// Records the shore ribbons, if any, on the disc's frame: band 6,
    /// spliced by `world_order` after the band-5 draws.
    ///
    /// # Errors
    ///
    /// As [`WaterPass::draw`].
    pub fn draw_shore(
        &self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        extent: [u32; 2],
        frame: &WaterFrame,
    ) -> Result<(), RenderError> {
        let Some(shore) = self.shore.as_ref() else {
            return Ok(());
        };
        shore.write_air(&self.air)?;
        builder
            .set_viewport(0, [viewport(extent)?].into_iter().collect())
            .map_err(RenderError::vulkan("set the shore viewport"))?;
        shore.draw(
            builder,
            &ShoreFrame {
                view_proj: frame.view_proj,
                camera: frame.camera,
                sea_level: frame.plane_z,
                time: frame.time,
            },
        )
    }

    /// [`WaterPass::draw_shore`] with the ribbons after the first
    /// untracked, executed by `phase` (`ShorePass::draw_untracked`).
    ///
    /// # Errors
    ///
    /// As [`WaterPass::draw_shore`].
    pub(crate) fn draw_shore_untracked(
        &self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        extent: [u32; 2],
        frame: &WaterFrame,
        phase: &mut dyn crate::oit::OitPhase,
    ) -> Result<(), RenderError> {
        let Some(shore) = self.shore.as_ref() else {
            return Ok(());
        };
        shore.write_air(&self.air)?;
        let viewport = viewport(extent)?;
        builder
            .set_viewport(0, [viewport.clone()].into_iter().collect())
            .map_err(RenderError::vulkan("set the shore viewport"))?;
        shore.draw_untracked(
            builder,
            &ShoreFrame {
                view_proj: frame.view_proj,
                camera: frame.camera,
                sea_level: frame.plane_z,
                time: frame.time,
            },
            (phase, viewport),
        )
    }

    /// The pipeline, for a caller that needs to inspect its state.
    #[must_use]
    pub fn pipeline(&self) -> &Arc<GraphicsPipeline> {
        &self.pipeline
    }

    /// The descriptor set, for a caller that needs to inspect its bindings.
    #[must_use]
    pub fn descriptor_set(&self) -> &Arc<DescriptorSet> {
        &self.set
    }

    fn rebuild_set(&mut self) -> Result<(), RenderError> {
        self.set = self.set_with(&self.perturb)?;
        self.noise_sets = self
            .noise
            .iter()
            .map(|frame| self.set_with(frame))
            .collect::<Result<_, _>>()?;
        Ok(())
    }

    /// The descriptor set with `perturb` in the perturb slot.
    fn set_with(&self, perturb: &Arc<ImageView>) -> Result<Arc<DescriptorSet>, RenderError> {
        descriptor_set(
            &self.device,
            &self.layout,
            (&self.shading, &self.air_volume),
            (&self.wrap, &self.clamp),
            [&self.pattern, &self.fresnel, perturb, &self.reflection],
        )
    }

    /// Loads technique 1's noise frames, RGBA8 `(width, height, pixels)` in
    /// frame order (32; empty drops them). A frame is sampled exactly as the
    /// perturb layer is, in its slot, when [`WaterFrame::noise_frame`] names it.
    ///
    /// # Errors
    ///
    /// As [`WaterPass::set_perturb`].
    pub fn set_noise(&mut self, frames: &[(u32, u32, &[u8])]) -> Result<(), RenderError> {
        self.noise = frames
            .iter()
            .map(|&(width, height, pixels)| {
                upload_texture(
                    &self.device,
                    width,
                    height,
                    pixels,
                    texture::MipChain::Generated,
                )
            })
            .collect::<Result<_, _>>()?;
        self.rebuild_set()
    }

    /// Binds the map's du/dv layer (`water` perturbation texture), or
    /// drops it with `None` (no offset).
    ///
    /// # Errors
    ///
    /// [`RenderError::TextureSizeMismatch`] if `pixels` does not match the
    /// extent, and [`RenderError::Vulkan`] for any upload failure.
    pub fn set_perturb(&mut self, texture: Option<(u32, u32, &[u8])>) -> Result<(), RenderError> {
        match texture {
            Some((width, height, pixels)) => {
                self.perturb = upload_texture(
                    &self.device,
                    width,
                    height,
                    pixels,
                    texture::MipChain::Generated,
                )?;
                self.has_perturb = true;
            }
            // Day and Night's disc reads it whatever the scale is.
            None if self.has_perturb => {
                self.perturb = neutral_perturb(&self.device)?;
                self.has_perturb = false;
            }
            None => {}
        }
        self.rebuild_set()
    }

    /// Binds the mirrored-camera target the water samples
    /// (`crate::water::reflect`), or drops it with `None`.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if the set cannot be rebuilt.
    pub(crate) fn set_reflection(
        &mut self,
        view: Option<Arc<ImageView>>,
    ) -> Result<(), RenderError> {
        match view {
            // The same target as last frame: the set already binds it.
            Some(view) if self.has_reflection && Arc::ptr_eq(&view, &self.reflection) => Ok(()),
            Some(view) => {
                self.reflection = view;
                self.has_reflection = true;
                self.rebuild_set()
            }
            // The unbound fallback is never sampled (`params.z == 0`).
            None => {
                self.has_reflection = false;
                Ok(())
            }
        }
    }

    /// `1 / extent` of the frame, the reflection's screen-space scale
    /// zero without a reflection.
    fn reflection_scale(&self, extent: [u32; 2]) -> [f32; 2] {
        if !self.has_reflection {
            return [0.0; 2];
        }
        let inverse = |side: u32| u16::try_from(side).map_or(0.0, |s| 1.0 / f32::from(s.max(1)));
        [inverse(extent[0]), inverse(extent[1])]
    }
}

/// A du/dv texel of no offset: `(128, 128)` decodes to `0` in both axes.
const NEUTRAL_DUDV: [u8; 4] = [128, 128, 0, u8::MAX];

/// The legacy material's blend: `SRC_ALPHA / INV_SRC_ALPHA`.
///
/// The alpha channel takes the same pair, so a target whose alpha is read
/// back means what the colour does.
const LEGACY_BLEND: AttachmentBlend = AttachmentBlend {
    src_color_blend_factor: BlendFactor::SrcAlpha,
    dst_color_blend_factor: BlendFactor::OneMinusSrcAlpha,
    color_blend_op: BlendOp::Add,
    src_alpha_blend_factor: BlendFactor::SrcAlpha,
    dst_alpha_blend_factor: BlendFactor::OneMinusSrcAlpha,
    alpha_blend_op: BlendOp::Add,
};

/// The legacy material's alpha test, `GREATEREQUAL` reference 1: a fragment
/// whose alpha is below `1/255` is discarded (`shaders/water.frag`).
pub const ALPHA_TEST_MIN: f32 = 1.0 / 255.0;

/// The legacy material's cull, `CCW`: back faces under the clockwise front
/// face, so the sea draws from above only.
pub const WATER_CULL: crate::FaceCull = crate::FaceCull::Ccw;

/// The client's own fallback for an absent pattern name: a `1x1`
/// solid texture of `0xff000000`, i.e. **opaque black**.
///
/// For stage 3 (the pattern). **It is not the sky's fallback and the difference is visible**:
/// the sky substitutes *transparent* black, so an absent ramp contributes nothing; water
/// substitutes an opaque one, so an absent pattern gives `(0, 0, 0, 1)` and the surface reads
/// as the body colour's alpha over black rather than disappearing. That is the client's
/// answer to a map whose pattern name will not resolve.
fn fallback_pattern(device: &RenderDevice) -> Result<Arc<ImageView>, RenderError> {
    upload_texture(device, 1, 1, &[0, 0, 0, u8::MAX], texture::MipChain::Single)
}

/// The du/dv layer of a water without one.
fn neutral_perturb(device: &RenderDevice) -> Result<Arc<ImageView>, RenderError> {
    upload_texture(device, 1, 1, &NEUTRAL_DUDV, texture::MipChain::Single)
}

/// Uploads RGBA8 texels and waits for the copy.
///
/// One submit-and-wait per call: for a map's load, or for the one frame that
/// switches something on, never for every frame.
fn upload_texture(
    device: &RenderDevice,
    width: u32,
    height: u32,
    pixels: &[u8],
    mips: texture::MipChain,
) -> Result<Arc<ImageView>, RenderError> {
    upload_with(device, |builder| {
        texture::upload_rgba8(device, builder, width, height, pixels, mips)
    })
}

/// The legacy material's sampler for one address mode: MAG/MIN LINEAR, MIP
/// POINT, no anisotropy. The perturb and pattern slots wrap; the reflection
/// and the Fresnel ramp clamp in U and V. The reflection target has one
/// level, so the mip chain only reaches the ramp and the two layers.
fn water_sampler(
    device: &RenderDevice,
    address: SamplerAddressMode,
) -> Result<Arc<Sampler>, RenderError> {
    Sampler::new(Arc::clone(device.device()), water_sampler_info(address))
        .map_err(RenderError::vulkan("create a water sampler"))
}

/// [`water_sampler`]'s create info, apart so a test can read it with no
/// device.
fn water_sampler_info(address: SamplerAddressMode) -> SamplerCreateInfo {
    use vulkano::image::sampler::{Filter, LOD_CLAMP_NONE, SamplerMipmapMode};
    SamplerCreateInfo {
        mag_filter: Filter::Linear,
        min_filter: Filter::Linear,
        mipmap_mode: SamplerMipmapMode::Nearest,
        anisotropy: None,
        lod: 0.0..=LOD_CLAMP_NONE,
        address_mode: [address; 3],
        ..Default::default()
    }
}

/// Records `record`'s upload into a one-time command buffer, submits it and
/// waits.
fn upload_with(
    device: &RenderDevice,
    record: impl FnOnce(
        &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
    ) -> Result<Arc<ImageView>, RenderError>,
) -> Result<Arc<ImageView>, RenderError> {
    use vulkano::sync::GpuFuture as _;

    let mut builder = AutoCommandBufferBuilder::primary(
        device.command_buffer_allocator(),
        device.queue().queue_family_index(),
        CommandBufferUsage::OneTimeSubmit,
    )
    .map_err(RenderError::vulkan("begin the water texture upload"))?;
    let view = record(&mut builder)?;
    let command_buffer = builder
        .build()
        .map_err(RenderError::vulkan("build the water texture upload"))?;
    // The frame gate's queued host writes first.
    device.frame_gate().apply()?;
    vulkano::sync::now(Arc::clone(device.device()))
        .then_execute(Arc::clone(device.queue()), command_buffer)
        .map_err(RenderError::vulkan("submit the water texture upload"))?
        .finished("finish the water texture upload")?;
    Ok(view)
}

/// The uniform buffer holding `waterPattern` then `waterAbsorption`.
fn shading_buffer(
    device: &RenderDevice,
    shading: WaterShading,
) -> Result<Subbuffer<[f32]>, RenderError> {
    crate::host_buffer::written(
        device.memory_allocator(),
        BufferUsage::UNIFORM_BUFFER,
        with_air(&shading.uniform()),
        "allocate the water shading buffer",
    )
}

fn descriptor_set(
    device: &RenderDevice,
    layout: &Arc<PipelineLayout>,
    (shading, air): (&Subbuffer<[f32]>, &AirVolume),
    (wrap, clamp): (&Arc<Sampler>, &Arc<Sampler>),
    [pattern, fresnel, perturb, reflection]: [&Arc<ImageView>; 4],
) -> Result<Arc<DescriptorSet>, RenderError> {
    let set_layout = layout.set_layouts().first().ok_or(RenderError::Vulkan {
        context: "find the water descriptor set layout",
        source: "the water pipeline declares no set 0".into(),
    })?;
    DescriptorSet::new(
        device.descriptor_set_allocator(),
        Arc::clone(set_layout),
        [
            WriteDescriptorSet::buffer(0, shading.clone()),
            // WRAP on the pattern -- the UV is a world coordinate scaled by
            // 0.00025, so it leaves [0,1] a few hundred units from the origin
            // and the layer is meant to tile. CLAMP on the ramp, which is a
            // lookup table whose ends are the answer outside its domain.
            WriteDescriptorSet::image_view_sampler(1, Arc::clone(pattern), Arc::clone(wrap)),
            WriteDescriptorSet::image_view_sampler(2, Arc::clone(fresnel), Arc::clone(clamp)),
            // WRAP on the du/dv layer (a tiling world UV), CLAMP on the
            // reflection (a screen-space lookup).
            WriteDescriptorSet::image_view_sampler(3, Arc::clone(perturb), Arc::clone(wrap)),
            WriteDescriptorSet::image_view_sampler(4, Arc::clone(reflection), Arc::clone(clamp)),
            WriteDescriptorSet::image_view_sampler(
                AIR_VOLUME_BINDING,
                Arc::clone(&air.view),
                Arc::clone(&air.sampler),
            ),
        ],
        [],
    )
    .map_err(RenderError::vulkan("create the water descriptor set"))
}

/// A full-target viewport, in the same shape [`crate::offscreen`] uses.
fn viewport(extent: [u32; 2]) -> Result<Viewport, RenderError> {
    let side = |value: u32| {
        u16::try_from(value)
            .map(f32::from)
            .map_err(|_| RenderError::Vulkan {
                context: "narrow the water viewport extent",
                source: format!("extent {value} exceeds any supported viewport dimension").into(),
            })
    };
    Ok(Viewport {
        offset: [0.0, 0.0],
        extent: [side(extent[0])?, side(extent[1])?],
        depth_range: 0.0..=1.0,
    })
}

/// One binding at the disc's stride, and one attribute.
///
/// The normal the client stores on every water vertex is deliberately not
/// described: neither water program reads it, and an attribute nothing consumes is how a layout
/// starts to drift from the
/// block it claims to read.
fn vertex_input_state(desc: MeshDesc) -> Result<VertexInputState, RenderError> {
    check_layout(desc)?;
    Ok(VertexInputState::new()
        .binding(
            0,
            VertexInputBindingDescription {
                stride: u32::from(desc.stride.get()),
                input_rate: VertexInputRate::Vertex,
                ..Default::default()
            },
        )
        .attribute(
            0,
            VertexInputAttributeDescription {
                binding: 0,
                format: Format::R32G32B32_SFLOAT,
                offset: u32::from(desc.position_offset),
                ..Default::default()
            },
        ))
}

/// Checks the position fits the stride.
fn check_layout(desc: MeshDesc) -> Result<(), RenderError> {
    let stride = desc.stride.get();
    let offset = desc.position_offset;
    if offset
        .checked_add(VEC3_BYTES)
        .is_none_or(|end| end > stride)
    {
        return Err(RenderError::AttributePastStride { offset, stride });
    }
    Ok(())
}

/// Checks a disc's bytes against its descriptor and decodes its indices.
///
/// Both halves of the `draw_indexed` soundness argument, in one place: every
/// index is inside `vertex_count`, and the vertex block is long enough for
/// `vertex_count * stride`. Neither implies the other.
///
/// # Errors
///
/// [`RenderError::UnsupportedIndexWidth`], [`RenderError::EmptyMesh`],
/// [`RenderError::AttributePastStride`], [`RenderError::MeshBufferTooSmall`]
/// or [`RenderError::MeshIndexOutOfRange`].
fn validate_disc(desc: MeshDesc, vertices: &[u8], indices: &[u8]) -> Result<Vec<u16>, RenderError> {
    if desc.index_width != 2 {
        return Err(RenderError::UnsupportedIndexWidth {
            width: desc.index_width,
        });
    }
    check_layout(desc)?;

    crate::mesh::u16_mesh_buffers(desc, vertices, indices)
}

#[cfg(test)]
mod tests;
