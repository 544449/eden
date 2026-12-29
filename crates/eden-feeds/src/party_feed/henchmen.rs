//! The instance's henchmen: the ones the server lists (`113`), in view or
//! not, until it blanks the agent (`62`) or the next map loads.
//!
//! The client keeps them as a set in the order of their agent ids; a blanked
//! agent leaves it, one that only goes out of view stays; the server sends a
//! henchman's own name (`155`), level (`159`, `0x24`) and professions (`166`)
//! before it lists it, and lists it before it is in view. A henchman in view
//! that is not listed stands after the listed ones while it is in view.

use std::collections::{BTreeMap, BTreeSet};

use eden_client::agent_stats::notify;
use eden_link::game::{CharacterMisc, ItemMessage};

/// What one message says of the henchmen. It travels with the party feed, so
/// that the map load that forgets the old ones keeps its place before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HenchmanFact {
    /// `113 HenchmanAgent`: this agent is a henchman.
    Listed(u32),
    /// `62 BlankAgent`: this agent is no more.
    Gone(u32),
    /// `159`: an agent's level, a henchman's or not: it comes before `113`.
    Level {
        /// The agent.
        agent: u32,
        /// Its level.
        level: u32,
    },
}

impl HenchmanFact {
    /// What `message` says; `None`: nothing.
    pub fn of(message: &ItemMessage) -> Option<Self> {
        Some(match *message {
            ItemMessage::Service(CharacterMisc::HenchmanAgent { agent }) => Self::Listed(agent),
            ItemMessage::BlankAgent { agent } => Self::Gone(agent),
            ItemMessage::AgentNotify {
                id: notify::LEVEL | notify::LEVEL_UP,
                agent,
                value: level,
                float: false,
                ..
            } => Self::Level { agent, level },
            _ => return None,
        })
    }
}

/// The henchmen and what this instance said of them.
#[derive(Debug, Default)]
pub(super) struct Henchmen {
    listed: BTreeSet<u32>,
    /// The listed ones the party host's name is of: it keeps the names of
    /// the last map, whose agents had the same ids.
    named: BTreeSet<u32>,
    levels: BTreeMap<u32, u32>,
    /// The class's primary profession of those seen.
    primaries: BTreeMap<u32, u8>,
}

impl Henchmen {
    pub(super) fn apply(&mut self, fact: HenchmanFact) {
        match fact {
            HenchmanFact::Listed(agent) => {
                self.listed.insert(agent);
            }
            HenchmanFact::Gone(agent) => {
                self.listed.remove(&agent);
                self.named.remove(&agent);
                self.levels.remove(&agent);
                self.primaries.remove(&agent);
            }
            HenchmanFact::Level { agent, level } => {
                self.levels.insert(agent, level);
            }
        }
    }

    /// `agent` was named now.
    pub(super) fn name(&mut self, agent: u32) {
        if self.listed.contains(&agent) {
            self.named.insert(agent);
        }
    }

    /// Whether the party host's name of `agent` is this henchman's.
    pub(super) fn is_named(&self, agent: u32) -> bool {
        !self.listed.contains(&agent) || self.named.contains(&agent)
    }

    /// The listed henchmen, then those only in view; `in_view` with their
    /// classes' primary professions.
    pub(super) fn with(&mut self, in_view: impl IntoIterator<Item = (u32, u8)>) -> Vec<u32> {
        let mut all: Vec<u32> = self.listed.iter().copied().collect();
        for (agent, primary) in in_view {
            self.primaries.insert(agent, primary);
            if !self.listed.contains(&agent) {
                all.push(agent);
            }
        }
        all
    }

    pub(super) fn level(&self, agent: u32) -> Option<u32> {
        self.levels.get(&agent).copied()
    }

    /// The class's primary profession; 0: not known.
    pub(super) fn primary(&self, agent: u32) -> u8 {
        self.primaries.get(&agent).copied().unwrap_or(0)
    }
}
