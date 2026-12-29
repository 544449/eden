//! GWToolbox's Daily Quests window
//! (`eden_client::daily_quests`) in the world, and its Zaishen Mission
//! outpost alert. The window opens and closes by its Options switch
//! (`EdenPref::DailyQuestsWindow`, hidden by default; its close box turns the
//! switch off); a click on a cell is GWToolbox's context-menu travel, checked
//! by `eden_client::qol::travel` and sent as the client's own `CtoS 177
//! TravelMission` (flag 1, as the Travel window), only on the player's click. A
//! right click on a cell opens GWToolbox's menu: the travel (when there is
//! one), "Guild Wars Wiki" (the wiki's search for the entry's English name, in
//! the browser), and for Nicholas the withdraw of `quantity * GOTT count` of
//! his item from storage (`CtoS 114` / `117`, where storage is reachable). The
//! alert is a local chat line (GWToolbox's `Log::Flash`); nothing else is sent.
//!
//! Inputs: the time (UTC and the OS's zone, `eden_platform`), the map and
//! instance type (the name context), the exe's mission names and regions,
//! and from the maps (`crate::map_view`) where the player is and the
//! unlocked bits.
//!
//! Eden-original glue; the rules are `eden_client::daily_quests`'.

use std::collections::HashMap;

use eden_client::agent_text::filter::MissionMap;
use eden_client::chat::CommType;
use eden_client::daily_quests::commands::{self, DailyCommand, When};
use eden_client::daily_quests::{
    self as dq, DATE_PX, Day, Kind, Name, SECONDS_PER_DAY, Shown, Target,
};
use eden_client::eden_text::{EdenText, template};
use eden_client::game_order::GameOrder;
use eden_client::inventory::ItemOrder;
use eden_client::maps::world_map::nearest::{Adjacency, Outposts};
use eden_client::maps::world_map::tables::MapTables;
use eden_client::options::{EdenPref, PrefId};
use eden_client::qol::travel::{self, District, Here, Refusal};
use eden_client::quest_path::qol::search_url;
use eden_client::ui_missions::MissionNames;
use eden_client::ui_strings::{Language, StringKey, StringService, WireHandle};
use eden_ui::game::daily_quests::{Column, DailyQuestsWindow, DailyView, DayRow};
use eden_ui::game::{Notify, Tree};

/// The world map's travel flag (`CtoS 177`'s last field), as the Travel
/// window sends it.
const TRAVEL_FLAG: u8 = 1;
/// The shot page's now: 2026-10-31 12:00 UTC (**invented** time; the
/// rotations are GWToolbox's).
pub(super) const SHOT_NOW: i64 = 1_793_448_000;
/// The shot page's rows.
const SHOT_DAYS: u32 = 30;

/// The window's state.
#[derive(Debug, Default)]
#[allow(clippy::struct_excessive_bools, reason = "independent switches")]
pub(crate) struct DailyHost {
    window: Option<DailyQuestsWindow>,
    /// The exe's mission names and regions (read once).
    pub(super) missions: Option<MissionNames>,
    /// The coded names' handles, kept while the window is open.
    wires: HashMap<Vec<u16>, WireHandle>,
    /// The columns and the first row's time the rows were built for.
    built: Option<(Vec<Kind>, u32, i64)>,
    /// A click on the rows since the last frame.
    clicked: bool,
    /// Its close box was pressed.
    closed: bool,
    /// The map and its instance type the alert last saw.
    seen: Option<(Option<u32>, Option<MissionMap>)>,
    /// Alerts written (tests, the log).
    alerts: u32,
    /// The shot page's window (no session).
    shot: bool,
    /// The header menu's picks since the last frame.
    menu_picks: Vec<Notify>,
    /// The cell whose menu is open, `(row, column)`.
    cell_menu: Option<(usize, usize)>,
    /// That menu's rows.
    cell_rows: Vec<CellRow>,
    /// That menu's pick, for the frame.
    cell_pick: Option<usize>,
    /// The wiki name being decoded.
    wiki: Option<WikiAsk>,
    /// The shot page opens this column's menu.
    shot_menu: Option<Kind>,
    /// A `take` / `travel` command's rotation, for the next frame
    /// (`pending_quest_take`).
    pending_take: Option<Kind>,
}

/// A cell menu's row (`OnNicholasContextMenu`, `OnDailyQuestContextMenu`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CellRow {
    /// "Travel to nearest outpost".
    Nearest,
    /// "Travel to take quest".
    Take,
    /// "Guild Wars Wiki".
    Wiki,
    /// "Withdraw for %d GOTTs (%d items)".
    Withdraw,
}

/// The wiki address for an English name (its search or its page); `None`
/// opens nothing.
pub(super) type NameUrl = fn(&str) -> Option<String>;

/// A wiki name asked of the string service.
#[derive(Debug)]
struct WikiAsk {
    handle: WireHandle,
    /// What its name opens.
    url: NameUrl,
    /// The epoch it was asked under (a new one drops it: asked again).
    epoch: u32,
}

/// Asks for `handle`'s text in English, or in the session's language when
/// the install has no English; `false` with no string service.
fn ask_english(service: &mut StringService, handle: WireHandle) -> bool {
    let key = StringKey::Wire(handle);
    let current = service.language();
    service.request_in(key, Language::ENGLISH) || service.request_in(key, current)
}

/// The rows of `kind`'s cell menu, in order: the first travel `targets` has
/// (none, no travel row), the wiki, Nicholas's withdraw.
fn cell_rows(kind: Kind, targets: &[Target]) -> Vec<CellRow> {
    let mut rows = Vec::new();
    rows.extend(targets.first().map(|t| match t {
        Target::Nearest(_) => CellRow::Nearest,
        Target::Giver(_) => CellRow::Take,
    }));
    rows.push(CellRow::Wiki);
    if kind == Kind::Nicholas {
        rows.push(CellRow::Withdraw);
    }
    rows
}

/// The header menu's columns, each its Options
/// switch and its column, in the Options' order.
const MENU: [(EdenPref, Kind); 8] = [
    (EdenPref::DailyMission, Kind::ZaishenMission),
    (EdenPref::DailyBounty, Kind::ZaishenBounty),
    (EdenPref::DailyCombat, Kind::ZaishenCombat),
    (EdenPref::DailyVanquish, Kind::ZaishenVanquish),
    (EdenPref::DailyWanted, Kind::Wanted),
    (EdenPref::DailyNicholas, Kind::Nicholas),
    (EdenPref::DailyWeeklyPve, Kind::WeeklyPve),
    (EdenPref::DailyWeeklyPvp, Kind::WeeklyPvp),
];

impl DailyHost {
    /// The shot page.
    pub(crate) fn open_shot(&mut self) {
        self.shot = true;
    }

    /// The shot page with today's `kind` menu open.
    pub(crate) fn open_shot_menu(&mut self, kind: Kind) {
        self.shot = true;
        self.shot_menu = Some(kind);
    }

    /// Closes the window and lets its names go.
    fn close_window(&mut self, tree: &mut Tree, service: Option<&mut StringService>) {
        if let Some(w) = self.window.take() {
            w.close(tree);
        }
        self.built = None;
        if let Some(s) = service {
            for (_, h) in self.wires.drain() {
                s.release(h);
            }
        }
    }

    /// Closes the shot page (its names are released when the window next
    /// opens on a frame with the service).
    pub(crate) fn close(&mut self, tree: &mut Tree) {
        self.shot = false;
        self.shot_menu = None;
        self.cell_menu = None;
        self.close_window(tree, None);
    }

    /// `quest`'s name key: the map's name, or its coded name's handle.
    fn key(&mut self, service: &mut StringService, quest: dq::Quest) -> Option<StringKey> {
        if quest.name == Name::Map {
            let missions = self
                .missions
                .get_or_insert_with(|| eden_base::game_tables::exe_tables().0);
            return u16::try_from(quest.map)
                .ok()
                .and_then(|m| missions.name_id(m))
                .map(StringKey::Id);
        }
        let units = dq::coded_name(quest.name)?;
        let h = if let Some(&h) = self.wires.get(&units) {
            h
        } else {
            let h = service.submit_wire(dq::wire_name(quest.name)?);
            self.wires.insert(units, h);
            h
        };
        Some(StringKey::Wire(h))
    }

    /// The rows from `now` (UTC) for `days`, the dates in the zone
    /// `offset` (seconds east).
    fn view(
        &mut self,
        service: &mut StringService,
        cols: &[Kind],
        days: u32,
        (now, offset): (i64, i64),
    ) -> DailyView {
        let columns = cols
            .iter()
            .map(|&k| Column {
                header: header(k),
                width_px: k.width_px(),
            })
            .collect();
        let rows = (0..days)
            .map(|i| {
                // A clock reading plus days and a zone offset: far inside i64.
                let t = now.saturating_add(i64::from(i).saturating_mul(SECONDS_PER_DAY));
                let (day, date) = match dq::day(i, t.saturating_add(offset)) {
                    Day::Today => (Some(eden(EdenText::DailyToday)), String::new()),
                    Day::Tomorrow => (Some(eden(EdenText::DailyTomorrow)), String::new()),
                    Day::Date { year, month, day } => {
                        (None, format!("{year:04}-{month:02}-{day:02}"))
                    }
                };
                let cells = cols
                    .iter()
                    .map(|&k| self.key(service, k.quest(t)).map(Into::into))
                    .collect();
                DayRow {
                    day,
                    date,
                    cells,
                    icon: None,
                    skill_border: None,
                    layers: Vec::new(),
                    frame: 0,
                }
            })
            .collect();
        DailyView {
            date_px: DATE_PX,
            columns,
            rows,
            line_px: 0,
        }
    }
}

/// An Eden text's key.
const fn eden(text: EdenText) -> StringKey {
    StringKey::Eden { text, num: None }
}

/// A column's header.
const fn header(k: Kind) -> EdenText {
    match k {
        Kind::ZaishenMission => EdenText::DailyZaishenMission,
        Kind::ZaishenBounty => EdenText::DailyZaishenBounty,
        Kind::ZaishenCombat => EdenText::DailyZaishenCombat,
        Kind::ZaishenVanquish => EdenText::DailyZaishenVanquish,
        Kind::Wanted => EdenText::DailyWanted,
        Kind::Nicholas => EdenText::DailyNicholas,
        Kind::WeeklyPve => EdenText::DailyWeeklyPve,
        Kind::WeeklyPvp => EdenText::DailyWeeklyPvp,
        Kind::Vanguard => EdenText::DailyVanguard,
        Kind::Sandford => EdenText::DailySandford,
    }
}

/// The UTC now (unix seconds) and the OS's zone offset.
fn clock() -> (i64, i64) {
    let ft = eden_client::player_stats::filetime_now();
    (
        dq::unix_of_filetime(ft),
        eden_platform::utc_offset_seconds(ft).unwrap_or(0),
    )
}

/// Row `row`'s time: `now` plus whole days.
fn row_unix(now: i64, row: usize) -> i64 {
    now.saturating_add(
        i64::try_from(row)
            .unwrap_or(0)
            .saturating_mul(SECONDS_PER_DAY),
    )
}

/// Row `row`'s Nicholas item quantity (one gift).
fn row_quantity(now: i64, row: usize) -> u32 {
    match Kind::Nicholas.quest(row_unix(now, row)).name {
        Name::Gift { quantity, .. } => quantity,
        _ => 0,
    }
}

/// A cell menu's `rows`, the withdraw's for `quantity` a gift and `gotts`
/// gifts.
fn cell_menu(rows: &[CellRow], quantity: u32, gotts: u32) -> Vec<eden_ui::game::text::LabelText> {
    use eden_ui::game::strings::TextSlot;
    use eden_ui::game::text::LabelText;
    rows.iter()
        .map(|row| {
            let key = match row {
                CellRow::Nearest => eden(EdenText::MapTravelNearest),
                CellRow::Take => eden(EdenText::DailyTravelTake),
                CellRow::Wiki => eden(EdenText::GuildWarsWiki),
                CellRow::Withdraw => StringKey::EdenArgs {
                    text: EdenText::DailyNicholasWithdraw,
                    nums: [gotts, dq::withdraw_amount(quantity, gotts), 0],
                    strs: [None, None],
                },
            };
            LabelText::Client(TextSlot::new(key))
        })
        .collect()
}

/// The first travel of `targets` the rules allow, as `CtoS 177`. Those
/// refused before it are put in `refused`, each with its map; already being
/// in the outpost ends it, as a travel does.
fn travel_order(
    here: Option<Here>,
    outposts: &Outposts<'_>,
    targets: &[Target],
    refused: &mut Vec<(Refusal, u32)>,
) -> Option<ItemOrder> {
    for &t in targets {
        let (asked, map) = match t {
            Target::Nearest(m) => (m, outposts.nearest(m)),
            Target::Giver(m) => (m, Some(m)),
        };
        let travel = map
            .ok_or(Refusal::NoOutpost)
            .and_then(|map| travel::travel(here, outposts, map, District::Current));
        match travel {
            Ok(t) => {
                tracing::info!(
                    mission = t.mission,
                    territory = t.territory,
                    language = t.language,
                    "daily quests: CtoS 177 queued"
                );
                return Some(ItemOrder::Game(GameOrder::TravelMission {
                    mission: u16::try_from(t.mission).unwrap_or(u16::MAX),
                    // The low byte: international (−2) is `0xfe`.
                    territory: t.territory.to_le_bytes()[0],
                    district: u16::try_from(t.district).unwrap_or(u16::MAX),
                    language: u8::try_from(t.language).unwrap_or(u8::MAX),
                    flag: TRAVEL_FLAG,
                }));
            }
            Err(refusal) => {
                tracing::info!(map = asked, ?refusal, "daily quests: nothing sent");
                refused.push((refusal, asked));
                if refusal == Refusal::AlreadyThere {
                    return None;
                }
            }
        }
    }
    None
}

impl super::WorldUi {
    /// A notify on the window: a click on its rows or its close box.
    pub(super) fn daily_notify(&mut self, n: Notify) -> bool {
        let Some(w) = self.daily.window.as_ref() else {
            return false;
        };
        if w.is_click(n) {
            self.daily.clicked = true;
            return true;
        }
        if w.closes(n) {
            self.daily.closed = true;
            return true;
        }
        // A pick waits for the frame (it has the tree).
        if w.menu_owns(n) {
            self.daily.menu_picks.push(n);
            return true;
        }
        false
    }

    /// The shot pass: the window at [`SHOT_NOW`], post-Searing, GWToolbox's
    /// columns, [`SHOT_DAYS`] rows.
    pub(super) fn daily_shot(&mut self, tree: &mut Tree, service: &mut StringService) {
        if !self.daily.shot {
            return;
        }
        let mut cols = dq::columns(&Shown::default(), false, false);
        // The menu page: the Mission and Nicholas columns (in view at every size).
        if self.daily.shot_menu.is_some() {
            cols.retain(|&k| matches!(k, Kind::ZaishenMission | Kind::Nicholas));
        }
        let view = self.daily.view(service, &cols, SHOT_DAYS, (SHOT_NOW, 0));
        match self.daily.window.as_ref() {
            Some(w) => w.update(tree, &view),
            None => self.daily.window = Some(DailyQuestsWindow::open(tree, &view)),
        }
        // Today's cell of the asked column, its menu under it (GWToolbox's
        // count).
        let kind = self.daily.shot_menu;
        let col = cols.iter().position(|&k| Some(k) == kind);
        if let (Some(kind), None, Some(w), Some(col)) =
            (kind, self.daily.cell_menu, self.daily.window.as_ref(), col)
            && let (Some(cell), Some(g)) = (w.cell_rect(tree, 0, col), tree.abs_rect(w.grid()))
        {
            let at = [g.x + cell.x + 8.0, g.y + cell.y + cell.h];
            let rows = cell_rows(kind, &dq::targets(kind, SHOT_NOW, SHOT_NOW, false, true));
            let items = cell_menu(&rows, row_quantity(SHOT_NOW, 0), dq::DEFAULT_GOTTS);
            w.open_cell_menu(tree, at, items);
            self.daily.cell_menu = Some((0, col));
        }
    }

    /// Each frame: the outpost alert, then the window, and the clicks since
    /// the last frame turned into `CtoS 177` orders. `here` and `unlocked`
    /// are the maps'.
    pub fn daily_frame(
        &mut self,
        tree: &mut Tree,
        service: &mut StringService,
        here: Option<Here>,
        unlocked: &dyn Fn(u32) -> bool,
    ) -> Vec<ItemOrder> {
        let tables = eden_maps::maps_hud::map_tables();
        self.daily_frame_in(tree, service, (here, unlocked), clock(), tables)
    }

    /// The header menu's picks flip their switches; the cell menu's is kept
    /// for the frame.
    fn daily_menu_picks(&mut self, tree: &mut Tree) {
        for n in std::mem::take(&mut self.daily.menu_picks) {
            let window = self.daily.window.as_ref();
            if window.is_some_and(|w| w.cell_menu_owns(n)) {
                self.daily.cell_pick = window.and_then(|w| w.cell_menu_pick(tree, n));
                continue;
            }
            let row = window.and_then(|w| w.menu_pick(tree, n));
            if let Some(&(pref, _)) = row.and_then(|r| MENU.get(r)) {
                let on = self.options.prefs().get(PrefId::Eden(pref)) != 0;
                self.options.set_pref(PrefId::Eden(pref), u32::from(!on));
            }
        }
    }

    /// The rows, rebuilt each minute (a rotation rolls over on the hour); a new
    /// window reopens its header menu at `menu_at`.
    fn daily_rebuild(
        &mut self,
        tree: &mut Tree,
        service: &mut StringService,
        (cols, days, clock): (&[Kind], u32, (i64, i64)),
        menu_at: Option<[eden_ui::game::Unit; 2]>,
    ) {
        #[allow(clippy::integer_division, reason = "whole minutes")]
        let minute = clock.0 / 60;
        let key = (cols.to_vec(), days, minute);
        if self.daily.built.as_ref() != Some(&key) {
            let view = self.daily.view(service, cols, days, clock);
            if let Some(w) = self.daily.window.as_ref() {
                w.update(tree, &view);
            } else {
                let w = DailyQuestsWindow::open(tree, &view);
                if let Some(at) = menu_at {
                    w.ask_menu(tree, at);
                }
                self.daily.window = Some(w);
            }
            self.daily.built = Some(key);
        }
    }

    /// [`Self::daily_frame`] at `clock` (UTC now, zone offset) on `tables`.
    #[allow(clippy::too_many_lines, reason = "one pass per row")]
    fn daily_frame_in(
        &mut self,
        tree: &mut Tree,
        service: &mut StringService,
        (here, unlocked): (Option<Here>, &dyn Fn(u32) -> bool),
        clock: (i64, i64),
        tables: &MapTables,
    ) -> Vec<ItemOrder> {
        if self.daily.shot {
            return Vec::new();
        }
        let now = clock.0;
        if let Some(kind) = self.daily.pending_take.take() {
            return self.daily_take(kind, now, (here, unlocked), tables);
        }
        self.daily_menu_picks(tree);
        self.daily_wiki_poll(service);
        let prefs = self.options.prefs();
        let on = |p| prefs.get(PrefId::Eden(p)) != 0;
        let shown_pref = on(EdenPref::DailyQuestsWindow);
        let alert_on = on(EdenPref::DailyZmAlert);
        let other = on(EdenPref::DailyOtherSearing);
        let days = prefs.get(PrefId::Eden(EdenPref::DailyDays));
        let shown = Shown {
            mission: on(EdenPref::DailyMission),
            bounty: on(EdenPref::DailyBounty),
            combat: on(EdenPref::DailyCombat),
            vanquish: on(EdenPref::DailyVanquish),
            wanted: on(EdenPref::DailyWanted),
            nicholas: on(EdenPref::DailyNicholas),
            weekly_pve: on(EdenPref::DailyWeeklyPve),
            weekly_pvp: on(EdenPref::DailyWeeklyPvp),
        };
        let mission = self.alcohol.mission();
        let kind = self.name_context.map;
        let missions = self
            .daily
            .missions
            .get_or_insert_with(|| eden_base::game_tables::exe_tables().0);
        let region = mission
            .and_then(|m| u16::try_from(m).ok())
            .and_then(|m| missions.region(m));
        let pre = dq::is_pre_searing(region);
        self.daily_zm_alert(tree, (mission, kind), (alert_on, pre), now);
        if self.daily.closed {
            self.daily.closed = false;
            self.options
                .set_pref(PrefId::Eden(EdenPref::DailyQuestsWindow), 0);
            self.daily.close_window(tree, Some(service));
            self.daily.clicked = false;
            return Vec::new();
        }
        if !shown_pref {
            if self.daily.window.is_some() {
                self.daily.close_window(tree, Some(service));
            }
            self.daily.clicked = false;
            return Vec::new();
        }
        let cols = dq::columns(&shown, pre, other);
        // A change of columns reopens the window (its width follows them),
        // its header menu too where it was.
        let mut menu_at = None;
        if self.daily.window.is_some()
            && self
                .daily
                .built
                .as_ref()
                .is_some_and(|(c, _, _)| *c != cols)
        {
            menu_at = self.daily.window.as_ref().and_then(|w| w.menu_at(tree));
            self.daily.close_window(tree, Some(service));
        }
        self.daily_rebuild(tree, service, (&cols, days, clock), menu_at);
        let Some(window) = self.daily.window.as_ref() else {
            return Vec::new();
        };
        let prefs = self.options.prefs();
        let columns = MENU.map(|(p, k)| (header(k), prefs.get(PrefId::Eden(p)) != 0));
        window.header_menu(tree, &columns);
        // A column drag saved, the side bar fitted.
        window.sync(tree);
        let gtob = unlocked(dq::map::GREAT_TEMPLE_OF_BALTHAZAR);
        // A right click on a cell: `OnNicholasContextMenu`,
        // `OnDailyQuestContextMenu`.
        if let Some(((row, col), at)) = window.take_cell_menu(tree)
            && let Some(&k) = cols.get(col)
        {
            let gotts = self
                .options
                .prefs()
                .get(PrefId::Eden(EdenPref::DailyNicholasGotts));
            let unix = row_unix(now, row);
            let has_quest = self.hud.daily_map_to(k, k.quest(unix)).is_some();
            let rows = cell_rows(k, &dq::targets(k, unix, now, has_quest, gtob));
            window.open_cell_menu(tree, at, cell_menu(&rows, row_quantity(now, row), gotts));
            self.daily.cell_menu = Some((row, col));
            self.daily.cell_rows = rows;
        }
        let pick = self.daily.cell_pick.take();
        let cell = match pick.and_then(|r| self.daily.cell_rows.get(r)) {
            Some(CellRow::Withdraw) => {
                if let Some((row, _)) = self.daily.cell_menu.take() {
                    self.daily_withdraw(now, row);
                }
                return Vec::new();
            }
            Some(CellRow::Wiki) => {
                if let Some((row, col)) = self.daily.cell_menu.take()
                    && let Some(k) = cols.get(col)
                {
                    self.daily_wiki(service, k.quest(row_unix(now, row)));
                }
                return Vec::new();
            }
            Some(CellRow::Nearest | CellRow::Take) => self.daily.cell_menu.take(),
            None => None,
        };
        let cell = match cell {
            Some(c) => Some(c),
            None if std::mem::take(&mut self.daily.clicked) => {
                self.daily.window.as_ref().and_then(|w| w.take_click(tree))
            }
            None => None,
        };
        let Some((row, col)) = cell else {
            return Vec::new();
        };
        let Some(&k) = cols.get(col) else {
            return Vec::new();
        };
        let row_unix = row_unix(now, row);
        let outposts = Outposts {
            tables,
            unlocked,
            adjacency: Adjacency::builtin(),
        };
        // `HasDailyQuest(GetQuestName, quest_location_enc)`
        // (`OnDailyQuestContextMenu` 911): the row's quest in the log.
        let has_quest = self.hud.daily_map_to(k, k.quest(row_unix)).is_some();
        let targets = dq::targets(k, row_unix, now, has_quest, gtob);
        if targets.is_empty() {
            tracing::info!(?k, row, "daily quests: no travel for this cell");
        }
        let mut refused = Vec::new();
        let order = travel_order(here, &outposts, &targets, &mut refused);
        self.travels_refused(refused);
        order.into_iter().collect()
    }

    /// "Guild Wars Wiki": `SearchWiki(GetWikiName())` for `quest`, at once
    /// or when its English name has been decoded
    /// ([`Self::daily_wiki_poll`]).
    fn daily_wiki(&mut self, service: &mut StringService, quest: dq::Quest) {
        let name_id = self
            .daily
            .missions
            .as_ref()
            .and_then(|m| u16::try_from(quest.map).ok().and_then(|map| m.name_id(map)));
        if let Some(name) = dq::wiki_name(quest.name, name_id) {
            self.open_wiki_name(service, name, search_url);
        }
    }

    /// Opens `url` of `name` in English: a literal at once, a coded one when
    /// it has been decoded ([`Self::daily_wiki_poll`]).
    pub(super) fn open_wiki_name(
        &mut self,
        service: &mut StringService,
        name: dq::WikiName,
        url: NameUrl,
    ) {
        match name {
            dq::WikiName::Text(name) => {
                if let Some(url) = url(name) {
                    self.web.open_wiki(url);
                }
            }
            // One at a time: a pick while a name is being decoded is dropped.
            dq::WikiName::Coded(text) if self.daily.wiki.is_none() => {
                let handle = service.submit_wire(text);
                if ask_english(service, handle) {
                    let epoch = service.epoch();
                    self.daily.wiki = Some(WikiAsk { handle, url, epoch });
                } else {
                    service.release(handle);
                }
            }
            dq::WikiName::Coded(_) => {}
        }
    }

    /// The decoded name's wiki address, opened.
    fn daily_wiki_poll(&mut self, service: &mut StringService) {
        let Some(ask) = self.daily.wiki.as_mut() else {
            return;
        };
        let (handle, url) = (ask.handle, ask.url);
        if ask.epoch != service.epoch() {
            ask.epoch = service.epoch();
            if !ask_english(service, handle) {
                service.release(handle);
                self.daily.wiki = None;
                return;
            }
        }
        let landed = service.poll_in(|_, key| key == StringKey::Wire(handle));
        let Some((_, landed)) = landed.into_iter().next() else {
            return;
        };
        service.release(handle);
        self.daily.wiki = None;
        let name = landed
            .result
            .map_or_default(|t| eden_client::item_name::plain(&t));
        if let Some(url) = url(&name) {
            self.web.open_wiki(url);
        } else {
            tracing::info!("wiki: no name, nothing opened");
        }
    }

    /// The Nicholas menu's withdraw: `WithdrawItemsByName(enc_name,
    /// quantity * gotts)` for row `row`'s week, from storage where it can be
    /// reached.
    fn daily_withdraw(&mut self, now: i64, row: usize) {
        let unix = row_unix(now, row);
        let Name::Gift { item, quantity } = Kind::Nicholas.quest(unix).name else {
            return;
        };
        let outpost = self.name_context.map == Some(MissionMap::Outpost);
        let pre = self.gold_pre_searing();
        if !eden_client::qol::gold_move::can_access_storage(
            outpost,
            pre,
            self.qol_melandrus_accord(),
        ) {
            tracing::debug!("daily quests: no storage access here, nothing withdrawn");
            return;
        }
        let gotts = self
            .options
            .prefs()
            .get(PrefId::Eden(EdenPref::DailyNicholasGotts));
        let amount = dq::withdraw_amount(quantity, gotts);
        let prefs = eden_client::qol::QolPrefs::from_prefs(self.options.prefs()).storage;
        let material_max = self.storage_sizing(u16::MAX).material_max;
        let host = &self.inventory_host;
        let Some(inv) = host.player_inventory() else {
            return;
        };
        let lookup = |i: u32| host.item(i);
        let orders = eden_client::qol::gold_move::withdraw_by_name(
            (amount, item),
            inv,
            &lookup,
            (prefs, material_max),
        );
        tracing::info!(
            orders = orders.len(),
            amount,
            "daily quests: Nicholas withdraw"
        );
        self.inventory_host.push_orders(orders);
    }

    /// The dailies' chat commands (`commands::expand`): each rotation's line
    /// in chat (`PrintDaily`, `WriteChatEnc(CHANNEL_GLOBAL)`), or a `take`
    /// kept for the next frame's travel.
    pub(super) fn cmd_daily(&mut self, command: DailyCommand) {
        let (now, offset) = clock();
        self.cmd_daily_at(command, (now, offset));
    }

    /// [`Self::cmd_daily`] at `clock` (UTC now, zone offset).
    pub(super) fn cmd_daily_at(&mut self, command: DailyCommand, clock: (i64, i64)) {
        let language = self.chat_language();
        let mission = self.alcohol.mission().and_then(|m| u16::try_from(m).ok());
        let missions = self
            .daily
            .missions
            .get_or_insert_with(|| eden_base::game_tables::exe_tables().0);
        let pre = dq::is_pre_searing(mission.and_then(|m| missions.region(m)));
        let mut lines = Vec::new();
        let mut take = None;
        for (kind, when) in commands::expand(command, pre) {
            if when == When::Take {
                tracing::info!(?kind, "daily quests: take");
                take = Some(kind);
                continue;
            }
            let map_name = |m: u32| u16::try_from(m).ok().and_then(|m| missions.name_id(m));
            let tomorrow = when == When::Tomorrow;
            if let Some(units) = commands::print_line(kind, tomorrow, clock, language, &map_name) {
                lines.push(units);
            } else {
                tracing::info!(?kind, "daily quests: no name for the line");
            }
        }
        if take.is_some() {
            self.daily.pending_take = take;
        }
        for units in lines {
            self.chat.system_line(CommType::Global.wire(), units);
        }
    }

    /// `Update` 1825-1837: a `take`'s travel. With the quest in the log, the
    /// nearest outpost to its `map_to` (Embark Beach as the Great Temple of
    /// Balthazar); else the giver's outpost.
    fn daily_take(
        &mut self,
        kind: Kind,
        now: i64,
        (here, unlocked): (Option<Here>, &dyn Fn(u32) -> bool),
        tables: &MapTables,
    ) -> Vec<ItemOrder> {
        let target = match self.hud.daily_map_to(kind, kind.quest(now)) {
            Some(map_to) => dq::log_travel_map(map_to).map(Target::Nearest),
            None => kind
                .giver(unlocked(dq::map::GREAT_TEMPLE_OF_BALTHAZAR))
                .map(Target::Giver),
        };
        let outposts = Outposts {
            tables,
            unlocked,
            adjacency: Adjacency::builtin(),
        };
        let mut refused = Vec::new();
        let order = travel_order(here, &outposts, target.as_slice(), &mut refused);
        self.travels_refused(refused);
        order.into_iter().collect()
    }

    /// `kMapLoaded`, then the check once the map is shown: a new map or
    /// instance type, now an outpost; the alert line in chat.
    fn daily_zm_alert(
        &mut self,
        tree: &Tree,
        (mission, kind): (Option<u32>, Option<MissionMap>),
        (alert_on, pre): (bool, bool),
        now: i64,
    ) {
        let seen = Some((mission, kind));
        if self.daily.seen != seen {
            self.daily.seen = seen;
            let outpost = kind == Some(MissionMap::Outpost);
            if let Some(m) = mission
                && let Some(zm) = dq::zm_alert(alert_on, outpost, pre, m, now)
            {
                self.daily.alerts = self.daily.alerts.saturating_add(1);
                tracing::info!(zm, "daily quests: today's Zaishen Mission outpost");
                let language = Language(u8::try_from(tree.scale().inputs.language).unwrap_or(0));
                let missions = self
                    .daily
                    .missions
                    .get_or_insert_with(|| eden_base::game_tables::exe_tables().0);
                let name = u16::try_from(zm).ok().and_then(|z| missions.name_id(z));
                let text = template(EdenText::DailyZmAlertLine, language);
                if let Some(units) = name.and_then(|n| dq::alert_line(text, n)) {
                    self.chat.system_line(CommType::Global.wire(), units);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use eden_client::daily_quests::{Kind, Name, map, targets};
    use eden_client::game_order::GameOrder;
    use eden_client::inventory::ItemOrder;
    use eden_client::options::{EdenPref, PrefId};
    use eden_client::qol::travel::Here;
    use eden_client::ui_strings::StringService;
    use eden_ui::game::{GameInput, Notify, Tree};

    use eden_client::eden_text::EdenText;
    use eden_client::ui_strings::StringKey;

    use super::{CellRow, SHOT_NOW, cell_menu, cell_rows, eden, row_quantity, row_unix};
    use crate::world_ui::WorldUi;
    use crate::world_ui::test_support::stepped_1280x800 as tree;
    use crate::world_ui::test_support::tables;

    /// Kamadan.
    const KAMADAN: u32 = 449;

    const HERE: Here = Here {
        mission: KAMADAN,
        outpost: true,
        district: (0, 0),
    };

    fn frame(
        ui: &mut WorldUi,
        tree: &mut Tree,
        service: &mut StringService,
        unlocked: &dyn Fn(u32) -> bool,
    ) -> Vec<ItemOrder> {
        ui.daily_frame_in(
            tree,
            service,
            (Some(HERE), unlocked),
            (SHOT_NOW, 0),
            &tables(),
        )
    }

    /// Clicks the cell `(row, col)`.
    fn click(ui: &mut WorldUi, tree: &mut Tree, row: usize, col: usize) {
        assert!(
            press(ui, tree, (row, col), true),
            "the window took the click"
        );
    }

    /// Presses and releases `primary` (else the right button) on the cell
    /// `(row, col)`: whether the window took it.
    fn press(ui: &mut WorldUi, tree: &mut Tree, (row, col): (usize, usize), primary: bool) -> bool {
        let w = ui.daily.window.as_ref().expect("open");
        let grid = w.grid();
        let view = w.view(tree);
        let r = tree.abs_rect(grid).expect("the rows");
        let r = tree.scale().to_device(r);
        // Into the column, after the Date column (device px are the
        // layout's px; the test's two columns fit unscaled).
        let mut x = f32::from(u16::try_from(view.date_px).unwrap_or(0));
        for c in &view.columns[..col] {
            x += f32::from(u16::try_from(c.width_px).unwrap_or(0));
        }
        x += 20.0;
        #[allow(clippy::cast_precision_loss, reason = "a row index")]
        let y = 18.0 * row as f32 + 9.0;
        let at = [r.x + x, r.y + y];
        let mut took = false;
        for pressed in [true, false] {
            for n in tree.input(GameInput::PointerButton {
                pos: at,
                primary,
                pressed,
            }) {
                took |= ui.daily_notify(n);
            }
        }
        took
    }

    /// The rows are GWToolbox's: the mission's "Travel to take quest" today
    /// and no travel tomorrow, each with the wiki; a literal name's wiki row
    /// opens its search at once and sends nothing.
    /// Catches a travel row on a day with no travel, and a wiki pick that
    /// travels or opens nothing.
    #[test]
    fn a_right_click_on_a_quest_opens_its_menu_with_the_wiki() {
        let today = targets(Kind::ZaishenMission, SHOT_NOW, SHOT_NOW, false, true);
        assert_eq!(
            cell_rows(Kind::ZaishenMission, &today),
            [CellRow::Take, CellRow::Wiki]
        );
        let mut tree = tree();
        let mut ui = WorldUi::default();
        let mut service = StringService::unavailable();
        let all = |_: u32| true;
        ui.set_option_pref(PrefId::Eden(EdenPref::DailyQuestsWindow), 1);
        for p in [
            EdenPref::DailyMission,
            EdenPref::DailyCombat,
            EdenPref::DailyVanquish,
            EdenPref::DailyNicholas,
            EdenPref::DailyWeeklyPve,
            EdenPref::DailyWeeklyPvp,
        ] {
            ui.set_option_pref(PrefId::Eden(p), 0);
        }
        frame(&mut ui, &mut tree, &mut service, &all);
        // Wanted (column 1), tomorrow's: the wiki alone.
        press(&mut ui, &mut tree, (1, 1), false);
        frame(&mut ui, &mut tree, &mut service, &all);
        assert_eq!(ui.daily.cell_menu, Some((1, 1)));
        assert_eq!(ui.daily.cell_rows, [CellRow::Wiki]);
        ui.daily.cell_pick = Some(0);
        let none: [ItemOrder; 0] = [];
        assert_eq!(frame(&mut ui, &mut tree, &mut service, &all), none);
        let Name::Literal(name) = Kind::Wanted.quest(row_unix(SHOT_NOW, 1)).name else {
            panic!("a literal");
        };
        assert_eq!(
            ui.web.take_wiki_urls(),
            [eden_client::quest_path::qol::search_url(name).expect("a name")]
        );
    }

    /// Catches a right click on a Nicholas cell opening no menu, its rows not
    /// GWToolbox's (travel, the wiki, then the withdraw for the GOTT count's
    /// `quantity * count` items), its travel not the cell's, or the withdraw
    /// sending with no storage reachable.
    #[test]
    fn a_right_click_on_nicholas_opens_his_menu() {
        let mut tree = tree();
        let mut ui = WorldUi::default();
        let mut service = StringService::unavailable();
        let all = |_: u32| true;
        ui.set_option_pref(PrefId::Eden(EdenPref::DailyQuestsWindow), 1);
        for p in [
            EdenPref::DailyBounty,
            EdenPref::DailyCombat,
            EdenPref::DailyVanquish,
            EdenPref::DailyWanted,
            EdenPref::DailyWeeklyPve,
            EdenPref::DailyWeeklyPvp,
        ] {
            ui.set_option_pref(PrefId::Eden(p), 0);
        }
        ui.set_option_pref(PrefId::Eden(EdenPref::DailyNicholasGotts), 3);
        frame(&mut ui, &mut tree, &mut service, &all);
        // Nicholas (column 1): his menu.
        press(&mut ui, &mut tree, (0, 1), false);
        frame(&mut ui, &mut tree, &mut service, &all);
        assert_eq!(ui.daily.cell_menu, Some((0, 1)));
        let quantity = row_quantity(SHOT_NOW, 0);
        assert!(quantity > 0);
        let rows: Vec<_> = cell_menu(&ui.daily.cell_rows, quantity, 3)
            .iter()
            .map(|l| match l {
                eden_ui::game::text::LabelText::Client(slot) => slot.key(),
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(
            rows,
            [
                eden(EdenText::MapTravelNearest),
                eden(EdenText::GuildWarsWiki),
                StringKey::EdenArgs {
                    text: EdenText::DailyNicholasWithdraw,
                    nums: [3, quantity * 3, 0],
                    strs: [None, None],
                },
            ]
        );
        // Its withdraw, no storage here: nothing sent, the menu done.
        ui.daily.cell_pick = Some(2);
        let none: [ItemOrder; 0] = [];
        assert_eq!(frame(&mut ui, &mut tree, &mut service, &all), none);
        assert_eq!(ui.daily.cell_menu, None);
        assert!(
            ui.inventory_host.take_commands().is_empty(),
            "nothing withdrawn"
        );
        // Its travel: the cell's `CtoS 177`.
        press(&mut ui, &mut tree, (0, 1), false);
        frame(&mut ui, &mut tree, &mut service, &all);
        ui.daily.cell_pick = Some(0);
        let sent = frame(&mut ui, &mut tree, &mut service, &all);
        assert!(
            matches!(
                sent.as_slice(),
                [ItemOrder::Game(GameOrder::TravelMission { .. })]
            ),
            "{sent:?}"
        );
    }

    /// Hidden by default, opened by its switch with GWToolbox's
    /// columns and 90 rows; nothing is sent without a click; a click on
    /// today's Zaishen Mission sends one `CtoS 177` to the Great Temple of
    /// Balthazar (Embark Beach when it is locked); tomorrow's sends nothing;
    /// its close box turns the switch off.
    ///
    /// Fails when the giver's lock is ignored (always the Great Temple) or
    /// tomorrow's row is treated as today's.
    #[test]
    fn a_click_sends_one_travel_and_nothing_else_does() {
        let mut tree = tree();
        let mut ui = WorldUi::default();
        let mut service = StringService::unavailable();
        let all = |_: u32| true;
        let none: [ItemOrder; 0] = [];
        assert_eq!(frame(&mut ui, &mut tree, &mut service, &all), none);
        assert!(ui.daily.window.is_none(), "hidden by default");
        ui.set_option_pref(PrefId::Eden(EdenPref::DailyQuestsWindow), 1);
        // Two columns, so a click's x lands unscaled.
        for p in [
            EdenPref::DailyCombat,
            EdenPref::DailyVanquish,
            EdenPref::DailyWanted,
            EdenPref::DailyNicholas,
            EdenPref::DailyWeeklyPve,
            EdenPref::DailyWeeklyPvp,
        ] {
            ui.set_option_pref(PrefId::Eden(p), 0);
        }
        for _ in 0..3 {
            assert_eq!(
                frame(&mut ui, &mut tree, &mut service, &all),
                none,
                "no click"
            );
        }
        let view = ui.daily.window.as_ref().expect("open").view(&mut tree);
        assert_eq!(view.rows.len(), 90);
        assert_eq!(view.columns.len(), 2);
        // Today's Zaishen Mission (column 0): the Great Temple.
        click(&mut ui, &mut tree, 0, 0);
        let sent = frame(&mut ui, &mut tree, &mut service, &all);
        assert_eq!(
            sent,
            [ItemOrder::Game(GameOrder::TravelMission {
                mission: u16::try_from(map::GREAT_TEMPLE_OF_BALTHAZAR).unwrap_or(0),
                territory: 0,
                district: 0,
                language: 0,
                flag: 1,
            })]
        );
        assert_eq!(frame(&mut ui, &mut tree, &mut service, &all), none, "once");
        // The Great Temple locked: Embark Beach.
        let no_gtob = |m: u32| m != map::GREAT_TEMPLE_OF_BALTHAZAR;
        click(&mut ui, &mut tree, 0, 1);
        let sent = frame(&mut ui, &mut tree, &mut service, &no_gtob);
        assert_eq!(
            sent,
            [ItemOrder::Game(GameOrder::TravelMission {
                mission: u16::try_from(map::EMBARK_BEACH).unwrap_or(0),
                territory: 0,
                district: 0,
                language: 0,
                flag: 1,
            })]
        );
        // Tomorrow's: nothing (GWToolbox's menu has no travel for it).
        click(&mut ui, &mut tree, 1, 0);
        assert_eq!(frame(&mut ui, &mut tree, &mut service, &all), none);
        // The close box turns the switch off.
        let w = ui.daily.window.as_ref().expect("open").window;
        assert!(ui.daily_notify(Notify::CloseClicked(w)));
        frame(&mut ui, &mut tree, &mut service, &all);
        assert!(ui.daily.window.is_none());
        assert_eq!(
            ui.option_prefs()
                .get(PrefId::Eden(EdenPref::DailyQuestsWindow)),
            0
        );
    }

    /// The alert: entering today's Zaishen Mission's outpost writes one
    /// chat line (with the window hidden); off, or in another map, none.
    ///
    /// Fails when the alert switch is ignored.
    #[test]
    fn the_zaishen_mission_alert_writes_one_line_on_entering() {
        use eden_client::agent_text::filter::MissionMap;
        let mut tree = tree();
        let mut service = StringService::unavailable();
        let all = |_: u32| true;
        let zm = Kind::ZaishenMission.quest(SHOT_NOW).map;
        for (on, map_here, kind, lines) in [
            (true, zm, MissionMap::Outpost, 1),
            (false, zm, MissionMap::Outpost, 0),
            (true, zm + 1, MissionMap::Outpost, 0),
            (true, zm, MissionMap::Explorable, 0),
        ] {
            let mut ui = WorldUi::default();
            ui.set_option_pref(PrefId::Eden(EdenPref::DailyZmAlert), u32::from(on));
            ui.alcohol.set_mission(Some(map_here));
            ui.name_context.map = Some(kind);
            frame(&mut ui, &mut tree, &mut service, &all);
            frame(&mut ui, &mut tree, &mut service, &all);
            assert_eq!(ui.daily.alerts, lines, "on {on}, map {map_here}, {kind:?}");
        }
    }

    /// A mission table whose row `i` is named `0x1000 + i`, the region
    /// `pre` (pre-Searing) at Ascalon (mission 148).
    fn missions() -> eden_client::ui_missions::MissionNames {
        use eden_client::ui_missions::{MissionNames, NAME_ID_OFFSET, REGION_OFFSET, STRIDE};
        let mut bytes = Vec::new();
        for i in 0..900_u32 {
            let mut row = vec![0_u8; STRIDE];
            let region = if i == 148 { dq_pre() } else { 0 };
            for (at, v) in [
                (NAME_ID_OFFSET, 0x1000_u32.saturating_add(i)),
                (REGION_OFFSET, region),
            ] {
                if let Some(word) = row.get_mut(at..at.saturating_add(4)) {
                    word.copy_from_slice(&v.to_le_bytes());
                }
            }
            bytes.extend_from_slice(&row);
        }
        MissionNames::from_rows(&bytes).unwrap_or_default()
    }

    const fn dq_pre() -> u32 {
        eden_client::daily_quests::REGION_PRESEARING
    }

    /// The dailies' commands: `/zm` writes `PrintDaily`'s line, `/zm
    /// tomorrow` the next one with its start, `/today` eight lines after the
    /// Searing and two before it, `/tomorrow` six; another line is no
    /// command. Fails when `ChatCommand::Daily` is not dispatched.
    #[test]
    fn the_dailies_commands_write_their_lines() {
        use eden_client::chat::ChatUnits;
        use eden_client::daily_quests::commands::{self, DailyCommand, Rotation, When};
        use eden_client::ui_strings::Language;
        let mut ui = WorldUi::default();
        ui.daily.missions = Some(missions());
        ui.alcohol.set_mission(Some(KAMADAN));
        let names = missions();
        let map_name = |m: u32| u16::try_from(m).ok().and_then(|m| names.name_id(m));
        let line = |k, tomorrow| {
            let at = (SHOT_NOW, 0);
            let units = commands::print_line(k, tomorrow, at, Language::ENGLISH, &map_name);
            ChatUnits::from_wire(units.expect("a line"))
        };
        let zm = |w| DailyCommand::One(Rotation::One(Kind::ZaishenMission), w);
        ui.cmd_daily_at(zm(When::Now), (SHOT_NOW, 0));
        ui.cmd_daily_at(zm(When::Tomorrow), (SHOT_NOW, 0));
        assert_eq!(
            ui.chat.queued_texts(),
            [
                line(Kind::ZaishenMission, false),
                line(Kind::ZaishenMission, true)
            ]
        );
        let count = |ui: &mut WorldUi, typed: &str| {
            let before = ui.chat.queued();
            let units: Vec<u16> = typed.encode_utf16().collect();
            assert!(ui.chat_command(&units), "{typed}");
            ui.chat.queued() - before
        };
        assert_eq!(count(&mut ui, "/today"), 8);
        assert_eq!(count(&mut ui, "/dailies"), 8);
        assert_eq!(count(&mut ui, "/tomorrow"), 6);
        assert_eq!(count(&mut ui, "/weekly tomorrow"), 2);
        ui.alcohol.set_mission(Some(148));
        assert_eq!(count(&mut ui, "/today"), 2, "pre-Searing");
        let before = ui.chat.queued();
        ui.cmd_daily_at(
            DailyCommand::One(Rotation::Nicholas, When::Now),
            (SHOT_NOW, 0),
        );
        assert_eq!(
            ui.chat.queued_texts().get(before),
            Some(&line(Kind::Sandford, false))
        );
        assert!(!ui.chat_command(&"/zmx".encode_utf16().collect::<Vec<_>>()));
    }

    /// `/zv take`: no line; the next frame travels to the giver, Embark
    /// Beach. Fails when the pending take is not read in the frame.
    #[test]
    fn a_take_travels_to_the_giver_on_the_next_frame() {
        let mut tree = tree();
        let mut service = StringService::unavailable();
        let all = |_: u32| true;
        let mut ui = WorldUi::default();
        ui.daily.missions = Some(missions());
        ui.alcohol.set_mission(Some(KAMADAN));
        let before = ui.chat.queued();
        assert!(ui.chat_command(&"/zv take".encode_utf16().collect::<Vec<_>>()));
        assert_eq!(ui.chat.queued(), before, "no line");
        assert_eq!(
            frame(&mut ui, &mut tree, &mut service, &all),
            [ItemOrder::Game(GameOrder::TravelMission {
                mission: u16::try_from(map::EMBARK_BEACH).unwrap_or(0),
                territory: 0,
                district: 0,
                language: 0,
                flag: 1,
            })]
        );
        let none: [ItemOrder; 0] = [];
        assert_eq!(frame(&mut ui, &mut tree, &mut service, &all), none, "once");
    }

    /// A cell's travels in turn: a refused one is told and the next tried;
    /// already being in the outpost ends it, and after a travel that goes
    /// nothing more is tried. `/zv take` and a click both write the line.
    /// **Fails if** a refusal is silent, or the giver is travelled to from
    /// the quest's own outpost.
    #[test]
    fn a_refused_travel_is_told() {
        use super::{Adjacency, Outposts, Refusal, Target, travel_order};
        use eden_client::chat::CommType;
        let tables = tables();
        let giver = map::EMBARK_BEACH;
        let quest = KAMADAN + 1;
        let go = |unlocked: &dyn Fn(u32) -> bool, targets: &[Target]| {
            let outposts = Outposts {
                tables: &tables,
                unlocked,
                adjacency: Adjacency::builtin(),
            };
            let mut refused = Vec::new();
            let order = travel_order(Some(HERE), &outposts, targets, &mut refused);
            (order.is_some(), refused)
        };
        let both = [Target::Nearest(quest), Target::Giver(giver)];
        let here = [Target::Nearest(KAMADAN), Target::Giver(giver)];
        assert_eq!(go(&|_| true, &both), (true, vec![]));
        let locked = vec![(Refusal::NoOutpost, quest), (Refusal::Locked, giver)];
        assert_eq!(go(&|_| false, &both), (false, locked));
        let there = vec![(Refusal::AlreadyThere, KAMADAN)];
        assert_eq!(go(&|_| true, &here), (false, there));

        let mut tree = tree();
        let mut service = StringService::unavailable();
        let mut ui = WorldUi::default();
        ui.daily.missions = Some(missions());
        ui.alcohol.set_mission(Some(KAMADAN));
        assert!(ui.chat_command(&"/zv take".encode_utf16().collect::<Vec<_>>()));
        let none: [ItemOrder; 0] = [];
        let locked = |_: u32| false;
        let sent = frame(&mut ui, &mut tree, &mut service, &locked);
        assert_eq!((sent.as_slice(), ui.chat.queued()), (&none[..], 1), "take");
        ui.set_option_pref(PrefId::Eden(EdenPref::DailyQuestsWindow), 1);
        frame(&mut ui, &mut tree, &mut service, &locked);
        click(&mut ui, &mut tree, 0, 0);
        let sent = frame(&mut ui, &mut tree, &mut service, &locked);
        assert_eq!((sent.as_slice(), ui.chat.queued()), (&none[..], 2), "click");
        frame(&mut ui, &mut tree, &mut service, &locked);
        assert_eq!(ui.chat.queued(), 2, "once");
        let channels = ui.chat.queued_channels();
        assert!(channels.iter().all(|&c| c == CommType::Type4.wire()));
    }
}
