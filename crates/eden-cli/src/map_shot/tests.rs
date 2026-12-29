/// **A REAL MAP, SHOT HEADLESS, IS A PNG THAT IS NOT ALL CLEAR COLOUR.**
///
/// The whole path the window uses -- load, `upload_map`, `aim_map` -- onto
/// an `OffscreenMap`, on map 292251 from a ground spawn measured to draw
/// (terrain, iceberg props, sea and sky). `shoot_map` itself returns `Err`
/// on an all-clear frame, so `Ok` is the "something drew" assertion; the
/// signature and size check that a PNG, not an empty file, was written.
///
/// **Fails if** a pass is not recorded in `OffscreenMap::render`, `upload_map`
/// or `aim_map` skips the shot surface, the camera lands in the fog, or the PNG
/// writer emits nothing. A correct implementation fails only on an archive
/// whose map 292251 differs enough that the spawn is inside a prop or fully
/// fogged -- the message then carries the camera line to re-aim from.
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB), not present in CI or on a machine without the game"]
fn a_real_map_shot_headless_is_a_png_that_is_not_all_clear() {
    if std::env::var_os("EDEN_GAME_DAT").is_none() {
        assert!(
            std::env::var("EDEN_REQUIRE_GAME_DAT").as_deref() != Ok("1"),
            "EDEN_REQUIRE_GAME_DAT=1 and EDEN_GAME_DAT is not set"
        );
        println!("SKIPPED -- NOT A PASS: set EDEN_GAME_DAT to a copy of the retail archive");
        return;
    }
    let runtime = crate::pregame_runtime().expect("a runtime");
    let entered = runtime.enter();
    let path = std::env::temp_dir().join(format!("eden-shot-292251-{}.png", std::process::id()));
    let request = crate::map_shot::shoot::ShotRequest {
        spawn: Some((8_000.0, -8_000.0)),
        camera: None,
        extent: [256, 192],
        sky: true,
        skip: super::Skip::default(),
        explorer_start: false,
    };
    let shot = crate::map_shot::shoot::shoot_map(292_251, &path, &request);
    drop(entered);
    drop(runtime);
    shot.expect("the shot draws something");
    let png = std::fs::read(&path).expect("the PNG was written");
    let _ = std::fs::remove_file(&path);
    assert!(png.starts_with(&[0x89, b'P', b'N', b'G']), "not a PNG");
    assert!(
        png.len() > 256 * 192 * 4,
        "{} bytes is less than the pixels",
        png.len()
    );
}

/// **TREES CAST SUN SHADOWS LIKE PROPS** (foliage tiers 1-4 are created model props and cast;
/// tier 0 keeps the no-cast default, and Eden draws no tier 0).
///
/// Map 113021's foliage (trees) loaded into an empty scene: every part the
/// colour pass draws unblended — no blend, or the alpha-test rows' identity
/// `ONE / ZERO` — is a sun-shadow caster, and a truly blended one is
/// not (`Scene::shadow_casters` refuses it).
/// 855 untested trunks + 825 `ONE / ZERO` GEQUAL 0x80 leaf cards cast; 5,629
/// `SRCALPHA / INVSRCALPHA` cards do not.
///
/// **Fails if** `load_foliage_parts` switches foliage casting off (0 casters),
/// or `shadow_casters` treats `ONE / ZERO` as blended (855). A correct
/// implementation fails only on an archive whose 113021 scatters no such
/// foliage.
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB) and a Vulkan device"]
fn trees_cast_sun_shadows_like_props() {
    if std::env::var_os("EDEN_GAME_DAT").is_none() {
        println!("SKIPPED -- NOT A PASS: set EDEN_GAME_DAT");
        return;
    }
    let runtime = crate::pregame_runtime().expect("a runtime");
    let entered = runtime.enter();
    let (loader, surfaces, foliage) = (
        crate::map_load::loaders::map_loader().expect("loader"),
        crate::map_load::loaders::surface_loader().expect("surfaces"),
        crate::map_load::loaders::foliage_loader(crate::ui_flow::live::live_permit)
            .expect("foliage"),
    );
    let content =
        crate::map_load::content::load_map_content(TREE_MAP, &loader, &surfaces, &foliage, None)
            .expect("the map loads");
    let mut shot = eden_render::offscreen_map::OffscreenMap::headless(
        [crate::MAP_WINDOW_WIDTH, crate::MAP_WINDOW_HEIGHT],
        crate::map_controls::map_scene_camera(),
        eden_render::light::rig_uniform(),
    )
    .expect("an offscreen map");
    let scene = shot.scene();
    let mut stages = crate::stage_map::StageMapper::new(scene, false);
    let uploaded = std::collections::BTreeMap::new();
    let (parts, _) = crate::map_load::parts::load_foliage_parts(
        scene,
        &content.foliage,
        &uploaded,
        &mut stages,
        (false, None, &[]),
        &mut |_, _, _| {},
    )
    .expect("the foliage loads");
    let blends: Vec<Option<eden_render::Blend>> = (0..parts)
        .filter_map(|index| content.foliage.part_state(index))
        .map(crate::map_load::parts::part_blend)
        .collect();
    let unblended = blends.iter().filter(|blend| blend.is_none()).count();
    let identity = blends
        .iter()
        .filter(|blend| blend.is_some_and(eden_render::Blend::is_identity))
        .count();
    let casters = scene.shadow_casters().len();
    drop(entered);
    drop(runtime);
    println!(
        "map {TREE_MAP}: {parts} foliage parts, {unblended} unblended, {identity} ONE/ZERO, \
         {casters} casters"
    );
    assert!(
        unblended > 0 && identity > 0,
        "map {TREE_MAP} scattered no unblended or no ONE/ZERO foliage"
    );
    assert_eq!(
        casters,
        unblended + identity,
        "every unblended and every ONE/ZERO foliage part casts, and no blended one"
    );
}

/// A map whose scatter places trees (`EDEN_CAMERA=0,0,0,0.8,0.25,6000`).
const TREE_MAP: u32 = 113_021;

/// Gadd's Encampment and the scripts' `gadds` camera (heat
/// haze and swaying foliage in view).
const GADDS_MAP: u32 = 287_493;
const GADDS_CAMERA: &str = "-9612.115,-19262.91,-2760.2493,3.0825927,0.31499985,1536";

/// The most one 8-bit channel may move between two held shots: the
/// weighted-blended OIT pair's RGBA16F sums are not bit-exact frame to frame
/// on every GPU (one renderer, one draw list, rendered twice: ~100 scattered
/// pixels move by 1 or 2; none with the pair off).
const OIT_SUM_TOLERANCE: u8 = 2;

/// How many shot pairs [`two_held_shots_of_one_frame_match`] takes before
/// it gives up on a pair under unmoved switches.
const HELD_PAIR_TRIES: usize = 5;

/// Frozen, the water, the sky and the world's seconds stand
/// still; resumed, they go on from where they stopped. **Fails if** a
/// clock runs while frozen, or the frozen time is added on resuming (the
/// jump the Dev panel's box must not have).
#[test]
fn a_frozen_frame_advances_no_clock_and_resuming_has_no_jump() {
    let pause = std::time::Duration::from_millis(80);
    let (rates, wind) = (([0.5, 0.25], 0.5), [1.0, 0.0, 0.0]);
    let mut clock = crate::map_load::clock::MapClock::new();
    std::thread::sleep(std::time::Duration::from_millis(5));
    _ = clock.water(0.0, 1.0);
    _ = clock.sky_scroll(rates, wind);
    clock.set_frozen(true);
    let (water, level) = clock.water(0.0, 1.0);
    let scroll = format!("{:?}", clock.sky_scroll(rates, wind));
    let world = clock.world_seconds();
    std::thread::sleep(pause);
    assert_eq!(clock.water(0.0, 1.0), (water, level));
    assert_eq!(format!("{:?}", clock.sky_scroll(rates, wind)), scroll);
    assert!((clock.world_seconds() - world).abs() < f32::EPSILON);
    clock.set_frozen(false);
    let (after, _) = clock.water(0.0, 1.0);
    assert!(
        after >= water && after - water < pause.as_secs_f32() * 0.5,
        "resumed at {after} from {water}"
    );
}

/// One headless frame of `content` at `orbit`, every clock held at
/// `held` seconds (`EDEN_ANIM_T`'s path), on its own renderer; and the
/// pipelines that frame built inside its record.
fn held_shot(
    content: &crate::map_load::content::MapContent,
    orbit: &eden_render::controls::Orbit,
    held: f32,
) -> (Vec<u8>, u64) {
    let extent = [640, 360];
    let viewport = crate::map_controls::viewport(extent).expect("a viewport");
    let mut shot = eden_render::offscreen_map::OffscreenMap::headless(
        extent,
        crate::map_controls::map_scene_camera(),
        eden_render::light::rig_uniform(),
    )
    .expect("an offscreen map");
    let mut clock = crate::map_load::clock::MapClock::new();
    crate::upload_map(content, &mut shot, &mut clock).expect("upload");
    crate::load_clock::prepare_scene(content.file_id, &mut shot).expect("the pipelines");
    crate::agent_view::hold(&mut clock, content, held);
    crate::aim_map(content, orbit, &viewport, &mut clock, &mut shot);
    let frame = shot
        .render(crate::map_frame::clear_colour(content.sky.as_ref()))
        .expect("a frame");
    (frame, shot.scene().pipeline_stats().in_record)
}

/// **A map with the doubling bit under a low level doubles its ground and not
/// its models**, also after its environment was read again for a cinematic.
/// Fails if the models take the ground's doubling, or the ground theirs, at the
/// load or at the second read.
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB), not present in CI"]
fn the_ground_and_the_models_each_have_their_own_doubling() {
    if std::env::var_os("EDEN_GAME_DAT").is_none() {
        println!("SKIPPED -- NOT A PASS: set EDEN_GAME_DAT");
        return;
    }
    let runtime = crate::pregame_runtime().expect("a runtime");
    let _entered = runtime.enter();
    let loader = crate::map_load::loaders::map_loader().expect("loader");
    // The bit alone, the bit by the level, neither.
    for (map, ground, models) in [
        (290_187, true, false),
        (214_476, true, true),
        (321_286, false, false),
    ] {
        let (mut content, _) = retail(map, "0,0,0,0,0.5,800");
        let doubles = |content: &crate::map_load::content::MapContent| {
            (content.env.sun_colour[3] > 1.5, content.lighting.mod2x)
        };
        assert_eq!(doubles(&content), (ground, models), "{map}");
        crate::map_load::content::refresh_environment(&mut content, &loader);
        assert_eq!(doubles(&content), (ground, models), "{map}, read again");
    }
}

/// `map` loaded from the archive, and the orbit `camera` names.
fn retail(
    map: u32,
    camera: &str,
) -> (
    crate::map_load::content::MapContent,
    eden_render::controls::Orbit,
) {
    let (loader, surfaces, foliage) = (
        crate::map_load::loaders::map_loader().expect("loader"),
        crate::map_load::loaders::surface_loader().expect("surfaces"),
        crate::map_load::loaders::foliage_loader(crate::ui_flow::live::live_permit)
            .expect("foliage"),
    );
    let content =
        crate::map_load::content::load_map_content(map, &loader, &surfaces, &foliage, None)
            .expect("the map loads");
    let (focus, yaw, pitch, distance) = parse_camera(camera).expect("the camera");
    let orbit = crate::map_controls::map_basis()
        .and_then(|basis| eden_render::controls::Orbit::new(basis, focus, yaw, pitch, distance))
        .expect("an orbit");
    (content, orbit)
}

/// **A map's first frame builds no pipeline**: Kamadan at Wintersday, with
/// banners of cloth, fires and falling snow in view.
///
/// Fails when the effects are not loaded with the map: the record then builds
/// those of the cloth, its shadow and the particles.
#[test]
#[ignore = "requires the real Gw.dat and a Vulkan device"]
fn a_maps_first_frame_builds_no_pipeline() {
    if std::env::var_os("EDEN_GAME_DAT").is_none() {
        println!("SKIPPED -- NOT A PASS: set EDEN_GAME_DAT");
        return;
    }
    let runtime = crate::pregame_runtime().expect("a runtime");
    let _entered = runtime.enter();
    let camera = "-8101.8867,15655.839,-393.1687,0.08625228,-0.02136463,900";
    let (content, orbit) = retail(352_981, camera);
    assert_eq!(held_shot(&content, &orbit, 6.0).1, 0);
}

/// **Two held shots of one frame match** (every channel within
/// [`OIT_SUM_TOLERANCE`]), however long apart they are taken. **Fails if** a
/// clock the shot does not hold drives the picture (the dx9s pass's or the
/// sway's `Instant`, behind Gadd's heat haze and swaying foliage), or a draw
/// order is taken from an address. A correct implementation fails only on an
/// archive without the map.
#[test]
#[ignore = "requires the real Gw.dat and a Vulkan device"]
#[allow(clippy::integer_division, reason = "pixel index to x, y")]
fn two_held_shots_of_one_frame_match() {
    if std::env::var_os("EDEN_GAME_DAT").is_none() {
        println!("SKIPPED -- NOT A PASS: set EDEN_GAME_DAT");
        return;
    }
    // The render switches are process-wide: another test opening a UI
    // scene hands them the options' values (`options::export_env`'s), maybe
    // between the two shots. Handed over first, the same values again move
    // nothing.
    crate::options::export_env();
    let runtime = crate::pregame_runtime().expect("a runtime");
    let entered = runtime.enter();
    let (content, orbit) = retail(GADDS_MAP, GADDS_CAMERA);
    // A pair is compared only when no render switch moved while it was
    // taken (a UI test beside this one hands its pages' options over): the
    // claim is two shots under the same switches.
    let mut pair = None;
    for _ in 0..HELD_PAIR_TRIES {
        let switches = eden_render::switches::generation();
        let (first, _) = held_shot(&content, &orbit, 1.0);
        // The wall clock moves between the two.
        std::thread::sleep(std::time::Duration::from_millis(700));
        let (second, _) = held_shot(&content, &orbit, 1.0);
        if eden_render::switches::generation() == switches {
            pair = Some((first, second));
            break;
        }
    }
    let (first, second) = pair.expect("the render switches never held still over a pair");
    drop(entered);
    drop(runtime);
    let differ: Vec<usize> = first
        .as_chunks::<4>()
        .0
        .iter()
        .zip(second.as_chunks::<4>().0.iter())
        .enumerate()
        .filter(|(_, (a, b))| {
            a.iter()
                .zip(*b)
                .any(|(x, y)| x.abs_diff(*y) > OIT_SUM_TOLERANCE)
        })
        .map(|(i, _)| i)
        .collect();
    assert!(
        differ.is_empty(),
        "{} of {} pixels differ between two shots of one frame, first at {:?}",
        differ.len(),
        first.len() / 4,
        differ.first().map(|i| [i % 640, i / 640])
    );
}

/// **Held frames are one frame**: a shot's second to fourth frame, each held
/// where its first was, show what the first does; one that is not held plays
/// on. The portals' clouds and lightning must not be played on by the held
/// seconds with every frame.
///
/// Fails when, in `PropClock::animate`, `again` is false (frame 2), or the hold
/// is not taken but kept (the last frame).
#[test]
#[ignore = "requires the real Gw.dat and a Vulkan device"]
fn held_frames_of_one_shot_match() {
    if std::env::var_os("EDEN_GAME_DAT").is_none() {
        println!("SKIPPED -- NOT A PASS: set EDEN_GAME_DAT");
        return;
    }
    crate::options::export_env();
    let runtime = crate::pregame_runtime().expect("a runtime");
    let _entered = runtime.enter();
    let (content, orbit) = retail(214_476, "-7900,16000,-600,3.1415927,0.35,3500");
    let extent = [640, 360];
    let viewport = crate::map_controls::viewport(extent).expect("a viewport");
    let mut shot = eden_render::offscreen_map::OffscreenMap::headless(
        extent,
        crate::map_controls::map_scene_camera(),
        eden_render::light::rig_uniform(),
    )
    .expect("an offscreen map");
    let mut clock = crate::map_load::clock::MapClock::new();
    crate::upload_map(&content, &mut shot, &mut clock).expect("upload");
    crate::load_clock::prepare_scene(content.file_id, &mut shot).expect("the pipelines");
    let clear = crate::map_frame::clear_colour(content.sky.as_ref());
    let mut frame = |held: bool| {
        if held {
            crate::agent_view::hold(&mut clock, &content, 2.0);
        }
        crate::aim_map(&content, &orbit, &viewport, &mut clock, &mut shot);
        shot.render(clear).expect("a frame")
    };
    let differ = |a: &[u8], b: &[u8]| {
        a.iter()
            .zip(b)
            .filter(|(a, b)| a.abs_diff(**b) > OIT_SUM_TOLERANCE)
            .count()
    };
    let first = frame(true);
    for later in 2..=4 {
        let moved = differ(&first, &frame(true));
        assert_eq!(moved, 0, "channels of frame {later} against the first");
    }
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert!(differ(&first, &frame(false)) > 1000, "the world stands");
}

use super::{
    drew_something, opaque, parse_camera, parse_camera_eye, parse_size, parse_spawn, shot_camera,
    skip_setting, sky_setting,
};

#[test]
fn the_eye_camera_is_six_or_seven_finite_numbers() {
    let six = parse_camera_eye("-6531, 15127, -1195, -0.53, -0.26, 0.81").expect("six");
    assert_eq!(
        six.eye.map(f32::to_bits),
        [-6531.0_f32, 15127.0, -1195.0].map(f32::to_bits)
    );
    assert_eq!(six.fov_y, None);
    let length = six.forward.iter().map(|v| v * v).sum::<f32>().sqrt();
    assert!((length - 1.0).abs() < 1e-6, "normalised, got {length}");
    let seven = parse_camera_eye("0,0,0,0,1,0,0.8624").expect("seven");
    assert_eq!(seven.fov_y, Some(0.8624));
    assert!(parse_camera_eye("1,2,3,0,1").is_err(), "five values");
    assert!(
        parse_camera_eye("1,2,3,0,1,0,0.5,9").is_err(),
        "eight values"
    );
    assert!(parse_camera_eye("1,2,3,0,0,0").is_err(), "no direction");
    assert!(
        parse_camera_eye("1,2,3,0,3,0").is_err(),
        "not a unit direction"
    );
    assert!(parse_camera_eye("1,2,3,0,1,0,0").is_err(), "zero fov");
    assert!(parse_camera_eye("1,2,3,0,1,0,3.2").is_err(), "fov past pi");
    assert!(parse_camera_eye("1,2,NaN,0,1,0").is_err(), "a NaN");
}

/// **THE EYE SPELLING IS THE ORBIT THAT PUTS THE EYE THERE, LOOKING THAT WAY.**
///
/// Round trip through the real `Orbit`, so the angle formulas in
/// `CameraEye::to_shot_camera` are checked against the definition they
/// invert rather than against themselves.
///
/// **Fails if** there is a swapped `atan2` pair (yaw off by a quarter turn on a
/// diagonal), a sign on either angle (the camera turned round or looking up),
/// treating the direction as eye-from-focus, or a Y-up conversion for the
/// game's axes -- there is none. A correct implementation fails only at the
/// pitch clamp, which the cases stay inside.
#[test]
fn an_eye_camera_is_the_orbit_that_reproduces_it() {
    let basis = crate::map_controls::map_basis().expect("basis");
    let cases: [([f32; 3], [f32; 3]); 5] = [
        // A GWToolbox report line, as printed.
        ([-6531.0, 15127.0, -1195.0], [-0.53, -0.26, 0.81]),
        // Level, looking north: the opening pose's direction, yaw pi.
        ([100.0, -200.0, -500.0], [0.0, 1.0, 0.0]),
        // Level, looking east.
        ([0.0, 0.0, -300.0], [1.0, 0.0, 0.0]),
        // Looking up (game -z), south-west.
        ([5.0, 6.0, -7.0], [-0.5, -0.5, -0.7]),
        // Nearly straight down.
        ([0.0, 0.0, -4000.0], [0.05, -0.02, 0.99]),
    ];
    for (eye, direction) in cases {
        let text = format!(
            "{},{},{},{},{},{}",
            eye[0], eye[1], eye[2], direction[0], direction[1], direction[2]
        );
        let parsed = parse_camera_eye(&text).expect("parses");
        let shot = parsed.to_shot_camera();
        let orbit = eden_render::controls::Orbit::new(
            basis,
            shot.focus,
            shot.yaw,
            shot.pitch,
            shot.distance,
        )
        .expect("an orbit");
        let got_eye = orbit.eye();
        for axis in 0..3 {
            assert!(
                (got_eye[axis] - eye[axis]).abs() < 0.05,
                "{text}: eye {got_eye:?} != {eye:?}"
            );
            assert!(
                (orbit.view_axes()[2][axis] - parsed.forward[axis]).abs() < 1e-5,
                "{text}: forward {:?} != {:?}",
                orbit.view_axes()[2],
                parsed.forward
            );
        }
    }
    // The sign, stated on its own: the game's +z is DOWN, so a camera looking
    // down lifts its eye above the focus -- a positive orbit pitch.
    let down = parse_camera_eye("0,0,-1000,0,0.6,0.8").expect("parses");
    assert!(down.to_shot_camera().pitch > 0.0);
    // And looking north is yaw pi, the viewer's opening yaw.
    let north = parse_camera_eye("0,0,0,0,1,0").expect("parses");
    assert!(
        (north.to_shot_camera().yaw - crate::map_controls::OPENING_YAW).abs() < 1e-6,
        "north is yaw pi"
    );
}

#[test]
fn the_skip_list_names_parts_and_refuses_anything_else() {
    assert_eq!(skip_setting(None), Ok(super::Skip::default()));
    assert_eq!(skip_setting(None).expect("empty").label(), "none");
    let both = skip_setting(Some(" props, foliage ")).expect("two parts");
    assert!(both.props() && both.foliage() && !both.terrain() && !both.water());
    assert_eq!(both.label(), "props+foliage");
    assert_eq!(
        skip_setting(Some("terrain,water"))
            .expect("two parts")
            .label(),
        "terrain+water"
    );
    assert!(skip_setting(Some("prop")).is_err(), "a typo");
    assert!(skip_setting(Some("sky")).is_err(), "the sky is EDEN_SKY");
}

#[test]
fn the_sky_switch_is_zero_or_one() {
    assert_eq!(sky_setting(None), Ok(true));
    assert_eq!(sky_setting(Some("1")), Ok(true));
    assert_eq!(sky_setting(Some(" 0 ")), Ok(false));
    assert!(sky_setting(Some("off")).is_err());
    assert!(sky_setting(Some("")).is_err());
}

#[test]
fn one_camera_variable_at_a_time() {
    assert_eq!(shot_camera(None, None), Ok(None));
    assert!(shot_camera(Some("1,2,3,4,0.5,6"), Some("1,2,3,0,1,0")).is_err());
    let orbit = shot_camera(Some("1,2,3,4,0.5,6"), None)
        .expect("orbit")
        .expect("some");
    assert_eq!(orbit.fov_y, None);
    assert_eq!(orbit.distance.to_bits(), 6.0_f32.to_bits());
    let eye = shot_camera(None, Some("1,2,3,0,1,0,0.7"))
        .expect("eye")
        .expect("some");
    assert_eq!(eye.fov_y, Some(0.7));
}

#[test]
fn the_camera_is_six_finite_numbers() {
    assert_eq!(
        parse_camera("1, -2.5, -300, 3.5, 0.9, 1500"),
        Ok(([1.0, -2.5, -300.0], 3.5, 0.9, 1500.0))
    );
    assert!(parse_camera("1,2,3,4,5").is_err(), "five values");
    assert!(parse_camera("1,2,3,4,5,6,7").is_err(), "seven values");
    assert!(parse_camera("1,2,3,4,5,NaN").is_err(), "a NaN arm");
    assert!(parse_camera("1,2,3,4,5,inf").is_err(), "an infinite arm");
    assert!(parse_camera("1,2,3,4,5,x").is_err(), "not a number");
}

#[test]
fn the_spawn_is_two_finite_numbers() {
    assert_eq!(parse_spawn(" 120.5, -40"), Ok((120.5, -40.0)));
    assert!(parse_spawn("1").is_err());
    assert!(parse_spawn("1,2,3").is_err());
    assert!(parse_spawn("1,nan").is_err());
}

#[test]
fn the_size_is_two_sides_in_range() {
    assert_eq!(parse_size("1280x720"), Ok([1280, 720]));
    assert_eq!(parse_size(" 64X32 "), Ok([64, 32]));
    assert!(parse_size("1280").is_err());
    assert!(parse_size("0x720").is_err());
    assert!(parse_size("9000x10").is_err());
}

#[test]
fn opaque_touches_alpha_and_nothing_else() {
    assert_eq!(
        opaque(vec![1, 2, 3, 4, 5, 6, 7, 0]),
        vec![1, 2, 3, 255, 5, 6, 7, 255]
    );
}

#[test]
fn an_all_clear_frame_drew_nothing() {
    let clear = [1.0, 0.0, 1.0, 1.0];
    let empty = [255, 0, 255, 255].repeat(16);
    assert!(!drew_something(&empty, clear));
    let mut one = empty.clone();
    one[5] = 40; // one pixel's green
    assert!(drew_something(&one, clear));
}
