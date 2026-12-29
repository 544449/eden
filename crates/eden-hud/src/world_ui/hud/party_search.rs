//! GWToolbox's Party Search window
//! (`eden_ui::game::party_search_window`) on the world UI: opened and closed
//! by its Options switch (`EdenPref::PartySearchWindow`, hidden by default),
//! fed by the link's party search table (`StoC 476`–`482`, the item
//! feed), its rows by `eden_client::qol::party_search`. A leader click opens
//! a whisper to that leader in the chat (`kOpenWhisper`): nothing is sent.
//!
//! The maps hand over where the player is each frame
//! (`eden_maps::maps_hud::MapsHud::party_search_here`, from the map view).
//!
//! Source: GWToolbox++ `Windows/PartySearchWindow.cpp` (`origin/dev`
//! `090f4ef59`, MIT). The shot's region and language are the client's
//! (`eden_client::login_motd::LOCATION_TOKENS`).

use eden_feeds::wire_release::release_all;
use std::collections::BTreeMap;

use eden_client::eden_text::{EdenText, template};
use eden_client::options::{EdenPref, PrefId};
use eden_client::party_listings::PartyListings;
use eden_client::qol::party_search::{
    self, DEFAULT_SHOWN, Here, Listing, LocalParty, MapPlayer, PartySearch, Row, SearchType,
    SearchUpdate,
};
use eden_client::ui_strings::{Language, StringKey, StringService, WireHandle};
use eden_client::web_feeds::lfg::LFG_SITE;
use eden_link::game::{CharacterMisc, ItemMessage, MiscMessage};
use eden_ui::game::party::PROFESSION_ABBREVIATIONS;
use eden_ui::game::party_search_window::{PartySearchAction, PartySearchWindow, RowView};
use eden_ui::game::{Notify, Tree};

use super::super::WorldUi;

/// The shot page.
pub(crate) const SHOT_PAGE: &str = "hud_party_search";

/// `GetProfessionAcronym`'s string for a profession past the table.
const UNKNOWN_ABBREVIATION: u32 = 1;

/// `party_types[t]`.
const fn type_text(t: SearchType) -> EdenText {
    match t {
        SearchType::Hunting => EdenText::PartySearchHunting,
        SearchType::Mission => EdenText::PartySearchMission,
        SearchType::Quest => EdenText::PartySearchQuest,
        SearchType::Trade => EdenText::PartySearchTrade,
        SearchType::Guild => EdenText::PartySearchGuild,
        SearchType::Local => EdenText::PartySearchLocal,
    }
}

/// The listings, the window and the clicks waiting for the frame.
pub(crate) struct PartySearchHost {
    search: PartySearch,
    /// The same messages by listing id, for the client's own Party Search
    /// window.
    listings: PartyListings,
    /// Moves on with every change of `listings`.
    revision: u32,
    /// `display_party_types`.
    shown: [bool; 6],
    /// The saved mask last read or written
    /// (`EdenPref::PartySearchShown`).
    synced: Option<u32>,
    /// The window and the language it was built in.
    window: Option<(PartySearchWindow, Language)>,
    /// The rows the window shows, for a leader click.
    rows: Vec<Row>,
    /// The rows' texts, released when they change.
    handles: Vec<WireHandle>,
    /// Where the player is, as last handed over.
    here: Option<Here>,
    /// The rows need building again.
    dirty: bool,
    /// Leaders clicked since the last frame.
    whispers: Vec<Vec<u16>>,
    /// The website footer was clicked since the last frame.
    open_site: bool,
    /// The shot page shows the window with its switch off.
    shot: bool,
    /// Each player's party size (`176`), by player id.
    sizes: BTreeMap<u16, u8>,
    /// When the local rows were last read from the map's
    /// players (a crowded outpost's walk; read again at most every
    /// [`LOCAL_EVERY`]).
    local_at: Option<std::time::Instant>,
}

/// How often the open window reads the local rows.
const LOCAL_EVERY: std::time::Duration = std::time::Duration::from_millis(250);

impl Default for PartySearchHost {
    fn default() -> Self {
        Self {
            search: PartySearch::default(),
            listings: PartyListings::default(),
            revision: 0,
            shown: DEFAULT_SHOWN,
            synced: None,
            window: None,
            rows: Vec::new(),
            handles: Vec::new(),
            here: None,
            dirty: true,
            whispers: Vec::new(),
            open_site: false,
            shot: false,
            sizes: BTreeMap::new(),
            local_at: None,
        }
    }
}

/// Names stay out of the logs.
impl std::fmt::Debug for PartySearchHost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PartySearchHost")
            .field("listings", &self.listings)
            .field("rows", &self.rows.len())
            .field("whispers", &self.whispers.len())
            .finish_non_exhaustive()
    }
}

impl PartySearchHost {
    /// The listings by id, for the client's own window.
    pub(in crate::world_ui) const fn listings(&self) -> &PartyListings {
        &self.listings
    }

    /// Moves on when [`Self::listings`] changed.
    pub(in crate::world_ui) const fn revision(&self) -> u32 {
        self.revision
    }

    /// One item-feed message: the search table's. Returns the chat line it
    /// writes (an invitation to the player's party); never logged.
    pub(crate) fn pump(&mut self, m: &ItemMessage) -> Option<Vec<u16>> {
        // `176 PartyInfo {player, size}`.
        if let ItemMessage::Service(CharacterMisc::PartyInfo { party, value }) = m {
            self.sizes.insert(*party, *value);
            // A size changed: the local rows are read again next frame.
            self.local_at = None;
            return None;
        }
        let ItemMessage::PartySearch(m) = m else {
            return None;
        };
        let update = match m {
            MiscMessage::SearchParty(p) => SearchUpdate::Add(Listing {
                id: p.id,
                leader: p.leader.0.clone(),
                message: p.message.0.clone(),
                party_size: p.party_size,
                hero_count: p.hero_count,
                search_type: p.mode,
                hard_mode: p.hard_mode != 0,
                district: p.district,
                language: p.language,
                professions: p.professions,
                level: p.level,
                timestamp: p.timestamp,
            }),
            &MiscMessage::SearchPartyRemove { id } => SearchUpdate::Remove { id },
            &MiscMessage::SearchPartyCount {
                id,
                party_size,
                hero_count,
            } => SearchUpdate::Count {
                id,
                party_size,
                hero_count,
            },
            &MiscMessage::SearchPartyMode {
                id,
                mode,
                hard_mode,
            } => SearchUpdate::Mode {
                id,
                search_type: mode,
                hard_mode: hard_mode != 0,
            },
            &MiscMessage::SearchPartyClient { id } => SearchUpdate::Own { id },
            &MiscMessage::SearchInvitation { from, to, added } => {
                SearchUpdate::Invitation { from, to, added }
            }
            _ => return None,
        };
        self.listings.apply(&update);
        self.revision = self.revision.wrapping_add(1);
        let line = self
            .listings
            .invited_by(&update)
            .and_then(super::super::party_list::invited_line);
        self.dirty |= self.search.apply(update);
        line
    }

    /// The search table's listings and each player's
    /// party size (`176`), for the Party Broadcast.
    pub(in crate::world_ui) fn broadcast_parts(
        &self,
    ) -> (impl Iterator<Item = &Listing>, &BTreeMap<u16, u8>) {
        (self.search.listings(), &self.sizes)
    }

    /// Something the local rows read changed (a party
    /// event): they are read again next frame.
    pub(crate) fn local_changed(&mut self) {
        self.local_at = None;
    }

    /// A new instance: the listings go (`ClearParties`).
    pub(crate) fn reset(&mut self) {
        self.search.clear();
        self.listings.clear();
        self.revision = self.revision.wrapping_add(1);
        self.sizes.clear();
        self.local_at = None;
        self.dirty = true;
    }

    /// A notify on the window: a filter change or a leader click; `true`
    /// when the window took it.
    pub(crate) fn on_notify(&mut self, notify: Notify) -> bool {
        let Some((window, _)) = self.window.as_ref() else {
            return false;
        };
        match window.on_notify(notify) {
            Some(PartySearchAction::Filter { index, shown }) => {
                if let Some(s) = self.shown.get_mut(index) {
                    *s = shown;
                }
                self.dirty = true;
                true
            }
            Some(PartySearchAction::Whisper { row }) => {
                if let Some(r) = self.rows.get(row) {
                    self.whispers.push(r.leader.clone());
                }
                true
            }
            Some(PartySearchAction::Site) => {
                self.open_site = true;
                true
            }
            None => false,
        }
    }

    /// The shot page asks for the window.
    pub(crate) fn open_shot(&mut self) {
        self.shot = true;
    }

    /// Any shot page: the shot window goes.
    pub(crate) fn close_shot(&mut self, tree: &mut Tree) {
        self.shot = false;
        if let Some((w, _)) = self.window.take() {
            w.close(tree);
        }
    }

    fn close(&mut self, tree: &mut Tree, service: &mut StringService) {
        if let Some((w, _)) = self.window.take() {
            w.close(tree);
        }
        self.rows.clear();
        self.whispers.clear();
        release_all(service, self.handles.drain(..));
        self.dirty = true;
    }

    /// The rows again: the texts submitted to the service, the window set.
    fn project(&mut self, tree: &mut Tree, service: &mut StringService) {
        let Some((window, language)) = self.window.as_mut() else {
            return;
        };
        let language = *language;
        release_all(service, self.handles.drain(..));
        // Every row; past `ROWS` the window's view scrolls.
        let rows = self.search.rows(&self.shown, self.here.unwrap_or_default());
        let word = |t: EdenText| template(t, language);
        let handles = &mut self.handles;
        let mut submit = |text: Option<eden_client::ui_strings::WireText>| {
            text.map_or(StringKey::Id(0), |w| {
                let h = service.submit_wire(w);
                handles.push(h);
                StringKey::Wire(h)
            })
        };
        let views: Vec<RowView> = rows
            .iter()
            .map(|r| {
                let abbr = |p: u8| {
                    PROFESSION_ABBREVIATIONS
                        .get(usize::from(p))
                        .copied()
                        .unwrap_or(UNKNOWN_ABBREVIATION)
                };
                let [primary, secondary] = r.professions;
                let secondary = (secondary != 0).then(|| abbr(secondary));
                let hard_mode = r.hard_mode.then(|| word(EdenText::PartySearchHardMode));
                let kind = word(type_text(r.search_type));
                let description = party_search::description(hard_mode, kind, &r.message);
                RowView {
                    leader: submit(party_search::leader_label(
                        abbr(primary),
                        secondary,
                        &r.leader,
                    )),
                    size: submit(party_search::literal_text(&r.size)),
                    size_open: r.size_open,
                    district: submit(party_search::literal_text(&r.district)),
                    district_here: r.district_here,
                    description: submit(party_search::literal_text(&description)),
                }
            })
            .collect();
        window.set_rows(tree, &views);
        self.rows = rows;
    }
}

impl super::HudHost {
    /// The name in player slot `slot`, wire units; never logged.
    pub(in crate::world_ui) fn player_name(&self, slot: u16) -> Option<&[u16]> {
        self.obfuscator.player_name(slot)
    }
}

/// The window in `language`: GWToolbox's words, every type's check box as
/// `shown` says.
fn open_window(tree: &mut Tree, language: Language, shown: [bool; 6]) -> PartySearchWindow {
    let word = |t: EdenText| template(t, language);
    PartySearchWindow::open(
        tree,
        word(EdenText::PartySearchTitle),
        SearchType::ALL.map(|t| word(type_text(t))),
        [
            word(EdenText::PartySearchLeader),
            word(EdenText::PartySearchSize),
            word(EdenText::PartySearchDistrict),
            word(EdenText::PartySearchDescription),
        ],
        shown,
        &word(EdenText::WebsiteFooter).replace("%str1%", LFG_SITE),
    )
}

impl WorldUi {
    /// `display_party_types` kept in the prefs
    /// (GWToolbox saves its boxes): the saved mask read first, a box the
    /// user changed in the window written back.
    fn party_search_types(&mut self) {
        let pref = PrefId::Eden(EdenPref::PartySearchShown);
        let saved = self.options.prefs().get(pref);
        let host = &mut self.hud.party_search;
        if host.synced != Some(saved) {
            host.shown = party_search::shown_of(saved);
            host.synced = Some(saved);
            host.dirty = true;
        }
        let now = party_search::mask_of(&host.shown);
        if now != saved {
            host.synced = Some(now);
            self.options.set_pref(pref, now);
        }
    }

    /// One frame of the Party Search window: open or closed by its switch
    /// (its close box turns the switch off), the rows built again when the
    /// listings, the filter or `here` changed, and the leader clicks since
    /// the last frame opened as whispers. `here` is the maps'.
    pub fn party_search_frame(
        &mut self,
        tree: &mut Tree,
        service: &mut StringService,
        here: Option<Here>,
    ) {
        self.party_list.set_here(here);
        let shown = self
            .options
            .prefs()
            .get(PrefId::Eden(EdenPref::PartySearchWindow))
            != 0;
        let max_party_size = self.party_host.map_party_size().unwrap_or(0);
        self.party_search_types();
        let host = &mut self.hud.party_search;
        if !shown && !host.shot {
            if host.window.is_some() {
                host.close(tree, service);
            }
            return;
        }
        if let Some(here) = here.map(|h| Here {
            max_party_size,
            ..h
        }) && host.here != Some(here)
        {
            host.here = Some(here);
            host.dirty = true;
        }
        let language = service.language();
        if host.window.as_ref().is_some_and(|&(_, l)| l != language) {
            host.close(tree, service);
        }
        if host.window.is_none() {
            host.window = Some((open_window(tree, language, host.shown), language));
            host.dirty = true;
        }
        if host
            .window
            .as_ref()
            .is_some_and(|(w, _)| w.take_closed(tree))
        {
            host.close(tree, service);
            host.shot = false;
            self.options
                .set_pref(PrefId::Eden(EdenPref::PartySearchWindow), 0);
            return;
        }
        // The local rows, from `176` and the party table (at most every
        // `LOCAL_EVERY`, not every frame).
        let due = self
            .hud
            .party_search
            .local_at
            .is_none_or(|at| at.elapsed() >= LOCAL_EVERY);
        if due {
            let local = self.party_search_local();
            let host = &mut self.hud.party_search;
            host.local_at = Some(std::time::Instant::now());
            host.dirty |= host.search.set_local(local);
        }
        let host = &mut self.hud.party_search;
        if std::mem::take(&mut host.dirty) {
            host.project(tree, service);
        }
        // `SendUIMessage(kOpenWhisper, leader)`: the chat's whisper, unsent.
        for leader in std::mem::take(&mut host.whispers) {
            tracing::info!("party search: whisper opened (nothing sent)");
            self.chat.start_whisper(tree, &leader);
        }
        if std::mem::take(&mut host.open_site) {
            self.web.open_link(LFG_SITE.to_owned());
        }
    }

    /// `FillParties`' local half: every player of the map with a
    /// `176` party size, named by the player table (`89`/`90`) and with an
    /// agent (`FromPlayerInMap` reads its living agent), and every party of
    /// the party table, led by its first player (`FromLocalParty`); their
    /// professions from the class records.
    fn party_search_local(&self) -> Vec<Listing> {
        let here = self.hud.party_search.here.unwrap_or_default();
        let name = |player: u32| {
            u16::try_from(player)
                .ok()
                .and_then(|slot| self.hud.obfuscator.player_name(slot))
                .map(<[u16]>::to_vec)
        };
        let professions = |player: u32| {
            self.party_host
                .agent_of(player)
                .and_then(|a| self.party_host.professions_of(a))
                .map_or([0, 0], |(p, s)| [p, s])
        };
        let players: Vec<MapPlayer> = self
            .hud
            .party_search
            .sizes
            .iter()
            .filter_map(|(&player, &party_size)| {
                let player = u32::from(player);
                self.party_host.agent_of(player)?;
                Some(MapPlayer {
                    name: name(player)?,
                    professions: professions(player),
                    party_size,
                })
            })
            .collect();
        let parties: Vec<LocalParty> = self
            .party_host
            .local_parties()
            .into_iter()
            .filter_map(|(leader, players, heroes)| {
                Some(LocalParty {
                    leader: name(leader)?,
                    professions: professions(leader),
                    players: u8::try_from(players).unwrap_or(u8::MAX),
                    heroes: u8::try_from(heroes).unwrap_or(u8::MAX),
                })
            })
            .collect();
        party_search::local_listings(&players, &parties, here)
    }

    /// The shot page's listings (invented leaders and texts, no player's):
    /// four in a German district 1 of an 8-player outpost, one of them
    /// Trade (hidden by default), one full, one in another district; then
    /// twelve Hunting listings, so the rows scroll.
    pub fn party_search_shot(&mut self, tree: &mut Tree, service: &mut StringService) {
        if !self.hud.party_search.shot {
            return;
        }
        let u = |s: &str| s.encode_utf16().collect::<Vec<u16>>();
        let host = &mut self.hud.party_search;
        host.search.clear();
        for (id, leader, kind, size, district, hard_mode, professions, text) in [
            (
                1,
                "Leader One",
                SearchType::Mission,
                5,
                1,
                true,
                [1, 7],
                "LF2M",
            ),
            (
                2,
                "Leader Two",
                SearchType::Hunting,
                8,
                1,
                false,
                [3, 0],
                "Vanquish",
            ),
            (
                3,
                "Leader Three",
                SearchType::Quest,
                2,
                3,
                false,
                [6, 4],
                "Quest run",
            ),
            (
                4,
                "Leader Four",
                SearchType::Trade,
                1,
                1,
                false,
                [2, 1],
                "WTS",
            ),
        ] {
            host.search.apply(SearchUpdate::Add(Listing {
                id,
                leader: u(leader),
                message: u(text),
                party_size: size,
                hero_count: 0,
                search_type: u8::try_from(kind.index()).unwrap_or(0),
                hard_mode,
                district,
                language: SHOT_LANGUAGE,
                professions,
                level: 20,
                timestamp: 0,
            }));
        }
        // Twelve more, so the rows scroll past the view.
        for id in 5..=SHOT_LISTINGS {
            host.search.apply(SearchUpdate::Add(Listing {
                id,
                leader: u(&format!("Leader {id}")),
                message: u("Farming"),
                party_size: 3,
                hero_count: 0,
                search_type: u8::try_from(SearchType::Hunting.index()).unwrap_or(0),
                hard_mode: false,
                district: 1,
                language: SHOT_LANGUAGE,
                professions: [u8::try_from(id % 10).unwrap_or(0), 0],
                level: 20,
                timestamp: 0,
            }));
        }
        host.here = Some(Here {
            region: SHOT_REGION,
            language: SHOT_LANGUAGE,
            district: 1,
            max_party_size: 8,
        });
        host.dirty = true;
        let language = service.language();
        if host.window.is_none() {
            host.window = Some((open_window(tree, language, host.shown), language));
        }
        if std::mem::take(&mut host.dirty) {
            host.project(tree, service);
        }
    }
}

/// The shot's region: Europe (2, GWCA `ServerRegion::Europe`).
const SHOT_REGION: i32 = 2;
/// The shot's language: German (3).
const SHOT_LANGUAGE: u8 = 3;
/// The shot's listings (15 shown: Trade hidden), past the view's twelve.
const SHOT_LISTINGS: u16 = 16;

#[cfg(test)]
mod tests;
