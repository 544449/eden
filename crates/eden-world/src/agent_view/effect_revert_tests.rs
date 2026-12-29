//! What the agent view leaves on its parts in the scene: a despawned agent's
//! hover is taken off before they are pooled (the next agent of that model
//! must not draw with it), and a detached view leaves them hidden. And what a
//! new device's empty scene gets back. Needs the retail archive and a Vulkan
//! device.

use eden_client::agent_model::{AgentFrame, AgentKind, Placement};

use super::Live;

/// The map the stage loads on.
const MAP: u32 = 289_960;
/// An NPC model whose materials the hover effect restages.
const MODEL: u32 = 270_415;

fn frame(id: u32) -> AgentFrame {
    let model_file_id = MODEL;
    frame_of(id, AgentKind::Npc { model_file_id })
}

fn frame_of(id: u32, kind: AgentKind) -> AgentFrame {
    AgentFrame {
        agent_id: id,
        kind,
        placement: Placement {
            position: [0.0; 3],
            facing: [1.0, 0.0],
            scale: 1.0,
        },
        state: None,
        wield: 3,
        cape: None,
    }
}

/// Each drawn part's stage program and pass counts, in part order.
type Programs = Vec<Option<(Option<eden_render::StageProgram>, usize, usize)>>;

fn programs(live: &Live, scene: &eden_render::Scene, agent: u32) -> Programs {
    live.layer
        .parts_of(agent)
        .into_iter()
        .map(|(_, part)| scene.part_program(part))
        .collect()
}

/// The stage and its agent view, or `None` without the archive or a device.
fn stage() -> Option<(eden_render::offscreen_map::OffscreenMap, super::MapAgents)> {
    stage_on(MAP)
}

/// [`stage`] on `map`.
fn stage_on(map: u32) -> Option<(eden_render::offscreen_map::OffscreenMap, super::MapAgents)> {
    let shot = target()?;
    let maps = crate::map_load::loaders::map_loader().expect("the map loader");
    let decoded = maps.map(map);
    let terrain = decoded.terrain().expect("the map's terrain");
    let agents = super::offline_set::load_stage(map, terrain, &maps, None, None);
    Some((shot, agents))
}

/// A device's empty scene, or `None` without the archive or a device.
fn target() -> Option<eden_render::offscreen_map::OffscreenMap> {
    let required = std::env::var("EDEN_REQUIRE_GAME_DAT").as_deref() == Ok("1");
    if std::env::var_os(eden_base::run_env::GAME_DAT_ENV).is_none() {
        assert!(
            !required,
            "EDEN_REQUIRE_GAME_DAT=1 and EDEN_GAME_DAT is not set"
        );
        println!("SKIPPED -- NOT A PASS: set EDEN_GAME_DAT to a copy of the retail archive");
        return None;
    }
    let shot = eden_render::offscreen_map::OffscreenMap::headless(
        [64, 64],
        eden_mapdraw::map_controls::map_scene_camera(),
        eden_render::light::rig_uniform(),
    );
    match shot {
        Ok(shot) => Some(shot),
        Err(error) => {
            println!("SKIPPED -- NOT A PASS: no Vulkan device ({error})");
            None
        }
    }
}

/// One frame of the agent view: `frames` stepped and posed into `scene`.
fn step(
    live: &mut Live,
    inner: &super::Inner,
    scene: &mut eden_render::Scene,
    frames: &[AgentFrame],
) {
    let view = super::input::ClickView {
        camera: super::PickCamera {
            eye: [0.0, -500.0, -300.0],
            target: [0.0; 3],
            up: eden_base::run_env::MAP_GAME_UP,
            fov_y_radians: 1.0,
            aspect: 1.0,
            far: eden_render::camera::CLIENT_Z_FAR,
        },
        window: [64, 64],
    };
    live.prepared = Some((frames.to_vec(), 0.1));
    live.step(inner, scene, &view, (false, None))
        .expect("a frame of the agent view");
}

/// **After a lost device the same view draws into another device's empty
/// scene.** Its agents are drawn there again two frames later, a dead one
/// still dead, with the map's environment cube; the walk keeps the map's
/// navmesh and the camera its sight.
///
/// **Fails if** the view goes on posing parts the scene does not have, or if
/// [`Live::rebuilt`] leaves out what only the map's load or a single message
/// sets.
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB) and a Vulkan device"]
fn another_device_draws_the_same_agents() {
    use eden_client::agent_model::death::STATUS_DEAD;
    const CUBE: u32 = 0x7fff_fff0;
    let (Some((mut lost, agents)), Some(mut shot)) = (stage(), target()) else {
        return;
    };
    let maps = crate::map_load::loaders::map_loader().expect("the map loader");
    let inner = agents.inner.as_ref().expect("the agent loader opens");
    let mut live = inner.live.borrow_mut();
    let navmesh = eden_pathing::navmesh::Navmesh::new(maps.path_map(MAP).expect("a path map"));
    live.session_player.set_navmesh(Some(navmesh));
    // The map has no cube of its own.
    live.env_cube = Some(eden_client::agent_model::model::CubeTexture {
        file_id: CUBE,
        width: 1,
        height: 1,
        faces: vec![vec![0xff; 4]; 6],
    });
    let sight = live.sight.clone();
    assert!(!sight.states().is_empty(), "the map's sight");

    let scene = lost.scene();
    step(&mut live, inner, scene, &[frame(1)]);
    live.world.cast(&eden_client::casting::CastView::Status {
        agent: 1,
        status: STATUS_DEAD,
    });
    step(&mut live, inner, scene, &[frame(1)]);
    let base = programs(&live, scene, 1);
    let fall = live.world.sequence_id(1);
    assert!(!base.is_empty() && base.iter().all(Option::is_some));
    assert!(live.uploaded_cubes.contains_key(&CUBE), "the cube is there");

    let scene = shot.scene();
    step(&mut live, inner, scene, &[frame(1)]);
    step(&mut live, inner, scene, &[frame(1)]);
    assert_eq!(programs(&live, scene, 1), base, "drawn on the new device");
    let mut missing = Vec::new();
    if live.world.status_word(1) & STATUS_DEAD == 0 || live.world.sequence_id(1) != fall {
        missing.push("the dead agent's state");
    }
    if !live.uploaded_cubes.contains_key(&CUBE) {
        missing.push("the map's environment cube");
    }
    let world = eden_session::session_world::SessionWorld::default();
    if live.session_player.navmesh(&world).is_none() {
        missing.push("the walk's navmesh");
    }
    if live.sight != sight {
        missing.push("the camera's sight");
    }
    assert!(missing.is_empty(), "lost with the device: {missing:?}");
}

/// Hover agent 1, let it despawn while hovered, spawn agent 2 of the same
/// model: agent 2's (pooled) parts carry the model's own programs, not the
/// hover's. **Fails if** the despawn's revert looks the model up after the
/// scene has forgotten the agent again.
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB) and a Vulkan device"]
fn a_despawned_agents_hover_does_not_reach_the_next_agent_of_its_model() {
    let Some((mut shot, agents)) = stage() else {
        return;
    };
    let inner = agents.inner.as_ref().expect("the agent loader opens");
    let mut live = inner.live.borrow_mut();
    let scene = shot.scene();

    live.sync(inner, scene, &[frame(1)], false)
        .expect("spawn 1");
    assert!(!live.layer.parts_of(1).is_empty(), "agent 1 is drawn");
    let base = programs(&live, scene, 1);
    live.forced_hover = Some(1);
    live.effect_frame(inner, scene, 0.0).expect("hover 1");
    assert_ne!(
        programs(&live, scene, 1),
        base,
        "the hover restages model {MODEL}"
    );
    // Agent 1 leaves while hovered; agent 2 of the same model arrives.
    live.sync(inner, scene, &[], false).expect("despawn 1");
    live.sync(inner, scene, &[frame(2)], false)
        .expect("spawn 2");
    assert_eq!(
        programs(&live, scene, 2),
        base,
        "agent 2 draws model {MODEL} without agent 1's hover"
    );
}

/// **A HIT'S FLASH ENDS**, also on a pet whose fur is blended: there the flash
/// is a pass of its own, which must go with it. The crane's is a stage.
///
/// Fails when `StageMapper::apply_lit` leaves the later passes when the program
/// has none: the pet stays red.
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB) and a Vulkan device"]
fn a_hits_flash_leaves_nothing_behind() {
    let Some((mut shot, agents)) = stage() else {
        return;
    };
    let inner = agents.inner.as_ref().expect("the agent loader opens");
    let mut live = inner.live.borrow_mut();
    let scene = shot.scene();
    let pet = AgentKind::CompositeNpc {
        skeleton_file_id: 183_403,
        parts: vec![184_575],
    };

    live.sync(inner, scene, &[frame(1), frame_of(2, pet)], false)
        .expect("spawn");
    let base = [1, 2].map(|id| programs(&live, scene, id));
    let later = |programs: &Programs| -> usize { programs.iter().flatten().map(|p| p.1).sum() };
    assert_eq!(base.each_ref().map(later), [0, 0]);
    live.highlight(1);
    live.highlight(2);
    live.effect_frame(inner, scene, 0.0).expect("hit");
    let red = [1, 2].map(|id| programs(&live, scene, id));
    assert!(red[0] != base[0] && later(&red[1]) > 0, "{red:?}");
    live.effect_frame(inner, scene, 1.0).expect("a second on");
    assert_eq!([1, 2].map(|id| programs(&live, scene, id)), base);
}

/// A detached view hides the agents once: from its second frame on nothing
/// in the scene's placements moves, and the frame it ends shows what the
/// clip shows. [`MODEL`] has geosets its rest state hides.
///
/// **Fails if** a clip's visibility is still applied while the view is
/// detached (each frame then shows and hides the parts again), or if leaving
/// it shows a part the clip hides.
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB) and a Vulkan device"]
fn a_detached_view_hides_the_agents_once() {
    let Some((mut shot, agents)) = stage() else {
        return;
    };
    let inner = agents.inner.as_ref().expect("the agent loader opens");
    let mut live = inner.live.borrow_mut();
    let scene = shot.scene();
    let hidden = |live: &Live, scene: &eden_render::Scene| -> Vec<Option<bool>> {
        let parts = live.layer.parts_of(1);
        parts.iter().map(|&(_, p)| scene.is_hidden(p)).collect()
    };

    live.sync(inner, scene, &[frame(1)], false).expect("spawn");
    let attached = hidden(&live, scene);
    assert!(
        attached.contains(&Some(true)) && attached.contains(&Some(false)),
        "the clip hides some parts of model {MODEL}: {attached:?}"
    );

    live.set_detached(true);
    live.sync(inner, scene, &[frame(1)], false)
        .expect("detached");
    let serial = scene.placement_serial();
    live.sync(inner, scene, &[frame(1)], false)
        .expect("detached again");
    assert!(hidden(&live, scene).iter().all(|&h| h == Some(true)));
    assert_eq!(scene.placement_serial(), serial, "nothing moved");

    live.set_detached(false);
    live.sync(inner, scene, &[frame(1)], false).expect("back");
    assert_eq!(hidden(&live, scene), attached);
}

/// **Better nothing than a white wall**: an effect's part whose program is
/// refused, with no stage program to fall back on, is hidden and stays so;
/// its other parts are shown. A character's is left alone.
///
/// Fails when `upload_model` does not hide them, or `hide_vis_parts` ignores
/// `undrawn`.
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB) and a Vulkan device"]
fn an_effects_haze_is_hidden() {
    let Some((mut shot, agents)) = stage() else {
        return;
    };
    let inner = agents.inner.as_ref().expect("the agent loader opens");
    let mut live = inner.live.borrow_mut();
    let scene = shot.scene();
    let mut hidden = |id: u32, model_file_id: u32| {
        let mut haze = frame(id);
        haze.kind = AgentKind::Npc { model_file_id };
        for _ in 0..2 {
            live.sync(inner, scene, std::slice::from_ref(&haze), false)
                .expect("a frame");
        }
        let (model, _) = live.world.vis_latch(id).expect("its tracks show parts");
        let ids = live.layer.part_ids(id);
        let parts = (0..model.len()).map(|i| {
            let post = model.part_dx9s(i).is_some_and(|t| t.post_surface);
            (post, scene.is_hidden(ids[i]) == Some(true))
        });
        parts.collect::<Vec<_>>()
    };
    // A haze and two other parts; Burning Ground's one part.
    let effect = hidden(super::GHOST_ID_BASE + 7, 299_542);
    assert_eq!(effect, [(true, true), (false, false), (false, false)]);
    assert_eq!(hidden(1, 283_921), [(true, false)], "a character's");
}

/// **An agent that goes from a map that does not halve its shader light to one
/// that does, and back, is lit as each map says**, and still so after a lost
/// device. **Fails if** the map's level does not reach the agents' mapper, or
/// [`Live::rebuilt`] drops it.
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB) and a Vulkan device"]
fn an_agent_takes_each_maps_own_halving() {
    /// A level 2 map.
    const LOW: u32 = 165_811;
    for (map, halved) in [(MAP, false), (LOW, true), (MAP, false)] {
        let Some((mut shot, agents)) = stage_on(map) else {
            return;
        };
        let inner = agents.inner.as_ref().expect("the agent loader opens");
        let mut live = inner.live.borrow_mut();
        for device in 0..2 {
            live.sync(inner, shot.scene(), &[frame(1)], false)
                .expect("the agent spawns");
            let mapper = live.dx9s.as_ref().expect("a mapper under the scene's rig");
            assert_eq!(mapper.halves(), halved, "map {map}, device {device}");
            let rebuilt = live.rebuilt();
            *live = rebuilt;
        }
    }
}
