//! The guild window: the session's guild
//! table (`eden_link::guild`, kept by `SessionWorld`) projected as
//! `eden_ui::game::guild_window::GuildView`, the window toggled by the bound
//! action `0xba` (`G`), and its actions out as the guild sends
//! (`CtoS 179`–`191`, `eden_client::guild_window`) or the hall travel
//! (`CtoS 176`, the one Eden already sends).
//!
//! Each send fires from an explicit user action (a menu pick and its confirm,
//! the invite box's `+`, an invitation's accept or decline, the MOTD's submit,
//! an alliance button), with one tracing line naming the opcode and the
//! transaction — never a name or a `Guid`.
//!
//! What the host does as the client does: the rank gates
//! (`Transaction::allowed`: refused locally with `0x19`), the confirms, the
//! gold check before an invite, the transactions and their responses (`306`:
//! 0 a chat line on channel 10, else the error box), the page and the collapsed
//! categories kept across opens.
//!
//! **Eden's**: the own row is the member whose current name codes as the controlled
//! agent's name (the guild character name is not ported); rows within a category are
//! ordered by name; the history is newest first; the whisper entry starts a whisper to
//! the member's current character (Assumed, as the friends window's). In the player's
//! own hall the travel button reads `0x200` (a string id) and leaves the hall
//! (`CtoS 178 {1}`).
//!
//! Eden-original glue; the rules are `eden_client::guild_window`'s.

use std::collections::BTreeSet;
use std::time::Instant;

use eden_client::agent_model::dress::shown_cape;
use eden_client::agent_text::names::player_name;
use eden_client::game_order::{GameOrder, GuidBytes};
use eden_client::guild_window::{
    self as gw, Arg, ErrorText, MenuArg, Operand, RowFacts, Transaction, ally_button, coded,
    invite_kind, rank as grank,
};
use eden_client::tabard::GuildTabard;
use eden_client::ui_strings::{StringKey, StringService, WireText};
use eden_link::guild::GuildTable;
use eden_link::guild::roster::ally_rank;
use eden_ui::game::guild_window::{
    AllianceView, AllyView, CategoryView, GuildNotify, GuildView, GuildWindow, InvitationView,
    InviteBoxView, InviteListView, MemberRowView, MotdView, TravelView,
};
use eden_ui::game::{Notify, Tree};

use eden_session::session_world::SessionWorld;

use super::wire_pool::WirePool;
use capes::{Cape, Capes};

mod capes;

/// The bound action (`0xba`, `G`).
pub(crate) const TOGGLE_GUILD: u16 = gw::TOGGLE_ACTION;

/// The literal wrapper (text 8 with `text` as param 7): a raw name as a string.
const LITERAL: u32 = 8;
/// The hall travel's flag.
const TRAVEL_FLAG: u8 = 1;
/// The guild level the travel button needs.
const TRAVEL_LEVEL: u32 = 0x28;
/// The invitation lists' headers by kind.
const LIST_HEADERS: [u32; 3] = [0x205, 0x212, 0x6c4f];
/// The accept button's labels: a guest invitation's, the others'.
const ACCEPT_GUEST: u32 = 0x206;
const ACCEPT: u32 = 0x210;
/// The author line (text `0x243` with the author as param 7).
const MOTD_AUTHOR: u32 = 0x243;
/// The rank that may edit the MOTD and see the member menus (`> 3`).
const OFFICER: u8 = grank::OFFICER;

/// A confirmed action waiting on the confirm.
#[derive(Clone)]
struct Action {
    transaction: Transaction,
    operand: OwnedOperand,
    label: Vec<u16>,
    /// The invite box to clear once sent.
    invite: Option<u8>,
}

/// No name in a log.
impl std::fmt::Debug for Action {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Action")
            .field("transaction", &self.transaction)
            .finish_non_exhaustive()
    }
}

/// [`Operand`] with its own storage.
#[derive(Clone)]
enum OwnedOperand {
    Name(Vec<u16>),
    Invitation([u8; 16], u8),
    Guild(u16),
    None,
}

impl OwnedOperand {
    fn borrow(&self) -> Operand<'_> {
        match self {
            Self::Name(n) => Operand::Name(n),
            Self::Invitation(g, k) => Operand::Invitation(*g, *k),
            Self::Guild(g) => Operand::Guild(*g),
            Self::None => Operand::None,
        }
    }
}

/// The window, the guild table it shows, and the sends.
#[derive(Debug, Default)]
pub(crate) struct GuildHost {
    table: Option<GuildTable>,
    seen: Option<u64>,
    own_name: Option<WireText>,
    window: Option<GuildWindow>,
    /// The page, kept across opens.
    page: usize,
    /// Pref `0x67` at the last toggle: the window's pin.
    pinning: bool,
    /// The collapsed ranks, kept across opens.
    collapsed: BTreeSet<u8>,
    /// The alliance page's, by alliance rank.
    collapsed_allies: BTreeSet<u8>,
    ledger: gw::Ledger,
    responses: Vec<(u32, u8)>,
    pending: Option<Action>,
    orders: Vec<GameOrder>,
    notices: Vec<Vec<u16>>,
    /// Whispers to open: character names, never logged.
    whispers: Vec<Vec<u16>>,
    wires: WirePool,
    gold: u32,
    /// The nav's travel button was pressed (it disables itself).
    travelled: bool,
    /// Taken notifies waiting for the frame.
    queued: Vec<GuildNotify>,
    /// The open member menu's entry texts, kept in the
    /// string service until the next menu or a pick (as the friends menu's:
    /// the view's sweep released them the frame they were made).
    menu: Vec<Vec<u16>>,
    /// The title hotkey's label (action `0xba`).
    hotkey: Option<eden_ui::game::text::LabelText>,
    /// The capes' pictures.
    capes: Capes,
    /// The current map and its instance's map type
    /// ([`GuildHost::set_mission`]).
    mission: Option<(u32, Option<u32>)>,
    /// The current map's world
    /// ([`GuildHost::set_world`]).
    world: Option<u32>,
}

/// The world no guild hall is travelled to from: pre-Searing Ascalon (while
/// observing, the world of the last map played counts). Ascalon City (148) and
/// Lakeside County (146) before the Searing are world 1, Ascalon City after it
/// (81) and Lion's Arch (55) world 0.
const NO_HALL_WORLD: u32 = 1;

/// The travel button's label outside the player's own hall.
const TRAVEL_TEXT: u32 = 0x1ff;
/// Its label in the player's own hall.
const LEAVE_HALL_TEXT: u32 = 0x200;

/// `text` as a literal string's coded units.
pub(crate) fn literal(text: &[u16]) -> Option<Vec<u16>> {
    coded(LITERAL, &[(7, Arg::Literal(text))])
}

impl GuildHost {
    /// The session's guild table when it changed, its responses, and the
    /// controlled agent's name.
    pub(crate) fn pump(&mut self, world: &SessionWorld, controlled: Option<u32>) {
        let (table, responses, arrived) = world.guild_snapshot(self.seen);
        self.notices.extend(
            arrived
                .iter()
                .filter_map(|i| gw::invitation_line(i.kind, &i.guild.0, &i.inviter.0)),
        );
        if let Some(t) = table {
            self.seen = Some(t.generation());
            self.table = Some(t);
        }
        self.responses.extend(responses);
        self.own_name = controlled.and_then(|a| world.coded_name(a));
    }

    /// The map now (`map`) and its instance's map type (`kind`).
    pub(crate) fn set_mission(&mut self, map: Option<u32>, kind: Option<u32>) {
        let map = map.unwrap_or(0);
        // A press disables the travel button, and a map load enables it again (labelled for the
        // new map). Assumed: the client does so after every map load.
        if self.mission.is_some_and(|(m, _)| m != map) {
            self.travelled = false;
        }
        self.mission = Some((map, kind));
    }

    /// The map's world (the mission's world), `None` when
    /// the table does not have it.
    pub(crate) const fn set_world(&mut self, world: Option<u32>) {
        self.world = world;
    }

    /// The current map's world ([`Self::set_world`]).
    pub(in crate::world_ui) const fn world(&self) -> Option<u32> {
        self.world
    }

    /// The guild-hall travel test ([`NO_HALL_WORLD`]). Like the client, Eden
    /// hides the travel button when it fails (and below guild level `0x28`); it
    /// draws no disabled one.
    pub(crate) fn can_travel_hall(&self) -> bool {
        self.world != Some(NO_HALL_WORLD)
    }

    /// The map [`GuildHost::set_mission`] last took (`None` before
    /// any).
    #[allow(clippy::option_option, reason = "not a guild map / none / a map")]
    pub(crate) fn mission_map(&self) -> Option<Option<u32>> {
        self.mission.map(|(map, _)| (map != 0).then_some(map))
    }

    /// The current map's type ([`GuildHost::set_mission`]).
    pub(crate) fn map_type(&self) -> Option<u32> {
        self.mission.and_then(|(_, kind)| kind)
    }

    /// In my guild hall: a guild-hall map
    /// and the player no guest there (`GuildTable::in_my_guild_hall`).
    pub(crate) fn in_my_guild_hall(&self) -> bool {
        let kind = self.mission.and_then(|(_, kind)| kind);
        self.table
            .as_ref()
            .zip(kind)
            .is_some_and(|(t, kind)| t.in_my_guild_hall(kind))
    }

    /// The guilds the Help window lists: the alliance's, then those that
    /// sent an invitation, each name once. Never logged.
    pub(crate) fn known_names(&self) -> Vec<Vec<u16>> {
        let Some(table) = self.table.as_ref() else {
            return Vec::new();
        };
        let roster = table.roster();
        let allies = roster.alliance().iter();
        let allies = allies.filter_map(|a| Some(&table.record(a.guild)?.name));
        let hosts = roster.invitations().iter().map(|i| &i.guild);
        let mut names: Vec<Vec<u16>> = Vec::new();
        for name in allies.chain(hosts) {
            let name: Vec<u16> = name.0.iter().copied().take_while(|&u| u != 0).collect();
            if !name.is_empty() && !names.contains(&name) {
                names.push(name);
            }
        }
        names
    }

    /// The own guild's level, 0 without a record.
    pub(crate) fn own_level(&self) -> u32 {
        self.table
            .as_ref()
            .and_then(|t| t.own())
            .map_or(0, |r| r.level)
    }

    /// The gold for the invite box's check and its cost's colour.
    pub(crate) const fn set_gold(&mut self, gold: u32) {
        self.gold = gold;
    }

    /// The bound action: toggles the window (with the pin when `pinning`,
    /// pref `0x67`). `true` when it was the toggle.
    pub(crate) fn key(&mut self, tree: &mut Tree, action: u16, pinning: bool) -> bool {
        if action != TOGGLE_GUILD {
            return false;
        }
        self.pinning = pinning;
        if let Some(w) = self.window.take() {
            w.close(tree);
        } else {
            self.travelled = false;
            // A new window: the nav with a guild, else the invitations page.
            let view = GuildView {
                guilded: self.table.as_ref().is_some_and(GuildTable::has_guild),
                ..GuildView::default()
            };
            let w = GuildWindow::open(tree, &view, self.page);
            eden_ui::game::widgets::window_frame::show_pin(tree, w.window, self.pinning);
            self.window = Some(w);
        }
        true
    }

    /// The window lays out again with the strings measured.
    pub(crate) fn layout(
        &mut self,
        tree: &mut Tree,
        forms: Option<&eden_client::ui_forms::UiForms>,
        res: &mut eden_ui::game::Resources,
    ) {
        if let Some(w) = &self.window {
            w.layout(tree, forms, Some(res));
            self.capes.step(res);
        } else {
            self.capes.rest();
        }
    }

    /// The sends since the last call.
    pub(crate) fn take_orders(&mut self) -> Vec<GameOrder> {
        std::mem::take(&mut self.orders)
    }

    /// The channel-10 lines (the OK response, a new invitation) since the last call.
    pub(crate) fn take_notices(&mut self) -> Vec<Vec<u16>> {
        std::mem::take(&mut self.notices)
    }

    /// The whispers opened since the last call (character names).
    pub(crate) fn take_whispers(&mut self) -> Vec<Vec<u16>> {
        std::mem::take(&mut self.whispers)
    }

    /// The client's own rank.
    fn rank(&self) -> u8 {
        self.table.as_ref().map_or(0, GuildTable::rank)
    }

    /// The title hotkey's label.
    pub(crate) fn set_hotkey(&mut self, key: Option<eden_ui::game::text::LabelText>) {
        self.hotkey = key;
    }

    /// One frame: the taken notifies, the responses, then the open window
    /// follows the table.
    pub(crate) fn frame(&mut self, tree: &mut Tree, service: &mut StringService) {
        for n in std::mem::take(&mut self.queued) {
            self.act(tree, service, n);
        }
        for (trans, code) in std::mem::take(&mut self.responses) {
            self.respond(tree, service, trans, code);
        }
        let guilded = self.table.as_ref().is_some_and(GuildTable::has_guild);
        if let Some(w) = self.window.as_mut()
            && w.guilded() != guilded
        {
            // A guild gained or lost rebuilds the window.
            if let Some(old) = self.window.take() {
                old.close(tree);
            }
            let view = GuildView {
                guilded,
                ..GuildView::default()
            };
            let w = GuildWindow::open(tree, &view, self.page);
            eden_ui::game::widgets::window_frame::show_pin(tree, w.window, self.pinning);
            self.window = Some(w);
        }
        if self.window.is_none() {
            return;
        }
        // The title hotkey set (" [G]").
        if let Some(w) = self.window.as_ref() {
            w.set_hotkey(tree, self.hotkey.clone());
        }
        let view = self.view(service);
        for units in &self.menu {
            self.wires.keep(units.clone());
        }
        self.wires.sweep(service);
        if let Some(w) = self.window.as_mut() {
            w.update(tree, &view);
        }
    }

    /// A response: 0 → the OK response's line, else the error response's box;
    /// an unknown transaction is dropped.
    fn respond(&mut self, tree: &mut Tree, service: &mut StringService, trans: u32, code: u8) {
        let Some(p) = self.ledger.respond(trans) else {
            return;
        };
        tracing::info!(
            transaction = ?p.transaction,
            trans,
            code,
            "guild window: response"
        );
        if code == gw::RESPONSE_OK {
            if let Some(line) = gw::labelled(p.transaction.ok_text(), &p.label) {
                self.notices.push(line);
            }
            return;
        }
        self.show_error(
            tree,
            service,
            gw::respond_error(p.transaction, code),
            &p.label,
        );
    }

    /// The error message box with `error` for `label`.
    fn show_error(
        &mut self,
        tree: &mut Tree,
        service: &mut StringService,
        error: ErrorText,
        label: &[u16],
    ) {
        let Some(key) = self.wires.key(service, gw::error_units(error, label)) else {
            return;
        };
        if let Some(w) = self.window.as_mut() {
            w.open_box(tree, key, &[gw::ERROR_BUTTON], true);
        }
    }

    /// Builds the view from the table.
    fn view(&mut self, service: &mut StringService) -> GuildView {
        let in_hall = self.in_my_guild_hall();
        let can_travel = self.can_travel_hall();
        let Some(table) = self.table.as_ref() else {
            return GuildView::default();
        };
        let rank = table.rank();
        let own = table.own();
        let level = own.map_or(0, |r| r.level);
        let mut view = GuildView {
            guilded: table.has_guild(),
            gold: self.gold,
            ..GuildView::default()
        };
        // The capes: each listed guild's in its row, the own guild's behind the
        // roster and the leading guild's behind the alliance page.
        let backdrops = [
            own.map(|r| r.index).filter(|_| table.has_guild()),
            table.alliance_leader(),
        ]
        .map(|g| g.and_then(|g| cape_of(table, g)).map(Cape::backdrop));
        [view.cape, view.alliance.cape] = backdrops.map(|c| c.map(Cape::key));
        self.capes.want(
            table
                .alliance()
                .iter()
                .filter_map(|a| cape_of(table, a.guild))
                .map(Cape::row)
                .chain(backdrops.into_iter().flatten())
                .collect(),
        );
        let wires = &mut self.wires;
        if let Some(r) = own {
            view.title = wires.key(service, gw::guild_title(&r.name.0, &r.tag.0));
            let territory = r.territory.and_then(|t| gw::territory_name(i32::from(t)));
            let faction = (r.faction != gw::NO_FACTION)
                .then(|| gw::faction_name(r.faction))
                .flatten();
            view.status = territory.and_then(|territory| {
                wires.key(
                    service,
                    gw::nav_status(
                        r.rating,
                        r.faction_points,
                        r.entry_points,
                        territory,
                        r.ladder,
                        faction,
                    ),
                )
            });
            // Shown above level `0x27` in a world a hall is travelled to from
            // (not pre-Searing). It is labelled `0x200` in the player's own
            // hall.
            let text = if in_hall {
                LEAVE_HALL_TEXT
            } else {
                TRAVEL_TEXT
            };
            view.travel = (level >= TRAVEL_LEVEL && can_travel).then_some(TravelView {
                text,
                enabled: !self.travelled,
            });
        }
        let now = Instant::now();
        self.roster_categories(&mut view, service, rank, level, now);
        self.motd_and_history(&mut view, service, rank);
        self.invitations(&mut view, service, rank, can_travel, now);
        self.alliance(&mut view, service, rank, (can_travel, in_hall), now);
        view
    }

    /// The roster: one category per rank, in rank order.
    fn roster_categories(
        &mut self,
        view: &mut GuildView,
        service: &mut StringService,
        rank: u8,
        level: u32,
        now: Instant,
    ) {
        let Some(table) = self.table.as_ref() else {
            return;
        };
        let roster = table.roster();
        let wires = &mut self.wires;
        let mut ranks: Vec<u8> = roster.members().iter().map(|m| m.rank).collect();
        // At officer rank the invited and guest categories stand even when empty, for
        // their invite boxes (Assumed).
        if rank >= OFFICER {
            ranks.extend([grank::INVITED, grank::GUEST]);
        }
        ranks.sort_by_key(|&r| gw::category_order(r));
        ranks.dedup();
        for r in ranks {
            let mut members: Vec<&eden_link::guild::roster::Member> =
                roster.members().iter().filter(|m| m.rank == r).collect();
            // OURS: online first, by name; then the most
            // recently online (`logon_minutes` aged by the time since
            // `stamped`), ties by name.
            let away = |m: &eden_link::guild::roster::Member| {
                (m.status == 0).then(|| {
                    u64::from(m.logon_minutes)
                        .saturating_mul(60)
                        .saturating_add(now.duration_since(m.stamped).as_secs())
                })
            };
            members.sort_by(|a, b| {
                away(a)
                    .cmp(&away(b))
                    .then_with(|| a.current.0.cmp(&b.current.0))
            });
            let count = u32::try_from(members.len()).unwrap_or(u32::MAX);
            let online =
                u32::try_from(members.iter().filter(|m| m.status != 0).count()).unwrap_or(u32::MAX);
            let header = wires.key(service, gw::category_header(r, online, count));
            let rows = members
                .iter()
                .map(|m| {
                    let since =
                        u32::try_from(now.duration_since(m.stamped).as_secs()).unwrap_or(u32::MAX);
                    let status = gw::member_status(m.status, m.logon_minutes, since);
                    MemberRowView {
                        key: member_key(&m.name.0),
                        name: wires
                            .key(service, literal(&m.current.0))
                            .unwrap_or_else(|| StringKey::Id(gw::generic_text())),
                        status: (r != grank::INVITED).then(|| status.text.key()).flatten(),
                        online: status.online,
                        invited: r == grank::INVITED,
                    }
                })
                .collect();
            view.categories.push(CategoryView {
                rank: r,
                header,
                collapsed: self.collapsed.contains(&r),
                help: gw::category_help(r, rank, level),
                invite: gw::category_invite(r, rank, level).and_then(invite_box),
                rows,
            });
        }
    }

    /// The MOTD and the history.
    fn motd_and_history(&mut self, view: &mut GuildView, service: &mut StringService, rank: u8) {
        let Some(table) = self.table.as_ref() else {
            return;
        };
        let roster = table.roster();
        let wires = &mut self.wires;
        // The MOTD.
        let (motd, author) = roster.motd();
        view.motd = MotdView {
            text: motd.0.clone(),
            author: if author.0.first().is_some_and(|&u| u != 0) {
                wires.key(service, coded(MOTD_AUTHOR, &[(7, Arg::Literal(&author.0))]))
            } else {
                None
            },
            can_edit: rank >= OFFICER,
        };
        // The history, newest first. Each row's date (`287`'s small date-time).
        view.history_dates = roster
            .events()
            .iter()
            .rev()
            .map(|e| eden_client::guild_window::history_date(e.time))
            .collect();
        view.history = roster
            .events()
            .iter()
            .rev()
            .filter_map(|e| {
                let mut units = e.text.0.clone();
                if units.last() != Some(&0) {
                    units.push(0);
                }
                wires.key(service, Some(units))
            })
            .collect();
    }

    /// The invitation lists.
    fn invitations(
        &mut self,
        view: &mut GuildView,
        service: &mut StringService,
        rank: u8,
        can_travel: bool,
        now: Instant,
    ) {
        let Some(table) = self.table.as_ref() else {
            return;
        };
        let roster = table.roster();
        let wires = &mut self.wires;
        // The invitations: guilded, the guest list; else member then guest.
        let kinds: &[u8] = if view.guilded {
            &[invite_kind::GUEST]
        } else {
            &[invite_kind::MEMBER, invite_kind::GUEST]
        };
        view.incoming = kinds
            .iter()
            .map(|&k| invite_list(roster, wires, service, k, rank, can_travel, now))
            .collect();
    }

    /// The alliance page.
    fn alliance(
        &mut self,
        view: &mut GuildView,
        service: &mut StringService,
        rank: u8,
        (can_travel, in_hall): (bool, bool),
        now: Instant,
    ) {
        let Some(table) = self.table.as_ref() else {
            return;
        };
        let own = table.own();
        let roster = table.roster();
        let wires = &mut self.wires;
        let leader = table.alliance_leader();
        let own_index = own.map(|r| r.index);
        let nothing_chosen = gw::AllyFacts {
            own: false,
            chosen: false,
            invited: false,
            leader: false,
            level: 0,
            leads: rank == grank::LEADER && leader.is_some() && leader == own_index,
            my_rank: rank,
            in_hall,
            can_travel,
            idle: !self.ledger.ally_pending(),
        };
        let (level, faction) = own.map_or((0, gw::NO_FACTION), |r| (r.level, r.faction));
        let leads = nothing_chosen.leads;
        let allies = table.alliance();
        let ally = |wires: &mut WirePool,
                    service: &mut StringService,
                    a: &eden_link::guild::roster::AllianceMember| {
            let record = table.record(a.guild);
            let invited = a.rank == ally_rank::INVITED;
            AllyView {
                key: u32::from(a.guild),
                title: record
                    .and_then(|r| wires.key(service, gw::guild_title(&r.name.0, &r.tag.0)))
                    .unwrap_or_else(|| StringKey::Id(gw::generic_text())),
                faction: gw::ally_points(record.map_or(0, |r| r.faction_points))
                    .unwrap_or_else(|| StringKey::Id(gw::generic_text())),
                joined: wires.key(service, gw::ally_joined(a.value, invited)),
                cape: cape_of(table, a.guild).map(|t| Cape::row(t).key()),
                buttons: gw::ally_buttons(gw::AllyFacts {
                    own: Some(a.guild) == own_index,
                    chosen: true,
                    invited,
                    leader: a.rank == ally_rank::LEADER,
                    level: record.map_or(0, |r| r.level),
                    ..nothing_chosen
                }),
            }
        };
        let categories = [ally_rank::LEADER, ally_rank::MEMBER, ally_rank::INVITED]
            .into_iter()
            .filter_map(|rank| {
                let rows: Vec<AllyView> = allies
                    .iter()
                    .filter(|a| a.rank == rank)
                    .map(|a| ally(wires, service, a))
                    .collect();
                let invited = rank == ally_rank::INVITED;
                // The leading guild's leader has the invitees' place, for the
                // invite box, with nobody asked yet.
                if rows.is_empty() && !(invited && leads) {
                    return None;
                }
                let count = u32::try_from(rows.len()).unwrap_or(u32::MAX);
                Some(CategoryView {
                    rank,
                    header: wires.key(service, gw::ally_header(rank, count)),
                    collapsed: self.collapsed_allies.contains(&rank),
                    help: invited.then(|| gw::ally_help(leads, level, faction)),
                    invite: (invited && gw::ally_invite(leads, level, faction))
                        .then(|| invite_box(invite_kind::GUILD))
                        .flatten(),
                    rows,
                })
            })
            .collect();
        view.alliance = AllianceView {
            cape: view.alliance.cape,
            categories,
            buttons: gw::ally_buttons(nothing_chosen),
            invites: roster
                .invitations()
                .iter()
                .any(|i| i.kind == invite_kind::GUILD)
                .then(|| {
                    let kind = invite_kind::GUILD;
                    invite_list(roster, wires, service, kind, rank, can_travel, now)
                }),
        };
    }

    /// A notify for the window. `true` when taken; its action runs at the
    /// next frame (which has the string service).
    pub(crate) fn on_notify(&mut self, tree: &mut Tree, n: Notify) -> bool {
        let Some(w) = self.window.as_mut() else {
            return false;
        };
        match w.notify(tree, n) {
            GuildNotify::Pass(_) => false,
            other => {
                self.queued.push(other);
                true
            }
        }
    }

    /// One taken notify's action.
    #[allow(
        clippy::too_many_lines,
        reason = "one dispatch over the window's actions"
    )]
    fn act(&mut self, tree: &mut Tree, service: &mut StringService, n: GuildNotify) {
        match n {
            GuildNotify::Pass(_) | GuildNotify::Consumed | GuildNotify::ErrorOk => {}
            GuildNotify::Closed => {
                if let Some(w) = self.window.take() {
                    w.close(tree);
                }
            }
            GuildNotify::Page(p) => self.page = p,
            GuildNotify::Travel => {
                self.travelled = true;
                // In the player's own hall: leave it (`CtoS 178 {1}`), else
                // travel to the hall.
                if self.in_my_guild_hall() {
                    self.leave_hall();
                } else if let Some(t) = self.table.as_ref().filter(|t| t.has_guild()) {
                    tracing::info!("guild window: hall travel queued");
                    self.orders.push(GameOrder::TravelGuildHall {
                        guild: GuidBytes(*t.guild_guid().as_bytes()),
                        flag: TRAVEL_FLAG,
                    });
                }
            }
            GuildNotify::Toggle(r) => {
                if !self.collapsed.remove(&r) {
                    self.collapsed.insert(r);
                }
            }
            GuildNotify::ToggleAllies(r) => {
                if !self.collapsed_allies.remove(&r) {
                    self.collapsed_allies.insert(r);
                }
            }
            GuildNotify::MenuOpen { row } => self.open_menu(tree, service, row),
            GuildNotify::MenuPick { row, value } => self.pick(tree, service, row, value),
            GuildNotify::Invite { kind, name } => self.invite(tree, service, kind, name.0),
            GuildNotify::PromptYes => {
                if let Some(a) = self.pending.take() {
                    self.execute(tree, service, &a);
                }
            }
            GuildNotify::PromptNo => self.pending = None,
            GuildNotify::MotdSubmit(text) => {
                // The message of the day (rank ≥ 4).
                if self.rank() >= OFFICER {
                    tracing::info!(trans = 0, "guild window: CtoS 190 SetMotd sent");
                    self.orders.push(
                        gw::GuildOrder::SetMotd {
                            trans: 0,
                            text: gw::MotdText::new(&text.0),
                        }
                        .game_order(),
                    );
                }
            }
            GuildNotify::Accept { kind, row } => self.answer(tree, service, kind, row, true),
            GuildNotify::Decline { kind, row } => self.answer(tree, service, kind, row, false),
            GuildNotify::Ally { code, row } => self.ally(tree, service, code, row),
        }
    }

    /// Leaves the own guild's hall.
    fn leave_hall(&mut self) {
        tracing::info!("guild window: leave guild hall queued");
        self.orders
            .push(GameOrder::TravelMissionLogin { flag: TRAVEL_FLAG });
    }

    /// The member behind row `row`.
    fn member(&self, row: u32) -> Option<&eden_link::guild::roster::Member> {
        self.table
            .as_ref()?
            .roster()
            .members()
            .iter()
            .find(|m| member_key(&m.name.0) == row)
    }

    /// Each roster member's invited and current names and
    /// whether it is the player's own row (the Obfuscator's roster walk).
    pub(crate) fn roster_names(&self) -> Vec<(Vec<u16>, Vec<u16>, bool)> {
        self.table.as_ref().map_or_else(Vec::new, |t| {
            t.roster()
                .members()
                .iter()
                .map(|m| {
                    (
                        m.name.0.clone(),
                        m.current.0.clone(),
                        self.is_own(&m.current.0),
                    )
                })
                .collect()
        })
    }

    /// Whether `member` is the player's own row.
    fn is_own(&self, current: &[u16]) -> bool {
        self.own_name
            .as_ref()
            .is_some_and(|own| player_name(current).as_ref() == Some(own))
    }

    /// The member menu's entries for `row`.
    fn open_menu(&mut self, tree: &mut Tree, service: &mut StringService, row: u32) {
        let Some(m) = self.member(row) else {
            return;
        };
        let rank = self.rank();
        let own_record = self.table.as_ref().and_then(GuildTable::own);
        let guild_name = own_record.map_or_default(|r| r.name.0.clone());
        let leads = self.table.as_ref().is_some_and(|t| {
            let leader = t.alliance_leader();
            leader.is_some()
                && leader == own_record.map(|r| r.index)
                && t.roster().alliance().len() > 1
        });
        let facts = RowFacts {
            rank: m.rank,
            online: m.status != 0,
            own: self.is_own(&m.current.0),
            leads_alliance: leads,
        };
        let current = m.current.0.clone();
        let members = self
            .table
            .as_ref()
            .map_or(0, |t| t.roster().members().len());
        self.menu.clear();
        let entries: Vec<(u32, StringKey, bool)> = gw::member_menu(rank, facts, members)
            .into_iter()
            .filter_map(|e| {
                let units = match e.arg {
                    MenuArg::None => coded(e.text, &[]),
                    MenuArg::Name => coded(e.text, &[(7, Arg::Literal(&current))]),
                    MenuArg::Guild => coded(e.text, &[(7, Arg::Literal(&guild_name))]),
                };
                self.menu.extend(units.clone());
                Some((e.value, self.wires.key(service, units)?, e.enabled))
            })
            .collect();
        if let Some(w) = self.window.as_mut() {
            w.open_menu(tree, row, &entries);
        }
    }

    /// A menu pick: a whisper to the member's current character, else the
    /// transaction, through its confirm when it has one.
    fn pick(&mut self, tree: &mut Tree, service: &mut StringService, row: u32, value: u32) {
        self.menu.clear();
        if value == gw::MENU_WHISPER {
            let current = self.member(row).map(|m| m.current.0.clone());
            self.whispers.extend(current);
            return;
        }
        let Some(t) = Transaction::from_id(value) else {
            return;
        };
        let Some(m) = self.member(row) else {
            return;
        };
        let action = Action {
            transaction: t,
            operand: OwnedOperand::Name(m.name.0.clone()),
            label: m.current.0.clone(),
            invite: None,
        };
        self.ask(tree, service, action);
    }

    /// Runs `action`, through its confirm when it has one.
    fn ask(&mut self, tree: &mut Tree, service: &mut StringService, action: Action) {
        match action.transaction.prompt() {
            Some(p) => {
                let units = if p.named {
                    coded(p.text, &[(7, Arg::Literal(&action.label))])
                } else {
                    coded(p.text, &[])
                };
                self.confirm(tree, service, units, action);
            }
            None => self.execute(tree, service, &action),
        }
    }

    /// Opens the confirm for `action`.
    fn confirm(
        &mut self,
        tree: &mut Tree,
        service: &mut StringService,
        units: Option<Vec<u16>>,
        action: Action,
    ) {
        let Some(key) = self.wires.key(service, units) else {
            return;
        };
        self.pending = Some(action);
        if let Some(w) = self.window.as_mut() {
            w.open_box(tree, key, &gw::PROMPT_BUTTONS, false);
        }
    }

    /// The invite box's `+` (the invite prompt): the gold check, then the
    /// confirm.
    fn invite(&mut self, tree: &mut Tree, service: &mut StringService, kind: u8, name: Vec<u16>) {
        let Some(spec) = gw::invite_spec(kind) else {
            return;
        };
        if self.gold < spec.gold {
            let units =
                gw::invite_text(spec.gold_error, spec.gold.saturating_sub(self.gold), &name);
            if let Some(key) = self.wires.key(service, units)
                && let Some(w) = self.window.as_mut()
            {
                w.open_box(tree, key, &[gw::ERROR_BUTTON], true);
            }
            return;
        }
        let units = gw::invite_text(spec.prompt, spec.gold, &name);
        let action = Action {
            transaction: spec.transaction,
            operand: OwnedOperand::Name(name.clone()),
            label: name,
            invite: Some(kind),
        };
        self.confirm(tree, service, units, action);
    }

    /// An invitation's accept or decline.
    fn answer(
        &mut self,
        tree: &mut Tree,
        service: &mut StringService,
        kind: u8,
        row: u32,
        accept: bool,
    ) {
        let Some(i) = self.table.as_ref().and_then(|t| {
            t.roster()
                .invitations()
                .iter()
                .find(|i| invitation_key(i.key.as_bytes(), i.kind) == row)
                .cloned()
        }) else {
            return;
        };
        if accept && kind == invite_kind::GUEST {
            // On accept, a guest invitation travels to the guild's hall.
            tracing::info!("guild window: guest hall travel queued");
            self.orders.push(GameOrder::TravelGuildHall {
                guild: GuidBytes(*i.key.as_bytes()),
                flag: TRAVEL_FLAG,
            });
            return;
        }
        let t = match (kind, accept) {
            (invite_kind::GUILD, true) => Transaction::AcceptAlliance,
            (invite_kind::GUILD, false) => Transaction::DeclineAlliance,
            (_, true) => Transaction::AcceptMember,
            (_, false) => Transaction::DeclineMember,
        };
        let action = Action {
            transaction: t,
            operand: OwnedOperand::Invitation(*i.key.as_bytes(), i.kind),
            label: i.guild.0.clone(),
            invite: None,
        };
        self.execute(tree, service, &action);
    }

    /// An alliance button.
    fn ally(&mut self, tree: &mut Tree, service: &mut StringService, code: u32, row: Option<u32>) {
        let ally = row.and_then(|r| {
            let t = self.table.as_ref()?;
            let a = t.alliance().into_iter().find(|a| u32::from(a.guild) == r)?;
            let name = t.record(a.guild).map_or_default(|r| r.name.0.clone());
            Some((a.guild, *a.key.as_bytes(), name))
        });
        let action = match (code, ally) {
            (ally_button::KICK, Some((guild, _, name))) => Action {
                transaction: Transaction::KickGuild,
                operand: OwnedOperand::Guild(guild),
                label: name,
                invite: None,
            },
            (ally_button::LEAVE, _) => Action {
                transaction: Transaction::LeaveAlliance,
                operand: OwnedOperand::None,
                label: Vec::new(),
                invite: None,
            },
            (ally_button::RESCIND, Some((_, _, name))) => Action {
                transaction: Transaction::UninviteGuild,
                operand: OwnedOperand::Name(name.clone()),
                label: name,
                invite: None,
            },
            (ally_button::LEAVE_HALL, _) => {
                self.leave_hall();
                return;
            }
            (ally_button::VISIT_HALL, Some((_, key, _))) => {
                tracing::info!("guild window: ally hall travel queued");
                self.orders.push(GameOrder::TravelGuildHall {
                    guild: GuidBytes(key),
                    flag: TRAVEL_FLAG,
                });
                return;
            }
            _ => return,
        };
        self.ask(tree, service, action);
    }

    /// Runs a transaction: the rank gate (refused locally with `0x19`), else a
    /// transaction id and the send.
    fn execute(&mut self, tree: &mut Tree, service: &mut StringService, a: &Action) {
        let t = a.transaction;
        if !t.allowed(self.rank()) {
            self.show_error(
                tree,
                service,
                gw::respond_error(t, gw::LOCAL_REFUSAL),
                &a.label,
            );
            return;
        }
        let trans = self.ledger.begin(t, &a.label);
        let Some(order) = gw::order(t, a.operand.borrow(), trans) else {
            let _ = self.ledger.respond(trans);
            return;
        };
        tracing::info!(
            ctos = order.opcode(),
            trans,
            transaction = ?t,
            "guild window: CtoS sent"
        );
        self.orders.push(order.game_order());
        if let (Some(kind), Some(w)) = (a.invite, self.window.as_ref()) {
            w.clear_invite(tree, kind);
        }
    }
}

/// `guild`'s cape; none below the level a cape needs.
fn cape_of(table: &GuildTable, guild: u16) -> Option<GuildTabard> {
    shown_cape(false, guild, |g| table.record(g).map(|r| (r.level, r.cape)))
}

/// The shot pages' made-up cape designs, by row.
const SHOT_CAPES: [GuildTabard; 2] = [
    super::shot::EMBLEMER_DESIGN,
    GuildTabard {
        background_colour: 0x8f,
        emblem_colour: 0x1c,
        emblem: 12,
        ..super::shot::EMBLEMER_DESIGN
    },
];

/// Builds the shot pages' capes.
pub(super) fn stage_shot_capes(res: &mut eden_ui::game::Resources) {
    let [own, other] = SHOT_CAPES;
    for cape in [Cape::row(own), Cape::backdrop(own), Cape::row(other)] {
        if !res.image_known(cape.key()) {
            capes::stage(res, cape);
        }
    }
}

/// The invitations of `kind`, with the buttons `rank` has for them.
fn invite_list(
    roster: &eden_link::guild::roster::Roster,
    wires: &mut WirePool,
    service: &mut StringService,
    kind: u8,
    rank: u8,
    can_travel: bool,
    now: Instant,
) -> InviteListView {
    let since_ms =
        |at: Instant| u64::try_from(now.duration_since(at).as_millis()).unwrap_or(u64::MAX);
    InviteListView {
        kind,
        header: LIST_HEADERS
            .get(usize::from(kind))
            .copied()
            .unwrap_or_else(gw::generic_text),
        accept: match kind {
            invite_kind::GUILD => (rank == grank::LEADER).then_some(ACCEPT),
            // A guest list's accept is shown by the guild-hall travel test;
            // hidden, the list has no button row.
            invite_kind::GUEST => can_travel.then_some(ACCEPT_GUEST),
            _ => Some(ACCEPT),
        },
        decline: match kind {
            invite_kind::GUILD => rank == grank::LEADER,
            invite_kind::GUEST => false,
            _ => true,
        },
        rows: roster
            .invitations()
            .iter()
            .filter(|i| i.kind == kind)
            .map(|i| InvitationView {
                key: invitation_key(i.key.as_bytes(), i.kind),
                guild: wires
                    .key(service, gw::guild_title(&i.guild.0, &i.tag.0))
                    .unwrap_or_else(|| StringKey::Id(gw::generic_text())),
                inviter: wires
                    .key(service, gw::invited_by(&i.inviter.0, i.date))
                    .unwrap_or_else(|| StringKey::Id(gw::generic_text())),
                time: (kind == invite_kind::GUEST)
                    .then(|| gw::guest_time_left(i.age_minutes, since_ms(i.arrived)))
                    .flatten(),
            })
            .collect(),
    }
}

/// The invite box of the kind `kind`.
fn invite_box(kind: u8) -> Option<InviteBoxView> {
    let spec = gw::invite_spec(kind)?;
    Some(InviteBoxView {
        kind,
        gold: spec.gold,
        max_chars: spec.max_chars,
    })
}

/// A shot page's invented view (`hud::shot`, OURS): client strings stand in
/// for every coded one (the shot has no string service for wire text) —
/// names are profession names, the title a rank name. Returns the view, the
/// page and the confirm to open.
#[allow(clippy::too_many_lines, reason = "one invented view, page by page")]
pub(super) fn shot_view(page: &str) -> (GuildView, usize, Option<StringKey>) {
    use eden_ui::game::guild_window::{PAGE_ALLIANCE, PAGE_INVITES, PAGE_ROSTER, PAGE_STATUS};
    let name = |p: u8| {
        StringKey::Id(eden_client::profession_string_id(p).unwrap_or_else(gw::generic_text))
    };
    let row = |key: u32, p: u8, status: u32, minutes: u32, invited: bool| {
        let s = gw::member_status(status, minutes, 0);
        MemberRowView {
            key,
            name: name(p),
            status: (!invited).then(|| s.text.key()).flatten(),
            online: s.online,
            invited,
        }
    };
    let category = |rank: u8, rows: Vec<MemberRowView>| CategoryView {
        rank,
        header: Some(StringKey::Id(gw::category_name(rank))),
        collapsed: false,
        help: gw::category_help(rank, grank::LEADER, TRAVEL_LEVEL),
        invite: gw::category_invite(rank, grank::LEADER, TRAVEL_LEVEL).and_then(invite_box),
        rows,
    };
    let ally = |p: u8, date: u32, points: u32| AllyView {
        key: u32::from(p),
        title: name(p),
        faction: gw::ally_points(points).unwrap_or_else(|| StringKey::Id(gw::generic_text())),
        joined: (date != 0).then(|| gw::history_date(date)).flatten(),
        cape: SHOT_CAPES
            .get(usize::from(p).saturating_sub(1))
            .map(|&t| Cape::row(t).key()),
        buttons: vec![(ally_button::KICK, true), (ally_button::VISIT_HALL, true)],
    };
    let allies = |rank: u8, rows: Vec<AllyView>| CategoryView {
        rank,
        header: Some(StringKey::Id(0x1fb_u32.saturating_sub(u32::from(rank)))),
        collapsed: false,
        help: (rank == ally_rank::INVITED).then(|| gw::ally_help(true, TRAVEL_LEVEL, 4)),
        invite: (rank == ally_rank::INVITED)
            .then(|| invite_box(invite_kind::GUILD))
            .flatten(),
        rows,
    };
    let invitation = |key: u32, p: u8, guest: bool| InvitationView {
        key,
        guild: name(p),
        inviter: name(p.saturating_add(1)),
        time: guest.then(|| gw::guest_time_left(30, 0)).flatten(),
    };
    let guilded = page != "hud_guild_unguilded";
    let mut view = GuildView {
        guilded,
        // The roster's costs show short, the alliance's covered.
        gold: if page == "hud_guild_alliance" {
            100_000
        } else {
            0
        },
        title: Some(StringKey::Id(gw::category_name(grank::LEADER))),
        status: gw::territory_name(0).map(StringKey::Id),
        travel: Some(TravelView {
            text: 0x1ff,
            enabled: true,
        }),
        categories: vec![
            category(grank::LEADER, vec![row(1, 1, 1, 0, false)]),
            category(
                grank::OFFICER,
                vec![row(2, 2, 1, 0, false), row(3, 3, 0, 90, false)],
            ),
            category(
                grank::MEMBER,
                vec![row(4, 4, 2, 0, false), row(5, 5, 0, 4320, false)],
            ),
            category(grank::INVITED, vec![row(6, 6, 0, 0, true)]),
            category(grank::GUEST, vec![row(7, 7, 0, 30, false)]),
        ],
        cape: Some(Cape::backdrop(SHOT_CAPES[0]).key()),
        motd: MotdView {
            text: "Eden shot page: an invented message of the day."
                .encode_utf16()
                .collect(),
            author: Some(name(8)),
            can_edit: true,
        },
        history: vec![name(9), name(10)],
        history_dates: vec![
            eden_client::guild_window::history_date(46_306),
            eden_client::guild_window::history_date(46_224),
        ],
        incoming: Vec::new(),
        alliance: AllianceView {
            cape: Some(Cape::backdrop(SHOT_CAPES[0]).key()),
            categories: vec![
                allies(ally_rank::LEADER, vec![ally(1, 0, 1_250)]),
                allies(ally_rank::MEMBER, vec![ally(2, 46_224, 0)]),
                allies(ally_rank::INVITED, vec![ally(3, 46_306, 75)]),
            ],
            buttons: Vec::new(),
            invites: Some(InviteListView {
                kind: invite_kind::GUILD,
                header: LIST_HEADERS[0],
                accept: Some(ACCEPT),
                decline: true,
                rows: vec![invitation(11, 3, false)],
            }),
        },
    };
    let guest = InviteListView {
        kind: invite_kind::GUEST,
        header: LIST_HEADERS[1],
        accept: Some(ACCEPT_GUEST),
        decline: false,
        rows: vec![invitation(12, 4, true), invitation(13, 6, true)],
    };
    view.incoming = if guilded {
        vec![guest]
    } else {
        vec![
            InviteListView {
                kind: invite_kind::MEMBER,
                header: LIST_HEADERS[2],
                accept: Some(ACCEPT),
                decline: true,
                rows: vec![invitation(14, 8, false)],
            },
            guest,
        ]
    };
    let (page, confirm) = match page {
        "hud_guild_status" => (PAGE_STATUS, None),
        "hud_guild_invites" => (PAGE_INVITES, None),
        "hud_guild_alliance" => (PAGE_ALLIANCE, None),
        // The leave confirm over the roster.
        _ => (
            PAGE_ROSTER,
            (page == "hud_guild_roster")
                .then(|| {
                    Transaction::LeaveGuild
                        .prompt()
                        .map(|p| StringKey::Id(p.text))
                })
                .flatten(),
        ),
    };
    (view, page, confirm)
}

/// The in-game shot's guild page (`crate::ingame_shot`,
/// `EDEN_UI_INGAME_GUILD`): an **invented** table fed through the live
/// path — `GuildTable::apply` over `280`/`295`/`287`/`303`-shaped messages,
/// then the host's own view (wire strings through the string service, the
/// same `literal` / coded keys a session makes). Names are invented ASCII;
/// the history's template is `0x8101 0x2e7a` (`%str1%` the name). `page`: the
/// page index to show.
impl crate::world_ui::WorldUi {
    pub fn seed_shot_guild(&mut self, tree: &mut Tree, service: &mut StringService, page: usize) {
        use eden_link::game::{GuildKey, GuildMisc};
        use eden_link::guild::EncodedText;
        /// The invented history template (`287`'s id units).
        const EVENT_TEMPLATE: [u16; 2] = [0x8101, 0x2e7a];
        let text = |s: &str| EncodedText(s.encode_utf16().chain(std::iter::once(0)).collect());
        let event = |name: &str| {
            let mut units = EVENT_TEMPLATE.to_vec();
            units.push(0x0107);
            units.extend(name.encode_utf16());
            units.push(0x0001);
            EncodedText(units)
        };
        let member = |invited: &str, current: &str, rank: u8, status: u32| GuildMisc::MemberAdd {
            names: [text(invited), text(current), text("")],
            note: text(""),
            values: [0, 60, 0, status],
            byte: rank,
        };
        let messages = [
            GuildMisc::Assign {
                guild: 1,
                key: GuildKey::new([7; 16]),
                rank: grank::LEADER,
            },
            member("Eden Leader", "Eden Leader", grank::LEADER, 1),
            member("Eden Officer", "", grank::OFFICER, 0),
            member("Eden Member", "Eden Alt", grank::MEMBER, 1),
            GuildMisc::EventAdd {
                value: 1,
                text: event("Eden Member"),
            },
            GuildMisc::EventAdd {
                value: 2,
                text: event("Eden Officer"),
            },
            GuildMisc::Motd {
                text: text(
                    "Eden shot: an invented announcement, long enough to need a second line in the box.",
                ),
                author: text("Eden Leader"),
            },
        ];
        let mut table = GuildTable::default();
        for m in &messages {
            table.apply(m);
        }
        let host = &mut self.hud.guild;
        host.table = Some(table);
        host.page = page;
        let _ = host.key(tree, TOGGLE_GUILD, false);
        host.frame(tree, service);
        // Over every other window the shot opened.
        if let Some(w) = host.window.as_mut() {
            tree.raise_top_level(w.window);
            // The status page: the announcement being edited (its caret
            // and wrap).
            if page == eden_ui::game::guild_window::PAGE_STATUS {
                w.edit_motd(tree);
            }
        }
    }
}

/// A member's key: a hash of its name (the table's key), so a row keeps its
/// key while the roster reorders.
fn member_key(name: &[u16]) -> u32 {
    name.iter().fold(0x811c_9dc5u32, |h, &u| {
        (h ^ u32::from(u)).wrapping_mul(0x0100_0193)
    })
}

/// An invitation's key: its guild and kind.
fn invitation_key(guid: &[u8; 16], kind: u8) -> u32 {
    guid.iter()
        .chain(std::iter::once(&kind))
        .fold(0x811c_9dc5u32, |h, &b| {
            (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
        })
}

#[cfg(test)]
mod tests {
    use eden_client::ui_strings::StringService;
    use eden_link::game::GuildMisc;
    use eden_link::guild::{EncodedText, GuildTable};
    use eden_ui::game::{ScaleInputs, Tree, UiScale, UiScaleLevel};

    use super::{GuildHost, ally_button, gw, member_key};

    /// The member menu's Whisper asks for a whisper to the member's current
    /// character, not the guild record's name, and orders nothing. Catches the
    /// pick dropped or the wrong name.
    #[test]
    fn the_member_menus_whisper_names_the_current_character() {
        let units = |s: &str| s.encode_utf16().collect::<Vec<u16>>();
        let mut table = GuildTable::default();
        table.apply(&GuildMisc::MemberAdd {
            names: [
                EncodedText(units("Record Name")),
                EncodedText(units("Current Name")),
                EncodedText::default(),
            ],
            note: EncodedText::default(),
            values: [0, 0, 0, 1],
            byte: 1,
        });
        let mut host = GuildHost {
            table: Some(table),
            ..GuildHost::default()
        };
        let res = eden_ui::game::test_support::resources();
        let mut tree = Tree::new(UiScale::new(
            ScaleInputs::desktop(UiScaleLevel::Normal),
            &res.heights(0),
            [1280, 800],
        ));
        let mut service = StringService::unavailable();
        let row = member_key(&units("Record Name"));
        host.pick(&mut tree, &mut service, row, gw::MENU_WHISPER);
        assert_eq!(host.take_whispers(), [units("Current Name")]);
        assert!(host.take_whispers().is_empty(), "once");
        assert!(host.orders.is_empty(), "nothing on the wire");
    }

    /// The window is told the gold the character carries, which colours the
    /// invite costs. Catches every cost red at any gold.
    #[test]
    fn the_window_is_told_the_carried_gold() {
        let mut host = GuildHost {
            table: Some(GuildTable::default()),
            ..GuildHost::default()
        };
        host.set_gold(250);
        assert_eq!(host.view(&mut StringService::unavailable()).gold, 250);
    }

    /// A press disables the travel button until the next map load
    /// (`set_mission`'s note). Enter the
    /// hall: enabled again (labelled Leave Guild Hall); leave: enabled again;
    /// the same map again: unchanged. Fails when `set_mission` does not reset
    /// it.
    #[test]
    fn a_map_load_enables_the_guild_hall_button_again() {
        /// Map types: an outpost, a guild hall.
        const OUTPOST: u32 = 10;
        const GUILD_HALL: u32 = 4;
        let mut host = GuildHost::default();
        host.set_mission(Some(10), Some(OUTPOST));
        host.travelled = true;
        host.set_mission(Some(55), Some(GUILD_HALL));
        assert!(!host.travelled, "in the hall: a new nav, enabled");
        host.travelled = true;
        host.set_mission(Some(10), Some(OUTPOST));
        assert!(!host.travelled, "left the hall: enabled");
        host.travelled = true;
        host.set_mission(Some(10), Some(OUTPOST));
        assert!(host.travelled, "no map load: still disabled");
    }

    /// The guild-hall travel test is the map's world not being
    /// 1 (pre-Searing Ascalon); an unknown world travels. Catches the rule
    /// dropped or turned round.
    #[test]
    fn no_guild_hall_travel_from_the_pre_searing_world() {
        let mut host = GuildHost::default();
        assert!(host.can_travel_hall(), "no table: as before");
        host.set_world(Some(1));
        assert!(!host.can_travel_hall(), "pre-Searing");
        host.set_world(Some(0));
        assert!(host.can_travel_hall(), "Tyria after the Searing");
    }

    /// The Help window's guilds: the alliance's whose record is known, then
    /// the inviting ones, each name once. Catches a missing list, a doubled
    /// name or a guild met only as someone's tag.
    #[test]
    fn the_known_names_are_the_alliances_and_the_inviters() {
        use eden_link::game::{GuildData, GuildKey};
        let text = |s: &str| EncodedText(s.encode_utf16().chain([0]).collect());
        let key = |n: u16| GuildKey::new([u8::try_from(n).expect("small"); 16]);
        let mut table = GuildTable::default();
        for (guild, name) in [(1, "Aa"), (2, "Bb"), (3, "Cc")] {
            table.apply(&GuildMisc::Data {
                data: GuildData {
                    key: key(guild),
                    guild,
                    name: text(name),
                    tag: text("T"),
                    head: vec![1],
                    cape: ([0; 5], 0, 0),
                    tail: vec![1, 0, 0],
                },
                full: false,
            });
        }
        for (guild, rank) in [(2, 2), (1, 3), (4, 3)] {
            table.apply(&GuildMisc::AllianceMemberAdd {
                guild,
                key: key(guild),
                rank,
                value: 0,
            });
        }
        for (n, name) in [(7, "Dd"), (8, "Aa")] {
            table.apply(&GuildMisc::InviteAdd {
                key: key(n),
                name: text(name),
                tag: text("T"),
                inviter: text("X"),
                values: [0, 0],
                id: gw::invite_kind::GUEST,
            });
        }
        let host = GuildHost {
            table: Some(table),
            ..GuildHost::default()
        };
        let names = host.known_names();
        let names: Vec<String> = names.iter().map(|n| String::from_utf16_lossy(n)).collect();
        assert_eq!(names, ["Aa", "Bb", "Dd"], "the leader (rank 3) first");
    }

    /// The alliance page's rows and its two travel requests: an ally's hall by
    /// its own key, the own hall left as the travel button above the tabs
    /// leaves it. Catches allies missing from the list, a guild below the
    /// hall's level with a live button, and another key sent.
    #[test]
    fn the_alliance_page_lists_every_guild_and_visits_the_chosen_ones_hall() {
        use eden_client::game_order::{GameOrder, GuidBytes};
        use eden_link::game::{GuildData, GuildKey};
        let key = |n: u16| GuildKey::new([u8::try_from(n).unwrap_or_default(); 16]);
        let mut table = GuildTable::default();
        table.apply(&GuildMisc::Assign {
            guild: 1,
            key: key(1),
            rank: gw::rank::LEADER,
        });
        for (guild, level, rank) in [(1, 40, 3), (2, 40, 2), (3, 39, 2)] {
            table.apply(&GuildMisc::Data {
                data: GuildData {
                    key: key(guild),
                    guild,
                    name: EncodedText::default(),
                    tag: EncodedText::default(),
                    head: vec![level],
                    cape: ([0; 5], 0, 0),
                    tail: vec![1, 0, 0],
                },
                full: false,
            });
            table.apply(&GuildMisc::AllianceMemberAdd {
                guild,
                key: key(guild),
                rank,
                value: 0,
            });
        }
        let mut host = GuildHost {
            table: Some(table),
            ..GuildHost::default()
        };
        let res = eden_ui::game::test_support::resources();
        let mut tree = Tree::new(UiScale::new(
            ScaleInputs::desktop(UiScaleLevel::Normal),
            &res.heights(0),
            [1280, 800],
        ));
        let mut service = StringService::unavailable();
        let view = host.view(&mut service);
        let visits: Vec<(u32, Option<bool>)> = view
            .alliance
            .allies()
            .map(|r| {
                let b = r.buttons.iter().find(|b| b.0 == ally_button::VISIT_HALL);
                (r.key, b.map(|b| b.1))
            })
            .collect();
        let wanted = [(1, Some(true)), (2, Some(true)), (3, Some(false))];
        assert_eq!(visits, wanted);
        // The leader's and the members' places, and the invitees' for the
        // leading guild's leader alone, with nobody asked. Record 1 holds the
        // faction word 1.
        let places: Vec<(u8, usize, Option<u32>, Option<u8>)> = view
            .alliance
            .categories
            .iter()
            .map(|c| (c.rank, c.rows.len(), c.help, c.invite.map(|i| i.kind)))
            .collect();
        assert_eq!(
            places,
            [
                (3, 1, None, None),
                (2, 2, None, None),
                (1, 0, Some(0x202), Some(0))
            ]
        );
        host.ally(&mut tree, &mut service, ally_button::VISIT_HALL, Some(2));
        host.ally(&mut tree, &mut service, ally_button::LEAVE_HALL, Some(1));
        assert_eq!(
            host.orders,
            [
                GameOrder::TravelGuildHall {
                    guild: GuidBytes([2; 16]),
                    flag: 1,
                },
                GameOrder::TravelMissionLogin { flag: 1 },
            ]
        );
    }
}
