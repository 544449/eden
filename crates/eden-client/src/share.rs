//! Sharing settings: one file the user saves and another Eden reads
//! (nothing is sent anywhere). This module holds the marks that decide what may
//! leave the PC, and the export.
//!
//! **Marks** ([`Mark`]): every option, list and settings file has one, in
//! one place, used by the export and the import alike. A new `EdenPref`
//! or [`ListId`] does not build without one (exhaustive matches); the
//! client's own options and the other `[prefs]` keys are listed in
//! [`CLIENT_MARKS`] and [`pref_key_mark`], and a key not listed is
//! [`Mark::No`].
//!
//! **The file** (`version = 1`, TOML): `[options]` and `[layout]` hold
//! prefs lines (`Key = "value"`, the prefs file's own encoding), `[lists]`
//! each chosen list as an array of rows (an array of cells), `[files]` each
//! chosen settings file's text. The export walks the marks: a prefs line is
//! written only when its key has a mark other than [`Mark::No`] and its part
//! is ticked; a list or file only when its mark allows and it is ticked.
//! Character lines, unknown keys and every [`Mark::No`] store never reach
//! the file.

mod eden_marks;
mod import;
#[cfg(test)]
mod tests;
pub mod toolbox;

pub use import::{
    Chosen, ImportChoice, ImportError, ImportPlan, MAX_IMPORT_BYTES, MAX_VALUE_CHARS, PrefChange,
    parse_import,
};

use std::collections::BTreeSet;

pub use eden_marks::eden_mark;

use crate::options::{
    CHARACTER_LINE, HIDDEN_WINDOWS_KEY, OPEN_WINDOWS_KEY, OptionsPrefs, PrefId, SPECS, breakout,
    enum_pref, flag, toolbox_window, value,
};
use crate::qol::lists::{ListId, Lists};

/// The file's format version.
pub const VERSION: i64 = 1;
/// The file name the save dialog offers.
pub const FILE_NAME: &str = "eden-settings.toml";

/// The profiles' folder in Eden's data folder (`/tb save` / `/tb load`).
pub const PROFILES_DIR: &str = "profiles";

/// A profile's file name for the name the player typed: cleaned as a
/// template's name (no path separators, no `..`, no control characters, a
/// bounded length), a Windows device name refused; `None` when nothing
/// usable is left. Always a plain file name inside [`PROFILES_DIR`].
#[must_use]
pub fn profile_file_name(typed: &str) -> Option<String> {
    use crate::template::apply::{clean_name, is_device_name};
    let units: Vec<u16> = typed.encode_utf16().collect();
    let stem = String::from_utf16_lossy(&clean_name(&units)?);
    (!is_device_name(&stem)).then(|| format!("{stem}.{PROFILE_EXTENSION}"))
}

/// A profile file's extension (a share file).
pub const PROFILE_EXTENSION: &str = "toml";

/// May a store leave the PC, and how.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Mark {
    /// Shared freely: numbers and choices that only change what Eden shows.
    Yes,
    /// Text a person typed (it may name someone): shown in full to the user
    /// before the file is written.
    Shown,
    /// Makes Eden send something, act by itself, spend or move items or
    /// gold, hide names or keep something private: exported; an import lists
    /// a change to it by name, unticked.
    Guarded,
    /// Never written to the file, never read from one.
    No,
}

impl Mark {
    /// Whether the store may be written to a file at all.
    #[must_use]
    pub const fn shareable(self) -> bool {
        !matches!(self, Self::No)
    }
}

/// The parts the user ticks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Part {
    /// The options (`[prefs]` lines of the options).
    Options,
    /// Window places and visibility.
    Layout,
    /// Key binds.
    Binds,
    /// The Options lists (aliases, filters, …) and the hotkeys.
    Lists,
    /// Builds and hero builds.
    Builds,
    /// The minimap's markers, lines and polygons.
    Markers,
}

impl Part {
    /// Every part, in the picker's order.
    pub const ALL: [Self; 6] = [
        Self::Options,
        Self::Layout,
        Self::Binds,
        Self::Lists,
        Self::Builds,
        Self::Markers,
    ];
}

/// The settings files a share may carry, beside the prefs and the lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ShareFile {
    /// `eden-keybinds.txt`: rebinds.
    Keybinds,
    /// `eden-ui-layout.txt`: window places.
    UiLayout,
    /// `widget_layout.txt`: the toolbox widgets' places.
    WidgetLayout,
    /// `builds.json`.
    Builds,
    /// `herobuilds.json`.
    HeroBuilds,
    /// `Markers.json`: the minimap's markers, lines, polygons (with names).
    Markers,
    /// `eden-hotkeys.txt`: hotkeys can send chat and use items.
    Hotkeys,
}

impl ShareFile {
    /// Every file, in the picker's order.
    pub const ALL: [Self; 7] = [
        Self::Keybinds,
        Self::UiLayout,
        Self::WidgetLayout,
        Self::Builds,
        Self::HeroBuilds,
        Self::Markers,
        Self::Hotkeys,
    ];

    /// The file's name in Eden's data folder (and its key in `[files]`).
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Keybinds => "eden-keybinds.txt",
            Self::UiLayout => "eden-ui-layout.txt",
            Self::WidgetLayout => "widget_layout.txt",
            Self::Builds => "builds.json",
            Self::HeroBuilds => "herobuilds.json",
            Self::Markers => "Markers.json",
            Self::Hotkeys => "eden-hotkeys.txt",
        }
    }

    /// Its mark: build names, marker names and hotkey lines are typed text.
    #[must_use]
    pub const fn mark(self) -> Mark {
        match self {
            Self::Keybinds | Self::UiLayout | Self::WidgetLayout => Mark::Yes,
            Self::Builds | Self::HeroBuilds | Self::Markers | Self::Hotkeys => Mark::Shown,
        }
    }

    /// The part it belongs to.
    #[must_use]
    pub const fn part(self) -> Part {
        match self {
            Self::Keybinds => Part::Binds,
            Self::UiLayout | Self::WidgetLayout => Part::Layout,
            Self::Builds | Self::HeroBuilds => Part::Builds,
            Self::Markers => Part::Markers,
            Self::Hotkeys => Part::Lists,
        }
    }

    /// Ticked when the picker opens (hotkeys can send chat: unticked).
    #[must_use]
    pub const fn starts_ticked(self) -> bool {
        !matches!(self, Self::Hotkeys)
    }
}

/// A list's mark: keys, tokens, private servers and people's names are
/// [`Mark::No`] (as [`ListId::private`]); a list with typed text is at least
/// [`Mark::Shown`].
#[must_use]
pub const fn list_mark(id: ListId) -> Mark {
    match id {
        ListId::TtsKeyElevenLabs
        | ListId::TtsKeyOpenAi
        | ListId::TtsKeyGoogle
        | ListId::TtsKeyPlayHt
        | ListId::TtsKeyKokoro
        | ListId::Teamspeak3ApiKey
        | ListId::TwitchToken
        | ListId::TwitchChannel
        | ListId::ChatAuthors
        | ListId::RerollExcluded
        | ListId::RerollPreferred
        | ListId::HideNamesOwn
        | ListId::Mods => Mark::No,
        ListId::Pcons | ListId::TravelDestinations => Mark::Yes,
        ListId::TravelAliases
        | ListId::SpecialNpcs
        | ListId::PartySort
        | ListId::CommandAliases
        | ListId::Transmo
        | ListId::ChatWords
        | ListId::ChatPatterns
        | ListId::TradeAlerts
        | ListId::PreferredSkillOrders
        | ListId::MinimapLines
        | ListId::MinimapMarkers
        | ListId::MinimapPolygons
        | ListId::LootBeacons
        | ListId::TtsNpcVoices
        // A typed name or label column, which may name a player.
        | ListId::HealthThresholds
        | ListId::DropsKeepYours
        | ListId::DropsKeepParty
        | ListId::DropsHideYours
        | ListId::DropsHideParty
        | ListId::RangeCircles => Mark::Shown,
    }
}

/// Ticked when the picker opens: command aliases can send chat and move
/// gold, so they start unticked.
#[must_use]
pub const fn list_starts_ticked(id: ListId) -> bool {
    !matches!(id, ListId::CommandAliases)
}

/// The client's own options' marks (`SPECS`' flag, value and enum rows).
/// A row not listed is [`Mark::No`]; a test holds every row listed.
pub const CLIENT_MARKS: &[(PrefId, Mark)] = &[
    (PrefId::Value(value::CLOCK_MODE), Mark::Yes),
    (PrefId::Value(value::PREGAME_SCENE), Mark::Yes),
    (PrefId::Value(value::FLOATER_SCALE), Mark::Yes),
    (PrefId::Value(value::INVENTORY_BAG), Mark::Yes),
    (PrefId::Value(value::STORAGE_BAG_PAGE), Mark::Yes),
    (PrefId::Value(value::SEALED_SEED), Mark::No),
    (PrefId::Value(value::CAMERA_FOV), Mark::Yes),
    (PrefId::Value(value::CAMERA_ROTATION_SPEED), Mark::Yes),
    (PrefId::Flag(flag::HIDE_ACCOUNT_NAME), Mark::Guarded),
    (PrefId::Flag(flag::EMAIL_ADDRESS), Mark::No),
    (PrefId::Flag(flag::SAVE_PASSWORD), Mark::No),
    (PrefId::Flag(flag::LOCK_COMPASS), Mark::Yes),
    (PrefId::Flag(flag::MISSION_MAP_INSET), Mark::Yes),
    (PrefId::Flag(flag::ASK_URL), Mark::Guarded),
    (PrefId::Flag(flag::ASK_WIKI_URL), Mark::Guarded),
    (PrefId::Flag(flag::MOUSE_WALKING), Mark::Yes),
    (PrefId::Flag(flag::INVERT_CAMERA), Mark::Yes),
    (PrefId::Flag(flag::DOUBLE_TAP_WALK), Mark::Yes),
    (PrefId::Flag(flag::DOUBLE_CLICK_DISABLED), Mark::Yes),
    (PrefId::Flag(flag::NEARBY_NAMES_PVP), Mark::Yes),
    (PrefId::Flag(flag::KEEP_WINDOWS_ON_ESCAPE), Mark::Yes),
    (PrefId::Flag(flag::NO_SKILLBAR_TIPS), Mark::Yes),
    (PrefId::Flag(flag::NO_EFFECT_TIPS), Mark::Yes),
    (PrefId::Flag(flag::SKILL_FLOATER_TEXT), Mark::Yes),
    (PrefId::Flag(flag::AUTO_TARGET_FOES), Mark::Guarded),
    (PrefId::Flag(flag::AUTO_TARGET_OTHERS), Mark::Guarded),
    (PrefId::Flag(flag::NO_NAME_FADE), Mark::Yes),
    (PrefId::Flag(flag::CONCISE_SKILL_TEXT), Mark::Yes),
    (PrefId::Flag(flag::WHISPERS_FRIENDS_ONLY), Mark::Guarded),
    (PrefId::Flag(flag::CHAT_TIMESTAMPS), Mark::Yes),
    (PrefId::Flag(flag::COLLAPSED_BAGS), Mark::Yes),
    (PrefId::Flag(flag::ITEM_RARITY_BORDER), Mark::Yes),
    (PrefId::Flag(flag::ALLY_NAMES), Mark::Yes),
    (PrefId::Flag(flag::FOE_NAMES), Mark::Yes),
    (PrefId::Flag(flag::LEGACY_MISSION_BUTTON), Mark::Yes),
    (PrefId::Flag(flag::SHOW_KRGB), Mark::Yes),
    (PrefId::Flag(flag::DIALOG_PINNING), Mark::Yes),
    (PrefId::Flag(flag::START_MENU_DRAGGING), Mark::Yes),
    (PrefId::Flag(flag::MOBILE_HUD), Mark::Yes),
    (PrefId::Value(value::SCREEN_BORDERLESS), Mark::No),
    // The player's own language.
    (PrefId::Value(value::LANGUAGE), Mark::No),
    (PrefId::Enum(enum_pref::INTERFACE_SIZE), Mark::No),
    (PrefId::Flag(flag::DPI_SCALING), Mark::Yes),
    (PrefId::Enum(enum_pref::TERRAIN_QUALITY), Mark::Yes),
    (PrefId::Enum(enum_pref::REFLECTIONS), Mark::Yes),
    (PrefId::Value(value::TEXTURE_LOD), Mark::Yes),
    (PrefId::Enum(enum_pref::SHADOW_QUALITY), Mark::Yes),
    (PrefId::Enum(enum_pref::SHADER_QUALITY), Mark::Yes),
    (PrefId::Enum(enum_pref::FRAME_LIMITER), Mark::No),
    (PrefId::Value(value::FULLSCREEN_GAMMA), Mark::Yes),
    (PrefId::Value(value::TEX_FILTER_MODE), Mark::Yes),
    (PrefId::Flag(flag::POST_PROCESS), Mark::Yes),
    (PrefId::Flag(flag::BLOOM_HD), Mark::Yes),
    (PrefId::Flag(flag::SSAO), Mark::Yes),
    (PrefId::Flag(flag::CRT_EFFECT), Mark::Yes),
    (PrefId::Flag(flag::VERTICAL_SYNC), Mark::Yes),
    (PrefId::Flag(flag::HD_UI), Mark::Yes),
    (PrefId::Flag(flag::PLAYER_RESOLUTION), Mark::Yes),
    (PrefId::Flag(flag::NO_LOD), Mark::Yes),
    (PrefId::Flag(flag::DISABLE_IMPOSTORS), Mark::Yes),
    (PrefId::Value(value::VOL_MASTER), Mark::Yes),
    (PrefId::Value(value::VOL_MUSIC), Mark::Yes),
    (PrefId::Value(value::VOL_BACKGROUND), Mark::Yes),
    (PrefId::Value(value::VOL_EFFECT), Mark::Yes),
    (PrefId::Value(value::VOL_DIALOG), Mark::Yes),
    (PrefId::Value(value::VOL_UI), Mark::Yes),
    (PrefId::Flag(flag::SOUND_GLOBAL_FOCUS), Mark::Yes),
    (PrefId::Value(value::SOUND_QUALITY), Mark::Yes),
    (PrefId::Flag(flag::SOUND_SOFTWARE_3D), Mark::Yes),
    (PrefId::Flag(flag::SOUND_OPTIMIZE_STEREO), Mark::Yes),
    (PrefId::Flag(flag::GAMEPAD_MODIFIER_TOGGLE), Mark::Yes),
    (PrefId::Flag(flag::GAMEPAD_DYNAMIC_TARGETING), Mark::Yes),
    (PrefId::Flag(flag::SHOW_SPEND_ATTRIBUTES), Mark::Yes),
    (PrefId::Flag(flag::WEAPON_SET_1), Mark::Yes),
    (PrefId::Flag(flag::WEAPON_SET_1 + 1), Mark::Yes),
    (PrefId::Flag(flag::WEAPON_SET_1 + 2), Mark::Yes),
    (PrefId::Flag(flag::WEAPON_SET_1 + 3), Mark::Yes),
    (PrefId::Flag(flag::PARTY_SEARCH_ALL_LANGUAGES), Mark::Yes),
    (PrefId::Flag(flag::PARTY_SEARCH_SHUT[0]), Mark::Yes),
    (PrefId::Flag(flag::PARTY_SEARCH_SHUT[1]), Mark::Yes),
    (PrefId::Flag(flag::PARTY_SEARCH_SHUT[2]), Mark::Yes),
    (PrefId::Flag(flag::PARTY_SEARCH_SHUT[3]), Mark::Yes),
    (PrefId::Flag(flag::PARTY_SEARCH_SHUT[4]), Mark::Yes),
    (PrefId::Flag(flag::VENDOR_BAGS[0]), Mark::Yes),
    (PrefId::Flag(flag::VENDOR_BAGS[1]), Mark::Yes),
    (PrefId::Flag(flag::VENDOR_BAGS[2]), Mark::Yes),
    (PrefId::Flag(flag::VENDOR_BAGS[3]), Mark::Yes),
    (PrefId::Flag(flag::VENDOR_BAGS[4]), Mark::Yes),
    (PrefId::Value(value::DISTRICT_LAST_TERRITORY), Mark::No),
    (PrefId::Value(value::DISTRICT_LAST_LANGUAGE), Mark::No),
    (PrefId::Value(value::MOBILE_UI_SCALE), Mark::No),
];

/// A pref's mark.
#[must_use]
pub fn pref_mark(id: PrefId) -> Mark {
    match id {
        PrefId::Eden(pref) => eden_mark(pref),
        PrefId::Flag(_) | PrefId::Value(_) | PrefId::Enum(_) => CLIENT_MARKS
            .iter()
            .find(|&&(p, _)| p == id)
            .map_or(Mark::No, |&(_, m)| m),
        PrefId::ChatFilter
        | PrefId::TitleShown(_)
        | PrefId::BondEnabled(_)
        | PrefId::WindowVisible(_)
        | PrefId::WindowOpen(_)
        | PrefId::ToolboxWindow(..)
        | PrefId::Breakout(..)
        | PrefId::WidgetSnap(..) => Mark::Yes,
        // The machine's anti-aliasing.
        PrefId::AntiAlias => Mark::No,
    }
}

/// A prefs line's key's mark and part; `None` (never shared) for a
/// character line, a key Eden does not know, and every [`Mark::No`] key.
#[must_use]
pub fn pref_key_mark(key: &str) -> Option<(Mark, Part)> {
    if key.starts_with(CHARACTER_LINE) {
        return None;
    }
    let layout = key == HIDDEN_WINDOWS_KEY
        || key == OPEN_WINDOWS_KEY
        || key == toolbox_window::KEY
        || key.starts_with(breakout::KEY_PREFIX)
        || toolbox_window::parse_key(key).is_some();
    if layout {
        return Some((Mark::Yes, Part::Layout));
    }
    let spec = SPECS.iter().find(|s| s.key == key)?;
    let mark = pref_mark(spec.id);
    mark.shareable().then_some((mark, Part::Options))
}

/// What the user chose in the picker.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    /// The ticked parts.
    pub parts: BTreeSet<Part>,
    /// Lists left out (a part ticked, the list unticked).
    pub lists_off: BTreeSet<ListId>,
    /// Files left out.
    pub files_off: BTreeSet<ShareFile>,
}

impl Selection {
    /// Every part ticked, the lists and files as they start
    /// ([`list_starts_ticked`], [`ShareFile::starts_ticked`]).
    #[must_use]
    pub fn opening() -> Self {
        Self {
            parts: Part::ALL.into_iter().collect(),
            lists_off: ListId::ALL
                .into_iter()
                .filter(|&id| !list_starts_ticked(id))
                .collect(),
            files_off: ShareFile::ALL
                .into_iter()
                .filter(|f| !f.starts_ticked())
                .collect(),
        }
    }

    /// Everything ticked.
    #[must_use]
    pub fn everything() -> Self {
        Self {
            parts: Part::ALL.into_iter().collect(),
            ..Self::default()
        }
    }

    fn list(&self, id: ListId) -> bool {
        self.parts.contains(&Part::Lists) && !self.lists_off.contains(&id)
    }

    fn file(&self, f: ShareFile) -> bool {
        self.parts.contains(&f.part()) && !self.files_off.contains(&f)
    }
}

/// What the export reads: the prefs model, the lists, and each settings
/// file's text (absent files left out).
#[derive(Clone, Copy, Debug)]
pub struct Sources<'a> {
    /// The prefs model.
    pub prefs: &'a OptionsPrefs,
    /// The Options lists.
    pub lists: &'a Lists,
    /// `(file, its text)` for the files that exist.
    pub files: &'a [(ShareFile, String)],
}

/// One thing the picker shows in full before the file is written: a
/// [`Mark::Shown`] list with rows or a [`Mark::Shown`] file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShownItem {
    /// A list and its rows, one line each (cells joined by a tab).
    List(ListId, Vec<String>),
    /// A file and its text.
    File(ShareFile, String),
}

/// The [`Mark::Shown`] items `src` holds, in the picker's order.
#[must_use]
pub fn shown_items(src: &Sources<'_>) -> Vec<ShownItem> {
    let mut out: Vec<ShownItem> = ListId::ALL
        .into_iter()
        .filter(|&id| list_mark(id) == Mark::Shown && id.stored())
        .filter(|&id| !src.lists.get(id).is_empty())
        .map(|id| {
            let rows = src.lists.get(id).iter().map(|r| r.join("\t")).collect();
            ShownItem::List(id, rows)
        })
        .collect();
    out.extend(
        src.files
            .iter()
            .filter(|(f, text)| f.mark() == Mark::Shown && !text.is_empty())
            .map(|(f, text)| ShownItem::File(*f, text.clone())),
    );
    out
}

/// The share file for `src` and `sel` (module docs). Walks the marks: a
/// [`Mark::No`] store is never read into it.
#[must_use]
pub fn export(src: &Sources<'_>, sel: &Selection) -> String {
    use toml_edit::{Array, DocumentMut, Item, Table, value as v};
    let mut doc = DocumentMut::new();
    doc.insert("version", v(VERSION));
    let mut options = Table::new();
    let mut layout = Table::new();
    // The prefs model's own lines (no old text: nothing unknown is kept).
    for line in src.prefs.merge_into("").lines().skip(1) {
        let (key, rest) = line.split_once(' ').unwrap_or((line, ""));
        let Some((_, part)) = pref_key_mark(key) else {
            continue;
        };
        if !sel.parts.contains(&part) {
            continue;
        }
        let table = if part == Part::Layout {
            &mut layout
        } else {
            &mut options
        };
        table.insert(key, v(rest));
    }
    if !options.is_empty() {
        doc.insert("options", Item::Table(options));
    }
    if !layout.is_empty() {
        doc.insert("layout", Item::Table(layout));
    }
    let mut lists = Table::new();
    for id in ListId::ALL {
        if !list_mark(id).shareable() || !id.stored() || !sel.list(id) {
            continue;
        }
        let mut rows = Array::new();
        for r in src.lists.get(id) {
            rows.push(r.iter().map(String::as_str).collect::<Array>());
        }
        lists.insert(id.spec().key, v(rows));
    }
    if !lists.is_empty() {
        doc.insert("lists", Item::Table(lists));
    }
    let mut files = Table::new();
    for (f, text) in src.files {
        if f.mark().shareable() && sel.file(*f) {
            files.insert(f.name(), v(text.as_str()));
        }
    }
    if !files.is_empty() {
        doc.insert("files", Item::Table(files));
    }
    doc.to_string()
}
