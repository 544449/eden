//! Eden's mixer on the audio thread: **one** rodio `Source` that sums every
//! voice (rodio is output and decoding only; no `Player`,
//! no `SpatialPlayer`, no rodio mixer for game voices).
//!
//! # Real-time rules, and how each is kept
//!
//! - **No allocation, no deallocation.** The voice table and the active list
//!   are fixed boxes made on the game thread ([`MAX_SLOTS`] entries). A
//!   voice's input (a shared decoded buffer, or a stream ring) moves in with
//!   its [`Command::Play`] and moves back out in an [`Ended`] message, so the
//!   last reference is always dropped on the game thread.
//! - **No locks.** Commands arrive and endings leave over two `rtrb` SPSC
//!   rings, polled every [`COMMAND_INTERVAL`] output frames.
//! - **No MP3 decode.** A streaming voice reads PCM a decode worker has
//!   already written into its own `rtrb` ring (`crate::stream_worker`, the
//!   client's stream task). An empty ring is an underrun:
//!   the voice holds its position and plays silence until data arrives.
//!
//! # What the mix computes
//!
//! Per voice: linear-interpolation resampling from `rate × pitch` to the
//! output rate, then a left and right gain. The gains are computed on the game
//! thread (bus, master, duck, category, envelopes, focus, 3-D distance and
//! pan; `crate::engine`, `crate::mixer`, `crate::listener`) and smoothed here
//! per frame so a change never clicks. A stop ramps the gains to zero over a
//! few milliseconds before the voice ends. Each voice also sends a mono copy
//! (its gain times its room send, smoothed the same way) into **one** reverb
//! bus (`crate::reverb_dsp`), whose wet output joins the sum. The sum is
//! clamped to `-1..1`.
//!
//! **OURS** (no client counterpart): the interpolation, the smoothing and the
//! de-click ramp. The client hands each voice to OpenAL / `DirectSound`.

use std::num::NonZero;
use std::sync::Arc;
use std::time::Duration;

use rodio::{ChannelCount, SampleRate, Source};
use rtrb::{Consumer, Producer};

/// Slots beyond the engine's voice cap, for stopped voices still ramping
/// out: at the cap the engine stops one voice to start another, and the
/// stopped one keeps its slot until its ramp has ended.
pub(crate) const RAMP_OUT_SLOTS: usize = 64;

/// Voices the mixer holds, Eden's own size: Eden's live-voice cap
/// ([`crate::engine::MAX_VOICES`]) plus [`RAMP_OUT_SLOTS`].
pub(crate) const MAX_SLOTS: usize = crate::engine::MAX_VOICES + RAMP_OUT_SLOTS;

/// Output frames between two polls of the command ring.
pub(crate) const COMMAND_INTERVAL: u32 = 64;

/// Per-frame smoothing toward a target gain (~5 ms at 48 kHz).
const GAIN_SMOOTHING: f32 = 1.0 / 256.0;

/// A stopping voice ends once both gains are below this.
const SILENT_GAIN: f32 = 1.0e-4;

/// What a voice reads.
pub(crate) enum SlotInput {
    /// Interleaved decoded samples, shared with the cache.
    Pcm(Arc<[f32]>),
    /// A ring a decode worker fills; abandoned by the worker at the end of
    /// the stream.
    Stream(Consumer<f32>),
}

/// Game thread → mixer.
pub(crate) enum Command {
    /// Start a voice in `slot`.
    Play {
        slot: u16,
        input: SlotInput,
        channels: u16,
        rate: u32,
        pitch: f32,
        looping: bool,
        left: f32,
        right: f32,
        /// The voice's low-pass cutoff, Hz (`crate::filter`).
        lowpass_hz: Option<f32>,
    },
    /// New target gains.
    Gain { slot: u16, left: f32, right: f32 },
    /// New frequency scale.
    Pitch { slot: u16, pitch: f32 },
    /// Ramp out and end.
    Stop { slot: u16 },
    /// The voice's occlusion muffle, low and high gains
    /// (`crate::occlusion::Shelf`).
    Occlusion { slot: u16, lf: f32, hf: f32 },
    /// What the air takes from the voice at 4 kHz, dB (`crate::filter::Air`).
    Air { slot: u16, loss_db: f32 },
    /// The voice's send into the reverb bus, a gain (`crate::reverb_dsp`).
    RoomSend { slot: u16, gain: f32 },
    /// The listener reverb in force.
    Listener(crate::reverb_dsp::ReverbParams),
}

/// Mixer → game thread: a voice ended; its input comes home to be dropped.
pub(crate) struct Ended {
    pub(crate) slot: u16,
    pub(crate) input: SlotInput,
}

/// One input frame read.
enum Read {
    Frame(f32, f32),
    Underrun,
    End,
}

/// One voice.
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent per-voice flags read on the audio thread"
)]
struct Slot {
    input: Option<SlotInput>,
    channels: u16,
    rate: u32,
    step: f64,
    looping: bool,
    /// PCM: the frame position.
    pos: f64,
    /// Stream: the interpolation pair and the fraction between them.
    a: (f32, f32),
    b: (f32, f32),
    frac: f64,
    primed: bool,
    end_pending: bool,
    gl: f32,
    gr: f32,
    tl: f32,
    tr: f32,
    stopping: bool,
    /// The reverb send gain, smoothed, and its target.
    gs: f32,
    ts: f32,
    /// The voice's low-pass, at the output rate.
    lowpass: Option<crate::filter::LowPass>,
    /// The occlusion muffle, from the voice's first occlusion on.
    shelf: Option<crate::occlusion::Shelf>,
    /// The air in between, from the voice's first loss on.
    air: Option<crate::filter::Air>,
}

impl Slot {
    const fn empty() -> Self {
        Self {
            input: None,
            channels: 1,
            rate: 1,
            step: 1.0,
            looping: false,
            pos: 0.0,
            a: (0.0, 0.0),
            b: (0.0, 0.0),
            frac: 0.0,
            primed: false,
            end_pending: false,
            gl: 0.0,
            gr: 0.0,
            tl: 0.0,
            tr: 0.0,
            stopping: false,
            gs: 0.0,
            ts: 0.0,
            lowpass: None,
            shelf: None,
            air: None,
        }
    }

    fn set_step(&mut self, pitch: f32, out_rate: u32) {
        let pitch = if pitch.is_finite() && pitch > 0.0 {
            pitch
        } else {
            1.0
        };
        self.step = f64::from(self.rate) * f64::from(pitch) / f64::from(out_rate.max(1));
    }

    /// One output frame and the voice's (mono) reverb send, or `None` when
    /// the voice has ended.
    fn next_frame(&mut self) -> Option<(f32, f32, f32)> {
        let (l, r) = match self.input.as_mut()? {
            SlotInput::Pcm(data) => {
                pcm_frame(data, self.channels, &mut self.pos, self.step, self.looping)?
            }
            SlotInput::Stream(_) => self.stream_frame()?,
        };
        let (l, r) = match self.lowpass.as_mut() {
            Some(filter) => filter.process((l, r)),
            None => (l, r),
        };
        let (l, r) = match self.shelf.as_mut() {
            Some(s) => s.process((l, r)),
            None => (l, r),
        };
        let (l, r) = match self.air.as_mut() {
            Some(air) => air.process((l, r)),
            None => (l, r),
        };
        self.gl += (self.tl - self.gl) * GAIN_SMOOTHING;
        self.gr += (self.tr - self.gr) * GAIN_SMOOTHING;
        self.gs += (self.ts - self.gs) * GAIN_SMOOTHING;
        if self.stopping && self.gl < SILENT_GAIN && self.gr < SILENT_GAIN && self.gs < SILENT_GAIN
        {
            return None;
        }
        Some((l * self.gl, r * self.gr, f32::midpoint(l, r) * self.gs))
    }

    fn read(&mut self) -> Read {
        let channels = usize::from(self.channels.clamp(1, 2));
        let Some(SlotInput::Stream(ring)) = self.input.as_mut() else {
            return Read::End;
        };
        if ring.slots() < channels {
            return if ring.is_abandoned() {
                Read::End
            } else {
                Read::Underrun
            };
        }
        let l = ring.pop().unwrap_or(0.0);
        let r = if channels == 2 {
            ring.pop().unwrap_or(l)
        } else {
            l
        };
        Read::Frame(l, r)
    }

    fn stream_frame(&mut self) -> Option<(f32, f32)> {
        if !self.primed {
            match self.read() {
                Read::Frame(l, r) => self.a = (l, r),
                Read::Underrun => return Some((0.0, 0.0)),
                Read::End => return None,
            }
            self.b = match self.read() {
                Read::Frame(l, r) => (l, r),
                Read::Underrun | Read::End => self.a,
            };
            self.primed = true;
            self.frac = 0.0;
        }
        #[expect(clippy::cast_possible_truncation, reason = "a fraction in 0..1")]
        let t = self.frac as f32;
        let out = (
            self.a.0 + (self.b.0 - self.a.0) * t,
            self.a.1 + (self.b.1 - self.a.1) * t,
        );
        self.frac += self.step;
        while self.frac >= 1.0 {
            match self.read() {
                Read::Frame(l, r) => {
                    self.a = self.b;
                    self.b = (l, r);
                    self.frac -= 1.0;
                }
                Read::Underrun => {
                    // Hold here until the worker catches up.
                    self.frac = self.frac.min(1.0 - f64::EPSILON);
                    break;
                }
                Read::End => {
                    if self.end_pending {
                        return None;
                    }
                    self.end_pending = true;
                    self.a = self.b;
                    self.frac -= 1.0;
                }
            }
        }
        Some(out)
    }
}

/// One PCM frame at `pos`, interpolated, then `pos` advanced.
fn pcm_frame(
    data: &[f32],
    channels: u16,
    pos: &mut f64,
    step: f64,
    looping: bool,
) -> Option<(f32, f32)> {
    let ch = usize::from(channels.clamp(1, 2));
    let frames = data.len().checked_div(ch).unwrap_or(0);
    if frames == 0 {
        return None;
    }
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "pos is a non-negative frame index below `frames`"
    )]
    let i = *pos as usize;
    if i >= frames {
        return None;
    }
    #[expect(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        reason = "a frame index; the fraction in [0, 1) fits f32"
    )]
    let t = (*pos - i as f64) as f32;
    // `i < frames`, so neither this nor the frame offsets below can overflow.
    let after = i.saturating_add(1);
    let next = if after < frames {
        after
    } else if looping {
        0
    } else {
        i
    };
    let frame = |k: usize| {
        let at = k.saturating_mul(ch);
        let l = data.get(at).copied().unwrap_or(0.0);
        let r = if ch == 2 {
            data.get(at.saturating_add(1)).copied().unwrap_or(l)
        } else {
            l
        };
        (l, r)
    };
    let (l0, r0) = frame(i);
    let (l1, r1) = frame(next);
    *pos += step;
    #[expect(clippy::cast_precision_loss, reason = "a frame count")]
    let len = frames as f64;
    if looping {
        while *pos >= len {
            *pos -= len;
        }
    }
    Some((l0 + (l1 - l0) * t, r0 + (r1 - r0) * t))
}

/// The mixer source. See the module docs.
pub(crate) struct MixSource {
    commands: Consumer<Command>,
    ended: Producer<Ended>,
    slots: Box<[Slot]>,
    active: Box<[u16]>,
    active_len: usize,
    out_rate: u32,
    /// The one reverb bus every send feeds.
    reverb: crate::reverb_dsp::ReverbDsp,
    right: f32,
    have_right: bool,
    until_commands: u32,
}

impl MixSource {
    /// Built on the game thread: every allocation the mixer will ever make.
    pub(crate) fn new(commands: Consumer<Command>, ended: Producer<Ended>) -> Self {
        Self {
            commands,
            ended,
            slots: (0..MAX_SLOTS).map(|_| Slot::empty()).collect(),
            active: vec![0; MAX_SLOTS].into_boxed_slice(),
            active_len: 0,
            out_rate: 48_000,
            reverb: crate::reverb_dsp::ReverbDsp::new(48_000),
            right: 0.0,
            have_right: false,
            until_commands: 0,
        }
    }

    /// The output rate, set once the stream is open (before the source is
    /// handed to the audio thread: the reverb bus is rebuilt at it).
    pub(crate) fn set_out_rate(&mut self, rate: u32) {
        self.out_rate = if rate == 0 { 48_000 } else { rate };
        self.reverb = crate::reverb_dsp::ReverbDsp::new(self.out_rate);
    }

    fn end_slot(&mut self, slot: u16) {
        let Some(s) = self.slots.get_mut(usize::from(slot)) else {
            return;
        };
        if let Some(input) = s.input.take() {
            // Full only if the game thread stopped draining; then the drop
            // happens here, the one case the rule above cannot cover.
            let _ = self.ended.push(Ended { slot, input });
        }
        if let Some(i) = self
            .active
            .get(..self.active_len)
            .and_then(|a| a.iter().position(|&x| x == slot))
        {
            let last = self.active_len.saturating_sub(1);
            self.active.swap(i, last);
            self.active_len = last;
        }
    }

    fn poll_commands(&mut self) {
        while let Ok(command) = self.commands.pop() {
            match command {
                Command::Play {
                    slot,
                    input,
                    channels,
                    rate,
                    pitch,
                    looping,
                    left,
                    right,
                    lowpass_hz,
                } => {
                    self.end_slot(slot);
                    let out_rate = self.out_rate;
                    let Some(s) = self.slots.get_mut(usize::from(slot)) else {
                        let _ = self.ended.push(Ended { slot, input });
                        continue;
                    };
                    *s = Slot::empty();
                    s.input = Some(input);
                    s.channels = channels;
                    s.rate = rate.max(1);
                    s.looping = looping;
                    s.set_step(pitch, out_rate);
                    s.lowpass = lowpass_hz.and_then(|hz| crate::filter::LowPass::new(hz, out_rate));
                    s.gl = left;
                    s.gr = right;
                    s.tl = left;
                    s.tr = right;
                    if let Some(a) = self.active.get_mut(self.active_len) {
                        *a = slot;
                        self.active_len = self.active_len.saturating_add(1);
                    }
                }
                Command::Gain { slot, left, right } => {
                    if let Some(s) = self.slots.get_mut(usize::from(slot))
                        && !s.stopping
                    {
                        s.tl = left;
                        s.tr = right;
                    }
                }
                Command::Pitch { slot, pitch } => {
                    let out_rate = self.out_rate;
                    if let Some(s) = self.slots.get_mut(usize::from(slot)) {
                        s.set_step(pitch, out_rate);
                    }
                }
                Command::Stop { slot } => {
                    if let Some(s) = self.slots.get_mut(usize::from(slot)) {
                        s.stopping = true;
                        s.tl = 0.0;
                        s.tr = 0.0;
                        s.ts = 0.0;
                    }
                }
                Command::RoomSend { slot, gain } => {
                    if let Some(s) = self.slots.get_mut(usize::from(slot))
                        && !s.stopping
                    {
                        s.ts = gain;
                    }
                }
                Command::Listener(params) => self.reverb.set(&params),
                Command::Air { slot, loss_db } => {
                    let out_rate = self.out_rate;
                    if let Some(s) = self.slots.get_mut(usize::from(slot)) {
                        s.air
                            .get_or_insert_with(|| crate::filter::Air::new(loss_db, out_rate))
                            .set(loss_db, out_rate);
                    }
                }
                Command::Occlusion { slot, lf, hf } => {
                    let out_rate = self.out_rate;
                    if let Some(s) = self.slots.get_mut(usize::from(slot)) {
                        s.shelf
                            .get_or_insert_with(|| crate::occlusion::Shelf::new(out_rate))
                            .set(lf, hf);
                    }
                }
            }
        }
    }

    fn mix_frame(&mut self) -> (f32, f32) {
        let mut l = 0.0;
        let mut r = 0.0;
        let mut send = 0.0;
        let mut i = 0;
        while i < self.active_len {
            let slot = self.active.get(i).copied().unwrap_or(0);
            let frame = self
                .slots
                .get_mut(usize::from(slot))
                .and_then(Slot::next_frame);
            match frame {
                Some((left, right, room)) => {
                    l += left;
                    r += right;
                    send += room;
                    i = i.saturating_add(1);
                }
                // `end_slot` swaps the last active entry into `i`.
                None => self.end_slot(slot),
            }
        }
        let (wl, wr) = self.reverb.process(send);
        ((l + wl).clamp(-1.0, 1.0), (r + wr).clamp(-1.0, 1.0))
    }
}

impl Iterator for MixSource {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        if self.have_right {
            self.have_right = false;
            return Some(self.right);
        }
        if self.until_commands == 0 {
            self.poll_commands();
            self.until_commands = COMMAND_INTERVAL;
        }
        self.until_commands = self.until_commands.saturating_sub(1);
        let (l, r) = self.mix_frame();
        self.right = r;
        self.have_right = true;
        Some(l)
    }
}

impl Source for MixSource {
    fn current_span_len(&self) -> Option<usize> {
        None
    }

    fn channels(&self) -> ChannelCount {
        NonZero::new(2).unwrap_or(NonZero::<u16>::MIN)
    }

    fn sample_rate(&self) -> SampleRate {
        NonZero::new(self.out_rate).unwrap_or(NonZero::<u32>::MIN)
    }

    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

#[cfg(test)]
mod tests;
