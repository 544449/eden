//! The launcher canvas's tests: the controls against the client's arithmetic,
//! every `Screen` drawn with and without a game executable, and the headless shots
//! (`#[ignore]`d; `EDEN_LAUNCHER_SHOTS=<dir>` writes one PNG per screen).
#![allow(
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::integer_division,
    clippy::many_single_char_names,
    clippy::too_many_lines,
    reason = "expected pixels by the client's arithmetic over fixture rects (small values)"
)]

use std::path::PathBuf;

use eden_client::setup::line_edit::{EditOp, LineEdit, Motion};

use eden_client::setup::machine::{
    Button, Check, CheckedFiles, Choice, DataSource, Defaults, DetectedInstall, EarlierEden,
    EarlierFile, Event, Finding, FolderKind, FolderState, FoundExe, Machine, Mode, Origin,
    PickedFolder, Problem, ProfileFacts, RunMarker, Screen, ScreenId, SetupKind, Startup,
};

use super::launcher::{
    Interaction, LauncherArt, Target, colour, draw_screen, draw_screen_interactive,
    draw_screen_with_hits, layout,
};
use super::text::TextPainter;
use super::{Argb, Canvas, Image, Rect, STRIPES, dxt1, flags};

const CEILING: u32 = 39_167;

fn rgb(c: &Canvas, x: u32, y: u32) -> [u8; 3] {
    let p = c.pixel(x, y).expect("in the canvas");
    [p[0], p[1], p[2]]
}

fn rgb_of(c: Argb) -> [u8; 3] {
    [c.r(), c.g(), c.b()]
}

// --------------------------------------------------------- controls --

/// The pattern: 2 px of 115, 2 px of 125 at 96 dpi; the cell doubles at
/// 192 dpi. Fails when the cell is 1 at every DPI.
#[test]
fn stripes_follow_the_integer_cell() {
    let mut c = Canvas::for_dpi(96);
    c.pattern(Rect::new(0, 0, 512, 360), &STRIPES);
    let row: Vec<u8> = (0..9).map(|x| rgb(&c, x, 7)[0]).collect();
    assert_eq!(row, [115, 115, 125, 125, 115, 115, 125, 125, 115]);
    assert_eq!(rgb(&c, 3, 300), [125, 125, 125], "identical on every row");

    let mut c = Canvas::for_dpi(192);
    assert_eq!((c.width(), c.height(), c.cell()), (1024, 720, 2));
    c.pattern(Rect::new(0, 0, 512, 360), &STRIPES);
    let row: Vec<u8> = (0..9).map(|x| rgb(&c, x, 7)[0]).collect();
    assert_eq!(row, [115, 115, 115, 115, 125, 125, 125, 125, 115]);
}

/// The fill draw's blend, `(a·c + (255−a)·d + 128) / 255`, with the error box's
/// `0xF0804040` over gray 115: R 127, G 67, B 67.
#[test]
fn fill_blends_with_the_clients_rounding() {
    let mut c = Canvas::for_dpi(96);
    c.pattern(Rect::new(0, 0, 512, 360), &STRIPES);
    c.fill(colour::ERROR_FILL, layout::ERROR_BOX);
    assert_eq!(rgb(&c, 32, 160), [127, 67, 67]);
    assert_eq!(rgb(&c, 31, 160), [125, 125, 125], "outside the rect");
}

/// The frame is 2 px; inside it the fill shows.
#[test]
fn frame_is_two_pixels() {
    let mut c = Canvas::for_dpi(96);
    c.fill(colour::FACE, layout::FOLDER_BOX);
    c.frame(colour::BOX_FRAME, layout::FOLDER_BOX, 2);
    let frame = rgb_of(colour::BOX_FRAME);
    assert_eq!(rgb(&c, 15, 230), frame);
    assert_eq!(rgb(&c, 16, 231), frame);
    assert_eq!(rgb(&c, 17, 232), rgb_of(colour::FACE));
    assert_eq!(rgb(&c, 403, 253), frame);
    assert_eq!(rgb(&c, 401, 251), rgb_of(colour::FACE));
}

/// The button raised: light `face + 0x40` top-left, `face − 0x40` inside
/// the bottom-right band, its outer line halved; pressed inverts the light.
/// Default adds the black frame and insets the bevel. Fails when a pressed
/// button takes `+0x40`.
#[test]
fn button_bevel_matches_draw_box() {
    let mut p = TextPainter::new();
    let rect = layout::CHANGE;
    let mut c = Canvas::for_dpi(96);
    c.button(&mut p, rect, colour::FACE, colour::BLACK, flags::BUTTON, "");
    assert_eq!(
        rgb(&c, 417, 230),
        [255, 255, 255],
        "light: 0xD4D0C8 + 0x40 clamped"
    );
    assert_eq!(
        rgb(&c, 495, 253),
        [0x4A, 0x48, 0x44],
        "outer: (face - 0x40) / 2"
    );
    assert_eq!(rgb(&c, 494, 252), [0x94, 0x90, 0x88], "dark: face - 0x40");
    assert_eq!(rgb(&c, 450, 240), rgb_of(colour::FACE));

    let mut c = Canvas::for_dpi(96);
    c.button(
        &mut p,
        rect,
        colour::FACE,
        colour::BLACK,
        flags::BUTTON | flags::PRESSED,
        "",
    );
    assert_eq!(
        rgb(&c, 417, 230),
        [0x94, 0x90, 0x88],
        "pressed: light is face - 0x40"
    );
    assert_eq!(rgb(&c, 418, 231), [0x94, 0x90, 0x88], "pressed: t1 = 2");

    let mut c = Canvas::for_dpi(96);
    c.button(
        &mut p,
        rect,
        colour::FACE,
        colour::BLACK,
        flags::BUTTON | flags::DEFAULT,
        "",
    );
    assert_eq!(rgb(&c, 417, 230), [0, 0, 0], "default: black frame");
    assert_eq!(rgb(&c, 418, 231), [255, 255, 255], "bevel inset by 1");
}

/// The progress line: `{l, t, l + ((r−l)·v >> 12), b}`, no track.
#[test]
fn progress_line_fills_by_twelve_bits() {
    let mut c = Canvas::for_dpi(96);
    c.pattern(Rect::new(0, 0, 512, 360), &STRIPES);
    c.progress(colour::TEXT, layout::PROGRESS, 0x800);
    assert_eq!(rgb(&c, 80 + 161, 331), rgb_of(colour::TEXT));
    assert_ne!(rgb(&c, 80 + 162, 331), rgb_of(colour::TEXT));
    assert_ne!(rgb(&c, 100, 334), rgb_of(colour::TEXT), "bottom exclusive");
}

/// The client's DXT1 rule: 565 → 888 by bit replication, the 3-colour mode's
/// index 3 transparent, `(a + 2b + 1) / 3` in the 4-colour mode; truncated
/// input refused.
#[test]
fn dxt1_follows_the_clients_rule() {
    let pal = dxt1::palette(0xFFFF, 0x0000);
    assert_eq!(pal[0], Some([255, 255, 255]));
    assert_eq!(pal[3], Some([85, 85, 85]));
    let pal = dxt1::palette(0x0000, 0xFFFF);
    assert_eq!(pal[2], Some([128, 128, 128]));
    assert_eq!(pal[3], None);
    // One block, 3-colour mode, every texel index 3: all transparent.
    let img = dxt1::decode(4, 4, &[0, 0, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF]).expect("one block");
    assert!(img.rgba.chunks(4).all(|px| px[3] == 0));
    assert!(dxt1::decode(8, 4, &[0; 8]).is_none(), "two blocks needed");
    assert!(dxt1::decode(0, 4, &[0; 8]).is_none());
}

/// Text lands inside its rect and nowhere else.
#[test]
fn text_is_drawn_and_clipped() {
    let mut p = TextPainter::new();
    let mut c = Canvas::for_dpi(96);
    let before = c.clone();
    let rect = Rect::new(100, 100, 130, 120);
    p.draw(&mut c, colour::BLACK, rect, 0, "Eden Eden Eden Eden");
    let mut inside = 0;
    for y in 0..360 {
        for x in 0..512 {
            if c.pixel(x, y) != before.pixel(x, y) {
                assert!(
                    (100..130).contains(&x) && (100..120).contains(&y),
                    "({x}, {y}) outside"
                );
                inside += 1;
            }
        }
    }
    assert!(inside > 20, "{inside} pixels drawn");
}

// ---------------------------------------------------------- screens --

/// `path`, a Windows path from its drive on, as this system writes one: itself
/// on Windows, else `C:\a\b` as `/c/a/b`, which has the same folders.
fn sys(path: &str) -> String {
    if cfg!(windows) {
        return path.to_owned();
    }
    let (drive, rest) = path.split_once(r":\").expect("a drive");
    format!("/{}/{}", drive.to_lowercase(), rest.replace('\\', "/"))
}

fn found(build: u32) -> FoundExe {
    FoundExe {
        path: PathBuf::from(sys(r"C:\Games\Guild Wars\Gw.exe")),
        build,
    }
}

fn detected(build: u32) -> Vec<DetectedInstall> {
    vec![
        DetectedInstall {
            dir: PathBuf::from(sys(r"C:\Games\Guild Wars")),
            game_dat: Some(PathBuf::from(sys(r"C:\Games\Guild Wars\Gw_copy.dat"))),
            game_dat_bytes: Some(4_200_000_000),
            exe: Some(found(build)),
        },
        DetectedInstall {
            dir: PathBuf::from(sys(r"D:\Games\Game 2")),
            game_dat: Some(PathBuf::from(sys(r"D:\Games\Game 2\Gw_copy.dat"))),
            game_dat_bytes: Some(4_100_000_000),
            exe: None,
        },
    ]
}

fn start(build: u32, profile: Option<ProfileFacts>) -> Startup {
    Startup {
        eden_version: "Eden 0.0.0 (0123456789+)".to_owned(),
        newest_known_build: CEILING,
        developer_switch: None,
        shift_held: false,
        developer: true,
        run_marker: None,
        profile,
        defaults: Defaults {
            install_root: PathBuf::from(sys(r"C:\Users\someone\AppData\Local\Eden")),
            portable_root: PathBuf::from(sys(r"D:\Eden\EdenData")),
            // The install default holds a container, so the data-source screen → the port screen
            // still
            // shows.
            present_containers: vec![PathBuf::from(sys(
                r"C:\Users\someone\AppData\Local\Eden\eden.container",
            ))],
        },
        earlier_eden: Some(EarlierEden {
            folder: PathBuf::from(sys(r"C:\Users\someone\AppData\Local\Eden")),
            files: [
                ("eden-prefs.txt", true),
                ("eden-keybinds.txt", true),
                ("Templates\\", true),
                (r"Chat\", false),
                ("system-guid.dat", true),
                ("pipeline-cache.bin", true),
            ]
            .map(|(name, ticked)| EarlierFile {
                name: name.to_owned(),
                ticked,
            })
            .to_vec(),
        }),
        detected: detected(build),
    }
}

fn profile(build: u32, read_only: bool) -> ProfileFacts {
    let mut p = ProfileFacts::defaults(
        SetupKind::Install,
        &PathBuf::from(sys(r"C:\Users\someone\AppData\Local\Eden")),
    );
    p.container = PathBuf::from(sys(r"E:\EdenData\eden.container"));
    p.game_exe = Some(found(build));
    p.game_dat = Some(PathBuf::from(sys(r"C:\Games\Guild Wars\Gw_copy.dat")));
    p.source = DataSource::ContainerThenGameDat;
    p.origin = Origin::IngestHead;
    p.cache_bytes = 48_700_000;
    p.container_bytes = 4_181_866_018;
    if read_only {
        p.container_state = FolderState::ReadOnly;
    }
    p
}

fn run(m: Machine, events: Vec<Event>) -> Machine {
    events.into_iter().fold(m, |m, e| m.step(e).0)
}

fn shown(m: &Machine) -> Screen {
    m.screen().expect("a screen shows")
}

fn pick(which: FolderKind, path: &str, state: FolderState, inside: bool) -> Event {
    Event::FolderPicked {
        which,
        folder: PickedFolder {
            path: PathBuf::from(sys(path)),
            state,
            inside_eden_folder: inside,
            holds_container: true,
            free_bytes: Some(120_500_000_000),
        },
    }
}

/// One of every `Screen`, with fake data, named for its file.
fn sample_screens() -> Vec<(&'static str, Screen)> {
    use Button as B;
    let p = |b| Event::Press(b);
    let first = || Machine::start(start(CEILING, None)).0;
    let first_bare = || {
        let mut s = start(CEILING, None);
        s.defaults.present_containers.clear();
        Machine::start(s).0
    };
    let home = |build, ro| Machine::start(start(build, Some(profile(build, ro)))).0;
    let to_game_files = |m| run(m, vec![p(B::Install), p(B::NotNow), p(B::Ok)]);
    let files = |damaged| CheckedFiles {
        checked: 58_210,
        total: 58_210,
        damaged,
        stopped: false,
    };
    let repaired = |repaired, still_damaged, downloaded, not_served| {
        Event::RepairDone(eden_client::image::RepairCounts {
            repaired,
            still_damaged,
            downloaded,
            not_served,
        })
    };
    let with_data = || {
        let mut profile = profile(CEILING, false);
        profile.container_present = true;
        Machine::start(start(CEILING, Some(profile))).0
    };
    let home_no_data = || {
        let mut profile = profile(CEILING, false);
        profile.game_dat = None;
        profile.container_present = false;
        profile.container_bytes = 0;
        profile.origin = Origin::Unknown;
        profile.source = DataSource::Container;
        let mut s = start(CEILING, Some(profile));
        s.defaults.present_containers.clear();
        Machine::start(s).0
    };
    let mut out = vec![
        ("welcome", shown(&first())),
        ("import", shown(&run(first(), vec![p(B::Install)]))),
        (
            "folders_install",
            shown(&run(first(), vec![p(B::Install), p(B::NotNow)])),
        ),
        (
            "folders_portable_5117",
            shown(&run(
                first(),
                vec![
                    p(B::Portable),
                    p(B::NotNow),
                    pick(
                        FolderKind::GameData,
                        r"C:\BigDisk\eden.container",
                        FolderState::Writable,
                        false,
                    ),
                ],
            )),
        ),
        (
            "folders_4503",
            shown(&run(
                first(),
                vec![
                    p(B::Install),
                    p(B::NotNow),
                    pick(
                        FolderKind::Settings,
                        r"C:\Program Files\Eden",
                        FolderState::NotWritable,
                        false,
                    ),
                ],
            )),
        ),
        (
            "folders_4504",
            shown(&run(
                first(),
                vec![
                    p(B::Install),
                    p(B::NotNow),
                    pick(
                        FolderKind::GameData,
                        r"R:\eden.container",
                        FolderState::ReadOnly,
                        false,
                    ),
                ],
            )),
        ),
        (
            // The settings folder cannot be moved: no "Change...".
            "folders_change",
            shown(&run(
                home(CEILING, false),
                vec![p(B::Settings), p(B::ChangeFolders)],
            )),
        ),
        ("game_files", shown(&to_game_files(first()))),
        (
            "game_files_5116",
            shown(&to_game_files(Machine::start(start(CEILING + 1, None)).0)),
        ),
        (
            "source",
            shown(&run(to_game_files(first()), vec![p(B::Next)])),
        ),
        // A first run with no container, with and without an archive.
        (
            "source_first_port",
            shown(&run(to_game_files(first_bare()), vec![p(B::Next)])),
        ),
        (
            "source_nothing",
            shown(&run(
                to_game_files(first_bare()),
                vec![Event::Detected(Vec::new()), p(B::Next)],
            )),
        ),
        (
            "port",
            shown(&run(to_game_files(first()), vec![p(B::Next), p(B::Next)])),
        ),
        (
            "port_running",
            shown(&run(
                to_game_files(first()),
                vec![
                    p(B::Next),
                    p(B::Next),
                    Event::Toggle(Check::DeleteSource),
                    p(B::Port),
                    Event::Progress { done: 3, total: 5 },
                ],
            )),
        ),
        (
            "download",
            shown(&run(
                to_game_files(first()),
                vec![Event::Detected(Vec::new()), p(B::Next), p(B::Next)],
            )),
        ),
        (
            "acquire_exe",
            shown(&run(
                to_game_files(first()),
                vec![
                    Event::Choose(Choice::Install(1)),
                    p(B::Next),
                    p(B::Next),
                    p(B::UseInPlace),
                ],
            )),
        ),
        (
            "account_folders",
            shown(&run(
                to_game_files(first()),
                vec![p(B::Next), p(B::Next), p(B::UseInPlace)],
            )),
        ),
        ("home", shown(&home(CEILING, false))),
        // No archive and no container: the home screen offers the
        // download; the download screen surveying (no bar), then mid-way (bar and count).
        ("home_no_data", shown(&home_no_data())),
        (
            "download_survey",
            shown(&run(
                home_no_data(),
                vec![
                    p(B::Download),
                    p(B::Download),
                    Event::Progress { done: 0, total: 0 },
                ],
            )),
        ),
        (
            "download_running",
            shown(&run(
                home_no_data(),
                vec![
                    p(B::Download),
                    p(B::Download),
                    Event::Progress {
                        done: 2_600_000_000,
                        total: 4_181_866_018,
                    },
                    Event::Speed(3_300_000),
                ],
            )),
        ),
        ("home_5116_4504", shown(&home(CEILING + 1, true))),
        (
            "settings",
            shown(&run(home(CEILING, false), vec![p(B::Settings)])),
        ),
        (
            // Settings → Advanced.
            "advanced",
            shown(&run(
                home(CEILING, false),
                vec![p(B::Settings), p(B::Advanced)],
            )),
        ),
        (
            // A custom auth typed, no key yet (refused).
            "servers",
            shown(&run(
                home(CEILING, false),
                vec![
                    p(B::Settings),
                    p(B::Advanced),
                    p(B::Servers),
                    Event::Typed("auth.example.invalid:6112".to_owned()),
                    Event::Focus(eden_client::setup::machine::Field::Portal),
                    Event::Typed("127.0.0.1:6601".to_owned()),
                ],
            )),
        ),
        (
            "preflight",
            shown(&run(home(CEILING, false), vec![p(B::Play)])),
        ),
        (
            "mode",
            shown(&run(
                home(CEILING, false),
                vec![p(B::Play), Event::PreflightDone(Vec::new())],
            )),
        ),
        (
            "mode_5116",
            shown(&run(
                home(CEILING + 1, false),
                vec![
                    p(B::Play),
                    Event::PreflightDone(vec![Finding {
                        code: 5110,
                        message: "The game has been updated since Eden last ported its data."
                            .to_owned(),
                        blocking: false,
                    }]),
                ],
            )),
        ),
        (
            "marker_5108",
            shown(
                &Machine::start(Startup {
                    run_marker: Some(RunMarker::Crashed {
                        last_exit: Some(
                            "panic: index out of bounds (agent_view.rs:2527)".to_owned(),
                        ),
                    }),
                    ..start(CEILING, Some(profile(CEILING, false)))
                })
                .0,
            ),
        ),
        (
            "session_5109",
            shown(&run(
                home(CEILING, false),
                vec![
                    p(B::Play),
                    Event::PreflightDone(Vec::new()),
                    p(B::Mode(Mode::Explorer)),
                    Event::GameWindowPresented,
                    Event::SessionFailed(Problem {
                        code: 5109,
                        message: "EDEN-1001: the connection to the game server was lost."
                            .to_owned(),
                    }),
                ],
            )),
        ),
        (
            "starting",
            shown(&run(
                home(CEILING, false),
                vec![
                    p(B::Play),
                    Event::PreflightDone(Vec::new()),
                    p(B::Mode(Mode::Explorer)),
                ],
            )),
        ),
        (
            "check_1_running",
            shown(&run(
                with_data(),
                vec![
                    p(B::CheckRepair),
                    Event::Progress {
                        done: 12_345,
                        total: 58_210,
                    },
                ],
            )),
        ),
        (
            "check_2_repairing",
            shown(&run(
                with_data(),
                vec![
                    p(B::CheckRepair),
                    Event::CheckDone(files(0)),
                    Event::Progress { done: 3, total: 17 },
                ],
            )),
        ),
        (
            "check_3_all_fine",
            shown(&run(
                with_data(),
                vec![
                    p(B::CheckRepair),
                    Event::CheckDone(files(0)),
                    repaired(0, 0, 0, 0),
                ],
            )),
        ),
        (
            "check_4_downloaded",
            shown(&run(
                with_data(),
                vec![
                    p(B::CheckRepair),
                    Event::CheckDone(files(0)),
                    repaired(0, 0, 15, 2),
                ],
            )),
        ),
        (
            "check_5_repaired",
            shown(&run(
                with_data(),
                vec![
                    p(B::CheckRepair),
                    Event::CheckDone(files(3)),
                    repaired(3, 0, 0, 0),
                ],
            )),
        ),
        (
            "check_6_no_connection",
            shown(&run(
                with_data(),
                vec![
                    p(B::CheckRepair),
                    Event::CheckDone(files(3)),
                    Event::JobFailed(Problem {
                        code: 5109,
                        message: "Nothing was repaired: Eden could not reach the \
 game's servers. Repairing needs an internet connection."
                            .to_owned(),
                    }),
                ],
            )),
        ),
        (
            "check_8_some_left",
            shown(&run(
                with_data(),
                vec![
                    p(B::CheckRepair),
                    Event::CheckDone(files(3)),
                    repaired(1, 2, 15, 1),
                ],
            )),
        ),
        (
            "check_9_repairing_damaged",
            shown(&run(
                with_data(),
                vec![
                    p(B::CheckRepair),
                    Event::CheckDone(files(3)),
                    Event::Progress { done: 7, total: 20 },
                ],
            )),
        ),
        (
            "check_7_stopped",
            shown(&run(
                with_data(),
                vec![
                    p(B::CheckRepair),
                    p(B::Cancel),
                    Event::CheckDone(CheckedFiles {
                        checked: 12_345,
                        stopped: true,
                        ..files(0)
                    }),
                ],
            )),
        ),
    ];
    // A caret mid-text and a selection, in a Servers
    // field and in the typed path.
    let left = |select| Event::Edit(EditOp::Move(Motion::Left, select));
    let mut servers_edit = vec![
        p(B::Settings),
        p(B::Advanced),
        p(B::Servers),
        Event::Typed("auth.example.invalid:6112".to_owned()),
    ];
    servers_edit.extend([
        left(false),
        left(false),
        left(false),
        left(false),
        left(false),
    ]);
    servers_edit.extend([
        left(true),
        left(true),
        left(true),
        left(true),
        left(true),
        left(true),
        left(true),
    ]);
    out.push((
        "servers_edit",
        shown(&run(home(CEILING, false), servers_edit)),
    ));
    let mut typed = shown(&run(first(), vec![p(B::Install), p(B::NotNow)]));
    // A typed path, not an archive this test opens: built by join, so the
    // retail-path check does not read it as one.
    let mut path = typed_path(&["C:", "Games", "Guild Wars", "Gw.dat"].join(r"\"));
    path.edit.apply(&EditOp::Move(Motion::WordLeft, false));
    path.edit.apply(&EditOp::Move(Motion::Left, false));
    for _ in 0..5 {
        path.edit.apply(&EditOp::Move(Motion::Left, true));
    }
    // The longest pages: a note under every row, a path typed, and both.
    let refused = |m: Machine, kinds: &[FolderKind]| {
        let pick = |&kind| {
            pick(
                kind,
                r"C:\Program Files\Eden",
                FolderState::NotWritable,
                false,
            )
        };
        shown(&run(m, kinds.iter().map(pick).collect()))
    };
    let folders = || run(first(), vec![p(B::Install), p(B::NotNow)]);
    let two = [FolderKind::Settings, FolderKind::GameData];
    let accounts = || {
        run(
            to_game_files(first()),
            vec![p(B::Next), p(B::Next), p(B::UseInPlace)],
        )
    };
    let four = [
        FolderKind::Accounts,
        FolderKind::Logs,
        FolderKind::Captures,
        FolderKind::ObjectiveRuns,
    ];
    out.push(("account_folders_4503", refused(accounts(), &four)));
    for (name, mut screen) in [
        ("folders_typed_path_4503", refused(folders(), &two[..1])),
        ("folders_typed_path_4503_twice", refused(folders(), &two)),
        ("accounts_typed_path", refused(accounts(), &[])),
        ("accounts_typed_path_4503", refused(accounts(), &four)),
    ] {
        screen.typed = Some(path.clone());
        out.push((name, screen));
    }
    typed.typed = Some(path);
    out.push(("folders_typed_path", typed));
    out.sort_by_key(|(name, _)| *name);
    out
}

/// The typed-path prompt the wiring puts on a screen.
fn typed_path(text: &str) -> eden_client::setup::machine::TypedPath {
    eden_client::setup::machine::TypedPath {
        edit: LineEdit::new(text),
        hint: "(type or paste a path; Enter uses it, Esc cancels)".to_owned(),
    }
}

/// Eden-made stand-in art (NOT the client's; that is read from a real
/// game executable, which `eden-ui` cannot unpack, see `dxt1`'s docs): a 460×136
/// DXT1 logo of gradient bands and a 16×16 icon with transparent corners.
fn stand_in_art() -> LauncherArt {
    let (bw, bh) = (115u32, 34u32);
    let mut blocks = Vec::new();
    for by in 0..bh {
        for bx in 0..bw {
            let r = u16::try_from(bx * 31 / bw).unwrap_or(0);
            let b = u16::try_from(by * 31 / bh).unwrap_or(0);
            let c0: u16 = (r << 11) | (0x28 << 5) | b;
            let c1: u16 = 0x2104;
            blocks.extend_from_slice(&c0.max(c1 + 1).to_le_bytes());
            blocks.extend_from_slice(&c1.to_le_bytes());
            let bits: u32 = if (bx + by) % 2 == 0 {
                0x0000_0000
            } else {
                0x5555_AAAA
            };
            blocks.extend_from_slice(&bits.to_le_bytes());
        }
    }
    let logo = dxt1::decode(460, 136, &blocks).expect("the stand-in logo");
    let mut icon = Vec::new();
    for i in 0..16 {
        let corner = matches!(i, 0 | 3 | 12 | 15);
        icon.extend_from_slice(&0xFEA0u16.to_le_bytes());
        icon.extend_from_slice(&0xFFE0u16.to_le_bytes()); // c0 <= c1: 3-colour mode
        icon.extend_from_slice(&(if corner { 0xFFFF_FF3Fu32 } else { 0 }).to_le_bytes());
    }
    let folder = dxt1::decode(16, 16, &icon).expect("the stand-in icon");
    LauncherArt {
        logo,
        folder: Some(folder),
        shadows: None,
    }
}

fn frame_runs(c: &Canvas, x: u32) -> usize {
    let frame = rgb_of(colour::BOX_FRAME);
    let mut runs = 0;
    let mut inside = false;
    for y in 0..c.height() {
        let hit = rgb(c, x, y) == frame;
        if hit && !inside {
            runs += 1;
        }
        inside = hit;
    }
    runs
}

fn red_pixels(c: &Canvas, r: Rect) -> usize {
    let mut n = 0;
    for y in r.t..r.b {
        for x in r.l..r.r {
            let [rr, g, b] = rgb(c, x, y);
            if rr > 150 && g < 80 && b < 80 {
                n += 1;
            }
        }
    }
    n
}

fn dark_pixels(c: &Canvas, r: Rect) -> usize {
    let mut n = 0;
    for y in r.t..r.b {
        for x in r.l..r.r {
            if rgb(c, x, y)[0] < 95 {
                n += 1;
            }
        }
    }
    n
}

/// Every `Screen` draws, with and without art; no art pixel without a
/// game executable, the stand-in logo at the client's snapped position with
/// one. Fails without the 4-pixel snap in `Canvas::image`.
#[test]
fn every_screen_draws_with_and_without_art() {
    let art = stand_in_art();
    let mut p = TextPainter::new();
    let screens = sample_screens();
    assert!(screens.len() >= 20);
    let ids: Vec<ScreenId> = screens.iter().map(|(_, s)| s.id).collect();
    for id in [
        ScreenId::Home,
        ScreenId::Welcome,
        ScreenId::Import,
        ScreenId::Folders,
        ScreenId::GameFiles,
        ScreenId::DataSource,
        ScreenId::PortGameDat,
        ScreenId::DownloadData,
        ScreenId::CheckData,
        ScreenId::AcquireExe,
        ScreenId::AccountFolders,
        ScreenId::Settings,
        ScreenId::Advanced,
        ScreenId::Preflight,
        ScreenId::Mode,
        ScreenId::Problem,
        ScreenId::Starting,
    ] {
        assert!(ids.contains(&id), "{id:?} has a sample");
    }
    let logo_px = {
        let i = (2 * 460 + 2) * 4;
        [art.logo.rgba[i], art.logo.rgba[i + 1], art.logo.rgba[i + 2]]
    };
    // Texel (2, 4) is in the stand-in's second block row; un-snapped, y = 52
    // would show texel (2, 2), which the fixture must tell apart.
    let snapped_px = {
        let i = (4 * 460 + 2) * 4;
        [art.logo.rgba[i], art.logo.rgba[i + 1], art.logo.rgba[i + 2]]
    };
    assert_ne!(
        snapped_px, logo_px,
        "the fixture tells texel rows 2 and 4 apart"
    );
    for (name, screen) in &screens {
        let bare = draw_screen(screen, None, &mut p, 96);
        let with = draw_screen(screen, Some(&art), &mut p, 96);
        assert_eq!((bare.width(), bare.height()), (512, 360), "{name}");
        assert_ne!(bare, with, "{name}: the art shows");
        assert_eq!(
            rgb(&with, 30, 50),
            logo_px,
            "{name}: logo at (28, 48), texel (2, 2)"
        );
        assert_eq!(
            rgb(&with, 30, 52),
            snapped_px,
            "{name}: top snapped to 48, texel (2, 4)"
        );
        assert_ne!(
            rgb(&bare, 30, 50),
            logo_px,
            "{name}: no art without a Gw.exe"
        );
    }
}

/// The folders screen has two path boxes, the account-folders screen four (the Objective
/// runs
/// folder), the home screen its option dialog box; the data-source screen
/// shows three choices. Counted from the pixels: one `#404040` run per box at
/// x = 16 (the box's left frame). Fails when only `folders[0]` is drawn.
#[test]
fn folder_boxes_and_choices_are_drawn() {
    let mut p = TextPainter::new();
    let screens = sample_screens();
    let get = |name: &str| {
        screens
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, s)| s.clone())
            .expect(name)
    };
    let folders_shot = draw_screen(&get("folders_install"), None, &mut p, 96);
    assert_eq!(frame_runs(&folders_shot, 16), 2);
    let accounts_shot = draw_screen(&get("account_folders"), None, &mut p, 96);
    assert_eq!(frame_runs(&accounts_shot, 16), 4);
    let home_shot = draw_screen(&get("home"), None, &mut p, 96);
    assert_eq!(
        (frame_runs(&home_shot, 16), frame_runs(&home_shot, 55)),
        (0, 1)
    );

    let source = get("source");
    assert_eq!(source.choices.len(), 3);
    // The radio rows are round; counted by their hits.
    let (_, hits) = super::launcher::draw_screen_with_hits(&source, None, &mut p, 96);
    let rows = hits
        .iter()
        .filter(|h| matches!(h.target, Target::Choice(_)))
        .count();
    assert_eq!(rows, 3, "three radio rows");
}

/// The home screen's footer is Eden's version alone, and the `5116` / `4504` warnings
/// show in red above the logo, their words without the code; without them that band has
/// no red. Fails without the footer.
#[test]
fn home_shows_the_version_line_and_warnings() {
    let mut p = TextPainter::new();
    let screens = sample_screens();
    let get = |name: &str| {
        screens
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, s)| s.clone())
            .expect(name)
    };
    let home = get("home");
    assert_eq!(home.footer.len(), 1, "{:?}", home.footer);
    let c = draw_screen(&home, None, &mut p, 96);
    assert!(
        dark_pixels(&c, Rect::new(15, 313, 497, 328)) > 50,
        "the version line"
    );
    assert_eq!(
        dark_pixels(&c, Rect::new(15, 343, 497, 358)),
        0,
        "no game-data line"
    );
    assert_eq!(red_pixels(&c, Rect::new(0, 0, 512, 48)), 0);

    let warned = get("home_5116_4504");
    let c = draw_screen(&warned, None, &mut p, 96);
    assert!(red_pixels(&c, Rect::new(0, 0, 512, 24)) > 30, "5116 line");
    assert!(red_pixels(&c, Rect::new(0, 24, 512, 48)) > 30, "4504 line");
    assert_eq!(
        super::launcher::line_text(&warned.lines[1]),
        "Read-only game data"
    );
}

// ------------------------------------------------------------ shots --

fn crc32(bytes: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for &b in bytes {
        c ^= u32::from(b);
        for _ in 0..8 {
            c = if c & 1 != 0 {
                0xEDB8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
        }
    }
    !c
}

/// A PNG with stored (uncompressed) deflate blocks: the same shape as
/// `eden-client`'s `tabard` test writer; no dependency.
fn png(w: u32, h: u32, rgba: &[u8]) -> Vec<u8> {
    let stride = usize::try_from(w).unwrap_or(0) * 4;
    let mut raw = Vec::with_capacity(rgba.len() + usize::try_from(h).unwrap_or(0));
    for row in rgba.chunks(stride) {
        raw.push(0);
        raw.extend_from_slice(row);
    }
    let mut z = vec![0x78, 0x01];
    let chunks: Vec<&[u8]> = raw.chunks(0xFFFF).collect();
    for (i, block) in chunks.iter().enumerate() {
        z.push(u8::from(i + 1 == chunks.len()));
        let len = u16::try_from(block.len()).unwrap_or(u16::MAX);
        z.extend_from_slice(&len.to_le_bytes());
        z.extend_from_slice(&(!len).to_le_bytes());
        z.extend_from_slice(block);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in &raw {
        a = (a + u32::from(byte)) % 65_521;
        b = (b + a) % 65_521;
    }
    z.extend_from_slice(&((b << 16) | a).to_be_bytes());
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut chunk = |kind: &[u8; 4], data: &[u8]| {
        out.extend_from_slice(&u32::try_from(data.len()).unwrap_or(0).to_be_bytes());
        let mut body = kind.to_vec();
        body.extend_from_slice(data);
        out.extend_from_slice(&body);
        out.extend_from_slice(&crc32(&body).to_be_bytes());
    };
    let mut ihdr = w.to_be_bytes().to_vec();
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    chunk(b"IHDR", &ihdr);
    chunk(b"IDAT", &z);
    chunk(b"IEND", &[]);
    out
}

#[test]
fn png_writer_frames_its_chunks() {
    let bytes = png(1, 1, &[1, 2, 3, 255]);
    assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
    assert_eq!(&bytes[12..16], b"IHDR");
    assert_eq!(crc32(b"IEND"), 0xAE42_6082);
    assert!(bytes.ends_with(&[0xAE, 0x42, 0x60, 0x82]));
}

/// Writes `<name>_nogwexe.png` and `<name>_gwexe.png` for every sample
/// screen into `EDEN_LAUNCHER_SHOTS`. The `_gwexe` art is the Eden-made
/// stand-in (see [`stand_in_art`]).
#[test]
#[ignore = "writes PNGs; set EDEN_LAUNCHER_SHOTS=<dir>"]
fn write_launcher_shots() {
    let dir = PathBuf::from(std::env::var("EDEN_LAUNCHER_SHOTS").expect("EDEN_LAUNCHER_SHOTS"));
    std::fs::create_dir_all(&dir).expect("the shot folder");
    let art = stand_in_art();
    let mut p = TextPainter::new();
    for (name, screen) in sample_screens() {
        for (suffix, art) in [("nogwexe", None), ("gwexe", Some(&art))] {
            let c = draw_screen(&screen, art, &mut p, 96);
            let path = dir.join(format!("{name}_{suffix}.png"));
            std::fs::write(&path, png(c.width(), c.height(), c.rgba())).expect("write");
        }
    }
    // `EDEN_LAUNCHER_FONT=<regular .ttf>[;<bold .ttf>]`
    // adds `<name>_sysfont.png`, the no-art screen (its 36 px header) in that face;
    // `EDEN_LAUNCHER_FONT_LARGE` the same for the sizes above 20 px (`-b`).
    let face = |var: &str| {
        std::env::var(var).ok().map(|files| {
            let mut files = files
                .split(';')
                .map(|f| std::fs::read(f).expect("the font file"));
            super::text::SystemFace {
                regular: files.next().expect("a regular face"),
                bold: files.next(),
            }
        })
    };
    if let Some(dialog) = face("EDEN_LAUNCHER_FONT") {
        let mut sys = TextPainter::with_faces(dialog, face("EDEN_LAUNCHER_FONT_LARGE"));
        for (name, screen) in sample_screens() {
            let c = draw_screen(&screen, None, &mut sys, 96);
            let path = dir.join(format!("{name}_sysfont.png"));
            std::fs::write(&path, png(c.width(), c.height(), c.rgba())).expect("write");
        }
    }
    // `EDEN_LAUNCHER_GAME_EXE=<game executable>` adds the
    // client's own art (logo, icon, the old choose-folder shadows).
    if let Ok(exe) = std::env::var("EDEN_LAUNCHER_GAME_EXE") {
        let bytes = std::fs::read(exe).expect("the Gw.exe");
        let art = eden_client::setup::art::launcher_art(&bytes).expect("a PE image");
        let real = LauncherArt {
            logo: art
                .logo
                .ok()
                .and_then(|d| dxt1::decode(d.w, d.h, &d.blocks))
                .expect("its logo"),
            folder: art
                .folder
                .ok()
                .and_then(|d| dxt1::decode(d.w, d.h, &d.blocks)),
            shadows: art
                .shadows
                .ok()
                .and_then(|d| dxt1::decode(d.w, d.h, &d.blocks)),
        };
        for (name, screen) in sample_screens() {
            let c = draw_screen(&screen, Some(&real), &mut p, 96);
            let path = dir.join(format!("{name}_realgwexe.png"));
            std::fs::write(&path, png(c.width(), c.height(), c.rgba())).expect("write");
        }
    }
    let c = draw_screen(&sample_screens()[0].1, None, &mut p, 192);
    std::fs::write(
        dir.join("dpi192_sample.png"),
        png(c.width(), c.height(), c.rgba()),
    )
    .expect("write");
}

/// The box tops of `screen`'s folder rows, logical, at 96 dpi without art's
/// shadows: where the box frame's first row stands under its left edge.
fn folder_boxes(c: &Canvas) -> Vec<u32> {
    let frame = |y: u32| rgb(c, layout::FOLDER_BOX.l, y) == rgb_of(colour::BOX_FRAME);
    let starts = |&y: &u32| frame(y) && !frame(y - 1);
    (200..super::LOGICAL_H).filter(starts).collect()
}

fn with_shadows(texel: impl Fn(u32, u32) -> u8) -> LauncherArt {
    let texels = (0..84).flat_map(|y| (0..512).map(move |x| (x, y)));
    LauncherArt {
        shadows: Some(Image {
            w: 512,
            h: 84,
            rgba: texels
                .flat_map(|(x, y)| {
                    let grey = texel(x, y);
                    [grey, grey, grey, 0xFF]
                })
                .collect(),
        }),
        ..stand_in_art()
    }
}

/// **EVERY FOLDER ROW HAS ITS OWN SHADOW**, and that of a button only where
/// there is one: the settings folder that cannot be moved has none right of
/// its box. A shadow only darkens the background; no box, button or word is
/// under one, also where the rows stand close.
///
/// Fails when only the first row has shadows, when every row has the button's,
/// or when each row's shadow is drawn just before its box.
#[test]
fn every_folder_row_has_its_own_shadow() {
    let screens = sample_screens();
    let mut p = TextPainter::new();
    let plain = stand_in_art();
    let mut checked = 0;
    for (name, screen) in screens
        .iter()
        .filter(|(name, _)| ["folders_change", "folders_4503", "account_folders"].contains(name))
    {
        let without = draw_screen(screen, Some(&plain), &mut p, 96);
        let white = draw_screen(screen, Some(&with_shadows(|_, _| 0xFF)), &mut p, 96);
        assert_eq!(white, without, "{name}: a white image changes nothing");
        let with = draw_screen(screen, Some(&with_shadows(|_, _| 0x80)), &mut p, 96);
        let dark = |x: u32, y: u32| {
            let (now, was) = (rgb(&with, x, y), rgb(&without, x, y));
            assert!(now[0] <= was[0], "{name}: ({x}, {y}) is brighter");
            now != was
        };
        let tops = folder_boxes(&without);
        assert_eq!(tops.len(), screen.folders.len(), "{name}");
        for (folder, top) in screen.folders.iter().zip(tops) {
            let button = screen.find_button(Button::ChangeFolder(folder.which));
            assert!(dark(5, top + 12), "{name}: left of the box at {top}");
            assert!(dark(410, top + 12), "{name}: right of the box at {top}");
            assert_eq!(dark(505, top + 12), button.is_some(), "{name}: at {top}");
            let (field, change) = (layout::FOLDER_BOX, layout::CHANGE);
            let button = button.map(|_| (change.l, change.r));
            // The bevel leaves a corner of the button to the background.
            for (l, r) in [Some((field.l, field.r)), button].into_iter().flatten() {
                let inside = (top + 1..top + 23).flat_map(|y| (l + 1..r - 1).map(move |x| (x, y)));
                assert_eq!(inside.filter(|&(x, y)| dark(x, y)).count(), 0, "{name}");
            }
            checked += 1;
        }
    }
    assert_eq!(checked, 8, "two pages of two rows and one of four");
}

/// **A SHADOW TOUCHES ITS BOX AND ITS BUTTON ON ALL FOUR SIDES** in every row
/// and at every DPI: the image's texels right at the controls are black here,
/// and so is every pixel right at them.
///
/// Fails when the shadow's place is snapped to 4 cells, or its texels are drawn
/// in whole cells.
#[test]
fn a_shadow_keeps_to_its_box_at_every_dpi() {
    let (rows, columns) = ([15, 40, 43, 68], [14, 404, 416, 496]);
    let ring = with_shadows(|x, y| {
        if rows.contains(&y) || columns.contains(&x) {
            0
        } else {
            0xFF
        }
    });
    let screens = sample_screens();
    let (_, screen) = screens
        .iter()
        .find(|(name, _)| *name == "folders_install")
        .expect("the folders screen");
    let mut p = TextPainter::new();
    let tops = folder_boxes(&draw_screen(screen, Some(&stand_in_art()), &mut p, 96));
    assert_eq!(tops.len(), 2);
    for dpi in [96, 120, 144, 168, 192, 240] {
        let c = draw_screen(screen, Some(&ring), &mut p, dpi);
        for control in tops.iter().flat_map(|&t| {
            [layout::FOLDER_BOX, layout::CHANGE].map(|r| Rect::new(r.l, t, r.r, t + 24))
        }) {
            let (l, t, w, h) = c.device_rect(control);
            for (x, y) in [
                (l - 1, t + h / 2),
                (l + w, t + h / 2),
                (l + w / 2, t - 1),
                (l + w / 2, t + h),
            ] {
                assert_eq!(rgb(&c, x, y), [0; 3], "{dpi} dpi, {control:?}, ({x}, {y})");
            }
        }
    }
}

/// **NO CONTROL STANDS ON ANOTHER**: on every page no two buttons, check rows,
/// choices or fields overlap, and no folder box or note reaches under one.
/// Every folder has its box and every note is shown, also with a path being
/// typed and a note on each row.
///
/// Fails when labels stand above the boxes and notes under them, whatever the
/// room.
#[test]
fn no_control_overlaps_another_on_any_page() {
    let art = stand_in_art();
    let mut p = TextPainter::new();
    for (name, screen) in sample_screens() {
        let (c, hits) = draw_screen_with_hits(&screen, Some(&art), &mut p, 96);
        let mut controls: Vec<Rect> = hits.iter().map(|hit| hit.rect).collect();
        if matches!(screen.id, ScreenId::Folders | ScreenId::AccountFolders) {
            let boxes = folder_boxes(&c);
            assert_eq!(boxes.len(), screen.folders.len(), "{name}");
            let field = layout::FOLDER_BOX;
            controls.extend(
                boxes
                    .iter()
                    .map(|&t| Rect::new(field.l, t, field.r, t + 24)),
            );
            let red = |rows: std::ops::Range<u32>| {
                let mut texels = rows.flat_map(|y| (45..320).map(move |x| (x, y)));
                texels.any(|(x, y)| {
                    let [r, g, b] = rgb(&c, x, y);
                    r > g.saturating_add(60) && r > b.saturating_add(60)
                })
            };
            let button_row = layout::BUTTON_ROW_T;
            let ends = boxes.iter().skip(1).copied().chain([button_row]);
            for ((&top, end), folder) in boxes.iter().zip(ends).zip(&screen.folders) {
                let (within, under) = (red(top..top + 24), red(top + 24..end));
                assert_eq!(within || under, folder.note.is_some(), "{name} at {top}");
                assert!(
                    !under || end - top >= 24 + 17,
                    "{name}: a note's line at {top}"
                );
            }
            assert!(
                !red(button_row..super::LOGICAL_H),
                "{name}: a note among the buttons"
            );
        }
        for (n, a) in controls.iter().enumerate() {
            for b in &controls[n + 1..] {
                let apart = a.r <= b.l || b.r <= a.l || a.b <= b.t || b.b <= a.t;
                assert!(apart, "{name}: {a:?} and {b:?}");
            }
        }
    }
}

#[test]
fn unused_image_struct_is_constructible() {
    let img = Image {
        w: 1,
        h: 1,
        rgba: vec![0, 0, 0, 0],
    };
    let mut c = Canvas::for_dpi(96);
    let before = c.clone();
    c.image(Rect::new(0, 0, 4, 4), &img);
    assert_eq!(c, before, "a transparent texel draws nothing");
}

/// Input: every control is recorded where it is drawn, so a press at
/// its centre names it. The home screen (text buttons), the data-source screen (radio rows plus
/// push
/// buttons), the mode screen and Settings (text buttons) each map their centres back; a
/// press on the logo names nothing. Settings is the longest text-button list,
/// and its game-data line can wrap: Back, the last row, must still be drawn.
///
/// Fails when `push_button` records no hit, or when `hit_at` takes the first hit instead of
/// the last (the overlap case at the end: two hits on one rect, the later drawn wins).
#[test]
fn every_drawn_control_is_hit_at_its_centre() {
    use super::launcher::{Hit, Target, draw_screen_with_hits, hit_at};
    let screens = sample_screens();
    let get = |name: &str| {
        screens
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, s)| s.clone())
            .expect(name)
    };
    let mut p = TextPainter::new();
    for name in ["home", "source", "mode", "settings", "advanced"] {
        let screen = get(name);
        let (_, hits) = draw_screen_with_hits(&screen, None, &mut p, 96);
        for row in &screen.buttons {
            let hit = hits
                .iter()
                .find(|h| h.target == Target::Button(row.button))
                .unwrap_or_else(|| panic!("{name}: {:?} was not recorded", row.button));
            let (x, y) = (
                u32::midpoint(hit.rect.l, hit.rect.r),
                u32::midpoint(hit.rect.t, hit.rect.b),
            );
            assert_eq!(
                hit_at(&hits, x, y),
                Some(Target::Button(row.button)),
                "{name}"
            );
        }
        for row in &screen.choices {
            assert!(
                hits.iter().any(|h| h.target == Target::Choice(row.choice)),
                "{name}"
            );
        }
        assert_eq!(
            hit_at(&hits, 256, 100),
            None,
            "{name}: the logo is no control"
        );
    }
    let overlap = [
        Hit {
            rect: Rect::new(0, 0, 10, 10),
            target: Target::Button(Button::Back),
            text: None,
        },
        Hit {
            rect: Rect::new(0, 0, 10, 10),
            target: Target::Button(Button::Next),
            text: None,
        },
    ];
    assert_eq!(hit_at(&overlap, 5, 5), Some(Target::Button(Button::Next)));
    assert_eq!(hit_at(&overlap, 10, 5), None, "the right edge is exclusive");
}

// ------------------------------------------------- the launcher's --

/// The ink runs of row `y0..y1` of `c`: `(first column, width)` of each run
/// of columns that hold any pixel other than the canvas's pre-fill.
fn ink_runs(c: &Canvas, x_end: u32, y0: u32, y1: u32) -> Vec<(u32, u32)> {
    let face = rgb_of(super::BTN_FACE);
    let inked = |x: u32| (y0..y1).any(|y| rgb(c, x, y) != face);
    let mut runs = Vec::new();
    let mut x = 0;
    while x < x_end {
        if inked(x) {
            let start = x;
            while x < x_end && inked(x) {
                x += 1;
            }
            runs.push((start, x - start));
        } else {
            x += 1;
        }
    }
    runs
}

/// Identical glyphs are drawn with identical bitmaps at a constant pitch, ±0
/// px, at 100 % and 150 %, and at a pen position that is not a whole pixel
/// (centred).
///
/// Fails with `subpixel_binning` on (the `i` runs are 2 and 3 px wide by bin),
/// or with the pen taken from `epaint`'s positions with no integer advance (the
/// pitch alternates 4/3).
#[test]
fn identical_glyphs_have_one_width_and_one_pitch() {
    let mut p = TextPainter::new();
    for dpi in [96, 144] {
        for text in ["iiiiiiii", "llllllll", "mmmmmm"] {
            for flags in [0, super::text_flags::CENTRE] {
                let mut c = Canvas::for_dpi(dpi);
                let rect = Rect::new(3, 10, 300, 40);
                p.draw(&mut c, Argb(0xFF00_0000), rect, flags, text);
                let (x0, y0, w, h) = c.device_rect(rect);
                let runs: Vec<(u32, u32)> = ink_runs(&c, x0 + w, y0, y0 + h)
                    .into_iter()
                    .filter(|&(x, _)| x >= x0)
                    .collect();
                assert_eq!(runs.len(), text.len(), "{dpi} {text:?} {flags}: {runs:?}");
                let widths: std::collections::BTreeSet<u32> =
                    runs.iter().map(|&(_, w)| w).collect();
                assert_eq!(widths.len(), 1, "{dpi} {text:?} {flags}: widths {runs:?}");
                let pitches: std::collections::BTreeSet<u32> =
                    runs.windows(2).map(|r| r[1].0 - r[0].0).collect();
                assert_eq!(pitches.len(), 1, "{dpi} {text:?} {flags}: pitch {runs:?}");
            }
        }
    }
}

fn sample(name: &str) -> Screen {
    sample_screens()
        .into_iter()
        .find(|(n, _)| *n == name)
        .map(|(_, s)| s)
        .expect(name)
}

fn hit_rect(hits: &[super::launcher::Hit], target: Target) -> Rect {
    hits.iter()
        .find(|h| h.target == target)
        .map(|h| h.rect)
        .expect("drawn")
}

/// The top-left device pixel of the darkest ink inside `r` (logical),
/// inset by `d`: `(min x, min y)` of pixels darker than 60.
fn ink_origin(c: &Canvas, r: Rect, d: u32) -> (u32, u32) {
    let (x0, y0, w, h) = c.device_rect(r.inset(d));
    let mut min = (u32::MAX, u32::MAX);
    for y in y0..y0.saturating_add(h) {
        for x in x0..x0.saturating_add(w) {
            if rgb(c, x, y)[0] < 60 {
                min = (min.0.min(x), min.1.min(y));
            }
        }
    }
    min
}

/// A pressed push button is drawn so: the light band becomes `face − 0x40` and
/// the label moves one pixel right and down.
///
/// Fails when `push_button` ignores `Interaction::pressed`.
#[test]
fn a_pressed_button_is_drawn_pressed() {
    let mut p = TextPainter::new();
    let s = sample("source");
    let next = Target::Button(Button::Next);
    let (up, hits) = draw_screen_interactive(&s, None, &mut p, 96, Interaction::default());
    let ui = Interaction {
        pressed: Some(next),
        hovered: None,
        ..Interaction::default()
    };
    let (down, _) = draw_screen_interactive(&s, None, &mut p, 96, ui);
    let r = hit_rect(&hits, next);
    // The default button is inset by 1 (its black frame): the light band's
    // first pixel is at (l + 1, t + 1).
    let lit = rgb_of(colour::FACE.offset(0x40));
    let dark = rgb_of(colour::FACE.offset(-0x40));
    assert_eq!(rgb(&up, r.l + 1, r.t + 1), lit);
    assert_eq!(rgb(&down, r.l + 1, r.t + 1), dark);
    let (ux, uy) = ink_origin(&up, r, 5);
    let (dx, dy) = ink_origin(&down, r, 5);
    assert_eq!((dx, dy), (ux + 1, uy + 1), "the label moves by one");
}

/// A hovered text button underlines; a push button has no hover look.
///
/// Fails when `text_button` ignores `Interaction::hovered`.
#[test]
fn a_hovered_text_button_underlines_and_a_push_button_does_not_change() {
    let mut p = TextPainter::new();
    let s = sample("welcome");
    let install = Target::Button(Button::Install);
    let (plain, hits) = draw_screen_interactive(&s, None, &mut p, 96, Interaction::default());
    let hovered = Interaction {
        pressed: None,
        hovered: Some(install),
        ..Interaction::default()
    };
    let (under, _) = draw_screen_interactive(&s, None, &mut p, 96, hovered);
    let r = hit_rect(&hits, install);
    let (left, top, width, height) = plain.device_rect(r);
    let differs = (top..top + height)
        .any(|row| (left..left + width).any(|col| rgb(&plain, col, row) != rgb(&under, col, row)));
    assert!(differs, "the hovered text button underlines");

    let s = sample("source");
    let next = Target::Button(Button::Next);
    let (plain, _) = draw_screen_interactive(&s, None, &mut p, 96, Interaction::default());
    let hovered = Interaction {
        pressed: None,
        hovered: Some(next),
        ..Interaction::default()
    };
    let (same, _) = draw_screen_interactive(&s, None, &mut p, 96, hovered);
    assert_eq!(plain.rgba(), same.rgba(), "no hover look on a push button");
}

/// A radio row's indicator is round, a check row's square: the indicator rect's
/// corner pixel is the bevel for a check box and the background for a radio.
///
/// Fails when `choice` draws `indicator` (the square).
#[test]
fn radio_rows_are_round_and_check_rows_square() {
    let mut p = TextPainter::new();
    let source = sample("source");
    let (c, hits) = super::launcher::draw_screen_with_hits(&source, None, &mut p, 96);
    let row = hits
        .iter()
        .find(|h| matches!(h.target, Target::Choice(_)))
        .expect("a radio row")
        .rect;
    let mut bare = Canvas::for_dpi(96);
    bare.pattern(Rect::new(0, 0, 512, 360), &STRIPES);
    assert_eq!(
        rgb(&c, 20, row.t + 3),
        rgb(&bare, 20, row.t + 3),
        "round: corner untouched"
    );
    assert_ne!(
        rgb(&c, 26, row.t + 9),
        rgb(&bare, 26, row.t + 9),
        "its centre is drawn"
    );

    let import = sample("import");
    let (c, hits) = super::launcher::draw_screen_with_hits(&import, None, &mut p, 96);
    let row = hits
        .iter()
        .find(|h| matches!(h.target, Target::Check(_)))
        .expect("a check row")
        .rect;
    assert_ne!(
        rgb(&c, 20, row.t + 3),
        rgb(&bare, 20, row.t + 3),
        "square: corner drawn"
    );
}

/// A disabled label is etched (white under `#808080`), not a flat light grey that
/// vanishes on the stripes. Fixture: the data-source screen with no container there and
/// no archive, its rows disabled.
///
/// Fails when disabled labels are one flat colour.
#[test]
fn a_disabled_label_is_etched() {
    let mut p = TextPainter::new();
    let m = Machine::start(Startup {
        defaults: Defaults {
            present_containers: Vec::new(),
            ..start(CEILING, None).defaults
        },
        ..start(CEILING, None)
    })
    .0;
    let m = run(
        m,
        vec![
            Event::Press(Button::Install),
            Event::Press(Button::NotNow),
            Event::Press(Button::Ok),
            Event::Detected(Vec::new()),
            Event::Press(Button::Next),
        ],
    );
    let s = shown(&m);
    assert_eq!(s.id, ScreenId::DataSource);
    let off = s
        .choices
        .iter()
        .find(|c| !c.enabled)
        .map(|c| c.choice)
        .expect("a disabled row");
    let (canvas, hits) = super::launcher::draw_screen_with_hits(&s, None, &mut p, 96);
    let row = hit_rect(&hits, Target::Choice(off));
    let label = Rect::new(38, row.t, 300, row.b);
    let (left, top, width, height) = canvas.device_rect(label);
    let colours: Vec<[u8; 3]> = (top..top + height)
        .flat_map(|line| (left..left + width).map(move |col| (col, line)))
        .map(|(col, line)| rgb(&canvas, col, line))
        .collect();
    assert!(colours.contains(&[255, 255, 255]), "the etch");
    assert!(colours.contains(&rgb_of(colour::DISABLED)), "the grey text");
}

/// Every row and both buttons fit at 100 % and 150 %: the data-source screen with the
/// disabled row's reason line, and the game-files screen (where Browse opens it) with the
/// typed-path prompt open under its `5116` line.
///
/// Fails when the button row is at y 360 (off the window).
#[test]
fn the_file_screens_fit_with_their_extra_lines() {
    let mut p = TextPainter::new();
    let line = |text: &str| eden_client::setup::machine::Line {
        text: text.to_owned(),
        tone: eden_client::setup::machine::Tone::Normal,
        code: None,
    };
    let mut source = sample("source");
    source.lines.insert(
        0,
        line(r"No container in C:\Users\someone\AppData\Local\Eden\eden.container yet, and no Gw.dat: go Back and pick a game folder."),
    );
    let mut game_files = sample("game_files_5116");
    // As the wiring adds it: the prompt, first, with an error line under it.
    game_files.typed = Some(typed_path(r"C:\Games\Guild Wars"));
    game_files
        .lines
        .insert(0, line(r"No Gw.dat at C:\Games\Guild Wars."));
    for (s, rows, buttons) in [
        (&source, 3, [Button::Back, Button::Next]),
        (&game_files, 3, [Button::Browse, Button::Next]),
    ] {
        for dpi in [96, 144] {
            let (_, hits) = super::launcher::draw_screen_with_hits(s, None, &mut p, dpi);
            for b in buttons {
                assert!(
                    hits.iter()
                        .any(|h| h.target == Target::Button(b) && h.rect.b <= 360),
                    "{:?} {dpi}: {b:?}",
                    s.id
                );
            }
            let drawn = hits
                .iter()
                .filter(|h| matches!(h.target, Target::Choice(_)))
                .count();
            assert_eq!(drawn, rows, "{:?} {dpi}: the rows", s.id);
        }
    }
    // The data-source screen's own reason lines are drawn (a longer one, wrapped to
    // three lines, was dropped).
    for name in ["source_nothing"] {
        let s = sample(name);
        assert!(!s.lines.is_empty(), "{name}: a reason line");
        let mut bare = s.clone();
        bare.lines.clear();
        for dpi in [96, 144] {
            assert!(
                draw_screen(&s, None, &mut p, dpi) != draw_screen(&bare, None, &mut p, dpi),
                "{name} {dpi}: the line is drawn"
            );
        }
    }
}

/// Over every sample screen no control leaves the
/// 512×360 window, and on the option lists (the welcome screen, the mode screen) every row is drawn
/// at
/// least a size-1 text line tall. Fixture: `mode_5116`, four modes under
/// two wrapped warnings and the skip box.
///
/// Fails with one column always: its rows are 16 px (the labels cut).
#[test]
fn launcher_controls_stay_in_the_window() {
    use eden_client::setup::machine::ScreenId;
    let mut p = TextPainter::new();
    for (name, s) in sample_screens() {
        let (_, hits) = super::launcher::draw_screen_with_hits(&s, None, &mut p, 96);
        for h in &hits {
            assert!(h.rect.r <= 512 && h.rect.b <= 360, "{name}: {h:?}");
        }
        if matches!(s.id, ScreenId::Welcome | ScreenId::Mode) {
            for row in &s.buttons {
                let rect = hit_rect(&hits, Target::Button(row.button));
                assert!(rect.b - rect.t >= 20, "{name}: {:?} {rect:?}", row.button);
            }
        }
    }
}

/// A pre-flight failure's next step keeps the error box's last text row: the
/// row reads the same under a one-line reason and under a reason with a path
/// long enough to wrap past three rows, and every step fits that row.
/// **Fails if** the reason and the step wrap as one text (the long path then
/// pushes the step under the buttons).
#[test]
fn a_long_preflight_reason_leaves_the_next_step_its_row() {
    let long = format!(
        "Eden cannot write to a folder it needs. Settings folder: {}",
        r"C:\Users\someone\AppData\Local\Temp\a\long\folder\that\keeps\going\and\going\ro"
    );
    let draw = |reason: &str| {
        let m = run(
            Machine::start(start(CEILING, Some(profile(CEILING, false)))).0,
            vec![
                Event::Press(Button::Play),
                Event::PreflightDone(vec![Finding {
                    code: 4503,
                    message: reason.to_owned(),
                    blocking: true,
                }]),
            ],
        );
        let screen = shown(&m);
        assert_eq!(screen.id, ScreenId::Problem);
        draw_screen(&screen, None, &mut TextPainter::new(), 96)
    };
    let row = |c: &Canvas| -> Vec<u8> {
        let w = c.width() as usize;
        (236..254)
            .flat_map(|y| c.rgba()[(y * w + 44) * 4..(y * w + 468) * 4].to_vec())
            .collect()
    };
    let (short, long) = (draw("Eden cannot write to a folder it needs."), draw(&long));
    assert!(
        row(&short) == row(&long),
        "the step row changed under a long reason"
    );
    let mut p = TextPainter::new();
    for code in [5101, 5102, 4501, 2501, 5401, 5403, 4503, 4504] {
        let step = eden_client::setup::catalogue::next_step(code).expect("a step");
        let w = p.measure(super::text_flags::BOLD, step, None).0;
        assert!(w <= 468 - 44, "EDEN-{code}'s step is {w} px wide");
    }
}

/// The texel [`super::screen_stripes`] puts under screen pixel `x`, as
/// `nearest` sampling picks it.
fn stripe_at(s: &super::ScreenStripes, screen_w: f32, x: f32) -> [u8; 3] {
    let u = s.u[0] + (s.u[1] - s.u[0]) * x / screen_w;
    let i = (u * s.width as f32).floor() as usize;
    [s.texels[i * 4], s.texels[i * 4 + 1], s.texels[i * 4 + 2]]
}

/// The whole-screen stripes continue the frame's own: over the frame each
/// screen column is the frame canvas's column under it (same width, same
/// phase), and they run on, period four, to the left and right. A fractional
/// scale (1.37), an odd offset (37.3) and a canvas wider than
/// `cell · 512` (1300 at cell 2). Fails on stripes `w / 512` wide (the canvas
/// draws `cell` pixels, not `devW / 512`), on a phase off by a stripe, or on a
/// negative index wrapped with `%`.
#[test]
fn the_screen_stripes_continue_the_frames_without_a_seam() {
    let mut c = Canvas::new(1300, 914);
    assert_eq!(c.cell(), 2);
    c.pattern(Rect::new(0, 0, 512, 360), &STRIPES);
    let (screen_w, frame_x, scale) = (2400.0_f32, 37.3_f32, 1.37_f32);
    let frame_w = 1300.0 * scale;
    let s = super::screen_stripes(screen_w, frame_x, frame_w, [1300, 914]).expect("stripes");
    for col in [0_u32, 1, 2, 3, 4, 7, 640, 1297, 1299] {
        let x = frame_x + (col as f32 + 0.5) * scale;
        assert_eq!(
            stripe_at(&s, screen_w, x),
            rgb(&c, col, 10),
            "frame column {col}"
        );
    }
    // One stripe = 2 canvas pixels = 2.74 screen pixels; left of the frame the
    // stripe at index -1 is STRIPES[3], -3 is STRIPES[1].
    let stripe = 2.0 * scale;
    let grey = |a: Argb| [a.r(), a.g(), a.b()];
    assert_eq!(
        stripe_at(&s, screen_w, frame_x - 0.5 * stripe),
        grey(STRIPES[3])
    );
    assert_eq!(
        stripe_at(&s, screen_w, frame_x - 2.5 * stripe),
        grey(STRIPES[1])
    );
    assert_eq!(
        stripe_at(&s, screen_w, 0.2),
        grey(STRIPES[2]),
        "x 0.2: index -14"
    );
    // The row spans the screen: its right edge samples inside the row.
    assert!(s.u[0] >= 0.0 && s.u[1] <= 1.0, "{:?}", s.u);
    let px_per_texel = screen_w / ((s.u[1] - s.u[0]) * s.width as f32);
    assert!(
        (px_per_texel - stripe).abs() < 1e-3,
        "{px_per_texel} vs {stripe}"
    );
}
