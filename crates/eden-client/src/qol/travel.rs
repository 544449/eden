//! GWToolbox's Travel window rules (`Windows/TravelWindow.cpp`,
//! `TravelWindowConstants.h`, `origin/dev` `090f4ef59`), apart from the
//! window: the district list, the default destinations, and what one click
//! sends.
//!
//! | GWToolbox | Here |
//! |---|---|
//! | `district_words` / `district_ids` (`TravelWindowConstants.h` 66–98): 14 entries, "American District 1" is `American` with district number 1 (`Draw` 714–724) | [`District`], [`DISTRICTS`] |
//! | GWCA `RegionFromDistrict` / `LanguageFromDistrict` (`MapMgr.cpp` 475–527): `Current` is the current region and language | [`District::tuple`] |
//! | `default_user_destinations` (`TravelWindow.cpp` 226–235) | [`DEFAULT_DESTINATIONS`] |
//! | `Travel` (1025–1071): nothing while loading; a map that is not a valid outpost goes to its nearest outpost; a locked map refuses; already there refuses; else `GW::Map::Travel` (the client's `CtoS 177`) | [`travel`] |
//! | `IsAlreadyInOutpost` (130–137) | [`Here::is_at`] |
//! | `TravelNearest`'s and `Travel`'s `Log::Error` lines (1019, 1041–1049) | [`Refusal::line`] |
//!
//! **Not built:** the Urgoz's Warren and The Deep buttons (`ScrollToOutpost`:
//! travel to a scrollable outpost and use the scroll item), the Zaishen buttons
//! (GWToolbox's own `/tp zb` chat command over its daily rotation), the
//! pre-Searing button set. The user destinations ([`destinations`]) and `/tp`'s
//! aliases ([`aliases`], [`tp`]) are the Options lists (`crate::qol::lists`).
//! `/tp`'s outpost name search ([`find_matching_map`] over [`searchable`]
//! areas), its `gh`, `outpost`, `nick`, `quest` words ([`TpOrder`]) and the
//! district-full retry ([`TravelRetry`]) are here too; `zv`, `zm`, `zb`
//! (GWToolbox's `/zv travel` quest take) are not built.
//!
//! Map ids: GWCA `Constants/Maps.h` `MapID` (counted from the enum). Nothing
//! here sends: [`travel`] returns the tuple the composition root sends on the
//! player's click.
//!
//! Source: behaviour transcribed from GWToolbox++ (MIT) and GWCA.

use crate::eden_text::{EdenText, template};
use crate::maps::world_map::district::{Entry, INTERNATIONAL};
use crate::maps::world_map::nearest::Outposts;
use crate::qol::lines::literal_body;
use crate::ui_strings::{Language, StringKey};

/// GWCA `ServerRegion`s.
mod region {
    pub(super) const AMERICA: i32 = 0;
    pub(super) const KOREA: i32 = 1;
    pub(super) const EUROPE: i32 = 2;
    pub(super) const CHINA: i32 = 3;
    pub(super) const JAPAN: i32 = 4;
}

/// GWCA `Language`s.
mod language {
    pub(super) const ENGLISH: u32 = 0;
    pub(super) const FRENCH: u32 = 2;
    pub(super) const GERMAN: u32 = 3;
    pub(super) const ITALIAN: u32 = 4;
    pub(super) const SPANISH: u32 = 5;
    pub(super) const POLISH: u32 = 9;
    pub(super) const RUSSIAN: u32 = 10;
}

/// One entry of the window's district list (`district_words`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum District {
    /// "Current District": where the player is.
    Current,
    /// International.
    International,
    /// American, any district.
    American,
    /// American District 1.
    American1,
    /// Europe English.
    EuropeEnglish,
    /// Europe French.
    EuropeFrench,
    /// Europe German.
    EuropeGerman,
    /// Europe Italian.
    EuropeItalian,
    /// Europe Spanish.
    EuropeSpanish,
    /// Europe Polish.
    EuropePolish,
    /// Europe Russian.
    EuropeRussian,
    /// Asia Korean.
    AsiaKorean,
    /// Asia Chinese.
    AsiaChinese,
    /// Asia Japanese.
    AsiaJapanese,
}

/// The list, in GWToolbox's order; the window starts on [`District::Current`].
pub const DISTRICTS: [District; 14] = [
    District::Current,
    District::International,
    District::American,
    District::American1,
    District::EuropeEnglish,
    District::EuropeFrench,
    District::EuropeGerman,
    District::EuropeItalian,
    District::EuropeSpanish,
    District::EuropePolish,
    District::EuropeRussian,
    District::AsiaKorean,
    District::AsiaChinese,
    District::AsiaJapanese,
];

impl District {
    /// `(territory, language, district number)` for `GW::Map::Travel`:
    /// `RegionFromDistrict`, `LanguageFromDistrict` (Asia and the Americas
    /// go as English, as GWCA sends them), the number 1 for American
    /// District 1, else 0. `Current` is `current`, `(territory, language)`.
    #[must_use]
    pub const fn tuple(self, current: (i32, u32)) -> (i32, u32, u32) {
        use language::{ENGLISH, FRENCH, GERMAN, ITALIAN, POLISH, RUSSIAN, SPANISH};
        use region::{AMERICA, CHINA, EUROPE, JAPAN, KOREA};
        match self {
            Self::Current => (current.0, current.1, 0),
            Self::International => (INTERNATIONAL, ENGLISH, 0),
            Self::American => (AMERICA, ENGLISH, 0),
            Self::American1 => (AMERICA, ENGLISH, 1),
            Self::EuropeEnglish => (EUROPE, ENGLISH, 0),
            Self::EuropeFrench => (EUROPE, FRENCH, 0),
            Self::EuropeGerman => (EUROPE, GERMAN, 0),
            Self::EuropeItalian => (EUROPE, ITALIAN, 0),
            Self::EuropeSpanish => (EUROPE, SPANISH, 0),
            Self::EuropePolish => (EUROPE, POLISH, 0),
            Self::EuropeRussian => (EUROPE, RUSSIAN, 0),
            Self::AsiaKorean => (KOREA, ENGLISH, 0),
            Self::AsiaChinese => (CHINA, ENGLISH, 0),
            Self::AsiaJapanese => (JAPAN, ENGLISH, 0),
        }
    }

    /// The entry's text in the client's own words: the district list's
    /// region-and-language entry (`world_map::district::Entry`), American
    /// District 1 its district entry. `None` for [`District::Current`],
    /// which the client has no string for (an Eden row).
    #[must_use]
    pub fn label(self) -> Option<StringKey> {
        // The labels name the region's own language (Asia's Korean, Chinese,
        // Japanese), as GWToolbox's words do; the sent tuple stays GWCA's.
        let (territory, lang, district) = match self {
            Self::Current => return None,
            Self::AsiaKorean => (region::KOREA, 1, 0),
            Self::AsiaChinese => (region::CHINA, 6, 0),
            Self::AsiaJapanese => (region::JAPAN, 8, 0),
            other => other.tuple((0, 0)),
        };
        if district == 0 {
            Entry::region(territory, lang).key()
        } else {
            Entry::district(territory, lang, district).key()
        }
    }
}

/// `default_user_destinations` without the two scroll destinations (module
/// docs): Temple of the Ages (138), Gate of Anguish (474), Kamadan (449),
/// Embark Beach (857), Vlox's Falls (624), Gadd's Encampment (638).
pub const DEFAULT_DESTINATIONS: [u32; 6] = [138, 474, 449, 857, 624, 638];

/// `alias_district_names` / `alias_district_ids`
/// (`TravelWindowConstants.h` 101–131), the list editors' districts: the
/// window's list without "American District 1".
pub const ALIAS_DISTRICTS: [District; 13] = [
    District::Current,
    District::International,
    District::American,
    District::EuropeEnglish,
    District::EuropeFrench,
    District::EuropeGerman,
    District::EuropeItalian,
    District::EuropeSpanish,
    District::EuropePolish,
    District::EuropeRussian,
    District::AsiaKorean,
    District::AsiaChinese,
    District::AsiaJapanese,
];

/// `DistrictToAliasIndex`: `district`'s row in [`ALIAS_DISTRICTS`], 0 for
/// one it lacks.
#[must_use]
pub fn alias_district_index(district: District) -> usize {
    ALIAS_DISTRICTS
        .iter()
        .position(|&d| d == district)
        .unwrap_or(0)
}

/// GWCA `MapID`s the aliases name (counted from `Constants/Maps.h`).
mod map {
    pub(super) const LIONS_ARCH: u32 = 55;
    pub(super) const HOUSE_ZU_HELTZER: u32 = 77;
    pub(super) const ASCALON_CITY: u32 = 81;
    pub(super) const TOMB_OF_THE_PRIMEVAL_KINGS: u32 = 82;
    pub(super) const TEMPLE_OF_THE_AGES: u32 = 138;
    pub(super) const RANDOM_ARENAS: u32 = 188;
    pub(super) const KAINENG_CENTER: u32 = 194;
    pub(super) const GREAT_TEMPLE_OF_BALTHAZAR: u32 = 248;
    pub(super) const VIZUNAH_LOCAL: u32 = 291;
    pub(super) const VIZUNAH_FOREIGN: u32 = 292;
    pub(super) const FORT_ASPENWOOD_LUXON: u32 = 293;
    pub(super) const FORT_ASPENWOOD_KURZICK: u32 = 294;
    pub(super) const JADE_QUARRY_LUXON: u32 = 295;
    pub(super) const JADE_QUARRY_KURZICK: u32 = 296;
    pub(super) const THE_DEEP: u32 = 307;
    pub(super) const HEROES_ASCENT: u32 = 330;
    pub(super) const DOMAIN_OF_ANGUISH: u32 = 474;
    pub(super) const CATACOMBS_OF_KATHANDRAX_1: u32 = 570;
    pub(super) const EYE_OF_THE_NORTH: u32 = 642;
    pub(super) const CENTRAL_TRANSFER_CHAMBER: u32 = 652;
    pub(super) const EMBARK_BEACH: u32 = 857;
}

/// `default_outpost_aliases` (`TravelWindowConstants.h` 24–44), sorted by
/// alias as `PopulateDefaultAliases` leaves them.
pub const DEFAULT_ALIASES: [(&str, u32, District); 19] = [
    ("ac", map::ASCALON_CITY, District::Current),
    ("bestarea", map::THE_DEEP, District::Current),
    ("ctc", map::CENTRAL_TRANSFER_CHAMBER, District::Current),
    ("doa", map::DOMAIN_OF_ANGUISH, District::Current),
    ("eee", map::EMBARK_BEACH, District::EuropeEnglish),
    ("eotn", map::EYE_OF_THE_NORTH, District::Current),
    ("fa", map::FORT_ASPENWOOD_KURZICK, District::Current),
    ("goa", map::DOMAIN_OF_ANGUISH, District::Current),
    ("gtob", map::GREAT_TEMPLE_OF_BALTHAZAR, District::Current),
    ("ha", map::HEROES_ASCENT, District::Current),
    ("hzh", map::HOUSE_ZU_HELTZER, District::Current),
    ("jq", map::JADE_QUARRY_KURZICK, District::Current),
    (
        "kathandrax",
        map::CATACOMBS_OF_KATHANDRAX_1,
        District::Current,
    ),
    ("kc", map::KAINENG_CENTER, District::Current),
    ("la", map::LIONS_ARCH, District::Current),
    ("ra", map::RANDOM_ARENAS, District::Current),
    ("tdp", map::DOMAIN_OF_ANGUISH, District::Current),
    ("toa", map::TEMPLE_OF_THE_AGES, District::Current),
    ("topk", map::TOMB_OF_THE_PRIMEVAL_KINGS, District::Current),
];

/// One user destination (`UserDestEntry`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Destination {
    /// The map (`MapID`).
    pub map: u32,
    /// Its district; `Current` takes the window's.
    pub district: District,
    /// Its district number (with a district other than `Current`).
    pub number: u32,
}

impl Destination {
    /// The district and number a click travels with (`Draw` 728–731,
    /// `TravelFavorite` 1079–1080): its own unless it is `Current`, else
    /// the window's.
    #[must_use]
    pub fn effective(&self, window: District, window_number: u32) -> (District, u32) {
        if self.district == District::Current {
            (window, window_number)
        } else {
            (self.district, self.number)
        }
    }
}

/// A list row's district.
fn district_at(row: &[String], col: usize) -> District {
    usize::try_from(crate::qol::lists::number_at(row, col))
        .ok()
        .and_then(|i| ALIAS_DISTRICTS.get(i).copied())
        .unwrap_or(District::Current)
}

/// A list row's map (`MapID`), 0 for none.
fn map_at(row: &[String], col: usize) -> u32 {
    u32::try_from(crate::qol::lists::number_at(row, col)).unwrap_or(0)
}

/// The destinations list's rows as destinations, in order; a row without a
/// map is skipped (`if (dest.map_id == MapID::None) continue`, 728).
#[must_use]
pub fn destinations(rows: &[crate::qol::lists::Row]) -> Vec<Destination> {
    rows.iter()
        .map(|r| Destination {
            map: map_at(r, 0),
            district: district_at(r, 1),
            number: u32::try_from(crate::qol::lists::number_at(r, 2)).unwrap_or(0),
        })
        .filter(|d| d.map != 0)
        .collect()
}

/// One `/tp` alias (`AliasEntry`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Alias {
    /// The word.
    pub alias: String,
    /// The map.
    pub map: u32,
    /// Its district; `Current` keeps the command's.
    pub district: District,
}

/// The aliases list's rows as aliases. The district number column is kept
/// but not read: `ParseOutpost` (`TravelWindow.cpp` 327–335) takes the
/// alias's map and district and never its number (the parameter is unnamed).
#[must_use]
pub fn aliases(rows: &[crate::qol::lists::Row]) -> Vec<Alias> {
    rows.iter()
        .map(|r| Alias {
            alias: crate::qol::lists::text_at(r, 0).to_owned(),
            map: map_at(r, 1),
            district: district_at(r, 2),
        })
        .collect()
}

/// `shorthand_district_names` (`TravelWindowConstants.h` 47–63).
const SHORTHAND_DISTRICTS: [(&str, District); 14] = [
    ("ae", District::American),
    ("int", District::International),
    ("ee", District::EuropeEnglish),
    ("eg", District::EuropeGerman),
    ("de", District::EuropeGerman),
    ("dd", District::EuropeGerman),
    ("fr", District::EuropeFrench),
    ("it", District::EuropeItalian),
    ("es", District::EuropeSpanish),
    ("pl", District::EuropePolish),
    ("ru", District::EuropeRussian),
    ("kr", District::AsiaKorean),
    ("cn", District::AsiaChinese),
    ("jp", District::AsiaJapanese),
];

/// `TextUtils::RemovePunctuation`: drops ASCII punctuation (`ispunct`).
fn remove_punctuation(s: &str) -> String {
    s.chars().filter(|c| !c.is_ascii_punctuation()).collect()
}

/// `ParseDistrict` (409–428): the first word, lowercased without
/// punctuation, as `[a-z]{2,3}(\d+)?` naming a shorthand district; the
/// number (0 when it does not read).
fn parse_district(word: &str) -> Option<(District, u32)> {
    let compare = remove_punctuation(&word.to_lowercase());
    let first = compare.split(' ').next().unwrap_or("");
    let letters = first.chars().take_while(char::is_ascii_lowercase).count();
    let (name, digits) = first.split_at(letters);
    if !(2..=3).contains(&letters) || !digits.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let district = SHORTHAND_DISTRICTS
        .iter()
        .find(|(n, _)| *n == name)
        .map(|&(_, d)| d)?;
    Some((district, digits.parse().unwrap_or(0)))
}

/// `SanitiseForSearch` (38–48): lowercased, no punctuation, a leading
/// "the " dropped.
#[must_use]
pub fn sanitise_for_search(s: &str) -> String {
    let s = remove_punctuation(&s.to_lowercase());
    match s.strip_prefix("the ") {
        Some(rest) => rest.to_owned(),
        None => s,
    }
}

/// What `/tp` asks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TpOrder {
    /// Travel (`Travel(outpost, district, district_number)`).
    Travel {
        /// The map.
        map: u32,
        /// The district.
        district: District,
        /// The district number.
        number: u32,
    },
    /// `/tp fav<n>` (`TravelFavorite(n - 1)`): the user destination at
    /// that index.
    Favourite(usize),
    /// `/tp stop`: the district-full retry stops ([`TravelRetry::stop`]).
    Stop,
    /// No argument, or a favourite that does not read: GWToolbox's error.
    Refused(EdenText),
    /// `/tp gh` — the guild hall (`GW::GuildMgr::TravelGH`;
    /// in it, `LeaveGH`).
    GuildHall,
    /// `/tp outpost` / `nick` / `quest` — the nearest
    /// outpost to that place (`TravelNearest`).
    Nearest(Near),
    /// An outpost name for the name search
    /// (`FindMatchingMapVec` over [`SearchArea`]s, [`find_matching_map`]):
    /// the sanitised query, the district, and the last word's first letter
    /// for [`pick_variant`].
    Search {
        /// [`sanitise_for_search`]'s query.
        query: String,
        /// The words it was made of, for the error when nothing matches.
        typed: String,
        /// The district.
        district: District,
        /// The district number.
        number: u32,
        /// The last argument's first character.
        pick: Option<char>,
    },
    /// `zv`, `zm`, `zb` (`TravelWindow.cpp` 428–439 send `/zv
    /// travel`, `/zm travel`, `/zb travel`; `DailyQuestsWindow.cpp`
    /// `CmdDaily` 722–733 keeps today's quest as `pending_quest_take`, and
    /// `Update` 1820–1832 travels): the rotation, travelled to by its
    /// giver ([`crate::daily_quests::Kind::giver`]). GWToolbox first looks
    /// the quest up in the log (by its English name) and, when the player
    /// has it, travels to the nearest outpost to its `map_to` instead
    /// ([`crate::daily_quests::quest_in_log`], by coded name).
    Daily(crate::daily_quests::Kind),
}

/// What [`TpOrder::Nearest`] travels near.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Near {
    /// `GetNearestOutpostToPlayer`: the player's spot on the world map.
    Player,
    /// `DailyQuests::GetNicholasTheTraveller`'s map.
    Nicholas,
    /// `QuestMgr::GetActiveQuest->map_to`.
    Quest,
}

/// `CmdTP`'s outpost pick after the outpost reads: Vizunah Square by `l` /
/// `f`, Fort Aspenwood and the Jade Quarry by `l` / `k`, else Kurzick
/// (GWToolbox asks `IsLuxon`, which Eden does not read).
#[must_use]
pub const fn pick_variant(map: u32, pick: Option<char>) -> u32 {
    match map {
        map::VIZUNAH_FOREIGN | map::VIZUNAH_LOCAL => match pick {
            Some('l') => map::VIZUNAH_LOCAL,
            Some('f') => map::VIZUNAH_FOREIGN,
            _ => map,
        },
        map::FORT_ASPENWOOD_LUXON | map::FORT_ASPENWOOD_KURZICK => match pick {
            Some('l') => map::FORT_ASPENWOOD_LUXON,
            _ => map::FORT_ASPENWOOD_KURZICK,
        },
        map::JADE_QUARRY_LUXON | map::JADE_QUARRY_KURZICK => match pick {
            Some('l') => map::JADE_QUARRY_LUXON,
            _ => map::JADE_QUARRY_KURZICK,
        },
        other => other,
    }
}

/// One searchable area (`SearchableArea`): the map, its sanitised name and
/// whether it is a valid outpost.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchArea {
    /// The map.
    pub map: u32,
    /// [`sanitise_for_search`] of its name.
    pub name: String,
    /// `IsValidOutpost`.
    pub outpost: bool,
}

pub use crate::daily_quests::REGION_PRESEARING;
/// GWCA `RegionType::ExplorableZone`.
pub const KIND_EXPLORABLE: u32 = 2;
/// GWCA `RegionType::Dungeon`.
pub const KIND_DUNGEON: u32 = 18;
/// GWCA `RegionType::GuildHall` (the own-guild-hall test's mission type `==
/// 4`).
pub const KIND_GUILD_HALL: u32 = 4;
/// `AreaInfo::GetIsOnWorldMap`: `flags & 0x20 == 0`.
pub const FLAG_NOT_ON_WORLD_MAP: u32 = 0x20;

/// `TravelWindow::Update`'s `BuildSearchableAreas` filters: before the
/// Searing, its valid outposts; after, the valid outposts, the explorable
/// zones on the world map, and the dungeons with a neighbour. `region` is
/// the map's (`AreaInfo::region`), `neighbours` whether
/// `MapAdjacency::GetNeighbors` lists any. Divergence (as the daily
/// quests'): the three pre-Searing Forsaken Tunnels count by region only.
#[must_use]
pub fn searchable(
    outposts: &Outposts<'_>,
    m: u32,
    region: u32,
    neighbours: bool,
    pre_searing: bool,
) -> bool {
    let Some(z) = outposts.tables.zone(m) else {
        return false;
    };
    if pre_searing {
        return region == REGION_PRESEARING && outposts.is_valid(m);
    }
    if region == REGION_PRESEARING {
        return false;
    }
    outposts.is_valid(m)
        || (z.flags & FLAG_NOT_ON_WORLD_MAP == 0 && z.kind == KIND_EXPLORABLE)
        || (z.kind == KIND_DUNGEON && neighbours)
}

/// `CheckSearchableAreasDecoded`: of two areas with one name, an outpost
/// wins over a non-outpost, else the first stays.
#[must_use]
pub fn dedupe(areas: Vec<SearchArea>) -> Vec<SearchArea> {
    let mut out: Vec<SearchArea> = Vec::with_capacity(areas.len());
    for a in areas {
        match out.iter_mut().find(|b| b.name == a.name) {
            Some(b) => {
                if a.outpost && !b.outpost {
                    *b = a;
                }
            }
            None => out.push(a),
        }
    }
    out
}

/// `FindMatchingMapVec`: an exact name wins at once; else of the names the
/// query starts, an outpost before a non-outpost, then the smallest name.
#[must_use]
pub fn find_matching_map(query: &str, areas: &[SearchArea]) -> Option<u32> {
    if query.is_empty() {
        return None;
    }
    let mut best: Option<&SearchArea> = None;
    for a in areas {
        if a.name.is_empty() || !a.name.starts_with(query) {
            continue;
        }
        if a.name.len() == query.len() {
            return Some(a.map);
        }
        let better = best.is_none_or(|b| {
            (a.outpost && !b.outpost) || (a.outpost == b.outpost && a.name < b.name)
        });
        if better {
            best = Some(a);
        }
    }
    best.map(|a| a.map)
}

/// `/tp outpost`'s `GamePosToWorldMap(player)` (`WorldMapWidget.cpp`
/// 909–918), as the client's own map world position on the zone's rect
/// (`crate::maps::transform::game_to_world_map`; GWToolbox's anchor and
/// `/96` are its copy of it); `None` on a degenerate rect.
#[must_use]
pub fn player_on_world_map(
    zone: &crate::maps::world_map::ZoneMapData,
    mission_map: u32,
    query: crate::maps::world_map::Rect4f,
    pos: crate::maps::transform::GamePos,
) -> Option<[f32; 2]> {
    let rect = crate::maps::world_map::zone_placement(
        zone,
        mission_map,
        crate::maps::world_map::Rect4u::default(),
    )
    .rect;
    (rect.x0 < rect.x1 && rect.y0 < rect.y1).then(|| {
        let p = crate::maps::transform::game_to_world_map(rect, query, pos);
        [p.x, p.y]
    })
}

/// The party error whose text is "That district is full. Please select
/// another." (the party error text table, entry 39 =
/// string `0xa25`, coded `0xb25`: the unit GWToolbox tests).
pub const DISTRICT_FULL: u8 = 39;
/// [`DISTRICT_FULL`]'s text id (the table's entry 39).
pub const DISTRICT_FULL_TEXT: u32 = 0xa25;

/// GWToolbox's `retry_map_travel` (`TravelWindow.cpp` 202–270, off): the
/// last travel sent (`kTravel`, `T`: the order) is sent again when the
/// server answers that its district is full, until a map change or `/tp
/// stop`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TravelRetry<T> {
    pending: Option<T>,
}

impl<T> Default for TravelRetry<T> {
    fn default() -> Self {
        Self { pending: None }
    }
}

impl<T: Clone> TravelRetry<T> {
    /// `kTravel`: a travel went out.
    pub fn sent(&mut self, t: T) {
        self.pending = Some(t);
    }

    /// `kMapChange` or `/tp stop`.
    pub fn stop(&mut self) {
        self.pending = None;
    }

    /// `444 PartyError {code}` with the switch `on`: the travel to send
    /// again.
    #[must_use]
    pub fn on_party_error(&self, code: u8, on: bool) -> Option<T> {
        if on && code == DISTRICT_FULL {
            self.pending.clone()
        } else {
            None
        }
    }
}

/// `CmdTP` (`TravelWindow.cpp` 430–556) over `args` (the words after
/// `/tp`), the map the player is on, and the aliases. The Luxon / Kurzick
/// pick of Fort Aspenwood and the Jade Quarry follows a last word starting
/// `l` or `k`; without one GWToolbox asks the faction (`IsLuxon`), which
/// Eden does not read: Kurzick.
#[must_use]
pub fn tp(args: &[String], current_map: u32, aliases: &[Alias]) -> TpOrder {
    let (Some(first), Some(last)) = (args.first(), args.last()) else {
        return TpOrder::Refused(EdenText::TravelNoArgument);
    };
    let mut outpost_word = first.to_lowercase();
    let district_word = last.to_lowercase();
    match outpost_word.as_str() {
        "stop" => return TpOrder::Stop,
        "gh" => return TpOrder::GuildHall,
        "zv" => return TpOrder::Daily(crate::daily_quests::Kind::ZaishenVanquish),
        "zm" => return TpOrder::Daily(crate::daily_quests::Kind::ZaishenMission),
        "zb" => return TpOrder::Daily(crate::daily_quests::Kind::ZaishenBounty),
        "outpost" => return TpOrder::Nearest(Near::Player),
        "nick" | "nicholas" => return TpOrder::Nearest(Near::Nicholas),
        "quest" => return TpOrder::Nearest(Near::Quest),
        _ => {}
    }
    if outpost_word.len() > 2 && outpost_word.starts_with("fav") {
        let n = &outpost_word[3..];
        if n.is_empty() {
            return TpOrder::Favourite(0);
        }
        return match n.parse::<usize>() {
            Ok(n) if n > 0 => TpOrder::Favourite(n.saturating_sub(1)),
            _ => TpOrder::Refused(EdenText::TravelNoFavourite),
        };
    }
    // `argv[2..argc-1]` joined after the first word.
    for word in args.iter().skip(1).take(args.len().saturating_sub(2)) {
        outpost_word.push(' ');
        outpost_word.push_str(&word.to_lowercase());
    }
    let parsed_district = parse_district(&district_word);
    let (mut district, number) = parsed_district.unwrap_or((District::Current, 0));
    if parsed_district.is_some() && args.len() == 1 {
        return TpOrder::Travel {
            map: current_map,
            district,
            number,
        };
    }
    if parsed_district.is_none() && args.len() > 1 {
        outpost_word.push(' ');
        outpost_word.push_str(&district_word);
    }
    // `ParseOutpost`: a map id, else the first word as an alias, else the
    // name search (the host's, over the names it has).
    let pick = district_word.chars().next();
    let map = if let Ok(id) = outpost_word.parse::<u32>() {
        id
    } else {
        let compare = sanitise_for_search(&outpost_word);
        let word = compare.split(' ').next().unwrap_or("");
        let Some(alias) = aliases.iter().find(|a| a.alias == word) else {
            return TpOrder::Search {
                query: compare,
                typed: outpost_word,
                district,
                number,
                pick,
            };
        };
        if alias.district != District::Current {
            district = alias.district;
        }
        alias.map
    };
    TpOrder::Travel {
        map: pick_variant(map, pick),
        district,
        number,
    }
}

/// What `/tp` takes, for the chat's suggestions: the aliases, the
/// favourites (`destinations`), then the outposts of `areas` by name. Only
/// what [`tp`] and [`find_matching_map`] bring to that very map, and only
/// where the player can travel (`unlocked`). `names`: each map's shown name.
#[must_use]
pub fn values(
    names: &[(u32, String)],
    areas: &[SearchArea],
    aliases: &[Alias],
    destinations: &[Destination],
    unlocked: &dyn Fn(u32) -> bool,
) -> Vec<crate::qol::command_list::Value> {
    use crate::qol::command_list::Value;
    let read = |typed: &str| {
        let words: Vec<String> = typed.split_whitespace().map(str::to_owned).collect();
        tp(&words, 0, aliases)
    };
    let name_of = |map: u32| {
        names
            .iter()
            .find(|(m, _)| *m == map)
            .map_or("", |(_, name)| name)
    };
    let alias = |a: &Alias| match read(&a.alias) {
        TpOrder::Travel { map, .. } if map != 0 && unlocked(map) => {
            Some(Value::noted(a.alias.as_str(), name_of(map)))
        }
        _ => None,
    };
    let favourite = |(i, d): (usize, &Destination)| {
        unlocked(d.map).then(|| Value::noted(format!("fav{}", i.saturating_add(1)), name_of(d.map)))
    };
    let goes_to = |typed: &str, map: u32| match read(typed) {
        TpOrder::Search {
            query,
            district: District::Current,
            pick,
            ..
        } => find_matching_map(&query, areas).map(|m| pick_variant(m, pick)) == Some(map),
        _ => false,
    };
    let mut outposts: Vec<String> = areas
        .iter()
        .filter(|a| a.outpost && unlocked(a.map))
        .filter_map(|a| {
            [name_of(a.map), a.name.as_str()]
                .into_iter()
                .find(|typed| goes_to(typed, a.map))
                .map(str::to_owned)
        })
        .collect();
    outposts.sort_unstable();
    outposts.dedup();
    aliases
        .iter()
        .filter_map(alias)
        .chain(destinations.iter().enumerate().filter_map(favourite))
        .chain(outposts.into_iter().map(Value::new))
        .collect()
}

/// Where the player is, as the travel rules need it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Here {
    /// The map id.
    pub mission: u32,
    /// An outpost instance.
    pub outpost: bool,
    /// The current territory and language (the current territory,
    /// the mission language).
    pub district: (i32, u32),
}

impl Here {
    /// `IsAlreadyInOutpost(map, district)`: in that outpost, in that region
    /// and language (the district number is not known here: any counts).
    #[must_use]
    pub fn is_at(&self, mission: u32, district: District) -> bool {
        let (territory, language, _) = district.tuple(self.district);
        self.outpost && self.mission == mission && self.district == (territory, language)
    }
}

/// What one travel click sends: `CtoS 177 TravelMission`'s fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Travel {
    /// The destination map id.
    pub mission: u32,
    /// The territory (−2 international).
    pub territory: i32,
    /// The language.
    pub language: u32,
    /// The district number; 0 = any.
    pub district: u32,
}

/// Why a click sends nothing (GWToolbox logs an error and returns).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// No map yet (loading, or the pregame).
    NoMap,
    /// Not an outpost, and no unlocked outpost near it.
    NoOutpost,
    /// "Your character does not have that map unlocked".
    Locked,
    /// "You are already in the outpost".
    AlreadyThere,
}

/// GWToolbox's name of a map it has no name for.
const UNKNOWN_MAP: &str = "...";

impl Refusal {
    /// The error GWToolbox writes for the refusal, as an unterminated chat
    /// body in `language`: `name` is the asked map's name string, which the
    /// line carries coded, so the chat shows it in the client's language.
    /// `None` for [`Refusal::NoMap`], which GWToolbox refuses silently.
    #[must_use]
    pub fn line(self, name: Option<u32>, language: Language) -> Option<Vec<u16>> {
        let text = match self {
            Self::NoMap => return None,
            Self::NoOutpost => EdenText::TravelRefusedNear,
            Self::Locked if name.is_none() => EdenText::TravelRefusedLockedMap,
            Self::Locked => EdenText::TravelRefusedLocked,
            Self::AlreadyThere => EdenText::TravelRefusedHere,
        };
        let text = template(text, language);
        let (Some((before, after)), Some(name)) = (text.split_once("{}"), name) else {
            return literal_body(&text.replace("{}", UNKNOWN_MAP));
        };
        let mut units = literal_body(before)?;
        units.push(eden_text::CONCAT_CODED);
        units.extend(eden_text::encode_u32(name));
        if !after.is_empty() {
            units.push(eden_text::CONCAT_CODED);
            units.extend(literal_body(after)?);
        }
        Some(units)
    }
}

/// `TravelWindow::Travel(map, district)`: the order a click sends, or why
/// it sends none. A map that is not a valid outpost travels to its nearest
/// unlocked outpost (`GetNearestOutpost`).
///
/// # Errors
///
/// The [`Refusal`] for a click that sends nothing.
pub fn travel(
    here: Option<Here>,
    outposts: &Outposts<'_>,
    map: u32,
    district: District,
) -> Result<Travel, Refusal> {
    let here = here.ok_or(Refusal::NoMap)?;
    let map = if outposts.is_valid(map) {
        map
    } else {
        outposts.nearest(map).ok_or(Refusal::NoOutpost)?
    };
    if !(outposts.unlocked)(map) {
        return Err(Refusal::Locked);
    }
    if here.is_at(map, district) {
        return Err(Refusal::AlreadyThere);
    }
    let (territory, language, number) = district.tuple(here.district);
    Ok(Travel {
        mission: map,
        territory,
        language,
        district: number,
    })
}

/// [`travel`] with GWToolbox's explicit district number
/// (`Travel(map, district, district_number)`: a user destination's, a
/// `/tp` district suffix's).
///
/// # Errors
///
/// As [`travel`].
pub fn travel_to(
    here: Option<Here>,
    outposts: &Outposts<'_>,
    map: u32,
    district: District,
    number: u32,
) -> Result<Travel, Refusal> {
    travel(here, outposts, map, district).map(|t| Travel {
        district: number,
        ..t
    })
}

/// The "Travel To..." search (`ImGui::MyCombo`, `ImGuiAddons.cpp` 510–528:
/// the typed word against each name's start, case-insensitive): the maps
/// whose names start with `typed`, in list order, at most `limit`. The
/// first is the one GWToolbox's combo picks. Nothing for an empty word.
#[must_use]
pub fn prefix_matches<'a>(
    names: impl IntoIterator<Item = (u32, &'a [char])>,
    typed: &[char],
    limit: usize,
) -> Vec<u32> {
    if typed.is_empty() {
        return Vec::new();
    }
    let lower = |c: char| c.to_lowercase().next().unwrap_or(c);
    names
        .into_iter()
        .filter(|(_, name)| {
            name.len() >= typed.len() && name.iter().zip(typed).all(|(&a, &b)| lower(a) == lower(b))
        })
        .map(|(m, _)| m)
        .take(limit)
        .collect()
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod retail;
