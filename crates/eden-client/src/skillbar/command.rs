//! What the skillbar asks the composition root to send: neutral `CtoS`
//! values, encoded by the protocol layer.
//!
//! Sent (the casts) through `eden-cli`'s
//! `bar_order`; the hero commands have no producer yet. Opcodes and field counts are the
//! client's.

use super::{HOT_KEYS, SkillId};
use crate::world::AgentId;

/// One `CtoS` message the bar composes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkillbarCommand {
    /// `CtoS 0x46 OrderSkill {skill, copy, target, alert}`.
    OrderSkill {
        /// The skill.
        skill: SkillId,
        /// Its copy.
        copy: u32,
        /// The target agent; 0 = none (untargeted).
        target: AgentId,
        /// The alert (Ctrl) key was held: the server writes the chat line.
        alert: bool,
    },
    /// `CtoS 0x27 OrderAttackSkill` — the same, for type `0x0E`.
    OrderAttackSkill {
        /// The skill.
        skill: SkillId,
        /// Its copy.
        copy: u32,
        /// The target agent; 0 = none.
        target: AgentId,
        /// The alert key was held.
        alert: bool,
    },
    /// `CtoS 0x23 OrderAlertSimple {simple alert, agent}`.
    AlertSimple {
        /// The simple alert: 9 from a slot press in an outpost.
        alert: u32,
        /// The slot's agent.
        agent: AgentId,
    },
    /// `CtoS 0x5C SkillSetHotKey`.
    SetHotKey {
        /// The bar's agent.
        agent: AgentId,
        /// The slot.
        hot_key: u8,
        /// The skill; 0 removes.
        skill: SkillId,
        /// Its copy.
        copy: u32,
    },
    /// `CtoS 0x5D SkillSetHotKeys`: only the first `count` entries go out.
    SetHotKeys {
        /// The bar's agent.
        agent: AgentId,
        /// `min(n, 8)`.
        count: u8,
        /// One per slot.
        skills: [SkillId; HOT_KEYS],
    },
    /// `CtoS 0x5E SkillSwapHotKeys`: two filled slots.
    SwapHotKeys {
        /// The bar's agent.
        agent: AgentId,
        /// The first slot's skill.
        skill_a: SkillId,
        /// Its copy.
        copy_a: u32,
        /// The second slot's skill.
        skill_b: SkillId,
        /// Its copy.
        copy_b: u32,
    },
    /// `CtoS 0x5F SkillSwapHotKeysBlank`: a filled slot into an empty one.
    SwapHotKeysBlank {
        /// The bar's agent.
        agent: AgentId,
        /// The filled side's skill.
        skill: SkillId,
        /// Its copy.
        copy: u32,
        /// The empty side's slot.
        empty_hot_key: u8,
    },
    /// `CtoS 25 CommandHotKeyDisableAi {hero, slot}`.
    HeroDisableAi {
        /// The hero.
        agent: AgentId,
        /// The slot.
        hot_key: u8,
    },
    /// `CtoS 28 CommandSkillPrioritizeCli {hero, skill, copy, target}`: the
    /// slot's skill and copy, not its index.
    HeroPrioritize {
        /// The hero.
        agent: AgentId,
        /// The slot's skill.
        skill: SkillId,
        /// Its copy.
        copy: u32,
        /// The active selection.
        target: AgentId,
    },
    /// `CtoS 29 CommandSkillUnprioritizeCli {hero, skill, copy}`.
    HeroUnprioritize {
        /// The hero.
        agent: AgentId,
        /// The slot's skill.
        skill: SkillId,
        /// Its copy.
        copy: u32,
    },
}
