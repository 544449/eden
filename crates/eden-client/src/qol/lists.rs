//! GWToolbox's list settings, as one table model the Options
//! list editor edits (`eden_ui::game::list_edit`) and Eden's local data keeps.
//!
//! | here | GWToolbox `origin/dev` `090f4ef59` |
//! |---|---|
//! | [`ListId::TravelDestinations`] | `TravelWindow.cpp` 1094–1154 (`user_destinations`; defaults `default_user_destinations` 212–221) |
//! | [`ListId::TravelAliases`] | 1160–1242 (`user_aliases`; `PopulateDefaultAliases` 172–186, `TravelWindowConstants.h` 24–44; refilled when empty, 1311) |
//! | [`ListId::SpecialNpcs`] | `PartyWindowModule.cpp` 574–639 `DrawCustomNPCSettings` (`LoadDefaults` 239–267) |
//! | [`ListId::PartySort`] | 641–860 `DrawCustomPartySortingSettings` (map, party size, profession order) |
//! | [`ListId::CommandAliases`] | `ChatCommands.cpp` 1854–1902 (`cmd_aliases`; defaults and refill 1944–1948; `sort_cmd_aliases` 758–769 at load) |
//! | [`ListId::Transmo`] | `TransmoModule.cpp` 480–548 (`npc_transmo_list`) |
//! | [`ListId::HealthThresholds`] | `HealthWidget.cpp` 129–167 (`thresholds`; defaults when empty 58–69) |
//! | [`ListId::Pcons`] | `PconsWindow.cpp` 894–946 (threshold 0–250, the visible box, the order arrows; `settings.order` 811–837) |
//! | [`ListId::ChatWords`] | `ChatFilter.cpp` 1044 (`bycontent_word_buf`, one per line) |
//! | [`ListId::ChatAuthors`] | 1074 (`byauthor_buf`, one per line) |
//! | [`ListId::ChatPatterns`] | 1049–1067 (`bycontent_regex_buf`, one per line) |
//! | [`ListId::TradeAlerts`] | `TradeWindow.cpp` 669–683 (`alert_buf`, one per line) |
//! | [`ListId::PreferredSkillOrders`] | `BuildsWindow.cpp` (`e5189c58c`) 327–390 (`preferred_skill_order_builds`, the "Build code" box 366; Eden's own list, saved into Eden's own `builds.json` in GWToolbox's format) |
//! | [`ListId::RangeCircles`] | `Widgets/Minimap/RangeRenderer.cpp` (`e5189c58c`) 118-200 (`circles_`: visible, label, radius, origin, thickness, colour; defaults `LoadDefaultCircles` 23-32) |
//! | [`ListId::MinimapLines`], [`ListId::MinimapMarkers`] | `Widgets/Minimap/CustomRenderer.cpp` `DrawLineSettings` / `DrawMarkerSettings` (`e5189c58c`): the markers file's lines and markers (**not kept in the lists file**: the host fills them from `Markers.json` and writes an edit back, `crate::maps::shapes`) |
//! | [`ListId::RerollExcluded`], [`ListId::RerollPreferred`] | `RerollWindow.cpp` (`727a07bbb`) 206–231 (`exclude_charnames_from_reroll_cmd`), 233–291 (`preferred_chars_per_account`; a profession and a typed name per row, one profile's) |
//! | [`ListId::HideNamesOwn`] | `Obfuscator.cpp` (`727a07bbb`) 988-997 (`own_player_name`, `char[20]`; one row, always there) |
//! | [`ListId::DropsKeepYours`] … [`ListId::DropsHideParty`] | `ItemDrops.cpp` (`e5189c58c`) 706–827 (`dont_hide_for_*`, `always_hide_for_*`; `crate::drop_filter`) |
//!
//! A list is rows of text cells, one per [`Column`]; each cell is cleaned
//! to its column's [`Kind`] whenever a row is stored ([`clean`]). The
//! features read their list through their own module (`travel`,
//! `special_npcs`, `transmo`, …), live.
//!
//! **The file** ([`encode`], [`decode`]): `[key]` sections of tab-separated
//! rows (`\\`, `\t`, `\n` escaped), Eden's local data. A list whose section
//! is missing is its defaults (GWToolbox's missing setting); an empty
//! section is an empty list, except where GWToolbox refills an empty list
//! at load ([`Spec::refill_empty`]). At most [`MAX_ROWS`] rows a list and
//! its column's bound of characters a cell; anything past a bound, an unknown
//! section or a malformed line is skipped and noted.
//!
//! **Eden's divergences**: every list is a table edited in place (GWToolbox's
//! special NPC and party sort lists add through a form, edit through an "Edit"
//! button, and its chat filter lists are one multi-line text box each — one row
//! is one line here); a map is its id with its name beside it (GWToolbox's
//! travel lists pick from a searchable combo); the party sort's profession
//! order is one text cell of `primary/secondary` pairs (GWToolbox picks each
//! from two combos).
//!
//! Source: list shapes and defaults transcribed from GWToolbox++
//! (`origin/dev` `090f4ef59`, MIT); the file format is Eden's. A map cell
//! takes any `u32` id: the file is Eden's own, and the editor bounds its
//! choices by the mission table it has.

#[cfg(test)]
mod tests;

use crate::eden_text::EdenText as T;

/// The most rows a list keeps (Eden's bound).
pub const MAX_ROWS: usize = 256;
/// The most characters a cell of a stored list keeps (Eden's bound;
/// GWToolbox's command alias text is `char[512]`).
pub const MAX_CELL: usize = 512;
/// GWToolbox's pcon threshold box (`PconsWindow.cpp` 918–924).
pub const PCON_THRESHOLD_MAX: i64 = 250;

/// One of the lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ListId {
    /// The Travel window's destinations.
    TravelDestinations,
    /// `/tp`'s outpost aliases.
    TravelAliases,
    /// The party window's special NPCs.
    SpecialNpcs,
    /// The party window's sort rules.
    PartySort,
    /// Chat command aliases.
    CommandAliases,
    /// The transmo NPC list.
    Transmo,
    /// The Health widget's colour thresholds.
    HealthThresholds,
    /// The pcons' thresholds and order.
    Pcons,
    /// The chat filter's words.
    ChatWords,
    /// The chat filter's players.
    ChatAuthors,
    /// The chat filter's regular expressions.
    ChatPatterns,
    /// The Trade window's alerts (`alert_buf`).
    TradeAlerts,
    /// The texture packs (`crate::mods::ModList`), shown and
    /// edited as a list. **Not kept in the lists file**
    /// ([`ListId::stored`]): the mod list keeps its own; the host fills
    /// these rows from it and turns an edit into its calls.
    Mods,
    /// `ItemDrops` `dont_hide_for_player` ("Don't hide items for you
    /// with model ids").
    DropsKeepYours,
    /// `dont_hide_for_party`.
    DropsKeepParty,
    /// `always_hide_for_player` ("Always hide items for you with model
    /// ids").
    DropsHideYours,
    /// `always_hide_for_party`.
    DropsHideParty,
    /// The Builds window's preferred skill
    /// orders (`preferred_skill_order_builds`), one build code a row.
    PreferredSkillOrders,
    /// The minimap's range circles
    /// (`RangeRenderer::circles_`, `crate::maps::compass::ranges::user_circles`).
    RangeCircles,
    /// The minimap's custom lines (`Markers.json`'s
    /// `lines`; [`ListId::stored`] false).
    MinimapLines,
    /// The minimap's custom markers (`Markers.json`'s `markers`).
    MinimapMarkers,
    /// The minimap's custom polygons (`Markers.json`'s
    /// `polygons`).
    MinimapPolygons,
    /// The Loot Beacons' "Custom item beacons"
    /// (`name_beacons`, `crate::loot_beacons::name_rules`).
    LootBeacons,
    /// The Reroll window's names `/reroll` skips.
    RerollExcluded,
    /// The Reroll window's preferred character per profession.
    RerollPreferred,
    /// The Obfuscator's own character name (`own_player_name`): one row.
    HideNamesOwn,
    /// The TTS `ElevenLabs` key (`APIConfig::api_key`): one row.
    TtsKeyElevenLabs,
    /// The TTS `OpenAI` key: one row.
    TtsKeyOpenAi,
    /// The TTS Google Cloud key: one row.
    TtsKeyGoogle,
    /// The TTS Play.ht key and user id: one row.
    TtsKeyPlayHt,
    /// The TTS Kokoro server's address (its key field): one row.
    TtsKeyKokoro,
    /// The TTS custom NPC voices (`special_npc_voices`).
    TtsNpcVoices,
    /// The Teamspeak 3 `ClientQuery` API key: one row.
    Teamspeak3ApiKey,
    /// The Twitch OAuth token (`irc_password`): one row.
    TwitchToken,
    /// The Twitch channel (`irc_channel`): one row.
    TwitchChannel,
}

impl ListId {
    /// Every list, in the file's order.
    pub const ALL: [Self; 35] = [
        Self::TravelDestinations,
        Self::TravelAliases,
        Self::SpecialNpcs,
        Self::PartySort,
        Self::CommandAliases,
        Self::Transmo,
        Self::HealthThresholds,
        Self::Pcons,
        Self::ChatWords,
        Self::ChatAuthors,
        Self::ChatPatterns,
        Self::TradeAlerts,
        Self::Mods,
        Self::DropsKeepYours,
        Self::DropsKeepParty,
        Self::DropsHideYours,
        Self::DropsHideParty,
        Self::PreferredSkillOrders,
        Self::RangeCircles,
        Self::MinimapLines,
        Self::MinimapMarkers,
        Self::MinimapPolygons,
        Self::LootBeacons,
        Self::RerollExcluded,
        Self::RerollPreferred,
        Self::HideNamesOwn,
        Self::TtsKeyElevenLabs,
        Self::TtsKeyOpenAi,
        Self::TtsKeyGoogle,
        Self::TtsKeyPlayHt,
        Self::TtsKeyKokoro,
        Self::TtsNpcVoices,
        Self::Teamspeak3ApiKey,
        Self::TwitchToken,
        Self::TwitchChannel,
    ];

    /// A list of one row that is always there (no Add, no delete).
    #[must_use]
    pub const fn single_row(self) -> bool {
        matches!(
            self,
            Self::HideNamesOwn
                | Self::TtsKeyElevenLabs
                | Self::TtsKeyOpenAi
                | Self::TtsKeyGoogle
                | Self::TtsKeyPlayHt
                | Self::TtsKeyKokoro
                | Self::Teamspeak3ApiKey
                | Self::TwitchToken
                | Self::TwitchChannel
        )
    }

    /// A list that holds a key or a token: one with a masked column, or the
    /// `TeamSpeak` 3 key, which GWToolbox shows as typed.
    #[must_use]
    pub fn secret(self) -> bool {
        self == Self::Teamspeak3ApiKey
            || self
                .spec()
                .columns
                .iter()
                .any(|c| matches!(c.kind, Kind::Secret { .. }))
    }

    /// A list that holds a key, a token or a private server's address, or
    /// names a person (a character, a player, a Twitch user): emptied in
    /// anything shared ([`Lists::without_private`]). Every list is named
    /// here, so a new one has to be classified. The user's own words (chat
    /// words and patterns, trade alerts, aliases) are not private.
    #[must_use]
    pub const fn private(self) -> bool {
        match self {
            Self::TtsKeyElevenLabs
            | Self::TtsKeyOpenAi
            | Self::TtsKeyGoogle
            | Self::TtsKeyPlayHt
            | Self::TtsKeyKokoro
            | Self::Teamspeak3ApiKey
            | Self::TwitchToken
            | Self::ChatAuthors
            | Self::RerollExcluded
            | Self::RerollPreferred
            | Self::HideNamesOwn
            | Self::TwitchChannel => true,
            Self::TravelDestinations
            | Self::TravelAliases
            | Self::SpecialNpcs
            | Self::PartySort
            | Self::CommandAliases
            | Self::Transmo
            | Self::HealthThresholds
            | Self::Pcons
            | Self::ChatWords
            | Self::ChatPatterns
            | Self::TradeAlerts
            | Self::Mods
            | Self::DropsKeepYours
            | Self::DropsKeepParty
            | Self::DropsHideYours
            | Self::DropsHideParty
            | Self::PreferredSkillOrders
            | Self::RangeCircles
            | Self::MinimapLines
            | Self::MinimapMarkers
            | Self::MinimapPolygons
            | Self::LootBeacons
            | Self::TtsNpcVoices => false,
        }
    }

    /// The TTS key list of `provider` (none for the locked-down one).
    #[must_use]
    pub const fn tts_keys(provider: crate::web_feeds::tts::Provider) -> Option<Self> {
        use crate::web_feeds::tts::Provider as P;
        match provider {
            P::GwDevHub => None,
            P::ElevenLabs => Some(Self::TtsKeyElevenLabs),
            P::OpenAi => Some(Self::TtsKeyOpenAi),
            P::Google => Some(Self::TtsKeyGoogle),
            P::PlayHt => Some(Self::TtsKeyPlayHt),
            P::Kokoro => Some(Self::TtsKeyKokoro),
        }
    }

    /// Its index in [`Self::ALL`].
    #[must_use]
    pub const fn index(self) -> usize {
        self as usize
    }

    /// Its table's shape.
    #[must_use]
    #[allow(
        clippy::indexing_slicing,
        reason = "`SPECS` holds one row per id, in id order (`every_list_has_its_spec_and_fitting_defaults`)"
    )]
    pub const fn spec(self) -> &'static Spec {
        &SPECS[self.index()]
    }

    /// The editor's "Add current target" button
    /// (`TransmoModule.cpp` 541–553): the transmo list only.
    #[must_use]
    pub const fn adds_target(self) -> bool {
        matches!(self, Self::Transmo)
    }

    /// The text of the editor's button whose press the host answers (it
    /// adds the row itself): "Add current target", or the texture packs'
    /// "Add..." (the host opens the file picker).
    #[must_use]
    pub const fn host_add(self) -> Option<T> {
        match self {
            Self::Transmo => Some(T::ListAddTarget),
            Self::Mods => Some(T::ModsAdd),
            _ => None,
        }
    }

    /// Whether the lists file keeps it.
    #[must_use]
    pub const fn stored(self) -> bool {
        !matches!(
            self,
            Self::Mods | Self::MinimapLines | Self::MinimapMarkers | Self::MinimapPolygons
        )
    }
}

/// A drop list's rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choices {
    /// `alias_district_names` (`TravelWindowConstants.h` 101–131):
    /// [`crate::qol::travel::ALIAS_DISTRICTS`], a cell is its index.
    Districts,
    /// A range circle's origin (`RangeRenderer.cpp` 149: "Player",
    /// "Target"), a cell is its index.
    RangeOrigin,
    /// A custom marker's shape (`CustomRenderer::Shape`: line circle,
    /// full circle).
    MarkerShape,
    /// A line width's unit (`LineWidthInput`'s combo: gwinches, pixels).
    LineWidthUnit,
    /// The ten professions, Warrior to Dervish; a cell is the profession
    /// less one.
    Professions,
}

impl Choices {
    /// How many rows it has.
    #[must_use]
    pub const fn len(self) -> usize {
        match self {
            Self::Districts => crate::qol::travel::ALIAS_DISTRICTS.len(),
            Self::RangeOrigin | Self::MarkerShape | Self::LineWidthUnit => 2,
            Self::Professions => 10,
        }
    }

    /// Never empty.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        false
    }
}

/// A [`Kind::Flags`] cell's items, GWToolbox's
/// `MultiSelectCombo` `items`; a cell is the chosen ones' bits, item `i`
/// bit `i` (`ImGuiAddons.cpp` 187).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flags {
    /// `LootBeaconsModule.cpp`'s `rarity_names`: White, Blue, Purple,
    /// Gold, Green (bit = `GW::Constants::Rarity`).
    Rarities,
}

impl Flags {
    /// Its items' labels, in bit order.
    #[must_use]
    pub const fn labels(self) -> &'static [T] {
        match self {
            Self::Rarities => &[
                T::ListColWhite,
                T::ListColBlue,
                T::ListColPurple,
                T::ListColGold,
                T::ListColGreen,
            ],
        }
    }

    /// Every item's bit.
    #[must_use]
    pub const fn all(self) -> i64 {
        (1i64 << self.labels().len()).wrapping_sub(1)
    }
}

/// What a cell holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// One line of text, at most `max` characters.
    Text {
        /// The most characters.
        max: usize,
    },
    /// A regular expression line (as [`Kind::Text`]), its
    /// cell showing why a row is skipped
    /// (`crate::qol::chat_filter::pattern_error`).
    Pattern {
        /// The most characters.
        max: usize,
    },
    /// A secret line (as [`Kind::Text`]) drawn masked until shown
    /// (GWToolbox's `InputTextSecret`).
    Secret {
        /// The most characters.
        max: usize,
    },
    /// A whole number in `min..=max` (`InputInt`).
    Number {
        /// The least.
        min: i64,
        /// The most.
        max: i64,
    },
    /// A map id (any `u32`), drawn with the map's name beside it; 0
    /// reads "Any map" when `any` (the NPC, sort and health lists).
    Map {
        /// 0 is "any map".
        any: bool,
    },
    /// A drop list's row index.
    Choice(Choices),
    /// A drop list of check boxes
    /// (`ImGui::MultiSelectCombo`), the chosen items' bits ([`Flags`]).
    Flags(Flags),
    /// A check box: `1` or `0`.
    Check,
    /// A colour (`#RRGGBBAA`, `crate::qol::colour`).
    Colour,
    /// A fixed key, shown by its label and never edited.
    Fixed(Fixed),
}

/// What a [`Kind::Fixed`] cell's key names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fixed {
    /// A pcon or refiller (`crate::pcons::PconSlot::key`).
    Pcon,
    /// The cell's own text (a pack's file name, its count).
    Text,
}

impl Fixed {
    /// The label of `key`.
    #[must_use]
    pub fn label(self, key: &str) -> Option<T> {
        match self {
            Self::Pcon => {
                crate::pcons::PconSlot::from_key(key).map(crate::pcons::PconSlot::list_label)
            }
            Self::Text => None,
        }
    }
}

/// One column.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Column {
    /// Its header.
    pub label: T,
    /// What its cells hold.
    pub kind: Kind,
    /// Its width in UI units; 0 shares what the fixed columns leave.
    pub width: f32,
    /// A new row's cell (GWToolbox's new entry).
    pub default: &'static str,
}

/// A list's shape and editing rules.
#[derive(Clone, Copy, Debug, PartialEq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent switches, not a mode"
)]
pub struct Spec {
    /// Which list.
    pub id: ListId,
    /// The file's section name.
    pub key: &'static str,
    /// The Options row's label (the list's heading).
    pub title: T,
    /// Its hover hint.
    pub hint: T,
    /// Its columns.
    pub columns: &'static [Column],
    /// An "Add" button.
    pub add: bool,
    /// A delete button per row.
    pub remove: bool,
    /// Up / down buttons per row.
    pub reorder: bool,
    /// A "Sort" button ([`sort_rows`]).
    pub sort: bool,
    /// A "Reset to defaults" button (GWToolbox's `ConfirmButton`).
    pub reset: bool,
    /// An empty list reads back as its defaults (GWToolbox refills it at
    /// load).
    pub refill_empty: bool,
}

const fn col(label: T, kind: Kind, width: f32, default: &'static str) -> Column {
    Column {
        label,
        kind,
        width,
        default,
    }
}

const fn text(label: T, max: usize, width: f32, default: &'static str) -> Column {
    col(label, Kind::Text { max }, width, default)
}

const fn number(label: T, min: i64, max: i64, width: f32, default: &'static str) -> Column {
    col(label, Kind::Number { min, max }, width, default)
}

/// A map column, its name beside the id.
const fn map(any: bool) -> Column {
    col(T::ListColMap, Kind::Map { any }, 0.0, "0")
}

const DISTRICT: Column = col(
    T::ListColDistrict,
    Kind::Choice(Choices::Districts),
    160.0,
    "0",
);
/// `district_number`, a `uint8_t` (`std::max(0, n)`).
const DISTRICT_NUMBER: Column = number(T::ListColDistrictNumber, 0, 255, 54.0, "0");
/// `int` cells (`InputInt`).
const INT_MIN: i64 = i32::MIN as i64;
const INT_MAX: i64 = i32::MAX as i64;

/// Every list's shape, in [`ListId::ALL`] order.
pub const SPECS: [Spec; 35] = [
    Spec {
        id: ListId::TravelDestinations,
        key: "travel_destinations",
        title: T::OptionsListTravelDestinations,
        hint: T::HintListTravelDestinations,
        columns: &[map(false), DISTRICT, DISTRICT_NUMBER],
        add: true,
        remove: true,
        reorder: false,
        sort: false,
        reset: true,
        refill_empty: false,
    },
    Spec {
        id: ListId::TravelAliases,
        key: "travel_aliases",
        title: T::OptionsListTravelAliases,
        hint: T::HintListTravelAliases,
        // `AliasEntry::alias` is edited in a 32-byte box.
        columns: &[
            text(T::ListColAlias, 31, 80.0, ""),
            map(false),
            DISTRICT,
            DISTRICT_NUMBER,
        ],
        add: true,
        remove: true,
        reorder: false,
        sort: false,
        reset: true,
        refill_empty: true,
    },
    Spec {
        id: ListId::SpecialNpcs,
        key: "special_npcs",
        title: T::OptionsListSpecialNpcs,
        hint: T::HintListSpecialNpcs,
        columns: &[
            text(T::ListColName, 127, 150.0, ""),
            number(T::ListColModel, 0, INT_MAX, 70.0, "0"),
            map(true),
        ],
        add: true,
        remove: true,
        reorder: false,
        sort: false,
        reset: true,
        refill_empty: false,
    },
    Spec {
        id: ListId::PartySort,
        key: "party_sort",
        title: T::OptionsListPartySort,
        hint: T::HintListPartySort,
        columns: &[
            map(true),
            // `edit_party_size` 0..=12.
            number(T::ListColPartySize, 0, 12, 64.0, "0"),
            text(T::ListColOrder, 127, 0.0, ""),
        ],
        add: true,
        remove: true,
        reorder: false,
        sort: false,
        reset: false,
        refill_empty: false,
    },
    Spec {
        id: ListId::CommandAliases,
        key: "command_aliases",
        title: T::OptionsListCommandAliases,
        hint: T::HintListCommandAliases,
        // `alias_wstr[128]`, `command_wstr[256]`. One line a row: Eden's
        // edit box types no newline, so GWToolbox's multi-line command is
        // several rows with the same alias (every match fires, in order).
        columns: &[
            text(T::ListColAlias, 127, 110.0, ""),
            text(T::ListColCommand, 255, 0.0, "#hello world"),
        ],
        add: true,
        remove: true,
        reorder: false,
        sort: true,
        reset: false,
        refill_empty: true,
    },
    Spec {
        id: ListId::Transmo,
        key: "transmo",
        title: T::OptionsListTransmo,
        hint: T::HintListTransmo,
        // `TransmoEntry::name[64]`.
        columns: &[
            text(T::ListColName, 63, 0.0, ""),
            number(T::ListColNpcId, INT_MIN, INT_MAX, 64.0, "0"),
            number(T::ListColScale, INT_MIN, INT_MAX, 50.0, "100"),
            number(T::ListColModelFileId, INT_MIN, INT_MAX, 80.0, "0"),
            number(T::ListColModelFile, INT_MIN, INT_MAX, 80.0, "0"),
            number(T::ListColFlags, INT_MIN, INT_MAX, 70.0, "0"),
        ],
        add: true,
        remove: true,
        reorder: false,
        sort: false,
        reset: true,
        refill_empty: false,
    },
    Spec {
        id: ListId::HealthThresholds,
        key: "health_thresholds",
        title: T::OptionsListHealth,
        hint: T::HintListHealth,
        columns: &[
            col(T::ListColActive, Kind::Check, 28.0, "1"),
            text(T::ListColName, 127, 0.0, "<name>"),
            number(T::ListColModel, INT_MIN, INT_MAX, 60.0, "0"),
            number(T::ListColSkill, INT_MIN, INT_MAX, 56.0, "0"),
            number(T::ListColMap, INT_MIN, INT_MAX, 50.0, "0"),
            number(T::ListColPercent, INT_MIN, INT_MAX, 50.0, "0"),
            col(T::ListColColour, Kind::Colour, 96.0, "#FFFFFFFF"),
        ],
        add: true,
        remove: true,
        reorder: true,
        sort: false,
        reset: false,
        refill_empty: true,
    },
    Spec {
        id: ListId::Pcons,
        key: "pcons",
        title: T::OptionsListPcons,
        hint: T::HintListPcons,
        columns: &[
            col(T::ListColPcon, Kind::Fixed(Fixed::Pcon), 0.0, ""),
            number(T::ListColThreshold, 0, PCON_THRESHOLD_MAX, 64.0, "0"),
            // `###checked`, `pcon->visible` (`PconsWindow.cpp` 928).
            col(T::ListColVisible, Kind::Check, 52.0, "1"),
        ],
        add: false,
        remove: false,
        reorder: true,
        sort: false,
        reset: false,
        refill_empty: true,
    },
    Spec {
        id: ListId::ChatWords,
        key: "chat_words",
        title: T::OptionsListChatWords,
        hint: T::HintListChatWords,
        columns: &[text(T::ListColWord, MAX_CELL, 0.0, "")],
        add: true,
        remove: true,
        reorder: false,
        sort: false,
        reset: false,
        refill_empty: false,
    },
    Spec {
        id: ListId::ChatAuthors,
        key: "chat_authors",
        title: T::OptionsListChatAuthors,
        hint: T::HintListChatAuthors,
        // A character name: at most 20 characters (`wchar_t[20]`).
        columns: &[text(T::ListColPlayer, 20, 0.0, "")],
        add: true,
        remove: true,
        reorder: false,
        sort: false,
        reset: false,
        refill_empty: false,
    },
    // `ChatFilter.cpp` 1049–1067 (`bycontent_regex_buf`,
    // one per line), a pattern cell that says why a row is skipped.
    Spec {
        id: ListId::ChatPatterns,
        key: "chat_patterns",
        title: T::OptionsListChatPatterns,
        hint: T::HintListChatPatterns,
        columns: &[col(
            T::ListColPattern,
            Kind::Pattern { max: MAX_CELL },
            0.0,
            "",
        )],
        add: true,
        remove: true,
        reorder: false,
        sort: false,
        reset: false,
        refill_empty: false,
    },
    // `TradeWindow.cpp` 669–683 (`alert_buf`, one per line): a
    // word anywhere, case-insensitive, or a /pattern/ (`ParsePatterns`).
    Spec {
        id: ListId::TradeAlerts,
        key: "trade_alerts",
        title: T::OptionsListTradeAlerts,
        hint: T::HintListTradeAlerts,
        columns: &[text(T::ListColPattern, MAX_CELL, 0.0, "")],
        add: true,
        remove: true,
        reorder: false,
        sort: false,
        reset: false,
        refill_empty: false,
    },
    // `crate::mods::ModList`, top first (the top pack wins):
    // enabled, the pack's file, how many textures it replaces. "Add..." is
    // the host's (`ListId::host_add`).
    Spec {
        id: ListId::Mods,
        key: "mods",
        title: T::ModsTitle,
        hint: T::HintListMods,
        columns: &[
            col(T::ListColActive, Kind::Check, 28.0, "1"),
            col(T::ListColPack, Kind::Fixed(Fixed::Text), 0.0, ""),
            col(T::ListColTextures, Kind::Fixed(Fixed::Text), 70.0, ""),
        ],
        add: false,
        remove: true,
        reorder: true,
        sort: false,
        reset: false,
        refill_empty: false,
    },
    drops(
        ListId::DropsKeepYours,
        "drops_keep_yours",
        T::OptionsListDropsKeepYours,
        T::HintListDropsKeepYours,
    ),
    drops(
        ListId::DropsKeepParty,
        "drops_keep_party",
        T::OptionsListDropsKeepParty,
        T::HintListDropsKeepParty,
    ),
    drops(
        ListId::DropsHideYours,
        "drops_hide_yours",
        T::OptionsListDropsHideYours,
        T::HintListDropsHideYours,
    ),
    drops(
        ListId::DropsHideParty,
        "drops_hide_party",
        T::OptionsListDropsHideParty,
        T::HintListDropsHideParty,
    ),
    // `preferred_skill_order_code[128]`.
    Spec {
        id: ListId::PreferredSkillOrders,
        key: "preferred_skill_orders",
        title: T::OptionsListPreferredSkillOrders,
        hint: T::HintListPreferredSkillOrders,
        columns: &[text(T::ListColBuildCode, 127, 0.0, "")],
        add: true,
        remove: true,
        reorder: false,
        sort: false,
        reset: false,
        refill_empty: false,
    },
    // `RangeRenderer.cpp` 118-200 (the label 127
    // chars; radius `DragFloat` 1-10000; thickness 0.1-20 px, whole pixels
    // here; GWToolbox's new circle 500 on the player, `0xFF888888`).
    Spec {
        id: ListId::RangeCircles,
        key: "range_circles",
        title: T::OptionsListRangeCircles,
        hint: T::HintListRangeCircles,
        columns: &[
            col(T::ListColActive, Kind::Check, 28.0, "1"),
            text(T::ListColName, 127, 0.0, ""),
            number(T::ListColRadius, 1, 10_000, 60.0, "500"),
            col(
                T::ListColOrigin,
                Kind::Choice(Choices::RangeOrigin),
                80.0,
                "0",
            ),
            number(T::ListColWidth, 1, 20, 44.0, "1"),
            col(T::ListColColour, Kind::Colour, 96.0, "#888888FF"),
        ],
        add: true,
        remove: true,
        reorder: true,
        sort: false,
        reset: true,
        refill_empty: false,
    },
    // `CustomRenderer.cpp` `DrawLineSettings`
    // (visible, name, the two points, map, colour, width, terrain). Whole game
    // units here (GWToolbox's `DragFloat`).
    Spec {
        id: ListId::MinimapLines,
        key: "minimap_lines",
        title: T::OptionsListMinimapLines,
        hint: T::HintListMinimapLines,
        columns: &[
            col(T::ListColActive, Kind::Check, 28.0, "1"),
            text(T::ListColName, 127, 0.0, "line"),
            number(T::ListColX1, COORD_MIN, COORD_MAX, 60.0, "0"),
            number(T::ListColY1, COORD_MIN, COORD_MAX, 60.0, "0"),
            number(T::ListColX2, COORD_MIN, COORD_MAX, 60.0, "0"),
            number(T::ListColY2, COORD_MIN, COORD_MAX, 60.0, "0"),
            map(true),
            col(T::ListColColour, Kind::Colour, 96.0, "#FFFFFFFF"),
            // `LineWidthInput` (`d2c512e62`): whole units here (its
            // `DragFloat` 0.1-1000), then the unit; a new one is one pixel.
            number(T::ListColWidth, 1, 1000, 44.0, "1"),
            col(
                T::ListColUnit,
                Kind::Choice(Choices::LineWidthUnit),
                80.0,
                "1",
            ),
            col(T::ListColTerrain, Kind::Check, 28.0, "0"),
        ],
        add: true,
        remove: true,
        reorder: true,
        sort: false,
        reset: false,
        refill_empty: false,
    },
    // `DrawMarkerSettings` (visible, name, position, size, shape, map,
    // colour, terrain).
    Spec {
        id: ListId::MinimapMarkers,
        key: "minimap_markers",
        title: T::OptionsListMinimapMarkers,
        hint: T::HintListMinimapMarkers,
        columns: &[
            col(T::ListColActive, Kind::Check, 28.0, "1"),
            text(T::ListColName, 127, 0.0, "marker"),
            number(T::ListColX, COORD_MIN, COORD_MAX, 60.0, "0"),
            number(T::ListColY, COORD_MIN, COORD_MAX, 60.0, "0"),
            number(T::ListColSize, 0, COORD_MAX, 56.0, "100"),
            col(
                T::ListColShape,
                Kind::Choice(Choices::MarkerShape),
                96.0,
                "0",
            ),
            map(true),
            col(T::ListColColour, Kind::Colour, 96.0, "#FFFFFF00"),
            col(T::ListColTerrain, Kind::Check, 28.0, "0"),
        ],
        add: true,
        remove: true,
        reorder: true,
        sort: false,
        reset: false,
        refill_empty: false,
    },
    // `DrawPolygonSettings` (visible, name, points,
    // filled, map, colour, terrain). The points are one cell, `x,y;x,y;…`
    // (`maps::shapes::points_text`).
    Spec {
        id: ListId::MinimapPolygons,
        key: "minimap_polygons",
        title: T::OptionsListMinimapPolygons,
        hint: T::HintListMinimapPolygons,
        columns: &[
            col(T::ListColActive, Kind::Check, 28.0, "1"),
            text(T::ListColName, 127, 120.0, "polygon"),
            text(T::ListColPoints, POINTS_TEXT_MAX, 0.0, ""),
            col(T::ListColFilled, Kind::Check, 28.0, "0"),
            map(true),
            col(T::ListColColour, Kind::Colour, 96.0, "#FFFFFFA0"),
            col(T::ListColTerrain, Kind::Check, 28.0, "0"),
        ],
        add: true,
        remove: true,
        reorder: true,
        sort: false,
        reset: false,
        refill_empty: false,
    },
    // `LootBeaconsModule.cpp` `DrawSettingsInternal`'s
    // "Custom item beacons" (enabled, `match` 64 chars, colour, the
    // rarities' `MultiSelectCombo`, delete; "Add item beacon"); GWToolbox's
    // new rule is empty, on, transparent (the rarity's colour), every
    // rarity (`rarities = 0x1f`). The name shares the
    // row (160 at the Options page's 504 units, GWToolbox's
    // `SetNextItemWidth(160.f)`); the colour fits its swatch and hex.
    Spec {
        id: ListId::LootBeacons,
        key: "loot_beacons",
        title: T::OptionsListLootBeacons,
        hint: T::HintListLootBeacons,
        columns: &[
            col(T::ListColActive, Kind::Check, 28.0, "1"),
            text(T::ListColItemName, 63, 0.0, ""),
            col(T::ListColColour, Kind::Colour, 108.0, "#00000000"),
            col(
                T::ListColRarities,
                Kind::Flags(Flags::Rarities),
                124.0,
                "31",
            ),
        ],
        add: true,
        remove: true,
        reorder: false,
        sort: false,
        reset: false,
        refill_empty: false,
    },
    // `RerollWindow.cpp` 206-231: one lowered name a row (`char[20]`).
    Spec {
        id: ListId::RerollExcluded,
        key: "reroll_excluded",
        title: T::OptionsListRerollExcluded,
        hint: T::HintListRerollExcluded,
        columns: &[text(T::ListColPlayer, 19, 0.0, "")],
        add: true,
        remove: true,
        reorder: false,
        sort: false,
        reset: false,
        refill_empty: false,
    },
    // 233-291: "Choose which character to reroll to for each profession."
    Spec {
        id: ListId::RerollPreferred,
        key: "reroll_preferred",
        title: T::OptionsListRerollPreferred,
        hint: T::HintListRerollPreferred,
        columns: &[
            col(
                T::ListColProfession,
                Kind::Choice(Choices::Professions),
                160.0,
                "0",
            ),
            text(T::ListColPlayer, 19, 0.0, ""),
        ],
        add: true,
        remove: true,
        reorder: false,
        sort: false,
        reset: false,
        refill_empty: false,
    },
    // `Obfuscator.cpp` 988-997: "Set own character name" (`char[20]`), one
    // row that is always there (no Add, no delete).
    Spec {
        id: ListId::HideNamesOwn,
        key: "hide_names_own",
        title: T::OptionsListHideNamesOwn,
        hint: T::HintListHideNamesOwn,
        columns: &[text(T::ListColName, 19, 0.0, "")],
        add: false,
        remove: false,
        reorder: false,
        sort: false,
        reset: false,
        refill_empty: true,
    },
    // `TextToSpeechModule.cpp` 1891-1899: "%s API Key: " (and Play.ht's
    // "%s User ID: ") in `InputTextSecret`, `char[512]`.
    tts_key(
        ListId::TtsKeyElevenLabs,
        "tts_key_elevenlabs",
        T::OptionsListTtsKeyElevenLabs,
        TTS_KEY,
    ),
    tts_key(
        ListId::TtsKeyOpenAi,
        "tts_key_openai",
        T::OptionsListTtsKeyOpenAi,
        TTS_KEY,
    ),
    tts_key(
        ListId::TtsKeyGoogle,
        "tts_key_google",
        T::OptionsListTtsKeyGoogle,
        TTS_KEY,
    ),
    tts_key(
        ListId::TtsKeyPlayHt,
        "tts_key_playht",
        T::OptionsListTtsKeyPlayHt,
        TTS_KEY_USER,
    ),
    tts_key(
        ListId::TtsKeyKokoro,
        "tts_key_kokoro",
        T::OptionsListTtsKeyKokoro,
        TTS_KEY,
    ),
    // 1981-2026: "NPC ID" (`char[32]`, digits) and "Voice ID"
    // (`char[256]`); "Add Custom Voice Assignment", each entry's "Remove".
    Spec {
        id: ListId::TtsNpcVoices,
        key: "tts_npc_voices",
        title: T::OptionsListTtsNpcVoices,
        hint: T::HintListTtsNpcVoices,
        columns: &[
            number(T::ListColNpcId, 0, u32::MAX as i64, 100.0, "0"),
            text(T::ListColVoiceId, 255, 0.0, ""),
        ],
        add: true,
        remove: true,
        reorder: false,
        sort: false,
        reset: false,
        refill_empty: false,
    },
    // `TeamspeakModule.cpp` 541: "Teamspeak 3 ClientQuery API Key"
    // (`InputText`, 127 characters, shown as typed).
    Spec {
        id: ListId::Teamspeak3ApiKey,
        key: "teamspeak3_api_key",
        title: T::OptionsListTeamspeak3ApiKey,
        hint: T::HintListTeamspeak3ApiKey,
        columns: &[text(T::ListColApiKey, 127, 0.0, "")],
        add: false,
        remove: false,
        reorder: false,
        sort: false,
        reset: false,
        refill_empty: true,
    },
    // `TwitchModule.cpp` 495: "Twitch Oauth Token" (`InputText`, 255,
    // masked until "Show", 502).
    Spec {
        id: ListId::TwitchToken,
        key: "twitch_token",
        title: T::OptionsListTwitchToken,
        hint: T::HintListTwitchToken,
        columns: &[col(
            T::ListColTwitchToken,
            Kind::Secret { max: 254 },
            0.0,
            "",
        )],
        add: false,
        remove: false,
        reorder: false,
        sort: false,
        reset: false,
        refill_empty: true,
    },
    // 511: "Twitch Channel" (`InputText`, 56).
    Spec {
        id: ListId::TwitchChannel,
        key: "twitch_channel",
        title: T::OptionsListTwitchChannel,
        hint: T::HintListTwitchChannel,
        columns: &[text(T::ListColTwitchChannel, 55, 0.0, "")],
        add: false,
        remove: false,
        reorder: false,
        sort: false,
        reset: false,
        refill_empty: true,
    },
];

/// A TTS key's cell (`char[512]`: 511 characters).
const TTS_SECRET: Kind = Kind::Secret { max: 511 };
/// A key list's column.
const TTS_KEY: &[Column] = &[col(T::ListColApiKey, TTS_SECRET, 0.0, "")];
/// Play.ht's: the key and the user id.
const TTS_KEY_USER: &[Column] = &[
    col(T::ListColApiKey, TTS_SECRET, 0.0, ""),
    col(T::ListColUserId, TTS_SECRET, 0.0, ""),
];

/// A TTS provider's key list: one row, always there.
const fn tts_key(id: ListId, key: &'static str, title: T, columns: &'static [Column]) -> Spec {
    Spec {
        id,
        key,
        title,
        hint: T::HintListTtsKey,
        columns,
        add: false,
        remove: false,
        reorder: false,
        sort: false,
        reset: false,
        refill_empty: true,
    }
}

/// A polygon's points cell's most characters (1800 points of
/// `-1000000,-1000000;` fit).
const POINTS_TEXT_MAX: usize = 32_768;

/// The keys of lists Eden no longer has (`rivers`: the removed Lava
/// Rivers module's): an old file's section is skipped without a note.
const RETIRED_KEYS: [&str; 1] = ["rivers"];

/// A custom shape's coordinate bounds, game units (past any map).
const COORD_MIN: i64 = -1_000_000;
/// See [`COORD_MIN`].
const COORD_MAX: i64 = 1_000_000;

/// An `ItemDrops` model-id list (`ItemDrops.cpp` 723–724: "Item
/// Name" in `char[50]`, "Item Model ID" an `ItemModelID`); "Restore
/// defaults" / "Clear all" is the reset (the always lists' default is
/// empty).
const fn drops(id: ListId, key: &'static str, title: T, hint: T) -> Spec {
    Spec {
        id,
        key,
        title,
        hint,
        columns: DROP_COLUMNS,
        add: true,
        remove: true,
        reorder: false,
        sort: false,
        reset: true,
        refill_empty: false,
    }
}

/// [`drops`]' columns: the name, the model id (`uint32_t`).
const DROP_COLUMNS: &[Column] = &[
    text(T::ListColName, 49, 0.0, ""),
    number(T::ListColModel, 0, u32::MAX as i64, 80.0, "0"),
];

/// One row: a cell per column.
pub type Row = Vec<String>;

/// Every list.
#[derive(Clone, PartialEq, Eq)]
pub struct Lists {
    tables: Vec<Vec<Row>>,
}

impl std::fmt::Debug for Lists {
    /// Row counts only: rows hold API keys and tokens.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Lists")
            .field(
                "rows",
                &self.tables.iter().map(Vec::len).collect::<Vec<_>>(),
            )
            .finish()
    }
}

impl Default for Lists {
    /// Every list at its defaults.
    fn default() -> Self {
        Self {
            tables: ListId::ALL.iter().map(|&id| defaults(id)).collect(),
        }
    }
}

impl Lists {
    /// `id`'s rows.
    #[must_use]
    pub fn get(&self, id: ListId) -> &[Row] {
        self.tables.get(id.index()).map_or(&[], Vec::as_slice)
    }

    /// The Obfuscator's own name ([`ListId::HideNamesOwn`]'s cell, trimmed;
    /// empty: none).
    #[must_use]
    pub fn hide_names_own(&self) -> &str {
        self.get(ListId::HideNamesOwn)
            .first()
            .and_then(|r| r.first())
            .map_or("", |s| s.trim())
    }

    /// `provider`'s key and user id (`APIConfig::api_key`, `user_id`;
    /// empty for the locked-down one).
    #[must_use]
    pub fn tts_keys(
        &self,
        provider: crate::web_feeds::tts::Provider,
    ) -> crate::web_feeds::tts::ProviderKeys {
        let row = ListId::tts_keys(provider).and_then(|id| self.get(id).first());
        crate::web_feeds::tts::ProviderKeys {
            api_key: row.map_or_default(|r| text_at(r, 0).to_owned()),
            user_id: row.map_or_default(|r| text_at(r, 1).to_owned()),
        }
    }

    /// The custom NPC voices (`special_npc_voices`): `(npc id, voice id)`
    /// per row, a row without a voice skipped.
    #[must_use]
    pub fn tts_voices(&self) -> Vec<(u32, String)> {
        self.get(ListId::TtsNpcVoices)
            .iter()
            .filter(|r| !text_at(r, 1).is_empty())
            .map(|r| {
                let id = u32::try_from(number_at(r, 0)).unwrap_or(0);
                (id, text_at(r, 1).to_owned())
            })
            .collect()
    }

    /// A copy with every [`ListId::private`] list emptied (for a bug
    /// report; the lists themselves stay).
    #[must_use]
    pub fn without_private(&self) -> Self {
        let mut out = self.clone();
        for id in ListId::ALL.into_iter().filter(|id| id.private()) {
            out.set(id, Vec::new());
        }
        out
    }

    /// A copy with every key and token blank ([`ListId::secret`], for a
    /// backup).
    #[must_use]
    pub fn without_secrets(&self) -> Self {
        let mut out = self.clone();
        for id in ListId::ALL.into_iter().filter(|id| id.secret()) {
            out.set(id, Vec::new());
        }
        out
    }

    /// Takes each key and token `current` has over this one's (a restored
    /// backup keeps those in use); one `current` leaves blank stays.
    pub fn keep_secrets_of(&mut self, current: &Self) {
        for id in ListId::ALL.into_iter().filter(|id| id.secret()) {
            let rows = current.get(id);
            if rows.iter().flatten().any(|cell| !cell.is_empty()) {
                self.set(id, rows.to_vec());
            }
        }
    }

    /// Stores `rows` as `id`'s, cleaned ([`normalise`]); `true` when that
    /// changed the list.
    pub fn set(&mut self, id: ListId, rows: Vec<Row>) -> bool {
        let rows = normalise(id, rows);
        match self.tables.get_mut(id.index()) {
            Some(t) if *t != rows => {
                *t = rows;
                true
            }
            _ => false,
        }
    }
}

/// A cell as `kind` keeps it: text cut to its bound, a number parsed
/// (decimal, or `0x` hexadecimal) and clamped, a drop list's row in range,
/// a check `1`/`0`, a flag set's bits in range, a colour as `#RRGGBBAA`;
/// anything unreadable becomes `default`.
#[must_use]
pub fn clean(kind: Kind, cell: &str, default: &str) -> String {
    let fallback = || {
        if default == cell {
            String::new()
        } else {
            clean(kind, default, default)
        }
    };
    match kind {
        Kind::Text { max } | Kind::Pattern { max } | Kind::Secret { max } => cell
            .chars()
            .filter(|&c| c != '\n' && c != '\r')
            .take(max)
            .collect(),
        Kind::Number { min, max } => {
            parse_int(cell).map_or_else(fallback, |v| v.clamp(min, max).to_string())
        }
        // An id that is no `u32` is refused, not stored as another map.
        Kind::Map { .. } => parse_int(cell)
            .filter(|&v| u32::try_from(v).is_ok())
            .map_or_else(fallback, |v| v.to_string()),
        Kind::Choice(choices) => parse_int(cell)
            .and_then(|v| usize::try_from(v).ok())
            .filter(|&v| v < choices.len())
            .map_or_else(fallback, |v| v.to_string()),
        // Bits past the items are dropped.
        Kind::Flags(flags) => parse_int(cell)
            .filter(|&v| v >= 0)
            .map_or_else(fallback, |v| (v & flags.all()).to_string()),
        Kind::Check => match cell {
            "1" => "1".to_owned(),
            "0" => "0".to_owned(),
            _ => fallback(),
        },
        Kind::Colour => {
            crate::qol::colour::parse_hex(cell).map_or_else(fallback, crate::qol::colour::hex)
        }
        Kind::Fixed(_) => cell.chars().take(MAX_CELL).collect(),
    }
}

/// `TextUtils::ParseInt`'s words: decimal, or `0x` hexadecimal; a sign.
#[must_use]
pub fn parse_int(word: &str) -> Option<i64> {
    let word = word.trim();
    let (negative, digits) = match word.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, word.strip_prefix('+').unwrap_or(word)),
    };
    let v = match digits
        .strip_prefix("0x")
        .or_else(|| digits.strip_prefix("0X"))
    {
        Some(hex) => i64::from_str_radix(hex, 16).ok()?,
        None => digits.parse::<i64>().ok()?,
    };
    // `i64::MIN` has no negation: saturates (no list column holds it).
    Some(if negative { v.saturating_neg() } else { v })
}

/// `row` cleaned to `spec`'s columns: one cell per column, missing cells
/// at their column's default.
fn clean_row(spec: &Spec, row: &[String]) -> Row {
    spec.columns
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let cell = row.get(i).map_or(c.default, String::as_str);
            clean(c.kind, cell, c.default)
        })
        .collect()
}

/// `rows` as `id` keeps them: each row cleaned, at most [`MAX_ROWS`]; the
/// pcons list holds each pcon once (an unknown key dropped, a missing pcon
/// added at the end with its default, as `PconsWindow`'s order sort puts
/// unlisted pcons last).
#[must_use]
#[allow(
    clippy::needless_pass_by_value,
    reason = "the caller hands over the rows this replaces (eden-ui's list editor)"
)]
pub fn normalise(id: ListId, rows: Vec<Row>) -> Vec<Row> {
    let spec = id.spec();
    let mut out: Vec<Row> = rows
        .iter()
        .take(MAX_ROWS)
        .map(|r| clean_row(spec, r))
        .collect();
    // The own name's and the TTS keys' one row.
    if id.single_row() {
        out.truncate(1);
        if out.is_empty() {
            out.push(clean_row(spec, &[]));
        }
    }
    if id == ListId::Pcons {
        let mut seen = Vec::new();
        out.retain(|r| {
            let pcon = r.first().and_then(|k| crate::pcons::PconSlot::from_key(k));
            match pcon {
                Some(p) if !seen.contains(&p) => {
                    seen.push(p);
                    true
                }
                _ => false,
            }
        });
        for p in crate::pcons::PconSlot::all() {
            if !seen.contains(&p) {
                out.push(pcon_row(p));
            }
        }
    }
    out
}

/// A pcon's (or refiller's) default row: a refiller starts hidden.
fn pcon_row(p: crate::pcons::PconSlot) -> Row {
    let visible = if p.visible_default() { "1" } else { "0" };
    vec![
        p.key().to_owned(),
        p.threshold().to_string(),
        visible.to_owned(),
    ]
}

/// `cells` as a row.
fn row(cells: &[&str]) -> Row {
    cells.iter().map(|&c| c.to_owned()).collect()
}

/// `id`'s defaults (GWToolbox's).
#[must_use]
#[allow(clippy::too_many_lines, reason = "one arm per list")]
pub fn defaults(id: ListId) -> Vec<Row> {
    use crate::qol::travel;
    let rows = match id {
        ListId::TravelDestinations => travel::DEFAULT_DESTINATIONS
            .iter()
            .map(|m| vec![m.to_string(), "0".to_owned(), "0".to_owned()])
            .collect(),
        ListId::TravelAliases => travel::DEFAULT_ALIASES
            .iter()
            .map(|&(alias, map, district)| {
                vec![
                    alias.to_owned(),
                    map.to_string(),
                    travel::alias_district_index(district).to_string(),
                    "0".to_owned(),
                ]
            })
            .collect(),
        ListId::SpecialNpcs => crate::qol::special_npcs::DEFAULTS
            .iter()
            .map(|n| {
                vec![
                    n.alias.to_owned(),
                    n.npc.to_string(),
                    n.map.unwrap_or(0).to_string(),
                ]
            })
            .collect(),
        ListId::CommandAliases => {
            let mut rows: Vec<Row> = crate::qol::chat_commands::DEFAULT_ALIASES
                .iter()
                .map(|&(alias, command)| row(&[alias, command]))
                .collect();
            sort_rows(id, &mut rows);
            rows
        }
        ListId::Transmo => crate::qol::transmo::DEFAULT_LIST
            .iter()
            .map(|e| {
                vec![
                    e.name.to_owned(),
                    e.npc_id.to_string(),
                    crate::qol::transmo::DEFAULT_SCALE.to_string(),
                    e.model_file_id.to_string(),
                    e.model_file_data.to_string(),
                    e.flags.to_string(),
                ]
            })
            .collect(),
        ListId::HealthThresholds => crate::qol::health::DEFAULT_THRESHOLDS
            .iter()
            .map(|t| {
                vec![
                    if t.active { "1" } else { "0" }.to_owned(),
                    t.name.to_owned(),
                    t.model.to_string(),
                    t.skill.to_string(),
                    t.map.to_string(),
                    t.percent.to_string(),
                    crate::qol::colour::hex(t.colour),
                ]
            })
            .collect(),
        ListId::Pcons => crate::pcons::PconSlot::all().map(pcon_row).collect(),
        ListId::RangeCircles => crate::maps::compass::ranges::DEFAULT_CIRCLES
            .iter()
            .map(|&(label, radius, argb)| {
                vec![
                    "1".to_owned(),
                    label.to_owned(),
                    radius.to_string(),
                    "0".to_owned(),
                    "1".to_owned(),
                    crate::qol::colour::hex(argb),
                ]
            })
            .collect(),
        ListId::DropsKeepYours => drop_rows(crate::drop_filter::KEEP_YOURS),
        ListId::DropsKeepParty => drop_rows(crate::drop_filter::KEEP_PARTY),
        ListId::PartySort
        | ListId::ChatWords
        | ListId::ChatAuthors
        | ListId::ChatPatterns
        | ListId::TradeAlerts
        | ListId::Mods
        | ListId::DropsHideYours
        | ListId::DropsHideParty
        | ListId::PreferredSkillOrders
        | ListId::MinimapLines
        | ListId::MinimapMarkers
        | ListId::MinimapPolygons
        | ListId::LootBeacons
        | ListId::RerollExcluded
        | ListId::RerollPreferred
        | ListId::TtsNpcVoices => Vec::new(),
        ListId::HideNamesOwn
        | ListId::TtsKeyElevenLabs
        | ListId::TtsKeyOpenAi
        | ListId::TtsKeyGoogle
        | ListId::TtsKeyPlayHt
        | ListId::TtsKeyKokoro
        | ListId::Teamspeak3ApiKey
        | ListId::TwitchChannel => vec![vec![String::new()]],
        // `irc_password`'s default.
        ListId::TwitchToken => vec![vec![crate::web_feeds::twitch::TOKEN_PLACEHOLDER.to_owned()]],
    };
    normalise(id, rows)
}

/// `(name, model id)` pairs as a drop list's rows.
fn drop_rows(list: &[(&str, u32)]) -> Vec<Row> {
    list.iter()
        .map(|&(name, model)| vec![name.to_owned(), model.to_string()])
        .collect()
}

/// The row "Add" appends to `rows` (GWToolbox's new entry: an alias
/// `alias_<n>` / `#hello world`, a transmo `new_entry_<n>`, a threshold
/// `<name>` in white, else each column's default).
#[must_use]
pub fn new_row(id: ListId, rows: &[Row]) -> Row {
    let spec = id.spec();
    let mut r: Row = spec.columns.iter().map(|c| c.default.to_owned()).collect();
    let n = rows.len();
    match id {
        ListId::CommandAliases => {
            if let Some(cell) = r.first_mut() {
                *cell = format!("alias_{n}");
            }
        }
        ListId::Transmo => {
            if let Some(cell) = r.first_mut() {
                *cell = format!("new_entry_{n}");
            }
        }
        _ => {}
    }
    clean_row(spec, &r)
}

/// `sort_cmd_aliases`: by the first cell (byte order, `strcmp`), an empty
/// one last; equal ones keep their order.
pub fn sort_rows(id: ListId, rows: &mut [Row]) {
    if !id.spec().sort {
        return;
    }
    rows.sort_by(|a, b| {
        let (a, b) = (
            a.first().map_or("", String::as_str),
            b.first().map_or("", String::as_str),
        );
        a.is_empty().cmp(&b.is_empty()).then_with(|| a.cmp(b))
    });
}

/// The cell at `col` as a number (0 when it does not read).
#[must_use]
pub fn number_at(row: &[String], col: usize) -> i64 {
    row.get(col).and_then(|c| parse_int(c)).unwrap_or(0)
}

/// The cell at `col` as text.
#[must_use]
pub fn text_at(row: &[String], col: usize) -> &str {
    row.get(col).map_or("", String::as_str)
}

/// The cell at `col` as a check.
#[must_use]
pub fn on_at(row: &[String], col: usize) -> bool {
    text_at(row, col) == "1"
}

/// The cell at `col` as a colour (`0xAARRGGBB`; white when unreadable).
#[must_use]
pub fn colour_at(row: &[String], col: usize) -> u32 {
    crate::qol::colour::parse_hex(text_at(row, col)).unwrap_or(u32::MAX)
}

/// One cell escaped for the file.
fn escape(cell: &str) -> String {
    let mut out = String::with_capacity(cell.len());
    for c in cell.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => {}
            c => out.push(c),
        }
    }
    out
}

/// One cell read back (an unknown escape keeps its character).
fn unescape(cell: &str) -> String {
    let mut out = String::with_capacity(cell.len());
    let mut chars = cell.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('t') => out.push('\t'),
            Some('n') => out.push('\n'),
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
    out
}

/// The file's first line.
const HEADER: &str = "# Eden's list settings (Options > Eden). One [list] a section, a row a line, cells tab-separated.";

/// The file for `lists`.
#[must_use]
pub fn encode(lists: &Lists) -> String {
    let mut out = String::from(HEADER);
    out.push('\n');
    for id in ListId::ALL.into_iter().filter(|id| id.stored()) {
        out.push('[');
        out.push_str(id.spec().key);
        out.push_str("]\n");
        for r in lists.get(id) {
            let mut cells: Vec<String> = r.iter().map(|c| escape(c)).collect();
            // A line starting with `#` or `[` reads back as a comment or a
            // header; escaped, `unescape` gives the character back.
            if let Some(first) = cells.first_mut()
                && (first.starts_with('#') || first.starts_with('['))
            {
                first.insert(0, '\\');
            }
            out.push_str(&cells.join("\t"));
            out.push('\n');
        }
    }
    out
}

/// `text` as lists, and a note for each thing skipped.
#[must_use]
pub fn decode(text: &str) -> (Lists, Vec<String>) {
    let mut notes = Vec::new();
    let mut read: Vec<Option<Vec<Row>>> = vec![None; ListId::ALL.len()];
    let mut current: Option<ListId> = None;
    // Under a retired list's header: its rows are skipped without a note.
    let mut retired = false;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    for (n, line) in (1_usize..).zip(text.lines()) {
        let line = line.strip_suffix('\r').unwrap_or(line);
        if line.starts_with('#') {
            continue;
        }
        if let Some(key) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            current = ListId::ALL.iter().copied().find(|id| id.spec().key == key);
            retired = current.is_none() && RETIRED_KEYS.contains(&key);
            match current {
                Some(id) => {
                    if let Some(slot) = read.get_mut(id.index()) {
                        slot.get_or_insert_with(Vec::new);
                    }
                }
                None if retired => {}
                None => notes.push(format!("line {n}: unknown list [{key}]")),
            }
            continue;
        }
        let Some(id) = current else {
            if !line.is_empty() && !retired {
                notes.push(format!("line {n}: a row outside a list"));
            }
            continue;
        };
        if line.is_empty() {
            continue;
        }
        // `read` holds a slot per list.
        let Some(rows) = read
            .get_mut(id.index())
            .map(|s| s.get_or_insert_with(Vec::new))
        else {
            continue;
        };
        if rows.len() >= MAX_ROWS {
            notes.push(format!("line {n}: past {MAX_ROWS} rows"));
            continue;
        }
        let cells: Row = line.split('\t').map(unescape).collect();
        let width = id.spec().columns.len();
        if cells.len() > width {
            notes.push(format!("line {n}: {} cells, {width} kept", cells.len()));
        }
        rows.push(cells);
    }
    let mut lists = Lists::default();
    for id in ListId::ALL {
        let Some(mut rows) = read.get_mut(id.index()).and_then(Option::take) else {
            continue;
        };
        if rows.is_empty() && id.spec().refill_empty {
            continue;
        }
        if id == ListId::CommandAliases {
            sort_rows(id, &mut rows);
        }
        lists.set(id, rows);
    }
    (lists, notes)
}
