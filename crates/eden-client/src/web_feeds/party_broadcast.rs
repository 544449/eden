//! GWToolbox's Party Broadcast (`Modules/PartyBroadcastModule.cpp`,
//! `upstream/dev` `e49e6ad6f`): the district's party-search listings,
//! uploaded to `wss://party.gwtoolbox.com` while the player stands in an
//! outpost. Sans-IO: the caller hands in a [`Snapshot`] of the outpost and
//! sends what [`Broadcaster::poll`] returns.
//!
//! **What goes up** (`collect_party_searches`, 159–217): every listing of
//! the client's party-search table (leader name, message, size, heroes,
//! type, hard mode, district, language, professions, level), then every
//! player of the map in a party of more than one, within compass range,
//! without a listing of their own (`0xf00 | player_number`, the player's
//! name, size, professions, level, the player's own district and language).
//! Nothing is uploaded outside an outpost.
//!
//! **When** (`Update`, 325–343; `Initialize`, 358–378): 250 ms after the map
//! loads, a party-search entry is created, updated, removed or renumbered,
//! or a player's party size changes, the listings are collected. With none,
//! the socket is closed. With a new district (or after a reconnect), the
//! whole list goes as `client_parties`; otherwise only the changed entries
//! and removals (`r: 1`) as `updated_parties` (220–310).
//!
//! **Switch**: `ToolboxSettings::send_anonymous_gameplay_info`, **on** by
//! default in GWToolbox (`ToolboxSettings.h` 51) and therefore here
//! ([`super::GAMEPLAY_INFO_DEFAULT`]).
//!
//! **Deviation**: GWToolbox compares entries with `memcmp` over a struct
//! holding two `std::string`s (273), so an entry whose strings live on the heap
//! compares unequal every time and is resent. Eden compares by value and sends
//! an entry only when it changed.
//!
//! Source: behaviour and wire format transcribed from GWToolbox++
//! (MIT).

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::time::{Duration, Instant};

use super::json_string;
use crate::qol::party_search::{Listing, MapPlayer};

#[cfg(test)]
mod tests;

/// `party_ws.SetUrl` (138).
pub const PARTY_URL: &str = "wss://party.gwtoolbox.com";
/// The `X-Bot-Version` header GWToolbox sends (146).
pub const BOT_VERSION: &str = "101";
/// `TIMER_DIFF(need_to_send_party_searches) > 250` (340).
pub const DEBOUNCE: Duration = Duration::from_millis(250);
/// A map player's party id: `0xf00 | player_number` (204).
pub const PLAYER_PARTY_ID: u32 = 0xf00;
/// The level GWToolbox leaves out of an entry (`p.level != 20`, 112).
pub const DEFAULT_LEVEL: u8 = 20;

/// One entry (`PartySearchAdvertisement`, 76–89).
#[derive(Clone, PartialEq, Eq)]
pub struct Advertisement {
    /// The listing's id, or [`PLAYER_PARTY_ID`] `|` the player number.
    pub party_id: u32,
    /// Players and heroes; 0 means "remove".
    pub party_size: u8,
    /// Heroes.
    pub hero_count: u8,
    /// 0 hunting, 1 mission, 2 quest, 3 trade, 4 guild.
    pub search_type: u8,
    /// Hard mode (0 / 1).
    pub hardmode: u8,
    /// District number.
    pub district_number: u16,
    /// District language.
    pub language: u8,
    /// Primary profession.
    pub primary: u8,
    /// Secondary profession.
    pub secondary: u8,
    /// Level.
    pub level: u8,
    /// The listing's text.
    pub message: String,
    /// The leader's or player's name.
    pub sender: String,
}

/// Names and texts stay out of the logs.
impl std::fmt::Debug for Advertisement {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Advertisement")
            .field("party_id", &self.party_id)
            .field("party_size", &self.party_size)
            .field("search_type", &self.search_type)
            .finish_non_exhaustive()
    }
}

impl Advertisement {
    /// A listing of the search table (170–189). `level` is the listing's
    /// level (`search->level`; Eden's [`Listing`] does not decode it yet).
    #[must_use]
    pub fn from_listing(listing: &Listing, level: u8) -> Self {
        Self {
            party_id: u32::from(listing.id),
            party_size: listing.party_size,
            hero_count: listing.hero_count,
            search_type: listing.search_type,
            hardmode: u8::from(listing.hard_mode),
            district_number: listing.district,
            language: listing.language,
            primary: listing.professions[0],
            secondary: listing.professions[1],
            level,
            sender: String::from_utf16_lossy(&listing.leader),
            message: String::from_utf16_lossy(&listing.message),
        }
    }
}

/// A map player with a party (192–213); the caller keeps only players whose
/// agent is a living agent in range (197).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartyPlayer {
    /// The player.
    pub player: MapPlayer,
    /// `player_number`.
    pub player_number: u16,
    /// The agent's level.
    pub level: u8,
}

/// Where the player is (`MapDistrictInfo`, 64–74).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct District {
    /// `GetMapID`.
    pub map_id: u32,
    /// `GetRegion`.
    pub region: i32,
    /// `GetLanguage`.
    pub language: u8,
    /// `GetDistrict`.
    pub district: u16,
}

/// The outpost as the caller sees it this frame.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Snapshot {
    /// Where the player is.
    pub district: District,
    /// The search table's listings.
    pub listings: Vec<Advertisement>,
    /// The map's players with a party.
    pub players: Vec<PartyPlayer>,
}

impl Snapshot {
    /// `collect_party_searches` (159–217): the listings, then each party
    /// player without a listing of their own.
    #[must_use]
    pub fn collect(&self) -> Vec<Advertisement> {
        let mut ads = self.listings.clone();
        for p in &self.players {
            if p.player.party_size <= 1 || p.player.name.is_empty() {
                continue;
            }
            let sender = String::from_utf16_lossy(&p.player.name);
            if ads.iter().any(|a| a.sender == sender) {
                continue;
            }
            ads.push(Advertisement {
                party_id: PLAYER_PARTY_ID | u32::from(p.player_number),
                party_size: p.player.party_size,
                hero_count: 0,
                search_type: 0,
                hardmode: 0,
                district_number: self.district.district,
                language: self.district.language,
                primary: p.player.professions[0],
                secondary: p.player.professions[1],
                level: p.level,
                message: String::new(),
                sender,
            });
        }
        ads
    }
}

/// What the caller does after [`Broadcaster::poll`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// Nothing.
    Idle,
    /// Send this text (connecting first if needed).
    Send(String),
    /// Close the socket: nothing to broadcast.
    Disconnect,
}

/// The broadcast's state: what the server has been told.
#[derive(Clone, Debug, Default)]
pub struct Broadcaster {
    server_parties: BTreeMap<u32, Advertisement>,
    last_sent: Option<District>,
    need_to_send: Option<Instant>,
}

impl Broadcaster {
    /// A fresh state; the first poll after [`DEBOUNCE`] collects
    /// (`Initialize`, 365).
    #[must_use]
    pub fn new(now: Instant) -> Self {
        Self {
            need_to_send: Some(now),
            ..Self::default()
        }
    }

    /// A watched UI message arrived (`OnUIMessage`, 319–322).
    pub fn changed(&mut self, now: Instant) {
        self.need_to_send = Some(now);
    }

    /// The socket closed (`on_websocket_closed`, 127–134): the server knows
    /// nothing; resend all after the debounce.
    pub fn closed(&mut self, now: Instant) {
        self.server_parties.clear();
        self.last_sent = None;
        self.need_to_send = Some(now);
    }

    /// One `Update` with the switch on in an outpost (340–342). `snapshot`
    /// is `None` while the map is not loaded (the send is held).
    pub fn poll(&mut self, now: Instant, snapshot: Option<&Snapshot>) -> Action {
        let Some(since) = self.need_to_send else {
            return Action::Idle;
        };
        if now.saturating_duration_since(since) <= DEBOUNCE {
            return Action::Idle;
        }
        let Some(snapshot) = snapshot else {
            return Action::Idle;
        };
        self.need_to_send = None;
        let parties = snapshot.collect();
        if parties.is_empty() {
            return Action::Disconnect;
        }
        if self.last_sent != Some(snapshot.district) {
            self.server_parties = parties.iter().map(|p| (p.party_id, p.clone())).collect();
            self.last_sent = Some(snapshot.district);
            return Action::Send(payload("client_parties", snapshot.district, &parties));
        }
        let mut to_send: Vec<Advertisement> = parties
            .iter()
            .filter(|p| self.server_parties.get(&p.party_id) != Some(*p))
            .cloned()
            .collect();
        for sent in self.server_parties.values() {
            if sent.party_size != 0 && !parties.iter().any(|p| p.party_id == sent.party_id) {
                to_send.push(Advertisement {
                    party_size: 0,
                    ..sent.clone()
                });
            }
        }
        if to_send.is_empty() {
            return Action::Idle;
        }
        for p in &to_send {
            self.server_parties.insert(p.party_id, p.clone());
        }
        Action::Send(payload("updated_parties", snapshot.district, &to_send))
    }
}

/// `get_api_key` (116–125): `gwtoolbox-<version>-<size>`, the version
/// lower-cased and the size rounded up to a multiple of 16
/// (`Updater::GetCurrentVersionInfo`, `Updater.cpp` 315–330). Eden sends this
/// form with its own version and executable size.
#[must_use]
pub fn api_key(version: &str, size: u64) -> String {
    format!(
        "gwtoolbox-{}-{}",
        version.to_lowercase(),
        size.div_ceil(16).saturating_mul(16)
    )
}

/// The upgrade headers (`SetHeadersFactory`, 141–149) besides `User-Agent`
/// (the client's own): `X-Api-Key` and `X-Bot-Version`. GWToolbox also
/// sends `X-Account-Uuid`; Eden never sends it.
#[must_use]
pub fn headers(api_key: &str) -> Vec<(String, String)> {
    vec![
        ("X-Api-Key".to_owned(), api_key.to_owned()),
        ("X-Bot-Version".to_owned(), BOT_VERSION.to_owned()),
    ]
}

/// `PartiesPayload` as glaze writes it (48–53; members in order, empty
/// optionals left out).
fn payload(kind: &str, district: District, parties: &[Advertisement]) -> String {
    let entries: Vec<String> = parties.iter().map(entry).collect();
    format!(
        "{{\"type\":{},\"map_id\":{},\"district_region\":{},\"parties\":[{}]}}",
        json_string(kind),
        district.map_id,
        district.region,
        entries.join(",")
    )
}

/// `ToJson` (95–114).
fn entry(p: &Advertisement) -> String {
    let mut out = format!("{{\"i\":{}", p.party_id);
    if p.party_size == 0 {
        out.push_str(",\"r\":1}");
        return out;
    }
    push_num(&mut out, "t", p.search_type.into(), true);
    push_num(&mut out, "p", p.primary.into(), true);
    let _ = write!(out, ",\"s\":{}", json_string(&p.sender));
    push_num(&mut out, "ps", p.party_size.into(), p.party_size > 1);
    push_num(&mut out, "hc", p.hero_count.into(), p.hero_count != 0);
    push_num(&mut out, "hm", p.hardmode.into(), p.hardmode != 0);
    push_num(&mut out, "dl", p.language.into(), p.language != 0);
    push_num(&mut out, "sc", p.secondary.into(), p.secondary != 0);
    push_num(
        &mut out,
        "dn",
        p.district_number.into(),
        p.district_number != 0,
    );
    if !p.message.is_empty() {
        let _ = write!(out, ",\"ms\":{}", json_string(&p.message));
    }
    push_num(&mut out, "l", p.level.into(), p.level != DEFAULT_LEVEL);
    out.push('}');
    out
}

/// `,"key":value` when `keep` (an empty `std::optional` is left out).
fn push_num(out: &mut String, key: &str, value: u32, keep: bool) {
    if keep {
        let _ = write!(out, ",\"{key}\":{value}");
    }
}
