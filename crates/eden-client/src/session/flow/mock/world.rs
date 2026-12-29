//! A populated world for [`super::MockGameScript::world`]: what the offline
//! demo's game server says after the map, so the session's world has agents
//! to draw.
//!
//! The script mirrors `eden_network::game::mock::MockScript::default` (the
//! scripted server `eden-link`'s tests load against), which this crate may
//! not name: the same agent ids, the same tagged model ids, the
//! same NPC model files. [`mock_world_kinds`] is what a live link's kinds
//! feed (`eden_link::kinds::KindEvent`) gives for those tags — the
//! composition root inserts them into the viewer's `AgentKinds` exactly as it
//! would the live records.
//!
//! **One leg each, then standing.** The world is handed out once, at connect,
//! so each NPC is given one walk. With `MockGame::with_server_clock` (the
//! offline demo's) the `30 Advance` ticks carry it to its end; without, the
//! view clock stops it 3.25 s in (`world::tracker`'s stall ramp). A timed
//! patrol needs a scripted mock.

use eden_pathing::MapPoint;

use crate::agent_model::AgentKind as ModelKind;
use crate::ui_creation::prof;
use crate::world::{AgentId, AgentKind, Spawn, WorldEvent};

/// `32`'s model tag for an NPC (`eden_network::game::typed::MODEL_TAG_NPC`,
/// mirrored: this crate cannot name it).
const MODEL_TAG_NPC: u32 = 0x2000_0000;

/// `32`'s model tag for a player (`MODEL_TAG_PLAYER`, mirrored).
const MODEL_TAG_PLAYER: u32 = 0x3000_0000;

/// The player's player-table slot, the id in its tag.
const PLAYER_SLOT: u32 = 1;

/// The player's agent id.
pub const MOCK_PLAYER_AGENT: AgentId = AgentId(11);

/// The player's player id (its `89` record's slot).
pub const MOCK_PLAYER_ID: u32 = PLAYER_SLOT;

/// The player's tagged model id (`32`'s, and the `89` a live server sends
/// for it; the mock link sends no `89`, so the composition root registers
/// the player under it).
pub const MOCK_PLAYER_MODEL_ID: u32 = MODEL_TAG_PLAYER | PLAYER_SLOT;

/// The player's professions, Warrior / Monk: the drawn player's (the demo
/// roster's first card, `eden_ui::demo`'s Alpha, and `EDEN_AGENTS`'
/// `PREGAME_APPEARANCE_WORD`, both profession 1 in appearance bits 20..23),
/// and `MockCharacter::plain`'s word and secondary.
pub const MOCK_PLAYER_PROFESSIONS: (u8, u8) = (prof::WARRIOR, prof::MONK);

/// The mock party's id.
pub const MOCK_PARTY: u16 = 1;

/// The mock party's heroes, in party order: agent id, `EHero`, primary,
/// secondary. The agent ids are invented. The party the composition root feeds
/// carries them (`450 HeroAdd`), and [`mock_world`] stands them behind the
/// player.
pub const MOCK_HEROES: [(u32, u8, u8, u8); 7] = [
    (201, 4, 4, 5),
    (202, 14, 4, 9),
    (203, 21, 4, 8),
    (204, 1, 5, 6),
    (205, 24, 5, 8),
    (206, 7, 3, 5),
    (207, 25, 8, 9),
];

/// Each [`MOCK_HEROES`] row's NPC class, in the same order: NPC id, `86`'s
/// model file (the skeleton) and `87 NPC_UPDATE_MODEL`'s one part.
/// **Archive-specific** file ids.
const MOCK_HERO_MODELS: [(u32, u32, u32); 7] = [
    (0x11a0, 16_203, 245_025),
    (0x07c1, 16_203, 244_678),
    (0x176c, 15_719, 312_383),
    (0x117d, 16_377, 244_952),
    (0x1781, 312_411, 312_416),
    (0x11b3, 16_202, 245_066),
    (0x1789, 161_906, 312_435),
];

/// Where the heroes stand: this far behind the player along `y`, spread
/// along `x` (Eden's; the server places them).
const HERO_ROW_BEHIND: f32 = -150.0;
const HERO_SPACING: f32 = 60.0;

/// The NPCs: agent id, NPC id, model `.dat` file (single-file models whose
/// skeletons play idle, walk and run — `agent_model::synthetic::
/// DEFAULT_NPC_MODELS`' first two; **archive-specific** baseIds), and their
/// offset from the spawn along `x`.
const NPCS: [(u32, u32, u32, f32); 2] =
    [(101, 0x101, 270_415, 300.0), (102, 0x102, 270_677, -300.0)];

/// How far each NPC walks, along `y`, world units.
const LEG: f32 = 576.0;

/// The instance age `31 Connect` seeds, ms.
const INSTANCE_AGE_MS: u32 = 494_312;

/// The base run speed, units per second (`288`).
const RUN_SPEED: f32 = 288.0;

/// The facing mode "along the leg".
const FACING_ALONG: u32 = 1;

/// The player's team token (`32` field 11). Invented: the NPCs carry another,
/// so the client's relation lookup reads them as foes (relation 3) and the
/// targeting actions cycle them.
const TEAM_PLAYER: u32 = 1;
/// The NPCs' team token. Invented.
const TEAM_FOES: u32 = 2;

/// `32`'s initial flags: `0x4` persistent rotation (the player's).
const FLAG_PERSISTENT_ROTATION: u32 = 0x4;

/// The world messages after the map: the clock, the player, the heroes
/// (standing; not in `eden_network`'s mock script), the NPCs, then one walk
/// per NPC.
#[must_use]
pub fn mock_world(spawn: [f32; 2]) -> Vec<WorldEvent> {
    let [x, y] = spawn;
    let mut events = vec![
        WorldEvent::Connect {
            instance_ms: INSTANCE_AGE_MS,
        },
        WorldEvent::Create(Spawn {
            team_token: TEAM_PLAYER,
            ..standing(
                MOCK_PLAYER_AGENT,
                MOCK_PLAYER_MODEL_ID,
                FLAG_PERSISTENT_ROTATION,
                MapPoint::new(x, y, 0),
            )
        }),
    ];
    for (i, ((agent, ..), (npc, ..))) in MOCK_HEROES.iter().zip(MOCK_HERO_MODELS).enumerate() {
        let [dx, dy] = hero_offset(i);
        events.push(WorldEvent::Create(Spawn {
            team_token: TEAM_PLAYER,
            ..standing(
                AgentId(*agent),
                MODEL_TAG_NPC | npc,
                0,
                MapPoint::new(x + dx, y + dy, 0),
            )
        }));
    }
    for (agent, npc, _, dx) in NPCS {
        events.push(WorldEvent::Create(Spawn {
            team_token: TEAM_FOES,
            ..standing(
                AgentId(agent),
                MODEL_TAG_NPC | npc,
                0,
                MapPoint::new(x + dx, y, 0),
            )
        }));
    }
    for (agent, _, _, dx) in NPCS {
        events.push(WorldEvent::UpdateMovePath {
            agent: AgentId(agent),
            dest: MapPoint::new(x + dx, y + LEG, 0),
            plane: 0,
        });
    }
    events
}

/// What [`mock_world`]'s tagged model ids draw as: the player as
/// `player_appearance` (no worn items — they come from the item stream), each
/// NPC as its model file.
#[must_use]
pub fn mock_world_kinds(player_appearance: u32) -> Vec<(u32, ModelKind)> {
    let mut kinds = vec![(
        MOCK_PLAYER_MODEL_ID,
        ModelKind::Player {
            appearance: player_appearance,
            worn: Vec::new(),
        },
    )];
    kinds.extend(
        NPCS.map(|(_, npc, model_file_id, _)| {
            (MODEL_TAG_NPC | npc, ModelKind::Npc { model_file_id })
        }),
    );
    kinds.extend(MOCK_HERO_MODELS.map(|(npc, skeleton_file_id, part)| {
        (
            MODEL_TAG_NPC | npc,
            ModelKind::CompositeNpc {
                skeleton_file_id,
                parts: vec![part],
            },
        )
    }));
    kinds
}

/// Where the `index`th mock hero stands from the player: a row behind it.
fn hero_offset(index: usize) -> [f32; 2] {
    #[allow(clippy::cast_precision_loss, reason = "seven heroes")]
    let dx = (index as f32 - 3.0) * HERO_SPACING;
    [dx, HERO_ROW_BEHIND]
}

/// The mock heroes as [`mock_world`] stands them: agent id, what it draws as
/// and its offset from the player. For a world that is not the session's
/// (the viewer's `EDEN_AGENTS` set), so the party's bars still name agents
/// that are there to select.
#[must_use]
pub fn mock_hero_stands() -> Vec<(AgentId, ModelKind, [f32; 2])> {
    MOCK_HEROES
        .iter()
        .enumerate()
        .filter_map(|(i, &(agent, ..))| {
            Some((AgentId(agent), mock_hero_kind(agent)?, hero_offset(i)))
        })
        .collect()
}

/// What mock hero `agent` draws as (its `MOCK_HERO_MODELS` class), for a
/// picture that has no world; `None` for any other agent.
#[must_use]
pub fn mock_hero_kind(agent: u32) -> Option<ModelKind> {
    let at = MOCK_HEROES.iter().position(|h| h.0 == agent)?;
    let &(_, skeleton_file_id, part) = MOCK_HERO_MODELS.get(at)?;
    Some(ModelKind::CompositeNpc {
        skeleton_file_id,
        parts: vec![part],
    })
}

/// A living agent at rest at `point`, facing `+y`.
fn standing(agent: AgentId, model_id: u32, flags: u32, point: MapPoint) -> Spawn {
    let nowhere = MapPoint::new(f32::INFINITY, f32::INFINITY, 0);
    Spawn {
        agent,
        model_id,
        kind: AgentKind::Living,
        flags,
        point,
        direction: [0.0, 1.0],
        facing: FACING_ALONG,
        max_speed: RUN_SPEED,
        move_speed: 1.0,
        radius: 20.0,
        team_token: 0,
        team_radius: 0.0,
        stop_movement: 0,
        stop_rotation: 0,
        time: INSTANCE_AGE_MS,
        path_around_count: 0,
        velocity: [0.0, 0.0],
        target: nowhere,
        move_target: 0,
        segment: nowhere,
    }
}

#[cfg(test)]
mod tests {
    use super::{MOCK_PLAYER_AGENT, mock_world, mock_world_kinds};
    use crate::agent_model::{AgentKinds, frames_from};
    use crate::world::{Replica, World, WorldEvent};
    use eden_pathing::MapPoint;

    /// Catches a mock world the viewer cannot draw: every created agent's
    /// tagged model id has a kind (so `frames_from` skips none), and the world
    /// takes every event.
    #[test]
    fn every_mock_agent_has_a_kind_and_the_world_takes_the_script() {
        let events = mock_world([100.0, 200.0]);
        let mut table = AgentKinds::default();
        for (model_id, kind) in mock_world_kinds(0x0040_0000) {
            table.insert(model_id, kind);
        }
        let created: Vec<(u32, u32)> = events
            .iter()
            .filter_map(|e| match e {
                WorldEvent::Create(spawn) => Some((spawn.agent.0, spawn.model_id)),
                _ => None,
            })
            .collect();
        assert_eq!(created.len(), 10);
        assert_eq!(created[0].0, MOCK_PLAYER_AGENT.0);
        for (agent, model_id) in created {
            assert!(table.get(model_id).is_some(), "agent {agent} has no kind");
        }
        let mut world = World::new(Replica::View);
        for event in events {
            world
                .apply(event)
                .expect("the world takes the mock's events");
        }
        let flat = |_: MapPoint| Some(0.0);
        let snapshot = world.snapshot(&flat);
        assert_eq!(snapshot.agents.len(), 10);
        let (frames, skipped) = frames_from(&snapshot, &table);
        assert_eq!((frames.len(), skipped), (10, 0), "every agent drawable");
    }
}
