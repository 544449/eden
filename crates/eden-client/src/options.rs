//! The Options window's preferences: one typed model over the client prefs
//! the dialog reads and writes
//! and Eden's own settings (the Eden tabs), persisted
//! in Eden's local prefs file.
//!
//! # What a pref is here
//!
//! A [`PrefId`]: a client pref flag, value or enum by its
//! **table index** (the client's index, which is what the pref getters take, not
//! the serial id the wire carries), one of two values the dialog derives
//! from several ([`PrefId::ChatFilter`], [`PrefId::AntiAlias`]), or an
//! [`EdenPref`]. Each has a [`PrefSpec`]: the key it is saved under, its
//! default, and the values it may hold.
//!
//! - **Defaults** are the client's: ACCT flags from the account defaults,
//!   LOCAL ones from the pref initialisation. A default the client computes
//!   from the device (the graphics enums, post-processing, `NoLod`,
//!   `DisableImpostors`) is what its rule gives on a current device, recorded
//!   per row. An Eden render feature the client lacks starts off (dynamic sun
//!   shadows start baked); any other Eden setting's default is what Eden does
//!   without it.
//! - **Out of range** follows the client's generic value clamp: below the minimum or above the
//!   maximum becomes the **minimum**.
//!
//! # The file
//!
//! [`HEADER`], then one `Key value` line per pref (decimal). Lines this model
//! does not own (the chat's `ChatState`, a later Eden's keys) are kept by
//! [`OptionsPrefs::merge_into`]. A value that will not parse is skipped and
//! reported; it never refuses the file. A pref with no line is at its
//! default and [`OptionsPrefs::is_set`] is false for it. A CHAR pref (the
//! weapon sets, the level-up button) is kept **per character** once the
//! character is known ([`OptionsPrefs::set_character`]): `@<key> <Key>
//! <value>` lines, `<key>` a one-way digest of the character's `Guid`
//! ([`save::character_key`]; never the `Guid`). The ACCT prefs, and
//! the current character's CHAR prefs, that the client's range admits also go
//! to the servers ([`save`]).
//!
//! # Imported values ([`wire`], read only)
//!
//! The client's own stored prefs come in as a second layer under the file:
//! the account blob's `'f'`/`'v'` records (`AtoC 22`, at login) and the
//! LOCAL INI in the archive file id 3. A pref reads **the file's value (the
//! user's change in Eden), else the imported one, else its default**; an
//! imported value is never written to Eden's file and never sent.
//!
//! Source: key names are the client's INI names where the flag table has one, else GWCA's
//! (`UIMgr.h`) or Eden's. The timer settings' defaults and ranges are GWToolbox++'s ([`timer`],
//! `SkillbarWidget.h`, `EffectsMonitorWidget.h`).

pub mod save;
pub mod wire;

mod client_ids;
mod eden_pref;
mod file;
mod ranges;
mod views;

use std::collections::BTreeMap;

use crate::eden_text::EdenText;
use crate::ui_strings::StringKey;

pub use client_ids::{INTERFACE_SMALL, enum_pref, flag, value};
pub use eden_pref::EdenPref;
pub use file::{CHARACTER_LINE, HEADER, HIDDEN_WINDOWS_KEY, OPEN_WINDOWS_KEY};
use ranges::PERCENT_MAX;
pub use ranges::{
    CLOCK_PLACE_PREFS, CLOCK_TEXT_PX, FRAME_CAP_MAX, FRAME_CAP_MIN, MARKER_PREFS, PLACE_MAX_PX,
    QUEST_LINE_DISTANCE_DEFAULT, QUEST_LINE_FOG_DEFAULT, QUEST_LINE_LIFT_DEFAULT, RENDER_SCALE_50,
    RENDER_SCALE_150, RENDER_SCALE_200, RENDER_SCALE_OFF, RENDER_SCALES, SHADOW_SIZE_2048,
    SHADOW_SIZE_3072, SHADOW_SIZE_4096, SHADOW_SIZES, quest_path, timer,
};
pub use views::{CameraPrefs, InventoryFeatures, QUALITY_PRESETS, QuestPathPrefs, TimerPrefs};

/// A category of Eden's settings: the second tab row the Options window's
/// one "Eden" tab shows (**OURS**). Every [`EdenPref`] row sits in one
/// (`eden_ui::game::options::registry`);
/// a category with no row is not shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Category {
    /// Render switches and visual filters.
    Graphics,
    /// HUD widgets, the party window, the camera.
    Interface,
    /// Skill bar and effect timers, combat information.
    Combat,
    /// The chat log.
    Chat,
    /// Inventory menus and item helpers.
    Items,
    /// The quest path, quest QOL, travel and map overlays.
    Maps,
    /// The Eden window and OS, audio rules, versions and folders.
    System,
}

impl Category {
    /// Every one, in the tab row's order.
    pub const ALL: [Self; 7] = [
        Self::Graphics,
        Self::Interface,
        Self::Combat,
        Self::Chat,
        Self::Items,
        Self::Maps,
        Self::System,
    ];

    /// Its tab label: the client's string where the client has the same word
    /// in every language (the retail tables: the Options
    /// tabs `0x972c` Graphics and `0x972a` Interface, `0x9aee` Combat, the
    /// Start menu's `0x34d` Chat, storage's `0x9d0f` Items), else Eden's.
    #[must_use]
    pub const fn label(self) -> StringKey {
        const fn eden(text: EdenText) -> StringKey {
            StringKey::Eden { text, num: None }
        }
        match self {
            Self::Graphics => StringKey::Id(0x972c),
            Self::Interface => StringKey::Id(0x972a),
            Self::Combat => StringKey::Id(0x9aee),
            Self::Chat => StringKey::Id(0x34d),
            Self::Items => StringKey::Id(0x9d0f),
            Self::Maps => eden(EdenText::OptionsCategoryMaps),
            Self::System => eden(EdenText::OptionsCategorySystem),
        }
    }
}

/// [`EdenPref::DownloadSpeed`] to the file service: every file connection
/// opened from here on holds the 32 KiB window when `on`
/// (`eden_store::set_max_window`).
pub fn set_download_speed(on: bool) {
    eden_store::set_max_window(on);
}

/// A preference the window edits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum PrefId {
    /// A pref flag by table index ([`flag`]).
    Flag(u8),
    /// A pref value by table index ([`value`]).
    Value(u8),
    /// A pref enum by index ([`enum_pref`]).
    Enum(u8),
    /// The chat filter level 0.=2, kept in flags 2 and 3.
    ChatFilter,
    /// The anti-aliasing row 0.=5 (none, FXAA, MSAA 2x/3x/4x/8x), kept in
    /// enum 1 and flag `0x63` (the graphics dialog's apply).
    AntiAlias,
    /// One of Eden's.
    Eden(EdenPref),
    /// A HUD window's visible bit (window pref bit `0x01`, window pref
    /// by index): the Interface page's boxes (the options dialog's window
    /// properties, the client's window-visible prefs). Default visible.
    WindowVisible(u8),
    /// A dialog window's open state (window pref bit `0x01` of a window pref
    /// in `0x37..=0x69`, the dialogs, which are not visible by default),
    /// for a row whose open state is kept (row flags
    /// bit 0, e.g. `MapWindow` `0x46`). Default closed.
    WindowOpen(u8),
    /// One title's bit in the title tracker's show masks
    /// ([`EdenPref::TitleShowLow`] / [`EdenPref::TitleShowHigh`]), the
    /// Options page's "Show/Hide Titles" boxes. Stored in the masks.
    TitleShown(u8),
    /// One bond's bit in [`EdenPref::BondsEnabled`]
    /// (`qol::bonds::BONDS` row), the Options page's per-bond boxes.
    BondEnabled(u8),
    /// One toolbox window's (slot) layout setting
    /// (field), [`toolbox_window`].
    ToolboxWindow(u8, u8),
    /// One element's (slot) breakout button
    /// setting (field), [`breakout`].
    Breakout(u8, u8),
    /// One widget's (by
    /// [`widget_snap::WIDGETS`]) snap setting (field); held only in the
    /// model (the widget layout file is its store), not in the prefs file.
    WidgetSnap(u8, u8),
}

/// The mask pref holding a [`PrefId::TitleShown`] or [`PrefId::BondEnabled`]
/// bit, and the bit; `None` past the rows and for every other id.
const fn mask_bit(id: PrefId) -> Option<(EdenPref, u32)> {
    match id {
        PrefId::TitleShown(t) => {
            let t = t as u32;
            if t < crate::title_track::LOW_BITS {
                Some((EdenPref::TitleShowLow, 1 << t))
            } else if t < crate::title_track::COUNT {
                let bit = 1 << t.wrapping_sub(crate::title_track::LOW_BITS);
                Some((EdenPref::TitleShowHigh, bit))
            } else {
                None
            }
        }
        PrefId::BondEnabled(b) if (b as usize) < crate::qol::bonds::BONDS.len() => {
            Some((EdenPref::BondsEnabled, 1 << b))
        }
        _ => None,
    }
}

/// A layout setting's (toolbox window, breakout button, widget snap) default
/// and `value` brought into its range; `Some(None)` for a slot or field there
/// is none of, `None` for every other id.
#[allow(
    clippy::option_option,
    reason = "no layout id / no such slot / default and value"
)]
fn layout(id: PrefId, value: u32) -> Option<Option<(u32, u32)>> {
    Some(match id {
        PrefId::ToolboxWindow(slot, field) => toolbox_window::default(field)
            .filter(|_| toolbox_window::valid(slot, field))
            .map(|default| (default, toolbox_window::clamp(field, value))),
        PrefId::Breakout(slot, field) => {
            breakout::valid(slot, field).then(|| (0, breakout::clamp(field, value)))
        }
        PrefId::WidgetSnap(widget, field) => widget_snap::valid(widget, field).then(|| {
            (
                widget_snap::default(field),
                widget_snap::clamp(field, value),
            )
        }),
        _ => return None,
    })
}

/// The values a pref may hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Domain {
    /// 0 or 1.
    Bool,
    /// `min..=max`. A value outside it becomes `min`, above `max` as well as
    /// below `min`: the client's clamp does the same, so this is not a slip.
    Range(u32, u32),
    /// One of these.
    Set(&'static [u32]),
}

/// One pref's key, default and domain.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PrefSpec {
    /// The pref.
    pub id: PrefId,
    /// Its line's key in the file.
    pub key: &'static str,
    /// Its default.
    pub default: u32,
    /// What it may hold.
    pub domain: Domain,
}

// `EdenPref`'s tables and per-pref answers.
mod pref_tables;
// `SPECS` and its row helpers.
mod specs;
// The toolbox windows' layout settings.
pub mod toolbox_window;
// The breakout buttons' lock and place.
pub mod breakout;
// The widgets' Snap to Frame and Snap Offset.
pub mod widget_snap;
// The graphics defaults by device class.
pub mod hw_tier;
pub use hw_tier::HwTier;
pub use specs::{
    BOUNTY_TEXT_PX, DISTRICT_TERRITORIES, INTERFACE_SIZES, KEY_ALIASES, PATHING_CONTOUR_STEP,
    SPECS, current_key,
};

/// The spec of `id`, if the model owns it.
#[must_use]
pub fn spec(id: PrefId) -> Option<&'static PrefSpec> {
    SPEC_INDEX.get(&id).and_then(|&at| SPECS.get(at))
}

/// [`SPECS`] by id, built once (a linear scan of the whole
/// table ran for every unset pref a frame reads). The first row of an id
/// wins, as the scan's did.
static SPEC_INDEX: std::sync::LazyLock<std::collections::HashMap<PrefId, usize>> =
    std::sync::LazyLock::new(|| {
        let mut index = std::collections::HashMap::with_capacity(SPECS.len());
        for (at, s) in SPECS.iter().enumerate() {
            index.entry(s.id).or_insert(at);
        }
        index
    });

/// `value` brought into `domain` as the generic value clamp does: out of
/// range is the **minimum**; a value not in a set is the set's first.
#[must_use]
pub fn clamp(domain: Domain, value: u32) -> u32 {
    match domain {
        Domain::Bool => u32::from(value != 0),
        Domain::Range(min, max) => {
            if value < min || value > max {
                min
            } else {
                value
            }
        }
        Domain::Set(set) => {
            if set.contains(&value) {
                value
            } else {
                set.first().copied().unwrap_or_default()
            }
        }
    }
}

/// The model: the values set in the file (or by the window); every other
/// pref is at its default.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OptionsPrefs {
    set: BTreeMap<PrefId, u32>,
    /// The client's stored values ([`wire`]): under `set`, over the defaults.
    imported: BTreeMap<PrefId, u32>,
    /// The HUD windows the Interface page hid (window pref ids).
    hidden: std::collections::BTreeSet<u8>,
    /// The dialog windows left open ([`PrefId::WindowOpen`]).
    open: std::collections::BTreeSet<u8>,
    /// The character playing ([`save::character_key`]), once its `StoC 181`
    /// arrived: CHAR prefs then read and write its own entries.
    character: Option<String>,
    /// CHAR prefs set per character (the file's `@<key>` lines).
    per_char: BTreeMap<String, BTreeMap<PrefId, u32>>,
    /// The device class whose defaults stand in for the spec's
    /// ([`hw_tier`]); `None` the reference.
    tier: Option<HwTier>,
}

impl OptionsPrefs {
    /// Every pref at its default.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// `id`'s value: as set, else as imported, else its default (0 for a
    /// pref the model does not own).
    #[must_use]
    pub fn get(&self, id: PrefId) -> u32 {
        if let PrefId::WindowVisible(window) = id {
            return u32::from(!self.hidden.contains(&window));
        }
        if let PrefId::WindowOpen(window) = id {
            return u32::from(self.open.contains(&window));
        }
        if let PrefId::TitleShown(_) | PrefId::BondEnabled(_) = id {
            return mask_bit(id).map_or(0, |(mask, bit)| u32::from(self.eden(mask) & bit != 0));
        }
        if let Some(layout) = layout(id, 0) {
            return layout.map_or(0, |(default, _)| {
                self.set.get(&id).copied().unwrap_or(default)
            });
        }
        // A CHAR pref with a character: its own entry, else the server's,
        // else the file's global line (older files), else the default.
        if let Some(own) = self.char_entries()
            && save::is_char_pref(id)
        {
            return own
                .get(&id)
                .or_else(|| self.imported.get(&id))
                .or_else(|| self.set.get(&id))
                .copied()
                .or_else(|| self.default_of(id))
                .unwrap_or_default();
        }
        self.set
            .get(&id)
            .or_else(|| self.imported.get(&id))
            .copied()
            .or_else(|| self.default_of(id))
            .unwrap_or_default()
    }

    /// `id`'s default: its tier's ([`hw_tier::tier_default`]), else its
    /// spec's; `None` for a pref the model does not own.
    #[must_use]
    pub fn default_of(&self, id: PrefId) -> Option<u32> {
        let spec = spec(id)?;
        Some(
            self.tier
                .and_then(|tier| hw_tier::tier_default(id, tier))
                .unwrap_or(spec.default),
        )
    }

    /// The device class whose defaults stand in for the spec's (`None`: the
    /// reference, every spec default).
    pub fn set_tier(&mut self, tier: Option<HwTier>) {
        self.tier = tier;
    }

    /// Whether `id`'s default is its tier's rather than its spec's.
    #[must_use]
    pub fn is_tier_default(&self, id: PrefId) -> bool {
        self.tier
            .is_some_and(|tier| hw_tier::tier_default(id, tier).is_some())
    }

    /// The current character's entries (empty when it has none yet); `None`
    /// with no character.
    fn char_entries(&self) -> Option<&BTreeMap<PrefId, u32>> {
        static EMPTY: BTreeMap<PrefId, u32> = BTreeMap::new();
        let key = self.character.as_ref()?;
        Some(self.per_char.get(key).unwrap_or(&EMPTY))
    }

    /// The character playing (its [`save::character_key`]); `None` leaves
    /// CHAR prefs on the file's global lines. A new character drops the
    /// previous one's imported CHAR values.
    pub fn set_character(&mut self, key: Option<String>) {
        if self.character != key {
            self.imported.retain(|&id, _| !save::is_char_pref(id));
            self.character = key;
        }
    }

    /// What the session gave `from` and no file holds: the character playing
    /// and the client's and the servers' stored values. For a model read again
    /// from its file in place of `from`.
    pub fn keep_session(&mut self, from: &Self) {
        self.character.clone_from(&from.character);
        self.imported.clone_from(&from.imported);
    }

    /// Those of `ids` the servers keep (the account's, the playing
    /// character's) that have no value of their own here, set to what they
    /// are now. A model without them says nothing to the servers, which then
    /// keep a value it once sent; one with these put over it
    /// ([`Self::put_over`]) gives them the old one back.
    #[must_use]
    pub fn unset_on_servers(&self, ids: impl IntoIterator<Item = PrefId>) -> Self {
        let mut out = Self {
            character: self.character.clone(),
            ..Self::new()
        };
        for id in ids {
            let own = match self.char_entries() {
                Some(own) if save::is_char_pref(id) => own.contains_key(&id),
                _ if save::is_account_pref(id) => self.set.contains_key(&id),
                _ => continue,
            };
            if !own {
                out.set(id, self.get(id));
            }
        }
        out
    }

    /// The values `over`'s file holds (its set ones and each character's) set
    /// here; `true` when it holds any.
    pub fn put_over(&mut self, over: &Self) -> bool {
        self.set.extend(&over.set);
        for (character, own) in &over.per_char {
            let entry = self.per_char.entry(character.clone()).or_default();
            entry.extend(own);
        }
        !over.set.is_empty() || !over.per_char.is_empty()
    }

    /// The character playing, if known.
    #[must_use]
    pub fn character(&self) -> Option<&str> {
        self.character.as_deref()
    }

    /// The current character's own set values (never another character's,
    /// never the global lines): what its `CtoS 0x45` carries ([`save`]).
    pub fn character_values(&self) -> impl Iterator<Item = (PrefId, u32)> + '_ {
        self.char_entries()
            .into_iter()
            .flat_map(|own| own.iter().map(|(&id, &v)| (id, v)))
    }

    /// The client's stored value for `id` (module docs, "Imported values"),
    /// brought into its domain; `false` for a pref the model does not own.
    /// Under a value the file set; never saved.
    pub fn import(&mut self, id: PrefId, value: u32) -> bool {
        let Some(spec) = spec(id) else {
            return false;
        };
        self.imported.insert(id, clamp(spec.domain, value));
        true
    }

    /// Whether `id` has an imported value.
    #[must_use]
    pub fn is_imported(&self, id: PrefId) -> bool {
        self.imported.contains_key(&id)
    }

    /// The values the file or the window set (not the imported ones, not
    /// the defaults): what an account save carries ([`save`]).
    pub fn set_values(&self) -> impl Iterator<Item = (PrefId, u32)> + '_ {
        self.set.iter().map(|(&id, &v)| (id, v))
    }

    /// `id` as on/off.
    #[must_use]
    pub fn on(&self, id: PrefId) -> bool {
        self.get(id) != 0
    }

    /// Eden's setting `pref`.
    fn eden(&self, pref: EdenPref) -> u32 {
        self.get(PrefId::Eden(pref))
    }

    /// Eden's switch `pref`.
    fn eden_on(&self, pref: EdenPref) -> bool {
        self.on(PrefId::Eden(pref))
    }

    /// Flag `index` (the client's flag getter).
    #[must_use]
    pub fn flag(&self, index: u8) -> bool {
        self.on(PrefId::Flag(index))
    }

    /// Whether `id` was set (from the file, the window or an import) rather
    /// than at its default.
    #[must_use]
    pub fn is_set(&self, id: PrefId) -> bool {
        match id {
            PrefId::WindowVisible(window) => self.hidden.contains(&window),
            PrefId::WindowOpen(window) => self.open.contains(&window),
            PrefId::TitleShown(_) | PrefId::BondEnabled(_) => {
                mask_bit(id).is_some_and(|(mask, _)| self.is_set(PrefId::Eden(mask)))
            }
            _ => {
                self.set.contains_key(&id)
                    || self.imported.contains_key(&id)
                    || self.char_entries().is_some_and(|own| own.contains_key(&id))
            }
        }
    }

    /// Every HUD window visible again (the Interface page's Restore
    /// Defaults, as far as visibility goes); the windows that were hidden.
    pub fn show_all_windows(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.hidden).into_iter().collect()
    }

    /// Sets `id` (brought into its domain first); `true` when the value
    /// changed. A pref the model does not own is refused (`false`).
    pub fn set(&mut self, id: PrefId, value: u32) -> bool {
        if let PrefId::WindowVisible(window) = id {
            return if value == 0 {
                self.hidden.insert(window)
            } else {
                self.hidden.remove(&window)
            };
        }
        if let PrefId::WindowOpen(window) = id {
            return if value == 0 {
                self.open.remove(&window)
            } else {
                self.open.insert(window)
            };
        }
        if let PrefId::TitleShown(_) | PrefId::BondEnabled(_) = id {
            let Some((mask, bit)) = mask_bit(id) else {
                return false;
            };
            let old = self.eden(mask);
            let new = if value == 0 { old & !bit } else { old | bit };
            return self.set(PrefId::Eden(mask), new);
        }
        if let Some(layout) = layout(id, value) {
            return layout.is_some_and(|(_, value)| self.set.insert(id, value) != Some(value));
        }
        let Some(spec) = spec(id) else {
            return false;
        };
        let value = clamp(spec.domain, value);
        let old = self.get(id);
        match self.character.clone() {
            Some(key) if save::is_char_pref(id) => {
                self.per_char.entry(key).or_default().insert(id, value);
            }
            _ => {
                self.set.insert(id, value);
            }
        }
        old != value
    }
}

#[cfg(test)]
mod tests;
