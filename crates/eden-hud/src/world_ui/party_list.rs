//! The client's own Party Search window's host
//! (`eden_ui::game::party_list_window`, the rules
//! `eden_client::party_listings`): opened by the Start menu, its key in an
//! outpost and the party window's Search button; its listings are the ones
//! GWToolbox's window reads (`hud::party_search`). Whisper starts a whisper
//! in the chat, Report opens the report window (`super::report_window`). No
//! name or description is ever logged.
//!
//! Other players see what it sends, so only these send, each one order: the
//! "Seek Party" box, Enter in the description, another purpose while seeking
//! or with a description typed, the buttons "Accept", "Reject", "Uninvite"
//! and "Join", and a double click on a listing; on the Heroes and Henchmen
//! pages "Add Hero", "Add Henchman", "Kick" and a double click on a row, by
//! the orders the party window and `/addhero` use; "+" and Enter in the
//! invite row invite the typed name, as the party window's row does. Opening,
//! closing, changing the page and selecting send nothing.
//!
//! The shut groups and the other languages' box are options of the account.
//!
//! Assumed: a listing, hero or henchman gone while selected leaves none
//! selected; the typed description stays when the search ends or is refused.
//!
//! The invite row ignores a locked party and the places reserved in it, which
//! Eden does not keep.

use eden_feeds::wire_release::release_all;
use std::collections::BTreeMap;

use eden_client::agent_text::filter::MissionMap;
use eden_client::agent_text::names::naming_two;
use eden_client::game_order::GameOrder;
use eden_client::guild_window::{Arg, coded, seal, strip_final};
use eden_client::options::{PrefId, flag};
use eden_client::party_listings::{
    Buttons, Invitation, MemberPress, Party, PartyListings, can_invite, filters_languages,
    henchman_buttons, hero_buttons,
};
use eden_client::qol::party_search::{Here, Listing, SearchUpdate};
use eden_client::session::flow::{InviteName, PartyCommand};
use eden_client::ui_strings::{StringKey, StringService, WireHandle, WireText};
use eden_ui::game::party::{PROFESSION_ABBREVIATIONS, tag, text::HERO_PICK};
use eden_ui::game::party_list_window::{
    GroupView, ListingView, MemberView, PAGE_HENCHMEN, PAGE_HEROES, PAGE_PLAYERS, PURPOSES,
    PartyListNotify, PartyListView, PartyListWindow, SeekText, TOGGLE_ACTION,
};
use eden_ui::game::{Notify, Resources, Tree};

use super::{WorldRequest, WorldUi};
use eden_feeds::party_feed::InviteDebounce;

/// The shot pages: the Players page with invented listings, the same with
/// none, the other two pages, and the Players page with a listing selected
/// that invited the player, one that can be joined and one that was invited,
/// with the list of purposes open, and in Europe with a group shut and the
/// other languages' listings hidden.
pub(crate) const SHOT_PAGES: [&str; 9] = [
    "party_list_players",
    "party_list_empty",
    "party_list_heroes",
    "party_list_henchmen",
    "party_list_accept",
    "party_list_join",
    "party_list_uninvite",
    SHOT_PURPOSES,
    SHOT_EUROPE,
];
/// The shot page with the list of purposes open.
const SHOT_PURPOSES: &str = "party_list_purposes";
/// The shot page in Europe.
const SHOT_EUROPE: &str = "party_list_europe";
/// The shot pages' window pages, in [`SHOT_PAGES`]' order.
const SHOT_PAGE_AT: [usize; 9] = [
    PAGE_PLAYERS,
    PAGE_PLAYERS,
    PAGE_HEROES,
    PAGE_HENCHMEN,
    PAGE_PLAYERS,
    PAGE_PLAYERS,
    PAGE_PLAYERS,
    PAGE_PLAYERS,
    PAGE_PLAYERS,
];
/// The listing each selects; `None`: the first.
const SHOT_SELECTED: [Option<u16>; 9] = [
    None,
    None,
    None,
    None,
    Some(2),
    Some(5),
    Some(3),
    Some(1),
    Some(1),
];
/// Europe's region.
const SHOT_REGION: i32 = 2;

/// A group's header: the purpose and its rows' number.
const GROUP_TEXT: u32 = 0xe21c;
/// The same with the number of all listings, when some are filtered out.
const GROUP_FILTERED_TEXT: u32 = 0xe21d;
/// A description, quoted.
const DESCRIPTION_TEXT: u32 = 0xe188;
/// "[Hard Mode]" before the description of the player's own listing.
const HARD_MODE_OWN: u32 = 0xfd82;
/// The same on another's, for a player with hard mode.
const HARD_MODE: u32 = 0xfa39;
/// The same for a player without it.
const HARD_MODE_LOCKED: u32 = 0xfa38;

/// The chat's "Your party received a party search invitation from …".
const INVITED_TEXT: u32 = 0xe1c1;

/// The Players page's help: the leader's.
const HELP_LEADER: u32 = 0xcba7;
/// A member's, with the leader's name: the party is not seeking.
const HELP_NOT_SEEKING: u32 = 0xdfe6;
/// The party is seeking without a description.
const HELP_SEEKING: u32 = 0xe1a4;
/// The party is seeking, with its description.
const HELP_SEEKING_WITH: u32 = 0xdfe5;
/// The Heroes page's help.
const HELP_HEROES: u32 = 0xe1a9;
/// The Henchmen page's help: the leader's.
const HELP_HENCHMEN: u32 = 0xe1a6;
/// A member's, with the leader's name.
const HELP_HENCHMEN_MEMBER: u32 = 0xe1a7;

/// A guild hall's map type.
const GUILD_HALL: u32 = 4;
/// The map flag that keeps heroes out of the party.
const NO_HEROES: u32 = 0x400_0000;

/// What the window is built from besides the listings. It holds a name: no
/// `Debug`.
#[derive(Clone, PartialEq, Eq)]
struct Inputs {
    /// The listings' revision.
    revision: u32,
    here: Here,
    party: Party,
    hard_mode: bool,
    /// The party leader's name, wire units.
    leader: Vec<u16>,
    /// The pages that can be picked.
    enabled: [bool; 3],
    /// The shown page.
    page: usize,
    /// The shown page's heroes or henchmen; none on the Players page.
    members: Vec<Member>,
    /// The groups shut by their headers, by purpose.
    shut: [bool; 5],
    /// The other languages' listings are shown.
    all_languages: bool,
    /// The invite row can be used.
    invite: bool,
}

/// A hero of the account, or a henchman the outpost offers. It can hold a
/// player's word for a name: no `Debug`.
#[derive(Clone, PartialEq, Eq)]
struct Member {
    /// The hero, or the henchman's agent.
    id: u32,
    /// Its tag and name.
    text: Option<WireText>,
    /// It is in the party: a hero, in the player's own posse.
    added: bool,
}

impl Inputs {
    /// The player may seek: the leader, where the Players page can be picked.
    fn can_seek(&self) -> bool {
        self.party.leads && self.enabled[PAGE_PLAYERS]
    }

    /// The shown page's buttons with `member` selected, on the Heroes and the
    /// Henchmen page.
    fn member_buttons(&self, member: Option<u32>) -> Buttons {
        let member = self.members.iter().find(|m| Some(m.id) == member);
        let added = member.map(|m| m.added);
        match self.page {
            PAGE_HEROES => hero_buttons(added),
            PAGE_HENCHMEN => henchman_buttons(self.party.leads, added),
            _ => Buttons::default(),
        }
    }
}

/// The window, while open, and what it is built from.
#[derive(Default)]
pub(crate) struct PartyListHost {
    window: Option<PartyListWindow>,
    /// The page picked last.
    page: usize,
    /// The last "+": another within a second does nothing.
    invited: InviteDebounce,
    selected: Option<u16>,
    /// Just opened: the first listing that shows is selected.
    pick_first: bool,
    /// The hero and the henchman selected, each on its page.
    members: [Selected; 2],
    /// Where the player is, as the maps last told.
    here: Option<Here>,
    /// The player's own search the seek row last followed, its id and what
    /// it says; `None`: the row follows it again next frame.
    followed: Option<(Option<u16>, Option<SeekText>)>,
    /// What the window shows; `None`: built again next frame.
    built: Option<Inputs>,
    /// The window's wire strings, by their text.
    texts: BTreeMap<WireText, WireHandle>,
    /// The shot page's listings.
    shot: Option<PartyListings>,
    /// The shot page opens the list of purposes.
    shot_purposes: bool,
    /// The shot page is in Europe.
    shot_europe: bool,
}

/// What is selected on the Heroes or the Henchmen page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Selected {
    /// Just opened: the first row, once there is one.
    #[default]
    First,
    /// The row of this hero or henchman.
    Row(u32),
    /// The selected one went.
    None,
}

impl Selected {
    /// The selection once `members` are the rows.
    fn follow(self, members: &[Member]) -> Self {
        match self {
            Self::First => members.first().map_or(self, |m| Self::Row(m.id)),
            Self::Row(id) if !members.iter().any(|m| m.id == id) => Self::None,
            kept => kept,
        }
    }

    /// The selected row.
    const fn row(self) -> Option<u32> {
        match self {
            Self::Row(id) => Some(id),
            Self::First | Self::None => None,
        }
    }
}

/// Names and descriptions stay out of the logs.
impl std::fmt::Debug for PartyListHost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PartyListHost")
            .field("open", &self.window.is_some())
            .field("page", &self.page)
            .field("selected", &self.selected)
            .finish_non_exhaustive()
    }
}

/// The wire strings of one build: those of the last build are used again,
/// the rest released at its end.
struct Texts<'a> {
    old: BTreeMap<WireText, WireHandle>,
    now: BTreeMap<WireText, WireHandle>,
    service: &'a mut StringService,
}

impl Texts<'_> {
    /// The key of a coded string.
    fn key(&mut self, units: Option<Vec<u16>>) -> Option<StringKey> {
        Some(self.wire(seal(units?)?))
    }

    /// The key of a sealed one.
    fn wire(&mut self, text: WireText) -> StringKey {
        if let Some(&handle) = self.now.get(&text) {
            return StringKey::Wire(handle);
        }
        let handle = match self.old.remove(&text) {
            Some(handle) => handle,
            None => self.service.submit_wire(text.clone()),
        };
        self.now.insert(text, handle);
        StringKey::Wire(handle)
    }

    /// Releases what this build did not use; the rest is the next one's.
    fn finish(self) -> BTreeMap<WireText, WireHandle> {
        for handle in self.old.into_values() {
            self.service.release(handle);
        }
        self.now
    }
}

/// "W/Mo20": the professions and the level.
fn tag_text(professions: [u8; 2], level: u32) -> Option<Vec<u16>> {
    let abbr = |p: u8| PROFESSION_ABBREVIATIONS.get(usize::from(p)).copied();
    let level = (1, Arg::Num(level));
    match professions {
        [0, _] => coded(tag::LEVEL, &[level]),
        [p, 0] => coded(tag::ONE, &[(10, Arg::Table(abbr(p)?)), level]),
        [p, s] => coded(
            tag::PAIR,
            &[
                (10, Arg::Table(abbr(p)?)),
                (11, Arg::Table(abbr(s)?)),
                level,
            ],
        ),
    }
}

/// "W/Mo20 Name": the tag and `name`, a literal or a table string.
fn tagged(professions: [u8; 2], level: u32, name: Arg<'_>) -> Option<Vec<u16>> {
    let tag = tag_text(professions, level)?;
    // The name is the second string: as a literal 8, as a segment 11.
    let at = if matches!(name, Arg::Literal(_)) {
        8
    } else {
        11
    };
    coded(HERO_PICK, &[(10, Arg::Coded(&tag)), (at, name)])
}

/// The tag and the leader's name.
fn leader_text(listing: &Listing) -> Option<Vec<u16>> {
    let level = u32::from(listing.level);
    tagged(listing.professions, level, Arg::Literal(&listing.leader))
}

/// Hero `hero`'s tag and name: a mercenary's `own` name, else the game's.
fn hero_text(hero: u32, (p, s, level): (u8, u8, u8), own: Option<&str>) -> Option<Vec<u16>> {
    let own: Option<Vec<u16>> = own.map(|name| name.encode_utf16().collect());
    let name = if let Some(own) = &own {
        Arg::Literal(own)
    } else {
        let names = eden_client::party::hero_name_ids();
        Arg::Table(*names.get(usize::try_from(hero).ok()?)?)
    };
    tagged([p, s], u32::from(level), name)
}

/// The description, quoted, after "[Hard Mode]" when it is set; `None` with
/// neither.
fn description_text(listing: &Listing, own: bool, hard_mode: bool) -> Option<Vec<u16>> {
    let quoted = (!listing.message.is_empty())
        .then(|| coded(DESCRIPTION_TEXT, &[(7, Arg::Literal(&listing.message))]))
        .flatten();
    if !listing.hard_mode {
        return quoted;
    }
    let prefix = match (own, hard_mode) {
        (true, _) => HARD_MODE_OWN,
        (false, true) => HARD_MODE,
        (false, false) => HARD_MODE_LOCKED,
    };
    match quoted {
        Some(quoted) => coded(prefix, &[(10, Arg::Coded(&quoted))]),
        None => coded(prefix, &[]),
    }
}

/// The chat line for `listing`'s invitation to the player's party.
pub(super) fn invited_line(listing: &Listing) -> Option<Vec<u16>> {
    let line = coded(INVITED_TEXT, &[(7, Arg::Literal(&listing.leader))])?;
    Some(strip_final(&line).to_vec())
}

/// The help line on `page`.
fn help_text(page: usize, listings: &PartyListings, inputs: &Inputs) -> Option<Vec<u16>> {
    let name = (7, Arg::Literal(&inputs.leader));
    let leads = inputs.party.leads;
    match page {
        PAGE_HEROES => coded(HELP_HEROES, &[]),
        PAGE_HENCHMEN if leads => coded(HELP_HENCHMEN, &[]),
        PAGE_HENCHMEN => coded(HELP_HENCHMEN_MEMBER, &[name]),
        _ if leads => coded(HELP_LEADER, &[]),
        _ => match listings.own().map(|id| listings.get(id)) {
            None => coded(HELP_NOT_SEEKING, &[name]),
            Some(Some(own)) if !own.message.is_empty() => {
                let description = (8, Arg::Literal(&own.message));
                coded(HELP_SEEKING_WITH, &[name, description])
            }
            Some(_) => coded(HELP_SEEKING, &[name]),
        },
    }
}

/// `page`, or the next one that can be picked, round the three; `page` when
/// none can.
fn open_page(page: usize, enabled: [bool; 3]) -> usize {
    (0..enabled.len())
        .map(|step| {
            page.saturating_add(step)
                .checked_rem(enabled.len())
                .unwrap_or(0)
        })
        .find(|&p| enabled.get(p) == Some(&true))
        .unwrap_or(page)
}

impl PartyListHost {
    /// Where the player is, each frame.
    pub(super) fn set_here(&mut self, here: Option<Here>) {
        self.here = here;
    }

    /// Places the open window's frames, again once a text it measures
    /// landed; whether one is open.
    pub(super) fn layout(&self, tree: &mut Tree, res: &mut Resources) -> bool {
        let Some(w) = self.window.as_ref() else {
            return false;
        };
        w.layout(tree, res);
        true
    }

    /// The server refused a search: the seek row shows what stands.
    pub(super) fn refused(&mut self) {
        self.followed = None;
    }

    /// The seek row follows the player's own search when that changed.
    fn follow_own(&mut self, tree: &mut Tree, listings: &PartyListings) {
        let Some(window) = self.window.as_ref() else {
            return;
        };
        let own = listings.own();
        let said = own.and_then(|id| listings.get(id)).map(|l| SeekText {
            mode: l.search_type,
            text: l.message.clone(),
        });
        let now = Some((own, said));
        if self.followed == now {
            return;
        }
        window.set_seeking(tree, own.is_some());
        if let Some((_, Some(said))) = &now {
            window.set_seek_text(tree, said);
        }
        self.followed = now;
    }

    /// Closes the window.
    pub(super) fn close(&mut self, tree: &mut Tree) {
        if let Some(w) = self.window.take() {
            w.close(tree);
        }
        self.selected = None;
        self.members = [Selected::First; 2];
        self.followed = None;
        self.built = None;
        self.shot = None;
        self.shot_purposes = false;
        self.shot_europe = false;
    }

    /// Builds the window again from `listings` when something changed.
    fn build(
        &mut self,
        tree: &mut Tree,
        service: &mut StringService,
        listings: &PartyListings,
        inputs: Inputs,
    ) {
        let Some(window) = self.window.as_mut() else {
            return;
        };
        if self.built.as_ref() == Some(&inputs) {
            return;
        }
        self.page = inputs.page;
        let mut texts = Texts {
            old: std::mem::take(&mut self.texts),
            now: BTreeMap::new(),
            service,
        };
        let here = inputs.here;
        let groups: Vec<GroupView> = PURPOSES
            .iter()
            .map(|&(mode, purpose)| {
                let category = listings.category(mode, here, inputs.all_languages);
                let shown = u32::try_from(category.shown.len()).unwrap_or(u32::MAX);
                let total = u32::try_from(category.total).unwrap_or(u32::MAX);
                let header = if shown == total {
                    StringKey::nested_numbered(GROUP_TEXT, &[purpose], shown)
                } else {
                    let of = [
                        (10, Arg::Table(purpose)),
                        (1, Arg::Num(shown)),
                        (2, Arg::Num(total)),
                    ];
                    texts.key(coded(GROUP_FILTERED_TEXT, &of))
                };
                let rows = category.shown.iter().map(|&listing| {
                    let own = listings.own() == Some(listing.id);
                    ListingView {
                        id: listing.id,
                        own,
                        icon: match listings.invitation(listing.id) {
                            Invitation::Received => Some(0),
                            Invitation::Sent => Some(1),
                            Invitation::Both => Some(2),
                            Invitation::None => None,
                        },
                        columns: [
                            texts.key(leader_text(listing)),
                            listings.size_text(listing, inputs.party.members, here),
                            listings.district_text(listing, here),
                            texts.key(description_text(listing, own, inputs.hard_mode)),
                        ],
                    }
                });
                GroupView {
                    mode,
                    rows: rows.collect(),
                    header: header.unwrap_or(StringKey::Id(purpose)),
                    open: inputs.shut.get(usize::from(mode)) != Some(&true),
                }
            })
            .collect();
        let shown = || groups.iter().flat_map(|g| &g.rows).map(|r| r.id);
        if self.pick_first {
            self.selected = shown().next();
            self.pick_first = self.selected.is_none();
        }
        self.selected = self.selected.filter(|&id| shown().any(|r| r == id));
        let member = self
            .page
            .checked_sub(PAGE_HEROES)
            .and_then(|at| self.members.get_mut(at))
            .and_then(|selected| {
                *selected = selected.follow(&inputs.members);
                selected.row()
            });
        let buttons = if self.page == PAGE_PLAYERS {
            listings.player_buttons(self.selected, inputs.party, here)
        } else {
            inputs.member_buttons(member)
        };
        let members = inputs.members.iter().map(|m| MemberView {
            id: m.id,
            name: m.text.clone().map(|text| texts.wire(text)),
            added: m.added,
        });
        let members = members.collect();
        let view = PartyListView {
            page: self.page,
            enabled: inputs.enabled,
            help: texts.key(help_text(self.page, listings, &inputs)),
            groups,
            selected: self.selected,
            members,
            member,
            buttons,
            seek: inputs.can_seek(),
            invite: inputs.invite,
            languages: filters_languages(here).then_some(inputs.all_languages),
        };
        self.texts = texts.finish();
        window.set(tree, view);
        self.built = Some(inputs);
    }
}

impl WorldUi {
    /// Opens the window; an open one stays (the party window's Search
    /// button).
    pub(super) fn party_list_open(&mut self, tree: &mut Tree) {
        if self.party_list.window.is_some() {
            return;
        }
        let window = PartyListWindow::open(tree);
        let key = self
            .binds
            .as_ref()
            .and_then(|binds| eden_feeds::skills_feed::hotkey_label(binds, TOGGLE_ACTION));
        window.set_hotkey(tree, key);
        let pinning = self
            .options
            .prefs()
            .flag(eden_client::options::flag::DIALOG_PINNING);
        eden_ui::game::widgets::window_frame::show_pin(tree, window.window, pinning);
        self.party_list.window = Some(window);
        self.party_list.pick_first = true;
    }

    /// Opens or closes the window (the Start menu's item and the key).
    pub(super) fn party_list_toggle(&mut self, tree: &mut Tree) {
        if self.party_list.window.is_some() {
            self.party_list.close(tree);
        } else {
            self.party_list_open(tree);
        }
    }

    /// The window's key does: in an outpost, where the same key elsewhere is
    /// the party window's.
    pub(super) fn party_list_key(&mut self, tree: &mut Tree, repeat: bool) -> bool {
        if self.observer() || self.name_context.map != Some(MissionMap::Outpost) {
            return false;
        }
        if !repeat {
            self.party_list_toggle(tree);
        }
        true
    }

    /// The open window's texts and layout, each frame.
    pub(super) fn party_list_frame(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        service: &mut StringService,
    ) {
        if self.party_list.window.is_none() {
            if !self.party_list.texts.is_empty() {
                release_all(
                    service,
                    std::mem::take(&mut self.party_list.texts).into_values(),
                );
            }
            return;
        }
        let inputs = self.party_list_inputs();
        let host = &mut self.party_list;
        let shot = host.shot.take();
        let listings = shot
            .as_ref()
            .unwrap_or_else(|| self.hud.party_search.listings());
        host.follow_own(tree, listings);
        host.build(tree, service, listings, inputs);
        host.shot = shot;
        host.layout(tree, res);
        if host.shot_purposes
            && let Some(w) = host.window.as_ref()
        {
            w.open_purposes(tree);
        }
    }

    /// Takes the server's refusal of a party search, if there is one.
    pub fn party_search_answer(&mut self, maps: &mut eden_maps::maps_hud::MapsHud) {
        if maps.take_search_refused() {
            self.party_list.refused();
        }
    }

    /// What the window is built from besides the listings.
    fn party_list_inputs(&self) -> Inputs {
        if self.party_list.shot.is_some() {
            return shot_inputs(self.party_list.page, self.party_list.shot_europe);
        }
        let party = &self.party_host;
        let max_party_size = party.map_party_size().unwrap_or(0);
        let players = party.client_players();
        let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
        let (kind, flags) = party.mission_row().unwrap_or_default();
        let leader = players
            .first()
            .and_then(|m| u16::try_from(m.player).ok())
            .and_then(|slot| self.hud.player_name(slot));
        // A map whose limit is not known has none.
        let max_players = party.map_player_limit().unwrap_or(u32::MAX);
        let enabled = [
            kind != GUILD_HALL && max_party_size != 1 && max_players != 1,
            flags & NO_HEROES == 0 && party.hero_ids().next().is_some(),
            self.party_add.offers_henchmen(),
        ];
        let page = open_page(self.party_list.page, enabled);
        let prefs = self.options.prefs();
        Inputs {
            revision: self.hud.party_search.revision(),
            here: Here {
                max_party_size,
                ..self.party_list.here.unwrap_or_default()
            },
            party: Party {
                leads: party.is_leader(),
                members: count(players.len()).saturating_add(count(party.client_hero_ids().len())),
            },
            hard_mode: party.hard_mode_allowed(),
            leader: leader.map_or_else(Vec::new, <[u16]>::to_vec),
            enabled,
            page,
            members: self.party_list_members(page),
            shut: flag::PARTY_SEARCH_SHUT.map(|shut| prefs.flag(shut)),
            all_languages: prefs.flag(flag::PARTY_SEARCH_ALL_LANGUAGES),
            invite: can_invite(
                party.is_leader(),
                kind == GUILD_HALL,
                [count(party.client_party_size()), count(players.len())],
                [max_party_size, max_players],
            ),
        }
    }

    /// The heroes or henchmen on `page`; none on the Players page.
    fn party_list_members(&self, page: usize) -> Vec<Member> {
        let party = &self.party_host;
        match page {
            PAGE_HEROES => {
                let posse = party.my_hero_records();
                let heroes = party.hero_rows();
                heroes
                    .map(|(id, row)| Member {
                        id,
                        text: hero_text(id, row, party.merc_name(id)).and_then(seal),
                        added: posse.iter().any(|&(_, hero)| hero == id),
                    })
                    .collect()
            }
            PAGE_HENCHMEN => {
                let henchmen = self.party_add.henchmen().iter();
                henchmen
                    .map(|&id| {
                        let (p, s) = party.henchman_professions(id);
                        let tag = party
                            .henchman_level(id)
                            .and_then(|level| tag_text([p, s], level))
                            .and_then(seal);
                        let name = party.coded_name(id).filter(|_| party.henchman_is_named(id));
                        Member {
                            id,
                            // What is not known yet is left out.
                            text: match (tag, name) {
                                (Some(tag), Some(name)) => naming_two(HERO_PICK, &tag, name),
                                (tag, name) => tag.or_else(|| name.cloned()),
                            },
                            added: party.is_henchman(id),
                        }
                    })
                    .collect()
            }
            _ => Vec::new(),
        }
    }

    /// The window's clicks.
    pub(super) fn party_list_notify(&mut self, tree: &mut Tree, n: Notify) -> bool {
        let window = self.party_list.window.as_ref();
        let Some(asked) = window.and_then(|w| w.notify(tree, n)) else {
            return false;
        };
        self.party_list_act(tree, asked);
        true
    }

    /// Does what the window's user `asked`.
    fn party_list_act(&mut self, tree: &mut Tree, asked: PartyListNotify) {
        if let Some(order) = self.party_list_order(tree, asked) {
            tracing::info!("party search: an order sent");
            self.requests.push(WorldRequest::game(order));
        }
        self.party_list_member_order(asked);
        match asked {
            PartyListNotify::Invite => self.party_list_invite(tree),
            PartyListNotify::Toggle(mode) => {
                if let Some(&shut) = flag::PARTY_SEARCH_SHUT.get(usize::from(mode)) {
                    let was = self.options.prefs().flag(shut);
                    self.set_option_pref(PrefId::Flag(shut), u32::from(!was));
                }
            }
            PartyListNotify::Languages(on) => {
                let all = PrefId::Flag(flag::PARTY_SEARCH_ALL_LANGUAGES);
                self.set_option_pref(all, u32::from(on));
            }
            _ => {}
        }
        let host = &mut self.party_list;
        // Most answers change what the window shows.
        host.built = None;
        match asked {
            PartyListNotify::Closed => host.close(tree),
            PartyListNotify::Page(page) => host.page = page,
            PartyListNotify::Select(id) => host.selected = Some(id),
            PartyListNotify::SelectMember(id) => {
                let at = host.page.checked_sub(PAGE_HEROES);
                if let Some(selected) = at.and_then(|at| host.members.get_mut(at)) {
                    *selected = Selected::Row(id);
                }
            }
            PartyListNotify::Whisper | PartyListNotify::Report => {
                let listings = self.hud.party_search.listings();
                let leader = host
                    .selected
                    .and_then(|id| listings.get(id))
                    .map(|l| l.leader.clone());
                match leader {
                    Some(leader) if asked == PartyListNotify::Report => {
                        self.report_open(&leader, false);
                    }
                    Some(leader) => self.chat.start_whisper(tree, &leader),
                    None => {}
                }
            }
            PartyListNotify::Describe => {
                if let Some(w) = host.window.as_ref() {
                    w.set_seeking(tree, true);
                }
            }
            PartyListNotify::Act(_)
            | PartyListNotify::ActMember(_)
            | PartyListNotify::PressMember(_)
            | PartyListNotify::Press(_)
            | PartyListNotify::Seek(_)
            | PartyListNotify::Purpose
            | PartyListNotify::Toggle(_)
            | PartyListNotify::Invite
            | PartyListNotify::Languages(_)
            | PartyListNotify::Taken => {}
        }
    }

    /// What `asked` sends, by the listings and the party as they are now.
    fn party_list_order(&self, tree: &mut Tree, asked: PartyListNotify) -> Option<GameOrder> {
        use PartyListNotify as N;
        let host = &self.party_list;
        if host.shot.is_some() {
            return None;
        }
        let listings = self.hud.party_search.listings();
        let inputs = self.party_list_inputs();
        let SeekText { mode, text } = host.window.as_ref()?.seek_text(tree);
        let (selected, press) = match asked {
            N::Seek(true) | N::Describe if inputs.can_seek() => {
                return listings.begin(mode, &text, None);
            }
            N::Purpose if inputs.can_seek() && (listings.own().is_some() || !text.is_empty()) => {
                return listings.begin(mode, &text, None);
            }
            N::Seek(false) if inputs.can_seek() => return Some(GameOrder::SearchEnd),
            N::Press(press) => (host.selected, press),
            N::Act(id) => {
                let buttons = listings.player_buttons(Some(id), inputs.party, inputs.here);
                (Some(id), buttons.double_click())
            }
            _ => return None,
        };
        listings.press(press, selected, inputs.party, inputs.here, (mode, &text))
    }

    /// Invites the name typed in the invite row, as the party window's row
    /// does: once a second, and not a name too long to be one.
    fn party_list_invite(&mut self, tree: &mut Tree) {
        if self.party_list.shot.is_some() || !self.party_list_inputs().invite {
            return;
        }
        let host = &mut self.party_list;
        let Some(window) = host.window.as_ref() else {
            return;
        };
        let name = InviteName::new(&window.invite_name(tree));
        if let Some(name) = name
            && host.invited.admit(std::time::Instant::now())
        {
            let invite = PartyCommand::InviteByName(name);
            self.requests.push(WorldRequest::Party(invite));
        }
    }

    /// Sends what `asked` does with a hero or a henchman, by the page's rows
    /// as they are now.
    fn party_list_member_order(&mut self, asked: PartyListNotify) {
        if self.party_list.shot.is_some() {
            return;
        }
        let (pressed, press) = match asked {
            PartyListNotify::PressMember(press) => (None, Some(press)),
            PartyListNotify::ActMember(id) => (Some(id), None),
            _ => return,
        };
        let inputs = self.party_list_inputs();
        let selected = || {
            let at = inputs.page.checked_sub(PAGE_HEROES)?;
            self.party_list.members.get(at)?.row()
        };
        let Some(id) = pressed.or_else(selected) else {
            return;
        };
        let buttons = inputs.member_buttons(Some(id));
        let press = press.unwrap_or_else(|| buttons.member_double_click());
        if !buttons.allows(press) {
            return;
        }
        let kick = match (inputs.page, press) {
            (PAGE_HEROES, MemberPress::Add) => return self.add_hero(id),
            (_, MemberPress::Add) => return self.add_henchman(id),
            (PAGE_HEROES, MemberPress::Kick) => PartyCommand::HeroDeactivate,
            (_, MemberPress::Kick) => PartyCommand::RemoveHenchman,
        };
        if let Ok(id) = u16::try_from(id) {
            self.requests.push(WorldRequest::Party(kick(id)));
        }
    }

    /// Opens shot page `page` (an index into [`SHOT_PAGES`]).
    pub(super) fn party_list_shot(&mut self, tree: &mut Tree, page: usize) {
        self.party_list_open(tree);
        let host = &mut self.party_list;
        host.page = SHOT_PAGE_AT.get(page).copied().unwrap_or(PAGE_PLAYERS);
        host.followed = None;
        host.selected = SHOT_SELECTED.get(page).copied().flatten();
        host.pick_first = host.selected.is_none();
        host.shot = Some(if page == 0 || host.selected.is_some() {
            shot_listings()
        } else {
            PartyListings::default()
        });
        host.shot_europe = SHOT_PAGES.get(page) == Some(&SHOT_EUROPE);
        host.shot_purposes = SHOT_PAGES.get(page) == Some(&SHOT_PURPOSES);
        host.built = None;
    }
}

/// The shot pages' party: a leader with one hero in district 1 of an
/// English outpost for four, in `europe` with the trade group shut.
fn shot_inputs(page: usize, europe: bool) -> Inputs {
    Inputs {
        revision: 0,
        here: Here {
            region: if europe { SHOT_REGION } else { 0 },
            language: 0,
            district: 1,
            max_party_size: 4,
        },
        party: Party {
            leads: true,
            members: 2,
        },
        hard_mode: false,
        leader: Vec::new(),
        enabled: [true; 3],
        page,
        members: shot_members(page),
        shut: [false, false, false, europe, false],
        all_languages: false,
        invite: true,
    }
}

/// The shot pages' rows: every hero of the game with invented professions,
/// some in the party, one with an own name too long for a narrow window; the
/// henchmen are invented.
fn shot_members(page: usize) -> Vec<Member> {
    /// Every so many rows, one is in the party.
    const ADDED_EVERY: u32 = 4;
    let member = |id: u32, text: Option<Vec<u16>>| Member {
        id,
        text: text.and_then(seal),
        added: id % ADDED_EVERY == 2,
    };
    match page {
        PAGE_HEROES => {
            let heroes = eden_client::party::hero_name_ids().len();
            (1..u32::try_from(heroes).unwrap_or(0))
                .map(|id| {
                    let p = u8::try_from(id.div_ceil(ADDED_EVERY).min(10)).unwrap_or(1);
                    let s = u8::try_from(id % 5).unwrap_or(0);
                    let own = (id == 2).then(|| "An Invented Name ".repeat(6));
                    member(id, hero_text(id, (p, s, 20), own.as_deref()))
                })
                .collect()
        }
        PAGE_HENCHMEN => (1..=7u8)
            .map(|p| {
                let name: Vec<u16> = "Invented [Some Henchman]".encode_utf16().collect();
                member(p.into(), tagged([p, 0], 10, Arg::Literal(&name)))
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// The shot page's invented listings: the player's own, one of each
/// invitation, a full and a too large merged party, another district, hard
/// mode, no description, a name and a description too long for their
/// columns, then enough to scroll.
fn shot_listings() -> PartyListings {
    /// The trade listings that make the list scroll.
    const TRADERS: std::ops::RangeInclusive<u16> = 20..=40;
    let units = |s: &str| s.encode_utf16().collect::<Vec<u16>>();
    let listing = |id: u16, mode: u8, leader: &str, message: &str| Listing {
        id,
        leader: units(leader),
        message: units(message),
        party_size: 1,
        hero_count: 0,
        search_type: mode,
        hard_mode: false,
        district: 1,
        language: 0,
        professions: [
            u8::try_from(id.checked_rem(10).unwrap_or(0).saturating_add(1)).unwrap_or(1),
            0,
        ],
        level: 20,
        timestamp: u32::from(id),
    };
    let mut rows = vec![
        listing(1, 1, "Invented Leader One", "Own listing"),
        listing(2, 1, "Invented Leader Two", "Invited us"),
        listing(3, 1, "Invented Leader Three", "We invited them"),
        listing(4, 1, "Invented Leader Four", "Both ways"),
        Listing {
            party_size: 2,
            hero_count: 1,
            professions: [3, 2],
            ..listing(5, 2, "Invented Leader Five", "Exactly full together")
        },
        Listing {
            party_size: 3,
            district: 2,
            // Hidden in Europe, shown elsewhere.
            language: 3,
            hard_mode: true,
            professions: [10, 1],
            ..listing(6, 2, "Invented Leader Six", "Too large together")
        },
        listing(
            7,
            0,
            "An Invented Leader With A Long Name",
            "A description that is far too long for its column, cut at the edge of it, on one line",
        ),
        listing(8, 4, "Invented Leader Eight", ""),
    ];
    rows.extend(TRADERS.map(|id| listing(id, 3, "Invented Trader", "WTS invented goods")));
    let mut listings = PartyListings::default();
    for row in rows {
        listings.apply(&SearchUpdate::Add(row));
    }
    for update in [
        SearchUpdate::Own { id: 1 },
        invite(2, 1),
        invite(1, 3),
        invite(1, 4),
        invite(4, 1),
    ] {
        listings.apply(&update);
    }
    listings
}

/// An invitation.
const fn invite(from: u16, to: u16) -> SearchUpdate {
    SearchUpdate::Invitation {
        from,
        to,
        added: true,
    }
}

#[cfg(test)]
mod tests;
