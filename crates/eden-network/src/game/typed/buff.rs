//! The buff messages (`StoC` 63–68, character block): what the client's buff manager keeps per agent
//! and the effect monitors show; `147 MinionCount` and `156 MoralePercent`,
//! the effect list's minion and morale icons. Numbers only.
//!
//! Field order: a buff added at its source `(target, agent, skill, int,
//! buffId)` — **the agent the upkeep is on comes first**, one added at its
//! target `(agent, source, skill, int, buffId)`, a timed one at its target
//! `(agent, skill, level, buffId, float duration)`, a timed one extended
//! `(agent, level, buffId, float duration)`; the widths are the receive table's
//! rows (`0x10` dword, `0x204` `u16`, `0x404` `u32`). A float travels as its
//! `u32` bits.

use super::wire::{Value, id, u};
use super::{AgentId, Reader, TypedError};
use crate::game::opcode::StocOpcode;

/// One buff message.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum BuffMessage {
    /// `63 BuffSourceAdd`: `agent` maintains a buff on `target` (upkeep).
    SourceAdd {
        /// The maintaining agent.
        agent: AgentId,
        /// The agent it is on.
        target: AgentId,
        /// The skill.
        skill: u16,
        /// The server's int (meaning not known).
        value: u32,
        /// The buff id.
        buff_id: u32,
    },
    /// `64 BuffSourceRemove`.
    SourceRemove {
        /// The maintaining agent.
        agent: AgentId,
        /// The buff id.
        buff_id: u32,
    },
    /// `65 BuffTargetAdd`: an untimed buff on `agent`, from `source`.
    TargetAdd {
        /// The agent the buff is on.
        agent: AgentId,
        /// The source agent.
        source: AgentId,
        /// The skill.
        skill: u16,
        /// The level.
        level: u32,
        /// The buff id.
        buff_id: u32,
    },
    /// `66 BuffTargetAddTimed`: a timed buff on `agent` (no source).
    TargetAddTimed {
        /// The agent the buff is on.
        agent: AgentId,
        /// The skill.
        skill: u16,
        /// The level.
        level: u32,
        /// The buff id.
        buff_id: u32,
        /// Seconds.
        duration: f32,
    },
    /// `67 BuffTargetExtendTimed`: the entry's level is replaced and its
    /// timer extended.
    TargetExtendTimed {
        /// The agent.
        agent: AgentId,
        /// The new level.
        level: u32,
        /// The buff id.
        buff_id: u32,
        /// Seconds.
        duration: f32,
    },
    /// `68 BuffTargetRemove`.
    TargetRemove {
        /// The agent.
        agent: AgentId,
        /// The buff id.
        buff_id: u32,
    },
    /// `156 MoralePercent {agent, u32 percent}`: the
    /// agent's morale; 100 is none (the effect list's morale icon goes).
    Morale {
        /// The agent.
        agent: AgentId,
        /// The percent.
        percent: u32,
    },
    /// `147 MinionCount {agent, u32 count}`: how many minions the agent
    /// controls; at 0 the effect list's minion icon goes.
    Minions {
        /// The agent.
        agent: AgentId,
        /// The count.
        count: u32,
    },
}

impl BuffMessage {
    /// The message `named` is, if it is one of these.
    pub(super) fn read(
        named: StocOpcode,
        r: &mut Reader<'_, '_>,
    ) -> Result<Option<Self>, TypedError> {
        use StocOpcode as S;
        Ok(Some(match named {
            S::BuffSourceAdd => Self::SourceAdd {
                target: r.agent()?,
                agent: r.agent()?,
                skill: r.u16()?,
                value: r.u32()?,
                buff_id: r.u32()?,
            },
            S::BuffSourceRemove => Self::SourceRemove {
                agent: r.agent()?,
                buff_id: r.u32()?,
            },
            S::BuffTargetAdd => Self::TargetAdd {
                agent: r.agent()?,
                source: r.agent()?,
                skill: r.u16()?,
                level: r.u32()?,
                buff_id: r.u32()?,
            },
            S::BuffTargetAddTimed => Self::TargetAddTimed {
                agent: r.agent()?,
                skill: r.u16()?,
                level: r.u32()?,
                buff_id: r.u32()?,
                duration: f32::from_bits(r.u32()?),
            },
            S::BuffTargetExtendTimed => Self::TargetExtendTimed {
                agent: r.agent()?,
                level: r.u32()?,
                buff_id: r.u32()?,
                duration: f32::from_bits(r.u32()?),
            },
            S::BuffTargetRemove => Self::TargetRemove {
                agent: r.agent()?,
                buff_id: r.u32()?,
            },
            S::MoralePercent => Self::Morale {
                agent: r.agent()?,
                percent: r.u32()?,
            },
            S::MinionCount => Self::Minions {
                agent: r.agent()?,
                count: r.u32()?,
            },
            _ => return Ok(None),
        }))
    }

    /// The opcode and the values in descriptor order, for
    /// [`super::GameMessage::to_wire`].
    pub(super) fn values(&self) -> (StocOpcode, Vec<Value>) {
        use StocOpcode as S;
        match *self {
            Self::SourceAdd {
                agent,
                target,
                skill,
                value,
                buff_id,
            } => (
                S::BuffSourceAdd,
                vec![id(target), id(agent), u(skill), u(value), u(buff_id)],
            ),
            Self::SourceRemove { agent, buff_id } => {
                (S::BuffSourceRemove, vec![id(agent), u(buff_id)])
            }
            Self::TargetAdd {
                agent,
                source,
                skill,
                level,
                buff_id,
            } => (
                S::BuffTargetAdd,
                vec![id(agent), id(source), u(skill), u(level), u(buff_id)],
            ),
            Self::TargetAddTimed {
                agent,
                skill,
                level,
                buff_id,
                duration,
            } => (
                S::BuffTargetAddTimed,
                vec![
                    id(agent),
                    u(skill),
                    u(level),
                    u(buff_id),
                    u(duration.to_bits()),
                ],
            ),
            Self::TargetExtendTimed {
                agent,
                level,
                buff_id,
                duration,
            } => (
                S::BuffTargetExtendTimed,
                vec![id(agent), u(level), u(buff_id), u(duration.to_bits())],
            ),
            Self::TargetRemove { agent, buff_id } => {
                (S::BuffTargetRemove, vec![id(agent), u(buff_id)])
            }
            Self::Morale { agent, percent } => (S::MoralePercent, vec![id(agent), u(percent)]),
            Self::Minions { agent, count } => (S::MinionCount, vec![id(agent), u(count)]),
        }
    }
}

#[cfg(test)]
pub(super) mod tests;
