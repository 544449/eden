//! The sound scripting engine: a byte-code decoder and a pure interpreter.
//!
//! # Why a language and not a table
//!
//! The client's sound scripting engine is a **stack-based byte-code virtual
//! machine** — 48 opcodes, 32 registers, a 32-slot operand stack, jumps,
//! arithmetic, comparisons and a cooperative yield.
//!
//! It matters because **only this VM's `PLAY_MUSIC` opcode plays music.** The
//! client holds no map-to-track mapping at all; the script is the music
//! director, reading mission id, event id and global variables and deciding
//! what to play. There is no shortcut layer to reimplement instead.
//!
//! # What is here, and what deliberately is not
//!
//! - [`script`] — the container, the constant pool, the 48-opcode instruction
//!   set, and a linear op listing.
//! - [`vm`] — the interpreter, with **effects returned as data**.
//!
//! - [`amp`] — the `AMP` trim header and the stream-or-decode rule.

//! - [`category`] — `CategorySettings.ini` and the token hash.
//! - [`reverb`] — `EAXSettings.ini`, the listener reverb presets.

//!
//! **There is no audio here, and no audio dependency.** The device seam, the
//! MP3 decoder, the scheduler, the mixer and music live in `eden-audio`
//! (rodio), which is the only crate allowed to name
//! an audio library. [`script::Opcode::PlayMusic`] yields a
//! [`vm::MusicRequest`] saying *play this*; nothing in this module can make a
//! sound.
//!
//! Also absent here, and named rather than implied: the decoded-buffer cache
//! and per-category voice caps, envelope evaluation, EAX
//! and Artistry/DirectSong (which Eden should not implement at all).
//!
//! # Architecture boundary
//!
//! The script decoder is an **asset/format
//! parser** and must not reach for a device abstraction. The VM is engine logic
//! that consumes a decoded [`script::SoundScript`] and knows nothing about the
//! physical container it came from.

pub mod amp;
pub mod category;
pub mod reverb;
pub mod script;
pub mod vm;

pub use amp::{AmpFile, apply_trims, should_stream};
pub use category::{CATEGORY_FILE_ID, Category, CategoryTable, token_hash};
pub use reverb::{REVERB_FILE_ID, Reverb, ReverbTable};

pub use script::{
    APPENDED_TERMINATOR, BYTECODE_CHUNK_ID, Instruction, MAX_OPCODE, OPCODE_COUNT, OPCODE_LENGTHS,
    Opcode, Operand, STRING_POOL_CHUNK_ID, ScriptDecodeError, ScriptListing, SoundScript,
    SoundScriptError, decode_at,
};
pub use vm::{
    Context, Effect, EnvelopeKey, INSTRUCTION_BUDGET, MAX_EFFECTS_PER_INSTRUCTION, MusicRequest,
    Pc, REGISTER_COUNT, RunOutcome, STACK_CAPACITY, ScriptEnv, ScriptRng, StopReason, VoiceRequest,
};
