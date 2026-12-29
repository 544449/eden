//! Every agent's bar, sorted by agent id, and the `StoC` messages that write it.
//!
//! Every message that addresses a slot finds it by `(skill, copy)` — the first
//! slot, 0 upward, holding both — and does nothing when the agent has no bar or
//! no slot matches.

use std::collections::{BTreeMap, VecDeque};

use eden_compat::table_math::f32_to_u32;

use super::{
    HOT_KEYS, MAX_BARS, MAX_LATCHES, MAX_PENDING, NO_PRIORITY, SkillId, SkillRows, SkillbarError,
    SkillbarEvent, UiEvent,
};
use crate::world::AgentId;

/// The recharge deadline of a ready slot.
pub const RECHARGE_READY: u32 = 0;
/// The recharge deadline of a permanently disabled slot (`231`).
pub const RECHARGE_PERMANENT: u32 = u32::MAX;
/// What [`Slot::remaining_ms`] answers for a permanent slot.
pub const REMAINING_PERMANENT: u32 = 0x7FFF_FFFF;
/// What it answers once the deadline has passed but `230` has not arrived:
/// a skill never goes ready on a local prediction.
pub const REMAINING_HELD: u32 = 1;
/// Wire seconds to state milliseconds (`229`: an integer multiply).
const MS_PER_SECOND: u32 = 1000;
/// The same, for `232`'s float seconds.
const MS_PER_SECOND_F32: f32 = 1000.0;
/// The least float taken as a millisecond count.
const FLOAT_TO_UNSIGNED_MIN: f32 = -0.5;
/// What one `210 SkillAdrenalineSpend` drains from every other filled slot:
/// one strike.
pub const SPEND_DRAIN: u32 = 25;
/// The fade timer `207` arms.
pub const ADRENALINE_TIMER_SECONDS: f32 = 25.0;

/// One hotkey slot.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Slot {
    /// What the server last wrote.
    pub adrenaline_pending: u32,
    /// What the UI reads, latched at the sequence point.
    pub adrenaline_displayed: u32,
    /// An absolute local-clock deadline (ms); [`RECHARGE_READY`]
    /// or [`RECHARGE_PERMANENT`] are sentinels.
    pub recharge_until_ms: u32,
    /// The skill; [`SkillId::NONE`] = empty.
    pub skill: SkillId,
    /// The copy (signed, kept as its bits).
    pub copy: u32,
}

impl Slot {
    /// Ms left at `now_ms`; [`REMAINING_PERMANENT`] for a permanent slot, 0 when
    /// ready, and [`REMAINING_HELD`] — never 0 — once the deadline has passed
    /// while armed.
    #[must_use]
    pub const fn remaining_ms(&self, now_ms: u32) -> u32 {
        let until = self.recharge_until_ms;
        if until == RECHARGE_PERMANENT {
            REMAINING_PERMANENT
        } else if until == RECHARGE_READY {
            0
        } else if until <= now_ms {
            REMAINING_HELD
        } else {
            until.wrapping_sub(now_ms)
        }
    }

    /// The `(skill, copy)` the server addresses this slot by.
    #[must_use]
    pub const fn key(&self) -> (SkillId, u32) {
        (self.skill, self.copy)
    }
}

/// The pending array's key: `(skillId << 16) | skillCopy`.
#[must_use]
pub const fn pending_key(skill: SkillId, copy: u32) -> u32 {
    /// The skill's place in the key: the high half.
    const SKILL_SHIFT: u32 = 16;
    skill.0.wrapping_shl(SKILL_SHIFT) | copy
}

/// One agent's bar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HotKeyBar {
    agent: AgentId,
    slots: [Slot; HOT_KEYS],
    /// Bit `i` = hotkey `i` AI-disabled (hero bars).
    ai_disabled_bits: u32,
    /// `(key, refCount)`, sorted by key.
    pending: Vec<(u32, u32)>,
    /// 0..=7, or [`NO_PRIORITY`].
    prioritized: u8,
}

impl HotKeyBar {
    fn new(agent: AgentId) -> Self {
        Self {
            agent,
            slots: [Slot::default(); HOT_KEYS],
            ai_disabled_bits: 0,
            pending: Vec::new(),
            prioritized: NO_PRIORITY,
        }
    }

    /// The bar's agent.
    #[must_use]
    pub const fn agent(&self) -> AgentId {
        self.agent
    }

    /// The eight slots.
    #[must_use]
    pub const fn slots(&self) -> &[Slot; HOT_KEYS] {
        &self.slots
    }

    /// Slot `hot_key`, if `< 8`.
    #[must_use]
    pub fn slot(&self, hot_key: usize) -> Option<&Slot> {
        self.slots.get(hot_key)
    }

    pub(super) fn slot_mut(&mut self, hot_key: usize) -> Option<&mut Slot> {
        self.slots.get_mut(hot_key)
    }

    /// Whether hotkey `hot_key` is AI-disabled: `(bits >> hot_key) & 1`.
    #[must_use]
    pub const fn ai_disabled(&self, hot_key: u8) -> bool {
        self.ai_disabled_bits.wrapping_shr(hot_key as u32) & 1 != 0
    }

    /// The AI-disabled word.
    #[must_use]
    pub const fn ai_disabled_bits(&self) -> u32 {
        self.ai_disabled_bits
    }

    pub(super) fn set_ai_disabled_bits(&mut self, bits: u32) {
        self.ai_disabled_bits = bits;
    }

    /// The prioritised slot, or [`NO_PRIORITY`].
    #[must_use]
    pub const fn prioritized(&self) -> u8 {
        self.prioritized
    }

    /// Whether slot `hot_key`'s key is pending (present, not its count).
    #[must_use]
    pub fn is_pending(&self, hot_key: usize) -> bool {
        self.slots
            .get(hot_key)
            .is_some_and(|s| !s.skill.is_none() && self.pending_count(s.skill, s.copy) != 0)
    }

    /// The reference count of `(skill, copy)` in the pending array.
    #[must_use]
    pub fn pending_count(&self, skill: SkillId, copy: u32) -> u32 {
        let key = pending_key(skill, copy);
        self.pending
            .binary_search_by_key(&key, |&(k, _)| k)
            .ok()
            .and_then(|i| self.pending.get(i))
            .map_or(0, |&(_, n)| n)
    }

    /// The first slot holding `(skill, copy)`.
    #[must_use]
    pub fn find(&self, skill: SkillId, copy: u32) -> Option<usize> {
        self.slots
            .iter()
            .position(|s| s.skill == skill && s.copy == copy)
    }

    fn find_mut(&mut self, skill: SkillId, copy: u32) -> Option<&mut Slot> {
        self.slots
            .iter_mut()
            .find(|s| s.skill == skill && s.copy == copy)
    }

    /// Swaps two slots' records and AI-disabled bits.
    pub(super) fn swap(&mut self, a: usize, b: usize) {
        if let (Ok(sa), Ok(sb)) = (u32::try_from(a), u32::try_from(b))
            && a < HOT_KEYS
            && b < HOT_KEYS
        {
            self.slots.swap(a, b);
            let bits = self.ai_disabled_bits;
            let (bit_a, bit_b) = (bits.wrapping_shr(sa) & 1, bits.wrapping_shr(sb) & 1);
            let cleared = bits & !(1u32.wrapping_shl(sa) | 1u32.wrapping_shl(sb));
            self.ai_disabled_bits = cleared | bit_a.wrapping_shl(sb) | bit_b.wrapping_shl(sa);
        }
    }

    /// Adds a pending key: insert at 1 and tell the UI, or count up silently.
    fn pending_add(
        &mut self,
        skill: SkillId,
        copy: u32,
        out: &mut Vec<UiEvent>,
    ) -> Result<(), SkillbarError> {
        let key = pending_key(skill, copy);
        match self.pending.binary_search_by_key(&key, |&(k, _)| k) {
            Ok(i) => {
                if let Some(entry) = self.pending.get_mut(i) {
                    entry.1 = entry
                        .1
                        .checked_add(1)
                        .ok_or(SkillbarError::Capacity("pending count"))?;
                }
            }
            Err(i) => {
                if self.pending.len() >= MAX_PENDING {
                    return Err(SkillbarError::Capacity("pending keys"));
                }
                self.pending.insert(i, (key, 1));
                out.push(UiEvent::Pending {
                    agent: self.agent,
                    skill,
                    copy,
                    pending: true,
                });
            }
        }
        Ok(())
    }

    /// Removes a pending key: absent → nothing; else count down, erasing it and
    /// telling the UI at 0.
    fn pending_remove(&mut self, skill: SkillId, copy: u32, out: &mut Vec<UiEvent>) {
        let key = pending_key(skill, copy);
        let Ok(i) = self.pending.binary_search_by_key(&key, |&(k, _)| k) else {
            return;
        };
        let Some(entry) = self.pending.get_mut(i) else {
            return;
        };
        entry.1 = entry.1.saturating_sub(1);
        if entry.1 == 0 {
            self.pending.remove(i);
            out.push(UiEvent::Pending {
                agent: self.agent,
                skill,
                copy,
                pending: false,
            });
        }
    }
}

/// What applying a message reads besides it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ApplyContext {
    /// The local time now, ms.
    pub now_ms: u32,
    /// The player's agent (228 is ignored for it; 92 acts only for it).
    pub player_agent: Option<AgentId>,
    /// The controlled agent: the one `229`'s adrenaline update names.
    pub controlled: Option<AgentId>,
    /// Delayed actions are queued: `207`'s display latch waits for
    /// [`HotKeyState::sequence_point`]. `false` latches at once.
    pub defer_latch: bool,
}

/// Every agent's bar, plus the context word the edit gate reads.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HotKeyState {
    bars: BTreeMap<AgentId, HotKeyBar>,
    /// The client flags (`StoC` 91).
    client_flags: u32,
    /// Agents whose adrenaline waits for the sequence point.
    latches: VecDeque<AgentId>,
    /// The combo state of each target the player has a combo on (`StoC` 92).
    combo: BTreeMap<AgentId, u32>,
}

impl HotKeyState {
    /// No bars.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// `agent`'s bar, if the server created one.
    #[must_use]
    pub fn bar(&self, agent: AgentId) -> Option<&HotKeyBar> {
        self.bars.get(&agent)
    }

    pub(super) fn bar_mut(&mut self, agent: AgentId) -> Option<&mut HotKeyBar> {
        self.bars.get_mut(&agent)
    }

    /// `214`'s bar half: on `agent`'s bar (the controlled one) the slot holding
    /// `source`'s captured `copy` is zeroed and becomes `target` copy 0; a slot
    /// holding a later copy of `source` takes the copy below. Then
    /// [`UiEvent::HotKeys`]. Nothing for an agent with no bar, or
    /// `target == source`.
    pub fn on_skill_capture_complete(
        &mut self,
        agent: AgentId,
        (target, source, copy): (SkillId, SkillId, u32),
        out: &mut Vec<UiEvent>,
    ) {
        if target == source {
            return;
        }
        let Some(bar) = self.bars.get_mut(&agent) else {
            return;
        };
        for slot in &mut bar.slots {
            if slot.skill != source {
                continue;
            }
            if slot.copy == copy {
                *slot = Slot {
                    skill: target,
                    copy: 0,
                    ..Slot::default()
                };
            } else if slot.copy > copy {
                slot.copy = slot.copy.saturating_sub(1);
            }
        }
        out.push(UiEvent::HotKeys { agent });
    }

    /// How many bars are kept.
    #[must_use]
    pub fn len(&self) -> usize {
        self.bars.len()
    }

    /// No bars.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.bars.is_empty()
    }

    /// The client flags.
    #[must_use]
    pub const fn client_flags(&self) -> u32 {
        self.client_flags
    }

    /// The combo state the player holds on `target`.
    #[must_use]
    pub fn combo_state(&self, target: AgentId) -> u32 {
        self.combo.get(&target).copied().unwrap_or(0)
    }

    /// Latches waiting for [`Self::sequence_point`].
    #[must_use]
    pub fn queued_latches(&self) -> usize {
        self.latches.len()
    }

    /// The optimistic add before a cast. No bar → nothing.
    pub(super) fn pending_add(
        &mut self,
        agent: AgentId,
        skill: SkillId,
        copy: u32,
        out: &mut Vec<UiEvent>,
    ) -> Result<(), SkillbarError> {
        match self.bars.get_mut(&agent) {
            Some(bar) => bar.pending_add(skill, copy, out),
            None => Ok(()),
        }
    }

    /// Pops ONE queued agent and latches its eight slots' adrenaline for display.
    /// The caller runs it once per queued latch, when that agent's delayed
    /// actions reach it.
    pub fn sequence_point(&mut self, out: &mut Vec<UiEvent>) {
        let Some(agent) = self.latches.pop_front() else {
            return;
        };
        if let Some(bar) = self.bars.get_mut(&agent) {
            for slot in &mut bar.slots {
                slot.adrenaline_displayed = slot.adrenaline_pending;
            }
            out.push(UiEvent::Adrenaline { agent });
        }
    }

    /// Applies one message, pushing the broadcasts it makes onto `out`.
    ///
    /// # Errors
    ///
    /// [`SkillbarError::Malformed`] for a value the client refuses, and
    /// [`SkillbarError::Capacity`] past an Eden bound; nothing changed.
    pub fn apply(
        &mut self,
        event: SkillbarEvent,
        ctx: &ApplyContext,
        rows: &dyn SkillRows,
        out: &mut Vec<UiEvent>,
    ) -> Result<(), SkillbarError> {
        let malformed = SkillbarError::Malformed(event.name());
        match event {
            SkillbarEvent::ClientFlags { flags } => self.client_flags = flags,
            SkillbarEvent::Combo {
                caster,
                target,
                state,
            } => self.on_combo(caster, target, state, ctx, out)?,
            SkillbarEvent::DisableAi { .. }
            | SkillbarEvent::DisableAiBits { .. }
            | SkillbarEvent::Prioritize { .. }
            | SkillbarEvent::Unprioritize { .. } => self.on_hero_command(event, out),
            SkillbarEvent::AdrenalineBoost { agent, amount } => {
                self.on_boost(agent, amount, ctx, rows, out)?;
            }
            SkillbarEvent::AdrenalineClear { .. }
            | SkillbarEvent::AdrenalineSet { .. }
            | SkillbarEvent::AdrenalineSpend { .. } => self.on_adrenaline(event, out)?,
            SkillbarEvent::HotKey {
                agent,
                hot_key,
                skill,
                copy,
            } => {
                let index = usize::try_from(hot_key)
                    .ok()
                    .filter(|&i| i < HOT_KEYS)
                    .ok_or(malformed)?;
                if let Some(slot) = self.bars.get_mut(&agent).and_then(|b| b.slot_mut(index)) {
                    *slot = Slot {
                        skill,
                        copy,
                        ..Slot::default()
                    };
                    out.push(UiEvent::HotKeys { agent });
                }
            }
            SkillbarEvent::HotKeys {
                agent,
                count,
                skills,
                copies,
                flag,
            } => self.on_hot_keys(agent, count, &skills, &copies, flag, out)?,
            SkillbarEvent::OrderCancel { agent, skill, copy }
            | SkillbarEvent::OrderComplete { agent, skill, copy } => {
                if let Some(bar) = self.bars.get_mut(&agent) {
                    bar.pending_remove(skill, copy, out);
                }
            }
            SkillbarEvent::OrderIssue { agent, skill, copy } => {
                if ctx.player_agent != Some(agent) {
                    self.pending_add(agent, skill, copy, out)?;
                }
            }
            SkillbarEvent::Recharge { .. }
            | SkillbarEvent::RechargeComplete { .. }
            | SkillbarEvent::RechargePerm { .. }
            | SkillbarEvent::RechargeSet { .. } => self.on_recharge_row(event, ctx, out)?,
            SkillbarEvent::Unreport { agent } => {
                self.bars.remove(&agent);
                self.combo.remove(&agent);
            }
            SkillbarEvent::Disconnect => *self = Self::default(),
        }
        Ok(())
    }

    /// `92`: only the player's own combos.
    fn on_combo(
        &mut self,
        caster: AgentId,
        target: AgentId,
        state: u32,
        ctx: &ApplyContext,
        out: &mut Vec<UiEvent>,
    ) -> Result<(), SkillbarError> {
        if ctx.player_agent != Some(caster) {
            return Ok(());
        }
        if state == 0 {
            self.combo.remove(&target);
        } else {
            if !self.combo.contains_key(&target) && self.combo.len() >= MAX_BARS {
                return Err(SkillbarError::Capacity("combo targets"));
            }
            self.combo.insert(target, state);
        }
        out.push(UiEvent::Combo {
            agent: target,
            state,
        });
        Ok(())
    }

    /// `104`: the slot holding the skill takes the priority.
    fn on_prioritize(
        bar: Option<&mut HotKeyBar>,
        skill: SkillId,
        copy: u32,
        out: &mut Vec<UiEvent>,
    ) {
        let Some(bar) = bar else { return };
        let Some(index) = bar.find(skill, copy).and_then(|i| u8::try_from(i).ok()) else {
            return;
        };
        let old = bar.prioritized;
        if old == index {
            return;
        }
        bar.prioritized = index;
        if let Some(previous) = bar.slots.get(usize::from(old)) {
            out.push(UiEvent::Priority {
                agent: bar.agent,
                skill: previous.skill,
                copy: previous.copy,
                prioritized: false,
            });
        }
        out.push(UiEvent::Priority {
            agent: bar.agent,
            skill,
            copy,
            prioritized: true,
        });
    }

    /// `207`: every filled slot that is not recharging and has a cost gains
    /// `amount`, capped at the cost; if any did, arm the fade timer and queue the
    /// display latch.
    fn on_boost(
        &mut self,
        agent: AgentId,
        amount: u32,
        ctx: &ApplyContext,
        rows: &dyn SkillRows,
        out: &mut Vec<UiEvent>,
    ) -> Result<(), SkillbarError> {
        let Some(bar) = self.bars.get_mut(&agent) else {
            return Ok(());
        };
        let mut changed = false;
        for slot in &mut bar.slots {
            if slot.recharge_until_ms != RECHARGE_READY || slot.skill.is_none() {
                continue;
            }
            // A skill the table lacks has no cost here.
            let need = rows.row(slot.skill).map_or(0, |r| u32::from(r.adrenaline));
            if need != 0 {
                slot.adrenaline_pending = slot.adrenaline_pending.wrapping_add(amount).min(need);
                changed = true;
            }
        }
        if !changed {
            return Ok(());
        }
        if self.latches.len() >= MAX_LATCHES {
            return Err(SkillbarError::Capacity("adrenaline latches"));
        }
        out.push(UiEvent::AdrenalineTimer {
            agent,
            seconds: ADRENALINE_TIMER_SECONDS,
        });
        self.latches.push_back(agent);
        if !ctx.defer_latch {
            self.sequence_point(out);
        }
        Ok(())
    }

    /// `218`: the whole bar.
    fn on_hot_keys(
        &mut self,
        agent: AgentId,
        count: u32,
        skills: &[SkillId; HOT_KEYS],
        copies: &[u32; HOT_KEYS],
        flag: u32,
        out: &mut Vec<UiEvent>,
    ) -> Result<(), SkillbarError> {
        let previous = match self.bars.get(&agent) {
            Some(bar) => (flag == 0).then_some(bar.slots),
            None if flag == 0 => return Ok(()),
            None if self.bars.len() >= MAX_BARS => {
                return Err(SkillbarError::Capacity("bars"));
            }
            None => None,
        };
        let bar = self
            .bars
            .entry(agent)
            .or_insert_with(|| HotKeyBar::new(agent));
        bar.ai_disabled_bits = 0;
        bar.prioritized = NO_PRIORITY;
        bar.slots = [Slot::default(); HOT_KEYS];
        // Clamped to 8.
        let count = usize::try_from(count).map_or(HOT_KEYS, |n| n.min(HOT_KEYS));
        let sorted = previous.map(|mut old| {
            old.sort_by_key(|s| carry_key(s.skill, s.copy));
            old
        });
        for ((slot, &skill), &copy) in bar.slots.iter_mut().zip(skills).zip(copies).take(count) {
            *slot = Slot {
                skill,
                copy,
                ..Slot::default()
            };
            if let Some(old) = &sorted {
                let key = carry_key(skill, copy);
                let at = old.partition_point(|s| carry_key(s.skill, s.copy) < key);
                if let Some(found) = old.get(at).filter(|s| s.key() == (skill, copy)) {
                    *slot = *found;
                }
            }
        }
        out.push(UiEvent::HotKeys { agent });
        Ok(())
    }

    /// `229`: a slot starts recharging.
    fn on_recharge(
        bar: Option<&mut HotKeyBar>,
        agent: AgentId,
        skill: SkillId,
        copy: u32,
        seconds: u32,
        ctx: &ApplyContext,
        out: &mut Vec<UiEvent>,
    ) {
        let Some(slot) = bar.and_then(|b| b.find_mut(skill, copy)) else {
            return;
        };
        let had = slot.adrenaline_displayed;
        slot.adrenaline_pending = 0;
        slot.adrenaline_displayed = 0;
        if had != 0 {
            // The update names the CONTROLLED agent here, not the slot's.
            out.push(UiEvent::Adrenaline {
                agent: ctx.controlled.unwrap_or(AgentId(0)),
            });
        }
        slot.recharge_until_ms = if seconds == 0 {
            RECHARGE_READY
        } else {
            armed_deadline(ctx.now_ms.wrapping_add(seconds.wrapping_mul(MS_PER_SECOND)))
        };
        let total = u32_to_f32(seconds);
        out.push(UiEvent::Recharge {
            agent,
            skill,
            copy,
            remaining: total,
            total,
        });
    }
}

impl HotKeyState {
    /// `229`–`232`: recharge, complete (no UI message), perm, set.
    fn on_recharge_row(
        &mut self,
        event: SkillbarEvent,
        ctx: &ApplyContext,
        out: &mut Vec<UiEvent>,
    ) -> Result<(), SkillbarError> {
        match event {
            SkillbarEvent::Recharge {
                agent,
                skill,
                copy,
                seconds,
            } => Self::on_recharge(
                self.bars.get_mut(&agent),
                agent,
                skill,
                copy,
                seconds,
                ctx,
                out,
            ),
            SkillbarEvent::RechargeComplete { agent, skill, copy } => {
                if let Some(slot) = self
                    .bars
                    .get_mut(&agent)
                    .and_then(|b| b.find_mut(skill, copy))
                {
                    slot.recharge_until_ms = RECHARGE_READY;
                }
            }
            SkillbarEvent::RechargePerm { agent, skill, copy } => {
                Self::on_recharge_perm(self.bars.get_mut(&agent), agent, skill, copy, out);
            }
            SkillbarEvent::RechargeSet {
                agent,
                skill,
                copy,
                total_seconds,
                remaining_seconds,
            } => {
                if let Some(slot) = self
                    .bars
                    .get_mut(&agent)
                    .and_then(|b| b.find_mut(skill, copy))
                {
                    slot.recharge_until_ms = set_deadline(remaining_seconds, ctx.now_ms)
                        .ok_or(SkillbarError::Malformed(event.name()))?;
                    out.push(UiEvent::Recharge {
                        agent,
                        skill,
                        copy,
                        remaining: remaining_seconds,
                        total: u32_to_f32(total_seconds),
                    });
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// `100`, `101`, `104`, `105`: the hero bar's AI bits and priority.
    fn on_hero_command(&mut self, event: SkillbarEvent, out: &mut Vec<UiEvent>) {
        match event {
            SkillbarEvent::DisableAi {
                agent,
                hot_key,
                disabled,
            } => {
                if let Some(bar) = self.bars.get_mut(&agent) {
                    // Only the low five bits of `hot_key` count.
                    let bit = 1u32.wrapping_shl(hot_key);
                    if disabled == 0 {
                        bar.ai_disabled_bits &= !bit;
                    } else {
                        bar.ai_disabled_bits |= bit;
                    }
                    out.push(UiEvent::AiDisabled {
                        agent,
                        hot_key,
                        disabled: disabled != 0,
                    });
                }
            }
            SkillbarEvent::DisableAiBits { agent, bits } => {
                if let Some(bar) = self.bars.get_mut(&agent) {
                    let old = bar.ai_disabled_bits;
                    bar.ai_disabled_bits = bits;
                    for hot_key in 0..u32::from(super::HOT_KEYS_U8) {
                        let now = bits.wrapping_shr(hot_key) & 1;
                        if old.wrapping_shr(hot_key) & 1 != now {
                            out.push(UiEvent::AiDisabled {
                                agent,
                                hot_key,
                                disabled: now != 0,
                            });
                        }
                    }
                }
            }
            SkillbarEvent::Prioritize { agent, skill, copy } => {
                Self::on_prioritize(self.bars.get_mut(&agent), skill, copy, out);
            }
            SkillbarEvent::Unprioritize { agent } => {
                if let Some(bar) = self.bars.get_mut(&agent)
                    && let Some(old) = bar.slots.get(usize::from(bar.prioritized)).copied()
                {
                    bar.prioritized = NO_PRIORITY;
                    out.push(UiEvent::Priority {
                        agent,
                        skill: old.skill,
                        copy: old.copy,
                        prioritized: false,
                    });
                }
            }
            _ => {}
        }
    }

    /// `208`, `209`, `210`: clear, set, spend. Set and spend need a skill.
    fn on_adrenaline(
        &mut self,
        event: SkillbarEvent,
        out: &mut Vec<UiEvent>,
    ) -> Result<(), SkillbarError> {
        match event {
            SkillbarEvent::AdrenalineClear { agent } => {
                if let Some(bar) = self.bars.get_mut(&agent) {
                    for slot in &mut bar.slots {
                        slot.adrenaline_pending = 0;
                        slot.adrenaline_displayed = 0;
                    }
                    out.push(UiEvent::Adrenaline { agent });
                }
            }
            SkillbarEvent::AdrenalineSet {
                agent,
                skill,
                copy,
                value,
            } => {
                if skill.is_none() {
                    return Err(SkillbarError::Malformed(event.name()));
                }
                if let Some(slot) = self
                    .bars
                    .get_mut(&agent)
                    .and_then(|b| b.find_mut(skill, copy))
                {
                    slot.adrenaline_pending = value;
                    slot.adrenaline_displayed = value;
                    out.push(UiEvent::Adrenaline { agent });
                }
            }
            SkillbarEvent::AdrenalineSpend { agent, skill, copy } => {
                if skill.is_none() {
                    return Err(SkillbarError::Malformed(event.name()));
                }
                Self::on_spend(self.bars.get_mut(&agent), skill, copy, out);
            }
            _ => {}
        }
        Ok(())
    }

    /// `210`: the spent slot empties; every other filled slot loses one strike,
    /// saturating.
    fn on_spend(bar: Option<&mut HotKeyBar>, skill: SkillId, copy: u32, out: &mut Vec<UiEvent>) {
        let Some(bar) = bar else { return };
        for slot in bar.slots.iter_mut().filter(|s| !s.skill.is_none()) {
            if slot.key() == (skill, copy) {
                slot.adrenaline_pending = 0;
                slot.adrenaline_displayed = 0;
            } else {
                slot.adrenaline_pending = slot.adrenaline_pending.saturating_sub(SPEND_DRAIN);
                slot.adrenaline_displayed = slot.adrenaline_displayed.saturating_sub(SPEND_DRAIN);
            }
        }
        out.push(UiEvent::Adrenaline { agent: bar.agent });
    }

    /// `231`: clear the adrenaline (telling the UI for the SLOT's agent if it had
    /// any), deadline = MAX, pair `{INF, INF}`.
    fn on_recharge_perm(
        bar: Option<&mut HotKeyBar>,
        agent: AgentId,
        skill: SkillId,
        copy: u32,
        out: &mut Vec<UiEvent>,
    ) {
        let Some(slot) = bar.and_then(|b| b.find_mut(skill, copy)) else {
            return;
        };
        let had = slot.adrenaline_displayed;
        slot.adrenaline_pending = 0;
        slot.adrenaline_displayed = 0;
        if had != 0 {
            out.push(UiEvent::Adrenaline { agent });
        }
        slot.recharge_until_ms = RECHARGE_PERMANENT;
        out.push(UiEvent::Recharge {
            agent,
            skill,
            copy,
            remaining: f32::INFINITY,
            total: f32::INFINITY,
        });
    }
}

/// `232`'s deadline: `remaining == 0.0` → ready, else `now +` the float-to-unsigned of
/// `remaining * 1000` past the sentinels. `None` for a refused value (NaN, below
/// −0.5).
///
///  The product is rounded once to `f32`; the zero test is exact (equal only —
/// NaN takes the multiply).
#[allow(clippy::float_cmp, reason = "the client compares with 0.0 exactly")]
fn set_deadline(remaining_seconds: f32, now_ms: u32) -> Option<u32> {
    if remaining_seconds == 0.0 {
        return Some(RECHARGE_READY);
    }
    let ms = remaining_seconds * MS_PER_SECOND_F32;
    if ms.is_nan() || ms < FLOAT_TO_UNSIGNED_MIN {
        return None;
    }
    Some(armed_deadline(now_ms.wrapping_add(f32_to_u32(ms))))
}

/// The sentinel dodge: a computed deadline landing on 0 or `0xFFFFFFFF` is
/// incremented until it does not.
const fn armed_deadline(mut deadline: u32) -> u32 {
    while deadline == RECHARGE_READY || deadline == RECHARGE_PERMANENT {
        deadline = deadline.wrapping_add(1);
    }
    deadline
}

/// The 218 carry-over's sort key: skill unsigned, copy SIGNED.
#[allow(clippy::cast_possible_wrap, reason = "the copy is the client's int")]
const fn carry_key(skill: SkillId, copy: u32) -> (u32, i32) {
    (skill.0, copy as i32)
}

/// An unsigned count as `f32`, rounded to nearest.
#[allow(
    clippy::cast_precision_loss,
    reason = "the client's u32-to-float conversion"
)]
pub(super) const fn u32_to_f32(v: u32) -> f32 {
    v as f32
}
