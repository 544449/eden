//! Eden's settings registry (**OURS**): every Eden option registered
//! once — its category, its group (the
//! header it sits under), its label, its control and where it came from. The
//! Options window's one "Eden" tab generates its pages from it
//! (`super::nest`: by feature, the features by section;
//! `category` below is the pre-nesting tab, kept as the fallback's hint),
//! and the settings search reads it.
//!
//! Persistence stays in `eden_client::options::SPECS` (the keys did not move
//! with the rows, so saved settings need no migration); a pref with no row
//! (the quest marker's, which the map's context menu sets) registers as
//! [`Control::NoRow`], so every [`EdenPref`] is registered exactly once.
//!
//! The GWToolbox-origin rows name the GWToolbox file they port ([`Origin`]).

use eden_client::eden_text::EdenText;
// `T`: the modules' labels, so each entry fits a line.
use eden_client::eden_text::EdenText as T;
use eden_client::options::{Category, EdenPref, PrefId};
use eden_client::qol::lists::ListId;

use super::pages::{Action, Row, Status, Text};

mod build;
mod rows;

pub use build::{COLOUR_CONTROL, TEXT_SIZE_DROP, WEATHER_REMAINDERS};
pub use rows::SETTINGS;

/// What a setting edits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// One of Eden's prefs.
    Pref(EdenPref),
    /// No pref: a page button (`Control::Button`), e.g. binding a key.
    Action(Action),
    /// No pref, one of the host's lists (`Control::List`).
    List(ListId),
    /// No single pref, one toolbox window's
    /// layout rows (`super::super::toolbox::WINDOWS` slot,
    /// [`Row::ToolboxWindow`]).
    Window(u8),
    /// No pref, the `/tb_setting` help
    /// ([`Row::SettingCommands`]).
    Help,
    /// No pref, a line the host sets ([`Row::Status`]).
    Status(Status),
    /// No single pref, the optional features' boxes ([`MODULES`],
    /// [`Row::Modules`]).
    Modules,
}

/// How a setting is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    /// A check box, enabled only while `enabled_by` is on.
    Check {
        /// The switch it depends on: an Eden pref, or a client flag (qol's
        /// chat timestamp formats under the client's timestamps box).
        enabled_by: Option<PrefId>,
    },
    /// A drop list of `(text, value)` rows.
    Drop {
        /// The drop list's frame name.
        name: &'static str,
        /// Its rows.
        items: &'static [(Text, u32)],
    },
    /// A slider over `min..=max`.
    Slider {
        /// The left end.
        min: u32,
        /// The right end.
        max: u32,
    },
    /// A number box up to `max` ([`Row::Number`]).
    Number {
        /// The largest value.
        max: u32,
        /// The switch it depends on.
        enabled_by: Option<PrefId>,
    },
    /// A decimal number box over a float pref held as its bits, `0..=max`
    /// (GWToolbox's `InputFloat`, [`Row::Number`] with `decimal`).
    Decimal {
        /// The largest value's bits.
        max: u32,
        /// The switch it depends on.
        enabled_by: Option<PrefId>,
    },
    /// A colour control (`0xAARRGGBB`).
    Colour,
    /// Registered, no row (set elsewhere).
    NoRow,
    /// The "Show/Hide Titles" list ([`Row::Titles`]).
    Titles,
    /// The per-bond boxes ([`Row::Bonds`]).
    Bonds,
    /// A push button ([`Target::Action`]).
    Button,
    /// A toolbox window's layout rows
    /// ([`Target::Window`]).
    ToolboxWindow,
    /// A list editor ([`Target::List`], [`Row::List`]).
    List,
}

/// Where a setting came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    /// Eden's own.
    Eden,
    /// A GWToolbox feature, by its file.
    Gwtb {
        /// The GWToolbox source file.
        file: &'static str,
    },
}

/// The header a setting sits under, and the line under that header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Group {
    /// The header.
    pub header: Text,
    /// A note under the header.
    pub note: Option<Text>,
}

/// One registered setting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Setting {
    /// What it edits.
    pub target: Target,
    /// Its category (the second tab row).
    pub category: Category,
    /// Its group.
    pub group: Group,
    /// The row's text.
    pub label: EdenText,
    /// A longer line for the search's result (none yet).
    pub description: Option<EdenText>,
    /// English search words beside the label.
    pub keywords: &'static [&'static str],
    /// Its control.
    pub control: Control,
    /// Where it came from.
    pub origin: Origin,
}

impl Setting {
    /// Its pref, `None` for an action.
    #[must_use]
    pub const fn pref(&self) -> Option<EdenPref> {
        match self.target {
            Target::Pref(pref) => Some(pref),
            Target::Action(_)
            | Target::List(_)
            | Target::Window(_)
            | Target::Help
            | Target::Status(_)
            | Target::Modules => None,
        }
    }

    /// Its row on the page, `None` for [`Control::NoRow`].
    #[must_use]
    pub const fn row(&self) -> Option<Row> {
        let text = Text::Eden(self.label);
        let pref = match self.target {
            Target::Pref(pref) => PrefId::Eden(pref),
            Target::Action(action) => {
                return Some(Row::Button {
                    name: "EdenAction",
                    text,
                    action,
                });
            }
            Target::List(list) => return Some(Row::List { text, list }),
            Target::Window(slot) => return Some(Row::ToolboxWindow { slot }),
            Target::Help => return Some(Row::SettingCommands { text }),
            Target::Status(status) => return Some(Row::Status(status)),
            Target::Modules => return Some(Row::Modules),
        };
        Some(match self.control {
            Control::Check { enabled_by } => Row::Check {
                name: "EdenCheck",
                text,
                pref,
                inverted: false,
                enabled_by,
            },
            Control::Drop { name, items } => Row::Drop {
                name,
                text,
                pref,
                items,
            },
            Control::Slider { min, max } => Row::Slider {
                name: "EdenSlider",
                text,
                pref,
                min,
                max,
            },
            Control::Number { max, enabled_by } => Row::Number {
                name: "EdenNumber",
                text,
                pref,
                max,
                enabled_by,
                decimal: false,
            },
            Control::Decimal { max, enabled_by } => Row::Number {
                name: "EdenNumber",
                text,
                pref,
                max,
                enabled_by,
                decimal: true,
            },
            Control::Colour => Row::Colour {
                name: COLOUR_CONTROL,
                text,
                pref,
            },
            Control::Titles => Row::Titles,
            Control::Bonds => Row::Bonds,
            Control::NoRow | Control::Button | Control::List | Control::ToolboxWindow => {
                return None;
            }
        })
    }
}

/// The rows of GWToolbox settings Eden has not built (they need a new
/// dependency): shown, searchable, disabled, hinted "Not implemented yet.".
pub const NOT_BUILT: &[EdenPref] = &[
    // The Discord Game SDK (`DiscordModule::LoadDll`).
    EdenPref::DiscordEnabled,
    EdenPref::DiscordHideOffline,
    EdenPref::DiscordShowLocation,
    EdenPref::DiscordShowCharacter,
    EdenPref::DiscordShowParty,
];

/// One box of GWToolbox's "Enable the following features:"
/// (`ToolboxSettings.cpp` `optional_modules`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModuleBox {
    /// The module's `Name()`.
    pub label: EdenText,
    /// Its `Description()`, the box's tooltip; `None`: the switch's own hint.
    pub tip: Option<EdenText>,
    /// The feature's on / off switch, the one its own page shows.
    pub pref: EdenPref,
}

const fn module(label: EdenText, tip: Option<EdenText>, pref: EdenPref) -> ModuleBox {
    ModuleBox { label, tip, pref }
}

/// The optional modules Eden has a switch for, in GWToolbox's order (sorted
/// by `Name()`, `ToolboxSettings::LoadModules`). Each box writes the
/// feature's own switch; Eden's default is kept (the modules that send are
/// off). The windows and widgets (their "shown" box is the switch) and the
/// features with no switch are not listed. A module whose switch only this
/// table shows (no row of its own) is registered [`Control::NoRow`].
#[rustfmt::skip]
pub const MODULES: [ModuleBox; 32] = [
    module(T::ModuleBackup, Some(T::ModuleTipBackup), EdenPref::BackupModule),
    module(T::ModuleCameraUnlock, Some(T::ModuleTipCameraUnlock), EdenPref::CameraUnlockModule),
    module(T::ModuleCartographer, Some(T::ModuleTipCartographer), EdenPref::CartoEnabled),
    // No `Description()` (these four): no tooltip.
    module(T::ModuleChatFilter, None, EdenPref::ChatFilterModule),
    module(T::ModuleDangerRings, Some(T::ModuleTipDangerRings), EdenPref::DangerRingsEnabled),
    module(T::DayNightTitle, Some(T::DayNightTip), EdenPref::DayNight),
    // Not built ([`NOT_BUILT`]): its switch's "Not implemented yet." hint.
    module(T::ModuleDiscord, None, EdenPref::DiscordEnabled),
    module(T::ModuleDownloadSpeed, Some(T::ModuleTipDownloadSpeed), EdenPref::DownloadSpeed),
    module(T::ModuleGamepad, Some(T::ModuleTipGamepad), EdenPref::GamepadModule),
    module(T::ModuleHints, None, EdenPref::HintsModule),
    module(T::ModuleInGameRendering, Some(T::ModuleTipInGameRendering), EdenPref::WorldRendererModule),
    module(T::ModuleItemFilter, None, EdenPref::ItemFilterModule),
    module(T::ModuleItemTooltip, None, EdenPref::ItemTooltipModule),
    module(T::ModuleLogin, Some(T::ModuleTipLogin), EdenPref::LoginModule),
    module(T::ModuleLootBeacons, Some(T::ModuleTipLootBeacons), EdenPref::LootBeaconsEnabled),
    module(T::ModuleMouseSettings, Some(T::ModuleTipMouseSettings), EdenPref::MouseFixModule),
    module(T::ModuleNotifications, Some(T::ModuleTipNotifications), EdenPref::ToastModule),
    module(T::ModuleObfuscator, None, EdenPref::HideNames),
    module(T::ModuleObserver, None, EdenPref::ObserverModule),
    module(T::ModulePartyBroadcast, Some(T::ModuleTipPartyBroadcast), EdenPref::PartyBroadcast),
    module(T::ModulePartyWindow, Some(T::ModuleTipPartyWindow), EdenPref::PartyWindowModule),
    module(T::ModulePathfinding, None, EdenPref::QuestPath),
    // No `Description()`: no tooltip.
    module(T::ModulePriceChecker, None, EdenPref::PriceCheckerModule),
    module(T::ModuleQuest, Some(T::ModuleTipQuest), EdenPref::QuestModule),
    module(T::ModuleResignLog, Some(T::ModuleTipResignLog), EdenPref::ResignLogModule),
    module(T::ModuleSkillRangeRings, Some(T::ModuleTipSkillRangeRings), EdenPref::SkillRingsEnabled),
    module(T::ModuleTeamspeak3, Some(T::ModuleTipTeamspeak3), EdenPref::Teamspeak3Enabled),
    module(T::ModuleTeamspeak5, Some(T::ModuleTipTeamspeak5), EdenPref::Teamspeak5Enabled),
    module(T::ModuleTts, Some(T::ModuleTipTts), EdenPref::TtsDialogs),
    module(T::ModuleTwitch, Some(T::ModuleTipTwitch), EdenPref::TwitchEnabled),
    module(T::ModuleVanquishOverlay, None, EdenPref::VanquishOverlay),
    module(T::ModuleWeather, Some(T::ModuleTipWeather), EdenPref::Weather),
];

#[cfg(test)]
mod tests;
