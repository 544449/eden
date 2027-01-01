//! Eden's listener reverb: one shared bus that the room sends of the
//! positional voices feed, shaped by the listener reverb in force
//! (`crate::reverb`), mixed into the output.
//!
//! **OURS**: the client hands its listener to the sound driver's EAX 4 /
//! EFX reverb, an effect Eden cannot call. This is Eden's own reverb, built
//! from the same parameters with the client's fixed device values
//! ([`ENVIRONMENT_SIZE_M`], [`HF_REFERENCE_HZ`], [`LF_REFERENCE_HZ`]):
//!
//! - **Input**: the summed room sends (mono), shaped by the room's LF and HF
//!   levels (a shelf at each reference), into a pre-delay line.
//! - **Early reflections**: four taps from `ReflectionsDelay` on, spread over
//!   a few milliseconds by the environment size, two to each side, at the
//!   `Reflections` level.
//! - **Late reverb**: read at `ReflectionsDelay + ReverbDelay`, through two
//!   all-pass diffusers (`EnvironmentDiffusion`) into a four-line feedback
//!   delay network (a Householder mix). Each line's loop gain decays
//!   60 dB in `DecayTime`, its highs in `DecayTime × DecayHFRatio` (a shelf
//!   at the HF reference in the loop); lines 0 and 2 go left, 1 and 3 right,
//!   at the `Reverb` level.
//! - **Output**: early plus late at the `Room` level.
//!
//! **The traced sound's room** (`crate::acoustics`) brings its own early
//! reflections, [`TAPS_MS`] after the sound with a gain to each side; they
//! stand in for the four.
//!
//! **No click on a change**: every gain, loop gain and delay moves toward its
//! new target a little each sample ([`GAIN_SMOOTHING`], [`DELAY_SLEW`]); the
//! line lengths never change. **Silent when off**: once the room level and
//! its smoothed value are 0 the bus is bypassed (its lines cleared, nothing
//! computed) and returns exact zeros, so EAX off is the dry mix as before.
//! **Real time**: every buffer is made in [`ReverbDsp::new`]; processing
//! allocates nothing. Not reproduced: echo, modulation, air absorption, the
//! room rolloff and the pans (see `crate::reverb`'s module docs for the
//! listener itself).

use eden_assets::sound::reverb::Reverb;

use crate::mixer::MIN_MILLIBELS;

/// The environment size the client's device sets, metres.
pub const ENVIRONMENT_SIZE_M: f32 = 7.5;
/// The HF reference the client's device sets, Hz.
pub const HF_REFERENCE_HZ: f32 = 5000.0;
/// The LF reference the client's device sets, Hz.
pub const LF_REFERENCE_HZ: f32 = 250.0;

/// The late lines' lengths at 48 kHz for [`ENVIRONMENT_SIZE_M`] (mutually
/// prime, 30 to 52 ms).
const LINE_SAMPLES_48K: [f32; 4] = [1453.0, 1789.0, 2111.0, 2503.0];
/// The diffusers' lengths at 48 kHz.
const DIFFUSER_SAMPLES_48K: [f32; 2] = [229.0, 83.0];
/// The early taps' offsets past `ReflectionsDelay`, seconds.
const EARLY_TAPS_S: [f32; 4] = [0.0, 0.0043, 0.0089, 0.0132];
/// When a traced room's reflections arrive, ms after the sound. The times are
/// fixed and only the gains move, so a walk bends no pitch.
pub const TAPS_MS: [f32; 12] = [
    4.0, 7.0, 11.0, 16.0, 22.0, 29.0, 37.0, 46.0, 56.0, 67.0, 79.0, 92.0,
];
/// Each of [`TAPS_MS`]' gains, left and right.
pub type Taps = [[f32; 2]; TAPS_MS.len()];

/// The longest pre-delay: reflections (0.3 s) + reverb (1 s) + the taps.
const MAX_PREDELAY_S: f32 = 1.35;
/// The diffusers' all-pass gain at full diffusion.
const DIFFUSER_GAIN: f32 = 0.7;
/// The late level's scale, Eden's calibration (four lines summed per side).
const LATE_SCALE: f32 = 0.25;
/// The early level's scale (two taps per side).
const EARLY_SCALE: f32 = 0.5;
/// Per-sample smoothing of every gain toward its target (~40 ms at 48 kHz).
pub const GAIN_SMOOTHING: f32 = 1.0 / 2048.0;
/// The most a delay moves per sample, in samples (a glide, never a jump).
pub const DELAY_SLEW: f32 = 0.05;
/// Below this the room level counts as off.
const OFF_GAIN: f32 = 1.0e-5;

/// The bus's parameters, linear, from a listener ([`ReverbParams::from_listener`]).
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct ReverbParams {
    /// `Room`.
    pub room: f32,
    /// `RoomHF`.
    pub room_hf: f32,
    /// `RoomLF`.
    pub room_lf: f32,
    /// `DecayTime`, s.
    pub decay_time: f32,
    /// `DecayHFRatio`.
    pub decay_hf_ratio: f32,
    /// `Reflections`.
    pub reflections: f32,
    /// `ReflectionsDelay`, s.
    pub reflections_delay: f32,
    /// `Reverb`.
    pub reverb: f32,
    /// `ReverbDelay`, s.
    pub reverb_delay: f32,
    /// `EnvironmentDiffusion`.
    pub diffusion: f32,
    /// A traced room's reflections; the four of `reflections` without.
    pub taps: Option<Taps>,
}

impl ReverbParams {
    /// The bus off: no room.
    pub const OFF: Self = Self {
        room: 0.0,
        room_hf: 1.0,
        room_lf: 1.0,
        decay_time: 1.0,
        decay_hf_ratio: 1.0,
        reflections: 0.0,
        reflections_delay: 0.0,
        reverb: 0.0,
        reverb_delay: 0.0,
        diffusion: 0.0,
        taps: None,
    };

    /// `listener`'s millibels as gains, its times clamped as the client's
    /// listener clamp does (a room at -10000 mB is off).
    #[must_use]
    pub fn from_listener(listener: &Reverb) -> Self {
        let r = listener.clamped();
        // Reflections reach +1000 and reverb +2000 mB: gains above 1.
        #[expect(clippy::cast_precision_loss, reason = "mB in -10000..=2000")]
        let gain = |mb: i32| {
            if mb <= MIN_MILLIBELS {
                0.0
            } else {
                10_f32.powf(mb as f32 / 2000.0)
            }
        };
        Self {
            room: gain(r.room),
            room_hf: gain(r.room_hf),
            room_lf: gain(r.room_lf),
            decay_time: r.decay_time,
            decay_hf_ratio: r.decay_hf_ratio,
            reflections: gain(r.reflections),
            reflections_delay: r.reflections_delay,
            reverb: gain(r.reverb),
            reverb_delay: r.reverb_delay,
            diffusion: r.diffusion,
            taps: None,
        }
    }
}

/// A delay line read at any (fractional) delay.
struct Delay {
    buf: Box<[f32]>,
    /// Where the next sample goes.
    pos: usize,
}

impl Delay {
    fn new(len: usize) -> Self {
        Self {
            buf: vec![0.0; len.max(4)].into_boxed_slice(),
            pos: 0,
        }
    }

    fn write(&mut self, x: f32) {
        if let Some(s) = self.buf.get_mut(self.pos) {
            *s = x;
        }
        self.pos = advance(self.pos, self.buf.len());
    }

    /// The sample `delay` samples back (1 = the last written), interpolated.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        clippy::arithmetic_side_effects,
        reason = "a delay clamped into the buffer (len >= 4, pos < len)"
    )]
    fn read(&self, delay: f32) -> f32 {
        let len = self.buf.len();
        let d = delay.clamp(1.0, (len - 2) as f32);
        let whole = d.floor();
        let t = d - whole;
        let k = whole as usize;
        let at = |k: usize| {
            self.buf
                .get((self.pos + len - k) % len)
                .copied()
                .unwrap_or(0.0)
        };
        at(k) + (at(k + 1) - at(k)) * t
    }

    fn clear(&mut self) {
        self.buf.fill(0.0);
        self.pos = 0;
    }
}

/// The ring position after `pos` in a buffer of `len`: wraps to 0.
fn advance(pos: usize, len: usize) -> usize {
    let next = pos.saturating_add(1);
    if next >= len { 0 } else { next }
}

/// A fixed delay of its buffer's length (a late line, a diffuser).
struct Ring {
    buf: Box<[f32]>,
    pos: usize,
}

impl Ring {
    fn new(len: usize) -> Self {
        Self {
            buf: vec![0.0; len.max(1)].into_boxed_slice(),
            pos: 0,
        }
    }

    /// The sample written `len` samples ago, replaced by `x`.
    fn swap(&mut self, x: f32) -> f32 {
        let out = self
            .buf
            .get_mut(self.pos)
            .map_or(0.0, |s| std::mem::replace(s, x));
        self.pos = advance(self.pos, self.buf.len());
        out
    }

    fn peek(&self) -> f32 {
        self.buf.get(self.pos).copied().unwrap_or(0.0)
    }

    fn clear(&mut self) {
        self.buf.fill(0.0);
        self.pos = 0;
    }
}

/// A one-pole low-pass's coefficient for `hz` at `rate`.
fn one_pole(hz: f32, rate: f32) -> f32 {
    (1.0 - (-std::f32::consts::TAU * hz / rate).exp()).clamp(0.0, 1.0)
}

/// The smoothed values the bus runs on.
#[derive(Clone, Copy, Debug)]
struct Live {
    room: f32,
    room_hf: f32,
    room_lf: f32,
    reflections: f32,
    reverb: f32,
    diffusion: f32,
    taps: Taps,
    /// Each line's loop gain, low and high.
    loop_lo: [f32; 4],
    loop_hi: [f32; 4],
    /// The early and late read points, samples.
    early: f32,
    late: f32,
}

/// The shared reverb bus. See the module docs.
pub struct ReverbDsp {
    rate: f32,
    target: Live,
    live: Live,
    predelay: Delay,
    lines: [Ring; 4],
    line_lp: [f32; 4],
    line_len: [f32; 4],
    diffusers: [Ring; 2],
    in_lp_lf: f32,
    in_lp_hf: f32,
    a_lf: f32,
    a_hf: f32,
    early_taps: [f32; 4],
    /// [`TAPS_MS`] in samples, and whether any of their gains is up.
    taps_at: [f32; TAPS_MS.len()],
    tapped: bool,
    bypassed: bool,
}

impl std::fmt::Debug for ReverbDsp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReverbDsp")
            .field("rate", &self.rate)
            .field("bypassed", &self.bypassed)
            .finish_non_exhaustive()
    }
}

impl ReverbDsp {
    /// The bus at `rate` Hz, off. Every buffer it will use is made here.
    #[must_use]
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        reason = "buffer lengths from a sample rate"
    )]
    pub fn new(rate: u32) -> Self {
        let rate = rate.clamp(8_000, 192_000) as f32;
        let scale = rate / 48_000.0;
        let line_len = LINE_SAMPLES_48K.map(|n| (n * scale).round().max(1.0));
        let off = Live {
            room: 0.0,
            room_hf: 1.0,
            room_lf: 1.0,
            reflections: 0.0,
            reverb: 0.0,
            diffusion: 0.0,
            taps: Taps::default(),
            loop_lo: [0.0; 4],
            loop_hi: [0.0; 4],
            early: 1.0,
            late: 1.0,
        };
        Self {
            rate,
            target: off,
            live: off,
            predelay: Delay::new(((MAX_PREDELAY_S * rate) as usize).saturating_add(4)),
            lines: line_len.map(|n| Ring::new(n as usize)),
            line_lp: [0.0; 4],
            line_len,
            diffusers: DIFFUSER_SAMPLES_48K.map(|n| Ring::new((n * scale).round() as usize)),
            in_lp_lf: 0.0,
            in_lp_hf: 0.0,
            a_lf: one_pole(LF_REFERENCE_HZ, rate),
            a_hf: one_pole(HF_REFERENCE_HZ, rate),
            early_taps: EARLY_TAPS_S.map(|s| s * rate * ENVIRONMENT_SIZE_M / 7.5),
            taps_at: TAPS_MS.map(|ms| ms * 0.001 * rate + 1.0),
            tapped: false,
            bypassed: true,
        }
    }

    /// New parameters: the bus moves toward them sample by sample.
    pub fn set(&mut self, p: &ReverbParams) {
        let decay = p.decay_time.max(0.1);
        let hf = p.decay_hf_ratio.max(0.1);
        let rate = self.rate;
        // 60 dB down in `t60` seconds: `10^(-3 · len / (rate · t60))` a pass.
        let loop_gain = |len: f32, t60: f32| 10_f32.powf(-3.0 * len / (rate * t60)).min(0.9999);
        self.target = Live {
            room: p.room.max(0.0),
            room_hf: p.room_hf,
            room_lf: p.room_lf,
            reflections: if p.taps.is_some() { 0.0 } else { p.reflections },
            taps: p.taps.unwrap_or_default(),
            reverb: p.reverb,
            diffusion: p.diffusion.clamp(0.0, 1.0) * DIFFUSER_GAIN,
            loop_lo: self.line_len.map(|n| loop_gain(n, decay)),
            loop_hi: self.line_len.map(|n| loop_gain(n, decay * hf)),
            early: p.reflections_delay.max(0.0) * self.rate + 1.0,
            late: (p.reflections_delay + p.reverb_delay).max(0.0) * self.rate + 1.0,
        };
        self.tapped |= p.taps.is_some();
        if self.bypassed && self.target.room > OFF_GAIN {
            // Waking: the read points start where they are going.
            self.bypassed = false;
            self.live = Live {
                room: 0.0,
                ..self.target
            };
        }
    }

    /// Whether the bus is off and computing nothing.
    #[must_use]
    pub const fn is_bypassed(&self) -> bool {
        self.bypassed
    }

    /// One frame: `input` (the summed room sends) in, the wet stereo out.
    #[expect(
        clippy::many_single_char_names,
        reason = "signal-flow names: the input, taps and outputs"
    )]
    pub fn process(&mut self, input: f32) -> (f32, f32) {
        if self.bypassed {
            return (0.0, 0.0);
        }
        self.step_live();
        if self.target.room <= OFF_GAIN && self.live.room <= OFF_GAIN {
            self.sleep();
            return (0.0, 0.0);
        }
        let l = &self.live;
        // The room's LF and HF levels: a shelf at each reference.
        self.in_lp_lf += self.a_lf * (input - self.in_lp_lf);
        let x = self.in_lp_lf * l.room_lf + (input - self.in_lp_lf);
        self.in_lp_hf += self.a_hf * (x - self.in_lp_hf);
        let x = self.in_lp_hf + (x - self.in_lp_hf) * l.room_hf;
        self.predelay.write(x);
        // Early reflections: two taps each side.
        let mut early = [0.0_f32; 4];
        for (e, tap) in early.iter_mut().zip(self.early_taps) {
            *e = self.predelay.read(l.early + tap);
        }
        let [e0, e1, e2, e3] = early;
        let mut early_l = (e0 + e2) * EARLY_SCALE * l.reflections;
        let mut early_r = (e1 + e3) * EARLY_SCALE * l.reflections;
        if self.tapped {
            for (&at, [left, right]) in self.taps_at.iter().zip(l.taps) {
                let x = self.predelay.read(at);
                early_l += x * left;
                early_r += x * right;
            }
        }
        // Late: diffused, into the four lines.
        let mut d = self.predelay.read(l.late);
        for ap in &mut self.diffusers {
            let v = ap.peek();
            let w = d + l.diffusion * v;
            let _ = ap.swap(w);
            d = v - l.diffusion * w;
        }
        let mut outs = [0.0_f32; 4];
        for (o, line) in outs.iter_mut().zip(&self.lines) {
            *o = line.peek();
        }
        let [o0, o1, o2, o3] = outs;
        // Each line's loop gain: its lows at `lo`, its highs at `hi`.
        let mut damped = [0.0_f32; 4];
        for ((((out, o), lp), lo), hi) in damped
            .iter_mut()
            .zip(outs)
            .zip(&mut self.line_lp)
            .zip(l.loop_lo)
            .zip(l.loop_hi)
        {
            *lp += self.a_hf * (o - *lp);
            *out = lo * *lp + hi * (o - *lp);
        }
        // The Householder mix (each line less half the sum of all), the
        // diffused input added with alternating signs.
        let half_sum = 0.5 * damped.iter().sum::<f32>();
        for ((line, v), sign) in self
            .lines
            .iter_mut()
            .zip(damped)
            .zip([1.0, -1.0, 1.0, -1.0])
        {
            let _ = line.swap(v - half_sum + sign * d);
        }
        let late_l = (o0 + o2) * LATE_SCALE * l.reverb;
        let late_r = (o1 + o3) * LATE_SCALE * l.reverb;
        let room = l.room;
        ((early_l + late_l) * room, (early_r + late_r) * room)
    }

    /// Every live value one sample nearer its target.
    fn step_live(&mut self) {
        let t = self.target;
        let l = &mut self.live;
        let ease = |cur: &mut f32, to: f32| *cur += (to - *cur) * GAIN_SMOOTHING;
        ease(&mut l.room, t.room);
        ease(&mut l.room_hf, t.room_hf);
        ease(&mut l.room_lf, t.room_lf);
        ease(&mut l.reflections, t.reflections);
        ease(&mut l.reverb, t.reverb);
        ease(&mut l.diffusion, t.diffusion);
        if self.tapped {
            for (cur, to) in l.taps.iter_mut().flatten().zip(t.taps.iter().flatten()) {
                ease(cur, *to);
            }
        }
        for (cur, to) in l.loop_lo.iter_mut().zip(t.loop_lo) {
            ease(cur, to);
        }
        for (cur, to) in l.loop_hi.iter_mut().zip(t.loop_hi) {
            ease(cur, to);
        }
        let slew = |cur: &mut f32, to: f32| *cur += (to - *cur).clamp(-DELAY_SLEW, DELAY_SLEW);
        slew(&mut l.early, t.early);
        slew(&mut l.late, t.late);
    }

    /// Off: the lines cleared once, nothing computed until a room again.
    fn sleep(&mut self) {
        self.bypassed = true;
        self.tapped = false;
        self.live.room = 0.0;
        self.predelay.clear();
        for line in &mut self.lines {
            line.clear();
        }
        for ap in &mut self.diffusers {
            ap.clear();
        }
        self.line_lp = [0.0; 4];
        self.in_lp_lf = 0.0;
        self.in_lp_hf = 0.0;
    }
}

/// The bus's response to one unit click at `rate` once `listener` is in
/// force (after half a second of settling), `seconds` long, stereo.
#[must_use]
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "a sample count"
)]
pub fn impulse_response(listener: &ReverbParams, rate: u32, seconds: f32) -> Vec<(f32, f32)> {
    let mut dsp = ReverbDsp::new(rate);
    dsp.set(listener);
    for _ in 0..rate >> 1 {
        let _ = dsp.process(0.0);
    }
    let n = (seconds.max(0.0) * rate as f32) as usize;
    (0..n)
        .map(|i| dsp.process(if i == 0 { 1.0 } else { 0.0 }))
        .collect()
}

/// A response's RT60, seconds, by backward integration of its energy: the
/// -5 to -25 dB slope, ×3. `None` for a silent response.
#[must_use]
#[expect(clippy::cast_precision_loss, reason = "a sample count")]
pub fn rt60(response: &[(f32, f32)], rate: f32) -> Option<f32> {
    let mut tail: Vec<f64> = response
        .iter()
        .map(|(l, r)| f64::from(l * l + r * r))
        .collect();
    let mut acc = 0.0;
    for t in tail.iter_mut().rev() {
        acc += *t;
        *t = acc;
    }
    let total = *tail.first()?;
    if total <= 0.0 {
        return None;
    }
    let at = |level: f64| {
        tail.iter()
            .position(|&e| 10.0 * (e / total).log10() <= level)
    };
    let (a, b) = (at(-5.0)?, at(-25.0)?);
    Some(b.saturating_sub(a) as f32 / rate * 3.0)
}

#[cfg(test)]
mod tests;
