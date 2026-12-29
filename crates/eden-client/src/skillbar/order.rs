//! A cast: target choice, the target-type rules and the client's whole refusal
//! set.
//!
//! **The refusal set is exactly the client's**: not explorable, no player,
//! dead, empty slot, recharging (incl. the 1 ms hold), campaign, skill type
//! `0` / `0x11`. **Nothing else**: energy, health, adrenaline, range,
//! knockdown, casting, weapon and combo are the server's to refuse.
//! A pass marks the
//! key pending optimistically, then yields the command.

use super::data::{flag, skill_type};
use super::state::HotKeyState;
use super::{HOT_KEYS, MapKind, SkillId, SkillRows, SkillbarCommand, UiEvent};
use crate::world::AgentId;

/// Why a press sent nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// `hotKey < 8` failed (the client asserts).
    HotKeyRange,
    /// The instance type is not 1.
    NotExplorable,
    /// No controlled player.
    NoPlayer,
    /// The player's base status has bit `0x10` (dead).
    Dead,
    /// The slot holds no skill (or the agent has no bar).
    EmptySlot,
    /// The hotkey's recharge ms is not 0, including the 1 ms hold.
    Recharging,
    /// The skill's campaign is not in the mission's chapter mask.
    Campaign,
    /// Skill type `0` or `0x11`.
    SkillType,
    /// The table has no row for the skill (the client asserts).
    UnknownSkill,
    /// Eden's pending bound ([`super::MAX_PENDING`]) is full; not sent.
    Capacity,
}

/// What the order path reads besides the bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OrderContext {
    /// The map.
    pub map: MapKind,
    /// The time now, in ms.
    pub now_ms: u32,
    /// A controlled player exists.
    pub player_present: bool,
    /// Its status has bit `0x10`.
    pub player_dead: bool,
    /// The mission has no campaign gate.
    pub mission_unrestricted: bool,
    /// The PvP chapter mask for a prebuilt player, else the
    /// PvM one.
    pub chapter_mask: u32,
}

/// A cast that passed every gate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ordered {
    /// `CtoS 0x46` or `0x27`.
    pub command: SkillbarCommand,
    /// The cast drops client movement prediction (not for fast-boost types or
    /// `flags & 0x800000`).
    pub stop_client_control: bool,
}

/// Whether the skill type is a fast boost: types 3, `0xF`, `0x10`, `0x14`.
#[must_use]
pub const fn is_fast_boost(kind: u32) -> bool {
    /// `(1 << t) & 0x118000` for `t <= 0x14`.
    const FAST_MASK: u32 = 0x11_8000;
    /// The highest type the mask covers.
    const FAST_MAX: u32 = 0x14;
    /// Assumed: stance. Tested by itself.
    const STANCE: u32 = 3;
    (kind <= FAST_MAX && (1u32.wrapping_shl(kind) & FAST_MASK) != 0) || kind == STANCE
}

/// Ordering a skill `(agent, hotKey, target, alert)`: the gates, the optimistic
/// pending mark, and the command. Pushes the pending broadcast onto `out`.
///
/// # Errors
///
/// The [`Refusal`] — nothing is sent and nothing changed.
#[allow(
    clippy::too_many_arguments,
    reason = "the client's own argument list plus context"
)]
pub fn order_skill(
    state: &mut HotKeyState,
    ctx: &OrderContext,
    rows: &dyn SkillRows,
    agent: AgentId,
    hot_key: u8,
    target: AgentId,
    alert: bool,
    out: &mut Vec<UiEvent>,
) -> Result<Ordered, Refusal> {
    let index = usize::from(hot_key);
    if index >= HOT_KEYS {
        return Err(Refusal::HotKeyRange);
    }
    if ctx.map != MapKind::Explorable {
        return Err(Refusal::NotExplorable);
    }
    if !ctx.player_present {
        return Err(Refusal::NoPlayer);
    }
    if ctx.player_dead {
        return Err(Refusal::Dead);
    }
    let slot = state
        .bar(agent)
        .and_then(|b| b.slot(index))
        .copied()
        .filter(|s| !s.skill.is_none())
        .ok_or(Refusal::EmptySlot)?;
    if slot.remaining_ms(ctx.now_ms) != 0 {
        return Err(Refusal::Recharging);
    }
    let row = rows.row(slot.skill).ok_or(Refusal::UnknownSkill)?;
    if !ctx.mission_unrestricted && ctx.chapter_mask.wrapping_shr(row.campaign) & 1 == 0 {
        return Err(Refusal::Campaign);
    }
    if row.kind == skill_type::NONE || row.kind == skill_type::REFUSED {
        return Err(Refusal::SkillType);
    }
    let stop_client_control = !is_fast_boost(row.kind) && row.flags & flag::KEEPS_MOVEMENT == 0;
    state
        .pending_add(agent, slot.skill, slot.copy, out)
        .map_err(|_| Refusal::Capacity)?;
    let (skill, copy) = (slot.skill, slot.copy);
    let command = if row.kind == skill_type::ATTACK {
        SkillbarCommand::OrderAttackSkill {
            skill,
            copy,
            target,
            alert,
        }
    } else {
        SkillbarCommand::OrderSkill {
            skill,
            copy,
            target,
            alert,
        }
    };
    Ok(Ordered {
        command,
        stop_client_control,
    })
}

/// The selection a cast reads, already validated (the validate failures are
/// `None`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    /// The manually selected target.
    pub manual: Option<AgentId>,
    /// The automatically selected target.
    pub auto: Option<AgentId>,
    /// Whether there is an auto-selection intent.
    pub auto_intent: bool,
}

/// What a cast did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Activation {
    /// The order, or why nothing was sent.
    pub order: Result<Ordered, Refusal>,
    /// The third branch re-targets: the manual selection set `(agent)` — done even
    /// when the order is refused.
    pub select_manual: Option<AgentId>,
}

/// Activating a skill `(agent, hotKey)`: preferred target → self → the other
/// target (which also becomes the manual selection) → the preferred one anyway,
/// and the server refuses. `check(tt, agent)` is [`check_target_type`] over the
/// agent's facts. An untargeted skill (`tt == 0`) is sent with target 0.
#[allow(clippy::too_many_arguments, reason = "the client's own inputs")]
pub fn activate(
    state: &mut HotKeyState,
    ctx: &OrderContext,
    rows: &dyn SkillRows,
    agent: AgentId,
    hot_key: u8,
    selection: Selection,
    alert: bool,
    check: &dyn Fn(u8, AgentId) -> bool,
    out: &mut Vec<UiEvent>,
) -> Activation {
    let skill = state
        .bar(agent)
        .and_then(|b| b.slot(usize::from(hot_key)))
        .map_or(SkillId::NONE, |s| s.skill);
    let refused = |r| Activation {
        order: Err(r),
        select_manual: None,
    };
    if skill.is_none() {
        return refused(Refusal::EmptySlot);
    }
    let Some(row) = rows.row(skill) else {
        return refused(Refusal::UnknownSkill);
    };
    let mut send =
        |target: AgentId| order_skill(state, ctx, rows, agent, hot_key, target, alert, out);
    if row.target == target_type::NONE {
        return Activation {
            order: send(AgentId(0)),
            select_manual: None,
        };
    }
    let (first, second) = match selection {
        Selection {
            auto: Some(auto),
            auto_intent: true,
            manual,
        } => (Some(auto), manual),
        Selection { manual, auto, .. } => (manual, auto),
    };
    let tt = row.target;
    if let Some(first) = first.filter(|&a| check(tt, a)) {
        return Activation {
            order: send(first),
            select_manual: None,
        };
    }
    if check(tt, agent) {
        return Activation {
            order: send(agent),
            select_manual: None,
        };
    }
    if let Some(second) = second.filter(|&a| check(tt, a)) {
        return Activation {
            order: send(second),
            select_manual: Some(second),
        };
    }
    Activation {
        order: send(first.unwrap_or(AgentId(0))),
        select_manual: None,
    }
}

/// The skill's target type, named by what it accepts.
pub mod target_type {
    /// 0, untargeted: the skill activation order sends with target 0; else self.
    pub const NONE: u8 = 0;
    /// 1: anyone alive.
    pub const ANY: u8 = 1;
    /// 2: alive, not self.
    pub const OTHER: u8 = 2;
    /// 3: an ally, alive.
    pub const ALLY: u8 = 3;
    /// 4: an ally, alive, not self.
    pub const OTHER_ALLY: u8 = 4;
    /// 5: a foe, alive.
    pub const FOE: u8 = 5;
    /// 6: a dead party member, not self.
    pub const PARTY_CORPSE: u8 = 6;
    /// 7: the player's own pet, dead.
    pub const OWN_PET: u8 = 7;
    /// 9: alive, def bit 9.
    pub const DEF_9: u8 = 9;
    /// `0xB`: an unexploited corpse, def bit 3.
    pub const CORPSE: u8 = 0xB;
    /// `0xC`: a player, alive.
    pub const PLAYER: u8 = 0xC;
    /// `0xD`: a player, alive, not self.
    pub const OTHER_PLAYER: u8 = 0xD;
    /// `0xE`: an ally, alive, def bit 8.
    pub const ALLY_DEF_8: u8 = 0xE;
    /// `0xF`: a dead ally, not self.
    pub const DEAD_ALLY: u8 = 0xF;
    /// `0x10`: a foe, alive (as 5).
    pub const FOE_2: u8 = 0x10;
    /// `0x12`: an ally, alive, def bit 14.
    pub const ALLY_DEF_14: u8 = 0x12;
    /// `0x13`: alive, def bit 14.
    pub const DEF_14: u8 = 0x13;
}

/// The relation values and masks the "ally" test reads.
mod relation {
    /// Exactly 2.
    pub(super) const ALLY: u32 = 2;
    /// `(rel & 3) == 1`.
    pub(super) const LOW_MASK: u32 = 3;
    /// …equal to this.
    pub(super) const LOW_ALLY: u32 = 1;
    /// `(rel & 5) == 4`.
    pub(super) const BIT_MASK: u32 = 5;
    /// …equal to this.
    pub(super) const BIT_ALLY: u32 = 4;
}

/// What the target-type rules read of a candidate target.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent facts the client reads one by one"
)]
pub struct TargetFacts {
    /// A character agent whose model id is tagged `0x2` (NPC) or `0x3`
    /// (player); anything else matches nothing.
    pub is_character: bool,
    /// Tagged `0x3`: a player.
    pub is_player: bool,
    /// The controlled agent itself.
    pub is_self: bool,
    /// The base status bit `0x10`.
    pub dead: bool,
    /// The agent's relation.
    pub relation: u32,
    /// The def's flag word (from the player's or NPC's definition).
    pub def_flags: u32,
    /// In the player's party.
    pub in_party: bool,
    /// The player's own pet (owner is me).
    pub own_pet: bool,
    /// The corpse is exploited.
    pub corpse_exploited: bool,
}

impl TargetFacts {
    /// "Ally": `rel == 2 || (rel & 3) == 1 || (rel & 5) == 4`.
    #[must_use]
    pub const fn is_ally(&self) -> bool {
        let r = self.relation;
        r == relation::ALLY
            || r & relation::LOW_MASK == relation::LOW_ALLY
            || r & relation::BIT_MASK == relation::BIT_ALLY
    }
}

/// Def flag bits the target rules test.
mod def_bit {
    /// Type `0xB`.
    pub(super) const CORPSE: u32 = 1 << 3;
    /// Type `0xE`.
    pub(super) const ALLY_8: u32 = 1 << 8;
    /// Type `9`.
    pub(super) const BIT_9: u32 = 1 << 9;
    /// Types `0x12`, `0x13`.
    pub(super) const BIT_14: u32 = 1 << 14;
}

/// Whether target type `tt` accepts the agent. Types 8 and `0xA` never match; `0x11` and
/// anything past `0x13` match nothing here.
#[must_use]
pub fn check_target_type(tt: u8, t: &TargetFacts) -> bool {
    use target_type as tt_;
    if !t.is_character {
        return false;
    }
    let alive = !t.dead;
    let has = |bit: u32| t.def_flags & bit != 0;
    match tt {
        tt_::NONE => alive && t.is_self,
        tt_::ANY => alive,
        tt_::OTHER => alive && !t.is_self,
        tt_::ALLY => t.is_ally() && alive,
        tt_::OTHER_ALLY => t.is_ally() && alive && !t.is_self,
        tt_::FOE | tt_::FOE_2 => !t.is_ally() && alive,
        tt_::PARTY_CORPSE => t.dead && !t.is_self && t.in_party,
        tt_::OWN_PET => t.own_pet && t.dead,
        tt_::DEF_9 => alive && has(def_bit::BIT_9),
        tt_::CORPSE => !t.corpse_exploited && has(def_bit::CORPSE),
        tt_::PLAYER => alive && t.is_player,
        tt_::OTHER_PLAYER => alive && t.is_player && !t.is_self,
        tt_::ALLY_DEF_8 => t.is_ally() && alive && has(def_bit::ALLY_8),
        tt_::DEAD_ALLY => t.is_ally() && t.dead && !t.is_self,
        tt_::ALLY_DEF_14 => t.is_ally() && alive && has(def_bit::BIT_14),
        tt_::DEF_14 => alive && has(def_bit::BIT_14),
        // 8 and 0xA never match; 0x11 and past 0x13 assert in the client.
        _ => false,
    }
}
