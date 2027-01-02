//! The maps' message pump: the session's map messages (exploration, pings
//! and drawings, captures, instance info), quests, party and items.

use std::time::Instant;

use eden_client::maps::canvas::knot_pos;
use eden_client::maps::mission_map::layers::CharMarker;

use super::{MapsHud, district, map_tables};

impl MapsHud {
    /// The party feed's `446 HardMode` (the hard mode, which the
    /// world map's icons read: the hard-mode set, the vanquish frames, a
    /// type-2 zone's icon). Read, not consumed.
    pub fn pump_party(&mut self, items: &[eden_feeds::party_feed::PartyFeedItem]) {
        use eden_feeds::party_feed::PartyFeedItem;
        use eden_link::game::{PartyEvent, PartyMessage};
        for item in items {
            if let PartyFeedItem::Event(PartyEvent::Message(PartyMessage::HardMode { on })) = item {
                self.world.hard = *on != 0;
            }
        }
    }

    /// The inventory feed's hero and quest messages (`StoC` 114/117 and
    /// 73–83): the flag slots and the quest point. Read, not consumed: the
    /// world UI takes the same messages.
    pub fn pump_items(&mut self, messages: &[eden_link::game::ItemMessage]) {
        use eden_link::game::ItemMessage as I;
        for message in messages {
            match message {
                I::HeroActivate { hero, agent, .. } => self.hero_activate(*hero, *agent),
                I::HeroDeactivate { agent } => self.hero_deactivate(*agent),
                I::Quest(q) => self.quest(q),
                _ => {}
            }
        }
    }

    /// One quest message: `73` and `83` select; `81` (and `77`) move a point,
    /// raised only for the active quest; `74`/`82` remove.
    fn quest(&mut self, q: &eden_link::game::QuestMessage) {
        use eden_link::game::QuestMessage as Q;
        let pt =
            |m: &eden_link::game::QuestMarker| [f32::from_bits(m.x_bits), f32::from_bits(m.y_bits)];
        match q {
            Q::Add { id, marker, .. } | Q::Select { id, marker } => {
                self.active_quest = Some(*id);
                self.quest_points.insert(*id, pt(marker));
                self.quest_maps.insert(*id, u32::from(marker.map_to));
                self.quest_point_set(*id, pt(marker));
            }
            Q::Point { id, marker } | Q::Earned { id, marker } => {
                self.quest_points.insert(*id, pt(marker));
                self.quest_maps.insert(*id, u32::from(marker.map_to));
                if self.active_quest == Some(*id) {
                    self.quest_point_set(*id, pt(marker));
                }
            }
            Q::Remove { id } | Q::Complete { id } => {
                self.quest_points.remove(id);
                self.quest_maps.remove(id);
                if self.active_quest == Some(*id) {
                    self.active_quest = None;
                }
                self.mission_map.on_quest_removed(*id);
            }
            _ => {}
        }
    }

    /// The active quest's point, new or the same again: to the mission map,
    /// and the compass's stars and sound unless it has none.
    fn quest_point_set(&mut self, id: u32, p: [f32; 2]) {
        self.mission_map.on_quest_point(id, p);
        self.quest_stars.set(id, p);
    }

    /// A row chosen in the quest log (`None`: the mission's), before the
    /// server answers; `by_hand` unless Eden chose it. It is the active quest at
    /// once; one whose point is not known yet has no marker, stars or sound
    /// until the server sends the point.
    pub fn quest_chosen(&mut self, quest: Option<u32>, by_hand: bool) {
        if !by_hand {
            self.quest_stars.hush();
        }
        let before = std::mem::replace(&mut self.active_quest, quest);
        let point = quest.and_then(|id| Some((id, *self.quest_points.get(&id)?)));
        match point.filter(|(_, p)| p.iter().all(|v| v.is_finite())) {
            Some((id, p)) => self.quest_point_set(id, p),
            None => {
                if let Some(before) = before {
                    self.mission_map.on_quest_removed(before);
                }
            }
        }
    }

    /// The link's map messages since the last frame (`StoC` 138–140: the
    /// exploration bits, `eden_client::maps::cartography`). A `140` is clipped to
    /// the session zone's rect.
    #[allow(clippy::too_many_lines, reason = "one dispatch over the map messages")]
    pub fn pump(&mut self, messages: Vec<eden_link::game::MapMessage>) {
        use eden_link::game::MapMessage as M;
        for message in messages {
            match message {
                M::InitStart { dims, bytes } => {
                    if let Err(error) = self.cartography.init_start(dims, bytes) {
                        tracing::warn!(%error, "cartography: refused");
                    }
                }
                M::Init { words } => self.cartography.init(&words),
                M::Update { cell, radius } => {
                    let zone =
                        self.mission
                            .and_then(|m| map_tables().zone(m))
                            .map_or([0; 4], |z| {
                                let r = z.rect_a;
                                [r.x0, r.y0, r.x1, r.y1]
                            });
                    self.cartography.update(cell, radius, zone);
                }
                M::Draw {
                    player,
                    session,
                    knots,
                } => {
                    let now = self.clock_ms(Instant::now());
                    // A lone point that continues no drawing is a
                    // ping, not drawn while "Hide GW compass pings" is on.
                    let player = u32::from(player);
                    // Drawings while "Hide GW compass drawings" is on.
                    let hide = (self.prefs.hide_pings, self.prefs.hide_drawings);
                    if !self
                        .compass_pings
                        .hides_draw(player, session, knots.len(), now, hide)
                    {
                        self.strokes.add_points(player, session, &knots, now);
                    }
                }
                M::MissionBits { arrays } => {
                    let [primary, secondary, hard_primary, hard_secondary, unlocked] = arrays;
                    tracing::info!(
                        unlocked_words = unlocked.len(),
                        unlocked = unlocked.iter().map(|w| w.count_ones()).sum::<u32>(),
                        "world map: 148 MissionBitsInit"
                    );
                    let bits = eden_client::maps::world_map::icons::MissionBits {
                        primary,
                        secondary,
                        hard_primary,
                        hard_secondary,
                        unlocked,
                        ..Default::default()
                    };
                    self.world.set_bits(bits, map_tables().zones.len());
                }
                // `153`: one more unlocked bit.
                M::MissionUnlock { mission, .. } => {
                    self.world
                        .unlock(u32::from(mission), map_tables().zones.len());
                }
                M::Ping { knot, colour, .. } => {
                    // GWToolbox's `kCompassPing` block.
                    let hide = eden_client::qol::compass_pings::CompassPings::hides_ping(
                        self.prefs.hide_pings,
                    );
                    if !hide {
                        self.strokes.add_ping(knot_pos(knot), colour);
                    }
                }
                // A call's ring follows the agent (red).
                M::AssistRequest { agent, .. } => {
                    self.strokes
                        .add_agent_ping(agent, eden_client::maps::canvas::PING_RED);
                }
                M::MarkerAdd {
                    id,
                    point,
                    colour,
                    flags,
                    file,
                    name,
                } => self.markers.add(
                    id,
                    CharMarker {
                        pos: point.xy(),
                        colour,
                        flags,
                        file,
                        name: name.0,
                    },
                ),
                M::MarkerRemove { id } => self.markers.remove(id),
                M::MarkerColour { id, colour } => self.markers.set_colour(id, colour),
                M::MarkerFile { id, file } => self.markers.set_file(id, file),
                M::FlagParty { point } => self.on_party_flag(point.xy()),
                M::FlagHero { agent, point } => self.on_hero_flag(agent, point.xy()),
                M::VanquishBits { words } => self.world.set_vanquish(words),
                M::VanquishMission { mission, .. } => self.world.add_vanquish(mission),
                M::ChallengeCompleted { words } => self.world.set_challenges(words),
                M::CaptureFinalize { boundary, .. } => {
                    self.faction.table.finalize();
                    self.world.capture_boundary = Some(boundary);
                    // The capture table's batch ends.
                    self.world.captures.finalize(boundary);
                }
                // `282`, a held town's alliance.
                M::Capture {
                    mission,
                    bytes: [rank, faction],
                    value,
                    name,
                    tag,
                    tabard: (_, emblem, _),
                    ..
                } => {
                    // The entry's row too.
                    self.faction
                        .add(mission, [rank, faction], value, (&name.0, &tag.0));
                    self.world.captures.add(
                        u32::from(mission),
                        eden_client::maps::world_map::capture::CaptureEntry { faction, emblem },
                    );
                }
                // The prop states, kept for the quest planner (the session's
                // navmesh keeps its own: `SessionWorld::push_map_messages`).
                M::PropState {
                    tag,
                    state,
                    changed,
                } => {
                    let s = self.prop_states.entry(tag).or_insert(0);
                    *s = (*s & !changed) | (state & changed);
                    self.prop_version = self.prop_version.wrapping_add(1);
                }
                // `409`'s instance fields and `444`: the district list's.
                M::InstanceInfo {
                    mission,
                    map,
                    district,
                    language,
                    ..
                } => {
                    // The instance type pair.
                    self.loaded = Some((u32::from(mission), u32::from(map)));
                    // Now, before this batch's markers and prop states.
                    self.settle_instance();
                    self.district.set_instance(district::InstanceInfo {
                        mission: u32::from(mission),
                        map: u32::from(map),
                        district,
                        language: u32::from(language),
                    });
                }
                M::PartyError { code } => {
                    self.district.party_error();
                    self.search_refused |=
                        eden_client::party_listings::SEARCH_REFUSED.contains(&code);
                    // `retry_map_travel` (`TravelWindow.cpp`
                    // 255–266), off by default.
                    if let Some(t) = self
                        .travel_retry
                        .on_party_error(code, self.prefs.retry_travel)
                    {
                        tracing::info!("district full: the travel again");
                        self.orders.push(t);
                    }
                }
                M::PartyWarning { warning } => self.travel_warning.warn(warning),
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod travel_fog_tests {
    use super::super::fog_of;
    use super::*;
    use eden_link::game::MapMessage as M;

    /// A travel's redirect hands the maps the next instance
    /// (`set_mission`, every frame from the `GameJoin` on) while the world
    /// map is still up; the exploration fog stays as it was each frame until
    /// the next map's `139`/`138` replace it. **Fails if** the instance change
    /// drops the grid.
    #[test]
    fn a_travel_keeps_the_world_maps_fog_until_the_next_grid() {
        let mut hud = MapsHud::default();
        hud.set_mission(Some(10), None);
        hud.pump(vec![M::InitStart {
            dims: [64, 32],
            bytes: 0,
        }]);
        let grid = |hud: &MapsHud| fog_of(&hud.cartography).map(|f| (f.dims(), f.generation()));
        let before = grid(&hud);
        assert!(before.is_some(), "the old map's grid");
        // The redirect: the next instance, a foreign map until its load,
        // frame after frame.
        hud.foreign_map = true;
        for frame in 0..30 {
            hud.set_mission(Some(28), None);
            assert_eq!(grid(&hud), before, "frame {frame}: the old fog stays");
        }
        // The next map's grid arrives: it replaces the old one.
        hud.pump(vec![M::InitStart {
            dims: [96, 32],
            bytes: 0,
        }]);
        assert_eq!(grid(&hud).map(|g| g.0), Some([96, 32]));
    }
}

#[cfg(test)]
mod capture_tests {
    use super::*;
    use eden_link::game::MapMessage as M;

    /// `282` then `283` reach the world map's capture table: the entry's
    /// faction and cape emblem, and the boundary. **Fails if** the `282` arm is
    /// dropped.
    #[test]
    fn the_capture_feed_fills_the_world_maps_table() {
        let mut hud = MapsHud::default();
        hud.pump(vec![
            M::Capture {
                mission: 214,
                bytes: [3, 1],
                value: 0,
                name: eden_network::game::typed::EncodedText::default(),
                tag: eden_network::game::typed::EncodedText::default(),
                tabard: ([1, 2, 3, 4, 5], 17, 0),
            },
            M::CaptureFinalize {
                value: 4,
                boundary: 9,
            },
        ]);
        let entry = hud.world.captures.get(214).expect("the entry");
        assert_eq!((entry.faction, entry.emblem), (1, 17));
        assert_eq!(hud.world.captures.boundary(), Some(9));
    }
}

#[cfg(test)]
mod loaded_map_tests {
    use super::*;
    use eden_client::agent_text::filter::MissionMap;
    use eden_link::game::MapMessage as M;

    /// `421 Redirect` joins mission 542 with mission map kind 2; `409 MapData`
    /// then names 542 with instance type 1, so the client adds the Guild Lord
    /// to its team's parties. A new join forgets the old `409`. **Fails if**
    /// the instance type stays the redirect's.
    #[test]
    fn map_data_names_the_instance_type_after_the_redirect() {
        let info = |mission: u16, map: u8| M::InstanceInfo {
            mission,
            map,
            district: 0,
            language: 0,
            observer: 1,
            tail: Some(0),
        };
        let mut hud = MapsHud::default();
        hud.set_mission(Some(542), Some(2));
        assert_eq!(
            hud.instance_map(),
            Some(MissionMap::Loading),
            "the redirect's 2"
        );
        hud.pump(vec![info(542, 1)]);
        hud.set_mission(Some(542), Some(2));
        assert_eq!(hud.instance_map(), Some(MissionMap::Explorable), "409's 1");
        assert_eq!(hud.mission_map(), 1);
        hud.set_mission(Some(28), Some(0));
        assert_eq!(hud.instance_map(), Some(MissionMap::Outpost), "a new join");
    }

    /// A guild match: the `421` names the guild hall's mission 4 with map 2,
    /// the `409` the battle's 171 with map 1. The hall's `409` follows the
    /// return's `421`. **Fails if** a `409` counts only for the redirect's
    /// mission (the skill bar refused every skill).
    #[test]
    fn a_guild_matchs_map_data_replaces_the_redirects_mission() {
        let info = |mission: u16, map: u8| M::InstanceInfo {
            mission,
            map,
            district: 0,
            language: 0,
            observer: 0,
            tail: None,
        };
        let mut hud = MapsHud::default();
        hud.set_mission(Some(4), Some(2));
        hud.pump(vec![info(4, 0)]);
        assert_eq!(hud.instance_map(), Some(MissionMap::Outpost), "the hall");
        hud.set_mission(Some(4), Some(0));
        hud.set_mission(Some(4), Some(2));
        assert_eq!(hud.instance_map(), Some(MissionMap::Loading), "its 421");
        hud.pump(vec![info(171, 1)]);
        assert_eq!(hud.instance_map(), Some(MissionMap::Explorable), "at once");
        assert_eq!((hud.session_mission(), hud.mission_map()), (Some(171), 1));
        hud.set_mission(Some(171), Some(1));
        assert_eq!((hud.session_mission(), hud.mission_map()), (Some(171), 1));
        hud.set_mission(Some(4), Some(2));
        hud.pump(vec![info(4, 0)]);
        assert_eq!((hud.session_mission(), hud.mission_map()), (Some(4), 0));
    }
}

#[cfg(test)]
mod compass_ping_tests {
    use super::*;
    use eden_link::game::MapMessage as M;

    /// With "Hide GW compass pings" on, a `146` ping and a lone
    /// `145` point that continues no drawing reach no compass ping; a
    /// drawing still draws; with it off both pings show. Fails when
    /// the switch is not read at `146`.
    #[test]
    fn hidden_compass_pings_never_reach_the_canvas() {
        let ping = || M::Ping {
            knot: 0,
            colour: 0xFFFF_0000,
            extra: 0,
        };
        let lone = |session| M::Draw {
            player: 2,
            session,
            knots: vec![0x0001_0001],
        };
        for (hide, pings) in [(false, 2), (true, 0)] {
            let mut hud = MapsHud::default();
            hud.prefs.hide_pings = hide;
            hud.pump(vec![ping(), lone(5)]);
            assert_eq!(hud.strokes.pings().len(), pings, "hide {hide}");
            hud.pump(vec![M::Draw {
                player: 2,
                session: 6,
                knots: vec![0x0001_0001, 0x0002_0002],
            }]);
            assert_eq!(hud.strokes.pings().len(), pings, "hide {hide}: a drawing");
        }
    }
}

#[cfg(test)]
mod quest_tests {
    use super::*;
    use eden_link::game::{ItemMessage, QuestMarker, QuestMessage};

    fn marker(x: f32, y: f32) -> QuestMarker {
        QuestMarker {
            x_bits: x.to_bits(),
            y_bits: y.to_bits(),
            ..QuestMarker::default()
        }
    }

    fn send(hud: &mut MapsHud, q: QuestMessage) {
        hud.pump_items(&[ItemMessage::Quest(q)]);
    }

    /// The stars' sound on the active quest, one frame on.
    fn sounds(hud: &mut MapsHud) -> bool {
        hud.quest_stars.frame(hud.active_quest, 0.01)
    }

    /// **Fails if** a clicked quest waits for the server's answer, one whose
    /// point comes with that answer stays silent, a quest without a point
    /// starts the stars, another quest's point does, or the mission's row
    /// leaves the old quest's marker.
    #[test]
    fn a_chosen_quest_sets_the_compass_at_once() {
        let mut hud = MapsHud::default();
        for (id, x) in [(1, 100.0), (2, 200.0), (3, f32::INFINITY)] {
            let marker = marker(x, x);
            send(&mut hud, QuestMessage::Select { id, marker });
        }
        assert!(!sounds(&mut hud), "no point, no stars");
        hud.quest_chosen(Some(1), true);
        assert_eq!(hud.active_quest, Some(1));
        assert!(sounds(&mut hud));
        let marker_of = |id, x| QuestMessage::Select {
            id,
            marker: marker(x, x),
        };
        send(&mut hud, marker_of(1, 100.0));
        assert!(sounds(&mut hud), "the server's answer, the same point");
        let moved = marker(5.0, 5.0);
        send(
            &mut hud,
            QuestMessage::Point {
                id: 2,
                marker: moved,
            },
        );
        hud.quest_chosen(Some(3), true);
        assert!(
            !sounds(&mut hud),
            "another quest's point, and none of its own"
        );
        assert_eq!(hud.active_quest, Some(3));
        for id in [3, 4] {
            hud.quest_chosen(Some(id), true);
            assert!(!sounds(&mut hud), "{id}: no point yet");
            let marker = marker(7.0, 7.0);
            send(&mut hud, QuestMessage::Point { id, marker });
            assert!(sounds(&mut hud), "{id}: its point, on the first click");
        }
        hud.quest_chosen(Some(2), false);
        assert!(!sounds(&mut hud), "Eden's own choice");
        send(&mut hud, marker_of(2, 5.0));
        assert!(!sounds(&mut hud), "and its answer");
        hud.quest_chosen(None, true);
        assert_eq!(hud.active_quest, None);
    }
}
