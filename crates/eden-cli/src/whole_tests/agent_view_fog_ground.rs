//! A plain viewer (no
//! `EDEN_AGENTS`, no `EDEN_CLICK`) keeps the map's heightfield, so the air
//! fog's base is the ground under the focus, not the free camera's focus.

/// Kamadan, Jewel of Istan's map file (`map_catalog.rs`: `214476,449`).
const KAMADAN_FILE: u32 = 214_476;

/// With no agent set, `fog_ground` reads the map's own heightfield at its
/// centre and agrees with that heightfield; the agents' own reader
/// (`terrain_altitude`) still has none.
///
/// Fails when the no-agents return has no ground (`MapAgents::default()`).
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB), not present in CI or on a machine without the game"]
fn a_plain_viewer_keeps_the_ground_for_the_fog() {
    if std::env::var_os(crate::ui_demo::GAME_DAT_ENV).is_none() {
        assert!(
            std::env::var("EDEN_REQUIRE_GAME_DAT").as_deref() != Ok("1"),
            "EDEN_REQUIRE_GAME_DAT=1 and EDEN_GAME_DAT is not set"
        );
        println!("SKIPPED -- NOT A PASS: set EDEN_GAME_DAT to a copy of the retail archive");
        return;
    }
    assert!(
        std::env::var_os(crate::agent_view::offline_set::AGENTS_ENV).is_none()
            && std::env::var_os(crate::agent_view::offline_set::CLICK_ENV).is_none(),
        "the plain viewer's path: run without EDEN_AGENTS / EDEN_CLICK"
    );
    let (loader, _, _) = crate::ui_flow::world_loaders().expect("the archive opens");
    let map = loader.map(KAMADAN_FILE);
    let terrain = map.terrain().expect("Kamadan has terrain");
    let agents = crate::agent_view::offline_set::load(KAMADAN_FILE, terrain, None, &loader, &[]);
    let centre = crate::agent_view::offline_set::map_centre(terrain);
    let want = eden_base::ground::Ground::of(terrain)
        .position((centre[0], centre[1]))
        .map(|[_, _, z]| z);
    assert!(want.is_some(), "the centre is on the grid");
    assert_eq!(agents.fog_ground(centre), want);
    assert!(agents.inner.is_none(), "no agent set");
}
