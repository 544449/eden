//! The skillbar's input — one [`SkillbarEvent`] per game-server message that
//! touches the skill bar's state — and its output to the UI, [`UiEvent`], one
//! per change the client announces.
//!
//! **Neutral on purpose**, as [`crate::world::WorldEvent`]: the composition
//! root fills each field from the decoded message. `copy` is the skill copy,
//! carried as its bits.

use super::{HOT_KEYS, SkillId};
use crate::world::AgentId;

/// A decoded game-server message the skillbar consumes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SkillbarEvent {
    /// `91 ClientFlags`: the whole word.
    ClientFlags {
        /// The word.
        flags: u32,
    },
    /// `92 ComboState`: acts only when `caster` is the controlled agent.
    Combo {
        /// The caster.
        caster: AgentId,
        /// The target.
        target: AgentId,
        /// The state; 0 clears.
        state: u32,
    },
    /// `100 CommandHotKeyDisableAi`.
    DisableAi {
        /// The hero.
        agent: AgentId,
        /// The hotkey; only its low 5 bits count.
        hot_key: u32,
        /// Non-zero = disabled.
        disabled: u32,
    },
    /// `101 CommandHotKeyDisableAiBits`: the whole bit word.
    DisableAiBits {
        /// The hero.
        agent: AgentId,
        /// Bit `i` = hotkey `i` AI-disabled.
        bits: u32,
    },
    /// `104 CommandSkillPrioritize`: by `(skill, copy)`, not by slot.
    Prioritize {
        /// The hero.
        agent: AgentId,
        /// The skill.
        skill: SkillId,
        /// Its copy.
        copy: u32,
    },
    /// `105 CommandSkillUnprioritize`.
    Unprioritize {
        /// The hero.
        agent: AgentId,
    },
    /// `207 SkillAdrenalineBoost`: every ready, filled slot gains `amount`.
    AdrenalineBoost {
        /// The agent.
        agent: AgentId,
        /// Points (25 a strike).
        amount: u32,
    },
    /// `208 SkillAdrenalineClear`.
    AdrenalineClear {
        /// The agent.
        agent: AgentId,
    },
    /// `209 SkillAdrenalineSet`.
    AdrenalineSet {
        /// The agent.
        agent: AgentId,
        /// The skill (non-zero).
        skill: SkillId,
        /// Its copy.
        copy: u32,
        /// Points.
        value: u32,
    },
    /// `210 SkillAdrenalineSpend`.
    AdrenalineSpend {
        /// The agent.
        agent: AgentId,
        /// The skill spent (non-zero).
        skill: SkillId,
        /// Its copy.
        copy: u32,
    },
    /// `217 SkillHotKey`: one slot.
    HotKey {
        /// The agent.
        agent: AgentId,
        /// The slot, `< 8`; wire `u8`.
        hot_key: u32,
        /// The skill, 0 = clear; wire `u16`.
        skill: SkillId,
        /// Its copy; wire `u32`.
        copy: u32,
    },
    /// `218 SkillHotKeys`: the whole bar.
    HotKeys {
        /// The agent.
        agent: AgentId,
        /// Entries in `skills`/`copies` (clamped to 8).
        count: u32,
        /// The skill per slot.
        skills: [SkillId; HOT_KEYS],
        /// The copy per slot.
        copies: [u32; HOT_KEYS],
        /// 0 = carry slot state forward by `(skill, copy)`; else reset.
        flag: u32,
    },
    /// `226 SkillOrderCancel`.
    OrderCancel {
        /// The agent.
        agent: AgentId,
        /// The skill.
        skill: SkillId,
        /// Its copy.
        copy: u32,
    },
    /// `227 SkillOrderComplete` — handled exactly as 226.
    OrderComplete {
        /// The agent.
        agent: AgentId,
        /// The skill.
        skill: SkillId,
        /// Its copy.
        copy: u32,
    },
    /// `228 SkillOrderIssue` — ignored for the player's own agent.
    OrderIssue {
        /// The agent.
        agent: AgentId,
        /// The skill.
        skill: SkillId,
        /// Its copy.
        copy: u32,
    },
    /// `229 SkillRecharge`: a fresh recharge.
    Recharge {
        /// The agent.
        agent: AgentId,
        /// The skill.
        skill: SkillId,
        /// Its copy.
        copy: u32,
        /// Duration, whole seconds.
        seconds: u32,
    },
    /// `230 SkillRechargeComplete`.
    RechargeComplete {
        /// The agent.
        agent: AgentId,
        /// The skill.
        skill: SkillId,
        /// Its copy.
        copy: u32,
    },
    /// `231 SkillRechargePerm`: disabled until further notice.
    RechargePerm {
        /// The agent.
        agent: AgentId,
        /// The skill.
        skill: SkillId,
        /// Its copy.
        copy: u32,
    },
    /// `232 SkillRechargeSet`: re-seat a recharge mid-way.
    RechargeSet {
        /// The agent.
        agent: AgentId,
        /// The skill.
        skill: SkillId,
        /// Its copy.
        copy: u32,
        /// The nominal total, whole seconds (UI only).
        total_seconds: u32,
        /// What is left, seconds.
        remaining_seconds: f32,
    },
    /// The agent left scope: its bar is dropped.
    Unreport {
        /// The agent.
        agent: AgentId,
    },
    /// The game link closed.
    Disconnect,
}

impl SkillbarEvent {
    /// The message's name, for an error.
    #[must_use]
    pub const fn name(&self) -> &'static str {
        match self {
            Self::ClientFlags { .. } => "ClientFlags",
            Self::Combo { .. } => "ComboState",
            Self::DisableAi { .. } => "CommandHotKeyDisableAi",
            Self::DisableAiBits { .. } => "CommandHotKeyDisableAiBits",
            Self::Prioritize { .. } => "CommandSkillPrioritize",
            Self::Unprioritize { .. } => "CommandSkillUnprioritize",
            Self::AdrenalineBoost { .. } => "SkillAdrenalineBoost",
            Self::AdrenalineClear { .. } => "SkillAdrenalineClear",
            Self::AdrenalineSet { .. } => "SkillAdrenalineSet",
            Self::AdrenalineSpend { .. } => "SkillAdrenalineSpend",
            Self::HotKey { .. } => "SkillHotKey",
            Self::HotKeys { .. } => "SkillHotKeys",
            Self::OrderCancel { .. } => "SkillOrderCancel",
            Self::OrderComplete { .. } => "SkillOrderComplete",
            Self::OrderIssue { .. } => "SkillOrderIssue",
            Self::Recharge { .. } => "SkillRecharge",
            Self::RechargeComplete { .. } => "SkillRechargeComplete",
            Self::RechargePerm { .. } => "SkillRechargePerm",
            Self::RechargeSet { .. } => "SkillRechargeSet",
            Self::Unreport { .. } => "Unreport",
            Self::Disconnect => "Disconnect",
        }
    }
}

/// A change the skillbar announces to the UI. The caller applies them in order.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum UiEvent {
    /// Arm the adrenaline fade timer.
    AdrenalineTimer {
        /// The agent.
        agent: AgentId,
        /// Seconds (25.0).
        seconds: f32,
    },
    /// The agent's adrenaline changed.
    Adrenaline {
        /// The agent.
        agent: AgentId,
    },
    /// One slot's AI-disabled bit.
    AiDisabled {
        /// The hero.
        agent: AgentId,
        /// The hotkey.
        hot_key: u32,
        /// The new state.
        disabled: bool,
    },
    /// A pending key appeared (true) or went (false).
    Pending {
        /// The agent.
        agent: AgentId,
        /// The skill.
        skill: SkillId,
        /// Its copy.
        copy: u32,
        /// Present.
        pending: bool,
    },
    /// A slot gained (true) or lost (false) the priority.
    Priority {
        /// The hero.
        agent: AgentId,
        /// The skill.
        skill: SkillId,
        /// Its copy.
        copy: u32,
        /// Prioritised.
        prioritized: bool,
    },
    /// A recharge started or was re-seated.
    Recharge {
        /// The agent.
        agent: AgentId,
        /// The skill.
        skill: SkillId,
        /// Its copy.
        copy: u32,
        /// Seconds left (`+INF` permanent).
        remaining: f32,
        /// The nominal total, seconds (`+INF` permanent).
        total: f32,
    },
    /// The bar's contents changed.
    HotKeys {
        /// The agent.
        agent: AgentId,
    },
    /// A target's combo state changed (yours only).
    Combo {
        /// The target.
        agent: AgentId,
        /// The new state.
        state: u32,
    },
}
