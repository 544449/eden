//! Agent placement, model loading through a fixture source, and the scene's
//! spawn/despawn bookkeeping. The retail chain is at the bottom, `#[ignore]`.
#![allow(
    clippy::too_many_lines,
    clippy::cast_precision_loss,
    reason = "one scene walked frame by frame; small counts"
)]
#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::float_cmp,
    clippy::indexing_slicing,
    reason = "test fixtures over literal values"
)]

use super::{AgentFrame, AgentKind, AgentModel, AgentModelError, AgentScene, Placement};
use crate::geometry::tests::{FakeSource, model_file};
use crate::world::{AgentId, AgentSnapshot};
use eden_assets::model::{SKELETON_HEADER_LEN, SKELETON_VERSION};

pub(super) fn put32(b: &mut [u8], at: usize, v: u32) {
    b[at..][..4].copy_from_slice(&v.to_le_bytes());
}

/// A bone-less `0x0FA1` chunk carrying exactly these [`seq_record`]s.
pub(super) fn seq_chunk(records: &[Vec<u8>]) -> Vec<u8> {
    let mut c = vec![0u8; SKELETON_HEADER_LEN];
    put32(&mut c, 0x00, SKELETON_VERSION);
    put32(
        &mut c,
        0x18,
        u32::try_from(records.len()).expect("few records"),
    );
    for r in records {
        c.extend_from_slice(r);
    }
    c
}

/// One sequence record, `start..end` in ticks.
pub(super) fn seq_record(animation_file: u8, id: u32, start: i32, end: i32) -> Vec<u8> {
    let mut r = vec![animation_file];
    r.extend_from_slice(&id.to_le_bytes());
    r.extend_from_slice(&start.to_le_bytes());
    r.extend_from_slice(&end.to_le_bytes());
    r.extend_from_slice(&[0, 0]);
    r.extend_from_slice(&0u32.to_le_bytes());
    r.extend_from_slice(&0.0f32.to_le_bytes());
    r
}

/// A living agent standing at the origin, facing model `+y`.
pub(super) fn snapshot_row(id: u32, model_id: u32) -> AgentSnapshot {
    AgentSnapshot {
        id: AgentId(id),
        model_id,
        kind: crate::world::AgentKind::Living,
        flags: 0,
        point: eden_pathing::MapPoint::new(0.0, 0.0, 0),
        z: Some(0.0),
        facing: 0.0,
        direction: [0.0, 1.0],
        velocity: [0.0; 2],
        moving: false,
        movement_animation: None,
        radius: 0.0,
    }
}

fn at(position: [f32; 3], facing: [f32; 2], scale: f32) -> Placement {
    Placement {
        position,
        facing,
        scale,
    }
}

/// **FACING `+y` IS THE IDENTITY; FACING `+x` TURNS MODEL `+y` TO WORLD `+x`,
/// PROPER, WITH MODEL UP KEPT.** Fails on a transposed basis (model `+y` would
/// go to `-x`), a left-handed one (det -1, a mirrored agent), a scale left off
/// the rotation, the translation dropped. Assumed: the model's forward is `+y`
/// (`Placement::root`).
#[test]
fn the_root_turns_model_forward_to_the_facing() {
    let identity = at([0.0; 3], [0.0, 1.0], 1.0).root();
    assert_eq!(identity.transform_point([1.0, 2.0, 3.0]), [1.0, 2.0, 3.0]);

    let east = at([10.0, 20.0, -30.0], [1.0, 0.0], 2.0).root();
    assert_eq!(east.transform_point([0.0, 1.0, 0.0]), [12.0, 20.0, -30.0]);
    assert_eq!(east.transform_point([0.0, 0.0, 1.0]), [10.0, 20.0, -28.0]);
    // Model +x (the right hand) goes to world -y when facing +x: proper.
    assert_eq!(east.transform_point([1.0, 0.0, 0.0]), [10.0, 18.0, -30.0]);
    let r = east.rows;
    let det = r[0][0] * (r[1][1] * r[2][2] - r[1][2] * r[2][1])
        - r[0][1] * (r[1][0] * r[2][2] - r[1][2] * r[2][0])
        + r[0][2] * (r[1][0] * r[2][1] - r[1][1] * r[2][0]);
    assert!(det > 0.0, "a mirrored agent: det {det}");
}

#[test]
fn a_zero_or_nan_facing_faces_plus_y() {
    assert_eq!(at([0.0; 3], [0.0, 0.0], 1.0).facing_unit(), [0.0, 1.0]);
    assert_eq!(at([0.0; 3], [f32::NAN, 1.0], 1.0).facing_unit(), [0.0, 1.0]);
    assert_eq!(at([0.0; 3], [3.0, 4.0], 1.0).facing_unit(), [0.6, 0.8]);
}

const NPC: u32 = 4242;

fn source() -> FakeSource {
    FakeSource::default()
        .with(NPC, model_file())
        .with(NPC + 1, vec![0xde, 0xad, 0xbe, 0xef])
}

/// A single-file model with no skeleton loads and draws **rigid**: every
/// part's palette is the one placement matrix, and the box surrounds the
/// placed rest box.
#[test]
fn a_rigid_npc_loads_and_poses_at_its_placement() {
    let source = source();
    let model = AgentModel::load(&source, &AgentKind::Npc { model_file_id: NPC })
        .expect("the fixture model decodes");
    assert_eq!(model.len(), 1);
    assert!(!model.is_rigged());
    assert!(model.animations().is_empty());
    let placement = at([100.0, 200.0, -50.0], [1.0, 0.0], 1.0);
    let pose = model.pose(&super::AgentAnimator::new(0), &placement);
    assert_eq!(pose.palettes.len(), 1);
    assert_eq!(pose.palettes[0], vec![placement.root().rows]);
    let (min, max) = pose.bounds;
    for axis in 0..3 {
        assert!(min[axis] <= placement.position[axis] && placement.position[axis] <= max[axis]);
    }
}

/// Malformed and missing model files are errors, not panics or empty draws.
#[test]
fn a_malformed_or_missing_model_file_is_refused() {
    let source = source();
    let garbage = AgentModel::load(
        &source,
        &AgentKind::Npc {
            model_file_id: NPC + 1,
        },
    );
    assert!(
        matches!(garbage, Err(AgentModelError::Model { .. })),
        "{garbage:?}"
    );
    let missing = AgentModel::load(&source, &AgentKind::Npc { model_file_id: 7 });
    assert!(
        matches!(missing, Err(AgentModelError::Model { .. })),
        "{missing:?}"
    );
    let player = AgentModel::load(
        &source,
        &AgentKind::Player {
            appearance: 1 << 20,
            worn: Vec::new(),
        },
    );
    assert!(
        matches!(player, Err(AgentModelError::Composite(_))),
        "{player:?}"
    );
}

fn frame(agent_id: u32, model_file_id: u32, x: f32) -> AgentFrame {
    AgentFrame {
        agent_id,
        kind: AgentKind::Npc { model_file_id },
        placement: at([x, 0.0, 0.0], [0.0, 1.0], 1.0),
        state: None,
        wield: super::sequences::DEFAULT_WIELD,
        cape: None,
    }
}

/// **THE THIN MAPPING FROM A WORLD ROW**: a known tagged model id with a ground
/// height becomes a frame at `(x, y, z)` facing `direction` in the row's
/// movement state; an unknown model or a row with no height is counted and not
/// drawn. Fails on `z` taken from anywhere but the altitude, the facing from
/// `facing` radians instead of the unit `direction`, an unknown model drawn as
/// something.
#[test]
fn a_world_row_maps_onto_a_frame_and_the_rest_are_counted() {
    use crate::world::NoGround;
    use eden_pathing::MapPoint;
    let mut set = super::synthetic::SyntheticAgents::around(
        [0.0, 0.0],
        &[AgentKind::Npc { model_file_id: NPC }],
    );
    set.step(3.0);
    let ground = |p: MapPoint| (p.y == 0.0).then_some(-7.0);
    let (frames, skipped) = super::frames_from(&set.snapshot(&ground), set.kinds());
    assert_eq!(skipped, 0);
    let f = &frames[0];
    assert_eq!(f.kind, AgentKind::Npc { model_file_id: NPC });
    assert_eq!(f.placement.position[2], -7.0);
    assert_eq!(f.state, Some(24));
    assert!(f.placement.facing[0] > 0.99, "{f:?}");
    let (none, skipped) = super::frames_from(&set.snapshot(&NoGround), set.kinds());
    assert_eq!(none, []);
    assert_eq!(skipped, 1);
    let (none, skipped) = super::frames_from(&set.snapshot(&ground), &super::AgentKinds::default());
    assert_eq!(none, []);
    assert_eq!(skipped, 1);
}

/// **A CAPE IS A PLAYER'S** (only a composite player wears one): a player's
/// frame carries its agent's cape, and its model key with it; an NPC's never
/// does. Fails if the cape is dropped, or put on a non-player.
#[test]
fn a_players_frame_carries_its_cape_and_an_npcs_none() {
    use eden_assets::composite::emblem::GuildTabard;
    let player = AgentKind::Player {
        appearance: crate::PREGAME_APPEARANCE_WORD,
        worn: Vec::new(),
    };
    let mut set = super::synthetic::SyntheticAgents::around(
        [0.0, 0.0],
        &[AgentKind::Npc { model_file_id: NPC }, player.clone()],
    );
    let cape = GuildTabard {
        emblem: 3,
        ..GuildTabard::default()
    };
    let players = set.players();
    let npc = (1..=2).find(|&id| !players.contains(&crate::world::AgentId(id)));
    for id in 1..=2 {
        set.kinds_mut().set_cape(id, Some(cape));
    }
    let ground = |_: eden_pathing::MapPoint| Some(0.0);
    let (frames, _) = super::frames_from(&set.snapshot(&ground), set.kinds());
    let of = |id| frames.iter().find(|f| f.agent_id == id);
    let caped = of(players[0].0).expect("the player's frame");
    assert_eq!(caped.cape, Some(cape));
    assert_eq!(
        caped.key(),
        super::ModelKey {
            kind: player,
            cape: Some(cape)
        }
    );
    assert_eq!(of(npc.expect("the NPC")).map(|f| f.cape), Some(None));
}

/// Spawn, share, refuse, move, despawn.
#[test]
fn the_scene_spawns_shares_models_and_despawns() {
    let source = source();
    let load = |key: &super::ModelKey| AgentModel::load(&source, &key.kind);
    let mut scene = AgentScene::default();
    let report = scene.sync(
        load,
        &[
            frame(1, NPC, 0.0),
            frame(2, NPC, 50.0),
            frame(3, NPC + 1, 0.0),
        ],
    );
    assert_eq!(
        report.spawned,
        vec![(1, 0), (2, 0)],
        "one model, two agents"
    );
    assert_eq!(report.refused, vec![3]);
    assert_eq!(scene.len(), 2);

    let report = scene.sync(load, &[frame(2, NPC, 75.0)]);
    assert_eq!(report.despawned, vec![1]);
    assert_eq!(report.spawned, []);
    let pose = scene.pose(2).expect("agent 2 is drawn");
    assert_eq!(pose.palettes[0][0][0][3], 75.0, "the placement moved");
    assert!(scene.pose(1).is_none());
    scene.advance(0.016);
}

/// **A model still loading elsewhere** (`sync_ready`, the window's worker):
/// its agent is neither drawn nor refused until the model comes; a held
/// agent whose kind changed to one still loading keeps its old model.
/// Fails when a pending kind is cached as refused, its agent spawns undrawable,
/// or a re-dressed agent vanishes while its new model loads.
#[test]
fn an_agent_waits_for_a_model_still_loading() {
    let source = source();
    let mut ready = false;
    let mut scene = AgentScene::default();
    let sync = |scene: &mut AgentScene, ready: bool, frames: &[AgentFrame]| {
        scene.sync_ready(
            |key: &super::ModelKey| {
                (ready || key.kind == AgentKind::Npc { model_file_id: NPC })
                    .then(|| AgentModel::load(&source, &key.kind))
            },
            frames,
        )
    };
    let pending = AgentFrame {
        kind: AgentKind::Npc {
            model_file_id: NPC + 1,
        },
        ..frame(2, NPC, 0.0)
    };
    let report = sync(&mut scene, ready, &[frame(1, NPC, 0.0), pending.clone()]);
    assert_eq!(report.spawned, vec![(1, 0)], "agent 2 waits");
    assert_eq!(report.refused, [], "waiting is not refused");
    assert!(
        scene
            .model_of(&AgentKind::Npc { model_file_id: NPC }.into())
            .is_some(),
        "a loaded kind's model"
    );
    assert!(
        scene.model_of(&pending.key()).is_none(),
        "none while it loads"
    );
    // Agent 1 re-dressed as the loading kind: it stays drawn as before.
    let redressed = AgentFrame {
        agent_id: 1,
        ..pending.clone()
    };
    let report = sync(&mut scene, ready, &[redressed.clone(), pending.clone()]);
    assert_eq!(report.despawned, [], "kept while its new model loads");
    assert!(scene.pose(1).is_some());
    ready = true;
    let report = sync(&mut scene, ready, &[redressed, pending]);
    assert_eq!(report.despawned, vec![1], "redrawn as the new kind");
    // `NPC + 1` does not decode from the synthetic source: now it is refused.
    assert_eq!(report.refused, vec![1, 2]);
}

/// **THE RETAIL CHAIN**: a survey-picked NPC and the default player load,
/// rigged, with idle and run resolved to local sequences, and running at 288
/// moves the tick while standing plays idle.
///
/// ```text
/// EDEN_GAME_DAT=<archive> cargo test -p eden-client --lib -- --ignored --nocapture retail_agent_models
/// ```
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB)"]
fn retail_agent_models_resolve_and_animate() {
    let Some(path) = crate::retail_dat::game_dat() else {
        return;
    };
    let loader = super::AgentLoader::open_legacy_archive(std::path::Path::new(&path))
        .expect("the archive opens");
    resolve_and_animate(&loader);
}

/// The same chain through **Eden's container**, the path the viewer takes:
/// read-only, baseId to fileId converted, no socket
/// (`bootstrap_container_then_legacy(None, None)`).
///
/// ```text
/// cargo test -p eden-client --lib -- --ignored --nocapture container_agent_models
/// ```
#[test]
#[ignore = "requires Eden's container (built by `eden-cli -image`)"]
fn container_agent_models_resolve_and_animate() {
    let opened = std::time::Instant::now();
    let loader = match super::AgentLoader::open_container_then_legacy(None, None) {
        Ok(loader) => loader,
        Err(error) => {
            let required = std::env::var("EDEN_REQUIRE_GAME_DAT").is_ok_and(|v| v == "1");
            assert!(
                !required,
                "EDEN_REQUIRE_GAME_DAT=1 and the container: {error:?}"
            );
            println!("SKIPPED -- NOT A PASS: the container will not open: {error:?}");
            return;
        }
    };
    println!(
        "container `{}` opened in {:?}",
        loader.source_name(),
        opened.elapsed()
    );
    resolve_and_animate(&loader);
}

/// **The next map's loader finds the party's files decoded**
/// ([`super::AgentLoader::share_decodes`]): a second loader on the same
/// decodes loads the same model and decodes nothing again.
///
/// ```text
/// cargo test -p eden-client --lib -- --ignored --nocapture next_maps_loader
/// ```
#[test]
#[ignore = "requires Eden's container (built by `eden-cli -image`)"]
fn the_next_maps_loader_decodes_nothing_again() {
    let decodes = super::SharedDecodes::default();
    let open = || {
        super::AgentLoader::open_container_then_legacy(None, None).map(|mut loader| {
            loader.share_decodes(&decodes);
            loader
        })
    };
    let (first, second) = match (open(), open()) {
        (Ok(first), Ok(second)) => (first, second),
        (Err(error), _) | (_, Err(error)) => {
            println!("SKIPPED -- NOT A PASS: the container will not open: {error:?}");
            return;
        }
    };
    let player = AgentKind::Player {
        appearance: crate::PREGAME_APPEARANCE_WORD,
        worn: Vec::new(),
    };
    let began = std::time::Instant::now();
    let on_first = first.load(&player).expect("the model loads");
    let (cold, before) = (began.elapsed(), first.cache_stats());
    drop(first);
    let began = std::time::Instant::now();
    let on_second = second.load(&player).expect("the model loads");
    let (warm, after) = (began.elapsed(), second.cache_stats());
    println!("first map {cold:?}, next map {warm:?}; {after:?}");
    assert_eq!(on_second.len(), on_first.len());
    assert!(before.images.misses > 0, "the first load decoded");
    for (before, after) in [
        (before.forms, after.forms),
        (before.skeletons, after.skeletons),
        (before.images, after.images),
        (before.textures, after.textures),
    ] {
        assert_eq!(after.misses, before.misses, "nothing decoded again");
    }
}

/// A run, units per second (the selector's middle band).
const STRAFE_SPEED: f32 = 288.0;

fn resolve_and_animate(loader: &super::AgentLoader) {
    let kinds = [
        AgentKind::Npc {
            model_file_id: super::synthetic::DEFAULT_NPC_MODELS[0],
        },
        AgentKind::Player {
            appearance: crate::PREGAME_APPEARANCE_WORD,
            worn: Vec::new(),
        },
    ];
    for kind in kinds {
        let started = std::time::Instant::now();
        let model = loader.load(&kind).expect("the model loads");
        println!("{kind:?}: loaded in {:?}", started.elapsed());
        let skeleton = model.skeleton().expect("rigged");
        let set = model.animations();
        println!(
            "{kind:?}: {} parts, {} states resolved",
            model.len(),
            set.len()
        );
        let idle = set.run(super::IDLE).expect("idle resolves");
        let run = set.run(24).expect("run resolves");
        let local = eden_assets::model::Sequence::is_local;
        assert!(skeleton.sequence(idle.base).is_some_and(local));
        assert!(skeleton.sequence(run.base).is_some_and(local));
        // The standing turn states the eased facing raises (`facing.rs`).
        for state in [super::facing::TURN_CCW_STATE, super::facing::TURN_CW_STATE] {
            let turn = set.run(state);
            let playable = turn.is_some_and(|run| skeleton.sequence(run.base).is_some_and(local));
            println!("{kind:?}: turn state {state:#x}: {turn:?}, local {playable}");
        }
        // The player's strafes (Q/E): a run sideways plays its own local
        // sequence, not idle sliding.
        if matches!(kind, AgentKind::Player { .. }) {
            for side in [STRAFE_SPEED, -STRAFE_SPEED] {
                let state = crate::world::movement_animation(
                    [1.0, 0.0],
                    [0.0, side],
                    crate::world::Posture::default(),
                )
                .expect("moving");
                let strafe = set.run(state);
                println!("{kind:?}: strafe state {state}: {strafe:?}");
                let strafe = strafe.expect("the strafe resolves");
                assert!(
                    skeleton.sequence(strafe.base).is_some_and(local),
                    "state {state} has local keys"
                );
            }
        }

        let mut anim = super::AgentAnimator::new(0);
        let running = crate::world::movement_animation(
            [0.0, 1.0],
            [0.0, 288.0],
            crate::world::Posture::default(),
        )
        .expect("moving");
        anim.update(set, &skeleton, running, 0.0);
        assert_eq!(anim.sequence(), Some(run.base));
        let t0 = anim.tick().expect("playing");
        anim.update(set, &skeleton, running, 0.02);
        assert_ne!(anim.tick(), Some(t0), "the run clock advances");
        assert!(model.poses_skinned(&anim), "the palette composes");
        let pose = model.pose(&anim, &at([0.0; 3], [0.0, 1.0], 1.0));
        assert_eq!(pose.palettes.len(), model.len());
        assert!(
            pose.palettes.iter().any(|p| p.len() > 1),
            "multi-group parts"
        );
        // Stopping cross-fades: the idle
        // drawn with the run blended in, not the idle alone.
        let placement = at([0.0; 3], [0.0, 1.0], 1.0);
        anim.select(set, &skeleton, None, 0.02);
        assert_eq!(anim.state(), Some(super::IDLE));
        let (_, w) = anim.blend().expect("the run fades out");
        assert!(w > 0.5 && w < 1.0, "{w}");
        let blended = model.pose(&anim, &placement);
        let idle_alone = model.pose_at_tick(anim.tick(), &placement);
        assert_ne!(
            blended.palettes, idle_alone.palettes,
            "the run is blended in"
        );
    }
}

/// An agent's held status word goes when the agent leaves the world: a reused
/// id spawns with none, while a known agent keeps its own. Fails when
/// `retain_statuses` keeps everything.
#[test]
fn a_removed_agents_status_word_goes_with_it() {
    use crate::casting::CastView;
    const DEAD: u32 = super::death::STATUS_DEAD;
    let mut scene = AgentScene::default();
    scene.cast(&CastView::Status {
        agent: 1,
        status: DEAD,
    });
    scene.cast(&CastView::Status {
        agent: 2,
        status: DEAD,
    });
    scene.retain_statuses(|id| id == 1);
    assert_eq!(scene.status_word(1), DEAD, "known: kept");
    assert_eq!(scene.status_word(2), 0, "removed: gone");
}

/// **A PROJECTILE'S PARTICLES LIVE IN ITS CLOUDS' SPACES** (else
/// projectile trails are drawn vertically): the client makes a projectile's model
/// as a linked item is made and animates it through the same action points, so a
/// slot-0 cloud flies with the projectile instead of hanging in world space along
/// the arc. A ghost following an agent does too; an unplaced agent keeps world
/// space and the carry. Fails on a projectile in world space.
#[test]
fn a_projectile_keeps_its_particles_in_its_clouds_spaces() {
    use super::keeps_cloud_spaces;
    assert!(keeps_cloud_spaces(false, true), "a projectile or a ghost");
    assert!(keeps_cloud_spaces(true, false), "a linked item");
    assert!(!keeps_cloud_spaces(false, false), "an agent");
}

/// An NPC draws at its class's adjustment word's scale
/// (from `86`, high byte percent), its own `154` record winning when that one's
/// scale byte is set; a player stays `1.0`. Fails when `scale_for_row` returns
/// `1.0` for `Living`: the half-height class draws full height.
#[test]
fn an_npc_class_at_half_scale_draws_at_half_height() {
    use super::{AgentKinds, frames_from};
    use crate::world::WorldSnapshot;

    const MINI_TAG: u32 = 0x2000_0021;
    const BIG_TAG: u32 = 0x2000_0022;
    const PLAYER_TAG: u32 = 0x3000_0001;
    // hue, saturation, lightness, then the scale percent.
    const HALF: u32 = u32::from_le_bytes([7, 8, 9, 50]);
    const NO_SCALE: u32 = u32::from_le_bytes([7, 8, 9, 0]);
    const LARGER: u32 = u32::from_le_bytes([0, 0, 0, 120]);
    let mut kinds = AgentKinds::default();
    for tag in [MINI_TAG, BIG_TAG, PLAYER_TAG] {
        kinds.insert(tag, AgentKind::Npc { model_file_id: NPC });
    }
    kinds.set_npc_adjustment(MINI_TAG, HALF);
    kinds.set_npc_adjustment(BIG_TAG, HALF);
    kinds.set_npc_adjustment(PLAYER_TAG, HALF);
    // Agent 2's own record has no scale: the class's stands. Agent 3's has.
    kinds.set_unique_adjustment(2, NO_SCALE);
    kinds.set_unique_adjustment(3, LARGER);
    let snapshot = WorldSnapshot {
        agents: vec![
            snapshot_row(1, MINI_TAG),
            snapshot_row(2, MINI_TAG),
            snapshot_row(3, BIG_TAG),
            snapshot_row(4, PLAYER_TAG),
        ],
        ..WorldSnapshot::default()
    };
    let (frames, skipped) = frames_from(&snapshot, &kinds);
    assert_eq!(skipped, 0);
    let scales: Vec<f32> = frames.iter().map(|f| f.placement.scale).collect();
    // `percent * 0.01` in f32, as the client multiplies.
    assert_eq!(scales, [0.5, 0.5, 120.0_f32 * 0.01, 1.0]);
    // Half height: model up (+z) one unit lands half a unit up.
    let root = frames[0].placement.root();
    assert_eq!(root.transform_point([0.0, 0.0, 1.0]), [0.0, 0.0, 0.5]);
}

/// A new instance's agent that reuses an id draws at its class's scale and has
/// no gadget state: the last instance's agent's own `154` word and `277`
/// state go with it.
#[test]
fn a_reused_agent_id_does_not_keep_the_last_instances_scale_or_state() {
    use super::AgentKinds;

    const TAG: u32 = 0x2000_0021;
    const HALF: u32 = u32::from_le_bytes([0, 0, 0, 50]);
    const LARGER: u32 = u32::from_le_bytes([0, 0, 0, 120]);
    let row = snapshot_row(5, TAG);
    let mut kinds = AgentKinds::default();
    kinds.insert(TAG, AgentKind::Npc { model_file_id: NPC });
    kinds.set_npc_adjustment(TAG, HALF);
    kinds.set_unique_adjustment(5, LARGER);
    kinds.set_gadget_state(5, 0x1f);
    assert_eq!(kinds.scale_for_row(&row), 120.0_f32 * 0.01);
    kinds.clear_class_overrides();
    assert_eq!(kinds.scale_for_row(&row), 0.5, "the class's scale");
    assert_eq!(kinds.gadget_state(5), None);
}

/// **A PLAYER STANDS AT ITS APPEARANCE'S HEIGHT**
/// Over a made-up warrior base of 1.2, a male warrior at height 7 draws at 1.28, at −8 at 1.12; a
/// player with no appearance word stays 1.0. Fails when the player arm answers 1.0.
#[test]
fn a_player_draws_at_its_appearance_height() {
    use super::{AgentKinds, frames_from};
    use crate::ui_creation::{AppearanceChoice, appearance_word};
    use crate::world::WorldSnapshot;

    // The made-up base scale 1.2 for the warrior (profession 1).
    crate::ui_creation::use_test_scale_base();
    let word = |height: i8| {
        let choice = AppearanceChoice {
            height,
            ..AppearanceChoice::default()
        };
        appearance_word(0, 0, 1, &choice).expect("packs")
    };
    let row = |id: u32| snapshot_row(id, 0x3000_0000 | id);
    let mut kinds = AgentKinds::default();
    for (id, appearance) in [(1, word(7)), (2, word(-8)), (3, 0)] {
        kinds.insert(
            0x3000_0000 | id,
            AgentKind::Player {
                appearance,
                worn: Vec::new(),
            },
        );
    }
    let snapshot = WorldSnapshot {
        agents: vec![row(1), row(2), row(3)],
        ..WorldSnapshot::default()
    };
    let (frames, _) = frames_from(&snapshot, &kinds);
    let scales: Vec<f32> = frames.iter().map(|f| f.placement.scale).collect();
    assert_eq!(scales.len(), 3);
    assert!((scales[0] - 1.28).abs() < 1e-5, "{scales:?}");
    assert!((scales[1] - 1.12).abs() < 1e-5, "{scales:?}");
    assert_eq!(scales[2], 1.0);
}

/// The retail archive's loader, opened once for the tests that read it.
fn retail_loader() -> Option<&'static super::AgentLoader> {
    static LOADER: std::sync::OnceLock<super::AgentLoader> = std::sync::OnceLock::new();
    let path = crate::retail_dat::game_dat()?;
    Some(
        LOADER.get_or_init(|| {
            super::AgentLoader::open_legacy_archive(&path).expect("the archive opens")
        }),
    )
}

/// **A gadget agent's clouds emit** as its clip plays, **and one out of the
/// client's agent working set holds its particles** (the client does not animate
/// it) until it is kept again. Fails when the gadget branch of
/// `AgentScene::advance` skips the clouds (no sprite ever) or ignores `culled`
/// (the sprites move while culled).
///
/// ```text
/// EDEN_GAME_DAT=<archive> cargo test -p eden-client --lib -- --ignored a_gadgets_clouds_emit_and_hold
/// ```
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB)"]
fn a_gadgets_clouds_emit_and_hold_while_culled() {
    const BRAZIER: u32 = 28_181;
    let Some(loader) = retail_loader() else {
        return;
    };
    let load = |key: &super::ModelKey| loader.load_key(key);
    let mut scene = AgentScene::default();
    let report = scene.sync(load, &[frame(1, BRAZIER, 0.0)]);
    assert_eq!(report.spawned.len(), 1, "the brazier spawns");
    assert!(scene.set_gadget(1, None), "a gadget");
    for _ in 0..120 {
        scene.advance(1.0 / 60.0);
    }
    let draws = |scene: &AgentScene| format!("{:?}", scene.cloud_draws(1));
    let sprites: usize = scene.cloud_draws(1).iter().map(|d| d.sprites.len()).sum();
    assert!(sprites > 0, "its flame clouds emit");
    let before = draws(&scene);
    scene.set_culled(1, true);
    for _ in 0..30 {
        scene.advance(1.0 / 60.0);
    }
    assert_eq!(draws(&scene), before, "culled: its particles hold");
    scene.set_culled(1, false);
    scene.advance(1.0 / 60.0);
    assert_ne!(draws(&scene), before, "kept again: they step");
}

/// **A composite's part file hides the geosets its composite skeleton's tracks hide at
/// the default state** (skeleton 314196's two tracks, part file 314213's two object
/// lists). Fails when the part file is evaluated without the composite's skeleton (all
/// 13 parts drawn).
///
/// ```text
/// EDEN_GAME_DAT=<archive> cargo test -p eden-client --lib -- --ignored a_composite_part_file_hides
/// ```
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB)"]
fn a_composite_part_file_hides_its_default_hidden_geosets() {
    /// The catapult's skeleton and its one part file.
    const SKELETON: u32 = 314_196;
    const PARTS: u32 = 314_213;
    /// The bombs' texture (the two claw-tip geosets; a third, in the
    /// bucket, is not on a track).
    const BOMB: u32 = 285_059;
    let Some(path) = std::env::var_os("EDEN_GAME_DAT") else {
        println!("SKIPPED -- NOT A PASS: EDEN_GAME_DAT is unset");
        return;
    };
    let source = eden_store::LegacyArchiveSource::open(std::path::Path::new(&path))
        .expect("the archive opens");
    let kind = AgentKind::CompositeNpc {
        skeleton_file_id: SKELETON,
        parts: vec![PARTS],
    };
    let model = AgentModel::load(&source, &kind).expect("the catapult loads");
    let textures: Vec<Option<u32>> = (0..model.len())
        .filter_map(|i| model.part(i).map(|part| part.6))
        .collect();
    println!("catapult: {} parts, textures {textures:?}", model.len());
    assert_eq!(
        model.len(),
        11,
        "the default state hides 2 of the 13 geosets"
    );
    let bombs = textures.iter().filter(|t| **t == Some(BOMB)).count();
    assert_eq!(bombs, 1, "the claw-tip bombs hidden at rest: {textures:?}");
}

/// **`274` / `276` ON A GADGET RESOLVE TO ONE COLOUR ID**: a
/// `274` is its colour; a `276` its team's first party's colour, `0` (revert)
/// while the table has none; the later message stands; a new instance clears
/// both. Fails when a `276` is read as a colour id.
#[test]
fn a_gadgets_colour_is_its_last_colour_or_its_teams_party_colour() {
    use super::gadget::GadgetPaint;
    use crate::observed_parties::TeamPartyUpdate;
    let mut kinds = super::AgentKinds::default();
    assert_eq!(kinds.gadget_colour(19), None, "no message: the model's own");
    kinds.set_gadget_paint(19, GadgetPaint::Colour(6));
    assert_eq!(kinds.gadget_colour(19), Some(6));
    kinds.set_gadget_paint(19, GadgetPaint::Team(2));
    assert_eq!(kinds.gadget_colour(19), Some(0), "no party yet: revert");
    kinds.apply_team_party(TeamPartyUpdate::Create {
        party: 5,
        token: 2,
        flags: 0,
        colour: 3,
        name: Vec::new(),
    });
    assert_eq!(kinds.gadget_colour(19), Some(3), "the team's party colour");
    kinds.set_gadget_paint(19, GadgetPaint::Colour(2));
    assert_eq!(kinds.gadget_colour(19), Some(2), "the later message");
    kinds.clear_instance_paints();
    assert_eq!(kinds.gadget_colour(19), None);
}

/// **A GUILD TEAM'S GADGET READS ITS PARTY'S CAPE**
/// (the tabard of the team's first party, from `430`): a `276` names its team
/// and colour, the team its cape once `430` came; a `274` has no team. Fails
/// when the cape does not reach the gadget (the colour drawn on a guild team's
/// flag).
#[test]
fn a_guild_teams_gadget_reads_its_partys_cape() {
    use super::gadget::GadgetPaint;
    use crate::observed_parties::TeamPartyUpdate;
    let cape = crate::tabard::GuildTabard {
        emblem: 7,
        ..Default::default()
    };
    let mut kinds = super::AgentKinds::default();
    kinds.apply_team_party(TeamPartyUpdate::Create {
        party: 5,
        token: 2,
        flags: crate::observed_parties::FLAG_GUILD,
        colour: 3,
        name: Vec::new(),
    });
    kinds.set_gadget_paint(19, GadgetPaint::Team(2));
    assert_eq!(kinds.gadget_team(19), Some((2, 3)));
    assert_eq!(kinds.team_tabard(2), None, "no 430 yet");
    kinds.apply_team_party(TeamPartyUpdate::Guild {
        party: 5,
        rank: 0,
        name: Vec::new(),
        tag: Vec::new(),
        tabard: cape,
    });
    assert_eq!(kinds.team_tabard(2), Some(cape));
    kinds.set_gadget_paint(19, GadgetPaint::Colour(6));
    assert_eq!(kinds.gadget_team(19), None, "a 274 has no team");
}

/// **THE FLAG STAND'S FLAG IS HIDDEN BY ITS DEACTIVATED CLIP**
/// (`0x212DB`): its one visibility track lists submodel 0 and cloth 0, and
/// reads 0 through `0x36f05e31` (a new gadget's clip, `277` state 0) and 1
/// through `0x35e6ae29` (activation). Sequence 0 is the activated clip's start,
/// so the default state would draw the red flag on a stand no team holds. Fails
/// when nothing is hidden in either clip.
///
/// ```text
/// EDEN_GAME_DAT=<archive> cargo test -p eden-client --lib -- --ignored --nocapture the_flag_stands_flag
/// ```
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB)"]
fn the_flag_stands_flag_is_hidden_by_its_deactivated_clip() {
    use super::gadget::{SEQUENCE_ACTIVATED, SEQUENCE_DEACTIVATED};
    /// The flag stand's gadget model and its flag's texture.
    const STAND: u32 = 135_899;
    const FLAG_TEXTURE: u32 = 94_188;
    let Some(path) = crate::retail_dat::game_dat() else {
        return;
    };
    let source = eden_store::LegacyArchiveSource::open(std::path::Path::new(&path))
        .expect("the archive opens");
    let model = AgentModel::load(
        &source,
        &AgentKind::Npc {
            model_file_id: STAND,
        },
    )
    .expect("the stand loads");
    let skeleton = model.skeleton().expect("a skeleton");
    let range = |id: u32| {
        (0..skeleton.sequence_count())
            .filter_map(|i| skeleton.sequence(i))
            .find(|s| s.id() == id)
            .map(|s| (s.start(), s.end()))
            .expect("the clip")
    };
    let flag: Vec<usize> = (0..model.len())
        .filter(|&i| {
            model
                .part(i)
                .is_some_and(|part| part.6 == Some(FLAG_TEXTURE))
        })
        .collect();
    println!("stand: {} parts, flag parts {flag:?}", model.len());
    assert!(!flag.is_empty(), "the flag's parts");
    let (start, end) = range(SEQUENCE_DEACTIVATED);
    for tick in [start, end] {
        let hidden = model.vis_hidden_parts(tick);
        assert!(
            flag.iter().all(|i| hidden.contains(i)),
            "deactivated at {tick}: {hidden:?} hides the flag {flag:?}"
        );
        assert!(hidden.len() < model.len(), "the pole and the glow stay");
    }
    let (start, end) = range(SEQUENCE_ACTIVATED);
    for tick in [start, end] {
        assert_eq!(
            model.vis_hidden_parts(tick),
            Vec::<usize>::new(),
            "activated at {tick}"
        );
    }
}

/// **A GUILD TEAM'S EMBLEM RENDERS FOR A BLIT-2 COPY**
/// (`tabard::team_emblem`): a cape with the team-colour arm composes at full
/// res from the archive's images. Fails when there is no image.
///
/// ```text
/// EDEN_GAME_DAT=<archive> cargo test -p eden-client --lib -- --ignored a_guild_teams_emblem
/// ```
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB)"]
fn a_guild_teams_emblem_renders() {
    let Some(path) = crate::retail_dat::game_dat() else {
        return;
    };
    let source = eden_store::LegacyArchiveSource::open(std::path::Path::new(&path))
        .expect("the archive opens");
    let cape = crate::tabard::GuildTabard {
        background_colour: 2,
        pattern_colour: 5,
        emblem_colour: 7,
        background: 1,
        pattern: 1,
        emblem: 12,
        dye: 0,
    };
    let image = crate::tabard::team_emblem(&source, 3, &cape).expect("the emblem renders");
    println!("emblem {}x{}", image.width, image.height);
    assert!(image.width > 0 && image.height > 0);
    assert_eq!(
        image.pixels.len(),
        usize::try_from(image.width * image.height * 4).expect("fits")
    );
}

/// The retail wading effect 42631 driven as the agent view drives it: a
/// [`super::ghost::GhostList`] ghost following its walker with no point (framed
/// at its position, `GhostList::follow`), stepped through
/// [`AgentScene::set_placed`] at its own clip. **Standing** (`0xc45a93e0`): 3
/// s, not one sprite (its visibility tracks hide the emitters). **Walking**
/// (`0x58ef8db8`): ripples. Fails when the moving clip plays standing (sprites
/// appear).
///
/// ```text
/// EDEN_GAME_DAT=<archive> cargo test -p eden-client --lib -- --ignored a_wading_effect
/// ```
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB)"]
fn a_wading_effect_ripples_only_while_its_walker_moves() {
    use super::ghost::{DURATION_FOREVER, GhostList};
    const EFFECT: u32 = 42_631;
    const DT: f32 = 1.0 / 60.0;
    const JUMP: f32 = 400.0;
    let Some(loader) = retail_loader() else {
        return;
    };
    let model = loader
        .load(&AgentKind::Npc {
            model_file_id: EFFECT,
        })
        .expect("the effect loads");
    let skeleton = model.skeleton().expect("a skeleton");
    let clip = |id: u32| {
        (0..skeleton.sequence_count())
            .filter_map(|i| skeleton.sequence(i))
            .find(|q| q.id() == id)
            .copied()
            .expect("the clip")
    };
    let (moving, standing) = (
        clip(crate::wading::SEQUENCE_MOVING),
        clip(crate::wading::SEQUENCE_STANDING),
    );
    let load = |key: &super::ModelKey| loader.load_key(key);
    let step = |scene: &mut AgentScene, ghosts: &mut GhostList, x: f32| {
        let at = [x, 0.0, -10.0];
        ghosts.follow(Some(-20.0), |_, _, _| Some((at, None)));
        ghosts.advance(DT);
        let (_, ghost) = ghosts.iter().next().expect("the ghost");
        scene.sync(load, &[frame(1, EFFECT, x)]);
        scene.set_placed(1, ghost.link_frame().map(|f| (f, ghost.tick())), true);
        scene.advance(DT);
    };
    let sprites = |scene: &AgentScene| -> usize {
        scene.cloud_draws(1).iter().map(|d| d.sprites.len()).sum()
    };
    let mut scene = AgentScene::default();
    let mut ghosts = GhostList::default();
    let id = ghosts.create(EFFECT, [0.0; 3], DURATION_FOREVER, Some(&standing), 0.0);
    ghosts.set_follow(id, 1, None);
    ghosts.set_water(id);
    for _ in 0..180 {
        step(&mut scene, &mut ghosts, 0.0);
    }
    assert_eq!(sprites(&scene), 0, "standing: no ripple");
    ghosts.set_sequence(id, Some(&moving));
    let mut x = 0.0;
    for _ in 0..60 {
        x += 288.0 * DT;
        step(&mut scene, &mut ghosts, x);
    }
    let walked = sprites(&scene);
    println!("wading: {walked} sprites after 1 s walking");
    assert!(walked > 10, "walking ripples: {walked}");
    // This geoset-less model's default slot is 1 for its -1 clouds, a slot no
    // bone of it writes, and the ghost keeps its clouds' spaces: a ripple stays
    // where it was emitted while the walker goes on. **Fails if** the ripples
    // ride the effect (as with slot 0 and the carry).
    assert_eq!(model.cloud_default_slot(), 1, "the default cloud slot");
    let centres = |scene: &AgentScene| -> Vec<[f32; 3]> {
        scene
            .cloud_draws(1)
            .iter()
            .flat_map(|d| d.sprites.iter().map(|s| s.centre))
            .collect()
    };
    let before = centres(&scene);
    x += JUMP;
    step(&mut scene, &mut ghosts, x);
    let after = centres(&scene);
    let near = |p: [f32; 3], dx: f32| {
        after
            .iter()
            .any(|q| ((q[0] - p[0] - dx).powi(2) + (q[1] - p[1]).powi(2)).sqrt() < 20.0)
    };
    let stayed = before.iter().filter(|&&p| near(p, 0.0)).count();
    let rode = before.iter().filter(|&&p| near(p, JUMP)).count();
    println!(
        "wading: of {} ripples, {stayed} stayed, {rode} rode",
        before.len()
    );
    assert!(
        stayed * 2 > before.len(),
        "the ripples stay: {stayed} of {}",
        before.len()
    );
    assert!(rode * 10 < before.len(), "none rides: {rode}");
    // Leaving the water destroys the ghost: the model's stop-emitting clears the
    // emitters and returns the longest particle life left; the ghost lives that long.
    // The ripples made fade out, no new one spawns. **Fails if** the ghost goes at
    // once.
    let tail = scene.stop_emitting(1);
    let left = sprites(&scene);
    println!("wading: stepped out with {left} ripples, tail {tail} s");
    assert!(tail > 0.0 && tail.is_finite(), "tail {tail}");
    assert!(ghosts.retire(id, tail), "the ghost lives on");
    let (mut last, mut frames) = (left, 0usize);
    while let Some(ghost) = ghosts.get(id) {
        let placed = ghost.link_frame().map(|f| (f, ghost.tick()));
        scene.set_placed(1, placed, true);
        scene.advance(DT);
        let now = sprites(&scene);
        assert!(now <= last, "no new ripple: {now} after {last}");
        if frames == 6 {
            assert!(now > 0, "the ripples still fade 0.1 s out");
        }
        (last, frames) = (now, frames + 1);
        x += 288.0 * DT;
        ghosts.follow(Some(-20.0), |_, _, _| Some(([x, 0.0, -10.0], None)));
        ghosts.advance(DT);
        assert!(frames < 6000, "the ghost goes");
    }
    scene.advance(DT);
    println!(
        "wading: ghost gone after {frames} frames, {} sprites left",
        sprites(&scene)
    );
    assert_eq!(sprites(&scene), 0, "every ripple ran out by the tail");
}

/// **The carried flag keeps its banner and the banner hangs once its cloth
/// runs**. The flag (file 94192, one cloth piece) linked at a carrier's lead
/// point (link 1, `LINK_POINTS[1]`) poses that piece through
/// [`AgentScene::link_pose`]; after 3 s at 60 Hz its vertices have dropped (the
/// game's up is `-Z`, so their mean `z` grows) and none is non-finite.
///
/// With a held clock (`EDEN_SHOT_HOLD`) the piece stays at its rest shape,
/// standing straight out of the pole and edge-on to a camera behind the
/// carrier.
///
/// Fails if the link drops the cloth (no piece posed) or never steps it (no
/// drop).
///
/// ```text
/// EDEN_GAME_DAT=<archive> cargo test -p eden-client --lib -- --ignored a_carried_flag_keeps
/// ```
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB)"]
fn a_carried_flag_keeps_its_banner_and_it_hangs() {
    const FLAG: u32 = 94_192;
    /// A humanoid NPC (`agent_view`'s `EDEN_AGENTS` example).
    const CARRIER: u32 = 270_415;
    const DT: f32 = 1.0 / 60.0;
    let Some(loader) = retail_loader() else {
        return;
    };
    let load = |key: &super::ModelKey| loader.load_key(key);
    let mut scene = AgentScene::default();
    let frames = [frame(1, CARRIER, 0.0), frame(2, FLAG, 0.0)];
    let report = scene.sync(load, &frames);
    assert_eq!(report.spawned.len(), 2, "carrier and flag spawn");
    assert!(
        scene
            .point_frame(1, super::link::LINK_POINTS[super::link::LINK_1])
            .is_some(),
        "the carrier has the lead point"
    );
    assert!(scene.set_link(2, 1, super::link::LINK_1), "linked");
    let banner = |scene: &AgentScene| -> Vec<[f32; 3]> {
        let (_, index) = scene.placement(2).expect("the flag");
        let model = scene.model(index).expect("its model");
        let pose = scene.link_pose(2).expect("posed on its link");
        model
            .cloths()
            .iter()
            .flat_map(|(part, record)| {
                let palette = pose.palettes.get(*part).cloned().unwrap_or_default();
                record
                    .positions
                    .iter()
                    .zip(palette)
                    .map(|(p, m)| m.map(|[a, b, c, t]| a * p[0] + b * p[1] + c * p[2] + t))
                    .collect::<Vec<_>>()
            })
            .collect()
    };
    scene.sync(load, &frames);
    scene.advance(DT);
    let (_, index) = scene.placement(2).expect("the flag");
    assert_eq!(
        scene.model(index).map(|m| m.cloths().len()),
        Some(1),
        "one banner"
    );
    let rest = banner(&scene);
    assert!(!rest.is_empty(), "the banner is posed");
    for _ in 0..180 {
        scene.sync(load, &frames);
        scene.advance(DT);
    }
    let hung = banner(&scene);
    let mean_z = |v: &[[f32; 3]]| v.iter().map(|p| p[2]).sum::<f32>() / v.len().max(1) as f32;
    println!(
        "carried flag: {} banner vertices, mean z {} -> {}",
        hung.len(),
        mean_z(&rest),
        mean_z(&hung)
    );
    assert!(hung.iter().flatten().all(|v| v.is_finite()), "finite");
    assert!(mean_z(&hung) > mean_z(&rest) + 5.0, "the banner hangs");
}

/// **THE FLAMES OF A PAIR OF DAGGERS RUN ALONG THE BLADE** (Decade Daggers,
/// one cloud on a line, half as long as the blade), in the hand of a standing
/// figure: their middle is a third or more of the way from the hand to the
/// tip. Skips without `EDEN_GAME_DAT`.
///
/// Fails when a linked item's frames lack `spread_along_rows`: the particles
/// come out of the handle.
#[test]
fn a_dagger_in_the_hand_burns_along_its_blade() {
    use eden_assets::model::PoseMatrix;
    const DAGGER: u32 = 0x3_848b;
    /// A humanoid NPC (`agent_view`'s `EDEN_AGENTS` example).
    const CARRIER: u32 = 270_415;
    let Some(loader) = retail_loader() else {
        return;
    };
    let load = |key: &super::ModelKey| loader.load_key(key);
    let mut scene = AgentScene::default();
    let frames = [frame(1, CARRIER, 0.0), frame(2, DAGGER, 0.0)];
    scene.sync(load, &frames);
    assert!(scene.set_link(2, 1, super::link::LINK_1), "linked");
    for _ in 0..60 {
        scene.sync(load, &frames);
        scene.advance(1.0 / 60.0);
    }
    let (_, index) = scene.placement(2).expect("the dagger");
    let model = scene.model(index).expect("its model");
    let (low, high) = model.world_bounds_at(PoseMatrix::IDENTITY);
    // The hand holds the origin; the blade is the long end, along +y.
    assert!(high[1] > -2.0 * low[1], "{low:?} {high:?}");
    let hand = PoseMatrix {
        rows: scene.link_frame(1, super::link::LINK_1).expect("a hand"),
    };
    let (grip, tip) = (
        hand.transform_point([0.0; 3]),
        hand.transform_point([0.0, high[1], 0.0]),
    );
    let blade: Vec<f32> = tip.iter().zip(grip).map(|(t, g)| t - g).collect();
    let along: Vec<f32> = scene
        .cloud_draws(2)
        .iter()
        .flat_map(|draw| &draw.sprites)
        .map(|sprite| {
            let from = sprite.centre.iter().zip(grip).map(|(c, g)| c - g);
            from.zip(&blade).map(|(f, b)| f * b).sum::<f32>()
                / blade.iter().map(|b| b * b).sum::<f32>()
        })
        .collect();
    assert!(along.len() > 5, "live particles");
    let middle = along.iter().sum::<f32>() / along.len() as f32;
    assert!(
        (0.3..0.7).contains(&middle),
        "{middle} of the way to the tip"
    );
}

/// An agent is armed by its weapon sound byte (GWToolbox's `weapon_type != 0`),
/// not by its wield: a sword with a shield wields `'s'` but is armed; a shield
/// alone, a bundle and no item are not. Fails when armed is read from the wield
/// (unarmed and shield left out): the sword and shield agent is missing.
#[test]
fn an_agent_is_armed_by_its_weapon_sound_byte() {
    use super::AgentKinds;
    use super::wield::{
        DAMAGE_TYPE_DEFAULT, WIELD_SHIELD, WieldItem, item_type as t, weapon_sound, wield_of,
    };
    let item = |item_type| {
        Some(WieldItem {
            item_type,
            param: 0,
        })
    };
    // Made-up agents: (id, lead, off hand).
    let agents = [
        (1, item(t::SWORD), item(t::SHIELD)),
        (2, None, item(t::SHIELD)),
        (3, item(t::BUNDLE), None),
        (4, item(t::BOW), None),
        (5, None, None),
    ];
    let mut kinds = AgentKinds::default();
    for (id, lead, off) in agents {
        kinds.set_wield(id, wield_of(lead, off));
        kinds.set_weapon_sound(id, weapon_sound(lead, DAMAGE_TYPE_DEFAULT));
    }
    assert_eq!(kinds.wield(1), WIELD_SHIELD);
    assert_eq!(kinds.armed_agents().collect::<Vec<_>>(), [1, 4]);
    // The byte alone decides: any non-zero value is armed.
    kinds.set_weapon_sound(5, 0x0e);
    kinds.set_weapon_sound(4, 0);
    assert_eq!(kinds.armed_agents().collect::<Vec<_>>(), [1, 5]);
}

/// **A MODEL'S SOUND FOLLOWS ITS RECORD UNDER THE INSTANCE, AND GOES WITH
/// IT** -- the client keeps each model sound's local position and places it
/// under the instance again every frame, and closes the instance's sounds
/// with its model: an agent's ambient loop (`0x811`) sits at its record's
/// offset under the agent's root after the agent moved and turned (not at
/// the agent's position); a model swap on the same agent is a new instance
/// (the old one's sounds have no place; the new model starts its own), and
/// so is a despawn. Fails on sounds moved to the agent's position, the offset
/// placed once, or an old model's loop kept after a swap or a despawn.
#[test]
fn a_model_sound_follows_its_record_under_the_instance_and_goes_with_it() {
    use super::AMBIENT_SOUND_FLAGS;
    let load = |_: &super::ModelKey| {
        Ok(AgentModel::skeleton_with_sounds(
            crate::props::effects::tests::ambient_skeleton().into(),
            vec![Some(500), Some(777)],
        ))
    };
    let ambient = |scene: &AgentScene| {
        scene
            .model_sounds()
            .iter()
            .copied()
            .find(|s| s.flags == AMBIENT_SOUND_FLAGS)
    };
    let mut scene = AgentScene::default();
    scene.sync(load, &[frame(1, NPC, 0.0)]);
    scene.advance(0.016);
    let s = ambient(&scene).expect("the ambient loop starts");
    assert_eq!((s.file, s.local), (777, [10.0, 20.0, -30.0]));
    assert_eq!(s.position, [10.0, 20.0, -30.0]);
    let mut turned = frame(1, NPC, 50.0);
    turned.placement.facing = [1.0, 0.0];
    scene.sync(load, &[turned.clone()]);
    scene.advance(0.016);
    assert_eq!(ambient(&scene), None, "started once");
    assert_eq!(
        scene.sound_root(1, s.instance, s.local),
        Some([70.0, -10.0, -30.0])
    );
    let mut swapped = turned;
    swapped.kind = AgentKind::Npc {
        model_file_id: NPC + 1,
    };
    let report = scene.sync(load, &[swapped]);
    assert_eq!(report.despawned, [1], "the old model goes");
    assert_eq!(
        scene.sound_root(1, s.instance, s.local),
        None,
        "its sounds with it"
    );
    scene.advance(0.016);
    let new = ambient(&scene).expect("the new model's loop starts");
    assert_ne!(new.instance, s.instance);
    assert!(scene.sound_root(1, new.instance, new.local).is_some());
    scene.sync(load, &[]);
    assert_eq!(
        scene.sound_root(1, new.instance, new.local),
        None,
        "despawned"
    );
}

/// **A model whose default state hides every geoset loads, its geoset kept
/// and hidden by its track**: NPC model file 111902 has one geoset, one
/// sequence (`0..333333`) and one visibility track (parity 0, keys
/// `[0, 350000]`) naming that geoset. The track's visible segment starts past
/// the sequence's end, and the client's sequence time never leaves the
/// sequence, so the client keeps the instance and never shows the geoset.
/// Retail-gated (`EDEN_GAME_DAT`).
///
/// Fails on the NPC load refusing the model (`AgentModelError::Empty`), or the
/// geoset shown anywhere in its sequence.
#[test]
fn an_npc_whose_default_state_hides_every_geoset_keeps_it_hidden() {
    let Some((source, _archive)) = super::survey::open() else {
        return;
    };
    let model = AgentModel::load(
        &source,
        &AgentKind::Npc {
            model_file_id: 111_902,
        },
    );
    let model = model.expect("loads");
    assert_eq!(model.part_geosets(), [0], "its one geoset, kept");
    for tick in [0, 100_000, 333_332] {
        assert_eq!(model.vis_hidden_parts(tick), [0], "hidden at {tick}");
    }
}

/// **A worn piece's visibility lists hide its own parts alone**: item 2006
/// (sex 0, profession 8) names its geosets 1 and 4, which its track hides at
/// the start of sequence `0x30446e61`. The other files' geosets 1 stay.
/// Retail-gated (`EDEN_GAME_DAT`).
///
/// Fails on one file's lists read for every file's parts, or dropped for the
/// next file's.
#[test]
fn a_worn_pieces_visibility_lists_hide_its_own_parts_alone() {
    let Some((source, _archive)) = super::survey::open() else {
        return;
    };
    let worn = vec![crate::WornPiece {
        item_id: 2006,
        dye: None,
    }];
    let model = AgentModel::load(
        &source,
        &AgentKind::Player {
            appearance: 0x0080_0000,
            worn,
        },
    )
    .expect("loads");
    let skeleton = model.skeleton().expect("a skeleton");
    let start = (0..skeleton.sequence_count())
        .filter_map(|i| skeleton.sequence(i))
        .find(|s| s.id() == 0x3044_6e61)
        .expect("the sequence")
        .start();
    let geosets = model.part_geosets();
    let hidden = model.vis_hidden_parts(start);
    println!("geosets {geosets:?}, hidden parts {hidden:?}");
    let [one, four] = hidden[..] else {
        panic!("two parts: {hidden:?}");
    };
    assert_eq!((geosets[one], geosets[four]), (1, 4));
    assert_eq!(four - one, 3, "of one file");
    let others = (0..one).filter(|&i| geosets[i] == 1).count();
    assert!(others > 0, "another file has a geoset 1");
}

/// **An NPC's geoset that its default state hides and another sequence
/// shows is drawn by that sequence**: NPC model file 270415 hides geosets 3
/// and 4 at sequence 0's start; its sequence 8 (`0x8985e67a`) shows them at
/// tick `0x29b515`. The load keeps both and the per-frame latch hides them at
/// rest and shows them there. Retail-gated (`EDEN_GAME_DAT`).
///
/// Fails on the NPC load dropping the default-hidden geosets (no part can
/// show), or the latch not reading the parts' tracks.
#[test]
fn an_npcs_default_hidden_geoset_shows_under_the_sequence_that_shows_it() {
    let Some((source, _archive)) = super::survey::open() else {
        return;
    };
    let model = AgentModel::load(
        &source,
        &AgentKind::Npc {
            model_file_id: 270_415,
        },
    )
    .expect("loads");
    let geosets = model.part_geosets();
    let of = |geoset: u32| -> Vec<usize> {
        (0..geosets.len())
            .filter(|&i| geosets[i] == geoset)
            .collect()
    };
    let hidden: Vec<usize> = of(3).into_iter().chain(of(4)).collect();
    assert!(!hidden.is_empty(), "geosets 3 and 4 are decoded");
    let at_rest = model.vis_hidden_parts(model.rest_vis_tick());
    assert!(hidden.iter().all(|p| at_rest.contains(p)), "hidden at rest");
    let latch = model.vis_latch(0x29_b515).expect("its tracks name parts");
    assert!(
        hidden.iter().any(|&p| !model.part_vis_hidden(p, &latch)),
        "sequence 8 shows them"
    );
}

/// A skeleton chunk of one transform that turns a quarter about z from tick 0
/// to 1000, its action point 7 at x = 50, and a gadget's idle sequence over
/// those ticks.
fn turning_gadget_skeleton() -> std::sync::Arc<[u8]> {
    use eden_assets::model::{SKELETON_HEADER_LEN, SKELETON_VERSION, action_points};
    let mut c = vec![0_u8; SKELETON_HEADER_LEN];
    c[..4].copy_from_slice(&SKELETON_VERSION.to_le_bytes());
    // One sequence, one transform, one action point.
    for at in [0x18, 0x2c, 0x34] {
        c[at..][..4].copy_from_slice(&1_u32.to_le_bytes());
    }
    let floats = |c: &mut Vec<u8>, values: &[f32]| {
        for v in values {
            c.extend_from_slice(&v.to_le_bytes());
        }
    };
    c.extend_from_slice(&7_u32.to_le_bytes());
    floats(&mut c, &[50.0, 0.0, 0.0]);
    c.extend_from_slice(&[0; 8]);
    // The transform: its rest place, one point; then two rotation keys.
    floats(&mut c, &[0.0; 3]);
    c.extend_from_slice(&(1_u32 << action_points::TRANSFORM_ACTION_POINT_SHIFT).to_le_bytes());
    for keys in [0_u16, 2, 0] {
        c.extend_from_slice(&keys.to_le_bytes());
    }
    for tick in [0_i32, 1000] {
        c.extend_from_slice(&tick.to_le_bytes());
    }
    for turn in [0.0, std::f32::consts::FRAC_PI_2] {
        let (sin, cos) = (turn * 0.5_f32).sin_cos();
        floats(&mut c, &[0.0, 0.0, sin, cos]);
    }
    c.push(0);
    c.extend_from_slice(&super::gadget::SEQUENCE_DEACTIVATED.to_le_bytes());
    for tick in [0_i32, 1000] {
        c.extend_from_slice(&tick.to_le_bytes());
    }
    c.extend_from_slice(&[0; 10]);
    c.into()
}

/// **A gadget's action points follow its clip, as its geometry does**: a new
/// gadget holds its idle clip's end, a quarter turn on. Fails when
/// `placed_points` uses the animator alone (the point stays at its rest).
#[test]
fn a_gadgets_points_follow_its_clip() {
    let load = |_: &super::ModelKey| {
        Ok(AgentModel::of_clouds_on(
            Vec::new(),
            Some(turning_gadget_skeleton()),
        ))
    };
    let mut scene = AgentScene::default();
    scene.sync(load, &[frame(1, NPC, 100.0)]);
    assert_eq!(scene.point(1, 7), Some([150.0, 0.0, 0.0]), "at rest");
    assert!(scene.set_gadget(1, None), "a gadget");
    let turned = scene.point(1, 7).expect("the point");
    assert!((turned[0] - 100.0).abs() < 1e-3, "{turned:?}");
    assert!((turned[1].abs() - 50.0).abs() < 1e-3, "{turned:?}");
    assert_eq!(scene.points(1, 7), [turned]);
}
