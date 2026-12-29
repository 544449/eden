//! GWToolbox's Vanquish widget (`VanquishWidget.cpp`),
//! the automatic screenshots on a completion (`GameSettings.cpp`
//! 1240–1250, 2076–2079) and the Objective Timer's dungeon runs
//! (`ObjectiveTimerWindow.cpp`), on the world HUD. The rules are
//! `eden_client::timers` and `eden_client::timers::objectives`.
//!
//! **OURS**: both are drawn as shadowed lines at fixed places (GWToolbox's
//! are user-placed `ImGui` windows); the Objective Timer shows the current
//! (or last) run only, its header without the dungeon's name (the client's
//! map name is a string that lands later, not a literal this line can hold).
//!
//! **Sends**: only the Objective Timer's `auto_send_age` (`CheckSetDone`),
//! behind its own switch, default off, as the Timer's auto `/age`.
//!
//! Source: GWToolbox++ `VanquishWidget.cpp`,
//! `GameSettings.cpp`, `ObjectiveTimerWindow.cpp` (`origin/dev`
//! `090f4ef59`).
//!
//! The elite-area sets (`objectives::elite`) and their events
//! from the item feed (`158`, `431`, `188`, `189`, `384`), the chat (`94`),
//! the map messages (`270`) and the party feed (`47` with the agent's model).

use std::time::Instant;

use eden_client::chat::{ChatTab, compose};
use eden_client::eden_text::{EdenText, resolve, template};
use eden_client::options::{EdenPref, PrefId};
use eden_client::timers::objectives::elite::{
    self, DOA_ZONE_PREFIX, DOOR_CLOSING, DOOR_OPENING, DOOR_STAGE_START,
};
use eden_client::timers::objectives::record::RunRecord;
use eden_client::timers::objectives::{self, Event, Name, ObjectiveSet};
use eden_client::timers::{Completion, SHOT_DELAY, TimersPrefs, colour, vanquish_lines};
use eden_client::ui_strings::{Language, StringKey};
use eden_link::game::{ChatSender, ItemMessage};
use eden_ui::game::timer_widget::TimerWidget;
use eden_ui::game::{FrameId, Tree};

use super::super::super::{WorldRequest, WorldUi};
use super::{Lines, fit, show};
use eden_feeds::chat_feed::ChatFeedItem;

/// The Vanquish widget's first line (**OURS**: under the Latency widget).
pub(crate) const VANQUISH_RECT: eden_ui::game::Rect =
    eden_ui::game::Rect::new(16.0, 430.0, eden_ui::game::timer_widget::WIDTH, 18.0);
/// The Objective Timer's first line (**OURS**: under the Vanquish widget),
/// GWToolbox's first-use width (`ObjectiveTimerWindow::Draw`:
/// `SetNextWindowSize(ImVec2(300, 0), ImGuiCond_FirstUseEver)`;
/// at 250 a run's line ran past the widget at Small).
pub(crate) const OBJECTIVES_RECT: eden_ui::game::Rect =
    eden_ui::game::Rect::new(16.0, 480.0, OBJECTIVES_W, 18.0);
/// See [`OBJECTIVES_RECT`].
const OBJECTIVES_W: eden_ui::game::Unit = 300.0;
/// The current-run widget's first line (**OURS**: right of the list).
pub(crate) const CURRENT_RECT: eden_ui::game::Rect =
    eden_ui::game::Rect::new(16.0 + OBJECTIVES_W + 8.0, 480.0, OBJECTIVES_W, 18.0);

/// 100 ns ticks from 1601-01-01 to 1970-01-01, and per second.
const UNIX_EPOCH_TICKS: u64 = 116_444_736_000_000_000;
const TICKS_PER_SECOND: u64 = 10_000_000;
/// Seconds a day.
const DAY_SECONDS: u64 = 86_400;

/// A UTC `FILETIME` as Unix seconds.
fn unix_of(filetime: u64) -> u64 {
    filetime
        .saturating_sub(UNIX_EPOCH_TICKS)
        .checked_div(TICKS_PER_SECOND)
        .unwrap_or(0)
}

/// Unix seconds as a UTC `FILETIME`.
const fn filetime_of(unix: u64) -> u64 {
    UNIX_EPOCH_TICKS.saturating_add(unix.saturating_mul(TICKS_PER_SECOND))
}

/// The local day number of a UTC `FILETIME` (`tm_yday` / `tm_year`).
fn local_day(filetime: u64, offset: i64) -> u64 {
    unix_of(eden_client::qol::clock::local_filetime(filetime, offset))
        .checked_div(DAY_SECONDS)
        .unwrap_or(0)
}

/// A run read from disk as the window lists it (GWToolbox's
/// `from_disk` set: stopped, its saved times).
fn record_lines(
    r: &RunRecord,
    start: u64,
    wall: u64,
    offset: i64,
    p: eden_client::timers::RunPrefs,
    (language, months): (Language, &[String]),
) -> Lines {
    let failed = if r.failed {
        template(EdenText::ObjectiveFailed, language)
    } else {
        ""
    };
    let date = if p.start_date {
        format!(
            "{} - ",
            objectives::start_text(start, wall, offset, months, language)
        )
    } else {
        String::new()
    };
    let mut lines = vec![(
        format!(
            "{date}{}{failed}",
            objectives::print_time(r.duration, p.decimal)
        ),
        colour::WHITE,
    )];
    for o in &r.objectives {
        let mut line = "  ".repeat(usize::from(o.indent));
        line.push_str(&o.name);
        let started = o.status != objectives::Status::NotStarted;
        let ended = o.status == objectives::Status::Completed;
        if p.start_column {
            line.push_str("  ");
            line.push_str(&objectives::print_time(
                o.start.filter(|_| started),
                p.decimal,
            ));
        }
        if p.end_column {
            line.push_str("  ");
            line.push_str(&objectives::print_time(o.done.filter(|_| ended), p.decimal));
        }
        if p.time_column {
            line.push_str("  ");
            let time = o
                .start
                .zip(o.done.filter(|_| ended))
                .map(|(s, d)| d.saturating_sub(s));
            line.push_str(&objectives::print_time(time, p.decimal));
        }
        lines.push((line, colour::WHITE));
    }
    lines
}

/// One map entered, as [`RunsHost::transfer`] reads it.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Transfer {
    /// `GetMapID`.
    pub(super) mission: Option<u32>,
    /// Not an outpost.
    pub(super) explorable: bool,
    /// A dungeon (region type or a level of `DUNGEONS`).
    pub(super) dungeon: bool,
    /// The Timer widget's start point.
    pub(super) start: Option<Instant>,
    /// The map's region type.
    pub(super) zone_kind: Option<u32>,
    /// `InstanceLoadFile`'s map file and spawn point (`405 LoadMap`).
    pub(super) load: Option<(u32, [f32; 2])>,
    /// `show_detailed_objectives`.
    pub(super) detailed: bool,
}

/// The completions' and runs' state between frames.
#[derive(Debug, Default)]
pub(crate) struct RunsHost {
    vanquish: Option<TimerWidget>,
    objectives_widget: Option<TimerWidget>,
    /// `show_current_run_window`'s widget.
    current_widget: Option<TimerWidget>,
    /// The runs this session, newest last (`objective_sets`).
    pub(super) sets: Vec<ObjectiveSet>,
    /// Each set's start, a UTC `FILETIME` (`system_time`), in `sets`'
    /// order.
    started: Vec<u64>,
    /// Each set written to disk, in `sets`' order.
    saved: Vec<bool>,
    /// The runs on disk (`history`).
    store: super::history::RunsStore,
    /// `pending_screenshot`.
    shot_pending: Option<Instant>,
    /// The last map entered was a dungeon level (`in_dungeon`).
    in_dungeon: bool,
    /// The game's month names (`objectives::MONTH_NAMES`) and their language;
    /// an empty one has not decoded.
    months: Option<(Language, Vec<String>)>,
}

impl super::TimersHost {
    /// The month names ([`WorldUi::timers_months`]) while they are
    /// `language`'s, else none.
    pub(in crate::world_ui) fn month_names(&self, language: Language) -> &[String] {
        self.runs.month_names(language)
    }

    /// The column's rows, top first: the Timer and
    /// the Latency beside it, the Vanquish widget, the Objective Timer and
    /// its current run beside it.
    fn fit_rows(&self, tree: &Tree) -> [[Option<fit::Item>; 2]; 3] {
        let item = |w: &Option<TimerWidget>, name| fit::Item::of(w.as_ref(), tree, name);
        let runs = &self.runs;
        [
            [
                item(&self.timer, "TimerWidget"),
                item(&self.latency, "LatencyWidget"),
            ],
            [item(&runs.vanquish, "VanquishWidget"), None],
            [
                item(&runs.objectives_widget, "ObjectiveTimer"),
                item(&runs.current_widget, "ObjectiveTimerCurrentRun"),
            ],
        ]
    }
}

impl RunsHost {
    /// The `GameSrvTransfer` / `CheckIsMapLoaded` pair: leaving a dungeon
    /// for a non-dungeon map, or for an outpost, stops the runs; an
    /// explorable map starts its set (`AddObjectiveSet(map)`, at `start`, the
    /// Timer's start point) and is the current run's `InstanceLoadInfo`;
    /// the Domain of Anguish's map file starts its set from the spawn.
    pub(super) fn transfer(&mut self, now: Instant, entry: Transfer) {
        let Transfer {
            mission,
            explorable,
            dungeon,
            start,
            zone_kind,
            load,
            detailed,
        } = entry;
        if (self.in_dungeon && !dungeon) || !explorable {
            for set in &mut self.sets {
                set.stop(now);
            }
        }
        self.in_dungeon = dungeon;
        let run_start = start.unwrap_or(now);
        if let Some(mission) = mission.filter(|_| explorable) {
            if let Some(set) = elite::for_map(mission, zone_kind, run_start, now) {
                self.add(set, now);
            }
            if let Some(set) = self.sets.last_mut() {
                set.on_map(mission, now);
            }
        }
        if let Some((elite::DOA_MAP_FILE, spawn)) = load
            && let Some(set) = elite::doa(spawn, detailed, run_start, now)
        {
            self.add(set, now);
        }
    }

    /// `AddObjectiveSet(os)`: the older runs stop.
    fn add(&mut self, set: ObjectiveSet, now: Instant) {
        for old in &mut self.sets {
            old.stop(now);
        }
        self.sets.push(set);
        self.started.push(eden_client::player_stats::filetime_now());
        self.saved.push(false);
    }

    /// Whether a run is timing (`GetCurrentObjectiveSet`).
    fn current(&self) -> bool {
        self.sets.last().is_some_and(|s| s.active)
    }

    /// `ObjectiveTimerWindow::Event` on the current run. Whether it just
    /// completed (`CheckSetDone`).
    pub(super) fn event(&mut self, event: &Event<'_>, now: Instant) -> bool {
        self.sets.last_mut().is_some_and(|s| s.event(event, now))
    }

    /// Closes both widgets (any shot page).
    pub(super) fn close(&mut self, tree: &mut Tree) {
        show(
            &mut self.vanquish,
            tree,
            None,
            VANQUISH_RECT,
            "VanquishWidget",
        );
        show(
            &mut self.objectives_widget,
            tree,
            None,
            OBJECTIVES_RECT,
            "ObjectiveTimer",
        );
        show(
            &mut self.current_widget,
            tree,
            None,
            CURRENT_RECT,
            "ObjectiveTimerCurrentRun",
        );
    }

    /// `108 DungeonReward`: the current run's last level ends. Whether the
    /// run just completed (`CheckSetDone`).
    fn reward(&mut self, now: Instant) -> bool {
        self.sets.last_mut().is_some_and(|s| s.on_reward(now))
    }

    /// `SaveRuns` for the stopped sets not yet
    /// written (with `save_to_disk`), and `LoadRuns` once.
    fn save_stopped(&mut self, prefs: TimersPrefs) {
        if !prefs.run.save_runs {
            return;
        }
        self.store.load();
        for ((set, saved), &started) in self.sets.iter().zip(&mut self.saved).zip(&self.started) {
            if set.active || *saved {
                continue;
            }
            *saved = true;
            super::history::RunsStore::save(RunRecord::of(set, unix_of(started)));
        }
    }

    /// The Objective Timer's lines: the newest run (`"<duration>[ [Failed]]"`,
    /// then each level with its start / end / time columns); then the
    /// session's older runs, newest first, and the runs read from disk
    /// (today's, or all with `show_past_runs`: `IsFilteredOut`), each its
    /// header and its objectives (GWToolbox's window lists every run).
    fn objective_lines(
        &self,
        prefs: TimersPrefs,
        now: Instant,
        language: Language,
    ) -> Option<Lines> {
        let p = prefs.run;
        if !p.objectives {
            return None;
        }
        let mut lines = self.set_lines(self.sets.len().checked_sub(1)?, p, now, language)?;
        for i in (0..self.sets.len().saturating_sub(1)).rev() {
            lines.extend(self.set_lines(i, p, now, language).unwrap_or_default());
        }
        let wall = eden_client::player_stats::filetime_now();
        let offset = eden_platform::utc_offset_seconds(wall).unwrap_or(0);
        let today = local_day(wall, offset);
        for r in self.store.past.iter().rev() {
            let start = filetime_of(r.utc_start);
            if !p.past_runs && local_day(start, offset) != today {
                continue;
            }
            let texts = (language, self.month_names(language));
            lines.extend(record_lines(r, start, wall, offset, p, texts));
        }
        Some(lines)
    }

    /// The month names while they are `language`'s, else none.
    fn month_names(&self, language: Language) -> &[String] {
        self.months
            .as_ref()
            .filter(|(l, _)| *l == language)
            .map_or(&[], |(_, names)| names)
    }

    /// `show_current_run_window`'s lines: the running set only.
    fn current_lines(&self, prefs: TimersPrefs, now: Instant, language: Language) -> Option<Lines> {
        let p = prefs.run;
        if !(p.objectives && p.current_window) {
            return None;
        }
        let i = self.sets.len().checked_sub(1)?;
        self.sets.get(i).filter(|s| s.active)?;
        self.set_lines(i, p, now, language)
    }

    /// Set `i`'s header and objective lines.
    fn set_lines(
        &self,
        i: usize,
        p: eden_client::timers::RunPrefs,
        now: Instant,
        language: Language,
    ) -> Option<Lines> {
        let set = self.sets.get(i)?;
        let failed = if set.failed {
            template(EdenText::ObjectiveFailed, language)
        } else {
            ""
        };
        // `show_start_date_time`: `"<start> - "` first (`Draw` 1858).
        let start = self
            .started
            .get(i)
            .filter(|_| p.start_date)
            .map_or_default(|&t| {
                let wall = eden_client::player_stats::filetime_now();
                let offset = eden_platform::utc_offset_seconds(wall).unwrap_or(0);
                format!(
                    "{} - ",
                    objectives::start_text(t, wall, offset, self.month_names(language), language)
                )
            });
        let mut lines = vec![(
            format!(
                "{start}{}{failed}",
                objectives::print_time(Some(set.elapsed(now)), p.decimal)
            ),
            colour::WHITE,
        )];
        for o in &set.objectives {
            let mut line = "  ".repeat(usize::from(o.indent));
            match o.name {
                Name::Level(n) => {
                    line.push_str(&resolve(
                        EdenText::ObjectiveLevel,
                        Some(n.saturating_add(1)),
                        language,
                    ));
                }
                Name::Label(label) => line.push_str(label),
            }
            let started = o.status != objectives::Status::NotStarted;
            let ended = matches!(o.status, objectives::Status::Completed);
            if p.start_column {
                line.push_str("  ");
                line.push_str(&objectives::print_time(
                    o.start.filter(|_| started),
                    p.decimal,
                ));
            }
            if p.end_column {
                line.push_str("  ");
                line.push_str(&objectives::print_time(o.done.filter(|_| ended), p.decimal));
            }
            if p.time_column {
                line.push_str("  ");
                line.push_str(&objectives::print_time(
                    objectives::duration(o, set, now),
                    p.decimal,
                ));
            }
            lines.push((line, colour::WHITE));
        }
        Some(lines)
    }
}

impl WorldUi {
    /// A completion: its screenshot is due [`SHOT_DELAY`] later; a
    /// dungeon's ends the run (`DungeonReward`), with `CheckSetDone`'s
    /// `/age` (off by default) and the Timer's `SetRunCompleted`.
    pub fn timers_completion(&mut self, what: Completion) {
        let prefs = TimersPrefs::from_prefs(self.options.prefs());
        let now = self.hud.timers.now();
        if prefs.run.shoots(what) {
            self.hud.timers.runs.shot_pending = Some(now);
        }
        if what != Completion::Dungeon || !self.hud.timers.runs.reward(now) {
            return;
        }
        self.timers_run_done(prefs, now);
    }

    /// `CheckSetDone`'s tail: `auto_send_age` (off by default) and the
    /// Timer's `SetRunCompleted`.
    fn timers_run_done(&mut self, prefs: TimersPrefs, now: Instant) {
        if prefs.run.objective_age {
            self.timers_send_age();
        }
        let print = self
            .hud
            .timers
            .run
            .set_run_completed(now, prefs.timer, prefs.age.age2_on_age);
        if print {
            self.timers_print();
        }
    }

    /// The item feed's completions: `108 DungeonReward` and `151
    /// MissionRewardMedalFinalize` (`kDungeonComplete`, `kMissionComplete`).
    /// And the Objective Timer's events — `189` / `188` goals
    /// (`ObjectiveStarted` / `ObjectiveDone`), `384 ClockStart`
    /// (`CountdownStart` on the current map), `158`'s line
    /// (`DisplayDialogue`), `431` starting `0x8101` (`DoACompleteZone`).
    pub fn timers_item(&mut self, m: &ItemMessage) {
        use eden_link::game::{CharacterMisc, MiscMessage, MissionMessage};
        match m {
            ItemMessage::Service(CharacterMisc::DungeonReward { .. }) => {
                self.timers_completion(Completion::Dungeon);
            }
            ItemMessage::Mission(MissionMessage::MedalFinalize { .. }) => {
                self.timers_completion(Completion::Mission);
            }
            ItemMessage::Mission(MissionMessage::GoalUpdate { id, .. }) => {
                self.timers_objective(&Event::ObjectiveStarted(*id));
            }
            ItemMessage::Mission(MissionMessage::GoalComplete { id }) => {
                self.timers_objective(&Event::ObjectiveDone(*id));
            }
            ItemMessage::Mission(MissionMessage::ClockStart { .. }) => {
                let map = self.hud.timers.mission.unwrap_or(0);
                self.timers_objective(&Event::CountdownStart(map));
            }
            ItemMessage::Dialogue { line, .. } => {
                // The cave's line starts the DoA timer.
                let mission = self.hud.timers.mission.unwrap_or(0);
                if eden_client::timers::doa_cave_line(mission, &line.0) {
                    self.hud.timers.doa_cave = self.hud.timers.clock.instance_ms;
                }
                self.timers_objective(&Event::DisplayDialogue(&line.0));
            }
            ItemMessage::MissionText(MiscMessage::MissionTextData { text }) => {
                if let [DOA_ZONE_PREFIX, zone, ..] = text.0[..] {
                    self.timers_objective(&Event::DoACompleteZone(u32::from(zone)));
                }
            }
            _ => {}
        }
    }

    /// One Objective Timer event on the current run; a run it completes
    /// takes `CheckSetDone`'s tail.
    pub fn timers_objective(&mut self, event: &Event<'_>) {
        let now = self.hud.timers.now();
        // `show_debug_events` (`Event` 412-431): the current run's
        // events as info lines (Eden's event names, not GWToolbox's numbers).
        if self.hud.timers.runs.current()
            && TimersPrefs::from_prefs(self.options.prefs())
                .run
                .debug_events
        {
            let text = format!("Event: {event:?}");
            self.chat
                .system_text(eden_client::chat::CommType::Global.wire(), &text);
        }
        if self.hud.timers.runs.event(event, now) {
            let prefs = TimersPrefs::from_prefs(self.options.prefs());
            self.timers_run_done(prefs, now);
        }
    }

    /// `270 PropAnimation {tag, type, stage}` in an explorable
    /// (`ManipulateMapObject`): type 16 at stage 2 opens a door, type 3 at
    /// stage 2 closes one.
    pub fn timers_door(&mut self, tag: u16, kind: u8, stage: u32) {
        if self.hud.timers.map != Some(eden_client::instance::EXPLORABLE) {
            return;
        }
        let object = u32::from(tag);
        let event = match (kind, stage) {
            (DOOR_OPENING, DOOR_STAGE_START) => Event::DoorOpen(object),
            (DOOR_CLOSING, DOOR_STAGE_START) => Event::DoorClose(object),
            _ => return,
        };
        self.timers_objective(&event);
    }

    /// `47 UpdateTeamToken` of an NPC (`AgentUpdateAllegiance` with the
    /// agent's `player_number`): `model` is the agent's tagged model id.
    pub fn timers_allegiance(&mut self, model: u32, token: u32) {
        if let Some(model) = objectives::npc_model(model) {
            self.timers_objective(&Event::AgentUpdateAllegiance { model, bits: token });
        }
    }

    /// Ctrl + click on the Vanquish widget **sends** the
    /// count to team chat (`CtoS 100`, `#`, the player's own click; the
    /// widget takes clicks only while Ctrl is held). Whether `notify` was
    /// the widget's.
    pub fn timers_click(&mut self, notify: eden_ui::game::Notify) -> bool {
        let eden_ui::game::Notify::Activated(frame) = notify else {
            return false;
        };
        if !self
            .hud
            .timers
            .runs
            .vanquish
            .as_ref()
            .is_some_and(|w| w.has(frame))
        {
            return false;
        }
        if !self.alert_held() {
            return true;
        }
        let line = eden_client::timers::vanquish_report(
            self.hud.timers.clock.vanquish,
            self.hud.timers.vanquish_located,
        );
        let typed: Vec<u16> = line.encode_utf16().collect();
        if let Ok(compose::Outgoing::Send { agent, text }) =
            compose::compose(ChatTab::All, &typed, &[], self.selected)
        {
            tracing::info!("vanquish widget ctrl+click: team chat line (CtoS 100) sent");
            self.requests.push(WorldRequest::Chat { agent, text });
        }
        true
    }

    /// `MessageServer` (`94 CommFinalize`, the system's or a slot's): each
    /// such message's text. And a chat line with an agent sender (`95`,
    /// GWToolbox's `kWriteToChatLogWithSender`) is a `DisplayDialogue` too
    /// (GWToolbox `16c1bbebf`, `ObjectiveTimerWindow.cpp` 378: the Domain of
    /// Anguish's Tendrils line arrives in chat only).
    pub fn timers_server_messages(&mut self, items: &[ChatFeedItem]) {
        for item in items {
            let ChatFeedItem::Message(m) = item else {
                continue;
            };
            match m.sender {
                ChatSender::System | ChatSender::Slot(_) => {
                    self.timers_objective(&Event::ServerMessage(&m.text.0));
                }
                ChatSender::Agent { .. } => {
                    self.timers_objective(&Event::DisplayDialogue(&m.text.0));
                }
                // `96` / `97` (and a sender a later link adds:
                // `#[non_exhaustive]`) raise neither.
                _ => {}
            }
        }
    }

    /// `GameSettings::Update`: a screenshot due now, once (`GW::UI::Screenshot`
    /// becomes the viewer's readback, `map_view::auto_shot`).
    pub fn take_screenshot_request(&mut self) -> bool {
        let host = &mut self.hud.timers;
        let now = host.now();
        let due = host
            .runs
            .shot_pending
            .is_some_and(|at| now.saturating_duration_since(at) > SHOT_DELAY);
        if due {
            host.runs.shot_pending = None;
        }
        due
    }

    /// Each frame: the month names for the runs' start dates and a new Hero
    /// Builds team's name, asked for while either can show and until every one
    /// has decoded, again after a language change.
    pub fn timers_months(&mut self, res: &mut eden_ui::game::Resources) {
        let run = TimersPrefs::from_prefs(self.options.prefs()).run;
        let hero_builds = self.options.pref(PrefId::Eden(EdenPref::HeroBuildsWindow)) != 0;
        if !(hero_builds || (run.objectives && run.start_date)) {
            return;
        }
        let language = res.strings().language();
        let runs = &mut self.hud.timers.runs;
        if runs
            .months
            .as_ref()
            .is_some_and(|(l, names)| *l == language && names.iter().all(|n| !n.is_empty()))
        {
            return;
        }
        let names = objectives::MONTH_NAMES
            .map(|id| {
                super::super::travel::text_of(res, StringKey::Id(id))
                    .map_or_else(String::new, |t| t.into_iter().collect())
            })
            .collect();
        runs.months = Some((language, names));
    }

    /// The Vanquish widget and the Objective Timer, each frame.
    pub(super) fn timers_runs_frame(
        &mut self,
        tree: &mut Tree,
        prefs: TimersPrefs,
        language: Language,
    ) {
        let hard_mode = self.party_host.hard_mode();
        let ctrl = self.alert_held();
        let host = &mut self.hud.timers;
        let explorable = host
            .map
            .is_some_and(|m| m != eden_client::instance::OUTPOST)
            && host.map != Some(super::LOADING);
        let vanquish = prefs
            .run
            .vanquish
            .then(|| vanquish_lines(host.clock.vanquish, explorable, hard_mode, language))
            .flatten()
            .map(|[header, count]| vec![(header, colour::WHITE), (count, colour::WHITE)]);
        show(
            &mut host.runs.vanquish,
            tree,
            vanquish,
            VANQUISH_RECT,
            "VanquishWidget",
        );
        // Clickable only while Ctrl (the Alert hold) is
        // down.
        if let Some(w) = &host.runs.vanquish {
            w.set_clickable(tree, ctrl);
        }
        let now = host.now();
        // The stopped runs to disk.
        host.runs.save_stopped(prefs);
        let loading = host.map == Some(super::LOADING);
        let lines = (!loading)
            .then(|| host.runs.objective_lines(prefs, now, language))
            .flatten()
            .map(|l| host.fit.cut(l));
        show(
            &mut host.runs.objectives_widget,
            tree,
            lines,
            OBJECTIVES_RECT,
            "ObjectiveTimer",
        );
        // `show_current_run_window` (**OURS** place: right of the list).
        let current = (!loading)
            .then(|| host.runs.current_lines(prefs, now, language))
            .flatten();
        show(
            &mut host.runs.current_widget,
            tree,
            current,
            CURRENT_RECT,
            "ObjectiveTimerCurrentRun",
        );
    }

    /// The shot page's half (`hud_timers`): the Vanquish widget at an
    /// invented 37 of 112, and an invented Urgoz's Warren run in its fourth
    /// zone (now 12:34).
    pub(super) fn runs_shot(&mut self, tree: &mut Tree, language: Language) {
        let prefs = TimersPrefs {
            run: eden_client::timers::RunPrefs {
                objectives: true,
                start_column: true,
                end_column: true,
                time_column: true,
                ..Default::default()
            },
            ..Default::default()
        };
        let vanquish = vanquish_lines((37, 75), true, true, language)
            .map(|[header, count]| vec![(header, colour::WHITE), (count, colour::WHITE)]);
        let runs = &mut self.hud.timers.runs;
        show(
            &mut runs.vanquish,
            tree,
            vanquish,
            VANQUISH_RECT,
            "VanquishWidget",
        );
        let t0 = Instant::now();
        let at = |s: u64| {
            t0.checked_add(std::time::Duration::from_secs(s))
                .unwrap_or(t0)
        };
        // An Urgoz's Warren run (zone doors at 1:30, 3:05 and
        // 6:40).
        let mut set = elite::urgoz(t0, t0);
        for (door, s) in elite::door::URGOZ_ZONES.into_iter().zip([90, 185, 400]) {
            set.event(&Event::DoorOpen(door), at(s));
        }
        runs.sets = vec![set];
        let lines = runs
            .objective_lines(prefs, at(754), language)
            .map(|l| self.hud.timers.fit.cut(l));
        let runs = &mut self.hud.timers.runs;
        show(
            &mut runs.objectives_widget,
            tree,
            lines,
            OBJECTIVES_RECT,
            "ObjectiveTimer",
        );
    }

    /// The timers' column kept on the screen (a
    /// move it makes is not the user's: not saved).
    pub(super) fn timers_fit(&mut self, tree: &mut Tree) {
        let host = &mut self.hud.timers;
        let objectives = host
            .runs
            .objectives_widget
            .as_ref()
            .and_then(TimerWidget::body_frame);
        let rows = host.fit_rows(tree);
        // The other widgets (Gold, FPS, ...) kept clear.
        let column: Vec<FrameId> = rows
            .iter()
            .flatten()
            .flatten()
            .map(super::fit::Item::body)
            .collect();
        let around = fit::Around::find(tree, &column, objectives);
        // The lines past the room go this frame (the next frame's lines
        // come cut, `ColumnFit::cut`).
        if let Some(n) = host.fit.room(tree, &rows, &around)
            && let Some(w) = host.runs.objectives_widget.as_mut()
        {
            w.truncate(tree, n.max(1));
        }
        let rows = host.fit_rows(tree);
        for name in host.fit.place(tree, &rows, &around) {
            self.hud.qol.host_moved(tree, name);
        }
        // The column's widgets are the
        // fit's to place, not their default place's rule.
        for name in rows.iter().flatten().flatten().map(fit::Item::name) {
            self.hud.qol.host_claims(tree, name);
        }
    }

    /// The runs' widgets' lines, for the tests.
    #[cfg(test)]
    pub fn runs_text(&self, tree: &mut Tree) -> (Lines, Lines) {
        let runs = &self.hud.timers.runs;
        (
            runs.vanquish.as_ref().map_or_default(|w| w.lines(tree)),
            runs.objectives_widget
                .as_ref()
                .map_or_default(|w| w.lines(tree)),
        )
    }
}

#[cfg(test)]
mod tests;
