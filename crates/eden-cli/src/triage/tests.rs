#![allow(clippy::float_cmp, reason = "exact literals")]

use super::*;

/// Catches the captures folder fixed at build time (this checkout's path, which
/// a user's PC does not have) instead of the profile's / the screenshots'
/// folder.
#[test]
fn captures_go_to_the_profile_folder_not_the_build_machines_checkout() {
    let built = Path::new(env!("CARGO_MANIFEST_DIR"));
    let repo = built.parent().and_then(Path::parent).unwrap_or(built);
    let dir = capture_dir();
    assert!(!dir.starts_with(repo), "{dir:?}");
    assert!(dir.ends_with(crate::map_view::SHOTS_DIR), "{dir:?}");
}

fn orbit(focus: [f32; 3], yaw: f32, pitch: f32, distance: f32) -> Orbit {
    let basis = crate::map_controls::map_basis().expect("the map basis");
    Orbit::new(basis, focus, yaw, pitch, distance).expect("an orbit")
}

/// A repro carries the container handed over in memory as
/// `EDEN_DATA_DIR` when the environment lacks it (not through `set_var`);
/// a value the environment has stands.
///
/// Fails when the container is dropped from `eden_env_from`'s hand-overs.
#[test]
fn the_handed_over_container_is_carried_as_eden_data_dir() {
    let container = Path::new("/srv/eden.container");
    let handed = [("EDEN_SKY", "1")];
    let env = eden_env_from(vec![], &handed, Some(container));
    assert_eq!(
        env,
        [
            ("EDEN_DATA_DIR".to_owned(), "/srv/eden.container".to_owned()),
            ("EDEN_SKY".to_owned(), "1".to_owned()),
        ]
    );
    let set = vec![("EDEN_DATA_DIR".to_owned(), "/srv/from-env".to_owned())];
    assert_eq!(
        eden_env_from(set.clone(), &[], Some(container)),
        set,
        "the environment's own value stands"
    );
    assert_eq!(
        eden_env_from(vec![], &[], None),
        Vec::<(String, String)>::new(),
        "nothing handed over: nothing added"
    );
}

#[test]
fn the_stamp_is_utc_to_the_millisecond() {
    assert_eq!(stamp(0), "19700101_000000_000");
    assert_eq!(stamp(1_789_763_712_123), "20260918_203512_123");
    assert_eq!(
        stamp(1_709_251_199_999),
        "20240229_235959_999",
        "a leap day"
    );
    assert_eq!(
        stamp(951_868_800_000),
        "20000301_000000_000",
        "after 2000-02-29"
    );
}

/// The camera line parses back through `EDEN_CAMERA`'s own parser to the
/// same bits, so a repro renders the pose the window drew.
#[test]
fn the_camera_round_trips_through_the_eden_camera_parser() {
    let pose = orbit(
        [1234.567, -0.1, -6157.25],
        2.345_678_9,
        0.349_999_9,
        4500.125,
    );
    let parsed = crate::map_shot::parse_camera(&camera_arg(&pose)).expect("it parses");
    assert_eq!(
        parsed,
        (pose.focus(), pose.yaw(), pose.pitch(), pose.distance())
    );
}

/// **The launch-only switches read as their readers read them**:
/// unset is on, a value that trims to `0` is off, and
/// anything else -- **adversarial:** `00` -- is on, because each reader is
/// `eden_render::switches::on` (`v.trim() != "0"`).
///
/// What fails it: an untrimmed comparison (` 0` reported on while the shadow
/// pass reads it off); a parsed one (`00` reported off); an unset switch
/// reported off; a switch left out of the line.
#[test]
fn the_launch_only_line_reads_each_switch_as_its_reader_does() {
    let line = launch_only_line(|name| match name {
        "EDEN_CONTACT" => Some(" 0".to_owned()),
        "EDEN_SHADOW_TRANSMIT" => Some("00".to_owned()),
        _ => None,
    });
    assert_eq!(line, "EDEN_CONTACT= 0 (off), EDEN_SHADOW_TRANSMIT=00 (on)");
    assert_eq!(
        launch_only_line(|_| None),
        "EDEN_CONTACT unset (on), EDEN_SHADOW_TRANSMIT unset (on)"
    );
}

/// The cursor ray is cast at the
/// field of view the frame was drawn with. Catches the default `FOV_Y` assumed
/// again (the corner ray at a wider drawn FOV then matches the default's), and
/// the report losing the drawn FOV.
#[test]
fn the_cursor_ray_is_cast_at_the_drawn_field_of_view() {
    let wide = crate::map_controls::FOV_Y * 1.5;
    let pending = |fov_y| Pending {
        unix_ms: 0,
        pixel: Some([0, 0]),
        orbit: orbit([0.0, 0.0, 0.0], 0.0, 0.5, 1000.0),
        fov_y,
        extent: [800, 600],
        pixels_per_point: 1.0,
        depth: None,
        screenshot: None,
        frames: 0,
        aimed: "a test pixel",
        ui_hidden: false,
        anim_t: None,
        lights: None,
    };
    let (_, at_wide) = cursor_ray(&pending(wide)).expect("a ray");
    let (_, at_default) = cursor_ray(&pending(crate::map_controls::FOV_Y)).expect("a ray");
    let view = crate::map_controls::pick_view_at(&pending(wide).orbit, [800, 600], wide);
    let (_, want) =
        eden_render::camera::view_ray(&view, [0.0, 0.0], [800.0, 600.0]).expect("a ray");
    assert_eq!(at_wide, want);
    assert_ne!(at_wide, at_default, "a corner ray moves with the FOV");
    assert!(fov_line(wide).contains("repro shot draws at the default"));
    assert!(fov_line(crate::map_controls::FOV_Y).contains("default"));
}

/// The capture's map clock is the repro's `EDEN_ANIM_T` (the
/// shot primes the props to it), in both shells, and cleared after the
/// PowerShell run. Catches the time left out or not cleared.
#[test]
fn the_repro_line_holds_the_capture_s_animation_time() {
    let repro = Repro {
        game_dat: None,
        map: 390_278,
        camera: "0,0,0,0,0,1".to_owned(),
        size: [1024, 768],
        shot: "captures/x_repro.png".to_owned(),
        carried: Vec::new(),
        anim_t: Some(12.345_67),
    };
    assert!(
        repro.bash().contains("EDEN_ANIM_T=12.346 "),
        "{}",
        repro.bash()
    );
    assert!(repro.powershell().contains("$env:EDEN_ANIM_T='12.346'"));
    assert!(repro.powershell().ends_with(",Env:EDEN_ANIM_T"));
}

#[test]
fn the_repro_line_sets_the_shot_and_carries_the_render_toggles() {
    let env = vec![
        ("EDEN_SKY".to_owned(), "0".to_owned()),
        (
            "EDEN_GAME_DAT".to_owned(),
            "C:/Games/Guild Wars/Gw_copy.dat".to_owned(),
        ),
        ("EDEN_GAME_PKT".to_owned(), "x.txt".to_owned()),
        ("EDEN_MAP".to_owned(), "1".to_owned()),
        ("EDEN_SPAWN".to_owned(), "1,2".to_owned()),
    ];
    let repro = Repro {
        game_dat: Some("C:/Games/Guild Wars/Gw_copy.dat".to_owned()),
        map: 292_251,
        camera: "0,0,-6157,3.1416,0.35,4500".to_owned(),
        size: [1024, 768],
        shot: "captures/triage_20260918_203512_123_repro.png".to_owned(),
        carried: carried_env(&env),
        anim_t: None,
    };
    assert_eq!(
        repro.bash(),
        "EDEN_GAME_DAT='C:/Games/Guild Wars/Gw_copy.dat' EDEN_SKY=0 EDEN_MAP=292251 \
         EDEN_CAMERA=0,0,-6157,3.1416,0.35,4500 EDEN_SHOT_SIZE=1024x768 \
         EDEN_SHOT=captures/triage_20260918_203512_123_repro.png target/debug/eden"
    );
    assert!(
        repro.powershell().starts_with(
            "$env:EDEN_GAME_DAT='C:/Games/Guild Wars/Gw_copy.dat'; $env:EDEN_SKY='0'; "
        )
    );
    assert!(repro.powershell().ends_with("Env:EDEN_MAP"));
    assert_eq!(sh_quote("it's"), "'it'\\''s'");
}

/// Runs one frame of the viewer's layout (the capture panel over the map)
/// with the pointer at `at`, and returns what [`map_pointer`] reports.
fn pointer_frame(ctx: &egui::Context, at: egui::Pos2) -> Option<egui::Pos2> {
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(800.0, 600.0),
        )),
        events: vec![egui::Event::PointerMoved(at)],
        ..Default::default()
    };
    let mut seen = None;
    let mut output = ctx.run_ui(input, |ui| {
        show(
            ui,
            Some("wrote D:/Eden/captures/triage_x.txt"),
            false,
            false,
        );
        let map = ui.allocate_response(ui.available_size(), egui::Sense::click_and_drag());
        seen = map_pointer(ui.ctx(), &map);
    });
    output.textures_delta.clear();
    seen
}

/// **The capture's cursor is never the capture's own panel.**
#[test]
fn the_pointer_over_the_capture_panel_is_not_over_the_map() {
    let ctx = egui::Context::default();
    let centre = egui::pos2(400.0, 300.0);
    for _ in 0..3 {
        let _ = pointer_frame(&ctx, centre);
    }
    assert_eq!(pointer_frame(&ctx, centre), Some(centre), "over the map");
    let panel = ctx
        .memory(|memory| memory.area_rect(area_id()))
        .expect("the capture panel was laid out")
        .center();
    let _ = pointer_frame(&ctx, panel);
    assert_eq!(
        pointer_frame(&ctx, panel),
        None,
        "over the panel at {panel:?}"
    );
}

/// **No triage button**: idle, the capture draws nothing over the map
/// (`/bug` and Ctrl+Shift+F9 start one); armed, its prompt shows and has no
/// button to press. Catches the button back on the HUD.
#[test]
fn no_triage_button_draws_and_the_armed_prompt_has_none() {
    let run = |ctx: &egui::Context, armed: bool| {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800.0, 600.0),
            )),
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| show(ui, None, false, armed));
        output.textures_delta.clear();
        let texts: Vec<String> = output
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::epaint::Shape::Text(t) => Some(t.galley.text().to_owned()),
                _ => None,
            })
            .collect();
        texts
    };
    let ctx = egui::Context::default();
    for _ in 0..2 {
        let _ = run(&ctx, false);
    }
    assert!(run(&ctx, false).is_empty(), "nothing drawn while idle");
    assert!(
        ctx.memory(|m| m.area_rect(area_id())).is_none(),
        "no panel area while idle"
    );
    let ctx = egui::Context::default();
    let _ = run(&ctx, true);
    let armed = run(&ctx, true);
    assert!(
        armed.iter().any(|t| t.contains("Click the spot")),
        "the armed prompt: {armed:?}"
    );
    assert!(
        !armed.iter().any(|t| t.contains("Capture triage")),
        "no button label: {armed:?}"
    );
}

/// **`/bug` arms; the next map click is the target.** It never fires at
/// once: the pointer was wherever typing left it. F9 fires at once at the
/// pointer.
#[test]
fn bug_arms_and_the_next_map_click_is_the_target() {
    let mut aim = Aim::default();
    let at = |over_map, map_clicked| AimInput {
        over_map,
        map_clicked,
        ..AimInput::default()
    };
    assert_eq!(
        aim.frame(at(Some([925, 41]), false)),
        None,
        "moving over the map"
    );
    let pressed = AimInput {
        bug: true,
        ..AimInput::default()
    };
    assert_eq!(aim.frame(pressed), None, "/bug arms, it does not fire");
    assert!(aim.armed());
    assert_eq!(
        aim.frame(at(Some([300, 200]), false)),
        None,
        "hovering is not a click"
    );
    let fired = aim
        .frame(at(Some([310, 210]), true))
        .expect("the map click fires");
    assert_eq!(fired.0, Some([310, 210]));
    assert!(!aim.armed());

    let escape = AimInput {
        escape: true,
        ..AimInput::default()
    };
    let _ = aim.frame(pressed);
    let _ = aim.frame(escape);
    assert!(!aim.armed(), "Esc disarms");
    assert_eq!(
        aim.frame(at(Some([1, 2]), true)),
        None,
        "a click when disarmed"
    );

    let f9 = AimInput {
        over_map: Some([40, 50]),
        hotkey: true,
        ..AimInput::default()
    };
    assert_eq!(aim.frame(f9).map(|fired| fired.0), Some(Some([40, 50])));
}

/// Two triangles as a unit quad in the `z = 10` plane, texcoords `(x, y)`.
fn quad() -> (Vec<u8>, Vec<u8>) {
    let mut vertices = Vec::new();
    for [x, y] in [[0.0_f32, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]] {
        for v in [x, y, 10.0, x, y] {
            vertices.extend_from_slice(&v.to_le_bytes());
        }
    }
    let indices = [0_u16, 1, 2, 0, 2, 3]
        .iter()
        .flat_map(|i| i.to_le_bytes())
        .collect();
    (vertices, indices)
}

#[test]
fn the_cursor_ray_finds_the_triangle_and_its_texcoord() {
    let (vertices, indices) = quad();
    let mesh = Mesh {
        stride: 20,
        position_at: 0,
        uv_at: Some(12),
        vertices: &vertices,
        indices: &indices,
        min: [0.0, 0.0, 10.0],
        max: [1.0, 1.0, 10.0],
        transform: None,
        skin: None,
    };
    let hit = ray_mesh([0.25, 0.75, 0.0], [0.0, 0.0, 1.0], &mesh).expect("a hit");
    assert!((hit.t - 10.0).abs() < 1e-5, "t {}", hit.t);
    let [u, v] = hit.uv.expect("texcoords");
    assert!(
        (u - 0.25).abs() < 1e-5 && (v - 0.75).abs() < 1e-5,
        "uv {u} {v}"
    );
    // From the other side too: props draw with culling off.
    let back = ray_mesh([0.5, 0.5, 20.0], [0.0, 0.0, -1.0], &mesh).expect("two-sided");
    assert!((back.t - 10.0).abs() < 1e-5);
    assert_eq!(
        ray_mesh([1.5, 0.5, 0.0], [0.0, 0.0, 1.0], &mesh),
        None,
        "beside it"
    );
    assert_eq!(
        ray_mesh([0.5, 0.5, 20.0], [0.0, 0.0, 1.0], &mesh),
        None,
        "behind the eye"
    );
    // Inside the box, outside the one triangle left: the box is not the answer.
    let half = Mesh {
        indices: indices.get(..6).expect("one triangle"),
        ..mesh
    };
    assert_eq!(ray_mesh([0.1, 0.9, 0.0], [0.0, 0.0, 1.0], &half), None);
    assert!(ray_mesh([0.9, 0.1, 0.0], [0.0, 0.0, 1.0], &half).is_some());
}

/// **A POSED PART IS CROSSED WHERE ITS PALETTE PUTS IT** (a template is model
/// space). Catches the skin ignored: the hit stays at the model-space 10.
#[test]
fn a_posed_part_is_crossed_under_its_palette() {
    let (vertices, indices) = quad();
    let palette = [[
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 5.0],
    ]];
    let mesh = Mesh {
        stride: 20,
        position_at: 0,
        uv_at: Some(12),
        vertices: &vertices,
        indices: &indices,
        min: [0.0, 0.0, 15.0],
        max: [1.0, 1.0, 15.0],
        transform: None,
        skin: Some(Skin {
            palette: &palette,
            group_at: None,
        }),
    };
    let hit = ray_mesh([0.25, 0.75, 0.0], [0.0, 0.0, 1.0], &mesh).expect("a hit");
    assert!((hit.t - 15.0).abs() < 1e-5, "t {}", hit.t);
}

#[test]
fn the_alpha_is_the_wrapped_texel_under_the_texcoord() {
    // 2x1: alpha 10 on the left, 200 on the right.
    let pixels = [0, 0, 0, 10, 0, 0, 0, 200];
    assert_eq!(alpha_at(2, 1, &pixels, [0.25, 0.5]), Some(10));
    assert_eq!(alpha_at(2, 1, &pixels, [0.75, 0.5]), Some(200));
    assert_eq!(alpha_at(2, 1, &pixels, [1.25, 3.5]), Some(10), "wrapped");
    assert_eq!(
        alpha_at(2, 1, &pixels, [-0.25, 0.0]),
        Some(200),
        "wrapped below 0"
    );
    assert_eq!(alpha_at(4, 4, &pixels, [0.9, 0.9]), None, "short pixels");
}

#[test]
fn a_point_inside_a_box_is_at_distance_zero() {
    assert_eq!(box_distance([1.0; 3], [0.0; 3], [2.0; 3]), 0.0);
    assert_eq!(box_distance([5.0, 1.0, 1.0], [0.0; 3], [2.0; 3]), 3.0);
}

/// A synthetic capture's report with `env` as the variables in effect and
/// the repro carrying `carried`.
fn synthetic_report(env: Vec<(String, String)>, carried: Vec<(String, String)>) -> Report {
    let part = PartRow {
        foliage: false,
        posed: false,
        index: 1532,
        origin: Some(PartOrigin {
            model_id: 0x0001_E240,
            instance: 17,
            geoset: 2,
            op: Some(4),
        }),
        blend: Some((5, 6)),
        depth_write: false,
        band: 2,
        alpha_test: Some((true, 1.0 / 255.0)),
        texture: Some(0x0005_1A2B),
        texture_size: Some([256, 256]),
        dx9s: String::new(),
        min: [10.0, 20.0, -300.0],
        max: [40.0, 60.0, -250.0],
    };
    Report {
        stamp: "20260918_203512_123".to_owned(),
        map: 292_251,
        window: [1024, 768],
        pixels_per_point: 1.0,
        camera: "0,0,-6157,3.1416,0.35,4500".to_owned(),
        eye: [-1.0, 4200.0, -7700.0],
        fov_y: crate::map_controls::FOV_Y,
        repro: Repro {
            game_dat: Some("C:/Games/Guild Wars/Gw_copy.dat".to_owned()),
            map: 292_251,
            camera: "0,0,-6157,3.1416,0.35,4500".to_owned(),
            size: [1024, 768],
            shot: "captures/triage_20260918_203512_123_repro.png".to_owned(),
            carried,
            anim_t: None,
        },
        env,
        cursor: Some([512, 400]),
        aimed: "the pointer when F9 was pressed",
        depth: DepthRead::Point {
            depth: 0.9973,
            point: [25.0, 40.0, -250.0],
            distance: 4412.5,
        },
        hits: vec![HitRow {
            part,
            distance: 4380.0,
            uv: Some([0.5, 0.25]),
            alpha: Some(96),
            state: Vec::new(),
        }],
        lights: vec!["one light".to_owned()],
        hits_total: 1,
        nearest: Vec::new(),
        effects: Vec::new(),
        stats: vec!["parts    1974 prop + 11411 foliage = 13385".to_owned()],
        image: "captures/triage_20260918_203512_123.png: a readback".to_owned(),
    }
}

/// The whole text for a synthetic capture. `--nocapture` prints it.
#[test]
fn the_report_names_the_camera_the_repro_and_the_part_under_the_cursor() {
    let report = synthetic_report(
        vec![
            (
                "EDEN_GAME_DAT".to_owned(),
                "C:/Games/Guild Wars/Gw_copy.dat".to_owned(),
            ),
            ("EDEN_MAP".to_owned(), "292251".to_owned()),
            ("EDEN_SKY".to_owned(), "0".to_owned()),
        ],
        vec![("EDEN_SKY".to_owned(), "0".to_owned())],
    );
    let text = report.text();
    println!("{text}");
    for needle in [
        "map      292251",
        "camera   EDEN_CAMERA=0,0,-6157,3.1416,0.35,4500",
        "EDEN_SHOT_SIZE=1024x768",
        "EDEN_SKY=0",
        "pixel    [512, 400] of 1024x768 (the pointer when F9 was pressed)",
        "world    [25.0, 40.0, -250.0]",
        "prop part 1532: model 123456 (0x1E240), instance 17, geoset 2, foliage no",
        "texOps[0] 4; blend SRCALPHA/INVSRCALPHA (5/6); depth write off; band 2",
        "32.5 IN FRONT of the depth point",
        "texture: 334379 (0x51A2B), 256x256",
        "alpha 96 (passes the alpha test)",
        "method: CPU ray",
        "--- lights of the night ---\none light",
        "NO listed part is AT the depth point (4412.5 from the eye)",
    ] {
        assert!(text.contains(needle), "missing {needle:?} in\n{text}");
    }
}

/// The report is made to be shared: a variable that is not a known
/// switch is named with `<set>` and its value is written nowhere, not in
/// the list and not in either repro line. **Fails if** every `EDEN_*`
/// value is printed again.
#[test]
fn the_report_prints_values_only_for_known_switches() {
    let env = vec![
        ("EDEN_SKY".to_owned(), "0".to_owned()),
        (
            "EDEN_SWEEP_PASSWORD".to_owned(),
            "hunter2-secret".to_owned(),
        ),
    ];
    let text = synthetic_report(env.clone(), carried_env(&env)).text();
    assert!(!text.contains("hunter2-secret"), "{text}");
    assert!(text.contains("EDEN_SWEEP_PASSWORD=<set>"), "{text}");
    assert!(text.contains("EDEN_SKY=0"), "{text}");
}

/// A purely numeric value (digits, `+`, `-`, `.`, `,`) is printed and
/// carried whatever its name; a name-like or path value stays `<set>` and
/// is not carried. **Fails if** numeric values of unlisted names are hidden.
#[test]
fn a_numeric_value_is_printed_and_carried_whatever_its_name() {
    let env = vec![
        (
            "EDEN_TEST_CAMERA".to_owned(),
            "-9612.1,-19262.9,3.08".to_owned(),
        ),
        ("EDEN_TEST_FLAG".to_owned(), "1".to_owned()),
        ("EDEN_TEST_NAME".to_owned(), "Tester".to_owned()),
        (
            "EDEN_TEST_PATH".to_owned(),
            "C:/Users/tester/eden".to_owned(),
        ),
    ];
    let carried = carried_env(&env);
    let text = synthetic_report(env, carried.clone()).text();
    let names: Vec<&str> = carried.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, ["EDEN_TEST_CAMERA", "EDEN_TEST_FLAG"]);
    assert!(
        text.contains("EDEN_TEST_CAMERA=-9612.1,-19262.9,3.08"),
        "{text}"
    );
    assert!(text.contains("EDEN_TEST_FLAG=1"), "{text}");
    assert!(text.contains("EDEN_TEST_NAME=<set>"), "{text}");
    assert!(text.contains("EDEN_TEST_PATH=<set>"), "{text}");
    assert!(
        !text.contains("Tester") && !text.contains("C:/Users"),
        "{text}"
    );
}

/// **A real map: the cursor ray names parts, and the text renders.**
/// Prints the report for the centre pixel of the prop-dense view on
/// 292251 (no window, so no PNG and no depth texel).
///
/// ```text
/// EDEN_GAME_DAT=<copy> cargo test -p eden-cli triage::tests::a_real -- --ignored --nocapture
/// ```
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB), not present in CI or on a machine without the game"]
#[allow(
    clippy::approx_constant,
    reason = "the documented view's own yaw, 3.1416"
)]
fn a_real_capture_names_the_parts_under_the_cursor() {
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
    let (loader, surfaces, foliage) = (
        crate::map_load::loaders::map_loader().expect("loader"),
        crate::map_load::loaders::surface_loader().expect("surfaces"),
        crate::map_load::loaders::foliage_loader(crate::ui_flow::live::live_permit)
            .expect("foliage"),
    );
    // `EDEN_TRIAGE_MAP` + `EDEN_CAMERA` re-aim it, e.g. at a player's capture.
    let map = std::env::var("EDEN_TRIAGE_MAP")
        .ok()
        .and_then(|id| id.parse().ok())
        .unwrap_or(292_251);
    let (focus, yaw, pitch, distance) = std::env::var("EDEN_CAMERA")
        .map_or(([0.0, 0.0, -6157.0], 3.1416, 0.35, 4500.0), |text| {
            crate::map_shot::parse_camera(&text).expect("EDEN_CAMERA")
        });
    let content =
        crate::map_load::content::load_map_content(map, &loader, &surfaces, &foliage, None)
            .expect("the map loads");
    let posed = content.props.animation();
    let extent = [1024, 768];
    let mut pending = Pending {
        unix_ms: 1_789_763_712_123,
        pixel: None,
        orbit: orbit(focus, yaw, pitch, distance),
        fov_y: crate::map_controls::FOV_Y,
        extent,
        pixels_per_point: 1.0,
        depth: None,
        screenshot: Some(Err("headless test: no window to read back".to_owned())),
        frames: DEPTH_WAIT_FRAMES,
        aimed: "a test pixel",
        ui_hidden: false,
        anim_t: None,
        lights: None,
    };
    let mut crossed = 0_usize;
    let mut builds = 0_u32;
    let started = std::time::Instant::now();
    for y in (96..768).step_by(96) {
        for x in (128..1024).step_by(128) {
            pending.pixel = Some([x, y]);
            crossed += build(
                &pending,
                (&content, posed, NO_VERDICTS),
                None,
                String::new(),
            )
            .hits_total;
            builds += 1;
        }
    }
    let per_build = started.elapsed() / builds;
    let frame = vec![128_u8; 1024 * 768 * 4];
    let started = std::time::Instant::now();
    let png = eden_render::png::rgba8_to_png(&frame, extent).expect("encode");
    println!(
        "TIMING map {map}: build (ray + report) {:.2} ms per capture over {builds} pixels;              PNG encode 1024x768 {:.2} ms ({} bytes)",
        per_build.as_secs_f64() * 1000.0,
        started.elapsed().as_secs_f64() * 1000.0,
        png.len()
    );
    // `EDEN_TRIAGE_AT=x,y,w,h` aims the printed report at a capture's
    // cursor pixel and window size.
    let at: Vec<u32> = std::env::var("EDEN_TRIAGE_AT").map_or_default(|text| {
        text.split(',')
            .filter_map(|n| n.trim().parse().ok())
            .collect()
    });
    if let [x, y, w, h] = at[..] {
        pending.pixel = Some([x, y]);
        pending.extent = [w, h];
    } else {
        pending.pixel = Some([512, 384]);
    }
    let report = build(
        &pending,
        (&content, posed, NO_VERDICTS),
        None,
        "(no image in a test)".to_owned(),
    );
    println!("{}", report.text());
    drop(entered);
    drop(runtime);
    assert!(crossed > 0, "no pixel of a prop-dense view crossed a part");
}

/// **A screenshot handed to the worker lands on disk as its PNG**
/// while the caller goes on (the triage's and the automatic screenshot's
/// write left the frame thread). Catches the worker dropping the job, or
/// writing other bytes than the encoder's.
#[test]
fn a_png_handed_to_the_worker_lands_on_disk() {
    let dir = std::env::temp_dir().join(format!("eden-png-worker-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a temp dir");
    let path = dir.join("shot.png");
    let _gone = std::fs::remove_file(&path);
    let rgba = vec![255, 0, 0, 255, 0, 128, 255, 64];
    let want = eden_render::png::rgba8_to_png(&rgba, [2, 1]).expect("encodes");
    write_png_on_worker(
        path.clone(),
        eden_render::Screenshot {
            extent: [2, 1],
            rgba,
        },
        "test",
    );
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let got = loop {
        match std::fs::read(&path) {
            Ok(bytes) if bytes.len() == want.len() => break bytes,
            _ if std::time::Instant::now() > deadline => panic!("no PNG at {}", path.display()),
            _ => std::thread::sleep(std::time::Duration::from_millis(5)),
        }
    };
    assert_eq!(got, want);
    let _gone = std::fs::remove_dir_all(&dir);
}
