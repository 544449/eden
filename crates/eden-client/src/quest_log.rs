//! The quest log's store and rules:
//! The quests sorted by id, the active quest, the grouping, the row click and
//! the abandon button. A pure model; the window (`eden_ui::game::quest_log`)
//! draws what it returns.
//!
//! | Here | Client |
//! |---|---|
//! | [`QuestLog::apply`] | `73` find-or-insert, `log_state` on insert only, **active = id**; `80` always overwrites `log_state`, marker none, active unchanged; `76` `\|= 1`; `77` `\|= 2`; `81` marker; `82`/`74` remove (active → 0); `83` marker and **active = id**; `84` objectives only once `log_state & 1` |
//! | [`QuestLog::click`] | a quest ≠ active → active set first, `CtoS 20 {id, needMarker}`; the mission row → active `0xFFFF_FFFF`, `CtoS 19`; the active quest → nothing |
//! | [`group`] | the mission or `0x10` first, then `0x20`, then `0x40` by location, then by location |
//! | [`abandon_button`] | hidden for the mission, none and `0x10`; disabled with tip `0x120db` for `0x08`; else enabled — **in explorables too** |
//! | [`QuestLog::needs_description`] | a displayed quest without `log_state & 1` pulls `CtoS 18` |
//! | [`heading`], [`row_name`] | the group headings `0x463` / `0x464` / `0x11678` / `0x465` and the earned row `0x461` |
//! | [`given_by`], [`description`] | `0x467` / `0x466`, the description or the encoding `(1)` |
//! | [`parse_status`] | the status text with the tokens `{s}` / `{sc}` |
//! | [`task`] | which text and picture the tracker shows |

use crate::mission_hud::Goal;

/// An encoded string as the wire has it.
pub type Coded = Vec<u16>;

/// [`Quest::log_state`] bits.
pub mod log_state {
    /// The description arrived (client-owned).
    pub const DESCRIBED: u32 = 0x1;
    /// Earned (the row name wrapped in `0x461`).
    pub const EARNED: u32 = 0x2;
    /// Abandon disabled with tip `0x120db`.
    pub const NO_ABANDON: u32 = 0x8;
    /// The mission group; the abandon button hidden.
    pub const MISSION: u32 = 0x10;
    /// Group 1 (`0x464`).
    pub const PRIMARY: u32 = 0x20;
    /// Group 2 (`0x11678`, by location).
    pub const AREA: u32 = 0x40;
}

/// The quest log's strings.
pub mod text {
    /// The window title.
    pub const TITLE: u32 = 0x45c;
    /// "Abandon Quest".
    pub const ABANDON: u32 = 0x45d;
    /// The confirm dialog's body.
    pub const CONFIRM: u32 = 0x45e;
    /// The confirm dialog's two buttons, confirm first.
    pub const CONFIRM_BUTTONS: [u32; 2] = [0x17, 0x18];
    /// Group 1's heading.
    pub const PRIMARY_HEADING: u32 = 0x464;
    /// The `0x08` tooltip.
    pub const NO_ABANDON_TIP: u32 = 0x120db;
    /// "Mission Goals" (the mission row's label; the heading's stand-in
    /// while the map's name is unknown).
    pub const MISSION_GOALS: u32 = 0x2dd;
    /// Group 0's heading: the encoding `(0x463, 10, encode(map name id))`.
    pub const MISSION_HEADING: u32 = 0x463;
    /// Group 2's heading: the encoding `(0x11678, 10, location)`.
    pub const AREA_HEADING: u32 = 0x11678;
    /// Group 3's heading: the encoding `(0x465, 10, location)`.
    pub const LOCATION_HEADING: u32 = 0x465;
    /// An earned quest's row name: the encoding `(0x461, 10, name)`.
    pub const EARNED_NAME: u32 = 0x461;
    /// The "given by" line with both: the encoding `(0x467, 10, npc, 0xb, map)`.
    pub const GIVEN_BY_BOTH: u32 = 0x467;
    /// With one: the encoding `(0x466, 10, map or npc)`.
    pub const GIVEN_BY_ONE: u32 = 0x466;
    /// The empty description's stand-in (the encoding `(1)`).
    pub const NO_TEXT: u32 = 1;
    /// The task tracker's quest line: `encode(0x136e8, 10, name, 0xb,
    /// encode(1))`.
    pub const TASK_QUEST: u32 = 0x136e8;
    /// A further step behind the text so far: `encode(0x136e9, 10, text,
    /// 0xb, step)`.
    pub const TASK_STEP: u32 = 0x136e9;
}

/// The encoding `(template, 10, a[, 0xb, b…])`: each of `strs` a nested coded
/// string in slots `%str1%`.. in order, terminated. The result is unchecked;
/// the string service validates it.
#[must_use]
pub fn wrap(template: u32, strs: &[&[u16]]) -> Coded {
    use eden_text::{TERM_FINAL, TERM_INTERMEDIATE, encode_u32};
    let mut out = encode_u32(template);
    for (slot, s) in (0u16..).zip(strs) {
        let inner = match s.split_last() {
            Some((&TERM_FINAL, rest)) => rest,
            _ => s,
        };
        out.push(eden_text::PARAM_SEGMENT_FIRST.saturating_add(slot));
        out.extend_from_slice(inner);
        out.push(TERM_INTERMEDIATE);
    }
    out.push(TERM_FINAL);
    out
}

/// The encoding `(id)`, terminated.
#[must_use]
pub fn plain(id: u32) -> Coded {
    let mut out = eden_text::encode_u32(id);
    out.push(eden_text::TERM_FINAL);
    out
}

/// A group's heading: the mission group names the current map (`map_name`: its
/// `name_id`), `None` while it is unknown; group 1 `0x464`; the location groups
/// wrap the record's location.
#[must_use]
pub fn heading(key: &GroupKey, map_name: Option<u32>) -> Option<Coded> {
    match key {
        GroupKey::Mission => map_name.map(|id| wrap(text::MISSION_HEADING, &[&plain(id)])),
        GroupKey::Primary => Some(plain(text::PRIMARY_HEADING)),
        GroupKey::Area(loc) => Some(wrap(text::AREA_HEADING, &[loc])),
        GroupKey::Location(loc) => Some(wrap(text::LOCATION_HEADING, &[loc])),
    }
}

/// A row's text: the name, wrapped in `0x461` once earned.
#[must_use]
pub fn row_name(q: &Quest) -> Coded {
    if q.log_state & log_state::EARNED != 0 {
        wrap(text::EARNED_NAME, &[&q.name])
    } else {
        q.name.clone()
    }
}

/// The summary's "given by" line: `map_name` is `map_from`'s `name_id` (`None`
/// for the "no map" sentinel or an unknown row).
#[must_use]
pub fn given_by(q: &Quest, map_name: Option<u32>) -> Option<Coded> {
    let map = map_name.map(plain);
    let npc = (!q.npc.is_empty()).then_some(q.npc.as_slice());
    match (npc, map.as_deref()) {
        (Some(npc), Some(map)) => Some(wrap(text::GIVEN_BY_BOTH, &[npc, map])),
        (None, Some(one)) | (Some(one), None) => Some(wrap(text::GIVEN_BY_ONE, &[one])),
        (None, None) => None,
    }
}

/// The summary's description: the record's, else the encoding `(1)`.
#[must_use]
pub fn description(q: &Quest) -> Coded {
    if q.description.is_empty() {
        plain(text::NO_TEXT)
    } else {
        q.description.clone()
    }
}

/// The task tracker's quest line.
#[must_use]
pub fn task_line(q: &Quest) -> Coded {
    wrap(text::TASK_QUEST, &[&q.name, &plain(text::NO_TEXT)])
}

/// The most steps or goals a task's text takes.
pub const TASK_STEPS_MAX: usize = 3;
/// A quest's picture while no open step is shown, or when its map has none.
pub const TASK_PICTURE: u32 = 0x2_8283;

/// What the task tracker shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskText {
    /// The name and, for a mission, its open goals: one paragraph.
    pub text: Coded,
    /// A quest's status, whose open steps follow the text; empty without.
    pub status: Coded,
    /// The picture's file without an open step, and with one; 0 is none.
    pub pictures: [u32; 2],
}

/// The tracker's one task: a mission with goals shows its open ones and never
/// the quest, nothing once all are done; without goals the active quest. `here`
/// is the current map, `map` a map's name string and picture file.
#[must_use]
pub fn task(
    active: Option<&Quest>,
    goals: &[Goal],
    here: Option<u32>,
    map: impl Fn(u32) -> (Option<u32>, u32),
) -> Option<TaskText> {
    if goals.is_empty() {
        let quest = active?;
        let picture = match map(u32::from(quest.map_from)).1 {
            0 => TASK_PICTURE,
            file => file,
        };
        return Some(TaskText {
            text: task_line(quest),
            status: quest.objectives.clone(),
            pictures: [TASK_PICTURE, picture],
        });
    }
    let (name, picture) = map(here?);
    let name = plain(name?);
    let text = goals
        .iter()
        .filter(|goal| !goal.done())
        .take(TASK_STEPS_MAX)
        .fold(None, |text: Option<Coded>, goal| {
            Some(match text {
                None => wrap(text::TASK_QUEST, &[&name, &goal.text]),
                Some(text) => wrap(text::TASK_STEP, &[&text, &goal.text]),
            })
        })?;
    Some(TaskText {
        text,
        status: Vec::new(),
        pictures: [picture; 2],
    })
}

/// The status tokens: `{s}` id 0, `{sc}` id 1 (done).
pub const STEP_TOKENS: [&str; 2] = ["{s}", "{sc}"];

/// One step of a decoded status text: `text[start..end]`, **its token prefix
/// included**, and whether it is done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Step {
    /// The first char.
    pub start: usize,
    /// One past the last.
    pub end: usize,
    /// Prefixed `{sc}`.
    pub done: bool,
    /// The known token's length at `start` (0 for none).
    pub token: usize,
}

/// The status steps of decoded text: a step runs from the cursor to the next
/// `{` **after** its first char (so every step takes at least one char and
/// `"{{{"` ends); a step prefixed `{sc}` is done; an unknown `{…}` prefix stays
/// in the step, open. At most `text.len` steps; no allocation past the result.
#[must_use]
pub fn parse_status(text: &[char]) -> Vec<Step> {
    let mut steps = Vec::new();
    let mut cursor = 0;
    while cursor < text.len() {
        let rest = text.get(cursor..).unwrap_or_default();
        let token = STEP_TOKENS.iter().enumerate().find_map(|(id, t)| {
            let n = t.chars().count();
            rest.iter()
                .take(n)
                .copied()
                .eq(t.chars())
                .then_some((id, n))
        });
        let next = rest
            .iter()
            .skip(1)
            .position(|&c| c == '{')
            .map_or(text.len(), |p| cursor.saturating_add(1).saturating_add(p));
        steps.push(Step {
            start: cursor,
            end: next,
            done: token.is_some_and(|(id, _)| id == 1),
            token: token.map_or(0, |(_, n)| n),
        });
        cursor = next;
    }
    steps
}

/// The "none" marker coordinate.
pub const NO_MARKER: f32 = f32::INFINITY;
/// Active = none after a deselect.
pub const DESELECTED: u32 = 0xFFFF_FFFF;

/// One quest in the log.
#[derive(Clone, Debug, PartialEq)]
pub struct Quest {
    /// The id (sort key).
    pub id: u32,
    /// The state bits ([`log_state`]).
    pub log_state: u32,
    /// The group key.
    pub location: Coded,
    /// The row text.
    pub name: Coded,
    /// Who gave it.
    pub npc: Coded,
    /// The map it came from.
    pub map_from: u16,
    /// The marker `(x, y)`; `(+INF, +INF)` none.
    pub marker: [f32; 2],
    /// The map it leads to.
    pub map_to: u16,
    /// The description.
    pub description: Coded,
    /// The status text.
    pub objectives: Coded,
}

impl Quest {
    fn new(id: u32) -> Self {
        Self {
            id,
            log_state: 0,
            location: Vec::new(),
            name: Vec::new(),
            npc: Vec::new(),
            map_from: 0,
            marker: [NO_MARKER, NO_MARKER],
            map_to: 0,
            description: Vec::new(),
            objectives: Vec::new(),
        }
    }

    /// The marker is `(+INF, +INF)`.
    #[must_use]
    pub fn needs_marker(&self) -> bool {
        self.marker == [NO_MARKER, NO_MARKER]
    }
}

/// One store update (the wire's, as numbers and coded strings).
#[derive(Clone, Debug, PartialEq)]
pub enum QuestUpdate {
    /// `73` / `80`: `select` is `73`'s side effect.
    Add {
        /// The record's listed fields.
        quest: Box<Quest>,
        /// `73` (sets active, keeps `log_state` of a present record) vs `80`.
        accepted: bool,
    },
    /// `74` / `82`.
    Remove {
        /// The quest.
        id: u32,
    },
    /// `76`.
    Desc {
        /// The quest.
        id: u32,
        /// The description.
        description: Coded,
        /// The status.
        objectives: Coded,
    },
    /// `77` (`earned`), `81`, `83` (`select`).
    Marker {
        /// The quest.
        id: u32,
        /// `(x, y)`.
        marker: [f32; 2],
        /// The map it leads to.
        map_to: u16,
        /// `77`.
        earned: bool,
        /// `83`.
        select: bool,
    },
    /// `84`.
    Status {
        /// The quest.
        id: u32,
        /// The status.
        objectives: Coded,
    },
}

/// What a row click asks the server.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuestCommand {
    /// `CtoS 20`.
    Select {
        /// The quest.
        quest: u32,
        /// The record's marker is none.
        need_marker: bool,
    },
    /// `CtoS 19`.
    Deselect,
    /// `CtoS 18`.
    Describe {
        /// The quest.
        quest: u32,
    },
    /// `CtoS 17`, the confirmed abandon.
    Abort {
        /// The quest.
        quest: u32,
    },
}

impl QuestCommand {
    /// The order on the item path (`CtoS 17`–`20`).
    #[must_use]
    pub fn item_order(self) -> crate::inventory::ItemOrder {
        use crate::inventory::ItemOrder as O;
        match self {
            Self::Select { quest, need_marker } => O::QuestSelect {
                quest,
                need_marker: u8::from(need_marker),
            },
            Self::Deselect => O::QuestDeselect,
            Self::Describe { quest } => O::QuestDesc { quest },
            Self::Abort { quest } => O::QuestAbort { quest },
        }
    }
}

/// A row of the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuestTag {
    /// A quest.
    Quest(u32),
    /// The mission (goals) entry.
    Mission,
}

/// The store.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct QuestLog {
    quests: Vec<Quest>,
    /// The active quest: 0 after a remove, `DESELECTED` after a deselect.
    pub active: u32,
}

impl QuestLog {
    fn at(&self, id: u32) -> Result<usize, usize> {
        self.quests.binary_search_by_key(&id, |q| q.id)
    }

    /// The record of `id`.
    #[must_use]
    pub fn get(&self, id: u32) -> Option<&Quest> {
        self.at(id).ok().and_then(|i| self.quests.get(i))
    }

    fn get_mut(&mut self, id: u32) -> Option<&mut Quest> {
        let i = self.at(id).ok()?;
        self.quests.get_mut(i)
    }

    /// The records in id order.
    #[must_use]
    pub fn quests(&self) -> &[Quest] {
        &self.quests
    }

    /// One update; `true` when the store changed.
    pub fn apply(&mut self, u: QuestUpdate) -> bool {
        match u {
            QuestUpdate::Add { quest, accepted } => {
                let id = quest.id;
                let i = match self.at(id) {
                    Ok(i) => i,
                    Err(i) => {
                        let mut fresh = Quest::new(id);
                        fresh.log_state = quest.log_state;
                        self.quests.insert(i, fresh);
                        i
                    }
                };
                if let Some(q) = self.quests.get_mut(i) {
                    if accepted {
                        q.marker = quest.marker;
                        q.map_to = quest.map_to;
                    } else {
                        q.log_state = quest.log_state;
                        q.marker = [NO_MARKER, NO_MARKER];
                    }
                    q.location = quest.location;
                    q.name = quest.name;
                    q.npc = quest.npc;
                    q.map_from = quest.map_from;
                }
                if accepted {
                    self.active = id;
                }
                true
            }
            QuestUpdate::Remove { id } => {
                let Ok(i) = self.at(id) else {
                    return false;
                };
                self.quests.remove(i);
                if self.active == id {
                    self.active = 0;
                }
                true
            }
            QuestUpdate::Desc {
                id,
                description,
                objectives,
            } => self
                .get_mut(id)
                .map(|q| {
                    q.log_state |= log_state::DESCRIBED;
                    q.description = description;
                    q.objectives = objectives;
                })
                .is_some(),
            QuestUpdate::Marker {
                id,
                marker,
                map_to,
                earned,
                select,
            } => {
                let found = self
                    .get_mut(id)
                    .map(|q| {
                        if earned {
                            q.log_state |= log_state::EARNED;
                        }
                        q.marker = marker;
                        q.map_to = map_to;
                    })
                    .is_some();
                if found && select {
                    self.active = id;
                }
                found
            }
            QuestUpdate::Status { id, objectives } => self
                .get_mut(id)
                .filter(|q| q.log_state & log_state::DESCRIBED != 0)
                .map(|q| q.objectives = objectives)
                .is_some(),
        }
    }

    /// A row chosen: the optimistic local change and what to send.
    pub fn click(&mut self, tag: QuestTag) -> Option<QuestCommand> {
        match tag {
            QuestTag::Mission => {
                self.active = DESELECTED;
                Some(QuestCommand::Deselect)
            }
            QuestTag::Quest(id) => {
                if self.active == id {
                    return None;
                }
                let need_marker = self.get(id)?.needs_marker();
                self.active = id;
                Some(QuestCommand::Select {
                    quest: id,
                    need_marker,
                })
            }
        }
    }

    /// The description pull for a displayed quest, if it has none yet.
    #[must_use]
    pub fn needs_description(&self, id: u32) -> Option<QuestCommand> {
        let q = self.get(id)?;
        (q.log_state & log_state::DESCRIBED == 0).then_some(QuestCommand::Describe { quest: id })
    }

    /// Forgets everything.
    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

/// A group: its order (0..=3) and key.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum GroupKey {
    /// 0: the mission row and `0x10` quests (heading: the map's name).
    Mission,
    /// 1: `0x20` (`0x464`).
    Primary,
    /// 2: `0x40`, by location (`0x11678`).
    Area(Coded),
    /// 3: by location (`0x465`).
    Location(Coded),
}

/// The group of a row.
#[must_use]
pub fn group(tag: QuestTag, quest: Option<&Quest>) -> GroupKey {
    let Some(q) = quest.filter(|_| matches!(tag, QuestTag::Quest(_))) else {
        return GroupKey::Mission;
    };
    if q.log_state & log_state::MISSION != 0 {
        GroupKey::Mission
    } else if q.log_state & log_state::PRIMARY != 0 {
        GroupKey::Primary
    } else if q.log_state & log_state::AREA != 0 {
        GroupKey::Area(q.location.clone())
    } else {
        GroupKey::Location(q.location.clone())
    }
}

/// The abandon button's state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AbandonButton {
    /// Shown.
    pub shown: bool,
    /// Enabled.
    pub enabled: bool,
    /// Its tooltip string.
    pub tip: Option<u32>,
}

/// The abandon button for the selection (no map gate).
#[must_use]
pub fn abandon_button(selected: Option<&Quest>) -> AbandonButton {
    match selected {
        None => AbandonButton {
            shown: false,
            enabled: false,
            tip: None,
        },
        Some(q) if q.log_state & log_state::MISSION != 0 => AbandonButton {
            shown: false,
            enabled: false,
            tip: None,
        },
        Some(q) if q.log_state & log_state::NO_ABANDON != 0 => AbandonButton {
            shown: true,
            enabled: false,
            tip: Some(text::NO_ABANDON_TIP),
        },
        Some(_) => AbandonButton {
            shown: true,
            enabled: true,
            tip: None,
        },
    }
}

#[cfg(test)]
mod tests;
