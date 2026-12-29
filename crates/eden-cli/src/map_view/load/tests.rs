use super::{PartsWait, ScreenStep, agents_from, reupload_wanted, screen_step};
use crate::map_load::content::MapAgentsFrom;
use crate::ui_flow::session_world::SessionWorld;

/// The session's own map change draws the session's world; a list click (or a
/// viewer with no session) draws the viewer's agents, and so does `EDEN_AGENTS`
/// (its player walks).
#[test]
fn a_session_map_change_draws_the_sessions_agents() {
    let world = SessionWorld::default();
    assert!(matches!(
        agents_from(true, Some(&world), false),
        MapAgentsFrom::Session(w) if w.shares(&world)
    ));
    assert!(matches!(
        agents_from(false, Some(&world), false),
        MapAgentsFrom::Viewer
    ));
    assert!(matches!(
        agents_from(true, None, false),
        MapAgentsFrom::Viewer
    ));
    assert!(matches!(
        agents_from(true, Some(&world), true),
        MapAgentsFrom::Viewer
    ));
}

/// The session moves the player to a map the archive does
/// not have; the load fails at the map file, and the previous map is no longer
/// the viewer's content, with the failure said.
///
/// Fails when `map_load_failed` keeps `content`: the old map stays.
#[test]
#[ignore = "reads EDEN_GAME_DAT"]
fn a_failed_session_map_load_drops_the_previous_map() {
    use eden_platform::SurfaceHandler as _;
    if std::env::var_os(crate::ui_demo::GAME_DAT_ENV).is_none() {
        println!("SKIPPED -- NOT A PASS: set EDEN_GAME_DAT to a copy of the retail archive");
        return;
    }
    let (loader, surfaces, foliage_chain) =
        crate::ui_flow::world_loaders().expect("the archive opens");
    let shown = crate::map_load::content::load_map_content_with(
        289_960,
        &loader,
        &surfaces,
        None,
        None,
        MapAgentsFrom::Viewer,
        &eden_client::load_progress::LoadProgress::default(),
    )
    .expect("the map loads");
    let loaders = std::sync::Arc::new(crate::map_view::MapLoaders {
        loader,
        surfaces,
        foliage_chain,
    });
    let mut view = crate::MapView::new(loaders, Some(shown), None, egui::Context::default());
    // A file id no archive holds.
    let missing = 0x7fff_fff0;
    view.load_session_map(
        eden_client::session::flow::MapEntry {
            map_file_id: missing,
            spawn: [0.0, 0.0],
            plane: 0,
        },
        None,
    );
    let began = std::time::Instant::now();
    loop {
        let _ = view.frame(egui::RawInput::default());
        if view.session_pending.is_none() && view.loading.is_none() {
            break;
        }
        assert!(began.elapsed().as_secs() < 60, "the load never ended");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(view.content.is_none(), "the previous map is dropped");
    let status = view.list.status.clone().unwrap_or_default();
    assert!(
        status.contains(&missing.to_string()) && status.contains("could not load"),
        "{status}"
    );
}

/// **The next instance of the same map file shares the shown map's decode**
/// (ground, props, foliage: the same allocations) and loads what an instance
/// changes: its own spawn, and the light a fresh load of it has. A map decoded
/// under another texture pack list is shared in nothing.
///
/// **Fails if** a same-file switch decodes the map again, keeps the old
/// instance's spawn or light, or shows pictures of a dropped pack.
#[test]
#[ignore = "reads EDEN_GAME_DAT"]
fn the_same_map_file_again_shares_the_shown_maps_decode() {
    // A decode is shared only under the render switches it was made under
    // (`ReuseKey`), and the switches are process-wide: a UI test beside this
    // one hands its options over. The options' own values first (a later
    // same-value set moves nothing), then the claims are checked on a run
    // no other test moved them in.
    crate::options::export_env();
    let held = (0..SHARE_TRIES).any(|_| shares_once());
    assert!(held, "the render switches never held still over a run");
}

/// How many runs [`the_same_map_file_again_shares_the_shown_maps_decode`]
/// takes before it gives up on one under unmoved switches.
const SHARE_TRIES: usize = 5;

/// One run of the sharing claims; `false` (nothing asserted after it) when
/// a render switch moved during it.
fn shares_once() -> bool {
    use crate::map_load::content::{
        DecodedMap, MapContent, load_map_content_from, load_map_content_with,
    };
    use std::sync::Arc;
    // Before the first decode, which is made under them too.
    let switches = eden_render::switches::generation();
    let Some((loaders, shown)) = real_map() else {
        return true;
    };
    let moved = || eden_render::switches::generation() != switches;
    let file_id = shown.file_id;
    let shares = |a: &MapContent, b: &MapContent| {
        [
            Arc::ptr_eq(&a.terrain, &b.terrain),
            Arc::ptr_eq(&a.tiles, &b.tiles),
            Arc::ptr_eq(&a.props, &b.props),
            Arc::ptr_eq(&a.foliage, &b.foliage),
        ]
    };
    let [x, y, _] = shown.spawn.expect("the mock map's spawn");
    let spawn = (x + 400.0, y);
    let load = |kept| {
        let began = std::time::Instant::now();
        let map = load_map_content_from(
            (file_id, kept),
            &loaders.loader,
            &loaders.surfaces,
            None,
            Some(spawn),
            MapAgentsFrom::Viewer,
            &eden_client::load_progress::LoadProgress::new(),
        )
        .expect("the map loads again");
        println!("loaded in {:?}", began.elapsed());
        map
    };
    assert!(
        shown.decoded(file_id.wrapping_add(1)).is_none(),
        "another map"
    );
    let stale = load(shown.decoded(file_id).map(DecodedMap::stale));
    assert_eq!(shares(&shown, &stale), [false; 4], "another pack list");
    assert!(stale.foliage_later);

    let again = load(shown.decoded(file_id));
    if moved() {
        return false;
    }
    assert_eq!(shares(&shown, &again), [true; 4]);
    assert!(!again.foliage_later, "the foliage is there already");
    assert_ne!(again.spawn, shown.spawn);

    let fresh = load_map_content_with(
        file_id,
        &loaders.loader,
        &loaders.surfaces,
        Some(&loaders.foliage_chain),
        Some(spawn),
        MapAgentsFrom::Viewer,
        &eden_client::load_progress::LoadProgress::new(),
    )
    .expect("a fresh load");
    assert_eq!(again.env, fresh.env, "the light, fog and plate placement");
    assert_eq!((again.bounds, again.depth), (fresh.bounds, fresh.depth));
    assert_eq!(again.lightmap.is_some(), fresh.lightmap.is_some());

    // The view itself: a session's switch to the same file.
    let props = Arc::clone(&shown.props);
    let mut view = crate::MapView::new(loaders, Some(shown), None, egui::Context::default());
    view.load_session_map(
        eden_client::session::flow::MapEntry {
            map_file_id: file_id,
            spawn: [spawn.0, spawn.1],
            plane: 0,
        },
        None,
    );
    let began = std::time::Instant::now();
    loop {
        use eden_platform::SurfaceHandler as _;
        let _ = view.frame(egui::RawInput::default());
        if view.session_pending.is_none() && view.loading.is_none() {
            break;
        }
        assert!(began.elapsed().as_secs() < 60, "the load never ended");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    if moved() {
        return false;
    }
    let now = view.content.as_ref().expect("the map shows");
    assert_eq!(now.spawn, again.spawn, "the new instance");
    assert!(Arc::ptr_eq(&now.props, &props));
    true
}

/// In a session an attached view drops a list click;
/// a view on another map than the session's is detached (away), leaving
/// it asks the shell once for the session's map, and the return keeps
/// the instance's `/explore` warning and asks for no second return.
///
/// The view level only: no shell, no flow, and the other map is the
/// drawn one under another file id.
#[test]
#[ignore = "reads EDEN_GAME_DAT"]
fn a_view_away_from_the_sessions_map_is_detached_and_returns_once() {
    use eden_platform::SurfaceHandler as _;
    const SESSION_MAP: u32 = 289_960;
    if std::env::var_os(crate::ui_demo::GAME_DAT_ENV).is_none() {
        println!("SKIPPED -- NOT A PASS: set EDEN_GAME_DAT to a copy of the retail archive");
        return;
    }
    let (loader, surfaces, foliage_chain) =
        crate::ui_flow::world_loaders().expect("the archive opens");
    let shown = crate::map_load::content::load_map_content_with(
        SESSION_MAP,
        &loader,
        &surfaces,
        None,
        None,
        MapAgentsFrom::Viewer,
        &eden_client::load_progress::LoadProgress::default(),
    )
    .expect("the map loads");
    let loaders = std::sync::Arc::new(crate::map_view::MapLoaders {
        loader,
        surfaces,
        foliage_chain,
    });
    let mut view = crate::MapView::new(loaders, Some(shown), None, egui::Context::default());
    view.set_session_world(SessionWorld::default());
    assert!(!view.detached(), "on the session's map, attached");
    // Attached: a list click loads nothing.
    view.list.pending = Some(0x7fff_fff0);
    let _ = view.frame(egui::RawInput::default());
    assert!(view.list.pending.is_none() && view.loading.is_none());
    // Another map on screen.
    view.content.as_mut().expect("shown").file_id = SESSION_MAP + 1;
    assert!(view.detached(), "away is detached");
    view.explore_warned = true;
    view.set_detached(false);
    assert!(view.take_return_asked() && !view.take_return_asked());
    view.return_to_session(
        eden_client::session::flow::MapEntry {
            map_file_id: SESSION_MAP,
            spawn: [0.0, 0.0],
            plane: 0,
        },
        None,
    );
    assert!(view.session_pending.is_some(), "the session's map loads");
    assert!(!view.detached() && !view.take_return_asked());
    assert!(view.explore_warned, "the same instance: no second warning");
}

#[test]
fn a_list_load_begins_moves_and_closes_the_screen() {
    assert_eq!(screen_step(None, None), ScreenStep::Idle);
    assert_eq!(screen_step(None, Some((7, 0.0))), ScreenStep::Begin(0.0));
    assert_eq!(
        screen_step(Some(7), Some((7, 0.5))),
        ScreenStep::Progress(0.5)
    );
    // A second click on another map: a new screen at once.
    assert_eq!(screen_step(Some(7), Some((9, 0.1))), ScreenStep::Begin(0.1));
    assert_eq!(screen_step(Some(9), None), ScreenStep::Close);
}

/// **A texture or terrain quality change uploads the shown map again at
/// once**, as the client applies both at once: either value moved, a map
/// shown, no install running (an install reads them itself); the sky's switch
/// the same. Unchanged, no map, or mid-install: nothing.
///
/// Fails when `reupload_wanted` leaves the sky out.
#[test]
fn a_quality_change_uploads_the_shown_map_again() {
    let high = (0, 3, true);
    assert!(
        reupload_wanted((2, 3, true), high, true, false),
        "Texture Low"
    );
    assert!(
        reupload_wanted((0, 1, true), high, true, false),
        "Terrain Low"
    );
    assert!(reupload_wanted((0, 3, false), high, true, false), "no sky");
    assert!(!reupload_wanted(high, high, true, false), "unchanged");
    assert!(
        !reupload_wanted((2, 1, true), high, false, false),
        "no map shown"
    );
    assert!(
        !reupload_wanted((2, 1, true), high, true, true),
        "an install runs"
    );
}

/// The mock flow's map, decoded from the real archive, with the loaders
/// the viewer holds; `None` (reported) without the archive.
fn real_map() -> Option<(
    std::sync::Arc<crate::map_view::MapLoaders>,
    crate::map_load::content::MapContent,
)> {
    if std::env::var_os(crate::ui_demo::GAME_DAT_ENV).is_none() {
        assert!(
            std::env::var("EDEN_REQUIRE_GAME_DAT").as_deref() != Ok("1"),
            "EDEN_REQUIRE_GAME_DAT=1 and EDEN_GAME_DAT is not set"
        );
        println!("SKIPPED -- NOT A PASS: set EDEN_GAME_DAT to a copy of the retail archive");
        return None;
    }
    let (loader, surfaces, foliage_chain) =
        crate::ui_flow::world_loaders().expect("the archive opens");
    let loaders = crate::map_view::MapLoaders {
        loader,
        surfaces,
        foliage_chain,
    };
    let entry = crate::ui_flow::mock_map();
    // A session's map: its agent view is the session world's (empty).
    let content = crate::map_load::content::load_map_content_with(
        entry.map_file_id,
        &loaders.loader,
        &loaders.surfaces,
        Some(&loaders.foliage_chain),
        Some((entry.spawn[0], entry.spawn[1])),
        MapAgentsFrom::Session(SessionWorld::default()),
        &eden_client::load_progress::LoadProgress::new(),
    )
    .expect("the mock map loads");
    Some((std::sync::Arc::new(loaders), content))
}

/// **A map switch goes on screen over frames, behind its screen**: the
/// arrived map is not the content (nothing aims or animates it) until
/// its show step, and the install, which holds the loading screen up,
/// outlives that step by one frame. Renderer-less: the upload steps have
/// nothing to upload and fall through to the show.
///
/// Fails on an install that shows the content in its first frame (the one-frame
/// install), or that ends with the show, closing the screen on the frame that
/// carries the agents' first sync; a show that leaves the agents' models to
/// load on the frame thread until the first walk (every model of the map in one
/// frame).
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB), not present in CI or on a machine without the game"]
fn a_map_switch_goes_on_screen_over_frames() {
    let Some((loaders, content)) = real_map() else {
        return;
    };
    let mut view = crate::MapView::new(loaders, None, None, egui::Context::default());
    assert_eq!(
        crate::agent_view::api::loads_off_frame(Some(&content)),
        Some(false),
        "a decoded map's agents load in the call (shots, tests)"
    );
    view.arrived = Some(content);
    view.apply_pending();
    assert!(view.content.is_none(), "not shown in the arrival's frame");
    assert!(view.installing.is_some());
    view.apply_pending();
    assert!(view.content.is_some(), "shown by the show step");
    assert!(view.installing.is_some(), "the screen stays up over it");
    // Its first sync (the show's aim) takes the window's off-frame path.
    assert_eq!(
        crate::agent_view::api::loads_off_frame(view.content.as_ref()),
        Some(true),
        "the shown map's agents load off the frame thread from its first sync"
    );
    view.apply_pending();
    assert!(view.installing.is_none(), "the screen closes a frame later");
}

/// **A device lost while a map goes on screen does not lose the map**: on
/// the new renderer the install starts at the ground again (its uploads went
/// with the old device), and an upload that meets the loss keeps the map for
/// it, once: a map whose own upload loses the device is dropped the second
/// time. Renderer-less.
///
/// **Fails if** the install goes on at the step it had (a map without its
/// ground), if the loss drops the map, or if it is tried without end.
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB), not present in CI or on a machine without the game"]
fn a_lost_device_starts_the_install_over() {
    use super::{Install, InstallStep};
    let Some((loaders, content)) = real_map() else {
        return;
    };
    let mut view = crate::MapView::new(loaders, None, None, egui::Context::default());
    view.installing = Some(Install {
        step: InstallStep::Pipelines,
        parts: Some(7),
        ..Install::new(content)
    });
    // What the new renderer's `surface_ready` runs.
    view.load_content()
        .expect("nothing uploads without a renderer");
    let mut install = view.installing.take().expect("still going on screen");
    let mut wrong = Vec::new();
    if !matches!(install.step, InstallStep::Environment) || install.parts.is_some() {
        wrong.push(format!("goes on at {}", install.step.name()));
    }
    let lost = eden_render::RenderError::device_lost("the frame fence");
    install.step = InstallStep::Pipelines;
    let next = view.upload_failed(&mut install, &lost);
    if !matches!(next, InstallStep::Environment) || install.content.is_none() {
        wrong.push(format!("the loss drops the map: next {}", next.name()));
    }
    let next = view.upload_failed(&mut install, &lost);
    if !matches!(next, InstallStep::Close) || install.content.is_some() {
        wrong.push(format!("tried again without end: next {}", next.name()));
    }
    assert!(wrong.is_empty(), "{wrong:?}");
    // Over: a new renderer starts nothing again.
    view.installing = Some(Install {
        step: next,
        ..install
    });
    view.load_content()
        .expect("nothing uploads without a renderer");
    let step = view.installing.map(|install| install.step.name());
    assert_eq!(step, Some("close"));
}

/// **The props install queues its textures for the next
/// frame and does not upload them** (one submission, not a submit and a
/// fence wait per texture), and that frame empties the queue. Headless,
/// on the mock map.
///
/// Fails if `upload_props` goes back to `scene_texture::upload`: nothing it
/// names is queued. Or if the frame does not submit the queue (the atlases
/// would never be written). `>=` because another install step may queue an
/// atlas of its own; the distinct props + foliage texture count is the floor.
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB), not present in CI or on a machine without the game"]
fn the_props_install_queues_its_textures_for_the_next_frame() {
    let Some((_, content)) = real_map() else {
        return;
    };
    let mut shot = eden_render::offscreen_map::OffscreenMap::headless(
        [crate::MAP_WINDOW_WIDTH, crate::MAP_WINDOW_HEIGHT],
        crate::map_controls::map_scene_camera(),
        eden_render::light::rig_uniform(),
    )
    .expect("a headless renderer");
    let mut clock = crate::map_load::clock::MapClock::new();
    let environment = super::super::upload::upload_environment(&content, &mut shot, &mut clock)
        .expect("the environment uploads");
    let queued =
        |shot: &mut eden_render::offscreen_map::OffscreenMap| shot.scene().queued_atlas_count();
    let before = queued(&mut shot);
    super::super::upload::upload_props(&content, &mut shot, &mut clock, environment)
        .expect("the props upload");
    let distinct: std::collections::BTreeSet<u32> = content
        .props
        .textures()
        .iter()
        .chain(content.foliage.textures())
        .map(eden_client::SceneTexture::file_id)
        .collect();
    assert!(!distinct.is_empty(), "the mock map's props name textures");
    let after = queued(&mut shot);
    assert!(
        after.saturating_sub(before) >= distinct.len(),
        "{} distinct textures, {} queued by the install",
        distinct.len(),
        after.saturating_sub(before)
    );
    shot.render([0.0; 4]).expect("one frame renders");
    assert_eq!(queued(&mut shot), 0, "the frame submits every queued atlas");
}

/// **The first map is loaded for its day**: its upload comes before any frame
/// of the world, and expects the light of fires as the options have it then,
/// on a map with the effects on. Renderer-less.
///
/// Fails when `load_content` leaves out the day's inputs.
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB), not present in CI or on a machine without the game"]
fn the_first_map_is_loaded_for_its_day() {
    use eden_client::options::{EdenPref, PrefId};
    let Some((loaders, _)) = real_map() else {
        return;
    };
    for (mission, effects, fires, lit) in [
        (Some(638), 1, 1, true),
        (Some(638), 1, 0, false),
        (Some(638), 0, 1, false),
        (None, 1, 1, false),
    ] {
        let loaders = std::sync::Arc::clone(&loaders);
        let mut view = crate::MapView::new(loaders, None, None, egui::Context::default());
        let overlay = crate::ui_demo::overlay::GameOverlay::open_with(
            None,
            [1280, 800],
            crate::world_ui::WorldUi::build,
        );
        view.set_overlay(overlay.expect("the layer opens"));
        view.set_map_mission(mission, None);
        view.world_ui(|ui, _, _| {
            ui.set_option_pref(PrefId::Eden(EdenPref::DayNight), effects);
            ui.set_option_pref(PrefId::Eden(EdenPref::DayNightFireLights), fires);
        });
        view.load_content()
            .expect("nothing uploads without a renderer");
        assert_eq!(
            crate::day_lights::ahead(&view.clock),
            lit,
            "map {mission:?}, effects {effects}, fires {fires}"
        );
    }
}

/// **The log names the longest frame that parts came in with**, the one after
/// it included (what casts is listed again in either), and no other.
///
/// Fails when the frame after is left out, or every frame is taken.
#[test]
fn the_longest_frame_parts_came_in_with_is_named() {
    let ms = std::time::Duration::from_millis;
    let mut wait = PartsWait::new(7);
    wait.frame(0, ms(90));
    wait.frame(3, ms(10));
    wait.frame(2, ms(12));
    assert!(wait.came_in, "the frame after is still to come");
    wait.frame(0, ms(20));
    wait.frame(0, ms(80));
    assert!(!wait.came_in);
    let line = wait.line();
    assert!(line.starts_with("map 7: 5 parts came in"), "{line}");
    assert!(line.contains("took 20.0 ms"), "{line}");
}
