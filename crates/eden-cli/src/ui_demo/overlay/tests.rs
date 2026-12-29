use std::time::{Duration, Instant};

use eden_ui::game::{GameInput, MouseButton, work};

use super::{GameOverlay, PointerRoute};
use crate::world_ui::WorldUi;

/// Device pixels per point in these tests.
const PPP: f32 = 2.0;
/// A point over a game frame (in points), and the same in device pixels.
const ON: egui::Pos2 = egui::pos2(10.0, 10.0);
const ON_DEVICE: [f32; 2] = [20.0, 20.0];
/// A point over the world (in points), and the same in device pixels.
const OFF: egui::Pos2 = egui::pos2(300.0, 300.0);
const OFF_DEVICE: [f32; 2] = [600.0, 600.0];

/// A game frame covers device x < 100.
fn wants(p: [f32; 2], _button: Option<eden_ui::game::MouseButton>) -> bool {
    p[0] < 100.0
}

fn press(pos: egui::Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    }
}

fn wheel() -> egui::Event {
    egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Line,
        delta: egui::vec2(0.0, 1.0),
        phase: egui::TouchPhase::Move,
        modifiers: egui::Modifiers::NONE,
        source: egui::MouseWheelSource::Unknown,
    }
}

fn route(state: &mut PointerRoute, event: &egui::Event) -> (Vec<GameInput>, bool) {
    state.route(event, PPP, wants)
}

#[test]
fn a_press_on_a_game_frame_and_its_release_are_taken() {
    let mut state = PointerRoute::default();
    let (inputs, taken) = route(&mut state, &press(ON, true));
    assert!(taken);
    assert_eq!(
        inputs,
        [GameInput::Button {
            pos: ON_DEVICE,
            button: MouseButton::Primary,
            pressed: true,
        }]
    );
    // Released over the world: still the game layer's.
    let (inputs, taken) = route(&mut state, &press(OFF, false));
    assert!(taken);
    assert_eq!(
        inputs,
        [GameInput::Button {
            pos: OFF_DEVICE,
            button: MouseButton::Primary,
            pressed: false,
        }]
    );
    assert!(!state.held);
}

#[test]
fn a_press_on_the_world_is_left_to_the_viewer() {
    let mut state = PointerRoute::default();
    assert_eq!(route(&mut state, &press(OFF, true)), (Vec::new(), false));
    // Its release over a game frame stays the viewer's too.
    assert_eq!(route(&mut state, &press(ON, false)), (Vec::new(), false));
}

#[test]
fn moves_are_shared_and_leaving_the_frames_owes_a_leave() {
    let mut state = PointerRoute::default();
    let over = route(&mut state, &egui::Event::PointerMoved(ON));
    assert_eq!(over, (vec![GameInput::PointerMoved(ON_DEVICE)], false));
    let off = route(&mut state, &egui::Event::PointerMoved(OFF));
    assert_eq!(off, (vec![GameInput::PointerLeft], false));
    // Owed once.
    let again = route(&mut state, &egui::Event::PointerMoved(OFF));
    assert_eq!(again, (Vec::new(), false));
}

#[test]
fn a_held_press_follows_the_pointer_off_the_frames() {
    let mut state = PointerRoute::default();
    route(&mut state, &press(ON, true));
    let off = route(&mut state, &egui::Event::PointerMoved(OFF));
    assert_eq!(off, (vec![GameInput::PointerMoved(OFF_DEVICE)], false));
    // No leave while held.
    assert_eq!(
        route(&mut state, &egui::Event::PointerGone),
        (Vec::new(), false)
    );
}

#[test]
fn the_wheel_goes_to_a_game_frame_under_the_last_position() {
    let mut state = PointerRoute::default();
    // No position yet: the viewer's.
    assert!(!route(&mut state, &wheel()).1);
    route(&mut state, &egui::Event::PointerMoved(ON));
    let (inputs, taken) = route(&mut state, &wheel());
    assert!(taken);
    assert!(matches!(inputs[..], [GameInput::Wheel { pos, .. }] if pos == ON_DEVICE));
    route(&mut state, &egui::Event::PointerMoved(OFF));
    assert!(!route(&mut state, &wheel()).1);
}

/// The gamepad's stick scrolls both ways, unconverted. Fails if it goes the
/// mouse wheel's way, which has notches and one axis.
#[test]
fn the_sticks_scroll_keeps_both_axes() {
    let mut state = PointerRoute::default();
    route(&mut state, &egui::Event::PointerMoved(ON));
    let stick = egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(-3.0, 5.0),
        phase: egui::TouchPhase::Move,
        modifiers: egui::Modifiers::NONE,
        source: crate::world_ui::SCROLL_SOURCE,
    };
    let scroll = GameInput::PadScroll {
        pos: ON_DEVICE,
        delta: [-3.0, 5.0],
    };
    assert_eq!(route(&mut state, &stick), (vec![scroll], true));
}

#[test]
fn losing_the_focus_drops_the_held_press() {
    let mut state = PointerRoute::default();
    route(&mut state, &press(ON, true));
    route(&mut state, &egui::Event::WindowFocused(false));
    assert!(!state.held);
    // The late release is no longer the game layer's.
    assert!(!route(&mut state, &press(OFF, false)).1);
}

/// How long the real archive's strings may take to land.
const STRINGS_DEADLINE: Duration = Duration::from_secs(10);

/// The world's layer on the real archive: only the chat window until the
/// dialog opens; then its art and text draw, its strings land, and a click on Log
/// Out (taken from the viewer) is the shell's `LogOut`.
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB), not present in CI or on a machine without the game"]
fn the_logout_dialog_draws_over_the_world_from_the_real_archive() {
    if !crate::ui_demo::real_data::archive_named() {
        return;
    }
    let ctx = egui::Context::default();
    let mut overlay =
        GameOverlay::open_with(None, [1280, 800], WorldUi::build).expect("the layer opens");
    // Only the chat window (from the forms file) over the world yet.
    let idle = overlay
        .frame(&mut egui::RawInput::default(), &ctx)
        .draws
        .len();

    overlay
        .with_content::<WorldUi, _>(|ui, tree, res| ui.open_logout(tree, res, true))
        .expect("the content is the world's UI");
    let deadline = Instant::now() + STRINGS_DEADLINE;
    let mut drawn = overlay.frame(&mut egui::RawInput::default(), &ctx);
    while overlay.wants_frames() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
        drawn = overlay.frame(&mut egui::RawInput::default(), &ctx);
    }
    assert!(drawn.draws.len() > idle, "the dialog draws");
    assert!(overlay.scene.strings_settled(), "its strings landed");

    // A click on Log Out where it stands once the prompt is measured, in
    // points at ppp 1: the game layer's, not the viewer's.
    let log_out = overlay
        .with_content::<WorldUi, _>(|ui, tree, _| {
            tree.abs_rect(ui.dialog().expect("open").log_out)
                .expect("placed")
        })
        .expect("the world's UI");
    let centre = egui::pos2(log_out.x + log_out.w / 2.0, log_out.y + log_out.h / 2.0);
    let mut input = egui::RawInput {
        events: vec![press(centre, true), press(centre, false)],
        ..egui::RawInput::default()
    };
    overlay.frame(&mut input, &ctx);
    assert!(input.events.is_empty(), "taken from the viewer");
    let requests = overlay
        .with_content::<WorldUi, _>(|ui, _, _| ui.take_requests())
        .expect("the world's UI");
    assert_eq!(requests, [crate::world_ui::WorldRequest::LogOut]);
}

/// What the log's line about a long frame reads, on the world's own layer:
/// opening the Options window ends a part of its name after the input and one
/// in the paint, with the texts it laid out and baked. Catches a host that ends
/// no part, and texts made that are not counted.
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB), not present in CI or on a machine without the game"]
fn opening_a_window_is_told_by_its_name() {
    if !crate::ui_demo::real_data::archive_named() {
        return;
    }
    let ctx = egui::Context::default();
    let mut overlay =
        GameOverlay::open_with(None, [1280, 800], WorldUi::build).expect("the layer opens");
    // Frames until the strings have landed: the last one's parts after the
    // input and in the paint, and the layouts and bands of them all.
    let settle = |overlay: &mut GameOverlay| {
        let deadline = Instant::now() + STRINGS_DEADLINE;
        let (mut layouts, mut bands) = (0_u32, 0_u32);
        loop {
            work::take();
            overlay.input(&mut egui::RawInput::default(), &ctx, &mut |_| {});
            let after_input = work::names();
            let input = work::take();
            overlay.draw();
            let painted = work::names();
            let paint = work::take();
            layouts = layouts.saturating_add(input.layouts.saturating_add(paint.layouts));
            bands = bands.saturating_add(input.bands.saturating_add(paint.bands));
            if overlay.scene.strings_settled() || Instant::now() >= deadline {
                return (after_input, painted, layouts, bands);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    let (_, painted, ..) = settle(&mut overlay);
    assert!(painted.contains(&"Chat") && !painted.contains(&"Options"));
    overlay
        .with_content::<WorldUi, _>(|ui, tree, _| ui.open_ingame_options(tree))
        .expect("the world's UI");
    let (after_input, painted, layouts, bands) = settle(&mut overlay);
    assert!(after_input.contains(&"options window"), "{after_input:?}");
    assert!(painted.contains(&"Options"), "{painted:?}");
    assert!(
        layouts > 20 && bands > 20,
        "{layouts} layouts, {bands} bands"
    );
}

/// Text that comes and goes over the world (the logout dialog, opened and
/// closed) leaves the renderer's texture count flat: each frame's frees
/// reach it (`UiTextures::settle`), and no frame draws a freed texture.
/// **Fails if** the frees are dropped.
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB), not present in CI or on a machine without the game"]
fn text_that_comes_and_goes_leaves_no_textures_behind() {
    use crate::epaint_adapter::{UiFrame, UiTextures};
    const SCREEN: [u32; 2] = [1280, 800];
    if !crate::ui_demo::real_data::archive_named() {
        return;
    }
    let Some(mut ui) = crate::gpu_test::or_skip("the world's layer", || {
        eden_render::OffscreenUi::headless_with_viewports(SCREEN)
    }) else {
        return;
    };
    let ctx = egui::Context::default();
    let mut overlay = GameOverlay::open_with(None, SCREEN, WorldUi::build).expect("the layer");
    let mut draw = |overlay: &mut GameOverlay| {
        let gw = overlay.frame(&mut egui::RawInput::default(), &ctx);
        let textures = UiTextures::from_game_ui(&gw);
        let frame = UiFrame::game_then_egui(&gw, &[], 1.0);
        let meshes = frame.meshes();
        ui.render_segments([0.0; 4], &textures.uploads(), &frame.segments(&meshes))
            .expect("the frame draws");
        let _ = textures.settle(&Ok(eden_render::Frame::Presented), |id| ui.free_texture(id));
        ui.texture_count()
    };
    let mut counts = Vec::new();
    for _ in 0..8 {
        overlay
            .with_content::<WorldUi, _>(|ui, tree, res| ui.open_logout(tree, res, true))
            .expect("the content is the world's UI");
        let deadline = Instant::now() + STRINGS_DEADLINE;
        let mut open = draw(&mut overlay);
        while !overlay.scene.strings_settled() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
            open = draw(&mut overlay);
        }
        open = open.max(draw(&mut overlay));
        overlay.scene.reset();
        draw(&mut overlay);
        let closed = draw(&mut overlay);
        assert!(closed < open, "the dialog's text goes: {open} -> {closed}");
        counts.push(closed);
    }
    // The first rounds load the dialog's art, which stays.
    let (first, last) = (counts[2], counts[7]);
    assert_eq!(first, last, "the count stays flat: {counts:?}");
}

/// A held key (the walk holds the keyboard, so egui never saw it) on the
/// real layer: Esc reaches the logout dialog's cancel button and closes it,
/// with no request; W (no focus, no registration) is left to the walk.
/// The real input path, `GameOverlay::game_key`.
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB), not present in CI or on a machine without the game"]
fn a_held_escape_reaches_the_logout_dialog_on_the_real_layer() {
    /// The game's key codes for Escape and W.
    const ESCAPE: u8 = 0x09;
    const W: u8 = 0x57;
    if !crate::ui_demo::real_data::archive_named() {
        return;
    }
    let held = |key, ui_key, pressed| eden_platform::GameKeyboard::Key {
        key: Some(key),
        ui_key,
        pressed,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    let ctx = egui::Context::default();
    let mut overlay =
        GameOverlay::open_with(None, [1280, 800], WorldUi::build).expect("the layer opens");
    overlay
        .with_content::<WorldUi, _>(|ui, tree, res| ui.open_logout(tree, res, true))
        .expect("the content is the world's UI");
    overlay.frame(&mut egui::RawInput::default(), &ctx);
    assert!(
        !overlay.game_key(&held(egui::Key::W, W, true)),
        "W is the walk's"
    );
    assert!(overlay.game_key(&held(egui::Key::Escape, ESCAPE, true)));
    assert!(
        overlay.game_key(&held(egui::Key::Escape, ESCAPE, false)),
        "its release follows"
    );
    let (open, requests) = overlay
        .with_content::<WorldUi, _>(|ui, _, _| (ui.dialog().is_some(), ui.take_requests()))
        .expect("the world's UI");
    assert!(!open, "Return To Game closed it");
    assert_eq!(requests, []);
}

/// On the real layer: the bound Enter (`0x88`) focuses the chat's
/// input — the layer then holds the keyboard and takes W (typing never
/// walks) — and Escape gives it back; W then goes on to the walk again.
/// While the input has the focus the layer asks for the OS text input (a
/// phone's on-screen keyboard), and not after.
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB), not present in CI or on a machine without the game"]
fn the_bound_enter_focuses_the_chat_on_the_real_layer() {
    use eden_client::keybinds::{KeyBinds, KeySlot};

    /// The game's key codes for Escape, Enter and W.
    const ESCAPE: u8 = 0x09;
    const ENTER: u8 = 0x14;
    const W: u8 = 0x57;
    if !crate::ui_demo::real_data::archive_named() {
        return;
    }
    let held = |key, ui_key, pressed| eden_platform::GameKeyboard::Key {
        key: Some(key),
        ui_key,
        pressed,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    let ctx = egui::Context::default();
    let mut overlay =
        GameOverlay::open_with(None, [1280, 800], WorldUi::build).expect("the layer opens");
    let mut binds = KeyBinds::unbound();
    binds.set(
        KeySlot::new(ENTER).expect("a slot"),
        eden_ui::game::chat::keys::action::OPEN,
    );
    overlay
        .with_content::<WorldUi, _>(|ui, _, _| ui.set_binds(binds))
        .expect("the content is the world's UI");
    overlay.frame(&mut egui::RawInput::default(), &ctx);
    assert!(!overlay.keyboard_captured());
    assert_eq!(overlay.ime_output(1.0), None, "no keyboard asked for");
    assert!(overlay.game_key(&held(egui::Key::Enter, ENTER, true)));
    assert!(overlay.keyboard_captured(), "the input has the focus");
    assert!(
        overlay.ime_output(1.0).is_some(),
        "the chat's edit asks for the OS text input (the phone's keyboard)"
    );
    assert!(
        overlay.game_key(&held(egui::Key::W, W, true)),
        "the input takes W"
    );
    overlay.game_text("w");
    assert!(overlay.game_key(&held(egui::Key::Escape, ESCAPE, true)));
    assert!(!overlay.keyboard_captured(), "Escape drops the focus");
    assert_eq!(overlay.ime_output(1.0), None, "the keyboard goes");
    assert!(
        !overlay.game_key(&held(egui::Key::W, W, true)),
        "W is the walk's"
    );
}

/// On the real layer: while an egui text box
/// has the focus, Backspace (bound to the chat's `CharReply`) and typed text
/// stay egui's — the chat neither takes them nor the focus; with no egui
/// focus the same Backspace is the chat's. A press on the chat (a game frame)
/// is a press elsewhere for egui: its focus goes.
///
/// Fails when `take` gives keys to the tree whatever egui's focus (the
/// Backspace is taken), or a taken press does not call `stop_text_input` (egui
/// keeps the focus).
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB), not present in CI or on a machine without the game"]
fn a_focused_egui_text_box_keeps_its_keys_from_the_chat() {
    use eden_client::keybinds::{KeyBinds, KeySlot};

    /// The game's key code for Backspace.
    const BACKSPACE: u8 = 0x12;
    /// On the chat window (x 0..550, y 522..722 at 1280x800), points.
    const CHAT: egui::Pos2 = egui::pos2(200.0, 600.0);
    if !crate::ui_demo::real_data::archive_named() {
        return;
    }
    let backspace = egui::Event::Key {
        key: egui::Key::Backspace,
        physical_key: Some(egui::Key::Backspace),
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    let text_box = egui::Id::unique("an egui text box");
    let ctx = egui::Context::default();
    let mut overlay =
        GameOverlay::open_with(None, [1280, 800], WorldUi::build).expect("the layer opens");
    let mut binds = KeyBinds::unbound();
    binds.set(
        KeySlot::new(BACKSPACE).expect("a slot"),
        eden_ui::game::chat::keys::action::REPLY,
    );
    overlay
        .with_content::<WorldUi, _>(|ui, _, _| ui.set_binds(binds))
        .expect("the content is the world's UI");
    overlay.frame(&mut egui::RawInput::default(), &ctx);

    ctx.memory_mut(|m| m.request_focus(text_box));
    let mut input = egui::RawInput {
        events: vec![backspace.clone(), egui::Event::Text("x".to_owned())],
        ..egui::RawInput::default()
    };
    overlay.frame(&mut input, &ctx);
    assert_eq!(input.events.len(), 2, "egui's: {:?}", input.events);
    assert!(!overlay.keyboard_captured(), "the chat has no focus");

    ctx.memory_mut(egui::Memory::stop_text_input);
    let mut input = egui::RawInput {
        events: vec![backspace],
        ..egui::RawInput::default()
    };
    overlay.frame(&mut input, &ctx);
    assert!(input.events.is_empty(), "no egui focus: the chat's");

    ctx.memory_mut(|m| m.request_focus(text_box));
    assert!(overlay.wants_pointer([CHAT.x, CHAT.y]), "the chat is there");
    let mut input = egui::RawInput {
        events: vec![press(CHAT, true), press(CHAT, false)],
        ..egui::RawInput::default()
    };
    overlay.frame(&mut input, &ctx);
    assert!(input.events.is_empty(), "the chat's press");
    assert!(!ctx.egui_wants_keyboard_input(), "egui's focus went");
}

/// On the real layer: a right press on the chat window is left to the viewer,
/// whose drag turns the camera, and the tree holds it as a look until its
/// release; a left press there is the chat's.
///
/// Fails when the default of `Control::takes_other_buttons` is `true`.
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB), not present in CI or on a machine without the game"]
fn a_right_press_on_the_chat_window_is_the_cameras() {
    /// On the chat window (x 0..550, y 522..722 at 1280x800), points.
    const CHAT: egui::Pos2 = egui::pos2(200.0, 600.0);
    if !crate::ui_demo::real_data::archive_named() {
        return;
    }
    let ctx = egui::Context::default();
    let mut overlay =
        GameOverlay::open_with(None, [1280, 800], WorldUi::build).expect("the layer opens");
    overlay.frame(&mut egui::RawInput::default(), &ctx);
    assert!(overlay.wants_pointer([CHAT.x, CHAT.y]), "the chat is there");
    assert!(!overlay.wants_right_press([CHAT.x, CHAT.y]));
    for (button, pressed, left) in [
        (egui::PointerButton::Secondary, true, 1),
        (egui::PointerButton::Secondary, false, 1),
        (egui::PointerButton::Primary, true, 0),
    ] {
        let mut input = egui::RawInput {
            events: vec![egui::Event::PointerButton {
                pos: CHAT,
                button,
                pressed,
                modifiers: egui::Modifiers::NONE,
            }],
            ..egui::RawInput::default()
        };
        overlay.frame(&mut input, &ctx);
        assert_eq!(input.events.len(), left, "{button:?} {pressed}");
        let looks = overlay.scene.tree.look_point().is_some();
        assert_eq!(looks, pressed && left == 1, "{button:?} {pressed}");
    }
}
