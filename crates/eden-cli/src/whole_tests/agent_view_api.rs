//! From `agent_view/api.rs`.

use eden_client::agent_model::world_flags::{HERO_2_FLAG_MODEL, PARTY_FLAG_MODEL};
use eden_client::maps::compass::flags::FLAG_SLOTS;

use crate::map_load::content::MapAgentsFrom;
use crate::ui_flow::session_world::SessionWorld;

/// The compass's flag points reach the world of a real map: the party
/// flag and hero 2's stand as their models on the map's height, a
/// cleared one goes.
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB), not present in CI or on a machine without the game"]
fn the_compass_flags_stand_in_the_world() {
    if std::env::var_os(crate::ui_demo::GAME_DAT_ENV).is_none() {
        assert!(
            std::env::var("EDEN_REQUIRE_GAME_DAT").as_deref() != Ok("1"),
            "EDEN_REQUIRE_GAME_DAT=1 and EDEN_GAME_DAT is not set"
        );
        println!("SKIPPED -- NOT A PASS: set EDEN_GAME_DAT to a copy of the retail archive");
        return;
    }
    let (loader, surfaces, foliage_chain) =
        crate::ui_flow::world_loaders().expect("the archive opens");
    let entry = crate::ui_flow::mock_map();
    let content = crate::map_load::content::load_map_content_with(
        entry.map_file_id,
        &loader,
        &surfaces,
        Some(&foliage_chain),
        Some((entry.spawn[0], entry.spawn[1])),
        MapAgentsFrom::Session(SessionWorld::default()),
        &eden_client::load_progress::LoadProgress::new(),
    )
    .expect("the mock map loads");
    let [x, y] = entry.spawn;
    let mut points = [None; FLAG_SLOTS];
    points[0] = Some([x, y]);
    points[2] = Some([x + 100.0, y]);
    crate::agent_view::api::set_world_flags(Some(&content), &points);
    let pick = crate::agent_view::api::map_pick(Some(&content)).expect("the map's ground pick");
    let height = |p: [f32; 2]| {
        pick.altitude(
            eden_pathing::MapPoint::new(p[0], p[1], 0),
            eden_client::pick::POINT_RADIUS,
        )
    };
    let ghosts = crate::agent_view::api::world_flag_ghosts(Some(&content));
    assert_eq!(
        ghosts,
        [
            (0, PARTY_FLAG_MODEL, [x, y, height([x, y])]),
            (2, HERO_2_FLAG_MODEL, [x + 100.0, y, height([x + 100.0, y])]),
        ]
    );
    points[0] = None;
    crate::agent_view::api::set_world_flags(Some(&content), &points);
    assert_eq!(
        crate::agent_view::api::world_flag_ghosts(Some(&content)).len(),
        1
    );
}
