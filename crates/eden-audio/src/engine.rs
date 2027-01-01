//! The engine core: the client's sound main, sounds, cache, categories, and the
//! script scheduler.
//!
//! # What one [`SoundEngine::update`] does — the client's sound update
//!
//! In the client's order, keeping the steps Eden has:
//! 1. the clock: `now` cached for the tick, `dt = min(now − last, 200)`;
//! 3. deletion check: a timed loop (`0x4000`) lives while
//!    `now − start < loop_ms`; any other voice while the device plays it;
//! 5. script update: every due script context runs once, in due
//!    order;
//! 6. the listener (3-D gain and pan, `crate::listener`);
//! 7. sound update: envelopes every envelope-update interval;
//! 9. music update (`crate::music`);
//! 10. the bus scales (`crate::mixer`), then every voice's and the music's
//!     volume re-applied;
//! 12. the load-driven performance scale and the per-category caps;
//! 13. `device.update()`; 14. a fatal device error switches to
//!     [`NullDevice`] ("A serious sound error occurred, turning off sound.").
//!
//! # Scripts
//!
//! - A played script asset (`ffna` type 8) becomes a sound that holds a context
//!   and **no device voice**; its first run is in the next update, never inside
//!   `play`.
//! - A run first reaps finished children and a finished music handle, then
//!   executes; a delay of 0 deletes the sound, else it is due again at
//!   `t + delay` (`t` = the tick time, so `WAIT`s do not drift).
//! - `PLAY` starts a child through the same play path with the context's
//!   whole play info; a child with a handle is tracked. `PLAY_MUSIC` closes the
//!   context's previous music handle and queues a track.
//! - Stopping a script over `ms` stops its children over `ms` and closes its music, which
//!   then fades over its own time.
//! - Assumed: a script started during this tick's scheduler pass runs in the
//!   next tick (the client's cache defers the script play to the file load).
//!
//! # Voices
//!
//! - Sound init: the per-sound volume is zeroed unless flag `0x80`; a
//!   voice without a category is filed under `default`; each active envelope
//!   is evaluated at time 0 so the voice starts at its first key (without it
//!   an ambience bed whose envelope opens at
//!   −5000 mB played at the script's base volume until the first envelope
//!   tick, a burst on every map load and pregame scene); the priority ladder.
//! - **3-D sounds must be mono**: a stereo buffer clears `0xc00` and plays
//!   2-D. A non-looping, non-streaming 3-D voice inaudible at start is never
//!   started.
//! - **The 256-voice cap**: a new voice replaces the lowest-priority one only
//!   if its own priority is strictly higher.
//! - **The category gate**: refused unless the category's live count is
//!   below its cap; the cap follows the load-driven performance scale.
//! - **Admission**: a discardable sound (not looping, not Music, not Dialog)
//!   is dropped when its bus is below 0.01, and when it needs a new
//!   decode while the cache-miss budget's decodes are already in flight.
//!   Assumed: the budget is tested only when the play would start a new decode
//!   (a cached buffer or a decode already queued for the file needs none).
//! - **Not reproduced**: per-category nearest-N virtualisation of 3-D voices
//!   (a voice past its cap is refused at start, not made virtual). The
//!   listener reverb (`crate::reverb`) and each positional voice's room send
//!   (`crate::device::room_send_millibels`) go to the device, whose reverb
//!   is Eden's own (`crate::reverb_dsp`), not the driver's.
//!
//! # The decoded-buffer cache
//!
//! Keyed by file id; one decode shared by every voice. Over the size limit
//! ([`CACHE_MAX_BYTES`], Eden's own budget) the least recently used buffer that no
//! voice holds is evicted; a buffer in use never is. Eden orders by last use
//! where the client orders by last release.
//!
//! # The raw-file cache (OURS)
//!
//! The `.dat` bytes of each audio file played are kept so a replay does not
//! read the archive again, under [`RAW_CACHE_MAX_BYTES`]: past it the least
//! recently used file's bytes go (a voice, a decode or a stream holds its own
//! reference). Parsed scripts are small and stay.
//! [`SoundEngine::forget_file`] drops one file at once (a TTS line).
//!
//! # A file on its way
//!
//! With no archive a file may still have to come over the network
//! ([`SoundFiles`]). Its sound has its handle at once and waits; when the file
//! comes it starts under that handle, with the volume, position and script
//! variables it was given meanwhile. **OURS**: a one-shot effect or interface
//! sound, a thunderclap or other weather sound, or a one-shot a script plays
//! is dropped when its file is more than [`LATE_MS`] late; ambience, music,
//! dialog, loops and the Audio Settings' Play wait as long as it takes. The
//! wait for a category table that is on its way makes nothing late.
//!
//! Eden-original structure over the client's rules.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::task::Poll;
use std::time::Instant;

use eden_assets::sound::amp::should_stream;
use eden_assets::sound::category::{CATEGORY_FILE_ID, CategoryTable, DEFAULT_CATEGORY_ID};
use eden_assets::sound::reverb::{REVERB_FILE_ID, ReverbTable};
use eden_assets::sound::script::SoundScript;
use eden_assets::sound::vm::{
    Context, EVENT_ID_KEY, EVENT_PARAM_KEY, Effect, MusicRequest, ScriptEnv, ScriptRng,
    VoiceRequest,
};
use eden_math::Vec3;

use crate::SoundFiles;
use crate::decode::{decode_full, stream_payload};
use crate::decode_worker::DecodeWorker;
use crate::device::{NullDevice, Pcm, SoundData, SoundDevice, VoiceId, VoiceStart};
use crate::envelope::Envelope;
use crate::flags;
use crate::listener::{self, Listener};
use crate::mixer::{MIN_MILLIBELS, Mixer, SoundType, clamp_millibels, range_to_millibels};
use crate::music::{MusicCtx, MusicId, MusicPlayer};

/// The clamp on a sound frame's delta, ms.
pub const MAX_DT_MS: u32 = 200;

/// (OURS): how late a momentary sound may start when its file had to be
/// waited for, ms (see the module docs).
pub const LATE_MS: u32 = 500;

/// (OURS): how long sounds wait for a `CategorySettings.ini` that is on its
/// way, ms from the engine's start: a script reads its voices' categories as
/// it starts them.
const CATEGORY_HOLD_MS: u32 = 5000;

/// Eden's own global live-voice cap. The client limits sounds per quality
/// level ([`QualityProfile::max_sounds`]), not globally.
pub const MAX_VOICES: usize = 256;

/// What one sound-quality level allows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QualityProfile {
    /// MP3 decodes in flight past which a discardable sound is dropped.
    pub max_cache_misses: usize,
    /// The envelope-update interval, ms.
    pub envelope_ms: u32,
    /// The sound count the performance scale measures against.
    pub max_sounds: u32,
}

const fn level(max_cache_misses: usize, envelope_ms: u32, max_sounds: u32) -> QualityProfile {
    QualityProfile {
        max_cache_misses,
        envelope_ms,
        max_sounds,
    }
}

/// The sound-quality levels `0 ..= 4`, lowest first.
pub const QUALITY_PROFILES: [QualityProfile; 5] = [
    level(6, 80, 28),
    level(8, 60, 36),
    level(10, 40, 44),
    level(12, 30, 60),
    level(14, 20, 92),
];

/// The sound-quality level a first run starts at.
pub const DEFAULT_QUALITY: u8 = 2;

/// The profile of `quality`; a level past the top reads as the top.
#[must_use]
pub fn quality_profile(quality: u8) -> QualityProfile {
    let [.., top] = QUALITY_PROFILES;
    QUALITY_PROFILES
        .get(usize::from(quality))
        .copied()
        .unwrap_or(top)
}

/// The decoded-cache limit: Eden's own budget.
pub const CACHE_MAX_BYTES: usize = 32 * 1024 * 1024;

/// (OURS): the raw-file cache's limit (see the module docs).
pub const RAW_CACHE_MAX_BYTES: usize = 16 * 1024 * 1024;

/// Android's decoded-cache limit: a phone was OOM-killed with the desktop's caps.
pub const ANDROID_CACHE_MAX_BYTES: usize = 16 * 1024 * 1024;

/// Android's raw-file cache limit.
pub const ANDROID_RAW_CACHE_MAX_BYTES: usize = 8 * 1024 * 1024;

/// The `(decoded, raw)` cache limits of a build, Android's or the desktop's.
const fn cache_limits(android: bool) -> (usize, usize) {
    if android {
        (ANDROID_CACHE_MAX_BYTES, ANDROID_RAW_CACHE_MAX_BYTES)
    } else {
        (CACHE_MAX_BYTES, RAW_CACHE_MAX_BYTES)
    }
}

/// This build's `(decoded, raw)` cache limits.
const CACHE_LIMITS: (usize, usize) = cache_limits(cfg!(target_os = "android"));

/// The performance scale's slow recovery rate, per second.
const PERF_RECOVER: f32 = 0.03;
/// The performance scale's fast back-off rate, per second.
const PERF_BACKOFF: f32 = 0.5;
/// The performance scale's dead band.
const PERF_BAND: f32 = 0.1;

/// A cap moves only when the new value differs by more than this
/// (the client's category cap adjust).
const CAP_HYSTERESIS: u32 = 1;

/// The `ffna` magic and the sound-script type byte.
const FFNA_MAGIC: &[u8; 4] = b"ffna";
const FFNA_SCRIPT_TYPE: u8 = 8;

/// Whether `bytes` is an `ffna` type-8 sound script. The client's cache
/// sends exactly these to the script loader and everything else to the MP3
/// path.
#[must_use]
pub fn is_script(bytes: &[u8]) -> bool {
    bytes.get(..4) == Some(FFNA_MAGIC.as_slice()) && bytes.get(4) == Some(&FFNA_SCRIPT_TYPE)
}

/// A sound's handle.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct SoundHandle(u32);

#[cfg(test)]
impl SoundHandle {
    /// Handle `n`, for tests.
    pub(crate) const fn from_raw(n: u32) -> Self {
        Self(n)
    }
}

/// Buffers fading out on their own, outliving the
/// object that started them.
#[derive(Debug, Default)]
pub(crate) struct Fades {
    list: Vec<Fade>,
}

#[derive(Clone, Copy, Debug)]
struct Fade {
    voice: VoiceId,
    base: i32,
    start: u32,
    duration: u32,
}

impl Fades {
    /// Starts fading `voice` from `base` mB to silence over `ms`.
    pub(crate) fn start(&mut self, voice: VoiceId, base: i32, ms: u32, now: u32) {
        self.list.push(Fade {
            voice,
            base,
            start: now,
            duration: ms.max(1),
        });
    }

    /// The fade task: `f = max(0, 1 − t/d)`, volume
    /// `base + mB(f)`, linear in amplitude; stop at 0.
    #[expect(
        clippy::cast_precision_loss,
        reason = "fade times in ms are far below 2^24"
    )]
    fn update(&mut self, device: &mut dyn SoundDevice, now: u32) {
        self.list.retain(|fade| {
            if !device.is_playing(fade.voice) {
                return false;
            }
            let elapsed = now.wrapping_sub(fade.start);
            let f = (1.0 - elapsed as f32 / fade.duration as f32).max(0.0);
            if f <= 0.0 {
                device.stop(fade.voice);
                return false;
            }
            device.update_volume(
                fade.voice,
                clamp_millibels(fade.base.saturating_add(range_to_millibels(f))),
            );
            true
        });
    }
}

/// A voice's play info, the fields Eden carries.
#[derive(Clone, Debug)]
struct Info {
    flags: u32,
    /// mB.
    volume: i32,
    /// mB. Eden puts a set-volume call's term here.
    extra: i32,
    pan: f32,
    pitch: f32,
    radius: f32,
    loop_ms: u32,
    position: Vec3,
    category: u32,
    volume_envelope: Envelope,
    pitch_envelope: Envelope,
    pan_envelope: Envelope,
    /// (OURS): a distant 2-D voice's fixed pan and low-pass
    /// ([`SoundEngine::play_distant`]); a script hands it to its children.
    distant: Option<Distant>,
    /// (OURS): what becomes of it when its file comes late.
    late: Late,
}

/// (OURS): what becomes of a sound whose file comes more than [`LATE_MS`]
/// late. A loop, music or dialog starts all the same.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Late {
    /// An effect or interface sound is dropped; ambience starts.
    ByType,
    /// Dropped, on any bus: what a script plays, a thunderclap.
    Dropped,
    /// Starts, and so does what its script plays: the player asked for it.
    Starts,
}

/// (OURS): what [`SoundEngine::play_distant`] gives a voice.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Distant {
    pan: f32,
    lowpass_hz: f32,
}

impl Info {
    fn bare(flags: u32) -> Self {
        Self {
            flags,
            volume: 0,
            extra: 0,
            pan: 0.0,
            pitch: 0.0,
            radius: 0.0,
            loop_ms: 0,
            position: Vec3::ZERO,
            category: 0,
            volume_envelope: Envelope::default(),
            pitch_envelope: Envelope::default(),
            pan_envelope: Envelope::default(),
            distant: None,
            late: Late::ByType,
        }
    }

    fn from_request(req: &VoiceRequest, extra: i32) -> Self {
        Self {
            flags: req.flags,
            volume: req.volume_millibels,
            extra,
            pan: req.pan,
            pitch: req.pitch,
            radius: req.semitones,
            loop_ms: u32::try_from(req.loop_ms).unwrap_or(0),
            position: Vec3::new(req.position[0], req.position[1], req.position[2]),
            category: req.category.cast_unsigned(),
            volume_envelope: Envelope::new(req.volume_envelope.clone()),
            pitch_envelope: Envelope::new(req.pitch_envelope.clone()),
            pan_envelope: Envelope::new(req.pan_envelope.clone()),
            distant: None,
            late: Late::Dropped,
        }
    }

    /// `distant`'s pan (fixed, `0x100`) and low-pass on this voice.
    fn with_distant(mut self, distant: Option<Distant>) -> Self {
        if let Some(d) = distant {
            self.flags |= flags::PAN_SET;
            self.flags &= !flags::PAN_ENVELOPE;
            self.pan = d.pan;
            self.distant = Some(d);
        }
        self
    }

    /// The client's sound-init normalisation: the default category, the
    /// volume zeroed unless
    /// `0x80`, then **every active envelope evaluated at time 0**
    /// (pitch, pan, volume), all before the first volume update. So a voice
    /// starts at its envelope's first key, not at the script's base volume.
    fn init(&mut self) {
        if self.flags & flags::CATEGORY_VALID == 0 {
            self.category = DEFAULT_CATEGORY_ID;
        }
        if self.flags & flags::VOLUME_SET == 0 {
            self.volume = 0;
        }
        if self.flags & flags::PITCH_ENVELOPE != 0
            && let Some(v) = self.pitch_envelope.step(0)
        {
            self.pitch = v;
        }
        if self.flags & flags::PAN_ENVELOPE != 0
            && let Some(v) = self.pan_envelope.step(0)
        {
            self.pan = v;
        }
        if self.flags & flags::VOLUME_ENVELOPE != 0
            && let Some(v) = self.volume_envelope.step(0)
        {
            self.volume = envelope_millibels(v);
        }
    }

    /// The voice-priority ladder.
    fn priority(&self) -> u8 {
        if self.flags & flags::LOOPING != 0 {
            return 6;
        }
        match SoundType::from_flags(self.flags) {
            SoundType::Dialog => 5,
            SoundType::Music => 4,
            SoundType::Ui => 3,
            _ if self.flags & flags::LOCAL_PLAYER != 0 => 2,
            SoundType::Effects => 1,
            SoundType::Background => 0,
        }
    }

    /// Whether the sound is discardable.
    fn discardable(&self) -> bool {
        self.flags & flags::LOOPING == 0
            && !matches!(
                SoundType::from_flags(self.flags),
                SoundType::Music | SoundType::Dialog
            )
    }

    /// Whether the sound is dropped once it is [`LATE_MS`] late.
    fn momentary(&self) -> bool {
        let dropped = match self.late {
            Late::ByType => matches!(
                SoundType::from_flags(self.flags),
                SoundType::Effects | SoundType::Ui
            ),
            Late::Dropped => true,
            Late::Starts => false,
        };
        dropped && self.flags & flags::TIMED_LOOP == 0 && self.discardable()
    }
}

/// A script sound's running state.
#[allow(
    clippy::struct_field_names,
    reason = "`script` is the `SoundScript` it runs"
)]
struct Script {
    ctx: Box<Context>,
    script: Arc<SoundScript>,
    due: u32,
    children: Vec<SoundHandle>,
    music: Option<MusicId>,
    /// The distant play's pan and low-pass, for the children.
    distant: Option<Distant>,
    /// [`Late::Starts`] for the children of such a play, else
    /// [`Late::Dropped`].
    late: Late,
}

/// The smallest change of a traced gain sent to the device.
const MUFFLE_STEP: f32 = 0.004;

/// Sends a voice's traced `gains`, under the global occlusion `cap` (mB), and
/// answers their middle, which its reverb send goes by. Eased gains move every frame: only a step from `last`
/// that can be heard goes to the mixer's ring.
fn send_muffle(
    device: &mut dyn SoundDevice,
    voice: VoiceId,
    (low, high): (f32, f32),
    cap: i32,
    last: &mut Option<(f32, f32)>,
) -> f32 {
    let (cap_low, cap_high) = crate::occlusion::Shelf::gains(cap);
    let (low, high) = (low.min(cap_low), high.min(cap_high));
    if last.is_none_or(|(l, h)| (l - low).abs() > MUFFLE_STEP || (h - high).abs() > MUFFLE_STEP) {
        *last = Some((low, high));
        device.update_muffle(voice, low, high);
    }
    (low * high).sqrt()
}

/// Sends a voice's volume (mB) and pan where they changed.
fn send_mix(
    device: &mut dyn SoundDevice,
    voice: VoiceId,
    (mb, pan): (i32, Option<f32>),
    last_mb: &mut i32,
    last_pan: &mut Option<f32>,
) {
    if *last_mb != mb {
        *last_mb = mb;
        device.update_volume(voice, mb);
    }
    if *last_pan != pan
        && let Some(p) = pan
    {
        *last_pan = pan;
        device.update_panning(voice, p);
    }
}

/// The smallest change of the air's loss sent to the device, dB.
const AIR_STEP_DB: f32 = 0.05;

/// Sends what the air takes from a voice on its way to `ears` (`None`:
/// nothing, the traced sound is off), when it differs from `last` by what
/// can be heard, and its end.
fn send_air(
    device: &mut dyn SoundDevice,
    voice: VoiceId,
    info: &Info,
    ears: Option<(crate::acoustics::Strength, Vec3)>,
    last: &mut f32,
) {
    let loss =
        ears.filter(|_| info.flags & flags::POSITIONAL != 0)
            .map_or(0.0, |(strength, at)| {
                strength.aired(crate::listener::distance_sq_between(at, info.position).sqrt())
            });
    if (loss - *last).abs() > AIR_STEP_DB || (loss <= 0.0 && *last > 0.0) {
        *last = loss;
        device.update_air(voice, loss);
    }
}

/// What a sound is.
enum Kind {
    /// A device voice.
    Voice {
        voice: VoiceId,
        last_mb: i32,
        last_pan: Option<f32>,
        last_envelope: u32,
        /// The voice's EAX occlusion state and the last mB sent.
        occlusion: crate::occlusion::VoiceOcclusion,
        last_occlusion: i32,
        /// The last traced gains sent; `None` while the occlusion is.
        last_muffle: Option<(f32, f32)>,
        /// The air's last loss sent, dB.
        last_air: f32,
        /// The last reverb send sent, mB (`crate::device::room_send_millibels`).
        last_room: i32,
    },
    /// A script context.
    Script(Box<Script>),
    /// Waiting for its asset's decode (the cache queues the sound on
    /// the cache entry until the decode completes).
    Loading,
    /// Waiting for its file's bytes, with the script variables set
    /// meanwhile (module docs).
    Unread(Vec<(u32, i32)>),
}

/// One sound.
struct Sound {
    info: Info,
    kind: Kind,
    priority: u8,
    start: u32,
}

/// A cached file.
enum Cached {
    Script(Arc<SoundScript>),
    /// The file's bytes and when they were last used.
    Audio(Arc<[u8]>, u64),
    Missing,
}

/// One decoded buffer and when it was last used.
struct Decoded {
    pcm: Arc<Pcm>,
    used: u64,
}

/// The sound subsystem. See the module docs.
pub struct SoundEngine {
    device: Box<dyn SoundDevice>,
    files: Box<dyn SoundFiles>,
    env: ScriptEnv,
    mixer: Mixer,
    music: MusicPlayer,
    fades: Fades,
    sounds: BTreeMap<SoundHandle, Sound>,
    next_handle: u32,
    files_cache: HashMap<u32, Cached>,
    /// The bytes `files_cache`'s audio entries hold.
    raw_bytes: usize,
    decoded: HashMap<u32, Decoded>,
    decoded_bytes: usize,
    decoder: Option<DecodeWorker>,
    /// Sounds waiting on a decode, by file id.
    waiting: HashMap<u32, Vec<SoundHandle>>,
    /// Sounds waiting on a file's bytes ([`Kind::Unread`]), by file id.
    unread: BTreeMap<u32, Vec<SoundHandle>>,
    /// `CategorySettings.ini` and `EAXSettings.ini` are still on their way.
    categories_due: bool,
    presets_due: bool,
    use_clock: u64,
    origin: Instant,
    now: u32,
    last: u32,
    quality: u8,
    perf_scale: f32,
    caps: HashMap<u32, u32>,
    listener: Option<Listener>,
    triggers: Vec<u32>,
    /// GWToolbox's blocked sounds and log
    /// (`crate::block`).
    block: crate::block::SoundBlock,
    /// [`Self::update_scripts`]' due list, kept between ticks so the
    /// scheduler does not allocate every frame.
    due_scratch: Vec<(u32, SoundHandle)>,
    /// Eden's random state for the re-test spread.
    occlusion_rng: u32,
    /// The listener reverb and the global occlusion cap (`crate::reverb`).
    reverb: crate::reverb::ListenerReverb,
    /// The traced sound, while it is on (`crate::acoustics`).
    acoustics: Option<crate::acoustics::Acoustics>,
    /// The traced room last pushed; `None` while the scripts' is in force.
    traced_room: Option<crate::acoustics::Room>,
}

impl std::fmt::Debug for SoundEngine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SoundEngine")
            .field("device", &self.device.name())
            .field("sounds", &self.sounds.len())
            .field("music", &self.music.current())
            .finish_non_exhaustive()
    }
}

impl SoundEngine {
    /// Sound initialisation: the engine over `device`, reading files from `files`.
    /// Loads `CategorySettings.ini` (file 175192), or takes it in a later
    /// update when it is still on its way, and seeds the script
    /// generator from the clock, as retail does (retail voice selection is not
    /// reproducible across runs).
    #[must_use]
    pub fn new(device: Box<dyn SoundDevice>, files: Box<dyn SoundFiles>) -> Self {
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(1, |d| {
                d.subsec_nanos() ^ u32::try_from(d.as_secs() & 0xFFFF_FFFF).unwrap_or(0)
            });
        let env = ScriptEnv {
            rng: ScriptRng::new(seed),
            ..ScriptEnv::default()
        };
        let mut engine = Self {
            device,
            files,
            env,
            mixer: Mixer::new(),
            music: MusicPlayer::default(),
            fades: Fades::default(),
            sounds: BTreeMap::new(),
            next_handle: 0,
            files_cache: HashMap::new(),
            raw_bytes: 0,
            decoded: HashMap::new(),
            decoded_bytes: 0,
            decoder: DecodeWorker::spawn(),
            waiting: HashMap::new(),
            unread: BTreeMap::new(),
            categories_due: true,
            presets_due: true,
            use_clock: 0,
            origin: Instant::now(),
            now: 0,
            last: 0,
            quality: DEFAULT_QUALITY,
            perf_scale: 1.0,
            caps: HashMap::new(),
            listener: None,
            triggers: Vec::new(),
            block: crate::block::SoundBlock::default(),
            due_scratch: Vec::new(),
            occlusion_rng: 0x9e37_79b9,
            reverb: crate::reverb::ListenerReverb::default(),
            acoustics: None,
            traced_room: None,
        };
        engine.load_tables();
        engine
    }

    /// `CategorySettings.ini` and `EAXSettings.ini`, each taken once its file
    /// is here.
    fn load_tables(&mut self) {
        if self.categories_due
            && let Poll::Ready(bytes) = self.files.read(CATEGORY_FILE_ID)
        {
            self.categories_due = false;
            let categories = bytes.map_or_default(|b| CategoryTable::parse(&b));
            if categories.is_empty() {
                tracing::warn!(
                    "audio: CategorySettings.ini (file {CATEGORY_FILE_ID}) not read; no categories"
                );
            }
            self.caps = categories.iter().map(|c| (c.id, c.max_sounds)).collect();
            self.env.categories = categories;
        }
        if self.presets_due
            && let Poll::Ready(bytes) = self.files.read(REVERB_FILE_ID)
        {
            self.presets_due = false;
            let presets = bytes.map_or_default(|b| ReverbTable::parse(&b));
            if presets.is_empty() {
                tracing::warn!(
                    "audio: EAXSettings.ini (file {REVERB_FILE_ID}) not read; no reverb presets"
                );
            }
            self.reverb.set_presets(presets);
        }
    }

    /// GWToolbox's blocked sounds and sound log.
    pub const fn block_mut(&mut self) -> &mut crate::block::SoundBlock {
        &mut self.block
    }

    /// The device's name, for logs.
    #[must_use]
    pub fn device_name(&self) -> &str {
        self.device.name()
    }

    // ---- the public API -------------------------------------------

    /// A 2-D play. `None` when no handle is returned (flag `0x40`, the null device, or a
    /// refusal).
    pub fn play(&mut self, file_id: u32, play_flags: u32) -> Option<SoundHandle> {
        if !self.block.allows(file_id) {
            return None;
        }
        let refused = play_flags & flags::SND_PLAY_NOT_ALLOWED;
        if refused != 0 {
            tracing::debug!(
                file_id,
                refused,
                "audio: the sound play flags outside the allowed mask"
            );
        }
        self.isnd_play(
            file_id,
            Info::bare(play_flags & !flags::SND_PLAY_NOT_ALLOWED),
        )
    }

    /// (OURS): the Audio Settings
    /// window's Play: a play of `file_id` on the interface bus that the
    /// blocked list does not refuse (the player hears what they blocked) and
    /// the sound log does not record. It plays at the listener: a sound
    /// script whose category is 3-D makes its voices positional at the
    /// play's position, and at the world origin they would be far from the
    /// listener and near-silent (GWToolbox's Play passes no position).
    pub fn play_preview(&mut self, file_id: u32) -> Option<SoundHandle> {
        // The UI's own effect flags (type 2, `0x2000`), with a handle for
        // Stop.
        let mut info = Info::bare(flags::UI_EFFECT & !flags::NO_HANDLE);
        info.late = Late::Starts;
        if let Some(l) = &self.listener {
            info.position = l.position;
        }
        self.isnd_play(file_id, info)
    }

    /// The 3-D form, `flags | 0x1400`.
    pub fn play_3d(
        &mut self,
        file_id: u32,
        play_flags: u32,
        position: Vec3,
        radius: f32,
    ) -> Option<SoundHandle> {
        self.play_placed(file_id, play_flags, position, (radius, 1.0), Late::ByType)
    }

    /// (OURS): a weather condition's sound: [`Self::play`] at `volume`
    /// (`0..=1`, as [`Self::set_sound_volume`]) from its first sample, as
    /// [`Self::play_distant`] sets it, and dropped when it is late on any bus
    /// (module docs).
    pub fn play_at_volume(
        &mut self,
        file_id: u32,
        play_flags: u32,
        volume: f32,
    ) -> Option<SoundHandle> {
        if !self.block.allows(file_id) {
            return None;
        }
        let mut info = Info::bare(play_flags & !flags::SND_PLAY_NOT_ALLOWED);
        info.late = Late::Dropped;
        if volume < 1.0 {
            info.extra = range_to_millibels(volume);
        }
        self.isnd_play(file_id, info)
    }

    /// (OURS): [`Self::play_at_volume`] in the world, as [`Self::play_3d`].
    pub fn play_3d_at_volume(
        &mut self,
        file_id: u32,
        play_flags: u32,
        position: Vec3,
        volumes: (f32, f32),
    ) -> Option<SoundHandle> {
        self.play_placed(file_id, play_flags, position, volumes, Late::Dropped)
    }

    /// The 3-D play, `(radius, volume)`.
    fn play_placed(
        &mut self,
        file_id: u32,
        play_flags: u32,
        position: Vec3,
        (radius, volume): (f32, f32),
        late: Late,
    ) -> Option<SoundHandle> {
        if !self.block.allows(file_id) {
            return None;
        }
        let mut info = Info::bare(
            (play_flags & !flags::SND_PLAY_3D_NOT_ALLOWED) | flags::POSITIONAL | flags::RADIUS,
        );
        info.late = late;
        info.position = position;
        info.radius = radius;
        if volume < 1.0 {
            info.extra = range_to_millibels(volume);
        }
        self.isnd_play(file_id, info)
    }

    /// (OURS, thunder): a play as a distant 2-D voice, panned toward the world
    /// `direction` (projected on the listener's right vector, as a 3-D voice is
    /// panned; centred with no listener) and low-passed at `lowpass_hz`
    /// (`crate::filter::LowPass`; no filter at or past the band). A script
    /// passes both to every voice it plays. At `volume` (`0..=1`, as
    /// [`Self::set_sound_volume`]) from its first sample; set after the play, a
    /// cached buffer's voice started at full volume until the next update.
    /// Dropped when it is late on any bus (module docs).
    pub fn play_distant(
        &mut self,
        file_id: u32,
        play_flags: u32,
        direction: Vec3,
        (lowpass_hz, volume): (f32, f32),
    ) -> Option<SoundHandle> {
        if !self.block.allows(file_id) {
            return None;
        }
        let pan = self
            .listener
            .as_ref()
            .map_or(0.0, |l| listener::pan_toward(l, direction));
        let mut info = Info::bare(play_flags & !flags::SND_PLAY_NOT_ALLOWED)
            .with_distant(Some(Distant { pan, lowpass_hz }));
        info.late = Late::Dropped;
        info.extra = range_to_millibels(volume);
        self.isnd_play(file_id, info)
    }

    /// A script sound's own variable `key` set to `v` (the client's
    /// script-var set); a plain
    /// voice has no context and takes nothing.
    pub fn set_script_var(&mut self, handle: SoundHandle, key: u32, value: i32) {
        match self.sounds.get_mut(&handle).map(|s| &mut s.kind) {
            Some(Kind::Script(script)) => script.ctx.set_key_val(key, value),
            Some(Kind::Unread(vars)) => vars.push((key, value)),
            Some(Kind::Voice { .. } | Kind::Loading) | None => {}
        }
    }

    /// Stops a sound over `ms`.
    pub fn stop(&mut self, handle: SoundHandle, ms: u32) {
        if let Some(sound) = self.sounds.remove(&handle) {
            self.stop_sound(sound, ms);
        }
    }

    /// Stop over `ms`: every voice over `ms`, then the
    /// music stopped (over its own fade time, not `ms`) and cleared.
    pub fn stop_all(&mut self, ms: u32) {
        let all = std::mem::take(&mut self.sounds);
        for (_, sound) in all {
            self.stop_sound(sound, ms);
        }
        let now = self.now;
        let mut music = std::mem::take(&mut self.music);
        let mut ctx = self.music_ctx(now);
        music.stop(&mut ctx);
        music.clear(&mut ctx);
        self.music = music;
    }

    /// Whether the sound still exists.
    #[must_use]
    pub fn is_playing(&self, handle: SoundHandle) -> bool {
        self.sounds.contains_key(&handle)
    }

    /// A per-handle volume, `0..=1`. On a script it reaches the script's voices
    /// (see `Info::extra`).
    pub fn set_sound_volume(&mut self, handle: SoundHandle, v: f32) {
        let mb = range_to_millibels(v);
        // The children are lent out and put back, not cloned.
        let children = match self.sounds.get_mut(&handle) {
            Some(sound) => {
                sound.info.extra = mb;
                match &mut sound.kind {
                    Kind::Script(s) => std::mem::take(&mut s.children),
                    Kind::Voice { .. } | Kind::Loading | Kind::Unread(_) => return,
                }
            }
            None => return,
        };
        for child in &children {
            if let Some(c) = self.sounds.get_mut(child) {
                c.info.extra = mb;
            }
        }
        self.return_children(handle, children);
    }

    /// A script's children back in place after
    /// [`Self::set_sound_volume`] or [`Self::set_position`] lent them out.
    fn return_children(&mut self, handle: SoundHandle, children: Vec<SoundHandle>) {
        if let Some(Sound {
            kind: Kind::Script(s),
            ..
        }) = self.sounds.get_mut(&handle)
        {
            s.children = children;
        }
    }

    /// Moves a movable (`0x800`) sound to `pos`; a script
    /// moves its children.
    pub fn set_position(&mut self, handle: SoundHandle, position: Vec3) {
        let children = match self.sounds.get_mut(&handle) {
            Some(sound) => match &mut sound.kind {
                Kind::Script(s) => {
                    s.ctx.set_position([position.x, position.y, position.z]);
                    sound.info.position = position;
                    std::mem::take(&mut s.children)
                }
                Kind::Voice { .. } | Kind::Loading => {
                    if sound.info.flags & flags::MOVABLE != 0 {
                        sound.info.position = position;
                    }
                    return;
                }
                // It may be a script, which always moves.
                Kind::Unread(_) => {
                    sound.info.position = position;
                    return;
                }
            },
            None => return,
        };
        for child in &children {
            if let Some(c) = self.sounds.get_mut(child)
                && c.info.flags & flags::MOVABLE != 0
            {
                c.info.position = position;
            }
        }
        self.return_children(handle, children);
    }

    /// A sound type's volume.
    pub fn set_type_volume(&mut self, ty: SoundType, v: f32) {
        self.mixer.set_volume(ty, v);
    }

    /// The master volume.
    pub fn set_master_volume(&mut self, v: f32) {
        self.mixer.set_master(v);
    }

    /// The window came to the foreground.
    pub fn set_foreground(&mut self, foreground: bool) {
        self.mixer.set_foreground(foreground);
    }

    /// The global focus pref (play in the background).
    pub fn set_global_focus(&mut self, on: bool) {
        self.mixer.set_global_focus(on);
    }

    /// The sound quality, clamped to `0..=4`.
    pub fn set_quality(&mut self, quality: u32) {
        self.quality = u8::try_from(quality.min(4)).unwrap_or(DEFAULT_QUALITY);
    }

    /// Ducks a bus.
    pub fn scale_volume(&mut self, ty: SoundType, scale: f32, ms: u32) {
        self.mixer.scale_volume(ty, scale, ms, self.now);
    }

    /// The music event and its parameter: both globals.
    pub fn set_event(&mut self, event: u32, param: u32) {
        self.env.variables.insert(EVENT_ID_KEY, event.cast_signed());
        self.env
            .variables
            .insert(EVENT_PARAM_KEY, param.cast_signed());
    }

    /// The mission id.
    pub fn set_mission(&mut self, id: u32) {
        self.env.set_mission_id(id.cast_signed());
    }

    /// A global variable's value.
    #[must_use]
    pub fn global(&self, key: u32) -> i32 {
        self.env.variables.get(&key).copied().unwrap_or(0)
    }

    /// Sets a global variable.
    pub fn set_global(&mut self, key: u32, value: i32) {
        self.env.variables.insert(key, value);
    }

    /// The listener for 3-D voices; `None` outside a map (every voice 2-D).
    pub fn set_listener(&mut self, listener: Option<Listener>) {
        self.listener = listener;
    }

    /// `TRIGGER_EVENT` keys scripts raised since the last call
    /// (the registrars are the host's).
    pub fn take_triggers(&mut self) -> Vec<u32> {
        std::mem::take(&mut self.triggers)
    }

    /// The file id of the music track now at the head, if any.
    #[must_use]
    pub fn current_music(&self) -> Option<u32> {
        self.music.current()
    }

    /// Reads a file through the engine's source (the map selector's path
    /// table and chunk lookups use the archive the engine already holds), or
    /// from the raw-file cache; `Pending` while it is on its way
    /// ([`SoundFiles::read`]).
    pub fn read_file(&mut self, file_id: u32) -> Poll<Option<Arc<[u8]>>> {
        if let Some(Cached::Audio(bytes, _)) = self.files_cache.get(&file_id) {
            return Poll::Ready(Some(Arc::clone(bytes)));
        }
        self.files.read(file_id)
    }

    /// Has the engine hold sound file `file_id`, so a play of it starts at
    /// once: `Pending` while it is on its way, then whether it will play.
    pub fn load_file(&mut self, file_id: u32) -> Poll<bool> {
        self.file(file_id).map_or(Poll::Pending, |f| {
            Poll::Ready(!matches!(f, Cached::Missing))
        })
    }

    /// Turns the traced sound (**OURS**, `crate::acoustics`) on or off. On,
    /// it takes the place of the client's occlusion test and reverb presets
    /// while environmental effects are on and a map is loaded.
    pub fn set_traced(&mut self, on: bool) {
        if on != self.acoustics.is_some() {
            self.acoustics = on.then(crate::acoustics::Acoustics::spawn).flatten();
        }
    }

    /// How strong the traced sound is, while it is on.
    pub const fn set_traced_strength(&mut self, strength: crate::acoustics::Strength) {
        if let Some(acoustics) = self.acoustics.as_mut() {
            acoustics.strength = strength;
        }
    }

    // ---- the per-frame sound update ---------------------------------------------

    /// Updates sound, once per frame. See the module docs.
    pub fn update(&mut self) {
        self.update_occluded(None);
    }

    /// [`Self::update`] with EAX occlusion on, tested
    /// against the map's `sight` (`crate::occlusion`); `None` is off, as the
    /// client without EAX (a muffled voice clears at once).
    pub fn update_occluded(&mut self, sight: Option<&mut dyn crate::occlusion::SightRay>) {
        self.update_effects(sight.is_some(), sight);
    }

    /// [`Self::update`] with the client's environmental effects (EAX) on or
    /// off: `eax` gates the listener reverb, the room sends and occlusion;
    /// occlusion also needs the map's `sight`. Off, the listener takes the
    /// silent room and every room send its floor, as the client's switch.
    pub fn update_effects(
        &mut self,
        eax: bool,
        sight: Option<&mut dyn crate::occlusion::SightRay>,
    ) {
        self.device.update();
        if self.device.fatal_error_occurred() && !self.device.is_null() {
            tracing::warn!("audio: A serious sound error occurred, turning off sound.");
            self.sounds.clear();
            self.music = MusicPlayer::default();
            self.fades = Fades::default();
            self.device = Box::new(NullDevice);
            return;
        }
        if !self.device.is_ready() || self.device.is_null() {
            return;
        }
        let now = u32::try_from(self.origin.elapsed().as_millis() & 0xFFFF_FFFF).unwrap_or(0);
        let dt = now.wrapping_sub(self.last).min(MAX_DT_MS);
        self.last = now;
        self.now = now;

        self.load_tables();
        self.finish_reads();
        self.finish_decodes();
        self.check_for_deletion();
        self.update_scripts();
        let sight = sight.filter(|_| eax);
        let traced = self.update_acoustics(dt, sight.as_deref());
        self.update_voices(dt, eax, traced, sight);
        self.update_listener_reverb(eax, traced);
        let mut music = std::mem::take(&mut self.music);
        let mut ctx = self.music_ctx(now);
        music.update(&mut ctx);
        music.update_volume(&mut ctx);
        self.music = music;
        self.mixer.update(now);
        self.fades.update(self.device.as_mut(), now);
        self.update_perf_scale(dt);
    }

    // ---- internals -----------------------------------------------------

    fn music_ctx(&mut self, now: u32) -> MusicCtx<'_> {
        let category_volume = self
            .env
            .categories
            .get(crate::music::MUSIC_CATEGORY_ID)
            .map(|c| c.volume_millibels);
        MusicCtx {
            device: self.device.as_mut(),
            files: self.files.as_mut(),
            mixer: &self.mixer,
            category_volume,
            fades: &mut self.fades,
            now,
        }
    }

    fn next_handle(&mut self) -> SoundHandle {
        self.next_handle = self.next_handle.wrapping_add(1);
        SoundHandle(self.next_handle)
    }

    /// A waiting sound's handle kept, or a new one.
    fn handle_or_next(&mut self, reuse: Option<SoundHandle>) -> SoundHandle {
        match reuse {
            Some(h) => h,
            None => self.next_handle(),
        }
    }

    /// A cached file, read on first use; `None` while it is on its way. An
    /// audio file's use is
    /// stamped, and the raw cache trimmed to its limit (module docs).
    fn file(&mut self, file_id: u32) -> Option<&Cached> {
        self.use_clock = self.use_clock.wrapping_add(1);
        let now = self.use_clock;
        if let Some(Cached::Audio(_, used)) = self.files_cache.get_mut(&file_id) {
            *used = now;
        } else if !self.files_cache.contains_key(&file_id) {
            let cached = match self.files.read(file_id) {
                Poll::Pending => return None,
                Poll::Ready(Some(bytes)) if is_script(&bytes) => {
                    match SoundScript::from_container(&bytes) {
                        Ok(script) => Cached::Script(Arc::new(script)),
                        Err(e) => {
                            tracing::debug!(file_id, error = %e, "audio: script will not load");
                            Cached::Missing
                        }
                    }
                }
                Poll::Ready(Some(bytes)) => {
                    self.raw_bytes = self.raw_bytes.saturating_add(bytes.len());
                    Cached::Audio(bytes, now)
                }
                Poll::Ready(None) => {
                    tracing::debug!(file_id, "audio: sound file missing");
                    Cached::Missing
                }
            };
            self.files_cache.insert(file_id, cached);
            self.evict_raw(file_id);
        }
        self.files_cache.get(&file_id)
    }

    /// Replaces `file_id`'s entry, keeping the raw byte count.
    fn set_cached(&mut self, file_id: u32, cached: Cached) {
        if let Some(Cached::Audio(bytes, _)) = self.files_cache.insert(file_id, cached) {
            self.raw_bytes = self.raw_bytes.saturating_sub(bytes.len());
        }
    }

    /// The least recently used audio files' bytes dropped while the raw
    /// cache is over its limit ([`CACHE_LIMITS`]); `keep` (the file just
    /// read) stays even when it alone is over.
    fn evict_raw(&mut self, keep: u32) {
        while self.raw_bytes > CACHE_LIMITS.1 {
            let victim = self
                .files_cache
                .iter()
                .filter_map(|(&id, c)| match c {
                    Cached::Audio(_, used) if id != keep => Some((id, *used)),
                    _ => None,
                })
                .min_by_key(|&(_, used)| used)
                .map(|(id, _)| id);
            let Some(id) = victim else {
                break;
            };
            if let Some(Cached::Audio(bytes, _)) = self.files_cache.remove(&id) {
                self.raw_bytes = self.raw_bytes.saturating_sub(bytes.len());
            }
        }
    }

    /// Forget `file_id` now: its raw bytes and, when no voice holds it,
    /// its decoded buffer. A playing voice keeps its own reference; a later
    /// play reads the file again. For a file that will not be played again
    /// (a TTS line's in-memory id).
    pub fn forget_file(&mut self, file_id: u32) {
        if let Some(Cached::Audio(bytes, _)) = self.files_cache.remove(&file_id) {
            self.raw_bytes = self.raw_bytes.saturating_sub(bytes.len());
        }
        if self
            .decoded
            .get(&file_id)
            .is_some_and(|d| Arc::strong_count(&d.pcm) == 1)
            && let Some(d) = self.decoded.remove(&file_id)
        {
            self.decoded_bytes = self.decoded_bytes.saturating_sub(d.pcm.client_bytes());
        }
    }

    /// Whether the engine holds anything for `file_id`: its bytes, its decoded
    /// buffer, a not-found mark, or a read or decode in flight. A caller that forgot a
    /// file asks this until it is `false` ([`Self::forget_file`] keeps a buffer
    /// a voice still holds, and a decode in flight files its buffer later).
    #[must_use]
    pub fn holds_file(&self, file_id: u32) -> bool {
        self.files_cache.contains_key(&file_id)
            || self.decoded.contains_key(&file_id)
            || self.waiting.contains_key(&file_id)
            || self.unread.contains_key(&file_id)
    }

    /// The decoded buffer for `file_id`, if the cache has it.
    fn cached_pcm(&mut self, file_id: u32) -> Option<Arc<Pcm>> {
        self.use_clock = self.use_clock.wrapping_add(1);
        let d = self.decoded.get_mut(&file_id)?;
        d.used = self.use_clock;
        Some(Arc::clone(&d.pcm))
    }

    /// Files a finished decode in the cache.
    fn insert_decoded(&mut self, file_id: u32, pcm: Pcm) -> Arc<Pcm> {
        let pcm = Arc::new(pcm);
        self.use_clock = self.use_clock.wrapping_add(1);
        self.decoded_bytes = self.decoded_bytes.saturating_add(pcm.client_bytes());
        self.decoded.insert(
            file_id,
            Decoded {
                pcm: Arc::clone(&pcm),
                used: self.use_clock,
            },
        );
        self.evict();
        pcm
    }

    /// Whether sounds still wait for the category table ([`CATEGORY_HOLD_MS`]).
    const fn holds_for_categories(&self) -> bool {
        self.categories_due && self.now < CATEGORY_HOLD_MS
    }

    /// The files that came since the last tick start the sounds waiting on
    /// them. A momentary sound too late is dropped first (module docs); a
    /// file no sound waits on any more is not asked for again.
    fn finish_reads(&mut self) {
        let now = self.now;
        for (file_id, mut handles) in std::mem::take(&mut self.unread) {
            // Here already: only the category table keeps its sounds, and
            // that wait makes none of them late.
            let here = self.files_cache.contains_key(&file_id);
            handles.retain(|h| {
                let late = self.sounds.get(h).is_none_or(|s| {
                    !here && s.info.momentary() && now.wrapping_sub(s.start) > LATE_MS
                });
                if late {
                    self.sounds.remove(h);
                }
                !late
            });
            if handles.is_empty() {
                continue;
            }
            if self.file(file_id).is_none() || self.holds_for_categories() {
                self.unread.insert(file_id, handles);
                continue;
            }
            for handle in handles {
                let Some(sound) = self.sounds.remove(&handle) else {
                    continue;
                };
                let started = self.begin(file_id, sound.info, Some(handle));
                if let (Some(_), Kind::Unread(vars)) = (started, sound.kind) {
                    for (key, value) in vars {
                        self.set_script_var(handle, key, value);
                    }
                }
            }
        }
    }

    /// Decode completion: decodes that finished since the last
    /// tick start the sounds waiting on them.
    fn finish_decodes(&mut self) {
        let done: Vec<_> = match &self.decoder {
            Some(worker) => worker.finished().collect(),
            None => return,
        };
        for d in done {
            let pcm = match d.result {
                Ok(pcm) => Some(self.insert_decoded(d.file_id, pcm)),
                Err(e) => {
                    tracing::debug!(file_id = d.file_id, error = %e, "audio: decode failed");
                    self.set_cached(d.file_id, Cached::Missing);
                    None
                }
            };
            for handle in self.waiting.remove(&d.file_id).unwrap_or_default() {
                let Some(sound) = self.sounds.remove(&handle) else {
                    continue;
                };
                if let Some(pcm) = &pcm {
                    let _ = self.launch(&SoundData::Pcm(Arc::clone(pcm)), sound.info, Some(handle));
                }
            }
        }
    }

    /// Cache size update: evict unreferenced buffers, least recently used
    /// first, while over the limit.
    fn evict(&mut self) {
        while self.decoded_bytes >= CACHE_LIMITS.0 {
            let victim = self
                .decoded
                .iter()
                .filter(|(_, d)| Arc::strong_count(&d.pcm) == 1)
                .min_by_key(|(_, d)| d.used)
                .map(|(&id, _)| id);
            let Some(id) = victim else {
                break;
            };
            if let Some(d) = self.decoded.remove(&id) {
                self.decoded_bytes = self.decoded_bytes.saturating_sub(d.pcm.client_bytes());
            }
        }
    }

    /// The client's sound play.
    fn isnd_play(&mut self, file_id: u32, mut info: Info) -> Option<SoundHandle> {
        if self.device.is_null() {
            return None;
        }
        let no_handle = info.flags & flags::NO_HANDLE != 0;
        if no_handle {
            info.flags |= flags::NO_HANDLE_PLAYED;
        }
        info.init();
        let handle = self.begin(file_id, info, None)?;
        if no_handle { None } else { Some(handle) }
    }

    /// Starts a sound from its file, or has it wait for the file. `reuse`
    /// keeps a waiting sound's handle.
    fn begin(
        &mut self,
        file_id: u32,
        info: Info,
        reuse: Option<SoundHandle>,
    ) -> Option<SoundHandle> {
        let hold = self.holds_for_categories();
        match self.file(file_id).filter(|_| !hold) {
            Some(Cached::Script(script)) => {
                let script = Arc::clone(script);
                Some(self.start_script(script, info, reuse))
            }
            Some(Cached::Audio(bytes, _)) => {
                let bytes = Arc::clone(bytes);
                self.start_voice(file_id, &bytes, info, reuse)
            }
            Some(Cached::Missing) => None,
            None => {
                let handle = self.handle_or_next(reuse);
                self.unread.entry(file_id).or_default().push(handle);
                let priority = info.priority();
                self.sounds.insert(
                    handle,
                    Sound {
                        info,
                        kind: Kind::Unread(Vec::new()),
                        priority,
                        start: self.now,
                    },
                );
                Some(handle)
            }
        }
    }

    /// Script play: the context created. `reuse` keeps a waiting sound's
    /// handle.
    fn start_script(
        &mut self,
        script: Arc<SoundScript>,
        info: Info,
        reuse: Option<SoundHandle>,
    ) -> SoundHandle {
        let ctx = Context::create(
            [info.position.x, info.position.y, info.position.z],
            info.radius,
            info.flags,
        );
        let handle = self.handle_or_next(reuse);
        let priority = info.priority();
        let distant = info.distant;
        let late = match info.late {
            Late::Starts => Late::Starts,
            Late::ByType | Late::Dropped => Late::Dropped,
        };
        self.sounds.insert(
            handle,
            Sound {
                info,
                kind: Kind::Script(Box::new(Script {
                    ctx: Box::new(ctx),
                    script,
                    due: self.now,
                    children: Vec::new(),
                    music: None,
                    distant,
                    late,
                })),
                priority,
                start: self.now,
            },
        );
        handle
    }

    /// The live voices filed under `category`.
    fn category_count(&self, category: u32) -> u32 {
        let n = self
            .sounds
            .values()
            .filter(|s| matches!(s.kind, Kind::Voice { .. }) && s.info.category == category)
            .count();
        u32::try_from(n).unwrap_or(u32::MAX)
    }

    fn voice_count(&self) -> usize {
        self.sounds
            .values()
            .filter(|s| matches!(s.kind, Kind::Voice { .. }))
            .count()
    }

    /// The cache's play (MP3 arm) and the sound's start. `reuse` keeps a
    /// waiting sound's handle.
    fn start_voice(
        &mut self,
        file_id: u32,
        bytes: &Arc<[u8]>,
        mut info: Info,
        reuse: Option<SoundHandle>,
    ) -> Option<SoundHandle> {
        // Admission.
        if info.discardable()
            && self.mixer.type_volume(SoundType::from_flags(info.flags)) <= MIN_MILLIBELS
        {
            return None;
        }
        if should_stream(bytes, info.flags) {
            info.flags |= flags::STREAMING;
            return self.launch(&SoundData::Stream(stream_payload(bytes)), info, reuse);
        }
        if let Some(pcm) = self.cached_pcm(file_id) {
            return self.launch(&SoundData::Pcm(pcm), info, reuse);
        }
        // Not decoded yet. Without a worker, decode here.
        if self.decoder.is_none() {
            let pcm = match decode_full(bytes) {
                Ok(pcm) => self.insert_decoded(file_id, pcm),
                Err(e) => {
                    tracing::debug!(file_id, error = %e, "audio: decode failed");
                    self.set_cached(file_id, Cached::Missing);
                    return None;
                }
            };
            return self.launch(&SoundData::Pcm(pcm), info, reuse);
        }
        // One decode per file; the sound waits on it. A new decode for
        // a discardable sound only below the cache-miss budget's decodes in flight
        // (one per waited-on file).
        if !self.waiting.contains_key(&file_id) {
            let max_misses = quality_profile(self.quality).max_cache_misses;
            if info.discardable() && self.waiting.len() >= max_misses {
                return None;
            }
            if !self
                .decoder
                .as_ref()
                .is_some_and(|w| w.request(file_id, Arc::clone(bytes)))
            {
                return None;
            }
        }
        let handle = self.handle_or_next(reuse);
        self.waiting.entry(file_id).or_default().push(handle);
        let priority = info.priority();
        self.sounds.insert(
            handle,
            Sound {
                info,
                kind: Kind::Loading,
                priority,
                start: self.now,
            },
        );
        Some(handle)
    }

    /// The sound's start once its buffer exists:
    /// the mono rule, the inaudible-at-start rule, the 256 cap, the category
    /// gate, then the device. `reuse` keeps a waiting sound's handle.
    fn launch(
        &mut self,
        data: &SoundData,
        mut info: Info,
        reuse: Option<SoundHandle>,
    ) -> Option<SoundHandle> {
        if let SoundData::Pcm(pcm) = data
            && pcm.format.channels > 1
            && info.flags & flags::POSITIONAL != 0
        {
            // A 3-D sound that is not mono plays 2-D.
            info.flags &= !(flags::POSITIONAL | flags::MOVABLE);
        }
        let stream = matches!(data, SoundData::Stream(_));
        let positional = info.flags & flags::POSITIONAL != 0;
        let looping = info.flags & (flags::LOOPING | flags::TIMED_LOOP) != 0;
        if positional
            && !looping
            && !stream
            && let Some(l) = &self.listener
            && !listener::audible(
                info.flags,
                info.radius,
                listener::distance_sq(l, info.position),
            )
        {
            return None;
        }
        let priority = info.priority();
        if self.voice_count() >= MAX_VOICES {
            let lowest = self
                .sounds
                .iter()
                .filter(|(_, s)| matches!(s.kind, Kind::Voice { .. }))
                .min_by_key(|(h, s)| (s.priority, std::cmp::Reverse(**h)))
                .map(|(h, s)| (*h, s.priority));
            match lowest {
                Some((h, p)) if priority > p => self.stop(h, 0),
                _ => return None,
            }
        }
        let cap = self.caps.get(&info.category).copied().unwrap_or(u32::MAX);
        if self.category_count(info.category) >= cap {
            return None;
        }
        let (mb, pan) = voice_mix(
            &self.mixer,
            &self.env.categories,
            self.listener.as_ref(),
            &info,
        );
        let start = VoiceStart {
            millibels: mb,
            pan,
            frequency_scale: if info.flags & flags::PITCH_SET != 0 && info.pitch > 0.0 {
                info.pitch
            } else {
                1.0
            },
            looping,
            lowpass_hz: info.distant.map(|d| d.lowpass_hz),
        };
        let voice = self.device.play(data, &start)?;
        let handle = self.handle_or_next(reuse);
        self.sounds.insert(
            handle,
            Sound {
                info,
                kind: Kind::Voice {
                    voice,
                    last_mb: mb,
                    last_pan: pan,
                    last_envelope: self.now,
                    occlusion: crate::occlusion::VoiceOcclusion::default(),
                    last_occlusion: 0,
                    last_muffle: None,
                    last_air: 0.0,
                    last_room: MIN_MILLIBELS,
                },
                priority,
                start: self.now,
            },
        );
        Some(handle)
    }

    /// The deletion check. In place (`retain`), no list.
    fn check_for_deletion(&mut self) {
        let now = self.now;
        let device = self.device.as_mut();
        self.sounds.retain(|_, sound| {
            let Kind::Voice { voice, .. } = sound.kind else {
                return true;
            };
            let timed_out = sound.info.flags & flags::TIMED_LOOP != 0
                && now.wrapping_sub(sound.start) >= sound.info.loop_ms;
            if timed_out {
                device.stop(voice);
                return false;
            }
            device.is_playing(voice)
        });
    }

    /// The script update: every due context once, in due order.
    /// The due list is a kept scratch buffer.
    fn update_scripts(&mut self) {
        let now = self.now;
        let mut due = std::mem::take(&mut self.due_scratch);
        due.clear();
        due.extend(self.sounds.iter().filter_map(|(h, s)| match &s.kind {
            Kind::Script(sc) if now.wrapping_sub(sc.due).cast_signed() >= 0 => Some((sc.due, *h)),
            _ => None,
        }));
        due.sort_by_key(|&(d, h)| (d.wrapping_sub(now).cast_signed(), h));
        for &(_, h) in &due {
            self.run_script(h);
        }
        self.due_scratch = due;
    }

    /// One run of a script context and its effects.
    fn run_script(&mut self, handle: SoundHandle) {
        let Some(mut sound) = self.sounds.remove(&handle) else {
            return;
        };
        let Kind::Script(script) = &mut sound.kind else {
            self.sounds.insert(handle, sound);
            return;
        };
        // Reap: finished children, then a finished music handle.
        script.children.retain(|c| self.sounds.contains_key(c));
        if let Some(m) = script.music
            && !self.music.is_playing(m)
        {
            script.music = None;
        }
        script
            .ctx
            .set_live_voices(u32::try_from(script.children.len()).unwrap_or(u32::MAX));
        script.ctx.set_music_playing(script.music.is_some());
        let code = Arc::clone(&script.script);
        let outcome = script.ctx.run(&code, &mut self.env);
        // A run that set a reverb preset registers the sound as a listener
        // reverb source (`crate::reverb`).
        if script.ctx.take_eax_registration() {
            self.reverb.register(handle);
        }
        let extra = sound.info.extra;
        for effect in outcome.effects {
            self.apply_effect(effect, &code, script, extra);
        }
        if outcome.delay_ms == 0 {
            // Deleted with its context; nothing it started is live.
            return;
        }
        script.due = self.now.wrapping_add(outcome.delay_ms);
        self.sounds.insert(handle, sound);
    }

    /// One effect a run returned.
    fn apply_effect(
        &mut self,
        effect: Effect,
        code: &SoundScript,
        script: &mut Script,
        extra: i32,
    ) {
        match effect {
            Effect::PlaySound(req) => {
                let Some(file_id) = code.file_id(req.name_index) else {
                    tracing::debug!(name = ?req.name, "audio: PLAY names no file id");
                    return;
                };
                let mut info = Info::from_request(&req, extra).with_distant(script.distant);
                info.late = script.late;
                if let Some(child) = self.isnd_play(file_id, info) {
                    script.children.push(child);
                }
            }
            Effect::PlayMusic(req) => self.play_music(&req, code, script),
            Effect::StopMusic => {
                let now = self.now;
                let mut music = std::mem::take(&mut self.music);
                music.stop(&mut self.music_ctx(now));
                self.music = music;
            }
            Effect::MusicFade { ms } => {
                let now = self.now;
                let mut music = std::mem::take(&mut self.music);
                music.fade(ms, &mut self.music_ctx(now));
                self.music = music;
            }
            Effect::TriggerEvent(key) => self.triggers.push(key.cast_unsigned()),
            Effect::ScaleVolume {
                volume,
                percent,
                base,
            } => {
                // Duck a bus. The scale is the middle operand (it is the one
                // divided by 100). Assumed: type is the deepest and ms the
                // topmost.
                let ty = SoundType::from_flags(base.cast_unsigned());
                let ms = u32::try_from(volume).unwrap_or(0);
                self.mixer.scale_volume(ty, percent, ms, self.now);
            }
            // The global occlusion cap ramps to `percent` over `value` ms
            // (`crate::reverb`).
            Effect::ScaleEaxOcclusion { percent, value } => {
                let ms = u32::try_from(value).unwrap_or(0);
                self.reverb.scale_global_occlusion(percent, ms, self.now);
            }
            // Artistry is not implemented.
            Effect::SetArtistryData { .. } => {}
        }
    }

    /// Music play: close the context's previous
    /// handle, queue the track.
    fn play_music(&mut self, req: &MusicRequest, code: &SoundScript, script: &mut Script) {
        let Some(file_id) = code.file_id(req.name_index) else {
            tracing::debug!(name = ?req.name, "audio: PLAY_MUSIC names no file id");
            return;
        };
        let now = self.now;
        let mut music = std::mem::take(&mut self.music);
        {
            let mut ctx = self.music_ctx(now);
            if let Some(old) = script.music.take() {
                music.close(old, &mut ctx);
            }
            let id = music.play(
                file_id,
                req.flags,
                req.volume_millibels,
                Envelope::new(req.volume_envelope.clone()),
                &mut ctx,
            );
            script.music = Some(id);
        }
        self.music = music;
    }

    /// Stops a sound already taken out of the table, over `ms`.
    fn stop_sound(&mut self, sound: Sound, ms: u32) {
        match sound.kind {
            Kind::Voice { voice, last_mb, .. } => {
                if ms == 0 {
                    self.device.stop(voice);
                } else {
                    self.fades.start(voice, last_mb, ms, self.now);
                }
            }
            Kind::Script(script) => {
                // Context stop: children over `ms`, music closed.
                for child in script.children {
                    self.stop(child, ms);
                }
                if let Some(m) = script.music {
                    let now = self.now;
                    let mut music = std::mem::take(&mut self.music);
                    music.close(m, &mut self.music_ctx(now));
                    self.music = music;
                }
            }
            // Its handle drops out of the waiting list when the decode or the
            // file lands.
            Kind::Loading | Kind::Unread(_) => {}
        }
    }

    /// The traced sound's frame. Whether it is in force: on, in a map.
    fn update_acoustics(
        &mut self,
        dt: u32,
        sight: Option<&dyn crate::occlusion::SightRay>,
    ) -> bool {
        let (Some(acoustics), Some(sight), Some(listener)) =
            (self.acoustics.as_mut(), sight, self.listener.as_ref())
        else {
            return false;
        };
        let voices = self
            .sounds
            .iter()
            .filter(|(_, s)| {
                matches!(s.kind, Kind::Voice { .. }) && s.info.flags & flags::POSITIONAL != 0
            })
            .map(|(&handle, s)| (handle, s.info.position))
            .collect();
        acoustics.update(sight, listener.position, voices, (self.now, dt));
        true
    }

    /// Updates the envelopes; then every voice's computed volume and pan is
    /// pushed when it changed. Computed from a borrow of each voice, in place;
    /// no handle list, no `Info` clone.
    fn update_voices(
        &mut self,
        dt: u32,
        eax: bool,
        traced: bool,
        sight: Option<&mut dyn crate::occlusion::SightRay>,
    ) {
        let envelope_ms = quality_profile(self.quality).envelope_ms;
        let now = self.now;
        let quality = self.quality;
        // The global occlusion cap steps before the voices take it.
        self.reverb.update_global_occlusion(now);
        let cap = self.reverb.global_occlusion_millibels();
        let Self {
            sounds,
            mixer,
            env,
            listener,
            device,
            occlusion_rng,
            acoustics,
            ..
        } = self;
        let acoustics = acoustics.as_ref().filter(|_| traced);
        let ears = acoustics
            .map(|a| a.strength)
            .zip(listener.as_ref().map(|l| l.position));
        // The per-voice occlusion, while on and
        // with a listener; the frame's ray count starts at 0.
        let mut frame = match (sight, listener.as_ref()) {
            (Some(sight), Some(l)) => Some(crate::occlusion::OcclusionFrame {
                sight,
                listener: l.position,
                now_ms: now,
                dt_ms: dt,
                quality,
                rays: 0,
                rng: *occlusion_rng,
            }),
            _ => None,
        };
        for (&handle, sound) in sounds.iter_mut() {
            let Kind::Voice {
                voice,
                last_mb,
                last_pan,
                last_envelope,
                occlusion,
                last_occlusion,
                last_muffle,
                last_air,
                last_room,
            } = &mut sound.kind
            else {
                continue;
            };
            let positional = sound.info.flags & flags::POSITIONAL != 0;
            // A voice's occlusion is its own or the global cap, whichever
            // is deeper.
            let muffle = acoustics.and_then(|a| a.gains(handle));
            let occluded = match (muffle, frame.as_mut()) {
                // The cap bounds the traced gains too; the reverb send
                // follows their middle: less than the lows, or the echo of a
                // muffled voice would drown it.
                (Some(gains), _) => {
                    let middle = send_muffle(device.as_mut(), *voice, gains, cap, last_muffle);
                    crate::mixer::range_to_millibels(middle)
                }
                (None, Some(f)) if positional => occlusion.step(sound.info.position, f).min(cap),
                _ => 0,
            };
            if muffle.is_none() && (*last_occlusion != occluded || last_muffle.is_some()) {
                *last_occlusion = occluded;
                *last_muffle = None;
                device.update_occlusion(*voice, occluded);
            }
            send_air(device.as_mut(), *voice, &sound.info, ears, last_air);
            let effects = env
                .categories
                .resolve(sound.info.category)
                .map_or(0, |c| c.effects_millibels);
            let room = crate::device::room_send_millibels(eax, positional, effects, occluded);
            if *last_room != room {
                *last_room = room;
                device.update_room_send(*voice, room);
            }
            let voice = *voice;
            let since = now.wrapping_sub(*last_envelope);
            let info = &mut sound.info;
            let mut new_pitch = None;
            if since >= envelope_ms
                && info.flags
                    & (flags::VOLUME_ENVELOPE | flags::PITCH_ENVELOPE | flags::PAN_ENVELOPE)
                    != 0
            {
                *last_envelope = now;
                new_pitch = step_envelopes(info, since);
            }
            let mix = voice_mix(mixer, &env.categories, listener.as_ref(), info);
            send_mix(device.as_mut(), voice, mix, last_mb, last_pan);
            if let Some(p) = new_pitch
                && p > 0.0
            {
                device.update_frequency(voice, p);
            }
        }
        if let Some(f) = frame {
            *occlusion_rng = f.rng;
        }
    }

    /// The listener reverb update (`crate::reverb`): each registered
    /// script's preset weighted by its sound's play volume (the per-handle
    /// volume, [`Self::set_sound_volume`]); a changed listener goes to the
    /// device.
    ///
    /// While the traced sound is in force (`traced`), its room stands in for
    /// the blend, which is still kept and comes back after it.
    fn update_listener_reverb(&mut self, eax: bool, traced: bool) {
        let sounds = &self.sounds;
        let mut push = self.reverb.update(eax, |h| match sounds.get(&h) {
            Some(Sound {
                kind: Kind::Script(s),
                info,
                ..
            }) => Some((s.ctx.eax_preset(), info.extra)),
            _ => None,
        });
        let room = self
            .acoustics
            .as_ref()
            .filter(|_| traced)
            .zip(self.listener.as_ref())
            .and_then(|(a, listener)| a.room(listener));
        if let Some(room) = &room {
            push = None;
            if self.traced_room.as_ref() != Some(room) {
                self.device.update_traced_room(room);
            }
        } else if self.traced_room.is_some() && push.is_none() && eax {
            push = Some(*self.reverb.current());
        }
        self.traced_room = room;
        if let Some(reverb) = push {
            tracing::debug!(
                room = reverb.room,
                decay = reverb.decay_time,
                reverb = reverb.reverb,
                "audio: listener reverb"
            );
            self.device.update_listener_effects(&reverb);
        }
    }

    /// The listener reverb: the presets, the sources and the listener in
    /// force (`crate::reverb`).
    #[must_use]
    pub const fn listener_reverb(&self) -> &crate::reverb::ListenerReverb {
        &self.reverb
    }

    /// The load-driven performance scale and the per-category caps.
    #[expect(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "voice counts and caps are small integers"
    )]
    fn update_perf_scale(&mut self, dt: u32) {
        let max = quality_profile(self.quality).max_sounds as f32;
        let n = self.voice_count() as f32;
        let target = 1.0 - (n / max).clamp(0.0, 1.0);
        let dt_s = dt as f32 / 1000.0;
        let scale = self.perf_scale;
        self.perf_scale = if target > scale + PERF_BAND {
            scale + (target - scale).min(PERF_RECOVER) * dt_s
        } else if target < scale - PERF_BAND {
            scale - (scale - target).min(PERF_BACKOFF) * dt_s
        } else {
            scale
        }
        .clamp(0.0, 1.0);
        let any_solo = self.env.categories.iter().any(|c| c.solo);
        for category in self.env.categories.iter() {
            if category.mute || (any_solo && !category.solo) {
                continue;
            }
            let span = category.max_sounds.saturating_sub(category.min_sounds) as f32;
            let cap = (self.perf_scale * span + category.min_sounds as f32).round() as u32;
            let slot = self.caps.entry(category.id).or_insert(category.max_sounds);
            if cap.abs_diff(*slot) > CAP_HYSTERESIS {
                *slot = cap;
            }
        }
    }
}

/// One envelope tick of `info`, `since` ms after the last: volume, pitch
/// and pan stepped, each finished one's flag cleared. The new pitch, if it
/// changed.
fn step_envelopes(info: &mut Info, since: u32) -> Option<f32> {
    let mut new_pitch = None;
    if info.flags & flags::VOLUME_ENVELOPE != 0 {
        if let Some(v) = info.volume_envelope.step(since) {
            info.volume = envelope_millibels(v);
        }
        if info.volume_envelope.finished() {
            info.flags &= !flags::VOLUME_ENVELOPE;
        }
    }
    if info.flags & flags::PITCH_ENVELOPE != 0 {
        if let Some(v) = info.pitch_envelope.step(since) {
            info.pitch = v;
            new_pitch = Some(v);
        }
        if info.pitch_envelope.finished() {
            info.flags &= !flags::PITCH_ENVELOPE;
        }
    }
    if info.flags & flags::PAN_ENVELOPE != 0 {
        if let Some(v) = info.pan_envelope.step(since) {
            info.pan = v;
        }
        if info.pan_envelope.finished() {
            info.flags &= !flags::PAN_ENVELOPE;
        }
    }
    new_pitch
}

/// A voice's computed volume and pan: the client's volume, plus Eden's 3-D gain
/// and pan when it is positional and there is a listener. A free
/// function over the fields it reads, so the per-frame voice pass can borrow
/// each voice in place.
fn voice_mix(
    mixer: &Mixer,
    categories: &CategoryTable,
    listener: Option<&Listener>,
    info: &Info,
) -> (i32, Option<f32>) {
    let category = categories
        .resolve(info.category)
        .map(|c| c.volume_millibels);
    let mut mb = mixer.compute(info.flags, info.volume, info.extra, category);
    let mut pan = (info.flags & flags::PAN_SET != 0).then_some(info.pan);
    if info.flags & flags::POSITIONAL != 0
        && let Some(l) = listener
    {
        let (g, p) = listener::spatialise(l, info.position, info.flags, info.radius);
        mb = clamp_millibels(mb.saturating_add(gain_to_millibels(g)));
        pan = Some(p);
    }
    (mb, pan)
}

/// A linear gain as millibels, `2000·log10(g)`, without the 0.01 floor of
/// [`range_to_millibels`]: the 3-D gain reaches ~0.005 at the maximum
/// distance (−46 dB) and must not snap to silence earlier.
fn gain_to_millibels(g: f32) -> i32 {
    if g <= 0.0 {
        return MIN_MILLIBELS;
    }
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a gain in 0..=1 gives -inf..=0, clamped"
    )]
    let mb = (2000.0 * f64::from(g).log10()) as i32;
    clamp_millibels(mb)
}

/// An envelope value (carried as `f32`) as millibels.
#[expect(
    clippy::cast_possible_truncation,
    reason = "envelope millibels are -10000..=0"
)]
fn envelope_millibels(v: f32) -> i32 {
    clamp_millibels(v as i32)
}

#[cfg(test)]
mod tests;
