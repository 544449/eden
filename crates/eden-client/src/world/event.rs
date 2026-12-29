//! The world model's input: one [`WorldEvent`] per game-server message that
//! creates, removes, moves or turns an agent.
//!
//! **Neutral on purpose.** This crate has no `eden-network` edge, so it cannot name
//! the decoded `Message`. Every payload here is a plain `Copy` value the
//! composition root fills field for field from the decoded message. Field
//! meanings are the client's own.

use std::fmt;

use eden_pathing::MapPoint;

/// An agent's id: the create message's field 0, and the first field of
/// every per-agent update.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AgentId(pub u32);

impl fmt::Display for AgentId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// The create message's agent-type field.
///
/// Def 1 is a living agent, 2 and 3 are gadgets, 4 is an item.
/// **Recorded, never gated on**: another value is kept as [`AgentKind::Other`]
/// and the agent moves like any other.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AgentKind {
    /// [`DEF_LIVING`]: a living agent — player, NPC, hero, pet.
    Living,
    /// [`DEF_GADGETS`]: a gadget (chest, signpost, …), with the def it was
    /// sent as — the contact reach compares defs.
    Gadget(u32),
    /// [`DEF_ITEM`]: an item on the ground.
    Item,
    /// Any other value, as sent.
    Other(u32),
}

/// The living agents' def.
pub const DEF_LIVING: u32 = 1;
/// The two gadget defs.
pub const DEF_GADGETS: [u32; 2] = [2, 3];
/// The ground items' def.
pub const DEF_ITEM: u32 = 4;

impl AgentKind {
    /// The wire value's meaning.
    #[must_use]
    pub const fn from_wire(value: u32) -> Self {
        match value {
            DEF_LIVING => Self::Living,
            v if v == DEF_GADGETS[0] || v == DEF_GADGETS[1] => Self::Gadget(v),
            DEF_ITEM => Self::Item,
            other => Self::Other(other),
        }
    }

    /// The wire value back: the agent def the contact reach compares.
    #[must_use]
    pub const fn to_wire(self) -> u32 {
        match self {
            Self::Living => DEF_LIVING,
            Self::Item => DEF_ITEM,
            Self::Gadget(value) | Self::Other(value) => value,
        }
    }
}

/// `32 Create`: the new agent's movement state.
///
/// An agent created mid-move arrives with its leg — velocity, stop time, leg
/// end and destination — and carries on walking it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spawn {
    /// Field 0.
    pub agent: AgentId,
    /// Field 1: the **type-tagged** model id — `0x2000_0000 | npc` for NPCs,
    /// `0x3000_0000 | id` for players. Raw; resolving it is
    /// `agent_model`'s.
    pub model_id: u32,
    /// Field 2.
    pub kind: AgentKind,
    /// Field 3: the initial agent flags (bit `0x4` = persistent rotation).
    pub flags: u32,
    /// Fields 4–5.
    pub point: MapPoint,
    /// Field 6: facing.
    pub direction: [f32; 2],
    /// Field 7: the facing mode, how a new leg turns the agent (`1` = along it).
    pub facing: u32,
    /// Field 8: the max speed, units per second.
    pub max_speed: f32,
    /// Field 9: the move speed.
    pub move_speed: f32,
    /// Field 10 (`f32` bits): the bounding radius. Carried to the snapshot.
    /// Refused below [`Spawn::team_radius`].
    pub radius: f32,
    /// Field 11: the team token (`0` = none); the contact reach compares it.
    pub team_token: u32,
    /// Field 12 (`f32` bits): the team radius, the reach between teammates.
    pub team_radius: f32,
    /// Field 13: the movement stop time, server clock; `0` = standing.
    pub stop_movement: u32,
    /// Field 14: the rotation stop time, server clock; `0` = not turning.
    pub stop_rotation: u32,
    /// Field 15: the server ms `point` is valid at.
    pub time: u32,
    /// Field 16: the path-around count, the sidesteps the leg has taken. Read
    /// only when moving.
    pub path_around_count: u32,
    /// Field 17: the velocity, units per second. Read only when moving.
    pub velocity: [f32; 2],
    /// Fields 18–19: the destination. Read only when moving.
    pub target: MapPoint,
    /// Field 20: the move target agent id. Read only when moving.
    pub move_target: u32,
    /// Fields 21–22: where the current leg ends. A leg end
    /// other than the destination is a detour. Read only when moving.
    pub segment: MapPoint,
}

#[cfg(test)]
impl Spawn {
    /// A test's agent standing at `point`: facing east at the run speed
    /// `288`, radius `12`, no team, server time `1000`, not moving.
    pub(crate) fn standing(agent: AgentId, model_id: u32, point: MapPoint) -> Self {
        let nowhere = MapPoint::new(f32::INFINITY, f32::INFINITY, 0);
        Self {
            agent,
            model_id,
            kind: AgentKind::from_wire(1),
            flags: 0,
            point,
            direction: [1.0, 0.0],
            facing: 1,
            max_speed: 288.0,
            move_speed: 1.0,
            radius: 12.0,
            team_token: 0,
            team_radius: 0.0,
            stop_movement: 0,
            stop_rotation: 0,
            time: 1000,
            path_around_count: 0,
            velocity: [0.0, 0.0],
            target: nowhere,
            move_target: 0,
            segment: nowhere,
        }
    }
}

/// One game-server message, as the world model consumes it.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum WorldEvent {
    /// `31 Connect`: both clocks start at the instance's age.
    Connect {
        /// Instance age, ms.
        instance_ms: u32,
    },
    /// `30 Advance`: the server clock moves on.
    Advance {
        /// Milliseconds; non-negative as a signed int.
        delta_ms: u32,
    },
    /// `32 Create`.
    Create(Spawn),
    /// `33 Destroy`.
    Destroy {
        /// The agent.
        agent: AgentId,
    },
    /// `37 UpdateDirection`: facing from `direction` and a
    /// facing mode, as a new leg would turn it.
    UpdateDirection {
        /// The agent.
        agent: AgentId,
        /// Field 1.
        direction: [f32; 2],
        /// Field 2, the facing mode (`1` = along `direction`).
        facing: u32,
    },
    /// `38 UpdateFlags`.
    UpdateFlags {
        /// The agent.
        agent: AgentId,
        /// Field 1.
        flags: u32,
    },
    /// `39 UpdateMaxSpeed`.
    UpdateMaxSpeed {
        /// The agent.
        agent: AgentId,
        /// Units per second, non-negative.
        max_speed: f32,
    },
    /// `40 UpdateMoveAbort`: stop where you are.
    UpdateMoveAbort {
        /// The agent.
        agent: AgentId,
    },
    /// `41 UpdateMovePath`: walk to `dest`.
    UpdateMovePath {
        /// The agent.
        agent: AgentId,
        /// Fields 1–2, inside the world rect.
        dest: MapPoint,
        /// Field 3: the plane the agent is on now (written to its point).
        plane: u32,
    },
    /// `42 UpdateMoveTarget`: walk to `dest`, toward an agent.
    UpdateMoveTarget {
        /// The agent.
        agent: AgentId,
        /// Fields 1–2, inside the world rect.
        dest: MapPoint,
        /// Field 3: the plane the agent is on now.
        plane: u32,
        /// Field 4: the move target agent id.
        move_target: u32,
    },
    /// `43 UpdateMoveType`: speed factor and facing mode for
    /// the next leg.
    UpdateMoveType {
        /// The agent.
        agent: AgentId,
        /// Field 1, in `[0.01, 1.0]`.
        move_speed: f32,
        /// Field 2, below 16.
        facing: u32,
    },
    /// `44 UpdatePoint`: placed at `point`.
    UpdatePoint {
        /// The agent.
        agent: AgentId,
        /// Fields 1–2, inside the world rect.
        point: MapPoint,
    },
    /// `45 UpdateRotateAbort`: stop turning.
    UpdateRotateAbort {
        /// The agent.
        agent: AgentId,
    },
    /// `46 UpdateRotation`: turn toward `target_angle`.
    UpdateRotation {
        /// The agent.
        agent: AgentId,
        /// Radians in `[-π, π]`, or `±INFINITY` to spin.
        target_angle: f32,
        /// Radians per second.
        rate: f32,
    },
    /// `47 UpdateTeamToken`: the team token of both copies;
    /// no radius changes and no body event runs.
    UpdateTeamToken {
        /// The agent.
        agent: AgentId,
        /// Field 1, the team token.
        token: u32,
    },
}

impl WorldEvent {
    /// The event's short name, for counters and errors.
    #[must_use]
    pub const fn name(&self) -> &'static str {
        match self {
            Self::Connect { .. } => "Connect",
            Self::Advance { .. } => "Advance",
            Self::Create(_) => "Create",
            Self::Destroy { .. } => "Destroy",
            Self::UpdateDirection { .. } => "UpdateDirection",
            Self::UpdateFlags { .. } => "UpdateFlags",
            Self::UpdateMaxSpeed { .. } => "UpdateMaxSpeed",
            Self::UpdateMoveAbort { .. } => "UpdateMoveAbort",
            Self::UpdateMovePath { .. } => "UpdateMovePath",
            Self::UpdateMoveTarget { .. } => "UpdateMoveTarget",
            Self::UpdateMoveType { .. } => "UpdateMoveType",
            Self::UpdatePoint { .. } => "UpdatePoint",
            Self::UpdateRotateAbort { .. } => "UpdateRotateAbort",
            Self::UpdateRotation { .. } => "UpdateRotation",
            Self::UpdateTeamToken { .. } => "UpdateTeamToken",
        }
    }

    /// The wire opcode this event stands for.
    #[must_use]
    pub const fn opcode(&self) -> u16 {
        match self {
            Self::Advance { .. } => 30,
            Self::Connect { .. } => 31,
            Self::Create(_) => 32,
            Self::Destroy { .. } => 33,
            Self::UpdateDirection { .. } => 37,
            Self::UpdateFlags { .. } => 38,
            Self::UpdateMaxSpeed { .. } => 39,
            Self::UpdateMoveAbort { .. } => 40,
            Self::UpdateMovePath { .. } => 41,
            Self::UpdateMoveTarget { .. } => 42,
            Self::UpdateMoveType { .. } => 43,
            Self::UpdatePoint { .. } => 44,
            Self::UpdateRotateAbort { .. } => 45,
            Self::UpdateRotation { .. } => 46,
            Self::UpdateTeamToken { .. } => 47,
        }
    }

    /// The agent the event is about, if it is a per-agent message.
    #[must_use]
    pub const fn agent(&self) -> Option<AgentId> {
        match self {
            Self::Connect { .. } | Self::Advance { .. } => None,
            Self::Create(spawn) => Some(spawn.agent),
            Self::Destroy { agent }
            | Self::UpdateDirection { agent, .. }
            | Self::UpdateFlags { agent, .. }
            | Self::UpdateMaxSpeed { agent, .. }
            | Self::UpdateMoveAbort { agent }
            | Self::UpdateMovePath { agent, .. }
            | Self::UpdateMoveTarget { agent, .. }
            | Self::UpdateMoveType { agent, .. }
            | Self::UpdatePoint { agent, .. }
            | Self::UpdateRotateAbort { agent }
            | Self::UpdateRotation { agent, .. }
            | Self::UpdateTeamToken { agent, .. } => Some(*agent),
        }
    }
}
