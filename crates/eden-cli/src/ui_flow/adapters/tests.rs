/// **`429` AND `430` FILL THE TEAM-PARTY TABLE A GADGET'S AND
/// A PROP'S TEAM READ**: the party's colour from `429`, its cape from `430`'s
/// seven words.
#[test]
fn team_party_messages_become_the_tables_records() {
    use eden_client::observed_parties::TeamPartyUpdate;
    use eden_link::game::{ItemMessage, MiscMessage};
    use eden_link::kinds::EncodedText;
    let base = ItemMessage::TeamParty(MiscMessage::TeamPartyBase {
        a: 5,
        b: 2,
        c: 2,
        color: 3,
        territory: 0,
        name: EncodedText(Vec::new()),
    });
    assert!(matches!(
        super::team_party_create(&base),
        Some(TeamPartyUpdate::Create {
            party: 5,
            token: 2,
            colour: 3,
            ..
        })
    ));
    let guild = ItemMessage::TeamParty(MiscMessage::TeamPartyGuild {
        a: 5,
        tabard: ([1, 2, 3, 4, 5], 0x1234, 6),
        values: [9, 0],
        name: EncodedText(Vec::new()),
        tag: EncodedText(Vec::new()),
    });
    let Some(TeamPartyUpdate::Guild { party, tabard, .. }) = super::team_party_create(&guild)
    else {
        panic!("a guild record");
    };
    assert_eq!(party, 5);
    assert_eq!(
        tabard,
        eden_client::tabard::GuildTabard {
            background_colour: 1,
            pattern_colour: 2,
            emblem_colour: 3,
            background: 4,
            pattern: 5,
            emblem: 0x1234,
            dye: 6,
        }
    );
}

/// The item data keeps `fileId & 0x7fffffff`, as the client does; `193281` is
/// the archive's FFNA. Fails when the wire's id is stored.
#[test]
fn an_items_file_id_drops_the_wire_high_bit() {
    use eden_link::game::{ItemDetailLow, ItemMessage};
    let lo = ItemDetailLow {
        item: 7,
        file_id: 0x8002_f301,
        item_type: 0,
        material: 0,
        field_22: 0,
        formula: 0,
        salvageable: 0,
        flags: 0x2100_0000,
        value: 0,
    };
    let (item, data) = super::item_data(&ItemMessage::DetailLow(lo)).expect("data");
    assert_eq!((item, data.file_id), (7, 0x0002_f301));
}

/// The bar's non-cast commands map field for field; a cast and `93` are
/// not orders; an alert past `u8` is refused, not sent as 255.
#[test]
#[allow(clippy::too_many_lines, reason = "one assert per bar command")]
fn bar_commands_map_to_their_orders() {
    use eden_client::skillbar::{HOT_KEYS, SkillId, SkillbarCommand as B};
    use eden_client::world::AgentId;
    use eden_link::game::GameOrder as O;

    let (a, t) = (AgentId(0x11), AgentId(0x22));
    let cases = [
        (
            B::AlertSimple { alert: 9, agent: a },
            Some(O::AlertSimple {
                alert: 9,
                agent: 0x11,
            }),
        ),
        (
            B::AlertSimple {
                alert: 0x109,
                agent: a,
            },
            None,
        ),
        (
            B::SetHotKey {
                agent: a,
                hot_key: 3,
                skill: SkillId(0x6d5),
                copy: 1,
            },
            Some(O::SkillSetHotKey {
                agent: 0x11,
                hot_key: 3,
                skill: 0x6d5,
                copy: 1,
            }),
        ),
        (
            B::SwapHotKeys {
                agent: a,
                skill_a: SkillId(5),
                copy_a: 6,
                skill_b: SkillId(7),
                copy_b: 8,
            },
            Some(O::SkillSwapHotKeys {
                agent: 0x11,
                skill_a: 5,
                copy_a: 6,
                skill_b: 7,
                copy_b: 8,
            }),
        ),
        (
            B::SwapHotKeysBlank {
                agent: a,
                skill: SkillId(5),
                copy: 6,
                empty_hot_key: 7,
            },
            Some(O::SkillSwapHotKeysBlank {
                agent: 0x11,
                skill: 5,
                copy: 6,
                empty_hot_key: 7,
            }),
        ),
        (
            B::HeroDisableAi {
                agent: a,
                hot_key: 4,
            },
            Some(O::HeroDisableAi {
                agent: 0x11,
                slot: 4,
            }),
        ),
        (
            B::HeroPrioritize {
                agent: a,
                skill: SkillId(5),
                copy: 6,
                target: t,
            },
            Some(O::HeroPrioritize {
                agent: 0x11,
                skill: 5,
                copy: 6,
                target: 0x22,
            }),
        ),
        (
            B::HeroUnprioritize {
                agent: a,
                skill: SkillId(5),
                copy: 6,
            },
            Some(O::HeroUnprioritize {
                agent: 0x11,
                skill: 5,
                copy: 6,
            }),
        ),
        (
            B::OrderSkill {
                skill: SkillId(5),
                copy: 0,
                target: t,
                alert: false,
            },
            None,
        ),
        (
            B::OrderAttackSkill {
                skill: SkillId(5),
                copy: 0,
                target: t,
                alert: true,
            },
            None,
        ),
        (
            B::SetHotKeys {
                agent: a,
                count: 8,
                skills: [SkillId(1); HOT_KEYS],
            },
            None,
        ),
    ];
    for (command, want) in cases {
        assert_eq!(super::bar_order(command), want, "{command:?}");
    }
}

use eden_client::world::{AgentId, AgentKind, Spawn, StallNotice, WorldEvent};
use eden_link::agent::{AgentEvent, MapPoint};
use eden_network::game::{CtosOpcode, StocOpcode};
use eden_pathing::MapPoint as WMapPoint;

use super::world_event;

/// A class record draws as: `86` its model file, `89` its appearance
/// (no worn items, and never its name), `90` nothing.
#[test]
fn a_class_record_becomes_what_its_tag_draws_as() {
    use eden_client::agent_model::AgentKind as ModelKind;
    use eden_link::kinds::{EncodedText, KindEvent, PlayerName};

    /// Invented tags, ids and words.
    const NPC_TAG: u32 = 0x2000_0005;
    const PLAYER_TAG: u32 = 0x3000_0002;
    const MODEL_FILE: u32 = 0x0001_2345;
    const APPEARANCE: u32 = 0x0BAD_CAFE;
    let npc = KindEvent::Npc {
        model_id: NPC_TAG,
        npc_id: 5,
        model_file_id: MODEL_FILE,
        skin_file_id: 0,
        class_flags: 0,
        adjustment: 0,
        appearance: 0,
        primary: 0,
        name: EncodedText(vec![0x8101, 0x0100]),
    };
    assert_eq!(
        super::kind_of(&npc),
        Some((
            NPC_TAG,
            ModelKind::Npc {
                model_file_id: MODEL_FILE
            }
        ))
    );
    let player = KindEvent::Player {
        model_id: PLAYER_TAG,
        player: 2,
        agent: 9,
        appearance: APPEARANCE,
        flags: 0,
        name: PlayerName(vec![0x41]),
    };
    assert_eq!(
        super::kind_of(&player),
        Some((
            PLAYER_TAG,
            ModelKind::Player {
                appearance: APPEARANCE,
                worn: Vec::new()
            }
        ))
    );
    let blank = KindEvent::PlayerBlank {
        model_id: PLAYER_TAG,
        player: 2,
    };
    assert_eq!(super::kind_of(&blank), None);
}

/// The records' names as a tag reads them: `86`'s encoded name and
/// `155`'s as they came (validated), `89`'s text in
/// the player-name template, `90` forgetting the slot's, and a
/// name the grammar refuses forgotten too.
#[test]
fn a_records_name_is_kept_coded_by_what_it_answers() {
    use eden_client::agent_text::names::{player_name, wire_name};
    use eden_link::kinds::{EncodedText, KindEvent, PlayerName};

    use super::super::session_world::NameRecord;

    const NPC_TAG: u32 = 0x2000_0005;
    const PLAYER_TAG: u32 = 0x3000_0002;
    let coded = vec![0x8101, 0x0100];
    let npc = KindEvent::Npc {
        model_id: NPC_TAG,
        npc_id: 5,
        model_file_id: 1,
        skin_file_id: 0,
        class_flags: 0,
        adjustment: 0,
        appearance: 0,
        primary: 0,
        name: EncodedText(coded.clone()),
    };
    assert_eq!(
        super::name_of(&npc),
        Some(NameRecord::Class {
            model_id: NPC_TAG,
            name: wire_name(&coded)
        })
    );
    assert!(wire_name(&coded).is_some());
    let player = KindEvent::Player {
        model_id: PLAYER_TAG,
        player: 2,
        agent: 9,
        appearance: 0,
        flags: 0,
        name: PlayerName(vec![0x41, 0x62]),
    };
    let Some(NameRecord::Class {
        name: Some(name), ..
    }) = super::name_of(&player)
    else {
        panic!("a player's name");
    };
    assert_eq!(Some(name), player_name(&[0x41, 0x62]));
    let blank = KindEvent::PlayerBlank {
        model_id: PLAYER_TAG,
        player: 2,
    };
    assert_eq!(
        super::name_of(&blank),
        Some(NameRecord::Class {
            model_id: PLAYER_TAG,
            name: None
        })
    );
    let own = KindEvent::UniqueName {
        agent: 12,
        name: EncodedText(coded.clone()),
    };
    assert_eq!(
        super::name_of(&own),
        Some(NameRecord::Own {
            agent: 12,
            name: wire_name(&coded)
        })
    );
    // A literal lead where a value word must be: refused.
    let broken = KindEvent::UniqueName {
        agent: 12,
        name: EncodedText(vec![0x41, 0x42]),
    };
    assert_eq!(
        super::name_of(&broken),
        Some(NameRecord::Own {
            agent: 12,
            name: None
        })
    );
}

/// The link's `421` reaches the flow field for field: tokens `words[0]`
/// and `words[4]`, the mission `words[2]`, the IPv4 address; a family
/// other than IPv4 is no server.
#[test]
fn a_redirect_maps_its_tokens_mission_and_address() {
    use std::net::{Ipv4Addr, SocketAddrV4};

    use eden_link::game::Redirect;

    /// TEST-NET-1: nothing dials it.
    const AT: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::new(192, 0, 2, 44), 6112);
    /// The mission word's value (invented).
    const MISSION: u32 = 77;
    let mut to = Redirect::to_v4(AT, 11, 22);
    to.words[2] = MISSION;
    let r = super::game_redirect(&to);
    assert_eq!(
        (r.map_token, r.map_id, r.server, r.player_token),
        (11, MISSION, Some(AT), 22)
    );
    to.address[0] = 0;
    assert_eq!(super::game_redirect(&to).server, None, "not AF_INET");
}

fn at(x: f32) -> MapPoint {
    MapPoint { x, y: -x, plane: 2 }
}

/// Every movement row maps with its opcode and fields; the appearance
/// rows have no world row.
#[test]
fn the_feed_maps_name_for_name_and_drops_the_rest() {
    let mapped = [
        AgentEvent::Connect { instance_ms: 5 },
        AgentEvent::Advance { delta_ms: 6 },
        AgentEvent::Destroy { agent: 1 },
        AgentEvent::UpdateDirection {
            agent: 1,
            direction: [0.0, 1.0],
            facing: 1,
        },
        AgentEvent::UpdateFlags { agent: 1, flags: 4 },
        AgentEvent::UpdateMaxSpeed {
            agent: 1,
            max_speed: 288.0,
        },
        AgentEvent::UpdateMoveAbort { agent: 1 },
        AgentEvent::UpdateMovePath {
            agent: 1,
            dest: at(3.0),
            plane: 1,
        },
        AgentEvent::UpdateMoveTarget {
            agent: 1,
            dest: at(4.0),
            plane: 1,
            move_target: 9,
        },
        AgentEvent::UpdateMoveType {
            agent: 1,
            move_speed: 0.5,
            facing: 1,
        },
        AgentEvent::UpdatePoint {
            agent: 1,
            point: at(5.0),
        },
        AgentEvent::UpdateRotateAbort { agent: 1 },
        AgentEvent::UpdateRotation {
            agent: 1,
            target_angle: 1.0,
            rate: 2.0,
        },
        AgentEvent::UpdateTeamToken { agent: 1, token: 3 },
    ];
    for event in mapped {
        let world = world_event(event).expect("a world row");
        assert_eq!(world.opcode(), event.opcode(), "{event:?}");
    }
    assert_eq!(
        world_event(AgentEvent::UpdateMoveTarget {
            agent: 7,
            dest: at(4.0),
            plane: 1,
            move_target: 9,
        }),
        Some(WorldEvent::UpdateMoveTarget {
            agent: AgentId(7),
            dest: eden_pathing::MapPoint::new(4.0, -4.0, 2),
            plane: 1,
            move_target: 9,
        })
    );
    for dropped in [
        AgentEvent::Blank { agent: 1 },
        AgentEvent::MonsterScale { agent: 1, scale: 2 },
        AgentEvent::ReloadComposite { agent: 1 },
        AgentEvent::CharProfessions {
            agent: 1,
            primary: 2,
            secondary: 3,
            flags: 0,
        },
    ] {
        assert_eq!(world_event(dropped), None, "{dropped:?}");
    }
}

/// Every world-model variant, one of each (`WorldEvent` is
/// `#[non_exhaustive]` here, so the count is asserted separately).
fn every_world_event() -> Vec<WorldEvent> {
    let agent = AgentId(1);
    let p = WMapPoint::new(1.0, 2.0, 0);
    vec![
        WorldEvent::Connect { instance_ms: 0 },
        WorldEvent::Advance { delta_ms: 0 },
        WorldEvent::Create(Spawn {
            agent,
            model_id: 0,
            kind: AgentKind::Living,
            flags: 0,
            point: p,
            direction: [1.0, 0.0],
            facing: 0,
            max_speed: 0.0,
            move_speed: 1.0,
            radius: 0.0,
            team_token: 0,
            team_radius: 0.0,
            stop_movement: 0,
            stop_rotation: 0,
            time: 0,
            path_around_count: 0,
            velocity: [0.0, 0.0],
            target: p,
            move_target: 0,
            segment: p,
        }),
        WorldEvent::Destroy { agent },
        WorldEvent::UpdateDirection {
            agent,
            direction: [1.0, 0.0],
            facing: 0,
        },
        WorldEvent::UpdateFlags { agent, flags: 0 },
        WorldEvent::UpdateMaxSpeed {
            agent,
            max_speed: 0.0,
        },
        WorldEvent::UpdateMoveAbort { agent },
        WorldEvent::UpdateMovePath {
            agent,
            dest: p,
            plane: 0,
        },
        WorldEvent::UpdateMoveTarget {
            agent,
            dest: p,
            plane: 0,
            move_target: 0,
        },
        WorldEvent::UpdateMoveType {
            agent,
            move_speed: 1.0,
            facing: 0,
        },
        WorldEvent::UpdatePoint { agent, point: p },
        WorldEvent::UpdateRotateAbort { agent },
        WorldEvent::UpdateRotation {
            agent,
            target_angle: 0.0,
            rate: 0.0,
        },
        WorldEvent::UpdateTeamToken { agent, token: 0 },
    ]
}

/// Across the crate boundary: `eden-client`'s world keeps its opcode numbers as
/// literals (it may not name `eden-network`), so this pins each one to the game
/// protocol's own enum — the same NUMBER and the same MESSAGE (the enum
/// variant's name is `WorldEvent::name`'s). Changing one literal on either side
/// fails it.
#[test]
fn the_worlds_opcode_literals_are_the_game_enums() {
    let events = every_world_event();
    let mut names: Vec<&str> = events.iter().map(WorldEvent::name).collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), 15, "one of each WorldEvent variant");
    for event in &events {
        let stoc = StocOpcode::from_code(event.opcode());
        assert_eq!(
            stoc.map(|s| format!("{s:?}")).as_deref(),
            Some(event.name()),
            "WorldEvent::{} says StoC {}",
            event.name(),
            event.opcode()
        );
    }
    for (notice, want) in [
        (StallNotice::Stalled, CtosOpcode::ViewStalled),
        (StallNotice::Resumed, CtosOpcode::ViewResumed),
    ] {
        assert_eq!(notice.opcode(), want.code(), "{notice:?}");
    }
}

/// The player's transact order drops the
/// give quantities when every given stack goes whole or none is given;
/// it then goes as `74`, else `77`. Whole stack → 74, partial → 77, free reward
/// → 74; a sale the same.
///
/// Fails when `TransactCommand::order` is always `Quantity`.
#[test]
fn whole_or_no_stacks_go_as_74_and_a_partial_stack_as_77() {
    use eden_client::vendor::{ServiceUpdate, VendorSession, service};
    use eden_link::game::TransactOrder as O;
    const TROPHY: u32 = 900;
    const REWARD: u32 = 31;
    const STACK: u32 = 5;
    const VALUE: u32 = 10;
    let mut s = VendorSession::default();
    s.apply(ServiceUpdate::Begin { agent: 7 });
    s.apply(ServiceUpdate::Items(vec![TROPHY, REWARD]));
    s.apply(ServiceUpdate::Collect {
        service: service::COLLECT,
        text: None,
    });
    s.apply(ServiceUpdate::Inventory {
        service: service::SELL,
        factor: 1.0,
    });
    let (collect, sell) = (0, 1);
    let quantity = |o: Option<O>| match o {
        Some(O::Transact { .. }) => Some(false),
        Some(O::Quantity { .. }) => Some(true),
        _ => None,
    };
    let mut exchange = |give: &[(u32, u8)], stacks: &[(u32, u16)]| {
        quantity(
            s.collect(collect, REWARD, give, stacks)
                .map(eden_client::vendor::TransactCommand::order),
        )
    };
    assert_eq!(exchange(&[(STACK, 1)], &[(STACK, 1)]), Some(false), "whole");
    assert_eq!(exchange(&[(STACK, 1)], &[(STACK, 3)]), Some(true), "part");
    assert_eq!(exchange(&[], &[]), Some(false), "the free reward");
    let mut sale = |taken: (u8, u16)| {
        quantity(
            s.sell(sell, STACK, taken, VALUE)
                .map(eden_client::vendor::TransactCommand::order),
        )
    };
    assert_eq!(sale((1, 1)), Some(false), "one sword");
    assert_eq!(sale((2, 5)), Some(true), "part of a stack");
}

/// A disconnect forgets the old link's queued error redirects with its other
/// queues: the next link's first poll must not travel to a mission the old
/// instance asked for. **Fails if** `error_redirects` survives a disconnect.
#[test]
fn a_disconnect_forgets_the_old_links_error_redirects() {
    use eden_client::session::flow::GameTransport as _;
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .expect("runtime");
    let transport = {
        let _entered = rt.enter();
        eden_link::net::tcp_transport(None).expect("inside a runtime")
    };
    let inputs = super::GameInputs {
        build_id: 1,
        key_blob: [0; eden_account::crypto::CLIENT_KEY_BLOB_LEN],
        exponent: Box::new(|| None),
    };
    let mut game = super::LinkGame::new(transport, rt.handle().clone(), inputs);
    game.error_redirects.push_back(81);
    game.disconnect();
    assert!(game.error_redirects.is_empty());
}
