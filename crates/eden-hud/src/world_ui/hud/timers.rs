//! GWToolbox's Timer widget, `/age2` and its automatic print on `/age`'s reply,
//! the automatic `/age` on vanquish and the Latency widget, on the world HUD.
//! The rules are `eden_client::timers`; this module feeds them the session's
//! clock, map and effects, draws the widgets (`eden_ui::game::timer_widget`)
//! and writes the lines to the chat.
//!
//! **Sends**: only the automatic `/age` on vanquish (`GameSettings.cpp`
//! 1240–1241), behind its own switch, default off, through the chat's own
//! `CtoS 100` request. `/age2`, `/resettimer` and `/timerreset` are answered
//! here and never sent (GWToolbox's own commands, `ChatCommands.cpp` 1999,
//! `TimerWidget.cpp` 466–473).
//!
//! **A transfer** (`GameSrvTransfer`'s pre and post callbacks) is a new
//! session instance, mission or mission map kind seen here; the time printed on
//! leaving is the last frame's, the old map's.
//!
//! Source: GWToolbox++ `TimerWidget.cpp`,
//! `LatencyWidget.cpp`, `ChatCommands.cpp`, `GameSettings.cpp` (`origin/dev`
//! `090f4ef59`).

use std::time::Instant;

use eden_client::chat::{ChatTab, CommType, compose};
use eden_client::eden_text::{EdenText, template};
use eden_client::instance::OUTPOST;
use eden_client::options::{EdenPref, PrefId};
use eden_client::qol::gold_fps::{self, FpsMeter, GoldFpsPrefs};
use eden_client::timers::{
    self, AGE_COMMAND, DUNGEON_KIND, Entered, RunTimer, TimerCommand, TimersPrefs, colour,
    objectives,
};
use eden_client::ui_strings::{Language, StringService};
use eden_ui::game::timer_widget::{COLUMN_GAP, LATENCY_RECT, LINE_H, TIMER_RECT, TimerWidget};
use eden_ui::game::{Rect, Tree};

use super::super::{TimerClock, WorldRequest, WorldUi};
use eden_feeds::chat_feed::ChatFeedItem;

/// mission map kind 2: loading (`eden_client::instance`; GWToolbox's widgets
/// draw nothing while `InstanceType::Loading`).
const LOADING: u32 = 2;

/// GWCA `RegionType::ExplorableZone`: the zone kind GWToolbox's run rebase
/// is limited to.
const EXPLORABLE_ZONE_KIND: u32 = 2;

/// The timers' state between frames.
#[derive(Debug, Default)]
pub struct TimersHost {
    timer: Option<TimerWidget>,
    latency: Option<TimerWidget>,
    /// GWToolbox's Gold widget.
    gold: Option<TimerWidget>,
    /// GWToolbox's FPS widget.
    fps: Option<TimerWidget>,
    /// Its rate, and the last frame's time.
    fps_meter: FpsMeter,
    fps_last: Option<Instant>,
    run: RunTimer,
    /// `(instance, mission, map)` of the map last entered.
    entered: Option<(u64, Option<u32>, Option<u32>)>,
    mission: Option<u32>,
    map: Option<u32>,
    /// The last frame's clock and `GetTimer`, for a print between frames.
    clock: TimerClock,
    /// The Vanquish overlay's located foes (alive + stale) while it is on
    /// (`eden_maps::maps_hud`, handed over each frame), for the Ctrl+click line.
    pub vanquish_located: Option<usize>,
    last_timer_ms: u64,
    /// `GetDeepTimer`'s `start`: when the current aspect was first seen.
    deep_since: Option<Instant>,
    /// `cave_start`, the instance ms the Domain of
    /// Anguish cave's line arrived at (cleared at each transfer).
    pub doa_cave: Option<u32>,
    /// The entered map's zone kind, read at each transfer.
    kind: Option<u32>,
    /// A test's clock in place of `Instant::now`.
    now: Option<Instant>,
    language: Option<Language>,
    /// The shot page is up ([`SHOT_PAGE`]).
    shot: bool,
    /// The Vanquish widget, the screenshots, the Objective Timer.
    runs: runs::RunsHost,
    /// The widgets kept on the screen.
    fit: fit::ColumnFit,
    /// The chat lines written, for the tests.
    #[cfg(test)]
    printed: Vec<String>,
}

/// A widget's lines: text and colour, top first.
type Lines = Vec<(String, [u8; 4])>;

mod runs;
// The column kept on the screen.
mod fit;
// The Objective Timer's runs on disk.
mod history;

/// The Gold widget's frame name (placed by the user, `qol_layout`).
pub const GOLD_NAME: &str = "GoldWidget";
/// The FPS widget's.
pub const FPS_NAME: &str = "FpsWidget";
/// The Gold widget's first place: Dear `ImGui`'s spot for a window with no
/// saved place (60, 60), at its first width (`SetNextWindowSize(360, 90)`).
const GOLD_RECT: Rect = Rect::new(60.0, 60.0, 360.0, LINE_H);
/// **OURS**: the FPS widget's, beside the Gold widget rather than on it
/// (`SetNextWindowSize(140, 60)`).
const FPS_RECT: Rect = Rect::new(60.0 + 360.0 + COLUMN_GAP, 60.0, 140.0, LINE_H);

/// The widgets' shot page (`EDEN_UI_WORLD_SHOT`).
pub const SHOT_PAGE: &str = "hud_timers";

impl TimersHost {
    /// [`SHOT_PAGE`] opens: `WorldUi::timers_shot` fills it once the pass's
    /// language is known.
    pub fn open_shot(&mut self) {
        self.shot = true;
    }

    /// Any shot page: the shot widgets go.
    pub fn close_shot(&mut self, tree: &mut Tree) {
        self.shot = false;
        show(&mut self.timer, tree, None, TIMER_RECT, "TimerWidget");
        show(&mut self.latency, tree, None, LATENCY_RECT, "LatencyWidget");
        show(&mut self.gold, tree, None, GOLD_RECT, GOLD_NAME);
        show(&mut self.fps, tree, None, FPS_RECT, FPS_NAME);
        self.runs.close(tree);
    }
}

impl TimersHost {
    /// `GW::Map::GetMapID()`.
    pub fn set_mission(&mut self, mission: Option<u32>) {
        self.mission = mission;
    }

    /// The map id last set ([`Self::set_mission`]).
    pub const fn mission(&self) -> Option<u32> {
        self.mission
    }

    /// `GW::Map::GetInstanceTime()` as of the last frame, ms.
    pub const fn instance_ms(&self) -> Option<u32> {
        self.clock.instance_ms
    }

    /// The objective timer's newest run, for `LiveSplit`
    /// (`hud::trade_feed`'s `livesplit_frame`).
    pub fn newest_run(&self) -> Option<&eden_client::timers::objectives::ObjectiveSet> {
        self.runs.sets.last()
    }

    /// The instance type.
    pub fn set_mission_map(&mut self, map: Option<u32>) {
        self.map = map;
    }

    fn now(&self) -> Instant {
        self.now.unwrap_or_else(Instant::now)
    }

    /// The zone kind of the current map.
    fn zone_kind(&self) -> Option<u32> {
        let mission = self.mission?;
        eden_maps::maps_hud::map_tables().zone_kinds().kind(mission)
    }

    /// `info->type == RegionType::ExplorableZone` for the entered map.
    fn explorable_zone(&self) -> bool {
        self.kind == Some(EXPLORABLE_ZONE_KIND)
    }
}

impl WorldUi {
    /// One chat line from GWToolbox (`Log::Info`, `Log::Flash`): the global
    /// channel, the system sender, as the other `QoL` lines are written.
    fn timers_line(&mut self, text: &str) {
        #[cfg(test)]
        self.hud.timers.printed.push(text.to_owned());
        self.chat.system_text(CommType::Global.wire(), text);
    }

    fn timers_language(&self) -> Language {
        self.hud.timers.language.unwrap_or(Language(0))
    }

    /// `TimerWidget::PrintTimer`: "Time: h:mm:ss.cc" of `GetTimer()`.
    fn timers_print(&mut self) {
        let prefs = TimersPrefs::from_prefs(self.options.prefs()).timer;
        let host = &mut self.hud.timers;
        let now = host.now();
        let zone = host.explorable_zone();
        let ms = host.run.timer_ms(prefs, now, host.clock.instance_ms, zone);
        let line = timers::print_line(ms, self.timers_language());
        self.timers_line(&line);
    }

    /// GWToolbox's timer commands typed into the chat: answered here, never
    /// sent. `false`: not one of them.
    pub fn timers_command(&mut self, typed: &[u16]) -> bool {
        match timers::local_command(typed) {
            Some(TimerCommand::Age2) => self.timers_print(),
            Some(TimerCommand::ResetTimer { flash }) => {
                self.hud.timers.run.reset_next_loading_screen();
                if flash {
                    let text = template(EdenText::TimerResetting, self.timers_language());
                    self.timers_line(text);
                }
            }
            None => return false,
        }
        true
    }

    /// `GameSettings::OnServerMessage`: `/age`'s reply prints `/age2`
    /// (`auto_age2_on_age`, on by default). Prints only, sends nothing.
    pub fn timers_chat(&mut self, items: &[ChatFeedItem]) {
        // The Objective Timer's `MessageServer`.
        self.timers_server_messages(items);
        let prefs = TimersPrefs::from_prefs(self.options.prefs()).age;
        if !prefs.age2_on_age {
            return;
        }
        for item in items {
            if let ChatFeedItem::Message(m) = item
                && timers::is_age_reply(m.channel.0, &m.text.0)
            {
                self.timers_print();
            }
        }
    }

    /// `kVanquishComplete` (`StoC 251 VanquishMission`):
    /// `auto_age_on_vanquish` **sends** `/age` (`CtoS 100` with the manual
    /// selection, as `/age` typed would). Off by default; nothing is queued
    /// while off.
    pub fn timers_vanquished(&mut self) {
        // Its screenshot (`auto_screenshot_on_vanquish`).
        self.timers_completion(timers::Completion::Vanquish);
        if !TimersPrefs::from_prefs(self.options.prefs())
            .age
            .age_on_vanquish
        {
            return;
        }
        self.timers_send_age();
    }

    /// Ctrl+click on the Timer widget (`TimerWidget::Draw`
    /// 676–684, `click_to_print_time`): `PrintTimer` unless `/age`'s reply
    /// prints it (`auto_age2_on_age`), then **sends** `/age`. Whether
    /// `notify` was the widget's.
    pub fn timers_timer_click(&mut self, notify: eden_ui::game::Notify) -> bool {
        let eden_ui::game::Notify::Activated(frame) = notify else {
            return false;
        };
        if !self.hud.timers.timer.as_ref().is_some_and(|w| w.has(frame)) {
            return false;
        }
        if !self.alert_held() {
            return true;
        }
        if !TimersPrefs::from_prefs(self.options.prefs())
            .age
            .age2_on_age
        {
            self.timers_print();
        }
        tracing::info!("timer widget ctrl+click: /age (CtoS 100) sent");
        self.timers_send_age();
        true
    }

    /// `SendChat('/', L"age")`: `/age` as typed, with the manual selection.
    fn timers_send_age(&mut self) {
        let typed: Vec<u16> = AGE_COMMAND.encode_utf16().collect();
        if let Ok(compose::Outgoing::Send { agent, text }) =
            compose::compose(ChatTab::All, &typed, &[], self.selected)
        {
            self.requests.push(WorldRequest::Chat { agent, text });
        }
    }

    /// The Vanquish overlay's located foes for the Vanquish widget's
    /// Ctrl+click line (`None`: the overlay off).
    pub fn set_vanquish_located(&mut self, located: Option<usize>) {
        self.hud.timers.vanquish_located = located;
    }

    /// What hard mode has to be done on the current map, for its icon.
    pub const fn set_hard_mode_task(&mut self, task: eden_client::effects::HardModeTask) {
        self.effect_host.hard_mode = task;
    }

    /// Each frame: the transfers, then both widgets. `clock`: the session's
    /// (`None` offline: no instance time, no ping).
    pub fn timers_frame(
        &mut self,
        tree: &mut Tree,
        service: &StringService,
        clock: Option<TimerClock>,
    ) {
        let language = service.language();
        self.hud.timers.language = Some(language);
        let prefs = TimersPrefs::from_prefs(self.options.prefs());
        let effects: Vec<(u32, Option<u32>)> = self
            .effect_host
            .effects()
            .into_iter()
            .map(|(skill, left)| (skill.0, left.map(seconds_to_ms)))
            .collect();
        // The hard-mode icon's foes, always; GWToolbox's counter in their
        // number's place while the monitor's countdown (GWToolbox's widget
        // shown) and its switch are on.
        {
            let options = self.options.prefs();
            let timer = options.timers();
            let on = timer.effect_durations
                && options.get(PrefId::Eden(EdenPref::EffectVanquishCounter)) != 0;
            let counts = clock.map_or_default(|c| c.vanquish);
            self.effect_host
                .vanquish(tree, counts, on.then_some(timer.effect_text_px));
        }
        let print = self.hud.timers.frame(prefs, clock.unwrap_or_default());
        if print {
            let line = timers::print_line(self.hud.timers.last_timer_ms, language);
            self.timers_line(&line);
        }
        // The Timer's and the Latency widget's text sizes, read every frame.
        let sizes = eden_client::qol::text_size::WidgetTextSizes::from_prefs(self.options.prefs());
        // `click_to_print_time`: clickable only while Ctrl (the
        // Alert hold) is down with the switch on.
        let clickable = self.alert_held()
            && self
                .options
                .prefs()
                .get(PrefId::Eden(EdenPref::TimerClickPrint))
                != 0;
        let host = &mut self.hud.timers;
        let timer = host.timer_lines(prefs, &effects, language);
        show(&mut host.timer, tree, timer, TIMER_RECT, "TimerWidget");
        if let Some(w) = &host.timer {
            w.set_clickable(tree, clickable);
        }
        let latency = host.latency_lines(prefs);
        show(
            &mut host.latency,
            tree,
            latency,
            LATENCY_RECT,
            "LatencyWidget",
        );
        size_lines(host, tree, &sizes, prefs.timer.also_instance);
        // The Gold and FPS widgets.
        let gold = self.inventory_host.gold();
        let widgets = GoldFpsPrefs::from_prefs(self.options.prefs());
        self.hud
            .timers
            .gold_fps_frame(tree, widgets, gold, language);
        // The Vanquish widget and the Objective Timer.
        self.timers_runs_frame(tree, prefs, language);
        self.timers_fit(tree);
    }

    /// [`SHOT_PAGE`] in `service`'s language: both widgets with every line
    /// (invented values: a 12:34.5 run in Urgoz's Warren at 7 s of door,
    /// a Fire Jet's red phase, Edge of Extinction with 12 s left, 87 ms
    /// current and 142 ms average ping against the default threshold).
    pub fn timers_shot(&mut self, tree: &mut Tree, service: &StringService) {
        if !self.hud.timers.shot {
            return;
        }
        let language = service.language();
        let urgoz = timers::urgoz(timers::map::URGOZS_WARREN, true, 9_000, language);
        let trap = timers::traps(570, true, 15_000, language);
        let mut lines = vec![
            (
                timers::print_time(754_500, timers::DEFAULT_DECIMALS),
                colour::WHITE,
            ),
            (
                timers::print_time(1_021_300, timers::DEFAULT_DECIMALS),
                colour::WHITE,
            ),
        ];
        lines.extend(urgoz.into_iter().chain(trap).map(|l| (l.text, l.colour)));
        lines.extend(
            timers::spirits(&[(timers::skill::EDGE_OF_EXTINCTION, Some(12_400))], 1)
                .into_iter()
                .map(|t| (t, colour::WHITE)),
        );
        let red = timers::DEFAULT_RED_THRESHOLD;
        let ping = |p: u32| (format!("{p}ms"), timers::ping_colour(p, red));
        // The sizes as set (the run and instance lines).
        let sizes = eden_client::qol::text_size::WidgetTextSizes::from_prefs(self.options.prefs());
        let host = &mut self.hud.timers;
        show(
            &mut host.timer,
            tree,
            Some(lines),
            TIMER_RECT,
            "TimerWidget",
        );
        show(
            &mut host.latency,
            tree,
            Some(vec![ping(87), ping(142)]),
            LATENCY_RECT,
            "LatencyWidget",
        );
        size_lines(host, tree, &sizes, true);
        // The Gold and FPS widgets (12 plat 345 carried, 456 plat 789 in
        // storage; 60 frames a second), at their settings.
        let widgets = GoldFpsPrefs::from_prefs(self.options.prefs());
        let gold = gold_fps::gold_rows(12_345, 456_789, language);
        let fps = vec![(gold_fps::fps_line(60.0, language), widgets.fps.colour)];
        self.hud
            .timers
            .gold_fps_show(tree, Some(gold), Some(fps), widgets);
        // The Vanquish widget and the Objective Timer.
        self.runs_shot(tree, language);
        self.timers_fit(tree);
    }

    /// The Gold and FPS widgets' lines, for the tests.
    #[cfg(test)]
    pub fn gold_fps_text(&self, tree: &mut Tree) -> (Lines, Lines) {
        let host = &self.hud.timers;
        (
            host.gold.as_ref().map_or_default(|w| w.lines(tree)),
            host.fps.as_ref().map_or_default(|w| w.lines(tree)),
        )
    }

    /// The widgets' lines, for the tests and shots.
    #[cfg(test)]
    pub fn timers_text(&self, tree: &mut Tree) -> (Lines, Lines) {
        let host = &self.hud.timers;
        (
            host.timer.as_ref().map_or_default(|w| w.lines(tree)),
            host.latency.as_ref().map_or_default(|w| w.lines(tree)),
        )
    }
}

/// An effect's seconds left as `GetTimeRemaining`'s milliseconds.
fn seconds_to_ms(secs: f32) -> u32 {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a duration"
    )]
    let ms = (secs.max(0.0) * 1000.0) as u32;
    ms
}

/// The Timer's run (and instance) lines at `font_size`,
/// its extra timers at `font_size_extra_timers` (`TimerWidget::Draw`
/// 631–656), every Latency line at `text_size` (`LatencyWidget::Draw` 113).
fn size_lines(
    host: &mut TimersHost,
    tree: &mut Tree,
    sizes: &eden_client::qol::text_size::WidgetTextSizes,
    also_instance: bool,
) {
    if let Some(w) = host.timer.as_mut() {
        let main = usize::from(also_instance).saturating_add(1);
        let per_line: Vec<u32> = (0..w.len())
            .map(|i| {
                if i < main {
                    sizes.timer
                } else {
                    sizes.timer_extra
                }
            })
            .collect();
        w.set_sizes(tree, &per_line);
    }
    if let Some(w) = host.latency.as_mut() {
        w.set_sizes(tree, &vec![sizes.latency; w.len()]);
    }
}

/// Opens, fills or closes a widget.
fn show(
    slot: &mut Option<TimerWidget>,
    tree: &mut Tree,
    lines: Option<Lines>,
    rect: eden_ui::game::Rect,
    name: &'static str,
) {
    match lines {
        Some(lines) => slot
            .get_or_insert_with(|| TimerWidget::new(rect, name))
            .set(tree, &lines),
        None => {
            if let Some(widget) = slot.take() {
                widget.close(tree);
            }
        }
    }
}

impl TimersHost {
    /// A transfer seen this frame (`OnPreGameSrvTransfer` then
    /// `OnPostGameSrvTransfer`), and this frame's `GetTimer`. Returns
    /// whether the leave prints the old map's time.
    fn frame(&mut self, prefs: TimersPrefs, clock: TimerClock) -> bool {
        let now = self.now();
        self.clock = clock;
        let mut print = false;
        let key = (clock.instance, self.mission, self.map);
        if self.map != Some(LOADING) && self.entered != Some(key) {
            if self.entered.is_some() {
                print = self.run.leave(now, prefs.timer.print_zoning);
            }
            self.kind = self.zone_kind();
            let entered = Entered {
                explorable: self.map.is_some_and(|m| m != OUTPOST),
                dungeon: self.kind.map(|k| k == DUNGEON_KIND),
            };
            self.run.enter(now, entered, prefs.timer.never_reset);
            self.deep_since = None;
            self.doa_cave = None;
            self.entered = Some(key);
            // The Objective Timer's transfer and map load, after
            // the Timer's (its start point is the run's start).
            let dungeon =
                entered.dungeon == Some(true) || self.mission.is_some_and(objectives::is_level);
            let start = self.run.start_point(prefs.timer.instance_timer);
            // The region type, the map file and spawn, the
            // detail switch.
            let entry = runs::Transfer {
                mission: self.mission,
                explorable: entered.explorable,
                dungeon,
                start,
                zone_kind: self.kind,
                load: clock.load,
                detailed: prefs.run.detailed,
            };
            self.runs.transfer(now, entry);
        }
        if !print {
            let zone = self.explorable_zone();
            self.last_timer_ms = self.run.timer_ms(prefs.timer, now, clock.instance_ms, zone);
        }
        print
    }

    /// `TimerWidget::Draw`'s lines, `None` when it draws nothing.
    fn timer_lines(
        &mut self,
        prefs: TimersPrefs,
        effects: &[(u32, Option<u32>)],
        language: Language,
    ) -> Option<Lines> {
        let p = prefs.timer;
        let outpost = self.map == Some(OUTPOST);
        if !p.shown || self.map == Some(LOADING) || (p.hide_in_outpost && outpost) {
            return None;
        }
        let instance_ms = self.clock.instance_ms.unwrap_or(0);
        let mut lines = vec![(
            timers::print_time(self.last_timer_ms, p.decimals),
            colour::WHITE,
        )];
        if p.also_instance {
            lines.push((
                timers::print_time(u64::from(instance_ms), p.decimals),
                colour::WHITE,
            ));
        }
        let explorable = self.map.is_some_and(|m| m != OUTPOST);
        let mission = self.mission.unwrap_or(0);
        let now = self.now();
        let mut extra = |l: Option<timers::Line>| {
            if let Some(l) = l {
                lines.push((l.text, l.colour));
            }
        };
        if p.deep {
            let aspect = (mission == timers::map::THE_DEEP && explorable)
                .then(|| timers::deep_aspect(effects))
                .flatten();
            match aspect {
                Some(aspect) => {
                    let since = *self.deep_since.get_or_insert(now);
                    let secs = now.saturating_duration_since(since).as_secs();
                    extra(timers::deep(aspect, secs, language));
                }
                None => self.deep_since = None,
            }
        }
        // `GetDoATimer`, after the Deep's (GWToolbox's
        // order: Deep, DoA, Dhuum, Urgoz, traps).
        if p.doa {
            extra(timers::doa(
                mission,
                explorable,
                self.doa_cave,
                instance_ms,
                language,
            ));
        }
        if p.urgoz {
            extra(timers::urgoz(mission, explorable, instance_ms, language));
        }
        if p.traps {
            extra(timers::traps(mission, explorable, instance_ms, language));
        }
        if p.spirits && explorable {
            for text in timers::spirits(effects, p.spirit_mask) {
                lines.push((text, colour::WHITE));
            }
        }
        Some(lines)
    }

    /// `GoldWidget::Draw` and `FpsWidget::Draw`: each widget's lines while
    /// it is shown and the map is loaded (`GetIsMapLoaded`), at its text
    /// size and colour. The frame rate counts every frame, shown or not.
    fn gold_fps_frame(
        &mut self,
        tree: &mut Tree,
        prefs: GoldFpsPrefs,
        (carried, storage): (u32, u32),
        language: Language,
    ) {
        let now = self.now();
        if let Some(last) = self.fps_last.replace(now) {
            self.fps_meter
                .frame(now.saturating_duration_since(last).as_secs_f32());
        }
        let loaded = self.map != Some(LOADING);
        let gold =
            (prefs.gold.shown && loaded).then(|| gold_fps::gold_rows(carried, storage, language));
        let fps = (prefs.fps.shown && loaded).then(|| {
            let line = gold_fps::fps_line(self.fps_meter.rate(), language);
            vec![(line, prefs.fps.colour)]
        });
        self.gold_fps_show(tree, gold, fps, prefs);
    }

    /// Shows or closes the two widgets, each line at its text size; the
    /// gold rows' amounts after their sprites (`DrawCurrencyRow`).
    fn gold_fps_show(
        &mut self,
        tree: &mut Tree,
        gold: Option<[gold_fps::GoldRow; 2]>,
        fps: Option<Lines>,
        prefs: GoldFpsPrefs,
    ) {
        let labels = gold.as_ref().map(|rows| {
            rows.iter()
                .map(|r| (r.label.clone(), prefs.gold.colour))
                .collect()
        });
        show(&mut self.gold, tree, labels, GOLD_RECT, GOLD_NAME);
        if let (Some(w), Some(rows)) = (self.gold.as_mut(), gold) {
            w.set_amounts(tree, &rows.map(|r| r.amounts));
        }
        show(&mut self.fps, tree, fps, FPS_RECT, FPS_NAME);
        for (w, px) in [
            (self.gold.as_mut(), prefs.gold.text_px),
            (self.fps.as_mut(), prefs.fps.text_px),
        ] {
            if let Some(w) = w {
                let sizes = vec![px; w.len()];
                w.set_sizes(tree, &sizes);
            }
        }
    }

    /// `LatencyWidget::Draw`'s lines, `None` when it draws nothing.
    fn latency_lines(&self, prefs: TimersPrefs) -> Option<Lines> {
        let p = prefs.latency;
        if !p.shown || self.map == Some(LOADING) {
            return None;
        }
        let (current, average) = self.clock.ping;
        let line = |ping: u32| {
            (
                format!("{ping}ms"),
                timers::ping_colour(ping, p.red_threshold),
            )
        };
        let mut lines = vec![line(current)];
        if p.average {
            lines.push(line(average));
        }
        Some(lines)
    }
}

#[cfg(test)]
mod tests;
