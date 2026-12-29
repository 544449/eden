//! GWToolbox's Party Search window's rules
//! (`Windows/PartySearchWindow.cpp`, `.h`, `origin/dev` `090f4ef59`), apart
//! from the window: the district's listings (`StoC 478`–`482`, the client's
//! search table) keyed by leader, the type filter, and each row's columns.
//!
//! | GWToolbox | Here |
//! |---|---|
//! | `OnRegionPartyUpdated` (372–406, 471–476): after `478`/`480`/`481`/`482` the region party `id` (re)built from the client's table, keyed by its leader, or dropped | [`PartySearch::apply`] |
//! | `TBParty::FromRegionParty` (179–202): the map, region and language of the listing are the player's map and region, its own district and language | [`Listing`], [`Row`] |
//! | `display_party_types` (`.h` 105): Trade hidden | [`DEFAULT_SHOWN`] |
//! | `party_types` (120–127) | [`SearchType`] |
//! | `DistrictAbbr` (129–160) | [`district_abbr`] |
//! | `Draw` (688–739): the leader button "W/A Name", "n/max" (yellow at the cap), "AE - 1" (yellow unless the player's district), "\[Hard Mode\] \[Type\] message" | [`PartySearch::rows`], [`leader_label`] |
//!
//! **Not built:** the websocket feed and its Alerts window: GWToolbox never
//! opens the socket (`maintain_socket = false`, 503), and Eden never dials out.
//! The footer's "Powered by" link opens a browser: refused.
//!
//! **Deviations:** a listing whose leader changed drops the old leader's key
//! (GWToolbox keeps it, 471–475, pointing at the same entry); a type past the
//! six is not shown (GWToolbox reads past its array); the rows are in leader
//! order (GWToolbox's `unordered_map` order).
//!
//! Nothing here sends: a leader click opens a whisper to that name in the
//! chat (`kOpenWhisper`), with nothing sent.
//!
//! Source: behaviour transcribed from GWToolbox++ (MIT) and GWCA. The
//! region and language numbers are the client's (`login_motd::LOCATION_TOKENS`:
//! `Loc*` = `0x10000 << territory`, `Lang*` = `1 << language`; International is
//! territory -2, `guild_window::territory_name`); GWCA names are labels.

use std::collections::BTreeMap;

use crate::ui_strings::WireText;

#[cfg(test)]
mod tests;

/// `party_types`: `search_type`'s six values.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SearchType {
    /// 0.
    Hunting,
    /// 1.
    Mission,
    /// 2.
    Quest,
    /// 3.
    Trade,
    /// 4.
    Guild,
    /// 5: a local party ([`local_listings`]).
    Local,
}

impl SearchType {
    /// The six, in `party_types` order.
    pub const ALL: [Self; 6] = [
        Self::Hunting,
        Self::Mission,
        Self::Quest,
        Self::Trade,
        Self::Guild,
        Self::Local,
    ];

    /// `search_type`'s value as a type; `None` past the six.
    #[must_use]
    pub fn of(value: u8) -> Option<Self> {
        Self::ALL.get(usize::from(value)).copied()
    }

    /// Its index.
    #[must_use]
    pub const fn index(self) -> usize {
        self as usize
    }
}

/// `display_party_types`' defaults: every type but Trade.
pub const DEFAULT_SHOWN: [bool; 6] = [true, true, true, false, true, true];

/// [`DEFAULT_SHOWN`] as the saved mask (bit `i`
/// the type `i`, `EdenPref::PartySearchShown`).
pub const SHOWN_DEFAULT: u32 = 0b11_0111;
/// Every type shown.
pub const SHOWN_ALL: u32 = 0b11_1111;

/// `mask`'s types (bit `i` the type `i`).
#[must_use]
pub fn shown_of(mask: u32) -> [bool; 6] {
    std::array::from_fn(|i| mask >> i & 1 != 0)
}

/// `shown` as the saved mask.
#[must_use]
pub fn mask_of(shown: &[bool; 6]) -> u32 {
    shown
        .iter()
        .enumerate()
        .filter(|&(_, &on)| on)
        .fold(0, |m, (i, _)| m | 1 << i)
}

/// The client's territories (`DistrictAbbr`; GWCA `ServerRegion`).
mod region {
    pub(super) const INTERNATIONAL: i32 = -2;
    pub(super) const AMERICA: i32 = 0;
    pub(super) const KOREA: i32 = 1;
    pub(super) const CHINA: i32 = 3;
    pub(super) const JAPAN: i32 = 4;
}

/// The client's languages (`DistrictAbbr`; GWCA `Language`).
mod language {
    pub(super) const FRENCH: u8 = 2;
    pub(super) const GERMAN: u8 = 3;
    pub(super) const ITALIAN: u8 = 4;
    pub(super) const SPANISH: u8 = 5;
    pub(super) const POLISH: u8 = 9;
    pub(super) const RUSSIAN: u8 = 10;
}

/// `DistrictAbbr(region, language)`: the region's, else (Europe and the
/// rest) the language's.
#[must_use]
pub const fn district_abbr(region: i32, language: u8) -> &'static str {
    match region {
        region::INTERNATIONAL => "INT",
        region::AMERICA => "AE",
        region::KOREA => "KR",
        region::CHINA => "CN",
        region::JAPAN => "JP",
        _ => match language {
            language::FRENCH => "FR",
            language::GERMAN => "DE",
            language::ITALIAN => "IT",
            language::SPANISH => "ES",
            language::POLISH => "PL",
            language::RUSSIAN => "RU",
            _ => "EN",
        },
    }
}

/// One listing (`GW::PartySearch` as `FromRegionParty` copies it).
#[derive(Clone, PartialEq, Eq)]
pub struct Listing {
    /// The search table's index.
    pub id: u16,
    /// The leader's name, wire units.
    pub leader: Vec<u16>,
    /// The listing's text, wire units.
    pub message: Vec<u16>,
    /// Players and heroes.
    pub party_size: u8,
    /// Heroes.
    pub hero_count: u8,
    /// `search_type` (the search mode).
    pub search_type: u8,
    /// Hard mode.
    pub hard_mode: bool,
    /// The listing's district number.
    pub district: u16,
    /// The listing's `Language`.
    pub language: u8,
    /// The leader's primary and secondary `Profession`.
    pub professions: [u8; 2],
    /// The leader's level.
    pub level: u8,
    /// The listing's timestamp word (the client's window sorts by it).
    pub timestamp: u32,
}

/// Names and texts stay out of the logs.
impl std::fmt::Debug for Listing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Listing")
            .field("id", &self.id)
            .field("party_size", &self.party_size)
            .field("search_type", &self.search_type)
            .finish_non_exhaustive()
    }
}

/// One search-table message (`StoC 476`–`482`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SearchUpdate {
    /// `478 SearchPartyAdd`: a listing added or replaced.
    Add(Listing),
    /// `480 SearchPartyRemove`.
    Remove {
        /// The index.
        id: u16,
    },
    /// `481 SearchPartyUpdateCount`.
    Count {
        /// The index.
        id: u16,
        /// Players and heroes.
        party_size: u8,
        /// Heroes.
        hero_count: u8,
    },
    /// `482 SearchPartyUpdateMode`.
    Mode {
        /// The index.
        id: u16,
        /// `search_type`.
        search_type: u8,
        /// Hard mode.
        hard_mode: bool,
    },
    /// `479 SearchPartyClient`: the player's own listing (GWToolbox's window
    /// does not use it).
    Own {
        /// The index; 0 for none.
        id: u16,
    },
    /// `476 SearchInvitationAdd` / `477 SearchInvitationRemove` (GWToolbox's
    /// window does not use them).
    Invitation {
        /// The inviting listing.
        from: u16,
        /// The invited listing.
        to: u16,
        /// `476`, else `477`.
        added: bool,
    },
}

/// Where the player is: what the rows compare against
/// (`GW::Map::GetRegion`, `GetLanguage`, `GetDistrict`) and the map's party
/// cap (`AreaInfo::max_party_size`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Here {
    /// The current territory.
    pub region: i32,
    /// The instance's language.
    pub language: u8,
    /// The instance's district number.
    pub district: u16,
    /// The map's party size; 0 unknown.
    pub max_party_size: u32,
}

/// One drawn row.
#[derive(Clone, PartialEq, Eq)]
pub struct Row {
    /// The leader's name (the whisper's).
    pub leader: Vec<u16>,
    /// The leader's professions.
    pub professions: [u8; 2],
    /// "n/max".
    pub size: String,
    /// The party is not full (white), else yellow.
    pub size_open: bool,
    /// "AE - 1".
    pub district: String,
    /// The player's own district (white), else yellow.
    pub district_here: bool,
    /// The listing's type.
    pub search_type: SearchType,
    /// Hard mode.
    pub hard_mode: bool,
    /// The listing's text, wire units.
    pub message: Vec<u16>,
}

/// Names and texts stay out of the logs.
impl std::fmt::Debug for Row {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Row")
            .field("size", &self.size)
            .field("district", &self.district)
            .field("search_type", &self.search_type)
            .finish_non_exhaustive()
    }
}

/// `party_advertisements`: the listings by leader.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct PartySearch {
    by_leader: BTreeMap<Vec<u16>, Listing>,
    /// The map's players in a party and the local parties
    /// (`FromPlayerInMap`, `FromLocalParty`), by leader.
    local: BTreeMap<Vec<u16>, Listing>,
}

/// The leaders' names stay out of the logs.
impl std::fmt::Debug for PartySearch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PartySearch")
            .field("listings", &self.by_leader.len())
            .field("local", &self.local.len())
            .finish()
    }
}

/// `TBParty::search_type`'s default (`PartySearchWindow.h` 67): "Local".
pub const LOCAL_TYPE: u8 = 5;

/// A local party as `FromLocalParty` reads it (`PartySearchWindow.cpp`
/// 229–257): its leader (`players[0]`), the leader's professions, its
/// players and its heroes plus henchmen.
#[derive(Clone, PartialEq, Eq)]
pub struct LocalParty {
    /// The leader's name, wire units.
    pub leader: Vec<u16>,
    /// The leader's primary and secondary.
    pub professions: [u8; 2],
    /// `players.size`.
    pub players: u8,
    /// `heroes.size + henchmen.size`.
    pub heroes: u8,
}

/// A player of the map as `FromPlayerInMap` reads it (203–227): its name,
/// professions and party size (`StoC 176`; the client's consider colour tests
/// it `> 1` for the outpost's party colour).
#[derive(Clone, PartialEq, Eq)]
pub struct MapPlayer {
    /// The name, wire units.
    pub name: Vec<u16>,
    /// The primary and secondary.
    pub professions: [u8; 2],
    /// The party size.
    pub party_size: u8,
}

/// Names stay out of the logs.
impl std::fmt::Debug for LocalParty {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LocalParty")
            .field("players", &self.players)
            .field("heroes", &self.heroes)
            .finish_non_exhaustive()
    }
}

/// Names stay out of the logs.
impl std::fmt::Debug for MapPlayer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MapPlayer")
            .field("party_size", &self.party_size)
            .finish_non_exhaustive()
    }
}

/// `FillParties`' local half (`PartySearchWindow.cpp` 309–334): first every
/// map player in a party of two or more (`FromPlayerInMap`), then every
/// local party (`FromLocalParty`), a later one replacing an earlier one of
/// the same leader; each a "Local" listing in the player's own district,
/// without a message or hard mode (GWToolbox's "TODO: Can we find out if
/// the party is HM?").
#[must_use]
pub fn local_listings(players: &[MapPlayer], parties: &[LocalParty], here: Here) -> Vec<Listing> {
    let listing = |leader: &[u16], professions, party_size, hero_count| Listing {
        id: u16::MAX,
        leader: leader.to_vec(),
        message: Vec::new(),
        party_size,
        hero_count,
        search_type: LOCAL_TYPE,
        hard_mode: false,
        district: here.district,
        language: here.language,
        professions,
        level: 0,
        timestamp: 0,
    };
    let mut by_leader: BTreeMap<Vec<u16>, Listing> = BTreeMap::new();
    for p in players
        .iter()
        .filter(|p| p.party_size >= 2 && !p.name.is_empty())
    {
        by_leader.insert(
            p.name.clone(),
            listing(&p.name, p.professions, p.party_size, 0),
        );
    }
    for p in parties.iter().filter(|p| !p.leader.is_empty()) {
        let size = p.players.saturating_add(p.heroes);
        by_leader.insert(
            p.leader.clone(),
            listing(&p.leader, p.professions, size, p.heroes),
        );
    }
    by_leader.into_values().collect()
}

impl PartySearch {
    /// No listing.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.by_leader.is_empty()
    }

    /// The server's listings (`party_search`, the table
    /// GWToolbox's Party Broadcast collects), local ones left out.
    pub fn listings(&self) -> impl Iterator<Item = &Listing> {
        self.by_leader.values()
    }

    /// A new instance: the table goes (`ClearParties`).
    pub fn clear(&mut self) {
        self.by_leader.clear();
        self.local.clear();
    }

    /// The local listings ([`local_listings`]) now; `true` when
    /// they changed.
    pub fn set_local(&mut self, listings: Vec<Listing>) -> bool {
        let local: BTreeMap<Vec<u16>, Listing> = listings
            .into_iter()
            .map(|l| (l.leader.clone(), l))
            .collect();
        if local == self.local {
            return false;
        }
        self.local = local;
        true
    }

    fn key_of(&self, id: u16) -> Option<Vec<u16>> {
        self.by_leader
            .iter()
            .find(|(_, l)| l.id == id)
            .map(|(k, _)| k.clone())
    }

    /// `OnRegionPartyUpdated` for one message. `true` when a listing
    /// changed.
    pub fn apply(&mut self, update: SearchUpdate) -> bool {
        match update {
            SearchUpdate::Add(listing) => {
                if let Some(old) = self.key_of(listing.id) {
                    self.by_leader.remove(&old);
                }
                self.by_leader.insert(listing.leader.clone(), listing);
                true
            }
            SearchUpdate::Remove { id } => self
                .key_of(id)
                .is_some_and(|k| self.by_leader.remove(&k).is_some()),
            SearchUpdate::Count {
                id,
                party_size,
                hero_count,
            } => self.edit(id, |l| {
                l.party_size = party_size;
                l.hero_count = hero_count;
            }),
            SearchUpdate::Mode {
                id,
                search_type,
                hard_mode,
            } => self.edit(id, |l| {
                l.search_type = search_type;
                l.hard_mode = hard_mode;
            }),
            SearchUpdate::Own { .. } | SearchUpdate::Invitation { .. } => false,
        }
    }

    fn edit(&mut self, id: u16, f: impl FnOnce(&mut Listing)) -> bool {
        self.by_leader
            .values_mut()
            .find(|l| l.id == id)
            .map(f)
            .is_some()
    }

    /// `Draw`'s rows: each listing whose type is shown, with its columns
    /// against `here`.
    #[must_use]
    /// A district listing wins over a local one of the same
    /// leader (`FillParties` takes the search table last).
    pub fn rows(&self, shown: &[bool; 6], here: Here) -> Vec<Row> {
        let mut all: BTreeMap<&Vec<u16>, &Listing> = self.local.iter().collect();
        all.extend(self.by_leader.iter());
        all.into_values()
            .filter_map(|l| {
                let search_type = SearchType::of(l.search_type)?;
                let on = shown.get(search_type.index()).copied().unwrap_or(false);
                on.then(|| Row {
                    leader: l.leader.clone(),
                    professions: l.professions,
                    size: format!("{}/{}", l.party_size, here.max_party_size),
                    size_open: u32::from(l.party_size) < here.max_party_size,
                    district: format!(
                        "{} - {}",
                        district_abbr(here.region, l.language),
                        l.district
                    ),
                    // `map_id` is always the player's map for a district
                    // listing.
                    district_here: l.language == here.language && l.district == here.district,
                    search_type,
                    hard_mode: l.hard_mode,
                    message: l.message.clone(),
                })
            })
            .collect()
    }
}

/// String `8` with `7` the text: its opening and end (`crate::qol::lines`).
const LITERAL_OPEN: [u16; 2] = [0x108, 0x107];

fn literal(out: &mut Vec<u16>, text: &[u16]) {
    out.extend_from_slice(&LITERAL_OPEN);
    out.extend_from_slice(text);
    out.push(eden_text::TERM_INTERMEDIATE);
}

/// The leader button's label, `"%s/%s %s"` or `"%s %s"` (`Draw` 702–712):
/// the professions' abbreviation strings (`GetProfessionAcronym`, the
/// client's string ids `abbreviations`), then the name, as one coded string
/// (`CONCAT_CODED` between the pieces). `secondary` is `None` for no second
/// profession. `None` when the name does not validate.
#[must_use]
pub fn leader_label(primary: u32, secondary: Option<u32>, name: &[u16]) -> Option<WireText> {
    let mut units = eden_text::encode_u32(primary);
    if let Some(secondary) = secondary {
        units.push(eden_text::CONCAT_CODED);
        literal(&mut units, &[u16::from(b'/')]);
        units.push(eden_text::CONCAT_CODED);
        units.extend(eden_text::encode_u32(secondary));
    }
    units.push(eden_text::CONCAT_CODED);
    let mut spaced = vec![u16::from(b' ')];
    spaced.extend_from_slice(name);
    literal(&mut units, &spaced);
    let mut terminated = units.clone();
    terminated.push(eden_text::TERM_FINAL);
    crate::chat::line::valid(&terminated).then(|| WireText::from_wire(terminated))
}

/// `text` as one literal coded string (a row's size, district or
/// description); `None` when it does not validate.
#[must_use]
pub fn literal_text(text: &str) -> Option<WireText> {
    let units: Vec<u16> = text.encode_utf16().collect();
    let mut out = Vec::new();
    literal(&mut out, &units);
    out.push(eden_text::TERM_FINAL);
    crate::chat::line::valid(&out).then(|| WireText::from_wire(out))
}

/// The description column, `"[Hard Mode] [%s] %s"` or `"[%s] %s"` (`Draw`
/// 738): `hard_mode` and `kind` are the localised words.
#[must_use]
pub fn description(hard_mode: Option<&str>, kind: &str, message: &[u16]) -> String {
    let message = String::from_utf16_lossy(message);
    match hard_mode {
        Some(hm) => format!("[{hm}] [{kind}] {message}"),
        None => format!("[{kind}] {message}"),
    }
}
