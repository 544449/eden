//! From `world_ui/tests.rs`.

#![allow(clippy::expect_used, clippy::indexing_slicing, reason = "a test")]

use eden_ui::game::test_support::{stepped_resources as res, stepped_tree};

use crate::ui_demo::Content;
use crate::world_ui::WorldUi;

/// One synthetic agent for the name tags.
fn tag_agent(id: u32, position: [f32; 3]) -> crate::world_ui::TagAgent {
    crate::world_ui::TagAgent {
        id,
        position,
        height: 0.0,
        facing: [1.0, 0.0],
        hovered: false,
        selected: false,
        player: false,
        name: None,
        plate: None,
        kind: Some(eden_client::agent_model::AgentKind::Npc {
            model_file_id: 270_415,
        }),
        pickable: true,
    }
}

/// Eye 100 above the origin, looking along `+y`.
fn tag_camera() -> eden_client::pick::PickCamera {
    eden_client::pick::PickCamera {
        eye: [0.0, 0.0, -100.0],
        target: [0.0, 100.0, -100.0],
        up: [0.0, 0.0, -1.0],
        fov_y_radians: 1.0,
        aspect: 1.0,
        far: 48_000.0,
    }
}

/// The world takes over from the loading screen: it is built on the world's
/// layer already closed, so it fades out over the world (and the window keeps
/// drawing for it); nothing is asked of the shell.
#[test]
fn the_loading_screen_fades_out_over_the_world() {
    use eden_client::session::flow::GameJoin;
    use eden_client::ui_missions::MissionNames;
    use eden_ui::game::screens::loading::LoadingPhase;

    let mut res = res();
    let mut tree = stepped_tree([1280, 800]);
    let mut ui = WorldUi::default();
    assert!(!ui.animating());
    let join = GameJoin {
        map_id: 449,
        mission_map: None,
        server: None,
        territory: None,
        prebuilt: false,
    };
    let spec = crate::loading::spec_for(join, &MissionNames::empty());
    ui.fade_loading(&mut tree, &mut res, &spec);
    ui.after_input(&mut tree, &mut res);
    assert_eq!(ui.loading.phase(), Some(LoadingPhase::Fading));
    assert!(ui.animating(), "the window keeps drawing for the fade");
    assert_eq!(ui.take_requests(), []);
}

/// A hit's contact "dead" (no health left after the damage notify) reads the
/// health after the hit. `pump_items` applies the damage to the bars before the
/// cast feed's `Damage` view reaches `agent_view` next frame, through
/// `name_tags`' look health: 0.15 hit by −0.10 is 0.05 there, alive. Fails when
/// the hit is added to the look health again.
#[test]
fn a_hits_contact_dead_reads_the_health_after_the_hit() {
    use eden_client::agent_stats::notify::{DAMAGE, HEALTH, MAX_HEALTH};
    use eden_client::ui_strings::StringService;
    use eden_link::game::ItemMessage;
    const OWN: u32 = 7;
    const FOE: u32 = 9;
    const HIT: f32 = -0.10;
    let notify = |id, value, float| ItemMessage::AgentNotify {
        id,
        agent: FOE,
        src: OWN,
        value,
        float,
    };
    let mut res = res();
    let mut tree = stepped_tree([1280, 800]);
    let mut service = StringService::unavailable();
    let mut ui = WorldUi::default();
    ui.pump_items(
        vec![
            notify(MAX_HEALTH, 480, false),
            notify(HEALTH, 0.15f32.to_bits(), true),
        ],
        &mut tree,
    );
    ui.pump_items(vec![notify(DAMAGE[0], HIT.to_bits(), true)], &mut tree);
    let view = crate::world_ui::TagView {
        camera: tag_camera(),
        viewpoint: None,
        viewpoint_plane: 0,
        own: None,
        agents: vec![tag_agent(FOE, [0.0, 500.0, -102.0])],
        table: Vec::new(),
    };
    ui.frame(&mut tree, &mut res, &mut service, Some(&view));
    let health = ui.agent_types().get(&FOE).map(|t| t.health);
    assert!(
        health.is_some_and(|h| (h - 0.05).abs() < 1e-6),
        "post-hit: {health:?}"
    );
    assert!(!crate::agent_view::effects::contact_dead(health));
    assert!(
        crate::agent_view::effects::contact_dead(Some(0.0)),
        "a kill"
    );
}
