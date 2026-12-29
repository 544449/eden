use eden_ui::game::GameInput;

use eden_ui::game::ResizeMode;
use eden_ui::game::inspect::{Enabled, ProbeRow, TextSource};
use eden_ui::game::{DeviceRect, FrameId};

use eden_platform::GameKeyboard;
use eden_ui::game::{MouseButton, UiKey};

use std::time::Duration;

use super::input::{ImeTrack, PASTE_MAX, ime_at, serve_clipboard, swipe_distance};
use super::probe::OutlineClass;
use super::{
    Command, GameScene, KeyIn, Layer, caps_lock_from_text, command_for, egui_keys, game_ui_key,
    outlines, root_key, route, tick_delay, topmost_window,
};

fn press(x: f32, y: f32, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos: egui::pos2(x, y),
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    }
}

fn key(key: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }
}

/// The demo's layout lives in Eden's local data directory,
/// never under the working directory's `target/`.
#[test]
fn the_demo_layout_is_kept_in_the_local_data_directory() {
    if let Some(path) = super::demo_spec().layout {
        assert!(path.is_absolute(), "{}", path.display());
        assert!(path.ends_with(super::LAYOUT_FILE), "{}", path.display());
    }
}

/// The layout is written where it is asked to be, its directory made
/// first, and read back from there.
#[test]
fn a_saved_layout_is_read_back_from_its_path() {
    let dir = std::env::temp_dir().join(format!("eden-layout-{}", std::process::id()));
    let path = dir.join("nested").join("layout.txt");
    let _ = std::fs::remove_dir_all(&dir);
    let file = eden_ui::game::LayoutFile {
        resize_mode: ResizeMode::Edges,
        ..eden_ui::game::LayoutFile::default()
    };
    super::save_layout(&path, &file);
    let read = super::load_layout(&path);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(read.map(|f| f.resize_mode), Some(ResizeMode::Edges));
}

/// A set archive that will not open names its path and the fix; only an unset
/// one says "not set". **Fails if** every open error reads as `NoArchive`.
#[test]
fn a_set_archive_that_will_not_open_is_not_called_unset() {
    use super::DemoError;

    let error = std::io::Error::new(std::io::ErrorKind::NotFound, "the file was not found");
    let dat = std::path::Path::new(r"C:\nope\archive.dat");
    let set = DemoError::source(Some(dat), &error).to_string();
    assert!(
        set.contains(r"C:\nope\archive.dat")
            && set.contains("the file was not found")
            && set.contains("EDEN_GAME_DAT")
            && !set.contains("not set"),
        "{set}"
    );
    let unset = DemoError::source(None, &error).to_string();
    assert!(unset.contains("not set"), "{unset}");
}

/// No sound file, for a silent engine.
struct NoFiles;

impl eden_audio::SoundFiles for NoFiles {
    fn read(&mut self, _: u32) -> std::task::Poll<Option<std::sync::Arc<[u8]>>> {
        std::task::Poll::Ready(None)
    }
}

/// The login screen over the real archive, silent and with no window;
/// `None` (reported) without the archive.
fn real_login() -> Option<super::UiDemo> {
    if !crate::ui_demo::real_data::archive_named() {
        return None;
    }
    let spec = super::WindowSpec {
        title: "test",
        build: crate::ui_pregame::PregameContent::build,
        layout: None,
    };
    let silent = eden_audio::SoundEngine::new(Box::new(eden_audio::NullDevice), Box::new(NoFiles));
    let mut demo = super::UiDemo::new(&spec, egui::Context::default())
        .with_audio(crate::audio::Audio::over(silent));
    let scene = super::GameScene::open(super::DEMO_SIZE, super::UiScaleLevel::Normal, spec.build);
    demo.scene = Some(scene.expect("the scene opens"));
    Some(demo)
}

/// The screens outlive their renderer: what was typed at login stays, the
/// frames drawn while no renderer builds keep their uploads for the one that
/// does, and that one gets egui's font atlas and every texture the screen
/// draws; a failed build is waited for. **Fails if** a lost device is only
/// noted, if a frame with no renderer drops its work or draws on at the
/// skipped frame's pace, if `drop_device` makes a new scene, or if it leaves
/// the owed work or the sent textures.
#[test]
fn the_screens_outlive_their_renderer() {
    use crate::epaint_adapter::{UiTextures, texture_id};
    use eden_platform::SurfaceHandler as _;
    use eden_ui::game::widgets::edit_box::EditBox;
    let whole = |textures: &UiTextures| -> std::collections::HashSet<_> {
        let uploads = textures.uploads();
        uploads.iter().filter(|u| u.whole).map(|u| u.id).collect()
    };
    let typed = |demo: &mut super::UiDemo| {
        let tree = &mut demo.scene.as_mut().expect("the scene").tree;
        let account = tree.key_focus().expect("the account has the focus");
        tree.control_mut::<EditBox>(account)
            .and_then(|edit| edit.number())
    };
    let font = texture_id(egui::TextureId::default());
    let Some(mut demo) = real_login() else {
        return;
    };
    demo.game_keyboard(GameKeyboard::Text("123".to_owned()));
    for _ in 0..3 {
        let _ = demo.frame(egui::RawInput::default());
    }
    assert_eq!(typed(&mut demo), Some(123));
    let first = whole(&demo.pending);
    assert!(first.contains(&font), "egui's atlas is kept");

    // The loss as the frame gets it: from the wait for the one in flight.
    let gate = eden_render::frame_gate::FrameGate::default();
    let wait = || Err(eden_render::RenderError::device_lost("wait"));
    gate.hold(Box::new(wait)).expect("no earlier frame");
    let lost = gate.wait().expect_err("the device is lost");
    let other = eden_render::RenderError::NoDepthAttachment;
    assert!(!demo.renderer_failed(&other), "drawn on");
    assert_eq!(whole(&demo.pending), first, "nothing is dropped");
    assert!(demo.renderer_failed(&lost), "the rebuild starts");
    assert!(whole(&demo.pending).is_empty(), "the lost device's");
    assert_eq!(typed(&mut demo), Some(123), "what was typed stays");

    for _ in 0..6 {
        let _ = demo.build_retry.failed(std::time::Instant::now());
    }
    let out = demo.frame(egui::RawInput::default());
    assert!(
        out.repaint_after > eden_render::compose::SKIPPED_RETRY,
        "the next try is waited for: {:?}",
        out.repaint_after
    );
    let sent = whole(&demo.pending);
    assert!(sent.contains(&font), "egui's atlas is sent again");
    let gw = demo.scene.as_mut().expect("the scene").frame();
    let layers = gw.layers.iter().flat_map(|layer| layer.draws.iter());
    let drawn: Vec<_> = gw.draws.iter().chain(layers).collect();
    assert!(!drawn.is_empty(), "the login draws");
    for draw in drawn {
        let id = texture_id(draw.mesh.texture_id);
        assert!(sent.contains(&id), "{id:?} is drawn and was not sent again");
    }
}

/// A renderer that will not start says what to do, with its cause.
/// **Fails if** the line is the renderer's bare step ("... failed").
#[test]
fn a_graphics_failure_says_what_to_do() {
    let text = super::graphics_failure(&eden_render::RenderError::NoPhysicalDevice);
    assert!(
        text.contains("no Vulkan physical device") && text.contains("driver"),
        "{text}"
    );
}

/// egui's input is in POINTS and `GameInput` in device pixels, so every
/// position is multiplied by `pixels_per_point`. At 1.0 (a 100 % display)
/// a missing multiply is invisible, which is why this runs at 1.5.
#[test]
fn input_positions_become_device_pixels() {
    let (mut capture, mut inside) = (None, false);
    let out = route(
        &[
            egui::Event::PointerMoved(egui::pos2(10.0, 20.0)),
            press(10.0, 20.0, true),
            press(30.0, 2.0, false),
        ],
        1.5,
        false,
        &mut capture,
        &mut inside,
        &mut None,
    );
    assert_eq!(
        out,
        [
            GameInput::PointerMoved([15.0, 30.0]),
            GameInput::Button {
                pos: [15.0, 30.0],
                button: MouseButton::Primary,
                pressed: true
            },
            GameInput::Button {
                pos: [45.0, 3.0],
                button: MouseButton::Primary,
                pressed: false
            },
        ]
    );
}

fn row(id: u32, kind: &'static str, parent: Option<u32>) -> ProbeRow {
    ProbeRow {
        id: FrameId::synthetic(id),
        kind,
        name: Some("Named"),
        code: Some(id),
        parent: parent.map(FrameId::synthetic),
        depth: 0,
        focused: false,
        rect: DeviceRect {
            x: 0.0,
            y: 0.0,
            w: 1.0,
            h: 1.0,
        },
        hovered: false,
        pressed: false,
        enabled: Enabled::On,
        text: TextSource::None,
        skin: (kind == "window").then_some(DeviceRect {
            x: -3.0,
            y: -12.0,
            w: 7.0,
            h: 18.0,
        }),
        resizable: [kind == "window"; 2],
    }
}

fn bits(r: DeviceRect) -> [u32; 4] {
    [r.x, r.y, r.w, r.h].map(f32::to_bits)
}

/// A stand-in for `inspect::grip_rects`: window 1 has one grip box, every
/// other frame none.
fn grips_of(id: FrameId) -> Vec<DeviceRect> {
    if id == FrameId(1) {
        vec![DeviceRect {
            x: 244.0,
            y: 102.0,
            w: 56.0,
            h: 48.0,
        }]
    } else {
        Vec::new()
    }
}

/// Root 0; focused window 1 with children 2, 3 and 3's viewport 4; an
/// unfocused window 5 with child 6; popup 7 (parent: the root) owned by 3,
/// with row 8 under it. Listed popup-first to prove order does not matter.
fn rows() -> Vec<ProbeRow> {
    vec![
        row(7, "drop_list_popup", Some(0)),
        row(8, "label", Some(7)),
        row(0, "root", None),
        row(1, "window", Some(0)),
        row(2, "button", Some(1)),
        row(3, "drop_list", Some(1)),
        row(4, "viewport", Some(3)),
        row(5, "window", Some(0)),
        row(6, "button", Some(5)),
    ]
}

fn popup_of(id: FrameId) -> Option<FrameId> {
    (id == FrameId(3)).then_some(FrameId(7))
}

/// F6's rule: one outline per frame of the focused window's subtree, its
/// popups included, nothing from another window or the root. The grips drawn
/// are those the tree's hit test grabs, unchanged; a window carries its drawn
/// skin extent (from the probe, i.e. the control), controls carry none. Off,
/// or with no focused window, nothing is outlined.
#[test]
fn f6_outlines_the_focused_windows_subtree_and_its_popups() {
    let got = outlines(true, &rows(), Some(FrameId(1)), popup_of, grips_of);
    let ids: Vec<u32> = got.iter().map(|o| o.id.slot()).collect();
    assert_eq!(ids, [7, 8, 1, 2, 3, 4], "rows order, subtree only");
    let of = |id: u32| got.iter().find(|o| o.id.slot() == id);
    let class = |id: u32| of(id).map(|o| o.class);
    assert_eq!(class(1), Some(OutlineClass::Window));
    assert_eq!(class(2), Some(OutlineClass::Control));
    assert_eq!(class(4), Some(OutlineClass::Viewport));
    assert_eq!(class(7), Some(OutlineClass::Popup));
    assert_eq!(class(8), Some(OutlineClass::Popup), "a popup's child");

    let grips = |id: u32| of(id).map(|o| o.grips.iter().copied().map(bits).collect::<Vec<_>>());
    assert_eq!(
        grips(1),
        Some(grips_of(FrameId(1)).into_iter().map(bits).collect())
    );
    assert_eq!(grips(2), Some(Vec::new()), "a button has no grip");

    let skin = |id: u32| of(id).and_then(|o| o.skin);
    let window = skin(1).expect("the window reports its skin");
    assert_eq!(
        [window.x, window.y, window.w, window.h].map(f32::to_bits),
        [-3.0_f32, -12.0, 7.0, 18.0].map(f32::to_bits)
    );
    assert_eq!(skin(2), None, "a button has no skin extent");

    assert_eq!(
        outlines(false, &rows(), Some(FrameId(1)), popup_of, grips_of),
        []
    );
    assert_eq!(outlines(true, &rows(), None, popup_of, grips_of), []);
}

/// Before any press the top-most window stands in: the last root child
/// that is not a popup (window 5 here, not popup 7).
#[test]
fn with_nothing_pressed_f6_outlines_the_topmost_window() {
    assert_eq!(topmost_window(&rows()), Some(FrameId(5)));
    assert_eq!(topmost_window(&[]), None);
}

fn wheel(unit: egui::MouseWheelUnit, y: f32) -> egui::Event {
    egui::Event::MouseWheel {
        unit,
        delta: egui::vec2(0.0, y),
        phase: egui::TouchPhase::Move,
        modifiers: egui::Modifiers::NONE,
        source: egui::MouseWheelSource::Unknown,
    }
}

/// The pregame camera's 12 notches (85..250 at 13.75 each) are 12 notches
/// whatever the wheel sends: a standard wheel's `LineDelta(1)` per detent
/// (winit 0.30 `WM_MOUSEWHEEL`: `delta / 120`), a high-resolution wheel's
/// quarter lines, a pixel-delta source's 40 points per line, and a page delta's
/// 3 lines.
#[test]
fn twelve_notches_whatever_the_wheel_delta_kind() {
    use egui::MouseWheelUnit as U;
    for (unit, step, count) in [
        (U::Line, 1.0, 12),
        (U::Line, 0.25, 48),
        (U::Point, 40.0, 12),
        (U::Page, 1.0, 4),
    ] {
        let total: f32 = (0..count)
            .map(|_| super::wheel_notches(unit, egui::vec2(0.0, step)))
            .sum();
        assert!((total - 12.0).abs() < 1e-4, "{unit:?} {step}: {total}");
    }
}

/// The wheel reaches the game layer at the last pointer position in
/// device pixels (a wheel event carries none), in notches whatever the
/// unit, and not while egui has the pointer.
#[test]
fn the_wheel_becomes_a_game_wheel_at_the_pointer() {
    let (mut capture, mut inside, mut pointer) = (None, false, None);
    let out = route(
        &[
            egui::Event::PointerMoved(egui::pos2(10.0, 20.0)),
            wheel(egui::MouseWheelUnit::Line, 1.0),
            wheel(egui::MouseWheelUnit::Point, -80.0),
        ],
        1.5,
        false,
        &mut capture,
        &mut inside,
        &mut pointer,
    );
    assert_eq!(
        out,
        [
            GameInput::PointerMoved([15.0, 30.0]),
            GameInput::Wheel {
                pos: [15.0, 30.0],
                delta: 1.0
            },
            GameInput::Wheel {
                pos: [15.0, 30.0],
                delta: -2.0
            },
        ]
    );
    let out = route(
        &[wheel(egui::MouseWheelUnit::Line, 1.0)],
        1.5,
        true,
        &mut capture,
        &mut inside,
        &mut pointer,
    );
    assert!(
        !out.iter().any(|e| matches!(e, GameInput::Wheel { .. })),
        "egui has the pointer: {out:?}"
    );
}

/// A press the game layer took keeps every event until its release,
/// whatever egui says on the frames between.
#[test]
fn a_game_capture_survives_egui_wanting_the_pointer() {
    let (mut capture, mut inside) = (None, false);
    route(
        &[press(5.0, 5.0, true)],
        1.0,
        false,
        &mut capture,
        &mut inside,
        &mut None,
    );
    assert_eq!(capture, Some(Layer::Game));
    let out = route(
        &[
            egui::Event::PointerMoved(egui::pos2(300.0, 5.0)),
            press(300.0, 5.0, false),
        ],
        1.0,
        true,
        &mut capture,
        &mut inside,
        &mut None,
    );
    assert_eq!(
        out,
        [
            GameInput::PointerMoved([300.0, 5.0]),
            GameInput::Button {
                pos: [300.0, 5.0],
                button: MouseButton::Primary,
                pressed: false
            },
        ]
    );
    assert_eq!(capture, None);
}

#[test]
fn a_press_egui_wanted_never_reaches_the_game_layer() {
    let (mut capture, mut inside) = (None, true);
    let out = route(
        &[press(5.0, 5.0, true)],
        1.0,
        true,
        &mut capture,
        &mut inside,
        &mut None,
    );
    assert_eq!(out, []);
    assert_eq!(capture, Some(Layer::Egui));
    let out = route(
        &[press(5.0, 5.0, false)],
        1.0,
        false,
        &mut capture,
        &mut inside,
        &mut None,
    );
    assert!(out.is_empty(), "the release belongs to egui too");
}

#[test]
fn moving_onto_egui_leaves_the_game_layer_once() {
    let (mut capture, mut inside) = (None, true);
    let moved = egui::Event::PointerMoved(egui::pos2(1.0, 1.0));
    let out = route(
        &[moved.clone(), moved],
        1.0,
        true,
        &mut capture,
        &mut inside,
        &mut None,
    );
    assert_eq!(out, [GameInput::PointerLeft]);
}

#[test]
fn the_demo_keys() {
    let got: Vec<Command> = [
        egui::Key::PageUp,
        egui::Key::PageDown,
        egui::Key::F5,
        egui::Key::F6,
        egui::Key::F7,
        egui::Key::H,
        egui::Key::Escape,
    ]
    .into_iter()
    .filter_map(command_for)
    .collect();
    assert_eq!(
        got,
        [
            Command::ScaleUp,
            Command::ScaleDown,
            Command::Reset,
            Command::ToggleProbe,
            Command::ToggleResize,
            Command::Quit,
        ],
        "H is no demo key: the root takes Ctrl+Shift+H first"
    );
}

/// The screens' key path (`crate::hide_ui`): Ctrl+Shift+H is the root's
/// ahead of the tree (so a focused edit does not type it), its repeat is
/// nobody's, a bare H and the chord under a modal frame are the tree's.
///
/// Fails if `root_key` returns `None` for the chord: the toggle then waits on a
/// key the focused edit takes first.
#[test]
fn ctrl_shift_h_is_the_roots_ahead_of_the_tree() {
    use eden_client::keybinds::HideUiKey;
    let chord = eden_client::keybinds::HIDE_UI;
    let ctrl_shift = crate::hide_ui::tests::CTRL_SHIFT;
    let none = egui::Modifiers::NONE;
    let h = egui::Key::H;
    assert_eq!(
        root_key(chord, h, true, false, ctrl_shift, false),
        Some(HideUiKey::Toggle)
    );
    assert_eq!(
        root_key(chord, h, true, true, ctrl_shift, false),
        Some(HideUiKey::Dropped)
    );
    assert_eq!(root_key(chord, h, false, false, ctrl_shift, false), None);
    assert_eq!(root_key(chord, h, true, false, none, false), None);
    assert_eq!(root_key(chord, h, true, false, ctrl_shift, true), None);
}

/// While egui wants the keyboard, none of its keys reach the game layer;
/// otherwise every key does, in order. egui's text never does.
#[test]
fn egui_keys_reach_the_game_layer_only_when_egui_does_not_want_them() {
    let events = [
        key(egui::Key::Tab, egui::Modifiers::NONE),
        egui::Event::Text("x".to_owned()),
        key(egui::Key::Enter, egui::Modifiers::NONE),
    ];
    assert!(egui_keys(&events, true).is_empty());
    let got = egui_keys(&events, false);
    assert_eq!(got.len(), 2);
    assert!(matches!(
        got.first(),
        Some(KeyIn::Key {
            key: egui::Key::Tab,
            ..
        })
    ));
    assert!(
        got.iter().all(|k| matches!(k, KeyIn::Key { .. })),
        "no text"
    );
}

/// The withheld events keep their kind: typed text and an IME commit are
/// both text for the focused control, a preedit stays a preedit, and a
/// key egui has no name for is dropped.
#[test]
fn withheld_keyboard_becomes_tree_input() {
    let text = |s: &str| KeyIn::from_game(GameKeyboard::Text(s.to_owned()));
    assert!(text("a") == Some(KeyIn::Text("a".to_owned())));
    assert!(
        KeyIn::from_game(GameKeyboard::ImeCommit("b".to_owned()))
            == Some(KeyIn::Commit("b".to_owned()))
    );
    assert!(
        KeyIn::from_game(GameKeyboard::ImePreedit("c".to_owned()))
            == Some(KeyIn::Preedit("c".to_owned()))
    );
    let unnamed = GameKeyboard::Key {
        key: None,
        ui_key: eden_platform::keys::UNIDENTIFIED,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    assert!(KeyIn::from_game(unnamed).is_none());
}

/// Right and middle reach the tree as themselves; the extra buttons
/// reach nothing and do not touch the capture.
#[test]
fn every_game_button_is_routed_by_name() {
    let click = |button, pressed| egui::Event::PointerButton {
        pos: egui::pos2(4.0, 4.0),
        button,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    for (egui_button, gw) in [
        (egui::PointerButton::Secondary, MouseButton::Secondary),
        (egui::PointerButton::Middle, MouseButton::Middle),
    ] {
        let mut capture = None;
        let out = route(
            &[click(egui_button, true), click(egui_button, false)],
            1.0,
            false,
            &mut capture,
            &mut false,
            &mut None,
        );
        let want = |pressed| GameInput::Button {
            pos: [4.0, 4.0],
            button: gw,
            pressed,
        };
        assert_eq!(out, [want(true), want(false)]);
    }
    let mut capture = None;
    let out = route(
        &[click(egui::PointerButton::Extra1, true)],
        1.0,
        false,
        &mut capture,
        &mut false,
        &mut None,
    );
    assert_eq!(out, []);
    assert_eq!(capture, None);
}

#[test]
fn egui_key_names_become_tree_keys() {
    assert_eq!(game_ui_key(egui::Key::Tab), Some(UiKey::Tab));
    // The phone's Back, in both forms the platform hands it over; the PC has
    // none, whatever the key.
    for key in [egui::Key::Escape, egui::Key::BrowserBack] {
        assert!(super::is_back(key, true) && !super::is_back(key, false));
    }
    assert!(!super::is_back(egui::Key::Enter, true));
    assert_eq!(game_ui_key(egui::Key::ArrowLeft), Some(UiKey::Left));
    assert_eq!(game_ui_key(egui::Key::H), Some(UiKey::Char('h')));
    assert_eq!(game_ui_key(egui::Key::Num7), Some(UiKey::Char('7')));
    assert_eq!(game_ui_key(egui::Key::F7), Some(UiKey::F(7)));
    assert_eq!(game_ui_key(egui::Key::F12), Some(UiKey::F(12)));
    assert_eq!(game_ui_key(egui::Key::Copy), None);
}

/// The hand-off is in points (egui-winit multiplies by the scale),
/// and the caret rect is the whole control.
#[test]
fn the_ime_window_sits_on_the_control_in_points() {
    let ime = ime_at(
        DeviceRect {
            x: 30.0,
            y: 60.0,
            w: 300.0,
            h: 24.0,
        },
        1.5,
        false,
    );
    assert_eq!(
        ime.rect,
        egui::Rect::from_min_size(egui::pos2(20.0, 40.0), egui::vec2(200.0, 16.0))
    );
    assert_eq!(ime.cursor_rect, ime.rect);
}

/// A test clipboard: no OS clipboard is touched in a test.
#[derive(Default)]
struct FakeClipboard {
    text: Option<String>,
    writes: usize,
}

impl eden_platform::Clipboard for FakeClipboard {
    fn read(&mut self) -> Option<String> {
        self.text.clone()
    }
    fn write(&mut self, text: String) {
        self.text = Some(text);
        self.writes = self.writes.saturating_add(1);
    }
}

/// A focusable control that records the characters it is given and
/// makes the clipboard request it is primed with.
#[derive(Debug)]
struct Recorder {
    typed: std::rc::Rc<std::cell::RefCell<String>>,
    request: Option<eden_ui::game::ClipboardRequest>,
}

impl eden_ui::game::Control for Recorder {
    fn draw(
        &self,
        _: &eden_ui::game::FrameView<'_>,
        _: &mut eden_ui::game::DrawList,
        _: &mut eden_ui::game::Resources,
    ) {
    }
    fn event(
        &mut self,
        _: &eden_ui::game::FrameView<'_>,
        _: eden_ui::game::FrameEvent,
    ) -> Option<eden_ui::game::Notify> {
        None
    }
    fn focusable(&self) -> bool {
        true
    }
    fn text(&mut self, _: &eden_ui::game::FrameView<'_>, ch: char) -> bool {
        self.typed.borrow_mut().push(ch);
        true
    }
    fn take_clipboard_request(&mut self) -> Option<eden_ui::game::ClipboardRequest> {
        self.request.take()
    }
}

fn clipboard_tree(
    mut request: Option<eden_ui::game::ClipboardRequest>,
) -> (
    eden_ui::game::Tree,
    [std::rc::Rc<std::cell::RefCell<String>>; 2],
) {
    use eden_ui::game::{FrameSpec, Rect, ScaleInputs, Tree, UiScale, UiScaleLevel};
    let mut tree = Tree::new(UiScale {
        inputs: ScaleInputs {
            level: UiScaleLevel::Normal,
            text_adjust: 0,
            dpi_step: 0,
            language: 0,
        },
        chrome: 1.0,
        px_per_unit: 1.0,
        font_unit: 1.0,
        screen: [640.0, 480.0],
        device: [640, 480],
    });
    let typed = [std::rc::Rc::default(), std::rc::Rc::default()];
    let mut ids = Vec::new();
    for (i, log) in typed.iter().enumerate() {
        let control = Recorder {
            typed: std::rc::Rc::clone(log),
            request: if i == 0 { request.take() } else { None },
        };
        let rect = Rect {
            x: 10.0,
            y: 10.0 + 40.0 * f32::from(u8::try_from(i).unwrap_or(0)),
            w: 100.0,
            h: 20.0,
        };
        let root = tree.root();
        ids.push(tree.add(root, FrameSpec::new(rect, Box::new(control))));
    }
    tree.set_key_focus(ids.first().copied());
    (tree, typed)
}

/// A paste reaches the focused edit, as typed characters, and
/// no other control; the clipboard is read and not written.
#[test]
fn a_paste_reaches_the_focused_edit_and_nothing_else() {
    let (mut tree, [focused, other]) = clipboard_tree(Some(eden_ui::game::ClipboardRequest::Paste));
    let mut clipboard = FakeClipboard {
        text: Some("SENTINEL".to_owned()),
        writes: 0,
    };
    serve_clipboard(&mut tree, &mut clipboard);
    assert_eq!(*focused.borrow(), "SENTINEL");
    assert_eq!(*other.borrow(), "");
    assert_eq!(clipboard.writes, 0);
    // Taken once: the next key serves nothing.
    serve_clipboard(&mut tree, &mut clipboard);
    assert_eq!(*focused.borrow(), "SENTINEL");
}

/// A copy of the selection sets the clipboard, and types
/// nothing anywhere.
#[test]
fn a_copy_of_the_selection_sets_the_clipboard() {
    let copied = eden_ui::game::CopiedText::new("SENTINEL".to_owned());
    let (mut tree, [focused, other]) =
        clipboard_tree(Some(eden_ui::game::ClipboardRequest::Copy(copied)));
    let mut clipboard = FakeClipboard::default();
    serve_clipboard(&mut tree, &mut clipboard);
    assert_eq!(clipboard.text.as_deref(), Some("SENTINEL"));
    assert_eq!(clipboard.writes, 1);
    assert_eq!(*focused.borrow(), "");
    assert_eq!(*other.borrow(), "");
}

/// Alt+Tab mid-drag: the release never comes, so the demo's capture ends
/// with the focus, and the frame is flagged for `Tree::cancel_pointer`.
#[test]
fn losing_the_window_focus_ends_the_capture() {
    let mut capture = None;
    let events = [press(10.0, 10.0, true), egui::Event::WindowFocused(false)];
    route(&events, 1.0, false, &mut capture, &mut false, &mut None);
    assert_eq!(capture, None);
    assert!(super::press_lost(&events));
    assert!(!super::press_lost(&[egui::Event::WindowFocused(true)]));
}

/// A finger the system takes back (a touch cancel) never lifts: egui-winit
/// sends no release for it. The capture ends and the tree cancels its
/// press, so the next tap's press is not swallowed by a stale capture.
#[test]
fn a_cancelled_touch_ends_the_capture() {
    let mut capture = None;
    let finger = |phase| egui::Event::Touch {
        device_id: egui::TouchDeviceId(1),
        id: egui::TouchId(0),
        phase,
        pos: egui::pos2(10.0, 10.0),
        force: None,
    };
    let events = [
        press(10.0, 10.0, true),
        finger(egui::TouchPhase::Cancel),
        egui::Event::PointerGone,
    ];
    route(&events, 1.0, false, &mut capture, &mut false, &mut None);
    assert_eq!(capture, None);
    assert!(super::press_lost(&events));
    assert!(!super::press_lost(&[finger(egui::TouchPhase::End)]));
}

/// A huge clipboard feeds at most `PASTE_MAX` characters.
#[test]
fn a_paste_is_bounded() {
    let (mut tree, [focused, _]) = clipboard_tree(Some(eden_ui::game::ClipboardRequest::Paste));
    let mut clipboard = FakeClipboard {
        text: Some("x".repeat(PASTE_MAX * 2)),
        writes: 0,
    };
    serve_clipboard(&mut tree, &mut clipboard);
    assert_eq!(focused.borrow().len(), PASTE_MAX);
}

#[test]
fn the_trees_next_tick_becomes_the_repaint_delay() {
    assert_eq!(tick_delay(None), None);
    assert_eq!(tick_delay(Some(0.5)), Some(Duration::from_millis(500)));
    assert_eq!(tick_delay(Some(-1.0)), Some(Duration::ZERO));
    assert_eq!(tick_delay(Some(f32::NAN)), Some(Duration::ZERO));
}

/// A composition begun in edit A never lands in edit B.
/// The focus moving interrupts it once, and a late commit is dropped;
/// a composition begun in B after that is B's.
#[test]
fn a_typed_letter_reveals_caps_lock_and_nothing_else_does() {
    assert_eq!(caps_lock_from_text("a", false), Some(false));
    assert_eq!(caps_lock_from_text("A", false), Some(true));
    assert_eq!(caps_lock_from_text("A", true), Some(false));
    assert_eq!(caps_lock_from_text("a", true), Some(true));
    assert_eq!(
        caps_lock_from_text("1", false),
        None,
        "a digit says nothing"
    );
    assert_eq!(caps_lock_from_text("é", false), None, "only ASCII letters");
}

#[test]
fn a_composition_never_finishes_in_another_control() {
    let (a, b) = (Some(FrameId(1)), Some(FrameId(2)));
    let mut ime = ImeTrack::default();
    ime.preedit(a, "ni");
    assert!(!ime.orphaned_by(a), "A still has it");
    assert!(ime.orphaned_by(b), "focus moved: interrupt");
    // Next frame: the interrupt's commit arrives, then the check.
    assert!(!ime.commit(b), "A's composition is not B's text");
    assert!(!ime.orphaned_by(b), "interrupt once");
    assert!(ime.commit(b), "a plain commit afterwards is B's");
    // An IME that discards on interrupt sends no commit: the orphan
    // ends at the next check, and a preedit-less commit (the emoji
    // panel) is not lost.
    ime.preedit(a, "zh");
    assert!(ime.orphaned_by(b));
    assert!(!ime.orphaned_by(b));
    assert!(ime.commit(b), "no commit came; B's own is accepted");
    ime.preedit(b, "ha");
    assert!(ime.commit(b));
    // The commit arrives in the same frame the focus moved, before the
    // frame's check: still not B's.
    ime.preedit(a, "y");
    assert!(!ime.commit(b), "commit before the focus check");
    // The focus left altogether (IME switched off): dropped too.
    ime.preedit(a, "x");
    assert!(ime.orphaned_by(None));
    assert!(!ime.commit(None));
}

/// The phone's keyboard on the login screen: shut over a filled box, open on a
/// tap on it (each tap asks again, for one that Back has hidden) and by itself
/// for an empty box. The PC's focused box asks for its text input as ever,
/// filled or not, and a tap interrupts nothing.
#[test]
fn the_phone_keyboard_waits_for_a_tap_on_a_filled_login_box() {
    use super::phone_keyboard::PhoneKeyboard;
    if !super::real_data::present() {
        return;
    }
    // Each case on a new tree and content, over the data opened once.
    let open = |last| {
        super::overflow::next_scene(
            last,
            super::UiScaleLevel::Normal,
            crate::ui_pregame::PregameContent::build,
        )
    };
    let tap = |scene: &mut GameScene| {
        let r = scene.tree.key_focus_rect().expect("a box");
        let pos = [r.x + r.w * 0.5, r.y + r.h * 0.5];
        for pressed in [true, false] {
            scene.input(GameInput::PointerButton {
                pos,
                primary: true,
                pressed,
            });
        }
    };
    let asks = |scene: &mut GameScene| {
        scene
            .ime_output(1.0)
            .map(|ime| ime.should_interrupt_composition)
    };

    let mut pc = open(None);
    pc.phone_keyboard = None;
    assert_eq!(asks(&mut pc), Some(false), "empty");
    pc.type_text("someone@example.invalid");
    assert_eq!(asks(&mut pc), Some(false), "filled");
    tap(&mut pc);
    assert_eq!(asks(&mut pc), Some(false), "tapped");

    let mut phone = open(Some(pc));
    phone.phone_keyboard = Some(PhoneKeyboard::default());
    phone.type_text("someone@example.invalid");
    assert_eq!(asks(&mut phone), None, "filled: shut");
    tap(&mut phone);
    assert_eq!(asks(&mut phone), Some(true), "tapped");
    assert_eq!(asks(&mut phone), Some(false), "it stays");
    tap(&mut phone);
    assert_eq!(asks(&mut phone), Some(true), "tapped again");

    let mut phone = open(Some(phone));
    phone.phone_keyboard = Some(PhoneKeyboard::default());
    assert_eq!(asks(&mut phone), Some(false), "empty: by itself");
}

/// The way a finger goes before it is a swipe: a tenth of an inch on a small
/// screen, a fifth on a large one, in device pixels.
#[test]
fn a_swipe_begins_after_a_tenth_to_a_fifth_of_an_inch() {
    let near = |device, ppp, want: f32| {
        let got = swipe_distance(device, ppp);
        assert!((got - want).abs() < 1e-3, "{got} for {want}");
    };
    near([600, 288], 1.0, 9.6);
    near([1200, 576], 2.0, 19.2);
    near([432, 900], 1.0, 14.4);
    near([2560, 1600], 1.0, 19.2);
}
