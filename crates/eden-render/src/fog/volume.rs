//! Weather (OURS): the
//! air's fog as a **froxel volume**, its grid and its inject.
//!
//! - **The grid** ([`grid`]): [`COLUMNS`] wide, `round(COLUMNS / aspect)`
//!   high, [`SLICES`] deep. It is a fixed column count, not tied to the render
//!   scale.
//! - **The slices** ([`slice_depth`], [`depth_slice`]): exponential in view
//!   depth from [`NEAR`] to [`FAR`].
//! - **The inject** (`fog_inject.comp`): one compute invocation per froxel
//!   writes `(scatter·density, density)` into an `RGBA16F` 3-D image. Recorded
//!   by `crate::fog::FogPass::prepare` before the world pass begins.
//! - **The integrate** (`fog_integrate.comp`): one invocation per column, front
//!   to back, writes `(S, T)` (the light scattered toward the eye and the
//!   transmittance between the eye and each slice's far edge) into a second
//!   `RGBA16F` 3-D image, which the fog pass's apply samples
//!   ([`FogVolume::integrated`]).
//! - **The sun shadow**: the inject binds the sun shadow's receiver (its block
//!   and cascades, [`ShadowReceiver`]) and multiplies the key light's share of
//!   each froxel's light by one compare tap at its centre, so the fog under a
//!   shadow is darker than the fog in the sun. An inactive receiver reads as
//!   lit.
//! - **Fires**: the receiver's lights ([`crate::point_lights`]) light the fog
//!   around them ([`FIRE_SCATTER`]), without shadows of their own.
//!
//! - **Jitter and temporal reuse**: each frame
//!   the inject samples its froxel at an offset within it ([`jitter`]: the
//!   column, the row and the exponential slice), and the integrate blends
//!   each froxel with the previous frame's volume reprojected by the camera
//!   move, [`HISTORY`] of it, the history clamped to the current froxel's
//!   neighbourhood. A cut ([`history_weight`]: the first frame, a new grid,
//!   or an eye jump past [`CUT_DISTANCE`]) drops the history and restarts
//!   the jitter, whose first offset is none: a reset frame is the
//!   un-jittered volume.
//!
//! **Allocated only while used:** a [`FogVolume`] exists only while the fog
//! pass has terms (a fog condition shows) asking for it (the Options row
//! "Volumetric fog", default off). It is dropped as soon as either goes.
//! **Unsupported, not used:** a device whose `RGBA16F` lacks storage-image
//! or linear-filter support in optimal tiling, or whose queue cannot
//! compute, keeps the analytic pass ([`supported`]).
//!
//! Eden-original.

use std::sync::Arc;

use vulkano::{
    buffer::{BufferContents, BufferUsage, Subbuffer},
    command_buffer::{AutoCommandBufferBuilder, ClearColorImageInfo},
    descriptor_set::{DescriptorSet, WriteDescriptorSet},
    device::QueueFlags,
    format::{Format, FormatFeatures},
    image::{
        Image, ImageCreateInfo, ImageType, ImageUsage,
        sampler::{Filter, Sampler, SamplerAddressMode, SamplerCreateInfo},
        view::ImageView,
    },
    memory::allocator::AllocationCreateInfo,
    pipeline::{
        ComputePipeline, Pipeline, PipelineBindPoint, PipelineShaderStageCreateInfo,
        compute::ComputePipelineCreateInfo,
    },
};

use crate::{
    device::RenderDevice,
    error::RenderError,
    point_lights::PointLightUniform,
    shadow::{receiver::ShadowReceiver, uniform::ShadowUniform},
};

/// The grid's columns (`untuned`).
pub const COLUMNS: u32 = 160;
/// Its depth slices (`untuned`).
pub const SLICES: u32 = 64;
/// The first slice's near edge, world units of view depth.
pub const NEAR: f32 = 50.0;
/// The last slice's far edge: the analytic pass's sky ray.
pub const FAR: f32 = crate::fog::SKY_DISTANCE;
/// The Henyey-Greenstein asymmetry of the key light's scattering in the
/// volume: forward, so the fog brightens toward the sun (`untuned`, OURS;
/// 0.6 → 0.4 so the sun is not too intense).
pub const PHASE_G: f32 = 0.4;
/// The most the normalised phase may brighten the key light ([`phase_norm`]):
/// looking into the sun, the lobe is capped here (`untuned`, OURS; 4.0 → 2.5
/// with [`PHASE_G`]: about 2× the fog's light toward the sun, was 3.1×).
pub const PHASE_MAX: f32 = 2.5;
/// The share of the key light the volume scatters evenly, a stand-in for
/// the many-bounce light a single lobe leaves out: without it the fog away
/// from the sun goes grey-dark (`untuned`, OURS).
pub const PHASE_ISOTROPIC: f32 = 0.5;
/// The billows' drift with no wind, times the condition's drift
/// ([`crate::fog::FogTerms::wind`]); `untuned`, OURS.
pub const DRIFT_CALM: f32 = 1.0;
/// What a full wind (strength 1) adds to it; `untuned`, OURS.
pub const DRIFT_PER_STRENGTH: f32 = 3.0;
/// How much faster the fine octave drifts than the coarse one; `untuned`,
/// OURS.
pub const FINE_SPEEDUP: f32 = 1.8;
/// How long the billows are along the wind against across it; `untuned`,
/// OURS.
pub const WIND_STRETCH: f32 = 2.5;
/// The shafts fade in as the cosine between the view ray and the way
/// to the sun rises from `SHAFT_FROM` to `SHAFT_FULL`; looking away from the
/// sun the volume's light is the analytic pass's (`untuned`, OURS).
pub const SHAFT_FROM: f32 = 0.0;
/// See [`SHAFT_FROM`].
pub const SHAFT_FULL: f32 = 0.6;
/// The share of the key light a fully shadowed froxel keeps, so the
/// shadowed fog between shafts dims rather than going murky (`untuned`,
/// OURS).
pub const SHADOW_FLOOR: f32 = 0.45;
/// The four shadow taps per froxel spread over
/// this fraction of a froxel's width (and a quarter of it in depth), on a
/// grid turned per froxel (`untuned`, OURS).
pub const SHADOW_SPREAD: f32 = 0.8;
/// How much of the sun's hue the volume's key light takes; the
/// rest is the condition's tint (`untuned`, OURS).
pub const SUN_HUE_MIX: f32 = 0.2;
/// How much of a fire's light the fog scatters: 1 is as bright as the light
/// on a white surface beside it (OURS). Chosen in weather fog at night with
/// the lights at their brightest: a lantern's glow stays close to its post,
/// while at 2 it is a cloud over the trees behind.
pub const FIRE_SCATTER: f32 = 0.5;
/// The previous frame's share of each froxel after reprojection
/// (`untuned`, OURS).
pub const HISTORY: f32 = 0.9;
/// An eye that moves further than this in one frame is a cut or a
/// teleport and drops the history (world units; `untuned`, OURS: some forty
/// times a run's step per frame at 60 Hz).
pub const CUT_DISTANCE: f32 = 500.0;
/// The jitter's cycle, frames.
pub const JITTER_FRAMES: u32 = 16;
/// The volume's texel format.
pub const FORMAT: Format = Format::R16G16B16A16_SFLOAT;
/// The inject's workgroup, `x` and `y` (`z` 1).
const GROUP: u32 = 8;

/// The grid for an `extent`-pixel world: [`COLUMNS`] by
/// `round(COLUMNS / aspect)` (at least 1, at most [`COLUMNS`]) by [`SLICES`].
#[must_use]
pub fn grid(extent: [u32; 2]) -> [u32; 3] {
    let [w, h] = extent.map(|v| f64::from(v.max(1)));
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a row count in 1..=COLUMNS"
    )]
    let rows = (f64::from(COLUMNS) * h / w)
        .round()
        .clamp(1.0, f64::from(COLUMNS)) as u32;
    [COLUMNS, rows, SLICES]
}

/// The view depth at slice coordinate `k` (`0` the near edge, [`SLICES`]
/// the far edge; fractional between): `NEAR·(FAR/NEAR)^(k/SLICES)`.
#[must_use]
pub fn slice_depth(k: f32) -> f32 {
    #[allow(clippy::cast_precision_loss, reason = "a small slice count")]
    let slices = SLICES as f32;
    NEAR * (FAR / NEAR).powf(k / slices)
}

/// The Henyey-Greenstein phase of asymmetry `g` at `cos` (the angle between
/// the view ray and the way to the sun), relative to isotropic.
#[must_use]
pub fn phase(g: f32, cos: f32) -> f32 {
    (1.0 - g * g) / (1.0 + g * g - 2.0 * g * cos).max(1e-4).powf(1.5)
}

/// The phase's normaliser for a sun whose elevation has sine `sun_up` (the game's
/// up is `−Z`: the way to the sun's `−z`): `1 /` the mean over the
/// horizontal view directions (64 azimuths) of the scattered share, `iso`
/// evenly and the rest by [`phase`]. Multiplied in, it keeps the fog at eye
/// level, averaged around the eye, at the analytic level, whatever the
/// sun's height: the lobe only moves that light toward the sun's azimuth.
/// 1 for `g` 0 or `iso` 1.
#[must_use]
pub fn phase_norm(g: f32, iso: f32, sun_up: f32) -> f32 {
    let flat = (1.0 - sun_up.clamp(-1.0, 1.0).powi(2)).max(0.0).sqrt();
    let steps = 64_u16;
    let sum: f32 = (0..steps)
        .map(|i| {
            let a = std::f32::consts::TAU * (f32::from(i) + 0.5) / f32::from(steps);
            iso + (1.0 - iso) * phase(g, flat * a.cos())
        })
        .sum();
    f32::from(steps) / sum.max(1e-6)
}

/// The volume's noise offsets after `travel` seconds of drift, world units:
/// `xy` the coarse octave's, `zw` the fine one's ([`FINE_SPEEDUP`] times as
/// far). The drift runs along `wind` (the condition's drift velocity), at
/// [`DRIFT_CALM`] plus [`DRIFT_PER_STRENGTH`] × `strength` times its speed.
/// Shared wind: `travel` is the shared wind's (`eden_client::weather::
/// wind::travel`, [`crate::fog::FogTerms::time`]), the gusts' integral, so a
/// gust moves the billows on without a jump; the gusts moved there from here.
#[must_use]
pub fn drift(wind: [f32; 2], strength: f32, travel: f32) -> [f32; 4] {
    let scale = DRIFT_CALM + DRIFT_PER_STRENGTH * strength.clamp(0.0, 1.0);
    let [x, y] = wind.map(|v| v * scale * travel);
    [x, y, x * FINE_SPEEDUP, y * FINE_SPEEDUP]
}

/// How fast the billows' warp field evolves, its lattice
/// cells a second of the wind's travel at [`DRIFT_CALM`] (`untuned`, OURS);
/// times the drift's own strength factor, so the dust churns faster than
/// Fog and the churn surges with the gusts.
pub const MORPH_RATE: f32 = 0.06;

/// The inject's `billow` block for a condition's `(warp,
/// contrast, rise)` (`eden_client::weather::air::Air`) at `strength` after
/// `travel` seconds of the wind (the shared wind's, gusts integrated): the
/// warp field's morph phase ([`MORPH_RATE`] × the drift's strength factor ×
/// `travel`), the warp, the contrast less 1, and the rise's displacement
/// along world `z` (`−rise · travel`: up is `−Z`).
#[must_use]
pub fn billow((warp, contrast, rise): (f32, f32, f32), strength: f32, travel: f32) -> [f32; 4] {
    let scale = DRIFT_CALM + DRIFT_PER_STRENGTH * strength.clamp(0.0, 1.0);
    [
        MORPH_RATE * scale * travel,
        warp.max(0.0),
        contrast.max(0.0) - 1.0,
        -rise * travel,
    ]
}

/// OURS (so a weather ramp does not make the volumetric fog flicker): the
/// noise offsets both fogs scroll by, carried
/// from frame to frame as integrals of the drift's rates over the wind's
/// travel.
///
/// Before, each frame took the closed form, `rate × travel` ([`drift`],
/// [`billow`], `wind × time` in `fog.frag`). That holds only while the rate
/// is constant. Through a ramp the shared wind's heading and strength move
/// with the cross-fade (`eden_client::weather::wind::WindClock::step`), and
/// `travel` runs to ~3570 s, so the offset leapt by `Δrate × travel` each
/// frame: hundreds of units a frame at a noise scale of [`crate::fog::NOISE_SCALE`].
/// The billows strobed, and the volume's history clamp turned that into
/// flicker. Here a rate change moves the offset only by `rate × Δtravel`.
///
/// The first frame takes the closed form ([`FogDrift::settled`]), so a held
/// shot is unchanged. A travel that does not grow (a held clock, the wind's
/// wrap) moves nothing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FogDrift {
    /// The travel last carried to ([`crate::fog::FogTerms::time`]).
    travel: f32,
    /// The analytic pass's noise offset, world `xy` (`wind × travel` held).
    pub analytic: [f32; 2],
    /// The volume's `drift` block ([`drift`] held).
    pub volume: [f32; 4],
    /// The volume's `billow` block ([`billow`] held): the morph phase and the
    /// rise carried, the warp and the contrast this frame's.
    pub billow: [f32; 4],
}

impl FogDrift {
    /// The closed form at `terms`' travel: the offsets of rates that never
    /// changed.
    #[must_use]
    pub fn settled(terms: &crate::fog::FogTerms) -> Self {
        Self {
            travel: terms.time,
            analytic: terms.wind.map(|v| v * terms.time),
            volume: drift(terms.wind, terms.wind_strength, terms.time),
            billow: billow(
                (terms.billow_warp, terms.billow_contrast, terms.billow_rise),
                terms.wind_strength,
                terms.time,
            ),
        }
    }

    /// Carried on to `terms`' travel at `terms`' rates.
    #[must_use]
    pub fn next(&self, terms: &crate::fog::FogTerms) -> Self {
        let step = terms.time - self.travel;
        let step = if step.is_finite() { step.max(0.0) } else { 0.0 };
        let moved = drift(terms.wind, terms.wind_strength, step);
        let [morph, warp, contrast, rise] = billow(
            (terms.billow_warp, terms.billow_contrast, terms.billow_rise),
            terms.wind_strength,
            step,
        );
        let [ax, ay] = self.analytic;
        let [vx, vy, fx, fy] = self.volume;
        Self {
            travel: terms.time,
            analytic: [ax + terms.wind[0] * step, ay + terms.wind[1] * step],
            volume: [vx + moved[0], vy + moved[1], fx + moved[2], fy + moved[3]],
            billow: [
                self.billow[0] + morph,
                warp,
                contrast,
                self.billow[3] + rise,
            ],
        }
    }
}

/// The radical inverse of `i` in `base` (Halton), in `0..1`.
fn halton(mut i: u32, base: u32) -> f32 {
    let mut f = 1.0_f32;
    let mut r = 0.0_f32;
    #[allow(clippy::cast_precision_loss, reason = "a small base")]
    let b = base as f32;
    while i > 0 {
        f /= b;
        #[allow(clippy::cast_precision_loss, reason = "a digit below the base")]
        let digit = i.checked_rem(base).unwrap_or(0) as f32;
        r += f * digit;
        i = i.checked_div(base).unwrap_or(0);
    }
    r
}

/// The inject's offset within each froxel `frame` frames after a
/// cut: `xyz` in columns, rows and slices, each in `-0.5..0.5`; `w` the turn
/// of the shadow taps' grid, in `0..1` turns. Frame 0 is no offset (a reset
/// frame is the un-jittered volume); then Halton 2, 3, 5 and 7 over
/// [`JITTER_FRAMES`] frames.
#[must_use]
pub fn jitter(frame: u32) -> [f32; 4] {
    if frame == 0 {
        return [0.0; 4];
    }
    let i = frame
        .saturating_sub(1)
        .checked_rem(JITTER_FRAMES)
        .unwrap_or(0)
        .saturating_add(1);
    [
        halton(i, 2) - 0.5,
        halton(i, 3) - 0.5,
        halton(i, 5) - 0.5,
        halton(i, 7),
    ]
}

/// The history's share this frame, the eye at `eye` and last
/// frame's at `prev` (`None`: no last frame). 0 on the first frame and on a
/// cut (the eye moved further than [`CUT_DISTANCE`]), else [`HISTORY`].
#[must_use]
pub fn history_weight(prev: Option<[f32; 3]>, eye: [f32; 3]) -> f32 {
    let Some(prev) = prev else {
        return 0.0;
    };
    let moved = prev
        .iter()
        .zip(eye)
        .map(|(a, b)| (a - b) * (a - b))
        .sum::<f32>()
        .sqrt();
    if moved.is_finite() && moved <= CUT_DISTANCE {
        HISTORY
    } else {
        0.0
    }
}

/// [`slice_depth`]'s inverse: the slice coordinate of view depth `z`,
/// clamped to `0..=SLICES`.
#[must_use]
pub fn depth_slice(z: f32) -> f32 {
    #[allow(clippy::cast_precision_loss, reason = "a small slice count")]
    let slices = SLICES as f32;
    let k = (z.max(NEAR) / NEAR).ln() / (FAR / NEAR).ln() * slices;
    k.clamp(0.0, slices)
}

/// Whether `device` can hold and fill the volume: `RGBA16F` with storage
/// and linear filtering in optimal tiling, and a queue that computes.
#[must_use]
pub fn supported(device: &RenderDevice) -> bool {
    let physical = device.device().physical_device();
    let format = physical.format_properties(FORMAT).is_ok_and(|p| {
        p.optimal_tiling_features
            .contains(FormatFeatures::STORAGE_IMAGE | FormatFeatures::SAMPLED_IMAGE_FILTER_LINEAR)
    });
    let family = device.queue().queue_family_index();
    let compute = physical
        .queue_family_properties()
        .get(usize::try_from(family).unwrap_or(usize::MAX))
        .is_some_and(|q| q.queue_flags.intersects(QueueFlags::COMPUTE));
    format && compute
}

/// `Inject` in `fog_inject.comp`, std140: a `mat4` and twelve `vec4`s.
#[derive(Debug, Clone, Copy, PartialEq, BufferContents)]
#[repr(C)]
pub struct InjectUniform {
    /// Clip to camera-relative world.
    pub inv_view_proj: [[f32; 4]; 4],
    /// `xyz` the eye; `w` the key light's share of the light
    /// ([`crate::fog::FogTerms::volume_sun`]).
    pub eye: [f32; 4],
    /// `xyz` the grid; `w` the phase's asymmetry ([`PHASE_G`]).
    pub size: [f32; 4],
    /// `x` [`NEAR`], `y` [`FAR`], `z` [`SLICES`], `w` [`PHASE_MAX`].
    pub slices: [f32; 4],
    /// `xyz` the view's forward axis.
    pub fwd: [f32; 4],
    /// As `fog.frag`'s `air`.
    pub air: [f32; 4],
    /// As `fog.frag`'s `colour`.
    pub colour: [f32; 4],
    /// As `fog.frag`'s `sun_dir`.
    pub sun_dir: [f32; 4],
    /// As `fog.frag`'s `sun`.
    pub sun: [f32; 4],
    /// As `fog.frag`'s `wind`, `w` [`WIND_STRETCH`].
    pub wind: [f32; 4],
    /// The noise offsets ([`drift`]): `xy` coarse, `zw` fine.
    pub drift: [f32; 4],
    /// `x` [`SHAFT_FROM`], `y` [`SHAFT_FULL`], `z` [`SHADOW_FLOOR`], `w`
    /// [`SHADOW_SPREAD`].
    pub shafts: [f32; 4],
    /// `x` [`SUN_HUE_MIX`]; `y` [`FIRE_SCATTER`], 0 without fires, set by
    /// [`FogVolume::record`].
    pub tone: [f32; 4],
    /// The billows ([`billow`]): `x` the warp's morph phase (noise
    /// lattice units), `y` the warp, world units, `z` the contrast less 1,
    /// `w` the rise's displacement along world `z` (up is `−Z`). All 0: the
    /// billows as before.
    pub billow: [f32; 4],
}

/// `Temporal` in `fog_inject.comp` and `fog_integrate.comp`, std140: a
/// `mat4` and three `vec4`s.
#[derive(Debug, Clone, Copy, PartialEq, BufferContents)]
#[repr(C)]
pub struct TemporalUniform {
    /// Last frame's camera-relative world to clip.
    pub prev_view_proj: [[f32; 4]; 4],
    /// `xyz` last frame's eye; `w` the history's share ([`history_weight`]).
    pub prev_eye: [f32; 4],
    /// `xyz` last frame's forward axis.
    pub prev_fwd: [f32; 4],
    /// This frame's offset within each froxel ([`jitter`]).
    pub jitter: [f32; 4],
}

/// The last frame the volume recorded: its eye, forward axis and
/// camera-relative world to clip.
#[derive(Debug, Clone, Copy)]
struct LastFrame {
    eye: [f32; 3],
    fwd: [f32; 3],
    view_proj: [[f32; 4]; 4],
}

/// What the inject binds of a [`ShadowReceiver`]: its map, its block and its
/// fires.
#[derive(Debug)]
struct Receiver {
    map: Arc<ImageView>,
    block: Subbuffer<ShadowUniform>,
    fires: Subbuffer<PointLightUniform>,
}

impl Receiver {
    fn of(shadow: &ShadowReceiver) -> Self {
        Self {
            map: Arc::clone(&shadow.view),
            block: shadow.uniform.clone(),
            fires: shadow.lights.uniform.clone(),
        }
    }

    /// Whether `shadow` still binds the same.
    fn is(&self, shadow: &ShadowReceiver) -> bool {
        Arc::ptr_eq(&self.map, &shadow.view)
            && Arc::ptr_eq(self.block.buffer(), shadow.uniform.buffer())
            && Arc::ptr_eq(self.fires.buffer(), shadow.lights.uniform.buffer())
    }
}

/// The volume, its inject and integrate pipelines, their block and sets.
#[derive(Debug)]
pub struct FogVolume {
    pipeline: Arc<ComputePipeline>,
    /// The inject's set and what of the receiver it was built over
    /// (rebuilt when one of them changes).
    set: Option<(Receiver, Arc<DescriptorSet>)>,
    injected: Arc<ImageView>,
    device: RenderDevice,
    integrate: Arc<ComputePipeline>,
    /// One per parity: it writes `resolved[p]` and reads the
    /// history from `resolved[1 - p]`.
    integrate_sets: [Arc<DescriptorSet>; 2],
    uniform: Subbuffer<InjectUniform>,
    /// The injected volume blended with its reprojected history,
    /// ping-ponged a frame apart.
    resolved: [Arc<ImageView>; 2],
    temporal: Subbuffer<TemporalUniform>,
    /// The last frame recorded since the last cut, `None` before the first.
    last: Option<LastFrame>,
    /// Frames since the last cut (the jitter's index).
    frame: u32,
    /// Which of `resolved` this frame writes.
    parity: usize,
    /// The resolved volumes have not been cleared yet.
    fresh: bool,
    integrated: Arc<ImageView>,
    sampler: Arc<Sampler>,
    grid: [u32; 3],
}

/// A compute pipeline for `name`'s SPIR-V, its layout derived from it.
fn compute(
    device: &RenderDevice,
    name: &'static str,
    spirv: &[u8],
) -> Result<Arc<ComputePipeline>, RenderError> {
    let vk = device.device();
    let stage = PipelineShaderStageCreateInfo::new(crate::shaders::entry_point(vk, name, spirv)?);
    let layout = crate::pipeline_util::derived_layout(
        vk,
        std::slice::from_ref(&stage),
        ["derive a fog volume layout", "create a fog volume layout"],
    )?;
    ComputePipeline::new(
        Arc::clone(vk),
        crate::pipeline_cache::of(vk),
        ComputePipelineCreateInfo::stage_layout(stage, layout),
    )
    .map_err(RenderError::vulkan("create a fog volume pipeline"))
}

/// An `RGBA16F` 3-D image of `grid` for `usage`, and its view.
fn volume_image(
    device: &RenderDevice,
    grid: [u32; 3],
    usage: ImageUsage,
) -> Result<Arc<ImageView>, RenderError> {
    let image = Image::new(
        device.memory_allocator(),
        ImageCreateInfo {
            image_type: ImageType::Dim3d,
            format: FORMAT,
            extent: grid,
            usage,
            ..Default::default()
        },
        AllocationCreateInfo::default(),
    )
    .map_err(RenderError::vulkan("allocate the fog volume"))?;
    ImageView::new_default(image).map_err(RenderError::vulkan("view the fog volume"))
}

/// `air_fog.glsl` `air_volume_at`'s `at` in a picture of `frame` pixels: `xy`
/// 1 / its size, then `ln(depth) * z + w` the volume's third coordinate, which
/// is `(depth_slice(depth) - 0.5) / SLICES`.
#[expect(
    clippy::cast_precision_loss,
    reason = "the slice count is far below f32's exact range"
)]
pub(crate) fn air_volume_at(frame: [u32; 2]) -> [f32; 4] {
    let [w, h] = frame.map(|side| 1.0 / crate::shadow::extent_f32(side.max(1)));
    let scale = 1.0 / (FAR / NEAR).ln();
    [w, h, scale, -NEAR.ln() * scale - 0.5 / SLICES as f32]
}

/// The integrated volume as the draws after the apply read it
/// (`air_fog.glsl` `air_volume_at`).
#[derive(Debug, Clone)]
pub(crate) struct AirVolume {
    pub(crate) view: Arc<ImageView>,
    pub(crate) sampler: Arc<Sampler>,
    /// [`air_volume_at`]; all 0 without a volume, when the view is one clear
    /// texel nobody reads.
    pub(crate) at: [f32; 4],
}

impl AirVolume {
    /// What a pass binds while the frame has no volume.
    pub(crate) fn none(device: &RenderDevice) -> Result<Self, RenderError> {
        Self::even(device, [0.0; 4], [0.0; 4])
    }

    /// One texel `air` (light and transmittance) read by `at`.
    pub(crate) fn even(
        device: &RenderDevice,
        air: [f32; 4],
        at: [f32; 4],
    ) -> Result<Self, RenderError> {
        let usage = ImageUsage::SAMPLED | ImageUsage::TRANSFER_DST;
        let view = volume_image(device, [1; 3], usage)?;
        crate::submit::run_now(
            device,
            crate::submit::contexts!("the empty fog volume"),
            |builder| {
                builder
                    .clear_color_image(ClearColorImageInfo {
                        clear_value: air.into(),
                        ..ClearColorImageInfo::image(Arc::clone(view.image()))
                    })
                    .map_err(RenderError::vulkan("clear the empty fog volume"))?;
                Ok(())
            },
        )?;
        Ok(Self {
            view,
            sampler: volume_sampler(device)?,
            at,
        })
    }
}

/// Trilinear, clamped: a pixel past the last column or slice takes the edge's
/// value.
fn volume_sampler(device: &RenderDevice) -> Result<Arc<Sampler>, RenderError> {
    Sampler::new(
        Arc::clone(device.device()),
        SamplerCreateInfo {
            mag_filter: Filter::Linear,
            min_filter: Filter::Linear,
            address_mode: [SamplerAddressMode::ClampToEdge; 3],
            ..Default::default()
        },
    )
    .map_err(RenderError::vulkan("create the fog volume sampler"))
}

/// Set 0 of `pipeline`, written with `writes`.
fn set_of(
    device: &RenderDevice,
    pipeline: &ComputePipeline,
    writes: impl IntoIterator<Item = WriteDescriptorSet>,
) -> Result<Arc<DescriptorSet>, RenderError> {
    let set_layout = pipeline
        .layout()
        .set_layouts()
        .first()
        .ok_or(RenderError::Vulkan {
            context: "take a fog volume set layout",
            source: "a fog volume shader declares no set 0".into(),
        })?;
    DescriptorSet::new(
        device.descriptor_set_allocator(),
        Arc::clone(set_layout),
        writes,
        [],
    )
    .map_err(RenderError::vulkan("create a fog volume set"))
}

impl FogVolume {
    /// The volume for `grid` (see [`grid`]); `Ok(None)` when the device is
    /// not [`supported`].
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for a shader, pipeline, image or buffer failure.
    #[allow(clippy::too_many_lines, reason = "`new`'s steps in order, each named")]
    pub fn new(device: &RenderDevice, grid: [u32; 3]) -> Result<Option<Self>, RenderError> {
        if !supported(device) {
            return Ok(None);
        }
        let pipeline = compute(
            device,
            "fog_inject.comp",
            include_bytes!("../../shaders/fog_inject.comp.spv"),
        )?;
        let integrate = compute(
            device,
            "fog_integrate.comp",
            include_bytes!("../../shaders/fog_integrate.comp.spv"),
        )?;
        let injected = volume_image(device, grid, ImageUsage::STORAGE)?;
        // `TRANSFER_SRC`: the GPU test reads a column back.
        let integrated = volume_image(
            device,
            grid,
            ImageUsage::STORAGE | ImageUsage::SAMPLED | ImageUsage::TRANSFER_SRC,
        )?;
        let uniform = crate::host_buffer::written_one(
            device.memory_allocator(),
            BufferUsage::UNIFORM_BUFFER,
            InjectUniform {
                inv_view_proj: [[0.0; 4]; 4],
                eye: [0.0; 4],
                size: [0.0; 4],
                slices: [0.0; 4],
                fwd: [0.0; 4],
                air: [0.0; 4],
                colour: [0.0; 4],
                sun_dir: [0.0; 4],
                sun: [0.0; 4],
                wind: [0.0; 4],
                drift: [0.0; 4],
                shafts: [0.0; 4],
                tone: [0.0; 4],
                billow: [0.0; 4],
            },
            "allocate the fog inject uniform",
        )?;
        // `TRANSFER_DST`: cleared once, so the first frame's history (unused,
        // weight 0) is never an uninitialised read.
        let resolved_usage = ImageUsage::STORAGE | ImageUsage::SAMPLED | ImageUsage::TRANSFER_DST;
        let resolved = [
            volume_image(device, grid, resolved_usage)?,
            volume_image(device, grid, resolved_usage)?,
        ];
        let temporal = crate::host_buffer::written_one(
            device.memory_allocator(),
            BufferUsage::UNIFORM_BUFFER,
            TemporalUniform {
                prev_view_proj: [[0.0; 4]; 4],
                prev_eye: [0.0; 4],
                prev_fwd: [0.0; 4],
                jitter: [0.0; 4],
            },
            "allocate the fog temporal uniform",
        )?;
        let sampler = volume_sampler(device)?;
        let [resolved_a, resolved_b] = &resolved;
        let integrate_set = |p: usize| {
            // This frame's resolved volume and last frame's.
            let (now, last) = if p == 0 {
                (resolved_a, resolved_b)
            } else {
                (resolved_b, resolved_a)
            };
            set_of(
                device,
                &integrate,
                [
                    WriteDescriptorSet::buffer(0, uniform.clone()),
                    WriteDescriptorSet::image_view(1, Arc::clone(&injected)),
                    WriteDescriptorSet::image_view(2, Arc::clone(&integrated)),
                    WriteDescriptorSet::buffer(3, temporal.clone()),
                    WriteDescriptorSet::image_view(4, Arc::clone(now)),
                    WriteDescriptorSet::image_view_sampler(
                        5,
                        Arc::clone(last),
                        Arc::clone(&sampler),
                    ),
                ],
            )
        };
        let integrate_sets = [integrate_set(0)?, integrate_set(1)?];
        Ok(Some(Self {
            pipeline,
            set: None,
            injected,
            device: device.clone(),
            integrate,
            integrate_sets,
            uniform,
            resolved,
            temporal,
            last: None,
            frame: 0,
            parity: 0,
            fresh: true,
            integrated,
            sampler,
            grid,
        }))
    }

    /// The grid it was built for.
    #[must_use]
    pub const fn grid(&self) -> [u32; 3] {
        self.grid
    }

    /// The integrated volume `(S, T)`, the apply's to sample.
    #[must_use]
    pub fn integrated(&self) -> &Arc<ImageView> {
        &self.integrated
    }

    /// Its sampler: trilinear, clamped to the edge.
    #[must_use]
    pub fn sampler(&self) -> &Arc<Sampler> {
        &self.sampler
    }

    /// Writes `block` and records the inject, its key light shadowed by
    /// `shadow`'s cascades and the fog lit by its fires, then the integrate, outside any render
    /// pass. `view_proj` is this frame's camera-relative world to clip (the inverse of
    /// `block.inv_view_proj`), kept to reproject the next frame's history; the jitter and the
    /// history's share follow [`jitter`] and [`history_weight`].
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if a block will not write, the inject's set
    /// will not build or a dispatch will not record.
    #[allow(
        clippy::large_types_passed_by_value,
        reason = "the block is written by value into its uniform buffer"
    )]
    pub fn record<L>(
        &mut self,
        builder: &mut AutoCommandBufferBuilder<L>,
        mut block: InjectUniform,
        view_proj: [[f32; 4]; 4],
        shadow: &ShadowReceiver,
    ) -> Result<(), RenderError> {
        // Without fires their block is not written: it still holds the last.
        block.tone[1] = if shadow.lights.on { FIRE_SCATTER } else { 0.0 };
        // Behind the frame gate.
        let gate = self.device.frame_gate().clone();
        gate.write_value(&self.uniform, block, "write the fog inject uniform")?;
        let [ex, ey, ez, _] = block.eye;
        let [fx, fy, fz, _] = block.fwd;
        let now = LastFrame {
            eye: [ex, ey, ez],
            fwd: [fx, fy, fz],
            view_proj,
        };
        let weight = history_weight(self.last.map(|l| l.eye), now.eye);
        if weight == 0.0 {
            self.frame = 0;
        }
        let last = self.last.unwrap_or(now);
        gate.write_value(
            &self.temporal,
            TemporalUniform {
                prev_view_proj: last.view_proj,
                prev_eye: [last.eye[0], last.eye[1], last.eye[2], weight],
                prev_fwd: [last.fwd[0], last.fwd[1], last.fwd[2], 0.0],
                jitter: jitter(self.frame),
            },
            "write the fog temporal uniform",
        )?;
        self.last = Some(now);
        self.frame = self.frame.wrapping_add(1);
        if self.fresh {
            for view in &self.resolved {
                builder
                    .clear_color_image(ClearColorImageInfo::image(Arc::clone(view.image())))
                    .map_err(RenderError::vulkan("clear the fog history"))?;
            }
            self.fresh = false;
        }
        if self.set.as_ref().is_none_or(|(over, _)| !over.is(shadow)) {
            let set = set_of(
                &self.device,
                &self.pipeline,
                [
                    WriteDescriptorSet::buffer(0, self.uniform.clone()),
                    WriteDescriptorSet::image_view(1, Arc::clone(&self.injected)),
                    WriteDescriptorSet::buffer(2, shadow.uniform.clone()),
                    WriteDescriptorSet::image_view_sampler(
                        3,
                        Arc::clone(&shadow.view),
                        Arc::clone(&shadow.sampler),
                    ),
                    WriteDescriptorSet::buffer(4, self.temporal.clone()),
                    WriteDescriptorSet::buffer(5, shadow.lights.uniform.clone()),
                ],
            )?;
            self.set = Some((Receiver::of(shadow), set));
        }
        let Some((_, set)) = self.set.as_ref() else {
            return Ok(());
        };
        let [x, y, z] = self.grid;
        builder
            .bind_pipeline_compute(Arc::clone(&self.pipeline))
            .map_err(RenderError::vulkan("bind the fog inject pipeline"))?
            .bind_descriptor_sets(
                PipelineBindPoint::Compute,
                Arc::clone(self.pipeline.layout()),
                0,
                Arc::clone(set),
            )
            .map_err(RenderError::vulkan("bind the fog inject set"))?;
        // SAFETY: the dispatch reads only the blocks and the shadow map
        // and writes only the volume bound above (set 0, built against this
        // pipeline's layout);
        // the shader returns for any invocation outside the grid, which the
        // rounded-up group count may cover.
        unsafe { builder.dispatch([x.div_ceil(GROUP), y.div_ceil(GROUP), z]) }
            .map_err(RenderError::vulkan("record the fog inject"))?;
        let [even, odd] = &self.integrate_sets;
        let integrate_set = if self.parity == 0 { even } else { odd };
        builder
            .bind_pipeline_compute(Arc::clone(&self.integrate))
            .map_err(RenderError::vulkan("bind the fog integrate pipeline"))?
            .bind_descriptor_sets(
                PipelineBindPoint::Compute,
                Arc::clone(self.integrate.layout()),
                0,
                Arc::clone(integrate_set),
            )
            .map_err(RenderError::vulkan("bind the fog integrate set"))?;
        // SAFETY: one invocation per column; it reads the blocks, the
        // injected volume and last frame's resolved one, and writes only the
        // integrated volume and this frame's resolved one (set 0, built
        // against this pipeline's layout, the two resolved volumes distinct);
        // it returns for any column outside the grid, which the rounded-up
        // group count may cover.
        unsafe { builder.dispatch([x.div_ceil(GROUP), y.div_ceil(GROUP), 1]) }
            .map_err(RenderError::vulkan("record the fog integrate"))?;
        self.parity ^= 1;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
