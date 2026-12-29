//! **OURS**: the GWToolbox-port ("toolbox")
//! windows' shared place. Each is keyed in Eden's own range of the layout
//! file ([`key`]), so the tree saves its position and size when a move or a
//! resize ends (`Tree::save_placement`) and the world's layout host keeps
//! the rows per account with the client's windows; on open the saved row
//! places it (`Tree::anchor_window`), and it is kept fully on screen inside the
//! safe padding ([`fit_in`], `Tree::keep_area`; a re-scale or a screen change keeps it so through
//! `KEEP_WINDOWS_IN_VIEW`). Each collapses to its caption on a caption double
//! click (`Tree::set_collapsible`, as `ImGui`'s title bar).
//! Each takes GWToolbox's per-window layout
//! settings ([`WINDOWS`], [`apply_layout`]).
//!
//! Eden-original; [`apply_layout`] follows GWToolbox++
//! `ToolboxUIElement::GetWinFlags` (`upstream/dev` `d67747b9b`).

use super::layout::{WindowKey, frame_flags};
use super::tree::spec::keep_in;
pub use super::widgets::window_frame::{TitleTool, TitleTools};
use super::{FrameId, Tree};

/// The toolbox windows' layout-file keys (Eden's range, after the demo's
/// `0xE000..`).
pub mod key {
    use super::WindowKey;

    /// GWToolbox's Trade window.
    pub const TRADE: WindowKey = WindowKey(0xE100);
    /// Daily Quests.
    pub const DAILY_QUESTS: WindowKey = WindowKey(0xE101);
    /// Builds.
    pub const BUILDS: WindowKey = WindowKey(0xE102);
    /// Hero Builds.
    pub const HERO_BUILDS: WindowKey = WindowKey(0xE103);
    /// Travel.
    pub const TRAVEL: WindowKey = WindowKey(0xE104);
    /// Account Inventory.
    pub const ACCOUNT_INVENTORY: WindowKey = WindowKey(0xE105);
    /// Party Statistics.
    pub const PARTY_STATISTICS: WindowKey = WindowKey(0xE106);
    /// Completion.
    pub const COMPLETION: WindowKey = WindowKey(0xE107);
    /// Audio Settings.
    pub const AUDIO: WindowKey = WindowKey(0xE108);
    /// The material price viewer.
    pub const MATERIAL_PRICES: WindowKey = WindowKey(0xE109);
    /// The party damage meter.
    pub const DAMAGE: WindowKey = WindowKey(0xE10A);
    /// Pcons.
    pub const PCONS: WindowKey = WindowKey(0xE10B);
    /// Drop Tracker.
    pub const DROP_TRACKER: WindowKey = WindowKey(0xE10C);
    /// Hotkeys.
    pub const HOTKEYS: WindowKey = WindowKey(0xE10D);
    /// Market.
    pub const MARKET: WindowKey = WindowKey(0xE10E);
    /// Observer Export.
    pub const OBSERVER_EXPORT: WindowKey = WindowKey(0xE10F);
    /// Party Search.
    pub const PARTY_SEARCH: WindowKey = WindowKey(0xE110);
    /// Reroll.
    pub const REROLL: WindowKey = WindowKey(0xE111);
    /// Materials.
    pub const MATERIALS: WindowKey = WindowKey(0xE112);
    /// The Enemy Window.
    pub const ENEMIES: WindowKey = WindowKey(0xE113);
    /// Observer Parties as a table.
    pub const OBSERVER_PARTIES: WindowKey = WindowKey(0xE114);
    /// Observer Player.
    pub const OBSERVER_PLAYER: WindowKey = WindowKey(0xE115);
    /// Observer Target.
    pub const OBSERVER_TARGET: WindowKey = WindowKey(0xE116);
    /// Target Info.
    pub const TARGET_INFO: WindowKey = WindowKey(0xE117);
    /// Duping.
    pub const DUPING: WindowKey = WindowKey(0xE118);
    /// Agent Appearance.
    pub const AGENT_APPEARANCE: WindowKey = WindowKey(0xE119);
    /// Faction Leaderboard.
    pub const FACTION_LEADERBOARD: WindowKey = WindowKey(0xE11A);
    /// Playstyle Restrictions.
    pub const PLAYSTYLE: WindowKey = WindowKey(0xE11B);
    /// Notepad.
    pub const NOTEPAD: WindowKey = WindowKey(0xE11C);
    /// Armory.
    pub const ARMORY: WindowKey = WindowKey(0xE11D);
    /// The weather settings window.
    pub const WEATHER: WindowKey = WindowKey(0xE11E);
    /// The hero team editor.
    pub const HERO_TEAM_EDITOR: WindowKey = WindowKey(0xE11F);
    /// Info.
    pub const INFO: WindowKey = WindowKey(0xE120);
    /// Playbooks.
    pub const PLAYBOOKS: WindowKey = WindowKey(0xE121);
    /// The playbook editor.
    pub const PLAYBOOK_EDITOR: WindowKey = WindowKey(0xE122);
    /// Day and Night.
    pub const DAY_NIGHT: WindowKey = WindowKey(0xE123);
    // The dev-tool windows (`0xE130..`, clear of the info window's).
    /// Packet Logger.
    pub const PACKET_LOGGER: WindowKey = WindowKey(0xE130);
    /// String Decoder.
    pub const STRING_DECODER: WindowKey = WindowKey(0xE131);
    /// Performance.
    pub const PERFORMANCE: WindowKey = WindowKey(0xE132);
    /// Skill List.
    pub const SKILL_LIST: WindowKey = WindowKey(0xE133);
    /// Door Monitor.
    pub const DOOR_MONITOR: WindowKey = WindowKey(0xE134);
    /// Game Preferences.
    pub const GAME_PREFERENCES: WindowKey = WindowKey(0xE135);
}

/// The Materials window's frame name (`game::materials` builds it).
pub const MATERIALS_NAME: &str = "EdenMaterials";

/// The standard button art's (134705, 32 x 32) clear rows above and below
/// its drawn body: rows 0-3 and 25-31 have alpha 0 (the decoded art); the
/// nine-slice keeps a third of the art (10.7 units) at each end 1:1, so the
/// body is this far inside the button's rect at every scale.
pub const BUTTON_CLEAR: [super::Unit; 2] = [4.0, 7.0];
/// The edit box art's (134716, 32 x 16) rows that read as clear above and
/// below its drawn frame (else the edit sits 1-2 px low beside a button):
/// row 0 is clear and
/// row 1 is a dark outline (19, 21, 19) lost on the dark window, so the
/// frame reads from row 2; row 15 is clear but bright (133, 135, 132), and
/// filtering bleeds it about half a unit below the frame. **OURS** past the
/// alpha: the 2 and the 0.5.
pub const EDIT_CLEAR: [super::Unit; 2] = [2.0, 0.5];

/// The standard button art's clear columns at each side (texels 0-1, the
/// decoded art).
pub const BUTTON_CLEAR_SIDE: super::Unit = 2.0;

/// The drawn body of a standard button at
/// `button`: inside its art's clear rows ([`BUTTON_CLEAR`]) and columns
/// ([`BUTTON_CLEAR_SIDE`]). An icon centred on this is centred on what the
/// eye sees; the rect's own centre is 1.5 units below it.
#[must_use]
pub fn button_body(button: super::Rect) -> super::Rect {
    let w = button.w - 2.0 * BUTTON_CLEAR_SIDE;
    let h = button.h - BUTTON_CLEAR[0] - BUTTON_CLEAR[1];
    super::Rect::new(
        button.x + BUTTON_CLEAR_SIDE,
        button.y + BUTTON_CLEAR[0],
        w.max(0.0),
        h.max(0.0),
    )
}

/// The height of an edit beside a native-height button of height
/// `button_h`: the client's edit native height (18), one
/// line plus the edit's border ([`super::widgets::edit_box::BORDER`], 3 + 3), where the
/// button's is one line plus [`super::widgets::button::BORDER_SUM`] (20): 18 at the
/// default scale, and the same line at every scale.
#[must_use]
pub fn edit_height_beside(button_h: super::Unit) -> super::Unit {
    let [_, bottom, _, top] = super::widgets::edit_box::BORDER;
    (button_h - super::widgets::button::BORDER_SUM[1] + bottom + top).max(0.0)
}

/// The rect an
/// edit box takes beside a standard button of rect `button` (same x and
/// width as given in `edit`): the client's edit height
/// ([`edit_height_beside`]), its drawn frame (inside [`EDIT_CLEAR`])
/// centred on the button's drawn body ([`button_body`]).
#[must_use]
pub fn edit_beside_button(edit: super::Rect, button: super::Rect) -> super::Rect {
    let h = edit_height_beside(button.h);
    let body = button_body(button);
    let frame_h = h - EDIT_CLEAR[0] - EDIT_CLEAR[1];
    let top = body.y + (body.h - frame_h) * 0.5 - EDIT_CLEAR[0];
    super::Rect::new(edit.x, top, edit.w, h)
}

/// Keys `window` as `key`: placed from its saved row (else where it was
/// opened), which the tree fits to the screen; its saved row is left as it
/// was (the next drop saves the new place).
pub fn place(tree: &mut Tree, window: FrameId, key: WindowKey) {
    // Every toolbox window collapses on a caption
    // double click (GWToolbox's `ImGui` windows).
    tree.set_collapsible(window, true);
    tree.set_toolbox_look(window);
    tree.anchor_window(window, key, frame_flags::LEFT | frame_flags::TOP);
}

/// One toolbox window: its key, its frame name, its title (the Options group
/// it sits in), the GWToolbox file its window comes from (`None`: Eden's
/// own window) and whether it takes GWToolbox's per-window layout settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slot {
    /// Its layout-file key.
    pub key: WindowKey,
    /// Its frame name (`Tree::name`); `None`: no window any more.
    pub name: Option<&'static str>,
    /// Its title.
    pub title: eden_client::eden_text::EdenText,
    /// Its GWToolbox file.
    pub file: Option<&'static str>,
    /// It takes the layout rows (`ToolboxUIElement`'s): off for a window
    /// GWToolbox draws outside a `ToolboxUIElement`, and for a slot kept for
    /// its number only (Damage is a widget snapped to the party window).
    pub layout: bool,
}

/// Every toolbox window, the one table of their keys, by slot
/// ([`eden_client::options::PrefId::ToolboxWindow`]'s first number). Append
/// only: a slot's number is saved in the prefs file.
pub const WINDOWS: [Slot; 42] = {
    use eden_client::eden_text::EdenText as T;
    const fn gwtb(key: WindowKey, name: &'static str, title: T, file: &'static str) -> Slot {
        Slot {
            key,
            name: Some(name),
            title,
            file: Some(file),
            layout: true,
        }
    }
    const fn unlaid(slot: Slot) -> Slot {
        Slot {
            layout: false,
            ..slot
        }
    }
    [
        gwtb(
            key::TRADE,
            "QolTrade",
            T::TradeWindowTitle,
            "TradeWindow.cpp",
        ),
        gwtb(
            key::DAILY_QUESTS,
            "EdenDailyQuests",
            T::DailyTitle,
            "DailyQuestsWindow.cpp",
        ),
        gwtb(
            key::BUILDS,
            "EdenBuilds",
            T::BuildsTitle,
            "BuildsWindow.cpp",
        ),
        gwtb(
            key::HERO_BUILDS,
            "EdenHeroBuilds",
            T::HeroBuildsTitle,
            "HeroBuildsWindow.cpp",
        ),
        gwtb(key::TRAVEL, "QolTravel", T::TravelTitle, "TravelWindow.cpp"),
        gwtb(
            key::ACCOUNT_INVENTORY,
            "EdenAccountInventory",
            T::AccountInvTitle,
            "AccountInventoryWindow.cpp",
        ),
        gwtb(
            key::PARTY_STATISTICS,
            "EdenSkillStats",
            T::SkillStatsTitle,
            "PartyStatisticsWindow.cpp",
        ),
        gwtb(
            key::COMPLETION,
            "EdenCompletion",
            T::CompletionTitle,
            "CompletionWindow.cpp",
        ),
        gwtb(
            key::AUDIO,
            "EdenAudioSettings",
            T::AudioTitle,
            "AudioSettings.cpp",
        ),
        Slot {
            key: key::MATERIAL_PRICES,
            name: Some("EdenMaterialPrices"),
            title: T::MatPricesTitle,
            file: None,
            layout: true,
        },
        Slot {
            key: key::DAMAGE,
            name: None,
            title: T::DamageTitle,
            file: Some("PartyDamage.cpp"),
            layout: false,
        },
        gwtb(key::PCONS, "EdenPcons", T::PconsTitle, "PconsWindow.cpp"),
        gwtb(
            key::DROP_TRACKER,
            "EdenDropTracker",
            T::OptionsDropTrackerWindow,
            "DropTrackerWindow.cpp",
        ),
        gwtb(
            key::HOTKEYS,
            "EdenHotkeys",
            T::HotkeysTitle,
            "HotkeysWindow.cpp",
        ),
        gwtb(
            key::MARKET,
            "QolMarket",
            T::MarketWindowTitle,
            "GWMarketWindow.cpp",
        ),
        gwtb(
            key::OBSERVER_EXPORT,
            "QolObserverExport",
            T::OptionsObserverExportWindow,
            "ObserverExportWindow.cpp",
        ),
        gwtb(
            key::PARTY_SEARCH,
            "QolPartySearch",
            T::PartySearchTitle,
            "PartySearchWindow.cpp",
        ),
        gwtb(key::REROLL, "QolReroll", T::RerollTitle, "RerollWindow.cpp"),
        gwtb(
            key::MATERIALS,
            MATERIALS_NAME,
            T::OptionsMaterialsWindow,
            "MaterialsWindow.cpp",
        ),
        gwtb(
            key::INFO,
            "EdenInfoWindow",
            T::OptionsInfoWindow,
            "InfoWindow.cpp",
        ),
        gwtb(
            key::PACKET_LOGGER,
            "QolPacketLogger",
            T::OptionsPacketLoggerWindow,
            "PacketLoggerWindow.cpp",
        ),
        gwtb(
            key::STRING_DECODER,
            "QolStringDecoder",
            T::OptionsStringDecoderWindow,
            "StringDecoderWindow.cpp",
        ),
        gwtb(
            key::PERFORMANCE,
            "QolPerformance",
            T::OptionsPerformanceWindow,
            "PerformanceWindow.cpp",
        ),
        gwtb(
            key::SKILL_LIST,
            "QolSkillList",
            T::OptionsSkillListWindow,
            "SkillListingWindow.cpp",
        ),
        gwtb(
            key::DOOR_MONITOR,
            "QolDoorMonitor",
            T::OptionsDoorMonitorWindow,
            "DoorMonitorWindow.cpp",
        ),
        gwtb(
            key::GAME_PREFERENCES,
            "QolGamePreferences",
            T::OptionsGamePreferencesWindow,
            "GuildWarsPreferencesWindow.cpp",
        ),
        gwtb(
            key::OBSERVER_PARTIES,
            "EdenObserverParties",
            T::OptionsObserverPartyWindow,
            "ObserverPartyWindow.cpp",
        ),
        gwtb(
            key::ENEMIES,
            "QolEnemies",
            T::OptionsEnemyWindow,
            "EnemyWindow.cpp",
        ),
        gwtb(
            key::DUPING,
            "QolDuping",
            T::OptionsDupingWindow,
            "DupingWindow.cpp",
        ),
        gwtb(
            key::TARGET_INFO,
            "QolTargetInfo",
            T::OptionsTargetInfoWindow,
            "TargetInfoWindow.cpp",
        ),
        gwtb(
            key::OBSERVER_PLAYER,
            "QolObserverPlayer",
            T::OptionsObserverPlayerWindow,
            "ObserverPlayerWindow.cpp",
        ),
        gwtb(
            key::OBSERVER_TARGET,
            "QolObserverTarget",
            T::OptionsObserverTargetWindow,
            "ObserverTargetWindow.cpp",
        ),
        gwtb(
            key::AGENT_APPEARANCE,
            "EdenAgentAppearance",
            T::AppearanceTitle,
            "AgentAppearanceWindow.cpp",
        ),
        gwtb(
            key::FACTION_LEADERBOARD,
            "EdenFactionLeaderboard",
            T::FactionTitle,
            "FactionLeaderboardWindow.cpp",
        ),
        gwtb(
            key::PLAYSTYLE,
            "EdenPlaystyleRestrictions",
            T::PlaystyleTitle,
            "PlaystyleRestrictionsWindow.cpp",
        ),
        gwtb(
            key::NOTEPAD,
            "QolNotepad",
            T::QolNotepadTitle,
            "NotePadWindow.cpp",
        ),
        gwtb(key::ARMORY, "Armory", T::ArmoryTitle, "ArmoryWindow.cpp"),
        // A settings panel in GWToolbox (`WeatherModule.cpp`).
        unlaid(gwtb(
            key::WEATHER,
            "EdenWeatherEditor",
            T::WeatherEditorTitle,
            "WeatherModule.cpp",
        )),
        // `TeamBuild.cpp`'s own `ImGui` window.
        unlaid(gwtb(
            key::HERO_TEAM_EDITOR,
            "EdenHeroTeamEditor",
            T::HeroBuildsTitle,
            "HeroBuildsWindow.cpp",
        )),
        // Its place is kept; OURS: no layout rows (GWToolbox's window
        // takes them).
        unlaid(gwtb(
            key::PLAYBOOKS,
            "QolPlaybooks",
            T::PlaybooksTitle,
            "PlaybooksWindow.cpp",
        )),
        // `PlaybookWindow.cpp`'s own `ImGui` window.
        unlaid(gwtb(
            key::PLAYBOOK_EDITOR,
            "QolPlaybookEditor",
            T::PlaybookEditorTitle,
            "PlaybookWindow.cpp",
        )),
        gwtb(
            key::DAY_NIGHT,
            "EdenDayNight",
            T::DayNightTitle,
            "GwForeverWindow.cpp",
        ),
    ]
};

/// The layout slot of the window keyed `key`: `None` for a key [`WINDOWS`]
/// lacks or one without the layout rows.
#[must_use]
pub fn slot_of(key: WindowKey) -> Option<u8> {
    WINDOWS
        .iter()
        .position(|s| s.key == key && s.layout)
        .and_then(|i| u8::try_from(i).ok())
}

/// The key of the toolbox window named `name` ([`WINDOWS`]), `None` for a
/// name the table lacks.
#[must_use]
pub fn key_named(name: &str) -> Option<WindowKey> {
    WINDOWS.iter().find(|s| s.name == Some(name)).map(|s| s.key)
}

/// One window's layout settings, read from the prefs
/// ([`eden_client::options::toolbox_window`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "GWToolbox's four independent switches"
)]
pub struct Layout {
    /// "Show titlebar".
    pub titlebar: bool,
    /// "Show close button".
    pub close: bool,
    /// "Auto Size".
    pub auto_size: bool,
    /// "Auto-resize on collapse/expand".
    pub collapse_resize: bool,
    /// "Collapsed size", device px (0 = keep).
    pub collapsed: [u32; 2],
    /// "Expanded size", device px (0 = keep).
    pub expanded: [u32; 2],
    /// "Lock Position".
    pub lock_move: bool,
    /// "Lock Size".
    pub lock_size: bool,
}

impl Layout {
    /// Slot `slot`'s settings through `get`.
    pub fn read(slot: u8, get: impl Fn(eden_client::options::PrefId) -> u32) -> Self {
        use eden_client::options::{PrefId, toolbox_window as f};
        let at = |field| get(PrefId::ToolboxWindow(slot, field));
        Self {
            titlebar: at(f::TITLEBAR) != 0,
            close: at(f::CLOSE) != 0,
            auto_size: at(f::AUTO_SIZE) != 0,
            collapse_resize: at(f::COLLAPSE_RESIZE) != 0,
            collapsed: [at(f::COLLAPSED_W), at(f::COLLAPSED_H)],
            expanded: [at(f::EXPANDED_W), at(f::EXPANDED_H)],
            lock_move: at(f::LOCK_MOVE) != 0,
            lock_size: at(f::LOCK_SIZE) != 0,
        }
    }
}

/// Every open toolbox window takes its layout
/// settings ([`Layout::read`] through `get`), as `GetWinFlags` each frame
/// (`ToolboxUIElement.cpp` 248-270):
/// - "Show titlebar" off: no title strip ([`Tree::set_titleless`],
///   `NoTitleBar`); a window without one has no close box either (`ImGui`
///   draws it in the title bar) and does not collapse;
/// - "Show close button" off: no close box
///   ([`super::widgets::window_frame::Window::set_close_shown`]);
/// - "Auto Size" (`AlwaysAutoResize`): the window fitted to its content
///   each frame, growing and shrinking with it ([`content_extent`]; with
///   no child, the size its builder gave it), no resize grips;
/// - "Auto-resize on collapse/expand" (with the title bar): on each collapse
///   or restore, the collapsed or expanded size, a 0 keeping that axis
///   (collapsed, only the width: the height is the caption's).
pub fn apply_layout(tree: &mut Tree, get: impl Fn(eden_client::options::PrefId) -> u32) {
    apply_shared(tree, get, Shared::DEFAULT);
}

/// GWToolbox's `ToolboxSettings` rows that reach every toolbox window, for
/// this frame; the host picks each Outpost / Explorable pair's box by the
/// instance (GWToolbox's `is_in_explorable`: a loading instance takes the
/// outpost's).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shared {
    /// "Show close button in:" (with each window's own "Show close button").
    pub close: bool,
    /// "Show cog in:" and "Show screenshot button in:" (title bar only).
    pub tools: TitleTools,
    /// The windows' layer on the root: 0, or over the host's loading screen
    /// while one is up and "Hide toolbox on loading screens" is off.
    pub layer: i32,
}

impl Shared {
    /// Close boxes shown, no title tools, layer 0.
    pub const DEFAULT: Self = Self {
        close: true,
        tools: TitleTools {
            cog: false,
            camera: false,
        },
        layer: 0,
    };
}

/// A title tool clicked on a toolbox window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ToolClick {
    /// The window.
    pub window: FrameId,
    /// Its slot ([`WINDOWS`]).
    pub slot: u8,
    /// The tool.
    pub tool: TitleTool,
}

/// The cog's and the camera's tips for a window titled `title`
/// (`ToolboxSettings::DrawSettingsCogButtons`' `SetTooltip`s).
#[must_use]
pub fn tool_tips(
    title: eden_client::eden_text::EdenText,
) -> [Option<eden_client::ui_strings::StringKey>; 2] {
    use eden_client::eden_text::EdenText as T;
    use eden_client::ui_strings::StringKey;
    let tip = |text| StringKey::EdenArgs {
        text,
        nums: [0; 3],
        strs: [Some(title), None],
    };
    [Some(tip(T::ToolboxCogTip)), Some(tip(T::ToolboxShotTip))]
}

/// [`apply_layout`] with `shared`'s rows; the title tools clicked since the
/// last frame.
pub fn apply_shared(
    tree: &mut Tree,
    get: impl Fn(eden_client::options::PrefId) -> u32,
    shared: Shared,
) -> Vec<ToolClick> {
    let mut clicks = Vec::new();
    for window in tree.windows_keyed(KEYS) {
        let Some(slot) = tree.window_key(window).and_then(slot_of) else {
            continue;
        };
        let layout = Layout::read(slot, &get);
        apply_one(tree, window, layout, shared.close);
        tree.set_layer(window, shared.layer);
        // Only on a window with its title bar (GWToolbox skips
        // `NoTitleBar` windows).
        let tools = if layout.titlebar {
            shared.tools
        } else {
            TitleTools::default()
        };
        let title = WINDOWS.get(usize::from(slot)).map(|s| s.title);
        if let Some(w) = tree.window_chrome_mut(window) {
            w.set_tools(tools);
            w.set_tool_tips(title.map_or([None; 2], tool_tips));
            if let Some(tool) = w.take_tool_click() {
                clicks.push(ToolClick { window, slot, tool });
            }
        }
    }
    clicks
}

/// "Clamp growing windows to screen bounds"'s memory.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Clamped {
    /// Each clamped window's own place (`original_positions`).
    kept: Vec<(FrameId, [super::Unit; 2])>,
    /// Each open window's rect after the last frame.
    last: Vec<(FrameId, super::Rect)>,
}

/// GWToolbox's `ImGui::ClampAllWindowsToScreen` over the toolbox windows,
/// each frame. On: a shown window whose own place is past the screen's edge
/// (**OURS**: less the safe padding, [`Tree::keep_area`], where the tree
/// keeps it) is moved onto it (and shrunk to it when larger), its own place
/// kept; once that place holds it again it goes back there, even after the
/// player moved it, but not while a press is held (a drag). Off: every kept
/// window goes back to its own place.
///
/// The tree already fits every top-level window to the screen when its
/// rect is set, so a window that grew past the edge arrives here moved: its
/// own place is then its place before it grew (last frame's), unless a press
/// is held (the player's own resize).
pub fn clamp_to_screen(tree: &mut Tree, clamped: &mut Clamped, on: bool) {
    let open = tree.windows_keyed(KEYS);
    clamped.kept.retain(|(w, _)| open.contains(w));
    let last = std::mem::take(&mut clamped.last);
    let moving = tree.has_capture();
    if on {
        for &window in &open {
            let prev = last.iter().find(|(w, _)| *w == window).map(|e| e.1);
            clamp_one(tree, &mut clamped.kept, window, prev, moving);
        }
    } else {
        for (window, own) in std::mem::take(&mut clamped.kept) {
            if let Some(r) = tree.rect(window) {
                tree.set_rect(window, super::Rect::new(own[0], own[1], r.w, r.h));
            }
        }
    }
    clamped.last = open
        .iter()
        .filter_map(|&w| tree.rect(w).map(|r| (w, r)))
        .collect();
}

/// [`clamp_to_screen`] for one open window, `prev` its rect last frame.
#[allow(
    clippy::many_single_char_names,
    clippy::float_cmp,
    reason = "rect names; a size compared with the last one seen"
)]
fn clamp_one(
    tree: &mut Tree,
    kept: &mut Vec<(FrameId, [super::Unit; 2])>,
    window: FrameId,
    prev: Option<super::Rect>,
    moving: bool,
) {
    // The screen less the safe padding, where the tree keeps every GWToolbox
    // window (`Tree::keep_area`).
    let area = tree.keep_area(window);
    let Some(r) = tree.rect(window).filter(|_| tree.visible(window)) else {
        return;
    };
    let at = kept.iter().position(|(w, _)| *w == window);
    // Grown (not by the player): where it was before the tree fitted it.
    let grown = prev.filter(|p| !moving && [p.w, p.h] != [r.w, r.h]);
    let own = at
        .and_then(|i| kept.get(i))
        .map(|e| e.1)
        .or_else(|| grown.map(|p| [p.x, p.y]))
        .unwrap_or([r.x, r.y]);
    let past = own[0] + r.w > area.right()
        || own[1] + r.h > area.bottom()
        || own[0] < area.x
        || own[1] < area.y;
    if past {
        let cut = super::Rect::new(r.x, r.y, r.w.min(area.w), r.h.min(area.h));
        let on_screen = keep_in(cut, area);
        let [x, y] = [on_screen.x, on_screen.y];
        if on_screen != r {
            tree.set_rect(window, on_screen);
        }
        // A collapsed window's own place follows the clamp (GWToolbox).
        let own = if tree.is_collapsed(window) {
            [x, y]
        } else {
            own
        };
        match at.and_then(|i| kept.get_mut(i)) {
            Some(e) => e.1 = own,
            None => kept.push((window, own)),
        }
    } else if let Some(i) = at
        && !moving
    {
        let (_, own) = kept.remove(i);
        tree.set_rect(window, super::Rect::new(own[0], own[1], r.w, r.h));
    }
}

/// GWToolbox's "Position" and "Size"
/// drags (`ToolboxUIElement.cpp` 413-436) over each open toolbox window:
/// a row edited since the last frame (`synced`: what was last written, by
/// slot) moves or sizes the window (kept on the screen); then the rows take
/// the window's own place and size, device px, so a drag shows in them.
/// A closed window's rows keep their last values.
pub fn sync_geometry(
    tree: &mut Tree,
    synced: &mut std::collections::BTreeMap<u8, [u32; 4]>,
    get: impl Fn(eden_client::options::PrefId) -> u32,
    mut set: impl FnMut(eden_client::options::PrefId, u32),
) {
    use eden_client::options::{PrefId, toolbox_window as f};
    const FIELDS: [u8; 4] = [f::POS_X, f::POS_Y, f::SIZE_W, f::SIZE_H];
    let unit = tree.scale().px_per_unit.max(f32::EPSILON);
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a place on the screen, px"
    )]
    let px = |v: super::Unit| (v * unit).round().max(0.0) as u32;
    let units = |v: u32| f32::from(u16::try_from(v).unwrap_or(u16::MAX)) / unit;
    for window in tree.windows_keyed(KEYS) {
        let Some(slot) = tree.window_key(window).and_then(slot_of) else {
            continue;
        };
        let rows = FIELDS.map(|field| get(PrefId::ToolboxWindow(slot, field)));
        if synced.get(&slot).is_some_and(|last| *last != rows) {
            let [x, y, w, h] = rows.map(units);
            let [mw, mh] = tree.resize_min(window);
            tree.set_window_rect(window, super::Rect::new(x, y, w.max(mw), h.max(mh)));
        }
        let Some(r) = tree.rect(window) else {
            continue;
        };
        let now = [px(r.x), px(r.y), px(r.w), px(r.h)];
        for ((field, row), v) in FIELDS.iter().zip(rows).zip(now) {
            if row != v {
                set(PrefId::ToolboxWindow(slot, *field), v);
            }
        }
        synced.insert(slot, now);
    }
}

/// One window's snap rows as last seen, and
/// whether its offset waits for the frame (`snap_offset_needs_init`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SnapSync {
    frame: u32,
    offset: [u32; 2],
    init: bool,
}

/// "Snap to Frame" / "Snap Offset" over each
/// open toolbox window (`ToolboxUIElement.cpp` 378-410,
/// `UpdateLocationAgainstSnappedFrame` 71-112): a frame chosen zeroes the
/// offset and, once the frame shows, takes it from where the window is
/// (unless the offset was edited first); while the frame shows, the window
/// stands at its top-left plus the offset (a drag goes back, as
/// GWToolbox's `SetWindowPos` each frame). Before [`sync_geometry`], so the
/// Position rows show the place.
pub fn sync_snap(
    tree: &mut Tree,
    synced: &mut std::collections::BTreeMap<u8, SnapSync>,
    get: impl Fn(eden_client::options::PrefId) -> u32,
    mut set: impl FnMut(eden_client::options::PrefId, u32),
) {
    use eden_client::options::widget_snap::{BIAS, offset_of, stored_of};
    use eden_client::options::{PrefId, toolbox_window as f};
    let unit = tree.scale().px_per_unit.max(f32::EPSILON);
    #[allow(
        clippy::cast_possible_truncation,
        reason = "a rounded screen offset, px"
    )]
    let px = |v: super::Unit| (v * unit).round() as i32;
    let units = |v: u32| i16::try_from(offset_of(v)).map_or(0.0, f32::from) / unit;
    for window in tree.windows_keyed(KEYS) {
        let Some(slot) = tree.window_key(window).and_then(slot_of) else {
            continue;
        };
        let pref = |field| PrefId::ToolboxWindow(slot, field);
        let frame = get(pref(f::SNAP_FRAME));
        let mut offset = [f::SNAP_X, f::SNAP_Y].map(|field| get(pref(field)));
        let last = synced.entry(slot).or_insert(SnapSync {
            frame,
            offset,
            init: false,
        });
        if frame != last.frame {
            offset = [BIAS; 2];
            set(pref(f::SNAP_X), BIAS);
            set(pref(f::SNAP_Y), BIAS);
            last.init = frame != 0;
        } else if offset != last.offset {
            last.init = false;
        }
        last.frame = frame;
        last.offset = offset;
        let origin = usize::try_from(frame)
            .ok()
            .and_then(|n| n.checked_sub(1))
            .and_then(|i| super::widget_place::snap_origin(tree, i));
        let (Some([ox, oy]), Some(r)) = (origin, tree.rect(window)) else {
            continue;
        };
        if last.init {
            offset = [stored_of(px(r.x - ox)), stored_of(px(r.y - oy))];
            set(pref(f::SNAP_X), offset[0]);
            set(pref(f::SNAP_Y), offset[1]);
            last.offset = offset;
            last.init = false;
        }
        let [x, y] = offset.map(units);
        let at = super::Rect::new(ox + x, oy + y, r.w, r.h);
        if (at.x - r.x).abs() > 0.01 || (at.y - r.y).abs() > 0.01 {
            tree.set_window_rect(window, at);
        }
    }
}

/// [`apply_layout`] for one window.
fn apply_one(tree: &mut Tree, window: FrameId, layout: Layout, zone_close: bool) {
    if tree.is_titleless(window) == layout.titlebar {
        tree.set_titleless(window, !layout.titlebar);
        tree.set_collapsible(window, layout.titlebar);
    }
    let close = layout.close && layout.titlebar && zone_close;
    // "Lock Size" (`NoResize`) as Auto
    // Size takes the grips and their art; "Lock Position" (`NoMove`).
    let grips_off = layout.auto_size || layout.lock_size;
    if let Some(w) = tree.window_chrome_mut(window) {
        w.set_close_shown(close);
        w.set_grip_art(!grips_off);
    }
    tree.set_grips_off(window, grips_off);
    tree.set_move_locked(window, layout.lock_move);
    if layout.auto_size {
        auto_size(tree, window);
    }
    if layout.collapse_resize && layout.titlebar {
        if let Some(collapsed) = tree.take_collapse_change(window) {
            collapse_resize(tree, window, collapsed, layout);
        }
    } else {
        tree.forget_collapse_change(window);
    }
}

/// "Auto Size" (`AlwaysAutoResize`): `window` fitted to its content each
/// frame, growing and shrinking with it, never below its least size nor
/// past the screen ([`content_extent`]; an axis it cannot measure takes the
/// size its builder gave it).
fn auto_size(tree: &mut Tree, window: FrameId) {
    if tree.is_collapsed(window) {
        return;
    }
    let [mw, mh] = tree.resize_min(window);
    let [fw, fh] = content_extent(tree, window, 0);
    let [bw, bh] = tree.default_size(window).unwrap_or([mw, mh]);
    let [dw, dh] = [fw.unwrap_or(bw), fh.unwrap_or(bh)];
    let [sw, sh] = tree.scale().screen;
    let [w, h] = [dw.max(mw).min(sw.max(mw)), dh.max(mh).min(sh.max(mh))];
    if let Some(r) = tree.rect(window)
        && (r.w - w).abs() + (r.h - h).abs() > 0.01
    {
        tree.set_rect(window, super::Rect::new(r.x, r.y, w, h));
    }
}

/// How deep [`content_extent`] looks into nested frames.
const EXTENT_DEPTH: u32 = 6;

/// The size frame `id` needs on each axis to show all of its content, the
/// one content measure every toolbox window's "Auto Size" uses (`ImGui`'s
/// content size plus the window's padding), the largest of its shown
/// children's needs ([`Place`]):
/// - a child kept at the near edge (or placed by its owner): its far edge
///   plus the frame's padding (its content inset there);
/// - a child that follows the frame (stretched, or a scrolling view, which
///   its owner sizes from the frame): the frame's size now plus what the
///   child lacks of its want, or less what it has to spare; a want is a
///   scrolling view's content length on its scroll axis or a nested frame's
///   own [`content_extent`]; with no want it keeps the room it has;
/// - a child kept at the far edge or centred asks nothing.
///
/// `None` on an axis with no shown child to ask. Each want is the content's
/// own length, not the frame's, so the fit holds from frame to frame.
pub fn content_extent(tree: &mut Tree, id: FrameId, depth: u32) -> [Option<super::Unit>; 2] {
    use super::layout::frame_flags as ff;
    use super::widgets::scroll_view::ScrollView;
    let mut need = [None; 2];
    let Some(frame) = tree.rect(id) else {
        return need;
    };
    let inset = tree.content_inset(id);
    for c in tree.children(id).to_vec() {
        if !tree.visible(c) {
            continue;
        }
        let Some(r) = tree.rect(c) else {
            continue;
        };
        let flags = tree.position(c).map(|p| p.flags);
        let view = tree
            .control_mut::<ScrollView>(c)
            .map(|v| (v.content_height(), v.is_horizontal()));
        let want = match view {
            Some((content, false)) => [None, Some(content)],
            Some((content, true)) => [Some(content), None],
            None if depth < EXTENT_DEPTH => content_extent(tree, c, depth.saturating_add(1)),
            None => [None; 2],
        };
        let [.., pad_x, pad_y] = inset;
        let axes = [
            (
                place_on(flags, view.is_some(), ff::LEFT, ff::RIGHT),
                [frame.w, r.w, r.right(), pad_x],
            ),
            (
                place_on(flags, view.is_some(), ff::TOP, ff::BOTTOM),
                [frame.h, r.h, r.bottom(), pad_y],
            ),
        ];
        for ((slot, want), (at, [outer, own, end, pad])) in need.iter_mut().zip(want).zip(axes) {
            // A scrolling view kept at the near edge is sized by its owner's
            // code from the frame (the lists that fill a window): it follows.
            let at = if view.is_some() && want.is_some() && at == Place::Near {
                Place::Follows
            } else {
                at
            };
            let v = match (at, want) {
                (Place::Follows, Some(n)) => outer - own + n,
                // Stretched with nothing to measure (a log, a graph, a
                // field): it keeps the room it has.
                (Place::Follows, None) => outer,
                (Place::Near, _) => end + pad,
                _ => continue,
            };
            *slot = Some(slot.map_or(v, |s: super::Unit| s.max(v)));
        }
    }
    need
}

/// How a child sits on one axis of its frame, for [`content_extent`].
#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    /// Kept at the near edge (or placed by its owner): its far edge plus the
    /// frame's padding is what the frame needs.
    Near,
    /// Stretched with the frame (or a scrolling view its owner lays out):
    /// the frame needs what the child lacks.
    Follows,
    /// Kept at the far edge or centred: it moves with the frame and asks
    /// nothing of it.
    Moves,
}

/// Where a child placed by `flags` (`None`: by its owner's code; `view`: a
/// scrolling view) sits on the axis of edges `lo` / `hi`.
fn place_on(flags: Option<u32>, view: bool, lo: u32, hi: u32) -> Place {
    match flags {
        None if view => Place::Follows,
        None => Place::Near,
        Some(f) => match (f & lo != 0, f & hi != 0) {
            (true, true) => Place::Follows,
            (true, false) => Place::Near,
            _ => Place::Moves,
        },
    }
}

/// "Auto-resize on collapse/expand": `window` just turned `collapsed`.
fn collapse_resize(tree: &mut Tree, window: FrameId, collapsed: bool, layout: Layout) {
    let Some(r) = tree.rect(window) else {
        return;
    };
    let unit = tree.scale().px_per_unit.max(f32::EPSILON);
    let to_units = |px: u32, keep: super::Unit| {
        if px == 0 {
            keep
        } else {
            f32::from(u16::try_from(px).unwrap_or(u16::MAX)) / unit
        }
    };
    let [mw, mh] = tree.resize_min(window);
    let rect = if collapsed {
        super::Rect::new(r.x, r.y, to_units(layout.collapsed[0], r.w).max(mw), r.h)
    } else {
        super::Rect::new(
            r.x,
            r.y,
            to_units(layout.expanded[0], r.w).max(mw),
            to_units(layout.expanded[1], r.h).max(mh),
        )
    };
    if rect != r {
        tree.set_rect(window, rect);
    }
}

/// The toolbox windows (keyed `KEYS`) in the tree, shown or not.
#[must_use]
pub fn open_windows(tree: &Tree) -> Vec<FrameId> {
    tree.windows_keyed(KEYS)
}

/// The toolbox windows' key range ([`key`]: Eden's `0xE100..`).
const KEYS: std::ops::RangeInclusive<u16> = 0xE100..=0xE1FF;
/// GWToolbox's "Global Alpha" bounds, percent (`ToolboxTheme.cpp` 420-421:
/// `0.20..=1.0`).
pub const ALPHA_PERCENT: std::ops::RangeInclusive<u32> = 20..=100;

/// GWToolbox's "Global Alpha" (`ImGuiStyle::Alpha`,
/// `ToolboxTheme.cpp` 420): every open toolbox window at `percent` / 100
/// opacity, clamped to [`ALPHA_PERCENT`]. A fading window (opening or
/// closing) is left to its fade and takes the alpha the frame after.
/// The client's own windows are not touched, as GWToolbox's alpha reaches
/// only its `ImGui` windows.
pub fn set_alpha(tree: &mut Tree, percent: u32) {
    let percent = percent.clamp(*ALPHA_PERCENT.start(), *ALPHA_PERCENT.end());
    let alpha = f32::from(u8::try_from(percent).unwrap_or(100)) / 100.0;
    for window in tree.windows_keyed(KEYS) {
        if !tree.is_fading(window) && (tree.opacity(window) - alpha).abs() > f32::EPSILON {
            tree.set_opacity(window, alpha);
        }
    }
}

/// `window` shrunk to its room ([`Tree::keep_area`]: the screen, a
/// GWToolbox window's less the safe padding) when larger (not below its
/// least size, which the tree cuts at the screen), then moved into it.
pub fn keep_on_screen(tree: &mut Tree, window: FrameId) {
    let area = tree.keep_area(window);
    if let Some(r) = tree.rect(window) {
        let [mw, mh] = tree.resize_min(window);
        let fit = super::Rect::new(
            r.x,
            r.y,
            r.w.min(area.w.max(mw)).max(mw),
            r.h.min(area.h.max(mh)).max(mh),
        );
        let kept = keep_in(fit, area);
        if kept != r {
            tree.set_rect(window, kept);
        }
    }
}

/// `ImGuiStyle::DisplaySafeAreaPadding` (3, 3), GWToolbox px.
pub const SAFE_AREA_PX: f32 = 3.0;

/// The one rule for a GWToolbox window on the screen (or a panel on its
/// `area`), from `ImGui`'s `CalcWindowAutoFitSize`: `rect` is cut to `area`
/// less [`SAFE_AREA_PX`] on each side (grown with the interface,
/// [`super::text_size::gwtb_unit`]), and what is cut scrolls; then it is
/// moved inside that room. **OURS**: `ImGui`'s `ClampWindowPos` keeps only
/// `DisplayWindowPadding` (19 px) of a window on the display; Eden keeps all of
/// it on.
#[must_use]
pub fn fit_in(rect: super::Rect, area: super::Rect, scale: &super::UiScale) -> super::Rect {
    let room = safe_area(area, scale);
    let cut = super::Rect::new(rect.x, rect.y, rect.w.min(room.w), rect.h.min(room.h));
    keep_in(cut, room)
}

/// The screen's room for a GWToolbox window ([`safe_area`] of the screen,
/// as [`Tree::keep_area`] gives an open one): what a window sizes its
/// content to before it opens.
#[must_use]
pub fn screen_room(scale: &super::UiScale) -> super::Rect {
    let [w, h] = scale.screen;
    safe_area(super::Rect::new(0.0, 0.0, w, h), scale)
}

/// `area` less [`SAFE_AREA_PX`] (grown with the interface) on each side:
/// the room [`fit_in`] keeps a GWToolbox window in (the tree's
/// [`Tree::keep_area`] for one on the screen).
#[must_use]
pub fn safe_area(area: super::Rect, scale: &super::UiScale) -> super::Rect {
    let pad = SAFE_AREA_PX / super::text_size::gwtb_unit(scale);
    super::Rect::new(
        area.x + pad,
        area.y + pad,
        (area.w - 2.0 * pad).max(0.0),
        (area.h - 2.0 * pad).max(0.0),
    )
}

/// `window`'s client area (window-local) under its `style`'s
/// border.
#[must_use]
pub fn client(tree: &Tree, window: FrameId, style: u32) -> Option<super::Rect> {
    let r = tree.rect(window)?;
    let [left, top, right, bottom] = super::widgets::window_frame::client_border(style);
    Some(super::Rect::new(
        left,
        top,
        (r.w - left - right).max(0.0),
        (r.h - top - bottom).max(0.0),
    ))
}

/// The gap above a window's [`footer`] (**OURS**).
pub const FOOTER_GAP: super::Unit = 4.0;

/// The height a [`footer`] takes of its window, its gap included.
#[must_use]
pub fn footer_room(tree: &Tree) -> super::Unit {
    super::widgets::button::native_height(tree.scale()) + FOOTER_GAP
}

/// GWToolbox's website footer: a button `text` as wide as `window`'s client
/// area, kept at its bottom (the window's rows leave [`footer_room`]).
pub fn footer(tree: &mut Tree, window: FrameId, text: &str) -> FrameId {
    let h = super::widgets::button::native_height(tree.scale());
    let [width, height] = tree.content_size(window);
    let button = super::widgets::button::Button::new(
        super::text::LabelText::Authored(eden_client::ui_art::RichText::from_text(text)),
        super::TextSource::Runtime,
        super::widgets::button::ButtonSkin::Standard,
    );
    let rect = super::Rect::new(0.0, (height - h).max(0.0), width, h);
    tree.add_anchored(
        window,
        super::FrameSpec::new(rect, Box::new(button)),
        frame_flags::LEFT | frame_flags::RIGHT | frame_flags::BOTTOM,
    )
}

/// Lays `id` at `rect` (parent-local) when it is elsewhere; an
/// anchored frame takes it as its new left-top anchored position (a plain
/// `set_rect` would be undone by the next relayout).
pub fn put(tree: &mut Tree, id: FrameId, rect: super::Rect) {
    if tree.rect(id) == Some(rect) {
        return;
    }
    let parent = tree.parent(id).unwrap_or_else(|| tree.root());
    let size = tree.content_size(parent);
    let [l, t, _, _] = tree.content_inset(parent);
    let local = super::Rect::new(rect.x - l, rect.y - t, rect.w, rect.h);
    tree.set_position(
        id,
        super::layout::FramePosition::from_rect(local, size, frame_flags::LEFT | frame_flags::TOP),
    );
}

/// Drags `window`'s bottom-right grip by `by`; its rect
/// before and after.
#[cfg(test)]
pub fn drag_grip(tree: &mut Tree, window: FrameId, by: [super::Unit; 2]) -> [super::Rect; 2] {
    let before = tree.rect(window).unwrap_or_default();
    let corner = [before.x + before.w - 2.0, before.y + before.h - 2.0];
    let to = [corner[0] + by[0], corner[1] + by[1]];
    crate::game::test_support::drag(tree, corner, to);
    [before, tree.rect(window).unwrap_or_default()]
}

#[cfg(test)]
mod tests;
