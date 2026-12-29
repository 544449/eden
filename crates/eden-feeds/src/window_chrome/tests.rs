use super::{DOUBLE_CLICK, Placement, WindowChrome, command_for};

/// Eden's OS window round-trips through the prefs
/// text: its line decodes back to the state that was encoded, on a
/// present monitor it is kept, and a rect whose caption lies on no
/// monitor any more is not restored; a malformed line is no state.
#[test]
fn the_os_window_round_trips_through_the_prefs() {
    use eden_platform::OsWindowState;
    let state = OsWindowState {
        position: [-1700, 120],
        size: [1600, 900],
        maximised: true,
    };
    let text = format!(
        "ChatState 0
{} {}
Email x
",
        super::OS_WINDOW_KEY,
        state.encode()
    );
    let read = super::os_window_from_prefs(&text).expect("read back");
    assert_eq!(read, state);
    let monitors = [([0, 0], [2560, 1440]), ([-1920, 0], [1920, 1080])];
    assert_eq!(read.fit(&monitors), Some(state), "on the left monitor");
    assert_eq!(read.fit(&monitors[..1]), None, "its monitor is gone");
    let big = OsWindowState {
        position: [100, 50],
        size: [4000, 2000],
        maximised: false,
    };
    assert_eq!(
        big.fit(&monitors).map(|s| (s.position, s.size)),
        Some(([0, 0], [2560, 1440])),
        "cut to its monitor"
    );
    assert_eq!(super::os_window_from_prefs("EdenOsWindow 1,2,3"), None);
    assert_eq!(OsWindowState::decode("0,0,100,100,0"), None, "too small");
}
use eden_platform::{DRAG_STRIP, RESIZE_BORDER, ResizeEdge, WindowCommand};
use eden_ui::game::widgets::caption_buttons::{BUTTON, CaptionButton};

/// A 1000 × 600 egui window at 1 pixel per point.
const DEVICE: [f32; 2] = [1000.0, 600.0];

fn place() -> Placement {
    Placement::points(1.0, DEVICE)
}

fn press(x: f32, y: f32) -> egui::Event {
    button(x, y, true)
}

fn release(x: f32, y: f32) -> egui::Event {
    button(x, y, false)
}

fn button(x: f32, y: f32, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos: egui::pos2(x, y),
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    }
}

/// Runs `events` (at input time `time`) through a chrome over an empty
/// UI; returns the command and what was left for the UI.
fn run(
    chrome: &mut WindowChrome,
    events: Vec<egui::Event>,
    maximised: bool,
    time: f64,
) -> (Option<WindowCommand>, Vec<egui::Event>) {
    let mut input = egui::RawInput {
        events,
        time: Some(time),
        ..egui::RawInput::default()
    };
    input
        .viewports
        .entry(input.viewport_id)
        .or_default()
        .maximized = Some(maximised);
    let command = chrome.intercept(&mut input, 1.0, place(), |_| false);
    (command, input.events)
}

/// The middle of `button`, device pixels.
fn centre(b: CaptionButton) -> [f32; 2] {
    let r = b.rect(place().screen);
    [r.x + r.w / 2.0, r.y + r.h / 2.0]
}

fn click(b: CaptionButton) -> (Option<WindowCommand>, Vec<egui::Event>) {
    let [x, y] = centre(b);
    run(
        &mut WindowChrome::new(true),
        vec![press(x, y), release(x, y)],
        false,
        1.0,
    )
}

/// Each button, clicked, asks its command, and the UI sees neither the
/// press nor the release.
///
/// Fails when minimise and close are swapped in `command_for`.
#[test]
fn each_button_asks_its_window_command() {
    assert_eq!(
        command_for(CaptionButton::Minimise),
        WindowCommand::Minimise
    );
    assert_eq!(
        command_for(CaptionButton::Restore),
        WindowCommand::ToggleMaximise
    );
    assert_eq!(command_for(CaptionButton::Close), WindowCommand::Close);
    for (b, want) in [
        (CaptionButton::Minimise, WindowCommand::Minimise),
        (CaptionButton::Restore, WindowCommand::ToggleMaximise),
        (CaptionButton::Close, WindowCommand::Close),
    ] {
        let (command, left) = click(b);
        assert_eq!(command, Some(want), "{b:?}");
        assert!(left.is_empty(), "{b:?}: the UI saw the click");
    }
    // The close is in the top-right corner, as in the client.
    assert_eq!(centre(CaptionButton::Close)[0], DEVICE[0] - BUTTON / 2.0);
}

/// A press one pixel left of the leftmost button is not a button: it is
/// the strip's (a move), and nothing is clicked on release.
#[test]
fn a_press_one_pixel_outside_is_no_click() {
    let min = CaptionButton::Minimise.rect(place().screen);
    let mut chrome = WindowChrome::new(true);
    let (command, _) = run(
        &mut chrome,
        vec![press(min.x - 1.0, 10.0), release(min.x - 1.0, 10.0)],
        false,
        1.0,
    );
    assert_eq!(command, Some(WindowCommand::DragMove));
    // Below the buttons and the strip: the UI's.
    let (command, left) = run(
        &mut chrome,
        vec![
            press(min.x + 5.0, DRAG_STRIP + 1.0),
            release(min.x + 5.0, DRAG_STRIP + 1.0),
        ],
        false,
        5.0,
    );
    assert_eq!(command, None);
    assert_eq!(left.len(), 2);
}

/// Not borderless: nothing is taken and nothing is asked, even on the
/// buttons' cells.
///
/// Fails when `buttons()` ignores `borderless` (the buttons work in a decorated
/// window).
#[test]
fn a_decorated_window_has_no_chrome() {
    let mut chrome = WindowChrome::new(false);
    assert!(chrome.buttons().is_none());
    let [x, y] = centre(CaptionButton::Close);
    let (command, left) = run(
        &mut chrome,
        vec![press(x, y), release(x, y), press(2.0, 300.0)],
        false,
        1.0,
    );
    assert_eq!(command, None);
    assert_eq!(left.len(), 3);
    assert!(WindowChrome::new(true).buttons().is_some());
}

/// The edges resize; maximised they do not, and the top edge then moves.
#[test]
fn edges_resize_except_when_maximised() {
    let mut chrome = WindowChrome::new(true);
    let (command, _) = run(&mut chrome, vec![press(1.0, 300.0)], false, 1.0);
    assert_eq!(command, Some(WindowCommand::DragResize(ResizeEdge::West)));
    let (command, left) = run(&mut chrome, vec![press(1.0, 300.0)], true, 5.0);
    assert_eq!(command, None);
    assert_eq!(left.len(), 1, "maximised: the press is the UI's");
    let (command, _) = run(
        &mut chrome,
        vec![press(400.0, RESIZE_BORDER - 1.0)],
        true,
        9.0,
    );
    assert_eq!(command, Some(WindowCommand::DragMove));
}

/// Two presses on the strip within the double-click time toggle
/// maximise; slower, both move. The drag's release is not the UI's, but
/// the next press's release is.
#[test]
fn a_double_click_on_the_strip_toggles_maximise() {
    let mut chrome = WindowChrome::new(true);
    let at = [400.0, 10.0];
    let (first, _) = run(&mut chrome, vec![press(at[0], at[1])], false, 1.0);
    assert_eq!(first, Some(WindowCommand::DragMove));
    let (second, _) = run(
        &mut chrome,
        vec![release(at[0], at[1]), press(at[0], at[1])],
        false,
        1.0 + DOUBLE_CLICK / 2.0,
    );
    assert_eq!(second, Some(WindowCommand::ToggleMaximise));
    let (third, _) = run(&mut chrome, vec![press(at[0], at[1])], false, 3.0);
    assert_eq!(
        third,
        Some(WindowCommand::DragMove),
        "a third press starts over"
    );
    let (slow, _) = run(
        &mut chrome,
        vec![press(at[0], at[1])],
        false,
        3.0 + DOUBLE_CLICK * 2.0,
    );
    assert_eq!(slow, Some(WindowCommand::DragMove));
    // Adversarial: the drag's release never came; a later UI press's
    // release still reaches the UI.
    let (none, left) = run(
        &mut chrome,
        vec![press(400.0, 300.0), release(400.0, 300.0)],
        false,
        9.0,
    );
    assert_eq!(none, None);
    assert_eq!(left.len(), 2);
}

/// A strip the UI takes there (a game frame, an egui window) does not
/// move the window.
#[test]
fn the_strip_under_ui_is_the_uis() {
    let mut chrome = WindowChrome::new(true);
    let mut input = egui::RawInput {
        events: vec![press(400.0, 10.0)],
        ..egui::RawInput::default()
    };
    let command = chrome.intercept(&mut input, 1.0, place(), |p| p[0] > 300.0);
    assert_eq!(command, None);
    assert_eq!(input.events.len(), 1);
}

/// A frame that yields the drag strip (the login logo's click rect).
#[derive(Debug)]
struct Yields;

impl eden_ui::game::Control for Yields {
    fn draw(
        &self,
        _view: &eden_ui::game::FrameView<'_>,
        _out: &mut eden_ui::game::DrawList,
        _res: &mut eden_ui::game::Resources,
    ) {
    }
    fn event(
        &mut self,
        _view: &eden_ui::game::FrameView<'_>,
        _ev: eden_ui::game::FrameEvent,
    ) -> Option<eden_ui::game::Notify> {
        None
    }
    fn yields_drag_strip(&self) -> bool {
        true
    }
}

/// A plain frame for [`game_takes_a_control_but_not_a_screen`].
#[derive(Debug)]
struct Plain;

impl eden_ui::game::Control for Plain {
    fn draw(
        &self,
        _view: &eden_ui::game::FrameView<'_>,
        _out: &mut eden_ui::game::DrawList,
        _res: &mut eden_ui::game::Resources,
    ) {
    }
    fn event(
        &mut self,
        _view: &eden_ui::game::FrameView<'_>,
        _ev: eden_ui::game::FrameEvent,
    ) -> Option<eden_ui::game::Notify> {
        None
    }
}

/// The strip is the game layer's over a control, and empty over a frame
/// as wide as the window (a screen), over a control that yields it
/// (the login logo's click rect) or over nothing.
///
/// Fails when the width test is dropped (`row.parent.is_some()` only: the login
/// screen's full-width frame takes the strip) or the yield is ignored (the
/// yielding control takes it).
#[test]
fn game_takes_a_control_but_not_a_screen() {
    use eden_ui::game::{FrameSpec, Rect, ScaleInputs, Tree, UiScale, UiScaleLevel};
    let scale = UiScale {
        inputs: ScaleInputs::desktop(UiScaleLevel::Normal),
        chrome: 1.0,
        px_per_unit: 1.0,
        font_unit: 1.0,
        screen: DEVICE,
        device: [1000, 600],
    };
    let mut tree = Tree::new(scale);
    let root = tree.root();
    let screen = tree.add(
        root,
        FrameSpec::new(Rect::new(0.0, 0.0, DEVICE[0], DEVICE[1]), Box::new(Plain)),
    );
    assert!(!super::game_takes(&tree, [500.0, 10.0]), "a screen");
    tree.add(
        screen,
        FrameSpec::new(Rect::new(100.0, 0.0, 200.0, 40.0), Box::new(Plain)),
    );
    assert!(super::game_takes(&tree, [150.0, 10.0]), "a control");
    assert!(
        !super::game_takes(&tree, [500.0, 10.0]),
        "beside it, the screen"
    );
    // A control that yields the strip (the login logo's).
    tree.add(
        screen,
        FrameSpec::new(Rect::new(600.0, 0.0, 200.0, 40.0), Box::new(Yields)),
    );
    assert!(
        !super::game_takes(&tree, [700.0, 10.0]),
        "a yielding control"
    );
    // A window as wide, the mobile menu's: its close box is in the strip.
    let wide = Rect::new(0.0, 0.0, DEVICE[0], DEVICE[1]);
    let window = eden_ui::game::widgets::window_frame::Window::new(
        eden_client::ui_art::RichText::default(),
        eden_ui::game::TextSource::None,
        0x241,
        [0; 4],
    );
    tree.add(root, FrameSpec::new(wide, Box::new(window)));
    assert!(!super::game_takes(&tree, [500.0, 10.0]), "a wide window");
    tree.set_mobile_places(&[]);
    assert!(super::game_takes(&tree, [500.0, 10.0]), "the menu");
    assert!(
        !super::game_takes(&Tree::new(scale), [500.0, 10.0]),
        "nothing"
    );
}

/// Adversarial: dragged off the button and released there; the focus
/// lost mid-press; a zero `ppp`.
#[test]
fn a_press_dragged_off_or_interrupted_clicks_nothing() {
    let [x, y] = centre(CaptionButton::Close);
    let mut chrome = WindowChrome::new(true);
    let (command, left) = run(
        &mut chrome,
        vec![
            press(x, y),
            egui::Event::PointerMoved(egui::pos2(x, 300.0)),
            release(x, 300.0),
        ],
        false,
        1.0,
    );
    assert_eq!(command, None);
    assert_eq!(left.len(), 1, "only the move reaches the UI");
    let (command, _) = run(
        &mut chrome,
        vec![
            press(x, y),
            egui::Event::WindowFocused(false),
            release(x, y),
        ],
        false,
        2.0,
    );
    assert_eq!(command, None);
    assert_eq!(Placement::points(0.0, DEVICE), place());
}

/// Ctrl+Shift+H: the buttons are UI frames, so while
/// hidden a press on the close is no click (it moves the window: the
/// strip is still the frame's) and nothing paints; shown again, it
/// clicks.
///
/// Fails when the press ignores `ui_hidden` (the hidden close closes).
#[test]
fn hidden_buttons_take_no_press_and_paint_nothing() {
    let [x, y] = centre(CaptionButton::Close);
    let mut chrome = WindowChrome::new(true);
    chrome.set_ui_hidden(true);
    let (command, left) = run(&mut chrome, vec![press(x, y), release(x, y)], false, 1.0);
    assert_eq!(command, Some(WindowCommand::DragMove));
    assert_eq!(left, []);
    let paint = super::EguiChrome {
        chrome,
        ppp: 1.0,
        place: place(),
        game_draws: false,
    };
    assert!(!paint.draws_buttons());
    chrome.set_ui_hidden(false);
    let (command, _) = run(&mut chrome, vec![press(x, y), release(x, y)], false, 5.0);
    assert_eq!(command, Some(WindowCommand::Close));
}

/// The egui chrome draws the client's sheet exactly as the game windows
/// do (`CaptionButtons::draw`): the same device rects and the same
/// cells, normal and pushed, at the
/// scale a game window of that size has — on a large window, a small one
/// (×0.9) and a fitted one, at 1 and 1.5 pixels per point.
///
/// Fails when `egui_scale` is one unit per point (the 1.5-ppp rects come out 30
/// px wide).
#[test]
fn the_egui_buttons_are_the_game_windows_rects_and_cells() {
    use eden_ui::game::widgets::caption_buttons::{CaptionButtons, SHEET};
    use eden_ui::game::{DeviceRect, DrawList, UiImage};
    use std::sync::Arc;
    for (device, ppp) in [
        ([1920, 1080], 1.0),
        ([1920, 1080], 1.5),
        ([1000, 700], 1.0),
        ([700, 500], 1.25),
    ] {
        let size = eden_platform::SurfaceSize {
            width: device[0],
            height: device[1],
        };
        let scale = super::egui_scale(size);
        let mut chrome = WindowChrome::new(true);
        // The close held down: drawn pushed.
        let close = CaptionButton::Close.rect(scale.screen);
        assert!(
            chrome
                .buttons
                .press([close.x + 1.0, close.y + 1.0], scale.screen)
        );
        let paint = super::EguiChrome {
            chrome,
            ppp,
            place: Placement::of(&scale),
            game_draws: false,
        };
        assert!(paint.draws_buttons());
        let egui_rects = paint.button_rects();

        #[allow(clippy::cast_precision_loss, reason = "a window size")]
        let clip = DeviceRect {
            x: 0.0,
            y: 0.0,
            w: device[0] as f32,
            h: device[1] as f32,
        };
        let mut res = eden_ui::game::test_support::resources();
        res.insert_image(UiImage {
            file_id: SHEET,
            width: 128,
            height: 32,
            rgba: Arc::from(vec![0xff_u8; 128 * 32 * 4]),
        });
        let mut out = DrawList::new(clip);
        let mut pressed = CaptionButtons::default();
        assert!(pressed.press([close.x + 1.0, close.y + 1.0], scale.screen));
        pressed.draw(&scale, &mut out, &mut res);
        let draws = out.draws();
        let quads = &draws[0].mesh.vertices;
        assert_eq!(quads.len(), 12, "{device:?}: three quads");
        for (i, (button, rect, uv)) in egui_rects.into_iter().enumerate() {
            let quad = &quads[i * 4..i * 4 + 4];
            let (min, max) = quad
                .iter()
                .fold(([f32::MAX; 2], [f32::MIN; 2]), |(lo, hi), v| {
                    (
                        [lo[0].min(v.pos.x), lo[1].min(v.pos.y)],
                        [hi[0].max(v.pos.x), hi[1].max(v.pos.y)],
                    )
                });
            let gw = scale.to_device(button.rect(scale.screen));
            let px = |p: f32| p * ppp;
            let near = |a: f32, b: f32| (a - b).abs() < 1e-3;
            // `to_device` adds the D3D9 centre bias
            // (`scale::PIXEL_CENTRE_BIAS`); egui's rect has none.
            let bias = eden_ui::game::scale::PIXEL_CENTRE_BIAS;
            assert!(
                near(px(rect.min.x), gw.x - bias)
                    && near(px(rect.min.y), gw.y - bias)
                    && near(px(rect.width()), gw.w)
                    && near(px(rect.height()), gw.h),
                "{device:?} @ {ppp}: {button:?} egui {rect:?} vs gw {gw:?}"
            );
            assert!(
                near(min[0], gw.x) && near(min[1], gw.y) && near(max[0] - min[0], gw.w),
                "{button:?}: the GW quad is its rect"
            );
            let (u0, u1) = quad.iter().fold((f32::MAX, f32::MIN), |(lo, hi), v| {
                (lo.min(v.uv.x), hi.max(v.uv.x))
            });
            assert!(
                near(uv.min.x, u0) && near(uv.max.x, u1),
                "{device:?}: {button:?} cell {uv:?} vs gw {u0}..{u1}"
            );
        }
        assert_eq!(
            paint.button_rects()[2].2.min.x,
            21.0 / 128.0,
            "the close drawn pushed (cell 1)"
        );
    }
    // The large window is the client's 20 px per button.
    let big = super::egui_scale(eden_platform::SurfaceSize {
        width: 1920,
        height: 1080,
    });
    assert_eq!(big.px_per_unit, 1.0);
    assert_eq!(BUTTON * big.px_per_unit, 20.0);
}

/// Retail-gated: the egui chrome's texture is the sheet the game windows
/// draw (the archive 143762 through the same `UiArt`), 128 × 32, with clear
/// texels and lit, mostly opaque ones (the button art).
#[test]
fn the_sheet_reads_from_the_archive_as_the_game_windows_read_it() {
    if std::env::var_os(eden_base::run_env::GAME_DAT_ENV).is_none() {
        assert!(
            std::env::var("EDEN_REQUIRE_GAME_DAT").as_deref() != Ok("1"),
            "EDEN_REQUIRE_GAME_DAT=1 and EDEN_GAME_DAT is not set"
        );
        println!("SKIPPED -- NOT A PASS: set EDEN_GAME_DAT to a copy of the retail archive");
        return;
    }
    let image = super::load_sheet().expect("the sheet reads");
    assert_eq!(image.resolution(), [128, 32]);
    let (lo, hi) = image
        .pixels()
        .iter()
        .fold((u8::MAX, 0), |(lo, hi), p| (lo.min(p.a()), hi.max(p.a())));
    let lit = image.pixels().iter().filter(|p| p.r() > 0x20).count();
    // The sheet: alpha 0..237, 1537 lit texels.
    assert!(
        lo == 0 && hi > 0x80 && lit > 0,
        "art texels: alpha {lo}..{hi}, {lit} lit"
    );
}

/// A live borderless change switches the caption buttons with the window:
/// decorated, none show; borderless again, they do.
#[test]
fn the_caption_buttons_follow_a_live_borderless_change() {
    let mut chrome = WindowChrome::new(true);
    assert!(chrome.buttons().is_some());
    chrome.set_borderless(false);
    assert!(chrome.buttons().is_none());
    chrome.set_borderless(true);
    assert!(chrome.buttons().is_some());
}
