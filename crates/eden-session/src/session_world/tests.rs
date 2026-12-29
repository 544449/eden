use eden_client::agent_model::{AgentKind, frames_from};
use eden_client::session::flow::MapEntry;
use eden_client::world::{AgentId, AgentKind as Living, NoGround, Spawn, WorldEvent};
use eden_pathing::MapPoint;

use super::SessionWorld;

const MAP: MapEntry = MapEntry {
    map_file_id: 214_476,
    spawn: [0.0, 0.0],
    plane: 0,
};
/// An NPC's tag and model file (invented).
const TAG: u32 = 0x2000_0007;
const MODEL_FILE: u32 = 0x1_0001;

fn spawn(agent: u32, model_id: u32) -> WorldEvent {
    let nowhere = MapPoint::new(f32::INFINITY, f32::INFINITY, 0);
    WorldEvent::Create(Spawn {
        agent: AgentId(agent),
        model_id,
        kind: Living::Living,
        flags: 0,
        point: MapPoint::new(10.0, 20.0, 0),
        direction: [0.0, 1.0],
        facing: 1,
        max_speed: 288.0,
        move_speed: 1.0,
        radius: 20.0,
        team_token: 0,
        team_radius: 0.0,
        stop_movement: 0,
        stop_rotation: 0,
        time: 0,
        path_around_count: 0,
        velocity: [0.0, 0.0],
        target: nowhere,
        move_target: 0,
        segment: nowhere,
    })
}

/// A ground item agent `agent` drawing item `item`.
fn item_spawn(agent: u32, item: u32) -> WorldEvent {
    let WorldEvent::Create(base) = spawn(agent, item) else {
        unreachable!("spawn builds a Create")
    };
    WorldEvent::Create(Spawn {
        kind: Living::Item,
        ..base
    })
}

/// Whether agent `agent` is in the session's frame.
fn drawn(shared: &SessionWorld, agent: u32) -> bool {
    shared
        .snapshot(&NoGround)
        .expect("not poisoned")
        .snapshot
        .agent(AgentId(agent))
        .is_some()
}

/// Decided at the first sighting: with every switch
/// off (GWToolbox's default) a gold drop is drawn; with "hide gold you can
/// pick up" on a new one leaves the snapshot (no model, tag or target),
/// unless a `309` reserved it for another agent before it showed; the
/// party's switch hides that one. **Fails if** the snapshot ignores the
/// rules or the owner.
#[test]
fn the_drop_filter_takes_hidden_ground_items_out_of_the_snapshot() {
    use eden_client::drop_filter::{DropRules, flag};
    use eden_client::inventory::ItemData;
    const ITEMS: [u32; 4] = [0x55, 0x56, 0x57, 0x58];
    let shared = SessionWorld::default();
    shared.enter(MAP);
    shared.set_controlled(7);
    shared.insert_items(ITEMS.map(|item| {
        (
            item,
            ItemData {
                item_type: 2,
                value: 100,
                flags: flag::GOLD,
                ..ItemData::default()
            },
        )
    }));
    shared.with_world(|w| {
        w.apply(WorldEvent::Connect { instance_ms: 0 })
            .expect("connect");
    });
    let show = |agent: u32, item: u32| {
        shared.with_world(|w| w.apply(item_spawn(agent, item)).expect("spawn"));
        drawn(&shared, agent)
    };
    assert!(show(9, ITEMS[0]), "off: drawn");
    shared.set_drop_rules(DropRules {
        gold: true,
        ..DropRules::default()
    });
    assert!(!show(10, ITEMS[1]), "yours, gold: hidden");
    let reserve = |item| {
        shared.note_drop_items(&[eden_link::game::ItemMessage::Assign {
            item,
            owner: 8,
            seconds_bits: 5.0_f32.to_bits(),
        }]);
    };
    reserve(ITEMS[2]);
    assert!(
        show(11, ITEMS[2]),
        "a party member's: the party switch is off"
    );
    shared.set_drop_rules(DropRules {
        party_gold: true,
        ..DropRules::default()
    });
    reserve(ITEMS[3]);
    assert!(!show(12, ITEMS[3]), "a party member's, gold: hidden");
}

/// As `ItemDrops.cpp` 532–558, 700: a drop hidden at its first sighting stays
/// hidden when the rule goes off, and one drawn stays drawn when a rule would
/// hide it; the count is the blocked drops'; "Spawn all blocked items" draws
/// every one again (and they stay drawn); a map load forgets the decisions.
/// Fails when the decision is not kept (decided every frame), or the button
/// does not clear the blocked set.
#[test]
fn a_blocked_drop_stays_hidden_until_the_spawn_button() {
    use eden_client::drop_filter::{DropRules, flag};
    use eden_client::inventory::ItemData;
    const SEEN: u32 = 0x60;
    const BLOCKED: [u32; 2] = [0x61, 0x62];
    let shared = SessionWorld::default();
    shared.enter(MAP);
    shared.set_controlled(7);
    let gold = ItemData {
        item_type: 2,
        value: 100,
        flags: flag::GOLD,
        ..ItemData::default()
    };
    shared.insert_items([(SEEN, gold), (BLOCKED[0], gold), (BLOCKED[1], gold)]);
    shared.with_world(|w| {
        w.apply(WorldEvent::Connect { instance_ms: 0 })
            .expect("connect");
        w.apply(item_spawn(20, SEEN)).expect("spawn");
    });
    assert!(drawn(&shared, 20), "off: drawn");
    let hide_gold = DropRules {
        gold: true,
        ..DropRules::default()
    };
    shared.set_drop_rules(hide_gold);
    assert!(drawn(&shared, 20), "seen before the rule: stays drawn");
    shared.with_world(|w| {
        w.apply(item_spawn(21, BLOCKED[0])).expect("spawn");
        w.apply(item_spawn(22, BLOCKED[1])).expect("spawn");
    });
    assert!(!drawn(&shared, 21) && !drawn(&shared, 22), "blocked");
    assert_eq!(shared.blocked_drops(), 2);
    shared.set_drop_rules(DropRules::default());
    assert!(!drawn(&shared, 21), "the rule off: still blocked");
    shared.set_drop_rules(hide_gold);
    shared.spawn_blocked_drops();
    assert!(drawn(&shared, 21) && drawn(&shared, 22), "spawned");
    assert_eq!(shared.blocked_drops(), 0);
    assert!(drawn(&shared, 21), "and stays drawn");
    // A map load forgets: the same agent id on the next map is decided anew.
    shared.enter(MAP);
    shared.set_controlled(7);
    shared.with_world(|w| {
        w.apply(WorldEvent::Connect { instance_ms: 0 })
            .expect("connect");
        w.apply(item_spawn(21, BLOCKED[0])).expect("spawn");
    });
    assert!(!drawn(&shared, 21), "a new map: decided again");
}

/// After a `345` the item's ground agent stays in the
/// frame (drawn) and the frame's kinds refuse it; an item no row draws
/// is ignored; the flag goes with the row (`33`), and a later agent
/// drawing the same item id is not refused. Fixture: agent ids differ
/// from item ids; a second item lies beside the picked one. Fails when
/// `snapshot` does not resolve (no `resolve` call), when `item_picked_up`'s
/// body is removed, or when the resolve is fed the living rows instead of the
/// `Item` rows.
#[test]
fn an_item_being_picked_up_stays_drawn_and_is_refused_until_it_goes() {
    const ITEM: u32 = 0x55;
    const OTHER: u32 = 0x56;
    let shared = SessionWorld::default();
    shared.enter(MAP);
    let item_spawn = |agent: u32, item: u32| {
        let WorldEvent::Create(base) = spawn(agent, item) else {
            unreachable!("spawn builds a Create")
        };
        WorldEvent::Create(Spawn {
            kind: Living::Item,
            ..base
        })
    };
    shared.with_world(|w| {
        w.apply(WorldEvent::Connect { instance_ms: 0 })
            .expect("connect");
        w.apply(item_spawn(9, ITEM)).expect("spawn");
        w.apply(item_spawn(10, OTHER)).expect("spawn");
    });
    shared.item_picked_up(0x99);
    shared.item_picked_up(ITEM);
    let frame = shared.snapshot(&NoGround).expect("an instance");
    assert!(frame.snapshot.agent(AgentId(9)).is_some(), "still drawn");
    assert!(frame.kinds.pickups().refuses(9));
    assert!(!frame.kinds.pickups().refuses(10), "the item beside it");
    shared.with_world(|w| {
        w.apply(WorldEvent::Destroy { agent: AgentId(9) })
            .expect("destroy");
    });
    let frame = shared.snapshot(&NoGround).expect("an instance");
    assert!(!frame.kinds.pickups().refuses(9), "its row went");
    shared.with_world(|w| {
        w.apply(item_spawn(11, ITEM)).expect("spawn");
        w.apply(item_spawn(12, 0x99)).expect("spawn");
    });
    let frame = shared.snapshot(&NoGround).expect("an instance");
    assert!(
        !frame.kinds.pickups().refuses(11),
        "a later agent drawing the item id"
    );
    assert!(!frame.kinds.pickups().refuses(12), "the unknown item, late");
}

/// A drop with no rarity flag is white until its high
/// detail's codes make it blue (`DropDetail::of`, a `0x259` code is a
/// colour-2 statement); each colour under its own switch, decided when the
/// drop shows. **Fails if** the codes never reach the rules.
#[test]
fn a_drops_codes_tell_blue_from_white() {
    use eden_client::drop_filter::DropRules;
    use eden_client::inventory::ItemData;
    use eden_link::game::{ItemDetailHigh, ItemMessage};
    const PLAIN: u32 = 0x56;
    const CODED: u32 = 0x57;
    const BLUE_CODE: u32 = 0x259 << 20;
    let shared = SessionWorld::default();
    shared.enter(MAP);
    shared.set_controlled(7);
    let data = ItemData {
        item_type: 2,
        value: 100,
        ..ItemData::default()
    };
    shared.insert_items([(PLAIN, data), (CODED, data)]);
    shared.note_drop_items(&[ItemMessage::DetailHigh {
        item: CODED,
        high: ItemDetailHigh {
            field_28: 1,
            field_2c: 1,
            name: Vec::new(),
            codes: vec![BLUE_CODE],
        },
    }]);
    shared.set_drop_rules(DropRules {
        white: true,
        ..DropRules::default()
    });
    shared.with_world(|w| {
        w.apply(WorldEvent::Connect { instance_ms: 0 })
            .expect("connect");
        w.apply(item_spawn(10, PLAIN)).expect("spawn");
        w.apply(item_spawn(11, CODED)).expect("spawn");
    });
    assert!(!drawn(&shared, 10), "no high detail: white, hidden");
    assert!(drawn(&shared, 11), "blue: the white switch leaves it");
    shared.set_drop_rules(DropRules {
        blue: true,
        ..DropRules::default()
    });
    shared.with_world(|w| w.apply(item_spawn(12, CODED)).expect("spawn"));
    assert!(!drawn(&shared, 12), "blue, hidden");
}

/// The drawn copies' clock ([`super::ViewClock`]): the worker runs it
/// until the viewer's first frame, then only the viewer; after
/// [`super::VIEWER_HANDBACK_MS`] without a viewer frame the worker
/// advances by everything since, and the viewer's next frame leaves that
/// out. A new instance gives the clock back to the worker.
///
/// Fails when `worker_frame` ignores the viewer: the agent moves on the
/// worker's 100 ms pass while the viewer draws.
#[test]
fn the_viewer_runs_the_drawn_clock_and_the_worker_takes_it_back() {
    let shared = SessionWorld::default();
    shared.enter(MAP);
    let far = MapPoint::new(10_010.0, 20.0, 0);
    shared.with_world(|w| {
        w.apply(WorldEvent::Connect { instance_ms: 0 })
            .expect("connect");
        let WorldEvent::Create(base) = spawn(7, TAG) else {
            unreachable!("spawn builds a Create")
        };
        w.apply(WorldEvent::Create(Spawn {
            direction: [1.0, 0.0],
            stop_movement: 60_000,
            velocity: [288.0, 0.0],
            target: far,
            segment: far,
            ..base
        }))
        .expect("spawn");
    });
    let x = || {
        shared
            .snapshot(&NoGround)
            .expect("not poisoned")
            .snapshot
            .agents[0]
            .point
            .x
    };
    let pass = |ms: u32| {
        shared
            .worker_frame(ms, None)
            .expect("not poisoned")
            .expect("a pass")
    };
    let moved = |from: f32, ms: f32| (x() - from - 0.288 * ms).abs() < 0.01;
    let start = x();
    pass(20);
    assert!(moved(start, 20.0), "the worker runs it before the viewer");
    let at = x();
    shared.viewer_frame(0.020, None);
    assert!(moved(at, 20.0), "one viewer frame");
    let at = x();
    assert_eq!(pass(100), None);
    assert!(moved(at, 0.0), "the worker leaves it to the viewer");
    assert_eq!(pass(399), None);
    assert!(moved(at, 0.0), "still inside the hand-back");
    pass(1);
    assert!(moved(at, 500.0), "handed back: everything since the viewer");
    let at = x();
    pass(30);
    assert!(moved(at, 30.0), "the worker runs it");
    let at = x();
    // The viewer's frame spans its stall: the worker's 530 ms are left out.
    shared.viewer_frame(0.550, None);
    assert!(moved(at, 20.0), "the viewer's frame less the worker's time");
    assert!(shared.lock().expect("not poisoned").clock.viewer.is_some());
    shared.enter(MAP);
    assert_eq!(
        shared.lock().expect("not poisoned").clock.viewer,
        None,
        "a new instance's clock is the worker's"
    );
}

/// Nothing before an instance; the worker's messages and the kinds
/// reach the viewer's snapshot, which maps onto models; a new instance
/// starts empty and counts on, keeping the kinds.
#[test]
fn the_viewer_sees_the_workers_world_and_kinds() {
    let shared = SessionWorld::default();
    let viewer = shared.clone();
    let before = viewer.snapshot(&NoGround).expect("not poisoned");
    assert_eq!((before.instance, before.snapshot.agents.len()), (0, 0));
    assert_eq!(viewer.map(), None, "no instance yet");
    shared.enter(MAP);
    shared.with_world(|w| {
        w.apply(WorldEvent::Connect { instance_ms: 0 })
            .expect("connect");
        w.apply(spawn(7, TAG)).expect("spawn");
    });
    shared.insert_kinds([(
        TAG,
        AgentKind::Npc {
            model_file_id: MODEL_FILE,
        },
    )]);
    let ground = |_: MapPoint| Some(5.0);
    let frame = viewer.snapshot(&ground).expect("an instance");
    assert_eq!(frame.snapshot.agents.len(), 1);
    let (frames, skipped) = frames_from(&frame.snapshot, &frame.kinds);
    assert_eq!(
        (frames.len(), skipped),
        (1, 0),
        "a known kind on the ground"
    );
    assert_eq!(viewer.map(), Some(MAP));

    shared.enter(MAP);
    let next = viewer.snapshot(&NoGround).expect("the next instance");
    assert_eq!(next.snapshot.agents, []);
    assert_eq!(next.instance, frame.instance + 1);
    assert!(next.kinds.get(TAG).is_some(), "kinds kept");
}

/// `34 Reporter`'s agent is the world's local player once it is
/// created, whichever comes first; a new instance's world binds it again on its
/// `32`, and a later `34` moves the control. The frame names it.
#[test]
fn the_reported_agent_becomes_the_local_player_once_created() {
    let shared = SessionWorld::default();
    let local = |s: &SessionWorld| {
        s.with_world(|w| w.local_player().map(|p| p.agent.0))
            .expect("not poisoned")
    };
    shared.enter(MAP);
    shared.set_controlled(7);
    assert_eq!(local(&shared), None, "not created yet");
    let frame = shared.snapshot(&NoGround).expect("an instance");
    assert_eq!((frame.reported, frame.controlled), (Some(7), None));
    shared.with_world(|w| {
        w.apply(WorldEvent::Connect { instance_ms: 0 })
            .expect("connect");
        w.apply(spawn(7, TAG)).expect("spawn");
        w.apply(spawn(8, TAG)).expect("spawn");
    });
    assert_eq!(local(&shared), Some(7), "bound on its Create");
    shared.set_controlled(8);
    assert_eq!(local(&shared), Some(8), "a later 34 moves it");
    shared.enter(MAP);
    assert_eq!(local(&shared), None, "a new world");
    shared.with_world(|w| {
        w.apply(WorldEvent::Connect { instance_ms: 0 })
            .expect("connect");
        w.apply(spawn(8, TAG)).expect("spawn");
    });
    assert_eq!(local(&shared), Some(8), "bound again");
    let frame = shared.snapshot(&NoGround).expect("an instance");
    assert_eq!(frame.controlled, Some(8));
}

/// A dead character cannot move: **the controlled agent's `241` reaches the
/// local player**, so a click while dead sends nothing, and one after
/// resurrection does; another agent's status is not the player's, and a `240`
/// that came before the agent's `Create` holds once it is bound. Fails on the
/// status left to the HUD alone (the bug).
#[test]
fn the_players_dead_status_refuses_its_moves_until_resurrected() {
    use eden_client::agent_stats::STATUS_DEAD;
    use eden_link::game::ItemMessage;
    let status = |agent, status| ItemMessage::AgentStatus {
        agent,
        status,
        init: false,
    };
    let shared = SessionWorld::default();
    let click = |s: &SessionWorld| {
        s.with_world(|w| {
            w.order_move(MapPoint::new(200.0, 20.0, 0), &eden_pathing::StraightLine)
                .expect("an order")
                .send
                .is_some()
        })
        .expect("not poisoned")
    };
    shared.enter(MAP);
    shared.set_controlled(7);
    // The `240` first: no local player yet.
    shared.player_statuses(&[status(7, STATUS_DEAD)]);
    shared.with_world(|w| {
        w.apply(WorldEvent::Connect { instance_ms: 0 })
            .expect("connect");
        w.apply(spawn(7, TAG)).expect("spawn");
        w.apply(spawn(8, TAG)).expect("spawn");
    });
    assert!(!click(&shared), "dead from the start: nothing sent");
    shared.player_statuses(&[status(7, 0)]);
    assert!(click(&shared), "resurrected: the click is sent");
    assert!(!shared.player_dead(), "resurrected");
    shared.player_statuses(&[status(8, STATUS_DEAD)]);
    assert!(click(&shared), "another agent's death is not the player's");
    shared.player_statuses(&[status(7, STATUS_DEAD)]);
    assert!(!click(&shared), "dead: nothing sent");
    // The shell's gates read it (`world::refused_while_dead`).
    assert!(shared.player_dead(), "the player's death is kept");
    assert!(
        shared
            .take_moves()
            .iter()
            .all(|m| matches!(m, eden_client::session::flow::MoveCommand::Rotate(_))),
        "only the death's stopped turn is queued"
    );
}

/// `87`'s pieces make `86`'s NPC a composite on its file as the
/// skeleton, whichever record comes first; an NPC without pieces stays
/// one file.
#[test]
fn an_npcs_pieces_draw_it_on_its_skeleton() {
    const OTHER_TAG: u32 = 0x2000_0008;
    const PIECE: u32 = 0x2_0002;
    let shared = SessionWorld::default();
    let kind = |tag| {
        shared
            .lock()
            .and_then(|s| s.kinds.get(tag).cloned())
            .expect("a kind")
    };
    let npc = |file| AgentKind::Npc {
        model_file_id: file,
    };
    let composite = AgentKind::CompositeNpc {
        skeleton_file_id: MODEL_FILE,
        parts: vec![PIECE],
    };
    shared.insert_kinds([(TAG, npc(MODEL_FILE)), (OTHER_TAG, npc(MODEL_FILE))]);
    shared.insert_npc_pieces(TAG, vec![PIECE]);
    assert_eq!(kind(TAG), composite, "86 then 87");
    assert_eq!(kind(OTHER_TAG), npc(MODEL_FILE), "no 87: one file");
    shared.insert_npc_pieces(OTHER_TAG, vec![PIECE]);
    shared.insert_kinds([(OTHER_TAG, npc(MODEL_FILE))]);
    assert_eq!(kind(OTHER_TAG), composite, "a re-sent 86 keeps them");
}

/// A player (`89`) is drawn in the composite items its agent's equip
/// slots hold (`110`, then `111`) once the item stream described them,
/// whichever comes first; the weapon slots are not composite pieces.
#[test]
fn a_player_is_dressed_in_its_equipment() {
    use eden_client::inventory::ItemData;
    const PLAYER_TAG: u32 = 0x3000_0001;
    const AGENT: u32 = 0x19;
    const APPEARANCE: u32 = 0x9839_2185;
    /// The items of `agent_model::dress`'s module docs: a weapon, a chest, then
    /// a hat for `111`.
    const WEAPON: u32 = 0xce;
    const CHEST: u32 = 0xd0;
    const HAT: u32 = 0xd1;
    let data = |file_id, flags| ItemData {
        file_id,
        item_type: 0,
        material: 1,
        color: 5,
        value: 0,
        flags,
    };
    let shared = SessionWorld::default();
    let worn = |s: &SessionWorld| match s.lock().and_then(|s| s.kinds.get(PLAYER_TAG).cloned()) {
        Some(AgentKind::Player { appearance, worn }) => {
            assert_eq!(appearance, APPEARANCE);
            worn.iter().map(|w| w.item_id).collect::<Vec<_>>()
        }
        other => panic!("a player kind: {other:?}"),
    };
    shared.equip(AGENT, &[WEAPON, 0, 0, 0, CHEST]);
    shared.set_player(PLAYER_TAG, AGENT, APPEARANCE);
    assert!(worn(&shared).is_empty(), "no item data yet");
    shared.insert_items([
        (WEAPON, data(0x8001_b5d1, 0x3a20_1100)),
        (CHEST, data(0x8000_0294, 0x3000_1106)),
        (HAT, data(0x8000_00f5, 0x3000_1106)),
    ]);
    assert_eq!(worn(&shared), [0x294]);
    shared.equip_slot(AGENT, 6, HAT);
    assert_eq!(worn(&shared), [0x294, 0xf5]);
}

/// The item ids the player `tag` is drawn in.
fn worn_ids(shared: &SessionWorld, tag: u32) -> Vec<u32> {
    match shared.lock().and_then(|s| s.kinds.get(tag).cloned()) {
        Some(AgentKind::Player { worn, .. }) => worn.iter().map(|w| u32::from(w.item_id)).collect(),
        other => panic!("a player kind: {other:?}"),
    }
}

/// Makes `agent`, created with `tag`, the controlled player.
fn control(shared: &SessionWorld, agent: u32, tag: u32, appearance: u32) {
    shared.set_controlled(agent);
    shared.set_player(tag, agent, appearance);
    shared.with_world(|w| w.apply(spawn(agent, tag)).expect("spawn"));
}

/// **THE ARMORY PREVIEW IS DRAWN, NEVER SENT**: a piece previewed on the
/// controlled Warrior dresses it while its equipment record (what the server
/// knows) stays as `110` set it and no command is queued for the link; a real
/// `111` on the slot shows the real item; a new instance and Reset end the
/// preview; another player is never previewed. Fails on the preview applied to
/// every player, or not reset on `enter`.
#[test]
fn the_armory_preview_is_drawn_and_never_sent() {
    use eden_client::armory::{Catalog, DyeColor, EquipSlot, piece_data};
    use eden_client::inventory::ItemData;
    const PLAYER_TAG: u32 = 0x3000_0001;
    const OTHER_TAG: u32 = 0x3000_0002;
    const AGENT: u32 = 0x19;
    const OTHER: u32 = 0x1a;
    const WARRIOR: u32 = 0x10_0000;
    const CHEST: u32 = 0xd0;
    const NEW_CHEST: u32 = 0xd1;
    let data = |file_id| ItemData {
        file_id,
        item_type: 7,
        material: 1,
        color: 5,
        value: 0,
        flags: 0x3000_1106,
    };
    let shared = SessionWorld::default();
    let worn = |tag| worn_ids(&shared, tag);
    shared.insert_items([(CHEST, data(0x294)), (NEW_CHEST, data(0x295))]);
    shared.equip(AGENT, &[0, 0, CHEST]);
    shared.equip(OTHER, &[0, 0, CHEST]);
    control(&shared, AGENT, PLAYER_TAG, WARRIOR);
    shared.set_player(OTHER_TAG, OTHER, WARRIOR);
    assert_eq!(worn(PLAYER_TAG), [0x294]);

    let catalog = Catalog::labelled().expect("the labels parse");
    let cuirass = catalog
        .find(1, "Obsidian Cuirass")
        .expect("a Warrior chest");
    assert!(shared.armory_apply(piece_data(cuirass, [DyeColor::Red; 4])));
    assert_eq!(worn(PLAYER_TAG), [cuirass.model]);
    assert_eq!(worn(OTHER_TAG), [0x294], "only the controlled one");
    let view = shared.armory_view().expect("a controlled player");
    assert_eq!((view.profession, view.previewing), (1, true));
    let record = shared.lock().map(|s| s.equipment.get(&AGENT).cloned());
    assert_eq!(
        record,
        Some(Some(vec![0, 0, CHEST, 0, 0, 0, 0, 0, 0])),
        "the record is untouched"
    );
    assert!(shared.take_moves().is_empty(), "nothing for the link");

    shared.equip_slot(AGENT, 2, NEW_CHEST);
    assert_eq!(worn(PLAYER_TAG), [0x295], "a real equip shows");
    shared.armory_clear(EquipSlot::Chest);
    assert!(worn(PLAYER_TAG).is_empty(), "the chest shown empty");
    shared.armory_reset();
    assert_eq!(worn(PLAYER_TAG), [0x295]);
    shared.armory_apply(piece_data(cuirass, [DyeColor::None; 4]));
    shared.enter(MAP);
    // The new instance's agents bring their own equipment (`109`).
    shared.equip_slot(AGENT, 2, NEW_CHEST);
    assert_eq!(worn(PLAYER_TAG), [0x295], "a new instance ends the preview");
    assert!(shared.take_moves().is_empty(), "still nothing for the link");
}

/// An earlier instance's `89` row whose agent id is used again is not the
/// controlled character: the sex, the Armory's view and its restyle all read
/// the row of the tag its agent was created with, and nothing before that.
/// **Fails if** any of them takes the first row naming the agent.
#[test]
fn an_earlier_rows_agent_is_not_the_controlled_character() {
    use eden_client::armory::style::StyleChange;
    use eden_client::ui_creation::appearance_sex;
    const STALE_TAG: u32 = 0x3000_0001;
    const PLAYER_TAG: u32 = 0x3000_0002;
    const AGENT: u32 = 0x19;
    const WARRIOR: u32 = 0x10_0000;
    // The other sex and a Monk.
    const STALE: u32 = 0x30_0001;
    assert_ne!(appearance_sex(STALE), appearance_sex(WARRIOR));
    let shared = SessionWorld::default();
    shared.set_player(STALE_TAG, AGENT, STALE);
    shared.set_controlled(AGENT);
    assert_eq!(shared.controlled_sex(), None, "not created yet");
    assert!(shared.armory_view().is_none(), "not created yet");
    shared.set_player(PLAYER_TAG, AGENT, WARRIOR);
    shared.with_world(|w| w.apply(spawn(AGENT, PLAYER_TAG)).expect("spawn"));

    assert_eq!(
        shared.controlled_sex().map(u32::from),
        Some(appearance_sex(WARRIOR))
    );
    let view = shared.armory_view().expect("a controlled player");
    assert_eq!(view.profession, 1);
    let change = StyleChange::HairStyle(3);
    assert!(shared.armory_restyle(change));
    let drawn = match shared.lock().and_then(|s| s.kinds.get(PLAYER_TAG).cloned()) {
        Some(AgentKind::Player { appearance, .. }) => Some(appearance),
        _ => None,
    };
    assert_eq!(drawn, eden_client::armory::style::restyle(WARRIOR, change));
}

/// **THE ARMORY'S RESTYLE IS DRAWN, NEVER SENT**: a hair style restyles the
/// controlled player's drawn word only; a profession switch draws that
/// profession's starter clothing instead of the real armour and switches the
/// Armory's lists; a server refresh keeps it; Reset restores the server's word
/// and armour; nothing is queued for the link. Catches the restyle on every
/// player, real armour of another profession drawn, a refresh dropping the
/// restyle and a Reset that keeps it.
#[test]
fn the_armory_restyle_is_drawn_and_never_sent() {
    use eden_client::armory::style::StyleChange;
    use eden_client::inventory::ItemData;
    const PLAYER_TAG: u32 = 0x3000_0001;
    const OTHER_TAG: u32 = 0x3000_0002;
    const AGENT: u32 = 0x19;
    const OTHER: u32 = 0x1a;
    const WARRIOR: u32 = 0x10_0000;
    const CHEST: u32 = 0xd0;
    /// profession Monk, and its Prophecies starter clothing
    /// (`ui_creation::starter_clothing(1, 3, 0)`).
    const MONK: u8 = 3;
    const MONK_STARTER: [u32; 4] = [231, 233, 230, 232];
    let shared = SessionWorld::default();
    let kind = |tag| match shared.lock().and_then(|s| s.kinds.get(tag).cloned()) {
        Some(AgentKind::Player { appearance, worn }) => (
            appearance,
            worn.iter()
                .map(|w| u32::from(w.item_id))
                .collect::<Vec<_>>(),
        ),
        other => panic!("a player kind: {other:?}"),
    };
    shared.insert_items([(
        CHEST,
        ItemData {
            file_id: 0x294,
            item_type: 7,
            material: 1,
            color: 5,
            value: 0,
            flags: 0x3000_1106,
        },
    )]);
    shared.equip(AGENT, &[0, 0, CHEST]);
    shared.equip(OTHER, &[0, 0, CHEST]);
    control(&shared, AGENT, PLAYER_TAG, WARRIOR);
    shared.set_player(OTHER_TAG, OTHER, WARRIOR);

    assert!(shared.armory_restyle(StyleChange::HairStyle(3)));
    let (styled, worn) = kind(PLAYER_TAG);
    assert_ne!(styled, WARRIOR);
    assert_eq!(worn, [0x294], "the same profession keeps its armour");
    assert_eq!(kind(OTHER_TAG).0, WARRIOR, "only the controlled one");

    assert!(shared.armory_restyle(StyleChange::Profession(MONK)));
    let (_, worn) = kind(PLAYER_TAG);
    assert_eq!(
        worn, MONK_STARTER,
        "the Monk's starter look, no Warrior chest"
    );
    let view = shared.armory_view().expect("a controlled player");
    assert_eq!((view.profession, view.previewing), (MONK, true));
    assert!(
        !shared.armory_restyle(StyleChange::Profession(0)),
        "no profession 0"
    );
    // A server refresh (`89` again, a `111`) keeps the restyle.
    let styled = kind(PLAYER_TAG);
    shared.set_player(PLAYER_TAG, AGENT, WARRIOR);
    shared.equip(AGENT, &[0, 0, CHEST]);
    assert_eq!(kind(PLAYER_TAG), styled, "the restyle survives a refresh");

    shared.armory_reset();
    assert_eq!(kind(PLAYER_TAG), (WARRIOR, vec![0x294]));
    assert!(shared.take_moves().is_empty(), "nothing for the link");
}

/// `/armory` on the session (`SessionWorld::armory_command`): a
/// costume by label previews on the controlled Warrior, `NoChest`
/// empties the chest, `reset` ends it, an unknown label and a bad dye
/// are GWToolbox's warnings, another line is not ours — and nothing is
/// queued for the link.
#[test]
fn the_armory_command_runs_on_the_controlled_character() {
    use eden_client::inventory::ItemData;
    const PLAYER_TAG: u32 = 0x3000_0001;
    const AGENT: u32 = 0x19;
    const CHEST: u32 = 0xd0;
    let shared = SessionWorld::default();
    let worn = || worn_ids(&shared, PLAYER_TAG);
    shared.insert_items([(
        CHEST,
        ItemData {
            file_id: 0x294,
            item_type: 7,
            material: 1,
            color: 5,
            value: 0,
            flags: 0x3000_1106,
        },
    )]);
    shared.equip(AGENT, &[0, 0, CHEST]);
    control(&shared, AGENT, PLAYER_TAG, 0x10_0000);
    // The labelled pieces alone: the archive's unnamed ones take seconds.
    let _ = super::ARMORY_CATALOG.set(eden_client::armory::Catalog::labelled().ok());
    assert_eq!(shared.armory_command("/age"), Ok(false));
    assert_eq!(
        shared.armory_command("/armory \"Obsidian Cuirass\" 5"),
        Ok(true)
    );
    assert_eq!(worn(), [0x20b]);
    assert_eq!(shared.armory_command("/armory NoChest"), Ok(true));
    assert!(worn().is_empty(), "the chest shown empty");
    assert!(shared.armory_command("/armory \"No Such Thing\"").is_err());
    assert!(shared.armory_command("/armory X 1").is_err());
    assert_eq!(shared.armory_command("/armory reset"), Ok(true));
    assert_eq!(worn(), [0x294]);
    assert!(shared.take_moves().is_empty(), "nothing for the link");
}

/// **`110`/`111` SLOTS ARE equip slot** (else legs are not drawn and gloves are
/// wrong after the Armory): the client maps 3 → boots, 4 → legs, 5 → gloves, 6
/// → head before the composite sees them. The Armory's slots hold the items the
/// wire's order names, clearing the legs removes the wire's legs (not its
/// boots), and a `111` on wire slot 6 changes the head. Catches the wire index
/// taken as the `EquipSlot`.
#[test]
fn equip_messages_name_char_slots_not_item_slots() {
    use eden_client::armory::EquipSlot;
    use eden_client::inventory::ItemData;
    const PLAYER_TAG: u32 = 0x3000_0001;
    const AGENT: u32 = 0x19;
    const WARRIOR: u32 = 0x10_0000;
    /// `110` in equip slot order: chest, boots, legs, gloves, head.
    const WIRE: [u32; 7] = [0, 0, 0xd0, 0xd1, 0xd2, 0xd3, 0xd4];
    const NEW_HEAD: u32 = 0xd5;
    let file = |item: u32| 0x200 + item;
    let data = |item: u32| ItemData {
        file_id: file(item),
        item_type: 0,
        material: 1,
        color: 5,
        value: 0,
        flags: 0x3000_1106,
    };
    let shared = SessionWorld::default();
    let worn = || worn_ids(&shared, PLAYER_TAG);
    shared.insert_items(WIRE[2..].iter().chain([&NEW_HEAD]).map(|&i| (i, data(i))));
    shared.equip(AGENT, &WIRE);
    control(&shared, AGENT, PLAYER_TAG, WARRIOR);
    let view = shared.armory_view().expect("a controlled player");
    let held = |slot: EquipSlot| view.slots[slot.index()].map(|d| d.file_id);
    assert_eq!(
        [
            EquipSlot::Chest,
            EquipSlot::Boots,
            EquipSlot::Legs,
            EquipSlot::Gloves,
            EquipSlot::Head
        ]
        .map(held),
        WIRE[2..].iter().map(|&i| Some(file(i))).collect::<Vec<_>>()[..]
    );
    shared.armory_clear(EquipSlot::Legs);
    assert!(!worn().contains(&file(0xd2)), "the legs cleared");
    assert!(worn().contains(&file(0xd1)), "the boots kept");
    shared.armory_reset();
    shared.equip_slot(AGENT, 6, NEW_HEAD);
    assert!(worn().contains(&file(NEW_HEAD)), "wire 6 is the head");
    assert!(worn().contains(&file(0xd2)), "the legs kept");
    assert!(!worn().contains(&file(0xd4)), "the old head replaced");
}

/// **AN AGENT WIELDS WHAT ITS SLOTS 0 AND 1 HOLD**: unarmed until the items are
/// known; a sword then a shield (`111` slot 1); a monster's two `109` items; a
/// bundle's param from its high detail. Fails on the wield left at 0, slot 1
/// ignored, `109` not fed, the param not read.
#[test]
fn an_agent_wields_its_slot_0_and_1_items() {
    use eden_client::agent_model::wield::{
        WIELD_BUNDLE, WIELD_HAMMER, WIELD_SHIELD, WIELD_UNARMED, WIELD_WEAPON, item_type,
    };
    use eden_client::inventory::ItemData;
    const AGENT: u32 = 0x19;
    const MONSTER: u32 = 0x2a;
    const SWORD: u32 = 0xce;
    const SHIELD: u32 = 0xcf;
    const BUNDLE: u32 = 0xe0;
    let data = |item_type| ItemData {
        file_id: 0x8001_b5d1,
        item_type,
        material: 0,
        color: 0,
        value: 0,
        flags: 0,
    };
    let shared = SessionWorld::default();
    let wield = |agent| shared.lock().map(|s| s.kinds.wield(agent));
    shared.equip(AGENT, &[SWORD, 0, 0]);
    assert_eq!(wield(AGENT), Some(WIELD_UNARMED), "no item data yet");
    shared.insert_items([
        (SWORD, data(item_type::SWORD)),
        (SHIELD, data(item_type::SHIELD)),
        (BUNDLE, data(item_type::BUNDLE)),
    ]);
    assert_eq!(wield(AGENT), Some(WIELD_WEAPON));
    shared.equip_slot(AGENT, 1, SHIELD);
    assert_eq!(wield(AGENT), Some(WIELD_SHIELD));
    shared.equip_monster(MONSTER, [BUNDLE, 0]);
    assert_eq!(wield(MONSTER), Some(WIELD_BUNDLE));
    shared.insert_item_params([(BUNDLE, 1)]);
    assert_eq!(wield(MONSTER), Some(WIELD_HAMMER));
}

/// Each agent's name in the frame: its own (`155`) over its class's
/// (`86`); an agent of a class with no name has none; a new instance
/// forgets the agents' own names and keeps the classes'.
#[test]
fn each_agent_is_named_by_its_own_name_else_its_classes() {
    use eden_client::agent_text::names::wire_name;

    use super::NameRecord;

    const OTHER_TAG: u32 = 0x2000_0008;
    let class = wire_name(&[0x8101, 0x0100]);
    let own = wire_name(&[0x8102, 0x0200]);
    let shared = SessionWorld::default();
    shared.enter(MAP);
    shared.with_world(|w| {
        w.apply(WorldEvent::Connect { instance_ms: 0 })
            .expect("connect");
        for (agent, tag) in [(7, TAG), (8, TAG), (9, OTHER_TAG)] {
            w.apply(spawn(agent, tag)).expect("spawn");
        }
    });
    shared.insert_names([
        NameRecord::Class {
            model_id: TAG,
            name: class.clone(),
        },
        NameRecord::Own {
            agent: 8,
            name: own.clone(),
        },
    ]);
    let frame = shared.snapshot(&NoGround).expect("an instance");
    assert_eq!(frame.names.get(&7), class.as_ref());
    assert_eq!(frame.names.get(&8), own.as_ref());
    assert_eq!(frame.names.get(&9), None, "a class without a name");
    assert!(
        frame.plates.is_empty(),
        "no guild: the plates are the names"
    );
    shared.enter(MAP);
    shared.with_world(|w| {
        w.apply(WorldEvent::Connect { instance_ms: 0 })
            .expect("connect");
        w.apply(spawn(8, TAG)).expect("spawn");
    });
    let next = shared.snapshot(&NoGround).expect("the next instance");
    assert_eq!(
        next.names.get(&8),
        class.as_ref(),
        "own names are the instance's"
    );
}

/// `174` draws an agent as the NPC class's model until
/// `class 0` reverts it; with `BlockAvatarForm` on, your own agent's avatar form is
/// dropped but another's is not; a new instance has no overrides.
/// **Fails if** the override never reaches the drawn kinds, the switch
/// is ignored, or an override outlives its instance.
#[test]
fn a_class_override_draws_the_class_and_the_avatar_block_keeps_your_look() {
    const PLAYER_TAG: u32 = 0x3000_0001;
    const AVATAR: u32 = 0x3F81;
    const CLASS: u32 = 7;
    let shared = SessionWorld::default();
    shared.enter(MAP);
    shared.set_controlled(1);
    let player = AgentKind::Player {
        appearance: 3,
        worn: Vec::new(),
    };
    let avatar = AgentKind::Npc {
        model_file_id: AVATAR,
    };
    shared.insert_kinds([(PLAYER_TAG, player.clone()), (TAG, avatar.clone())]);
    let spawn_both = || {
        shared.with_world(|w| {
            w.apply(WorldEvent::Connect { instance_ms: 0 })
                .expect("connect");
            for agent in [1, 2] {
                w.apply(spawn(agent, PLAYER_TAG)).expect("spawn");
            }
        });
    };
    spawn_both();
    let ground = |_: MapPoint| Some(5.0);
    let drawn = || {
        let frame = shared.snapshot(&ground).expect("an instance");
        frames_from(&frame.snapshot, &frame.kinds)
            .0
            .into_iter()
            .map(|f| (f.agent_id, f.kind))
            .collect::<Vec<_>>()
    };
    shared.override_class(1, CLASS);
    assert_eq!(drawn(), vec![(1, avatar.clone()), (2, player.clone())]);
    assert_eq!(shared.take_class_overrides(), vec![(1, true)]);
    shared.override_class(1, 0);
    assert_eq!(drawn(), vec![(1, player.clone()), (2, player.clone())]);
    shared.set_avatar_block(true);
    shared.override_class(1, CLASS);
    shared.override_class(2, CLASS);
    assert_eq!(drawn(), vec![(1, player.clone()), (2, avatar)]);
    assert_eq!(shared.take_class_overrides(), vec![(1, false), (2, true)]);
    shared.enter(MAP);
    spawn_both();
    assert_eq!(drawn(), vec![(1, player.clone()), (2, player)]);
}

/// `273 PropState` reaches the navmeshes' kept records on the worker's
/// push (the viewer's queue still gets it), survives the flow's later
/// `enter` of the same map, and goes at the link's next map load.
///
/// Fails when `push_map_messages` skips the record, or `enter` resets the
/// records.
#[test]
fn prop_states_are_kept_from_the_push_until_the_next_map_load() {
    use eden_link::game::MapMessage;
    /// A prop tag, and its layer 1 closed (invented).
    const PROP: u16 = 0x30;
    const CLOSED: u32 = 1 << 1;
    let shared = SessionWorld::default();
    shared.begin_instance();
    shared.push_map_messages([MapMessage::PropState {
        tag: PROP,
        state: CLOSED,
        changed: CLOSED,
    }]);
    assert_eq!(shared.take_map_messages().len(), 1, "the viewer's copy");
    shared.enter(MAP);
    let kept = shared.prop_states();
    assert_eq!(kept.states().get(&PROP), Some(&CLOSED), "{kept:?}");
    shared.begin_instance();
    assert!(shared.prop_states().states().is_empty());
}

/// The same push keeps the camera's sight record beside the path's
/// merged bits, and the link's map load clears both. A two-bit record
/// separates them: `{state 0b01, changed 0b11}` leaves the path side the
/// bits `0b01` (layer 0 closed) but the sight side `1` (open: the
/// highest changed bit, `0b10`, is clear).
///
/// Fails when `push_map_messages` skips `sight.apply`, or `begin_instance`
/// leaves `sight`.
#[test]
fn sight_records_are_kept_beside_the_path_records_until_the_next_map_load() {
    use eden_link::game::MapMessage;
    /// A prop tag (invented).
    const PROP: u16 = 0x31;
    let shared = SessionWorld::default();
    shared.begin_instance();
    shared.push_map_messages([MapMessage::PropState {
        tag: PROP,
        state: 0b01,
        changed: 0b11,
    }]);
    shared.enter(MAP);
    assert_eq!(shared.prop_states().states().get(&PROP), Some(&0b01));
    let sight = shared.sight_records();
    assert_eq!(sight.states().get(&PROP), Some(&1), "{sight:?}");
    shared.begin_instance();
    assert!(shared.sight_records().states().is_empty());
    assert!(shared.prop_states().states().is_empty());
}

/// **The player is prebuilt by its own `89` row's bit `0x800`** (the prebuilt
/// flag), not by any roster card: false with no row, false for a `PvE` row
/// (other bits), true with `0x800`, and another player's row never counts.
/// Fails on the card's `is_pvp`, or any player's row read.
#[test]
fn prebuilt_is_the_players_own_class_row_bit() {
    let shared = SessionWorld::default();
    shared.enter(MAP);
    shared.set_controlled(7);
    assert_eq!(shared.controlled_prebuilt(), None, "no row");
    shared.set_player_flags(9, 0x808);
    assert_eq!(shared.controlled_prebuilt(), None, "another player's row");
    shared.set_player_flags(7, 0x0008);
    assert_eq!(shared.controlled_prebuilt(), Some(false), "a PvE row");
    shared.set_player_flags(7, 0x0808);
    assert_eq!(shared.controlled_prebuilt(), Some(true), "prebuilt");
}

/// A re-detail of an assigned item ends the drop filter's owner record
/// (`350`/`353`, `351`/`354`); a `309` after the detail records it again; a
/// `352` (high half alone) leaves it. Fails on the owner kept through a
/// `350`/`353`, or dropped by a `352`.
#[test]
fn a_re_detail_ends_the_items_assignment() {
    use eden_link::game::{ItemDetailHigh, ItemDetailLow, ItemMessage as I};
    const ITEM: u32 = 0x61;
    let lo = ItemDetailLow {
        item: ITEM,
        file_id: 1,
        item_type: 20,
        material: 0,
        field_22: 0,
        formula: 0,
        salvageable: 0,
        flags: 0,
        value: 0,
    };
    let hi = ItemDetailHigh {
        field_28: 1,
        field_2c: 1,
        name: Vec::new(),
        codes: Vec::new(),
    };
    let assign = I::Assign {
        item: ITEM,
        owner: 8,
        seconds_bits: 5.0_f32.to_bits(),
    };
    let shared = SessionWorld::default();
    let owner = || {
        shared
            .lock()
            .expect("not poisoned")
            .drops
            .owners
            .get(&ITEM)
            .copied()
    };
    for detail in [
        I::DetailLow(lo),
        I::DetailAll(lo, hi.clone()),
        I::DetailLowReset(lo),
        I::DetailAllReset(lo, hi.clone()),
    ] {
        shared.note_drop_items(std::slice::from_ref(&assign));
        assert_eq!(owner(), Some(8));
        shared.note_drop_items(&[I::DetailHigh {
            item: ITEM,
            high: hi.clone(),
        }]);
        assert_eq!(owner(), Some(8), "352 leaves it");
        shared.note_drop_items(std::slice::from_ref(&detail));
        assert_eq!(owner(), None, "{detail:?}");
    }
    shared.note_drop_items(&[I::DetailAll(lo, hi), assign]);
    assert_eq!(owner(), Some(8), "a 309 after the detail");
}

/// Two frames with the same names hand out the same
/// map (`Arc::ptr_eq`: no copy downstream); a new name builds a new one.
#[test]
fn unchanged_names_are_shared_between_frames() {
    use eden_client::agent_text::names::wire_name;

    use super::NameRecord;

    let class = wire_name(&[0x8101, 0x0100]);
    let shared = SessionWorld::default();
    shared.enter(MAP);
    shared.with_world(|w| {
        w.apply(WorldEvent::Connect { instance_ms: 0 })
            .expect("connect");
        w.apply(spawn(7, TAG)).expect("spawn");
    });
    let first = shared.snapshot(&NoGround).expect("an instance").names;
    let again = shared.snapshot(&NoGround).expect("an instance").names;
    assert!(std::sync::Arc::ptr_eq(&first, &again), "the same map");
    shared.insert_names([NameRecord::Class {
        model_id: TAG,
        name: class.clone(),
    }]);
    let named = shared.snapshot(&NoGround).expect("an instance").names;
    assert!(!std::sync::Arc::ptr_eq(&first, &named), "a new name");
    assert_eq!(named.get(&7), class.as_ref());
}

/// What the link told after its map load outlives the worker's entering the
/// map; what it told before goes, and so does everything (equipment, player
/// flags and linked auras) at an entering no load announced. **Fails if** `enter` always forgets, or never.
#[test]
fn a_map_load_keeps_what_comes_with_it() {
    const AGENT: u32 = 7;
    const OLD: u32 = 8;
    let world = SessionWorld::default();
    world.equip(OLD, &[1]);
    world.set_cape_visible(OLD, false);
    world.begin_instance();
    world.equip(AGENT, &[2]);
    world.set_player_flags(AGENT, 0x10);
    world.set_cape_visible(AGENT, false);
    world.insert_agent_guilds([(AGENT, 3)]);
    world.enter(MAP);
    assert!(world.equipment_ids(OLD).is_none());
    assert_eq!(world.equipment_ids(AGENT).map(|ids| ids[0]), Some(2));
    assert_eq!(world.agent_guild(AGENT), 3);
    let kept = world
        .lock()
        .map(|s| (s.player_flags.clone(), s.capes_hidden.clone()));
    assert_eq!(kept, Some(([(AGENT, 0x10)].into(), [AGENT].into())));
    // Agent ids are the instance's: a reused one must not draw the old
    // occupant's weapons or auras.
    world
        .lock()
        .expect("the world")
        .costume_auras
        .insert(AGENT, [Some(3), None]);
    world.enter(MAP);
    assert!(world.equipment_ids(AGENT).is_none());
    assert_eq!(world.agent_guild(AGENT), 0);
    let shared = world.lock().expect("the world");
    assert!(shared.equipment.is_empty());
    assert!(shared.player_flags.is_empty());
    assert!(shared.costume_auras.is_empty());
}
