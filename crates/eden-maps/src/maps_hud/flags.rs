//! The compass's mouse on the game layer: the hero and party flags
//! (`eden_client::maps::compass::flags`) — the hero-command
//! buttons' clicks, the flagging mode, its drop on the compass, on the
//! mission map (`super::mission`) or on the world
//! (`crate::agent_view::set_flag_drop`), and the flag icons the server's
//! `102`/`103` echoes place — and the local pen
//! (`eden_client::maps::canvas`): a press in the disc (not on a button,
//! not while placing a flag) draws, a click pings, and each 250 ms flush is
//! a `CtoS 43`. The local stroke draws as the received ones do; nothing
//! echoes it.
//!
//! **Every order is sent**, one tracing line
//! each: [`MapsHud::take_orders`] → `crate::map_view::MapView::
//! take_world_orders` → the shell → the game link's item path:
//! `CtoS 27 {x, y, plane}` (14 bytes) and `CtoS 26 {hero, x, y, plane}` (18
//! bytes). Outside `EDEN_FLOW=live` the order is also applied as its echo would be (`103`/`102`
//! repeat the send's fields), so the flag shows offline; live, only the server's echo moves a
//! flag (nothing is predicted).
//!
//! Eden's own: the world drop's plane is the ground pick's; a press on another
//! frame while placing keeps the mode; the flag cursor is set on the root and
//! the compass; hero slots are re-seated from the hero list on every
//! `114`/`117`.
//!
//! Eden-original wiring; the rules are `eden_client::maps::compass::flags`'.

use eden_client::game_order::GameOrder;
use eden_client::inventory::ItemOrder;
use eden_client::maps::compass::flags::{
    ButtonCell, ButtonHit, FLAG_SLOTS, FlagContext, FlagLayout, FlagOrder, Flagging, button_cells,
    drawing_frame, placed,
};
use eden_client::maps::compass::{GamePos, compass_to_world};
use eden_ui::game::compass::{CompassInput as Mouse, DISC_RADIUS, ai_point, canvas_point};
use eden_ui::game::hero_flags::TileState;
use eden_ui::game::{CursorKind, Rect, Tree};

use super::MapsHud;

/// The flag cursor's hotspot.
const CURSOR_HOTSPOT: [u16; 2] = [0, 0];

/// `CtoS 176`'s `int` from the world map's guild-hall travel.
const GUILD_HALL_TRAVEL_FLAG: u8 = 1;

/// `CtoS 178`'s `int` from the world map's Leave Guild Hall.
const MISSION_LOGIN_FLAG: u8 = 1;

/// Whether a logged order stands in for its echo: not on a live link.
fn echo_locally() -> bool {
    !matches!(
        eden_base::flow_mode::this_run(std::env::var_os(eden_base::flow_mode::FLOW_ENV).as_deref()),
        Some(Ok(eden_base::flow_mode::FlowMode::Live))
    )
}

impl MapsHud {
    /// Whether a flag is being placed (the world's next click is its drop).
    pub fn flag_dropping(&self) -> bool {
        self.flagging.active()
    }

    /// The eight flag slots' placed points, for the flags drawn in the world
    /// (`eden_client::agent_model::world_flags`): `None` where none shows.
    pub fn world_flags(&self) -> [Option<[f32; 2]>; FLAG_SLOTS] {
        self.flag_slots.points()
    }

    /// The world's drop: the ground point, `None` when the ray met nothing.
    pub fn drop_on_world(&mut self, point: Option<[f32; 2]>) {
        self.world_drop = Some(point.map(|[x, y]| GamePos { x, y }));
    }

    /// `StoC 103` (or a logged `27`'s echo): the party flag.
    pub(super) fn on_party_flag(&mut self, p: [f32; 2]) {
        self.party_point = Some(p);
        self.mission_map.on_party_flag(p);
        let markers = self.marker_points();
        self.flag_slots
            .set(0, GamePos { x: p[0], y: p[1] }, &markers);
    }

    /// `StoC 102` (or a logged `26`'s echo): one hero's flag.
    pub(super) fn on_hero_flag(&mut self, agent: u32, p: [f32; 2]) {
        // Stored on the hero record, if active.
        if let Some(h) = self.heroes.get_mut(&agent) {
            *h = p;
        }
        self.mission_map.on_hero_flag(agent, p, &self.heroes);
        // The compass's slot is the hero's place; an unknown agent is
        // ignored.
        let slot = self
            .heroes
            .keys()
            .position(|a| *a == agent)
            .map(|i| i.saturating_add(1));
        if let Some(slot) = slot {
            let markers = self.marker_points();
            self.flag_slots
                .set(slot, GamePos { x: p[0], y: p[1] }, &markers);
        }
        // One line per echo.
        tracing::info!(
            agent,
            slot = slot.unwrap_or(0),
            heroes = self.heroes.len(),
            placed = eden_client::maps::compass::flags::placed(GamePos { x: p[0], y: p[1] }),
            "StoC 102 hero flag: compass slot (0 = not an active hero)"
        );
    }

    /// `114 HeroActivate`: `hero`'s agent takes a flag slot. The same hero's
    /// earlier agent goes: a hero has one agent, and the instance it was
    /// activated in is gone (no `117` came for it).
    pub fn hero_activate(&mut self, hero: u16, agent: u32) {
        let stale: Vec<u32> = self
            .hero_ids
            .iter()
            .filter(|&(&a, &h)| h == hero && a != agent)
            .map(|(&a, _)| a)
            .collect();
        for a in stale {
            self.heroes.remove(&a);
            self.hero_ids.remove(&a);
        }
        self.hero_ids.insert(agent, hero);
        self.heroes.entry(agent).or_insert(super::NO_POINT);
        self.reseat_flag_slots();
    }

    /// `117 HeroDeactivate`: the agent's slot goes.
    pub(super) fn hero_deactivate(&mut self, agent: u32) {
        self.heroes.remove(&agent);
        self.hero_ids.remove(&agent);
        self.reseat_flag_slots();
    }

    /// A new mission: the active heroes are the instance's,
    /// so the old ones go; the new instance's `114`s bring them back.
    pub(super) fn drop_heroes(&mut self) {
        self.heroes.clear();
        self.hero_ids.clear();
        self.reseat_flag_slots();
    }

    /// The hero slots from the hero list (a hero came or went).
    pub(super) fn reseat_flag_slots(&mut self) {
        let markers = self.marker_points();
        let points: Vec<[f32; 2]> = self.heroes.values().copied().collect();
        for slot in 1..FLAG_SLOTS {
            let p = points
                .get(slot.saturating_sub(1))
                .copied()
                .unwrap_or(super::NO_POINT);
            self.flag_slots
                .set(slot, GamePos { x: p[0], y: p[1] }, &markers);
        }
    }

    /// The in-game shot's flags (`crate::ingame_shot`): four heroes
    /// `0x1A`..`0x1D` and five placed flags about `at`, as their echoes would
    /// leave them, and a local pen stroke (an arc, one knot every 30 ms).
    /// `heroes` is 4, or 7: heroes 5-7 flagged too, and hero 5 being placed
    /// (its cursor).
    pub fn seed_shot_heroes(&mut self, at: Option<[f32; 2]>, heroes: u8) {
        let [x, y] = at.unwrap_or([0.0, 0.0]);
        for (hero, agent) in (5..=heroes.min(7)).zip(0x1E..) {
            self.hero_activate(u16::from(hero), agent);
        }
        // Four heroes, a test party.
        for (hero, agent) in (1..).zip(0x1A..0x1E) {
            self.hero_activate(hero, agent);
        }
        self.on_party_flag([x + 1500.0, y + 900.0]);
        self.on_hero_flag(0x1A, [x - 1300.0, y + 1900.0]);
        self.on_hero_flag(0x1B, [x + 2600.0, y - 3100.0]);
        // Heroes 3 and 4 flagged too (hero 4's icon
        // is hero 1's cell, as the client's).
        self.on_hero_flag(0x1C, [x - 2900.0, y - 1200.0]);
        self.on_hero_flag(0x1D, [x + 300.0, y - 2600.0]);
        for (agent, p) in (0x1E..).zip([[1800.0, 2400.0], [-2200.0, 500.0], [3300.0, -600.0]]) {
            if self.heroes.contains_key(&agent) {
                self.on_hero_flag(agent, [x + p[0], y + p[1]]);
            }
        }
        if heroes >= 5 {
            self.flagging.mode = 5;
        }
        let arc = |i: u16| {
            let t = f32::from(i) * 0.25;
            GamePos {
                x: x - 2400.0 + t * 1200.0,
                y: y - 1500.0 + (t * 1.2).sin() * 1400.0,
            }
        };
        self.strokes.pen_down(arc(0), 0);
        for i in 1..=8u16 {
            self.strokes.pen_move(arc(i), u64::from(i) * 30);
        }
        self.strokes.pen_up(arc(8));
    }

    /// Every stored marker's game position.
    fn marker_points(&self) -> Vec<GamePos> {
        self.markers
            .iter()
            .map(|(_, m)| GamePos {
                x: m.pos[0],
                y: m.pos[1],
            })
            .collect()
    }

    /// One frame of flagging: the compass's mouse (`mouse`, its frame at
    /// `rect`), the drops the mission map and the world took, the cursor;
    /// returns the client's buttons' cells while the AI control exists
    /// (a map and heroes active) and `prefs.flag_layout` is the client's; else
    /// Eden's row under the compass or its arc round the rim stands in for
    /// them.
    #[allow(clippy::too_many_arguments, reason = "the frame's inputs, each named")]
    #[allow(
        clippy::too_many_lines,
        clippy::collapsible_match,
        reason = "one frame of the AI control; the press latch is taken in the arm, not a guard"
    )]
    pub fn flag_frame(
        &mut self,
        tree: &mut Tree,
        mouse: &[Mouse],
        rect: Rect,
        agent: Option<GamePos>,
        camera: [f32; 2],
        mission_map: u32,
        now_ms: u64,
    ) -> Option<Vec<ButtonCell>> {
        let heroes: Vec<u32> = self.heroes.keys().copied().collect();
        let layout = self.prefs.flag_layout;
        let flag_row = layout != FlagLayout::Client;
        let button_at = |p: [f32; 2]| {
            if flag_row {
                None
            } else {
                eden_client::maps::compass::flags::button_at(p)
            }
        };
        let points: Vec<GamePos> = self
            .heroes
            .values()
            .map(|p| GamePos { x: p[0], y: p[1] })
            .collect();
        let party = self.party_point.unwrap_or(super::NO_POINT);
        let ctx = FlagContext {
            map: mission_map,
            heroes: &heroes,
            party: GamePos {
                x: party[0],
                y: party[1],
            },
            hero_points: &points,
        };
        let shown = mission_map != 0 && !heroes.is_empty();
        let size = [rect.w, rect.h];
        let (origin, basis) = drawing_frame(self.rotation_locked, agent, camera);
        let world = |pos: [f32; 2]| compass_to_world(origin, basis, canvas_point(pos, size));
        let in_disc = |pos: [f32; 2]| {
            let c = canvas_point(pos, size);
            let (u, v) = (c.u - 0.5, c.v - 0.5);
            u * u + v * v < DISC_RADIUS * DISC_RADIUS
        };
        let mut orders = Vec::new();
        for m in mouse {
            match *m {
                Mouse::Move(pos) => {
                    if shown {
                        self.flagging.hover(button_at(ai_point(pos, size)), &ctx);
                    }
                    self.strokes.pen_move(world(pos), now_ms);
                }
                Mouse::Leave => self.flagging.hover(None, &ctx),
                Mouse::Down {
                    button: 0,
                    pos,
                    double,
                } if self.flagging.active() => {
                    let hit = shown.then(|| button_at(ai_point(pos, size))).flatten();
                    orders.extend(if double {
                        self.flagging.drop_double(hit, &ctx)
                    } else {
                        self.flagging.drop_on_compass(
                            hit,
                            None,
                            canvas_point(pos, size),
                            origin,
                            basis,
                            &ctx,
                        )
                    });
                    self.drop_press = true;
                }
                Mouse::Down { button: 0, pos, .. } => {
                    self.drop_press = false;
                    let on_button = shown && button_at(ai_point(pos, size)).is_some();
                    if !on_button && in_disc(pos) {
                        self.compass_press(world(pos), now_ms);
                    }
                }
                Mouse::Up {
                    button: 0,
                    pos,
                    inside,
                } => {
                    if !std::mem::take(&mut self.drop_press) {
                        if shown {
                            let hit = inside.then(|| button_at(ai_point(pos, size))).flatten();
                            orders.extend(self.flagging.click(hit, &ctx));
                        }
                        self.strokes.pen_up(world(pos));
                    }
                }
                _ => {}
            }
        }
        for draw in self.strokes.pen_flush(now_ms) {
            let mut knots = [0u32; 16];
            for (word, k) in knots.iter_mut().zip(&draw.knots) {
                let [x0, x1] = k.x.to_le_bytes();
                let [y0, y1] = k.y.to_le_bytes();
                *word = u32::from_le_bytes([x0, x1, y0, y1]);
            }
            let count = u8::try_from(draw.knots.len().min(16)).unwrap_or(16);
            tracing::info!(
                session = draw.session,
                n = count,
                bytes = draw.wire_len(),
                "compass stroke: CtoS 43 queued"
            );
            self.orders.push(ItemOrder::Game(GameOrder::DrawMinimap {
                session: draw.session,
                count,
                knots,
            }));
        }
        // The rows on the mission map and under the compass, clicked as the
        // client's compass buttons.
        let mut clicks = self.mission_map.take_flag_clicks(tree);
        if let Some(r) = self.compass_flags.as_ref() {
            clicks.extend(r.take_clicks(tree));
        }
        if shown {
            for (hit, double) in clicks {
                orders.extend(if double {
                    self.flagging.row_double_click(hit, &ctx)
                } else {
                    self.flagging.row_click(hit, &ctx)
                });
            }
        }
        if let Some(drop) = self.mission_map.take_flag_drop() {
            orders.extend(self.flagging.drop_at(drop, &ctx));
        }
        if let Some(drop) = self.world_drop.take() {
            orders.extend(self.flagging.drop_at(drop, &ctx));
        }
        if !shown {
            self.flagging = Flagging::default();
        }
        self.mission_map.flag_drop = self.flagging.active();
        // Heroes 4-7's own numbered cursor.
        let mode = self.flagging.mode;
        let cursor = self.flagging.cursor().map(|file_id| {
            if self.prefs.hero_numbers && (4..=7).contains(&mode) {
                CursorKind::HeroFlag { number: mode }
            } else {
                CursorKind::Art {
                    file_id,
                    hotspot: CURSOR_HOTSPOT,
                }
            }
        });
        if cursor.is_some() || self.flag_cursor {
            let root = tree.root();
            tree.set_cursor(root, cursor);
            if let Some(c) = self.compass.as_ref() {
                tree.set_cursor(c.frame, cursor);
            }
            self.flag_cursor = cursor.is_some();
        }
        let cells = (shown && !flag_row).then(|| button_cells(&self.flagging, &ctx).to_vec());
        let mode = self.flagging.mode;
        let state = |b: ButtonHit| match b {
            ButtonHit::Flag(i) => TileState {
                placed: placed(ctx.point(i)),
                placing: mode == i,
                disabled: false,
            },
            // The clear is disabled with no flag
            // placed, and glows (red) while one is.
            ButtonHit::Cancel => {
                let any = (0..=7).any(|i| placed(ctx.point(i)));
                TileState {
                    placed: any,
                    placing: false,
                    disabled: !any,
                }
            }
        };
        let row = if shown { heroes.len() } else { 0 };
        self.mission_map.set_flag_row(tree, row, state);
        if let Some(r) = self.compass_flags.as_mut() {
            if let Some(at) = tree.mobile_place(eden_ui::game::mobile_hud::flags::FLAG_ROW) {
                r.place_in(tree, at);
            } else if layout == FlagLayout::Arc {
                r.place_arc(tree, rect);
                // The arc under the compass's
                // art, as the client's five.
                if let Some(c) = self.compass.as_ref() {
                    eden_ui::game::hero_flags::keep_under(tree, r.frame, c.frame);
                }
            } else {
                let [x, y] = eden_ui::game::compass::bezel_bottom(rect);
                r.place(tree, [x, y + eden_ui::game::hero_flags::COMPASS_GAP]);
            }
            // Hidden, no buttons at all.
            let on = flag_row && layout != FlagLayout::Hidden;
            r.set(tree, if on { row } else { 0 }, state);
        }
        self.give_flag_orders(orders);
        cells
    }

    /// The orders: sent; off a live link, also echoed locally.
    /// A press in the disc at `at` (game units),
    /// as GWToolbox's mouse-down handler (1730-1755): the Target key targets the
    /// nearest agent, the `MoveTo` key walks there (a ping marks it), the Draw
    /// key draws (the client's own drag); with none of them held, nothing.
    fn compass_press(&mut self, at: GamePos, now_ms: u64) {
        use eden_client::maps::compass::click_keys::{Press, nearest, press};
        match press(self.prefs.click_keys, self.click_mods) {
            Press::Target => {
                if let Some(id) =
                    nearest(&self.click_agents, [at.x, at.y], self.prefs.target_gadgets)
                {
                    self.compass_clicks.push(super::CompassClick::Target(id));
                }
            }
            Press::MoveTo => {
                self.compass_clicks
                    .push(super::CompassClick::MoveTo([at.x, at.y]));
                self.strokes
                    .add_ping(at, eden_client::maps::canvas::PING_RED);
            }
            Press::Draw => self.strokes.pen_down(at, now_ms),
            Press::Nothing => {}
        }
    }

    fn give_flag_orders(&mut self, orders: Vec<FlagOrder>) {
        let echo = !orders.is_empty() && echo_locally();
        for order in orders {
            match order {
                FlagOrder::Party { pos } => {
                    tracing::info!(x = pos.x, y = pos.y, plane = 0, "flag all: CtoS 27 queued");
                    self.orders
                        .push(ItemOrder::Game(GameOrder::flag(None, pos.x, pos.y)));
                    if echo {
                        self.on_party_flag([pos.x, pos.y]);
                    }
                }
                FlagOrder::Hero { agent, pos } => {
                    tracing::info!(
                        hero = agent,
                        x = pos.x,
                        y = pos.y,
                        plane = 0,
                        "flag hero: CtoS 26 queued"
                    );
                    self.orders
                        .push(ItemOrder::Game(GameOrder::flag(Some(agent), pos.x, pos.y)));
                    if echo {
                        self.on_hero_flag(agent, [pos.x, pos.y]);
                    }
                }
            }
        }
    }

    /// A `FlagHero` hotkey (`eden_client::qol::flag_hotkey`)
    /// over this HUD's flag points, its orders given as the compass gives
    /// them.
    pub fn flag_hotkey(&mut self, f: &eden_base::world_types::FlagHotkey) {
        let heroes: Vec<u32> = self.heroes.keys().copied().collect();
        let points: Vec<GamePos> = self
            .heroes
            .values()
            .map(|p| GamePos { x: p[0], y: p[1] })
            .collect();
        let party = self.party_point.unwrap_or(super::NO_POINT);
        let ctx = FlagContext {
            map: self.mission_map(),
            heroes: &heroes,
            party: GamePos {
                x: party[0],
                y: party[1],
            },
            hero_points: &points,
        };
        let orders = eden_client::qol::flag_hotkey::orders(
            &ctx,
            f.hero,
            (f.player, f.facing, f.target),
            f.degree,
            f.distance,
        );
        tracing::info!(hero = f.hero, orders = orders.len(), "flag hero hotkey");
        self.give_flag_orders(orders);
    }

    /// The marker an observer chose since the last call (`CtoS 67`).
    pub const fn take_marker_choice(&mut self) -> Option<u32> {
        self.marker_choice.take()
    }

    /// Travels other windows send (a guild hall's visit): the travel confirm's
    /// Yes repeats the last travel sent, whichever window sent it.
    pub fn travels_sent(&mut self, orders: &[ItemOrder]) {
        self.travel_warning.sent(orders);
    }

    /// The orders the maps gave since the last call, for the game link:
    /// flags, strokes, and the world map's travel (`177`, the guild hall's
    /// `176`).
    pub fn take_orders(&mut self) -> Vec<ItemOrder> {
        use eden_client::maps::world_map::TravelRequest;
        let mut out = std::mem::take(&mut self.orders);
        for t in std::mem::take(&mut self.world.travel) {
            match t {
                TravelRequest::Mission {
                    mission,
                    territory,
                    language,
                    district,
                } => out.push(ItemOrder::Game(GameOrder::TravelMission {
                    mission: u16::try_from(mission).unwrap_or(u16::MAX),
                    // The low byte: international (−2) is `0xfe` on the wire
                    //.
                    territory: territory.to_le_bytes()[0],
                    district: u16::try_from(district).unwrap_or(u16::MAX),
                    language: u8::try_from(language).unwrap_or(u8::MAX),
                    flag: 1,
                })),
                // The guild-hall travel.
                TravelRequest::GuildHall => {
                    if let Some(guild) = self.world.guild.guid {
                        tracing::info!(has_guild = true, flag = 1, "world map: CtoS 176 queued");
                        out.push(ItemOrder::Game(GameOrder::TravelGuildHall {
                            guild: eden_client::game_order::GuidBytes(*guild.as_bytes()),
                            flag: GUILD_HALL_TRAVEL_FLAG,
                        }));
                    } else {
                        // Unreachable in the client: without a guild no guild
                        // hall's tag shows.
                        tracing::info!(has_guild = false, "world map: CtoS 176 not sent");
                    }
                }
                // The mission-login travel.
                TravelRequest::LeaveGuildHall => {
                    tracing::info!(flag = MISSION_LOGIN_FLAG, "world map: CtoS 178 queued");
                    out.push(ItemOrder::Game(GameOrder::TravelMissionLogin {
                        flag: MISSION_LOGIN_FLAG,
                    }));
                }
            }
        }
        // The client keeps the last request sent: the travel confirm's Yes
        // sends it again.
        self.travel_warning.sent(&out);
        out
    }
}

#[cfg(test)]
mod tests {
    use eden_client::game_order::GameOrder;
    use eden_client::inventory::ItemOrder;
    use eden_client::maps::world_map::TravelRequest;

    use super::MapsHud;

    /// Leave Guild Hall is `CtoS 178 {1}`, once.
    /// Fails when it is mapped to `176` or dropped.
    #[test]
    fn leave_guild_hall_is_one_travel_mission_login() {
        let mut hud = MapsHud::default();
        hud.world.travel.push(TravelRequest::LeaveGuildHall);
        assert_eq!(
            hud.take_orders(),
            [ItemOrder::Game(GameOrder::TravelMissionLogin { flag: 1 })]
        );
        assert_eq!(hud.take_orders(), []);
    }

    /// GWToolbox's `retry_map_travel` (off by default):
    /// nothing is sent while off; on, a "district full" `444` sends the last
    /// travel again; another error, `/tp stop` and a map change send
    /// nothing. Fails when the switch is not read.
    #[test]
    fn a_full_district_resends_the_travel_only_with_the_switch() {
        use eden_client::qol::travel::DISTRICT_FULL;
        use eden_link::game::MapMessage;
        let t = ItemOrder::Game(GameOrder::TravelMission {
            mission: 449,
            territory: 2,
            district: 0,
            language: 0,
            flag: 1,
        });
        let error = |code| vec![MapMessage::PartyError { code }];
        let mut hud = MapsHud::default();
        hud.note_travels(std::slice::from_ref(&t));
        hud.pump(error(DISTRICT_FULL));
        assert_eq!(hud.take_orders(), [], "off by default");
        hud.prefs.retry_travel = true;
        hud.pump(error(DISTRICT_FULL));
        assert_eq!(hud.take_orders(), [t]);
        hud.pump(error(DISTRICT_FULL - 1));
        assert_eq!(hud.take_orders(), [], "another error");
        hud.stop_travel_retry();
        hud.pump(error(DISTRICT_FULL));
        assert_eq!(hud.take_orders(), [], "/tp stop");
        hud.note_travels(std::slice::from_ref(&t));
        hud.set_mission(Some(449), None);
        hud.pump(error(DISTRICT_FULL));
        assert_eq!(hud.take_orders(), [], "a map change");
    }

    /// `/tp gh` outside the guild hall is the world map's
    /// guild-hall travel (`TravelGH`). Fails when it is always
    /// `LeaveGuildHall`.
    #[test]
    fn tp_gh_outside_the_hall_travels_to_it() {
        let mut hud = MapsHud::default();
        hud.tp_guild_hall();
        assert_eq!(hud.world.travel, [TravelRequest::GuildHall]);
    }

    /// Seven heroes flagged and the party flag give the compass eight icons
    /// (heroes 4-7 wear hero 1's flag; no tint); the mission map keeps the
    /// party flag and heroes 1-3 only.
    #[test]
    fn seven_flagged_heroes_draw_eight_compass_flags() {
        use eden_client::maps::compass::GamePos;
        let mut hud = MapsHud::default();
        hud.set_mission(Some(449), None);
        for (hero, agent) in (1..=7).zip(0x10..) {
            hud.hero_activate(hero, agent);
        }
        hud.on_party_flag([0.0, 0.0]);
        for (i, agent) in (0x10..0x17).enumerate() {
            #[allow(clippy::cast_precision_loss, reason = "a small index")]
            let d = 100.0 * (i as f32 + 1.0);
            hud.on_hero_flag(agent, [d, -d]);
        }
        let basis = eden_client::maps::compass::CompassBasis { x: 0.0, y: 1.0 };
        let draws = hud.flag_slots.draws(GamePos { x: 0.0, y: 0.0 }, basis);
        let cells: Vec<u8> = draws.iter().map(|d| d.cell).collect();
        assert_eq!(cells, [0, 1, 2, 3, 1, 1, 1, 1]);
        let slots: Vec<u8> = draws.iter().map(|d| d.slot).collect();
        assert_eq!(
            slots,
            [0, 1, 2, 3, 4, 5, 6, 7],
            "each hero's own slot, for its number"
        );
        let mut w =
            eden_client::maps::mission_map::layers::Waypoints::seed([0.0, 0.0], &hud.heroes);
        w.on_hero(0x16, [5.0, 5.0], &hud.heroes);
        assert_eq!(w.drawn().count(), 4, "the client's four");
        // On by default: all eight.
        w.numbered = true;
        assert_eq!(
            w.drawn().map(|(i, _)| i).collect::<Vec<_>>(),
            [0, 1, 2, 3, 4, 5, 6, 7]
        );
    }

    /// A hero's agent in the next instance replaces its old one (no `117` comes
    /// for it), and a new mission drops them all; the row is the all-flag, one
    /// flag per hero and the clear, and nothing with no hero (no AI control).
    #[test]
    fn the_flag_row_counts_this_instances_heroes() {
        use eden_client::maps::compass::flags::{ButtonHit, row_buttons};
        let mut hud = MapsHud::default();
        hud.set_mission(Some(449), None);
        for (hero, agent) in (1..=4).zip(0x10..) {
            hud.hero_activate(hero, agent);
        }
        for (hero, agent) in (1..=4).zip(0x20..) {
            hud.hero_activate(hero, agent);
        }
        assert_eq!(
            hud.heroes.keys().copied().collect::<Vec<_>>(),
            [0x20, 0x21, 0x22, 0x23]
        );
        let four: Vec<ButtonHit> = (0..=4)
            .map(ButtonHit::Flag)
            .chain([ButtonHit::Cancel])
            .collect();
        assert_eq!(row_buttons(hud.heroes.len()), four);
        hud.hero_deactivate(0x23);
        assert_eq!(hud.heroes.len(), 3);
        hud.set_mission(Some(28), None);
        assert!(
            hud.heroes.is_empty(),
            "a new mission's heroes come with its 114s"
        );
        assert_eq!(row_buttons(hud.heroes.len()), Vec::new());
    }

    /// `EdenPref::CompassFlagLayout` 0 (and a saved "off") gives the compass
    /// the client's five buttons (all, heroes 1–3, cancel) and takes the
    /// client's annulus clicks; 1 (the saved "on") the row and 2 the arc: the
    /// compass has none and a press there is no button. Fails when `flag_frame`
    /// ignores `prefs.flag_layout`, or `from_pref` maps 1 to the client's.
    #[test]
    fn the_flag_layout_choice_picks_the_compass_layout() {
        use eden_client::maps::compass::flags::FlagLayout;
        use eden_client::maps::compass::flags::{ButtonHit, button_rect};
        use eden_ui::game::Rect;
        use eden_ui::game::compass::CompassInput;
        let mut tree = eden_ui::game::test_support::tree([1024, 768]);
        let rect = Rect::new(0.0, 0.0, 256.0, 256.0 * 1.1);
        // Hero 1's client button's centre, frame-local and top-down.
        let [x0, y0, x1, y1] = button_rect(ButtonHit::Flag(1), 256.0);
        let at = [x0.midpoint(x1), rect.h - y0.midpoint(y1)];
        let click = [
            CompassInput::Down {
                button: 0,
                pos: at,
                double: false,
            },
            CompassInput::Up {
                button: 0,
                pos: at,
                inside: true,
            },
        ];
        for (pref, layout) in [
            (0, FlagLayout::Client),
            (1, FlagLayout::Row),
            (2, FlagLayout::Arc),
            // GWToolbox's "Hide GW compass
            // flagging controls".
            (3, FlagLayout::Hidden),
        ] {
            assert_eq!(FlagLayout::from_pref(pref), layout);
            let flag_row = layout != FlagLayout::Client;
            let mut hud = MapsHud::default();
            hud.heroes.insert(0x1A, super::super::NO_POINT);
            hud.prefs.flag_layout = layout;
            let cells = hud.flag_frame(&mut tree, &click, rect, None, [0.0, 1.0], 1, 0);
            let buttons: Option<Vec<ButtonHit>> =
                cells.map(|c| c.iter().map(|c| c.button).collect());
            if flag_row {
                assert_eq!(buttons, None, "the row stands in");
                assert_eq!(
                    hud.flagging.mode,
                    eden_client::maps::compass::flags::NO_FLAG
                );
            } else {
                let client: Vec<ButtonHit> = (0..4)
                    .map(ButtonHit::Flag)
                    .chain([ButtonHit::Cancel])
                    .collect();
                assert_eq!(buttons, Some(client));
                assert_eq!(hud.flagging.mode, 1, "hero 1's button enters flagging");
            }
        }
    }

    /// A double click on the compass's hero 1 button clears hero 1's flag:
    /// the first click enters flagging, the second press (the double-click
    /// bit) is the drop that clears that flag alone (`CtoS 26` at
    /// `(+inf, +inf)`) and ends flagging; hero 2's flag stays. Fails when the
    /// double press is taken as a plain drop (it only leaves flagging).
    #[test]
    fn a_double_click_on_a_hero_flag_button_cancels_its_flag() {
        use eden_client::maps::compass::flags::{ButtonHit, FlagLayout, NO_FLAG, button_rect};
        use eden_ui::game::Rect;
        use eden_ui::game::compass::CompassInput;
        let mut tree = eden_ui::game::test_support::tree([1024, 768]);
        let rect = Rect::new(0.0, 0.0, 256.0, 256.0 * 1.1);
        let [x0, y0, x1, y1] = button_rect(ButtonHit::Flag(1), 256.0);
        let at = [x0.midpoint(x1), rect.h - y0.midpoint(y1)];
        let press = |double| {
            [
                CompassInput::Down {
                    button: 0,
                    pos: at,
                    double,
                },
                CompassInput::Up {
                    button: 0,
                    pos: at,
                    inside: true,
                },
            ]
        };
        let mut hud = MapsHud::default();
        hud.set_mission(Some(449), None);
        hud.hero_activate(1, 0x10);
        hud.hero_activate(2, 0x11);
        hud.on_hero_flag(0x10, [1.0, 2.0]);
        hud.on_hero_flag(0x11, [3.0, 4.0]);
        hud.prefs.flag_layout = FlagLayout::Client;
        let _ = hud.take_orders();
        let _ = hud.flag_frame(&mut tree, &press(false), rect, None, [0.0, 1.0], 1, 0);
        assert_eq!(hud.flagging.mode, 1, "the first click enters flagging");
        assert_eq!(hud.take_orders(), []);
        let _ = hud.flag_frame(&mut tree, &press(true), rect, None, [0.0, 1.0], 1, 0);
        assert_eq!(hud.flagging.mode, NO_FLAG);
        assert_eq!(
            hud.take_orders(),
            [ItemOrder::Game(GameOrder::flag(
                Some(0x10),
                f32::INFINITY,
                f32::INFINITY
            ))]
        );
    }

    /// Catches a Ctrl press not asking for the nearest agent as the target, an
    /// Alt press not asking for a walk, a plain press not drawing, or a press
    /// drawing as well as targeting.
    #[test]
    fn compass_presses_follow_the_click_keys() {
        use eden_client::maps::compass::GamePos;
        use eden_client::maps::compass::click_keys::Mods;
        let mut hud = MapsHud {
            click_agents: vec![(7, [100.0, 0.0], true), (8, [2000.0, 0.0], true)],
            click_mods: Mods {
                ctrl: true,
                ..Mods::default()
            },
            ..MapsHud::default()
        };
        let at = GamePos { x: 0.0, y: 0.0 };
        hud.compass_press(at, 0);
        assert_eq!(
            hud.take_compass_clicks(),
            [super::super::CompassClick::Target(7)]
        );
        assert!(hud.strokes.pen_flush(100).is_empty(), "no drawing");
        hud.click_mods = Mods {
            alt: true,
            ..Mods::default()
        };
        hud.compass_press(at, 0);
        assert_eq!(
            hud.take_compass_clicks(),
            [super::super::CompassClick::MoveTo([0.0, 0.0])]
        );
        hud.click_mods = Mods::default();
        hud.compass_press(at, 0);
        assert!(hud.take_compass_clicks().is_empty(), "a plain press draws");
    }

    /// The flag echoes reach the world's flag points: a party and a hero
    /// flag place their slots, a move moves the point, `(+inf, +inf)` takes it
    /// away and a new instance takes every point away.
    #[test]
    fn flag_echoes_reach_the_world_flags() {
        use eden_client::maps::compass::flags::FLAG_SLOTS;
        let mut hud = MapsHud::default();
        hud.set_mission(Some(449), None);
        hud.hero_activate(1, 0x10);
        hud.on_party_flag([1.0, 2.0]);
        hud.on_hero_flag(0x10, [3.0, 4.0]);
        let mut want = [None; FLAG_SLOTS];
        want[0] = Some([1.0, 2.0]);
        want[1] = Some([3.0, 4.0]);
        assert_eq!(hud.world_flags(), want);
        hud.on_hero_flag(0x10, [5.0, 6.0]);
        want[1] = Some([5.0, 6.0]);
        assert_eq!(hud.world_flags(), want);
        hud.on_party_flag([f32::INFINITY, f32::INFINITY]);
        want[0] = None;
        assert_eq!(hud.world_flags(), want);
        hud.set_mission(Some(450), None);
        assert_eq!(hud.world_flags(), [None; FLAG_SLOTS]);
    }
}
