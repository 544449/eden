//! A model's lightning on an agent: the client's lightning object per
//! authored record (`eden_assets::model::lightning_record`), its bolts
//! spawned between action points (the advance, the bolt spawn and
//! the point generation), jagged by midpoint
//! displacement and written out as the
//! camera-facing ribbon the geometry output builds. The
//! record roles and the colour ramp (at most
//! 16 entries) are read here.
//!
//! Space: the endpoints are the action points' world positions
//! (the lightning animate passes them straight through) and the ribbon faces
//! the world eye, so the bolts are world space.
//!
//! The random stream is the clouds' (`MsvcRand`): a draw in `[0, 1)` is
//! [`MsvcRand::unit`], one in `[-1, 1)` twice that minus one.
//!
//! Not yet: the record's override positions (flags bits 0/1), the `0x2000`
//! colour halving. The per-source and per-target enable masks are
//! [`LightningSim::advance_gated`]'s: the map props' and the
//! agents' bolts, on the instance's kind-3 latch
//! (`super::clouds::CloudSims::point_enabled`), which a model with no cloud
//! file builds from its lightning files' lists ([`LightningFile::vis`]).

use eden_assets::animation::color_anim::ColorAnim;
use eden_assets::animation::vis::VisObjectLists;
use eden_assets::model::lightning_record::{
    EndpointRange, LIGHTNING_RANDOM_U, LightningRecord, LightningSource as SourceRecord,
};
use eden_particles::rng::{random_in_hemisphere, random_in_sphere};
use eden_particles::{EmitterTransform, MsvcRand, Range2f};

use super::clouds::{CloudLook, RAMP_RATE, WHITE, float_to_unsigned, lerp_colour, resample};

/// The colour ramp's most entries.
const RAMP_MAX: usize = 16;
/// `Advance` clamps a step to one second.
const MAX_STEP: f32 = 1.0;
/// The most bolts one source spawns in one advance: twice the 1000 a full
/// step makes at the shortest retail period (0.001 s).
const MAX_SPAWNS_PER_ADVANCE: usize = 2048;
/// The cap vertices' V, and the ribbon edges'.
const CAP_V: f32 = 0.5;
/// The ribbon's two edges' V.
const EDGE_V: [f32; 2] = [0.0, 1.0];
/// The displacement frame's reference axis (the geometry output).
const FRAME_UP: [f32; 3] = [0.0, 0.0, 1.0];
/// Endpoint shape 1 (0, and any value from 3, is the XY disc): a
/// hemisphere about the bolt's direction.
const SHAPE_HEMISPHERE: u32 = 1;
/// A sphere.
const SHAPE_SPHERE: u32 = 2;

type Vec3 = [f32; 3];

/// One model file's lightning records, each with its material's draw.
#[derive(Debug, Clone)]
pub struct LightningFile {
    /// The authored records.
    pub records: Vec<LightningRecord>,
    /// Per record, its material.
    pub looks: Vec<CloudLook>,
    /// The file's visibility-track object lists: a model with lightning and no
    /// cloud file gates its points on these.
    pub vis: VisObjectLists,
}

impl ModelLightning {
    /// Every lightning of `files`, with its colour ramp from the skeleton's
    /// `colours`.
    #[must_use]
    pub fn build_all(files: &[LightningFile], colours: &[ColorAnim]) -> Vec<Self> {
        files
            .iter()
            .flat_map(|file| file.records.iter().zip(&file.looks))
            .map(|(record, look)| Self::new(record.clone(), look.clone(), colours))
            .collect()
    }
}

/// One lightning of a model, ready to simulate and draw.
#[derive(Debug, Clone)]
pub struct ModelLightning {
    record: LightningRecord,
    /// RGBA per entry, and entries per second of age.
    ramp: Vec<[u8; 4]>,
    ramp_rate: f32,
    /// The material's draw.
    pub look: CloudLook,
}

impl ModelLightning {
    /// `record` with its material's `look` and colour ramp from the
    /// skeleton's `colours` (the geometry's lightning build).
    #[must_use]
    pub fn new(record: LightningRecord, look: CloudLook, colours: &[ColorAnim]) -> Self {
        let anim = look
            .ramp_id
            .and_then(|id| colours.iter().find(|c| c.id == id));
        let life = record.lifetime.1;
        let (ramp, ramp_rate) = match anim {
            Some(anim) if anim.colours.len() >= 2 => {
                let n = usize::try_from(float_to_unsigned(life * RAMP_RATE).saturating_add(1))
                    .unwrap_or(RAMP_MAX)
                    .min(RAMP_MAX);
                #[expect(clippy::cast_precision_loss, reason = "at most 16 entries")]
                let rate = n.saturating_sub(1) as f32 / life;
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
                    .map(|&t| t as f32 * eden_particles::clock::TICK_SECONDS)
                    .collect();
                (resample(&times, &keys, n, rate, lerp_colour), rate)
            }
            Some(anim) => (
                anim.colours
                    .first()
                    .map_or(vec![WHITE], |&[b, g, r, a]| vec![[r, g, b, a]]),
                0.0,
            ),
            None => (vec![WHITE], 0.0),
        };
        Self {
            record,
            ramp,
            ramp_rate,
            look,
        }
    }

    fn segments(&self) -> usize {
        usize::try_from(self.record.segments).unwrap_or(0)
    }
}

/// One live bolt.
#[derive(Debug, Clone)]
struct Bolt {
    src: Vec3,
    dst: Vec3,
    age: f32,
    life: f32,
    /// `segments + 2` offsets, both ends zero.
    offsets: Vec<[f32; 2]>,
    rand01: f32,
}

/// One lightning's state on one agent.
#[derive(Debug, Clone)]
pub struct LightningSim {
    bolts: Vec<Bolt>,
    /// Per source: seconds banked toward its next bolt.
    timers: Vec<f32>,
    /// Seconds to the next re-jitter.
    jitter_timer: f32,
    /// The U phase drawn at each re-jitter, `[-1, 1)`.
    global_rand: f32,
}

/// One vertex of a bolt's ribbon.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BoltVertex {
    /// World position.
    pub position: Vec3,
    /// RGBA.
    pub colour: [u8; 4],
    /// Texcoord.
    pub uv: [f32; 2],
}

impl LightningSim {
    /// A lightning with no bolts.
    #[must_use]
    pub fn new(model: &ModelLightning) -> Self {
        Self {
            bolts: Vec::new(),
            timers: vec![0.0; model.record.sources.len()],
            jitter_timer: 1.0 / model.record.jitter_hz,
            global_rand: 0.0,
        }
    }

    /// One frame of the lightning: age the bolts, re-jitter on the clock, then
    /// spawn from every source, highest first, each endpoint on its action
    /// point in `points`.
    pub fn advance(
        &mut self,
        model: &ModelLightning,
        dt: f32,
        points: &[EmitterTransform],
        rng: &mut MsvcRand,
    ) {
        self.advance_gated(model, dt, points, rng, &|_| true);
    }

    /// [`Self::advance`] under the lightning animate's enable masks:
    /// source `i`'s bit is set when its action
    /// point is `enabled`, the same for targets; a disabled source neither
    /// times nor spawns, and a bolt picks only an enabled target (the advance /
    /// the bolt spawn).
    pub fn advance_gated(
        &mut self,
        model: &ModelLightning,
        dt: f32,
        points: &[EmitterTransform],
        rng: &mut MsvcRand,
        enabled: &dyn Fn(u32) -> bool,
    ) {
        let targets: u32 = model
            .record
            .targets
            .iter()
            .enumerate()
            .take(32)
            .filter(|(_, t)| enabled(t.action_point))
            .fold(0, |mask, (i, _)| mask | (1 << i));
        let step = dt.min(MAX_STEP);
        for bolt in &mut self.bolts {
            bolt.age += step;
        }
        self.bolts.retain(|bolt| bolt.age <= bolt.life);
        let record = &model.record;
        self.jitter_timer -= step;
        if self.jitter_timer <= 0.0 && record.jitter_hz > 0.0 {
            self.jitter_timer = 1.0 / record.jitter_hz;
            self.global_rand = signed(rng);
            for bolt in &mut self.bolts {
                displace_all(&mut bolt.offsets, record, rng);
                bolt.rand01 = rng.unit();
            }
        }
        let at = |index: u32| {
            usize::try_from(index)
                .ok()
                .and_then(|i| points.get(i))
                .map(|frame| frame.translation())
        };
        for (i, source) in record.sources.iter().enumerate().rev() {
            if !enabled(source.action_point) {
                continue;
            }
            let Some(timer) = self.timers.get_mut(i) else {
                continue;
            };
            *timer += step;
            let Some(from) = at(source.action_point) else {
                continue;
            };
            let mut spawned = 0_usize;
            while source.period > 0.0 && *timer > source.period {
                if spawned >= MAX_SPAWNS_PER_ADVANCE {
                    // Drop the rest of the banked time rather than carry a
                    // backlog into the next frame.
                    *timer = 0.0;
                    break;
                }
                spawned = spawned.saturating_add(1);
                *timer -= source.period;
                if let Some(bolt) = spawn(model, source, (from, targets), &at, rng) {
                    self.bolts.push(bolt);
                }
            }
        }
    }

    /// The bolts' ribbons as triangles, facing `eye`
    /// (the geometry output).
    #[must_use]
    pub fn triangles(&self, model: &ModelLightning, eye: Vec3) -> Vec<BoltVertex> {
        let record = &model.record;
        let segments = model.segments();
        let mut out = Vec::new();
        for bolt in &self.bolts {
            let span = sub(bolt.dst, bolt.src);
            let len = dot(span, span).sqrt();
            let right = cross(sub(eye, bolt.src), scale(span, 1.0 / len));
            let right_len = dot(right, right).sqrt();
            if !(len > 0.0 && right_len > 0.0) {
                continue;
            }
            let axis = scale(span, 1.0 / len);
            let side = scale(right, record.half_width / right_len);
            let mut u0 = self.global_rand;
            if record.u_scroll_hz != 0.0 {
                u0 += (-bolt.age % (1.0 / record.u_scroll_hz)) * record.u_scroll_hz;
            }
            if record.flags & LIGHTNING_RANDOM_U != 0 {
                u0 += bolt.rand01;
            }
            let last = model.ramp.len().saturating_sub(1);
            let colour_at = usize::try_from(float_to_unsigned(bolt.age * model.ramp_rate))
                .unwrap_or(last)
                .min(last);
            let colour = model.ramp.get(colour_at).copied().unwrap_or(WHITE);
            let vertex = |position, uv| BoltVertex {
                position,
                colour,
                uv,
            };
            // Not normalised: a bolt along Z collapses its jag (the client's).
            let frame_c = cross(axis, FRAME_UP);
            let frame_b = cross(axis, frame_c);
            #[expect(clippy::cast_precision_loss, reason = "a segment count")]
            let step = 1.0 / (segments as f32 + 1.0);
            let du = len * step / record.u_tile;
            let (mut u_at, mut t_at) = (u0 + du, step);
            let mut pairs: Vec<[BoltVertex; 2]> = Vec::with_capacity(segments);
            for &[ox, oy] in bolt.offsets.iter().skip(1).take(segments) {
                let base = add(bolt.src, scale(axis, len * t_at));
                let jag = add(scale(frame_b, ox), scale(frame_c, oy));
                let at = add(base, scale(jag, len));
                pairs.push([
                    vertex(add(at, side), [u_at, EDGE_V[0]]),
                    vertex(sub(at, side), [u_at, EDGE_V[1]]),
                ]);
                u_at += du;
                t_at += step;
            }
            let cap_src = vertex(bolt.src, [u0, CAP_V]);
            let cap_dst = vertex(bolt.dst, [u_at, CAP_V]);
            let (Some(first), Some(end)) = (pairs.first(), pairs.last()) else {
                continue;
            };
            out.extend([cap_src, first[0], first[1]]);
            for pair in pairs.windows(2) {
                if let [[a0, b0], [a1, b1]] = pair {
                    out.extend([*a0, *b0, *a1, *a1, *b0, *b1]);
                }
            }
            out.extend([end[0], end[1], cap_dst]);
        }
        out
    }
}

/// The bolt spawn: a random target of `source`'s mask, both ends generated
/// about their points, a lifetime, fresh offsets.
fn spawn(
    model: &ModelLightning,
    source: &SourceRecord,
    (from, enabled_targets): (Vec3, u32),
    at: &impl Fn(u32) -> Option<Vec3>,
    rng: &mut MsvcRand,
) -> Option<Bolt> {
    let record = &model.record;
    let count = u32::try_from(record.targets.len()).ok()?;
    let mut bits = source.target_mask & count_mask(count) & enabled_targets;
    let set = bits.count_ones();
    if set == 0 {
        return None;
    }
    for _ in 0..rng.next().checked_rem(set)? {
        bits &= bits.wrapping_sub(1);
    }
    let index = bits.trailing_zeros();
    let target = record.targets.get(usize::try_from(index).ok()?)?;
    let to = at(target.action_point)?;
    let delta = sub(to, from);
    let dst = generate(to, target.shape, target.range, scale(delta, -1.0), rng);
    let (lo, hi) = record.lifetime;
    let span = hi - lo;
    let life = if span == 0.0 {
        lo
    } else {
        lo + span * rng.unit()
    };
    let src = generate(from, source.shape, source.range, delta, rng);
    let mut offsets = vec![[0.0; 2]; model.segments().saturating_add(2)];
    displace_all(&mut offsets, record, rng);
    Some(Bolt {
        src,
        dst,
        age: 0.0,
        life,
        offsets,
        rand01: rng.unit(),
    })
}

/// The low `count` bits.
fn count_mask(count: u32) -> u32 {
    u32::MAX.checked_shl(count).map_or(u32::MAX, |high| !high)
}

/// The point generation: `at` spread by `shape` over `range`, about `dir`.
fn generate(at: Vec3, shape: u32, range: EndpointRange, dir: Vec3, rng: &mut MsvcRand) -> Vec3 {
    let spread = Range2f {
        min: range.min,
        range: range.span,
    };
    let offset = match shape {
        SHAPE_HEMISPHERE => random_in_hemisphere(rng, spread, dir),
        SHAPE_SPHERE => random_in_sphere(rng, spread),
        _ => {
            let theta = rng.unit() * std::f32::consts::PI * 2.0;
            let r = if range.span == 0.0 {
                range.min
            } else {
                range.min + range.span * rng.unit()
            };
            [theta.cos() * r, theta.sin() * r, 0.0]
        }
    };
    add(at, offset)
}

/// Both ends zeroed, the inside displaced (the advance's re-jitter and
/// the bolt spawn).
fn displace_all(offsets: &mut [[f32; 2]], record: &LightningRecord, rng: &mut MsvcRand) {
    let last = offsets.len().saturating_sub(1);
    if let Some(first) = offsets.first_mut() {
        *first = [0.0; 2];
    }
    if let Some(end) = offsets.get_mut(last) {
        *end = [0.0; 2];
    }
    displace(offsets, (0, last), record, rng);
}

/// The offset displacement `(lo, hi)`: the midpoint of each span moved by
/// `amplitude * n / segments` in `[-1, 1)` on both axes (x drawn first),
/// low half first.
fn displace(
    offsets: &mut [[f32; 2]],
    (mut lo, hi): (usize, usize),
    record: &LightningRecord,
    rng: &mut MsvcRand,
) {
    while hi.saturating_sub(lo) > 1 {
        let n = hi.saturating_sub(lo);
        let (r0, r1) = (signed(rng), signed(rng));
        let mid = lo.saturating_add(n >> 1);
        #[expect(clippy::cast_precision_loss, reason = "a segment count")]
        let falloff = n as f32 / record.segments as f32;
        let (Some(&[lx, ly]), Some(&[hx, hy])) = (offsets.get(lo), offsets.get(hi)) else {
            return;
        };
        if let Some(m) = offsets.get_mut(mid) {
            *m = [
                f32::midpoint(lx, hx) + record.amplitude * falloff * r0,
                f32::midpoint(ly, hy) + record.amplitude * falloff * r1,
            ];
        }
        displace(offsets, (lo, mid), record, rng);
        lo = mid;
    }
}

/// `rand * 2^-30 - 1`: `[-1, 1)`.
fn signed(rng: &mut MsvcRand) -> f32 {
    rng.unit() * 2.0 - 1.0
}

fn add(a: Vec3, b: Vec3) -> Vec3 {
    let ([ax, ay, az], [bx, by, bz]) = (a, b);
    [ax + bx, ay + by, az + bz]
}

fn sub(a: Vec3, b: Vec3) -> Vec3 {
    let ([ax, ay, az], [bx, by, bz]) = (a, b);
    [ax - bx, ay - by, az - bz]
}

fn scale(a: Vec3, s: f32) -> Vec3 {
    a.map(|v| v * s)
}

fn dot(a: Vec3, b: Vec3) -> f32 {
    let ([ax, ay, az], [bx, by, bz]) = (a, b);
    ax * bx + ay * by + az * bz
}

fn cross(a: Vec3, b: Vec3) -> Vec3 {
    let ([ax, ay, az], [bx, by, bz]) = (a, b);
    [ay * bz - az * by, az * bx - ax * bz, ax * by - ay * bx]
}

#[cfg(test)]
mod tests;
