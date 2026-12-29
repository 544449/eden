//! The buffs each agent maintains: who maintains which buff on whom.
//!
//! One entry per agent, its buff sources kept sorted by `buffId`. Every change comes back as a
//! [`BuffBroadcast`]; a refused change (a duplicate `buffId`, a remove of an unknown agent or
//! id) comes back as `None`. The store does not check skills, as the client does not.
//!
//! The events are typed (the composition root decodes the wire), so nothing here parses bytes.
//! Growth: one 16-byte entry per accepted add, bounded only by the server, as in the client.

use std::collections::BTreeMap;

use super::{AgentId, BuffId, SkillId};

/// A buff source: a buff `agent` maintains on `target`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BuffSource {
    /// The skill.
    pub skill: SkillId,
    /// A server-sent `int` whose meaning is not known.
    pub value: i32,
    /// The buff id.
    pub buff_id: BuffId,
    /// The agent the buff is maintained ON (what a click selects).
    pub target: AgentId,
}

/// A decoded game-server message the store consumes. Field order is the
/// wire's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuffEvent {
    /// `StoC` 63 `BuffSourceAdd`.
    SourceAdd {
        /// The agent the buff is maintained on.
        target: AgentId,
        /// The maintaining agent (the caster): the store's key.
        agent: AgentId,
        /// The skill (wire `u16`).
        skill: SkillId,
        /// The unread `int`.
        value: i32,
        /// The buff id.
        buff_id: BuffId,
    },
    /// `StoC` 64 `BuffSourceRemove`.
    SourceRemove {
        /// The maintaining agent.
        agent: AgentId,
        /// The buff id.
        buff_id: BuffId,
    },
}

/// A change of the store.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuffBroadcast {
    /// A new upkeep.
    SourceAdded {
        /// The maintaining agent.
        agent: AgentId,
        /// The entry as stored.
        buff: BuffSource,
    },
    /// An upkeep ended.
    SourceRemoved {
        /// The maintaining agent.
        agent: AgentId,
        /// The buff id.
        buff_id: BuffId,
    },
}

/// One agent's buffs. The target side goes here too when the `Effects` list is
/// built.
#[derive(Clone, Debug, Default)]
struct AgentBuffs {
    /// Sorted by `buff_id`, unique.
    sources: Vec<BuffSource>,
}

/// The buff store.
#[derive(Clone, Debug, Default)]
pub struct BuffStore {
    agents: BTreeMap<AgentId, AgentBuffs>,
}

impl BuffStore {
    /// An empty store.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Applies one message; `Some` is the change.
    pub fn apply(&mut self, ev: BuffEvent) -> Option<BuffBroadcast> {
        match ev {
            BuffEvent::SourceAdd {
                target,
                agent,
                skill,
                value,
                buff_id,
            } => {
                // The agent's state is created before the duplicate test.
                let sources = &mut self.agents.entry(agent).or_default().sources;
                let at = sources
                    .binary_search_by_key(&buff_id, |s| s.buff_id)
                    .err()?;
                let buff = BuffSource {
                    skill,
                    value,
                    buff_id,
                    target,
                };
                sources.insert(at, buff);
                Some(BuffBroadcast::SourceAdded { agent, buff })
            }
            BuffEvent::SourceRemove { agent, buff_id } => {
                let sources = &mut self.agents.get_mut(&agent)?.sources;
                let at = sources.binary_search_by_key(&buff_id, |s| s.buff_id).ok()?;
                sources.remove(at);
                Some(BuffBroadcast::SourceRemoved { agent, buff_id })
            }
        }
    }

    /// The agent's upkeeps, `buffId` ascending.
    #[must_use]
    pub fn sources(&self, agent: AgentId) -> &[BuffSource] {
        self.agents
            .get(&agent)
            .map_or(&[], |a| a.sources.as_slice())
    }
}
