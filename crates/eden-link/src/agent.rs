//! The game link's agent feed: the `StoC` messages that create, move, turn,
//! dress and remove an agent, as plain `Copy` values.
//!
//! **Why here and in this shape.** `eden-client`'s world model may not name
//! `eden-network`, and `eden-cli` — the composition root that
//! feeds it — names `eden-link` and not `eden-network`. So the decoded
//! messages cross the boundary as this crate's own types, and those types are
//! **shaped field for field like `eden-client`'s `WorldEvent`**
//! (`crates/eden-client/src/world/event.rs`), so the root's mapping is one `match` with
//! no arithmetic. Ids are bare `u32`, points are [`MapPoint`], floats are
//! already `f32` — the reading `eden_network::game::typed` documents.
//!
//! **Nothing here is text.** Names (`86`, `89`, `155`) are left out on
//! purpose: every value is a number, so no event can carry a name, chat or
//! an address into a log.
//!
//! Source: as `eden_network::game::typed` — most agent-message rows are Headquarter-grade
//! descriptor lists.

use eden_network::game::StocOpcode;
use eden_network::game::typed::{
    AgentCreate, COMPOSITE_PIECES, Coord, EQUIP_PLAYER_SLOTS, GameMessage,
};

/// A position on the map: `{x, y, plane}`.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct MapPoint {
    /// Game-plane x, world units.
    pub x: f32,
    /// Game-plane y, world units.
    pub y: f32,
    /// Path layer; 0 is the terrain.
    pub plane: u32,
}

impl MapPoint {
    fn at(c: Coord, plane: u16) -> Self {
        Self {
            x: c.x,
            y: c.y,
            plane: u32::from(plane),
        }
    }
}

/// `32 GAME_SMSG_AGENT_SPAWNED`: the constructor's movement state.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Spawn {
    /// Field 0.
    pub agent: u32,
    /// Field 1, the type-tagged model id (`0x2000_0000 | npc`,
    /// `0x3000_0000 | id`).
    pub model_id: u32,
    /// Field 2, the agent def as sent (1 living, 2 and 3 gadgets, 4 item).
    pub kind: u32,
    /// Field 3, the initial flags.
    pub flags: u32,
    /// Fields 4–5.
    pub point: MapPoint,
    /// Field 6, facing.
    pub direction: [f32; 2],
    /// Field 7, the facing mode.
    pub facing: u32,
    /// Field 8, the maximum speed.
    pub max_speed: f32,
    /// Field 9, the speed multiplier.
    pub move_speed: f32,
    /// Field 10, the bounding radius.
    pub radius: f32,
    /// Field 11, the team token.
    pub team_token: u32,
    /// Field 12, the team radius.
    pub team_radius: f32,
    /// Field 13, the time movement stops.
    pub stop_movement: u32,
    /// Field 14, the time rotation stops.
    pub stop_rotation: u32,
    /// Field 15, the time the position is valid at.
    pub time: u32,
    /// Field 16, the path-around count.
    pub path_around_count: u32,
    /// Field 17, the velocity.
    pub velocity: [f32; 2],
    /// Fields 18–19, the target point.
    pub target: MapPoint,
    /// Field 20, the move-target agent.
    pub move_target: u32,
    /// Fields 21–22, where the current leg ends.
    pub segment: MapPoint,
}

impl Spawn {
    fn from_create(c: &AgentCreate) -> Self {
        Self {
            agent: c.agent.0,
            model_id: c.model,
            kind: u32::from(c.agent_type),
            flags: u32::from(c.flags),
            point: MapPoint::at(c.position, c.plane),
            direction: [c.direction.x, c.direction.y],
            facing: u32::from(c.facing),
            max_speed: c.max_speed,
            move_speed: c.move_speed,
            radius: c.radius,
            team_token: c.team_token,
            team_radius: c.team_radius,
            stop_movement: c.stop_movement,
            stop_rotation: c.stop_rotation,
            time: c.time,
            path_around_count: c.path_around_count,
            velocity: [c.velocity.x, c.velocity.y],
            target: MapPoint::at(c.target, c.target_plane),
            move_target: c.move_target,
            segment: MapPoint::at(c.segment, c.segment_plane),
        }
    }
}

/// One agent-relevant `StoC` message. The first fifteen variants are
/// `WorldEvent`'s, name for name; the rest are what a drawn agent needs.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum AgentEvent {
    /// `31`: both clocks start at the instance's age.
    Connect {
        /// Instance age, ms.
        instance_ms: u32,
    },
    /// `30`: the server clock moves on.
    Advance {
        /// Milliseconds.
        delta_ms: u32,
    },
    /// `32`.
    Create(Spawn),
    /// `33`.
    Destroy {
        /// The agent.
        agent: u32,
    },
    /// `37`.
    UpdateDirection {
        /// The agent.
        agent: u32,
        /// Field 1.
        direction: [f32; 2],
        /// Field 2, the facing mode.
        facing: u32,
    },
    /// `38`.
    UpdateFlags {
        /// The agent.
        agent: u32,
        /// Field 1.
        flags: u32,
    },
    /// `39`.
    UpdateMaxSpeed {
        /// The agent.
        agent: u32,
        /// Units per second.
        max_speed: f32,
    },
    /// `40`.
    UpdateMoveAbort {
        /// The agent.
        agent: u32,
    },
    /// `41`: walk to `dest`.
    UpdateMovePath {
        /// The agent.
        agent: u32,
        /// Fields 1–2.
        dest: MapPoint,
        /// Field 3, the plane the agent is on now.
        plane: u32,
    },
    /// `42`: walk to `dest`, toward an agent.
    UpdateMoveTarget {
        /// The agent.
        agent: u32,
        /// Fields 1–2.
        dest: MapPoint,
        /// Field 3.
        plane: u32,
        /// Field 4, the move-target agent.
        move_target: u32,
    },
    /// `43`.
    UpdateMoveType {
        /// The agent.
        agent: u32,
        /// Field 1.
        move_speed: f32,
        /// Field 2, the facing mode.
        facing: u32,
    },
    /// `44`: placed at `point` — a hard snap.
    UpdatePoint {
        /// The agent.
        agent: u32,
        /// Fields 1–2.
        point: MapPoint,
    },
    /// `45`.
    UpdateRotateAbort {
        /// The agent.
        agent: u32,
    },
    /// `46`.
    UpdateRotation {
        /// The agent.
        agent: u32,
        /// Radians, or `±INFINITY`.
        target_angle: f32,
        /// Radians per second.
        rate: f32,
    },
    /// `47`: the agent's team token.
    UpdateTeamToken {
        /// The agent.
        agent: u32,
        /// Field 1, the team token.
        token: u32,
    },
    /// `62` (`Blank`).
    Blank {
        /// The agent.
        agent: u32,
    },
    /// `86 GAME_SMSG_NPC_UPDATE_PROPERTIES`, name omitted.
    MonsterClass {
        /// The NPC model id.
        npc_id: u32,
        /// `words[2]` is the scale word.
        words: [u32; 5],
        /// Two bytes.
        bytes: [u8; 2],
    },
    /// `87 GAME_SMSG_NPC_UPDATE_MODEL`: the NPC's `.dat` model pieces.
    MonsterModel {
        /// The NPC model id.
        npc_id: u32,
        /// Live entries of `file_ids`.
        len: u8,
        /// `.dat` file ids, zero past `len`.
        file_ids: [u32; COMPOSITE_PIECES],
    },
    /// `89 GAME_SMSG_UPDATE_PLAYER_INFO`, name omitted.
    PlayerAppearance {
        /// The agent.
        agent: u32,
        /// The appearance word.
        appearance: u32,
    },
    /// `109 GAME_SMSG_NPC_UPDATE_WEAPONS`.
    EquipMonster {
        /// The agent.
        agent: u32,
        /// Two words.
        words: [u32; 2],
    },
    /// `110 GAME_SMSG_UPDATE_AGENT_VISUAL_EQUIPMENT`.
    EquipPlayer {
        /// The agent.
        agent: u32,
        /// Nine slots.
        slots: [u32; EQUIP_PLAYER_SLOTS],
    },
    /// `111` (`EquipUpdate`).
    EquipUpdate {
        /// The agent.
        agent: u32,
        /// Two words.
        words: [u32; 2],
    },
    /// `154 GAME_SMSG_AGENT_UPDATE_SCALE`.
    MonsterScale {
        /// The agent.
        agent: u32,
        /// The scale word.
        scale: u32,
    },
    /// `166 GAME_SMSG_AGENT_UPDATE_PROFESSION`.
    Professions {
        /// The agent.
        agent: u32,
        /// Primary.
        primary: u8,
        /// Secondary.
        secondary: u8,
    },
    /// `183 GAME_SMSG_PLAYER_UPDATE_PROFESSION`: the profession manager's record (the skills and
    /// templates side), apart from `166`'s agent-view bytes.
    CharProfessions {
        /// The agent.
        agent: u32,
        /// Primary.
        primary: u8,
        /// Secondary.
        secondary: u8,
        /// The profession record's flag (`!= 0`).
        flags: u8,
    },
    /// `190` (`ReloadComposite`).
    ReloadComposite {
        /// The agent.
        agent: u32,
    },
}

impl AgentEvent {
    /// The agent-relevant half of a typed message; `None` for the rest.
    #[must_use]
    #[allow(clippy::too_many_lines)] // one arm per message, flat on purpose
    pub fn from_message(message: &GameMessage) -> Option<Self> {
        use GameMessage as M;
        Some(match message {
            M::InstanceClock { age_ms } => Self::Connect {
                instance_ms: *age_ms,
            },
            M::ClockAdvance { delta_ms } => Self::Advance {
                delta_ms: *delta_ms,
            },
            M::AgentCreate(c) => Self::Create(Spawn::from_create(c)),
            M::AgentDestroy { agent } => Self::Destroy { agent: agent.0 },
            M::AgentDirection {
                agent,
                direction,
                facing,
            } => Self::UpdateDirection {
                agent: agent.0,
                direction: [direction.x, direction.y],
                facing: u32::from(*facing),
            },
            M::AgentFlags { agent, flags } => Self::UpdateFlags {
                agent: agent.0,
                flags: u32::from(*flags),
            },
            M::AgentMaxSpeed { agent, max_speed } => Self::UpdateMaxSpeed {
                agent: agent.0,
                max_speed: *max_speed,
            },
            M::AgentMoveAbort { agent } => Self::UpdateMoveAbort { agent: agent.0 },
            M::AgentMovePath {
                agent,
                destination,
                plane,
                current_plane,
            } => Self::UpdateMovePath {
                agent: agent.0,
                dest: MapPoint::at(*destination, *plane),
                plane: u32::from(*current_plane),
            },
            M::AgentMoveTarget {
                agent,
                target,
                plane,
                current_plane,
                move_target,
            } => Self::UpdateMoveTarget {
                agent: agent.0,
                dest: MapPoint::at(*target, *plane),
                plane: u32::from(*current_plane),
                move_target: *move_target,
            },
            M::AgentMoveType {
                agent,
                move_speed,
                facing,
            } => Self::UpdateMoveType {
                agent: agent.0,
                move_speed: *move_speed,
                facing: u32::from(*facing),
            },
            M::AgentPoint {
                agent,
                point,
                plane,
            } => Self::UpdatePoint {
                agent: agent.0,
                point: MapPoint::at(*point, *plane),
            },
            M::AgentRotateAbort { agent } => Self::UpdateRotateAbort { agent: agent.0 },
            M::AgentRotation { agent, angle, rate } => Self::UpdateRotation {
                agent: agent.0,
                target_angle: *angle,
                rate: *rate,
            },
            M::AgentTeamToken { agent, token } => Self::UpdateTeamToken {
                agent: agent.0,
                token: *token,
            },
            M::AgentBlank { agent } => Self::Blank { agent: agent.0 },
            M::MonsterClass(m) => Self::MonsterClass {
                npc_id: m.npc_id,
                words: m.words,
                bytes: m.bytes,
            },
            M::MonsterComposite(c) => Self::MonsterModel {
                npc_id: c.npc_id,
                len: c.len,
                file_ids: c.file_ids,
            },
            M::PlayerClass(p) => Self::PlayerAppearance {
                agent: p.agent.0,
                appearance: p.appearance,
            },
            M::EquipInitMonster { agent, words } => Self::EquipMonster {
                agent: agent.0,
                words: *words,
            },
            M::EquipInitPlayer { agent, slots } => Self::EquipPlayer {
                agent: agent.0,
                slots: *slots,
            },
            M::EquipUpdate { agent, words } => Self::EquipUpdate {
                agent: agent.0,
                words: *words,
            },
            M::MonsterScale { agent, scale } => Self::MonsterScale {
                agent: agent.0,
                scale: *scale,
            },
            M::Professions {
                agent,
                primary,
                secondary,
            } => Self::Professions {
                agent: agent.0,
                primary: *primary,
                secondary: *secondary,
            },
            M::CharProfessions {
                agent,
                primary,
                secondary,
                flags,
            } => Self::CharProfessions {
                agent: agent.0,
                primary: *primary,
                secondary: *secondary,
                flags: *flags,
            },
            M::ReloadPlayerComposite { agent } => Self::ReloadComposite { agent: agent.0 },
            _ => return None,
        })
    }

    /// The wire opcode this event stands for.
    #[must_use]
    pub const fn opcode(&self) -> u16 {
        self.stoc().code()
    }

    /// The named `StoC` opcode this event stands for.
    #[must_use]
    pub const fn stoc(&self) -> StocOpcode {
        use StocOpcode as S;
        match self {
            Self::Advance { .. } => S::Advance,
            Self::Connect { .. } => S::Connect,
            Self::Create(_) => S::Create,
            Self::Destroy { .. } => S::Destroy,
            Self::UpdateDirection { .. } => S::UpdateDirection,
            Self::UpdateFlags { .. } => S::UpdateFlags,
            Self::UpdateMaxSpeed { .. } => S::UpdateMaxSpeed,
            Self::UpdateMoveAbort { .. } => S::UpdateMoveAbort,
            Self::UpdateMovePath { .. } => S::UpdateMovePath,
            Self::UpdateMoveTarget { .. } => S::UpdateMoveTarget,
            Self::UpdateMoveType { .. } => S::UpdateMoveType,
            Self::UpdatePoint { .. } => S::UpdatePoint,
            Self::UpdateRotateAbort { .. } => S::UpdateRotateAbort,
            Self::UpdateRotation { .. } => S::UpdateRotation,
            Self::UpdateTeamToken { .. } => S::UpdateTeamToken,
            Self::Blank { .. } => S::BlankAgent,
            Self::MonsterClass { .. } => S::ClassMonster,
            Self::MonsterModel { .. } => S::ClassMonsterComposite,
            Self::PlayerAppearance { .. } => S::ClassPlayer,
            Self::EquipMonster { .. } => S::EquipInitMonster,
            Self::EquipPlayer { .. } => S::EquipInitPlayer,
            Self::EquipUpdate { .. } => S::EquipUpdate,
            Self::MonsterScale { .. } => S::MonsterUniqueAdj,
            Self::Professions { .. } => S::NotifyProfessions,
            Self::CharProfessions { .. } => S::Professions,
            Self::ReloadComposite { .. } => S::ReloadPlayerComposite,
        }
    }
}

#[cfg(test)]
mod tests {
    use eden_network::game::connect::GameConnectHeader;
    use eden_network::game::mock::MockScript;
    use eden_network::game::replay::Loopback;
    use eden_network::game::session::GameSessionConfig;
    use eden_network::game::typed::{AgentId, GameMessage};

    use super::{AgentEvent, MapPoint};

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

    /// Every typed agent message maps, the opcode survives the mapping, and
    /// the load's agents arrive as `Create` then move as `UpdateMovePath`.
    #[test]
    fn the_mock_instance_maps_to_agent_events() {
        let mut lb = Loopback::new(session_config(), MockScript::default()).expect("a known build");
        lb.connect().expect("load");
        lb.tick(100).expect("tick");
        let messages = lb.take_messages();
        let events: Vec<AgentEvent> = messages
            .iter()
            .filter_map(AgentEvent::from_message)
            .collect();
        let creates: Vec<u32> = events
            .iter()
            .filter_map(|e| match e {
                AgentEvent::Create(s) => Some(s.agent),
                _ => None,
            })
            .collect();
        assert_eq!(creates, [11, 101, 102]);
        assert!(
            events
                .iter()
                .any(|e| matches!(e, AgentEvent::MonsterModel { len: 2, .. }))
        );
        assert!(
            events
                .iter()
                .any(|e| matches!(e, AgentEvent::UpdateMovePath { agent: 101, .. }))
        );
        for (message, event) in messages
            .iter()
            .filter_map(|m| AgentEvent::from_message(m).map(|e| (m, e)))
        {
            let wire = message.to_wire().expect("encodes");
            assert_eq!(u16::from_le_bytes([wire[0], wire[1]]), event.opcode());
        }
    }

    /// `32`'s f11 (team token), f12 (team radius) and f16 (path-around count)
    /// reach the spawn, and `47` maps to `UpdateTeamToken`.
    #[test]
    fn a_create_carries_its_team_and_sidestep_fields() {
        /// Byte offsets on the 99-byte wire (the radius at 39, then f11, f12
        /// … f16).
        const TEAM_TOKEN_AT: usize = 43;
        const TEAM_RADIUS_AT: usize = 47;
        const PATH_AROUND_AT: usize = 63;
        /// "play" as a team token, a radius and a count.
        const TOKEN: u32 = 0x706c_6179;
        const TEAM_RADIUS: f32 = 12.0;
        const COUNT: u32 = 3;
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
        let Some(AgentEvent::Create(spawn)) = AgentEvent::from_message(&typed) else {
            panic!("not a create");
        };
        assert_eq!(
            (spawn.team_token, spawn.team_radius, spawn.path_around_count),
            (TOKEN, TEAM_RADIUS, COUNT)
        );
        let token = AgentEvent::from_message(&GameMessage::AgentTeamToken {
            agent: AgentId(4),
            token: TOKEN,
        });
        assert_eq!(
            token,
            Some(AgentEvent::UpdateTeamToken {
                agent: 4,
                token: TOKEN
            })
        );
        assert_eq!(
            token.map(|e| e.stoc()),
            Some(eden_network::game::StocOpcode::UpdateTeamToken)
        );
    }

    /// `41`'s field 2 is the destination's plane and field 3 the current one.
    #[test]
    fn a_move_path_puts_each_plane_where_world_reads_it() {
        let event = AgentEvent::from_message(&GameMessage::AgentMovePath {
            agent: AgentId(4),
            destination: eden_network::game::typed::Coord { x: 1.0, y: 2.0 },
            plane: 7,
            current_plane: 3,
        });
        assert_eq!(
            event,
            Some(AgentEvent::UpdateMovePath {
                agent: 4,
                dest: MapPoint {
                    x: 1.0,
                    y: 2.0,
                    plane: 7
                },
                plane: 3,
            })
        );
        assert_eq!(AgentEvent::from_message(&GameMessage::EnterWorld), None);
    }

    /// `166` and `183` stay two events (two records), and each one
    /// decodes back from its own wire opcode.
    #[test]
    fn the_two_profession_messages_round_trip_apart() {
        let messages = [
            GameMessage::Professions {
                agent: AgentId(4),
                primary: 3,
                secondary: 7,
            },
            GameMessage::CharProfessions {
                agent: AgentId(4),
                primary: 5,
                secondary: 6,
                flags: 1,
            },
        ];
        let expected = [
            AgentEvent::Professions {
                agent: 4,
                primary: 3,
                secondary: 7,
            },
            AgentEvent::CharProfessions {
                agent: 4,
                primary: 5,
                secondary: 6,
                flags: 1,
            },
        ];
        for (message, expected) in messages.iter().zip(expected) {
            let wire = message.to_wire().expect("encodes");
            assert_eq!(u16::from_le_bytes([wire[0], wire[1]]), expected.opcode());
            let mut cursor = eden_core::Cursor::new(&wire);
            let decoded = eden_network::game::decode::decode(&mut cursor).expect("decodes");
            let typed = GameMessage::from_message(&decoded).expect("types");
            assert_eq!(AgentEvent::from_message(&typed), Some(expected));
        }
        assert_eq!(
            expected.map(|e| e.stoc()),
            [
                eden_network::game::StocOpcode::NotifyProfessions,
                eden_network::game::StocOpcode::Professions
            ]
        );
    }
}
