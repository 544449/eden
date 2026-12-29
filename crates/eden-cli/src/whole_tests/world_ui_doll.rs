//! From `world_ui/doll.rs`.

#![allow(clippy::expect_used, reason = "a test")]

use eden_client::agent_model::AgentKind;

use crate::ui_viewport_scene::DollCamera;

/// The share of the frame's height every point stands at, least and
/// most, seen from `eye` to `target` through a view `fov_y` high.
fn seen(points: &[[f32; 3]], eye: [f32; 3], target: [f32; 3], fov_y: f32) -> [f32; 2] {
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let to = |p: [f32; 3]| [p[0] - eye[0], p[1] - eye[1], p[2] - eye[2]];
    let unit = |v: [f32; 3]| v.map(|c| c / dot(v, v).sqrt());
    let ahead = unit(to(target));
    // Game up is −Z: what is left of it square to the line of sight.
    let up = unit([
        ahead[2] * ahead[0],
        ahead[2] * ahead[1],
        ahead[2] * ahead[2] - 1.0,
    ]);
    points.iter().fold([f32::MAX, f32::MIN], |[low, high], &p| {
        let p = to(p);
        let share = 0.5 - 0.5 * dot(p, up) / dot(p, ahead) / (fov_y * 0.5).tan();
        [low.min(share), high.max(share)]
    })
}

/// The Inventory's figure, hat and cape included, stands between the
/// buttons over its head and those over its feet: the shortest and the
/// tallest character, at two interface sizes and in another window size,
/// turned any way, over its idle. **Fails if** a head or a foot reaches
/// behind a button, or the room is not taken from the placed frames.
#[test]
#[ignore = "reads EDEN_GAME_DAT; a device"]
fn the_inventorys_figure_stands_between_its_buttons() {
    use crate::ui_demo::{Content as _, GameScene};
    use crate::ui_shot::{script, settle};
    use crate::world_ui::WorldUi;
    use eden_client::armory::style::{StyleChange, restyle};
    use eden_ui::game::UiScaleLevel;
    if !crate::ui_demo::real_data::present() {
        return;
    }
    let Some(mut gpu) = crate::gpu_test::or_skip("the inventory's figure", || {
        eden_render::OffscreenUi::headless_with_viewports([1280, 800])
    }) else {
        return;
    };
    let demo = eden_client::agent_model::synthetic::demo_scene::demo_kinds();
    let Some(AgentKind::Player { appearance, worn }) = demo.into_iter().next() else {
        panic!("the demo player");
    };
    for (level, window) in [
        (UiScaleLevel::Normal, [1280, 800]),
        (UiScaleLevel::Level4, [1280, 800]),
        (UiScaleLevel::Normal, [900, 480]),
    ] {
        let mut scene = GameScene::open(window, level, WorldUi::build).expect("the scene");
        let page = scene
            .shot_pages()
            .iter()
            .position(|p| *p == "inventory_doll");
        script(&mut scene, page.expect("the page"));
        for height in [-8, 7] {
            let word = restyle(appearance, StyleChange::Height(height)).expect("a height");
            let kind = AgentKind::Player {
                appearance: word,
                worn: worn.clone(),
            };
            scene.with_content_strings(|ui: &mut WorldUi, _, _, _| {
                ui.set_doll_subject(Some(kind.into()));
            });
            let (frame, ..) = settle(&mut scene);
            scene
                .feed_viewports(gpu.viewports(), &frame)
                .expect("the doll");
            scene.with_content_strings(|ui: &mut WorldUi, _, _, _| {
                let [top, bottom] = ui.doll.room.expect("its buttons");
                assert!(top > 0.0 && bottom < 1.0, "{top}..{bottom}");
                let viewports = gpu.viewports().expect("viewports");
                let doll = ui.doll.doll.as_mut().expect("the doll");
                let mut whole = [f32::MAX, f32::MIN];
                for second in 0..6 {
                    let points = doll.vertices();
                    assert!(!points.is_empty(), "no figure");
                    for turn in 0..12u8 {
                        let camera = DollCamera {
                            yaw: std::f32::consts::FRAC_PI_2
                                + f32::from(turn) * std::f32::consts::FRAC_PI_6,
                            ..DollCamera::default()
                        };
                        doll.set_camera(viewports, camera).expect("the turn");
                        let (pose, fov_y) = doll.view().expect("a view");
                        let [low, high] = seen(&points, pose.eye, pose.target, fov_y);
                        if second == 0 && turn % 3 == 0 {
                            println!(
                                "{level:?} {window:?} height {height} s{second} turn {turn}: \
                                 {low:.4}..{high:.4} in {top:.4}..{bottom:.4}, fov {fov_y:.4}"
                            );
                        }
                        whole = [whole[0].min(low), whole[1].max(high)];
                    }
                    doll.run(1);
                }
                // With its window shut the figure rests, and moves again
                // with it open.
                for (open, rests) in [(false, true), (true, false)] {
                    let doll = ui.doll.doll.as_ref().expect("the doll");
                    let before = doll.vertices();
                    for _ in 0..3 {
                        std::thread::sleep(std::time::Duration::from_millis(20));
                        let slots = if open { &frame.viewports[..] } else { &[] };
                        let frame = crate::ui_demo::ViewportFrameInput {
                            events: &[],
                            scene_textures: &[],
                            viewports: slots,
                            dt: 0.1,
                        };
                        ui.feed_viewports(viewports, &frame).expect("a frame");
                    }
                    let doll = ui.doll.doll.as_ref().expect("the doll");
                    assert_eq!(doll.vertices() == before, rests, "open: {open}");
                }
                assert!(
                    whole[0] >= top && whole[1] <= bottom,
                    "{level:?} {window:?} height {height}: {whole:?} in {top}..{bottom}"
                );
            });
        }
    }
}

/// A UI whose renderer was lost draws its dolls on the next one, a
/// device of its own: every doll window's, at the turn it had, and the
/// posse's. (No archive: a doll is the placeholder, and a posse doll is
/// "nothing", which removes its slot.) Fails if a host still says
/// "shown", or the worker still builds on the lost device.
#[test]
#[ignore = "a device"]
fn a_new_renderer_gets_every_doll_again() {
    use crate::ui_demo::{Content as _, ViewportFrameInput};
    use crate::ui_viewport_scene::doll_worker::DollWorker;
    use crate::world_ui::WorldUi;
    use eden_render::{OffscreenUi, UiRect, ui::UiSegment};
    use eden_ui::game::ViewportId;
    const POSSE: ViewportId = ViewportId(7424);
    const SIDE: u32 = 64;
    let device = || {
        crate::gpu_test::or_skip("the dolls after a lost device", || {
            OffscreenUi::headless_with_viewports([SIDE; 2])
        })
    };
    let (Some(mut lost), Some(mut next)) = (device(), device()) else {
        return;
    };
    let npc = AgentKind::Npc { model_file_id: 1 };
    let player = AgentKind::Player {
        appearance: 0,
        worn: Vec::new(),
    };
    let mut ui = WorldUi::default();
    ui.doll_worker = DollWorker::new(None, |_| None);
    ui.doll_worker.wait_for_stills();
    for host in [
        &mut ui.doll,
        &mut ui.armory_doll,
        &mut ui.tabard_doll,
        &mut ui.hair_doll,
        &mut ui.dye_doll,
        &mut ui.merc_doll,
    ] {
        host.wanted = Some(player.clone().into());
    }
    let scenes = [
        eden_ui::game::inventory::equipment::INVENTORY_DOLL,
        eden_ui::game::armory::ARMORY_DOLL,
        eden_ui::game::vendor::guild_tabard::TABARD_DOLL,
        eden_ui::game::hair_stylist::HAIR_DOLL,
        eden_ui::game::dye::DYE_DOLL,
        eden_ui::game::mercenary_roster::MERC_DOLL,
    ];
    let feed = |ui: &mut WorldUi, on: &mut OffscreenUi| {
        ui.posse_dolls
            .set_subjects(vec![(POSSE, Some(npc.clone()))]);
        let viewports = on.viewports().expect("viewports");
        // Stands in for the posse scene: a build removes it.
        viewports.set_solid(POSSE.0, [1.0; 4]);
        let frame = ViewportFrameInput {
            events: &[],
            scene_textures: &[],
            viewports: &[],
            dt: 0.0,
        };
        ui.feed_viewports(viewports, &frame).expect("a frame");
        (
            scenes.map(|id| viewports.contains(id.0)),
            viewports.contains(POSSE.0),
        )
    };
    assert_eq!(feed(&mut ui, &mut lost), ([true; 6], false));
    let turned = DollCamera {
        yaw: 2.5,
        ..DollCamera::default()
    };
    let doll = ui.doll.doll.as_mut().expect("the doll");
    doll.set_camera(lost.viewports().expect("viewports"), turned)
        .expect("the turn");

    drop(lost);
    ui.new_renderer();
    assert_eq!(feed(&mut ui, &mut next), ([true; 6], false));
    let camera = ui
        .doll
        .doll
        .as_ref()
        .map(crate::ui_viewport_scene::Doll::camera);
    assert_eq!(camera, Some(turned), "the turn it had");
    let whole = UiRect::covering([SIDE; 2]);
    for id in scenes {
        let slot = UiSegment::Scene {
            id: id.0,
            viewport: whole,
            clip: whole,
        };
        let pixels = next
            .render_segments([0.0, 0.0, 1.0, 1.0], &[], &[slot])
            .expect("drawn on the new device");
        let (texels, _) = pixels.as_chunks::<4>();
        assert!(texels.iter().any(|t| *t != [0, 0, 255, 255]), "{id:?}");
    }
}
