//! The session's `StoC 32` and `47`
//! reach the world with every field — `ui_flow::adapters::world_event`'s
//! spawn copy (`world_spawn`) and its `UpdateTeamToken` arm, over the decode
//! route eden-link's own pin takes (`eden_link::agent`'s
//! `a_create_carries_its_team_and_sidestep_fields`): the mock's `Create`,
//! f11/f12/f16 patched on the wire, decoded, typed, mapped.

#![allow(clippy::float_cmp, reason = "copies are exact")]

use eden_client::world::{AgentId, WorldEvent};
use eden_link::agent::AgentEvent;
use eden_network::game::connect::GameConnectHeader;
use eden_network::game::mock::MockScript;
use eden_network::game::replay::Loopback;
use eden_network::game::session::GameSessionConfig;
use eden_network::game::typed::{AgentId as WireAgent, GameMessage};
use eden_pathing::MapPoint;

use crate::ui_flow::adapters::world_event;

/// The mock session's header (eden-link's tests' own).
fn session_config() -> GameSessionConfig {
    GameSessionConfig::new(
        GameConnectHeader {
            build_id: eden_network::game::build::BUILD_38833,
            world_id: 0,
            map_id: 449,
            player_hash: 0,
            account_uuid: [0; 16],
            character_uuid: [0; 16],
            unknown0: 0,
            unknown1: 0,
        },
        vec![0xAB; 64],
    )
}

/// The world's point for the link's.
const fn world_point(p: eden_link::agent::MapPoint) -> MapPoint {
    MapPoint::new(p.x, p.y, p.plane)
}

/// The mock's first `Create` with f11 (team token), f12 (team radius) and
/// f16 (path-around count) non-zero reaches the world's `Spawn` with every
/// field the link decoded; `47`'s token reaches `UpdateTeamToken`.
///
/// Fails when `world_spawn` drops `team_token`, `team_radius` or
/// `path_around_count`, or the `47` arm's token is 0.
#[test]
fn the_session_spawn_and_team_token_reach_the_world_whole() {
    /// Byte offsets on the 99-byte wire.
    const TEAM_TOKEN_AT: usize = 43;
    const TEAM_RADIUS_AT: usize = 47;
    const PATH_AROUND_AT: usize = 63;
    /// A tag, a radius and a count, none a default.
    const TOKEN: u32 = 0x706c_6179;
    const TEAM_RADIUS: f32 = 12.0;
    const COUNT: u32 = 3;
    /// The `47` agent and token.
    const AGENT: u32 = 4;
    const NEW_TOKEN: u32 = 0x6d6f_6e31;
    let mut lb = Loopback::new(session_config(), MockScript::default()).expect("a known build");
    lb.connect().expect("load");
    let create = lb
        .take_messages()
        .into_iter()
        .find(|m| matches!(m, GameMessage::AgentCreate(_)))
        .expect("a create");
    let mut wire = create.to_wire().expect("encodes");
    for (at, word) in [
        (TEAM_TOKEN_AT, TOKEN),
        (TEAM_RADIUS_AT, TEAM_RADIUS.to_bits()),
        (PATH_AROUND_AT, COUNT),
    ] {
        wire[at..at + 4].copy_from_slice(&word.to_le_bytes());
    }
    let mut cursor = eden_core::Cursor::new(&wire);
    let message = eden_network::game::decode::decode(&mut cursor).expect("decodes");
    let typed = GameMessage::from_message(&message).expect("types");
    let Some(AgentEvent::Create(link)) = AgentEvent::from_message(&typed) else {
        panic!("not a create");
    };
    let Some(WorldEvent::Create(world)) = world_event(AgentEvent::Create(link)) else {
        panic!("not the world's create");
    };
    assert_eq!(
        (world.team_token, world.team_radius, world.path_around_count),
        (TOKEN, TEAM_RADIUS, COUNT)
    );
    // The older copies, against what the link decoded.
    assert_eq!(world.agent, AgentId(link.agent));
    assert_eq!(world.model_id, link.model_id);
    assert_eq!(world.flags, link.flags);
    assert_eq!(world.point, world_point(link.point));
    assert_eq!(world.direction, link.direction);
    assert_eq!(world.facing, link.facing);
    assert_eq!(
        (world.max_speed, world.move_speed, world.radius),
        (link.max_speed, link.move_speed, link.radius)
    );
    assert_eq!(
        (world.stop_movement, world.stop_rotation, world.time),
        (link.stop_movement, link.stop_rotation, link.time)
    );
    assert_eq!(world.velocity, link.velocity);
    assert_eq!(world.target, world_point(link.target));
    assert_eq!(world.move_target, link.move_target);
    assert_eq!(world.segment, world_point(link.segment));

    let token = AgentEvent::from_message(&GameMessage::AgentTeamToken {
        agent: WireAgent(AGENT),
        token: NEW_TOKEN,
    })
    .expect("47 maps");
    assert_eq!(
        world_event(token),
        Some(WorldEvent::UpdateTeamToken {
            agent: AgentId(AGENT),
            token: NEW_TOKEN
        })
    );
}
