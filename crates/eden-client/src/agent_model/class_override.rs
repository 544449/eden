//! `174 OverrideClass(agent, class)`: a character drawn as an NPC class's
//! model (a dervish avatar, a transformation), and the `BlockAvatarForm` switch
//! that keeps your own character's look.
//!
//! The client:
//! - only a character is overridden. `class != 0` keeps the handle `class +
//!   0x20000000` (the NPC class handle, [`override_tag`]); `class == 0`
//!   reverts.
//! - The override builds the class's monster model as the agent's model, with
//!   its own animation table, its scale and the held lead/off items, then plays
//!   [`OVERRIDE_STATE`] when the new table has that state, else the default
//!   animation. The revert puts the agent's own model back with its scale and
//!   plays the default animation, never state 15.
//!
//! Eden: [`ClassOverrides`] holds each agent's handle; `AgentKinds::for_row`
//! draws a living agent as its override class's kind once that class's `86`
//! is known (else as its own), and the agent view's scene redraws it on the
//! change, playing [`OVERRIDE_STATE`] (`AgentScene::class_override`).
//!
//! GWToolbox (`GameSettings.cpp:1565-1570`, origin/dev `090f4ef59`; default
//! off, `GameSettings.h:143`): "Prevent dervish avatar elites from changing
//! your character's appearance" blocks the `174` for your controlled agent
//! when the class's model file is one of [`AVATAR_MODEL_FILES`] ([`blocked`]).
//! Source: the switch's rule and its five file ids are GWToolbox's.

use std::collections::BTreeMap;

use super::model::AgentKind;
use crate::world::CharAnimation;

/// The character override's `class + 0x20000000`: the monster table's tag
/// (`eden_network::game::typed::MODEL_TAG_NPC`).
pub const NPC_CLASS_TAG: u32 = 0x2000_0000;

/// The state the class override plays on the new model when its table has it
/// (the sequence of `(wield, 0xf)`); its end returns to the default animation
/// (end triggers 14–16).
pub const OVERRIDE_STATE: CharAnimation = 0xf;

/// GWToolbox's `avatar_model_file_ids` (`GameSettings.cpp:1566`): the five
/// dervish avatar forms' model files.
pub const AVATAR_MODEL_FILES: [u32; 5] = [0x3F8B, 0x3F4B, 0x3AAA, 0x3F81, 0x3212];

/// The most agents [`ClassOverrides`] holds. **Eden's bound** over one
/// instance's characters: past it a new override is not kept (the agent
/// keeps its own look).
pub const MAX_OVERRIDES: usize = 4096;

/// The char record's override handle for `class`: `class + 0x20000000`
/// (wrapping, as the client's add); `None` for `0`, the revert.
#[must_use]
pub const fn override_tag(class: u32) -> Option<u32> {
    if class == 0 {
        None
    } else {
        Some(class.wrapping_add(NPC_CLASS_TAG))
    }
}

/// The model file an NPC class draws: `86`'s file (the skeleton of a
/// composite one); `None` for any other kind.
#[must_use]
pub const fn class_model_file(kind: &AgentKind) -> Option<u32> {
    match kind {
        AgentKind::Npc { model_file_id } => Some(*model_file_id),
        AgentKind::CompositeNpc {
            skeleton_file_id, ..
        } => Some(*skeleton_file_id),
        AgentKind::Player { .. } | AgentKind::GroundItem(_) => None,
    }
}

/// `BlockAvatarForm` (`GameSettings.cpp:1567-1569`): the `174` is dropped when the switch
/// is on, `agent` is the controlled one and its class (known: GWToolbox's
/// `GetNPCByID`) draws one of [`AVATAR_MODEL_FILES`]. A revert (`class 0`,
/// no NPC) is never dropped.
#[must_use]
pub fn blocked(
    block: bool,
    agent: u32,
    controlled: Option<u32>,
    class_kind: Option<&AgentKind>,
) -> bool {
    block
        && controlled == Some(agent)
        && class_kind
            .and_then(class_model_file)
            .is_some_and(|file| AVATAR_MODEL_FILES.contains(&file))
}

/// Each overridden agent's class handle.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ClassOverrides {
    by_agent: BTreeMap<u32, u32>,
}

impl ClassOverrides {
    /// The character override `(agent, class)`: the slot set (`class != 0`)
    /// or cleared. `true` when the agent's handle changed.
    pub fn apply(&mut self, agent: u32, class: u32) -> bool {
        match override_tag(class) {
            Some(tag) => {
                if self.by_agent.len() >= MAX_OVERRIDES && !self.by_agent.contains_key(&agent) {
                    return false;
                }
                self.by_agent.insert(agent, tag) != Some(tag)
            }
            None => self.by_agent.remove(&agent).is_some(),
        }
    }

    /// Agent `agent`'s override handle, if one is set.
    #[must_use]
    pub fn tag(&self, agent: u32) -> Option<u32> {
        self.by_agent.get(&agent).copied()
    }

    /// A new instance: its agents are new (the char records go with them).
    pub fn clear(&mut self) {
        self.by_agent.clear();
    }
}

/// The most redraws [`OverrideFeed`] keeps for the agent view (the oldest go
/// past it: that agent's redraw plays the default animation).
pub const MAX_QUEUED: usize = 64;

/// The session's side of `174`: the switch, the slot in the kinds, and
/// the agent view's redraws (`AgentScene::class_override`) not taken yet.
#[derive(Debug, Clone, Default)]
pub struct OverrideFeed {
    /// [`blocked`]'s switch (GWToolbox's `block_dervish_avatar_form`).
    pub block: bool,
    queued: std::collections::VecDeque<(u32, bool)>,
}

impl OverrideFeed {
    /// One `174 OverrideClass(agent, class)` onto `kinds`, unless `BlockAvatarForm` drops
    /// it for `controlled`. A changed slot queues `(agent, on)`: `on` when
    /// the agent now draws as a known class. `false` when dropped.
    pub fn apply(
        &mut self,
        kinds: &mut super::AgentKinds,
        (agent, class): (u32, u32),
        controlled: Option<u32>,
    ) -> bool {
        let known = override_tag(class).and_then(|tag| kinds.get(tag));
        if blocked(self.block, agent, controlled, known) {
            return false;
        }
        let on = known.is_some();
        if kinds.set_class_override(agent, class) {
            if self.queued.len() >= MAX_QUEUED {
                self.queued.pop_front();
            }
            self.queued.push_back((agent, on));
        }
        true
    }

    /// Takes the queued redraws, oldest first.
    pub fn take(&mut self) -> Vec<(u32, bool)> {
        self.queued.drain(..).collect()
    }

    /// A new instance: nothing queued.
    pub fn clear(&mut self) {
        self.queued.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent_model::{AgentKinds, frames_from};
    use crate::world::{AgentId, AgentKind as WorldKind, AgentSnapshot, WorldSnapshot};
    use eden_pathing::MapPoint;

    const PLAYER_TAG: u32 = 0x3000_0001;
    const CLASS: u32 = 0x1234;

    fn row(id: u32, model_id: u32, kind: WorldKind) -> AgentSnapshot {
        AgentSnapshot {
            id: AgentId(id),
            model_id,
            kind,
            flags: 0,
            point: MapPoint::new(0.0, 0.0, 0),
            z: Some(0.0),
            facing: 0.0,
            direction: [1.0, 0.0],
            velocity: [0.0; 2],
            moving: false,
            movement_animation: None,
            radius: 0.0,
        }
    }

    fn player() -> AgentKind {
        AgentKind::Player {
            appearance: 7,
            worn: Vec::new(),
        }
    }

    /// The character override: `class + 0x20000000` into the slot, `0`
    /// clears it; the handle changes only when it differs. **Fails if** the
    /// tag is not the client's add or a revert keeps the slot.
    #[test]
    fn the_slot_holds_the_class_handle_and_zero_reverts() {
        assert_eq!(override_tag(CLASS), Some(0x2000_1234));
        assert_eq!(override_tag(0), None);
        let mut slots = ClassOverrides::default();
        assert!(slots.apply(5, CLASS));
        assert!(!slots.apply(5, CLASS), "the same class: no change");
        assert_eq!(slots.tag(5), Some(0x2000_1234));
        assert!(slots.apply(5, 0));
        assert_eq!(slots.tag(5), None);
        assert!(!slots.apply(5, 0), "nothing to revert");
    }

    /// A living agent overridden to a known class draws as that class; an
    /// unknown class, a revert, and the other agents draw as their own; a
    /// ground item or gadget is never overridden. **Fails if** `for_row`
    /// ignores the override, or draws nothing for an unknown class.
    #[test]
    fn an_overridden_character_draws_as_its_class_until_the_revert() {
        let avatar = AgentKind::Npc {
            model_file_id: 0x3F8B,
        };
        let mut kinds = AgentKinds::default();
        kinds.insert(PLAYER_TAG, player());
        kinds.insert(NPC_CLASS_TAG | CLASS, avatar.clone());
        let snapshot = WorldSnapshot {
            time_ms: 0,
            agents: vec![
                row(1, PLAYER_TAG, WorldKind::Living),
                row(2, PLAYER_TAG, WorldKind::Living),
            ],
        };
        let drawn = |kinds: &AgentKinds| -> Vec<AgentKind> {
            frames_from(&snapshot, kinds)
                .0
                .into_iter()
                .map(|f| f.kind)
                .collect()
        };
        assert!(kinds.set_class_override(1, CLASS));
        assert_eq!(drawn(&kinds), vec![avatar, player()]);
        assert!(kinds.set_class_override(1, 0));
        assert_eq!(drawn(&kinds), vec![player(), player()]);
        // A class whose `86` never came: its own look.
        assert!(kinds.set_class_override(2, 0x99));
        assert_eq!(drawn(&kinds), vec![player(), player()]);
        // A non-character agent with the same id is never overridden.
        let other = WorldSnapshot {
            time_ms: 0,
            agents: vec![row(1, PLAYER_TAG, WorldKind::Other(5))],
        };
        kinds.set_class_override(1, CLASS);
        assert_eq!(frames_from(&other, &kinds).0[0].kind, player());
    }

    /// Only with the switch on, only the controlled agent, only an
    /// avatar's model file (a composite class by its skeleton), never an
    /// unknown class. **Fails if** any condition is dropped or a file id
    /// differs from GWToolbox's.
    #[test]
    fn only_your_own_avatar_form_is_blocked() {
        let avatar = |file| AgentKind::Npc {
            model_file_id: file,
        };
        for file in [0x3F8B, 0x3F4B, 0x3AAA, 0x3F81, 0x3212] {
            assert!(blocked(true, 9, Some(9), Some(&avatar(file))), "{file:#x}");
        }
        let composite = AgentKind::CompositeNpc {
            skeleton_file_id: 0x3212,
            parts: vec![1],
        };
        assert!(blocked(true, 9, Some(9), Some(&composite)));
        assert!(!blocked(false, 9, Some(9), Some(&avatar(0x3F8B))), "off");
        assert!(!blocked(true, 8, Some(9), Some(&avatar(0x3F8B))), "another");
        assert!(!blocked(true, 9, None, Some(&avatar(0x3F8B))));
        assert!(
            !blocked(true, 9, Some(9), Some(&avatar(0x3F8C))),
            "not an avatar"
        );
        assert!(!blocked(true, 9, Some(9), None), "unknown class");
    }

    /// The feed: `BlockAvatarForm` on drops your own avatar form (no slot, nothing
    /// queued) but not another player's; a known class queues `on`, a
    /// revert `off`, a repeat nothing. **Fails if** the switch is not
    /// consulted before the slot, or the queue misses a change.
    #[test]
    fn the_feed_drops_your_avatar_and_queues_each_change() {
        let mut kinds = AgentKinds::default();
        kinds.insert(
            NPC_CLASS_TAG | CLASS,
            AgentKind::Npc {
                model_file_id: 0x3F4B,
            },
        );
        let mut feed = OverrideFeed {
            block: true,
            ..OverrideFeed::default()
        };
        assert!(!feed.apply(&mut kinds, (9, CLASS), Some(9)), "your own");
        assert!(feed.take().is_empty(), "nothing queued");
        assert!(
            feed.apply(&mut kinds, (4, CLASS), Some(9)),
            "another player"
        );
        assert!(feed.apply(&mut kinds, (4, CLASS), Some(9)), "a repeat");
        feed.block = false;
        assert!(feed.apply(&mut kinds, (9, CLASS), Some(9)));
        assert!(feed.apply(&mut kinds, (9, 0), Some(9)));
        assert_eq!(feed.take(), vec![(4, true), (9, true), (9, false)]);
        assert!(feed.take().is_empty(), "drained");
    }
}
