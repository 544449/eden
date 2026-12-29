//! The sound-script interpreter: 32 registers, a 32-slot operand stack, and
//! **effects returned as data**.
//!
//! # Nothing here plays anything
//!
//! [`Opcode::PlayMusic`] yields an [`Effect::PlayMusic`] carrying a
//! [`MusicRequest`]; [`Opcode::Play`] yields a [`VoiceRequest`]. Neither
//! touches a device, because Eden has none — the sound device seam comes
//! after this work, not before it.
//! An interpreter that returns requests is also the only version of this that
//! can be tested offline and independently of every other subsystem, which is
//! what the tests below do.
//!
//! Interpretation follows the original game's scripts. Three details below are
//! easy to get wrong and are called out where they occur:
//!
//! - The budget admits **499** instructions, not 500. See [`INSTRUCTION_BUDGET`].
//! - A stack underflow is survivable: outside [`Opcode::Wait`] it does not halt the
//!   context at all. Eden counts these as [`RunOutcome::soft_faults`] and carries on
//!   with the same substituted values as the client. See [`Context::soft_faults`].
//! - [`Opcode::Wait`] is the one exception: a `WAIT` with an empty stack or an
//!   out-of-range delay **does** halt.
//!
//! # How execution is bounded
//!
//! Four bounds, three of them the client's:
//!
//! 1. **Instructions per [`Context::run`] call**: [`INSTRUCTION_BUDGET`].
//!    A backward jump is the only loop construct the language has,
//!    so this is what makes non-termination impossible.
//! 2. **The operand stack** is a fixed `[i32; 32]`. A push beyond it is
//!    silently dropped and a pop beneath it is a counted soft fault; neither
//!    indexes out of the array.
//! 3. **Registers** are a fixed `[i32; 32]`; an index `>= 32` is replaced
//!    with 0, exactly as the client replaces it.
//! 4. **Envelope keys** are capped at [`MAX_ENVELOPE_KEYS`] per array. This
//!    one is **Eden's, not the client's**: a script looping over `ENV_VOLUME`
//!    would otherwise grow the array without limit across successive `run` calls.
//!    Drops are counted in [`RunOutcome::dropped_envelope_keys`] rather than
//!    being silent.
//!
//! No allocation is **sized** by a value read out of the script, but five
//! collections grow with what a script does:
//!
//! - the effect list, at most [`MAX_EFFECTS_PER_INSTRUCTION`] entries per
//!   instruction (two only for `SET_MUSIC_EVENT`, `0x20`), so bounded per run
//!   by the budget;
//! - the three envelope arrays, bounded by item 4;
//! - **the two key/value tables, which are not bounded.** Each `SET_KEYVAL`
//!   (`0x2c`) or `SET_GLOBAL_VAR` (`0x2e`) with a key not seen before adds an
//!   entry, and the key is script-computed, so a looping script can add up to
//!   one entry per instruction per run, run after run. The per-context table
//!   ([`Context`]) dies with its context. The global table
//!   ([`ScriptEnv::variables`]) is shared by every context and lives as long as
//!   the [`ScriptEnv`]. No entry is ever evicted.
//!
//! The generator is `eden_compat::client_random::ClientRandom`.

use std::collections::BTreeMap;

use eden_compat::client_random::ClientRandom;

use super::category::CategoryTable;
use super::script::{Instruction, Opcode, Operand, ScriptDecodeError, SoundScript, decode_at};

/// Registers per context: 32 × `u32`.
pub const REGISTER_COUNT: usize = 32;

/// Operand-stack slots: 32 × `u32`.
pub const STACK_CAPACITY: usize = 32;

/// Instructions one [`Context::run`] call may execute before the context is
/// halted.
///
/// **499, not 500.** The 499th instruction is the last to run.
pub const INSTRUCTION_BUDGET: u32 = 499;

/// Effects one instruction can append: **2**, from [`Opcode::SetMusicEvent`].
///
/// It writes two global keys, [`EVENT_ID_KEY`] and [`EVENT_PARAM_KEY`], and Eden
/// records each write as one [`Effect::SetArtistryData`]. Every other opcode
/// appends at most one. With [`INSTRUCTION_BUDGET`] this bounds Eden's effect list.
pub const MAX_EFFECTS_PER_INSTRUCTION: u32 = 2;

/// Lower bound the client clamps a [`Opcode::Wait`] delay to, and the value it
/// substitutes when the delay is out of range.
pub const WAIT_MIN_MS: i32 = 1;

/// Upper bound the client clamps a [`Opcode::Wait`] delay to.
pub const WAIT_MAX_MS: i32 = 300_000;

/// Quietest volume the script layer can express: -100 dB, the `DirectSound`
/// floor.
pub const MIN_MILLIBELS: i32 = -10_000;

/// Loudest volume the script layer can express: unity gain.
pub const MAX_MILLIBELS: i32 = 0;

/// Envelope keys one array will hold. **Eden's bound, not the client's** —
/// see the module docs, "How execution is bounded", item 4.
pub const MAX_ENVELOPE_KEYS: usize = 512;

/// Flag words [`Opcode::SetMode`] ORs in, indexed by the popped mode.
pub const MODE_FLAGS: [u32; 3] = [0x0000_0000, 0x0000_1400, 0x0000_1C00];

/// Pitch scale bounds, `0.2 ..= 2.0`, of opcodes `0x10` and `ENV_PITCH`
/// (`0x16`).
pub const PITCH_RANGE: (f32, f32) = (0.2, 2.0);

/// Pan bounds, `-1.0 ..= 1.0`, of opcodes `0x0e` and `ENV_PAN`.
pub const PAN_RANGE: (f32, f32) = (-1.0, 1.0);

/// Volume-ratio bounds, `0.0 ..= 1.0`, of opcode `0x0f`, before the ratio is
/// converted to millibels.
pub const VOLUME_RANGE: (f32, f32) = (0.0, 1.0);

/// The longest [`Opcode::MusicFade`] time, in milliseconds: a longer one is
/// clamped to it, and the operand is taken as unsigned, so a negative one is
/// clamped too.
pub const MUSIC_FADE_MAX_MS: u32 = 3_500;

/// The creation-flag bits a new context keeps; the rest are dropped.
const CREATE_FLAGS_MASK: u32 = 0x8001_A000;

/// Global key `"eventid"`: the music event. [`Opcode::PushEventId`] reads it,
/// and [`Opcode::SetMusicEvent`] writes it.
pub const EVENT_ID_KEY: u32 = 0x4DD9_5B92;

/// Global key `"evtparm"`: the event's parameter. [`Opcode::PushEventParam`]
/// and [`Opcode::TestEventParamBit`] read it, and
/// [`Opcode::SetMusicEvent`] zeroes it.
pub const EVENT_PARAM_KEY: u32 = 0x9735_747C;

/// Global key `"mission"`: the mission id. **No opcode is dedicated to it.**
/// The host sets it at map load ([`ScriptEnv::set_mission_id`]), a script reads
/// it with `GET_GLOBAL_VAR`, and a script's generic `SET_GLOBAL_VAR` can overwrite
/// it, because it is an ordinary entry of the global table.
pub const MISSION_ID_KEY: u32 = 0x9F04_60BA;

/// The three global keys whose writes are forwarded to Artistry, in Artistry
/// slot order: [`EVENT_ID_KEY`], [`EVENT_PARAM_KEY`] and [`MISSION_ID_KEY`] go
/// to slots 0, 1 and 2. See [`Effect::SetArtistryData`].
pub const ARTISTRY_KEYS: [u32; 3] = [EVENT_ID_KEY, EVENT_PARAM_KEY, MISSION_ID_KEY];

/// Delay when the context is finished and nothing it started is still audible.
pub const DELAY_FINISHED_MS: u32 = 0;

/// Delay when the context is finished but a voice or music it started is still
/// playing.
pub const DELAY_STILL_PLAYING_MS: u32 = 100;

/// Delay of [`Opcode::WaitPlayback`] while playback is live.
pub const DELAY_BLOCKED_MS: u32 = 500;

/// Where a context is in its byte-code.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Pc {
    /// A byte offset into the script's byte-code.
    At(u32),
    /// Halted or faulted. Running a halted context does nothing and reports
    /// [`StopReason::Halted`].
    Halted,
}

/// Why [`Context::run`] returned.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum StopReason {
    /// The context was already halted, or executed [`Opcode::End`].
    Halted,
    /// The program counter walked past the end of the byte-code without an
    /// `END`. The context is not halted, so this is a distinct state from
    /// [`StopReason::Halted`] — and reachable only through a jump, because the
    /// loader appends an `END`.
    Ended,
    /// [`Opcode::Wait`] yielded. Re-enter after [`RunOutcome::delay_ms`].
    Wait,
    /// [`Opcode::WaitPlayback`] found a voice or music still live.
    BlockedOnPlayback,
    /// [`INSTRUCTION_BUDGET`] instructions ran. The context is halted.
    BudgetExhausted,
    /// The opcode byte was out of range, or its operand ran past the end of
    /// the byte-code. The context is halted.
    Fault(ScriptDecodeError),
}

/// One key of a parameter envelope.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct EnvelopeKey {
    /// The time operand the script popped, or 0 for the implicit key put in
    /// front of a first key at a non-zero time. Units not known.
    pub time: i32,
    /// The value. For the **volume** envelope this is millibels, carried as
    /// `f32` so one key type serves all three arrays; millibel magnitudes are
    /// exact in `f32`.
    pub value: f32,
}

/// Everything a [`Opcode::Play`] asks for, as data.
///
/// This is the snapshot of a voice: the flag word the setup opcodes
/// accumulated, plus the per-voice parameters, taken **before** `PLAY`
/// restores the saved flags and clears the envelopes.
#[derive(Clone, PartialEq, Debug)]
pub struct VoiceRequest {
    /// The constant-pool index the script popped.
    pub name_index: i32,
    /// That entry, if the index resolved. `None` means `PLAY` failed and
    /// started nothing.
    pub name: Option<String>,
    /// The accumulated sound flag word.
    pub flags: u32,
    /// Volume in millibels, `-10000..=0`.
    pub volume_millibels: i32,
    /// Pan, `-1.0..=1.0`.
    pub pan: f32,
    /// Pitch/frequency scale, `0.2..=2.0` once opcode `0x10` has set it
    /// (flag `0x200`); `0.0` before that.
    pub pitch: f32,
    /// The creation float [`Context::create`] took, until
    /// [`Opcode::SetSemitones`] overwrites it with its operand times 12.
    pub semitones: f32,
    /// The category id [`Opcode::SetCategory`] set.
    pub category: i32,
    /// The timed-loop duration in ms that [`Opcode::SetLoop`] stored;
    /// meaningful under flag `0x4000`.
    pub loop_ms: i32,
    /// The context's position.
    pub position: [f32; 3],
    /// The preset, if [`Opcode::SetEaxPreset`] set one.
    pub eax_preset: Option<i32>,
    /// Volume-envelope keys, in the order the script appended them.
    pub volume_envelope: Vec<EnvelopeKey>,
    /// Pan-envelope keys.
    pub pan_envelope: Vec<EnvelopeKey>,
    /// Pitch-envelope keys.
    pub pitch_envelope: Vec<EnvelopeKey>,
}

/// Everything a [`Opcode::PlayMusic`] asks for, as data.
///
/// This opcode is the only thing that starts music, so **this value is the
/// only route to music there is**.
#[derive(Clone, PartialEq, Debug)]
pub struct MusicRequest {
    /// The constant-pool index the script popped last (topmost).
    pub name_index: i32,
    /// That entry. `None` means no path was resolved and nothing is played.
    pub name: Option<String>,
    /// The three artistry tokens, in `PlayMusic`'s **parameter** order —
    /// deepest stack slot first. Artistry takes them **reversed**; Eden does
    /// not implement Artistry.
    pub artistry_tokens: [i32; 3],
    /// The flag word after `PlayMusic` forces the music type field:
    /// `(flags & !0xc) | 3`.
    pub flags: u32,
    /// The per-sound volume the script set, which reaches the track.
    pub volume_millibels: i32,
    /// The volume-envelope keys, ticked by the track at 50 ms.
    pub volume_envelope: Vec<EnvelopeKey>,
}

/// Something the script asked the engine to do.
///
/// Returned, never performed. The list is ordered: it is the order in which
/// the script asked.
#[derive(Clone, PartialEq, Debug)]
pub enum Effect {
    /// Start a voice.
    PlaySound(Box<VoiceRequest>),
    /// Start music. Reachable from [`Opcode::PlayMusic`] and from
    /// [`Opcode::Play`] on a context whose category field is the music type,
    /// `(flags & 0xf) == 3`.
    PlayMusic(Box<MusicRequest>),
    /// Stop the music.
    ///
    /// Note that this does **not** clear [`Context::music_playing`]: that is
    /// cleared at the *start of the next run*, once the music is no longer
    /// playing. Eden's caller reports that back through
    /// [`Context::set_music_playing`].
    StopMusic,
    /// Assumed: the event trigger `(x)`.
    TriggerEvent(i32),
    /// The music fade `(ms)` — opcode `0x26`: destroy every queued music
    /// instance before the current one, then fade the current one out over
    /// `ms`. `ms` is already clamped to [`MUSIC_FADE_MAX_MS`]. Nothing is
    /// written to the global table.
    MusicFade {
        /// The fade time, `0..=3500`.
        ms: u32,
    },
    /// Assumed: the volume scale `(...)`. The three operands are named by their
    /// stack position, not by a role: their meanings are not known.
    ScaleVolume {
        /// Topmost operand.
        volume: i32,
        /// The middle operand, divided by 100.
        percent: f32,
        /// Deepest operand.
        base: i32,
    },
    /// The EAX occlusion scale `(percent, value)`.
    ScaleEaxOcclusion {
        /// Topmost operand, divided by 100.
        percent: f32,
        /// The operand beneath it.
        value: i32,
    },
    /// A global-table write to one of [`ARTISTRY_KEYS`], which is also forwarded
    /// to Artistry. Reached from [`Opcode::SetGlobalVar`] and from both writes
    /// [`Opcode::SetMusicEvent`] makes.
    ///
    /// **Eden's record.** Slot 1 has no effect in the client; it is recorded so
    /// the write is visible to a host.
    SetArtistryData {
        /// Which of the three Artistry slots, `0..=2`.
        slot: u8,
        /// The value stored.
        value: i32,
    },
}

/// The generator every `RAND*` opcode draws from: the client's own
/// generator, `eden_compat::client_random::ClientRandom`, bit-exact.
///
/// There is **one** instance for all scripts, which is why it lives in
/// [`ScriptEnv`]. A comparison with the client has to inject the seed.
///
/// An alias rather than a type of its own: the name is re-exported from
/// [`crate::sound`] and used by the fuzz target.
pub type ScriptRng = ClientRandom;

/// The random draw `(lo, hi)`: one draw `x`, then `lo + x % (hi - lo + 1)`,
/// all in wrapping `u32` arithmetic. So `hi` is inclusive, and any span up to
/// `2^32 - 1` is an ordinary draw, including spans wider than `i32::MAX`.
///
/// **One deviation, documented.** For `lo = i32::MIN, hi = i32::MAX` the
/// divisor wraps to 0 and the client crashes. Eden takes the draw modulo
/// `2^32` instead and returns `lo + x` (wrapping). The state still advances
/// by one draw. `RAND` orders its operands before the call, so this is the
/// only zero-divisor input a script can reach.
fn get_unsigned(rng: &mut ClientRandom, lo: i32, hi: i32) -> i32 {
    let span = hi.wrapping_sub(lo).cast_unsigned().wrapping_add(1);
    let x = rng.next_u32();
    let offset = x.checked_rem(span).unwrap_or(x);
    lo.wrapping_add(offset.cast_signed())
}

/// Engine state the script reads and writes that is **not** per-context.
///
/// # Two key/value scopes, two tables
///
/// [`ScriptEnv::variables`] is the **global** table, and only opcodes
/// `0x2e`/`0x2f` reach it. Opcodes `0x2c`/`0x2d` read and write a table
/// **inside the context** instead. So a `SET_KEYVAL` is invisible to another
/// context and to `GET_GLOBAL_VAR`.
///
/// # The music globals are entries of that table
///
/// The event id, its parameter and the mission id are not fields: they are
/// [`EVENT_ID_KEY`], [`EVENT_PARAM_KEY`] and [`MISSION_ID_KEY`] in
/// [`ScriptEnv::variables`], so a script's `SET_GLOBAL_VAR` and the opcodes
/// that read them see one value. A missing key reads 0, which is what all
/// three start as.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct ScriptEnv {
    /// The global key/value table of opcodes `0x2e`/`0x2f`, shared by every
    /// context. See the type docs.
    pub variables: BTreeMap<u32, i32>,
    /// The generator every `RAND*` opcode draws from. See [`ScriptRng`].
    pub rng: ClientRandom,
    /// `CategorySettings.ini`, which `SET_CATEGORY` and a context's first
    /// `PLAY` consult. Empty until the host loads it; then every category
    /// resolves to type 0 and mode 0.
    pub categories: CategoryTable,
}

impl ScriptEnv {
    /// Sets the mission id, as the game does at map load: the global set of
    /// [`MISSION_ID_KEY`] to `id`.
    pub fn set_mission_id(&mut self, id: i32) {
        self.variables.insert(MISSION_ID_KEY, id);
    }

    /// The global get `(key)`. A missing key reads 0.
    fn global(&self, key: u32) -> i32 {
        self.variables.get(&key).copied().unwrap_or(0)
    }

    /// The global set `(key, value)`: the store, then for [`ARTISTRY_KEYS`] the
    /// forward Eden records as [`Effect::SetArtistryData`].
    fn set_global(&mut self, key: u32, value: i32, effects: &mut Vec<Effect>) {
        self.variables.insert(key, value);
        if let Some(slot) = ARTISTRY_KEYS.iter().position(|&k| k == key) {
            effects.push(Effect::SetArtistryData {
                slot: u8::try_from(slot).unwrap_or(0),
                value,
            });
        }
    }
}

/// What one [`Context::run`] call did.
#[derive(Clone, PartialEq, Debug)]
pub struct RunOutcome {
    /// Milliseconds until the caller should run this context again:
    /// [`DELAY_FINISHED_MS`], [`DELAY_STILL_PLAYING_MS`], [`DELAY_BLOCKED_MS`],
    /// or a clamped [`Opcode::Wait`] operand.
    pub delay_ms: u32,
    /// Why the run stopped.
    pub stop: StopReason,
    /// Instructions **completed**, at most [`INSTRUCTION_BUDGET`]. A
    /// [`Opcode::Wait`] or [`Opcode::WaitPlayback`] that yields and ends the
    /// run is **not** counted. So `PUSH 5; WAIT` reports 1. An `END` is counted.
    pub executed: u32,
    /// What the script asked for, in order.
    pub effects: Vec<Effect>,
    /// Transient faults during this run — see [`Context::soft_faults`].
    pub soft_faults: u32,
    /// Envelope keys refused by [`MAX_ENVELOPE_KEYS`] during this run.
    pub dropped_envelope_keys: u32,
}

/// One running instance of a [`SoundScript`].
///
/// Code is shared and immutable; a context carries its own
/// registers, stack and voice parameters.
#[derive(Clone, PartialEq, Debug)]
pub struct Context {
    pc: Pc,
    stack: [i32; STACK_CAPACITY],
    sp: usize,
    registers: [i32; REGISTER_COUNT],
    flags: u32,
    saved_flags: u32,
    volume_millibels: i32,
    pan: f32,
    pitch: f32,
    semitones: f32,
    loop_value: i32,
    position: [f32; 3],
    category: i32,
    eax_preset: Option<i32>,
    /// [`Opcode::SetEaxPreset`] ran since the scheduler last asked
    /// ([`Context::take_eax_registration`]).
    eax_pending: bool,
    /// Creation sets it to 3, which makes `PLAY` resolve a mode from the
    /// category on the context's first voice (see `play`).
    state: u32,
    volume_envelope: Vec<EnvelopeKey>,
    pan_envelope: Vec<EnvelopeKey>,
    pitch_envelope: Vec<EnvelopeKey>,
    /// The per-context key/value table of opcodes `0x2c`/`0x2d`. See
    /// [`ScriptEnv`], "Two key/value scopes, two tables".
    variables: BTreeMap<u32, i32>,
    live_voices: u32,
    music_playing: bool,
    soft_faults: u32,
    dropped_envelope_keys: u32,
}

impl Default for Context {
    fn default() -> Self {
        Self::new()
    }
}

impl Context {
    /// Creates a context, masking `create_flags`.
    ///
    /// The live flags and their restore copy both start at `(create_flags &
    /// 0x8001a000) | 1`; the state starts at 3; `creation_float` is what
    /// [`Opcode::SetSemitones`] later overwrites. Assumed: every other field is
    /// zero, so pan, pitch and volume start at 0.
    #[must_use]
    pub const fn create(position: [f32; 3], creation_float: f32, create_flags: u32) -> Self {
        let flags = (create_flags & CREATE_FLAGS_MASK) | 1;
        Self {
            pc: Pc::At(0),
            stack: [0; STACK_CAPACITY],
            sp: 0,
            registers: [0; REGISTER_COUNT],
            flags,
            saved_flags: flags,
            volume_millibels: MAX_MILLIBELS,
            pan: 0.0,
            pitch: 0.0,
            semitones: creation_float,
            loop_value: 0,
            position,
            category: 0,
            eax_preset: None,
            eax_pending: false,
            state: 3,
            volume_envelope: Vec::new(),
            pan_envelope: Vec::new(),
            pitch_envelope: Vec::new(),
            variables: BTreeMap::new(),
            live_voices: 0,
            music_playing: false,
            soft_faults: 0,
            dropped_envelope_keys: 0,
        }
    }

    /// [`Context::create`] with no creation flags, at the origin, with a
    /// creation float of 0.
    #[must_use]
    pub const fn new() -> Self {
        Self::create([0.0; 3], 0.0, 0)
    }

    /// The position.
    #[must_use]
    pub const fn position(&self) -> [f32; 3] {
        self.position
    }

    /// Moves the context. In the client the context's live voices move with it;
    /// Eden has none here, so that half is the caller's.
    pub const fn set_position(&mut self, position: [f32; 3]) {
        self.position = position;
    }

    /// The program counter.
    #[must_use]
    pub const fn pc(&self) -> Pc {
        self.pc
    }

    /// Whether the context has halted or faulted.
    #[must_use]
    pub const fn is_halted(&self) -> bool {
        matches!(self.pc, Pc::Halted)
    }

    /// The live part of the operand stack, bottom first.
    #[must_use]
    pub fn stack(&self) -> &[i32] {
        self.stack.get(..self.sp).unwrap_or(&self.stack)
    }

    /// The 32 registers.
    #[must_use]
    pub const fn registers(&self) -> &[i32; REGISTER_COUNT] {
        &self.registers
    }

    /// The accumulated sound flag word.
    #[must_use]
    pub const fn flags(&self) -> u32 {
        self.flags
    }

    /// How many voices this context believes it has playing.
    #[must_use]
    pub const fn live_voices(&self) -> u32 {
        self.live_voices
    }

    /// Reports how many of this context's voices are still audible.
    ///
    /// The engine's half of the contract: the caller drops finished voices
    /// from the count before every run. It decides [`Opcode::WaitPlayback`] and
    /// the [`DELAY_FINISHED_MS`]/[`DELAY_STILL_PLAYING_MS`] return.
    pub const fn set_live_voices(&mut self, voices: u32) {
        self.live_voices = voices;
    }

    /// Sets this context's variable `key`, the one [`Opcode::GetKeyVal`] reads.
    pub fn set_key_val(&mut self, key: u32, value: i32) {
        self.variables.insert(key, value);
    }

    /// The reverb preset [`Opcode::SetEaxPreset`] last set (`None` when there
    /// is none): an index into the reverb preset table.
    #[must_use]
    pub const fn eax_preset(&self) -> Option<i32> {
        self.eax_preset
    }

    /// The scheduler's question after a run: did [`Opcode::SetEaxPreset`]
    /// run since it last asked? It clears the flag, so each set registers the
    /// context's sound once as a listener-reverb source.
    pub const fn take_eax_registration(&mut self) -> bool {
        let pending = self.eax_pending;
        self.eax_pending = false;
        pending
    }

    /// Whether this context believes the music it started is still playing.
    #[must_use]
    pub const fn music_playing(&self) -> bool {
        self.music_playing
    }

    /// Reports whether the music this context started is still playing.
    /// Counterpart to [`Context::set_live_voices`]; also the way to clear the
    /// flag after an [`Effect::StopMusic`] takes effect.
    pub const fn set_music_playing(&mut self, playing: bool) {
        self.music_playing = playing;
    }

    /// Transient faults seen over this context's whole life.
    ///
    /// A stack underflow, an out-of-range register index, an out-of-range
    /// envelope volume, an out-of-range percentage and an out-of-range wait make
    /// the script continue with a substituted value. Only [`Opcode::Wait`] halts
    /// on it. This counter is where Eden records them: a non-zero count means the
    /// script did something wrong and continued anyway.
    #[must_use]
    pub const fn soft_faults(&self) -> u32 {
        self.soft_faults
    }

    /// Runs the context until it halts, waits, blocks, or exhausts
    /// [`INSTRUCTION_BUDGET`].
    ///
    /// `script` must be the script this context was started on; nothing
    /// enforces that.
    pub fn run(&mut self, script: &SoundScript, env: &mut ScriptEnv) -> RunOutcome {
        let code = script.code();
        let mut effects = Vec::new();
        let faults_before = self.soft_faults;
        let dropped_before = self.dropped_envelope_keys;
        let mut executed: u32 = 0;
        let mut yielded = None;

        let stop = loop {
            let Pc::At(pc) = self.pc else {
                break StopReason::Halted;
            };
            if usize::try_from(pc).unwrap_or(usize::MAX) >= code.len() {
                break StopReason::Ended;
            }
            let instruction = match decode_at(code, pc) {
                Ok(i) => i,
                Err(e) => {
                    self.pc = Pc::Halted;
                    break StopReason::Fault(e);
                }
            };
            let mut next = Pc::At(instruction.next_offset());
            if let Some(y) = self.step(&instruction, script, env, &mut effects, &mut next) {
                yielded = Some(y);
                break y.0;
            }
            executed = executed.saturating_add(1);
            self.pc = next;
            if executed >= INSTRUCTION_BUDGET {
                self.pc = Pc::Halted;
                break StopReason::BudgetExhausted;
            }
        };

        let delay_ms = match yielded {
            Some((_, delay)) => delay,
            None if self.live_voices == 0 && !self.music_playing => DELAY_FINISHED_MS,
            None => DELAY_STILL_PLAYING_MS,
        };
        RunOutcome {
            delay_ms,
            stop,
            executed,
            effects,
            soft_faults: self.soft_faults.saturating_sub(faults_before),
            dropped_envelope_keys: self.dropped_envelope_keys.saturating_sub(dropped_before),
        }
    }

    /// Executes one instruction.
    ///
    /// Returns `Some((stop, delay))` for the two opcodes that yield out of the
    /// loop without the caller advancing `pc`, and `None` otherwise, in which
    /// case `next` holds where to continue.
    ///
    /// One long match on purpose: one arm per opcode.
    #[expect(
        clippy::too_many_lines,
        reason = "one arm per opcode, in the client's order"
    )]
    fn step(
        &mut self,
        instruction: &Instruction,
        script: &SoundScript,
        env: &mut ScriptEnv,
        effects: &mut Vec<Effect>,
        next: &mut Pc,
    ) -> Option<(StopReason, u32)> {
        match instruction.opcode {
            Opcode::PushVar => {
                let index = self.register_index(instruction.operand, true);
                let value = self.registers.get(index).copied().unwrap_or(0);
                self.push(value);
            }
            Opcode::StoreVar => {
                // Peek-store: the stack is unchanged. On an empty stack `sp` is raised
                // to 1 and slot 0 is read.
                let mut sp0 = self.sp;
                if sp0 == 0 {
                    self.soft_fault();
                    sp0 = 1;
                    self.sp = 1;
                }
                let value = self.stack.get(sp0.saturating_sub(1)).copied().unwrap_or(0);
                let index = self.register_index(instruction.operand, false);
                if let Some(slot) = self.registers.get_mut(index) {
                    *slot = value;
                }
            }
            Opcode::PushImm => {
                let Operand::Immediate(v) = instruction.operand else {
                    return None;
                };
                self.push(v.cast_signed());
            }
            // Floors at 0 and does not fault -- the one pop in the language
            // that does not.
            Opcode::Drop => self.sp = self.sp.saturating_sub(1),
            Opcode::Add | Opcode::Sub | Opcode::Lt | Opcode::Eq | Opcode::Ne => {
                let mut chain = self.pop_chain();
                let b = self.pop_next(&mut chain);
                let target = self.binary_target(&mut chain);
                let a = self.stack.get(target).copied().unwrap_or(0);
                let result = match instruction.opcode {
                    Opcode::Add => a.wrapping_add(b),
                    Opcode::Sub => a.wrapping_sub(b),
                    Opcode::Lt => i32::from(a < b),
                    Opcode::Eq => i32::from(a == b),
                    _ => i32::from(a != b),
                };
                self.store(target, result);
            }
            Opcode::Jz | Opcode::Jnz => {
                let value = self.pop_one();
                let taken = if instruction.opcode == Opcode::Jz {
                    value == 0
                } else {
                    value != 0
                };
                if taken && let Operand::Target(t) = instruction.operand {
                    *next = Pc::At(u32::from(t));
                }
            }
            Opcode::Jmp => {
                if let Operand::Target(t) = instruction.operand {
                    *next = Pc::At(u32::from(t));
                }
            }
            Opcode::End => *next = Pc::Halted,
            Opcode::Wait => {
                // The one place the fault is terminal: the advance happens BEFORE the
                // pop-and-clamp that can halt.
                self.pc = *next;
                let mut faulted = false;
                let mut sp0 = self.sp;
                if sp0 == 0 {
                    self.soft_fault();
                    faulted = true;
                    sp0 = 1;
                }
                self.sp = sp0.saturating_sub(1);
                let mut delay = self.stack.get(sp0.saturating_sub(1)).copied().unwrap_or(0);
                if !(WAIT_MIN_MS..=WAIT_MAX_MS).contains(&delay) {
                    self.soft_fault();
                    faulted = true;
                    delay = WAIT_MIN_MS;
                }
                if faulted {
                    self.pc = Pc::Halted;
                }
                return Some((StopReason::Wait, delay.cast_unsigned()));
            }
            Opcode::Rand => {
                let mut chain = self.pop_chain();
                let first = self.pop_next(&mut chain);
                let second = self.pop_next(&mut chain);
                let (lo, hi) = order(second, first);
                let value = get_unsigned(&mut env.rng, lo, hi);
                self.push(value);
            }
            Opcode::Play => {
                let index = self.pop_one();
                if !self.play(index, script, env, effects) {
                    self.soft_fault();
                }
                // Both happen after the play, whether or not it started.
                self.flags = self.saved_flags;
                self.volume_envelope.clear();
                self.pan_envelope.clear();
                self.pitch_envelope.clear();
            }
            // 0x0e/0x0f/0x10 set a value from a popped percentage. They draw
            // nothing from the generator.
            Opcode::SetPanPct => {
                self.pan = self.pop_percent(PAN_RANGE);
                self.flags |= 0x100;
            }
            Opcode::SetVolumePct => {
                let ratio = self.pop_percent(VOLUME_RANGE);
                self.volume_millibels = volume_ratio_to_millibels(ratio);
                self.flags |= 0x80;
            }
            Opcode::SetPitchPct => {
                self.pitch = self.pop_percent(PITCH_RANGE);
                self.flags |= 0x200;
            }
            Opcode::SetMode => {
                let mode = self.pop_one().cast_unsigned();
                // Easy to miss: a non-zero mode is ignored once pan has been set.
                if mode < 3 && (mode == 0 || self.flags & 0x100 == 0) {
                    let index = usize::try_from(mode).unwrap_or(0);
                    self.flags |= MODE_FLAGS.get(index).copied().unwrap_or(0);
                }
            }
            Opcode::Drop2 => {
                self.pop_one();
            }
            Opcode::SetLoop => {
                let value = self.pop_one();
                self.loop_value = value;
                if value != 0 || self.saved_flags.cast_signed() >= 0 {
                    self.flags |= if value == 0 { 0x10 } else { 0x4000 };
                }
            }
            Opcode::EnvVolume => {
                self.flags |= 0x0008_0080;
                let mut chain = self.pop_chain();
                let mut millibels = self.pop_next(&mut chain);
                if !(MIN_MILLIBELS..=MAX_MILLIBELS).contains(&millibels) {
                    self.soft_fault();
                    millibels = MIN_MILLIBELS;
                }
                let time = self.pop_next(&mut chain);
                self.append_envelope(EnvelopeTarget::Volume, time, to_f32(millibels));
            }
            Opcode::EnvPan | Opcode::EnvPitch => {
                let (mask, range, target) = if instruction.opcode == Opcode::EnvPan {
                    (0x0020_0100u32, PAN_RANGE, EnvelopeTarget::Pan)
                } else {
                    (0x0010_0200u32, PITCH_RANGE, EnvelopeTarget::Pitch)
                };
                self.flags |= mask;
                // The value is popped first, as a percentage, and the time second, for
                // ENV_PAN (0x15) and for ENV_PITCH (0x16).
                let value = self.pop_percent(range);
                let time = self.pop_one();
                self.append_envelope(target, time, value);
            }
            Opcode::SetVolume => {
                let value = self.pop_one();
                // No fault marker here, unlike ENV_VOLUME.
                self.volume_millibels = if (MIN_MILLIBELS..=MAX_MILLIBELS).contains(&value) {
                    value
                } else {
                    MIN_MILLIBELS
                };
                self.flags |= 0x80;
            }
            Opcode::SetCategory => {
                self.category = self.pop_one();
                // `flags = (flags & ~0xf) | 0x40000 | category.sound_type()`: the
                // category's bus replaces the type nibble. With no table loaded the
                // nibble stays cleared.
                let sound_type = env
                    .categories
                    .resolve(self.category.cast_unsigned())
                    .map_or(0, |c| c.sound_type & 0xF);
                self.flags = (self.flags & !0xF) | 0x0004_0000 | sound_type;
            }
            // The event id.
            Opcode::PushEventId => self.push(env.global(EVENT_ID_KEY)),
            Opcode::PlayMusic => {
                let mut chain = self.pop_chain();
                let name_index = self.pop_next(&mut chain);
                let c = self.pop_next(&mut chain);
                let b = self.pop_next(&mut chain);
                let a = self.pop_next(&mut chain);
                self.play_music(name_index, [a, b, c], script, effects);
            }
            Opcode::WaitPlayback => {
                if self.live_voices > 0 || self.music_playing {
                    // `pc` is deliberately left on this instruction, so
                    // re-entering re-tests the condition.
                    return Some((StopReason::BlockedOnPlayback, DELAY_BLOCKED_MS));
                }
            }
            Opcode::SetEaxPreset => {
                self.eax_preset = Some(self.pop_one());
                self.eax_pending = true;
            }
            Opcode::PushMusicPlaying => {
                let playing = i32::from(self.music_playing);
                self.push(playing);
            }
            Opcode::MusicStop => effects.push(Effect::StopMusic),
            Opcode::SetMusicEvent => {
                // Sets the event, then the literal 0 into its parameter, both as global
                // writes, so a following 0x19/0x22 sees them.
                let value = self.pop_one();
                env.set_global(EVENT_ID_KEY, value, effects);
                env.set_global(EVENT_PARAM_KEY, 0, effects);
            }
            Opcode::PushFlag2000 => {
                let value = (self.flags & 0x2000).cast_signed();
                self.push(value);
            }
            // The event parameter, for both.
            Opcode::PushEventParam => self.push(env.global(EVENT_PARAM_KEY)),
            Opcode::TestEventParamBit => {
                let bit = self.pop_one().cast_unsigned() & 31;
                let param = env.global(EVENT_PARAM_KEY).cast_unsigned();
                self.push((param & (1u32 << bit)).cast_signed());
            }
            Opcode::SetFlag10000 => self.flags |= 0x0001_0000,
            Opcode::TriggerEvent => {
                let value = self.pop_one();
                effects.push(Effect::TriggerEvent(value));
            }
            Opcode::MusicFade => {
                let ms = self.pop_one().cast_unsigned().min(MUSIC_FADE_MAX_MS);
                effects.push(Effect::MusicFade { ms });
            }
            Opcode::RandNoRepeat => {
                let mut chain = self.pop_chain();
                let first = self.pop_next(&mut chain);
                let second = self.pop_next(&mut chain);
                let last = self.pop_next(&mut chain);
                let (lo, hi) = order(second, first);
                self.push(rand_no_repeat(&mut env.rng, lo, hi, last));
            }
            Opcode::ScaleVolume => {
                let mut chain = self.pop_chain();
                let volume = self.pop_next(&mut chain);
                let percent = to_f32(self.pop_next(&mut chain)) / 100.0;
                let base = self.pop_next(&mut chain);
                effects.push(Effect::ScaleVolume {
                    volume,
                    percent,
                    base,
                });
            }
            Opcode::EaxOcclusion => {
                let mut chain = self.pop_chain();
                let percent = to_f32(self.pop_next(&mut chain)) / 100.0;
                let value = self.pop_next(&mut chain);
                effects.push(Effect::ScaleEaxOcclusion { percent, value });
            }
            Opcode::SetSemitones => {
                let value = self.pop_one();
                self.semitones = to_f32(value) * 12.0;
            }
            Opcode::SetKeyVal => {
                let mut chain = self.pop_chain();
                let key = self.pop_next(&mut chain).cast_unsigned();
                let value = self.pop_next(&mut chain);
                self.variables.insert(key, value);
            }
            Opcode::GetKeyVal => {
                let key = self.pop_one().cast_unsigned();
                let value = self.variables.get(&key).copied().unwrap_or(0);
                self.push(value);
            }
            Opcode::SetGlobalVar => {
                let mut chain = self.pop_chain();
                let key = self.pop_next(&mut chain).cast_unsigned();
                let value = self.pop_next(&mut chain);
                env.set_global(key, value, effects);
            }
            Opcode::GetGlobalVar => {
                let key = self.pop_one().cast_unsigned();
                self.push(env.global(key));
            }
        }
        None
    }

    /// `PLAY`. Returns whether a voice or music was started; a false one counts
    /// as a fault.
    fn play(
        &mut self,
        index: i32,
        script: &SoundScript,
        env: &ScriptEnv,
        effects: &mut Vec<Effect>,
    ) -> bool {
        // A context whose category field names the music type plays MUSIC from
        // `PLAY`, with all three artistry tokens zero.
        if self.flags & 0xF == 3 {
            self.flags |= 0x1000_0000;
            return self.play_music(index, [0, 0, 0], script, effects);
        }
        // While the state is the constructor's 3, the category's `3DMode`
        // replaces it and its mode flags are ORed into the LIVE flags. The arm
        // runs once per context, and `PLAY` restores the flags afterwards, so
        // the mode reaches only the first voice. A mode past the 3-entry table
        // is not ORed.
        if self.state == 3 {
            let mode = env
                .categories
                .resolve(self.category.cast_unsigned())
                .map_or(0, |c| c.mode_3d);
            self.state = mode;
            let index = usize::try_from(mode).unwrap_or(usize::MAX);
            self.flags |= MODE_FLAGS.get(index).copied().unwrap_or(0);
        }
        let Some(name) = script.string(index) else {
            return false;
        };
        effects.push(Effect::PlaySound(Box::new(VoiceRequest {
            name_index: index,
            name: Some(name.to_owned()),
            flags: self.flags,
            volume_millibels: self.volume_millibels,
            pan: self.pan,
            pitch: self.pitch,
            semitones: self.semitones,
            category: self.category,
            loop_ms: self.loop_value,
            position: self.position,
            eax_preset: self.eax_preset,
            volume_envelope: self.volume_envelope.clone(),
            pan_envelope: self.pan_envelope.clone(),
            pitch_envelope: self.pitch_envelope.clone(),
        })));
        self.live_voices = self.live_voices.saturating_add(1);
        true
    }

    /// Starts music, shared by opcode `0x1a` and by `PLAY` on a music-typed
    /// context.
    fn play_music(
        &mut self,
        name_index: i32,
        artistry_tokens: [i32; 3],
        script: &SoundScript,
        effects: &mut Vec<Effect>,
    ) -> bool {
        // A path that does not resolve leaves everything untouched.
        let Some(name) = script.string(name_index) else {
            return false;
        };
        self.flags = (self.flags & !0xC) | 3;
        effects.push(Effect::PlayMusic(Box::new(MusicRequest {
            name_index,
            name: Some(name.to_owned()),
            artistry_tokens,
            flags: self.flags,
            volume_millibels: self.volume_millibels,
            volume_envelope: self.volume_envelope.clone(),
        })));
        self.music_playing = true;
        true
    }

    /// The register index an `imm8` names. `>= 32` becomes 0; this counts a
    /// fault for `PUSH_VAR` and not for `STORE_VAR`, which `fault_on_overflow`
    /// reproduces.
    fn register_index(&mut self, operand: Operand, fault_on_overflow: bool) -> usize {
        let Operand::Register(raw) = operand else {
            return 0;
        };
        let index = usize::from(raw);
        if index < REGISTER_COUNT {
            index
        } else {
            if fault_on_overflow {
                self.soft_fault();
            }
            0
        }
    }

    /// Appends one envelope key. Two rules: a first key at a non-zero time is
    /// preceded by an implicit key at time 0 with the same value, and a key
    /// earlier than the last one is refused silently (an unsigned compare, so
    /// equal times are accepted and a negative time sorts after every positive
    /// one).
    fn append_envelope(&mut self, target: EnvelopeTarget, time: i32, value: f32) {
        let keys = match target {
            EnvelopeTarget::Volume => &mut self.volume_envelope,
            EnvelopeTarget::Pan => &mut self.pan_envelope,
            EnvelopeTarget::Pitch => &mut self.pitch_envelope,
        };
        match keys.last() {
            // `MAX_ENVELOPE_KEYS` is far above 1, so the implicit key never
            // meets the cap.
            None if time != 0 => keys.push(EnvelopeKey { time: 0, value }),
            Some(last) if time.cast_unsigned() < last.time.cast_unsigned() => return,
            _ => {}
        }
        if keys.len() >= MAX_ENVELOPE_KEYS {
            self.dropped_envelope_keys = self.dropped_envelope_keys.saturating_add(1);
            return;
        }
        keys.push(EnvelopeKey { time, value });
    }

    fn soft_fault(&mut self) {
        self.soft_faults = self.soft_faults.saturating_add(1);
    }

    /// Starts a chain of pops. `prev` begins at 1 so the first step's
    /// empty-stack fixup is the same expression as every later one's.
    const fn pop_chain(&self) -> PopChain {
        PopChain {
            cur: self.sp,
            prev: 1,
        }
    }

    /// One pop of that chain. On an exhausted stack the slot just taken is read
    /// again, which is what the `prev` restore expresses.
    fn pop_next(&mut self, chain: &mut PopChain) -> i32 {
        if chain.cur == 0 {
            self.soft_fault();
            chain.cur = chain.prev;
        }
        let index = chain.cur.saturating_sub(1);
        chain.prev = chain.cur;
        chain.cur = index;
        self.sp = index;
        self.stack.get(index).copied().unwrap_or(0)
    }

    /// The slot a binary operator writes into. Distinct from [`Self::pop_next`]
    /// because `sp` is restored here rather than lowered further.
    fn binary_target(&mut self, chain: &mut PopChain) -> usize {
        if chain.cur == 0 {
            self.soft_fault();
            self.sp = chain.prev;
            chain.cur = chain.prev;
        }
        chain.cur.saturating_sub(1)
    }

    fn pop_one(&mut self) -> i32 {
        let mut chain = self.pop_chain();
        self.pop_next(&mut chain)
    }

    /// The percentage pop of opcodes `0x0e`, `0x0f`, `0x10`, `0x15` and `0x16`:
    /// pop one slot (an empty stack faults and reads slot 0, like every pop),
    /// divide by 100, and return the result if it is inside `[lo, hi]`. Outside
    /// it, this counts a fault and returns **`lo`** — not the nearer bound — so
    /// 150% pan is `-1.0`.
    ///
    /// The quotient is rounded to `f32` before the compare.
    fn pop_percent(&mut self, (lo, hi): (f32, f32)) -> f32 {
        let value = to_f32(self.pop_one()) / 100.0;
        if (lo..=hi).contains(&value) {
            value
        } else {
            self.soft_fault();
            lo
        }
    }

    /// A push beyond [`STACK_CAPACITY`] is silently dropped.
    fn push(&mut self, value: i32) {
        if self.sp < STACK_CAPACITY {
            if let Some(slot) = self.stack.get_mut(self.sp) {
                *slot = value;
            }
            self.sp = self.sp.saturating_add(1);
        }
    }

    fn store(&mut self, index: usize, value: i32) {
        if let Some(slot) = self.stack.get_mut(index) {
            *slot = value;
        }
    }
}

/// Position in a chain of pops: the current stack depth and the depth before
/// the previous decrement.
#[derive(Clone, Copy, Debug)]
struct PopChain {
    cur: usize,
    prev: usize,
}

/// Which envelope an `ENV_*` opcode appends to.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum EnvelopeTarget {
    Volume,
    Pan,
    Pitch,
}

/// `(min, max)` of two operands, signed — the auto-ordering `RAND` and
/// `RAND_NO_REPEAT` both do.
const fn order(a: i32, b: i32) -> (i32, i32) {
    if a < b { (a, b) } else { (b, a) }
}

/// `RAND_NO_REPEAT`'s "not the same one twice" rule, opcode `0x27`.
///
/// When the first draw repeats `last`, a random step is added and wrapped, so
/// it terminates in one retry rather than looping. The `span < 2` floor is what
/// keeps a single-element range from stepping by zero.
///
/// Assumed: the `span < 2` compare is signed; on a range wider than
/// `i32::MAX` a signed span goes negative and floors to 1.
fn rand_no_repeat(rng: &mut ClientRandom, lo: i32, hi: i32, last: i32) -> i32 {
    let mut value = get_unsigned(rng, lo, hi);
    if value != last {
        return value;
    }
    let mut span = hi.wrapping_sub(lo).wrapping_sub(1);
    if span < 2 {
        span = 1;
    }
    let step = get_unsigned(rng, 1, span);
    value = value.wrapping_add(step);
    if value > hi {
        // v - (hi - lo + 1): one range width back.
        value = value.wrapping_sub(1).wrapping_add(lo.wrapping_sub(hi));
    }
    value
}

/// Volume ratio to millibels: `trunc(2000 * log10(ratio))`, and
/// [`MIN_MILLIBELS`] below `0.01`.
///
/// The input is in `0.0..=1.0`; a ratio below the float `0.01` returns exactly
/// [`MIN_MILLIBELS`]; otherwise the base-10 log is rounded to `f32`, multiplied
/// by `2000.0` in `f64`, and truncated toward zero; the result is `<= 0`.
///
/// **The curve is discontinuous at `0.01`**: `f(0.01) == -4000`, and
/// anything below is `-10000` (so no coefficient of 5000 from continuity).
fn volume_ratio_to_millibels(ratio: f32) -> i32 {
    // NaN named explicitly rather than expressed as a negated comparison:
    // the floor must catch it.
    if ratio.is_nan() || ratio < 0.01 {
        return MIN_MILLIBELS;
    }
    // The float log, then the multiply at double precision.
    let millibels = 2000.0 * f64::from(ratio.min(1.0).log10());
    #[expect(
        clippy::cast_possible_truncation,
        reason = "the domain is 0.01..=1.0, so the result is -4000..=0 and fits an i32"
    )]
    let value = millibels.trunc() as i32;
    value.clamp(MIN_MILLIBELS, MAX_MILLIBELS)
}

/// An `i32` operand widened for the float-valued context fields.
#[expect(
    clippy::cast_precision_loss,
    reason = "the client does exactly this widening; reproducing its precision is the point"
)]
const fn to_f32(value: i32) -> f32 {
    value as f32
}

#[cfg(test)]
mod tests;
