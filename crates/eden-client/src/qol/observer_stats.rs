//! GWToolbox's Observer Module (`Modules/ObserverModule.cpp`): while
//! observing a match (or, with its experimental switch, in any explorable
//! area), each agent's and each party's kills, deaths, cancels, interrupts,
//! knock-downs, attacks and skills against other parties, critical hits,
//! damage and healing, from the notifies the server sends every observer.
//!
//! | here | `ObserverModule.cpp` (`origin/dev` `090f4ef59`) |
//! |---|---|
//! | [`ObserverPrefs::active`] | `IsActive` 254–258 (defaults `ObserverModule.h` `Settings`: all off) |
//! | [`ObserverStats::notify`] | `HandleGenericPacket` 310–443 (the GWCA `GenericValueID`s in [`id`]) |
//! | [`ObserverStats::reduce`] | `ReduceAction` 1036–1423 (attacks, cancels, interrupts, skills) and `ObservedAction::Reduce` 1883–1924 |
//! | [`ObserverStats::damage`] | `HandleDamageDone` 618–738 (the last hitter, damage in HP, critical hits) |
//! | [`ObserverStats::healing`] | `HandleHealingDone` 740–804 |
//! | [`ObserverStats::knocked_down`] | `HandleKnockedDown` 918–937 |
//! | [`ObserverStats::state`] | `HandleAgentState` 445–553: a death (state 16) counts for the agent, then, for a party member, the party and the last hitter (and the hitter's party); a party already defeated counts nothing |
//! | [`SharedStats::kdr`] | `SharedStats::HandleDeath` / `HandleKill` 1927–1955 (`%.2f`) |
//! | [`DEFAULT_MAX_HP`] | `GetOrCacheMaxHP` 579–616: 530 when nothing better is known |
//!
//! The ids, as the client's character-notify rows (`crate::casting::notify`,
//! `crate::agent_stats::notify`): 1 attack execute, 3 attack fizzle, 4 attack
//! warmup, 0x23 interrupted, 0x2E skill execute, 0x30 skill used, 0x31 skill
//! fizzle, 0x32 skill warmup, 0x10–0x12 damage (critical 0x11), 0x37
//! armour-ignoring, 0x3A spell execute, 0x3B spell fizzle, 0x3C spell warmup,
//! 0x3F knocked down. As in `crate::skill_stats`, the caster is the notify's
//! agent and the target its source; a damage notify's agent is the one hit and
//! its source the hitter.
//!
//! This adds what GWToolbox's Observer Player and Target windows
//! read ([`AgentDetail`], `ObservableAgentStats`' `LazyGet*` maps): the
//! skills an agent used (by skill id: `skills_used`, `LazyGetSkillUsed`
//! 2105–2119) and used on each agent (`skills_used_on_agents`), each with
//! its damage (`ObservedAction::total_damage`, `HandleDamageDone` 689), and
//! the damage and healing dealt to and received from each agent; a skill's
//! id is the started notify's value (`HandleGenericPacket` 377–431), and an
//! "anyone" / "ally" skill without a target counts on its caster
//! (`ReduceAction` 1212–1235, the skill's target type). Damage and critical
//! notifies count damage only; healing comes from the armour-ignoring notify at
//! or above 0 (`HandleGenericPacket` 310–334).
//!
//! **Not ported**: the skills received (`skills_received*`), damage / healing
//! by skill to and from each agent, the per-skill usage stats
//! (`ObservableSkillStats`), team stats, morale / shrine / tower / victory
//! messages, health snapshots, the match export.
//!
//! Source: behaviour transcribed from GWToolbox++ `ObserverModule.{h,cpp}`
//! (`origin/dev` `090f4ef59`). GWCA names are labels only.

use std::collections::BTreeMap;

/// The notify ids the module reads (GWCA `GenericValueID` names).
pub mod id {
    /// `melee_attack_finished`.
    pub const ATTACK_FINISHED: u32 = 0x01;
    /// `attack_stopped`.
    pub const ATTACK_STOPPED: u32 = 0x03;
    /// `attack_started`.
    pub const ATTACK_STARTED: u32 = 0x04;
    /// `damage`.
    pub const DAMAGE: u32 = 0x10;
    /// `critical`.
    pub const CRITICAL: u32 = 0x11;
    /// `interrupted`.
    pub const INTERRUPTED: u32 = 0x23;
    /// `attack_skill_finished`.
    pub const ATTACK_SKILL_FINISHED: u32 = 0x2E;
    /// `instant_skill_activated`.
    pub const INSTANT_SKILL: u32 = 0x30;
    /// `attack_skill_stopped`.
    pub const ATTACK_SKILL_STOPPED: u32 = 0x31;
    /// `attack_skill_activated`.
    pub const ATTACK_SKILL_STARTED: u32 = 0x32;
    /// `armorignoring`: damage below 0, healing at or above.
    pub const ARMOR_IGNORING: u32 = 0x37;
    /// `skill_finished`.
    pub const SKILL_FINISHED: u32 = 0x3A;
    /// `skill_stopped`.
    pub const SKILL_STOPPED: u32 = 0x3B;
    /// `skill_activated`.
    pub const SKILL_STARTED: u32 = 0x3C;
    /// `knocked_down` (a float: the duration).
    pub const KNOCKED_DOWN: u32 = 0x3F;
}

/// `GetOrCacheMaxHP`'s fallback.
pub const DEFAULT_MAX_HP: u32 = 530;
/// `TargetType::anyone` (a skill's).
pub const TARGET_ANYONE: u8 = 1;
/// `TargetType::ally`.
pub const TARGET_ALLY: u8 = 3;

/// `std::lround(|amount_pc| × max_hp)`, `max_hp` 0 taken as
/// [`DEFAULT_MAX_HP`].
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "GWToolbox's own float math, clamped"
)]
fn hp(amount: f32, max_hp: u32) -> u32 {
    let max = if max_hp == 0 { DEFAULT_MAX_HP } else { max_hp };
    let v = (amount.abs() * max as f32).round();
    if v.is_finite() {
        v.clamp(0.0, 1.0e9) as u32
    } else {
        0
    }
}

/// The module's switches (`ObserverModule::Settings`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ObserverPrefs {
    /// `is_enabled` (off).
    pub enabled: bool,
    /// `enable_in_explorable_areas` (off).
    pub explorable: bool,
}

impl ObserverPrefs {
    /// `IsActive`: on, in an explorable area (a match is one), and observing
    /// unless the explorable switch is on.
    #[must_use]
    pub const fn active(&self, explorable: bool, observing: bool) -> bool {
        self.enabled && explorable && (self.explorable || observing)
    }
}

/// `ActionStage`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// A blocking action began.
    Started,
    /// An instant skill (started and finished at once, not kept).
    Instant,
    /// Stopped (a cancel, unless an interrupt follows).
    Stopped,
    /// Finished.
    Finished,
    /// Interrupted (after its stop).
    Interrupted,
}

/// `ObservedAction`: one kind of action's counts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    /// Started.
    pub started: u32,
    /// Stopped and not interrupted.
    pub stopped: u32,
    /// Finished.
    pub finished: u32,
    /// Interrupted.
    pub interrupted: u32,
    /// `total_damage`: the damage done while it was the caster's action
    /// (a used skill's only).
    pub damage: u32,
}

impl Counts {
    /// `integrity`: `started - finished - stopped - interrupted`, zero
    /// unless an action is still open.
    #[must_use]
    pub fn integrity(&self) -> i64 {
        // Four `u32`s: no `i64` overflow, so saturating is exact.
        i64::from(self.started)
            .saturating_sub(i64::from(self.finished))
            .saturating_sub(i64::from(self.stopped))
            .saturating_sub(i64::from(self.interrupted))
    }

    /// `ObservedAction::Reduce` for an action `was` before this stage.
    fn reduce(&mut self, was: Action, stage: Stage) {
        match stage {
            Stage::Instant => {
                self.started = self.started.saturating_add(1);
                self.finished = self.finished.saturating_add(1);
            }
            Stage::Started => self.started = self.started.saturating_add(1),
            Stage::Stopped if !was.finished => self.stopped = self.stopped.saturating_add(1),
            Stage::Interrupted if !was.finished => {
                if was.stopped {
                    self.stopped = self.stopped.saturating_sub(1);
                }
                self.interrupted = self.interrupted.saturating_add(1);
            }
            Stage::Finished => self.finished = self.finished.saturating_add(1),
            Stage::Stopped | Stage::Interrupted => {}
        }
    }
}

/// `SharedStats`: an agent's or a party's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SharedStats {
    /// `kills`.
    pub kills: u32,
    /// `deaths`.
    pub deaths: u32,
    /// `cancelled_count`.
    pub cancels: u32,
    /// `interrupted_count`.
    pub interrupts: u32,
    /// `knocked_down_count`.
    pub knockdowns: u32,
    /// `total_attacks_dealt_to_other_parties`.
    pub attacks_dealt: Counts,
    /// `total_attacks_received_from_other_parties`.
    pub attacks_received: Counts,
    /// `total_party_crits_dealt`.
    pub crits_dealt: u32,
    /// `total_party_crits_received`.
    pub crits_received: u32,
    /// `total_skills_used`.
    pub skills_used: Counts,
    /// `total_skills_used_on_other_parties`.
    pub skills_dealt: Counts,
    /// `total_skills_received_from_other_parties`.
    pub skills_received: Counts,
    /// `total_damage_dealt`.
    pub damage_dealt: u32,
    /// `total_damage_received`.
    pub damage_received: u32,
    /// `total_healing_dealt`.
    pub healing_dealt: u32,
    /// `total_healing_received`.
    pub healing_received: u32,
}

impl SharedStats {
    /// `kdr_str`: kills over deaths (kills alone before a death), `%.2f`.
    #[must_use]
    pub fn kdr(&self) -> String {
        let kdr = if self.deaths == 0 {
            f64::from(self.kills)
        } else {
            f64::from(self.kills) / f64::from(self.deaths)
        };
        format!("{kdr:.2}")
    }

    /// [`Self::kdr`] in hundredths (`1.50` → 150), as the Observer Parties
    /// table draws it.
    #[must_use]
    pub fn kdr_hundredths(&self) -> u32 {
        let kdr = if self.deaths == 0 {
            f64::from(self.kills)
        } else {
            f64::from(self.kills) / f64::from(self.deaths)
        };
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a non-negative ratio of two counts, rounded"
        )]
        let hundredths = (kdr * 100.0).round() as u32;
        hundredths
    }
}

/// `TargetAction`: the caster's current blocking action.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent switches, not a mode"
)]
pub struct Action {
    /// The target, if any.
    pub target: Option<u32>,
    /// An attack.
    pub attack: bool,
    /// A skill.
    pub skill: bool,
    /// `was_stopped`.
    pub stopped: bool,
    /// `was_finished`.
    pub finished: bool,
    /// `skill_id`, a skill's.
    pub skill_id: Option<u32>,
    /// The skill's target type is "anyone" or "ally", so
    /// without a target it counts on the caster.
    pub self_cast: bool,
}

/// `ObservableAgentStats`' per-skill and per-agent maps
/// the Observer Player and Target windows read, keyed and ordered by id
/// (`skill_ids_used` is kept sorted, `LazyGetSkillUsed` 2105–2119).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AgentDetail {
    /// `skills_used`: skill id → its counts and damage.
    pub skills_used: BTreeMap<u32, Counts>,
    /// `skills_used_on_agents`: target → skill id → counts.
    pub skills_used_on: BTreeMap<u32, BTreeMap<u32, Counts>>,
    /// `damage_dealt_to_agents`.
    pub damage_dealt_to: BTreeMap<u32, u32>,
    /// `damage_received_from_agents`.
    pub damage_received_from: BTreeMap<u32, u32>,
    /// `healing_dealt_to_agents`.
    pub healing_dealt_to: BTreeMap<u32, u32>,
    /// `healing_received_from_agents`.
    pub healing_received_from: BTreeMap<u32, u32>,
}

/// `ObservableAgent`'s state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AgentRecord {
    /// Its party (`party_id`), if it has one.
    pub party: Option<u32>,
    /// Its stats.
    pub stats: SharedStats,
    /// Its per-skill and per-agent breakdowns.
    pub detail: AgentDetail,
    /// `current_target_action`.
    pub current: Option<Action>,
    /// `last_hit_by`.
    pub last_hit_by: Option<u32>,
    /// `is_dead`.
    pub dead: bool,
}

/// The tracker.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ObserverStats {
    agents: BTreeMap<u32, AgentRecord>,
    parties: BTreeMap<u32, SharedStats>,
    /// `is_defeated`.
    defeated: Vec<u32>,
}

impl ObserverStats {
    /// `Reset`.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// `SynchroniseParties`: `agent` belongs to `party`.
    pub fn set_party(&mut self, agent: u32, party: u32) {
        self.agents.entry(agent).or_default().party = Some(party);
        self.parties.entry(party).or_default();
    }

    /// `HandleVictory`'s other side: a defeated party's deaths and kills no
    /// longer count.
    pub fn set_defeated(&mut self, party: u32) {
        if !self.defeated.contains(&party) {
            self.defeated.push(party);
        }
    }

    /// An agent's record.
    #[must_use]
    pub fn agent(&self, agent: u32) -> Option<&AgentRecord> {
        self.agents.get(&agent)
    }

    /// A party's stats.
    #[must_use]
    pub fn party(&self, party: u32) -> Option<&SharedStats> {
        self.parties.get(&party)
    }

    /// Every tracked agent by id (`GetObservableAgentIds`).
    pub fn agents(&self) -> impl Iterator<Item = (u32, &AgentRecord)> {
        self.agents.iter().map(|(&id, a)| (id, a))
    }

    /// Every tracked party by id (`GetObservablePartyIds`).
    pub fn parties(&self) -> impl Iterator<Item = (u32, &SharedStats)> {
        self.parties.iter().map(|(&id, s)| (id, s))
    }

    /// The party is defeated (`is_defeated`).
    #[must_use]
    pub fn is_defeated(&self, party: u32) -> bool {
        self.defeated.contains(&party)
    }

    fn party_of(&self, agent: u32) -> Option<u32> {
        self.agents.get(&agent).and_then(|a| a.party)
    }

    /// One notify: `agent` the notify's, `src` its source (0: none),
    /// `value` the dword, or the float's value when `float`; `max_hp` the
    /// hit agent's maximum health (0: unknown, [`DEFAULT_MAX_HP`]).
    pub fn notify(&mut self, id: u32, agent: u32, src: u32, value: u32, float: bool, max_hp: u32) {
        self.notify_targeted(id, agent, src, value, float, max_hp, None);
    }

    /// [`Self::notify`] with the started skill's target type (`value`'s
    /// skill's, `TargetType`), where known.
    #[allow(
        clippy::too_many_arguments,
        reason = "one notify's fields and the skill's target type"
    )]
    pub fn notify_targeted(
        &mut self,
        id: u32,
        agent: u32,
        src: u32,
        value: u32,
        float: bool,
        max_hp: u32,
        target_type: Option<u8>,
    ) {
        let target = (src != 0).then_some(src);
        if float {
            let v = f32::from_bits(value);
            match id {
                id::CRITICAL => self.damage(src, agent, v, true, max_hp),
                id::ARMOR_IGNORING if v >= 0.0 => self.healing(src, agent, v, max_hp),
                id::DAMAGE | id::ARMOR_IGNORING => self.damage(src, agent, v, false, max_hp),
                id::KNOCKED_DOWN => self.knocked_down(agent),
                _ => {}
            }
            return;
        }
        let self_cast = matches!(target_type, Some(TARGET_ANYONE | TARGET_ALLY));
        let start = |attack: bool, skill: bool| Action {
            target,
            attack,
            skill,
            skill_id: skill.then_some(value),
            self_cast: skill && self_cast,
            ..Action::default()
        };
        match id {
            id::ATTACK_FINISHED | id::ATTACK_SKILL_FINISHED | id::SKILL_FINISHED => {
                self.reduce(agent, Stage::Finished, None);
            }
            id::ATTACK_STOPPED | id::ATTACK_SKILL_STOPPED | id::SKILL_STOPPED => {
                self.reduce(agent, Stage::Stopped, None);
            }
            id::INTERRUPTED => self.reduce(agent, Stage::Interrupted, None),
            id::ATTACK_STARTED => self.reduce(agent, Stage::Started, Some(start(true, false))),
            id::ATTACK_SKILL_STARTED => {
                self.reduce(agent, Stage::Started, Some(start(true, true)));
            }
            id::SKILL_STARTED => self.reduce(agent, Stage::Started, Some(start(false, true))),
            id::INSTANT_SKILL => self.reduce(agent, Stage::Instant, Some(start(false, true))),
            _ => {}
        }
    }

    /// `ReduceAction`: a new action (`Started` / `Instant`) or the
    /// caster's current one moved to `stage`.
    pub fn reduce(&mut self, caster: u32, stage: Stage, new: Option<Action>) {
        let Some(record) = self.agents.get_mut(&caster) else {
            return;
        };
        let action = match new {
            // An instant skill is not kept: it may come during another.
            Some(a) if stage == Stage::Instant => a,
            Some(a) => {
                record.current = Some(a);
                a
            }
            None => match record.current {
                Some(a) => a,
                None => return,
            },
        };
        if action.finished {
            return;
        }
        let was = action;
        if let Some(cur) = record.current.as_mut().filter(|_| new.is_none()) {
            cur.stopped |= stage == Stage::Stopped;
            cur.finished |= stage == Stage::Finished;
        }
        let caster_party = record.party;
        let target_party = action.target.and_then(|t| self.party_of(t));
        let mut both = |f: &mut dyn FnMut(&mut SharedStats)| {
            if let Some(r) = self.agents.get_mut(&caster) {
                f(&mut r.stats);
            }
            if let Some(p) = caster_party.and_then(|p| self.parties.get_mut(&p)) {
                f(p);
            }
        };
        match stage {
            Stage::Interrupted => both(&mut |s| {
                if was.stopped {
                    s.cancels = s.cancels.saturating_sub(1);
                }
                s.interrupts = s.interrupts.saturating_add(1);
            }),
            Stage::Stopped => both(&mut |s| s.cancels = s.cancels.saturating_add(1)),
            _ => {}
        }
        let other = target_party.is_some_and(|t| Some(t) != caster_party);
        if action.attack && target_party.is_some() {
            both(&mut |s| s.attacks_dealt.reduce(was, stage));
        }
        if action.skill {
            both(&mut |s| s.skills_used.reduce(was, stage));
            if other {
                both(&mut |s| s.skills_dealt.reduce(was, stage));
            }
        }
        if let (true, Some(skill)) = (action.skill, action.skill_id) {
            // `LazyGetSkillUsed` / `LazyGetSkillUsedOn`, the target an
            // observed agent (the caster for a self-cast without one).
            let on = action
                .target
                .or_else(|| action.self_cast.then_some(caster))
                .filter(|t| self.agents.contains_key(t));
            if let Some(r) = self.agents.get_mut(&caster) {
                r.detail
                    .skills_used
                    .entry(skill)
                    .or_default()
                    .reduce(was, stage);
                if let Some(t) = on {
                    r.detail
                        .skills_used_on
                        .entry(t)
                        .or_default()
                        .entry(skill)
                        .or_default()
                        .reduce(was, stage);
                }
            }
        }
        let Some(target) = action.target else {
            return;
        };
        let mut received = |f: &mut dyn FnMut(&mut SharedStats)| {
            if let Some(r) = self.agents.get_mut(&target) {
                f(&mut r.stats);
            }
            if let Some(p) = target_party.and_then(|p| self.parties.get_mut(&p)) {
                f(p);
            }
        };
        if action.attack && caster_party.is_some() {
            received(&mut |s| s.attacks_received.reduce(was, stage));
        }
        if action.skill && other {
            received(&mut |s| s.skills_received.reduce(was, stage));
        }
    }

    /// The caster's and the target's stats, and their parties', through `f`.
    fn both(&mut self, agent: u32, party: Option<u32>, f: &mut dyn FnMut(&mut SharedStats)) {
        if let Some(r) = self.agents.get_mut(&agent) {
            f(&mut r.stats);
        }
        if let Some(p) = party.and_then(|p| self.parties.get_mut(&p)) {
            f(p);
        }
    }

    /// `HandleDamageDone`: `amount` a fraction of the target's health,
    /// negative for damage (a positive one counts nothing); per agent, and
    /// on the caster's current skill (`total_damage`).
    pub fn damage(&mut self, caster: u32, target: u32, amount: f32, crit: bool, max_hp: u32) {
        let caster_party = self.party_of(caster);
        let target_party = self.party_of(target);
        let known = |a: u32| self.agents.contains_key(&a);
        let (has_caster, has_target) = (known(caster), known(target));
        if has_caster
            && has_target
            && caster_party.is_some()
            && amount < 0.0
            && let Some(t) = self.agents.get_mut(&target)
        {
            t.last_hit_by = Some(caster);
        }
        let n = if amount < 0.0 { hp(amount, max_hp) } else { 0 };
        if has_caster && has_target && n > 0 {
            self.both(caster, caster_party, &mut |s| {
                s.damage_dealt = s.damage_dealt.saturating_add(n);
            });
            self.both(target, target_party, &mut |s| {
                s.damage_received = s.damage_received.saturating_add(n);
            });
            if let Some(c) = self.agents.get_mut(&caster) {
                let e = c.detail.damage_dealt_to.entry(target).or_default();
                *e = e.saturating_add(n);
                // `caster->current_target_action->skill_id`, if a skill.
                let skill = c.current.filter(|a| a.skill).and_then(|a| a.skill_id);
                if let Some(used) = skill.and_then(|s| c.detail.skills_used.get_mut(&s)) {
                    used.damage = used.damage.saturating_add(n);
                }
            }
            if let Some(t) = self.agents.get_mut(&target) {
                let e = t.detail.damage_received_from.entry(caster).or_default();
                *e = e.saturating_add(n);
            }
        }
        if crit {
            if target_party.is_some() {
                self.both(caster, caster_party, &mut |s| {
                    s.crits_dealt = s.crits_dealt.saturating_add(1);
                });
            }
            if caster_party.is_some() {
                self.both(target, target_party, &mut |s| {
                    s.crits_received = s.crits_received.saturating_add(1);
                });
            }
        }
    }

    /// `HandleHealingDone` (740–804): the armour-ignoring notify at or
    /// above 0, a fraction of the target's health; per agent.
    pub fn healing(&mut self, caster: u32, target: u32, amount: f32, max_hp: u32) {
        let known = |a: u32| self.agents.contains_key(&a);
        let n = if amount > 0.0 { hp(amount, max_hp) } else { 0 };
        if !(known(caster) && known(target)) || n == 0 {
            return;
        }
        let (caster_party, target_party) = (self.party_of(caster), self.party_of(target));
        self.both(caster, caster_party, &mut |s| {
            s.healing_dealt = s.healing_dealt.saturating_add(n);
        });
        self.both(target, target_party, &mut |s| {
            s.healing_received = s.healing_received.saturating_add(n);
        });
        if let Some(c) = self.agents.get_mut(&caster) {
            let e = c.detail.healing_dealt_to.entry(target).or_default();
            *e = e.saturating_add(n);
        }
        if let Some(t) = self.agents.get_mut(&target) {
            let e = t.detail.healing_received_from.entry(caster).or_default();
            *e = e.saturating_add(n);
        }
    }

    /// `HandleKnockedDown`.
    pub fn knocked_down(&mut self, agent: u32) {
        let Some(r) = self.agents.get_mut(&agent) else {
            return;
        };
        r.stats.knockdowns = r.stats.knockdowns.saturating_add(1);
        if let Some(p) = r.party.and_then(|p| self.parties.get_mut(&p)) {
            p.knockdowns = p.knockdowns.saturating_add(1);
        }
    }

    /// `HandleAgentState`: `dead` the agent's new state.
    pub fn state(&mut self, agent: u32, dead: bool) {
        let Some(r) = self.agents.get_mut(&agent) else {
            return;
        };
        if !dead {
            r.dead = false;
            return;
        }
        if r.dead {
            return;
        }
        let party = r.party;
        if party.is_some_and(|p| self.defeated.contains(&p)) {
            return;
        }
        r.dead = true;
        r.stats.deaths = r.stats.deaths.saturating_add(1);
        let killer = r.last_hit_by;
        let Some(party) = party else {
            return;
        };
        if let Some(p) = self.parties.get_mut(&party) {
            p.deaths = p.deaths.saturating_add(1);
        }
        let Some(killer) = killer else {
            return;
        };
        let Some(k) = self.agents.get_mut(&killer) else {
            return;
        };
        k.stats.kills = k.stats.kills.saturating_add(1);
        if let Some(p) = k.party.and_then(|p| self.parties.get_mut(&p)) {
            p.kills = p.kills.saturating_add(1);
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used, reason = "test fixtures")]

    use super::*;

    /// Party 1's agent A (10), party 2's agent B (20), C (30) in no party.
    fn match_of_two() -> ObserverStats {
        let mut s = ObserverStats::default();
        s.set_party(10, 1);
        s.set_party(20, 2);
        s.agents.entry(30).or_default();
        s
    }

    fn stats(s: &ObserverStats, agent: u32) -> SharedStats {
        s.agent(agent).expect("tracked").stats
    }

    /// `IsActive`: off by default; on, only in an explorable area and while
    /// observing, unless the explorable switch is on. Fails when the observing
    /// test is dropped.
    #[test]
    fn the_module_runs_only_while_observing_unless_switched() {
        assert!(!ObserverPrefs::default().active(true, true));
        let on = ObserverPrefs {
            enabled: true,
            explorable: false,
        };
        assert!(on.active(true, true));
        assert!(!on.active(true, false));
        assert!(!on.active(false, true));
        let everywhere = ObserverPrefs {
            explorable: true,
            ..on
        };
        assert!(everywhere.active(true, false));
    }

    /// `ReduceAction`: a stop is a cancel; an interrupt after it turns the
    /// cancel into an interrupt (both for the caster and its party); a stop
    /// after a finish counts nothing. Fails when the cancel is not taken back
    /// or the finished guard is dropped.
    #[test]
    fn an_interrupt_replaces_its_cancel_and_a_finished_action_stays() {
        let mut s = match_of_two();
        s.notify(id::SKILL_STARTED, 10, 20, 5, false, 0);
        s.notify(id::SKILL_STOPPED, 10, 0, 0, false, 0);
        assert_eq!(stats(&s, 10).cancels, 1);
        s.notify(id::INTERRUPTED, 10, 0, 0, false, 0);
        let a = stats(&s, 10);
        assert_eq!((a.cancels, a.interrupts), (0, 1));
        assert_eq!(a.skills_used.interrupted, 1);
        assert_eq!(a.skills_used.stopped, 0);
        assert_eq!(s.party(1).map(|p| (p.cancels, p.interrupts)), Some((0, 1)));
        s.notify(id::ATTACK_STARTED, 10, 20, 0, false, 0);
        s.notify(id::ATTACK_FINISHED, 10, 0, 0, false, 0);
        s.notify(id::ATTACK_STOPPED, 10, 0, 0, false, 0);
        let a = stats(&s, 10);
        assert_eq!(a.cancels, 0, "stopped after the finish");
        assert_eq!(a.attacks_dealt.finished, 1);
        assert_eq!(stats(&s, 20).attacks_received.started, 1);
        assert_eq!(stats(&s, 20).skills_received.started, 1);
    }

    /// `HandleDamageDone` + `HandleAgentState`: the hit is in HP (530
    /// without a maximum), the last party hitter takes the kill, the
    /// parties count both; a defeated party's death counts nothing; KDR is
    /// `%.2f`. Fails when the kill is not credited or the defeated guard is
    /// dropped.
    #[test]
    fn the_last_party_hitter_takes_the_kill() {
        let mut s = match_of_two();
        s.notify(id::DAMAGE, 20, 10, (-0.1_f32).to_bits(), true, 600);
        s.notify(id::ARMOR_IGNORING, 20, 30, 0.5_f32.to_bits(), true, 0);
        let b = stats(&s, 20);
        assert_eq!((b.damage_received, b.healing_received), (60, 265));
        assert_eq!(stats(&s, 10).damage_dealt, 60);
        s.state(20, true);
        s.state(20, true);
        assert_eq!(stats(&s, 20).deaths, 1, "one death per transition");
        assert_eq!(stats(&s, 10).kills, 1);
        assert_eq!(s.party(1).map(|p| p.kills), Some(1));
        assert_eq!(s.party(2).map(|p| p.deaths), Some(1));
        assert_eq!(stats(&s, 10).kdr(), "1.00");
        assert_eq!(stats(&s, 20).kdr(), "0.00");
        s.state(20, false);
        s.set_defeated(2);
        s.state(20, true);
        assert_eq!(stats(&s, 20).deaths, 1, "defeated: not counted");
        assert_eq!(stats(&s, 10).kills, 1);
    }

    /// A critical hit counts against parties only; a knock-down counts for
    /// the agent and its party. Fails when crits count without a party.
    #[test]
    fn crits_count_between_parties_and_knockdowns_count() {
        let mut s = match_of_two();
        s.notify(id::CRITICAL, 20, 10, (-0.05_f32).to_bits(), true, 0);
        s.notify(id::CRITICAL, 30, 10, (-0.05_f32).to_bits(), true, 0);
        assert_eq!(stats(&s, 10).crits_dealt, 1);
        assert_eq!(stats(&s, 20).crits_received, 1);
        assert_eq!(stats(&s, 30).crits_received, 1, "hit by a party");
        s.notify(id::KNOCKED_DOWN, 20, 0, 2.0_f32.to_bits(), true, 0);
        assert_eq!(stats(&s, 20).knockdowns, 1);
        assert_eq!(s.party(2).map(|p| p.knockdowns), Some(1));
    }

    /// `LazyGetSkillUsed` / `LazyGetSkillUsedOn` by the
    /// started notify's skill id, the damage done during the skill on it
    /// (`total_damage`), and per agent; an "ally" skill without a target
    /// counts on its caster, an enemy one does not. Fails when the skill id is
    /// not kept, the self-cast re-target is dropped or the skill's damage is
    /// not added.
    #[test]
    fn skills_count_per_skill_and_per_target_with_their_damage() {
        let mut s = match_of_two();
        s.notify(id::SKILL_STARTED, 10, 20, 7, false, 0);
        s.notify(id::DAMAGE, 20, 10, (-0.1_f32).to_bits(), true, 500);
        s.notify(id::SKILL_FINISHED, 10, 0, 0, false, 0);
        s.notify_targeted(id::INSTANT_SKILL, 10, 0, 9, false, 0, Some(TARGET_ALLY));
        s.notify_targeted(id::INSTANT_SKILL, 10, 0, 11, false, 0, Some(5));
        let a = &s.agent(10).expect("tracked").detail;
        let seven = a.skills_used.get(&7).copied().unwrap_or_default();
        assert_eq!((seven.started, seven.finished, seven.damage), (1, 1, 50));
        assert_eq!(seven.integrity(), 0);
        assert_eq!(
            a.skills_used_on
                .get(&20)
                .and_then(|m| m.get(&7))
                .map(|c| c.finished),
            Some(1)
        );
        assert_eq!(
            a.skills_used_on
                .get(&10)
                .and_then(|m| m.get(&9))
                .map(|c| c.started),
            Some(1),
            "an ally skill without a target: on its caster"
        );
        assert!(a.skills_used.contains_key(&11));
        assert!(
            !a.skills_used_on.values().any(|m| m.contains_key(&11)),
            "an enemy skill without a target: on no one"
        );
        assert_eq!(a.damage_dealt_to.get(&20), Some(&50));
        let b = &s.agent(20).expect("tracked").detail;
        assert_eq!(b.damage_received_from.get(&10), Some(&50));
    }

    /// `HandleGenericPacket` (310–334): a damage or critical notify counts
    /// damage only (a positive one nothing); the armour-ignoring one at or
    /// above 0 is healing, per agent. Fails when a positive damage notify
    /// counts as healing.
    #[test]
    fn healing_comes_only_from_the_armour_ignoring_notify() {
        let mut s = match_of_two();
        s.notify(id::DAMAGE, 20, 10, 0.2_f32.to_bits(), true, 500);
        assert_eq!(stats(&s, 20).healing_received, 0);
        s.notify(id::ARMOR_IGNORING, 20, 10, 0.2_f32.to_bits(), true, 500);
        assert_eq!(stats(&s, 20).healing_received, 100);
        assert_eq!(stats(&s, 10).healing_dealt, 100);
        let a = &s.agent(10).expect("tracked").detail;
        assert_eq!(a.healing_dealt_to.get(&20), Some(&100));
        let b = &s.agent(20).expect("tracked").detail;
        assert_eq!(b.healing_received_from.get(&10), Some(&100));
    }
}
