//! The buffs and the effect monitor's view model: every agent's buffs kept from the buff
//! messages, and the effect list and its icons as numbers the UI draws.
//!
//! - [`BuffStore::apply`]: the buffs on an agent and those it maintains.
//! - [`EffectList`]: one icon per skill, ordered by skill type, in a grid.
//! - [`EffectIcon`]: its entries by level, its timer and its blink.
//! - [`border_cell`]: the border cell by skill type.
//!
//! Remaining time is client-computed from the receipt tick. Eden's bounds: [`MAX_AGENTS`]
//! agents, [`MAX_BUFFS`] buffs each (the client has none). Upkeep icons, the pop, the
//! tooltip, the click and the expiration bar are `Pending` (the UI's module docs).
//!
//! Source: GWCA names, as labels only.

use std::collections::BTreeMap;

use crate::completion::data::{FLAG_VANQUISHABLE, region_type};
use crate::maps::world_map::ZoneMapData;
use crate::maps::world_map::icons::MissionBits;
use crate::skillbar::{SkillId, SkillRow, SkillRows};
use crate::ui_strings::StringKey;
use crate::world::AgentId;

/// Eden's bound on agents with buffs kept.
pub const MAX_AGENTS: usize = 1024;
/// Eden's bound on one agent's buffs on each side.
pub const MAX_BUFFS: usize = 256;

/// One buff message, as the link typed it (`eden-client` has no
/// `eden-network` edge).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BuffUpdate {
    /// `63`: `agent` maintains `skill` on `target`.
    SourceAdd {
        /// The maintaining agent.
        agent: AgentId,
        /// The agent it is on.
        target: AgentId,
        /// The skill.
        skill: SkillId,
        /// The buff id.
        buff_id: u32,
    },
    /// `64`.
    SourceRemove {
        /// The maintaining agent.
        agent: AgentId,
        /// The buff id.
        buff_id: u32,
    },
    /// `65`: untimed, with a source.
    TargetAdd {
        /// The agent the buff is on.
        agent: AgentId,
        /// The source.
        source: AgentId,
        /// The skill.
        skill: SkillId,
        /// The level.
        level: i32,
        /// The buff id.
        buff_id: u32,
    },
    /// `66`: timed, no source.
    TargetAddTimed {
        /// The agent the buff is on.
        agent: AgentId,
        /// The skill.
        skill: SkillId,
        /// The level.
        level: i32,
        /// The buff id.
        buff_id: u32,
        /// Seconds.
        duration: f32,
    },
    /// `67`.
    TargetExtend {
        /// The agent.
        agent: AgentId,
        /// The new level.
        level: i32,
        /// The buff id.
        buff_id: u32,
        /// Seconds.
        duration: f32,
    },
    /// `68`.
    TargetRemove {
        /// The agent.
        agent: AgentId,
        /// The buff id.
        buff_id: u32,
    },
}

/// A buff target.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BuffTarget {
    /// The skill.
    pub skill: SkillId,
    /// The level it was applied at.
    pub level: i32,
    /// The buff id.
    pub buff_id: u32,
    /// The source agent; 0 for a timed buff.
    pub source: AgentId,
    /// Seconds; 0 = untimed.
    pub duration: f32,
    /// The client tick at receipt, ms.
    pub tick_ms: u32,
}

/// A buff source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BuffSource {
    /// The skill.
    pub skill: SkillId,
    /// The buff id.
    pub buff_id: u32,
    /// The agent it is maintained on.
    pub target: AgentId,
}

/// What a message changed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BuffChange {
    /// A buff was added to an agent.
    TargetAdded {
        /// The agent.
        agent: AgentId,
        /// The buff.
        buff: BuffTarget,
    },
    /// A buff was extended.
    TargetExtended {
        /// The agent.
        agent: AgentId,
        /// The buff id.
        buff_id: u32,
        /// The new level.
        level: i32,
        /// Seconds.
        duration: f32,
    },
    /// A buff left an agent.
    TargetRemoved {
        /// The agent.
        agent: AgentId,
        /// The buff id.
        buff_id: u32,
    },
    /// A maintained buff began.
    SourceAdded {
        /// The maintaining agent.
        agent: AgentId,
        /// The buff.
        buff: BuffSource,
    },
    /// A maintained buff ended.
    SourceRemoved {
        /// The maintaining agent.
        agent: AgentId,
        /// The buff id.
        buff_id: u32,
    },
}

/// One agent's two arrays.
#[derive(Clone, Debug, Default, PartialEq)]
struct AgentBuffs {
    /// Sorted by buff id.
    targets: Vec<BuffTarget>,
    sources: Vec<BuffSource>,
}

/// Every agent's buffs.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BuffStore {
    agents: BTreeMap<AgentId, AgentBuffs>,
}

impl BuffStore {
    /// The buffs on `agent`, by buff id.
    pub fn targets(&self, agent: AgentId) -> &[BuffTarget] {
        self.agents
            .get(&agent)
            .map_or(&[], |a| a.targets.as_slice())
    }

    /// The buffs `agent` maintains.
    pub fn sources(&self, agent: AgentId) -> &[BuffSource] {
        self.agents
            .get(&agent)
            .map_or(&[], |a| a.sources.as_slice())
    }

    fn entry(&mut self, agent: AgentId) -> Option<&mut AgentBuffs> {
        if !self.agents.contains_key(&agent) && self.agents.len() >= MAX_AGENTS {
            return None;
        }
        Some(self.agents.entry(agent).or_default())
    }

    /// Applies one message at client tick `now_ms`; the change, or `None`
    /// for one the client logs and drops (a duplicate or unknown buff id) or
    /// past Eden's bounds.
    pub fn apply(&mut self, update: BuffUpdate, now_ms: u32) -> Option<BuffChange> {
        match update {
            BuffUpdate::TargetAdd {
                agent,
                source,
                skill,
                level,
                buff_id,
            } => self.add_target(
                agent,
                BuffTarget {
                    skill,
                    level,
                    buff_id,
                    source,
                    duration: 0.0,
                    tick_ms: now_ms,
                },
            ),
            BuffUpdate::TargetAddTimed {
                agent,
                skill,
                level,
                buff_id,
                duration,
            } => self.add_target(
                agent,
                BuffTarget {
                    skill,
                    level,
                    buff_id,
                    source: AgentId(0),
                    duration,
                    tick_ms: now_ms,
                },
            ),
            BuffUpdate::TargetExtend {
                agent,
                level,
                buff_id,
                duration,
            } => {
                let a = self.agents.get_mut(&agent)?;
                let t = a.targets.iter_mut().find(|t| t.buff_id == buff_id)?;
                t.level = level;
                t.duration = duration;
                t.tick_ms = now_ms;
                Some(BuffChange::TargetExtended {
                    agent,
                    buff_id,
                    level,
                    duration,
                })
            }
            BuffUpdate::TargetRemove { agent, buff_id } => {
                let a = self.agents.get_mut(&agent)?;
                let i = a.targets.iter().position(|t| t.buff_id == buff_id)?;
                a.targets.remove(i);
                self.forget_if_empty(agent);
                Some(BuffChange::TargetRemoved { agent, buff_id })
            }
            BuffUpdate::SourceAdd {
                agent,
                target,
                skill,
                buff_id,
            } => {
                let a = self.entry(agent)?;
                if a.sources.len() >= MAX_BUFFS || a.sources.iter().any(|s| s.buff_id == buff_id) {
                    return None;
                }
                let buff = BuffSource {
                    skill,
                    buff_id,
                    target,
                };
                a.sources.push(buff);
                Some(BuffChange::SourceAdded { agent, buff })
            }
            BuffUpdate::SourceRemove { agent, buff_id } => {
                let a = self.agents.get_mut(&agent)?;
                let i = a.sources.iter().position(|s| s.buff_id == buff_id)?;
                a.sources.remove(i);
                self.forget_if_empty(agent);
                Some(BuffChange::SourceRemoved { agent, buff_id })
            }
        }
    }

    /// An agent whose last buff went gives up its place, so [`MAX_AGENTS`]
    /// counts the agents holding buffs now, not every one ever buffed.
    fn forget_if_empty(&mut self, agent: AgentId) {
        if self
            .agents
            .get(&agent)
            .is_some_and(|a| a.targets.is_empty() && a.sources.is_empty())
        {
            self.agents.remove(&agent);
        }
    }

    fn add_target(&mut self, agent: AgentId, buff: BuffTarget) -> Option<BuffChange> {
        let a = self.entry(agent)?;
        if a.targets.len() >= MAX_BUFFS {
            return None;
        }
        // A buff id already on the agent is dropped.
        let at = a
            .targets
            .binary_search_by_key(&buff.buff_id, |t| t.buff_id)
            .err()?;
        a.targets.insert(at, buff);
        Some(BuffChange::TargetAdded { agent, buff })
    }

    /// Forgets every buff (the game link closed).
    pub fn clear(&mut self) {
        self.agents.clear();
    }
}

/// The skill-type sort group; [`OTHER_GROUP`] for the listed and unlisted others.
#[must_use]
pub const fn sort_group(kind: u32) -> u32 {
    match kind {
        3 => 9,
        4 => 5,
        5 => 7,
        6 => 12,
        8 => 4,
        10 => 8,
        12 => 11,
        19 => 10,
        22 => 6,
        _ => OTHER_GROUP,
    }
}

/// The group of every other skill type.
pub const OTHER_GROUP: u32 = 13;

/// The group of the hard-mode icon, before every other.
const HARD_MODE_GROUP: u32 = 0;

/// The hard-mode buff's skill: its icon is no skill's but one of its own,
/// with the foes killed and how far the vanquish is ([`EffectList::vanquish`]).
pub const HARD_MODE_SKILL: SkillId = SkillId(0x778);

/// The hard-mode icon's tips in a vanquish area, `%num1%` the foes killed:
/// none left, and some left.
const VANQUISH_TIP: [u32; 2] = [0xfd6f, 0xfd70];
/// Its tip in the outpost of a mission done in hard mode.
const MISSION_DONE_TIP: u32 = 0xfd6b;
/// In that of one not done: Prophecies', and the other campaigns'.
const MISSION_OPEN_TIP: [u32; 2] = [0xfd6d, 0xfd6c];
/// And on every other map.
const NO_TASK_TIP: u32 = 0xfd6e;
/// The medal of a mission with its primary and its secondary part done.
const BOTH_PARTS: u32 = 3;

/// What hard mode has to be done on a map: the hard-mode icon's picture, bar
/// and tip.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HardModeTask {
    /// Nothing.
    #[default]
    Nothing,
    /// Every foe of the area is to be killed.
    Vanquish,
    /// The mission of this outpost.
    Mission {
        /// Its campaign gives medals: every one but Prophecies.
        medals: bool,
        /// Both its parts are done in hard mode.
        done: bool,
    },
}

impl HardModeTask {
    /// The task on `mission`, whose map data is `md`. A mission's own map has
    /// none: only its outpost does.
    #[must_use]
    pub fn of(mission: u32, md: &ZoneMapData, bits: &MissionBits) -> Self {
        if md.flags & FLAG_VANQUISHABLE != 0 {
            return Self::Vanquish;
        }
        match md.kind {
            region_type::MISSION_OUTPOST | region_type::COOPERATIVE_MISSION => Self::Mission {
                medals: md.world != 0,
                done: bits.medal(mission, true) == BOTH_PARTS,
            },
            _ => Self::Nothing,
        }
    }

    /// Whether it is still to be done, with `left` foes alive.
    #[must_use]
    pub const fn open(self, left: u32) -> bool {
        match self {
            Self::Nothing => false,
            Self::Vanquish => left != 0,
            Self::Mission { done, .. } => !done,
        }
    }

    /// The icon's tip.
    #[must_use]
    pub fn tip(self, killed: u32, left: u32) -> Option<StringKey> {
        let [none_left, some_left] = VANQUISH_TIP;
        let [prophecies, others] = MISSION_OPEN_TIP;
        Some(StringKey::Id(match self {
            Self::Vanquish => {
                let id = if left == 0 { none_left } else { some_left };
                return StringKey::numbered(id, &[killed]);
            }
            Self::Nothing => NO_TASK_TIP,
            Self::Mission { done: true, .. } => MISSION_DONE_TIP,
            Self::Mission { medals: true, .. } => others,
            Self::Mission { .. } => prophecies,
        }))
    }
}

/// GWToolbox's vanquish counter on the
/// hard-mode icon (`EffectsMonitorWidget::Draw`, `show_vanquish_counter`):
/// `"{killed}/{killed + left}"` while foes are left to kill, else none.
#[must_use]
pub fn vanquish_label(killed: u32, left: u32) -> Option<String> {
    (left != 0).then(|| format!("{killed}/{}", killed.saturating_add(left)))
}

/// Skill types the border rule names (GWCA's names, rank 4).
mod kind {
    /// Hex.
    pub(super) const HEX: u32 = 4;
    /// Enchantment.
    pub(super) const ENCHANTMENT: u32 = 6;
    /// Condition.
    pub(super) const CONDITION: u32 = 8;
}

/// The profession that turns an enchantment's border to its own pair (assumed:
/// Dervish).
const PROFESSION_DERVISH: u8 = 10;
/// The elite flag bit.
const ELITE: u32 = 4;

/// The border cell of the frames texture (file 265556) by skill type, the
/// second of each pair when elite: condition 4/5, hex 8/9, enchantment 6/7
/// (Dervish 10/11), other 2/3.
#[must_use]
pub fn border_cell(row: Option<&SkillRow>) -> u32 {
    let Some(r) = row else {
        return OTHER_CELL;
    };
    let base = match r.kind {
        kind::CONDITION => 4,
        kind::HEX => 8,
        kind::ENCHANTMENT if r.profession == PROFESSION_DERVISH => 10,
        kind::ENCHANTMENT => 6,
        _ => OTHER_CELL,
    };
    base.saturating_add(u32::from(r.flags & ELITE != 0))
}

/// An effect icon's picture and border cell: the skill's icon file, the HD one
/// when `hd_ui` (pref `HdUi`), and [`border_cell`]. `row`: the skill's.
#[must_use]
pub fn icon_art(
    rows: &dyn SkillRows,
    skill: SkillId,
    row: Option<&SkillRow>,
    hd_ui: bool,
) -> (Option<u32>, u32) {
    (rows.icon_file(skill, hd_ui, false), border_cell(row))
}

/// The "other" pair's first cell.
const OTHER_CELL: u32 = 2;

/// The expiration bar's colour for an icon, straight RGBA: no skill white; hex
/// `0xFFE93DB5`, enchantment `0xFFA8D438` (Dervish `0xFFBE9F49`), condition
/// `0xFFDFB13E`, else `0xFF4E9C49`.
#[must_use]
pub fn expiration_colour(row: Option<&SkillRow>) -> [u8; 4] {
    let Some(r) = row else {
        return [0xff; 4];
    };
    match r.kind {
        kind::HEX => [0xe9, 0x3d, 0xb5, 0xff],
        kind::ENCHANTMENT if r.profession == PROFESSION_DERVISH => [0xbe, 0x9f, 0x49, 0xff],
        kind::ENCHANTMENT => [0xa8, 0xd4, 0x38, 0xff],
        kind::CONDITION => [0xdf, 0xb1, 0x3e, 0xff],
        _ => [0x4e, 0x9c, 0x49, 0xff],
    }
}

/// The effect icon's cell.
pub const ICON_SIZE: f32 = 52.0;
/// The expired icon's alpha.
pub const DIM_ALPHA: f32 = 0.25;
/// The blink lead: `clamp(0.2·t, 2, 4)` seconds.
const BLINK_SHARE: f32 = 0.2;
/// See [`BLINK_SHARE`].
const BLINK_MIN: f32 = 2.0;
/// See [`BLINK_SHARE`].
const BLINK_MAX: f32 = 4.0;
/// The blink step: an eighth of the time left, in `[1/16, 1/3]` s.
const BLINK_STEP_SHARE: f32 = 0.125;
/// See [`BLINK_STEP_SHARE`].
const BLINK_STEP_MIN: f32 = 0.0625;
/// See [`BLINK_STEP_SHARE`].
const BLINK_STEP_MAX: f32 = 0.333;
/// A level of 100 or more shows as `level − 100`.
const RANK_FLAG: i32 = 100;

/// One effect icon per (agent, skill).
#[derive(Clone, Debug, PartialEq)]
pub struct EffectIcon {
    /// The skill.
    pub skill: SkillId,
    /// The sort group.
    pub group: u32,
    /// `(buff id, source, level)`, ascending by level.
    entries: Vec<(u32, AgentId, i32)>,
    /// The tooltip's rank.
    pub rank: i32,
    /// The longest duration seen.
    pub total: f32,
    elapsed: f32,
    duration: f32,
    next_blink: f32,
    /// The skill image's alpha.
    pub alpha: f32,
    /// The timer runs (a timed buff).
    timed: bool,
    /// Its last pop's number ([`EffectIcon::popped`]).
    popped: u32,
}

impl EffectIcon {
    fn new(skill: SkillId, group: u32) -> Self {
        Self {
            skill,
            group,
            entries: Vec::new(),
            rank: 0,
            total: 0.0,
            elapsed: 0.0,
            duration: 0.0,
            next_blink: 0.0,
            alpha: 1.0,
            timed: false,
            popped: 0,
        }
    }

    /// Adds a buff: the entry by level, the remaining time from the receipt tick, the rank.
    fn add(&mut self, buff: &BuffTarget, now_ms: u32) {
        let at = self.entries.partition_point(|&(_, _, l)| l <= buff.level);
        self.entries
            .insert(at, (buff.buff_id, buff.source, buff.level));
        if buff.duration > 0.0 {
            let secs = f64::from(now_ms.wrapping_sub(buff.tick_ms)) / 1000.0;
            let remaining = f64::from(buff.duration) - secs;
            if remaining > 0.0 {
                #[allow(
                    clippy::cast_possible_truncation,
                    reason = "below the buff's own f32 duration"
                )]
                self.extend(remaining as f32);
            }
        }
        self.rerank();
    }

    fn rerank(&mut self) {
        let rank = self.entries.last().map_or(0, |&(_, _, l)| l);
        self.rank = if rank >= RANK_FLAG {
            rank.saturating_sub(RANK_FLAG)
        } else {
            rank
        };
    }

    /// Restarts the timer at `t`: only ever extends.
    fn extend(&mut self, t: f32) {
        if t <= self.duration - self.elapsed {
            return;
        }
        self.total = self.total.max(t);
        self.elapsed = 0.0;
        self.duration = t;
        self.alpha = 1.0;
        self.next_blink = (t - (BLINK_SHARE * t).clamp(BLINK_MIN, BLINK_MAX)).max(0.0);
        self.timed = true;
    }

    /// Steps the timer: blink before expiry, dim at it.
    fn advance(&mut self, dt: f32) {
        if !self.timed {
            return;
        }
        self.elapsed += dt;
        if self.elapsed > self.duration {
            self.alpha = DIM_ALPHA;
            self.timed = false;
            return;
        }
        if self.elapsed - self.next_blink > 0.0 {
            self.alpha = if self.alpha <= DIM_ALPHA {
                1.0
            } else {
                DIM_ALPHA
            };
            self.next_blink += ((self.duration - self.next_blink) * BLINK_STEP_SHARE)
                .clamp(BLINK_STEP_MIN, BLINK_STEP_MAX);
        }
    }

    /// Each effect under the icon, `(effect id, its
    /// attribute level)`, ascending by level (GWToolbox's Info window lists
    /// `effect_id` and `attribute_level` per effect).
    pub fn effects(&self) -> impl Iterator<Item = (u32, i32)> + '_ {
        self.entries.iter().map(|&(id, _, level)| (id, level))
    }

    /// The number of its last pop, counted over its list: another number is
    /// another pop, and the icon with the highest stands over the others.
    #[must_use]
    pub const fn popped(&self) -> u32 {
        self.popped
    }

    /// Seconds left on the timer, `None` untimed or expired.
    pub fn remaining(&self) -> Option<f32> {
        self.timed.then(|| (self.duration - self.elapsed).max(0.0))
    }

    /// The expiration bar's fill, `remaining / total`; `None` untimed
    /// or run out.
    pub fn bar(&self) -> Option<f32> {
        let rem = self.remaining()?;
        (rem > 0.0 && self.total > 0.0).then(|| (rem / self.total).clamp(0.0, 1.0))
    }

    /// The highest-level entry with a source agent: what a click picks.
    pub fn source(&self) -> Option<AgentId> {
        self.entries
            .iter()
            .rev()
            .map(|&(_, a, _)| a)
            .find(|a| a.0 != 0)
    }
}

/// The effect list over one agent's buffs, icons in display order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EffectList {
    /// The agent.
    pub agent: Option<AgentId>,
    /// The foes killed on this map and those left, for the hard-mode icon
    /// ([`HARD_MODE_SKILL`]).
    pub vanquish: (u32, u32),
    /// What hard mode has to be done on this map, for the same icon.
    pub hard_mode: HardModeTask,
    /// The agent's morale in percent (`156`), `None` at 100: the morale icon
    /// shows while there is one.
    pub morale: Option<u32>,
    /// How many minions the agent controls (`147`): the minion icon shows
    /// while it is not 0.
    pub minions: u32,
    /// Pref `HdUi`: the icons are the HD ones ([`icon_art`]).
    pub hd_ui: bool,
    icons: Vec<EffectIcon>,
    /// How many pops the list has begun.
    pops: u32,
    /// The last pops' numbers of the morale icon and of the minion icon.
    stat_popped: [u32; 2],
}

impl EffectList {
    /// The icons, first to last.
    pub fn icons(&self) -> &[EffectIcon] {
        &self.icons
    }

    /// The agent's `morale` and `minions` as they are now. An icon that was
    /// not there pops; a changed number does not.
    pub fn set_stats(&mut self, morale: Option<u32>, minions: u32) {
        let new = [
            morale.is_some() && self.morale.is_none(),
            minions != 0 && self.minions == 0,
        ];
        for (popped, _) in self.stat_popped.iter_mut().zip(new).filter(|(_, n)| *n) {
            self.pops = self.pops.wrapping_add(1);
            *popped = self.pops;
        }
        self.morale = morale;
        self.minions = minions;
    }

    /// The numbers of the last pops ([`EffectIcon::popped`]) of the morale
    /// icon and of the minion icon.
    #[must_use]
    pub const fn stat_popped(&self) -> [u32; 2] {
        self.stat_popped
    }

    /// The agent set: the list rebuilt from the store, every icon new. The
    /// stats are the caller's to set again ([`Self::set_stats`]).
    pub fn set_agent(
        &mut self,
        agent: Option<AgentId>,
        store: &BuffStore,
        rows: &dyn SkillRows,
        now_ms: u32,
    ) {
        self.agent = agent;
        self.icons.clear();
        self.morale = None;
        self.minions = 0;
        if let Some(a) = agent {
            for buff in store.targets(a) {
                self.add(buff, rows, now_ms);
            }
        }
    }

    /// One change for the list's agent: add, extend, remove.
    pub fn apply(&mut self, change: &BuffChange, rows: &dyn SkillRows, now_ms: u32) {
        let Some(me) = self.agent else {
            return;
        };
        match *change {
            BuffChange::TargetAdded { agent, ref buff } if agent == me => {
                self.add(buff, rows, now_ms);
            }
            BuffChange::TargetExtended {
                agent,
                buff_id,
                level,
                duration,
            } if agent == me => {
                let Some(i) = self.icon_of(buff_id) else {
                    return;
                };
                if let Some(icon) = self.icons.get_mut(i) {
                    if let Some(e) = icon.entries.iter_mut().find(|e| e.0 == buff_id) {
                        e.2 = level;
                    }
                    icon.extend(duration);
                    icon.rerank();
                }
                self.activate(i, false);
            }
            BuffChange::TargetRemoved { agent, buff_id } if agent == me => {
                let Some(i) = self.icon_of(buff_id) else {
                    return;
                };
                let empty = self.icons.get_mut(i).is_some_and(|icon| {
                    icon.entries.retain(|e| e.0 != buff_id);
                    icon.rerank();
                    icon.entries.is_empty()
                });
                if empty {
                    self.icons.remove(i);
                }
            }
            _ => {}
        }
    }

    fn icon_of(&self, buff_id: u32) -> Option<usize> {
        self.icons
            .iter()
            .position(|i| i.entries.iter().any(|e| e.0 == buff_id))
    }

    /// Adds the buff to the skill's icon (created if new), then places the icon.
    fn add(&mut self, buff: &BuffTarget, rows: &dyn SkillRows, now_ms: u32) {
        let known = self.icons.iter().position(|i| i.skill == buff.skill);
        let i = if let Some(i) = known {
            i
        } else {
            let group = if buff.skill == HARD_MODE_SKILL {
                HARD_MODE_GROUP
            } else {
                rows.row(buff.skill)
                    .map_or(OTHER_GROUP, |r| sort_group(r.kind))
            };
            self.icons.push(EffectIcon::new(buff.skill, group));
            self.icons.len().saturating_sub(1)
        };
        if let Some(icon) = self.icons.get_mut(i) {
            icon.add(buff, now_ms);
        }
        self.activate(i, known.is_none());
    }

    /// The icon moves to the end of its sort group. A
    /// `new` one pops, and so does one that moved.
    fn activate(&mut self, i: usize, new: bool) {
        if i >= self.icons.len() {
            return;
        }
        let mut icon = self.icons.remove(i);
        let at = self
            .icons
            .iter()
            .position(|o| o.group > icon.group)
            .unwrap_or(self.icons.len());
        if new || at != i {
            self.pops = self.pops.wrapping_add(1);
            icon.popped = self.pops;
        }
        self.icons.insert(at, icon);
    }

    /// Frame time for every icon's timer.
    pub fn advance(&mut self, dt: f32) {
        for icon in &mut self.icons {
            icon.advance(dt);
        }
    }

    /// Whether any timer runs.
    pub fn animating(&self) -> bool {
        self.icons.iter().any(|i| i.timed)
    }
}

/// The effect list's layout: the icon rects in a `w`×`h` frame, top-down `[x, y, w, h]`, for
/// `count` icons. `anchor` ([`anchor`]) bit 1 fills right-to-left, bit 2 bottom-up (a frame
/// in the screen's lower half); a vertical frame (`w < h`) fills columns.
#[must_use]
pub fn grid(w: f32, h: f32, count: usize, anchor: u32) -> Vec<[f32; 4]> {
    #[allow(
        clippy::manual_clamp,
        reason = "min/max take a NaN size to ICON_SIZE; `clamp` would pass the NaN on"
    )]
    let cell = w.min(h).min(ICON_SIZE).max(1.0);
    let vertical = w < h;
    let along = if vertical { h } else { w };
    let across = if vertical { w } else { h };
    let per_line = (along / cell).trunc().max(1.0);
    let lines = (across / cell).trunc();
    let x0 = if anchor & ANCHOR_RIGHT != 0 {
        w - cell
    } else {
        0.0
    };
    let dx = if anchor & ANCHOR_RIGHT != 0 {
        -cell
    } else {
        cell
    };
    let y0 = if anchor & ANCHOR_LOWER != 0 {
        h - cell
    } else {
        0.0
    };
    let dy = if anchor & ANCHOR_LOWER != 0 {
        -cell
    } else {
        cell
    };
    let mut out = Vec::with_capacity(count);
    let (mut a, mut b) = (0.0_f32, 0.0_f32);
    for _ in 0..count {
        let (px, py) = if vertical {
            (x0 + b * dx, y0 + a * dy)
        } else {
            (x0 + a * dx, y0 + b * dy)
        };
        out.push([px, py, cell, cell]);
        a += 1.0;
        if lines >= 2.0 && a >= per_line {
            a = 0.0;
            b += 1.0;
        }
    }
    out
}

/// `anchor` bit: the frame's centre is in the screen's right half.
pub const ANCHOR_RIGHT: u32 = 1;
/// `anchor` bit: the frame's centre is in the screen's lower half.
pub const ANCHOR_LOWER: u32 = 2;

/// The anchor bits for a frame centred at `centre` (top-down) on a
/// `screen`-sized root.
#[must_use]
pub fn anchor(centre: [f32; 2], screen: [f32; 2]) -> u32 {
    let mut bits = 0;
    if centre[0] >= screen[0] / 2.0 {
        bits |= ANCHOR_RIGHT;
    }
    if centre[1] > screen[1] / 2.0 {
        bits |= ANCHOR_LOWER;
    }
    bits
}

#[cfg(test)]
mod buff_store_tests {
    use super::*;

    /// More than [`MAX_AGENTS`] agents buffed one after another in one
    /// instance all keep their buffs: an agent whose last buff went frees its
    /// place, so agent 1025's buff is kept.
    #[test]
    fn an_agent_whose_buffs_all_went_frees_its_place() {
        let mut store = BuffStore::default();
        for id in (1_u32..).take(MAX_AGENTS + 1) {
            let agent = AgentId(id);
            let skill = SkillId(1);
            let added = store.apply(
                BuffUpdate::TargetAddTimed {
                    agent,
                    skill,
                    level: 0,
                    buff_id: id,
                    duration: 1.0,
                },
                0,
            );
            assert!(added.is_some(), "agent {id}'s buff");
            let source = BuffUpdate::SourceAdd {
                agent,
                target: agent,
                skill,
                buff_id: id,
            };
            assert!(store.apply(source, 0).is_some(), "agent {id}'s upkeep");
            assert!(
                store
                    .apply(BuffUpdate::TargetRemove { agent, buff_id: id }, 0)
                    .is_some()
            );
            assert_eq!(store.sources(agent).len(), 1, "its upkeep stays");
            assert!(
                store
                    .apply(BuffUpdate::SourceRemove { agent, buff_id: id }, 0)
                    .is_some()
            );
        }
        assert!(store.agents.is_empty());
    }
}

#[cfg(test)]
mod vanquish_tests {
    use super::*;

    /// The hard-mode icon's task and tip on each sort of map: a vanquish area,
    /// a mission's outpost of either sort, and any other, a mission's own map
    /// among them.
    ///
    /// Fails when one of a mission's two parts is taken for done, the
    /// normal-mode bits are read, or a mission's own map is given its task.
    #[test]
    fn the_hard_mode_icon_tells_what_is_to_be_done() {
        const FIRST: u32 = 40;
        // Missions 40, 41 and 42: both parts, the primary, the secondary.
        let bits = MissionBits {
            hard_primary: vec![0, 0b011 << 8],
            hard_secondary: vec![0, 0b101 << 8],
            primary: vec![u32::MAX; 2],
            secondary: vec![u32::MAX; 2],
            ..MissionBits::default()
        };
        let on = |mission, kind, world, flags| {
            let md = ZoneMapData {
                world,
                kind,
                flags,
                ..ZoneMapData::default()
            };
            HardModeTask::of(mission, &md, &bits)
        };
        let id = |id| Some(StringKey::Id(id));

        let area = on(FIRST, region_type::EXPLORABLE_ZONE, 0, FLAG_VANQUISHABLE);
        assert!(area.open(3) && !area.open(0));
        assert_eq!(area.tip(12, 3), StringKey::numbered(0xfd70, &[12]));
        assert_eq!(area.tip(15, 0), StringKey::numbered(0xfd6f, &[15]));

        for kind in [
            region_type::MISSION_OUTPOST,
            region_type::COOPERATIVE_MISSION,
        ] {
            for (world, to_do) in [(0, 0xfd6d), (2, 0xfd6c)] {
                let done = on(FIRST, kind, world, 0);
                assert!(!done.open(0), "{done:?}");
                assert_eq!(done.tip(0, 0), id(0xfd6b));
                for half in [41, 42] {
                    let task = on(half, kind, world, 0);
                    assert!(task.open(0), "{half}: {task:?}");
                    assert_eq!(task.tip(0, 0), id(to_do));
                }
            }
        }
        for kind in [region_type::MISSION_AREA, region_type::CITY] {
            let task = on(41, kind, 2, 0);
            assert!(!task.open(9), "{task:?}");
            assert_eq!(task.tip(0, 9), id(0xfd6e));
        }
    }

    /// `"{killed}/{killed + left}"` while foes
    /// are left, none once the area is vanquished (`GetFoesToKill` 0).
    /// Fails on the total as `left` alone, or a label at 0 left.
    #[test]
    fn the_vanquish_counter_reads_killed_over_total() {
        assert_eq!(vanquish_label(37, 38).as_deref(), Some("37/75"));
        assert_eq!(vanquish_label(0, 12).as_deref(), Some("0/12"));
        assert_eq!(vanquish_label(75, 0), None);
        assert_eq!(HARD_MODE_SKILL, SkillId(0x778));
    }
}

#[cfg(test)]
mod pop_tests {
    use super::*;

    /// No skill rows: every icon in one sort group.
    struct NoRows;
    impl SkillRows for NoRows {
        fn row(&self, _: SkillId) -> Option<SkillRow> {
            None
        }
        fn icon_file(&self, _: SkillId, _: bool, _: bool) -> Option<u32> {
            None
        }
    }

    const ME: AgentId = AgentId(5);

    /// Each icon's last pop, in display order.
    fn popped(list: &EffectList) -> Vec<(u32, u32)> {
        let one = |i: &EffectIcon| (i.skill.0, i.popped());
        list.icons().iter().map(one).collect()
    }

    /// Every icon of an agent's first list pops; after that a new one, and one
    /// that a refresh moves to the end of its group. The last of its group
    /// refreshed does not, nor does one that a remove moves.
    ///
    /// Fails on a pop at every refresh, or none for one that moves.
    #[test]
    fn an_icon_pops_when_it_is_new_or_moves_to_the_end() {
        let mut store = BuffStore::default();
        let mut list = EffectList::default();
        let add = |skill| BuffUpdate::TargetAddTimed {
            agent: ME,
            skill: SkillId(skill),
            level: 0,
            buff_id: skill,
            duration: 10.0,
        };
        let extend = |buff_id| BuffUpdate::TargetExtend {
            agent: ME,
            level: 0,
            buff_id,
            duration: 60.0,
        };
        let _ = store.apply(add(1), 0);
        let _ = store.apply(add(2), 0);
        list.set_agent(Some(ME), &store, &NoRows, 0);
        assert_eq!(popped(&list), [(1, 1), (2, 2)]);
        let mut give = |list: &mut EffectList, u| {
            let change = store.apply(u, 0).expect("a change");
            list.apply(&change, &NoRows, 0);
            popped(list)
        };
        assert_eq!(give(&mut list, add(3)), [(1, 1), (2, 2), (3, 3)]);
        assert_eq!(give(&mut list, extend(3)), [(1, 1), (2, 2), (3, 3)]);
        assert_eq!(give(&mut list, extend(1)), [(2, 2), (3, 3), (1, 4)]);
        let remove = BuffUpdate::TargetRemove {
            agent: ME,
            buff_id: 2,
        };
        assert_eq!(give(&mut list, remove), [(3, 3), (1, 4)]);
        list.set_agent(Some(ME), &store, &NoRows, 0);
        let again = popped(&list);
        assert!(again.iter().all(|&(_, n)| n > 4), "all anew: {again:?}");
    }

    /// The morale and the minion icon pop when they appear, not when their
    /// number changes, and again after the agent is set.
    ///
    /// Fails on a pop at every change, or the stats kept by `set_agent`.
    #[test]
    fn a_stat_icon_pops_when_it_appears() {
        let mut list = EffectList::default();
        list.set_stats(Some(85), 0);
        assert_eq!(list.stat_popped(), [1, 0]);
        list.set_stats(Some(70), 3);
        assert_eq!(list.stat_popped(), [1, 2]);
        list.set_stats(None, 4);
        assert_eq!(list.stat_popped(), [1, 2]);
        list.set_stats(Some(110), 4);
        assert_eq!(list.stat_popped(), [3, 2]);
        list.set_agent(Some(ME), &BuffStore::default(), &NoRows, 0);
        list.set_stats(Some(110), 4);
        assert_eq!(list.stat_popped(), [4, 5]);
    }
}
