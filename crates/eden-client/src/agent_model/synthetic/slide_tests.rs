//! The wall slide through the viewer's path (`walk/slide_tests.rs` drives a
//! bare `World`): the set's own step (the walk, the stand-in server's echo, the
//! server ticks), its snapshot, `frames_from` and the drawn facings
//! (`agent_view::Live::simulate`).

#![allow(clippy::expect_used, reason = "tests")]

use eden_pathing::navmesh::Navmesh;
use eden_pathing::{MapPoint, testing as builder};

use super::{AgentKind, HALF_LEG, SyntheticAgents};
use crate::agent_model::facing::DrawnFacings;
use crate::agent_model::frames_from;
use crate::walk::WalkKeys;

fn player() -> AgentKind {
    AgentKind::Player {
        appearance: 0x10_0000,
        worn: Vec::new(),
    }
}

/// W held facing east into a wall slanting away north-east (`x = 500 +
/// y/2`, `walk/slide_tests.rs`' map) from `(300, 100)`, `frames` frames of
/// `dt`: each frame's drawn point and drawn state.
fn push_east(dt: f32, frames: u32) -> Vec<([f32; 2], bool)> {
    let slanted = builder::map(vec![builder::plane(
        &[(0.0, 500.0, 0.0, 0.0, 1000.0, 1000.0)],
        &[],
    )]);
    let mut set = SyntheticAgents::on_navmesh(
        [300.0 + HALF_LEG, 100.0],
        &[player()],
        Navmesh::new(slanted),
    );
    let id = set.local_player().expect("a player");
    set.set_walk_keys(
        WalkKeys {
            forward: true,
            ..WalkKeys::default()
        },
        Some([1.0, 0.0]),
    );
    let mut facings = DrawnFacings::default();
    let mut out = Vec::new();
    // Drawn rows need a ground height.
    let flat = |_: MapPoint| Some(0.0_f32);
    for _ in 0..frames {
        set.step(dt);
        let snapshot = set.snapshot(&flat);
        let mut drawn = frames_from(&snapshot, set.kinds()).0;
        facings.ease(&snapshot, &mut drawn, dt);
        // Not drawn before the set's spawn.
        let (Some(frame), Some(row)) = (
            drawn.iter().find(|f| f.agent_id == id.0),
            snapshot.agent(id),
        ) else {
            continue;
        };
        let at = row.point;
        out.push(([at.x, at.y], frame.state.is_some()));
    }
    out
}

/// Pushed into the wall, the player slides north along it and every frame
/// of the slide plays a movement state — never the idle — at the viewer's
/// frame rates.
#[test]
fn the_viewers_slide_along_a_wall_keeps_walking() {
    for (dt, frames) in [
        (0.004, 1600),
        (0.007, 900),
        (0.016, 400),
        (0.033, 200),
        (0.05, 140),
    ] {
        let run = push_east(dt, frames);
        let (end, _) = *run.last().expect("frames");
        assert!(end[1] > 250.0, "dt {dt}: slid north: {end:?}");
        // From the wall on: x past 490 (the wall is at 500 + y/2).
        let at_wall = run
            .iter()
            .position(|&([x, _], _)| x > 490.0)
            .expect("reaches the wall");
        let idle: Vec<usize> = run
            .iter()
            .enumerate()
            .skip(at_wall)
            .filter(|(_, (_, walking))| !walking)
            .map(|(i, _)| i)
            .collect();
        assert!(
            idle.is_empty(),
            "dt {dt}: idle frames during the slide {idle:?}"
        );
    }
}
