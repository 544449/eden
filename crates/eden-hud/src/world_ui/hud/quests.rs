//! The quest log window: the link's
//! `ItemMessage::Quest` into `eden_client::quest_log::QuestLog`, the window
//! toggled by the bound action `0x8e` (`L`), its row clicks and the
//! confirmed abandon out as `CtoS 20` / `19` / `17`, and the description
//! pull (`CtoS 18`) for the quest it displays.
//!
//! At a map load the client rebuilds the game view and reopens the windows
//! whose open state is saved: an open log is closed and opened again
//! ([`QuestHost::map_loaded`]), which re-seeds its highlight from the store.
//! The collapsed groups are session memory: kept here, across close/reopen and
//! map loads. The store is kept across map loads, as the server resends `80`.
//! The task tracker ([`TaskTracker`]) follows the store each frame.
//!
//! **Eden's**: the open state is not saved across sessions (Eden's options file
//! has no window records but `HiddenWindows`).
//!
//! Eden-original glue; the rules are `eden_client::quest_log`'s.

use std::collections::BTreeSet;

use eden_client::mission_hud::GOAL_BULLET;
use eden_client::quest_log::{
    self as ql, GroupKey, Quest, QuestCommand, QuestLog, QuestTag, QuestUpdate, abandon_button,
    group, text as qtext,
};
use eden_client::quest_path::qol::DoubleClick;
use eden_client::ui_strings::{StringKey, StringService};
use eden_link::game::{QuestMarker, QuestMessage as Q};
use eden_ui::game::active_quest::{ActiveQuestView, ActiveQuestWidget, ActiveStep};
use eden_ui::game::quest_log::{
    ListLine, QuestLogNotify, QuestLogView, QuestLogWindow, SummaryLine, Task, TaskTracker,
};
use eden_ui::game::quest_ping::{PingKeys, QuestPing};
use eden_ui::game::{Notify, Tree};

use super::mission::MissionHost;

/// The bound action that toggles the window (`0x8e`, `L`).
pub(crate) const TOGGLE_QUEST_LOG: u16 = 0x8e;

/// The task tracker's window preference.
const TRACKER_WINDOW: u8 = 0x24;

/// The window after a map load: GWToolbox fetches once the loading screen
/// is gone; the server resends the log (`80`s) in a burst after the load,
/// so Eden fetches the quests that land in this window.
const FETCH_WINDOW_MS: u64 = 10_000;

/// The name `ActiveQuestWidget` shows for a map without one (string 3).
const UNKNOWN_MAP: u32 = 3;

/// The guide bit of `log_state`, which the quest log's sort puts first.
const GUIDE: u32 = 0x4;

/// The store, the window and the commands.
#[derive(Debug, Default)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent state flags and options, each named"
)]
pub(crate) struct QuestHost {
    log: QuestLog,
    window: Option<QuestLogWindow>,
    chosen: Option<QuestTag>,
    commands: Vec<QuestCommand>,
    /// The last row that became the active quest, for the maps, and whether
    /// the player chose it.
    picked: Option<(QuestTag, bool)>,
    /// Quests whose description was asked for.
    pulled: BTreeSet<u32>,
    /// The collapsed groups (session memory).
    collapsed: BTreeSet<GroupKey>,
    /// The session's map, for the mission heading.
    mission: Option<u32>,
    /// The task tracker.
    tracker: Option<TaskTracker>,
    /// GWToolbox's Active Quest Info widget, and its switch
    /// (`EdenPref::ActiveQuestWidget`).
    active_widget: Option<ActiveQuestWidget>,
    pub active_shown: bool,
    /// Pref `0x67` at the last toggle: the window's pin.
    pinning: bool,
    /// Its visibility ([`TRACKER_WINDOW`]).
    tracker_shown: bool,
    /// A map load happened: reopen an open log.
    reopen: bool,
    /// The observer flag: no `TaskTracker`.
    observing: bool,
    /// GWToolbox's double click on a quest row (`eden_client::quest_path::qol`),
    /// on the host's clock.
    double: DoubleClick,
    /// The clock's zero.
    epoch: Option<std::time::Instant>,
    /// The travels: the double-clicked quests' `mapTo`, for the maps
    /// (`take_travels`; the outpost-only rule and the order are the maps').
    travels: Vec<u32>,
    /// The option (`EdenPref::QuestKeepCurrent`, GWToolbox's default off).
    keep_current: bool,
    /// The option (`EdenPref::QuestFetchMissing`, GWToolbox always: on).
    fetch_missing: bool,
    /// A map load happened; the fetch window opens at the next frame
    /// the player is in the world ([`QuestHost::set_loading`]).
    fetch_armed: bool,
    /// The map is still loading (the loading screen up, or no
    /// player in the world yet): GWToolbox's queued fetch waits for the
    /// player's position and the splash gone (`QuestModule::Update`,
    /// `QuestModule.cpp:904-918`).
    loading: bool,
    /// When the fetch window opened ([`FETCH_WINDOW_MS`]).
    fetch_from: Option<u64>,
    /// The quests asked for since the last map load (at most once each).
    fetched: BTreeSet<u32>,
    /// `/quest`'s active quest, from the submit to the next
    /// frame (`QuestPing::Init`; the id only, no text).
    ping: Option<u32>,
    /// …then its string keys, until both have decoded
    /// (`eden_ui::game::quest_ping::mint`).
    ping_keys: Option<PingKeys>,
}

/// The map's name string id; `None` for the "no map" sentinel (the table's
/// count) or an unknown row.
fn map_name(mission: Option<u32>) -> Option<u32> {
    let m = u16::try_from(mission?).ok()?;
    eden_base::game_tables::exe_tables().0.name_id(m)
}

/// A marker as the store's.
fn marker(m: &QuestMarker) -> [f32; 2] {
    [f32::from_bits(m.x_bits), f32::from_bits(m.y_bits)]
}

/// One link message as the store's update.
fn update(m: &Q) -> Option<QuestUpdate> {
    let listed = |id, log_state, location: &[u16], name: &[u16], npc: &[u16], map_from| Quest {
        id,
        log_state,
        location: location.to_vec(),
        name: name.to_vec(),
        npc: npc.to_vec(),
        map_from,
        marker: [f32::INFINITY; 2],
        map_to: 0,
        description: Vec::new(),
        objectives: Vec::new(),
    };
    Some(match m {
        Q::Add {
            id,
            marker: mk,
            log_state,
            location,
            name,
            npc,
            map_from,
        } => {
            let mut q = listed(*id, *log_state, &location.0, &name.0, &npc.0, *map_from);
            q.marker = marker(mk);
            q.map_to = mk.map_to;
            QuestUpdate::Add {
                quest: Box::new(q),
                accepted: true,
            }
        }
        Q::ListData {
            id,
            log_state,
            location,
            name,
            npc,
            map_from,
        } => QuestUpdate::Add {
            quest: Box::new(listed(
                *id,
                *log_state,
                &location.0,
                &name.0,
                &npc.0,
                *map_from,
            )),
            accepted: false,
        },
        Q::Complete { id } | Q::Remove { id } => QuestUpdate::Remove { id: *id },
        Q::Desc {
            id,
            description,
            objectives,
        } => QuestUpdate::Desc {
            id: *id,
            description: description.0.clone(),
            objectives: objectives.0.clone(),
        },
        Q::Earned { id, marker: mk }
        | Q::Point { id, marker: mk }
        | Q::Select { id, marker: mk } => QuestUpdate::Marker {
            id: *id,
            marker: marker(mk),
            map_to: mk.map_to,
            earned: matches!(m, Q::Earned { .. }),
            select: matches!(m, Q::Select { .. }),
        },
        Q::Status { id, objectives } => QuestUpdate::Status {
            id: *id,
            objectives: objectives.0.clone(),
        },
        _ => return None,
    })
}

impl QuestHost {
    /// The session's map.
    pub(crate) const fn set_mission(&mut self, mission: Option<u32>) {
        self.mission = mission;
    }

    /// The session's map and its name's string id, once both are known.
    pub(crate) fn here(&self) -> Option<(u32, u32)> {
        let name = map_name(self.mission).filter(|&id| id != 0)?;
        Some((self.mission?, name))
    }

    /// The tracker's visibility (the Options window's Interface box).
    pub(crate) fn set_tracker_shown(&mut self, prefs: &eden_client::options::OptionsPrefs) {
        use eden_client::options::PrefId;
        self.tracker_shown = prefs.on(PrefId::WindowVisible(TRACKER_WINDOW));
    }

    /// The observer flag, before [`Self::frame`].
    pub(crate) const fn set_observing(&mut self, on: bool) {
        self.observing = on;
    }

    /// The quest log (the Info window's "Quest").
    pub(crate) const fn log(&self) -> &QuestLog {
        &self.log
    }

    /// A map load: the game view is rebuilt, and an open log reopens fresh (its
    /// highlight seeded again from the store) at the next frame.
    pub(crate) fn map_loaded(&mut self) {
        self.reopen = true;
        self.fetch_armed = true;
        self.fetched = BTreeSet::new();
    }

    /// The pending reopen.
    fn reopen(&mut self, tree: &mut Tree) {
        if !std::mem::take(&mut self.reopen) {
            return;
        }
        if let Some(w) = self.window.take() {
            w.close(tree);
            self.chosen = None;
            self.window = Some(self.open_window(tree));
        }
    }

    /// The window, its pin as pref `0x67` was at the toggle.
    fn open_window(&self, tree: &mut Tree) -> QuestLogWindow {
        let w = QuestLogWindow::open(tree, &empty_view());
        eden_ui::game::widgets::window_frame::show_pin(tree, w.window, self.pinning);
        w
    }

    /// One link message.
    pub(crate) fn pump(&mut self, tree: &mut Tree, m: &Q) {
        let Some(u) = update(m) else {
            return;
        };
        if let QuestUpdate::Remove { id } = u {
            // The row goes; a confirm for it closes.
            if self.chosen == Some(QuestTag::Quest(id)) {
                self.chosen = None;
                if let Some(w) = self.window.as_mut() {
                    w.close_confirm(tree);
                }
            }
        }
        self.apply(u);
    }

    /// One store update, then the rule on a new quest accepted (`73`, which
    /// makes it active) with the quest active before it.
    fn apply(&mut self, u: QuestUpdate) {
        let before =
            matches!(u, QuestUpdate::Add { accepted: true, .. }).then_some(self.log.active);
        if let QuestUpdate::Remove { id } = u {
            self.pulled.remove(&id);
        }
        let _ = self.log.apply(u);
        if let Some(before) = before {
            self.keep_current(before);
        }
    }

    /// GWToolbox's `keep_current_quest_when_new_quest_added`
    /// (`QuestModule.cpp:549-558`): a quest the server made active on its
    /// accept gives the active quest back to the one active before it, by
    /// the row click's own `CtoS 20`. The one automatic send, guarded: the
    /// option on and not observing, once per add; `QuestLog::click` itself
    /// sends nothing for a quest not in the log (none, `0`; the deselect,
    /// `0xFFFF_FFFF`; one removed since) or already active (the added one).
    fn keep_current(&mut self, before: u32) {
        if !self.keep_current || self.observing {
            return;
        }
        self.click(QuestTag::Quest(before), false);
    }

    /// Whether the map is still loading, each frame
    /// ([`QuestHost::loading`]).
    pub(crate) const fn set_loading(&mut self, loading: bool) {
        self.loading = loading;
    }

    /// The quest QOL options, each frame.
    pub(crate) const fn set_qol(&mut self, keep_current: bool, fetch_missing: bool) {
        self.keep_current = keep_current;
        self.fetch_missing = fetch_missing;
    }

    /// GWToolbox's `FetchMissingQuestInfo` after a map load
    /// (`QuestModule.cpp:904-918`): `CtoS 18` for every quest without its
    /// description (`log_state & 1`), with the option on, never while
    /// observing, each quest at most once per map load.
    fn fetch_missing_info(&mut self, now_ms: u64) {
        // The window opens once the player is in the world.
        if self.loading {
            return;
        }
        if std::mem::take(&mut self.fetch_armed) {
            self.fetch_from = Some(now_ms);
        }
        let open = self
            .fetch_from
            .is_some_and(|t| now_ms.saturating_sub(t) < FETCH_WINDOW_MS);
        if !open || !self.fetch_missing || self.observing {
            return;
        }
        let ids: Vec<u32> = self.log.quests().iter().map(|q| q.id).collect();
        for id in ids {
            if let Some(c) = self.log.needs_description(id)
                && self.fetched.insert(id)
            {
                self.pulled.insert(id);
                self.commands.push(c);
            }
        }
    }

    /// The bound action: toggles the window (with the pin when `pinning`,
    /// pref `0x67`). `true` when it was the toggle.
    pub(crate) fn key(&mut self, tree: &mut Tree, action: u16, pinning: bool) -> bool {
        if action != TOGGLE_QUEST_LOG {
            return false;
        }
        if let Some(w) = self.window.take() {
            w.close(tree);
        } else {
            self.chosen = None;
            self.pinning = pinning;
            self.window = Some(self.open_window(tree));
        }
        true
    }

    /// A notify for the window. `true` when taken.
    pub(crate) fn on_notify(&mut self, tree: &mut Tree, n: Notify) -> bool {
        let Some(w) = self.window.as_mut() else {
            return false;
        };
        match w.notify(tree, n) {
            QuestLogNotify::Pass(_) => false,
            QuestLogNotify::Closed => {
                if let Some(w) = self.window.take() {
                    w.close(tree);
                }
                true
            }
            QuestLogNotify::Chosen(tag) => {
                self.chosen = Some(tag);
                self.click(tag, true);
                // GWToolbox's `QuestModule.cpp:68-86`: a quest row's second
                // click within 250 ms asks for its `mapTo`'s nearest outpost.
                let now_ms = self.now_ms();
                self.quest_row_click(tag, now_ms);
                true
            }
            QuestLogNotify::Toggle(group) => {
                // The header's toggle stores the bit.
                if !self.collapsed.remove(&group) {
                    self.collapsed.insert(group);
                }
                true
            }
            QuestLogNotify::ConfirmAbandon => {
                if let Some(QuestTag::Quest(id)) = self.chosen {
                    // Nothing local: the row goes when `82` comes back.
                    self.commands.push(QuestCommand::Abort { quest: id });
                }
                true
            }
            QuestLogNotify::Consumed => true,
        }
    }

    /// Milliseconds on the host's clock (its first call is 0).
    fn now_ms(&mut self) -> u64 {
        let epoch = *self.epoch.get_or_insert_with(std::time::Instant::now);
        u64::try_from(epoch.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    /// A quest row's click at `now_ms`: the second within 250 ms queues
    /// its quest's `mapTo` (none for `mapTo` 0, GWToolbox's `map_to !=
    /// Count`). The mission row is not a quest row.
    fn quest_row_click(&mut self, tag: QuestTag, now_ms: u64) {
        let QuestTag::Quest(id) = tag else {
            return;
        };
        if self.double.click(now_ms)
            && let Some(q) = self.log.get(id).filter(|q| q.map_to != 0)
        {
            self.travels.push(u32::from(q.map_to));
        }
    }

    /// `/tp quest`'s `GetActiveQuest->map_to` (none for
    /// no active quest or `mapTo` 0).
    /// `kind`'s rotation entry `quest` in the log
    /// (`eden_client::daily_quests::quest_in_log`, the maps' names from the
    /// exe tables); its `map_to`.
    pub(crate) fn daily_map_to(
        &self,
        kind: eden_client::daily_quests::Kind,
        quest: eden_client::daily_quests::Quest,
    ) -> Option<u16> {
        eden_client::daily_quests::quest_in_log(kind, quest, self.log.quests(), &|m| {
            map_name(Some(m))
        })
        .map(|q| q.map_to)
    }

    pub(crate) fn active_map_to(&self) -> Option<u32> {
        self.log
            .get(self.log.active)
            .filter(|q| q.map_to != 0)
            .map(|q| u32::from(q.map_to))
    }

    /// `/quest` submitted: `QuestPing::Init` takes the active
    /// quest (`GetActiveQuest()`); with none, nothing is sent and nothing is
    /// said, as GWToolbox. A second `/quest` before the first has gone
    /// replaces it, as `Init`'s `reset`s do.
    pub(crate) fn ping(&mut self) {
        if let Some(q) = self.log.get(self.log.active) {
            self.ping = Some(q.id);
            self.ping_keys = None;
        }
    }

    /// The submitted `/quest`'s keys: its quest's coded name and objectives
    /// as `Wire` keys (submitted once, as the window's).
    fn ping_frame(&mut self, service: &mut StringService, mission: &mut MissionHost) {
        let Some(id) = self.ping.take() else {
            return;
        };
        let Some(q) = self.log.get(id) else {
            return;
        };
        self.ping_keys = Some(PingKeys {
            quest: q.id,
            name: mission.key(&q.name, service),
            objectives: mission.key(&q.objectives, service),
        });
    }

    /// `QuestPing::Update`: the submitted `/quest`'s lines once both keys
    /// have decoded (`None` before, and after they have gone).
    pub(crate) fn take_ping(
        &mut self,
        strings: &mut eden_ui::game::strings::Strings,
    ) -> Option<QuestPing> {
        let ping = eden_ui::game::quest_ping::mint(strings, self.ping_keys?)?;
        self.ping_keys = None;
        Some(ping)
    }

    /// `/duncan`'s `GetQuest(id)`: the quest's coded status text
    /// (`quest->objectives`, empty until its info arrives), `None` without
    /// the quest.
    pub(crate) fn objectives_of(&self, id: u32) -> Option<Vec<u16>> {
        self.log.get(id).map(|q| q.objectives.clone())
    }

    /// The travels since the last call (the double-clicked quests' `mapTo`).
    pub(crate) fn take_travels(&mut self) -> Vec<u32> {
        std::mem::take(&mut self.travels)
    }

    /// The "Set active quest" from the world map: the client's own row click
    /// (`QuestLog::click`: active set first, `CtoS 20 {id, needMarker}`).
    pub(crate) fn select(&mut self, id: u32) {
        if self.log.get(id).is_some() {
            self.click(QuestTag::Quest(id), true);
        }
    }

    /// A row's click: the log's own change, what it sends, and the maps'.
    fn click(&mut self, tag: QuestTag, by_hand: bool) {
        if let Some(c) = self.log.click(tag) {
            self.commands.push(c);
            self.picked = Some((tag, by_hand));
        }
    }

    /// The row that became the active quest since the last call, and whether
    /// the player chose it.
    pub(crate) fn take_picked(&mut self) -> Option<(QuestTag, bool)> {
        self.picked.take()
    }

    /// The commands since the last call.
    pub(crate) fn take_commands(&mut self) -> Vec<QuestCommand> {
        std::mem::take(&mut self.commands)
    }

    /// The open window orders its rows by their landed names
    /// (`QuestLogWindow::sort`).
    pub(crate) fn sort_rows(&mut self, tree: &mut Tree, res: &mut eden_ui::game::Resources) {
        if let Some(w) = self.window.as_mut() {
            w.sort(tree, res);
        }
    }

    /// The window lays out again.
    pub(crate) fn relayout(&self, tree: &mut Tree) {
        if let Some(w) = &self.window {
            w.layout(tree);
        }
    }

    /// One frame: the open window follows the store.
    pub(crate) fn frame(
        &mut self,
        tree: &mut Tree,
        service: &mut StringService,
        mission: &mut MissionHost,
    ) {
        self.reopen(tree);
        self.ping_frame(service, mission);
        let now_ms = self.now_ms();
        self.fetch_missing_info(now_ms);
        self.tracker_frame(tree, service, mission);
        self.active_frame(tree, service, mission);
        if self.window.is_none() {
            return;
        }
        let has_mission = !mission.goals().all().is_empty();
        // The seed: the active quest with a marker, else the mission, else the
        // active quest.
        if self.chosen.is_none() {
            let active = self.log.get(self.log.active);
            self.chosen = match active {
                Some(q) if !q.needs_marker() => Some(QuestTag::Quest(q.id)),
                _ if has_mission => Some(QuestTag::Mission),
                Some(q) => Some(QuestTag::Quest(q.id)),
                None => None,
            };
        }
        // The displayed quest pulls its description once.
        if let Some(QuestTag::Quest(id)) = self.chosen
            && let Some(c) = self.log.needs_description(id)
            && self.pulled.insert(id)
        {
            self.commands.push(c);
        }
        let view = self.view(service, mission, has_mission);
        if let Some(w) = self.window.as_mut() {
            w.update(tree, &view);
        }
    }

    fn view(
        &self,
        service: &mut StringService,
        mission: &mut MissionHost,
        has_mission: bool,
    ) -> QuestLogView {
        let mut rows: Vec<(GroupKey, QuestTag, Option<&Quest>)> = self
            .log
            .quests()
            .iter()
            .map(|q| {
                let tag = QuestTag::Quest(q.id);
                (group(tag, Some(q)), tag, Some(q))
            })
            .collect();
        if has_mission {
            rows.push((GroupKey::Mission, QuestTag::Mission, None));
        }
        // Group order; within a group the window orders the rows
        // (`QuestLogWindow::sort`).
        rows.sort_by(|a, b| a.0.cmp(&b.0));
        let map = map_name(self.mission);
        let mut lines = Vec::new();
        let mut last: Option<&GroupKey> = None;
        for (key, tag, q) in &rows {
            let collapsed = self.collapsed.contains(key);
            if last != Some(key) {
                // The mission heading names the map (`0x463`); "Mission
                // Goals" while the map's name is unknown.
                let heading = match ql::heading(key, map) {
                    Some(coded) => mission.key(&coded, service),
                    None => Some(StringKey::Id(qtext::MISSION_GOALS)),
                };
                lines.extend(heading.map(|k| ListLine::Heading {
                    key: k,
                    group: (*key).clone(),
                    collapsed,
                }));
                last = Some(key);
            }
            if collapsed {
                continue;
            }
            // The mission row's name is `0x462`; a guide is `log_state & 0x4`, the
            // mission row never.
            let name = match (tag, q) {
                (QuestTag::Mission, _) => {
                    Some(StringKey::Id(eden_ui::game::quest_log::MISSION_ROW))
                }
                (_, Some(q)) => mission.key(&ql::row_name(q), service),
                _ => None,
            };
            let guide = q.is_some_and(|q| q.log_state & GUIDE != 0);
            if let Some(name) = name {
                lines.push(ListLine::Row {
                    tag: *tag,
                    name,
                    guide,
                });
            }
        }
        let mut summary = Vec::new();
        let mut abandon = (false, false);
        match self.chosen {
            Some(QuestTag::Quest(id)) => {
                if let Some(q) = self.log.get(id) {
                    summary = quest_lines(q, mission, service);
                }
                let b = abandon_button(self.log.get(id));
                abandon = (b.shown, b.enabled);
            }
            Some(QuestTag::Mission) => summary = goal_lines(mission, service),
            None => {}
        }
        QuestLogView {
            lines,
            chosen: self.chosen,
            summary,
            abandon,
        }
    }
}

impl QuestHost {
    /// The task tracker follows the store; opened once there is something to
    /// show.
    fn tracker_frame(
        &mut self,
        tree: &mut Tree,
        service: &mut StringService,
        mission: &mut MissionHost,
    ) {
        if self.observing {
            if let Some(t) = self.tracker.take() {
                t.close(tree);
            }
            return;
        }
        let goals = mission.goals().all().to_vec();
        if goals.is_empty() {
            self.tracker_pull();
        }
        let missions = eden_base::game_tables::exe_tables().0;
        let active = self.log.get(self.log.active);
        let task = ql::task(active, &goals, self.mission, |m| {
            let file = u16::try_from(m).ok().and_then(|m| missions.thumbnail(m));
            (map_name(Some(m)), file.unwrap_or(0))
        })
        .filter(|_| self.tracker_shown)
        .and_then(|task| {
            Some(Task {
                text: mission.key(&task.text, service)?,
                status: (!task.status.is_empty())
                    .then(|| mission.key(&task.status, service))
                    .flatten(),
                pictures: task.pictures,
            })
        });
        if self.tracker.is_none() && task.is_none() {
            return;
        }
        self.tracker
            .get_or_insert_with(|| TaskTracker::open(tree))
            .update(tree, task);
    }

    /// The Active Quest Info widget while it is on: `ActiveQuestWidget::
    /// Update`'s name and lines. Hidden while the map loads, as the title
    /// tracker.
    fn active_frame(
        &mut self,
        tree: &mut Tree,
        service: &mut StringService,
        mission: &mut MissionHost,
    ) {
        if !self.active_shown || self.loading {
            self.active_close(tree);
            return;
        }
        self.tracker_pull();
        let view = self.active_view(service, mission);
        self.active_widget
            .get_or_insert_with(|| ActiveQuestWidget::open(tree))
            .update(tree, &view);
    }

    /// The active quest's name and status; for the mission (no quest chosen,
    /// [`ql::DESELECTED`]) the map's name ([`UNKNOWN_MAP`] without one) and
    /// its goals with the bullet flag; without either no name and no line.
    fn active_view(
        &self,
        service: &mut StringService,
        mission: &mut MissionHost,
    ) -> ActiveQuestView {
        if let Some(q) = self.log.get(self.log.active) {
            return ActiveQuestView {
                name: mission.key(&q.name, service),
                steps: mission
                    .key(&q.objectives, service)
                    .map(ActiveStep::Status)
                    .into_iter()
                    .collect(),
            };
        }
        if self.log.active != ql::DESELECTED {
            return ActiveQuestView::default();
        }
        let name = map_name(self.mission).filter(|&id| id != 0);
        ActiveQuestView {
            name: Some(StringKey::Id(name.unwrap_or(UNKNOWN_MAP))),
            steps: goal_lines(mission, service)
                .iter()
                .filter(|goal| goal.goal == Some(true))
                .map(|goal| ActiveStep::Goal {
                    key: goal.key,
                    done: goal.done,
                })
                .collect(),
        }
    }

    /// The widget's height follows its text, each frame with the resources.
    pub(crate) fn active_fit(&self, tree: &mut Tree, res: &mut eden_ui::game::Resources) {
        if let Some(w) = &self.active_widget {
            w.fit(tree, res);
        }
    }

    /// Closes the widget.
    pub(crate) fn active_close(&mut self, tree: &mut Tree) {
        if let Some(w) = self.active_widget.take() {
            w.close(tree);
        }
    }

    /// The widget's shot page: client strings standing in for a quest
    /// (invented: one done step, two open, one long enough to wrap).
    pub(crate) fn active_shot(&mut self, tree: &mut Tree) {
        let goal = |id, done| ActiveStep::Goal {
            key: StringKey::Id(id),
            done,
        };
        self.active_widget
            .get_or_insert_with(|| ActiveQuestWidget::open(tree))
            .update(
                tree,
                &ActiveQuestView {
                    name: Some(StringKey::Id(qtext::PRIMARY_HEADING)),
                    steps: vec![
                        goal(qtext::MISSION_GOALS, true),
                        goal(eden_ui::game::quest_log::MISSION_ROW, false),
                        goal(qtext::NO_ABANDON_TIP, false),
                    ],
                },
            );
    }

    /// The active quest's description, pulled once (`73` → `CtoS 18`).
    fn tracker_pull(&mut self) {
        let id = self.log.active;
        if let Some(c) = self.log.needs_description(id)
            && self.pulled.insert(id)
        {
            self.commands.push(c);
        }
    }
}

/// A quest's summary lines: the status as steps at the top, a blank line, the
/// "given by" line in cream when there is one and a blank line after it, the
/// description. The quest's name is not in the pane.
fn quest_lines(
    q: &Quest,
    mission: &mut MissionHost,
    service: &mut StringService,
) -> Vec<SummaryLine> {
    // (text, steps, cream, gap_before)
    let mut coded: Vec<(Vec<u16>, bool, bool, bool)> = Vec::new();
    if !q.objectives.is_empty() {
        coded.push((q.objectives.clone(), true, false, false));
    }
    let map = u32::from(q.map_from);
    // The blank line after the status is unconditional, the one after the
    // "given by" line only when it is shown: the next line's `gap_before`.
    if let Some(line) = ql::given_by(q, map_name(Some(map))) {
        coded.push((line, false, true, true));
    }
    coded.push((ql::description(q), false, false, true));
    coded
        .into_iter()
        .filter_map(|(c, steps, cream, gap_before)| {
            Some(SummaryLine {
                key: mission.key(&c, service)?,
                done: false,
                steps,
                cream,
                gap_before,
                goal: None,
            })
        })
        .collect()
}

/// The mission's goals as the summary lists them: done = bit 1, the bullet with
/// bit 0.
fn goal_lines(mission: &mut MissionHost, service: &mut StringService) -> Vec<SummaryLine> {
    let goals: Vec<_> = mission.goals().all().to_vec();
    goals
        .iter()
        .filter_map(|g| {
            Some(SummaryLine {
                key: mission.key(&g.text, service)?,
                done: g.done(),
                steps: false,
                cream: false,
                gap_before: false,
                goal: Some(g.kind & GOAL_BULLET != 0),
            })
        })
        .collect()
}

/// The window's first projection (filled on the next frame).
fn empty_view() -> QuestLogView {
    QuestLogView {
        lines: Vec::new(),
        chosen: None,
        summary: Vec::new(),
        abandon: (false, false),
    }
}

#[cfg(test)]
mod ping_tests {
    #![allow(clippy::expect_used, reason = "test assertions")]

    use eden_ui::game::{Resources, ScaleInputs, UiScale, UiScaleLevel};

    use super::*;
    use crate::world_ui::WorldUi;

    use crate::world_ui::test_support::land;
    use eden_feeds::world_request::WorldRequest;

    /// No chat request.
    const NONE: [(u32, String); 0] = [];

    fn u(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    /// One frame: the quest host's (the keys), then the measured pass's
    /// (`WorldUi::quest_ping_frame`).
    fn frame(ui: &mut WorldUi, tree: &mut Tree, res: &mut Resources, service: &mut StringService) {
        let hud = &mut ui.hud;
        hud.quests.frame(tree, service, &mut hud.mission);
        ui.quest_ping_frame(res);
    }

    /// The chat requests left, as `(agent, text)`.
    fn chats(ui: &mut WorldUi) -> Vec<(u32, String)> {
        ui.requests
            .drain(..)
            .filter_map(|r| match r {
                WorldRequest::Chat { agent, text } => {
                    Some((agent, String::from_utf16_lossy(&text)))
                }
                _ => None,
            })
            .collect()
    }

    /// `/quest` end to end on the offline request path: nothing goes
    /// without the user's `/quest`, nor with no active quest; `/quest` is
    /// answered (never sent as a line) and waits for the decode; then the
    /// three party lines go once, in GWToolbox's order, agent 0, and the
    /// requests' `Debug` holds none of the decoded text. Catches a send without
    /// the submit or the active quest, a send before the decode, a repeat, or a
    /// line out of order.
    #[test]
    fn slash_quest_sends_its_three_lines_once_on_the_submit_only() {
        let res_heights = eden_ui::game::test_support::heights();
        let mut res = Resources::synthetic(res_heights);
        let mut tree = Tree::new(UiScale::new(
            ScaleInputs::desktop(UiScaleLevel::Normal),
            &res.heights(0),
            [1280, 800],
        ));
        let mut service = StringService::unavailable();
        let mut ui = WorldUi::default();
        assert!(ui.chat_command(&u("/quest")), "answered, not sent");
        frame(&mut ui, &mut tree, &mut res, &mut service);
        assert_eq!(
            chats(&mut ui),
            NONE,
            "no active quest: nothing, and no message"
        );
        ui.hud.quests.log.apply(QuestUpdate::Add {
            quest: Box::new(Quest {
                id: 212,
                log_state: 0,
                location: Vec::new(),
                name: vec![0x8101, 0x0100],
                npc: Vec::new(),
                map_from: 0,
                marker: [10.0, 20.0],
                map_to: 81,
                description: Vec::new(),
                objectives: Vec::new(),
            }),
            accepted: true,
        });
        ui.hud.quests.log.apply(QuestUpdate::Desc {
            id: 212,
            description: Vec::new(),
            objectives: vec![0x8102, 0x0200],
        });
        for _ in 0..3 {
            frame(&mut ui, &mut tree, &mut res, &mut service);
        }
        assert_eq!(chats(&mut ui), NONE, "an active quest, no submit: nothing");
        assert!(ui.chat_command(&u("/quest")));
        assert_eq!(chats(&mut ui), NONE, "nothing at the submit itself");
        frame(&mut ui, &mut tree, &mut res, &mut service);
        assert_eq!(chats(&mut ui), NONE, "pending: nothing yet");
        let keys = ui.hud.quests.ping_keys.expect("the keys");
        land(&mut res, keys.name.expect("a name key"), "Sentinel Quest");
        land(
            &mut res,
            keys.objectives.expect("an objectives key"),
            "{s}Find the sentinel.",
        );
        frame(&mut ui, &mut tree, &mut res, &mut service);
        let debug = format!("{:?}", ui.requests);
        assert!(
            !debug.contains("Sentinel") && !debug.contains("sentinel"),
            "{debug}"
        );
        assert_eq!(
            chats(&mut ui),
            [
                (0, "#Current Quest: Sentinel Quest".to_owned()),
                (0, "# - Find the sentinel.".to_owned()),
                (
                    0,
                    "#https://wiki.guildwars.com/wiki/Game_link:Quest_212".to_owned()
                ),
            ]
        );
        for _ in 0..3 {
            frame(&mut ui, &mut tree, &mut res, &mut service);
        }
        assert_eq!(chats(&mut ui), NONE, "once per submit");
    }
}

#[cfg(test)]
mod qol_tests {
    use super::*;

    /// GWToolbox's Active Quest Info widget follows the active quest: off by
    /// default; on, the quest's name and status; the map's name and the
    /// bulleted goals once the mission is chosen; nothing while the map
    /// loads. **Fails if** it shows another quest than the active one, a
    /// goal without the bullet flag, or stays up over a load.
    #[test]
    fn the_active_quest_widget_follows_the_active_quest() {
        let res = eden_ui::game::test_support::resources();
        let mut tree = Tree::new(eden_ui::game::UiScale::new(
            eden_ui::game::ScaleInputs::desktop(eden_ui::game::UiScaleLevel::Normal),
            &res.heights(0),
            [1280, 800],
        ));
        let mut service = StringService::unavailable();
        let mut mission = MissionHost::default();
        let mut h = host(&[(7, 0, false), (8, 0, false)]);
        let coded = |n: u16| vec![0x8101_u16, 0x0100 + n];
        for id in [7_u32, 8] {
            let n = u16::try_from(id).unwrap_or(0);
            if let Some(mut q) = h.log.get(id).cloned() {
                q.name = coded(n);
                q.objectives = coded(n + 0x10);
                h.log.apply(QuestUpdate::Add {
                    quest: Box::new(q),
                    accepted: id == 8,
                });
                h.log.apply(QuestUpdate::Desc {
                    id,
                    description: Vec::new(),
                    objectives: coded(n + 0x10),
                });
            }
        }
        h.frame(&mut tree, &mut service, &mut mission);
        assert!(h.active_widget.is_none(), "off");
        h.active_shown = true;
        h.frame(&mut tree, &mut service, &mut mission);
        let view = |h: &QuestHost, tree: &mut Tree| h.active_widget.as_ref().map(|w| w.view(tree));
        let eight = ActiveQuestView {
            name: mission.key(&coded(8), &mut service),
            steps: mission
                .key(&coded(0x18), &mut service)
                .map(ActiveStep::Status)
                .into_iter()
                .collect(),
        };
        assert!(eight.name.is_some() && eight.steps.len() == 1);
        assert_eq!(view(&h, &mut tree), Some(eight), "the active quest's");
        h.log.active = ql::DESELECTED;
        h.frame(&mut tree, &mut service, &mut mission);
        assert_eq!(
            view(&h, &mut tree),
            Some(ActiveQuestView {
                name: Some(StringKey::Id(UNKNOWN_MAP)),
                steps: Vec::new(),
            }),
            "the mission, on a map without a name"
        );
        h.set_loading(true);
        h.frame(&mut tree, &mut service, &mut mission);
        assert!(h.active_widget.is_none(), "gone while the map loads");
    }

    /// The task tracker: the active quest's name with its status text; a
    /// mission's goals instead of it, nothing once they are all done, nothing
    /// while the window is hidden; a saved place holds.
    /// Fails when another quest than the active one shows, the goals are left
    /// out, or the hidden window is drawn.
    #[test]
    fn the_tracker_shows_the_active_quest_or_the_goals() {
        use eden_client::options::{OptionsPrefs, PrefId};
        use eden_ui::game::layout::{self, LayoutFile};
        let mut tree = eden_ui::game::test_support::tree([1280, 800]);
        let mut service = StringService::unavailable();
        let mut mission = MissionHost::default();
        let mut prefs = OptionsPrefs::default();
        let place = eden_ui::game::Rect::new(700.0, 400.0, 275.0, 32.0);
        let mut file = LayoutFile::default();
        let row = layout::to_placement(place, tree.scale().screen, false);
        file.rows.insert(layout::hud::TASK_TRACKER, row);
        tree.apply_placements(&file);
        let mut h = host(&[(7, 0, false), (8, 0, false)]);
        h.set_tracker_shown(&prefs);
        for id in [7_u16, 8] {
            let mut q = h.log.get(u32::from(id)).cloned().expect("added");
            q.name = vec![0x8101, 0x0100 + id];
            q.objectives = vec![0x8101, 0x0110 + id];
            h.log.active = u32::from(id);
            h.log.apply(QuestUpdate::Desc {
                id: q.id,
                description: Vec::new(),
                objectives: q.objectives.clone(),
            });
            h.log.apply(QuestUpdate::Add {
                quest: Box::new(q),
                accepted: true,
            });
        }
        h.log.active = 8;
        let quest = h.log.get(8).cloned().expect("added");
        h.frame(&mut tree, &mut service, &mut mission);
        let shown = |h: &QuestHost, tree: &mut Tree| h.tracker.as_ref().and_then(|t| t.task(tree));
        let want = Task {
            text: mission
                .key(&ql::task_line(&quest), &mut service)
                .expect("a key"),
            status: mission.key(&quest.objectives, &mut service),
            pictures: [ql::TASK_PICTURE; 2],
        };
        assert!(want.status.is_some());
        assert_eq!(shown(&h, &mut tree), Some(want));
        let window = h.tracker.as_ref().expect("open").window;
        assert_eq!(tree.rect(window), Some(place), "the saved place");

        assert!(prefs.set(PrefId::WindowVisible(TRACKER_WINDOW), 0));
        h.set_tracker_shown(&prefs);
        h.frame(&mut tree, &mut service, &mut mission);
        assert_eq!(shown(&h, &mut tree), None, "hidden");
        assert!(prefs.set(PrefId::WindowVisible(TRACKER_WINDOW), 1));
        h.set_tracker_shown(&prefs);

        mission.test_goal(1, 3, &[0x8101, 0x0121]);
        h.frame(&mut tree, &mut service, &mut mission);
        assert_eq!(shown(&h, &mut tree), None, "all done, and no quest");
        assert_eq!(tree.rect(window), Some(place), "still there");
    }

    /// A host whose log holds `quests` as `(id, mapTo, marker known)`.
    fn host(quests: &[(u32, u16, bool)]) -> QuestHost {
        let mut h = QuestHost::default();
        for &(id, map_to, known) in quests {
            let marker = if known {
                [10.0, 20.0]
            } else {
                [f32::INFINITY; 2]
            };
            h.log.apply(QuestUpdate::Add {
                quest: Box::new(Quest {
                    id,
                    log_state: 0,
                    location: Vec::new(),
                    name: Vec::new(),
                    npc: Vec::new(),
                    map_from: 0,
                    marker,
                    map_to,
                    description: Vec::new(),
                    objectives: Vec::new(),
                }),
                accepted: true,
            });
        }
        h
    }

    impl QuestHost {
        /// Quest `id` with `map_to`, active (`/tp quest`).
        pub(crate) fn test_add_active(&mut self, id: u32, map_to: u16) {
            let h = host(&[(id, map_to, true)]);
            self.log = h.log;
            self.log.active = id;
        }

        /// Quest `id` at `location` (a daily's), named
        /// `name`, with `map_to`.
        pub(crate) fn test_add_daily(
            &mut self,
            id: u32,
            (location, name): (&[u16], &[u16]),
            map_to: u16,
        ) {
            self.log.apply(QuestUpdate::Add {
                quest: Box::new(Quest {
                    id,
                    log_state: 0,
                    location: location.to_vec(),
                    name: name.to_vec(),
                    npc: Vec::new(),
                    map_from: 0,
                    marker: [f32::INFINITY; 2],
                    map_to,
                    description: Vec::new(),
                    objectives: Vec::new(),
                }),
                accepted: true,
            });
        }
    }

    /// A quest row's second click within 250 ms asks for its `mapTo`;
    /// a single click, a slow second click, the mission row and `mapTo` 0
    /// ask for nothing.
    #[test]
    fn a_double_click_on_a_quest_row_asks_for_its_map() {
        let mut h = host(&[(5, 81, true), (6, 0, true)]);
        h.quest_row_click(QuestTag::Quest(5), 1000);
        assert_eq!(h.take_travels(), Vec::<u32>::new(), "one click");
        h.quest_row_click(QuestTag::Quest(5), 1200);
        assert_eq!(h.take_travels(), vec![81]);
        h.quest_row_click(QuestTag::Quest(5), 1450);
        assert_eq!(h.take_travels(), Vec::<u32>::new(), "250 ms later");
        h.quest_row_click(QuestTag::Mission, 1500);
        h.quest_row_click(QuestTag::Quest(6), 1550);
        assert_eq!(h.take_travels(), Vec::<u32>::new(), "mapTo 0");
    }

    /// "Set active quest" is the client's row click: `CtoS 20 {id,
    /// needMarker}` for a quest that is not active, nothing for the active
    /// one or an unknown id.
    #[test]
    fn set_active_is_the_rows_ctos_20() {
        let mut h = host(&[(5, 81, true), (6, 82, false)]);
        let _ = h.take_commands();
        h.select(5);
        assert_eq!(
            h.take_commands(),
            vec![QuestCommand::Select {
                quest: 5,
                need_marker: false
            }]
        );
        h.select(6);
        assert_eq!(
            h.take_commands(),
            vec![QuestCommand::Select {
                quest: 6,
                need_marker: true
            }]
        );
        assert_eq!(
            h.take_picked(),
            Some((QuestTag::Quest(6), true)),
            "to the maps"
        );
        h.select(6);
        h.select(99);
        assert_eq!(h.take_commands(), vec![], "active or unknown: nothing");
        assert_eq!(h.take_picked(), None);
    }

    fn accept(h: &mut QuestHost, id: u32) {
        h.apply(QuestUpdate::Add {
            quest: Box::new(Quest {
                id,
                log_state: 0,
                location: Vec::new(),
                name: Vec::new(),
                npc: Vec::new(),
                map_from: 0,
                marker: [10.0, 20.0],
                map_to: 81,
                description: Vec::new(),
                objectives: Vec::new(),
            }),
            accepted: true,
        });
    }

    fn selects(h: &mut QuestHost) -> Vec<u32> {
        h.take_commands()
            .into_iter()
            .filter_map(|c| match c {
                QuestCommand::Select { quest, .. } => Some(quest),
                _ => None,
            })
            .collect()
    }

    /// With the option on, an accepted quest gives the active quest back
    /// to the one before it, once; never with the option off, while
    /// observing, with no quest active before (none or deselected), when the
    /// one before is gone, or on a re-sent list entry (`80`).
    #[test]
    fn keep_current_is_one_guarded_ctos_20_per_accept() {
        let mut h = host(&[(5, 81, true)]);
        let _ = h.take_commands();
        accept(&mut h, 6);
        assert_eq!(selects(&mut h), Vec::<u32>::new(), "option off");
        h.set_qol(true, false);
        accept(&mut h, 7);
        assert_eq!(selects(&mut h), vec![6], "back to the one before");
        assert_eq!(h.take_picked(), Some((QuestTag::Quest(6), false)));
        assert_eq!(h.log.active, 6);
        h.set_observing(true);
        accept(&mut h, 8);
        assert_eq!(selects(&mut h), Vec::<u32>::new(), "observing");
        h.set_observing(false);
        h.log.active = 0;
        accept(&mut h, 9);
        assert_eq!(selects(&mut h), Vec::<u32>::new(), "none before");
        h.log.active = ql::DESELECTED;
        accept(&mut h, 10);
        assert_eq!(selects(&mut h), Vec::<u32>::new(), "deselected before");
        h.apply(QuestUpdate::Remove { id: 10 });
        h.log.active = 10;
        accept(&mut h, 11);
        assert_eq!(selects(&mut h), Vec::<u32>::new(), "the one before is gone");
        h.apply(QuestUpdate::Add {
            quest: Box::new(h.log.get(5).cloned().expect("quest 5")),
            accepted: false,
        });
        assert_eq!(
            selects(&mut h),
            Vec::<u32>::new(),
            "a list entry is no accept"
        );
    }

    /// After a map load, `CtoS 18` once for each quest without its
    /// details, within the window, with the option on, not while observing.
    #[test]
    fn missing_details_are_asked_once_per_map_load() {
        let mut h = host(&[(5, 81, true), (6, 82, true)]);
        let describes = |h: &mut QuestHost| -> Vec<u32> {
            h.take_commands()
                .into_iter()
                .filter_map(|c| match c {
                    QuestCommand::Describe { quest } => Some(quest),
                    _ => None,
                })
                .collect()
        };
        h.set_qol(false, true);
        h.fetch_missing_info(0);
        assert_eq!(describes(&mut h), Vec::<u32>::new(), "no map load yet");
        h.map_loaded();
        h.fetch_missing_info(100);
        assert_eq!(describes(&mut h), vec![5, 6]);
        h.fetch_missing_info(200);
        assert_eq!(describes(&mut h), Vec::<u32>::new(), "once per load");
        accept(&mut h, 7);
        h.fetch_missing_info(300);
        assert_eq!(describes(&mut h), vec![7], "a quest landing in the window");
        accept(&mut h, 8);
        h.fetch_missing_info(100 + FETCH_WINDOW_MS);
        assert_eq!(describes(&mut h), Vec::<u32>::new(), "the window closed");
        h.map_loaded();
        h.set_observing(true);
        h.fetch_missing_info(20_000);
        assert_eq!(describes(&mut h), Vec::<u32>::new(), "observing");
        h.set_observing(false);
        h.set_qol(false, false);
        h.map_loaded();
        h.fetch_missing_info(30_000);
        assert_eq!(describes(&mut h), Vec::<u32>::new(), "option off");
    }

    /// **THE MISSING-INFO FETCH WAITS FOR THE PLAYER IN THE
    /// WORLD** (GWToolbox: player position and no loading splash). Armed at
    /// a map load (`405`) while the map still loads, nothing goes out; once
    /// loaded, the window opens and both go. Fails when the fetch is sent at
    /// the `405`.
    #[test]
    fn the_missing_info_fetch_waits_for_the_loaded_world() {
        let mut h = host(&[(5, 81, true), (6, 82, true)]);
        h.set_qol(false, true);
        h.map_loaded();
        h.set_loading(true);
        h.fetch_missing_info(100);
        assert!(h.take_commands().is_empty(), "still loading");
        h.set_loading(false);
        h.fetch_missing_info(5_000);
        assert_eq!(
            h.take_commands(),
            vec![
                QuestCommand::Describe { quest: 5 },
                QuestCommand::Describe { quest: 6 }
            ]
        );
    }
}
