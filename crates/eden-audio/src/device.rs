//! The device seam: the client's sound device, cut
//! down to what Eden's engine calls, with [`NullDevice`] as the always-present
//! "audio is off" sentinel.
//!
//! # Shape kept from the client
//!
//! - **One trait, chosen once, never optional.** The client always returns a
//!   device and asks "is it the null provider" as `device == NullDevice`,
//!   so no call site in the engine tests "is audio on". Eden's engine
//!   holds a `Box<dyn SoundDevice>` and asks [`SoundDevice::is_null`] at the
//!   two places the client does (play skips everything, music play
//!   returns a bare handle).
//! - **Volumes cross the seam in millibels** (the OpenAL device's gain is `10^(mB /
//!   2000)`), the frequency as a scale and the pan as `-1..1`.
//! - **The format currency is a `WAVEFORMATEX`-like value** ([`WaveFormat`]).
//!   Eden's decoder produces `f32` PCM, so `bits_per_sample` records
//!   what the client's decoder would have produced (16), which is the unit
//!   the `AMP` trims count in.
//!
//! # Dropped from the client's methods
//!
//! Lock/Unlock (the `DirectSound` ring idiom: the rodio device's stream worker
//! fills a per-voice ring for a [`SoundData::Stream`] instead),
//! the buffer duplicate/`AddRef` (an [`Arc`] shares a decoded buffer), the caps
//! and config group, EAX (deferred) and 3-D positions (Eden's engine
//! computes 3-D gain and pan itself and hands the device a 2-D voice; see
//! `crate::listener`; not rodio's spatial player).
//!
//! Eden-original design over the client's interface.

use std::sync::Arc;

/// The `WAVEFORMATEX` fields the engine reads.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct WaveFormat {
    /// `nChannels`: 1 or 2 for every game asset (the client's decoder requires
    /// it).
    pub channels: u16,
    /// `nSamplesPerSec`.
    pub samples_per_sec: u32,
    /// `wBitsPerSample` of the client's decoder: 16.
    pub bits_per_sample: u16,
}

impl WaveFormat {
    /// `nBlockAlign`: `channels · bits / 8`.
    #[must_use]
    pub const fn block_align(&self) -> u32 {
        (self.channels as u32).saturating_mul((self.bits_per_sample as u32) >> 3)
    }

    /// `nAvgBytesPerSec`.
    #[must_use]
    pub const fn avg_bytes_per_sec(&self) -> u32 {
        self.samples_per_sec.saturating_mul(self.block_align())
    }
}

/// A fully decoded sound: interleaved `f32` samples in `-1..1`.
#[derive(Clone, PartialEq, Debug)]
pub struct Pcm {
    /// The format the samples are in.
    pub format: WaveFormat,
    /// Interleaved samples, `channels` per frame.
    pub samples: Arc<[f32]>,
}

impl Pcm {
    /// Bytes the client's 16-bit buffer would occupy: what the cache's size
    /// limit counts.
    #[must_use]
    pub fn client_bytes(&self) -> usize {
        self.samples.len().saturating_mul(2)
    }

    /// Duration in milliseconds.
    #[must_use]
    pub fn duration_ms(&self) -> u64 {
        let frames = u64::try_from(self.samples.len())
            .unwrap_or(u64::MAX)
            .checked_div(u64::from(self.format.channels.max(1)))
            .unwrap_or(0);
        frames
            .saturating_mul(1000)
            .checked_div(u64::from(self.format.samples_per_sec.max(1)))
            .unwrap_or(0)
    }
}

/// What a voice plays.
#[derive(Clone, Debug)]
pub enum SoundData {
    /// A decoded buffer, shared by every voice playing the asset (the
    /// client's cache entry).
    Pcm(Arc<Pcm>),
    /// MPEG frames the device decodes as it plays: the client's
    /// stream task. Every music track takes this path.
    Stream(Arc<[u8]>),
}

/// A voice the device started.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct VoiceId(pub u64);

/// The device-side half of a play request: what one voice
/// starts with.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct VoiceStart {
    /// The computed volume, millibels, `-10000..=0`.
    pub millibels: i32,
    /// Pan `-1..1` when the voice has one (flag `0x100`), else centred.
    pub pan: Option<f32>,
    /// Frequency scale (flag `0x200`), else `1.0`.
    pub frequency_scale: f32,
    /// `AL_LOOPING = (flags & 0x4010) != 0`.
    pub looping: bool,
    /// (OURS): a low-pass cutoff, Hz (`crate::filter::LowPass`); `None`
    /// plays the voice unfiltered.
    pub lowpass_hz: Option<f32>,
}

/// The seam. See the module docs.
pub trait SoundDevice {
    /// The device's name.
    fn name(&self) -> &str;

    /// Whether this is the null sound provider.
    fn is_null(&self) -> bool;

    /// Whether the output is open. **Eden's**: the client opens its device
    /// synchronously at sound initialisation; Eden opens off-thread (see
    /// `crate::rodio_device`), and the engine holds its clock and scripts
    /// still until this is true.
    fn is_ready(&self) -> bool {
        true
    }

    /// `PlaySound`. `None` when the device cannot start the voice (no output
    /// yet, or a decode failure); the engine then treats the sound as never
    /// started.
    fn play(&mut self, data: &SoundData, start: &VoiceStart) -> Option<VoiceId>;

    /// Whether the voice is playing.
    fn is_playing(&self, voice: VoiceId) -> bool;

    /// Stops at once (streaming or not).
    fn stop(&mut self, voice: VoiceId);

    /// The voice volume, millibels.
    fn update_volume(&mut self, voice: VoiceId, millibels: i32);

    /// The frequency, as a scale of the buffer's rate.
    fn update_frequency(&mut self, voice: VoiceId, scale: f32);

    /// The pan, `-1..1`.
    fn update_panning(&mut self, voice: VoiceId, pan: f32);

    /// The voice's EAX occlusion, mB (`0` = none;
    /// `crate::occlusion`). A device without the effect ignores it.
    fn update_occlusion(&mut self, _voice: VoiceId, _millibels: i32) {}

    /// The voice's muffle as its low and high gain (`crate::acoustics`), in
    /// place of [`Self::update_occlusion`]'s.
    fn update_muffle(&mut self, _voice: VoiceId, _low: f32, _high: f32) {}

    /// What the air between the voice and the listener takes at 4 kHz, dB
    /// (`crate::filter::air_loss_db`); `0` = none.
    fn update_air(&mut self, _voice: VoiceId, _loss_db: f32) {}

    /// The voice's send into the listener reverb, mB relative to its own
    /// volume (`-10000` = none; [`room_send_millibels`]). A device without
    /// the effect ignores it.
    fn update_room_send(&mut self, _voice: VoiceId, _millibels: i32) {}

    /// The listener reverb in force (`crate::reverb`), pushed only when it
    /// changed. A device without the effect ignores it.
    fn update_listener_effects(&mut self, _reverb: &eden_assets::sound::Reverb) {}

    /// (OURS): the traced sound's room, in place of the listener reverb. A
    /// device without its reflections plays its reverb alone.
    fn update_traced_room(&mut self, room: &crate::acoustics::Room) {
        self.update_listener_effects(&room.reverb);
    }

    /// Once per sound update.
    fn update(&mut self);

    /// Whether a fatal error occurred: the engine then switches to
    /// [`NullDevice`].
    fn fatal_error_occurred(&self) -> bool {
        false
    }
}

/// `NullDevice`: plays nothing, and is what the engine runs on when there is
/// no output (headless runs, CI, no device, `EDEN_AUDIO=0`).
#[derive(Clone, Copy, Debug, Default)]
pub struct NullDevice;

impl SoundDevice for NullDevice {
    fn name(&self) -> &'static str {
        "null"
    }

    fn is_null(&self) -> bool {
        true
    }

    fn play(&mut self, _data: &SoundData, _start: &VoiceStart) -> Option<VoiceId> {
        None
    }

    fn is_playing(&self, _voice: VoiceId) -> bool {
        false
    }

    fn stop(&mut self, _voice: VoiceId) {}

    fn update_volume(&mut self, _voice: VoiceId, _millibels: i32) {}

    fn update_frequency(&mut self, _voice: VoiceId, _scale: f32) {}

    fn update_panning(&mut self, _voice: VoiceId, _pan: f32) {}

    fn update(&mut self) {}
}

/// How much deeper a voice's occlusion cuts its reverb send than its direct
/// sound: the EAX source default, which the client leaves as it is.
pub const OCCLUSION_ROOM_RATIO: f32 = 1.5;

/// A voice's reverb send, mB: off (`-10000`) unless EAX is on and the voice
/// is positional; then its category's `Effects` level (the source room the
/// client sets) less its occlusion × [`OCCLUSION_ROOM_RATIO`], `-10000..=0`.
#[must_use]
pub fn room_send_millibels(eax: bool, positional: bool, effects: i32, occlusion: i32) -> i32 {
    if !eax || !positional {
        return crate::mixer::MIN_MILLIBELS;
    }
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_precision_loss,
        reason = "mB in -15000..=0"
    )]
    let occluded =
        (occlusion.clamp(crate::mixer::MIN_MILLIBELS, 0) as f32 * OCCLUSION_ROOM_RATIO) as i32;
    effects
        .saturating_add(occluded)
        .clamp(crate::mixer::MIN_MILLIBELS, 0)
}

/// The device gain of a millibel volume,
/// `10^(mB / 2000)`, the inverse of the volume-to-millibel curve. The floor
/// `-10000` is ~`1e-5`, which Eden rounds to silence.
#[must_use]
pub fn millibels_to_gain(millibels: i32) -> f32 {
    if millibels <= crate::mixer::MIN_MILLIBELS {
        return 0.0;
    }
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a gain in 0..=1 is exact enough in f32"
    )]
    let gain = 10f64.powf(f64::from(millibels.min(0)) / 2000.0) as f32;
    gain
}
