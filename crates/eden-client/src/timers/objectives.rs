//! GWToolbox's Objective Timer window
//! (`Windows/ObjectiveTimerWindow.cpp`). A set is a list of objectives, each
//! with start and end events (`AddStartEvent` / `AddEndEvent`); an event
//! starts or ends every objective that waits on it, and starting or ending
//! one completes the previous `n` (or all) before it
//! (`starting_completes_n_previous_objectives`, `ObjectiveSet::Event`
//! 1479–1532). The set is done when every objective is (`CheckSetDone`). A
//! set stops, its running objectives failed, on leaving a dungeon for a
//! non-dungeon map or an outpost (`GameSrvTransfer` callback, 319–356).
//! Times are ms since the run's start (`ObjectiveSet`: the Timer widget's
//! start point, else now).
//!
//! **The sets**: the dungeons ([`DUNGEONS`], one objective per level,
//! started by entering the level, the last ended by `108 DungeonReward`);
//! the elite areas in [`elite`] (Domain of Anguish, Urgoz's Warren, the
//! Deep, the Fissure of Woe, the Underworld, the Tomb of the Primeval
//! Kings).
//!
//! **The events** ([`Event`]) and the client messages Eden reads them from
//! (canonical opcodes; the build's wire numbers come from
//! `eden_network::game::build`): `94 CommFinalize` from the system or a slot
//! (`MessageServer`; the accumulated chat text), `158 NotifyDialogue`
//! (`DisplayDialogue`; its line), the map entered (`InstanceLoadInfo`), `270
//! PropAnimation` type 16 / 3 at stage 2 in an explorable (`DoorOpen` /
//! `DoorClose`, `ManipulateMapObject`), `189 QuestGoalUpdate`
//! (`ObjectiveUpdateName` → `ObjectiveStarted`), `188 QuestGoalComplete`
//! (`ObjectiveDone`), `47 UpdateTeamToken` with the agent's model
//! (`AgentUpdateAllegiance`), `431 TextData` starting `0x8101`
//! (`DoACompleteZone`, its second unit), `384 ClockStart`
//! (`GAME_SMSG_INSTANCE_COUNTDOWN` → `CountdownStart`) and `108
//! DungeonReward`.
//!
//! **Not ported**: the Forsaken Tunnels set (its level
//! ids differ between the two GWCA copies, 880–882 vs 881–882); `PartyDefeated`
//! stops; the runs file (`SaveRuns` / `LoadRuns`) and past runs; the
//! current-run window; the websocket; the objective's click (a team-chat line).
//!
//! Source: transcribed from GWToolbox++ `ObjectiveTimerWindow.cpp` and GWCA
//! `Constants/Maps.h` (`origin/dev` `090f4ef59`).

use std::time::Instant;

use crate::eden_text::{EdenText, template};
use crate::ui_strings::Language;

pub mod elite;
// A finished run as kept on disk (draft).
pub mod record;

/// `AddObjectiveSet`'s dungeon table: each dungeon's levels, first level
/// first (GWCA `MapID`s; GWToolbox's own list, its Cathedral of Flames third
/// level — Catacombs of Kathandrax 3 — kept as written).
pub const DUNGEONS: [&[u32]; 18] = [
    &[576],                     // Ooze Pit
    &[704],                     // Fronis Irontoe's Lair
    &[701],                     // Secret Lair of the Snowmen
    &[628, 629],                // Sepulchre of Dragrimmar
    &[615, 616],                // Bogroot Growths
    &[584, 585],                // Arachni's Haunt
    &[570, 571, 676],           // Catacombs of Kathandrax
    &[573, 574, 575],           // Rragar's Menagerie
    &[560, 567, 676],           // Cathedral of Flames (as GWToolbox lists it)
    &[635, 636, 637],           // Darkrime Delves
    &[617, 618, 619],           // Raven's Point
    &[604, 605, 606],           // Vloxen Excavations
    &[612, 613, 614],           // Bloodstone Caves
    &[581, 582, 583],           // Shards of Orr
    &[578, 579, 580],           // Oola's Lab
    &[607, 608, 609],           // Heart of the Shiverpeaks
    &[630, 631, 632, 633, 634], // Frostmaw's Burrows
    &[623],                     // Slaver's Exile level 5
];

/// The dungeon whose first level is `mission`.
#[must_use]
pub fn dungeon(mission: u32) -> Option<&'static [u32]> {
    DUNGEONS
        .iter()
        .copied()
        .find(|levels| levels.first() == Some(&mission))
}

/// Whether `mission` is a level of one of [`DUNGEONS`].
#[must_use]
pub fn is_level(mission: u32) -> bool {
    DUNGEONS.iter().any(|levels| levels.contains(&mission))
}

/// `32 Create`'s model id tag of an NPC (`0x2000_0000 | npc`).
const NPC_MODEL_TAG: u32 = 0x2000_0000;
/// The tag's bits.
const MODEL_TAG_MASK: u32 = 0xF000_0000;

/// An NPC's `player_number` from its tagged model id (Assumed: GWCA's
/// `AgentLiving::player_number` holds the NPC's model id, which `32 Create`
/// sends tagged); `None` for a player or another kind.
#[must_use]
pub const fn npc_model(tagged: u32) -> Option<u32> {
    if tagged & MODEL_TAG_MASK == NPC_MODEL_TAG {
        Some(tagged & !MODEL_TAG_MASK)
    } else {
        None
    }
}

/// `EventType` with its ids, as a client message raises it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event<'a> {
    /// `MessageServer`: the chat message's coded text.
    ServerMessage(&'a [u16]),
    /// `DisplayDialogue`: the line's coded text.
    DisplayDialogue(&'a [u16]),
    /// `InstanceLoadInfo`: the map entered.
    InstanceLoadInfo(u32),
    /// `DoorOpen`: the map object.
    DoorOpen(u32),
    /// `DoorClose`: the map object.
    DoorClose(u32),
    /// `ObjectiveStarted`: the goal id (`189 QuestGoalUpdate`).
    ObjectiveStarted(u32),
    /// `ObjectiveDone`: the goal id (`188 QuestGoalComplete`).
    ObjectiveDone(u32),
    /// `AgentUpdateAllegiance`: the agent's model (`player_number`) and its
    /// new team token (`allegiance_bits`).
    AgentUpdateAllegiance {
        /// The model.
        model: u32,
        /// The token.
        bits: u32,
    },
    /// `DoACompleteZone`: the message's second unit.
    DoACompleteZone(u32),
    /// `CountdownStart`: the current map.
    CountdownStart(u32),
    /// `DungeonReward`.
    DungeonReward,
}

/// What an objective waits on (`Objective::Event`): an [`Event`] kind and
/// its ids. A text trigger's units are compared up to its length (GWToolbox's
/// `count`), a `0` unit matching any.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trigger {
    /// `MessageServer` with these leading units.
    ServerMessage(&'static [u16]),
    /// `DisplayDialogue` with these leading units.
    DisplayDialogue(&'static [u16]),
    /// `InstanceLoadInfo` of this map.
    InstanceLoadInfo(u32),
    /// `DoorOpen` of this object.
    DoorOpen(u32),
    /// `DoorClose` of this object.
    DoorClose(u32),
    /// `ObjectiveStarted` of this goal.
    ObjectiveStarted(u32),
    /// `ObjectiveDone` of this goal.
    ObjectiveDone(u32),
    /// `AgentUpdateAllegiance` of this model to this token.
    AgentUpdateAllegiance {
        /// The model.
        model: u32,
        /// The token.
        bits: u32,
    },
    /// `DoACompleteZone` of this zone.
    DoACompleteZone(u32),
    /// `CountdownStart` on this map.
    CountdownStart(u32),
    /// `DungeonReward`.
    DungeonReward,
}

/// An id event's kind and `(id1, id2)`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Map,
    DoorOpen,
    DoorClose,
    ObjectiveStarted,
    ObjectiveDone,
    Allegiance,
    DoAZone,
    Countdown,
    Reward,
}

impl Event<'_> {
    fn ids(&self) -> Option<(Kind, u32, u32)> {
        Some(match *self {
            Self::ServerMessage(_) | Self::DisplayDialogue(_) => return None,
            Self::InstanceLoadInfo(m) => (Kind::Map, m, 0),
            Self::DoorOpen(o) => (Kind::DoorOpen, o, 0),
            Self::DoorClose(o) => (Kind::DoorClose, o, 0),
            Self::ObjectiveStarted(o) => (Kind::ObjectiveStarted, o, 0),
            Self::ObjectiveDone(o) => (Kind::ObjectiveDone, o, 0),
            Self::AgentUpdateAllegiance { model, bits } => (Kind::Allegiance, model, bits),
            Self::DoACompleteZone(z) => (Kind::DoAZone, z, 0),
            Self::CountdownStart(m) => (Kind::Countdown, m, 0),
            Self::DungeonReward => (Kind::Reward, 0, 0),
        })
    }
}

impl Trigger {
    fn ids(&self) -> Option<(Kind, u32, u32)> {
        Event::from(*self).ids()
    }

    /// `ObjectiveSet::Event`'s `Match`: a text trigger compares the units both
    /// have (the message up to its terminator), a `0` of the trigger's
    /// matching any; an id trigger matches unless the event names a different
    /// non-zero id.
    #[must_use]
    pub fn matches(&self, event: &Event<'_>) -> bool {
        match (self, event) {
            (Self::ServerMessage(want), Event::ServerMessage(got))
            | (Self::DisplayDialogue(want), Event::DisplayDialogue(got)) => {
                let len = got.iter().position(|&u| u == 0).unwrap_or(got.len());
                want.iter()
                    .zip(got.iter().take(len))
                    .all(|(&w, &g)| w == 0 || w == g)
            }
            _ => match (self.ids(), event.ids()) {
                (Some((want, w1, w2)), Some((got, g1, g2))) => {
                    want == got && (g1 == 0 || g1 == w1) && (g2 == 0 || g2 == w2)
                }
                _ => false,
            },
        }
    }
}

impl From<Trigger> for Event<'static> {
    fn from(t: Trigger) -> Self {
        match t {
            Trigger::ServerMessage(u) => Self::ServerMessage(u),
            Trigger::DisplayDialogue(u) => Self::DisplayDialogue(u),
            Trigger::InstanceLoadInfo(m) => Self::InstanceLoadInfo(m),
            Trigger::DoorOpen(o) => Self::DoorOpen(o),
            Trigger::DoorClose(o) => Self::DoorClose(o),
            Trigger::ObjectiveStarted(o) => Self::ObjectiveStarted(o),
            Trigger::ObjectiveDone(o) => Self::ObjectiveDone(o),
            Trigger::AgentUpdateAllegiance { model, bits } => {
                Self::AgentUpdateAllegiance { model, bits }
            }
            Trigger::DoACompleteZone(z) => Self::DoACompleteZone(z),
            Trigger::CountdownStart(m) => Self::CountdownStart(m),
            Trigger::DungeonReward => Self::DungeonReward,
        }
    }
}

/// `Objective::Status`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// Not yet started.
    NotStarted,
    /// Running.
    Started,
    /// Done.
    Completed,
    /// Stopped while running.
    Failed,
}

/// An objective's label (`Objective::name`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Name {
    /// A dungeon's level, 0-based; shown `"Level %d"` from 1, as GWToolbox
    /// prints `i + 1` (`EdenText::ObjectiveLevel`).
    Level(u32),
    /// GWToolbox's own English label (not translated: GWToolbox has no
    /// translations of them).
    Label(&'static str),
}

/// `starting_completes_n_previous_objectives`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Completes {
    /// The `n` objectives before it (`0`: none; more than its index: none,
    /// as GWToolbox's unsigned subtraction wraps).
    Previous(usize),
    /// Every objective before it (`-1`, `AddObjectiveAfterAll`).
    All,
}

/// One objective.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Objective {
    /// Its label.
    pub name: Name,
    /// `indent`: a detailed objective's depth under its area.
    pub indent: u8,
    /// Ms since the run's start it started, if it did.
    pub start: Option<u32>,
    /// Ms since the run's start it ended, if it did.
    pub done: Option<u32>,
    /// Its state.
    pub status: Status,
    completes: Completes,
    start_events: Vec<Trigger>,
    end_events: Vec<Trigger>,
    /// `children`: indices of the objectives its completion completes.
    children: Vec<usize>,
}

impl Objective {
    /// `new Objective(name)`.
    #[must_use]
    pub const fn new(name: Name) -> Self {
        Self {
            name,
            indent: 0,
            start: None,
            done: None,
            status: Status::NotStarted,
            completes: Completes::Previous(0),
            start_events: Vec::new(),
            end_events: Vec::new(),
            children: Vec::new(),
        }
    }

    /// `AddStartEvent`.
    #[must_use]
    pub fn on_start(mut self, t: Trigger) -> Self {
        self.start_events.push(t);
        self
    }

    /// `AddEndEvent`.
    #[must_use]
    pub fn on_end(mut self, t: Trigger) -> Self {
        self.end_events.push(t);
        self
    }

    /// `IsStarted`: started or done.
    #[must_use]
    pub const fn is_started(&self) -> bool {
        self.done.is_some() || self.start.is_some()
    }

    /// `IsDone`.
    #[must_use]
    pub const fn is_done(&self) -> bool {
        self.done.is_some()
    }
}

/// One run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObjectiveSet {
    /// The map the set was made for (a dungeon's first level).
    pub mission: u32,
    /// `run_start_time_point`.
    pub run_start: Instant,
    /// The objectives.
    pub objectives: Vec<Objective>,
    /// Still timing.
    pub active: bool,
    /// Stopped with an objective running.
    pub failed: bool,
    /// The run's length once it ended.
    pub duration: Option<u32>,
}

fn since(start: Instant, now: Instant) -> u32 {
    u32::try_from(now.saturating_duration_since(start).as_millis()).unwrap_or(u32::MAX)
}

impl ObjectiveSet {
    /// An empty set (`new ObjectiveSet`).
    #[must_use]
    pub const fn new(mission: u32, run_start: Instant) -> Self {
        Self {
            mission,
            run_start,
            objectives: Vec::new(),
            active: true,
            failed: false,
            duration: None,
        }
    }

    /// `AddObjective(obj, n)`: its index.
    pub fn add(&mut self, mut objective: Objective, completes: Completes) -> usize {
        objective.completes = completes;
        self.objectives.push(objective);
        self.objectives.len().saturating_sub(1)
    }

    /// `AddObjectiveAfterAll`.
    pub fn add_after_all(&mut self, objective: Objective) -> usize {
        self.add(objective, Completes::All)
    }

    /// `AddQuestObjective(name, id)`: started by the goal's
    /// `ObjectiveStarted`, ended by its `ObjectiveDone`.
    pub fn add_quest(&mut self, name: &'static str, id: u32) -> usize {
        self.add(
            Objective::new(Name::Label(name))
                .on_start(Trigger::ObjectiveStarted(id))
                .on_end(Trigger::ObjectiveDone(id)),
            Completes::Previous(0),
        )
    }

    /// `parent->AddChild(child)`: the child one deeper, done with its parent.
    pub fn add_child(&mut self, parent: usize, child: usize) {
        let depth = self.objectives.get(parent).map_or(0, |p| p.indent);
        if let Some(c) = self.objectives.get_mut(child) {
            c.indent = depth.saturating_add(1);
        }
        if let Some(p) = self.objectives.get_mut(parent) {
            p.children.push(child);
        }
    }

    /// `Objective::SetStarted` at `now`.
    pub fn set_started(&mut self, i: usize, now: Instant) {
        let at = since(self.run_start, now);
        if let Some(o) = self.objectives.get_mut(i)
            && !o.is_started()
        {
            o.start = Some(at);
            o.status = Status::Started;
        }
    }

    /// `Objective::SetDone` at `now`: and its children.
    pub fn set_done(&mut self, i: usize, now: Instant) {
        let at = since(self.run_start, now);
        let mut todo = vec![i];
        while let Some(i) = todo.pop() {
            let Some(o) = self.objectives.get_mut(i) else {
                continue;
            };
            if o.status == Status::Completed {
                continue;
            }
            o.done.get_or_insert(at);
            o.status = Status::Completed;
            todo.extend(o.children.iter().copied());
        }
    }

    /// The objectives starting or ending `i` completes.
    fn complete_before(&mut self, i: usize, now: Instant) {
        let from = match self.objectives.get(i).map(|o| o.completes) {
            Some(Completes::All) => Some(0),
            Some(Completes::Previous(n)) => i.checked_sub(n),
            None => None,
        };
        for j in from.unwrap_or(i)..i {
            if self.objectives.get(j).is_some_and(|o| !o.is_done()) {
                self.set_done(j, now);
            }
        }
    }

    /// `ObjectiveSet::Event`: every objective not done starts on one of its
    /// start events and ends on one of its end events. Returns whether the
    /// set just completed (`CheckSetDone`).
    pub fn event(&mut self, event: &Event<'_>, now: Instant) -> bool {
        if !self.active {
            return false;
        }
        let mut ended = false;
        for i in 0..self.objectives.len() {
            let Some(o) = self.objectives.get(i) else {
                continue;
            };
            if o.is_done() {
                continue;
            }
            if !o.is_started() && o.start_events.iter().any(|t| t.matches(event)) {
                self.set_started(i, now);
                self.complete_before(i, now);
            }
            let ends = self
                .objectives
                .get(i)
                .is_some_and(|o| o.end_events.iter().any(|t| t.matches(event)));
            if ends {
                self.set_done(i, now);
                self.complete_before(i, now);
                ended = true;
            }
        }
        ended && self.check_done(now)
    }

    /// `CheckSetDone`: every objective done ends the set, its length the
    /// later of now and the last end. Returns whether it ended.
    pub fn check_done(&mut self, now: Instant) -> bool {
        if !self.active || self.objectives.iter().any(|o| o.done.is_none()) {
            return false;
        }
        let last = self.objectives.iter().filter_map(|o| o.done).max();
        self.duration = Some(since(self.run_start, now).max(last.unwrap_or(0)));
        self.active = false;
        true
    }

    /// `AddDungeonObjectiveSet`: one level per map, each starting on its map
    /// and completing every level before it, the first already started, the
    /// last ended by `DungeonReward`.
    #[must_use]
    pub fn dungeon(mission: u32, run_start: Instant, now: Instant) -> Option<Self> {
        let levels = dungeon(mission)?;
        let mut set = Self::new(mission, run_start);
        for (i, &map) in levels.iter().enumerate() {
            let n = u32::try_from(i).unwrap_or(u32::MAX);
            set.add_after_all(
                Objective::new(Name::Level(n)).on_start(Trigger::InstanceLoadInfo(map)),
            );
        }
        set.set_started(0, now);
        if let Some(last) = set.objectives.last_mut() {
            last.end_events.push(Trigger::DungeonReward);
        }
        Some(set)
    }

    /// `InstanceLoadInfo(map)`.
    pub fn on_map(&mut self, map: u32, now: Instant) {
        self.event(&Event::InstanceLoadInfo(map), now);
    }

    /// `108 DungeonReward`: the event, then the last objective ends and the
    /// set is checked. Returns whether the set just completed.
    pub fn on_reward(&mut self, now: Instant) -> bool {
        if self.event(&Event::DungeonReward, now) {
            return true;
        }
        if !self.active {
            return false;
        }
        if let Some(last) = self.objectives.len().checked_sub(1) {
            self.set_done(last, now);
        }
        self.check_done(now)
    }

    /// `StopObjectives`: a running (or failed) objective fails.
    pub fn stop(&mut self, now: Instant) {
        if !self.active {
            return;
        }
        self.duration = Some(since(self.run_start, now));
        self.active = false;
        for o in &mut self.objectives {
            if matches!(o.status, Status::Started | Status::Failed) {
                o.status = Status::Failed;
                self.failed = true;
            }
        }
    }

    /// `GetDuration`: the run so far, or its length once ended.
    #[must_use]
    pub fn elapsed(&self, now: Instant) -> u32 {
        self.duration.unwrap_or_else(|| since(self.run_start, now))
    }
}

/// `Objective::GetDuration`: running, since its start; done, done − start.
#[must_use]
pub fn duration(o: &Objective, set: &ObjectiveSet, now: Instant) -> Option<u32> {
    let start = o.start?;
    match o.status {
        Status::Started => Some(since(set.run_start, now).saturating_sub(start)),
        Status::Completed | Status::Failed => o.done.map(|d| d.saturating_sub(start)),
        Status::NotStarted => None,
    }
}

/// The client's short month names, "Jan" to "Dec", by string id.
pub const MONTH_NAMES: core::ops::RangeInclusive<u32> = 1618..=1629;

/// `month`'s (1 = January) name out of `months`, the names of
/// [`MONTH_NAMES`]; an empty or missing one in English.
#[must_use]
pub fn month_name(months: &[String], month: u32) -> &str {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let at = usize::try_from(month.saturating_sub(1)).unwrap_or_default();
    months
        .get(at)
        .map(String::as_str)
        .filter(|n| !n.is_empty())
        .or_else(|| MONTHS.get(at).copied())
        .unwrap_or_default()
}

/// `ObjectiveSet::GetStartTimeStr`
/// (`e5189c58c` 1792–1810): the run's local start `HH:MM`, after `Mon dd, `
/// on another day than `now`, in `language`'s order. `start` and `now` are
/// UTC `FILETIME`s, `offset` the zone's seconds east of UTC; `months` the
/// names of [`MONTH_NAMES`], an empty or missing one in English.
#[must_use]
pub fn start_text(
    start: u64,
    now: u64,
    offset: i64,
    months: &[String],
    language: Language,
) -> String {
    use crate::qol::clock::{local_filetime, time_of_day};
    /// 100 ns ticks a day and a second.
    const TICKS_PER_DAY: u64 = 864_000_000_000;
    const TICKS_PER_SECOND: u64 = 10_000_000;
    /// 1601-01-01 to 2001-01-01 (`auto_tourn::ymd`'s epoch), ticks.
    const TICKS_TO_2001: u64 = 126_227_808_000_000_000;
    let (start, now) = (local_filetime(start, offset), local_filetime(now, offset));
    let (h, m, _) = time_of_day(start);
    let day = |t: u64| t.checked_div(TICKS_PER_DAY).unwrap_or(0);
    let time = format!("{h:02}:{m:02}");
    if day(start) != day(now) {
        let seconds = start
            .saturating_sub(TICKS_TO_2001)
            .checked_div(TICKS_PER_SECOND)
            .unwrap_or(0);
        let (_, month, d) = crate::auto_tourn::ymd(u32::try_from(seconds).unwrap_or(u32::MAX));
        return template(EdenText::ObjectiveStartDay, language)
            .replace("%num1%", &format!("{d:02}"))
            .replace("%str1%", month_name(months, month))
            .replace("%str2%", &time);
    }
    time
}

/// `PrintTime`: `mm:ss[.d]`, `--:--` unknown.
#[must_use]
pub fn print_time(ms: Option<u32>, decimal: bool) -> String {
    let Some(ms) = ms else {
        return "--:--".to_owned();
    };
    let sec = ms.checked_div(1000).unwrap_or(0);
    let (m, s) = (
        sec.checked_div(60).unwrap_or(0),
        sec.checked_rem(60).unwrap_or(0),
    );
    if decimal {
        let tenth = ms
            .checked_div(100)
            .and_then(|t| t.checked_rem(10))
            .unwrap_or(0);
        format!("{m:02}:{s:02}.{tenth}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

#[cfg(test)]
mod tests;
