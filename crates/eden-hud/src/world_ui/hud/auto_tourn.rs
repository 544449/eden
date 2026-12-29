//! The Tournament Information window
//! (`eden_ui::game::auto_tourn`) on the world UI, fed by the link's
//! auto-tournament messages (`367`–`377`, the item feed) into
//! `eden_client::auto_tourn::TournBook`, which the battle guide reads too.
//!
//! **Opened** by `131 InteractUi` kind 1, the Tournament NPC's "View
//! Tournaments" answer: the list (mode 1). "View" shows the picked tournament's
//! standings (mode 0) and sends `CtoS 150 {tournament, group, its stored
//! byte}`, again every 5 s while shown. The group first shown: the one last
//! shown for that tournament while it is below the tournament's group bound
//! ([`TournEntry::group_bound`]), else the player's own party's group (the
//! tournament participant instance id; Eden does not take it), else 1.
//!
//! The battle guide's "Tournament Information" opens it on one tournament's
//! standings ([`AutoTournHost::show`]).

use std::time::{Duration, Instant};

use eden_client::auto_tourn::{TournBook, TournEntry, TournParty, TournUpdate, text};
use eden_client::game_order::GameOrder;
use eden_client::ui_strings::{StringKey, StringService, WireHandle, WireText};
use eden_link::game::{ItemMessage, MiscMessage};
use eden_ui::game::auto_tourn::{TournDetail, TournNotify, TournView, TournWindow};
use eden_ui::game::{Notify, Tree};

/// The shot page: the window over an invented catalog.
pub const SHOT_PAGE: &str = "hud_tournament";
/// The shot page of the list (mode 1) over the same catalog, at a small size
/// (480 × 491 px at 37.3 px a 32-unit row).
pub const SHOT_LIST_PAGE: &str = "hud_tournament_list";
/// The list at a big size (735 × 648 px): tall enough for the detail.
pub const SHOT_LIST_TALL_PAGE: &str = "hud_tournament_list_tall";
/// The two list pages' window sizes (the pixels above / 1.166).
const SHOT_SIZES: [[f32; 2]; 2] = [[412.0, 421.0], [630.0, 556.0]];
/// The shot catalog's size: more tournaments and parties than the default
/// window shows, so the census sees the list and the rows scroll.
const SHOT_TOURNAMENTS: u32 = 50;
/// See [`SHOT_TOURNAMENTS`]: paired by place 1-2, 3-4, … up to
/// [`SHOT_PAIRED`], the rest unpaired.
const SHOT_PARTIES: u32 = 40;
/// See [`SHOT_PARTIES`].
const SHOT_PAIRED: u32 = 30;

/// The standings are asked for again this often while shown.
const REFRESH: Duration = Duration::from_secs(5);
/// The group shown with none remembered.
const FIRST_GROUP: u16 = 1;

/// What the window shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    /// The list, a row picked.
    List(usize),
    /// A tournament's group.
    Standings(u32, u16),
}

/// The book, the window and its sends.
#[derive(Debug)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent flags of the window"
)]
pub struct AutoTournHost {
    book: TournBook,
    pub window: Option<TournWindow>,
    mode: Mode,
    /// `131` kind 1 arrived: open at the next frame.
    open: bool,
    /// The last `CtoS 150`.
    asked: Option<Instant>,
    orders: Vec<GameOrder>,
    /// The coded texts submitted with their handles. A projection keeps a
    /// text's handle while the text is unchanged (the window compares keys:
    /// a new handle rebuilds every part, and an open popup goes with its
    /// owner) and releases the rest.
    handles: Vec<(WireText, WireHandle)>,
    /// The last projection's [`Self::handles`] while one runs.
    stale: Vec<(WireText, WireHandle)>,
    /// The book or the mode changed since the last projection.
    dirty: bool,
    /// The sort picked: by rank, else by pairing (the client's sort 0).
    by_rank: bool,
    /// The NPC that opened it (`131`'s agent), and its coded name once the
    /// world has it: the title.
    pub npc: Option<u32>,
    npc_name: Option<WireText>,
    /// The title's handle while the window shows the NPC's name.
    title: Option<WireHandle>,
    /// A shot page's window size, applied as it opens.
    shot_size: Option<[f32; 2]>,
    /// The group last shown per tournament.
    last_group: std::collections::BTreeMap<u32, u16>,
    /// A map load came: the window goes at the next frame (the game view's
    /// children are destroyed).
    map_closed: bool,
}

impl Default for AutoTournHost {
    fn default() -> Self {
        Self {
            book: TournBook::default(),
            window: None,
            mode: Mode::List(0),
            open: false,
            asked: None,
            orders: Vec::new(),
            handles: Vec::new(),
            stale: Vec::new(),
            dirty: false,
            by_rank: false,
            npc: None,
            npc_name: None,
            title: None,
            shot_size: None,
            last_group: std::collections::BTreeMap::new(),
            map_closed: false,
        }
    }
}

/// The local zone's offset (the details' times are local), 0 when unknown.
fn local_offset() -> i64 {
    eden_platform::utc_offset_seconds(eden_client::player_stats::filetime_now()).unwrap_or(0)
}

/// A link message as the book's update; `None` for any other.
fn update(m: &MiscMessage) -> Option<TournUpdate> {
    Some(match m {
        MiscMessage::AutoTournEntry { entry, .. } => TournUpdate::Entry(TournEntry {
            id: entry.id,
            values: entry.values,
        }),
        &MiscMessage::AutoTournEntryRemove { id } => TournUpdate::Remove(id),
        &MiscMessage::AutoTournEntryReset { id } => TournUpdate::Reset(id),
        MiscMessage::AutoTournParticipate {
            id,
            sub,
            state,
            name,
            update,
        } => TournUpdate::TakesPart {
            id: *id,
            group: *sub,
            update: *update,
            state: *state,
            name: name.0.clone(),
        },
        &MiscMessage::AutoTournParticipateStop { id, sub } => {
            TournUpdate::LeavesOff { id, group: sub }
        }
        MiscMessage::AutoTournParty {
            party,
            name,
            tag,
            values,
        } => TournUpdate::Party(TournParty {
            party: *party,
            name: name.0.clone(),
            tag: tag.0.clone(),
            values: *values,
        }),
        &MiscMessage::AutoTournPartyFinalize { id, group, value } => {
            TournUpdate::Finalize { id, group, value }
        }
        _ => return None,
    })
}

impl AutoTournHost {
    /// A map load. The window asks for its standings while it is open.
    pub fn map_loaded(&mut self) {
        self.open = false;
        self.mode = Mode::List(0);
        self.npc = None;
        self.npc_name = None;
        self.map_closed = true;
        self.book.forget_participation();
    }

    /// The HUD's clock, before what happens at `now_ms`.
    pub const fn set_now(&mut self, now_ms: u64) {
        self.book.set_now(now_ms);
    }

    /// The tournaments and the ones the player's party takes part in.
    pub const fn book(&self) -> &TournBook {
        &self.book
    }

    /// Opens the window on tournament `id`'s standings (0: on the list), in
    /// front, under its own title.
    pub fn show(&mut self, tree: &mut Tree, id: u32) {
        self.npc = None;
        self.npc_name = None;
        self.open = true;
        self.dirty = true;
        if let Some(w) = self.window.as_ref() {
            tree.raise_top_level(w.window);
        }
        if id == 0 {
            self.mode = Mode::List(0);
        } else {
            let group = self.first_group(id);
            self.mode = Mode::Standings(id, group);
            self.ask(id, group);
        }
    }

    /// One item-feed message.
    pub fn pump(&mut self, m: &ItemMessage) {
        match m {
            &ItemMessage::InteractUi { agent, kind: 1, .. } => {
                if self.npc != Some(agent) {
                    self.npc_name = None;
                }
                self.npc = Some(agent);
                self.open = true;
                self.mode = Mode::List(0);
                self.dirty = true;
            }
            ItemMessage::AutoTourn(m) => {
                if let Some(u) = update(m) {
                    self.dirty |= self.book.apply(u);
                }
            }
            _ => {}
        }
    }

    /// The NPC's coded name from the world (the agent's coded name),
    /// asked while it is not known.
    pub fn name_npc(&mut self, coded_name: impl FnOnce(u32) -> Option<WireText>) {
        if self.npc_name.is_none()
            && let Some(agent) = self.npc
        {
            self.npc_name = coded_name(agent);
        }
    }

    /// The `CtoS 150`s since the last call.
    pub fn take_orders(&mut self) -> Vec<GameOrder> {
        std::mem::take(&mut self.orders)
    }

    /// The tournaments in the list's order.
    fn ids(&self) -> Vec<u32> {
        self.book.tournaments().map(|e| e.id).collect()
    }

    /// Asks for group `group` of `id` (`CtoS 150`).
    fn ask(&mut self, id: u32, group: u16) {
        self.orders.push(GameOrder::TournamentRequestParties {
            tournament: id,
            a: group,
            b: self.book.request_byte(id, group),
        });
        self.asked = Some(Instant::now());
    }

    /// A notify on the window; `true` when it took it.
    pub fn on_notify(&mut self, tree: &mut Tree, n: Notify) -> bool {
        let Some(window) = self.window.as_ref() else {
            return false;
        };
        match window.on_notify(tree, n) {
            TournNotify::Pass(_) => return false,
            // A popup opened or closed: nothing to project.
            TournNotify::Consumed => return true,
            TournNotify::Pick(row) => self.mode = Mode::List(row),
            TournNotify::View => {
                if let Mode::List(row) = self.mode
                    && let Some(&id) = self.ids().get(row)
                {
                    let group = self.first_group(id);
                    self.mode = Mode::Standings(id, group);
                    self.ask(id, group);
                }
            }
            TournNotify::Back => self.mode = Mode::List(0),
            TournNotify::Sort(by_rank) => self.by_rank = by_rank,
            TournNotify::Group(index) => {
                if let Mode::Standings(id, _) = self.mode
                    && let Some(&g) = self.groups(id).get(index)
                {
                    self.mode = Mode::Standings(id, g);
                    self.last_group.insert(id, g);
                    self.ask(id, g);
                }
            }
            TournNotify::Close => {
                if let Some(w) = self.window.take() {
                    w.close(tree);
                }
                self.mode = Mode::List(0);
                self.npc = None;
                return true;
            }
        }
        self.dirty = true;
        true
    }

    /// The group last shown for `id` while below its bound, else
    /// [`FIRST_GROUP`].
    fn first_group(&self, id: u32) -> u16 {
        let bound = self.book.tournament(id).map_or(0, TournEntry::group_bound);
        self.last_group
            .get(&id)
            .copied()
            .filter(|&g| g != 0 && u32::from(g) < bound)
            .unwrap_or(FIRST_GROUP)
    }

    /// The groups the list offers for `id`: the ones that arrived, the
    /// first always.
    fn groups(&self, id: u32) -> Vec<u16> {
        let mut groups: Vec<u16> = self.book.groups_of(id).collect();
        if !groups.contains(&FIRST_GROUP) {
            groups.insert(0, FIRST_GROUP);
        }
        groups
    }

    /// Each frame: opens the window when asked, keeps the standings asked
    /// for, and projects the book.
    pub fn frame(&mut self, tree: &mut Tree, service: &mut StringService) {
        if std::mem::take(&mut self.map_closed)
            && let Some(w) = self.window.take()
        {
            w.close(tree);
        }
        if let Mode::Standings(id, group) = self.mode
            && self.window.is_some()
            && self.asked.is_none_or(|t| t.elapsed() >= REFRESH)
        {
            self.ask(id, group);
        }
        if let Some(w) = self.window.as_ref() {
            w.measure(tree);
        }
        self.apply_title(tree, service);
        if !(self.dirty || self.open) {
            return;
        }
        self.stale = std::mem::take(&mut self.handles);
        let view = self.view(service);
        if let Some(w) = self.window.as_mut() {
            w.update(tree, &view);
            // An open asked while the window is up is answered by it: a later
            // Close must not open it again.
            self.open = false;
        } else if std::mem::take(&mut self.open) {
            let w = TournWindow::open(tree, StringKey::Id(text::TITLE), &view);
            if let Some([width, height]) = self.shot_size.take()
                && let Some(r) = tree.rect(w.window)
            {
                tree.set_rect(w.window, eden_ui::game::Rect::new(r.x, r.y, width, height));
                w.reveal_selection();
                w.layout(tree);
            }
            self.window = Some(w);
        }
        for (_, h) in std::mem::take(&mut self.stale) {
            service.release(h);
        }
        self.dirty = false;
        self.apply_title(tree, service);
    }

    /// The NPC's name into the open window's title once known; its handle
    /// released when the window goes.
    fn apply_title(&mut self, tree: &mut Tree, service: &mut StringService) {
        match self.window.as_ref() {
            Some(w) => {
                if self.title.is_none()
                    && let Some(name) = self.npc_name.clone()
                {
                    let h = service.submit_wire(name);
                    w.set_title(tree, StringKey::Wire(h));
                    self.title = Some(h);
                } else if self.npc.is_none()
                    && let Some(h) = self.title.take()
                {
                    w.set_title(tree, StringKey::Id(text::TITLE));
                    service.release(h);
                }
            }
            None => {
                if let Some(h) = self.title.take() {
                    service.release(h);
                }
            }
        }
    }

    fn view(&mut self, service: &mut StringService) -> TournView {
        match self.mode {
            Mode::List(selected) => {
                let entries: Vec<TournEntry> = self.book.tournaments().cloned().collect();
                let names = entries.iter().map(|e| self.name(service, e)).collect();
                let detail = entries.get(selected).map(|e| self.detail(service, e));
                TournView::List {
                    names,
                    selected,
                    detail,
                }
            }
            Mode::Standings(id, group) => {
                let groups = self.groups(id);
                let index = groups.iter().position(|&g| g == group).unwrap_or(0);
                let entry = self.book.tournament(id).cloned();
                let detail = entry.as_ref().map_or_else(
                    || TournDetail {
                        name: StringKey::Id(text::TITLE),
                        rules: None,
                        lines: Vec::new(),
                    },
                    |e| self.detail(service, e),
                );
                let heading = entry
                    .as_ref()
                    .and_then(TournEntry::heading)
                    .map_or(StringKey::Id(text::HEADING_FINAL), |w| {
                        self.submit(service, w)
                    });
                let guild_head = if entry.as_ref().is_none_or(|e| e.kind() == 1) {
                    text::GUILD_HEAD
                } else {
                    text::PLAYER_HEAD
                };
                TournView::Standings {
                    detail,
                    heading,
                    guild_head,
                    groups,
                    group: index,
                    rows: self.book.standings(id, group, self.by_rank),
                    sort: entry
                        .as_ref()
                        .is_some_and(TournEntry::sortable)
                        .then_some(self.by_rank),
                }
            }
        }
    }

    /// `e`'s tournament detail frame texts.
    fn detail(&mut self, service: &mut StringService, e: &TournEntry) -> TournDetail {
        TournDetail {
            name: self.name(service, e),
            rules: e.rules().map(|w| self.submit(service, w)),
            lines: e
                .details(local_offset())
                .into_iter()
                .map(|w| self.submit(service, w))
                .collect(),
        }
    }

    fn name(&mut self, service: &mut StringService, e: &TournEntry) -> StringKey {
        e.coded_name()
            .map_or(StringKey::Id(e.name_id()), |w| self.submit(service, w))
    }

    /// `w`'s key: the last projection's handle for an equal text, else a
    /// new one. The first equal text in order, so equal texts (two
    /// tournaments of one name) keep their handles in place.
    fn submit(&mut self, service: &mut StringService, w: WireText) -> StringKey {
        let h = match self.stale.iter().position(|(t, _)| *t == w) {
            Some(i) => self.stale.remove(i).1,
            None => service.submit_wire(w.clone()),
        };
        self.handles.push((w, h));
        StringKey::Wire(h)
    }

    /// Whether `name` is one of the window's shot pages.
    pub fn is_shot_page(name: &str) -> bool {
        [SHOT_PAGE, SHOT_LIST_PAGE, SHOT_LIST_TALL_PAGE].contains(&name)
    }

    /// The shot page `name`: an invented catalog of [`SHOT_TOURNAMENTS`]
    /// tournaments, the first's group 1 of [`SHOT_PARTIES`] invented guilds,
    /// shown as the list (at [`SHOT_SIZES`]) or the standings.
    #[allow(
        clippy::arithmetic_side_effects,
        clippy::integer_division,
        clippy::indexing_slicing,
        reason = "fixture values for places 1..=SHOT_PARTIES into fixed-size value rows"
    )]
    pub fn open_shot(&mut self, name: &str) {
        let list = name != SHOT_PAGE;
        self.shot_size = match name {
            SHOT_LIST_PAGE => Some(SHOT_SIZES[0]),
            SHOT_LIST_TALL_PAGE => Some(SHOT_SIZES[1]),
            _ => None,
        };
        let mut values = [0; eden_client::auto_tourn::ENTRY_VALUES];
        values[1] = text::TITLE;
        values[4] = 659_145_600;
        // A guild tournament in progress, Swiss round 5 of 5, 8 - 128
        // guilds a group, 20 qualifier points, 5 of ticket 2. Its rules'
        // template is the server's (`values[2]`); the shot stands in the
        // client's "%1, %2, %3" (`0x157f9`) to show the month's maps.
        (values[2], values[5]) = (0x157f9, 659_145_600);
        (values[0], values[9], values[10], values[11]) = (1, 5, 0, 5);
        (
            values[14], values[15], values[17], values[18], values[19], values[21],
        ) = (8, 128, 20, 2, 5, 2);
        // The groups' bound (`values[13]`, also the sort button's gate):
        // groups 1 and 2 below it.
        values[13] = 3;
        for id in 1..=SHOT_TOURNAMENTS {
            self.book
                .apply(TournUpdate::Entry(TournEntry { id, values }));
        }
        for place in 1..=SHOT_PARTIES {
            let opponent = if place > SHOT_PAIRED {
                0xffff_ffff
            } else if place % 2 == 1 {
                place + 1
            } else {
                place - 1
            };
            let mut v = [0; eden_client::auto_tourn::PARTY_VALUES];
            // Wins, points (whole, part), guild rank, status (Won / Lost /
            // Playing in turn).
            let points = 16_000 - place * 300;
            (v[0], v[1], v[5], v[6]) = (opponent, 6 - place % 5, points / 1000, points % 1000);
            (v[13], v[16]) = (place * 3, [12, 10, 7][(place % 3) as usize]);
            let name = format!("Guild {place:02}");
            let tag: String = name.chars().filter(char::is_ascii_digit).collect();
            self.book.apply(TournUpdate::Party(TournParty {
                party: 1,
                name: name.encode_utf16().collect(),
                tag: tag.encode_utf16().collect(),
                values: v,
            }));
        }
        self.book.apply(TournUpdate::Finalize {
            id: 1,
            group: 1,
            value: 0,
        });
        // The list picks a row past the first page: it shows scrolled.
        self.mode = if list {
            Mode::List(45)
        } else {
            Mode::Standings(1, 1)
        };
        self.asked = Some(Instant::now());
        self.open = true;
        self.dirty = true;
    }

    /// The battle guide's shot page: the tournaments `ids`, of the client's
    /// name `name`, the player's party in `registered`.
    pub fn fill_battle_shot(&mut self, ids: &[u32], name: u32, registered: Option<u32>) {
        for &id in ids {
            let mut values = [0; eden_client::auto_tourn::ENTRY_VALUES];
            // Five of ticket 2 to register, no qualifier points.
            (values[1], values[18], values[19]) = (name, 2, 5);
            self.book
                .apply(TournUpdate::Entry(TournEntry { id, values }));
        }
        if let Some(id) = registered {
            self.book.apply(TournUpdate::TakesPart {
                id,
                group: FIRST_GROUP,
                update: false,
                state: 1,
                name: Vec::new(),
            });
        }
    }

    /// Any shot page: the shot window goes.
    pub fn close_shot(&mut self, tree: &mut Tree) {
        if let Some(w) = self.window.take() {
            w.close(tree);
        }
        *self = Self::default();
    }

    /// The measured pass: the window's wrapped texts.
    pub fn measure(&self, tree: &mut Tree, res: &mut eden_ui::game::Resources) {
        if let Some(w) = self.window.as_ref() {
            w.measure_text(tree, res);
        }
    }

    /// Whether the window is up.
    pub const fn is_open(&self) -> bool {
        self.window.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eden_ui::game::auto_tourn::{SortButton, TournRow};
    use eden_ui::game::widgets::drop_list::DropList;
    use eden_ui::game::{FrameId, GameInput, Rect};

    /// The NPC's answer (`131` kind 1) opens the list; View asks for the
    /// picked tournament's first group (`CtoS 150`) and shows its standings;
    /// Close shuts it.
    #[test]
    fn view_tournaments_opens_the_list_and_view_asks_for_the_standings() {
        let res = eden_ui::game::test_support::resources();
        let mut tree = Tree::new(eden_ui::game::UiScale::new(
            eden_ui::game::ScaleInputs::desktop(eden_ui::game::UiScaleLevel::Normal),
            &res.heights(0),
            [1280, 800],
        ));
        let mut service = StringService::unavailable();
        let mut host = AutoTournHost::default();
        let mut values = [0; eden_client::auto_tourn::ENTRY_VALUES];
        values[1] = text::TITLE;
        host.pump(&ItemMessage::AutoTourn(MiscMessage::AutoTournEntry {
            entry: eden_link::game::AutoTournEntry { id: 9, values },
            update: false,
        }));
        host.frame(&mut tree, &mut service);
        assert!(!host.is_open(), "the catalog alone opens nothing");
        host.pump(&ItemMessage::InteractUi {
            agent: 5,
            kind: 1,
            flags: 0,
        });
        host.frame(&mut tree, &mut service);
        assert!(host.is_open(), "kind 1 opens the window");
        let view = host
            .window
            .as_ref()
            .and_then(eden_ui::game::auto_tourn::TournWindow::view_button)
            .expect("View");
        assert!(host.on_notify(&mut tree, Notify::Activated(view)));
        let orders = host.take_orders();
        assert_eq!(
            orders,
            [GameOrder::TournamentRequestParties {
                tournament: 9,
                a: 1,
                b: 0
            }]
        );
        host.frame(&mut tree, &mut service);
        assert_eq!(host.mode, Mode::Standings(9, 1));
        let close = host
            .window
            .as_ref()
            .and_then(eden_ui::game::auto_tourn::TournWindow::close_button)
            .expect("Close");
        assert!(host.on_notify(&mut tree, Notify::Activated(close)));
        assert!(!host.is_open());
    }

    /// The battle guide's "Tournament Information" shows one tournament's
    /// standings and asks for them; without a tournament, the list. Open
    /// already, the same window turns to it. A map load forgets where the
    /// party takes part, not the tournaments.
    #[test]
    fn information_shows_the_tournament() {
        let mut tree = eden_ui::game::test_support::tree([1280, 800]);
        let mut service = StringService::unavailable();
        let mut host = AutoTournHost::default();
        host.fill_battle_shot(&[9], text::TITLE, Some(9));
        host.show(&mut tree, 9);
        host.frame(&mut tree, &mut service);
        assert!(host.is_open());
        assert_eq!(host.mode, Mode::Standings(9, 1));
        let asked = [GameOrder::TournamentRequestParties {
            tournament: 9,
            a: 1,
            b: 0,
        }];
        assert_eq!(host.take_orders(), asked, "once");
        let window = host.window.as_ref().map(|w| w.window);
        host.show(&mut tree, 0);
        host.frame(&mut tree, &mut service);
        assert_eq!(host.mode, Mode::List(0));
        assert_eq!(host.window.as_ref().map(|w| w.window), window);
        assert_eq!(host.take_orders(), []);
        host.map_loaded();
        assert!(!host.book().takes_part(9) && host.book().tournament(9).is_some());
    }

    /// The NPC answering again while the window is up, then Close: the
    /// window stays closed. Fails if the second answer's open flag survives:
    /// the window opens again on the next frame.
    #[test]
    fn a_second_answer_while_open_does_not_reopen_after_close() {
        let res = eden_ui::game::test_support::resources();
        let mut tree = Tree::new(eden_ui::game::UiScale::new(
            eden_ui::game::ScaleInputs::desktop(eden_ui::game::UiScaleLevel::Normal),
            &res.heights(0),
            [1280, 800],
        ));
        let mut service = StringService::unavailable();
        let mut host = AutoTournHost::default();
        let answer = ItemMessage::InteractUi {
            agent: 5,
            kind: 1,
            flags: 0,
        };
        host.pump(&answer);
        host.frame(&mut tree, &mut service);
        host.pump(&answer);
        host.frame(&mut tree, &mut service);
        assert!(host.is_open());
        let close = host
            .window
            .as_ref()
            .and_then(eden_ui::game::auto_tourn::TournWindow::close_button)
            .expect("Close");
        assert!(host.on_notify(&mut tree, Notify::Activated(close)));
        host.frame(&mut tree, &mut service);
        assert!(!host.is_open(), "closed stays closed");
    }

    /// Every frame under `id` with its rect, in tree order.
    fn frames(tree: &Tree, id: FrameId, out: &mut Vec<(FrameId, Option<Rect>)>) {
        for &c in tree.children(id) {
            out.push((c, tree.rect(c)));
            frames(tree, c, out);
        }
    }

    fn snapshot(tree: &Tree, host: &AutoTournHost) -> Vec<(FrameId, Option<Rect>)> {
        let mut out = Vec::new();
        frames(tree, host.window.as_ref().expect("open").window, &mut out);
        out
    }

    /// The first frame under the window holding a `C`.
    fn find<C: eden_ui::game::Control + 'static>(tree: &mut Tree, host: &AutoTournHost) -> FrameId {
        let ids: Vec<FrameId> = snapshot(tree, host).into_iter().map(|(id, _)| id).collect();
        ids.into_iter()
            .find(|&id| tree.control_mut::<C>(id).is_some())
            .expect("the control")
    }

    /// A primary click at `at` (frame units), its notifies handed to the
    /// host as the HUD does, then one frame.
    fn click(tree: &mut Tree, host: &mut AutoTournHost, service: &mut StringService, at: [f32; 2]) {
        let k = tree.scale().px_per_unit;
        let p = [at[0] * k, at[1] * k];
        let mut notifies = tree.input(GameInput::PointerMoved(p));
        for pressed in [true, false] {
            notifies.extend(tree.input(GameInput::PointerButton {
                pos: p,
                primary: true,
                pressed,
            }));
        }
        for n in notifies {
            host.on_notify(tree, n);
        }
        host.frame(tree, service);
    }

    /// `at` across `r`, `fy` down it.
    fn point(r: Rect, fy: f32) -> [f32; 2] {
        [r.x + r.w * 0.5, r.y + r.h * fy]
    }

    /// Bug: a projection minted a new `Wire` handle
    /// for every coded text, so any click rebuilt every part (new ids, a
    /// blank frame) and killed the sort / group popups as they opened. A row
    /// click now only moves the selection; the sort button and the group
    /// list open popups that stay, and a pick changes only the sort / group.
    #[test]
    fn a_click_keeps_the_parts_and_the_popups_stay_open() {
        let res = eden_ui::game::test_support::resources();
        let mut tree = Tree::new(eden_ui::game::UiScale::new(
            eden_ui::game::ScaleInputs::desktop(eden_ui::game::UiScaleLevel::Normal),
            &res.heights(0),
            [1280, 800],
        ));
        let mut service = StringService::unavailable();
        let mut host = AutoTournHost::default();
        // The list: 50 tournaments of one coded name, row 45 picked.
        host.open_shot(SHOT_LIST_PAGE);
        host.frame(&mut tree, &mut service);
        let rows = host.window.as_ref().expect("open").tournament_rows();
        let before = snapshot(&tree, &host);
        let wires = service.wires();
        // Row 45 scrolled into view: the one above it shows too.
        let r = tree.abs_rect(rows[44]).expect("row 44");
        click(&mut tree, &mut host, &mut service, point(r, 0.5));
        assert_eq!(host.mode, Mode::List(44), "the click picked row 44");
        let selected: Vec<bool> = rows
            .iter()
            .map(|&row| tree.control_mut::<TournRow>(row).expect("row").selected)
            .collect();
        assert!(selected[44] && selected.iter().filter(|&&s| s).count() == 1);
        assert_eq!(
            snapshot(&tree, &host),
            before,
            "a row click keeps every frame and rect"
        );
        assert_eq!(service.wires(), wires, "no handle minted or leaked");

        // The standings, with a second group.
        host.close_shot(&mut tree);
        host.open_shot(SHOT_PAGE);
        host.book.apply(TournUpdate::Finalize {
            id: 1,
            group: 2,
            value: 0,
        });
        host.frame(&mut tree, &mut service);
        let sort = find::<SortButton>(&mut tree, &host);
        let drop = find::<DropList>(&mut tree, &host);
        let before = snapshot(&tree, &host);
        let r = tree.abs_rect(sort).expect("sort");
        click(&mut tree, &mut host, &mut service, point(r, 0.5));
        let menu = tree.popup_of(sort).expect("the sort menu opens");
        host.frame(&mut tree, &mut service);
        assert_eq!(tree.popup_of(sort), Some(menu), "and stays open");
        assert_eq!(
            snapshot(&tree, &host),
            before,
            "the press keeps every frame"
        );
        // Row 0, "Sort by rank" (pairing is shown).
        let m = tree.abs_rect(menu).expect("menu");
        click(&mut tree, &mut host, &mut service, point(m, 0.25));
        assert!(host.by_rank, "the pick sorts by rank");
        assert!(tree.control_mut::<SortButton>(sort).expect("sort").by_rank);
        assert_eq!(tree.popup_of(sort), None);
        // Only the rows (the scroll view's children) were made again.
        let window = host.window.as_ref().expect("open").window;
        let direct = |t: &Tree| t.children(window).to_vec();
        let parts = direct(&tree);
        assert!(parts.contains(&drop), "the group list stayed");
        let r = tree.abs_rect(drop).expect("group list");
        click(&mut tree, &mut host, &mut service, point(r, 0.5));
        let groups = tree.popup_of(drop).expect("the group list opens");
        host.frame(&mut tree, &mut service);
        assert_eq!(tree.popup_of(drop), Some(groups), "and stays open");
        assert_eq!(direct(&tree), parts, "the press keeps every part");
        let g = tree.abs_rect(groups).expect("groups");
        host.take_orders();
        click(&mut tree, &mut host, &mut service, point(g, 0.75));
        assert_eq!(host.mode, Mode::Standings(1, 2), "the pick shows group 2");
        assert_eq!(
            tree.control_mut::<DropList>(drop).expect("drop").selected(),
            1
        );
        assert_eq!(
            host.take_orders(),
            [GameOrder::TournamentRequestParties {
                tournament: 1,
                a: 2,
                b: 0
            }]
        );
        assert_eq!(direct(&tree), parts, "a group pick keeps every part");
    }

    /// View shows the group last shown for that tournament while it is below
    /// the tournament's group bound, else group 1.
    #[test]
    fn view_reopens_the_group_last_shown_below_the_bound() {
        let mut host = AutoTournHost::default();
        let mut values = [0; eden_client::auto_tourn::ENTRY_VALUES];
        values[13] = 3;
        host.book
            .apply(TournUpdate::Entry(TournEntry { id: 9, values }));
        assert_eq!(host.first_group(9), 1, "none remembered");
        host.last_group.insert(9, 2);
        assert_eq!(host.first_group(9), 2, "the group last shown");
        host.last_group.insert(9, 3);
        assert_eq!(host.first_group(9), 1, "not below the bound");
    }
}
