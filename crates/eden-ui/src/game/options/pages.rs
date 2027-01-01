//! The Options window's pages as tables: each tab's rows, in the client's
//! order, with the client's string ids and prefs (General, Graphics, Sound,
//! Control, Interface,
//! Gamepad), then Eden's one tab (**OURS**), whose pages
//! are its categories' and come from [`super::registry`].
//!
//! **What is left out, and why**:
//! the audio language's drop list (Eden plays one set of voices), the
//! refresh-rate list and the
//! full-screen modes (Eden enumerates no display modes), the speaker
//! configuration line (Eden opens no audio device), the KRGB box
//! (territory-gated off outside Korea), the Control page's action list and
//! the Interface page's window list (`Pending`), the gamepad
//! cursor speed (not built: its presets' values are file data Eden does not
//! know), and the Graphics page's "Auto Detect" button (string `0x557`, last
//! row; **OURS**: hidden, Eden has no rule that picks its own settings from the
//! machine).
//!
//! The text language's list is the client's, its place and label; **OURS**:
//! each language is named in itself (the client names it in the current one,
//! which a player who cannot read that one does not find).

use eden_client::eden_text::EdenText;
use eden_client::options::{PrefId, enum_pref, flag, value};

/// A row's text: a client string by id, or one of Eden's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Text {
    /// A client string (the coded text id).
    Client(u32),
    /// A client string with another in its `%str1%`.
    ClientWith(u32, u32),
    /// One of Eden's strings.
    Eden(EdenText),
}

/// What a page button does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Sound's "Reset All": every sound pref to its default.
    SoundDefaults,
    /// Interface's "Restore Defaults": every HUD window visible again
    /// (the positions' half is `Pending`).
    WindowDefaults,
    /// Interface's "Undo Changes": every listed HUD window back to its place
    /// and visibility as they were when the page opened; made disabled,
    /// enabled while something differs from that (the host's verdict,
    /// [`super::OptionsWindow::set_action_enabled`]).
    UndoChanges,
    /// A button whose behaviour Eden does not have yet: shown disabled.
    Pending,
    /// Eden's System "Search options key" (**OURS**): the next key pressed
    /// binds [`super::ACTION_SEARCH`] (disabled without the Control page's
    /// binds, as in the pregame).
    BindSearchKey,
    /// GWToolbox's "Spawn all blocked items
    /// (n)" (`ItemDrops.cpp` 700): the drops the filter blocked drawn again
    /// (`OptionsWindow::blocked_drops`).
    SpawnBlockedDrops,
    /// `FavorTracker`'s "Check Now": `/favor` sent
    /// ([`super::OptionsWindow::take_pressed`]).
    FavorCheckNow,
    /// …its "Play": the favor sound played (`take_pressed`).
    FavorSoundPlay,
    /// …its "Reset": the sound file back to its default.
    FavorSoundReset,
    /// `TextToSpeechModule`'s "Click Here to get %s API credentials"
    /// (`DrawSettingsInternal` 1901): the provider's sign-up page opened
    /// (`take_pressed`).
    TtsSignup,
    /// `BackupModule`'s "Create backup now..." (`BackupModule.cpp` 480):
    /// the save dialog, then the archive (`take_pressed`).
    BackupCreate,
    /// …its "Browse for backup..." (492): the open dialog, then the restore
    /// question (`take_pressed`).
    BackupBrowse,
    /// `TeamspeakModule`'s status button (`TeamspeakModule.cpp` 513):
    /// connect or disconnect (`take_pressed`; its label is the host's).
    Teamspeak3Status,
    /// `Teamspeak5Module`'s (`Teamspeak5Module.cpp` 558).
    Teamspeak5Status,
    /// `TwitchModule`'s status button (`TwitchModule.cpp` 469).
    TwitchStatus,
    /// "Click Here to get a Twitch Oauth Token" (505).
    TwitchGetToken,
    /// Eden's "Export settings..." (**OURS**): the share picker
    /// (`crate::game::share_picker`, `take_pressed`).
    ShareExport,
    /// Eden's "Import settings..." (**OURS**): a file picked, read, shown
    /// (`crate::game::share_picker::ShareImport`, `take_pressed`).
    ShareImport,
    /// Eden's "Import from GWToolbox..." (**OURS**): `GWToolbox`'s own settings
    /// read, shown in the same window (`take_pressed`).
    ShareImportToolbox,
    /// Eden's "Undo last import" (**OURS**): asks, then puts the stores back
    /// from the import's backup (`take_pressed`).
    ShareUndo,
    /// Eden's "Send test notification" (**OURS**; GWToolbox has none): one
    /// toast through the live backend whatever the rules say, its outcome
    /// on [`Status::ToastTest`] (`take_pressed`).
    ToastTest,
}

/// `TeamspeakModule`'s lines the host shows ([`Status::Teamspeak3`],
/// `DrawSettingsInternal` 527-546).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ts3Line {
    /// "Server: \<name>" / "Server: Not Connected" (527-533).
    Server,
    /// "Host: \<host>:\<port>" (535-537).
    Host,
    /// "Users: \<n>" (538-540).
    Users,
    /// "Use the /ts3 command…", disabled (546).
    Note,
}

/// `BackupModule`'s lines the host shows ([`Status::Backup`],
/// `DrawSettingsInternal` 469-560).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackupLine {
    /// "File types to include in the backup:" (472).
    Kinds,
    /// "Restore from a previously created backup archive:" (489).
    Restore,
    /// The auto-backup line (558).
    Auto,
    /// "Auto-backup folder: %s", disabled (559).
    Folder,
}

/// `TextToSpeechModule`'s lines the host shows by the provider
/// ([`Status::Tts`], `DrawSettingsInternal` 1865–2027).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TtsLine {
    /// "TTS Provider:" (1869).
    ProviderHeading,
    /// "API Configuration:" (1880).
    ApiConfig,
    /// The provider's note, yellow (1908).
    Note,
    /// The locked-down provider's first-sentence note, disabled (1920).
    FirstSentenceNote,
    /// The API credits warning (1964).
    Warning,
    /// "Custom NPC Voice Assignment:" (1977).
    VoicesHeading,
    /// Its first help line (1978).
    VoicesHelp1,
    /// Its second (1979).
    VoicesHelp2,
}

/// The host's lines ([`Row::Status`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// `FavorTracker`'s "File ID %d is (not) a valid sound file".
    FavorSoundFile,
    /// …its favor message beside "Check Now".
    FavorMessage,
    /// `TextToSpeechModule`'s "Recent Activity:" (0) and its voice-log
    /// lines (1..=5, newest first; `DrawSettingsInternal` 2029–2043).
    VoiceLog(u8),
    /// One of `TextToSpeechModule`'s provider lines.
    Tts(TtsLine),
    /// One of `BackupModule`'s lines.
    Backup(BackupLine),
    /// One of `TeamspeakModule`'s lines.
    Teamspeak3(Ts3Line),
    /// One of `Teamspeak5Module`'s (the same four, 572-589).
    Teamspeak5(Ts3Line),
    /// `TwitchModule`'s "Re-connect after making changes…" (514).
    TwitchNote,
    /// The test notification's outcome (sent, or why it could not be).
    ToastTest,
}

/// One row of a page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Row {
    /// A heading (text style 8).
    Header(Text),
    /// A line of text.
    Note(Text),
    /// A check box over a boolean pref; `inverted`: the box shows `!pref`.
    Check {
        /// The client's frame name (Eden's for an Eden row).
        name: &'static str,
        /// Its label.
        text: Text,
        /// Its pref.
        pref: PrefId,
        /// The box shows the pref's negation.
        inverted: bool,
        /// Enabled only while this pref is on.
        enabled_by: Option<PrefId>,
    },
    /// A label and a drop list whose rows are `(text, pref value)`.
    Drop {
        /// The drop list's frame name.
        name: &'static str,
        /// The label.
        text: Text,
        /// Its pref.
        pref: PrefId,
        /// The rows.
        items: &'static [(Text, u32)],
    },
    /// A label and a slider over `min..=max` of a value pref.
    Slider {
        /// The slider's frame name.
        name: &'static str,
        /// The label.
        text: Text,
        /// Its pref.
        pref: PrefId,
        /// The left end.
        min: u32,
        /// The right end.
        max: u32,
    },
    /// A label and a number box over a pref (GWToolbox's `InputInt`):
    /// a typed number applies at once, up to `max`.
    Number {
        /// The box's frame name.
        name: &'static str,
        /// The label.
        text: Text,
        /// Its pref.
        pref: PrefId,
        /// The largest value (`decimal`: the largest float's bits).
        max: u32,
        /// The switch it depends on.
        enabled_by: Option<PrefId>,
        /// A float held as its bits (GWToolbox's `InputFloat`): shown with
        /// three decimals, a typed value clamped to `0..=max`.
        decimal: bool,
    },
    /// A label and a colour control over a colour pref
    /// (`0xAARRGGBB`, `super::super::widgets::colour_pick`).
    Colour {
        /// The control's frame name.
        name: &'static str,
        /// The label.
        text: Text,
        /// Its pref.
        pref: PrefId,
    },
    /// A list's heading line and its editor under it
    /// (`super::super::list_edit`), over the host's lists
    /// ([`super::OptionsWindow::set_lists`]), not a pref.
    List {
        /// The heading.
        text: Text,
        /// The list.
        list: eden_client::qol::lists::ListId,
    },
    /// The visual-quality slider: a preset, not a pref.
    Quality,
    /// The gamma slider: 0.=1000 mapped onto `FullscreenGamma`.
    Gamma,
    /// The Control page's action list and key editor (`keys::KeysPane`),
    /// over the rest of the page.
    Keys,
    /// The Interface page's window list: one box per [`HUD_WINDOWS`] row
    /// whose frame Eden has.
    Windows,
    /// The title tracker's "Show/Hide Titles" list
    /// (`TitleTrackerWidget.cpp:492`–`:501`): one box per tracked title,
    /// labelled with the title's client name, over `PrefId::TitleShown`.
    Titles,
    /// What is left of 100 % after the chances
    /// `prefs` (tenths of a percent), as GWToolbox's "Clear weather: x %"
    /// line (`WeatherModule.cpp` 1586-1588); follows the sliders.
    Remainder {
        /// The chance prefs.
        prefs: &'static [PrefId],
    },
    /// The Bonds widget's per-bond boxes
    /// (`BondsWidget.cpp` 481-491): its line, then one box per bond,
    /// labelled with the skill's client name, over `PrefId::BondEnabled`.
    Bonds,
    /// GWToolbox's "Enable the following features:" (`ToolboxSettings.cpp`
    /// 357-389): its heading and line, then one box per optional feature
    /// (`super::registry::MODULES`) in columns, over each feature's own switch.
    Modules,
    /// One toolbox window's layout rows
    /// (`ToolboxUIElement.cpp` 463-498): "Show titlebar", "Show close
    /// button", "Auto Size", "Auto-resize on collapse/expand" and the
    /// collapsed / expanded sizes, over `PrefId::ToolboxWindow(slot, _)`.
    ToolboxWindow {
        /// The window's slot (`super::super::toolbox::WINDOWS`).
        slot: u8,
    },
    /// GWToolbox's "Chat Commands for Toolbox
    /// Settings" (`ChatCommands.cpp` 1703): its line, the "Filter
    /// settings..." field and the matching `/tb_setting` lines
    /// (`super::setting_help`), not a pref.
    SettingCommands {
        /// The line above the field.
        text: Text,
    },
    /// A line the host sets ([`super::OptionsWindow::set_status`]); hidden,
    /// and no height, until it does.
    Status(Status),
    /// A push button.
    Button {
        /// The client's frame name.
        name: &'static str,
        /// Its label.
        text: Text,
        /// What it does.
        action: Action,
    },
}

/// One tab.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Page {
    /// The tab's label.
    pub tab: Text,
    /// Disabled in the pregame dialog.
    pub in_world_only: bool,
    /// Its rows, top to bottom.
    pub rows: &'static [Row],
}

const fn c(id: u32) -> Text {
    Text::Client(id)
}

const fn t(text: EdenText) -> Text {
    Text::Eden(text)
}

const fn check(name: &'static str, id: u32, index: u8) -> Row {
    Row::Check {
        name,
        text: c(id),
        pref: PrefId::Flag(index),
        inverted: false,
        enabled_by: None,
    }
}

const fn check_inv(name: &'static str, id: u32, index: u8) -> Row {
    Row::Check {
        name,
        text: c(id),
        pref: PrefId::Flag(index),
        inverted: true,
        enabled_by: None,
    }
}

const fn post(name: &'static str, id: u32, index: u8) -> Row {
    Row::Check {
        name,
        text: c(id),
        pref: PrefId::Flag(index),
        inverted: false,
        enabled_by: Some(PrefId::Flag(flag::POST_PROCESS)),
    }
}

const fn slider(name: &'static str, id: u32, index: u8, min: u32, max: u32) -> Row {
    Row::Slider {
        name,
        text: c(id),
        pref: PrefId::Value(index),
        min,
        max,
    }
}

const fn drop(name: &'static str, id: u32, pref: PrefId, items: &'static [(Text, u32)]) -> Row {
    Row::Drop {
        name,
        text: c(id),
        pref,
        items,
    }
}

const fn button(name: &'static str, id: u32, action: Action) -> Row {
    Row::Button {
        name,
        text: c(id),
        action,
    }
}

/// "General Options": the drop lists and sliders, then the check boxes
/// in the client's order.
const GENERAL: &[Row] = &[
    Row::Header(c(0x972e)),
    drop(
        "LanguagesDropList",
        0x561,
        PrefId::Value(value::LANGUAGE),
        &[
            (t(EdenText::LanguageNameEnglish), 0),
            (t(EdenText::LanguageNameKorean), 1),
            (t(EdenText::LanguageNameFrench), 2),
            (t(EdenText::LanguageNameGerman), 3),
            (t(EdenText::LanguageNameItalian), 4),
            (t(EdenText::LanguageNameSpanish), 5),
            (t(EdenText::LanguageNameTraditionalChinese), 6),
            (t(EdenText::LanguageNameSimplifiedChinese), 7),
            (t(EdenText::LanguageNameJapanese), 8),
            (t(EdenText::LanguageNamePolish), 9),
            (t(EdenText::LanguageNameRussian), 10),
            (t(EdenText::LanguageNameBorkish), 17),
        ],
    ),
    drop(
        "FilterDropList",
        0x562,
        PrefId::ChatFilter,
        &[(c(0x563), 0), (c(0x564), 1), (c(0x565), 2)],
    ),
    drop(
        "ClockDropList",
        0x1_3419,
        PrefId::Value(value::CLOCK_MODE),
        &[(c(0x1_341a), 0), (c(0x1_341b), 1), (c(0x1_341c), 2)],
    ),
    drop(
        "PregameSceneDropList",
        0x1_37b2,
        PrefId::Value(value::PREGAME_SCENE),
        &[(c(0x5b), 0), (c(0x5c), 1), (c(0xca33), 2), (c(0xe215), 3)],
    ),
    slider("FloaterScaleSlider", 0x7bc6, value::FLOATER_SCALE, 0, 100),
    slider("CameraFovSlider", 0x1_87b0, value::CAMERA_FOV, 50, 100),
    slider(
        "CameraRotateSlider",
        0x1_87b1,
        value::CAMERA_ROTATION_SPEED,
        25,
        175,
    ),
    check("CheckHideAccountName", 0x1_3705, flag::HIDE_ACCOUNT_NAME),
    check("CheckCompassLock", 0x1_3417, flag::LOCK_COMPASS),
    check_inv("CheckMouseDisableWalk", 0x571, flag::MOUSE_WALKING),
    check("CheckMouseInvertVertical", 0x572, flag::INVERT_CAMERA),
    check("CheckWalkDoubleTap", 0x587, flag::DOUBLE_TAP_WALK),
    check_inv(
        "CheckMouseDisableAction",
        0x570,
        flag::DOUBLE_CLICK_DISABLED,
    ),
    check("CheckTargetHighlight", 0x57d, flag::NEARBY_NAMES_PVP),
    check(
        "CheckWindowDisableClose",
        0xd747,
        flag::KEEP_WINDOWS_ON_ESCAPE,
    ),
    check("CheckSkillHotkeyDisableTip", 0xd746, flag::NO_SKILLBAR_TIPS),
    check("CheckSkillEffectDisableTip", 0xd801, flag::NO_EFFECT_TIPS),
    check(
        "CheckFloaterSkillShowText",
        0xdbe1,
        flag::SKILL_FLOATER_TEXT,
    ),
    check(
        "CheckTargetEnableAutoForCombat",
        0x1_1f39,
        flag::AUTO_TARGET_FOES,
    ),
    check(
        "CheckTargetEnableAutoForNonCombat",
        0x1_1f3a,
        flag::AUTO_TARGET_OTHERS,
    ),
    check_inv(
        "CheckTargetTagDistanceFadeEnable",
        0x1_3191,
        flag::NO_NAME_FADE,
    ),
    check(
        "CheckSkillDescriptionUseConciseText",
        0x1_2c3f,
        flag::CONCISE_SKILL_TEXT,
    ),
    check(
        "CheckIgnoreNonFriendWhispers",
        0x1_87ad,
        flag::WHISPERS_FRIENDS_ONLY,
    ),
    check("CheckChatTimestamps", 0x1_87af, flag::CHAT_TIMESTAMPS),
    check("CheckInventoryCollapseBags", 0x1_87be, flag::COLLAPSED_BAGS),
    check(
        "CheckInventoryShowRarity",
        0x1_87bf,
        flag::ITEM_RARITY_BORDER,
    ),
    check("CheckNameplatesShowOther", 0x5c4, flag::ALLY_NAMES),
    check("CheckNameplatesShowTargets", 0x5c6, flag::FOE_NAMES),
    check(
        "CheckLegacyStartMissionButton",
        0x1_396b,
        flag::LEGACY_MISSION_BUTTON,
    ),
    check("CheckDialogPinning", 0x1_3706, flag::DIALOG_PINNING),
    check(
        "CheckStartMenuDragging",
        0x1_3707,
        flag::START_MENU_DRAGGING,
    ),
    check("CheckMobileHUD", 0x1_3b4d, flag::MOBILE_HUD),
];

/// `DropScale` while the mobile interface is on: its own preference, without
/// the two largest sizes.
pub(super) const MOBILE_SCALE: Row = drop(
    "DropScale",
    0x573,
    PrefId::Value(value::MOBILE_UI_SCALE),
    &[
        (c(0x575), eden_client::options::INTERFACE_SMALL),
        (c(0x574), 0),
        (c(0x576), 1),
        (c(0x577), 2),
    ],
);

/// "Graphics Options" and its Advanced part.
const GRAPHICS: &[Row] = &[
    Row::Header(c(0x545)),
    drop(
        "DropResolution",
        0x546,
        PrefId::Value(value::SCREEN_BORDERLESS),
        &[(c(0x547), 0), (c(0x1_3410), 1), (c(0x1_87ab), 2)],
    ),
    drop(
        "DropMultiSample",
        0x554,
        PrefId::AntiAlias,
        &[
            (c(0x550), 0),
            (c(0x1_36f7), 1),
            (c(0x551), 2),
            (c(0x552), 3),
            (c(0x553), 4),
            (c(0x1_87ac), 5),
        ],
    ),
    drop(
        "DropScale",
        0x573,
        PrefId::Enum(enum_pref::INTERFACE_SIZE),
        &[
            (c(0x575), eden_client::options::INTERFACE_SMALL),
            (c(0x574), 0),
            (c(0x576), 1),
            (c(0x577), 2),
            (c(0x1_3701), 3),
            (c(0x1_3702), 4),
        ],
    ),
    check("ChkDpiScaling", 0x1_3703, flag::DPI_SCALING),
    Row::Quality,
    Row::Header(c(0x556)),
    drop(
        "CboTerrainQlty",
        0x56c,
        PrefId::Enum(enum_pref::TERRAIN_QUALITY),
        &[(c(0x56d), 1), (c(0x56e), 2), (c(0x56f), 3)],
    ),
    drop(
        "CboReflectQlty",
        0x567,
        PrefId::Enum(enum_pref::REFLECTIONS),
        &[(c(0x568), 0), (c(0x569), 1), (c(0x56a), 2), (c(0x56b), 3)],
    ),
    drop(
        "CboTextureQlty",
        0x57e,
        PrefId::Value(value::TEXTURE_LOD),
        &[(c(0x57f), 2), (c(0x580), 1), (c(0x581), 0)],
    ),
    drop(
        "CboShadowQlty",
        0x578,
        PrefId::Enum(enum_pref::SHADOW_QUALITY),
        &[
            (c(0x579), 0),
            (c(0x57a), 1),
            (c(0x57b), 2),
            (c(0x57c), 3),
            (c(0x1_87b2), 4),
        ],
    ),
    drop(
        "CboShaderQlty",
        0xac88,
        PrefId::Enum(enum_pref::SHADER_QUALITY),
        &[(c(0xac89), 1), (c(0xac8a), 2), (c(0xac8b), 3)],
    ),
    drop(
        "CboFpsLimit",
        0x1_3411,
        PrefId::Enum(enum_pref::FRAME_LIMITER),
        &[
            (c(0x550), 0),
            (c(0x1_3412), 1),
            (c(0x1_3413), 2),
            (c(0x1_3414), 3),
        ],
    ),
    Row::Gamma,
    Row::Check {
        name: "ChkForceFiltering",
        text: c(0x1_1de5),
        pref: PrefId::Value(value::TEX_FILTER_MODE),
        inverted: false,
        enabled_by: None,
    },
    check("ChkPostProcess", 0x555, flag::POST_PROCESS),
    post("ChkBloomHD", 0x1_36f8, flag::BLOOM_HD),
    post("ChkSsao", 0x1_36f9, flag::SSAO),
    post("ChkCrtEffect", 0x1_396a, flag::CRT_EFFECT),
    check("ChkVsync", 0x559, flag::VERTICAL_SYNC),
    check("ChkHdUi", 0x1_36fa, flag::HD_UI),
    check("ChkPlayerResolution", 0x1_6faa, flag::PLAYER_RESOLUTION),
    check("ChkNoLod", 0x1_3415, flag::NO_LOD),
    check("ChkNoImpostors", 0x1_3af5, flag::DISABLE_IMPOSTORS),
];

/// "Sound Options". Every frame name on this page is **Eden's own**; the
/// labels are the client's.
const SOUND: &[Row] = &[
    Row::Header(c(0x582)),
    slider("SliderMaster", 0x1_3416, value::VOL_MASTER, 0, 100),
    slider("SliderMusic", 0x585, value::VOL_MUSIC, 0, 100),
    slider("SliderBackground", 0x583, value::VOL_BACKGROUND, 0, 100),
    slider("SliderEffects", 0x584, value::VOL_EFFECT, 0, 100),
    slider("SliderDialog", 0x9731, value::VOL_DIALOG, 0, 100),
    slider("SliderUi", 0x9732, value::VOL_UI, 0, 100),
    slider("SliderSoundQuality", 0x586, value::SOUND_QUALITY, 0, 4),
    check_inv("CheckMuteInBackground", 0xc56f, flag::SOUND_GLOBAL_FOCUS),
    check("CheckSoftware3d", 0x1_3704, flag::SOUND_SOFTWARE_3D),
    check("CheckOptimizeStereo", 0x1_4614, flag::SOUND_OPTIMIZE_STEREO),
    // "Speaker Configuration: Stereo": Eden mixes to two channels.
    Row::Note(Text::ClientWith(0x1_460e, 0x1_460f)),
    button("BtnResetAll", 0x16, Action::SoundDefaults),
];

/// "Control Options": the heading, then the key editor.
const CONTROL: &[Row] = &[Row::Header(c(0x972f)), Row::Keys];

/// One HUD window the Interface page lists. `title` is the window's title id,
/// which the box shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HudWindow {
    /// The control's frame name (`[GmView]` key), which Eden's frames share.
    pub name: &'static str,
    /// Its title string.
    pub title: u32,
    /// Its preference-window id.
    pub pref: u8,
}

const fn hud(name: &'static str, title: u32, pref: u8) -> HudWindow {
    HudWindow { name, title, pref }
}

/// The listed HUD windows (a box for each whose window exists). The
/// customize-mode move handles (the place) are [`crate::game::place`].
pub const HUD_WINDOWS: [HudWindow; 25] = [
    hud("Chat", 0x34d, 0x04),
    hud("Compass", 0x2df, 0x07),
    hud("DamageMonitor", 0xca1e, 0x08),
    hud("StClock", 0x1_3418, 0x06),
    hud("District", 0x2e0, 0x0a),
    hud("DnStat", 0xe21b, 0x0b),
    hud("Effects", 0x2e1, 0x0c),
    hud("LevelProgress", 0x2e3, 0x20),
    hud("MissionProgress", 0x2e6, 0x0f),
    hud("NpcDialogue1", 0x2db, 0x00),
    hud("NpcDialogue2", 0x2dc, 0x01),
    hud("Blurb", 0x2dd, 0x02),
    hud("Hint", 0x2e5, 0x0d),
    hud("NotifyText", 0xca3b, 0x12),
    hud("SkillBar", 0x2e9, 0x17),
    hud("SkillMonitor", 0x2ea, 0x18),
    hud("SkillUpkeep", 0x2ec, 0x1a),
    hud("SkillWarmup", 0x2eb, 0x1b),
    hud("StatEnergy", 0x2e2, 0x1f),
    hud("StatHealth", 0x2e4, 0x21),
    hud("Target", 0x2ee, 0x22),
    hud("BtnTrade", 0x99c8, 0x25),
    hud("WeaponBar", 0x2f0, 0x26),
    hud("TaskTracker", 0x1_36d2, 0x24),
    hud("InputGuide", 0x1_36d0, 0x0e),
];

/// "Interface Options": the window list and its buttons. The two buttons'
/// frame names are **Eden's own**.
const INTERFACE: &[Row] = &[
    Row::Header(c(0x9730)),
    Row::Note(c(0x2f6)),
    Row::Windows,
    Row::Note(c(0x2f8)),
    button("BtnRestoreDefaults", 0xa3ca, Action::WindowDefaults),
    button("BtnUndoChanges", 0xa3fe, Action::UndoChanges),
];

/// "Gamepad Options". Both frame names are **Eden's own**.
const GAMEPAD: &[Row] = &[
    Row::Header(c(0x1_36f6)),
    drop(
        "DropModifierMode",
        0x1_36d3,
        PrefId::Flag(flag::GAMEPAD_MODIFIER_TOGGLE),
        &[(c(0x1_36c3), 0), (c(0x1_36c4), 1)],
    ),
    check(
        "CheckDynamicTargeting",
        0x1_36fc,
        flag::GAMEPAD_DYNAMIC_TARGETING,
    ),
];

/// The tabs, in order: the client's six, then Eden's one (**OURS**): its
/// rows are the shown category's, generated from
/// [`super::registry`], under a second tab row of categories.
pub const PAGES: [Page; 7] = [
    page(0x9729, false, GENERAL),
    page(0x972c, false, GRAPHICS),
    page(0x972d, false, SOUND),
    page(0x972b, true, CONTROL),
    page(0x972a, true, INTERFACE),
    page(0x1_36f5, false, GAMEPAD),
    Page {
        tab: t(EdenText::OptionsTabEden),
        in_world_only: false,
        rows: &[],
    },
];

/// A client tab: its label id, whether it is in-world only, its rows.
const fn page(tab: u32, in_world_only: bool, rows: &'static [Row]) -> Page {
    Page {
        tab: c(tab),
        in_world_only,
        rows,
    }
}

/// The client's Sound tab, whose rows [`super::layout`] sets as the client's.
pub const SOUND_TAB: usize = 2;

/// The words under a slider's label, over its left and right ends.
pub(super) fn slider_ends(row: Row) -> Option<[Text; 2]> {
    match row {
        Row::Slider {
            pref: PrefId::Value(value::SOUND_QUALITY),
            ..
        } => Some([c(0xc56d), c(0xc56e)]),
        _ => None,
    }
}

/// The Eden tab.
pub const EDEN_TAB: usize = 6;

/// The client's Interface tab.
pub const INTERFACE_TAB: usize = 4;
