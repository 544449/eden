//! An aura (or any ghost) linked on an agent, as the world runs it: where it
//! links, where it stands each frame (the ghost's position update), how its
//! agent is placed and posed. One code path for the world's agents
//! (`Live::aura`, `Live::follow_ghosts`, the step's placement, the pose pass)
//! and the UI dolls' costume auras (`crate::ui_viewport_scene::doll_motion`).

use eden_client::agent_model::AgentScene;
use eden_client::agent_model::ghost::{Ghost, LinkFrame};
use eden_client::agent_model::model::AgentPose;

use super::{PoseJob, aura_table};

/// The aura table's model file for `aura` (the exe's aura table); `None` without
/// the table or the row.
pub fn aura_file(aura: u32) -> Option<u32> {
    aura_table()?.file(aura, false)
}

/// Where an aura links on `agent`: its model's preferred
/// link point when the agent has it, else
/// [`eden_client::agent_model::cast::AURA_FALLBACK_POINT`]; with that point's
/// position now (`None` when the agent has neither).
pub fn aura_point(
    world: &AgentScene,
    agent: u32,
    preferred: Option<u32>,
) -> (u32, Option<[f32; 3]>) {
    use eden_client::agent_model::cast::AURA_FALLBACK_POINT;
    match preferred.and_then(|p| Some((p, world.point(agent, p)?))) {
        Some((p, at)) => (p, Some(at)),
        None => (AURA_FALLBACK_POINT, world.point(agent, AURA_FALLBACK_POINT)),
    }
}

/// The ghost's position update for a ghost following `agent`: at `point`, drawn
/// as a linked child is drawn (`link::child_frame`, by the ghost model's
/// skeleton class flags `flags`); with no point, at the agent's feet. `None`
/// while the agent is not placed.
pub fn ghost_locate(
    world: &AgentScene,
    agent: u32,
    point: Option<u32>,
    flags: u32,
) -> Option<([f32; 3], Option<LinkFrame>)> {
    use eden_client::agent_model::link::child_frame;
    match point {
        Some(point) => {
            let rows = world.point_frame(agent, point)?;
            let (parent, _) = world.placement(agent)?;
            let rows = child_frame(flags, rows, &parent);
            Some(([rows[0][3], rows[1][3], rows[2][3]], Some(rows)))
        }
        None => world.placement(agent).map(|(p, _)| (p.position, None)),
    }
}

/// Ghost agent `id` placed for the frame from `ghost`: posed at its link
/// frame, or a standing one at its own position, and at its own tick (its
/// emitters and material too, carried while it follows an agent), and
/// one linked at a point spawns its shape-2 emitters on that agent's model.
/// A standing ghost left unplaced would run on the scene's looping clip: a
/// one-play flash kept alive by its particles' tail would show again.
pub fn place_ghost(world: &mut AgentScene, id: u32, ghost: &Ghost) {
    use eden_client::agent_model::ghost::ghost_frame;
    let frame = ghost
        .link_frame()
        .unwrap_or_else(|| ghost_frame(ghost.position, ghost.turned()));
    let placed = Some((frame, ghost.tick()));
    world.set_placed(id, placed, ghost.following().is_some());
    let parent = ghost
        .following()
        .and_then(|(agent, point)| point.map(|_| agent));
    world.set_vertex_parent(id, parent);
}

/// Ghost agent `id`'s pose: at its own sequence clock, under its link frame
/// when it has one.
pub fn ghost_pose(world: &AgentScene, id: u32, ghost: &Ghost) -> Option<AgentPose> {
    PoseJob::ghost(ghost).pose(world, id)
}

#[cfg(test)]
mod tests {
    use eden_client::agent_model::ghost::{DURATION_FOREVER, DURATION_SEQUENCE, GhostList};
    use eden_client::agent_model::{AgentFrame, AgentKind, AgentLoader, AgentScene, Placement};

    /// A retail effect model with a sequence and particle clouds (a wading
    /// effect), standing in for any standing ghost.
    const EFFECT: u32 = 42_631;
    /// One frame at 60 fps.
    const DT: f32 = 1.0 / 60.0;
    /// The particles' tail given when destruction starts: the ghost outlives
    /// its sequence by this long.
    const TAIL_SECONDS: f32 = 1.0;
    /// The scene's agent id for the ghost.
    const GHOST_AGENT: u32 = 0xF000_0001;

    fn loader() -> Option<AgentLoader> {
        let Some(path) = std::env::var_os("EDEN_GAME_DAT") else {
            assert!(
                std::env::var("EDEN_REQUIRE_GAME_DAT").as_deref() != Ok("1"),
                "EDEN_REQUIRE_GAME_DAT=1 and EDEN_GAME_DAT is not set"
            );
            println!("SKIPPED -- NOT A PASS: EDEN_GAME_DAT is unset");
            return None;
        };
        Some(
            AgentLoader::open_legacy_archive(std::path::Path::new(&path))
                .expect("the archive opens"),
        )
    }

    fn ghost_frame_row() -> AgentFrame {
        AgentFrame {
            agent_id: GHOST_AGENT,
            kind: AgentKind::Npc {
                model_file_id: EFFECT,
            },
            placement: Placement {
                position: [0.0; 3],
                facing: [0.0, 1.0],
                scale: 1.0,
            },
            state: None,
            wield: eden_client::agent_model::sequences::DEFAULT_WIELD,
            cape: None,
        }
    }

    /// Runs a standing ghost `frames` frames as the agent view does (the list
    /// advances, the ghost is placed, the scene advances) and returns, per
    /// frame while it lives, the ghost's own tick and the tick the scene
    /// poses and animates its material and particles at.
    fn run(duration: f32, frames: usize) -> Option<Vec<(Option<i32>, Option<i32>)>> {
        let loader = loader()?;
        let model = loader
            .load(&AgentKind::Npc {
                model_file_id: EFFECT,
            })
            .expect("the effect loads");
        let skeleton = model.skeleton().expect("a skeleton");
        let length = model.sequence_seconds(0).expect("a sequence");
        let load = |key: &eden_client::agent_model::ModelKey| loader.load_key(key);
        let mut scene = AgentScene::default();
        let mut ghosts = GhostList::default();
        let id = ghosts.create(EFFECT, [0.0; 3], duration, skeleton.sequence(0), length);
        let mut ticks = Vec::new();
        for _ in 0..frames {
            let _ = ghosts.advance_with(DT, |_| TAIL_SECONDS);
            let Some(ghost) = ghosts.get(id) else {
                break;
            };
            scene.sync(load, &[ghost_frame_row()]);
            super::place_ghost(&mut scene, GHOST_AGENT, ghost);
            scene.advance(DT);
            ticks.push((ghost.tick(), scene.pose_tick(GHOST_AGENT)));
        }
        Some(ticks)
    }

    /// A one-play ghost kept alive past its sequence by its particles' tail
    /// (a hit's flash): the scene's clock is the ghost's every frame, so it
    /// holds at the end and never starts the clip over (the flash showed
    /// twice when the scene looped the model's first clip on its own).
    #[test]
    #[ignore = "requires the real Gw.dat (4.2 GB)"]
    fn a_one_play_ghost_kept_alive_by_its_tail_does_not_play_again() {
        let Some(ticks) = run(DURATION_SEQUENCE, 6000) else {
            return;
        };
        assert!(ticks.len() > 2, "the ghost lived: {}", ticks.len());
        let differ: Vec<usize> = (0..ticks.len())
            .filter(|&i| ticks[i].0 != ticks[i].1)
            .collect();
        assert!(
            differ.is_empty(),
            "frames where the scene's clock is not the ghost's: {differ:?}"
        );
        let scene: Vec<i32> = ticks.iter().filter_map(|t| t.1).collect();
        assert!(
            scene.windows(2).all(|w| w[1] >= w[0]),
            "the scene's clock went back: the clip started over"
        );
    }

    /// A standing ghost that loops (a hero flag) keeps looping on its own
    /// clock: the scene's clock is the ghost's and it starts over.
    #[test]
    #[ignore = "requires the real Gw.dat (4.2 GB)"]
    fn a_looping_standing_ghost_keeps_looping() {
        let Some(ticks) = run(DURATION_FOREVER, 600) else {
            return;
        };
        assert_eq!(ticks.len(), 600, "it stands");
        assert!(
            ticks.iter().all(|t| t.0 == t.1),
            "the scene's clock is the ghost's"
        );
        let scene: Vec<i32> = ticks.iter().filter_map(|t| t.1).collect();
        assert!(scene.windows(2).any(|w| w[1] < w[0]), "it loops");
    }
}
