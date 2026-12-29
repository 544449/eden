//! GWToolbox's main window (`Windows/MainWindow.{h,cpp}`):
//! one button per window or widget whose
//! "Show in main window" is on, in GWToolbox's order; a button toggles its
//! window or widget. The rules only; `eden-ui`'s `main_window` draws the buttons and
//! `eden-cli` turns a press into the window's switch.
//!
//! | here | GWToolbox (`origin/dev` `090f4ef59`) |
//! |---|---|
//! | [`WINDOWS`] | the ported `ToolboxWindow`s: `Name` of each `Windows/*.h`; `show_menubutton` off (`ToolboxUIElement.h` 51) unless the constructor sets `show_menubutton = can_show_in_main_window` (Account Inventory, Builds, Completion, Daily Quests, Hero Builds, Trade, Travel) or `true` (Settings, `SettingsWindow.h` 8); also the damage meter (GWToolbox's `Damage` widget, an Eden window) and the material price viewer (Eden's own) |
//! | [`Window::weight`], [`buttons`] | `MainWindow::RefreshButtons` 60–78: by `module_weightings` (`MainWindow.h` 51–68, else 1.0), a later equal weight after the earlier; the elements arrive in `SettingsName` order (`GWToolbox.cpp` 452 `ReorderModules`, `strcmp`-like `std::string::compare`; `SettingsName` = `Name`, `ToolboxModule.h` 41) |
//! | [`press`] | `ToolboxUIElement::DrawTabButton` 29–31 (`visible = !visible`); `MainWindow::Draw` 101–111: with `one_panel_at_time_only`, a window just shown hides every other listed window |
//!
//! Settings opens and closes Eden's Options dialog on its Eden tab
//! ([`Target::Settings`]); no Info button (Eden has no Info window).
//!
//! Each window also has GWToolbox's **breakout button**
//! (`ToolboxUIElement::DrawBreakoutButton` 648–746: `show_breakout_button`,
//! off; a small button on the screen that toggles the window, lit while it
//! is shown): [`Window::breakout`] is its switch, [`breakouts`] the buttons
//! to draw. Eden's button is the window's main-menu icon tile, put out and
//! taken back by the client's Start menu rules (`eden-ui`'s `main_window`),
//! not `ImGui`'s; GWToolbox's "Lock breakout button position" and its
//! push-apart of overlapping buttons are not ported (its right-click
//! "Remove breakout button" is). The widgets have
//! both boxes too ([`WIDGETS`]).
//!
//! Not ported: the plugins' buttons (`Draw` 121–148, Eden has no plugins), the main
//! window's close button ending GWToolbox (`Draw` 153–155: Eden's turns its switch
//! off).
//!
//! Source: transcribed from GWToolbox++ `MainWindow.{h,cpp}`,
//! `ToolboxUIElement.{h,cpp}` (`origin/dev`).

use crate::eden_text::EdenText;
use crate::options::{EdenPref, OptionsPrefs, PrefId};

/// `MainWindow::GetModuleWeighting`'s value for an unlisted element.
pub const DEFAULT_WEIGHT: f32 = 1.0;

/// What a button shows and hides.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// A window, by its own switch (`ToolboxUIElement::visible`).
    Window(EdenPref),
    /// GWToolbox's Settings window; Eden's is the Options dialog
    /// (its Eden tab), shown or not by the host.
    Settings,
}

/// One window the main window may list.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Window {
    /// What its button toggles.
    pub target: Target,
    /// Its "Show in main window" box (`show_menubutton`).
    pub in_main: EdenPref,
    /// Its "Show breakout button" box (`show_breakout_button`).
    pub breakout: EdenPref,
    /// GWToolbox's `Name` (the order's tie-break).
    pub name: &'static str,
    /// `module_weightings`'s value, else [`DEFAULT_WEIGHT`].
    pub weight: f32,
    /// `show_menubutton`'s default.
    pub default: bool,
    /// The button's text (the window's title, or its Options name).
    pub label: EdenText,
    /// A widget (`IsWidget`), not a window (`IsWindow`): "Close other
    /// windows" neither hides it nor is set off by its button.
    pub widget: bool,
}

/// `(shown, in_main, label)`.
type Prefs = (EdenPref, EdenPref, EdenText);

const fn window(
    (shown, in_main, label): Prefs,
    name: &'static str,
    weight: f32,
    default: bool,
) -> Window {
    Window {
        target: Target::Window(shown),
        in_main,
        breakout: breakout_of(in_main),
        name,
        weight,
        default,
        label,
        widget: false,
    }
}

/// Every ported window, in GWToolbox's button order (weight, then name).
pub const WINDOWS: [Window; 34] = [
    window(
        (
            EdenPref::PconsWindow,
            EdenPref::MainShowPcons,
            EdenText::PconsTitle,
        ),
        "Pcons",
        0.5,
        false,
    ),
    window(
        (
            EdenPref::HotkeysWindow,
            EdenPref::MainShowHotkeys,
            EdenText::HotkeysTitle,
        ),
        "Hotkeys",
        0.52,
        false,
    ),
    window(
        (
            EdenPref::BuildsWindow,
            EdenPref::MainShowBuilds,
            EdenText::BuildsTitle,
        ),
        "Builds",
        0.54,
        true,
    ),
    window(
        (
            EdenPref::HeroBuildsWindow,
            EdenPref::MainShowHeroBuilds,
            EdenText::HeroBuildsTitle,
        ),
        "Hero Builds",
        0.56,
        true,
    ),
    window(
        (
            EdenPref::TravelWindow,
            EdenPref::MainShowTravel,
            EdenText::TravelTitle,
        ),
        "Travel",
        0.58,
        true,
    ),
    window(
        (
            EdenPref::TradeWindow,
            EdenPref::MainShowTrade,
            EdenText::TradeWindowTitle,
        ),
        "Trade",
        0.66,
        true,
    ),
    window(
        (
            EdenPref::Notepad,
            EdenPref::MainShowNotepad,
            EdenText::QolNotepadTitle,
        ),
        "Notepad",
        0.68,
        false,
    ),
    window(
        (
            EdenPref::ObjectiveTimer,
            EdenPref::MainShowObjectives,
            EdenText::MainObjectives,
        ),
        "Objectives",
        0.7,
        false,
    ),
    window(
        (
            EdenPref::DailyQuestsWindow,
            EdenPref::MainShowDailyQuests,
            EdenText::DailyTitle,
        ),
        "Daily Quests",
        0.74,
        true,
    ),
    window(
        (
            EdenPref::DamageWindow,
            EdenPref::MainShowDamage,
            EdenText::DamageTitle,
        ),
        "Damage",
        0.78,
        false,
    ),
    Window {
        target: Target::Settings,
        in_main: EdenPref::MainShowSettings,
        breakout: EdenPref::BreakoutSettings,
        name: "Settings",
        weight: 0.82,
        default: true,
        label: EdenText::MainSettings,
        widget: false,
    },
    window(
        (
            EdenPref::AccountInvWindow,
            EdenPref::MainShowAccountInv,
            EdenText::AccountInvTitle,
        ),
        "Account Inventory",
        DEFAULT_WEIGHT,
        true,
    ),
    // The Dev window's two windows,
    // as GWToolbox lists its Armory (`ArmoryWindow`, `show_menubutton`).
    window(
        (
            EdenPref::ArmoryWindow,
            EdenPref::MainShowArmory,
            EdenText::ArmoryTitle,
        ),
        "Armory",
        DEFAULT_WEIGHT,
        true,
    ),
    window(
        (
            EdenPref::CompletionWindow,
            EdenPref::MainShowCompletion,
            EdenText::CompletionTitle,
        ),
        "Completion",
        DEFAULT_WEIGHT,
        true,
    ),
    window(
        (
            EdenPref::DayNightWindow,
            EdenPref::MainShowDayNight,
            EdenText::DayNightTitle,
        ),
        "Day and Night",
        DEFAULT_WEIGHT,
        false,
    ),
    window(
        (
            EdenPref::DropTrackerWindow,
            EdenPref::MainShowDropTracker,
            EdenText::OptionsDropTrackerWindow,
        ),
        "Drop Tracker",
        DEFAULT_WEIGHT,
        false,
    ),
    window(
        (
            EdenPref::EnemyWindow,
            EdenPref::MainShowEnemies,
            EdenText::OptionsEnemyWindow,
        ),
        "Enemy Window",
        DEFAULT_WEIGHT,
        false,
    ),
    window(
        (
            EdenPref::MarketWindow,
            EdenPref::MainShowMarket,
            EdenText::MarketWindowTitle,
        ),
        "Market Browser",
        DEFAULT_WEIGHT,
        false,
    ),
    window(
        (
            EdenPref::MaterialPricesWindow,
            EdenPref::MainShowMaterialPrices,
            EdenText::MatPricesTitle,
        ),
        "Material Prices",
        DEFAULT_WEIGHT,
        false,
    ),
    window(
        (
            EdenPref::ObserverExportWindow,
            EdenPref::MainShowObserverExport,
            EdenText::OptionsObserverExportWindow,
        ),
        "Observer Export",
        DEFAULT_WEIGHT,
        false,
    ),
    window(
        (
            EdenPref::ObserverPartyWindow,
            EdenPref::MainShowObserverParties,
            EdenText::OptionsObserverPartyWindow,
        ),
        "Observer Parties",
        DEFAULT_WEIGHT,
        false,
    ),
    window(
        (
            EdenPref::ObserverPlayerWindow,
            EdenPref::MainShowObserverPlayer,
            EdenText::OptionsObserverPlayerWindow,
        ),
        "Observer Player",
        DEFAULT_WEIGHT,
        false,
    ),
    window(
        (
            EdenPref::ObserverTargetWindow,
            EdenPref::MainShowObserverTarget,
            EdenText::OptionsObserverTargetWindow,
        ),
        "Observer Target",
        DEFAULT_WEIGHT,
        false,
    ),
    window(
        (
            EdenPref::PacketLoggerWindow,
            EdenPref::MainShowPacketLogger,
            EdenText::OptionsPacketLoggerWindow,
        ),
        "Packet Logger",
        DEFAULT_WEIGHT,
        false,
    ),
    window(
        (
            EdenPref::PartySearchWindow,
            EdenPref::MainShowPartySearch,
            EdenText::PartySearchTitle,
        ),
        "Party Search",
        DEFAULT_WEIGHT,
        false,
    ),
    window(
        (
            EdenPref::SkillStatsWindow,
            EdenPref::MainShowPartyStats,
            EdenText::SkillStatsTitle,
        ),
        "Party Statistics",
        DEFAULT_WEIGHT,
        false,
    ),
    window(
        (
            EdenPref::RerollWindow,
            EdenPref::MainShowReroll,
            EdenText::RerollTitle,
        ),
        "Reroll",
        DEFAULT_WEIGHT,
        false,
    ),
    // `TargetInfoWindow` (`ICON_FA_CROSSHAIRS`).
    window(
        (
            EdenPref::TargetInfoWindow,
            EdenPref::MainShowTargetInfo,
            EdenText::OptionsTargetInfoWindow,
        ),
        "Target Info",
        DEFAULT_WEIGHT,
        false,
    ),
    // `InfoWindow` (`ICON_FA_INFO_CIRCLE`).
    window(
        (
            EdenPref::InfoWindow,
            EdenPref::MainShowInfo,
            EdenText::OptionsInfoWindow,
        ),
        "Info",
        DEFAULT_WEIGHT,
        false,
    ),
    window(
        (
            EdenPref::GamePreferencesWindow,
            EdenPref::MainShowGamePreferences,
            EdenText::OptionsGamePreferencesWindow,
        ),
        "Game Preferences",
        DEFAULT_WEIGHT,
        false,
    ),
    window(
        (
            EdenPref::DoorMonitorWindow,
            EdenPref::MainShowDoorMonitor,
            EdenText::OptionsDoorMonitorWindow,
        ),
        "Door Monitor",
        DEFAULT_WEIGHT,
        false,
    ),
    window(
        (
            EdenPref::SkillListWindow,
            EdenPref::MainShowSkillList,
            EdenText::OptionsSkillListWindow,
        ),
        "Skill List",
        DEFAULT_WEIGHT,
        false,
    ),
    window(
        (
            EdenPref::PerformanceWindow,
            EdenPref::MainShowPerformance,
            EdenText::OptionsPerformanceWindow,
        ),
        "Performance",
        DEFAULT_WEIGHT,
        false,
    ),
    window(
        (
            EdenPref::StringDecoderWindow,
            EdenPref::MainShowStringDecoder,
            EdenText::OptionsStringDecoderWindow,
        ),
        "String Decoder",
        DEFAULT_WEIGHT,
        false,
    ),
];

/// One widget: its switch, its "Show in main window" and "Show breakout
/// button" boxes, GWToolbox's `Name` and the text naming it. Unlisted in
/// `module_weightings` (weight 1.0), its box off.
const fn widget(
    shown: EdenPref,
    in_main: EdenPref,
    breakout: EdenPref,
    name: &'static str,
    label: EdenText,
) -> Window {
    Window {
        target: Target::Window(shown),
        in_main,
        breakout,
        name,
        weight: DEFAULT_WEIGHT,
        default: false,
        label,
        widget: true,
    }
}

/// GWToolbox's widgets have both boxes as its windows do: they are drawn
/// by `ToolboxUIElement::DrawSizeAndPositionSettings` (502–513, 555) for
/// every element, `ToolboxWidget` overrides neither it nor
/// `DrawBreakoutButton`, no ported widget clears `can_show_in_main_window`
/// (the Cartographer, Mission Map and Vanquish map overlay do, unported),
/// and `GWToolbox.cpp` 1240 draws the button of every enabled UI element.
/// Eden's widgets, by `Name`.
pub const WIDGETS: [Window; 16] = [
    widget(
        EdenPref::ActiveQuestWidget,
        EdenPref::MainShowActiveQuest,
        EdenPref::BreakoutActiveQuest,
        "Active Quest Info",
        EdenText::NestActiveQuest,
    ),
    widget(
        EdenPref::AlcoholWidget,
        EdenPref::MainShowAlcohol,
        EdenPref::BreakoutAlcohol,
        "Alcohol",
        EdenText::AlcoholTitle,
    ),
    widget(
        EdenPref::Bonds,
        EdenPref::MainShowBonds,
        EdenPref::BreakoutBonds,
        "Bonds",
        EdenText::OptionsBonds,
    ),
    widget(
        EdenPref::BountyKillTracker,
        EdenPref::MainShowBountyKills,
        EdenPref::BreakoutBountyKills,
        "Bounty Kill Tracker",
        EdenText::NestBountyKills,
    ),
    widget(
        EdenPref::ClockWidget,
        EdenPref::MainShowClock,
        EdenPref::BreakoutClock,
        "Clock",
        EdenText::NestClock,
    ),
    widget(
        EdenPref::DistanceWidget,
        EdenPref::MainShowDistance,
        EdenPref::BreakoutDistance,
        "Distance",
        EdenText::QolDistanceHeader,
    ),
    widget(
        EdenPref::CorpseWidget,
        EdenPref::MainShowCorpses,
        EdenPref::BreakoutCorpses,
        "Exploitable Corpses",
        EdenText::OptionsCorpseWidget,
    ),
    widget(
        EdenPref::FpsWidget,
        EdenPref::MainShowFps,
        EdenPref::BreakoutFps,
        "FPS",
        EdenText::NestFpsWidget,
    ),
    widget(
        EdenPref::FavorWidget,
        EdenPref::MainShowFavor,
        EdenPref::BreakoutFavor,
        "Favor Tracker",
        EdenText::NestFavor,
    ),
    widget(
        EdenPref::GoldWidget,
        EdenPref::MainShowGold,
        EdenPref::BreakoutGold,
        "Gold",
        EdenText::NestGold,
    ),
    widget(
        EdenPref::HealthWidget,
        EdenPref::MainShowHealth,
        EdenPref::BreakoutHealth,
        "Health",
        EdenText::QolHealthHeader,
    ),
    widget(
        EdenPref::LatencyWidget,
        EdenPref::MainShowLatency,
        EdenPref::BreakoutLatency,
        "Latency",
        EdenText::NestLatency,
    ),
    widget(
        EdenPref::ServerInfoWidget,
        EdenPref::MainShowServerInfo,
        EdenPref::BreakoutServerInfo,
        "Server Info",
        EdenText::NestServerInfo,
    ),
    widget(
        EdenPref::TimerWidget,
        EdenPref::MainShowTimer,
        EdenPref::BreakoutTimer,
        "Timer",
        EdenText::NestTimer,
    ),
    widget(
        EdenPref::TitleTracker,
        EdenPref::MainShowTitleTracker,
        EdenPref::BreakoutTitleTracker,
        "Title Tracker",
        EdenText::NestTitleTracker,
    ),
    widget(
        EdenPref::VanquishWidget,
        EdenPref::MainShowVanquish,
        EdenPref::BreakoutVanquish,
        "Vanquish",
        EdenText::VanquishHeader,
    ),
];

/// Every element with a breakout button: the windows, then the widgets.
pub fn elements() -> impl Iterator<Item = &'static Window> {
    WINDOWS.iter().chain(&WIDGETS)
}

/// The "Show breakout button" box of the window whose
/// "Show in main window" box is `in_main` (GWToolbox keeps both on every
/// `ToolboxUIElement`); a pref that is not such a box is its own answer.
const fn breakout_of(in_main: EdenPref) -> EdenPref {
    match in_main {
        EdenPref::MainShowPcons => EdenPref::BreakoutPcons,
        EdenPref::MainShowHotkeys => EdenPref::BreakoutHotkeys,
        EdenPref::MainShowBuilds => EdenPref::BreakoutBuilds,
        EdenPref::MainShowHeroBuilds => EdenPref::BreakoutHeroBuilds,
        EdenPref::MainShowTravel => EdenPref::BreakoutTravel,
        EdenPref::MainShowNotepad => EdenPref::BreakoutNotepad,
        EdenPref::MainShowObjectives => EdenPref::BreakoutObjectives,
        EdenPref::MainShowDailyQuests => EdenPref::BreakoutDailyQuests,
        EdenPref::MainShowAccountInv => EdenPref::BreakoutAccountInv,
        EdenPref::MainShowCompletion => EdenPref::BreakoutCompletion,
        EdenPref::MainShowDayNight => EdenPref::BreakoutDayNight,
        EdenPref::MainShowDropTracker => EdenPref::BreakoutDropTracker,
        EdenPref::MainShowEnemies => EdenPref::BreakoutEnemies,
        EdenPref::MainShowObserverExport => EdenPref::BreakoutObserverExport,
        EdenPref::MainShowObserverParties => EdenPref::BreakoutObserverParties,
        EdenPref::MainShowObserverPlayer => EdenPref::BreakoutObserverPlayer,
        EdenPref::MainShowObserverTarget => EdenPref::BreakoutObserverTarget,
        EdenPref::MainShowTargetInfo => EdenPref::BreakoutTargetInfo,
        EdenPref::MainShowInfo => EdenPref::BreakoutInfo,
        EdenPref::MainShowPartySearch => EdenPref::BreakoutPartySearch,
        EdenPref::MainShowPartyStats => EdenPref::BreakoutPartyStats,
        EdenPref::MainShowReroll => EdenPref::BreakoutReroll,
        EdenPref::MainShowArmory => EdenPref::BreakoutArmory,
        EdenPref::MainShowTrade => EdenPref::BreakoutTrade,
        EdenPref::MainShowDamage => EdenPref::BreakoutDamage,
        EdenPref::MainShowSettings => EdenPref::BreakoutSettings,
        EdenPref::MainShowMarket => EdenPref::BreakoutMarket,
        EdenPref::MainShowMaterialPrices => EdenPref::BreakoutMaterialPrices,
        EdenPref::MainShowPacketLogger => EdenPref::BreakoutPacketLogger,
        EdenPref::MainShowStringDecoder => EdenPref::BreakoutStringDecoder,
        EdenPref::MainShowPerformance => EdenPref::BreakoutPerformance,
        EdenPref::MainShowSkillList => EdenPref::BreakoutSkillList,
        EdenPref::MainShowDoorMonitor => EdenPref::BreakoutDoorMonitor,
        EdenPref::MainShowGamePreferences => EdenPref::BreakoutGamePreferences,
        other => other,
    }
}

/// The window (or widget) whose "Show in main window" box is `in_main`.
const fn find(in_main: EdenPref) -> Option<&'static Window> {
    match find_in(&WINDOWS, in_main) {
        Some(w) => Some(w),
        None => find_in(&WIDGETS, in_main),
    }
}

const fn find_in(mut rest: &'static [Window], in_main: EdenPref) -> Option<&'static Window> {
    while let [window, tail @ ..] = rest {
        if window.in_main as u32 == in_main as u32 {
            return Some(window);
        }
        rest = tail;
    }
    None
}

/// `in_main`'s default (the spec table's), `false` for a pref that is not a
/// "Show in main window" box.
#[must_use]
pub const fn shown_by_default(in_main: EdenPref) -> bool {
    match find(in_main) {
        Some(w) => w.default,
        None => false,
    }
}

/// `in_main`'s button text (its Options row's label too); the main
/// window's own name for a pref that is not a "Show in main window" box.
#[must_use]
pub const fn label_of(in_main: EdenPref) -> EdenText {
    match find(in_main) {
        Some(w) => w.label,
        None => EdenText::OptionsMainWindow,
    }
}

/// The main window's three settings (`MainWindow::Settings`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent switches, not a mode"
)]
pub struct MainPrefs {
    /// The window shown.
    pub shown: bool,
    /// `one_panel_at_time_only`.
    pub one_panel: bool,
    /// `show_icons`.
    pub icons: bool,
    /// `center_align_text`.
    pub centre: bool,
}

impl MainPrefs {
    /// The settings in `prefs`.
    #[must_use]
    pub fn from_prefs(prefs: &OptionsPrefs) -> Self {
        let on = |p| prefs.get(PrefId::Eden(p)) != 0;
        Self {
            shown: on(EdenPref::MainWindow),
            one_panel: on(EdenPref::MainWindowOnePanel),
            icons: on(EdenPref::MainWindowIcons),
            centre: on(EdenPref::MainWindowCentre),
        }
    }
}

/// One button: its window and whether that window is shown (the button's
/// lit state, `DrawTabButton` 3).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Button {
    /// The window.
    pub window: Window,
    /// Shown now.
    pub lit: bool,
}

/// Whether `target` is shown: its switch, or `settings` (the Options
/// dialog open).
fn is_shown(prefs: &OptionsPrefs, target: Target, settings: bool) -> bool {
    match target {
        Target::Window(p) => prefs.get(PrefId::Eden(p)) != 0,
        Target::Settings => settings,
    }
}

/// `RefreshButtons`: the windows and widgets whose box is on, in order;
/// `settings` is whether the Options dialog is open (the Settings button's
/// lit state).
#[must_use]
pub fn buttons(prefs: &OptionsPrefs, settings: bool) -> Vec<Button> {
    let on = |p| prefs.get(PrefId::Eden(p)) != 0;
    let mut out: Vec<Button> = elements()
        .filter(|w| on(w.in_main))
        .map(|&window| Button {
            window,
            lit: is_shown(prefs, window.target, settings),
        })
        .collect();
    // `RefreshButtons` inserts each before the first heavier one: a stable
    // sort by weight over the name order.
    out.sort_by(|a, b| a.window.name.cmp(b.window.name));
    out.sort_by(|a, b| a.window.weight.total_cmp(&b.window.weight));
    out
}

/// The windows (and, the widgets) whose breakout
/// button is on, in [`elements`]' order, each with whether its window is
/// shown (`settings`: the Options dialog open).
#[must_use]
pub fn breakouts(prefs: &OptionsPrefs, settings: bool) -> Vec<Button> {
    elements()
        .filter(|w| prefs.get(PrefId::Eden(w.breakout)) != 0)
        .map(|&window| Button {
            window,
            lit: is_shown(prefs, window.target, settings),
        })
        .collect()
}

/// What a press asks: the switches to set, `(pref, value)`, and the
/// Options dialog shown (`Some(true)`) or hidden (`Some(false)`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Press {
    /// The switches.
    pub prefs: Vec<(EdenPref, u32)>,
    /// The Settings window (the Options dialog).
    pub settings: Option<bool>,
}

impl Press {
    fn set(&mut self, target: Target, on: bool) {
        match target {
            Target::Window(p) => self.prefs.push((p, u32::from(on))),
            Target::Settings => self.settings = Some(on),
        }
    }
}

/// A press on `target`'s button (`settings`: the Options dialog open now).
/// `DrawTabButton` flips it; with `one_panel`, a window just shown hides
/// every other LISTED window (`modules_to_draw`, `Draw` 103–111; Settings
/// is a window there too); a widget's press, and the widgets, are left out
/// (`IsWindow`).
#[must_use]
pub fn press(prefs: &OptionsPrefs, target: Target, one_panel: bool, settings: bool) -> Press {
    let now = !is_shown(prefs, target, settings);
    let mut out = Press::default();
    out.set(target, now);
    let widget = WIDGETS.iter().any(|w| w.target == target);
    if one_panel && now && !widget {
        for b in buttons(prefs, settings) {
            if b.window.target != target && b.lit && !b.window.widget {
                out.set(b.window.target, false);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(prefs: &mut OptionsPrefs, pref: EdenPref, on: bool) {
        prefs.set(PrefId::Eden(pref), u32::from(on));
    }

    /// By default the main window lists GWToolbox's windows whose
    /// constructors turn their button on (the Armory among them,
    /// `ArmoryWindow.h` 16), in `module_weightings` order then
    /// by name; a box turned on joins at its weight. Catches a default that is
    /// not GWToolbox's, or an order by the table instead of the weights.
    #[test]
    fn the_buttons_are_gwtoolboxs_default_set_in_its_order() {
        let mut prefs = OptionsPrefs::new();
        let names = |p: &OptionsPrefs| -> Vec<&str> {
            buttons(p, false).iter().map(|b| b.window.name).collect()
        };
        assert_eq!(
            names(&prefs),
            [
                "Builds",
                "Hero Builds",
                "Travel",
                "Trade",
                "Daily Quests",
                "Settings",
                "Account Inventory",
                "Armory",
                "Completion"
            ]
        );
        set(&mut prefs, EdenPref::MainShowReroll, true);
        set(&mut prefs, EdenPref::MainShowPcons, true);
        set(&mut prefs, EdenPref::MainShowNotepad, true);
        assert_eq!(
            names(&prefs),
            [
                "Pcons",
                "Builds",
                "Hero Builds",
                "Travel",
                "Trade",
                "Notepad",
                "Daily Quests",
                "Settings",
                "Account Inventory",
                "Armory",
                "Completion",
                "Reroll"
            ]
        );
    }

    /// The main window is closed in a new
    /// prefs file (GWToolbox opens it), and a saved "shown" still wins.
    /// Fails when the default goes back to 1.
    #[test]
    fn the_main_window_is_closed_by_default_unless_saved_open() {
        assert!(!MainPrefs::from_prefs(&OptionsPrefs::new()).shown);
        let (saved, notes) = OptionsPrefs::decode("eden-prefs 1\nEdenMainWindow 1\n");
        assert!(notes.is_empty(), "{notes:?}");
        assert!(MainPrefs::from_prefs(&saved).shown, "a saved value wins");
    }

    /// A press flips its window; with "Close other windows", a window just
    /// shown hides the other listed windows that are shown (not an unlisted
    /// one), and a window hidden hides nothing else. Catches a press that only
    /// shows, or one-panel closing unlisted windows.
    #[test]
    fn a_press_flips_its_window_and_one_panel_hides_the_others() {
        let mut prefs = OptionsPrefs::new();
        set(&mut prefs, EdenPref::TravelWindow, true);
        set(&mut prefs, EdenPref::Notepad, true);
        let builds = Target::Window(EdenPref::BuildsWindow);
        let travel = Target::Window(EdenPref::TravelWindow);
        assert_eq!(
            press(&prefs, builds, false, false).prefs,
            [(EdenPref::BuildsWindow, 1)]
        );
        assert_eq!(
            press(&prefs, builds, true, false).prefs,
            [(EdenPref::BuildsWindow, 1), (EdenPref::TravelWindow, 0)],
            "the Notepad is not listed"
        );
        assert_eq!(
            press(&prefs, travel, true, false).prefs,
            [(EdenPref::TravelWindow, 0)]
        );
        // Settings is a listed window: shown by its press, hidden
        // by another's with one panel.
        let open = press(&prefs, Target::Settings, true, false);
        assert_eq!(open.settings, Some(true));
        assert_eq!(open.prefs, [(EdenPref::TravelWindow, 0)]);
        assert_eq!(press(&prefs, builds, true, true).settings, Some(false));
        assert_eq!(
            press(&prefs, Target::Settings, false, true).settings,
            Some(false)
        );
    }

    /// The Gold and FPS widgets have the box and the button as every widget:
    /// off by default, in `Name` order (`strcmp`: "FPS" before "Favor
    /// Tracker"), lit while the widget is shown, a press flipping it.
    /// Fails when either row is left out of [`WIDGETS`].
    #[test]
    fn the_gold_and_fps_widgets_have_their_buttons() {
        let names: Vec<&str> = WIDGETS.iter().map(|w| w.name).collect();
        let mut sorted = names.clone();
        sorted.sort_unstable();
        assert_eq!(names, sorted, "by Name");
        let mut prefs = OptionsPrefs::new();
        assert!(breakouts(&prefs, false).is_empty(), "off by default");
        set(&mut prefs, EdenPref::BreakoutGold, true);
        set(&mut prefs, EdenPref::BreakoutFps, true);
        set(&mut prefs, EdenPref::GoldWidget, true);
        let shown: Vec<(&str, bool)> = breakouts(&prefs, false)
            .iter()
            .map(|b| (b.window.name, b.lit))
            .collect();
        assert_eq!(shown, [("FPS", false), ("Gold", true)]);
        let fps = Target::Window(EdenPref::FpsWidget);
        assert_eq!(
            press(&prefs, fps, false, false).prefs,
            [(EdenPref::FpsWidget, 1)]
        );
    }

    /// Every widget's "Show in main window" box is off by default (no row),
    /// is its own pref (not the breakout box) and is saved; on, the widget
    /// is listed at weight 1.0 among the windows by `Name`, labelled with
    /// its name. Catches a widget box that is on, shared with the breakout box,
    /// unsaved or listed out of order.
    #[test]
    fn every_widget_has_its_show_in_main_window_box() {
        let prefs = OptionsPrefs::new();
        let names = |p: &OptionsPrefs| -> Vec<&str> {
            buttons(p, false).iter().map(|b| b.window.name).collect()
        };
        let base = names(&prefs);
        for w in &WIDGETS {
            assert!(!shown_by_default(w.in_main), "{}: off", w.name);
            assert_ne!(w.in_main, w.breakout, "{}: its own box", w.name);
            assert!(w.widget, "{}", w.name);
            assert_eq!(label_of(w.in_main), w.label, "{}", w.name);
            assert!(!base.contains(&w.name), "{}: not listed", w.name);
            let mut on = OptionsPrefs::new();
            set(&mut on, w.in_main, true);
            let (saved, notes) = OptionsPrefs::decode(&on.merge_into(""));
            assert!(notes.is_empty(), "{notes:?}");
            assert!(saved.get(PrefId::Eden(w.in_main)) != 0, "{}: saved", w.name);
            assert!(names(&saved).contains(&w.name), "{}: listed", w.name);
        }
        let mut prefs = prefs;
        set(&mut prefs, EdenPref::MainShowGold, true);
        set(&mut prefs, EdenPref::MainShowClock, true);
        assert_eq!(
            names(&prefs),
            [
                "Builds",
                "Hero Builds",
                "Travel",
                "Trade",
                "Daily Quests",
                "Settings",
                "Account Inventory",
                "Armory",
                "Clock",
                "Completion",
                "Gold"
            ]
        );
    }

    /// "Close other windows" leaves the widgets alone: a widget's press
    /// hides no window, and a window's press hides no listed widget
    /// (`IsWindow`, `Draw` 103–111). Catches one-panel treating a widget as a
    /// window.
    #[test]
    fn one_panel_leaves_the_listed_widgets_alone() {
        let mut prefs = OptionsPrefs::new();
        set(&mut prefs, EdenPref::MainShowClock, true);
        set(&mut prefs, EdenPref::ClockWidget, true);
        set(&mut prefs, EdenPref::TravelWindow, true);
        let builds = Target::Window(EdenPref::BuildsWindow);
        assert_eq!(
            press(&prefs, builds, true, false).prefs,
            [(EdenPref::BuildsWindow, 1), (EdenPref::TravelWindow, 0)]
        );
        set(&mut prefs, EdenPref::ClockWidget, false);
        let clock = Target::Window(EdenPref::ClockWidget);
        assert_eq!(
            press(&prefs, clock, true, false).prefs,
            [(EdenPref::ClockWidget, 1)]
        );
    }
}
