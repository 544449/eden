//! GWToolbox's Timer widget
//! (`Widgets/TimerWidget.cpp`), its `/age2` and auto `/age2` on `/age`
//! (`ChatCommands.cpp` 1999 / 2355, `GameSettings.cpp` 2322–2334), the auto
//! `/age` on vanquish (`GameSettings.cpp` 1240–1241) and the Latency
//! widget (`Widgets/LatencyWidget.cpp`). The rules only, pure; the HUD
//! (`eden-cli`'s `world_ui::hud::timers`) feeds and draws them.
//!
//! **The instance time** is `GW::Map::GetInstanceTime` (GWCA's
//! `instance_timer`), which `StoC 31` seeds with the instance's age and `StoC 30`
//! advances. Eden's is `eden_client::world::World::now` once `is_seeded`.
//! GWToolbox's `instance_timer_valid` is set by that same `31` (its
//! `InstanceTimer` callback) and cleared at each transfer: Eden's "seeded".
//!
//! The `DoA` cave timer ([`doa`], keyed on
//! `DisplayDialogue`'s `0x5765`, [`doa_cave_line`]). **Not ported**: the Dhuum
//! timer (GWToolbox's own `GetDhuumTimer` is `// todo: implement` and returns
//! false: the box draws nothing), the per-spirit
//! switches (GWToolbox's defaults are kept: Edge of Extinction and
//! Quickening Zephyr), the stop/print at objective completion (the
//! objective timers), Ctrl+click printing, and the text sizes.
//!
//! Source: transcribed from GWToolbox++ `TimerWidget.cpp`,
//! `ChatCommands.cpp`, `GameSettings.cpp`, `LatencyWidget.cpp` and GWCA's
//! `Constants/Maps.h` / `Constants/Skills.h` ids (`origin/dev` `090f4ef59`).
//! Skill and map ids are checked by `client_ids`; the chat channel is GWCA's.

use std::time::{Duration, Instant};

use crate::eden_text::{EdenText, template};
use crate::options::{EdenPref, OptionsPrefs, PrefId};
use crate::ui_strings::Language;

/// GWToolbox's `PrintTimer` decimals (`print_time(GetTimer, 2, …)`).
pub const PRINT_DECIMALS: u32 = 2;

/// GWToolbox's decimals slider (`std::clamp(show_decimals, 0, 3)`).
pub const MAX_DECIMALS: u32 = 3;

/// `TimerWidget::Settings::show_decimals`'s default.
pub const DEFAULT_DECIMALS: u32 = 1;

/// `LatencyWidget::Settings::red_threshold`'s default and slider end.
pub const DEFAULT_RED_THRESHOLD: u32 = 250;
/// The red threshold slider's end (`SliderInt(…, 0, 1000)`).
pub const MAX_RED_THRESHOLD: u32 = 1000;

/// GWToolbox's rare-case rebase: a run older than the instance by more than
/// this is re-started at the instance's start (`GetRunTimeElapsed`, `5000ms`).
const REBASE_SLACK: Duration = Duration::from_millis(5000);

/// GWCA `MapID`s the extra timers name.
pub mod map {
    /// `Urgozs_Warren`.
    pub const URGOZS_WARREN: u32 = 266;
    /// `The_Deep`.
    pub const THE_DEEP: u32 = 307;
    /// `Domain_of_Anguish` in GWCA; the client names map 474 "Gate of Anguish" (`client_ids`).
    pub const DOMAIN_OF_ANGUISH: u32 = 474;
}

/// `CAVE_SPAWN_INTERVALS` (`TimerWidget.cpp` 99): the
/// Domain of Anguish cave's twelve waves, seconds apart.
pub const CAVE_SPAWN_INTERVALS: [u32; 12] = [12, 12, 12, 12, 12, 12, 10, 10, 10, 10, 10, 10];

/// The cave's `DisplayDialogue` line: its second unit (`packet->message[1]`).
pub const DOA_CAVE_WORD: u16 = 0x5765;

/// `DisplayDialogue`'s cave check (`TimerWidget.cpp`
/// 397–406): on the Domain of Anguish, a line whose second unit is
/// [`DOA_CAVE_WORD`] starts the cave (`cave_start = GetInstanceTime`).
#[must_use]
pub fn doa_cave_line(mission: u32, units: &[u16]) -> bool {
    mission == map::DOMAIN_OF_ANGUISH && units.get(1) == Some(&DOA_CAVE_WORD)
}

/// `GetDoATimer` (`TimerWidget.cpp` 292–331): from the
/// cave's start (instance ms), the current wave and the seconds to the next,
/// `"Wave %d: %d"` in white; none past the twelfth wave, outside the Domain
/// of Anguish's explorable, or before the cave started.
#[must_use]
pub fn doa(
    mission: u32,
    explorable: bool,
    cave_start: Option<u32>,
    instance_ms: u32,
    language: Language,
) -> Option<Line> {
    if !explorable || mission != map::DOMAIN_OF_ANGUISH {
        return None;
    }
    let start = cave_start.filter(|&s| s != 0)?;
    let mut since = instance_ms
        .wrapping_sub(start)
        .checked_div(1000)
        .unwrap_or(0);
    let mut wave = 0usize;
    for &interval in &CAVE_SPAWN_INTERVALS {
        if since < interval {
            break;
        }
        since = since.saturating_sub(interval);
        wave = wave.saturating_add(1);
    }
    let interval = CAVE_SPAWN_INTERVALS.get(wave)?;
    let left = interval.saturating_sub(since);
    Some(Line {
        text: template(EdenText::TimerDoaWave, language)
            .replace("%num1%", &wave.saturating_add(1).to_string())
            .replace("%num2%", &left.to_string()),
        colour: colour::WHITE,
    })
}

/// GWCA `RegionType::Dungeon`: the zone kind
/// (`eden_client::instance::ZoneKinds`) of a dungeon level. Kind 18 is also one
/// of the account join's explorable kinds (`instance.rs`).
pub const DUNGEON_KIND: u32 = 18;

/// GWCA `SkillID`s the extra timers read on the player.
pub mod skill {
    /// `Edge_of_Extinction`.
    pub const EDGE_OF_EXTINCTION: u32 = 464;
    /// `Quickening_Zephyr`.
    pub const QUICKENING_ZEPHYR: u32 = 475;
    /// `Aspect_of_Exhaustion`.
    pub const ASPECT_OF_EXHAUSTION: u32 = 1288;
    /// `Aspect_of_Depletion_energy_loss`.
    pub const ASPECT_OF_DEPLETION: u32 = 1295;
    /// `Scorpion_Aspect`.
    pub const SCORPION_ASPECT: u32 = 1298;
    /// The other `spirit_effects` (GWCA
    /// `SkillID`s).
    pub const FAMINE: u32 = 997;
    /// `Symbiosis`.
    pub const SYMBIOSIS: u32 = 468;
    /// `Winnowing`.
    pub const WINNOWING: u32 = 463;
    /// `Union`.
    pub const UNION: u32 = 911;
    /// `Shelter`.
    pub const SHELTER: u32 = 982;
    /// `Displacement`.
    pub const DISPLACEMENT: u32 = 1249;
    /// `Life`.
    pub const LIFE: u32 = 1251;
    /// `Recuperation`.
    pub const RECUPERATION: u32 = 981;
    /// `Winds`.
    pub const WINDS: u32 = 2422;
    /// `Frozen_Soil`.
    pub const FROZEN_SOIL: u32 = 471;
}

/// `TimerWidget`'s spirit timers (`spirit_effects`, `TimerWidget.cpp`
/// 62-75): the skill, its label and its switch
/// (`spirit_effects_enabled`, Edge of Extinction and Quickening Zephyr on).
pub const SPIRITS: [(u32, &str, EdenPref); 12] = [
    (skill::EDGE_OF_EXTINCTION, "EoE", EdenPref::TimerSpiritEoe),
    (skill::QUICKENING_ZEPHYR, "QZ", EdenPref::TimerSpiritQz),
    (skill::FAMINE, "Famine", EdenPref::TimerSpiritFamine),
    (
        skill::SYMBIOSIS,
        "Symbiosis",
        EdenPref::TimerSpiritSymbiosis,
    ),
    (
        skill::WINNOWING,
        "Winnowing",
        EdenPref::TimerSpiritWinnowing,
    ),
    (skill::UNION, "Union", EdenPref::TimerSpiritUnion),
    (skill::SHELTER, "Shelter", EdenPref::TimerSpiritShelter),
    (
        skill::DISPLACEMENT,
        "Displacement",
        EdenPref::TimerSpiritDisplacement,
    ),
    (skill::LIFE, "Life", EdenPref::TimerSpiritLife),
    (
        skill::RECUPERATION,
        "Recuperation",
        EdenPref::TimerSpiritRecuperation,
    ),
    (skill::WINDS, "Winds", EdenPref::TimerSpiritWinds),
    (
        skill::FROZEN_SOIL,
        "Frozen Soil",
        EdenPref::TimerSpiritFrozenSoil,
    ),
];

/// `TimerWidget::Settings`, the shown switch and `print_time_zoning`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "GWToolbox's switches, one each"
)]
pub struct TimerPrefs {
    /// Shown (`visible`, default off).
    pub shown: bool,
    /// `hide_in_outpost` (off).
    pub hide_in_outpost: bool,
    /// `use_instance_timer` (off: the real-time run timer).
    pub instance_timer: bool,
    /// `never_reset` (off).
    pub never_reset: bool,
    /// `also_show_instance_timer` (off).
    pub also_instance: bool,
    /// `show_decimals` (1).
    pub decimals: u32,
    /// `print_time_zoning` (off).
    pub print_zoning: bool,
    /// `show_deep_timer` (on).
    pub deep: bool,
    /// `show_urgoz_timer` (on).
    pub urgoz: bool,
    /// `show_doa_timer` (on).
    pub doa: bool,
    /// `show_dungeon_traps_timer` (on).
    pub traps: bool,
    /// `show_spirit_timers` (on).
    pub spirits: bool,
    /// `spirit_effects_enabled`, bit `i`
    /// [`SPIRITS`] row `i`.
    pub spirit_mask: u32,
    /// `stop_at_objective_completion` (on).
    pub stop_at_objective: bool,
    /// `print_time_objective` (on).
    pub print_objective: bool,
}

/// GWToolbox's Vanquish widget (shown; `VanquishWidget` has no
/// settings), the automatic screenshots (`GameSettings.h` 135–137, each
/// off) and the Objective Timer window (`ObjectiveTimerWindow.h` 48–53).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "GWToolbox's switches, one each"
)]
pub struct RunPrefs {
    /// `VanquishWidget` shown (off).
    pub vanquish: bool,
    /// `auto_screenshot_on_vanquish` (off).
    pub shot_vanquish: bool,
    /// `auto_screenshot_on_mission_complete` (off).
    pub shot_mission: bool,
    /// `auto_screenshot_on_dungeon_complete` (off).
    pub shot_dungeon: bool,
    /// `auto_screenshot_on_title_maxed` (off).
    pub shot_title: bool,
    /// `auto_screenshot_on_boss_kill`.
    pub shot_boss: bool,
    /// `ObjectiveTimerWindow` shown (off).
    pub objectives: bool,
    /// `show_decimal` (off).
    pub decimal: bool,
    /// `show_start_column` (on).
    pub start_column: bool,
    /// `show_end_column` (on).
    pub end_column: bool,
    /// `show_time_column` (on).
    pub time_column: bool,
    /// `auto_send_age` (off): **sends** `/age` when a set completes.
    pub objective_age: bool,
    /// `show_detailed_objectives` (on).
    pub detailed: bool,
    /// `show_start_date_time` (off): the run's start before its time.
    pub start_date: bool,
    /// `show_debug_events` (off): each event of the current run as a
    /// chat line.
    pub debug_events: bool,
    /// `save_to_disk` (on): stopped runs saved, past runs loaded.
    pub save_runs: bool,
    /// `show_past_runs` (off): runs read from disk of other days shown.
    pub past_runs: bool,
    /// `show_current_run_window` (off): the current run in its own
    /// widget.
    pub current_window: bool,
}

/// `LatencyWidget::Settings` and its shown switch.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LatencyPrefs {
    /// Shown (`visible`, default off).
    pub shown: bool,
    /// `show_avg_ping` (off).
    pub average: bool,
    /// `red_threshold` (250).
    pub red_threshold: u32,
}

/// `GameSettings`' two `/age` switches.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AgePrefs {
    /// `auto_age2_on_age` (on): `/age`'s reply prints `/age2`. Local only.
    pub age2_on_age: bool,
    /// `auto_age_on_vanquish` (off): **sends** `/age` (`CtoS 100`) when a
    /// vanquish completes. The one automatic send here.
    pub age_on_vanquish: bool,
}

/// The three groups, read from the options.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TimersPrefs {
    /// The Timer widget.
    pub timer: TimerPrefs,
    /// The Latency widget.
    pub latency: LatencyPrefs,
    /// The automatic `/age` on vanquish.
    pub age: AgePrefs,
    /// The run: objective timers, screenshots and the run's sends.
    pub run: RunPrefs,
}

impl TimersPrefs {
    /// The prefs as the options hold them.
    #[must_use]
    pub fn from_prefs(prefs: &OptionsPrefs) -> Self {
        let get = |p| prefs.get(PrefId::Eden(p));
        let on = |p| get(p) != 0;
        Self {
            timer: TimerPrefs {
                shown: on(EdenPref::TimerWidget),
                hide_in_outpost: on(EdenPref::TimerHideOutpost),
                instance_timer: on(EdenPref::TimerInstance),
                never_reset: on(EdenPref::TimerNeverReset),
                also_instance: on(EdenPref::TimerAlsoInstance),
                decimals: get(EdenPref::TimerDecimals).min(MAX_DECIMALS),
                print_zoning: on(EdenPref::TimerPrintZoning),
                deep: on(EdenPref::TimerDeep),
                urgoz: on(EdenPref::TimerUrgoz),
                doa: on(EdenPref::TimerDoa),
                traps: on(EdenPref::TimerTraps),
                spirits: on(EdenPref::TimerSpirits),
                spirit_mask: SPIRITS
                    .iter()
                    .enumerate()
                    .filter(|&(_, &(_, _, p))| on(p))
                    .fold(0, |m, (i, _)| m | 1 << i),
                stop_at_objective: on(EdenPref::TimerStopAtObjective),
                print_objective: on(EdenPref::TimerPrintObjective),
            },
            latency: LatencyPrefs {
                shown: on(EdenPref::LatencyWidget),
                average: on(EdenPref::LatencyAverage),
                red_threshold: get(EdenPref::LatencyRedThreshold),
            },
            age: AgePrefs {
                age2_on_age: on(EdenPref::AutoAge2OnAge),
                age_on_vanquish: on(EdenPref::AutoAgeOnVanquish),
            },
            run: RunPrefs {
                vanquish: on(EdenPref::VanquishWidget),
                shot_vanquish: on(EdenPref::ShotOnVanquish),
                shot_mission: on(EdenPref::ShotOnMission),
                shot_dungeon: on(EdenPref::ShotOnDungeon),
                shot_title: on(EdenPref::ShotOnTitleMaxed),
                shot_boss: on(EdenPref::ShotOnBossKill),
                objectives: on(EdenPref::ObjectiveTimer),
                decimal: on(EdenPref::ObjectiveDecimal),
                start_column: on(EdenPref::ObjectiveStartColumn),
                end_column: on(EdenPref::ObjectiveEndColumn),
                time_column: on(EdenPref::ObjectiveTimeColumn),
                objective_age: on(EdenPref::ObjectiveAutoAge),
                detailed: on(EdenPref::ObjectiveDetailed),
                start_date: on(EdenPref::ObjectiveStartDate),
                debug_events: on(EdenPref::ObjectiveDebugEvents),
                save_runs: on(EdenPref::ObjectiveSaveRuns),
                past_runs: on(EdenPref::ObjectivePastRuns),
                current_window: on(EdenPref::ObjectiveCurrentRunWindow),
            },
        }
    }
}

/// `GameSettings::Update`: a pending screenshot is taken this long after its
/// event (`TIMER_DIFF(pending_screenshot) > 250`).
pub const SHOT_DELAY: Duration = Duration::from_millis(250);

/// The completions the automatic screenshots follow (`OnPostUIMessage`):
/// `kVanquishComplete` (`251`), `kMissionComplete` (`151
/// MissionRewardMedalFinalize`) and `kDungeonComplete` (`108 DungeonReward`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Completion {
    /// A vanquish.
    Vanquish,
    /// A mission.
    Mission,
    /// A dungeon.
    Dungeon,
    /// A title at its top tier (`kTitleProgressUpdated`,
    /// `GameSettings.cpp` 1189–1199); no run ends.
    TitleMaxed,
    /// A boss died (`OnUpdateAgentState`, `GameSettings.cpp`
    /// 2193–2203, [`boss_killed`]); no run ends.
    BossKill,
}

/// `OnUpdateAgentState`'s test: an agent with the boss glow
/// (`GetHasBossGlow`), not dead before (`was_dead`), whose new `StoC 241`
/// state has the dead bit (`0x10`).
#[must_use]
pub const fn boss_killed(glowing: bool, was_dead: bool, state: u32) -> bool {
    glowing && !was_dead && state & crate::agent_stats::STATUS_DEAD != 0
}

impl RunPrefs {
    /// Whether `what` takes a screenshot.
    #[must_use]
    pub const fn shoots(&self, what: Completion) -> bool {
        match what {
            Completion::Vanquish => self.shot_vanquish,
            Completion::Mission => self.shot_mission,
            Completion::Dungeon => self.shot_dungeon,
            Completion::TitleMaxed => self.shot_title,
            Completion::BossKill => self.shot_boss,
        }
    }
}

/// `VanquishWidget::Draw`: `"Vanquished"` and `"killed / killed + to kill"`,
/// only in a hard-mode explorable with foes left to kill.
#[must_use]
pub fn vanquish_lines(
    (killed, active): (u32, u32),
    explorable: bool,
    hard_mode: bool,
    language: Language,
) -> Option<[String; 2]> {
    if !explorable || !hard_mode || active == 0 {
        return None;
    }
    Some([
        template(EdenText::VanquishHeader, language).to_owned(),
        format!("{killed} / {}", active.saturating_add(killed)),
    ])
}

/// `VanquishWidget::Draw`'s Ctrl+click line, sent to team
/// chat (`SendChat('#', …)`): `"#We have vanquished N foe(s)! M foe(s)
/// remaining."`, with `", K located."` when the Vanquish overlay has located
/// foes (`VanquishWidget.cpp :55-75`: `located = alive + stale > 0`). GWToolbox's
/// own English (**not translated**: GWToolbox sends it as written).
/// `located` is `None` while the overlay is off (GWToolbox reports its last
/// counts, frozen, while it is off).
#[must_use]
pub fn vanquish_report((killed, to_kill): (u32, u32), located: Option<usize>) -> String {
    let foes = |n: u32| if n == 1 { "foe" } else { "foes" };
    match located.filter(|&n| n > 0) {
        Some(n) => format!(
            "#We have vanquished {killed} {}! {to_kill} {} remaining, {n} located.",
            foes(killed),
            foes(to_kill)
        ),
        None => format!(
            "#We have vanquished {killed} {}! {to_kill} {} remaining.",
            foes(killed),
            foes(to_kill)
        ),
    }
}

pub mod objectives;

// The completed-mission prompt.
pub mod enter_prompt;

/// `print_time(duration, decimals, …)`: `h:mm:ss[.d|.dd|.ddd]`.
#[must_use]
pub fn print_time(ms: u64, decimals: u32) -> String {
    let div = |a: u64, b: u64| a.checked_div(b).unwrap_or(0);
    let rem = |a: u64, b: u64| a.checked_rem(b).unwrap_or(0);
    let secs = rem(div(ms, 1000), 60);
    let mins = rem(div(ms, 60_000), 60);
    let hrs = div(ms, 3_600_000);
    match decimals {
        1 => format!("{hrs}:{mins:02}:{secs:02}.{}", rem(div(ms, 100), 10)),
        2 => format!("{hrs}:{mins:02}:{secs:02}.{:02}", rem(div(ms, 10), 100)),
        3 => format!("{hrs}:{mins:02}:{secs:02}.{:03}", rem(ms, 1000)),
        _ => format!("{hrs}:{mins:02}:{secs:02}"),
    }
}

/// `PrintTimer`'s line (`Log::Info("Time: %s", …)`) in `language`.
#[must_use]
pub fn print_line(ms: u64, language: Language) -> String {
    template(EdenText::TimerPrint, language).replace("%str1%", &print_time(ms, PRINT_DECIMALS))
}

/// A map the timer has entered (`GameSrvTransfer`'s `is_explorable`, and
/// the map's region type for `in_dungeon`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entered {
    /// `pak->is_explorable`.
    pub explorable: bool,
    /// `info->type == RegionType::Dungeon`; `None` without the map's info
    /// (GWToolbox then leaves `in_dungeon` as it was).
    pub dungeon: Option<bool>,
}

/// The run timer's clocks (`run_started`, `run_completed`,
/// `instance_started`) and its transfer state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RunTimer {
    run_started: Option<Instant>,
    run_completed: Option<Instant>,
    instance_started: Option<Instant>,
    in_explorable: bool,
    in_dungeon: bool,
    reset_next: bool,
}

impl RunTimer {
    /// `/resettimer`: reset at the next loading screen.
    pub fn reset_next_loading_screen(&mut self) {
        self.reset_next = true;
    }

    /// `OnPreGameSrvTransfer`: whether to print the time now
    /// (`print_time_zoning`, leaving an explorable run not yet stopped);
    /// the run then counts as completed.
    pub fn leave(&mut self, now: Instant, print_zoning: bool) -> bool {
        let print = print_zoning && self.in_explorable && self.run_completed.is_none();
        self.run_completed = Some(now);
        print
    }

    /// `SetRunCompleted(no_print)`, an objective set done: the
    /// run stops (`stop_at_objective_completion`) and whether to print it
    /// (`print_time_objective`, unless `no_print`).
    pub fn set_run_completed(&mut self, now: Instant, prefs: TimerPrefs, no_print: bool) -> bool {
        if self.run_started.is_some() && prefs.stop_at_objective {
            self.run_completed = Some(now);
        }
        prefs.print_objective
            && self.run_started.is_some()
            && self.run_completed.is_some()
            && !no_print
    }

    /// `GetStartPoint`: the instance's start with the instance timer, else
    /// the run's; the objective sets' start.
    #[must_use]
    pub const fn start_point(&self, instance_timer: bool) -> Option<Instant> {
        if instance_timer {
            self.instance_started
        } else {
            self.run_started
        }
    }

    /// `OnPostGameSrvTransfer`.
    pub fn enter(&mut self, now: Instant, map: Entered, never_reset: bool) {
        self.run_completed = None;
        self.instance_started = Some(now);
        if self.reset_next {
            self.run_started = Some(now);
            self.reset_next = false;
        }
        if !never_reset {
            // Outpost → explorable starts a run, and so does every outpost;
            // explorable → explorable keeps it.
            if !map.explorable || !self.in_explorable {
                self.run_started = Some(now);
            }
            if let Some(dungeon) = map.dungeon {
                if dungeon && !self.in_dungeon {
                    self.run_started = Some(now);
                }
                self.in_dungeon = dungeon;
            }
        }
        if self.run_started.is_none() {
            self.run_started = Some(now);
        }
        self.in_explorable = map.explorable;
    }

    /// `GetRunTimeElapsed` at `now`, the instance's time `instance_ms`;
    /// `explorable_zone`: the map's region is an explorable zone.
    pub fn run_ms(
        &mut self,
        now: Instant,
        instance_ms: u32,
        explorable_zone: bool,
        never_reset: bool,
    ) -> u64 {
        let Some(started) = self.run_started else {
            return 0;
        };
        if let Some(done) = self.run_completed {
            return millis(done.saturating_duration_since(started));
        }
        let instance = Duration::from_millis(u64::from(instance_ms));
        let run = now.saturating_duration_since(started);
        if run.saturating_sub(instance) > REBASE_SLACK && !never_reset && explorable_zone {
            self.run_started = now.checked_sub(instance);
        }
        self.run_started
            .map_or(0, |s| millis(now.saturating_duration_since(s)))
    }

    /// `GetTimer`: the instance time (0 until `31` seeded it) or the run.
    pub fn timer_ms(
        &mut self,
        prefs: TimerPrefs,
        now: Instant,
        instance: Option<u32>,
        explorable_zone: bool,
    ) -> u64 {
        if prefs.instance_timer {
            return instance.map_or(0, u64::from);
        }
        self.run_ms(
            now,
            instance.unwrap_or(0),
            explorable_zone,
            prefs.never_reset,
        )
    }
}

fn millis(d: Duration) -> u64 {
    u64::try_from(d.as_millis()).unwrap_or(u64::MAX)
}

/// An extra timer's colour (`ImColor`).
pub mod colour {
    /// `ImColor(0, 255, 0)`.
    pub const GREEN: [u8; 4] = [0, 0xff, 0, 0xff];
    /// `ImColor(255, 0, 0)`.
    pub const RED: [u8; 4] = [0xff, 0, 0, 0xff];
    /// `ImColor(255, 255, 255)`.
    pub const WHITE: [u8; 4] = [0xff; 4];
}

/// One extra timer line: its text and colour.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    /// The text.
    pub text: String,
    /// `extra_color`.
    pub colour: [u8; 4],
}

fn line(text: EdenText, n: u64, colour: [u8; 4], language: Language) -> Line {
    Line {
        text: template(text, language).replace("%num1%", &n.to_string()),
        colour,
    }
}

/// `GetUrgozTimer`: the doors' 25 s cycle, open for 15.
#[must_use]
pub fn urgoz(mission: u32, explorable: bool, instance_ms: u32, language: Language) -> Option<Line> {
    if mission != map::URGOZS_WARREN || !explorable {
        return None;
    }
    // `(time - 1) % 25` on an unsigned long: at 0 s it wraps.
    let time = instance_ms.checked_div(1000).unwrap_or(0);
    let temp = time.wrapping_sub(1).checked_rem(25).unwrap_or(0);
    Some(if temp < 15 {
        let left = u64::from(15u32.saturating_sub(temp));
        line(EdenText::TimerUrgozOpen, left, colour::GREEN, language)
    } else {
        let left = u64::from(25u32.saturating_sub(temp));
        line(EdenText::TimerUrgozClosed, left, colour::RED, language)
    })
}

/// `GetTrapTimer`'s map table: the trap each dungeon level has.
#[must_use]
pub const fn trap(mission: u32) -> Option<EdenText> {
    Some(match mission {
        // Catacombs of Kathandrax 1–3, Bloodstone Caves 1, Arachni's Haunt
        // 2, Oola's Lab 2.
        570 | 571 | 676 | 612 | 585 | 579 => EdenText::TimerFireJet,
        // Heart of the Shiverpeaks 3.
        609 => EdenText::TimerFireSpout,
        // Shards of Orr 3, Cathedral of Flames 3.
        583 | 568 => EdenText::TimerFireTrap,
        // Sepulchre of Dragrimmar 1, Raven's Point 1–2, Heart of the
        // Shiverpeaks 1, Darkrime Delves 2.
        628 | 617 | 618 | 607 | 636 => EdenText::TimerIceJet,
        // Darkrime Delves 1, Secret Lair of the Snowmen.
        635 | 701 => EdenText::TimerIceSpout,
        // Bogroot Growths 1, Arachni's Haunt 1, Shards of Orr 1–2.
        615 | 584 | 581 | 582 => EdenText::TimerPoisonJet,
        // Bloodstone Caves 2.
        613 => EdenText::TimerPoisonSpout,
        // Cathedral of Flames 2, Bloodstone Caves 3.
        567 | 614 => EdenText::TimerPoisonTrap,
        _ => return None,
    })
}

/// `GetTrapTimer`: a 20 s cycle, 10 green then 10 red, on the dungeon levels
/// [`trap`] names.
#[must_use]
pub fn traps(mission: u32, explorable: bool, instance_ms: u32, language: Language) -> Option<Line> {
    if !explorable {
        return None;
    }
    let text = trap(mission)?;
    let time = instance_ms.checked_div(1000).unwrap_or(0);
    let temp = time.checked_rem(20).unwrap_or(0);
    Some(if temp < 10 {
        line(
            text,
            u64::from(10u32.saturating_sub(temp)),
            colour::GREEN,
            language,
        )
    } else {
        line(
            text,
            u64::from(20u32.saturating_sub(temp)),
            colour::RED,
            language,
        )
    })
}

/// `GetDeepTimer`'s aspect on the player, if any (the first of the three
/// in effect order).
#[must_use]
pub fn deep_aspect(effects: &[(u32, Option<u32>)]) -> Option<u32> {
    effects.iter().map(|&(s, _)| s).find(|&s| {
        matches!(
            s,
            skill::ASPECT_OF_EXHAUSTION | skill::ASPECT_OF_DEPLETION | skill::SCORPION_ASPECT
        )
    })
}

/// `GetDeepTimer`: `secs` since the aspect was first seen; a 30 s timer from
/// then, another from 100 s, another from 200 s; the nearest shows.
#[must_use]
pub fn deep(aspect: u32, secs: u64, language: Language) -> Option<Line> {
    let text = match aspect {
        skill::ASPECT_OF_EXHAUSTION => EdenText::TimerExhaustion,
        skill::ASPECT_OF_DEPLETION => EdenText::TimerDepletion,
        skill::SCORPION_ASPECT => EdenText::TimerScorpion,
        _ => return None,
    };
    let cycle = |since: u64| 30u64.saturating_sub(since.checked_rem(30).unwrap_or(0));
    let mut timer = cycle(secs);
    if secs > 100 {
        timer = timer.min(cycle(secs.saturating_sub(100)));
    }
    if secs > 200 {
        timer = timer.min(cycle(secs.saturating_sub(200)));
    }
    Some(line(text, timer, colour::WHITE, language))
}

/// `GetSpiritTimer`: `"EoE: 12"` per enabled spirit effect with a duration,
/// one line each (GWToolbox joins them with newlines). `effects`: the
/// player's `(skill, ms left if timed)`.
#[must_use]
pub fn spirits(effects: &[(u32, Option<u32>)], mask: u32) -> Vec<String> {
    effects
        .iter()
        .filter_map(|&(skill, left)| {
            let left = left?;
            let i = SPIRITS.iter().position(|(s, _, _)| *s == skill)?;
            if mask >> i & 1 == 0 {
                return None;
            }
            let (_, label, _) = SPIRITS.get(i)?;
            Some(format!("{label}: {}", left.checked_div(1000).unwrap_or(0)))
        })
        .collect()
}

/// `LatencyWidget::GetColorForPing`: `ImColor(2x, 2(1 - x), 0)` with `x =
/// ping / red_threshold`, each channel saturated as `ImGui` packs it.
#[must_use]
pub fn ping_colour(ping: u32, red_threshold: u32) -> [u8; 4] {
    #[allow(clippy::cast_precision_loss, reason = "a ping and a threshold")]
    let x = ping as f32 / red_threshold as f32;
    let channel = |v: f32| {
        let v = if v.is_nan() { 0.0 } else { v.clamp(0.0, 1.0) };
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "0..=255"
        )]
        let byte = (v * 255.0 + 0.5) as u8;
        byte
    };
    [channel(2.0 * x), channel(2.0 * (1.0 - x)), 0, 0xff]
}

/// The GWToolbox chat commands this module answers locally: the line is
/// never sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimerCommand {
    /// `/age2` (`ChatCommands::CmdAge2`: `TimerWidget::PrintTimer`).
    Age2,
    /// `/resettimer` (and `/timerreset`, which does not flash).
    ResetTimer {
        /// `/resettimer`'s `Log::Flash`.
        flash: bool,
    },
}

/// `typed` as one of [`TimerCommand`]: the leading `/`, the command, any
/// arguments after a space (ignored, as GWToolbox ignores them).
#[must_use]
pub fn local_command(typed: &[u16]) -> Option<TimerCommand> {
    let text = String::from_utf16_lossy(typed);
    let rest = text.strip_prefix('/')?;
    let token = rest.split(' ').next().unwrap_or_default();
    match token {
        "age2" => Some(TimerCommand::Age2),
        "resettimer" => Some(TimerCommand::ResetTimer { flash: true }),
        "timerreset" => Some(TimerCommand::ResetTimer { flash: false }),
        _ => None,
    }
}

/// GWCA's `CHANNEL_GLOBAL` (10, Eden's `CommType::Global`), the channel
/// `/age`'s reply comes on.
pub const GLOBAL_CHANNEL: u8 = crate::chat::CommType::Global.wire();

/// `/age`'s two reply openings (`OnServerMessage`'s `wmemcmp(…, 5)`): "You
/// have been in this map for n minutes." and "… n hours and n minutes."
pub const AGE_REPLIES: [[u16; 5]; 2] = [
    [0x8101, 0x641F, 0x86C3, 0xE149, 0x53E8],
    [0x8101, 0x641E, 0xE7AD, 0xEF64, 0x1676],
];

/// `GameSettings::OnServerMessage`: a server message on the global channel
/// opening as one of [`AGE_REPLIES`].
#[must_use]
pub fn is_age_reply(channel: u8, text: &[u16]) -> bool {
    channel == GLOBAL_CHANNEL && AGE_REPLIES.iter().any(|r| text.starts_with(r))
}

/// The line auto `/age` sends (`SendChat('/', L"age")`).
pub const AGE_COMMAND: &str = "/age";

#[cfg(test)]
mod tests;
