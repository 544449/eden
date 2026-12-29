//! GWToolbox's game Preferences window on the world UI:
//! open and closed by `EdenGwPreferencesWindow` (hidden by default). Its
//! "GUI positions" are the client windows' rows in Eden's own preference
//! store — the layout the tree keeps and saves (`Tree::placements`, the
//! client's window-pref rows by window preference) — read when the window
//! opens and on "Get current" (`GetCurrentPreferences`), each resolved on
//! the screen as the tree places it (`eden_ui::game::layout::resolve`).
//!
//! [`WINDOWS`] is GWToolbox's `GetWindowNameID` list (its names, by string
//! id) on Eden's window preference numbers: GWToolbox indexes GWCA's
//! `WindowID`, which is not the client's numbering past `0x13` (GWCA's
//! `Skillbar = 0x14` is the client's skill bar `0x17`); each row cites its Eden
//! constant where there is one; `PartySearch`'s number is assumed.
//!
//! Source: GWToolbox++ `Windows/GuildWarsPreferencesWindow.cpp`
//! (`upstream/dev`, MIT); the numbers are the client's window preference. GWCA's
//! `WindowID` is named only as the numbering this does not use.

use eden_client::eden_text::{EdenText, resolve};
use eden_client::options::{EdenPref, PrefId};
use eden_client::ui_strings::{Language, StringKey};
use eden_ui::game::game_prefs_window::{GamePrefsWindow, PositionRow, Words};
use eden_ui::game::{Tree, WindowKey};

use crate::world_ui::WorldUi;

/// `(window preference, GetWindowNameID)`.
const WINDOWS: [(u16, u32); 34] = [
    (0x00, 0x2db),   // Dialogue1: `layout::hud::NPC_DIALOGUE_1`
    (0x01, 0x2dc),   // Dialogue2: `NPC_DIALOGUE_2`
    (0x02, 0x2dd),   // MissionGoals: `BLURB`
    (0x03, 0x2de),   // DropBundle: `BUNDLE`
    (0x04, 0x34d),   // Chat: `chat::PREF_WINDOW`
    (0x06, 0x13418), // InGameClock: `ST_CLOCK`
    (0x07, 0x2df),   // Compass: `COMPASS`
    (0x0c, 0x2e1),   // EffectsMonitor: `EFFECTS`
    (0x0d, 0x2e5),   // Hints: `HINT`
    (0x0f, 0x2e6),   // the mission progress panel: `MISSION_PROGRESS`
    (0x17, 0x2e9),   // Skillbar: `SKILL_BAR`
    (0x18, 0x2ea),   // SkillMonitor: `SKILL_MONITOR`
    (0x1a, 0x2ec),   // UpkeepMonitor: `SKILL_UPKEEP`
    (0x1b, 0x2eb),   // SkillWarmup: `SKILL_WARMUP`
    (0x1d, 0x2ed),   // Menu: `START_MENU_BAR`
    (0x1f, 0x2e2),   // EnergyBar: `STAT_ENERGY`
    (0x20, 0x2e3),   // ExperienceBar: `LEVEL_PROGRESS`
    (0x21, 0x2e4),   // HealthBar: `STAT_HEALTH`
    (0x22, 0x2ee),   // TargetDisplay: `TARGET`
    (0x25, 0x99c8),  // TradeButton: `BTN_TRADE`
    (0x26, 0x2f0),   // WeaponBar: `WEAPON_BAR`
    (0x3a, 0x34c),   // Hero: `hero_window` PREF_WINDOW
    (0x3e, 0x34f),   // Friends: `friends_window`
    (0x3f, 0x350),   // Guild: `guild_window`
    (0x42, 0x351),   // Inventory: `inventory/equipment`
    (0x43, 0x31b),   // VaultBox: `inventory/storage`
    (0x44, 0x34b),   // InventoryBags: `inventory`
    (0x46, 0x353),   // MissionMap: `mission_map::PREF_WINDOW`
    (0x48, 0x354),   // Observe: `observer_window`
    (0x49, 0x356),   // Options
    (0x4c, 0x357),   // PartyWindow: `party::WINDOW_KEY`
    (0x4d, 0xcc2a),  // PartySearch: Assumed (GWCA 0x4c, one past)
    (0x53, 0x358),   // QuestLog: `quest_log`
    (0x60, 0xbdf),   // Merchant: `vendor` (the NPC's name in game)
];

/// The game Preferences window's state between frames.
#[derive(Debug, Default)]
pub(crate) struct GamePrefsHost {
    window: Option<GamePrefsWindow>,
    /// "Get current" was clicked.
    pub(super) refresh: bool,
}

impl GamePrefsHost {
    /// The open window, for a notify.
    pub(super) const fn window(&self) -> Option<&GamePrefsWindow> {
        self.window.as_ref()
    }
}

/// `GetCurrentPreferences`: each listed window's saved row on the screen.
fn rows(tree: &Tree) -> Vec<PositionRow> {
    let screen = tree.scale().screen;
    let saved = &tree.placements().rows;
    WINDOWS
        .iter()
        .map(|&(key, name)| {
            let p = saved.get(&WindowKey(key));
            let r = p.map(|p| eden_ui::game::layout::resolve(p, screen, [0.0, 0.0]));
            PositionRow {
                name: StringKey::Id(name),
                visible: if p.is_some_and(|p| p.visible) {
                    "Yes"
                } else {
                    "No"
                }
                .to_owned(),
                position: r.map_or_else(|| "-".to_owned(), |r| format!("{:.0} / {:.0}", r.x, r.y)),
                size: r.map_or_else(|| "-".to_owned(), |r| format!("{:.0} / {:.0}", r.w, r.h)),
            }
        })
        .collect()
}

impl WorldUi {
    /// Each frame: the window open (by its switch) or closed; open, "Get
    /// current" answered.
    pub fn game_prefs_frame(&mut self, tree: &mut Tree) {
        let shown = self
            .options
            .prefs()
            .get(PrefId::Eden(EdenPref::GamePreferencesWindow))
            != 0;
        let language = self.hud.qol.language.unwrap_or(Language::ENGLISH);
        let host = &mut self.hud.dev_tools.game_prefs;
        if !shown {
            host.refresh = false;
            if let Some(w) = host.window.take() {
                w.close(tree);
            }
            return;
        }
        if host.window.is_none() {
            let title = resolve(EdenText::OptionsGamePreferencesWindow, None, language);
            // GWToolbox's own words (English, as its window).
            let words = Words {
                title: &title,
                get_current: "Get current",
                sections: ["In-Game Preferences", "GUI positions"],
                value: "Value",
                heads: ["Visible?", "Position", "Size"],
            };
            let rows = rows(tree);
            host.window = Some(GamePrefsWindow::open(tree, words, rows));
        }
        let Some(w) = host.window.as_ref() else {
            return;
        };
        if std::mem::take(&mut host.refresh) {
            let rows = rows(tree);
            w.set_rows(tree, rows);
        }
        if w.take_closed(tree) {
            if let Some(w) = host.window.take() {
                w.close(tree);
            }
            self.options
                .set_pref(PrefId::Eden(EdenPref::GamePreferencesWindow), 0);
        }
    }
}
