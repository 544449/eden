//! OURS: the
//! receivers' half of the weather's surfaces, `surface.glsl`'s block and the
//! occlusion map it samples. Carried on [`super::receiver::ShadowReceiver`], so every
//! pass that takes the sun's shadow takes these with it; a pass whose layout
//! does not declare them writes nothing (`super::receiver::ShadowReceiver::surface_writes`).
//!
//! **Off is the base program.** The block is written with every level 0 and
//! no map, and the passes draw their pipelines built without
//! [`SURFACE_CONSTANT_ID`], so not one instruction of `surface.glsl` runs.
//!
//! Eden-original.

use std::sync::Arc;

use vulkano::{
    buffer::{BufferContents, BufferUsage, Subbuffer},
    descriptor_set::{WriteDescriptorSet, layout::DescriptorSetLayout},
    image::{
        sampler::{
            Filter, LOD_CLAMP_NONE, Sampler, SamplerAddressMode, SamplerCreateInfo,
            SamplerMipmapMode,
        },
        view::ImageView,
    },
    memory::allocator::AllocationCreateInfo,
};

use super::uniform::ShadowFrame;
use crate::{device::RenderDevice, error::RenderError};

/// `surface.glsl`'s `GAME_SURFACE` specialization constant (the next free id
/// after `ALPHA_COVERAGE`'s 20): bit 0 the weather, bit 1 Day and Night's
/// light of fires and soft shadows.
pub const SURFACE_CONSTANT_ID: u32 = 21;

/// What a pipeline does to a surface beyond the client's own light.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Surfaces {
    /// The weather's levels (`surface.glsl`).
    Weather,
    /// The light of fires (`point_light.glsl`) and the soft shadows
    /// (`shadow_sample.glsl`), which are 0 where only the other is on.
    Lights,
    /// Both.
    Both,
}

impl Surfaces {
    /// `None`: the base pipeline.
    pub(crate) const fn of(weather: bool, lights: bool) -> Option<Self> {
        match (weather, lights) {
            (true, false) => Some(Self::Weather),
            (false, true) => Some(Self::Lights),
            (true, true) => Some(Self::Both),
            (false, false) => None,
        }
    }

    /// The value of [`SURFACE_CONSTANT_ID`].
    pub(crate) const fn constant(self) -> i32 {
        match self {
            Self::Weather => 1,
            Self::Lights => 2,
            Self::Both => 3,
        }
    }

    /// What stands in, if it is there, while a pipeline with `self` is built.
    pub(crate) const fn parts(self) -> &'static [Self] {
        match self {
            Self::Both => &[Self::Weather, Self::Lights],
            Self::Weather | Self::Lights => &[],
        }
    }
}

/// The receiver's depth bias against the occlusion map, world units
/// (`untuned`): a surface this far below the map's top still counts as the
/// top (its own caster bias and the texel's slope).
pub const EXPOSURE_BIAS: f32 = 12.0;
/// The same against the coarse map, whose texels are ~6 times wider
/// (`untuned`).
pub const COARSE_EXPOSURE_BIAS: f32 = 48.0;
/// The exposure filter's tap spacing, texels (`untuned`): a 3x3 of
/// 1.5-texel steps (each a bilinear compare) blurs a roof's edge over ~20
/// world units at 5 a texel.
pub const EXPOSURE_SPACING: f32 = 1.5;
/// The fade to "open sky" over the map's rim, in 1/uv: the outer ~4 %.
pub const EXPOSURE_FADE: f32 = 24.0;
/// How much of the sky a canopy (an alpha-tested or blended caster:
/// leaf cards, fronds, lattices) keeps off what is under it
/// (75 %): `exposure = min(open, 1 − CUTOUT_SHELTER ×
/// canopy)`, so the wet, snow and dust under trees build to a quarter.
pub const CUTOUT_SHELTER: f32 = 0.75;

/// OURS (`untuned`; so the wet specular has a base level and is not noise
/// only): the wet
/// film's gloss where the surface noise sits at its mean. The noise swings it
/// by [`WET_FILM_SWING`] over its whole range.
pub const WET_FILM_BASE: f32 = 0.8;
/// The film's swing over the noise's `0..1`: ±0.2 about [`WET_FILM_BASE`].
pub const WET_FILM_SWING: f32 = 0.4;
/// How much of the micro relief's bump the water fills at a full soak.
pub const WET_BUMP_FILL: f32 = 0.75;

/// `surface.glsl`'s film at surface noise `noise` (`0..1`, mean 0.5): the
/// base, swung by the noise and never ruled by it. Formerly `0.35 +
/// 0.65 × noise`, and the same noise also set the lobe's width, so the sheen
/// read as the noise alone.
#[must_use]
pub fn wet_film(noise: f32) -> f32 {
    WET_FILM_SWING
        .mul_add(noise - 0.5, WET_FILM_BASE)
        .clamp(0.0, 1.0)
}

/// The film's sheen at soak `w` (`0..1`): `w × wet_film(noise)`. The level
/// follows the wetness; the noise only modulates it (`surface.glsl`'s
/// `0.35 × w × sheen`, before the texel's brightness, the gloss and the cap).
#[must_use]
pub fn wet_sheen(w: f32, noise: f32) -> f32 {
    w.clamp(0.0, 1.0) * wet_film(noise)
}

/// How much of the wet film's micro bump shows at soak `w`: the water fills
/// the relief, so a soaked surface keeps a coherent sheen.
#[must_use]
pub fn wet_bump_keep(w: f32) -> f32 {
    WET_BUMP_FILL.mul_add(-w.clamp(0.0, 1.0), 1.0)
}

/// OURS (`untuned`; so light rain or fog weather does not ripple every
/// puddle): each ripple cell's drop
/// cycles this often a second (`rain_rings.glsl`).
pub const RIPPLE_HZ: f32 = 1.3;
/// How far below a cell's draw the rain's rate fades its ring in.
pub const RIPPLE_GATE: f32 = 0.05;
/// A ring's strength at the faintest rain, of the full.
pub const RIPPLE_STRENGTH_MIN: f32 = 0.5;

/// The shaders' `game_hash12` (Dave Hoskins' hash12): a hash in `0..1` of a
/// cell.
#[must_use]
pub fn ripple_hash(p: [f32; 2]) -> f32 {
    let fract = |v: f32| v - v.floor();
    let mut p3 = [p[0], p[1], p[0]].map(|v| fract(v * 0.1031));
    let d = p3[0] * (p3[1] + 33.33) + p3[1] * (p3[2] + 33.33) + p3[2] * (p3[0] + 33.33);
    p3 = p3.map(|v| v + d);
    fract((p3[0] + p3[1]) * p3[2])
}

/// How much of cell `cell`'s ring shows in the cycle that holds time `t`
/// at the rain's `rate` (`0..1`): the shaders' `on`. The cell rings when the
/// rate passes that cycle's draw for it, faded in over [`RIPPLE_GATE`]
/// below; at a rate of 0 no cell rings.
#[must_use]
pub fn ripple_on(cell: [f32; 2], t: f32, rate: f32) -> f32 {
    let h = ripple_hash(cell);
    let cycle = (t * RIPPLE_HZ + h * 7.0).floor();
    let draw = ripple_hash([cell[0] + cycle * 0.618, cell[1] + cycle * 1.414]);
    ((rate.clamp(0.0, 1.0) - draw) / RIPPLE_GATE).clamp(0.0, 1.0)
}

/// OURS (`untuned`; puddles in low
/// terrain or on non-sloped terrain): a puddle fades out as the ground's
/// up-facing share (`-n.z`) falls from the second to the first: none on a
/// slope steeper than ~20 degrees, all of it under ~8.
pub const PUDDLE_SLOPE_MIN: f32 = 0.94;
/// See [`PUDDLE_SLOPE_MIN`].
pub const PUDDLE_SLOPE_MAX: f32 = 0.99;
/// A puddle fills as the hollow measure ([`puddle_hollow`]) rises over this
/// band.
pub const PUDDLE_HOLLOW_MIN: f32 = 0.6;
/// See [`PUDDLE_HOLLOW_MIN`].
pub const PUDDLE_HOLLOW_MAX: f32 = 0.72;
/// How far a full terrain hollow lifts the hollow measure (and a full rise
/// lowers it): at 0.4 a full hollow pools over most of the noise, a rise
/// over none of it.
pub const PUDDLE_LOW_GAIN: f32 = 0.4;

/// GLSL's `smoothstep`.
fn smoothstep(lo: f32, hi: f32, v: f32) -> f32 {
    let t = ((v - lo) / (hi - lo)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// `surface.glsl`'s hollow measure, `0..1`: `noise` (the puddle mask's
/// noise, mean 0.5; alone it is the plain mask) lifted where the
/// terrain lies under its surroundings and lowered where it rises over them
/// (`low`, `-1..=1`, 0 on level ground: [`crate::terrain::pool::PoolMap`]). The
/// noise stays the puddles' shape.
#[must_use]
pub fn puddle_hollow(noise: f32, low: f32) -> f32 {
    PUDDLE_LOW_GAIN.mul_add(low, noise).clamp(0.0, 1.0)
}

/// OURS (`untuned`): the soak at which puddles start to fill
/// ([`puddle_fill`]).
pub const PUDDLE_FILL_START: f32 = 0.25;
/// OURS (`untuned`): the hollow measure the pool's edge starts at, the
/// deepest spots only ([`puddle_fill`]).
pub const PUDDLE_FILL_EDGE: f32 = 0.95;
/// OURS (`untuned`): a new pool's rim on the hollow measure, widening to
/// the full outline's band as it fills ([`puddle_fill`]).
pub const PUDDLE_FILL_RIM: f32 = 0.03;

/// `surface.glsl`'s `game_puddle_fill`: how far a puddle covers ground of
/// hollow measure `hollow` at soak `wet`, `0..1`. Past
/// [`PUDDLE_FILL_START`] the pool's edge sinks from [`PUDDLE_FILL_EDGE`]
/// (the deepest spots only) to [`PUDDLE_HOLLOW_MIN`] at a full soak; it
/// fades in over the first 0.05 of the fill. A drying surface retraces it:
/// the soak is the only state.
#[must_use]
pub fn puddle_fill(hollow: f32, wet: f32) -> f32 {
    let fill = ((wet - PUDDLE_FILL_START) / (1.0 - PUDDLE_FILL_START)).clamp(0.0, 1.0);
    let band =
        (PUDDLE_HOLLOW_MAX - PUDDLE_HOLLOW_MIN - PUDDLE_FILL_RIM).mul_add(fill, PUDDLE_FILL_RIM);
    let edge = (PUDDLE_HOLLOW_MIN - PUDDLE_FILL_EDGE).mul_add(fill, PUDDLE_FILL_EDGE);
    smoothstep(edge, edge + band, hollow) * smoothstep(0.0, 0.05, fill)
}

/// Where a puddle lies at soak `wet`, `0..1` (`surface.glsl`'s `pool` before
/// the gloss and the canopy): in a hollow, on ground whose up-facing share
/// is `up`.
#[must_use]
pub fn puddle_mask(noise: f32, up: f32, low: f32, wet: f32) -> f32 {
    puddle_fill(puddle_hollow(noise, low), wet) * smoothstep(PUDDLE_SLOPE_MIN, PUDDLE_SLOPE_MAX, up)
}

/// The option's box: on when `1`.
const SNOW_GLINT_SWITCH: &str = "EDEN_SNOW_GLINT";

/// Whether the weather's snow is to glint in the sun (`snow_glint.glsl`).
pub(crate) fn snow_glint_wanted() -> bool {
    crate::switches::var(SNOW_GLINT_SWITCH).is_some_and(|value| value.trim() == "1")
}

/// The weather's levels on surfaces this frame, each `0..=1`, and its rain.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SurfaceTerms {
    /// Wetness.
    pub wet: f32,
    /// Snow cover.
    pub snow: f32,
    /// Dust or ash cover.
    pub dust: f32,
    /// Frost (light, under snow).
    pub frost: f32,
    /// The rain falling now, `0..=1` (ripples on puddles).
    pub rain: f32,
    /// The weather's clock, seconds (it stands still on a held shot).
    pub time: f32,
    /// The sky a wet surface mirrors, the map's sky ramp at ~22.5,
    /// 45 and 90 degrees of elevation (`surface.glsl` `game_sky_env`); `None`
    /// without a ramp (the haze alone).
    pub sky: Option<[[f32; 3]; 3]>,
    /// The overcast, `0..=1`: the mirrored sky goes toward the haze as the
    /// dome does.
    pub overcast: f32,
}

impl SurfaceTerms {
    /// Whether any level shows on a surface.
    #[must_use]
    pub fn live(&self) -> bool {
        [self.wet, self.snow, self.dust, self.frost]
            .iter()
            .any(|&v| v > 0.0)
    }
}

/// `GameSurface` in `surface.glsl`: std140, two `mat4`s and ten `vec4`s,
/// 288 bytes.
#[derive(Debug, Clone, Copy, PartialEq, BufferContents)]
#[repr(C)]
pub struct SurfaceUniform {
    /// The occlusion map's light clip from `world − occl_origin.xyz`.
    pub occl_vp: [[f32; 4]; 4],
    /// `xyz` its box centre; `w` 1 when the map was drawn.
    pub occl_origin: [f32; 4],
    /// `x` one texel in uv, `y` the receiver bias in depth, `z` the filter's
    /// tap spacing in texels, `w` the rim fade in 1/uv.
    pub occl_params: [f32; 4],
    /// `x` wet, `y` snow, `z` dust, `w` frost.
    pub terms: [f32; 4],
    /// `x` rain falling, `y` the clock, `z` [`CUTOUT_SHELTER`]; `w`
    /// 1 while the env probe is bound (`surface.glsl` `game_probe`).
    pub rain: [f32; 4],
    /// `xyz` the eye; `w` the overcast.
    pub eye: [f32; 4],
    /// The coarse map's light clip, as `occl_vp`.
    pub coarse_vp: [[f32; 4]; 4],
    /// Its box centre; `w` 1 when drawn.
    pub coarse_origin: [f32; 4],
    /// As `occl_params`.
    pub coarse_params: [f32; 4],
    /// The sky ramp's rows, low to the zenith; `w` 1 when present.
    pub sky: [[f32; 4]; 3],
}

impl SurfaceUniform {
    /// Nothing on any surface, no map: what the block holds while off.
    pub const OFF: Self = Self {
        occl_vp: [[0.0; 4]; 4],
        occl_origin: [0.0; 4],
        occl_params: [0.0; 4],
        terms: [0.0; 4],
        rain: [0.0; 4],
        eye: [0.0; 4],
        coarse_vp: [[0.0; 4]; 4],
        coarse_origin: [0.0; 4],
        coarse_params: [0.0; 4],
        sky: [[0.0; 4]; 3],
    };

    /// This frame's block: `terms` seen from `eye`, over the fine and the
    /// coarse occlusion maps' frames and sides where they were drawn.
    #[must_use]
    pub fn new(terms: &SurfaceTerms, eye: [f32; 3], maps: [Option<(ShadowFrame, u32)>; 2]) -> Self {
        let mut out = Self {
            terms: [terms.wet, terms.snow, terms.dust, terms.frost].map(|v| v.clamp(0.0, 1.0)),
            rain: [terms.rain.clamp(0.0, 1.0), terms.time, CUTOUT_SHELTER, 0.0],
            eye: [eye[0], eye[1], eye[2], terms.overcast.clamp(0.0, 1.0)],
            sky: terms
                .sky
                .map_or([[0.0; 4]; 3], |rows| rows.map(|[r, g, b]| [r, g, b, 1.0])),
            ..Self::OFF
        };
        let block = |(frame, size): (ShadowFrame, u32), bias: f32| {
            let range = frame.depth[1] - frame.depth[0];
            #[allow(clippy::cast_precision_loss, reason = "a texture side")]
            let texel = 1.0 / size.max(1) as f32;
            (
                frame.view_proj,
                [frame.origin[0], frame.origin[1], frame.origin[2], 1.0],
                [
                    texel,
                    if range > 0.0 { bias / range } else { 0.0 },
                    EXPOSURE_SPACING,
                    EXPOSURE_FADE,
                ],
            )
        };
        let [fine, coarse] = maps;
        if let Some(map) = fine {
            (out.occl_vp, out.occl_origin, out.occl_params) = block(map, EXPOSURE_BIAS);
        }
        if let Some(map) = coarse {
            (out.coarse_vp, out.coarse_origin, out.coarse_params) =
                block(map, COARSE_EXPOSURE_BIAS);
        }
        out
    }

    /// This block as the translated props read it: every
    /// level at `share` (`0..=1`) of the weather's.
    #[must_use]
    pub fn for_props(mut self, share: f32) -> Self {
        let share = share.clamp(0.0, 1.0);
        self.terms = self.terms.map(|level| level * share);
        self
    }
}

/// OURS (big props fade to the weather
/// effects; `untuned`): the seconds of the weather's clock over which the
/// translated props take the weather's levels, once the last of them is on
/// its surface twin (`Scene::weather_dx9s`).
pub const PROP_FADE_SECONDS: f32 = 4.0;

/// The translated props' share of the weather's levels. They
/// move onto their surface twins over many frames after the weather starts
/// (`Scene::weather_dx9s`), by when the levels may be well up: each part
/// stepped from dry to wet as its twin landed. Now the props' block
/// ([`SurfaceBinding::props`]) holds the levels at 0 while they move, then
/// brings them up over [`PROP_FADE_SECONDS`] of the weather's clock
/// ([`SurfaceTerms::time`]: no clock of its own), all props together. After
/// that the props follow the levels as the terrain does, down as well as up.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) enum PropFade {
    /// The props take the levels whole.
    #[default]
    Full,
    /// Parts are still moving onto their twins: none of the levels.
    Held,
    /// The move ended at `since` on the weather's clock.
    Rising {
        /// [`SurfaceTerms::time`] when the move ended.
        since: f32,
    },
}

impl PropFade {
    /// This frame's share, `0..=1`: `moving` while parts move onto their
    /// twins, `time` the weather's clock.
    pub(crate) fn step(&mut self, moving: bool, time: f32) -> f32 {
        *self = match *self {
            _ if moving => Self::Held,
            Self::Held => Self::Rising { since: time },
            // A clock that went back (a new map's weather) ends the fade.
            Self::Rising { since } if !(0.0..PROP_FADE_SECONDS).contains(&(time - since)) => {
                Self::Full
            }
            kept => kept,
        };
        match *self {
            Self::Full => 1.0,
            Self::Held => 0.0,
            Self::Rising { since } => smoothstep(0.0, 1.0, (time - since) / PROP_FADE_SECONDS),
        }
    }
}

/// What a receiver binds for the surfaces: the block, the occlusion map (a
/// 1x1 placeholder while there is none) and its compare sampler, and whether
/// the passes draw their surface pipelines.
#[derive(Debug, Clone)]
pub(crate) struct SurfaceBinding {
    pub(crate) uniform: Subbuffer<SurfaceUniform>,
    /// The block as the translated props bind it
    /// ([`SurfaceBinding::prop_writes`]): `uniform` with its levels at the
    /// props' share ([`PropFade`]).
    pub(crate) props: Subbuffer<SurfaceUniform>,
    pub(crate) map: Arc<ImageView>,
    /// The coarse, map-wide occlusion map.
    pub(crate) coarse: Arc<ImageView>,
    /// The fine and the coarse maps' canopies.
    pub(crate) canopy: [Arc<ImageView>; 2],
    pub(crate) sampler: Arc<Sampler>,
    /// The depth layer [`SurfaceBinding::off`] was
    /// built over, where the maps go back when the occlusion map is dropped.
    /// `sampler` compares, so only a depth view can stand there: the
    /// contact mask (`R16G16B16A16_SFLOAT`) failed every descriptor set built
    /// after (the next map's terrain, so no travel loaded its map).
    pub(crate) rest: Arc<ImageView>,
    /// The passes draw their `GAME_SURFACE` pipelines.
    pub(crate) on: bool,
    /// The probe's cube view (`binding + 5`), or
    /// `None` (the placeholder is bound and `rain.w` stays 0).
    pub(crate) probe: Option<Arc<ImageView>>,
    /// A 1x1 cube, cleared transparent: what `binding + 5` holds without a
    /// probe, and always in the probe's own faces ([`SurfaceBinding::faces`]).
    pub(crate) placeholder_cube: Arc<ImageView>,
    /// The probe's trilinear sampler.
    pub(crate) probe_sampler: Arc<Sampler>,
}

impl SurfaceBinding {
    /// Off: [`SurfaceUniform::OFF`] over `map` (a placeholder layer).
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if the block cannot be allocated.
    pub(crate) fn off(
        device: &RenderDevice,
        map: Arc<ImageView>,
        sampler: Arc<Sampler>,
    ) -> Result<Self, RenderError> {
        let block = || {
            crate::host_buffer::written_one(
                device.memory_allocator(),
                BufferUsage::UNIFORM_BUFFER,
                SurfaceUniform::OFF,
                "allocate the surface uniform",
            )
        };
        Ok(Self {
            uniform: block()?,
            props: block()?,
            coarse: Arc::clone(&map),
            canopy: [Arc::clone(&map), Arc::clone(&map)],
            rest: Arc::clone(&map),
            map,
            sampler,
            on: false,
            probe: None,
            placeholder_cube: placeholder_cube(device)?,
            probe_sampler: Sampler::new(
                Arc::clone(device.device()),
                SamplerCreateInfo {
                    mag_filter: Filter::Linear,
                    min_filter: Filter::Linear,
                    mipmap_mode: SamplerMipmapMode::Linear,
                    address_mode: [SamplerAddressMode::ClampToEdge; 3],
                    // The default allows level 0 only: the wet film's sheen
                    // reads a blurrier one (`surface.glsl`).
                    lod: 0.0..=LOD_CLAMP_NONE,
                    ..Default::default()
                },
            )
            .map_err(RenderError::vulkan("create the env probe sampler"))?,
        })
    }

    /// The maps and canopies back on [`Self::rest`]
    /// (no occlusion map held).
    pub(crate) fn rest_maps(&mut self) {
        self.map = Arc::clone(&self.rest);
        self.coarse = Arc::clone(&self.rest);
        self.canopy = [Arc::clone(&self.rest), Arc::clone(&self.rest)];
    }

    /// This binding as the probe's own faces take
    /// it: no surface pipelines and the placeholder in the probe's slot, so a
    /// face never binds the cube it renders into (and draws no wet terms).
    #[must_use]
    pub(crate) fn faces(&self) -> Self {
        Self {
            on: false,
            probe: None,
            ..self.clone()
        }
    }

    /// The block at `binding`, the fine and the coarse maps at `binding + 1`
    /// and `+ 2`, their canopies at `+ 3` and `+ 4`, when `layout` declares
    /// them all (a receiver that does not include `surface.glsl` gets none);
    /// The probe's cube (or the placeholder) at `+ 5` where declared.
    pub(crate) fn writes(
        &self,
        layout: &DescriptorSetLayout,
        binding: u32,
    ) -> Vec<WriteDescriptorSet> {
        self.writes_over(&self.uniform, layout, binding)
    }

    /// [`SurfaceBinding::writes`] for the translated props,
    /// over their own block ([`SurfaceBinding::props`]).
    pub(crate) fn prop_writes(
        &self,
        layout: &DescriptorSetLayout,
        binding: u32,
    ) -> Vec<WriteDescriptorSet> {
        self.writes_over(&self.props, layout, binding)
    }

    /// [`SurfaceBinding::writes`] with `uniform` as the block.
    fn writes_over(
        &self,
        uniform: &Subbuffer<SurfaceUniform>,
        layout: &DescriptorSetLayout,
        binding: u32,
    ) -> Vec<WriteDescriptorSet> {
        let map = binding.saturating_add(1);
        let coarse = binding.saturating_add(2);
        let canopy = [binding.saturating_add(3), binding.saturating_add(4)];
        if ![binding, map, coarse, canopy[0], canopy[1]]
            .iter()
            .all(|at| layout.bindings().contains_key(at))
        {
            return Vec::new();
        }
        let [fine_canopy, coarse_canopy] = &self.canopy;
        vec![
            WriteDescriptorSet::buffer(binding, uniform.clone()),
            WriteDescriptorSet::image_view_sampler(
                map,
                Arc::clone(&self.map),
                Arc::clone(&self.sampler),
            ),
            WriteDescriptorSet::image_view_sampler(
                coarse,
                Arc::clone(&self.coarse),
                Arc::clone(&self.sampler),
            ),
            WriteDescriptorSet::image_view_sampler(
                canopy[0],
                Arc::clone(fine_canopy),
                Arc::clone(&self.sampler),
            ),
            WriteDescriptorSet::image_view_sampler(
                canopy[1],
                Arc::clone(coarse_canopy),
                Arc::clone(&self.sampler),
            ),
        ]
        .into_iter()
        .chain(
            layout
                .bindings()
                .contains_key(&binding.saturating_add(5))
                .then(|| {
                    WriteDescriptorSet::image_view_sampler(
                        binding.saturating_add(5),
                        Arc::clone(self.probe.as_ref().unwrap_or(&self.placeholder_cube)),
                        Arc::clone(&self.probe_sampler),
                    )
                }),
        )
        .collect()
    }
}

/// A 1x1 cube cleared to transparent black ("uncovered"), with one submit.
fn placeholder_cube(device: &RenderDevice) -> Result<Arc<ImageView>, RenderError> {
    use vulkano::{
        command_buffer::ClearColorImageInfo,
        format::{ClearColorValue, Format},
        image::{
            Image, ImageCreateFlags, ImageCreateInfo, ImageType, ImageUsage,
            view::{ImageViewCreateInfo, ImageViewType},
        },
    };
    let image = Image::new(
        device.memory_allocator(),
        ImageCreateInfo {
            flags: ImageCreateFlags::CUBE_COMPATIBLE,
            image_type: ImageType::Dim2d,
            format: Format::R8G8B8A8_UNORM,
            extent: [1, 1, 1],
            array_layers: 6,
            usage: ImageUsage::SAMPLED | ImageUsage::TRANSFER_DST,
            ..Default::default()
        },
        AllocationCreateInfo::default(),
    )
    .map_err(RenderError::vulkan("allocate the env probe placeholder"))?;
    crate::submit::run_now(
        device,
        crate::submit::contexts!("the env probe placeholder clear"),
        |builder| {
            builder
                .clear_color_image(ClearColorImageInfo {
                    clear_value: ClearColorValue::Float([0.0; 4]),
                    ..ClearColorImageInfo::image(Arc::clone(&image))
                })
                .map_err(RenderError::vulkan("clear the env probe placeholder"))?;
            Ok(())
        },
    )?;
    ImageView::new(
        Arc::clone(&image),
        ImageViewCreateInfo {
            view_type: ImageViewType::Cube,
            ..ImageViewCreateInfo::from_image(&image)
        },
    )
    .map_err(RenderError::vulkan("create the env probe placeholder view"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The props take none of the levels while their parts
    /// move onto the surface twins, then all of them
    /// [`PROP_FADE_SECONDS`] of the weather's clock later, through a middle;
    /// a scene with nothing to move never dips.
    #[test]
    #[allow(clippy::float_cmp, reason = "exact ends")]
    fn the_props_levels_rise_from_none_once_the_last_twin_lands() {
        let mut fade = PropFade::default();
        assert_eq!(fade.step(false, 10.0), 1.0, "nothing moved");
        assert_eq!(fade.step(true, 11.0), 0.0, "moving");
        assert_eq!(fade.step(true, 12.0), 0.0, "still moving");
        assert_eq!(fade.step(false, 13.0), 0.0, "the move ended: from none");
        let mid = fade.step(false, 13.0 + 0.5 * PROP_FADE_SECONDS);
        assert!((mid - 0.5).abs() < 1.0e-4, "{mid}");
        assert_eq!(fade.step(false, 13.0 + PROP_FADE_SECONDS), 1.0);
        assert_eq!(fade, PropFade::Full);
        let block = SurfaceUniform {
            terms: [0.8, 0.4, 0.0, 1.0],
            ..SurfaceUniform::OFF
        };
        assert_eq!(block.for_props(0.5).terms, [0.4, 0.2, 0.0, 0.5]);
        assert_eq!(block.for_props(1.0), block);
    }

    /// The block is the shader's 144 bytes, and a frame with no map leaves
    /// `occl_origin.w` 0 (the shader's "everything is open").
    ///
    /// Fails when `occl_origin.w` is 1 without a map.
    #[test]
    #[allow(clippy::float_cmp, reason = "exact values")]
    fn the_block_matches_the_shader_and_marks_its_map() {
        assert_eq!(std::mem::size_of::<SurfaceUniform>(), 288);
        let terms = SurfaceTerms {
            wet: 2.0,
            rain: 1.0,
            time: 3.0,
            ..SurfaceTerms::default()
        };
        assert!(terms.live() && !SurfaceTerms::default().live());
        let off = SurfaceUniform::new(&terms, [1.0, 2.0, 3.0], [None, None]);
        assert_eq!(off.terms, [1.0, 0.0, 0.0, 0.0], "clamped");
        assert_eq!(off.occl_origin[3], 0.0);
        assert_eq!(
            off.rain[2], CUTOUT_SHELTER,
            "the canopy's shelter rides rain.z"
        );
        let frame =
            super::super::occlusion::fit_top_down([0.0; 3], (2560.0, 1024, 320.0), 6000.0, true)
                .expect("a box");
        let on = SurfaceUniform::new(&terms, [1.0, 2.0, 3.0], [Some((frame, 1024)), None]);
        assert_eq!(on.coarse_origin[3], 0.0, "no coarse map drawn");
        assert_eq!(on.occl_origin[3], 1.0);
        assert!((on.occl_params[1] * (2560.0 * 2.0 + 6000.0) - EXPOSURE_BIAS).abs() < 1e-3);
    }

    /// So the wet specular is not noise only:
    /// **a wet surface is glossy first**. At the noise's mean a
    /// mid-wet film's sheen is the base level (`0.5 × 0.8`, not 0), it rises
    /// with the wetness, and the noise's whole range swings it by at most
    /// ±25 %. The micro bump fades as the film fills it. `surface.glsl`
    /// carries the same constants and formula.
    ///
    /// Fails on the former film (`0.35 + 0.65 × noise`: 0.35 at noise 0, 1.0 at
    /// 1, a ±48 % swing) or the noise in the lobe's exponent.
    #[test]
    #[allow(clippy::float_cmp, reason = "exact binary fractions")]
    fn a_wet_film_is_a_base_gloss_the_noise_only_swings() {
        assert_eq!(wet_film(0.5), WET_FILM_BASE);
        assert!((wet_sheen(0.5, 0.5) - 0.4).abs() < 1e-6);
        let mut last = 0.0;
        for w in [0.25, 0.5, 0.75, 1.0] {
            let s = wet_sheen(w, 0.5);
            assert!(s > last, "rises with the wetness: {s} after {last}");
            last = s;
        }
        let (lo, hi) = (wet_film(0.0), wet_film(1.0));
        assert!(
            lo >= 0.75 * WET_FILM_BASE && hi <= 1.25 * WET_FILM_BASE,
            "{lo} .. {hi}"
        );
        assert_eq!(wet_bump_keep(0.0), 1.0);
        assert_eq!(wet_bump_keep(1.0), 0.25);
        let glsl = include_str!("../../shaders/surface.glsl");
        for line in [
            "const float WET_FILM_BASE = 0.8;",
            "const float WET_FILM_SWING = 0.4;",
            "const float WET_BUMP_FILL = 0.75;",
            "clamp(WET_FILM_BASE + WET_FILM_SWING * (film_noise - 0.5), 0.0, 1.0)",
            "(1.0 - WET_BUMP_FILL * w)",
            "float film_exponent = 16.0 * (1.0 + 3.0 * w * cap);",
            "mix(film_exponent, 400.0, pool)",
        ] {
            assert!(glsl.contains(line), "surface.glsl: {line}");
        }
    }

    /// So light rain does not ripple every puddle: **the rings a puddle shows per
    /// area per second follow the rain's rate**. Over 48x48 cells and 40 cycles, the share of cells
    /// ringing is 0 at rate 0, grows with the rate (strictly, from 0.1 up),
    /// and stays near the rate (within 0.05). Both shaders take the
    /// gate from `rain_rings.glsl`.
    ///
    /// Fails on the former rings, where every cell rings each cycle at any
    /// rain: a share of 1 at rate 0.05.
    #[test]
    fn ripples_per_second_follow_the_rain_rate() {
        let share = |rate: f32| {
            let mut sum = 0.0_f32;
            let mut n = 0.0_f32;
            for k in 0..40_u16 {
                let t = (f32::from(k) + 0.25) / RIPPLE_HZ;
                for y in -24..24_i16 {
                    for x in -24..24_i16 {
                        sum += ripple_on([f32::from(x), f32::from(y)], t, rate);
                        n += 1.0;
                    }
                }
            }
            sum / n
        };
        assert_eq!(share(0.0), 0.0, "no rain, no ring");
        let mut last = 0.0;
        for rate in [0.1, 0.25, 0.5, 0.75, 1.0] {
            let s = share(rate);
            assert!(s > last, "grows: {s} at {rate} after {last}");
            assert!((s - rate).abs() < 0.05, "near the rate: {s} at {rate}");
            last = s;
        }
        for (name, glsl) in [
            ("surface.glsl", include_str!("../../shaders/surface.glsl")),
            ("water.frag", include_str!("../../shaders/water.frag")),
        ] {
            for line in [
                "#include \"rain_rings.glsl\"",
                "mix(RIPPLE_STRENGTH_MIN, 1.0, rate)",
            ] {
                assert!(glsl.contains(line), "{name}: {line}");
            }
        }
        let rings = include_str!("../../shaders/rain_rings.glsl");
        for line in [
            "const float RIPPLE_HZ = 1.3;",
            "const float RIPPLE_GATE = 0.05;",
            "const float RIPPLE_STRENGTH_MIN = 0.5;",
            "floor(cycle) * vec2(0.618, 1.414))",
            "float on = clamp((rate - draw) / RIPPLE_GATE, 0.0, 1.0);",
        ] {
            assert!(rings.contains(line), "rain_rings.glsl: {line}");
        }
    }

    /// The env probe's in-face hazard rule: the probe's own faces
    /// never bind the probe's cube (they render into it) and draw no surface
    /// terms. Fixture: a binding holding a probe view with the surfaces on, as
    /// the main view's receivers hold it while it rains; its faces' binding
    /// carries neither, so `writes` puts the placeholder at `binding + 5`.
    #[test]
    fn the_probes_faces_never_bind_the_probe_or_the_surfaces() {
        let Some(device) = crate::gpu_tests::device_or_skip("the probe faces' surface binding")
        else {
            return;
        };
        let mut main = crate::shadow::receiver::ShadowReceiver::placeholder(&device)
            .expect("a placeholder receiver");
        main.surface.probe = Some(placeholder_cube(&device).expect("a cube view"));
        main.surface.on = true;
        assert!(
            main.binds_probe() && main.surfaces_on(),
            "the main view samples it"
        );

        let faces = main.for_faces();
        assert!(
            !faces.binds_probe(),
            "a face binds the placeholder, never the probe"
        );
        assert!(!faces.surfaces_on(), "a face draws no surface terms");
        assert!(
            std::sync::Arc::ptr_eq(
                &faces.surface.placeholder_cube,
                &main.surface.placeholder_cube
            ),
            "the faces' slot holds the receiver's own placeholder"
        );
    }
}
