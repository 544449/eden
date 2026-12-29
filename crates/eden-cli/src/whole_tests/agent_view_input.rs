//! WASD, the free camera hotkeys and the free camera switch on the real layer.
//! The Dev window and the agent explorer were retired; the egui window
//! these tests lay over the game layer is a
//! stand-in of the same size ([`Stand`]).
//!
//! One root cause, two halves, both in the world's game layer
//! (`ui_demo::overlay`), driven here in the map view's frame order (the game
//! layer's input first, `MapView::world_input`, then the egui pass):
//!
//! - The layer took every press over one of its frames before egui saw it,
//!   so the Dev window's rows lying over the chat window (bottom-left, both)
//!   never got their clicks — the chat did.
//! - A press on the world never reached the game tree, so the client's
//!   left mouse-down on the game view clears the key focus (which
//!   `Tree` models for a press on its root) never ran: once the
//!   chat's edit held the keyboard, it kept every key — the walk's and the
//!   debug camera's — and a click on the ground never gave them back.

use eden_client::keybinds::{KeyBinds, KeySlot};

use crate::ui_demo::overlay::GameOverlay;
use crate::world_ui::WorldUi;

/// The stand-in egui window: a title and one line, 320 points wide (the
/// agent explorer's window on a map with no synthetic set, which these
/// tests used before it was removed).
#[derive(Debug, Default)]
struct Stand;

/// The stand-in window's title.
const STAND_TITLE: &str = "An egui window";

/// The stand-in window's egui id.
fn window_id() -> egui::Id {
    egui::Id::unique(STAND_TITLE)
}

/// Draws the stand-in window.
fn show(ctx: &egui::Context, open: &mut bool) {
    egui::Window::new(STAND_TITLE)
        .id(window_id())
        .open(open)
        .default_width(320.0)
        .show(ctx, |ui| {
            ui.label("No synthetic set on this map: start with EDEN_AGENTS=1.");
        });
}

/// The window, device pixels at one pixel per point.
const SCREEN: [u32; 2] = [1280, 800];
/// A point on the world, clear of every game frame.
const WORLD: egui::Pos2 = egui::pos2(900.0, 300.0);
/// The game's key codes for Enter and W.
const ENTER: u8 = 0x14;
const W: u8 = 0x57;

/// `None` (reported) without the archive.
fn real_layer() -> Option<GameOverlay> {
    if std::env::var_os(crate::ui_demo::GAME_DAT_ENV).is_none() {
        assert!(
            std::env::var("EDEN_REQUIRE_GAME_DAT").as_deref() != Ok("1"),
            "EDEN_REQUIRE_GAME_DAT=1 and EDEN_GAME_DAT is not set"
        );
        println!("SKIPPED -- NOT A PASS: set EDEN_GAME_DAT to a copy of the retail archive");
        return None;
    }
    Some(GameOverlay::open_with(None, SCREEN, WorldUi::build).expect("the layer opens"))
}

fn press(pos: egui::Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    }
}

/// A key the walk held (egui never saw it), first press or release.
fn held(key: egui::Key, ui_key: u8, pressed: bool) -> eden_platform::GameKeyboard {
    eden_platform::GameKeyboard::Key {
        key: Some(key),
        ui_key,
        pressed,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }
}

/// One frame of the map view: the game layer takes its events first, then
/// egui draws the stand-in window. The pointer-button events the
/// game layer left for egui.
fn frame(
    overlay: &mut GameOverlay,
    ctx: &egui::Context,
    state: &mut Stand,
    events: Vec<egui::Event>,
) -> usize {
    frame_at(overlay, ctx, state, events, 1.0)
}

/// [`frame`] at `ppp` device pixels per point (the window stays
/// [`SCREEN`] device pixels; egui sees it in points).
fn frame_at(
    overlay: &mut GameOverlay,
    ctx: &egui::Context,
    state: &mut Stand,
    events: Vec<egui::Event>,
    ppp: f32,
) -> usize {
    let size = egui::vec2(
        f32::from(u16::try_from(SCREEN[0]).unwrap_or(u16::MAX)) / ppp,
        f32::from(u16::try_from(SCREEN[1]).unwrap_or(u16::MAX)) / ppp,
    );
    let mut input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
        events,
        ..egui::RawInput::default()
    };
    if let Some(viewport) = input.viewports.get_mut(&egui::ViewportId::ROOT) {
        viewport.native_pixels_per_point = Some(ppp);
    }
    overlay.frame(&mut input, ctx);
    let left = input
        .events
        .iter()
        .filter(|e| matches!(e, egui::Event::PointerButton { .. }))
        .count();
    let mut open = true;
    let mut output = ctx.run_ui(input, |ui| {
        let _ = &state;
        show(ui.ctx(), &mut open);
    });
    output.textures_delta.clear();
    left
}

/// The stand-in window, where egui has it.
fn window_rect(ctx: &egui::Context) -> egui::Rect {
    ctx.memory(|m| m.area_rect(window_id()))
        .expect("the stand-in window")
}

/// Moves the stand-in window (drawn once already) so that its top-left
/// corner is `to`, points.
fn move_window(ctx: &egui::Context, to: egui::Pos2) {
    let id = window_id();
    let mut state = egui::AreaState::load(ctx, id).expect("the window was drawn");
    state.pivot_pos = Some(to);
    ctx.memory_mut(|m| {
        m.areas_mut()
            .set_state(egui::LayerId::new(egui::Order::Middle, id), state);
    });
}

/// A point of the game layer's frames in the screen's lower-left quarter (the
/// chat window's corner), device pixels.
fn game_frame_point(overlay: &GameOverlay) -> [f32; 2] {
    let side = |v: u32| f32::from(u16::try_from(v).unwrap_or(u16::MAX));
    let (w, h) = (side(SCREEN[0]), side(SCREEN[1]));
    (1..16u8)
        .flat_map(|row| (1..16u8).map(move |col| (col, row)))
        .map(|(col, row)| {
            [
                w * 0.5 * f32::from(col) / 16.0,
                h - h * 0.5 * f32::from(row) / 16.0,
            ]
        })
        .find(|&p| overlay.wants_pointer(p))
        .expect("a game frame in the lower-left quarter")
}

/// An egui window lying over a game frame (the
/// chat) takes its click -- egui's window is drawn over the game layer -- and
/// the chat does not. With no egui window there the game layer takes it.
///
/// Fails when the game layer takes presses over its frames whatever egui draws
/// there (egui is left no press). At 2 pixels per point the egui test is in
/// points, the game layer's in device pixels; fails when the device position is
/// looked up as points (the chat takes it).
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB), not present in CI or on a machine without the game"]
fn an_egui_window_over_the_chat_takes_its_click() {
    /// Into the window from its top-left corner, points: inside its body.
    const INTO: egui::Vec2 = egui::vec2(24.0, 40.0);
    for ppp in [1.0, 2.0] {
        let Some(mut overlay) = real_layer() else {
            return;
        };
        let ctx = egui::Context::default();
        let mut state = Stand;
        let device = game_frame_point(&overlay);
        let on = egui::pos2(device[0] / ppp, device[1] / ppp);
        // With no egui window there, the press is the game layer's.
        let mut bare = egui::RawInput {
            events: vec![press(on, true), press(on, false)],
            ..egui::RawInput::default()
        };
        if let Some(viewport) = bare.viewports.get_mut(&egui::ViewportId::ROOT) {
            viewport.native_pixels_per_point = Some(ppp);
        }
        overlay.frame(&mut bare, &ctx);
        assert!(
            bare.events.len() < 2,
            "ppp {ppp}: the game layer takes a press on its own frame at {on:?}"
        );
        // The first frames size and place the window; then it is moved over
        // the game frame.
        frame_at(&mut overlay, &ctx, &mut state, Vec::new(), ppp);
        frame_at(&mut overlay, &ctx, &mut state, Vec::new(), ppp);
        move_window(&ctx, on - INTO);
        frame_at(&mut overlay, &ctx, &mut state, Vec::new(), ppp);
        frame_at(&mut overlay, &ctx, &mut state, Vec::new(), ppp);
        assert!(
            window_rect(&ctx).contains(on),
            "ppp {ppp}: the window {:?} covers {on:?}",
            window_rect(&ctx)
        );
        let moved = vec![egui::Event::PointerMoved(on)];
        frame_at(&mut overlay, &ctx, &mut state, moved, ppp);
        let down = frame_at(&mut overlay, &ctx, &mut state, vec![press(on, true)], ppp);
        let up = frame_at(&mut overlay, &ctx, &mut state, vec![press(on, false)], ppp);
        assert_eq!((down, up), (1, 1), "ppp {ppp}: egui was left the click");
        assert!(
            !overlay.keyboard_captured(),
            "ppp {ppp}: the chat took no focus"
        );
    }
}

/// The chat's input focused by the bound Enter.
fn focus_the_chat(overlay: &mut GameOverlay) {
    let mut binds = KeyBinds::unbound();
    binds.set(
        KeySlot::new(ENTER).expect("a slot"),
        eden_ui::game::chat::keys::action::OPEN,
    );
    overlay
        .with_content::<WorldUi, _>(|ui, _, _| ui.set_binds(binds))
        .expect("the content is the world's UI");
    assert!(overlay.game_key(&held(egui::Key::Enter, ENTER, true)));
    overlay.game_key(&held(egui::Key::Enter, ENTER, false));
    assert!(overlay.keyboard_captured(), "the input has the focus");
}

/// A press on an egui window lying over the world is egui's alone —
/// not a world press: the chat keeps its focus.
///
/// Fails when the world press is sent to the tree under an egui window too (the
/// focus drops).
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB), not present in CI or on a machine without the game"]
fn a_press_on_an_egui_window_over_the_world_keeps_the_chats_focus() {
    /// In from the window's bottom-right corner, points.
    const IN: egui::Vec2 = egui::vec2(-6.0, -6.0);
    let Some(mut overlay) = real_layer() else {
        return;
    };
    let ctx = egui::Context::default();
    let mut dev = Stand;
    // The first frames size and place the window.
    frame(&mut overlay, &ctx, &mut dev, Vec::new());
    frame(&mut overlay, &ctx, &mut dev, Vec::new());
    move_window(&ctx, WORLD);
    frame(&mut overlay, &ctx, &mut dev, Vec::new());
    frame(&mut overlay, &ctx, &mut dev, Vec::new());
    let window = window_rect(&ctx);
    let on = window.right_bottom() + IN;
    assert!(
        !overlay.wants_pointer([on.x, on.y]),
        "over the world: {on:?}"
    );
    focus_the_chat(&mut overlay);
    frame(
        &mut overlay,
        &ctx,
        &mut dev,
        vec![egui::Event::PointerMoved(on)],
    );
    frame(&mut overlay, &ctx, &mut dev, vec![press(on, true)]);
    frame(&mut overlay, &ctx, &mut dev, vec![press(on, false)]);
    assert!(overlay.keyboard_captured(), "the chat kept its focus");
}

/// A secondary press on the world reaches the game tree too — it
/// closes an open popup — and stays the viewer's (the look).
///
/// Fails when only a primary world press is sent (the popup stays).
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB), not present in CI or on a machine without the game"]
fn a_secondary_world_press_closes_an_open_popup() {
    /// A popup's size, frame units.
    const POPUP: [f32; 2] = [100.0, 50.0];
    let Some(mut overlay) = real_layer() else {
        return;
    };
    let ctx = egui::Context::default();
    let mut dev = Stand;
    frame(&mut overlay, &ctx, &mut dev, Vec::new());
    let chat = overlay
        .with_content::<WorldUi, _>(|_, tree, _| {
            let chat = tree
                .find_child_by_name(tree.root(), eden_ui::game::chat::form::WINDOW)
                .expect("the chat window");
            let panel = eden_ui::game::widgets::panel::Panel::new(0, None);
            tree.open_popup(chat, POPUP, Box::new(panel))
                .expect("a popup");
            chat
        })
        .expect("the world's UI");
    let open = |overlay: &mut GameOverlay| {
        overlay
            .with_content::<WorldUi, _>(|_, tree, _| tree.popup_of(chat).is_some())
            .expect("the world's UI")
    };
    assert!(open(&mut overlay));
    assert!(!overlay.wants_pointer([WORLD.x, WORLD.y]), "on the world");
    let secondary = |pressed| egui::Event::PointerButton {
        pos: WORLD,
        button: egui::PointerButton::Secondary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    let mut input = egui::RawInput {
        events: vec![
            egui::Event::PointerMoved(WORLD),
            secondary(true),
            secondary(false),
        ],
        ..egui::RawInput::default()
    };
    overlay.frame(&mut input, &ctx);
    assert_eq!(input.events.len(), 3, "the viewer keeps them");
    assert!(!open(&mut overlay), "the popup closed");
}

/// The bound Enter focuses the chat's input, which then
/// takes W; a press on the world gives the keyboard back
/// (which clears key focus), and W walks again. The press stays the viewer's:
/// it is still a walk click.
///
/// Fails when the world press never reaches the game tree (W stays the chat's).
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB), not present in CI or on a machine without the game"]
fn a_press_on_the_world_takes_the_keyboard_back_from_the_chat() {
    let Some(mut overlay) = real_layer() else {
        return;
    };
    let ctx = egui::Context::default();
    let mut binds = KeyBinds::unbound();
    binds.set(
        KeySlot::new(ENTER).expect("a slot"),
        eden_ui::game::chat::keys::action::OPEN,
    );
    overlay
        .with_content::<WorldUi, _>(|ui, _, _| ui.set_binds(binds))
        .expect("the content is the world's UI");
    let mut dev = Stand;
    frame(&mut overlay, &ctx, &mut dev, Vec::new());
    assert!(!overlay.wants_pointer([WORLD.x, WORLD.y]), "on the world");
    assert!(overlay.game_key(&held(egui::Key::Enter, ENTER, true)));
    overlay.game_key(&held(egui::Key::Enter, ENTER, false));
    assert!(
        overlay.game_key(&held(egui::Key::W, W, true)),
        "the input has the focus and takes W"
    );
    overlay.game_key(&held(egui::Key::W, W, false));

    let mut input = egui::RawInput {
        events: vec![press(WORLD, true), press(WORLD, false)],
        ..egui::RawInput::default()
    };
    overlay.frame(&mut input, &ctx);
    assert_eq!(
        input.events.len(),
        2,
        "the press and release stay the viewer's"
    );
    assert!(
        !overlay.keyboard_captured(),
        "the world press dropped the focus"
    );
    assert!(
        !overlay.game_key(&held(egui::Key::W, W, true)),
        "W is the walk's again"
    );
}

/// The map view's half: the chat's edit holds
/// the keyboard (the platform's keys go to it, not egui) until an egui
/// widget takes the focus — a press on an egui window leaves the tree's
/// focus as it was, so egui's focus wins.
///
/// Fails when `game_holds_keyboard` ignores egui's focus (the chat keeps the
/// keyboard).
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB), not present in CI or on a machine without the game"]
fn a_focused_egui_widget_takes_the_keyboard_from_the_chats_edit() {
    use eden_platform::SurfaceHandler as _;

    let Some(mut overlay) = real_layer() else {
        return;
    };
    let ctx = egui::Context::default();
    overlay.frame(&mut egui::RawInput::default(), &ctx);
    focus_the_chat(&mut overlay);
    let view = super::agent_view_world_cursor::real_view_with(ctx.clone(), overlay);
    assert!(view.keyboard_captured(), "the chat's edit holds it");
    ctx.memory_mut(|m| m.request_focus(egui::Id::unique("an egui text box")));
    assert!(!view.keyboard_captured(), "egui's focused widget has it");
}
