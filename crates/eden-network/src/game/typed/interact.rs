//! The interaction dialog's messages: an NPC's (character block, 126–130)
//! and a gadget's (gadget block, 266–268), the same interact button data
//! through duplicated plumbing.
//!
//! - `128 InteractData` / `267 InfoData`: a body chunk, appended
//!   (the client writes over the previous
//!   terminator; a long body is several messages).
//! - `129 InteractFinalize` / `268 InfoFinalize`: the body is complete and
//!   the window opens, mode 1 from the NPC, 0 from the gadget; the mode picks
//!   the reply opcode (`CtoS 59` / `83`).
//! - `126 InteractButton` / `266 InfoButton`: one option,
//!   `{icon, text, id, word}`. The last word is a **skill id**: an icon-`0x1b`
//!   option shows that skill's image and tip. `0xFFFFFFFF` is no skill.
//! - `130 InteractPlaceSkill` `(agent, u32)`. Meaning unknown.
//!
//! The texts are encoded strings ([`EncodedText`]).

use super::wire::{Value, text, u};
use super::{EncodedText, Reader, TypedError};
use crate::game::opcode::StocOpcode;

/// Who opened the dialog: the reply opcode follows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum InteractSource {
    /// An NPC (character block, mode 1: `CtoS 59 OrderInteractResponse`).
    Npc,
    /// A gadget (gadget block, mode 0: `CtoS 83 OrderUseResponse`).
    Gadget,
}

/// One interaction message.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum InteractMessage {
    /// `128` / `267`: a body chunk.
    Data {
        /// NPC or gadget.
        source: InteractSource,
        /// The chunk.
        text: EncodedText,
    },
    /// `129` / `268`: the body is complete; the dialog opens for `agent`.
    Finalize {
        /// NPC or gadget.
        source: InteractSource,
        /// The speaker.
        agent: u32,
    },
    /// `126` / `266`: an option.
    Button {
        /// NPC or gadget.
        source: InteractSource,
        /// The icon type; `0xc` is routed to the parent instead of making a
        /// button (meaning unknown).
        icon: u8,
        /// The option text.
        text: EncodedText,
        /// The option id, sent back in the reply.
        id: u32,
        /// The skill id an icon-`0x1b` option shows (`0xFFFFFFFF` = none; `u16`
        /// on `266`).
        word: u32,
    },
    /// `130 InteractPlaceSkill`.
    PlaceSkill {
        /// The agent.
        agent: u32,
        /// The `u16`.
        value: u16,
    },
}

impl InteractMessage {
    /// The message `named` is, if it is one of these.
    pub(super) fn read(
        named: StocOpcode,
        r: &mut Reader<'_, '_>,
    ) -> Result<Option<Self>, TypedError> {
        use InteractSource as Src;
        use StocOpcode as S;
        let button = |r: &mut Reader<'_, '_>, source| {
            Ok::<_, TypedError>(Self::Button {
                source,
                icon: r.u8()?,
                text: EncodedText(r.units()?),
                id: r.u32()?,
                word: r.u32()?,
            })
        };
        Ok(Some(match named {
            S::InteractData => Self::Data {
                source: Src::Npc,
                text: EncodedText(r.units()?),
            },
            S::InfoData => Self::Data {
                source: Src::Gadget,
                text: EncodedText(r.units()?),
            },
            S::InteractFinalize => Self::Finalize {
                source: Src::Npc,
                agent: r.u32()?,
            },
            S::InfoFinalize => Self::Finalize {
                source: Src::Gadget,
                agent: r.u32()?,
            },
            S::InteractButton => button(r, Src::Npc)?,
            S::InfoButton => button(r, Src::Gadget)?,
            S::InteractPlaceSkill => Self::PlaceSkill {
                agent: r.u32()?,
                value: r.u16()?,
            },
            _ => return Ok(None),
        }))
    }

    /// The opcode and the values in descriptor order.
    pub(super) fn values(&self) -> (StocOpcode, Vec<Value>) {
        use InteractSource as Src;
        use StocOpcode as S;
        match self {
            Self::Data { source, text: t } => (
                match source {
                    Src::Npc => S::InteractData,
                    Src::Gadget => S::InfoData,
                },
                vec![text(&t.0)],
            ),
            Self::Finalize { source, agent } => (
                match source {
                    Src::Npc => S::InteractFinalize,
                    Src::Gadget => S::InfoFinalize,
                },
                vec![u(*agent)],
            ),
            Self::Button {
                source,
                icon,
                text: t,
                id,
                word,
            } => (
                match source {
                    Src::Npc => S::InteractButton,
                    Src::Gadget => S::InfoButton,
                },
                vec![u(*icon), text(&t.0), u(*id), u(*word)],
            ),
            Self::PlaceSkill { agent, value } => {
                (S::InteractPlaceSkill, vec![u(*agent), u(*value)])
            }
        }
    }
}

#[cfg(test)]
pub(super) mod tests;
