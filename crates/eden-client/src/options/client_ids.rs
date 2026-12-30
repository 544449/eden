//! The client's pref table indices: flags, values and enums.

/// Pref-flag table indices the dialog reads and writes (the client's flag table).
pub mod flag {
    /// `PlatformAutoLogin` (LOCAL), cleared by a logout from character select.
    pub const PLATFORM_AUTO_LOGIN: u8 = 0x68;
    /// Chat filter, "maximum" half (ACCT).
    pub const CHAT_FILTER_MAX: u8 = 0x02;
    /// Chat filter, "none" half (ACCT).
    pub const CHAT_FILTER_NONE: u8 = 0x03;
    /// "Show text in skill floaters".
    pub const SKILL_FLOATER_TEXT: u8 = 0x11;
    /// "Show KRGB ratings in game." (territory-gated).
    pub const SHOW_KRGB: u8 = 0x12;
    /// Double-click to attack/interact. **Set = a single click acts** (the box, inverted, checked =
    /// the flag clear = only a double click acts): while it is clear the default world action drops
    /// a single click (`crate::world_action`).
    pub const DOUBLE_CLICK_DISABLED: u8 = 0x15;
    /// Invert mouse control of camera (the camera's invert).
    pub const INVERT_CAMERA: u8 = 0x16;
    /// Mouse walking, **stored as "on"** (the box says "Disable").
    pub const MOUSE_WALKING: u8 = 0x17;
    /// Weapon set 1 is enabled (the Weapon Sets dialog's first check; the weapon bar makes slot `n`
    /// only with flag `WEAPON_SET_1 + n`). Sets 2–4 are `0x0e`–`0x10`. CHAR location; the character
    /// defaults set all four on unless the device is mobile.
    pub const WEAPON_SET_1: u8 = 0x0d;
    /// The Party Search window's groups: set = shut, by the search mode (0
    /// to 4).
    pub const PARTY_SEARCH_SHUT: [u8; 5] = [0x27, 0x28, 0x29, 0x2a, 0x26];
    /// The Party Search window also lists the other languages' parties (a box
    /// in Europe only).
    pub const PARTY_SEARCH_ALL_LANGUAGES: u8 = 0x2b;
    /// Post-processing.
    pub const POST_PROCESS: u8 = 0x2c;
    /// The level-up button's flag (GWCA `ShowSpendAttributesButton`): set by
    /// the XP bar on a level change, cleared by the button's click or a zero
    /// points-available total. No Options box.
    pub const SHOW_SPEND_ATTRIBUTES: u8 = 0x31;
    /// "Show concise skill descriptions".
    pub const CONCISE_SKILL_TEXT: u8 = 0x32;
    /// "Do not show skill tips on effect monitors".
    pub const NO_EFFECT_TIPS: u8 = 0x33;
    /// "Do not show skill tips on skill bars".
    pub const NO_SKILLBAR_TIPS: u8 = 0x34;
    /// The global-focus sound pref: **play in the background** (the box says "Mute").
    pub const SOUND_GLOBAL_FOCUS: u8 = 0x37;
    /// Auto-target foes.
    pub const AUTO_TARGET_FOES: u8 = 0x39;
    /// Auto-target NPCs, items and objects.
    pub const AUTO_TARGET_OTHERS: u8 = 0x3a;
    /// Always show nearby names in player-versus-player maps.
    pub const NEARBY_NAMES_PVP: u8 = 0x3b;
    /// Name tags do **not** fade (the box says "Fade").
    pub const NO_NAME_FADE: u8 = 0x3c;
    /// The merchant's Sell list shows bag 0 … 4 (the account defaults set each to 1).
    pub const VENDOR_BAGS: [u8; 5] = [0x3d, 0x3e, 0x3f, 0x40, 0x4f];
    /// `VerticalSync` (GWCA's `WaitForVSync = 0x54` is wrong).
    pub const VERTICAL_SYNC: u8 = 0x41;
    /// Double tap forward to auto run.
    pub const DOUBLE_TAP_WALK: u8 = 0x42;
    /// Ask before a URL is handed to the browser (the box is made while the flag is set; its ticked
    /// check box clears it). Not on the dialog.
    pub const ASK_URL: u8 = 0x43;
    /// As [`ASK_URL`], for a URL with `"wiki."` in it.
    pub const ASK_WIKI_URL: u8 = 0x44;
    /// Do not close windows on Escape.
    pub const KEEP_WINDOWS_ON_ESCAPE: u8 = 0x45;
    /// The world map's mission-map inset is open. Not on the dialog.
    pub const MISSION_MAP_INSET: u8 = 0x46;
    /// "Optimize for stereo / headphones". It changes nothing in the client's sound output; Eden
    /// likewise only saves it.
    pub const SOUND_OPTIMIZE_STEREO: u8 = 0x4e;
    /// `PlayerResolution`.
    pub const PLAYER_RESOLUTION: u8 = 0x52;
    /// `NoLod` ("Enhanced Draw Distance").
    pub const NO_LOD: u8 = 0x54;
    /// Whispers from friends only.
    pub const WHISPERS_FRIENDS_ONLY: u8 = 0x55;
    /// Show chat timestamps.
    pub const CHAT_TIMESTAMPS: u8 = 0x56;
    /// Show collapsed inventory bag view.
    pub const COLLAPSED_BAGS: u8 = 0x57;
    /// Show item rarity border.
    pub const ITEM_RARITY_BORDER: u8 = 0x58;
    /// Show ally, NPC and item names.
    pub const ALLY_NAMES: u8 = 0x59;
    /// Show foe names.
    pub const FOE_NAMES: u8 = 0x5a;
    /// Lock compass rotation.
    pub const LOCK_COMPASS: u8 = 0x5c;
    /// The gamepad modifier mode: on, a modifier button toggles instead of being held. Its local
    /// INI key is `EnableGamepad`, a name that does not match that use.
    pub const GAMEPAD_MODIFIER_TOGGLE: u8 = 0x5d;
    /// `DpiScaling`.
    pub const DPI_SCALING: u8 = 0x5e;
    /// `HdUi` ("Enable HD Skill Icons").
    pub const HD_UI: u8 = 0x61;
    /// The post-process bloom HD.
    pub const BLOOM_HD: u8 = 0x62;
    /// The post-process FXAA.
    pub const FXAA: u8 = 0x63;
    /// The post-process SSAO.
    pub const SSAO: u8 = 0x64;
    /// `GamepadAdvancedTargetingDynamicMode`.
    pub const GAMEPAD_DYNAMIC_TARGETING: u8 = 0x66;
    /// `DialogPinning`.
    pub const DIALOG_PINNING: u8 = 0x67;
    /// `StartMenuDragging`.
    pub const START_MENU_DRAGGING: u8 = 0x69;
    /// `SoundSoftware3d`, "Environmental effects": the client's EAX switch
    /// (listener reverb, room sends and occlusion all off without it).
    pub const SOUND_SOFTWARE_3D: u8 = 0x6a;
    /// `HideAccountName`.
    pub const HIDE_ACCOUNT_NAME: u8 = 0x6b;
    /// `EmailAddress` (LOCAL): the login's `BtnRemember`.
    pub const EMAIL_ADDRESS: u8 = 0x2d;
    /// `SavePassword` (LOCAL): the login's `BtnRememberPass`.
    pub const SAVE_PASSWORD: u8 = 0x5f;
    /// `LegacyMissionStartButton`.
    pub const LEGACY_MISSION_BUTTON: u8 = 0x6d;
    /// `CrtEffect` ("Nostalgia Mode").
    pub const CRT_EFFECT: u8 = 0x6e;
    /// `DisableImpostors` ("Disable Lowest `LoD`").
    pub const DISABLE_IMPOSTORS: u8 = 0x6f;
    /// `MobileHud`.
    pub const MOBILE_HUD: u8 = 0x71;
}

/// Pref-value table indices.
pub mod value {
    /// `LastLoginMethod` (LOCAL), set to 0 by a logout from character select.
    pub const LAST_LOGIN_METHOD: u8 = 0x2a;
    /// `DistrictLastVisitedLanguage` (ACCT): the last outpost district's language (Play reads it).
    pub const DISTRICT_LAST_LANGUAGE: u8 = 3;
    /// The same name in the table; the last outpost district's territory (pref 4 is set to the
    /// current territory).
    pub const DISTRICT_LAST_TERRITORY: u8 = 4;
    /// `Language` (LOCAL): the text language, a language slot.
    pub const LANGUAGE: u8 = 0x0a;
    /// `FloaterScale`, 0..=100.
    pub const FLOATER_SCALE: u8 = 7;
    /// `InventoryBag` (LOCAL, 0..=5): the Inventory dialog's docked bag slot plus 1, 0 = none (the
    /// saved attached bag; written when a bag is docked).
    pub const INVENTORY_BAG: u8 = 9;
    /// `StorageBagPage` (LOCAL, 0..=14): the storage window's last page; 0 to 13 the panes, 14
    /// material storage.
    pub const STORAGE_BAG_PAGE: u8 = 0x14;
    /// `FullscreenGamma`, the slider's 0.=1000 mapped.
    pub const FULLSCREEN_GAMMA: u8 = 8;
    /// `SoundQuality`, 0..=4.
    pub const SOUND_QUALITY: u8 = 0x13;
    /// `TextureLod`: 0 high, 1 medium, 2 low.
    pub const TEXTURE_LOD: u8 = 0x15;
    /// `TexFilterMode` ("Use best texture filtering").
    pub const TEX_FILTER_MODE: u8 = 0x16;
    /// `VolBackground`.
    pub const VOL_BACKGROUND: u8 = 0x17;
    /// `VolDialog`.
    pub const VOL_DIALOG: u8 = 0x18;
    /// `VolEffect`.
    pub const VOL_EFFECT: u8 = 0x19;
    /// `VolMusic`.
    pub const VOL_MUSIC: u8 = 0x1a;
    /// `VolUi`.
    pub const VOL_UI: u8 = 0x1b;
    /// `SealedSeed` (LOCAL): the number the Codex Arena's skill pool is drawn
    /// from (`crate::skillbar::sealed`), 0 before the server sent one. Kept
    /// because it comes in the outpost and the battles need it too.
    pub const SEALED_SEED: u8 = 0x21;
    /// `CameraFov`, whole degrees 50..=100.
    pub const CAMERA_FOV: u8 = 0x23;
    /// `CameraRotationSpeed`, 25..=175 (÷ 100).
    pub const CAMERA_ROTATION_SPEED: u8 = 0x24;
    /// `ScreenBorderless`: 0 window, 1 borderless, 2 windowed fullscreen.
    pub const SCREEN_BORDERLESS: u8 = 0x25;
    /// `VolMaster`.
    pub const VOL_MASTER: u8 = 0x26;
    /// `ClockMode`: 0 off, 1 local, 2 server.
    pub const CLOCK_MODE: u8 = 0x27;
    /// `MobileUiScale`: the interface size while the mobile interface is on,
    /// −1..=2 (stored as `u32`, −1 wrapped).
    pub const MOBILE_UI_SCALE: u8 = 0x28;
    /// `GamepadCursorSpeed`.
    pub const GAMEPAD_CURSOR_SPEED: u8 = 0x29;
    /// `PregameScene`: 0..=3 (the four campaigns).
    pub const PREGAME_SCENE: u8 = 0x2b;
}

/// Pref-enum indices (GWCA's `EnumPreference` order).
pub mod enum_pref {
    /// Multisampling: 0 none, 1..=4 MSAA 2x/3x/4x/8x.
    pub const ANTI_ALIASING: u8 = 1;
    /// Reflections 0..=3.
    pub const REFLECTIONS: u8 = 2;
    /// Shader quality 1..=3.
    pub const SHADER_QUALITY: u8 = 3;
    /// Shadow quality 0..=4.
    pub const SHADOW_QUALITY: u8 = 4;
    /// Terrain quality 1..=3.
    pub const TERRAIN_QUALITY: u8 = 5;
    /// Interface size −1..=4 (stored as `u32`, −1 wrapped).
    pub const INTERFACE_SIZE: u8 = 6;
    /// Frame limiter 0..=3.
    pub const FRAME_LIMITER: u8 = 7;
}

/// Interface size "Small", −1 as the client stores it.
pub const INTERFACE_SMALL: u32 = u32::MAX;
