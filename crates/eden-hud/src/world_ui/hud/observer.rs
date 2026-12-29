//! The observer window: the session's
//! observable games (`413` / `414` on the item feed, kept as
//! `eden_client::observer::ObserveTable`) projected as
//! `eden_ui::game::observer_window::ObserverView`, the window toggled by the
//! bound action `0xc2` (`B`).
//!
//! **Sends** (exactly the client's): `CtoS 143 ObserveGetList {}` when the window opens and on its 15 s
//! timer (sent only when the last went out 15 s or more ago, else the table is
//! re-read); `CtoS 142 ObserveGame {game}` on Observe (the button, or a chosen
//! game's double click). Each send is one tracing line with the opcode and the
//! game id.
//!
//! **While observing** (the observer flag;
//! `eden_client::observer::ObserverMode`) the action is not the window's: it
//! opens the leave prompt, and its yes is a map travel to the last unobserved
//! mission — `CtoA 41` on the account link, then the join
//! ([`ObserverHost::take_exits`], `Flow::redirect_mission`). From a guild hall
//! it is `CtoA 37` with no guild; the server passes such a request on to a town
//! (`StoC 401`). No `143` goes out and nothing leaves before the yes. A refusal
//! shows the net error's text in a box and the game goes on (unlike the client,
//! where closing the box logs out). Not built: the travel's wait box.
//!
//! Not built: the auto-select's countdown and automatic observe (the playlist).
//! Its pref (`0x1a`) and the categories' (`0x1b + n`) are kept for the session
//! only. An observe refusal has no source yet, so the Observe button stays off
//! after a press until the window reopens.
//!
//! Eden-original glue; the rules are `eden_client::observer`'s.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

use eden_client::game_order::GameOrder;
use eden_client::guild_window::seal;
use eden_client::maps::world_map::district::District;
use eden_client::observer::{self as ob, ObserveGame, ObserveTable, ObserverMode};
use eden_client::tabard::TeamTabard;
use eden_client::ui_strings::{StringKey, StringService, WireHandle};
use eden_link::game::{CharacterMisc, ItemMessage};
use eden_ui::game::dlg_msg::{ConfirmBox, ConfirmText, ERROR_BUTTON, MsgBox};
use eden_ui::game::observer_window::{
    CardText, CategoryView, GameView, ObserverNotify, ObserverView, ObserverWindow, TOGGLE_ACTION,
};
use eden_ui::game::text::LabelText;
use eden_ui::game::{Notify, Tree};

use super::wire_pool::WirePool;

/// The bound action (`0xc2`, `B`).
pub(crate) const TOGGLE_OBSERVER: u16 = TOGGLE_ACTION;
/// The frame timer (15 s): the list's refresh, seconds.
const REFRESH_SECONDS: f64 = 15.0;
/// The leave prompt's strings (the observe-exit confirm).
const LEAVE_TEXT: ConfirmText = ConfirmText {
    body: ob::leave::TEXT,
    yes: ob::leave::YES,
    no: ob::leave::NO,
};
/// The leave prompt's identity in Eden's tree.
const LEAVE_NAME: &str = "ObserveExitConfirm";

/// The refusal's box's name.
const REFUSED_NAME: &str = "RedirectRefused";

/// What the observer camera stands on: an agent or a marker, each replacing the
/// other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Viewpoint {
    /// `172`'s agent.
    Agent(u32),
    /// `173`'s marker (the marker's id).
    Marker(u32),
}

/// The window, the table, and the sends.
#[derive(Debug)]
pub(crate) struct ObserverHost {
    table: ObserveTable,
    window: Option<ObserverWindow>,
    /// The categories shut (pref flag `0x1b + n`, session memory).
    shut: BTreeSet<u32>,
    /// Pref flag `0x1a` (session memory).
    auto_select: bool,
    /// The window's timer: when it last fired (or the window opened).
    timer: Option<Instant>,
    epoch: Instant,
    wires: WirePool,
    orders: Vec<GameOrder>,
    queued: Vec<ObserverNotify>,
    hotkey: Option<LabelText>,
    /// The table's generation the window last showed.
    shown: Option<u64>,
    /// The observer flag and the last unobserved mission.
    mode: ObserverMode,
    /// The open leave prompt.
    leave: Option<ConfirmBox>,
    /// The box of a refused redirect.
    refused: Option<MsgBox>,
    /// The leave prompt's yeses since the last call: the redirect.
    exits: Vec<District>,
    /// `172 ObserverViewpointAgent`'s agent and how many `172`s came:
    /// the camera's agent while observing. Or `173`'s marker, which replaces
    /// the agent; one count for both.
    viewpoint: Option<(Viewpoint, u64)>,
    /// The selections `172` / `173` ask for since the
    /// last call (the manual selection).
    selects: Vec<crate::world_ui::targeting::Select>,
    /// The card's game and clock.
    card: Option<(u32, ob::CardClock)>,
    /// The card's timer: when it was last set.
    card_timer: Option<Instant>,
    /// The card's `TxtTime` text.
    card_time: Option<WireHandle>,
}

impl Default for ObserverHost {
    fn default() -> Self {
        Self {
            table: ObserveTable::default(),
            window: None,
            shut: BTreeSet::new(),
            auto_select: false,
            timer: None,
            epoch: Instant::now(),
            wires: WirePool::default(),
            orders: Vec::new(),
            queued: Vec::new(),
            hotkey: None,
            shown: None,
            mode: ObserverMode::default(),
            leave: None,
            refused: None,
            exits: Vec::new(),
            viewpoint: None,
            selects: Vec::new(),
            card: None,
            card_timer: None,
            card_time: None,
        }
    }
}

/// The shot page's invented view (`hud::shot`): category names from the
/// client's table, profession names standing in for the coded game names (the
/// shot has no string service for wire text), each row's icon the cell
/// `icon_cell` gives an invented zone `(kind, chronology)`; the window chooses
/// the first game itself, then the shot picks [`SHOT_GAME`].
pub(super) fn shot_view() -> ObserverView {
    let id = |n: u32| StringKey::Id(n);
    let name = |p: u8| id(eden_client::profession_string_id(p).unwrap_or(ob::NO_GAME_NAME));
    let game = |key: u32, p: u8, event: Option<u32>, zone: (u32, u32)| GameView {
        key,
        title: name(p),
        event: event.map(id),
        icon: ob::icon_cell(
            &ObserveGame {
                id: key,
                mission: 0,
                sort: 0,
                category: 0,
                event: if event.is_some() { 3 } else { 0 },
                teams: Vec::new(),
                tabards: Vec::new(),
                colours: Vec::new(),
            },
            Some(zone),
        ),
        tabards: None,
        teams: None,
        mission: None,
        thumbnail: 0,
    };
    let names = eden_base::game_tables::exe_tables().0;
    let tables = eden_maps::maps_hud::map_tables();
    ObserverView {
        categories: vec![
            CategoryView {
                key: 0,
                header: id(ob::CATEGORY_NAMES[0]),
                open: true,
                games: vec![game(1, 1, Some(ob::EVENT_NAMES[2]), (0, 0))],
            },
            CategoryView {
                key: 7,
                header: id(ob::CATEGORY_NAMES[1]),
                open: true,
                games: vec![
                    GameView {
                        tabards: Some(SHOT_TABARDS),
                        teams: Some(SHOT_TABARDS.map(|t| CardText {
                            name: name(u8::try_from(t.colour).unwrap_or(0)),
                            colour: ob::team_text_colour(t.colour).unwrap_or(ob::CARD_TEXT_COLOUR),
                        })),
                        mission: names.name_id(SHOT_MISSION).map(id),
                        thumbnail: eden_maps::maps_hud::world::info::mission_thumbnail(
                            tables,
                            u32::from(SHOT_MISSION),
                        ),
                        ..game(2, 2, None, (6, 3))
                    },
                    game(3, 3, None, (6, 9)),
                ],
            },
            CategoryView {
                key: 3,
                header: id(ob::CATEGORY_NAMES[2]),
                open: false,
                games: vec![game(4, 4, None, (3, 0))],
            },
        ],
        auto_select: false,
    }
}

/// The shot's chosen game (its card shows [`SHOT_TABARDS`], the team names
/// as the professions of the team colours, in those colours).
pub(super) const SHOT_GAME: u32 = 2;
/// The shot card's mission (mission `0x4b`, the one with its own icon cell) for
/// its name and thumbnail.
const SHOT_MISSION: u16 = 0x4b;
/// The shot card's minutes.
const SHOT_MINUTES: u32 = 17;

/// The shot card's `TxtTime` (**invented** stand-in: the elapsed text alone,
/// `0x663 {17, minutes}`; the `0x33d` wrapper is wire text the shot cannot
/// resolve).
pub(super) fn shot_time() -> Option<StringKey> {
    use eden_client::guild_window::{ELAPSED, ELAPSED_UNITS, elapsed};
    let (unit, n) = elapsed(SHOT_MINUTES * 60);
    StringKey::nested_numbered(ELAPSED, &[*ELAPSED_UNITS.get(unit)?], n)
}

/// The shot's invented card tabards: a guild cape in team colour 1, and a
/// team without one in colour 4.
const SHOT_TABARDS: [TeamTabard; 2] = [
    TeamTabard {
        colour: 1,
        tabard: Some(eden_client::tabard::GuildTabard {
            background_colour: 0x3a,
            pattern_colour: 0x8f,
            emblem_colour: 0xc5,
            background: 2,
            pattern: 5,
            emblem: 40,
            dye: 0,
        }),
    },
    TeamTabard {
        colour: 4,
        tabard: None,
    },
];

/// The leave prompt (the observe-exit confirm), as the action and the shot page
/// open it.
pub(super) fn open_leave(tree: &mut Tree) -> ConfirmBox {
    ConfirmBox::open(tree, LEAVE_TEXT, ob::leave::FRAME_CODE, LEAVE_NAME)
}

/// A `413` team's colour among its seven bytes (`{bits, colour, ..}`).
const TEAM_COLOUR_BYTE: usize = 1;

/// `413`'s fields as the table keeps them.
fn game(e: &eden_link::game::ObserveGameEntry) -> ObserveGame {
    ObserveGame {
        id: e.game,
        mission: e.words[0],
        sort: e.words[1],
        category: e.bytes[0],
        event: e.bytes[1],
        teams: e.teams.iter().take(2).map(|t| t.name.0.clone()).collect(),
        tabards: e
            .teams
            .iter()
            .take(2)
            .map(|t| TeamTabard::from_observe_team(&t.bytes, t.word, t.byte))
            .collect(),
        // The team's colour byte (`TeamTabard::from_observe_team`'s
        // `bytes[1]`), before the tabard's default.
        colours: e
            .teams
            .iter()
            .take(2)
            .map(|t| u32::from(t.bytes[TEAM_COLOUR_BYTE]))
            .collect(),
    }
}

impl ObserverHost {
    /// The item feed's `413` / `414`, and `172`.
    pub(crate) fn pump(&mut self, m: &ItemMessage) {
        match m {
            ItemMessage::ObserveGameEntry(e) => self.table.add(game(e)),
            ItemMessage::ObserveGameListFinalize => self.table.finalize(),
            // Selects the agent when the message's flag is set.
            ItemMessage::Service(CharacterMisc::ViewpointAgent { agent, flag }) => {
                self.set_viewpoint(Viewpoint::Agent(*agent));
                if *flag != 0 {
                    self.selects
                        .push(crate::world_ui::targeting::Select::Agent(*agent));
                }
            }
            // Puts the camera on the marker, then clears the selection whatever
            // the flag.
            ItemMessage::Service(CharacterMisc::ViewpointMarker { marker, .. }) => {
                self.set_viewpoint(Viewpoint::Marker(*marker));
                self.selects.push(crate::world_ui::targeting::Select::Clear);
            }
            _ => {}
        }
    }

    fn set_viewpoint(&mut self, to: Viewpoint) {
        let count = self.viewpoint.map_or(0, |(_, n)| n.wrapping_add(1));
        self.viewpoint = Some((to, count));
    }

    /// The selections `172` / `173` asked for since
    /// the last call, while observing.
    pub(crate) fn take_selects(&mut self) -> Vec<crate::world_ui::targeting::Select> {
        let selects = std::mem::take(&mut self.selects);
        if self.mode.is_observer() {
            selects
        } else {
            Vec::new()
        }
    }

    /// `409`'s mission and observer byte; a new instance has no viewpoint yet.
    pub(crate) fn set_instance(&mut self, mission: u32, observer: u8) {
        self.mode.on_map_data(mission, observer);
        self.viewpoint = None;
    }

    /// The box of a refused redirect.
    pub(crate) fn refused(&mut self, tree: &mut Tree, text: StringKey) {
        if let Some(old) = self.refused.take() {
            old.close(tree);
        }
        self.refused = Some(MsgBox::open(tree, REFUSED_NAME, text, &[ERROR_BUTTON]));
    }

    /// The camera's agent while observing, with its `172`'s count; `None`
    /// off observer mode or before a `172`.
    pub(crate) fn follow(&self) -> Option<(u32, u64)> {
        match self.viewpoint.filter(|_| self.mode.is_observer())? {
            (Viewpoint::Agent(agent), count) => Some((agent, count)),
            (Viewpoint::Marker(_), _) => None,
        }
    }

    /// The camera's marker while observing, with the viewpoint's count; `None`
    /// when the viewpoint is an agent or unknown.
    pub(crate) fn follow_marker(&self) -> Option<(u32, u64)> {
        match self.viewpoint.filter(|_| self.mode.is_observer())? {
            (Viewpoint::Marker(marker), count) => Some((marker, count)),
            (Viewpoint::Agent(_), _) => None,
        }
    }

    /// The observer flag.
    pub(crate) const fn observer(&self) -> bool {
        self.mode.is_observer()
    }

    /// The leave prompt's redirects since the last call
    /// (`Flow::redirect_mission`).
    pub(crate) fn take_exits(&mut self) -> Vec<District> {
        std::mem::take(&mut self.exits)
    }

    /// The title hotkey's label (the title hotkey set).
    pub(crate) fn set_hotkey(&mut self, key: Option<LabelText>) {
        self.hotkey = key;
    }

    /// The millisecond clock.
    fn now_ms(&self) -> u64 {
        u64::try_from(self.epoch.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    /// The card's time text: on a new choice the clock starts from the game's minutes
    /// with a 30 s timer, and ticks when it fires. Assumed: a list refresh that keeps
    /// the chosen game keeps its clock.
    fn card_frame(&mut self, tree: &mut Tree, service: &mut StringService) {
        let chosen = self.window.as_ref().and_then(ObserverWindow::chosen);
        let now = self.now_ms();
        let changed = match (&mut self.card, chosen) {
            (Some((game, clock)), Some(c)) if *game == c => {
                let fired = self
                    .card_timer
                    .is_some_and(|t| t.elapsed().as_secs_f64() >= ob::CARD_TIMER_SECONDS);
                if fired {
                    self.card_timer = Some(Instant::now());
                }
                fired && clock.tick(now)
            }
            (None, None) => false,
            _ => {
                self.card = chosen
                    .and_then(|c| self.table.find(c))
                    .map(|g| (g.id, ob::CardClock::new(u32::from(g.sort), now)));
                self.card_timer = self.card.map(|_| Instant::now());
                true
            }
        };
        if !changed {
            return;
        }
        if let Some(old) = self.card_time.take() {
            service.release(old);
        }
        self.card_time = self
            .card
            .and_then(|(_, clock)| seal(ob::card_time(clock.minutes())?))
            .map(|wire| service.submit_wire(wire));
        if let Some(w) = &self.window {
            w.set_card_time(tree, self.card_time.map(StringKey::Wire));
        }
    }

    /// The observe-list query.
    fn query(&mut self) {
        let now = self.now_ms();
        if self.table.query(now) {
            tracing::info!("observer window: CtoS 143 ObserveGetList sent");
            self.orders.push(GameOrder::ObserveGetList);
        } else {
            // The window re-reads the table.
            self.shown = None;
        }
    }

    /// The bound action: toggles the window, or while observing opens the
    /// leave prompt (module docs). `true` when it was the toggle.
    pub(crate) fn key(&mut self, tree: &mut Tree, action: u16) -> bool {
        if action != TOGGLE_OBSERVER {
            return false;
        }
        if self.mode.is_observer() {
            // Assumed: a second press while the prompt is up adds none.
            if !self.leave.as_ref().is_some_and(|b| b.is_live(tree)) {
                tracing::info!("observer: the leave prompt (0x33e) opened");
                self.leave = Some(open_leave(tree));
            }
            return true;
        }
        if let Some(w) = self.window.take() {
            w.close(tree);
            self.timer = None;
        } else {
            let w = ObserverWindow::open(
                tree,
                &ObserverView {
                    auto_select: self.auto_select,
                    ..ObserverView::default()
                },
            );
            w.set_hotkey(tree, self.hotkey.clone());
            self.window = Some(w);
            self.shown = None;
            self.timer = Some(Instant::now());
            self.query();
        }
        true
    }

    /// The window lays out again with its help text measured, the refusal's box
    /// with its error text.
    pub(crate) fn layout(
        &mut self,
        tree: &mut Tree,
        forms: Option<&eden_client::ui_forms::UiForms>,
        res: &mut eden_ui::game::Resources,
    ) {
        if let Some(w) = &self.window {
            w.layout(tree, forms, Some(res));
        }
        if let Some(b) = self.refused.as_mut() {
            b.layout(tree, res);
        }
    }

    /// The sends since the last call.
    pub(crate) fn take_orders(&mut self) -> Vec<GameOrder> {
        std::mem::take(&mut self.orders)
    }

    /// A notify for the window. `true` when taken.
    pub(crate) fn on_notify(&mut self, tree: &mut Tree, n: Notify) -> bool {
        if self.refused.as_ref().is_some_and(|b| b.owns(n)) {
            if let Some(b) = self.refused.take() {
                b.close(tree);
            }
            return true;
        }
        let Some(w) = self.window.as_mut() else {
            return false;
        };
        match w.notify(tree, n) {
            ObserverNotify::Pass(_) => false,
            other => {
                self.queued.push(other);
                true
            }
        }
    }

    /// One frame: the taken notifies, the timer, then the window follows the
    /// table.
    pub(crate) fn frame(&mut self, tree: &mut Tree, service: &mut StringService) {
        self.leave_frame(tree);
        for n in std::mem::take(&mut self.queued) {
            match n {
                ObserverNotify::Pass(_) | ObserverNotify::Consumed => {}
                ObserverNotify::Closed => {
                    if let Some(w) = self.window.take() {
                        w.close(tree);
                    }
                    self.timer = None;
                }
                ObserverNotify::Toggle(c) => {
                    if !self.shut.remove(&c) {
                        self.shut.insert(c);
                    }
                    self.shown = None;
                }
                ObserverNotify::AutoSelect(on) => self.auto_select = on,
                ObserverNotify::Observe(game) => {
                    tracing::info!(game, "observer window: CtoS 142 ObserveGame sent");
                    self.orders.push(GameOrder::ObserveGame { game });
                }
            }
        }
        // The window does not outlive the observe join, so its timer sends no
        // `143` while observing.
        if self.mode.is_observer()
            && let Some(w) = self.window.take()
        {
            w.close(tree);
            self.timer = None;
        }
        self.list_frame(tree, service);
        // After the list: a refresh's own choice (the first game) sets the
        // card in the same frame.
        self.card_frame(tree, service);
    }

    /// The timer, then the window follows the table.
    fn list_frame(&mut self, tree: &mut Tree, service: &mut StringService) {
        if self.window.is_none() {
            return;
        }
        // The timer arm: the observe-list query, re-armed at 15 s.
        if self
            .timer
            .is_some_and(|t| t.elapsed().as_secs_f64() >= REFRESH_SECONDS)
        {
            self.timer = Some(Instant::now());
            self.query();
        }
        if self.shown == Some(self.table.generation()) {
            return;
        }
        self.shown = Some(self.table.generation());
        let view = self.view(service);
        self.wires.sweep(service);
        if let Some(w) = self.window.as_mut() {
            w.update(tree, &view);
        }
    }

    /// The leave prompt's answer: yes travels (`ObserverMode::exit`); no (or
    /// Escape) closes it.
    fn leave_frame(&mut self, tree: &mut Tree) {
        let Some(answer) = self.leave.as_ref().and_then(|b| b.take_answer(tree)) else {
            return;
        };
        if let Some(b) = self.leave.take() {
            b.close(tree);
        }
        if !answer {
            return;
        }
        if let Some(to) = self.mode.exit() {
            tracing::info!(
                mission = to.mission,
                "observer: leave confirmed, the redirect queued"
            );
            self.exits.push(to);
        } else {
            tracing::info!("observer: leave confirmed with no unobserved mission");
        }
    }

    /// The game list refresh's projection: the games by category (ascending),
    /// each category's games by `sort`.
    fn view(&mut self, service: &mut StringService) -> ObserverView {
        let zones = eden_base::game_tables::exe_tables().0;
        let tables = eden_maps::maps_hud::map_tables();
        let zone = |m: u16| {
            zones
                .kind_flags(m)
                .map(|(kind, _)| kind)
                .zip(zones.chronology(m))
        };
        let mut by_category: BTreeMap<u32, Vec<&ObserveGame>> = BTreeMap::new();
        for g in self.table.games() {
            by_category.entry(ob::ui_category(g)).or_default().push(g);
        }
        let wires = &mut self.wires;
        let categories = by_category
            .into_iter()
            .filter_map(|(key, mut games)| {
                games.sort_by_key(|g| g.sort);
                let first = games.first()?;
                let header = wires.key(service, ob::category_name(key, first))?;
                Some(CategoryView {
                    key,
                    header,
                    open: !self.shut.contains(&key),
                    games: games
                        .iter()
                        .filter_map(|g| {
                            Some(GameView {
                                key: g.id,
                                title: wires.key(service, ob::game_name(g))?,
                                event: (1..=24)
                                    .contains(&g.event)
                                    .then(|| wires.key(service, ob::event_name(g)))
                                    .flatten(),
                                icon: ob::icon_cell(g, zone(g.mission)),
                                tabards: ob::card_tabards(g),
                                teams: ob::card_teams(g).and_then(|teams| {
                                    let [one, two] = teams.map(|t| {
                                        Some(CardText {
                                            name: wires.key(service, Some(t.name))?,
                                            colour: t.colour,
                                        })
                                    });
                                    Some([one?, two?])
                                }),
                                mission: zones.name_id(g.mission).map(StringKey::Id),
                                thumbnail: eden_maps::maps_hud::world::info::mission_thumbnail(
                                    tables,
                                    u32::from(g.mission),
                                ),
                            })
                        })
                        .collect(),
                })
            })
            .collect();
        ObserverView {
            categories,
            auto_select: self.auto_select,
        }
    }
}

#[cfg(test)]
mod tests {
    use eden_client::game_order::GameOrder;
    use eden_client::ui_strings::StringService;
    use eden_ui::game::dlg_msg::SLOT_YES;
    use eden_ui::game::{GameInput, Tree};

    use super::{ObserverHost, TOGGLE_OBSERVER};
    use crate::world_ui::test_support::stepped_1280x720 as tree;

    fn click(tree: &mut Tree, frame: eden_ui::game::FrameId) {
        let rect = tree.abs_rect(frame).expect("a placed button");
        let rect = tree.scale().to_device(rect);
        let at = [rect.x + rect.w * 0.5, rect.y + rect.h * 0.5];
        for pressed in [true, false] {
            let _ = tree.input(GameInput::PointerButton {
                pos: at,
                primary: true,
                pressed,
            });
        }
    }

    /// Off observer mode `B` is the window and its `143`.
    #[test]
    fn the_action_opens_the_window_when_not_observing() {
        let mut tree = tree();
        let mut host = ObserverHost::default();
        host.set_instance(248, 0);
        assert!(host.key(&mut tree, TOGGLE_OBSERVER));
        assert!(host.window.is_some());
        assert!(host.leave.is_none());
        assert_eq!(host.take_orders(), [GameOrder::ObserveGetList]);
    }

    /// Observing, `B` is the leave prompt: no window, no `143`, nothing
    /// leaves before its yes. Yes asks for the last unobserved mission, a guild
    /// hall's too (the session sends that one as `CtoA 37` with no guild). A
    /// refusal is a box, and yes works again after it.
    #[test]
    fn leaving_asks_for_the_last_mission_and_again_after_a_refusal() {
        const HALL: u32 = 4;
        let mut tree = tree();
        let mut service = StringService::unavailable();
        let mut host = ObserverHost::default();
        host.set_instance(HALL, 0);
        host.set_instance(5, 1);
        assert!(host.observer());
        for pass in 0..2 {
            assert!(host.key(&mut tree, TOGGLE_OBSERVER), "pass {pass}");
            if pass == 0 {
                assert!(
                    host.key(&mut tree, TOGGLE_OBSERVER),
                    "a second press adds none"
                );
                assert!(host.window.is_none());
                assert_eq!(host.take_orders(), [], "no 143 while observing");
                host.frame(&mut tree, &mut service);
                assert_eq!(host.take_exits(), [], "nothing before the yes");
            }
            let frame = host.leave.as_ref().expect("the prompt").frame();
            let yes = tree.child(frame, SLOT_YES).expect("its yes");
            click(&mut tree, yes);
            host.frame(&mut tree, &mut service);
            let asked: Vec<u32> = host.take_exits().iter().map(|d| d.mission).collect();
            assert_eq!(asked, [HALL], "pass {pass}");
            assert!(host.leave.is_none(), "the prompt closed");
            assert_eq!(host.take_orders(), []);
            host.refused(&mut tree, super::StringKey::Id(0x4ee));
            let shown = host.refused.as_ref().expect("the refusal's box");
            let ok = shown.button(super::ERROR_BUTTON.0).expect("its OK");
            assert!(tree.rect(ok).is_some_and(|r| r.w > 0.0), "placed");
            assert!(host.on_notify(&mut tree, eden_ui::game::Notify::Activated(ok)));
            assert!(host.refused.is_none(), "closed");
        }
    }

    /// A chosen game starts the card's clock at its minutes and sets the time
    /// text; the window chooses the first game itself; closing the window drops
    /// both.
    #[test]
    fn the_chosen_game_sets_the_card_time() {
        let mut tree = tree();
        let mut service = StringService::unavailable();
        let mut host = ObserverHost::default();
        host.table.add(super::ObserveGame {
            id: 9,
            mission: 0,
            sort: 42,
            category: 0,
            event: 0,
            teams: Vec::new(),
            tabards: Vec::new(),
            colours: Vec::new(),
        });
        host.table.finalize();
        host.key(&mut tree, TOGGLE_OBSERVER);
        host.frame(&mut tree, &mut service);
        let (game, clock) = host.card.expect("the card's clock");
        assert_eq!((game, clock.minutes()), (9, 42));
        assert!(host.card_time.is_some(), "TxtTime set");
        host.key(&mut tree, TOGGLE_OBSERVER);
        host.frame(&mut tree, &mut service);
        assert!(host.card.is_none() && host.card_time.is_none());
    }

    /// A tree opened or shut leaves the list under the help text's lines and
    /// the check box, scrolled where it was, or to its end when it got shorter.
    /// **Fails if** the frame that opens or shuts it is drawn with the help text
    /// counted as one line (the list jumped over the box) or past the list's end.
    #[test]
    fn opening_a_tree_does_not_move_the_list_for_a_frame() {
        use crate::world_ui::WorldUi;
        use crate::world_ui::test_support::{land, on_1280x800};
        use eden_ui::game::widgets::scroll_view::ScrollView;
        let mut res = eden_ui::game::test_support::stepped_resources();
        eden_ui::game::test_support::insert_ascii_faces(&mut res);
        let mut tree = on_1280x800(&res);
        let mut service = StringService::unavailable();
        let mut ui = WorldUi::default();
        for sort in 1..=40_u16 {
            ui.hud.observer.table.add(super::ObserveGame {
                id: u32::from(sort),
                mission: 0,
                sort,
                category: 0,
                event: 0,
                teams: Vec::new(),
                tabards: Vec::new(),
                colours: Vec::new(),
            });
        }
        ui.hud.observer.table.finalize();
        ui.hud.observer.key(&mut tree, TOGGLE_OBSERVER);
        let agents = std::collections::BTreeMap::new();
        // One frame: the list's top and how far it is scrolled, as drawn.
        let mut frame = |ui: &mut WorldUi, tree: &mut Tree| {
            ui.hud_pass(tree, &mut res, &mut service, None, &agents);
            let help = super::StringKey::Id(eden_ui::game::observer_window::HELP_TEXT);
            land(&mut res, help, &"many words to wrap ".repeat(20));
            let list = ui.hud.observer.window.as_ref().expect("open").list();
            let top = tree.abs_rect(list).expect("placed").y;
            let pos = tree.control_mut::<ScrollView>(list).expect("a list").pos();
            (top, pos, list)
        };
        let (one_line, _, list) = frame(&mut ui, &mut tree);
        let (top, _, _) = frame(&mut ui, &mut tree);
        assert!(top > one_line + 20.0, "{top} {one_line}");
        let key = ui
            .hud
            .observer
            .view(&mut StringService::unavailable())
            .categories[0]
            .key;
        for (scrolled, shut) in [(0, 0), (120, 0), (i32::MAX, 0)] {
            let view = tree.control_mut::<ScrollView>(list).expect("a list");
            view.set_pos(scrolled);
            let before = view.pos();
            assert!((before > 0) == (scrolled > 0), "{before}");
            ui.hud.observer.shown = None;
            assert_eq!(frame(&mut ui, &mut tree), (top, before, list), "a refresh");
            for open in [false, true] {
                ui.hud
                    .observer
                    .queued
                    .push(super::ObserverNotify::Toggle(key));
                let (now, pos, _) = frame(&mut ui, &mut tree);
                assert_eq!((now, pos), (top, shut), "open {open}");
            }
        }
    }

    /// The window open at the observe join closes: no `143` from its timer
    /// while observing.
    #[test]
    fn the_window_closes_when_observing_begins() {
        let mut tree = tree();
        let mut service = StringService::unavailable();
        let mut host = ObserverHost::default();
        host.set_instance(248, 0);
        host.key(&mut tree, TOGGLE_OBSERVER);
        let _ = host.take_orders();
        host.set_instance(5, 1);
        host.frame(&mut tree, &mut service);
        assert!(host.window.is_none());
        assert!(host.timer.is_none());
        assert_eq!(host.take_orders(), []);
    }

    /// `172` names the camera's agent only while observing; each one counts,
    /// and a new instance forgets it.
    #[test]
    fn the_viewpoint_follows_172_while_observing() {
        use eden_link::game::{CharacterMisc, ItemMessage};
        let view = |agent| ItemMessage::Service(CharacterMisc::ViewpointAgent { agent, flag: 0 });
        let mut host = ObserverHost::default();
        host.pump(&view(0x36));
        assert_eq!(host.follow(), None, "not observing");
        host.set_instance(5, 1);
        host.pump(&view(0x36));
        assert_eq!(host.follow(), Some((0x36, 0)));
        host.pump(&view(0x36));
        assert_eq!(
            host.follow(),
            Some((0x36, 1)),
            "the same player again counts"
        );
        host.set_instance(248, 0);
        assert_eq!(host.follow(), None);
    }

    /// `173 ObserverViewpointMarker` puts the camera on
    /// the marker and drops the agent, counted with the `172`s, then clears the
    /// target; a `172` with its flag set selects its agent. **Fails if** `173`
    /// is dropped (the camera keeps the old agent).
    #[test]
    fn a_viewpoint_marker_replaces_the_agent() {
        use crate::world_ui::targeting::Select;
        use eden_link::game::{CharacterMisc, ItemMessage};
        let agent =
            |agent, flag| ItemMessage::Service(CharacterMisc::ViewpointAgent { agent, flag });
        let marker =
            |marker| ItemMessage::Service(CharacterMisc::ViewpointMarker { marker, flag: 0 });
        let mut host = ObserverHost::default();
        host.set_instance(5, 1);
        host.pump(&agent(0x36, 0));
        assert_eq!(host.take_selects(), []);
        host.pump(&marker(3));
        assert_eq!(host.follow(), None, "the agent is zeroed");
        assert_eq!(host.follow_marker(), Some((3, 1)));
        assert_eq!(host.take_selects(), [Select::Clear]);
        host.pump(&agent(0x37, 1));
        assert_eq!(host.follow(), Some((0x37, 2)));
        assert_eq!(host.follow_marker(), None);
        assert_eq!(host.take_selects(), [Select::Agent(0x37)]);
        host.set_instance(248, 0);
        assert_eq!(host.follow_marker(), None, "a new instance");
    }

    /// The prompt's no (here: the box gone, as Escape does) sends nothing.
    #[test]
    fn a_closed_prompt_sends_nothing() {
        let mut tree = tree();
        let mut service = StringService::unavailable();
        let mut host = ObserverHost::default();
        host.set_instance(248, 0);
        host.set_instance(5, 1);
        host.key(&mut tree, TOGGLE_OBSERVER);
        let frame = host.leave.as_ref().expect("the prompt").frame();
        tree.remove(frame);
        host.frame(&mut tree, &mut service);
        assert_eq!(host.take_exits(), []);
        assert!(host.leave.is_none());
    }
}
