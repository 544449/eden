use winit::event::{Ime, WindowEvent};

use winit::keyboard::{KeyCode, PhysicalKey};

use super::{
    Deferral, GameKeyboard, Gesture, InputRoutes, KeyFacts, KeyRoutes, Origin, Party, PointerTrail,
    Stroke, deadline_reached, dispatch, egui_key, game_route, key_text, redraw_after,
};

fn route(event: &WindowEvent, captured: bool) -> Option<Vec<GameKeyboard>> {
    game_route(
        event,
        captured,
        egui::Modifiers::NONE,
        &mut InputRoutes::default(),
    )
}

/// Runs events through [`dispatch`], the function `window_event` calls,
/// and returns what reached each side.
fn deliver(
    events: &[(WindowEvent, bool)],
    routes: &mut InputRoutes,
) -> (Vec<GameKeyboard>, Vec<WindowEvent>) {
    let (mut game, mut egui) = (Vec::new(), Vec::new());
    for (event, captured) in events {
        dispatch(
            event,
            *captured,
            egui::Modifiers::NONE,
            routes,
            |g| game.push(g),
            |e| egui.push(e.clone()),
        );
    }
    (game, egui)
}

fn carries_sentinel(event: &WindowEvent) -> bool {
    format!("{event:?}").contains("SENTINEL")
}

/// The sentinel, end to end through the dispatch `window_event` uses: with a
/// game control focused, no event handed to egui-winit carries the typed text,
/// and the game receives all of it.
#[test]
fn with_the_game_focused_no_egui_input_carries_the_sentinel() {
    let events = [
        (WindowEvent::Ime(Ime::Enabled), true),
        (
            WindowEvent::Ime(Ime::Preedit("SENTINEL".to_owned(), Some((0, 8)))),
            true,
        ),
        (WindowEvent::Ime(Ime::Commit("SENTINEL".to_owned())), true),
        (WindowEvent::Ime(Ime::Disabled), true),
    ];
    let (game, egui) = deliver(&events, &mut InputRoutes::default());
    assert!(!egui.iter().any(carries_sentinel), "egui got typed text");
    assert_eq!(
        game,
        [
            GameKeyboard::ImePreedit("SENTINEL".to_owned()),
            GameKeyboard::ImeCommit("SENTINEL".to_owned()),
        ]
    );
}

/// The focus leaves mid-composition, and winit commits the
/// open composition when IME is switched off on the next frame. The
/// commit still goes to the game (which drops it: no focus), not egui.
#[test]
fn a_composition_begun_in_the_game_ends_in_the_game() {
    let events = [
        (WindowEvent::Ime(Ime::Enabled), true),
        (WindowEvent::Ime(Ime::Preedit("SEN".to_owned(), None)), true),
        (WindowEvent::Ime(Ime::Commit("SENTINEL".to_owned())), false),
        (WindowEvent::Ime(Ime::Disabled), false),
    ];
    let mut routes = InputRoutes::default();
    let (game, egui) = deliver(&events, &mut routes);
    assert!(!egui.iter().any(carries_sentinel), "egui got typed text");
    assert_eq!(game.len(), 2);
    // Closed by `Disabled`: a later egui composition is egui's again.
    let after = [(WindowEvent::Ime(Ime::Commit("x".to_owned())), false)];
    let (game, egui) = deliver(&after, &mut routes);
    assert_eq!(game, []);
    assert_eq!(egui.len(), 1);
}

/// Keys typed between a click and the frame that routes it
/// wait for that frame, with their own modifiers; nothing else waits.
#[test]
fn keys_after_a_press_wait_for_its_frame() {
    let mut deferral = Deferral::default();
    let key = WindowEvent::Ime(Ime::Commit("a".to_owned()));
    assert!(!deferral.hold(&key, egui::Modifiers::NONE), "no press yet");
    deferral.arm_after(&WindowEvent::MouseInput {
        device_id: winit::event::DeviceId::dummy(),
        state: winit::event::ElementState::Pressed,
        button: winit::event::MouseButton::Left,
    });
    assert!(deferral.hold(&key, egui::Modifiers::SHIFT));
    assert!(
        !deferral.hold(&WindowEvent::Focused(true), egui::Modifiers::NONE),
        "only keyboard and IME wait"
    );
    assert!(!deferral.is_full());
    let released = deferral.release();
    assert_eq!(released, [(key.clone(), egui::Modifiers::SHIFT)]);
    assert!(!deferral.hold(&key, egui::Modifiers::NONE), "released");
    assert_eq!(format!("{deferral:?}"), "Deferral { held: None }");
}

/// At the cap the hold reports full, and releasing hands back every held event
/// in arrival order, so the caller never routes a newer event ahead of older
/// ones.
#[test]
fn a_full_hold_is_released_in_order_before_anything_newer() {
    let mut deferral = Deferral::default();
    deferral.arm_after(&WindowEvent::MouseInput {
        device_id: winit::event::DeviceId::dummy(),
        state: winit::event::ElementState::Pressed,
        button: winit::event::MouseButton::Left,
    });
    let commit = |i: usize| WindowEvent::Ime(Ime::Commit(i.to_string()));
    for i in 0..Deferral::MAX {
        assert!(!deferral.is_full(), "{i}");
        assert!(deferral.hold(&commit(i), egui::Modifiers::NONE));
    }
    assert!(deferral.is_full());
    let released = deferral.release();
    assert_eq!(released.len(), Deferral::MAX);
    assert!(
        released
            .iter()
            .enumerate()
            .all(|(i, (event, _))| *event == commit(i))
    );
    assert!(!deferral.hold(&commit(0), egui::Modifiers::NONE));
}

/// The paint does not request itself again: an idle window sleeps. Any
/// other event egui wants repainted still asks for a frame.
#[test]
fn a_paint_does_not_request_another_paint() {
    assert!(!redraw_after(&WindowEvent::RedrawRequested, true));
    assert!(redraw_after(&WindowEvent::Focused(true), true));
    assert!(!redraw_after(&WindowEvent::Focused(true), false));
}

/// A timed repaint's deadline paints; other wakes (input, init) do not
/// paint by themselves.
#[test]
fn a_reached_deadline_paints() {
    use winit::event::StartCause;
    let now = std::time::Instant::now();
    assert!(deadline_reached(StartCause::ResumeTimeReached {
        start: now,
        requested_resume: now,
    }));
    assert!(!deadline_reached(StartCause::WaitCancelled {
        start: now,
        requested_resume: Some(now),
    }));
    assert!(!deadline_reached(StartCause::Init));
}

#[test]
fn routing_state_debug_prints_no_keys() {
    let mut routes = InputRoutes::default();
    routes.keys.route(A, press(), true);
    let shown = format!("{routes:?}");
    assert!(shown.contains("held: 1"), "{shown}");
    assert!(!shown.contains("KeyA"), "{shown}");
}

const A: PhysicalKey = PhysicalKey::Code(KeyCode::KeyA);

const fn key(stroke: Stroke) -> KeyFacts {
    KeyFacts {
        stroke,
        origin: Origin::Keyboard,
    }
}
const fn press() -> KeyFacts {
    key(Stroke::Press)
}
const fn repeat() -> KeyFacts {
    key(Stroke::Repeat)
}
const fn release() -> KeyFacts {
    key(Stroke::Release)
}

fn mouse(button: winit::event::MouseButton, state: winit::event::ElementState) -> WindowEvent {
    WindowEvent::MouseInput {
        device_id: winit::event::DeviceId::dummy(),
        state,
        button,
    }
}

/// The 4th and 5th mouse buttons are the keys 0x6e and 0x6f for the game,
/// whoever holds the keyboard, and egui sees nothing of them; the left, right
/// and middle ones stay the pointer's.
///
/// Fails if `mouse_ui_key` has a code for `Middle`, or the two are swapped.
#[test]
fn the_side_buttons_are_keys() {
    use winit::event::{ElementState::Pressed, ElementState::Released, MouseButton as B};
    for captured in [false, true] {
        let mut routes = InputRoutes::default();
        let events = [
            (mouse(B::Back, Pressed), captured),
            (mouse(B::Forward, Pressed), captured),
            (mouse(B::Back, Released), captured),
            (mouse(B::Forward, Released), captured),
        ];
        let (game, egui) = deliver(&events, &mut routes);
        let keys: Vec<_> = game
            .iter()
            .map(|event| match event {
                GameKeyboard::Key {
                    key: None,
                    ui_key,
                    pressed,
                    repeat: false,
                    ..
                } => (*ui_key, *pressed),
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(
            keys,
            [(0x6e, true), (0x6f, true), (0x6e, false), (0x6f, false)]
        );
        assert_eq!(egui, []);
        let pointer = [B::Left, B::Right, B::Middle].map(|b| (mouse(b, Pressed), captured));
        let (game, egui) = deliver(&pointer, &mut routes);
        assert_eq!((game.len(), egui.len()), (0, 3), "{captured}");
    }
}

/// A side button held while the window loses the focus is let go once: its
/// own release, should one still come, is not told again.
///
/// Fails if `mouse_lost` does not take the buttons, or `mouse_key` is always
/// `true`.
#[test]
fn a_lost_focus_lets_go_of_the_side_buttons() {
    use winit::event::{ElementState::Pressed, ElementState::Released, MouseButton as B};
    let mut routes = InputRoutes::default();
    let none = egui::Modifiers::NONE;
    deliver(&[(mouse(B::Back, Pressed), true)], &mut routes);
    assert_eq!(routes.mouse_lost(&WindowEvent::Focused(true), none), []);
    let up = routes.mouse_lost(&WindowEvent::Focused(false), none);
    assert!(
        matches!(
            up.as_slice(),
            [GameKeyboard::Key {
                ui_key: 0x6e,
                pressed: false,
                ..
            }]
        ),
        "{up:?}"
    );
    assert_eq!(routes.mouse_lost(&WindowEvent::Focused(false), none), []);
    let (game, egui) = deliver(&[(mouse(B::Back, Released), true)], &mut routes);
    assert_eq!((game.len(), egui.len()), (0, 0));
}

/// A side button pressed right after a click waits with the keys for the
/// click's frame (a key box it just armed), and makes nothing wait itself.
///
/// Fails if `hold` or `arm_after` ignores `mouse_ui_key`.
#[test]
fn a_side_button_after_a_click_waits_for_its_frame() {
    use winit::event::{ElementState::Pressed, MouseButton as B};
    let none = egui::Modifiers::NONE;
    let mut deferral = Deferral::default();
    let side = mouse(B::Back, Pressed);
    deferral.arm_after(&side);
    assert!(!deferral.hold(&side, none), "a key arms nothing");
    deferral.arm_after(&mouse(B::Left, Pressed));
    assert!(deferral.hold(&side, none));
    assert!(!deferral.hold(&mouse(B::Right, Pressed), none));
}

/// With the game focused, a sentinel IME string is handed to the game and
/// nothing is left for `egui-winit`.
#[test]
fn with_the_game_focused_typed_text_bypasses_egui() {
    let sentinel = WindowEvent::Ime(Ime::Commit("SENTINEL".to_owned()));
    let routed = route(&sentinel, true).expect("withheld from egui-winit");
    assert_eq!(routed, [GameKeyboard::ImeCommit("SENTINEL".to_owned())]);

    let preedit = WindowEvent::Ime(Ime::Preedit("SEN".to_owned(), Some((0, 3))));
    assert_eq!(
        route(&preedit, true),
        Some(vec![GameKeyboard::ImePreedit("SEN".to_owned())])
    );
}

/// Without game focus nothing changes: every event goes to egui.
#[test]
fn without_game_focus_everything_goes_to_egui() {
    let commit = WindowEvent::Ime(Ime::Commit("x".to_owned()));
    assert_eq!(route(&commit, false), None);
    let mut keys = KeyRoutes::default();
    assert_eq!(keys.route(A, press(), false), Party::Egui);
    assert_eq!(keys.route(A, repeat(), false), Party::Egui);
    assert_eq!(keys.route(A, release(), false), Party::Egui);
}

/// The sentinel over every key-event shape: while captured, no press or
/// repeat reaches egui, whatever the key's history.
#[test]
fn while_captured_no_key_press_ever_reaches_egui() {
    for history in [None, Some(false), Some(true)] {
        for origin in [Origin::Keyboard, Origin::ImeProcessed, Origin::Synthetic] {
            for stroke in [Stroke::Press, Stroke::Repeat] {
                let mut keys = KeyRoutes::default();
                if let Some(was_captured) = history {
                    keys.route(A, press(), was_captured);
                }
                let facts = KeyFacts { stroke, origin };
                assert_ne!(
                    keys.route(A, facts, true),
                    Party::Egui,
                    "{history:?} {facts:?}"
                );
            }
        }
    }
}

/// A press the game took is released to the game, even after the focus
/// left the edit control: no stray egui key-up for a consumed press.
#[test]
fn a_release_follows_its_press_to_the_game() {
    let mut keys = KeyRoutes::default();
    assert_eq!(keys.route(A, press(), true), Party::Game);
    assert_eq!(keys.route(A, repeat(), false), Party::Game);
    assert_eq!(keys.route(A, release(), false), Party::Game);
    // Forgotten after the release: the next press goes by focus again.
    assert_eq!(keys.route(A, press(), false), Party::Egui);
}

/// A key egui saw go down gets its key-up in egui, even after the game
/// took the keyboard; its repeats in between carry text, so they do not.
#[test]
fn a_release_follows_its_press_to_egui() {
    let mut keys = KeyRoutes::default();
    assert_eq!(keys.route(A, press(), false), Party::Egui);
    assert_eq!(keys.route(A, repeat(), true), Party::Game);
    assert_eq!(keys.route(A, release(), true), Party::Egui);
}

/// An IME-processed key is swallowed, press and release, and a synthetic
/// press (window focus) is dropped.
#[test]
fn ime_processed_and_synthetic_keys_reach_nobody() {
    let mut keys = KeyRoutes::default();
    let processed = KeyFacts {
        origin: Origin::ImeProcessed,
        ..press()
    };
    assert_eq!(keys.route(A, processed, true), Party::Nobody);
    assert_eq!(keys.route(A, release(), true), Party::Nobody);
    let synthetic = KeyFacts {
        origin: Origin::Synthetic,
        ..press()
    };
    assert_eq!(keys.route(A, synthetic, true), Party::Nobody);
    assert_eq!(keys.route(A, synthetic, false), Party::Egui);
}

#[test]
fn key_text_is_filtered_as_egui_winit_filters_it() {
    let none = egui::Modifiers::NONE;
    assert_eq!(key_text(Some("a"), true, none).as_deref(), Some("a"));
    assert_eq!(key_text(Some("a"), false, none), None);
    assert_eq!(key_text(Some("\u{8}"), true, none), None);
    assert_eq!(key_text(Some("\u{f728}"), true, none), None);
    assert_eq!(key_text(Some(""), true, none), None);
    assert_eq!(key_text(Some("a"), true, egui::Modifiers::CTRL), None);
    // AltGr (Ctrl+Alt on Windows) types a character.
    let altgr = egui::Modifiers::CTRL | egui::Modifiers::ALT;
    assert_eq!(key_text(Some("@"), true, altgr).as_deref(), Some("@"));
}

/// A release after `CursorLeft` (a drag carried out of the window) is wrapped
/// in a move back to the last position and a leave, so `egui-winit` forwards
/// it; a release with the pointer in, a press, or a release with no position
/// known is left alone. **Fails if** the release after the leave is not wrapped
/// (the drag never ends).
#[test]
fn a_release_after_the_cursor_left_reaches_egui() {
    use winit::dpi::PhysicalPosition;
    use winit::event::{DeviceId, ElementState, MouseButton};
    let device_id = DeviceId::dummy();
    let button = |state| WindowEvent::MouseInput {
        device_id,
        state,
        button: MouseButton::Left,
    };
    let outside = PhysicalPosition::new(-40.0, 300.0);
    let mut trail = PointerTrail::default();
    assert!(
        trail.around(&button(ElementState::Released)).is_none(),
        "no position"
    );
    let moved = WindowEvent::CursorMoved {
        device_id,
        position: outside,
    };
    assert!(trail.around(&moved).is_none());
    assert!(
        trail.around(&button(ElementState::Released)).is_none(),
        "inside"
    );
    assert!(
        trail
            .around(&WindowEvent::CursorLeft { device_id })
            .is_none()
    );
    assert!(
        trail.around(&button(ElementState::Pressed)).is_none(),
        "a press"
    );
    let Some((before, after)) = trail.around(&button(ElementState::Released)) else {
        panic!("the release after the leave is wrapped");
    };
    assert!(
        matches!(before, WindowEvent::CursorMoved { position, .. } if position == outside),
        "{before:?}"
    );
    assert!(matches!(after, WindowEvent::CursorLeft { .. }), "{after:?}");
}

/// A camera turn puts the cursor back where it was pressed, also when the next
/// press comes before the cursor was reported there again. **Fails if** the
/// window's middle, where the hidden cursor is held, counts as its place: fast
/// right clicks then left the cursor in the middle of the screen.
#[test]
fn a_fast_second_camera_press_keeps_the_cursors_place() {
    use winit::dpi::{PhysicalPosition, PhysicalSize};
    use winit::event::DeviceId;
    let (pressed, middle) = ([200.0, 150.0], [640.0, 400.0]);
    let place = |[x, y]: [f64; 2]| Some(PhysicalPosition::new(x, y));
    let moved = |trail: &mut PointerTrail, [x, y]: [f64; 2]| {
        let event = WindowEvent::CursorMoved {
            device_id: DeviceId::dummy(),
            position: PhysicalPosition::new(x, y),
        };
        assert!(trail.around(&event).is_none());
    };
    let mut trail = PointerTrail::default();
    moved(&mut trail, pressed);
    // The middle is reported during the turn, or only after its end.
    for late in [false, true] {
        let at = trail.last.expect("a place");
        trail.hold(at, PhysicalSize::new(1281, 800));
        if !late {
            moved(&mut trail, middle);
        }
        trail.let_go();
        if late {
            moved(&mut trail, middle);
        }
        assert_eq!(trail.last, place(pressed), "late {late}");
    }
    // Once it is reported elsewhere the middle is a place as any other.
    moved(&mut trail, [210.0, 150.0]);
    assert_eq!(trail.last, place([210.0, 150.0]));
    moved(&mut trail, middle);
    assert_eq!(trail.last, place(middle));
}

/// A camera press captures on the press itself, no frame later; a second button
/// during it changes nothing; only the gesture button's release (winit's
/// capture delivers it outside the window too) ends it; a press the handler
/// refuses never captures. **Fails if** the press waits for a frame or another
/// release ends it.
#[test]
fn a_camera_press_captures_at_once_until_its_release() {
    use winit::event::{DeviceId, ElementState, MouseButton};
    let device_id = DeviceId::dummy();
    let mouse = |state, button| WindowEvent::MouseInput {
        device_id,
        state,
        button,
    };
    let (press, release) = (ElementState::Pressed, ElementState::Released);
    let mut gesture = Gesture::default();
    assert_eq!(
        gesture.on_event(&mouse(press, MouseButton::Left), |_| false),
        None
    );
    assert!(!gesture.held(), "refused: no capture");
    let asked = |b| b == egui::PointerButton::Secondary;
    assert_eq!(
        gesture.on_event(&mouse(press, MouseButton::Right), asked),
        Some(true)
    );
    assert!(gesture.held());
    assert_eq!(
        gesture.on_event(&mouse(press, MouseButton::Left), |_| panic!("not asked")),
        None
    );
    assert_eq!(
        gesture.on_event(&mouse(release, MouseButton::Left), asked),
        None
    );
    assert_eq!(
        gesture.on_event(&mouse(release, MouseButton::Right), asked),
        Some(false)
    );
    assert!(!gesture.held());
}

/// A focus loss ends a camera gesture: the release may go to another
/// window (Alt-Tab during a right-drag), and the capture must not outlive
/// the focus. **Fails if** only the button's own release ends it.
#[test]
fn a_focus_loss_ends_a_camera_gesture() {
    use winit::event::{DeviceId, ElementState, MouseButton};
    let press = WindowEvent::MouseInput {
        device_id: DeviceId::dummy(),
        state: ElementState::Pressed,
        button: MouseButton::Right,
    };
    let mut gesture = Gesture::default();
    assert_eq!(gesture.on_event(&press, |_| true), Some(true));
    assert_eq!(
        gesture.on_event(&WindowEvent::Focused(true), |_| true),
        None
    );
    assert!(gesture.held());
    assert_eq!(
        gesture.on_event(&WindowEvent::Focused(false), |_| true),
        Some(false)
    );
    assert!(!gesture.held());
    assert_eq!(
        gesture.on_event(&WindowEvent::Focused(false), |_| true),
        None
    );
}

/// Pointer, focus and modifier events reach egui even while the game
/// holds the keyboard.
#[test]
fn only_keyboard_and_ime_are_ever_withheld() {
    for event in [
        WindowEvent::Focused(true),
        WindowEvent::CursorLeft {
            device_id: winit::event::DeviceId::dummy(),
        },
        WindowEvent::Ime(Ime::Enabled),
    ] {
        assert_eq!(route(&event, true), None, "{event:?}");
    }
}

#[test]
fn named_and_character_keys_translate() {
    use winit::keyboard::{Key, NamedKey};
    assert_eq!(
        egui_key(&Key::Named(NamedKey::Backspace)),
        Some(egui::Key::Backspace)
    );
    assert_eq!(
        egui_key(&Key::Named(NamedKey::ArrowLeft)),
        Some(egui::Key::ArrowLeft)
    );
    assert_eq!(egui_key(&Key::Named(NamedKey::F7)), Some(egui::Key::F7));
    assert_eq!(egui_key(&Key::Character("h".into())), Some(egui::Key::H));
    assert_eq!(egui_key(&Key::Named(NamedKey::AudioVolumeUp)), None);
}

/// A restored window that comes back portrait waits for the activity's
/// landscape: no frame while it is portrait, for at most two seconds; a
/// landscape window, or one never restored, draws at once.
///
/// Fails if the size test is dropped: the landscape window waits.
#[test]
fn a_restored_portrait_window_waits_for_landscape() {
    use super::{RESTORE_TURN, restore_held};
    use crate::surface::SurfaceSize;
    let at = std::time::Instant::now();
    let portrait = SurfaceSize {
        width: 1200,
        height: 2640,
    };
    let landscape = SurfaceSize {
        width: 2640,
        height: 1200,
    };
    assert!(restore_held(Some(at), portrait, at));
    assert!(!restore_held(Some(at), landscape, at));
    assert!(!restore_held(None, portrait, at));
    assert!(!restore_held(Some(at), portrait, at + RESTORE_TURN));
}
