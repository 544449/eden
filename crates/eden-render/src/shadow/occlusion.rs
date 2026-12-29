//! **What the sky can reach**. A top-down orthographic depth map of the terrain
//! and the props around the eye, rendered like one shadow cascade whose sun
//! points straight down, by the sun shadow's own caster code and pipelines
//! (`super::store`: the same family, so nothing new is built).
//!
//! - **The box** ([`fit_top_down`]): [`OCCLUSION_RADIUS`] around the eye,
//!   [`OCCLUSION_SIZE`]² texels, its centre snapped to [`OCCLUSION_SNAP`]
//!   (a whole number of texels, so a still surface keeps its texel). The
//!   depth runs from the near plane far above the eye (clamped there on a
//!   device with depth clamp, as the sun's pancake) to [`OCCLUSION_RADIUS`]
//!   below it. Cleared to 1.0: no occluder.
//! - **When it is drawn** ([`Cadence`]): the geometry is static, so only when
//!   the snapped centre moves, and every [`OCCLUSION_REFRESH_FRAMES`] frames
//!   (props stream in after the terrain). Never on a frame between.
//! - **What casts**: the terrain and every rigid caster the sun's rules keep;
//!   **not the posed parts** (characters): a character does not keep the
//!   ground dry. With `CUTOUT_SHELTER`, the **canopy** --
//!   the alpha-tested casters and the blended ones (the list: tree
//!   crowns' leaf cards), less the generated foliage -- is drawn into each
//!   level's second map (`Level`'s `canopy`), not the first, so it shelters
//!   only partly (`surface.glsl`) and the precipitation falls through it
//!   (drips).
//! - **Its two readers**: the receivers' "exposed" term (`surface.glsl`)
//!   and the precipitation's ground on the CPU through a readback
//!   ([`OcclusionHeights::height_at`]).
//!
//! **Off is free**: no map exists until [`super::ShadowMap::set_occlusion`]
//! asks for one, and nothing is recorded or allocated while there is none.
//!
//! It reuses `super`'s caster pass.

use std::sync::Arc;

use vulkano::{
    buffer::Subbuffer,
    command_buffer::{AutoCommandBufferBuilder, CopyImageToBufferInfo, PrimaryAutoCommandBuffer},
    format::Format,
};

use super::{
    Cascade, ShadowMap, caster::ShadowCaster, settings::ShadowMode, settings::ShadowSettings,
    uniform::ShadowFrame,
};
use crate::{device::RenderDevice, error::RenderError, terrain::pass::TerrainScene};

/// Half the box's side, world units: wider than the precipitation's 2500-unit
/// bubble (GWToolbox `spread_radius`).
pub const OCCLUSION_RADIUS: f32 = 2560.0;
/// Texels per side: 5 world units a texel at [`OCCLUSION_RADIUS`].
pub const OCCLUSION_SIZE: u32 = 1024;
/// The step the box's centre moves in, world units: 64 texels.
pub const OCCLUSION_SNAP: f32 = 320.0;
/// The map is drawn again after this many frames even when the box did not
/// move (props stream in after the terrain).
pub const OCCLUSION_REFRESH_FRAMES: u32 = 120;
/// How far above the eye the box's near plane lies, world units; with depth
/// clamp anything higher lands on it.
pub const OCCLUSION_PULL: f32 = 6000.0;
/// The top-down box around `eye`: `radius` half side, `size` texels, the
/// centre snapped to `snap` (a whole number of texels). Up is `−Z`, so the
/// "sun" travels along `+Z`: light `x` is world `x`, light `y` world `y`,
/// depth 0 at `pull` above the snapped centre and 1 at `radius` below it.
/// `None` for a non-finite eye or a degenerate size.
#[must_use]
pub fn fit_top_down(
    eye: [f32; 3],
    (radius, size, snap): (f32, u32, f32),
    pull: f32,
    pancake: bool,
) -> Option<ShadowFrame> {
    if !(eye.iter().all(|v| v.is_finite()) && radius > 0.0 && size > 0 && snap > 0.0) {
        return None;
    }
    let r = f64::from(radius);
    let texel = 2.0 * r / f64::from(size);
    let step = (f64::from(snap) / texel).round().max(1.0) * texel;
    let snapped = eye.map(|v| (f64::from(v) / step).round() * step);
    let zn = -r - f64::from(pull).max(0.0);
    let zf = r;
    let depth = zf - zn;
    // Column-major: x / r, y / r, (z - zn) / depth.
    let view_proj = [
        [narrow(1.0 / r), 0.0, 0.0, 0.0],
        [0.0, narrow(1.0 / r), 0.0, 0.0],
        [0.0, 0.0, narrow(1.0 / depth), 0.0],
        [0.0, 0.0, narrow(-zn / depth), 1.0],
    ];
    Some(ShadowFrame {
        view_proj,
        origin: snapped.map(narrow),
        radius,
        texel_world: narrow(texel),
        axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        depth: [narrow(zn), narrow(zf)],
        pancake,
        seen: None,
    })
}

#[allow(
    clippy::cast_possible_truncation,
    reason = "world-sized values, well inside f32"
)]
const fn narrow(v: f64) -> f32 {
    v as f32
}

/// When the map is drawn: on a new box, and every
/// [`OCCLUSION_REFRESH_FRAMES`] frames.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Cadence {
    /// The box last drawn (its snapped origin).
    last: Option<[f32; 3]>,
    /// Frames since it was drawn.
    since: u32,
}

impl Cadence {
    /// Whether the frame whose box sits at `origin` draws the map; counts the
    /// frame. A draw resets the count.
    pub fn due(&mut self, origin: [f32; 3]) -> bool {
        self.since = self.since.saturating_add(1);
        let due = self.last != Some(origin) || self.since >= OCCLUSION_REFRESH_FRAMES;
        if due {
            self.last = Some(origin);
            self.since = 0;
        }
        due
    }
}

/// The map on the CPU, read back from the GPU after a draw: the highest
/// surface the sky reaches at each texel (world `z`, up is `−Z`, so the
/// least), or none. It keeps the depths as the GPU wrote them; a texel becomes
/// a height when it is asked for, since few of its millions ever are.
#[derive(Debug, Clone, PartialEq)]
pub struct OcclusionHeights {
    /// The box's snapped centre, world.
    origin: [f32; 3],
    /// Half the side, world units.
    radius: f32,
    /// Texels per side.
    size: u32,
    /// World `z` at depth 0, and what depth 1 adds to it.
    slab: [f64; 2],
    /// Row-major, row 0 at `y = origin.y − radius` (light clip `y = −1`), in
    /// the host's byte order.
    depths: Vec<u8>,
    /// Bytes per texel: 4, `D32_SFLOAT`; 2, `D16_UNORM`.
    stride: usize,
}

impl OcclusionHeights {
    /// The heights of `frame`'s box from its `size`² depths, as
    /// [`Self::from_texels`]. `None` when the count is not `size²`.
    #[must_use]
    #[expect(
        clippy::disallowed_methods,
        reason = "as a device readback, in the host's byte order"
    )]
    pub fn from_depths(frame: &ShadowFrame, size: u32, depths: &[f32]) -> Option<Self> {
        let texels = depths.iter().flat_map(|d| d.to_ne_bytes()).collect();
        Self::from_texels(frame, size, Format::D32_SFLOAT, texels)
    }

    /// The heights of `frame`'s box from its `size`² texels as the image
    /// stores them; a depth of 1 (the clear) or a non-finite one is no
    /// surface. `None` for another format or count.
    fn from_texels(
        frame: &ShadowFrame,
        size: u32,
        format: Format,
        depths: Vec<u8>,
    ) -> Option<Self> {
        let stride = match format {
            Format::D32_SFLOAT => 4,
            Format::D16_UNORM => 2,
            _ => return None,
        };
        let across = usize::try_from(size).ok()?;
        if across.checked_mul(across)?.checked_mul(stride)? != depths.len() {
            return None;
        }
        let [near, far] = frame.depth.map(f64::from);
        Some(Self {
            origin: frame.origin,
            radius: frame.radius,
            size,
            slab: [f64::from(frame.origin[2]) + near, far - near],
            depths,
            stride,
        })
    }

    /// The surface in the texel `at`, world `z`; `None` where nothing was
    /// drawn.
    #[expect(
        clippy::disallowed_methods,
        reason = "a device readback is in the host's byte order"
    )]
    fn surface(&self, at: usize) -> Option<f32> {
        let start = at.checked_mul(self.stride)?;
        let texel = self.depths.get(start..start.checked_add(self.stride)?)?;
        let depth = match *texel {
            [a, b, c, d] => f32::from_ne_bytes([a, b, c, d]),
            [a, b] => f32::from(u16::from_ne_bytes([a, b])) / f32::from(u16::MAX),
            _ => return None,
        };
        let [top, range] = self.slab;
        (depth.is_finite() && depth < 1.0).then(|| narrow(top + f64::from(depth.max(0.0)) * range))
    }

    /// The texel straight above or below world `point`, `None` outside the
    /// box. The box looks straight down, whatever the
    /// wind (no lean along the fall).
    fn texel(&self, point: [f32; 2]) -> Option<usize> {
        let texels = f64::from(self.size);
        let half = f64::from(self.radius);
        let across = |at: usize| {
            let world = f64::from(*point.get(at)?);
            let origin = f64::from(*self.origin.get(at)?);
            let t = (world - origin + half) / (2.0 * half);
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "t in [0, 1): the product is in [0, size)"
            )]
            (0.0..1.0).contains(&t).then_some((t * texels) as usize)
        };
        let (col, row) = (across(0)?, across(1)?);
        row.checked_mul(usize::try_from(self.size).ok()?)?
            .checked_add(col)
    }

    /// The highest surface the sky reaches at world `(x, y)`: world `z`;
    /// `None` outside the box or where nothing was drawn.
    #[must_use]
    pub fn height_at(&self, point: [f32; 2]) -> Option<f32> {
        self.surface(self.texel(point)?)
    }

    /// The box's snapped centre.
    #[must_use]
    pub const fn origin(&self) -> [f32; 3] {
        self.origin
    }
}

/// A depth readback recorded with a draw, read once the frame is done.
#[derive(Debug)]
struct Pending {
    buffer: Subbuffer<[u8]>,
    frame: ShadowFrame,
    format: Format,
}

/// Which of the two maps a [`Level`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Reach {
    /// Around the eye, biased forward along the view: fine texels.
    Fine,
    /// The whole map, drawn once its casters are in (without it, beyond the
    /// fine footprint everything read as open sky, so the ground under far
    /// tents was wet until the camera came near).
    Coarse,
}

/// The coarse map's side, texels: ~30 world units a texel on a 60,000-unit
/// map.
pub const COARSE_SIZE: u32 = 2048;
/// The coarse map is drawn again at most this often, frames, and only when
/// the scene's casters changed (props stream in after the terrain).
pub const COARSE_REFRESH_FRAMES: u32 = 300;
/// The least height, world units, of a generated-foliage placement
/// that shelters as a canopy: a tree, not a grass tuft or a shrub (those would
/// keep the ground under them dry).
pub const CANOPY_FOLIAGE_HEIGHT: f32 = 200.0;
/// How far ahead of the eye the fine map's centre sits, as a fraction of its
/// side (its texels in front of the eye, where the view is).
pub const FORWARD_BIAS: f32 = 0.35;

/// One map: its own one-cascade [`ShadowMap`], when it is drawn, and the
/// heights last read back; its canopy twin over the same box.
pub(crate) struct Level {
    map: ShadowMap,
    /// The canopy's depth over the same box, drawn with
    /// `map`; never read back.
    canopy: ShadowMap,
    reach: Reach,
    cadence: Cadence,
    /// The coarse map: the scene's placement serial it was drawn at.
    drawn_serial: Option<u64>,
    pending: Option<Pending>,
    /// The last readback's buffer once read, for the next draw's copy: a
    /// 4-16 MiB host buffer is not allocated again per draw.
    spare: Option<Subbuffer<[u8]>>,
    heights: Option<Arc<OcclusionHeights>>,
    /// Draws so far.
    draws: u32,
}

impl std::fmt::Debug for Level {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Level")
            .field("reach", &self.reach)
            .field("cadence", &self.cadence)
            .field("draws", &self.draws)
            .finish_non_exhaustive()
    }
}

impl Level {
    /// A map sharing `settings`' caster family (biases, depth clamp), so its
    /// pipelines are the sun's.
    ///
    /// # Errors
    ///
    /// As [`ShadowMap::new`].
    pub(crate) fn new(
        device: &RenderDevice,
        settings: &ShadowSettings,
        background: Option<bool>,
        reach: Reach,
    ) -> Result<Self, RenderError> {
        let settings = ShadowSettings {
            size: match reach {
                Reach::Fine => OCCLUSION_SIZE,
                Reach::Coarse => COARSE_SIZE,
            },
            cascades: 1,
            pull: OCCLUSION_PULL,
            ..*settings
        };
        let mut map =
            ShadowMap::new_inner(device, ShadowMode::Dynamic, settings, false, false, true)?;
        let mut canopy =
            ShadowMap::new_inner(device, ShadowMode::Dynamic, settings, false, false, false)?;
        if let Some(on) = background {
            map.set_async_pipelines(on);
            canopy.set_async_pipelines(on);
        }
        Ok(Self {
            map,
            canopy,
            reach,
            cadence: Cadence::default(),
            drawn_serial: None,
            pending: None,
            spare: None,
            heights: None,
            draws: 0,
        })
    }

    /// The depth view the receivers sample (one 2D layer).
    pub(crate) fn view(&self) -> Arc<vulkano::image::view::ImageView> {
        Arc::clone(&self.map.receiver.contact.0)
    }

    /// The canopy's depth view, as [`Level::view`].
    pub(crate) fn canopy_view(&self) -> Arc<vulkano::image::view::ImageView> {
        Arc::clone(&self.canopy.receiver.contact.0)
    }

    /// The box the map was last drawn for (`None` before its first draw).
    pub(crate) const fn frame(&self) -> Option<ShadowFrame> {
        self.map.frame
    }

    /// Its side, texels.
    pub(crate) const fn size(&self) -> u32 {
        self.map.settings.size
    }

    /// The heights last read back.
    pub(crate) fn heights(&self) -> Option<Arc<OcclusionHeights>> {
        self.heights.clone()
    }

    /// One frame from `eye` looking along `forward`: takes a finished
    /// readback, then, when due, draws `terrain` and `scene`'s occluders
    /// ([`crate::Scene::occlusion_casters`]) into the map and records the
    /// readback. Returns whether it drew.
    ///
    /// # Errors
    ///
    /// As [`ShadowMap::record`]; a readback buffer that cannot be allocated.
    pub(crate) fn record(
        &mut self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        (eye, forward): ([f32; 3], [f32; 3]),
        terrain: Option<&TerrainScene>,
        scene: Option<&crate::scene::Scene>,
    ) -> Result<bool, RenderError> {
        self.take_readback();
        let frame = match self.reach {
            Reach::Fine => self.due(fine_centre(eye, forward)),
            Reach::Coarse => {
                let serial = scene.map_or(0, crate::scene::Scene::placement_serial);
                self.coarse_due(terrain, serial)
            }
        };
        let Some(frame) = frame else {
            return Ok(false);
        };
        // The cut-out casters shelter as the canopy, not as roofs.
        let casters: Vec<ShadowCaster<'_>> = scene
            .map_or_else(Vec::new, |scene| scene.occlusion_casters(&frame))
            .into_iter()
            .filter(|caster| caster.cutout.is_none())
            .collect();
        let canopy = scene.map_or_else(Vec::new, |scene| {
            scene.canopy_casters(&frame, CANOPY_FOLIAGE_HEIGHT)
        });
        self.draw(builder, &frame, terrain, (&casters, &canopy))?;
        Ok(true)
    }

    /// The fine box around `centre` when this frame draws it
    /// ([`Cadence::due`]).
    fn due(&mut self, centre: [f32; 3]) -> Option<ShadowFrame> {
        let frame = fit_top_down(
            centre,
            (OCCLUSION_RADIUS, OCCLUSION_SIZE, OCCLUSION_SNAP),
            OCCLUSION_PULL,
            self.map.settings.pancake,
        )?;
        self.cadence.due(frame.origin).then_some(frame)
    }

    /// The coarse box over `terrain`'s patches: on the first frame with a
    /// terrain, and again when the casters changed (`serial`), at most every
    /// [`COARSE_REFRESH_FRAMES`].
    fn coarse_due(&mut self, terrain: Option<&TerrainScene>, serial: u64) -> Option<ShadowFrame> {
        let terrain = terrain?;
        let mut lo = [f32::INFINITY; 3];
        let mut hi = [f32::NEG_INFINITY; 3];
        for (_, _, _, (min, max)) in terrain.caster_patches() {
            for k in 0..3 {
                if let (Some(l), Some(h), Some(a), Some(b)) =
                    (lo.get_mut(k), hi.get_mut(k), min.get(k), max.get(k))
                {
                    *l = l.min(*a);
                    *h = h.max(*b);
                }
            }
        }
        let frame = fit_map(lo, hi, self.map.settings.pancake)?;
        self.cadence.since = self.cadence.since.saturating_add(1);
        let changed = self.drawn_serial != Some(serial);
        let due =
            self.drawn_serial.is_none() || (changed && self.cadence.since >= COARSE_REFRESH_FRAMES);
        if !due {
            return None;
        }
        self.drawn_serial = Some(serial);
        self.cadence.since = 0;
        Some(frame)
    }

    /// The finished readback's heights, kept; a readback still running is
    /// left for a later frame (vulkano refuses the read while the copy may
    /// still run).
    fn take_readback(&mut self) {
        let Some(pending) = &self.pending else {
            return;
        };
        let Ok(texels) = pending.buffer.read() else {
            return;
        };
        // Into the last heights' memory, unless a reader still holds them:
        // fresh pages cost more than the copy.
        let mut depths = self
            .heights
            .take()
            .and_then(Arc::into_inner)
            .map_or_else(Vec::new, |last| last.depths);
        depths.clear();
        depths.extend_from_slice(&texels);
        drop(texels);
        let size = self.map.settings.size;
        self.heights = OcclusionHeights::from_texels(&pending.frame, size, pending.format, depths)
            .map(Arc::new);
        // Read, so the GPU is done with it: the next draw copies into it.
        self.spare = self.pending.take().map(|pending| pending.buffer);
    }

    /// The commands of the last [`Level::record`] never ran: the map holds
    /// no known box and the readback's buffer was never written, so the next
    /// frame draws both again. The heights last read back stay.
    fn frame_lost(&mut self) {
        self.map.frame = None;
        self.canopy.frame = None;
        self.cadence = Cadence::default();
        self.drawn_serial = None;
        self.pending = None;
    }

    /// Draws `terrain` and `casters` into the map for `frame`'s box, and the
    /// readback after; `canopy` into the canopy's map over the same box.
    fn draw(
        &mut self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        frame: &ShadowFrame,
        terrain: Option<&TerrainScene>,
        (casters, canopy): (&[ShadowCaster<'_>], &[ShadowCaster<'_>]),
    ) -> Result<(), RenderError> {
        for map in [&mut self.map, &mut self.canopy] {
            map.frame = Some(*frame);
            map.cascades = vec![Cascade {
                frame: *frame,
                far: f32::MAX,
                band: f32::MAX,
                bias_scale: 1.0,
            }];
        }
        self.map.record(builder, terrain, casters)?;
        self.canopy.record(builder, None, canopy)?;
        self.pending = Some(self.readback(builder, frame)?);
        self.draws = self.draws.saturating_add(1);
        Ok(())
    }

    /// Copies the map's depth into a host buffer: the last one read back
    /// when its size still fits, else a new one.
    fn readback(
        &mut self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        frame: &ShadowFrame,
    ) -> Result<Pending, RenderError> {
        let image = Arc::clone(self.map.receiver.contact.0.image());
        let format = image.format();
        let texel = u64::from(if format == Format::D16_UNORM {
            2_u32
        } else {
            4
        });
        let side = u64::from(self.size());
        let len = side.saturating_mul(side).saturating_mul(texel);
        let buffer = match self.spare.take() {
            Some(spare) if spare.len() == len => spare,
            _ => crate::host_buffer::read_back::<u8>(
                self.map.device.memory_allocator(),
                len,
                "allocate the occlusion readback",
            )?,
        };
        builder
            .copy_image_to_buffer(CopyImageToBufferInfo::image_buffer(image, buffer.clone()))
            .map_err(RenderError::vulkan("record the occlusion readback"))?;
        Ok(Pending {
            buffer,
            frame: *frame,
            format,
        })
    }
}

/// The fine map's centre: `FORWARD_BIAS` of its side ahead of `eye` along
/// the view's horizontal direction (the eye itself when it looks straight
/// down).
#[must_use]
pub fn fine_centre(eye: [f32; 3], forward: [f32; 3]) -> [f32; 3] {
    let [fx, fy, _] = forward;
    let len = fx.hypot(fy);
    if !(len > 1e-3 && len.is_finite()) {
        return eye;
    }
    let ahead = FORWARD_BIAS * 2.0 * OCCLUSION_RADIUS / len;
    [eye[0] + fx * ahead, eye[1] + fy * ahead, eye[2]]
}

/// The coarse box over a map's `lo..hi`: square, a little past its widest
/// half-extent, snapped to one texel.
#[must_use]
pub fn fit_map(lo: [f32; 3], hi: [f32; 3], pancake: bool) -> Option<ShadowFrame> {
    if !(lo.iter().chain(&hi).all(|v| v.is_finite()) && lo[0] < hi[0] && lo[1] < hi[1]) {
        return None;
    }
    let centre = [
        f32::midpoint(lo[0], hi[0]),
        f32::midpoint(lo[1], hi[1]),
        f32::midpoint(lo[2], hi[2]),
    ];
    let radius = 0.5 * (hi[0] - lo[0]).max(hi[1] - lo[1]) * 1.02 + 64.0;
    #[allow(clippy::cast_precision_loss, reason = "a texture side")]
    let texel = 2.0 * radius / COARSE_SIZE as f32;
    fit_top_down(
        centre,
        (radius, COARSE_SIZE, texel),
        OCCLUSION_PULL,
        pancake,
    )
}

/// The two maps the weather keeps: the fine one about the eye and the
/// coarse one over the whole map.
#[derive(Debug)]
pub(crate) struct Occlusion {
    pub(crate) fine: Level,
    pub(crate) coarse: Level,
}

impl Occlusion {
    /// Both maps.
    ///
    /// # Errors
    ///
    /// As [`Level::new`].
    pub(crate) fn new(
        device: &RenderDevice,
        settings: &ShadowSettings,
        background: Option<bool>,
    ) -> Result<Self, RenderError> {
        Ok(Self {
            fine: Level::new(device, settings, background, Reach::Fine)?,
            coarse: Level::new(device, settings, background, Reach::Coarse)?,
        })
    }

    /// One frame of both ([`Level::record`]).
    ///
    /// # Errors
    ///
    /// As [`Level::record`] (the weather shelter is
    /// vertical): both look straight down, whatever the wind and
    /// the fall's tilt.
    pub(crate) fn record(
        &mut self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        view: ([f32; 3], [f32; 3]),
        terrain: Option<&TerrainScene>,
        scene: Option<&crate::scene::Scene>,
    ) -> Result<(), RenderError> {
        self.coarse.record(builder, view, terrain, scene)?;
        self.fine.record(builder, view, terrain, scene)?;
        Ok(())
    }

    /// The recorded frame was not submitted ([`Level::frame_lost`]).
    pub(crate) fn frame_lost(&mut self) {
        self.fine.frame_lost();
        self.coarse.frame_lost();
    }

    /// The heights last read back, the fine map's first.
    pub(crate) fn heights(&self) -> Vec<Arc<OcclusionHeights>> {
        [self.fine.heights(), self.coarse.heights()]
            .into_iter()
            .flatten()
            .collect()
    }
}

/// The first of `maps` (the fine before the coarse) holding a surface at
/// world `(x, y)`.
#[must_use]
pub fn height_at_any(maps: &[Arc<OcclusionHeights>], point: [f32; 2]) -> Option<f32> {
    maps.iter().find_map(|map| map.height_at(point))
}

#[cfg(test)]
mod tests;
