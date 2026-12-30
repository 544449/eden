use super::*;

fn inputs<'a>(
    points: &'a BTreeMap<u32, [f32; 2]>,
    maps: &'a BTreeMap<u32, u32>,
    player: MapPoint,
) -> QuestInputs<'a> {
    QuestInputs {
        mission: Some(7),
        player: Some(player),
        points,
        maps,
        active: Some(101),
        marker: None,
        prop_states: &NO_PROPS,
        prop_version: 0,
    }
}

/// No prop states.
static NO_PROPS: BTreeMap<u16, u32> = BTreeMap::new();

/// A fresh profile draws nothing and has no planner; on, the active quest's straight
/// stand-in route follows the player.
#[test]
fn a_fresh_profile_has_no_planner_and_on_draws_the_route() {
    let points = BTreeMap::from([(101, [1000.0, 0.0])]);
    let maps = BTreeMap::from([(101, 7)]);
    let me = MapPoint::new(0.0, 0.0, 0);
    let fresh = eden_client::options::OptionsPrefs::new().quest_path();
    let mut r = QuestRoute::stand_in();
    for t in [0, 40, 80] {
        r.frame(fresh, t, inputs(&points, &maps, me));
        assert!(!r.planning());
        assert_eq!(r.prims, vec![]);
    }
    let on = QuestPathPrefs {
        enabled: true,
        ..fresh
    };
    r.frame(on, 100, inputs(&points, &maps, me));
    assert!(r.planning());
    r.frame(on, 140, inputs(&points, &maps, MapPoint::new(2.0, 3.0, 0)));
    let [OverlayPrim::Polyline(l)] = &r.prims[..] else {
        panic!("one line: {:?}", r.prims);
    };
    assert_eq!(l.points, vec![[2.0, 3.0], [1000.0, 0.0]]);
    // The line the compass and mission map draw is the Options' colour.
    assert_eq!(l.rgba, on.line_colour);
    // Off again: the planner goes.
    r.frame(fresh, 180, inputs(&points, &maps, me));
    assert!(!r.planning());
}

fn on() -> QuestPathPrefs {
    QuestPathPrefs {
        enabled: true,
        ..eden_client::options::OptionsPrefs::new().quest_path()
    }
}

fn line_ends(r: &QuestRoute) -> Vec<[f32; 2]> {
    r.prims
        .iter()
        .filter_map(|p| p.polyline().and_then(|l| l.points.last().copied()))
        .collect()
}

/// A placed marker is the active goal (the quest path goes to it);
/// choosing another quest ends that; removing it drops its path.
#[test]
fn the_marker_is_the_active_goal_until_another_quest_is_chosen() {
    let points = BTreeMap::from([(101, [1000.0, 0.0]), (102, [0.0, 1000.0])]);
    let maps = BTreeMap::from([(101, 7), (102, 7)]);
    let me = MapPoint::new(0.0, 0.0, 0);
    let marker = Some(QuestGoal {
        quest: CUSTOM_MARKER,
        marker: Some(MapPoint::new(-500.0, -500.0, 0)),
        map_to: Some(MapId(7)),
    });
    let mut r = QuestRoute::stand_in();
    let q = |active, marker| QuestInputs {
        active,
        marker,
        ..inputs(&points, &maps, me)
    };
    r.marker_placed(Some(101));
    for t in [0, 40] {
        r.frame(on(), t, q(Some(101), marker));
    }
    assert_eq!(
        line_ends(&r),
        vec![[-500.0, -500.0]],
        "the marker, not quest 101"
    );
    // The player chooses quest 102: the marker's turn ends, for good.
    for t in [80, 120] {
        r.frame(on(), t, q(Some(102), marker));
    }
    assert_eq!(line_ends(&r), vec![[0.0, 1000.0]]);
    r.frame(on(), 160, q(Some(101), marker));
    r.frame(on(), 200, q(Some(101), marker));
    assert_eq!(line_ends(&r), vec![[1000.0, 0.0]]);
    // Placed again, then removed.
    r.marker_placed(Some(101));
    for t in [240, 280] {
        r.frame(on(), t, q(Some(101), marker));
    }
    assert_eq!(line_ends(&r), vec![[-500.0, -500.0]]);
    r.marker_removed();
    for t in [320, 360] {
        r.frame(on(), t, q(Some(101), None));
    }
    assert_eq!(line_ends(&r), vec![[1000.0, 0.0]]);
}

/// A cross-map route in flight raises `routing` until it is answered.
#[test]
fn a_cross_map_route_raises_routing() {
    let points = BTreeMap::from([(101, [f32::INFINITY; 2])]);
    let maps = BTreeMap::from([(101, 9)]);
    let me = MapPoint::new(0.0, 0.0, 0);
    let mut r = QuestRoute::stand_in();
    r.frame(on(), 0, inputs(&points, &maps, me));
    assert!(r.routing, "the Route was sent this frame");
    r.frame(on(), 40, inputs(&points, &maps, me));
    assert!(!r.routing, "the stand-in answered NoRoute");
}

/// The marker menu's picks write the four prefs and nothing else: no
/// order for the link (never on the wire). The mission map's picks reach the
/// same prefs as the world map's. **Fails if** either map's actions are not
/// taken.
#[test]
fn a_marker_pick_writes_prefs_and_sends_nothing() {
    use super::super::world::menu::MarkerAction;
    use eden_client::options::{MARKER_PREFS, PrefId};
    let m = eden_client::maps::marker::CustomMarker {
        world: 0,
        at: eden_client::maps::world_map::WorldMapPos { x: 10.5, y: 20.0 },
    };
    let expect: Vec<(PrefId, u32)> = MARKER_PREFS
        .into_iter()
        .map(PrefId::Eden)
        .zip([1, 0, 168, 320])
        .collect();
    for mission in [false, true] {
        let mut hud = super::super::MapsHud::default();
        let pick = |hud: &mut super::super::MapsHud, action| {
            if mission {
                hud.mission_map.marker_actions.push(action);
            } else {
                hud.world.marker_actions.push(action);
            }
            hud.marker_actions();
            assert_eq!(hud.take_orders().len(), 0, "mission map {mission}");
        };
        pick(&mut hud, MarkerAction::Place(m));
        assert_eq!(hud.take_pref_writes(), expect, "mission map {mission}");
        assert_eq!(hud.prefs.quest_path.marker, Some([0, 168, 320]));
        assert!(hud.mission_map.marker_actions.is_empty(), "taken");
        pick(&mut hud, MarkerAction::Remove);
        assert_eq!(
            hud.take_pref_writes().first(),
            Some(&(PrefId::Eden(MARKER_PREFS[0]), 0)),
            "mission map {mission}"
        );
        assert_eq!(hud.prefs.quest_path.marker, None);
    }
}

fn empty_navmesh(file_id: u32) -> Navmesh {
    let chunk = eden_assets::map::path::PathChunk {
        sequence: 0,
        planes: Vec::new(),
        obstacles: eden_assets::map::path::ObstacleGrid::default(),
        checksum: 0,
        checksum_flag: false,
        consumed_bytes: 0,
    };
    Navmesh {
        file_id,
        map: Arc::new(PathMap::new(chunk).expect("an empty map")),
        tags: BTreeMap::new(),
    }
}

fn log(r: &mut QuestRoute) -> Vec<&'static str> {
    match r.planner.as_mut() {
        Some(Backend::Straight(p)) => std::mem::take(&mut p.log),
        _ => panic!("the stand-in"),
    }
}

/// The feeds: `MapLoaded` once per map, before the path's first `SetGoal`;
/// again on a new map or after the mod is switched off and on; nothing
/// without a navmesh.
#[test]
fn the_map_is_fed_once_per_map_before_the_goal() {
    let points = BTreeMap::from([(101, [1000.0, 0.0])]);
    let maps = BTreeMap::from([(101, 7)]);
    let me = MapPoint::new(0.0, 0.0, 0);
    let mut r = QuestRoute::stand_in();
    r.frame(on(), 0, inputs(&points, &maps, me));
    assert_eq!(log(&mut r), vec!["goal"], "no navmesh: no MapLoaded");
    r.set_navmesh(Some(empty_navmesh(13_531)));
    r.frame(on(), 40, inputs(&points, &maps, me));
    // A MapLoaded drops every path, so the goal is planned
    // again on the map just fed.
    assert_eq!(
        log(&mut r),
        vec!["map", "goal"],
        "the map, then its goal again"
    );
    r.frame(on(), 80, inputs(&points, &maps, me));
    assert_eq!(log(&mut r), Vec::<&str>::new(), "the same map: not again");
    let next = QuestInputs {
        mission: Some(8),
        ..inputs(&points, &maps, me)
    };
    r.frame(on(), 120, next);
    assert_eq!(log(&mut r), vec!["map", "goal"], "a new map, then its goal");
    let off = QuestPathPrefs {
        enabled: false,
        ..on()
    };
    r.frame(off, 160, next);
    r.frame(on(), 200, next);
    assert_eq!(
        log(&mut r),
        vec!["map", "goal"],
        "a new planner is fed again"
    );
}

/// The travel orders the maps queued, as `(mission, district, flag)`.
fn travels(hud: &mut super::super::MapsHud) -> Vec<(u16, u16, u8)> {
    use eden_client::game_order::GameOrder;
    use eden_client::inventory::ItemOrder;
    hud.take_orders()
        .into_iter()
        .filter_map(|o| match o {
            ItemOrder::Game(GameOrder::TravelMission {
                mission,
                district,
                flag,
                ..
            }) => Some((mission, district, flag)),
            _ => None,
        })
        .collect()
}

/// The quest travel goes to the nearest unlocked outpost as the
/// world map's own `CtoS 177` (district 0, flag 1), only on a click;
/// the quest log's double click only from an outpost and with its option
/// on, the world-map menu's from anywhere; nothing when already there. Only
/// a click that could travel and is refused is told, with its reason.
#[test]
fn a_quest_travel_is_the_world_maps_order_on_a_click_only() {
    use eden_client::instance::{EXPLORABLE, Instance, OUTPOST};
    use eden_client::maps::world_map::ZoneMapData;
    use eden_client::maps::world_map::icons::MissionBits;
    use eden_client::maps::world_map::tables::MapTables;
    use eden_client::qol::travel::Refusal::{AlreadyThere, NoOutpost};
    let zone = |kind, x| ZoneMapData {
        kind,
        icon: [x, 100],
        ..ZoneMapData::default()
    };
    // Map 0 an explorable; 1 and 2 outposts, 1 the nearer.
    let tables = MapTables {
        zones: vec![zone(2, 100), zone(10, 110), zone(10, 500)],
        thumbnails: vec![1; 3],
        outposts: vec![[1, 8, 7]; 3],
        ..MapTables::default()
    };
    let mut hud = super::super::MapsHud::default();
    hud.world.set_bits(
        MissionBits {
            unlocked: vec![u32::MAX],
            ..MissionBits::default()
        },
        3,
    );
    hud.instance = Some(Instance {
        mission: 2,
        map: OUTPOST,
    });
    hud.prefs.quest_path.double_click_travel = true;
    assert_eq!(travels(&mut hud), vec![], "no click, no order");
    hud.quest_log_travels_in(&tables, vec![0]);
    assert_eq!(travels(&mut hud), vec![(1, 0, 1)]);
    // From an explorable: the quest log's does nothing, the menu's goes.
    hud.instance = Some(Instance {
        mission: 2,
        map: EXPLORABLE,
    });
    hud.quest_log_travels_in(&tables, vec![0]);
    assert_eq!(travels(&mut hud), vec![]);
    hud.world.quest_travels.push(0);
    hud.quest_menu_travels(&tables);
    assert_eq!(travels(&mut hud), vec![(1, 0, 1)]);
    assert_eq!(hud.take_travel_refusals(), [], "none refused");
    // The option off; already in the outpost.
    hud.instance = Some(Instance {
        mission: 1,
        map: OUTPOST,
    });
    hud.quest_log_travels_in(&tables, vec![0]);
    assert_eq!(travels(&mut hud), vec![], "already there");
    assert_eq!(hud.take_travel_refusals(), [(AlreadyThere, 0)]);
    hud.prefs.quest_path.double_click_travel = false;
    hud.instance = Some(Instance {
        mission: 2,
        map: OUTPOST,
    });
    hud.quest_log_travels_in(&tables, vec![0]);
    assert_eq!(travels(&mut hud), vec![], "the option off");
    assert_eq!(hud.take_travel_refusals(), [], "the option off");
    hud.world.set_bits(MissionBits::default(), 3);
    hud.world.quest_travels.push(0);
    hud.quest_menu_travels(&tables);
    assert_eq!(travels(&mut hud), vec![], "nothing unlocked");
    assert_eq!(hud.take_travel_refusals(), [(NoOutpost, 0)]);
}

/// Retail: the exe tables and the ported adjacency agree with
/// GWToolbox's rule on known maps, every map unlocked. Old Ascalon (33)
/// borders Sardelac Sanitarium (39) and Ascalon City (81); Lakeside
/// County (146) borders pre-Searing Ascalon City (148) and Ashford Abbey
/// (164), both at depth 1 (the tiebreak, party size then distance, picks
/// one); Lion's Arch (55) is its own.
#[test]
#[ignore = "EDEN_GAME_DAT"]
fn retail_nearest_outposts() {
    use eden_client::maps::world_map::nearest::{Adjacency, Outposts};
    let tables = super::super::map_tables();
    assert!(!tables.zones.is_empty(), "EDEN_GAME_DAT");
    let o = Outposts {
        tables,
        unlocked: &|_| true,
        adjacency: Adjacency::builtin(),
    };
    let old_ascalon = o.nearest(33);
    let lakeside = o.nearest(146);
    println!("nearest: Old Ascalon {old_ascalon:?}, Lakeside County {lakeside:?}");
    assert!(matches!(old_ascalon, Some(39 | 81)), "{old_ascalon:?}");
    assert!(matches!(lakeside, Some(148 | 164)), "{lakeside:?}");
    assert_eq!(o.nearest(55), Some(55));
}
