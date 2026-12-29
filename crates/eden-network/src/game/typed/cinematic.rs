//! The cinematic messages, `StoC 254`–`261`. The script bytes cross as they
//! came; the reassembly and the decode are `eden-client`'s (`cinematic`).
//!
//! Field order is the recv table's (`super::super::table`).

use super::wire::{Value, text, u};
use super::{EncodedText, Reader, TypedError};
use crate::game::decode::Field;
use crate::game::opcode::StocOpcode;

/// The most bytes one `260` chunk carries (`0x4000b`'s reserve).
pub const SCRIPT_CHUNK_MAX: usize = 1024;

/// One cinematic message.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum CinematicMessage {
    /// `254 Abort`: the script aborts, the end on the next frame.
    Abort,
    /// `255 AbortStatus {u8, u8}`: the skip count (Headquarter's `skip_count,
    /// member_count`, assumed).
    AbortStatus {
        /// The first byte.
        skips: u8,
        /// The second byte.
        members: u8,
    },
    /// `256 ActivateChain {u8}`.
    ActivateChain {
        /// The chain.
        chain: u8,
    },
    /// `257 AlreadyPlaying {u8}`: an empty script, the banner when non-zero.
    AlreadyPlaying {
        /// The byte.
        flag: u8,
    },
    /// `258 LabelCharacter {u32 token, u16 agent, wstr name}`.
    LabelCharacter {
        /// The script's character token.
        token: u32,
        /// The agent it binds.
        agent: u16,
        /// The display name (an encoded string, or a literal one).
        name: EncodedText,
    },
    /// `259 Play`.
    Play,
    /// `260 Script {u16 count, u8[count]}`: a chunk; empty = build.
    Script {
        /// The chunk's bytes.
        bytes: Vec<u8>,
    },
    /// `261 Terminate`.
    Terminate,
}

impl CinematicMessage {
    pub(super) fn read(
        named: StocOpcode,
        r: &mut Reader<'_, '_>,
    ) -> Result<Option<Self>, TypedError> {
        use StocOpcode as S;
        Ok(Some(match named {
            S::Abort => Self::Abort,
            S::AbortStatus => Self::AbortStatus {
                skips: r.u8()?,
                members: r.u8()?,
            },
            S::ActivateChain => Self::ActivateChain { chain: r.u8()? },
            S::AlreadyPlaying => Self::AlreadyPlaying { flag: r.u8()? },
            S::LabelCharacter => Self::LabelCharacter {
                token: r.u32()?,
                agent: r.u16()?,
                name: EncodedText(r.units()?),
            },
            S::Play => Self::Play,
            S::Script => match r.next()? {
                Field::Array {
                    elements,
                    element_bytes: 1,
                    ..
                } if elements.len() <= SCRIPT_CHUNK_MAX => Self::Script {
                    bytes: elements.to_vec(),
                },
                _ => return Err(r.shape()),
            },
            S::Terminate => Self::Terminate,
            _ => return Ok(None),
        }))
    }

    pub(super) fn values(&self) -> (StocOpcode, Vec<Value>) {
        use StocOpcode as S;
        match self {
            Self::Abort => (S::Abort, Vec::new()),
            Self::AbortStatus { skips, members } => (S::AbortStatus, vec![u(*skips), u(*members)]),
            Self::ActivateChain { chain } => (S::ActivateChain, vec![u(*chain)]),
            Self::AlreadyPlaying { flag } => (S::AlreadyPlaying, vec![u(*flag)]),
            Self::LabelCharacter { token, agent, name } => {
                (S::LabelCharacter, vec![u(*token), u(*agent), text(&name.0)])
            }
            Self::Play => (S::Play, Vec::new()),
            Self::Script { bytes } => (S::Script, vec![Value::Array(bytes.clone())]),
            Self::Terminate => (S::Terminate, Vec::new()),
        }
    }
}
