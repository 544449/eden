//! The cinematic script container: the `260`
//! chunk reassembly and the command decoder, a pure parser with no renderer
//! or wire types.
//!
//! | Here | What it does |
//! |---|---|
//! | [`Chunks`] | A non-empty chunk appends; an empty one ends the script |
//! | [`Script::decode`] | Byte 0 the thread flag, then commands until the buffer ends |
//! | [`fields`] | each statement's wire fields after the common header |
//! | statements 8, 9 | decoded as position tokens, never stored as commands |
//! | the chain table | runs of equal `chain` after the decode |
//!
//! # Parser bounds
//!
//! - **Minimum valid input:** one byte (the thread flag); it decodes no command. An empty buffer
//!   is also accepted and decodes nothing.
//! - **Maximum allocation:** the reassembly is capped at [`MAX_SCRIPT_BYTES`] (the client has no
//!   cap: a recorded divergence); every command, string and token comes out of those bytes, so
//!   the decode allocates at most a small multiple of the cap.
//! - **Truncation / unknown statement / invalid offset:** a truncated field or an unterminated
//!   string stops the decode and keeps what was read ([`Script::truncated`]), as the client
//!   does; a statement with no fields or past 94 is a [`ScriptError`]. There is no offset in the
//!   format.

use eden_core::Cursor;

/// The most script bytes reassembled. **Eden's** bound: 64 `260` chunks.
pub const MAX_SCRIPT_BYTES: usize = 64 * 1024;
/// The statement count.
pub const STATEMENTS: u8 = 95;
/// Statement 8: a position token with its own `z`.
pub const DECLARE_POSITION: u8 = 8;
/// Statement 9: a position token on the terrain.
pub const DECLARE_GROUND: u8 = 9;

/// One wire field after the common header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wire {
    /// Code 0, unsigned.
    U8,
    /// Code 0, read signed (degrees).
    S8,
    /// Code 1, unsigned.
    U16,
    /// Code 1, read signed (degrees).
    S16,
    /// Code 2.
    U32,
    /// Code 3: NUL-terminated UTF-16LE.
    Str,
    /// Code 4: a `.dat` file id (read as code 2).
    File,
}

/// The command fields of `statement` after the common `u8 statement, [u8 thread], u8 chain, u32
/// time_ms`; `None` for a statement with none.
#[must_use]
pub const fn fields(statement: u8) -> Option<&'static [Wire]> {
    use Wire::{File, S8, S16, Str, U8, U16, U32};
    Some(match statement {
        1 | 27 | 28 | 54 => &[U32],
        10 | 11 | 82 | 85 => &[U16],
        12 => &[U16, U8],
        13 => &[U8, U8, U16],
        14 | 16 | 18 => &[File, U8],
        15 | 17 | 19 => &[U32, File, U8],
        20 => &[U16, U16, U16],
        21 => &[U8, U32],
        22 => &[U8, U8, U32],
        23 => &[U16, S16, S8, U8],
        24 | 26 | 32 | 33 | 83 | 89 | 90 => &[U8],
        25 => &[S8, U8],
        29 | 30 | 84 => &[U8, U8],
        31 | 86 => &[U8, U8, U8],
        34 => &[Str, U8],
        37 => &[U32, U8, U16],
        40 => &[U32, Str],
        41 => &[U32, Str, Str],
        44 => &[U32, U8],
        50 | 51 | 55 | 56 | 58 => &[U32, U32],
        52 | 53 => &[U32, U32, U32],
        57 => &[U32, U32, U8],
        76 => &[Str, Str, U16],
        _ => return None,
    })
}

/// One decoded operand.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Arg {
    /// An integer field (unsigned as read, or sign-extended for `S8`/`S16`).
    Int(i64),
    /// A string field's UTF-16 units (assumed: the game's encoded strings).
    Str(Vec<u16>),
}

impl Arg {
    /// The integer, or 0 for a string.
    #[must_use]
    pub fn int(&self) -> i64 {
        match self {
            Self::Int(v) => *v,
            Self::Str(_) => 0,
        }
    }

    /// The string units, or none for an integer.
    #[must_use]
    pub fn str(&self) -> &[u16] {
        match self {
            Self::Str(s) => s,
            Self::Int(_) => &[],
        }
    }
}

/// One command record, its operands as read.
#[derive(Clone, Debug, PartialEq)]
pub struct Command {
    /// The statement.
    pub statement: u8,
    /// The thread (0 when the script carries none).
    pub thread: u8,
    /// The chain.
    pub chain: u8,
    /// `(i32)ms / 1000`.
    pub time: f32,
    /// The operands, in [`fields`] order.
    pub args: Vec<Arg>,
}

impl Command {
    /// Operand `i` as an integer (0 past the end).
    #[must_use]
    pub fn int(&self, i: usize) -> i64 {
        self.args.get(i).map_or(0, Arg::int)
    }

    /// Operand `i` as string units (empty past the end).
    #[must_use]
    pub fn str(&self, i: usize) -> &[u16] {
        self.args.get(i).map_or(&[], Arg::str)
    }
}

/// A position token (statements 8 and 9).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PositionToken {
    /// The key the look-at statements name.
    pub key: u8,
    /// x, y.
    pub xy: [i32; 2],
    /// z; `None` for statement 9 (the terrain's altitude query).
    pub z: Option<i32>,
}

/// A fatal decode error.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ScriptError {
    /// A statement past the table.
    #[error("cinematic statement {0} is past the table")]
    PastTable(u8),
    /// A statement with no field list.
    #[error("cinematic statement {0} has no descriptor")]
    NoDescriptor(u8),
}

/// A decoded script.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Script {
    /// Byte 0: the commands carry thread ids.
    pub threads: bool,
    /// The commands, in wire order.
    pub commands: Vec<Command>,
    /// The position tokens.
    pub positions: Vec<PositionToken>,
    /// `{start, count}` per chain index, from runs of equal `chain` (a
    /// reappearing chain overwrites its entry).
    pub chains: Vec<(usize, usize)>,
    /// A field ran past the end or a string was unterminated: the decode
    /// stopped there.
    pub truncated: bool,
}

/// Units up to and consuming a NUL.
fn wstr(c: &mut Cursor<'_>) -> Option<Vec<u16>> {
    let mut out = Vec::new();
    loop {
        match c.u16_le().ok()? {
            0 => return Some(out),
            u => out.push(u),
        }
    }
}

impl Script {
    /// Byte 0, then commands until the end.
    ///
    /// # Errors
    ///
    /// [`ScriptError`] for a statement with no field list; a truncation is not an error
    /// ([`Self::truncated`]).
    pub fn decode(bytes: &[u8]) -> Result<Self, ScriptError> {
        let mut c = Cursor::new(bytes);
        let mut out = Self {
            threads: c.u8().is_ok_and(|b| b != 0),
            ..Self::default()
        };
        while !c.is_empty() {
            let Ok(statement) = c.u8() else { break };
            if statement >= STATEMENTS {
                return Err(ScriptError::PastTable(statement));
            }
            let read = match statement {
                DECLARE_POSITION | DECLARE_GROUND => {
                    Self::declaration(&mut c, statement).map(|token| out.positions.push(token))
                }
                _ => {
                    let list = fields(statement).ok_or(ScriptError::NoDescriptor(statement))?;
                    Self::command(&mut c, statement, out.threads, list)
                        .map(|cmd| out.commands.push(cmd))
                }
            };
            if read.is_none() {
                out.truncated = true;
                break;
            }
        }
        out.chains = chain_table(&out.commands);
        Ok(out)
    }

    fn declaration(c: &mut Cursor<'_>, statement: u8) -> Option<PositionToken> {
        let key = c.u8().ok()?;
        let xy = [c.i32_le().ok()?, c.i32_le().ok()?];
        let z = if statement == DECLARE_POSITION {
            Some(c.i32_le().ok()?)
        } else {
            None
        };
        Some(PositionToken { key, xy, z })
    }

    fn command(c: &mut Cursor<'_>, statement: u8, threads: bool, list: &[Wire]) -> Option<Command> {
        let thread = if threads { c.u8().ok()? } else { 0 };
        let chain = c.u8().ok()?;
        let ms = c.i32_le().ok()?;
        #[allow(
            clippy::cast_precision_loss,
            reason = "the client's int -> float / 1000"
        )]
        let time = ms as f32 / 1000.0;
        let mut args = Vec::with_capacity(list.len());
        for w in list {
            args.push(match w {
                Wire::U8 => Arg::Int(i64::from(c.u8().ok()?)),
                Wire::S8 => Arg::Int(i64::from(c.u8().ok()?.cast_signed())),
                Wire::U16 => Arg::Int(i64::from(c.u16_le().ok()?)),
                Wire::S16 => Arg::Int(i64::from(c.u16_le().ok()?.cast_signed())),
                Wire::U32 | Wire::File => Arg::Int(i64::from(c.u32_le().ok()?)),
                Wire::Str => Arg::Str(wstr(c)?),
            });
        }
        Some(Command {
            statement,
            thread,
            chain,
            time,
            args,
        })
    }

    /// The position token `key`.
    #[must_use]
    pub fn position(&self, key: u8) -> Option<PositionToken> {
        self.positions.iter().rev().find(|p| p.key == key).copied()
    }
}

/// `{start, count}` per chain from runs of equal `chain`.
fn chain_table(commands: &[Command]) -> Vec<(usize, usize)> {
    let max = commands.iter().map(|c| c.chain).max();
    let mut table = vec![(0, 0); max.map_or(0, |m| usize::from(m) + 1)];
    let mut start = 0;
    while let Some(first) = commands.get(start) {
        let len = commands
            .get(start..)
            .unwrap_or(&[])
            .iter()
            .take_while(|c| c.chain == first.chain)
            .count();
        if let Some(slot) = table.get_mut(usize::from(first.chain)) {
            *slot = (start, len);
        }
        start = start.saturating_add(len.max(1));
    }
    table
}

/// The `260` chunk buffer.
#[derive(Clone, Debug, Default)]
pub struct Chunks {
    bytes: Vec<u8>,
    overflowed: bool,
}

impl Chunks {
    /// One `260`: `Some(script bytes)` on the zero-count chunk (the buffer is
    /// emptied), `None` while chunks arrive. Bytes past
    /// [`MAX_SCRIPT_BYTES`] are dropped and the script refused.
    pub fn push(&mut self, chunk: &[u8]) -> Option<Result<Vec<u8>, usize>> {
        if chunk.is_empty() {
            let bytes = std::mem::take(&mut self.bytes);
            let over = std::mem::take(&mut self.overflowed);
            return Some(if over { Err(bytes.len()) } else { Ok(bytes) });
        }
        if self.bytes.len().saturating_add(chunk.len()) > MAX_SCRIPT_BYTES {
            self.overflowed = true;
        } else {
            self.bytes.extend_from_slice(chunk);
        }
        None
    }
}
