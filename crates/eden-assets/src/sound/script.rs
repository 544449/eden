//! The sound-script byte-code: its container, its constant pool, and its
//! 48-opcode instruction set.
//!
//! Decode only. Nothing here executes, and nothing here touches an audio
//! device — see [`crate::sound::vm`] for the interpreter and the module docs
//! of [`crate::sound`] for why the device seam is named rather than filled.
//!
//! # The five parser questions
//!
//! 1. **Minimum valid input.** [`SoundScript::from_chunks`] accepts two empty
//!    slices: an empty constant pool and an empty byte-code chunk, which the
//!    loader's appended [`Opcode::End`] turns into a one-instruction script
//!    that halts. [`SoundScript::from_container`] additionally needs the
//!    5-byte `ffna` header its two chunks live in, plus both chunk records.
//! 2. **Maximum induced allocation.** Linear in the input, with no length
//!    field anywhere on the path. The byte-code vector is `code.len() + 1`
//!    bytes. For a constant pool of `n` bytes, `split_string_pool` holds a
//!    transient `Vec<u16>` of at most `n` bytes, then at most `n / 2 + 1`
//!    `String`s. Each `String` is a 24-byte header on a 64-bit target, so an
//!    all-NUL pool, the worst case, costs `12n + 24` bytes of headers and no
//!    text. Text costs at most 3 bytes per non-NUL `wchar_t` (`1.5n`; a lone
//!    surrogate becomes the 3-byte U+FFFD). So the live result is at most
//!    about **12 bytes per pool byte**, and `Vec` growth slack can double
//!    the capacity behind it. The raw units of each entry are
//!    held transiently beside it (at most `n` more bytes plus a 24-byte header
//!    per entry), and each entry keeps an `Option<u32>` file id (8 bytes),
//!    so the bound is about **18 bytes per pool byte**.
//!    **No count, size or offset read out of the file drives a reservation** —
//!    the two chunk lengths come from [`crate::map::MapChunks::parse`], which
//!    has already checked them against the buffer.
//! 3. **Truncation.** A byte-code chunk whose last instruction's operand runs
//!    off the end decodes as [`ScriptDecodeError::TruncatedOperand`] at that
//!    offset; every instruction before it still decodes. An odd-length
//!    constant pool drops its trailing byte, which is what splitting a
//!    `wchar_t` array on a byte boundary means.
//! 4. **Unknown version.** The format carries no version word. The opcode
//!    byte is the only discriminator, and a byte above [`MAX_OPCODE`] is
//!    [`ScriptDecodeError::UnknownOpcode`].
//! 5. **Invalid offset.** Jump targets are absolute `u16` byte offsets into
//!    the byte-code and are **not** validated at decode: the client does not
//!    validate them either, and a target may legitimately land mid-instruction
//!    or past the end. They are checked where the client checks them — at the
//!    top of the interpreter loop, once per step. See [`crate::sound::vm`].

use crate::map::{MapChunkError, MapChunks};

/// Number of defined opcodes: `0x00`..=[`MAX_OPCODE`].
pub const OPCODE_COUNT: usize = 48;

/// The highest defined opcode byte. The interpreter faults on `op > 0x2f`
/// before it reads the length table, so this bound is the client's own.
pub const MAX_OPCODE: u8 = 0x2F;

/// Each opcode's whole instruction length in bytes, the opcode byte
/// included: 1 plus its immediate operand ([`Opcode::operand_width`], which a
/// unit test checks against this table). An archive script decodes exactly to
/// its end with these lengths (the retail-gated test in this module).
pub const OPCODE_LENGTHS: [u8; OPCODE_COUNT] = {
    let mut lengths = [1; OPCODE_COUNT];
    // PUSH_VAR, STORE_VAR: a one-byte register.
    lengths[0x00] = 2;
    lengths[0x01] = 2;
    // PUSH_IMM: a four-byte literal.
    lengths[0x02] = 5;
    // JZ, JNZ, JMP: a two-byte target.
    lengths[0x07] = 3;
    lengths[0x08] = 3;
    lengths[0x09] = 3;
    lengths
};

/// Chunk id of the `wchar_t` constant pool inside the script's `ffna`
/// container.
pub const STRING_POOL_CHUNK_ID: u32 = 1;

/// Chunk id of the byte-code.
pub const BYTECODE_CHUNK_ID: u32 = 2;

/// One instruction of the sound-script language.
///
/// The names are Eden's, from behaviour; the *numbers* and the behaviour are the
/// client's.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[repr(u8)]
pub enum Opcode {
    /// `PUSH_VAR imm8` — push `V[imm8]`.
    PushVar = 0x00,
    /// `STORE_VAR imm8` — `V[imm8] = top`, **without popping**.
    StoreVar = 0x01,
    /// `PUSH_IMM imm32` — push a literal.
    PushImm = 0x02,
    /// `DROP` — `sp -= 1`, floored at 0, no fault.
    Drop = 0x03,
    /// `ADD` — `b = pop; top += b` (wrapping).
    Add = 0x04,
    /// `SUB` — `b = pop; top -= b` (wrapping).
    Sub = 0x05,
    /// `LT` — signed `<`.
    Lt = 0x06,
    /// `JZ imm16` — jump if the popped value is zero.
    Jz = 0x07,
    /// `JNZ imm16` — jump if the popped value is non-zero.
    Jnz = 0x08,
    /// `JMP imm16` — unconditional jump.
    Jmp = 0x09,
    /// `END` — halt.
    End = 0x0A,
    /// `WAIT` — pop a delay, clamp it, and yield.
    Wait = 0x0B,
    /// `RAND` — pop two bounds in either order, push a value between them.
    Rand = 0x0C,
    /// `PLAY` — pop a constant-pool index and start a voice.
    Play = 0x0D,
    /// `SET_PAN_PCT` — pop a percentage `p`; pan = `p / 100`, which must lie
    /// in `-1.0..=1.0`. Draws nothing.
    SetPanPct = 0x0E,
    /// `SET_VOLUME_PCT` — pop a percentage `p`; `p / 100` must lie in
    /// `0.0..=1.0`, and is stored as millibels. Draws nothing.
    SetVolumePct = 0x0F,
    /// `SET_PITCH_PCT` — pop a percentage `p`; pitch = `p / 100`, which must
    /// lie in `0.2..=2.0`. Draws nothing.
    SetPitchPct = 0x10,
    /// `SET_MODE` — pop a mode in `0..=2` and OR in its flag word.
    SetMode = 0x11,
    /// `DROP2` — pop and discard. Unlike [`Opcode::Drop`], faults on empty.
    Drop2 = 0x12,
    /// `SET_LOOP` — pop the loop flag.
    SetLoop = 0x13,
    /// `ENV_VOLUME` — pop millibels then time, appending a volume-envelope key.
    EnvVolume = 0x14,
    /// `ENV_PAN` — pop a percentage (pan = `p / 100`), then a time, appending
    /// a pan-envelope key.
    EnvPan = 0x15,
    /// `ENV_PITCH` — pop a percentage (pitch = `p / 100`), then a time,
    /// appending a pitch-envelope key.
    EnvPitch = 0x16,
    /// `SET_VOLUME` — pop millibels, clamped to `-10000..=0`.
    SetVolume = 0x17,
    /// `SET_CATEGORY` — pop a category id.
    SetCategory = 0x18,
    /// `PUSH_EVENT_ID` — push the global `"eventid"` (the event-id get).
    PushEventId = 0x19,
    /// `PLAY_MUSIC` — pop three artistry tokens and a name index.
    PlayMusic = 0x1A,
    /// `WAIT_PLAYBACK` — yield while a voice or music is live.
    WaitPlayback = 0x1B,
    /// `EQ` — `==`.
    Eq = 0x1C,
    /// `SET_EAX_PRESET` — pop an EAX preset id.
    SetEaxPreset = 0x1D,
    /// `PUSH_MUSIC_PLAYING` — push whether this context's music is playing.
    PushMusicPlaying = 0x1E,
    /// `MUSIC_STOP` — stop the music.
    MusicStop = 0x1F,
    /// `SET_MUSIC_EVENT` — pop `x`; global `"eventid"` = `x` and
    /// `"evtparm"` = 0 (the event-id set `(x, 0)`).
    SetMusicEvent = 0x20,
    /// `PUSH_FLAG_2000` — push `flags & 0x2000`.
    PushFlag2000 = 0x21,
    /// `PUSH_EVENT_PARAM` — push the global `"evtparm"`
    /// (the event-param get).
    PushEventParam = 0x22,
    /// `TEST_EVENT_PARAM_BIT` — pop a bit index, push that bit of the event
    /// **parameter**.
    TestEventParamBit = 0x23,
    /// `SET_FLAG_10000` — `flags |= 0x10000`.
    SetFlag10000 = 0x24,
    /// `TRIGGER_EVENT` — pop an event id and trigger it.
    TriggerEvent = 0x25,
    /// `MUSIC_FADE` — pop `ms`, clamp it to 3500 (unsigned), and fade out the
    /// music (the music fade). Not a mission-id store: no opcode is
    /// dedicated to the mission id.
    MusicFade = 0x26,
    /// `RAND_NO_REPEAT` — pop `last`, then two bounds; pick a value in range
    /// that is not `last`.
    RandNoRepeat = 0x27,
    /// `NE` — `!=`.
    Ne = 0x28,
    /// `SCALE_VOLUME` — pop three operands, the middle one a percentage.
    ScaleVolume = 0x29,
    /// `EAX_OCCLUSION` — pop a percentage and a value.
    EaxOcclusion = 0x2A,
    /// `SET_SEMITONES` — pop `v`, store `v * 12.0`.
    SetSemitones = 0x2B,
    /// `SET_KEYVAL` — pop key then value, into **this context's** table.
    /// Not visible to another context or to `GET_GLOBAL_VAR`.
    SetKeyVal = 0x2C,
    /// `GET_KEYVAL` — pop key, push this context's stored value or 0.
    GetKeyVal = 0x2D,
    /// `SET_GLOBAL_VAR` — pop key then value, into the table every context
    /// shares.
    SetGlobalVar = 0x2E,
    /// `GET_GLOBAL_VAR` — pop key, push the stored value or 0.
    GetGlobalVar = 0x2F,
}

/// The byte the loader appends to the byte-code chunk after copying it.
///
/// `0x0a` is [`Opcode::End`], whose instruction length is 1. The loader appends
/// an unconditional terminator so an unterminated script halts instead of
/// running off its buffer, and this module reproduces the append rather than
/// special-casing the end of the buffer in the interpreter.
pub const APPENDED_TERMINATOR: u8 = Opcode::End as u8;

impl Opcode {
    /// Decodes an opcode byte, or `None` for a byte above [`MAX_OPCODE`].
    #[must_use]
    pub const fn from_byte(byte: u8) -> Option<Self> {
        // An explicit match rather than a transmute: over external bytes that
        // would be wrong: a future gap in the discriminants would become
        // undefined behaviour rather than a compile error.
        let op = match byte {
            0x00 => Self::PushVar,
            0x01 => Self::StoreVar,
            0x02 => Self::PushImm,
            0x03 => Self::Drop,
            0x04 => Self::Add,
            0x05 => Self::Sub,
            0x06 => Self::Lt,
            0x07 => Self::Jz,
            0x08 => Self::Jnz,
            0x09 => Self::Jmp,
            0x0A => Self::End,
            0x0B => Self::Wait,
            0x0C => Self::Rand,
            0x0D => Self::Play,
            0x0E => Self::SetPanPct,
            0x0F => Self::SetVolumePct,
            0x10 => Self::SetPitchPct,
            0x11 => Self::SetMode,
            0x12 => Self::Drop2,
            0x13 => Self::SetLoop,
            0x14 => Self::EnvVolume,
            0x15 => Self::EnvPan,
            0x16 => Self::EnvPitch,
            0x17 => Self::SetVolume,
            0x18 => Self::SetCategory,
            0x19 => Self::PushEventId,
            0x1A => Self::PlayMusic,
            0x1B => Self::WaitPlayback,
            0x1C => Self::Eq,
            0x1D => Self::SetEaxPreset,
            0x1E => Self::PushMusicPlaying,
            0x1F => Self::MusicStop,
            0x20 => Self::SetMusicEvent,
            0x21 => Self::PushFlag2000,
            0x22 => Self::PushEventParam,
            0x23 => Self::TestEventParamBit,
            0x24 => Self::SetFlag10000,
            0x25 => Self::TriggerEvent,
            0x26 => Self::MusicFade,
            0x27 => Self::RandNoRepeat,
            0x28 => Self::Ne,
            0x29 => Self::ScaleVolume,
            0x2A => Self::EaxOcclusion,
            0x2B => Self::SetSemitones,
            0x2C => Self::SetKeyVal,
            0x2D => Self::GetKeyVal,
            0x2E => Self::SetGlobalVar,
            0x2F => Self::GetGlobalVar,
            _ => return None,
        };
        Some(op)
    }

    /// The opcode byte.
    #[must_use]
    pub const fn to_byte(self) -> u8 {
        self as u8
    }

    /// Total instruction size in bytes, including the opcode byte —
    /// [`OPCODE_LENGTHS`] indexed by this opcode.
    ///
    /// **The table is the source of truth here, not [`Self::operand_width`].**
    /// Deriving one from the other would make the unit test asserting
    /// the format's invariant tautological, and that invariant is the
    /// only machine check standing between a transcription error in the table
    /// and every script decoding one byte out of phase.
    #[must_use]
    pub const fn encoded_len(self) -> u8 {
        #[expect(
            clippy::indexing_slicing,
            reason = "every discriminant is 0x00..=0x2f and OPCODE_LENGTHS has 48 entries, \
                      so the index is in range by construction; a fallback would hide a \
                      table edited to the wrong length rather than failing to compile"
        )]
        OPCODE_LENGTHS[self as usize]
    }

    /// Bytes of immediate operand this opcode reads after its opcode byte.
    ///
    /// The other half of the format's machine-checkable invariant:
    /// `encoded_len() == 1 + operand_width()` for all 48 opcodes, asserted by
    /// a unit test. Every opcode `>= 0x0c` takes its arguments from the
    /// operand stack and reads no immediate.
    #[must_use]
    pub const fn operand_width(self) -> u8 {
        match self {
            Self::PushVar | Self::StoreVar => 1,
            Self::Jz | Self::Jnz | Self::Jmp => 2,
            Self::PushImm => 4,
            _ => 0,
        }
    }
}

/// An instruction's immediate operand, if it has one.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Operand {
    /// The opcode reads no immediate; its arguments come off the stack.
    None,
    /// A register index, `imm8`. **Not** range-checked here: the client
    /// checks it at execution and substitutes 0 (`0x00`).
    Register(u8),
    /// A 32-bit literal, read little-endian and **unaligned** — it sits at
    /// `pc + 1`.
    Immediate(u32),
    /// An absolute `u16` byte offset into the byte-code. Not validated here;
    /// see the module docs, question 5.
    Target(u16),
}

/// One decoded instruction and where it was found.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Instruction {
    /// Byte offset of the opcode byte within the byte-code.
    pub offset: u32,
    /// The decoded opcode.
    pub opcode: Opcode,
    /// Its immediate operand.
    pub operand: Operand,
}

impl Instruction {
    /// Byte offset of the instruction that follows this one in program order.
    ///
    /// Saturating rather than wrapping: [`decode_at`] has already refused an
    /// instruction whose end runs past the byte-code, so the sum is in range
    /// whenever this is called on a successfully decoded instruction.
    #[must_use]
    pub const fn next_offset(&self) -> u32 {
        self.offset.saturating_add(self.opcode.encoded_len() as u32)
    }
}

/// Why one instruction could not be decoded.
///
/// Both variants are faults in the client too: the interpreter breaks out of
/// its loop and sets `pc = 0xffffffff`. Neither is reachable from a jump
/// landing past the end of the byte-code — that is not an error, and is
/// [`ScriptListing`] simply ending.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, thiserror::Error)]
pub enum ScriptDecodeError {
    /// The opcode byte is above [`MAX_OPCODE`].
    #[error("unknown opcode {byte:#04x} at offset {offset}")]
    UnknownOpcode {
        /// Byte offset of the offending opcode byte.
        offset: u32,
        /// The byte itself.
        byte: u8,
    },
    /// The instruction's immediate operand runs past the end of the byte-code.
    #[error(
        "instruction {opcode:?} at offset {offset} needs {len} bytes but the byte-code holds {code_len}"
    )]
    TruncatedOperand {
        /// Byte offset of the opcode byte.
        offset: u32,
        /// The opcode that was decoded before the operand was found short.
        opcode: Opcode,
        /// Its total instruction length.
        len: u8,
        /// Length of the byte-code.
        code_len: u32,
    },
}

/// Decodes the instruction at `offset`.
///
/// This is the only decode path: [`ScriptListing`] and the interpreter both go
/// through it, so a linear listing and an execution trace cannot disagree
/// about what an instruction is.
///
/// The two checks are made in the client's own order — opcode range first,
/// then instruction length against the buffer — because that order decides
/// which fault a malformed script reports.
///
/// # Errors
///
/// [`ScriptDecodeError`], per its variants. `offset >= code.len()` yields
/// `UnknownOpcode { byte: 0 }` rather than reading; callers that can reach
/// that state check it first, and the interpreter's loop-top check makes it
/// unreachable there.
pub fn decode_at(code: &[u8], offset: u32) -> Result<Instruction, ScriptDecodeError> {
    let code_len = u32::try_from(code.len()).unwrap_or(u32::MAX);
    let index = usize::try_from(offset).unwrap_or(usize::MAX);
    let byte = code
        .get(index)
        .copied()
        .ok_or(ScriptDecodeError::UnknownOpcode { offset, byte: 0 })?;
    let opcode =
        Opcode::from_byte(byte).ok_or(ScriptDecodeError::UnknownOpcode { offset, byte })?;

    let len = opcode.encoded_len();
    // The client's own check: an end past the byte-code faults, and an end
    // equal to its length is accepted -- the following loop-top check ends the
    // run instead.
    let end = offset.saturating_add(u32::from(len));
    if end > code_len {
        return Err(ScriptDecodeError::TruncatedOperand {
            offset,
            opcode,
            len,
            code_len,
        });
    }

    let operand_at = index.saturating_add(1);
    let operand = match opcode.operand_width() {
        1 => Operand::Register(code.get(operand_at).copied().unwrap_or(0)),
        2 => Operand::Target(u16::from_le_bytes(read_array(code, operand_at))),
        4 => Operand::Immediate(u32::from_le_bytes(read_array(code, operand_at))),
        _ => Operand::None,
    };
    Ok(Instruction {
        offset,
        opcode,
        operand,
    })
}

/// Copies `N` bytes out of `code` at `at`, zero-filling anything missing.
///
/// The length check in [`decode_at`] already guarantees the bytes are present;
/// the zero-fill exists so this function has no panicking path at all rather
/// than one that is merely unreachable. Little-endian at the call sites:
/// these immediates are file bytes with a defined byte order, never the
/// host's.
fn read_array<const N: usize>(code: &[u8], at: usize) -> [u8; N] {
    let mut out = [0u8; N];
    for (i, slot) in out.iter_mut().enumerate() {
        *slot = code.get(at.saturating_add(i)).copied().unwrap_or(0);
    }
    out
}

/// A linear listing of a byte-code buffer, from offset 0 forwards.
///
/// **A linear walk is not the same as the set of reachable instructions.**
/// Jump targets are absolute byte offsets and may land mid-instruction, so a
/// script can execute a byte sequence this iterator never yields. It is a
/// format check and a reporting tool, not a control-flow analysis.
///
/// Yields `Err` at most once and then ends.
///
/// Not `Copy` on purpose: an iterator that silently duplicates on assignment
/// is a trap, and `clippy::copy_iterator` says so.
#[derive(Clone, Debug)]
pub struct ScriptListing<'a> {
    code: &'a [u8],
    offset: u32,
    done: bool,
}

impl<'a> ScriptListing<'a> {
    /// Starts a listing of `code` at offset 0.
    #[must_use]
    pub const fn new(code: &'a [u8]) -> Self {
        Self {
            code,
            offset: 0,
            done: false,
        }
    }
}

impl Iterator for ScriptListing<'_> {
    type Item = Result<Instruction, ScriptDecodeError>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.done || usize::try_from(self.offset).unwrap_or(usize::MAX) >= self.code.len() {
            return None;
        }
        match decode_at(self.code, self.offset) {
            Ok(instruction) => {
                self.offset = instruction.next_offset();
                Some(Ok(instruction))
            }
            Err(e) => {
                self.done = true;
                Some(Err(e))
            }
        }
    }
}

/// Why a script could not be built from its container.
#[derive(Clone, PartialEq, Eq, Debug, thiserror::Error)]
pub enum SoundScriptError {
    /// The `ffna` container itself did not parse.
    #[error("sound script container: {0}")]
    Container(#[from] MapChunkError),
    /// The container carries no chunk with the given id.
    #[error("sound script container has no chunk {id} (expected the {what})")]
    MissingChunk {
        /// The chunk id looked for.
        id: u32,
        /// What that chunk holds, for the message.
        what: &'static str,
    },
}

/// A loaded sound script: the compiled unit the client publishes as `scod`.
///
/// Owned and immutable. **code is shared; a context is one
/// running instance.** One [`SoundScript`] may back any number of
/// [`crate::sound::vm::Context`]s.
///
/// # What this deliberately does not hold
///
/// The client keeps the script's own directory and resolves every sound and
/// music filename against it. Eden keeps the constant-pool entry verbatim and
/// leaves the join to the caller, which is the layer that knows how assets are
/// addressed. Nothing is lost: the effects the interpreter returns carry the
/// unresolved name.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct SoundScript {
    code: Vec<u8>,
    strings: Vec<String>,
    /// Each entry's `.dat` file id, decoded from its raw UTF-16 units: the
    /// lossy [`String`] in `strings` cannot carry an `n0` in the surrogate
    /// range back out.
    file_ids: Vec<Option<u32>>,
}

impl SoundScript {
    /// Builds a script from its two chunk payloads.
    ///
    /// `string_pool` is the `wchar_t` constant pool (chunk
    /// [`STRING_POOL_CHUNK_ID`]) and `bytecode` the instruction stream (chunk
    /// [`BYTECODE_CHUNK_ID`]), exactly as the script load locks them.
    ///
    /// Two loader behaviours are reproduced rather than approximated:
    /// [`APPENDED_TERMINATOR`] is appended to the byte-code, and the pool is
    /// split on NUL into a pointer table.
    ///
    /// **Infallible on purpose.** A malformed script is the normal case, not
    /// an exceptional one; refusing to build one here would move every such
    /// case out of the interpreter's typed handling and into a load error,
    /// and the client does no validation at load either.
    #[must_use]
    pub fn from_chunks(string_pool: &[u8], bytecode: &[u8]) -> Self {
        let mut code = Vec::with_capacity(bytecode.len().saturating_add(1));
        code.extend_from_slice(bytecode);
        code.push(APPENDED_TERMINATOR);
        let units = split_string_pool(string_pool);
        Self {
            code,
            strings: units.iter().map(|u| String::from_utf16_lossy(u)).collect(),
            file_ids: units.iter().map(|u| encoded_file_id(u)).collect(),
        }
    }

    /// Builds a script from a whole `ffna` container, the way
    /// The script load does.
    ///
    /// # Errors
    ///
    /// [`SoundScriptError::Container`] if the container does not parse, or
    /// [`SoundScriptError::MissingChunk`] if either chunk is absent. A
    /// zero-length chunk counts as absent: the client's container walker
    /// discards zero-byte chunks before they reach the lookup table.
    pub fn from_container(bytes: &[u8]) -> Result<Self, SoundScriptError> {
        let chunks = MapChunks::parse(bytes)?;
        let pool =
            find_chunk(&chunks, STRING_POOL_CHUNK_ID).ok_or(SoundScriptError::MissingChunk {
                id: STRING_POOL_CHUNK_ID,
                what: "constant pool",
            })?;
        let code =
            find_chunk(&chunks, BYTECODE_CHUNK_ID).ok_or(SoundScriptError::MissingChunk {
                id: BYTECODE_CHUNK_ID,
                what: "byte-code",
            })?;
        Ok(Self::from_chunks(pool, code))
    }

    /// The byte-code, with the loader's [`APPENDED_TERMINATOR`] on the end.
    #[must_use]
    pub fn code(&self) -> &[u8] {
        &self.code
    }

    /// The constant pool, split into entries.
    #[must_use]
    pub fn strings(&self) -> &[String] {
        &self.strings
    }

    /// One constant-pool entry, or `None` if the index is out of range.
    ///
    /// Takes an `i32` because that is what comes off the operand stack, and a
    /// script is free to push a negative one.
    #[must_use]
    pub fn string(&self, index: i32) -> Option<&str> {
        let index = usize::try_from(index).ok()?;
        self.strings.get(index).map(String::as_str)
    }

    /// The `.dat` file id constant-pool entry `index` names, when the entry is
    /// an encoded id pair (every retail UI and pregame script's entries are).
    /// `None` for an out-of-range index or an entry that
    /// is a real path, which Eden does not resolve.
    #[must_use]
    pub fn file_id(&self, index: i32) -> Option<u32> {
        let index = usize::try_from(index).ok()?;
        self.file_ids.get(index).copied().flatten()
    }

    /// A linear listing from offset 0. See [`ScriptListing`] on what that
    /// does and does not cover.
    #[must_use]
    pub fn listing(&self) -> ScriptListing<'_> {
        ScriptListing::new(&self.code)
    }
}

/// The payload of the last chunk with this raw id at variant 0, stage 0.
///
/// The client's container walker keeps the **last** occurrence of a duplicated
/// id and [`MapChunks`] preserves file order, so the last
/// match is the one taken here too.
fn find_chunk<'a>(chunks: &MapChunks<'a>, raw_id: u32) -> Option<&'a [u8]> {
    chunks
        .iter()
        .filter(|c| c.id.base.id() == raw_id && c.id.variant == 0 && c.id.stage == 0)
        .map(|c| c.bytes)
        .last()
}

/// Splits a `wchar_t` constant pool on NUL, as the script load does.
///
/// UTF-16LE, decoded lossily: a lone surrogate becomes U+FFFD rather than
/// rejecting the script. An odd trailing byte is dropped — half a `wchar_t`
/// is not one. The final NUL terminator does not produce a trailing empty
/// entry; an interior empty string does.
fn split_string_pool(pool: &[u8]) -> Vec<Vec<u16>> {
    let units: Vec<u16> = pool
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u16::from_le_bytes(*pair))
        .collect();
    let mut out: Vec<Vec<u16>> = units.split(|&u| u == 0).map(<[u16]>::to_vec).collect();
    // `split` yields a trailing empty segment for a NUL-terminated pool, and
    // one for an empty pool. Neither is an entry.
    if out.last().is_some_and(Vec::is_empty) {
        out.pop();
    }
    out
}

/// The path-to-id conversion for an entry that is
/// an encoded id pair rather than a path: exactly two units `(n0, n1)`, both
/// above `0xff`, giving `n0 + n1·0xff00 − 0xff00ff` (the same rule as
/// `map::water_shore::FileId`).
fn encoded_file_id(units: &[u16]) -> Option<u32> {
    let [n0, n1] = units else {
        return None;
    };
    if *n0 <= 0xff || *n1 <= 0xff {
        return None;
    }
    u32::from(*n1)
        .checked_mul(0xff00)?
        .checked_add(u32::from(*n0))?
        .checked_sub(0x00ff_00ff)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The format's machine-checkable invariant, over all 48 opcodes.
    #[test]
    fn instruction_length_equals_one_plus_operand_width() {
        for byte in 0..=MAX_OPCODE {
            let op = Opcode::from_byte(byte).expect("every byte 0x00..=0x2f is an opcode");
            assert_eq!(op.to_byte(), byte, "round trip at {byte:#04x}");
            assert_eq!(
                op.encoded_len(),
                1 + op.operand_width(),
                "length invariant broken at {byte:#04x}"
            );
        }
    }

    #[test]
    fn bytes_above_the_maximum_are_not_opcodes() {
        for byte in u16::from(MAX_OPCODE) + 1..=255 {
            let byte = u8::try_from(byte).expect("in range");
            assert!(Opcode::from_byte(byte).is_none(), "{byte:#04x}");
        }
    }

    #[test]
    fn operands_decode_little_endian_and_unaligned() {
        let code = [0x02, 0x78, 0x56, 0x34, 0x12, 0x09, 0xCD, 0xAB, 0x00, 0x1F];
        let imm = decode_at(&code, 0).expect("push_imm");
        assert_eq!(imm.operand, Operand::Immediate(0x1234_5678));
        let jmp = decode_at(&code, 5).expect("jmp");
        assert_eq!(jmp.operand, Operand::Target(0xABCD));
        let var = decode_at(&code, 8).expect("push_var");
        assert_eq!(var.operand, Operand::Register(0x1F));
    }

    #[test]
    fn a_truncated_operand_is_an_error_and_earlier_instructions_still_decode() {
        // JMP with only one of its two operand bytes present.
        let code = [0x03, 0x09, 0x01];
        let decoded: Vec<_> = ScriptListing::new(&code).collect();
        assert_eq!(decoded.len(), 2);
        assert!(decoded[0].is_ok());
        assert!(matches!(
            decoded[1],
            Err(ScriptDecodeError::TruncatedOperand {
                offset: 1,
                opcode: Opcode::Jmp,
                len: 3,
                code_len: 3
            })
        ));
    }

    #[test]
    fn an_unknown_opcode_stops_the_listing() {
        let code = [0x0A, 0x30];
        let decoded: Vec<_> = ScriptListing::new(&code).collect();
        assert_eq!(decoded.len(), 2);
        assert!(matches!(
            decoded[1],
            Err(ScriptDecodeError::UnknownOpcode {
                offset: 1,
                byte: 0x30
            })
        ));
    }

    #[test]
    fn the_loader_appends_an_end_opcode() {
        let script = SoundScript::from_chunks(&[], &[]);
        assert_eq!(script.code(), [Opcode::End.to_byte()]);
        let one: Vec<_> = script.listing().collect();
        assert_eq!(one.len(), 1);
        assert_eq!(one[0].expect("end").opcode, Opcode::End);
    }

    #[test]
    fn the_constant_pool_splits_on_nul() {
        // "ab\0\0cd\0" -- an interior empty entry survives, the terminator
        // does not become one.
        let pool: Vec<u8> = [
            u16::from(b'a'),
            u16::from(b'b'),
            0,
            0,
            u16::from(b'c'),
            u16::from(b'd'),
            0,
        ]
        .iter()
        .flat_map(|u| u.to_le_bytes())
        .collect();
        let script = SoundScript::from_chunks(&pool, &[]);
        assert_eq!(script.strings(), ["ab", "", "cd"]);
        assert_eq!(script.string(0), Some("ab"));
        assert_eq!(script.string(2), Some("cd"));
        assert_eq!(script.string(3), None);
        assert_eq!(script.string(-1), None);
    }

    #[test]
    fn an_odd_pool_drops_its_trailing_byte_rather_than_failing() {
        let script = SoundScript::from_chunks(&[b'x', 0x00, b'!'], &[]);
        assert_eq!(script.strings(), ["x"]);
    }

    #[test]
    fn a_container_without_both_chunks_is_refused() {
        // "ffna", type 1, one chunk: id 1, len 2, payload "\0\0".
        let mut bytes = b"ffna\x01".to_vec();
        bytes.extend_from_slice(&STRING_POOL_CHUNK_ID.to_le_bytes());
        bytes.extend_from_slice(&2u32.to_le_bytes());
        bytes.extend_from_slice(&[0, 0]);
        assert!(matches!(
            SoundScript::from_container(&bytes),
            Err(SoundScriptError::MissingChunk {
                id: BYTECODE_CHUNK_ID,
                ..
            })
        ));
        assert!(SoundScript::from_container(b"not a container").is_err());
    }

    #[test]
    fn a_whole_container_round_trips_to_a_script() {
        let pool: Vec<u8> = [u16::from(b'h'), u16::from(b'i'), 0]
            .iter()
            .flat_map(|u| u.to_le_bytes())
            .collect();
        let code = [
            Opcode::PushImm.to_byte(),
            0,
            0,
            0,
            0,
            Opcode::Play.to_byte(),
        ];
        let mut bytes = b"ffna\x01".to_vec();
        for (id, payload) in [
            (STRING_POOL_CHUNK_ID, &pool[..]),
            (BYTECODE_CHUNK_ID, &code[..]),
        ] {
            bytes.extend_from_slice(&id.to_le_bytes());
            bytes.extend_from_slice(&u32::try_from(payload.len()).expect("small").to_le_bytes());
            bytes.extend_from_slice(payload);
        }
        let script = SoundScript::from_container(&bytes).expect("two chunks present");
        assert_eq!(script.strings(), ["hi"]);
        assert_eq!(script.code().len(), code.len() + 1);
        let ops: Vec<Opcode> = script.listing().map(|i| i.expect("valid").opcode).collect();
        assert_eq!(ops, [Opcode::PushImm, Opcode::Play, Opcode::End]);
    }
}
