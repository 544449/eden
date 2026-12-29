//! A model's particle clouds on an agent: the geometry's cloud build
//! into one `eden_particles::Cloud` per cloud
//! per instance, stepped on the instance's emitter clock
//! (the model's emitter animate, the 5 ms gate) with each emitter on
//! its skeleton action point (the model's action points),
//! and written out as sprites the way
//! the client's quad and triangle output
//! write vertices.
//!
//! The ramps are the client's uniform tables: the scale ramp
//! and the colour ramp resample the
//! authored keys at `floor(max life * 60) + 1` points (at most 256), and a
//! particle reads entry `min(round(age * (n - 1) / max life), n - 1)` (halves
//! away from zero) for its colour and its size alike. Its size is the row
//! length of its space times that entry, or the base size with no size ramp.
//! A flip-book frame rounds the same way.
//!
//! The enables are the model's emitter animate's: a
//! cloud a visibility track hid (kind 2) emits from none of its emitters, else
//! an emitter emits while its action point is shown (kind 3), both written by
//! the track show / hide on the instance's sequence time.
//!
//! A composite's clouds (the model's geometry set → the geometry combine)
//! do not keep their file's
//! action point index: the combine appends one action point per part-file
//! emitter to the combined skeleton (owner transform = emitter `+0x00`,
//! local position = `+0x04..+0x10`) and the combine's cloud create
//! rewrites the emitter's `+0x10` to it
//! ([`ModelCloud::bind_own_points`]).
//!
//! Each emitter is framed where the client draws it: the
//! action points' restore/invert pair around
//! the emitter transform relative to a world slot, drawn under the
//! cloud's own slot ([`CloudSlots`], `AgentModel::cloud_frames_at`; a
//! composite keeps the point's world frame). The particles live in that
//! slot's space and move with it, or stay in world space when no bone
//! writes the slot ([`CloudFrames`]).
//!
//! Under a material with flag `0x2000` both writers halve each sprite's colour
//! ([`Sprite::halved`], [`CloudLook::halves_colour`]; applied where the map's
//! mod2x latch is known). Assumed: the cloud constructor's colour ramp is one
//! opaque white entry.
//!
//! Malformed clouds are refused whole, with a `warn!`: the client's
//! load-time checks (adding an emitter: a positive period, particle mass `> 0`;
//! creating a cloud: lifetime `min > 0`; building a model: cloud `scale >= 0`;
//! every `Range2f` `max >= min`, the file's pair being `{min, max}`; a linked
//! colour ramp of zero keys) are fatal there, and such data would hang or
//! poison the step here. Deviations: the client's `period <= 0`, lifetime `min
//! <= 0` and `max < min` let NaN through, so these predicates are written to
//! fail on NaN; a non-finite lifetime (either float) is refused too (the client
//! lets NaN and +inf pass); and an emitter whose `lifetime.max / period` passes
//! `MAX_PARTICLES_PER_LIFETIME` is refused (an Eden cap: the client has none).
//! A flipbook's cells are computed on read, not baked, so a file-controlled
//! `count` allocates nothing.

use std::collections::BTreeSet;

use eden_assets::animation::cloud_scale::CloudScaleAnim;
use eden_assets::animation::color_anim::ColorAnim;
use eden_assets::animation::vis::{VisLatch, VisObjectKind, VisObjectLists, VisTracks};
use eden_assets::particles::{
    CloudRecord, EmitterShape as FileShape, ObstacleKind as FileObstacle, ParticleClouds,
    Range2f as FileRange,
};
use tracing::warn;

use eden_particles::clock::{TICK_SECONDS, seconds_to_ticks};
use eden_particles::{
    Cloud, CloudParams, Emitter, EmitterParams, EmitterShape, EmitterTransform, EmitterVertices,
    ModelClock, MsvcRand, NoEmitterVertices, Obstacle, ObstacleKind, Range2f,
};

use crate::map_content::geometry::PartDrawState;
use crate::part_stages::MaterialStages;

/// Cloud creation flags bit 0: four vertices and six indices per particle.
pub const CLOUD_QUAD_GEOMETRY: u32 = 0x1;
/// Bit 1: ground-parallel sprites, rotated by the particle's index.
pub const CLOUD_GROUND_SPRITES: u32 = 0x2;
/// Material record `+0x04` bit 0: the material links a colour ramp
/// (the cloud build).
const MATERIAL_COLOUR_RAMP: u32 = 0x1;
/// Ramp samples per second of the longest life (the colour ramp).
pub(super) const RAMP_RATE: f32 = 60.0;
/// The most ramp entries.
const RAMP_MAX: usize = 256;
/// The constructor's colour (assumed): opaque white, RGBA.
pub(super) const WHITE: [u8; 4] = [255; 4];
/// Eden's cap on an emitter's `lifetime.max / period`, its live particles
/// per lifetime: **an Eden bound, not the client's** (which requires only
/// `period > 0`). A positive period too small to move the step's accumulator
/// (`0.1 - 1e-10 == 0.1` in f32) spawned without end, one particle per turn.
/// The retail maximum is 10000, 10 s over 1 ms; rounded up to a power of two
/// (16384), times 4.
const MAX_PARTICLES_PER_LIFETIME: f32 = 65_536.0;
/// The sprite rotation table's steps (`rand & 0xF`).
const ROTATIONS: u32 = 16;
/// A quad's texcoords without a flipbook: `(0,0) (1,0) (1,1) (0,1)`.
const QUAD_UVS: [[f32; 2]; 4] = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];

/// One model file's particle table and, per cloud, its material's draw.
#[derive(Debug, Clone)]
pub struct CloudSource {
    /// The authored table.
    pub table: ParticleClouds,
    /// Per cloud, in table order.
    pub looks: Vec<CloudLook>,
    /// The file's visibility-track object lists.
    pub vis: VisObjectLists,
}

/// A cloud's material: its draw state, its stage program and the colour
/// ramp id it links (record `+0x10` when `+0x04` bit 0 is set).
#[derive(Debug, Clone)]
pub struct CloudLook {
    /// Blend, depth write and band (the particle cloud parse forces a layered
    /// material's band 0 or 11 to 15).
    pub state: PartDrawState,
    /// The pass's alpha test (the alpha test of its final op, as a
    /// part's).
    pub alpha_test: crate::map_content::geometry::PartAlphaTest,
    /// The material's stages.
    pub stages: MaterialStages,
    /// The linked colour ramp's id.
    pub ramp_id: Option<u32>,
}

impl CloudLook {
    /// The ramp id from material record words `+0x04` (`word1`) and `+0x10`.
    #[must_use]
    pub const fn ramp_id(word1: u32, word: u32) -> Option<u32> {
        if word1 & MATERIAL_COLOUR_RAMP != 0 && word != 0 {
            Some(word)
        } else {
            None
        }
    }

    /// Whether the material carries flag `0x2000` under the map's mod2x
    /// latch (its stages' halved texture factor): both particle writers then
    /// halve every sprite's colour ([`Sprite::halved`]).
    #[must_use]
    pub fn halves_colour(&self, mod2x: bool) -> bool {
        self.stages.get(mod2x).is_ok_and(|s| s.tfactor_halved)
    }
}

/// A flipbook: `(start, count, fps)` over a `cell_x` by `cell_y` sheet
/// (the flip book: cell `i` is sheet cell `i + start`,
/// row-major).
#[derive(Debug, Clone, PartialEq)]
pub struct FlipCells {
    cell_x: u32,
    cell_y: u32,
    start: u32,
    count: u32,
    fps: f32,
    /// A cell's width and height in texture space, `1 / cell_x`
    /// and `1 / cell_y`, computed once (they were divided per particle).
    du: f32,
    /// See [`FlipCells::du`].
    dv: f32,
}

impl FlipCells {
    fn new(cell_x: u32, cell_y: u32, start: u32, count: u32, fps: f32) -> Option<Self> {
        if cell_x == 0 || cell_y == 0 {
            return None;
        }
        #[expect(clippy::cast_precision_loss, reason = "a sheet's cell counts")]
        let (du, dv) = (1.0 / cell_x as f32, 1.0 / cell_y as f32);
        Some(Self {
            cell_x,
            cell_y,
            start,
            count,
            fps,
            du,
            dv,
        })
    }

    /// The cell at `age`: `(floor(age * fps) + start) % count`
    /// (the quad output), whose texcoords are baked from sheet cell
    /// `i + start` (the flip book). A zero count has no cells.
    fn at(&self, age: f32) -> [[f32; 2]; 4] {
        let frame = round_to_unsigned(age * self.fps).saturating_add(self.start);
        let Some(i) = frame.checked_rem(self.count) else {
            return QUAD_UVS;
        };
        let cell = i.saturating_add(self.start);
        let row = cell.checked_div(self.cell_x).unwrap_or(0);
        let col = cell.checked_rem(self.cell_x).unwrap_or(0);
        let (du, dv) = (self.du, self.dv);
        #[expect(clippy::cast_precision_loss, reason = "a sheet's cell index")]
        let (u0, v0) = (du * col as f32, dv * row as f32);
        [[u0, v0], [u0 + du, v0], [u0 + du, v0 + dv], [u0, v0 + dv]]
    }
}

/// The client's float-to-unsigned conversion: truncation, negative to 0.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the client's float-to-unsigned conversion"
)]
pub(super) fn float_to_unsigned(x: f32) -> u32 {
    x as u32
}

/// The particle writers' index: `x` rounded to nearest, halves away from
/// zero, then [`float_to_unsigned`] (`age` is never negative).
pub(super) fn round_to_unsigned(x: f32) -> u32 {
    float_to_unsigned(x.round())
}

/// A cloud's uniform ramps.
#[derive(Debug, Clone, PartialEq)]
pub struct Ramps {
    /// RGBA per entry.
    colours: Vec<[u8; 4]>,
    /// Scale per entry; empty: [`Ramps::base_scale`].
    scales: Vec<f32>,
    /// The base size.
    base_scale: f32,
    /// Entries per second of age.
    time_scale: f32,
}

impl Ramps {
    /// The cloud build's order: the constructor's, then the scale ramp, then
    /// the colour ramp; `max_life` is the lifetime range's top.
    fn build(
        max_life: f32,
        base_scale: f32,
        scale: Option<&CloudScaleAnim>,
        colour: Option<&ColorAnim>,
    ) -> Self {
        let mut ramps = Self {
            colours: vec![WHITE],
            scales: Vec::new(),
            base_scale,
            time_scale: 0.0,
        };
        let entries = || {
            let n = float_to_unsigned(max_life * RAMP_RATE).saturating_add(1);
            usize::try_from(n).unwrap_or(RAMP_MAX).min(RAMP_MAX)
        };
        #[expect(clippy::cast_precision_loss, reason = "at most 256 entries")]
        let time_scale = |n: usize| n.saturating_sub(1) as f32 / max_life;
        if let Some(anim) = scale {
            if anim.scales.len() < 2 {
                ramps.base_scale = anim.scales.first().copied().unwrap_or(base_scale);
            } else {
                let n = entries();
                ramps.time_scale = time_scale(n);
                ramps.scales =
                    resample(&anim.times, &anim.scales, n, ramps.time_scale, |a, b, w| {
                        a * (1.0 - w) + b * w
                    });
                let first = ramps.colours.first().copied().unwrap_or(WHITE);
                ramps.colours.resize(n, first);
                ramps.base_scale = anim
                    .scales
                    .iter()
                    .fold(0.0, |m, &v| if m <= v { v } else { m });
            }
        }
        if let Some(anim) = colour {
            // The file's colour is `b, g, r, a`; the ramp keeps RGBA.
            let keys: Vec<[u8; 4]> = anim
                .colours
                .iter()
                .map(|&[b, g, r, a]| [r, g, b, a])
                .collect();
            #[expect(
                clippy::cast_precision_loss,
                reason = "the client's int-to-float tick time"
            )]
            let times: Vec<f32> = anim
                .ticks
                .iter()
                .map(|&t| t as f32 * TICK_SECONDS)
                .collect();
            if keys.len() < 2 && ramps.scales.is_empty() {
                ramps.colours = keys.first().map_or_else(Vec::new, |&c| vec![c]);
                ramps.time_scale = 0.0;
            } else {
                let n = entries();
                ramps.time_scale = time_scale(n);
                ramps.colours = resample(&times, &keys, n, ramps.time_scale, lerp_colour);
            }
        }
        ramps
    }

    /// The entry a particle of `age` reads, for its colour and its size alike:
    /// `round(age * time_scale)` (halves away from zero), clamped to the last
    /// colour.
    #[inline]
    fn index(&self, age: f32) -> usize {
        let last = self.colours.len().saturating_sub(1);
        usize::try_from(round_to_unsigned(age * self.time_scale))
            .unwrap_or(last)
            .min(last)
    }

    /// The colour and scale a particle of `age` draws with.
    #[inline]
    fn at(&self, age: f32) -> ([u8; 4], f32) {
        let i = self.index(age);
        let colour = self.colours.get(i).copied().unwrap_or(WHITE);
        let scale = if self.scales.is_empty() {
            self.base_scale
        } else {
            self.scales.get(i).copied().unwrap_or(self.base_scale)
        };
        (colour, scale)
    }
}

/// Each byte lerped and truncated (the colour ramp).
pub(super) fn lerp_colour(a: [u8; 4], b: [u8; 4], w: f32) -> [u8; 4] {
    let mut out = [0_u8; 4];
    for ((o, &x), &y) in out.iter_mut().zip(&a).zip(&b) {
        let value = f32::from(x) * (1.0 - w) + w * f32::from(y);
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "the client truncates each byte; the lerp stays in 0..=255"
        )]
        {
            *o = value as u8;
        }
    }
    out
}

/// `n` entries at `i / time_scale` seconds, linear between the keys
/// (the scale and colour ramps' shared walk).
pub(super) fn resample<T: Copy>(
    times: &[f32],
    values: &[T],
    n: usize,
    time_scale: f32,
    lerp: impl Fn(T, T, f32) -> T,
) -> Vec<T> {
    let (Some(&first_t), Some(&first_v)) = (times.first(), values.first()) else {
        return Vec::new();
    };
    let keys = times.len().min(values.len());
    let step = 1.0 / time_scale;
    let (mut prev_t, mut prev_v) = (0.0_f32, first_v);
    let (mut cur_t, mut cur_v) = (first_t, first_v);
    let mut k = 0_usize;
    let mut t = 0.0_f32;
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        let mut ran_out = false;
        if cur_t < t && k < keys {
            loop {
                prev_t = cur_t;
                prev_v = cur_v;
                k = k.saturating_add(1);
                let (Some(&kt), Some(&kv)) = (times.get(k), values.get(k)) else {
                    ran_out = true;
                    break;
                };
                cur_t = kt;
                cur_v = kv;
                if cur_t >= t {
                    break;
                }
            }
        }
        let w = if ran_out || cur_t <= prev_t {
            0.0
        } else {
            (t.min(cur_t) - prev_t) / (cur_t - prev_t)
        };
        out.push(lerp(prev_v, cur_v, w));
        t += step;
    }
    out
}

/// A part-file emitter's own action point in a composite (the combine): the
/// owning transform (emitter `+0x00`, the composite skeleton's transform
/// index, the space the combine's animation remap is indexed in) and the local
/// position (`+0x04..+0x10`), placed as any action point,
/// `W[owner] · (pivot + local)`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EmitterAnchor {
    /// The owning transform's index.
    pub transform: u32,
    /// The position relative to its pivot.
    pub local: [f32; 3],
}

impl EmitterAnchor {
    /// The anchor in an emitter record's first 16 bytes.
    #[must_use]
    pub fn of_record(head: &[u8; 16]) -> Self {
        let word = |at: usize| {
            let mut bytes = [0_u8; 4];
            if let Some(src) = head.get(at..at.saturating_add(4)) {
                bytes.copy_from_slice(src);
            }
            bytes
        };
        Self {
            transform: u32::from_le_bytes(word(0)),
            local: [
                f32::from_le_bytes(word(4)),
                f32::from_le_bytes(word(8)),
                f32::from_le_bytes(word(12)),
            ],
        }
    }
}

/// One cloud of a model, ready to simulate and draw.
#[derive(Debug, Clone)]
pub struct ModelCloud {
    params: CloudParams,
    /// Per emitter in slot order: its action point (the visibility gate's
    /// key) and parameters.
    emitters: Vec<(u32, EmitterParams)>,
    /// Per emitter in slot order: which entry of [`CloudSims::advance`]'s
    /// `points` carries its frame (its action point, or its own point in a
    /// composite, [`ModelCloud::bind_own_points`]).
    frames: Vec<usize>,
    /// Per emitter in slot order: its own point in a composite.
    anchors: Vec<EmitterAnchor>,
    obstacles: Vec<Obstacle>,
    flags: u32,
    /// The record's `+0x04`: which world transform it is drawn under
    /// ([`ModelCloud::slots`]).
    transform_index: i32,
    ramps: Ramps,
    flip: Option<FlipCells>,
    /// Its file's index among the model's sources, and its index in that
    /// file's table (a kind-2 visibility object's index).
    at: (usize, u32),
    /// The material's draw.
    pub look: CloudLook,
}

impl ModelCloud {
    /// Every cloud of `sources`, with its ramps from the skeleton's
    /// `colours` and `scales` (the cloud build).
    #[must_use]
    pub fn build_all(
        sources: &[CloudSource],
        colours: &[ColorAnim],
        scales: &[CloudScaleAnim],
    ) -> Vec<Self> {
        let mut out = Vec::new();
        for (file, source) in sources.iter().enumerate() {
            for (index, (record, look)) in source.table.clouds.iter().zip(&source.looks).enumerate()
            {
                if let Some(mut cloud) = Self::build(source, index, record, look, (colours, scales))
                {
                    cloud.at = (file, u32::try_from(index).unwrap_or(u32::MAX));
                    out.push(cloud);
                }
            }
        }
        out
    }

    /// A composite's emitters each on its own point (the combine's cloud
    /// create): every emitter of `clouds`, in order, takes the next
    /// point after the skeleton's `first` and is framed by it from now on.
    /// Returns those points, in that order; [`CloudSims::advance`]'s
    /// `points` carries their frames after the skeleton's.
    ///
    /// The visibility gate keeps the file's index.
    pub fn bind_own_points(clouds: &mut [Self], first: usize) -> Vec<EmitterAnchor> {
        let mut points = Vec::new();
        for cloud in clouds {
            for (frame, anchor) in cloud.frames.iter_mut().zip(&cloud.anchors) {
                *frame = first.saturating_add(points.len());
                points.push(*anchor);
            }
        }
        points
    }

    /// `None` when the cloud is malformed ([`refusal`]).
    fn build(
        source: &CloudSource,
        index: usize,
        record: &CloudRecord,
        look: &CloudLook,
        (colours, scales): (&[ColorAnim], &[CloudScaleAnim]),
    ) -> Option<Self> {
        let table = &source.table;
        let mut emitters: Vec<(u8, u32, EmitterParams, EmitterAnchor)> = table
            .emitters
            .iter()
            .zip(&table.emitter_order)
            .filter(|(_, order)| usize::from(order.cloud) == index)
            .map(|(e, order)| {
                (
                    order.slot,
                    e.action_point_index,
                    emitter_params(e),
                    EmitterAnchor::of_record(&e.unknown_00),
                )
            })
            .collect();
        emitters.sort_by_key(|(slot, _, _, _)| *slot);
        // Cloud `i` owns the obstacle run after every earlier cloud's.
        let skip: usize = table
            .clouds
            .iter()
            .take(index)
            .map(|c| usize::try_from(c.obstacle_count).unwrap_or(0))
            .sum();
        let obstacles = table
            .obstacles
            .iter()
            .skip(skip)
            .take(usize::try_from(record.obstacle_count).unwrap_or(0))
            .map(|o| Obstacle {
                normal: o.normal,
                d: o.d,
                kind: match o.kind {
                    FileObstacle::Slide => ObstacleKind::Slide,
                    FileObstacle::Stick => ObstacleKind::Stick,
                    FileObstacle::Kill => ObstacleKind::Kill,
                    _ => ObstacleKind::Bounce,
                },
                velocity_loss: o.velocity_loss,
            })
            .collect();
        let colour = look
            .ramp_id
            .and_then(|id| colours.iter().find(|c| c.id == id));
        let emitter_records = table
            .emitters
            .iter()
            .zip(&table.emitter_order)
            .filter(|(_, order)| usize::from(order.cloud) == index)
            .map(|(e, _)| e);
        if let Some(why) = refusal(record, emitter_records, colour) {
            warn!(cloud = index, why, "particle cloud refused");
            return None;
        }
        let lifetime = range(record.lifetime);
        let scale = (record.scale_anim_id != 0)
            .then(|| scales.iter().find(|s| s.id == record.scale_anim_id))
            .flatten();
        let flip = record
            .flipbook
            .and_then(|f| FlipCells::new(f.cell_x, f.cell_y, f.start, f.count, f.fps));
        let mut flags = record.flags;
        if flags & CLOUD_GROUND_SPRITES != 0 || flip.is_some() {
            flags |= CLOUD_QUAD_GEOMETRY;
        }
        Some(Self {
            params: CloudParams {
                accel_a: record.accel_a,
                accel_b: record.accel_b,
                drag: record.drag,
                lifetime,
                base_scale: record.scale,
            },
            frames: emitters
                .iter()
                .map(|(_, ap, _, _)| usize::try_from(*ap).unwrap_or(usize::MAX))
                .collect(),
            anchors: emitters.iter().map(|(_, _, _, anchor)| *anchor).collect(),
            emitters: emitters.into_iter().map(|(_, ap, p, _)| (ap, p)).collect(),
            obstacles,
            flags,
            transform_index: record.transform_index,
            ramps: Ramps::build(lifetime.min + lifetime.range, record.scale, scale, colour),
            flip,
            at: (0, 0),
            look: look.clone(),
        })
    }

    /// A fresh simulation of this cloud.
    fn cloud(&self) -> Cloud {
        let mut cloud = Cloud::new(self.params);
        cloud.emitters = self
            .emitters
            .iter()
            .map(|(_, p)| Emitter::new(*p))
            .collect();
        cloud.obstacles.clone_from(&self.obstacles);
        cloud
    }

    /// Half the extent of its particles, and what they reach around them
    /// ([`CloudSims::reach`]), while all its emitters stand still in one
    /// place: the mean over a second, once the first particle has died.
    #[must_use]
    pub fn size_at_rest(&self) -> f32 {
        const STEP: f32 = 1.0 / 30.0;
        const SECOND: u32 = 30;
        /// No flame's particle lives this many steps.
        const MOST: u32 = 600;
        let (mut cloud, mut rng) = (self.cloud(), MsvcRand::new(1));
        let enabled = vec![true; cloud.emitters.len()];
        let life = self.params.lifetime.min + self.params.lifetime.range;
        let fill = float_to_unsigned(life / STEP).min(MOST);
        for _ in 0..fill {
            cloud.advance(STEP, &enabled, &NoEmitterVertices, &mut rng);
        }
        let (mut sum, mut looks) = (0.0, 0.0);
        for _ in 0..SECOND {
            cloud.advance(STEP, &enabled, &NoEmitterVertices, &mut rng);
            let places = cloud.particles.iter().map(|p| p.position);
            if let Some((low, high)) = box_of(places) {
                let sides = eden_math::v3::sub(high, low).map(|side| side + 2.0 * self.reach());
                sum += 0.5 * eden_math::v3::length(sides);
                looks += 1.0;
            }
        }
        if looks > 0.0 { sum / looks } else { 0.0 }
    }

    /// [`CloudSims::reach`] where it is not scaled.
    fn reach(&self) -> f32 {
        const PAD: f32 = 1.5;
        PAD * self.largest_sprite()
    }

    /// The side of its largest sprite, of any age, where it is not scaled.
    #[must_use]
    pub const fn largest_sprite(&self) -> f32 {
        self.ramps.base_scale
    }

    /// Whether a particle is a four-vertex quad (else one triangle).
    #[must_use]
    pub const fn quads(&self) -> bool {
        self.flags & CLOUD_QUAD_GEOMETRY != 0
    }

    /// This cloud's floor for the model's default slot: its transform index
    /// plus 1, or 1 for a negative one.
    #[must_use]
    pub fn default_slot_floor(&self) -> usize {
        usize::try_from(self.transform_index).map_or(1, |index| index.saturating_add(1))
    }

    /// The world transform slots of [`CloudSlots`] for a model whose
    /// default slot is `default_slot`.
    #[must_use]
    pub fn slots(&self, default_slot: usize) -> CloudSlots {
        match usize::try_from(self.transform_index) {
            Ok(index) => CloudSlots {
                draw: index,
                restore: 0,
            },
            Err(_) => CloudSlots {
                draw: default_slot,
                restore: default_slot,
            },
        }
    }

    /// Per emitter in slot order: the entry of the point frames that frames
    /// it ([`CloudSims::advance`]).
    #[must_use]
    pub fn frames(&self) -> &[usize] {
        &self.frames
    }

    /// Whether an emitter spawns on model vertices (shape 2).
    #[must_use]
    pub fn spawns_on_vertices(&self) -> bool {
        self.emitters
            .iter()
            .any(|(_, params)| params.shape == EmitterShape::ModelVertices)
    }
}

/// Which of the model's world transforms (the world-transform
/// slots: the palette, one per transform without bit 28, written in the
/// bone loop of the model's geometry animate) a cloud
/// lives in.
///
/// - `draw`: the geometry's cloud build creates the cloud
///   in the slot of its transform index (the default slot when negative), its
///   one group transform: the particles are drawn under it.
/// - `restore`: the model's action points set
///   the emitter to `slot⁻¹ · (bone frame · point)` with the default slot for a
///   negative transform index, else slot 0. It runs before the bone loop writes
///   the point's own transform's slot, so a slot not written yet still holds
///   the root (the model's world transform writes slot 0; a linked item's is
///   its link point's frame).
///
/// The emitter is drawn at `world[draw] · world[restore]⁻¹ · point`; the
/// two agree for a negative transform index, so such a cloud's emitter sits on
/// its point whatever the slot holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CloudSlots {
    /// The slot the particles are drawn under.
    pub draw: usize,
    /// The slot the emitter transform is relative to.
    pub restore: usize,
}

/// A world slot no bone writes (a draw slot past the palette): Assumed: the
/// identity (it must invert).
const UNWRITTEN_SLOT: [[f32; 4]; 3] = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
];

/// World slot `n` as the cloud draw reads it: the palette's, else, for slot
/// 0, the root the model's world transform wrote
/// before the bone loop (`slot_zero`: the placement, or a linked child's
/// link frame) — a model whose every transform is ancestor-only (bit 28)
/// writes no slot; `None`: a later slot no bone writes.
#[must_use]
pub fn world_slot<'a>(
    n: usize,
    palette: &'a [[[f32; 4]; 3]],
    slot_zero: &'a [[f32; 4]; 3],
) -> Option<&'a [[f32; 4]; 3]> {
    palette.get(n).or((n == 0).then_some(slot_zero))
}

/// Per transform, the palette slots the bone loop has written when it
/// reaches it: a transform without bit 28 (`ancestor_only` false) writes
/// its slot after its points (the world transform `(model, n)`).
pub fn slots_written_before(ancestor_only: impl IntoIterator<Item = bool>) -> Vec<usize> {
    ancestor_only
        .into_iter()
        .scan(0_usize, |slots, ancestor| {
            let before = *slots;
            if !ancestor {
                *slots = slots.saturating_add(1);
            }
            Some(before)
        })
        .collect()
}

/// One emitter under [`CloudSlots`] (the action points): its point
/// frame `point` taken to `R⁻¹ · point` in the cloud's space
/// `world[slots.draw]`. `R` is the restore slot as the bone loop left it
/// when it reached the point's transform after `reached` slots: this
/// frame's `palette` when written before it, else `slot_zero` for slot 0
/// and this frame's palette for a later one (Assumed: the client still holds
/// last frame's there). A slot past `palette` is one no bone writes
/// (`UNWRITTEN_SLOT`): a negative transform index restores the same slot and
/// sits on its point; a non-negative one restores slot 0 like any other.
/// `vertices` (a shape-2 cloud, in world space): `world[draw] · R⁻¹ · point`.
#[must_use]
pub fn framed_emitter(
    point: EmitterTransform,
    slots: CloudSlots,
    reached: usize,
    palette: &[[[f32; 4]; 3]],
    slot_zero: &[[f32; 4]; 3],
    vertices: bool,
) -> EmitterTransform {
    let slot = |n: usize| world_slot(n, palette, slot_zero).unwrap_or(&UNWRITTEN_SLOT);
    let restore = if slots.restore >= reached && slots.restore == 0 {
        slot_zero
    } else {
        slot(slots.restore)
    };
    let local = relative_to(restore, point);
    if vertices {
        EmitterTransform {
            rows: compose(slot(slots.draw), &local.rows),
        }
    } else {
        local
    }
}

/// `a · b` for affine 3×4 matrices (the client's matrix multiply).
#[must_use]
pub fn compose(a: &[[f32; 4]; 3], b: &[[f32; 4]; 3]) -> [[f32; 4]; 3] {
    a.map(|[x, y, z, t]| {
        [
            x * b[0][0] + y * b[1][0] + z * b[2][0],
            x * b[0][1] + y * b[1][1] + z * b[2][1],
            x * b[0][2] + y * b[1][2] + z * b[2][2],
            x * b[0][3] + y * b[1][3] + z * b[2][3] + t,
        ]
    })
}

/// `restore⁻¹ · point`: the emitter transform the action points hand
/// the cloud, in the cloud's space ([`CloudSlots`]); `point` when `restore`
/// will not invert.
#[must_use]
pub fn relative_to(restore: &[[f32; 4]; 3], point: EmitterTransform) -> EmitterTransform {
    invert_affine(restore).map_or(point, |inverse| EmitterTransform {
        rows: compose(&inverse, &point.rows),
    })
}

/// `draw · restore⁻¹ · point`: where the client draws an emitter framed by
/// `point` ([`CloudSlots`]).
#[must_use]
pub fn emitter_in_slots(
    draw: &[[f32; 4]; 3],
    restore: &[[f32; 4]; 3],
    point: EmitterTransform,
) -> EmitterTransform {
    EmitterTransform {
        rows: compose(draw, &relative_to(restore, point).rows),
    }
}

/// `x > 0`, false for NaN.
fn positive(x: f32) -> bool {
    x > 0.0
}

/// `x >= 0`, false for NaN.
fn at_least_zero(x: f32) -> bool {
    x >= 0.0
}

/// `x <= cap`, false for NaN.
fn at_most(x: f32, cap: f32) -> bool {
    x <= cap
}

/// `max >= min`, false for NaN. The file stores `{min, max}`; the runtime
/// keeps `max - min`.
fn max_at_least_min(r: FileRange) -> bool {
    r.max >= r.min
}

/// Why the client would refuse this cloud at load (see the module docs), or
/// `None`. Each predicate fails on NaN.
pub(super) fn refusal<'a>(
    cloud: &CloudRecord,
    emitters: impl Iterator<Item = &'a eden_assets::particles::EmitterRecord>,
    colour: Option<&ColorAnim>,
) -> Option<&'static str> {
    let bad_range = |r: FileRange| !max_at_least_min(r);
    if !positive(cloud.lifetime.min)
        || !cloud.lifetime.min.is_finite()
        || !cloud.lifetime.max.is_finite()
    {
        return Some("lifetime must be finite with min > 0");
    }
    if bad_range(cloud.lifetime) {
        return Some("lifetime max below min");
    }
    if !at_least_zero(cloud.scale) {
        return Some("scale must be >= 0");
    }
    if colour.is_some_and(|c| c.colours.is_empty() || c.ticks.is_empty()) {
        return Some("linked colour ramp has no keys");
    }
    for e in emitters {
        if !positive(e.period) {
            return Some("emitter period must be > 0");
        }
        if !at_most(cloud.lifetime.max / e.period, MAX_PARTICLES_PER_LIFETIME) {
            return Some("emitter period too short for its lifetime");
        }
        if !positive(e.particle_mass.min) {
            return Some("particle mass must be > 0");
        }
        let ranges = [
            e.spread,
            e.emitter_velocity_scale,
            e.speed,
            e.random_velocity,
            e.particle_mass,
        ];
        if ranges.into_iter().any(bad_range) {
            return Some("emitter range max below min");
        }
    }
    None
}

/// A file `{min, max}` as the simulation's `{min, max - min}`.
const fn range(r: FileRange) -> Range2f {
    Range2f::from_min_max(r.min, r.max)
}

/// An authored emitter's parameters (the emitter add).
fn emitter_params(e: &eden_assets::particles::EmitterRecord) -> EmitterParams {
    EmitterParams {
        shape: match e.shape {
            FileShape::Disc => EmitterShape::Disc,
            FileShape::Axis => EmitterShape::Axis,
            FileShape::ModelVertices => EmitterShape::ModelVertices,
            FileShape::Rectangle => EmitterShape::Rectangle,
            _ => EmitterShape::Sphere,
        },
        period: e.period,
        spread: range(e.spread),
        base_velocity: e.base_velocity,
        emitter_velocity_scale: range(e.emitter_velocity_scale),
        speed: range(e.speed),
        random_velocity: range(e.random_velocity),
        particle_mass: range(e.particle_mass),
    }
}

/// How a sprite's corners are placed (the quad and triangle
/// outputs).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpriteShape {
    /// A camera-facing quad, corners `(-r+u, r+u, r-u, -r-u) * size / 2`.
    Billboard,
    /// A quad in the world's XY plane, corners from the 16-step rotation
    /// table at the index, `+4`, `+8`, `+12`.
    Ground(u8),
    /// One camera-facing triangle around the unit quad: `1.5u`, `r - u/2`,
    /// `-r - u/2`, times the size.
    Triangle,
}

/// One particle's draw.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sprite {
    /// World position.
    pub centre: [f32; 3],
    /// The ramp's scale at its age.
    pub size: f32,
    /// The ramp's colour at its age, RGBA.
    pub colour: [u8; 4],
    /// The quad's four texcoords (unused by a triangle).
    pub uvs: [[f32; 2]; 4],
    /// The corner rule.
    pub shape: SpriteShape,
}

impl Sprite {
    /// The sprite as both writers emit it under a material with flag
    /// `0x2000` ([`CloudLook::halves_colour`]): its colour word halved per
    /// channel, `(c >> 1) & 0x7f7f7f7f`.
    #[must_use]
    pub const fn halved(self) -> Self {
        let [r, g, b, a] = self.colour;
        Self {
            colour: [r >> 1, g >> 1, b >> 1, a >> 1],
            ..self
        }
    }
}

/// One cloud's sprites this frame.
#[derive(Debug, Clone)]
pub struct CloudDraw {
    /// The model cloud's index ([`ModelCloud`] order).
    pub cloud: usize,
    /// How far around their places they reach ([`CloudSims::reach`]).
    pub reach: f32,
    /// The box of its emitters' places when it leaves its particles behind as
    /// it moves ([`CloudSims::left_behind`]); `None`: they come along.
    pub emitters: Option<([f32; 3], [f32; 3])>,
    /// The particles.
    pub sprites: Vec<Sprite>,
}

/// What the visibility tracks read this frame: the skeleton's tracks, each
/// cloud file's object lists (in [`ModelCloud`] file order) and the
/// instance's sequence time in ticks.
#[derive(Debug, Clone, Copy)]
pub struct VisFrame<'a, 'b> {
    /// The skeleton's tracks.
    pub tracks: &'b VisTracks<'a>,
    /// Per cloud file, its object lists.
    pub lists: &'b [VisObjectLists],
    /// The sequence time.
    pub tick: i32,
}

/// One cloud file's visibility-track state on an instance: the latch, the
/// clouds it disabled (kind 2) and the action points (kind 3). Built with
/// everything enabled.
#[derive(Debug, Clone, Default)]
struct VisGate {
    latch: VisLatch,
    clouds_off: BTreeSet<u32>,
    points_off: BTreeSet<u32>,
}

impl VisGate {
    /// One pass: each edge enables or disables its list's clouds and action
    /// points (the track show / hide).
    fn step(&mut self, tracks: &VisTracks<'_>, lists: &VisObjectLists, tick: i32) {
        let Self {
            latch,
            clouds_off,
            points_off,
        } = self;
        latch.step(tracks, tick, |track, shown| {
            for object in lists.lists.get(track).into_iter().flatten() {
                let set = match object.kind() {
                    VisObjectKind::Cloud => &mut *clouds_off,
                    VisObjectKind::Emitter => &mut *points_off,
                    _ => continue,
                };
                if shown {
                    set.remove(&object.index);
                } else {
                    set.insert(object.index);
                }
            }
        });
    }
}

/// A cloud's look over a particle's life, sampled evenly from age 0 to the
/// lifetime's top ([`ModelCloud::curves`]).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CloudCurves {
    /// The lifetime's top, seconds.
    pub life: f32,
    /// RGBA per sample.
    pub colours: Vec<[u8; 4]>,
    /// Sprite size per sample.
    pub sizes: Vec<f32>,
}

/// A viewer's live edit of one cloud (OURS; the client has none), applied
/// on top of the model's own values every step and never written back:
/// life, size, spawn rate and spread are multipliers, drag replaces the
/// cloud's when set.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CloudEdit {
    /// The lifetime range, scaled.
    pub life: f32,
    /// The sprite size, scaled.
    pub size: f32,
    /// Spawns per second, scaled (every emitter of the cloud).
    pub rate: f32,
    /// The spread range, scaled (every emitter of the cloud).
    pub spread: f32,
    /// The drag; `None`: the cloud's.
    pub drag: Option<f32>,
}

impl CloudEdit {
    /// No change.
    pub const NONE: Self = Self {
        life: 1.0,
        size: 1.0,
        rate: 1.0,
        spread: 1.0,
        drag: None,
    };

    /// Whether it changes nothing.
    #[must_use]
    pub fn is_none(&self) -> bool {
        *self == Self::NONE
    }
}

impl ModelCloud {
    /// Its drag and lifetime range `(min, max)`, as authored.
    #[must_use]
    pub fn authored(&self) -> (f32, (f32, f32)) {
        let life = self.params.lifetime;
        (self.params.drag, (life.min, life.min + life.range))
    }

    /// Its first emitter's spawns per second and spread `(min, max)`.
    #[must_use]
    pub fn first_emitter(&self) -> Option<(f32, (f32, f32))> {
        let (_, p) = self.emitters.first()?;
        let rate = if p.period > 0.0 { 1.0 / p.period } else { 0.0 };
        Some((rate, (p.spread.min, p.spread.min + p.spread.range)))
    }

    /// Its colour and size at `samples` even ages over the longest life
    /// (what a particle of that age draws with).
    #[must_use]
    pub fn curves(&self, samples: usize) -> CloudCurves {
        let life = self.params.lifetime.min + self.params.lifetime.range;
        let n = samples.max(2);
        #[expect(clippy::cast_precision_loss, reason = "a few dozen samples")]
        let at = |k: usize| life * k as f32 / n.saturating_sub(1) as f32;
        let (colours, sizes) = (0..n).map(|k| self.ramps.at(at(k))).unzip();
        CloudCurves {
            life,
            colours,
            sizes,
        }
    }

    /// Its emitters.
    #[must_use]
    pub const fn emitter_count(&self) -> usize {
        self.emitters.len()
    }

    /// Whether its material names one of the texture `files`.
    #[must_use]
    pub fn names(&self, files: &[u32]) -> bool {
        self.look
            .stages
            .texture_ids()
            .any(|file| files.contains(&file))
    }

    /// The first texture file its material names (`None`: white or none).
    #[must_use]
    pub fn texture(&self) -> Option<u32> {
        self.look
            .stages
            .get(false)
            .ok()?
            .textures
            .iter()
            .flatten()
            .copied()
            .next()
    }
}

/// One instance's clouds: their particles, the emitter clock, the random
/// stream and the visibility enables.
#[derive(Debug, Clone)]
pub struct CloudSims {
    clouds: Vec<Cloud>,
    /// Per cloud: the world matrix of the space its particles live in
    /// ([`CloudFrames::spaces`]); `None`: world space.
    spaces: Vec<Option<[[f32; 4]; 3]>>,
    clock: ModelClock,
    rng: MsvcRand,
    /// One per cloud file (per lightning file for a model with no cloud
    /// file: grown to the lists [`Self::step`] is given).
    gates: Vec<VisGate>,
    /// Per emitter, cloud by cloud: held off by a viewer (OURS; empty: none).
    muted: Vec<bool>,
    /// Per emitter, cloud by cloud: whether it was on at the last step.
    emitting: Vec<bool>,
    /// Per cloud: a viewer's sprite size scale ([`CloudEdit::size`]; past
    /// the end: 1).
    size_scale: Vec<f32>,
}

impl CloudSims {
    /// Every cloud carried by `m`, the model's world motion since the last
    /// step ([`motion`]; `eden_particles::Cloud::carry`).
    pub fn carry(&mut self, m: &EmitterTransform) {
        for cloud in &mut self.clouds {
            cloud.carry(m);
        }
    }

    /// Fresh clouds for `model`, the random stream seeded with `seed`
    /// (Eden's choice: the client's one global stream is not replayable).
    #[must_use]
    pub fn new(model: &[ModelCloud], seed: u32) -> Self {
        let files = model
            .iter()
            .map(|cloud| cloud.at.0.saturating_add(1))
            .max()
            .unwrap_or(0);
        Self {
            clouds: model.iter().map(ModelCloud::cloud).collect(),
            spaces: vec![None; model.len()],
            clock: ModelClock::new(),
            rng: MsvcRand::new(seed),
            gates: vec![VisGate::default(); files],
            muted: Vec::new(),
            emitting: Vec::new(),
            size_scale: Vec::new(),
        }
    }

    /// Sets every cloud's parameters from `model` with `edits` on top
    /// (`None` or past the end: as authored). Live particles keep their
    /// spawn values; new ones take the edit. OURS: a viewer's live edit.
    pub fn apply_edits(&mut self, model: &[ModelCloud], edits: &[Option<CloudEdit>]) {
        self.size_scale.clear();
        for (i, (cloud, sim)) in model.iter().zip(&mut self.clouds).enumerate() {
            let e = edits.get(i).copied().flatten().unwrap_or(CloudEdit::NONE);
            let mut params = cloud.params;
            let life = e.life.max(0.01);
            params.lifetime.min *= life;
            params.lifetime.range *= life;
            params.drag = e.drag.unwrap_or(params.drag);
            sim.params = params;
            for (emitter, (_, authored)) in sim.emitters.iter_mut().zip(&cloud.emitters) {
                let mut p = *authored;
                p.period /= e.rate.max(0.01);
                p.spread.min *= e.spread;
                p.spread.range *= e.spread;
                emitter.params = p;
            }
            self.size_scale.push(e.size);
        }
    }

    /// Holds emitters off, cloud by cloud (`true`: off; past the end: on).
    /// OURS: a viewer's solo / mute; the client has none.
    pub fn set_muted(&mut self, muted: &[bool]) {
        self.muted.clear();
        self.muted.extend_from_slice(muted);
    }

    /// Per emitter, cloud by cloud: whether it was on at the last step.
    #[must_use]
    pub fn emitting(&self) -> &[bool] {
        &self.emitting
    }

    /// The live particles over every cloud.
    #[must_use]
    pub fn particle_count(&self) -> usize {
        self.clouds.iter().map(|c| c.particles.len()).sum()
    }

    /// Whether action point `point` is enabled: no visibility track of any
    /// cloud file turned it off.
    #[must_use]
    pub fn point_enabled(&self, point: u32) -> bool {
        self.gates
            .iter()
            .all(|gate| !gate.points_off.contains(&point))
    }

    /// Whether any emitter of `model` spawns on the model's vertices (shape
    /// 2), so [`Self::advance`] wants them.
    #[must_use]
    pub fn uses_model_vertices(model: &[ModelCloud]) -> bool {
        model.iter().any(|cloud| {
            cloud
                .emitters
                .iter()
                .any(|(_, params)| params.shape == EmitterShape::ModelVertices)
        })
    }

    /// Runs the visibility tracks (`vis`, every frame), pushes each
    /// emitter's action-point frame (`points`: the skeleton's action points
    /// by index, then a composite's emitter points) and
    /// banks `dt`; steps every cloud when the 5 ms gate opens, each emitter
    /// enabled as the emitter animate decides, shape 2 spawning on `vertices`
    /// (`None`: no model vertices).
    pub fn advance(
        &mut self,
        model: &[ModelCloud],
        vis: Option<VisFrame<'_, '_>>,
        (dt, vertices): (f32, Option<&dyn EmitterVertices>),
        points: &[EmitterTransform],
    ) {
        self.spaces.fill(None);
        for (cloud, sim) in model.iter().zip(&mut self.clouds) {
            for (slot, at) in cloud.frames.iter().enumerate() {
                if let Some(frame) = points.get(*at) {
                    sim.set_emitter_transform(slot, *frame);
                }
            }
        }
        self.step(model, vis, (dt, vertices));
    }

    /// [`Self::advance`] with each emitter's frame given per cloud, per
    /// slot, in its cloud's space ([`CloudFrames`]); a `None`, or a cloud or
    /// slot past `frames`, keeps its last frame. The particles are kept in
    /// that space and drawn through it ([`Self::draws`]).
    pub fn advance_framed(
        &mut self,
        model: &[ModelCloud],
        vis: Option<VisFrame<'_, '_>>,
        (dt, vertices): (f32, Option<&dyn EmitterVertices>),
        frames: &CloudFrames,
    ) {
        for (space, now) in self.spaces.iter_mut().zip(&frames.spaces) {
            *space = *now;
        }
        for (frames, sim) in frames.emitters.iter().zip(&mut self.clouds) {
            for (slot, frame) in frames.iter().enumerate() {
                if let Some(frame) = frame {
                    sim.set_emitter_transform(slot, *frame);
                }
            }
        }
        self.step(model, vis, (dt, vertices));
    }

    /// The visibility tracks, then one step of every cloud when the 5 ms
    /// gate opens.
    fn step(
        &mut self,
        model: &[ModelCloud],
        vis: Option<VisFrame<'_, '_>>,
        (dt, vertices): (f32, Option<&dyn EmitterVertices>),
    ) {
        if let Some(vis) = vis {
            // One gate per list file, also a model's lightning
            // files when it has no cloud file (`AgentModel::cloud_vis`).
            if self.gates.len() < vis.lists.len() {
                self.gates.resize_with(vis.lists.len(), VisGate::default);
            }
            for (gate, lists) in self.gates.iter_mut().zip(vis.lists) {
                gate.step(vis.tracks, lists, vis.tick);
            }
        }
        let Some(step) = self.clock.advance(seconds_to_ticks(dt)) else {
            return;
        };
        self.emitting.clear();
        let mut flat = 0_usize;
        for (cloud, sim) in model.iter().zip(&mut self.clouds) {
            let gate = self.gates.get(cloud.at.0);
            let cloud_on = gate.is_none_or(|g| !g.clouds_off.contains(&cloud.at.1));
            let enabled: Vec<bool> = cloud
                .emitters
                .iter()
                .map(|(point, _)| {
                    let muted = self.muted.get(flat).copied().unwrap_or(false);
                    flat = flat.saturating_add(1);
                    cloud_on && !muted && gate.is_none_or(|g| !g.points_off.contains(point))
                })
                .collect();
            self.emitting.extend_from_slice(&enabled);
            let vertices = vertices.unwrap_or(&NoEmitterVertices);
            let _alive = sim.advance(step, &enabled, vertices, &mut self.rng);
        }
    }

    /// The model's stop-emitting:
    /// every cloud's emitters cleared; the live particles
    /// run out their lives. Returns the longest life left (`0.0`: none).
    /// Its walk into attached instance models is not modelled.
    pub fn stop_emitting(&mut self) -> f32 {
        self.clouds
            .iter_mut()
            .fold(0.0, |left, cloud| cloud.clear_emitters().max(left))
    }

    /// The box of every live particle, each grown by its sprite size at its
    /// age (what [`Self::draws`] would draw); `None` with no particle.
    #[must_use]
    pub fn bounds(&self, model: &[ModelCloud]) -> Option<([f32; 3], [f32; 3])> {
        (0..model.len())
            .filter_map(|index| self.cloud_bounds(model, index))
            .reduce(union)
    }

    /// [`Self::bounds`] of cloud `index` alone; `None` too for no such cloud.
    #[must_use]
    pub fn cloud_bounds(&self, model: &[ModelCloud], index: usize) -> Option<([f32; 3], [f32; 3])> {
        let (cloud, sim) = (model.get(index)?, self.clouds.get(index)?);
        let (place, scale) = placing(self.spaces.get(index).and_then(Option::as_ref));
        let grow = self.size_scale.get(index).copied().unwrap_or(1.0);
        let mut out: Option<([f32; 3], [f32; 3])> = None;
        for p in &sim.particles {
            let (_, size) = cloud.ramps.at(p.age);
            let r = (size * scale * grow).abs();
            let at = place(p.position);
            let (lo, hi) = out.get_or_insert((at, at));
            for ((l, h), &v) in lo.iter_mut().zip(hi.iter_mut()).zip(&at) {
                *l = l.min(v - r);
                *h = h.max(v + r);
            }
        }
        out
    }

    /// How far around its particles' places the client bounds cloud `index`:
    /// 1.5 times the largest size of one, whatever their shape and age, here
    /// scaled as they are drawn. 0 for no such cloud.
    #[must_use]
    pub fn reach(&self, model: &[ModelCloud], index: usize) -> f32 {
        let (_, scale) = placing(self.spaces.get(index).and_then(Option::as_ref));
        let grow = self.size_scale.get(index).copied().unwrap_or(1.0);
        model.get(index).map_or(0.0, ModelCloud::reach) * scale * grow
    }

    /// Cloud `index`'s space this step ([`CloudFrames::spaces`]); `None`:
    /// world space, or no such cloud.
    #[must_use]
    pub fn space(&self, index: usize) -> Option<[[f32; 4]; 3]> {
        self.spaces.get(index).copied().flatten()
    }

    /// Every cloud's sprites, in model order; empty clouds are left out.
    #[must_use]
    pub fn draws(&self, model: &[ModelCloud]) -> Vec<CloudDraw> {
        let mut out = Vec::new();
        self.for_each_draw(model, &mut |cloud, sprites| {
            out.push(CloudDraw {
                cloud,
                reach: self.reach(model, cloud),
                emitters: None,
                sprites: sprites.collect(),
            });
        });
        out
    }

    /// The box of the places of cloud `index`'s emitters, when it is one in
    /// world space: its particles stay where they were emitted and trail
    /// behind a model that moves. `None` for another, and for one that spawns
    /// on the vertices of a model. Only where the clouds keep their spaces
    /// ([`Self::advance_framed`]) and are not carried ([`Self::carry`]).
    #[must_use]
    pub fn left_behind(&self, model: &[ModelCloud], index: usize) -> Option<([f32; 3], [f32; 3])> {
        if self.spaces.get(index)?.is_some() || model.get(index)?.spawns_on_vertices() {
            return None;
        }
        let emitters = self.clouds.get(index)?.emitters.iter();
        box_of(emitters.map(|emitter| emitter.transform.translation()))
    }

    /// [`CloudSims::draws`] without its lists: `visit(cloud index, its
    /// sprites)` for each non-empty cloud, in model order (the props'
    /// feed copies the sprites straight into its batches).
    pub fn for_each_draw(
        &self,
        model: &[ModelCloud],
        visit: &mut dyn FnMut(usize, CloudSprites<'_>),
    ) {
        for (index, ((cloud, sim), space)) in model
            .iter()
            .zip(&self.clouds)
            .zip(&self.spaces)
            .enumerate()
            .filter(|(_, ((_, sim), _))| !sim.particles.is_empty())
        {
            // The sprite scale (a sqrt) and the shape rule, once per cloud,
            // not per particle.
            let (_, scale) = placing(space.as_ref());
            let grow = self.size_scale.get(index).copied().unwrap_or(1.0);
            let (triangles, ground) = (!cloud.quads(), cloud.flags & CLOUD_GROUND_SPRITES != 0);
            visit(
                index,
                CloudSprites {
                    particles: sim.particles.iter(),
                    cloud,
                    space: space.as_ref(),
                    scale,
                    grow,
                    triangles,
                    ground,
                },
            );
        }
    }
}

/// One cloud's sprites, one per live particle
/// ([`CloudSims::for_each_draw`]).
#[derive(Debug)]
pub struct CloudSprites<'a> {
    particles: std::slice::Iter<'a, eden_particles::Particle>,
    cloud: &'a ModelCloud,
    space: Option<&'a [[f32; 4]; 3]>,
    scale: f32,
    grow: f32,
    triangles: bool,
    ground: bool,
}

impl Iterator for CloudSprites<'_> {
    type Item = Sprite;

    #[inline]
    fn next(&mut self) -> Option<Sprite> {
        let p = self.particles.next()?;
        let (colour, size) = self.cloud.ramps.at(p.age);
        let shape = if self.triangles {
            SpriteShape::Triangle
        } else if self.ground {
            SpriteShape::Ground(u8::try_from(p.rotation_index % ROTATIONS).unwrap_or(0))
        } else {
            SpriteShape::Billboard
        };
        Some(Sprite {
            centre: placed(self.space, p.position),
            size: size * self.scale * self.grow,
            colour,
            uvs: self.cloud.flip.as_ref().map_or(QUAD_UVS, |f| f.at(p.age)),
            shape,
        })
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        self.particles.size_hint()
    }
}

impl ExactSizeIterator for CloudSprites<'_> {}

#[cfg(test)]
pub(crate) mod tests;

/// The box around two boxes, each `(low, high)`.
pub(crate) fn union(
    (low, high): ([f32; 3], [f32; 3]),
    (lo, hi): ([f32; 3], [f32; 3]),
) -> ([f32; 3], [f32; 3]) {
    (
        [low[0].min(lo[0]), low[1].min(lo[1]), low[2].min(lo[2])],
        [high[0].max(hi[0]), high[1].max(hi[1]), high[2].max(hi[2])],
    )
}

/// The box around `places`; `None` without one.
fn box_of(places: impl Iterator<Item = [f32; 3]>) -> Option<([f32; 3], [f32; 3])> {
    places.map(|at| (at, at)).reduce(union)
}

/// A cloud space's map to world and its sprite scale: `space · p`, and the
/// length of the matrix's row 0 (the client's quad output scales the
/// corners by it); world
/// space for `None`.
fn placing(space: Option<&[[f32; 4]; 3]>) -> (impl Fn([f32; 3]) -> [f32; 3] + '_, f32) {
    let scale = space.map_or(1.0, |m| {
        let [a, b, c, _] = m[0];
        (a * a + b * b + c * c).sqrt()
    });
    (move |at| placed(space, at), scale)
}

/// `at` of a cloud's `space` in the world; itself for `None`.
#[inline]
fn placed(space: Option<&[[f32; 4]; 3]>, [x, y, z]: [f32; 3]) -> [f32; 3] {
    space.map_or([x, y, z], |m| {
        m.map(|[a, b, c, t]| a * x + b * y + c * z + t)
    })
}

/// One frame of a model's clouds where the client keeps them
/// ([`CloudSlots`]): each emitter's frame in its cloud's space, and that
/// space.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CloudFrames {
    /// Per cloud, per emitter slot: the emitter's frame in the cloud's
    /// space; `None` when its point is missing (it keeps its last).
    pub emitters: Vec<Vec<Option<EmitterTransform>>>,
    /// Per cloud: the space's world matrix (`world[draw]`, this frame), so
    /// its particles move with it; `None`: world space — the draw slot is
    /// one no bone writes (the particles stay where they were emitted, a
    /// trail), or a shape-2 cloud, which spawns on world vertices.
    pub spaces: Vec<Option<[[f32; 4]; 3]>>,
}

impl CloudFrames {
    /// The same places, each emitter's particles spread along the rows of its
    /// frame ([`EmitterTransform::spread_along_rows`]), as the client's
    /// spawner reads the matrix: a linked item's, so that the flames of a
    /// pair of daggers run along the blade and not out of the handle.
    /// Map props, whose lines may be a thousand units long, keep the columns.
    #[must_use]
    pub fn spread_along_rows(mut self) -> Self {
        for frame in self.emitters.iter_mut().flatten().flatten() {
            *frame = frame.spread_along_rows();
        }
        self
    }

    /// The same emitters in world space (`space · frame`), every space
    /// `None`: for a caller that keeps its particles in world space.
    #[must_use]
    pub fn into_world(self) -> Self {
        let emitters = self
            .emitters
            .into_iter()
            .zip(&self.spaces)
            .map(|(frames, space)| {
                frames
                    .into_iter()
                    .map(|frame| {
                        frame.map(|f| match space {
                            Some(m) => EmitterTransform {
                                rows: compose(m, &f.rows),
                            },
                            None => f,
                        })
                    })
                    .collect()
            })
            .collect();
        Self {
            spaces: vec![None; self.spaces.len()],
            emitters,
        }
    }
}

/// The model's world motion from `prev` to `now`, `now · prev⁻¹`, as the
/// carry [`CloudSims::carry`] applies; `None` when it did not move (or
/// `prev` will not invert). The client inverts per emitter
/// (an affine inverse for a rigid matrix, a full inverse otherwise); here once
/// per model per step, and a rotation times a uniform scale inverts in closed
/// form (`Mᵀ / s²`).
#[must_use]
pub fn motion(prev: &[[f32; 4]; 3], now: &[[f32; 4]; 3]) -> Option<EmitterTransform> {
    #[allow(clippy::float_cmp, reason = "an unmoved model's rows are bit-equal")]
    if prev == now {
        return None;
    }
    let [i0, i1, i2] = invert_affine(prev)?;
    let rows = now.map(|[a, b, c, t]| {
        [
            a * i0[0] + b * i1[0] + c * i2[0],
            a * i0[1] + b * i1[1] + c * i2[1],
            a * i0[2] + b * i1[2] + c * i2[2],
            a * i0[3] + b * i1[3] + c * i2[3] + t,
        ]
    });
    Some(EmitterTransform { rows })
}

/// `m⁻¹` for an affine 3×4: the closed form when its basis is orthogonal
/// with one scale, else the cofactor inverse; `None` when singular.
#[allow(clippy::many_single_char_names, reason = "the matrix's own entries")]
fn invert_affine(m: &[[f32; 4]; 3]) -> Option<[[f32; 4]; 3]> {
    let [[a, b, c, tx], [d, e, f, ty], [g, h, i, tz]] = *m;
    let dot = |p: [f32; 3], q: [f32; 3]| p[0] * q[0] + p[1] * q[1] + p[2] * q[2];
    let (c0, c1, c2) = ([a, d, g], [b, e, h], [c, f, i]);
    let s2 = dot(c0, c0);
    let tol = 1e-4 * s2.max(f32::MIN_POSITIVE);
    let uniform = (dot(c1, c1) - s2).abs() <= tol
        && (dot(c2, c2) - s2).abs() <= tol
        && dot(c0, c1).abs() <= tol
        && dot(c0, c2).abs() <= tol
        && dot(c1, c2).abs() <= tol;
    let lin = if uniform && s2 > 0.0 {
        let k = 1.0 / s2;
        [
            [a * k, d * k, g * k],
            [b * k, e * k, h * k],
            [c * k, f * k, i * k],
        ]
    } else {
        let det = a * (e * i - f * h) - b * (d * i - f * g) + c * (d * h - e * g);
        if det.abs() <= f32::MIN_POSITIVE || !det.is_finite() {
            return None;
        }
        let k = 1.0 / det;
        [
            [
                (e * i - f * h) * k,
                (c * h - b * i) * k,
                (b * f - c * e) * k,
            ],
            [
                (f * g - d * i) * k,
                (a * i - c * g) * k,
                (c * d - a * f) * k,
            ],
            [
                (d * h - e * g) * k,
                (b * g - a * h) * k,
                (a * e - b * d) * k,
            ],
        ]
    };
    Some(lin.map(|[p, q, r]| [p, q, r, -(p * tx + q * ty + r * tz)]))
}
