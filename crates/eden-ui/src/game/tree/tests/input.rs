//! The tree's input tests: press, release and capture, the pointer, wheel, keys and focus.

use super::*;

/// A plain 400 × 300 window at the root's corner.
fn panel(t: &mut Tree) -> FrameId {
    t.add(
        ROOT,
        FrameSpec::new(Rect::new(0.0, 0.0, 400.0, 300.0), probe(1)),
    )
}

#[test]
fn click_is_on_release_inside_and_capture_survives_leaving() {
    let mut t = tree();
    let b = t.add(
        ROOT,
        FrameSpec::new(Rect::new(10.0, 10.0, 100.0, 24.0), probe(1)),
    );
    let other = t.add(
        ROOT,
        FrameSpec::new(Rect::new(300.0, 10.0, 100.0, 24.0), probe(2)),
    );
    mv(&mut t, [20.0, 20.0]);
    assert_eq!(down(&mut t, [20.0, 20.0]), []);
    assert_eq!(
        log(&mut t, b),
        vec![FrameEvent::Enter, FrameEvent::Press([10.0, 10.0])]
    );
    // Drag over another frame, then off the tree entirely (an egui panel): capture holds.
    mv(&mut t, [310.0, 20.0]);
    mv(&mut t, [1590.0, 890.0]);
    assert!(t.has_capture() && t.wants_pointer([1590.0, 890.0]));
    assert!(
        log(&mut t, other).is_empty(),
        "no hover for other frames during capture"
    );
    assert!(
        up(&mut t, [1590.0, 890.0]).is_empty(),
        "release outside does not activate"
    );
    assert_eq!(
        log(&mut t, b),
        vec![FrameEvent::Leave, FrameEvent::Release { inside: false }]
    );
    assert!(!t.has_capture() && !t.wants_pointer([1590.0, 890.0]));
    // Press, leave, come back, release inside: activates.
    down(&mut t, [20.0, 20.0]);
    mv(&mut t, [200.0, 20.0]);
    mv(&mut t, [30.0, 20.0]);
    assert_eq!(up(&mut t, [30.0, 20.0]), vec![Notify::Activated(b)]);
    assert_eq!(
        log(&mut t, b),
        vec![
            FrameEvent::Enter,
            FrameEvent::Press([10.0, 10.0]),
            FrameEvent::Leave,
            FrameEvent::Enter,
            FrameEvent::Release { inside: true }
        ]
    );
}

/// Records the view's pointer at each event.
#[derive(Debug, Default)]
struct Pointer(Vec<Option<[Unit; 2]>>);

impl Control for Pointer {
    fn draw(&self, _: &FrameView<'_>, _: &mut DrawList, _: &mut Resources) {}
    fn event(&mut self, view: &FrameView<'_>, _: FrameEvent) -> Option<Notify> {
        self.0.push(view.pointer);
        None
    }
}

#[test]
fn view_pointer_is_set_only_while_hovered() {
    let mut t = tree();
    let a = t.add(
        ROOT,
        FrameSpec::new(
            Rect::new(10.0, 10.0, 100.0, 24.0),
            Box::<Pointer>::default(),
        ),
    );
    mv(&mut t, [20.0, 20.0]); // Enter
    down(&mut t, [30.0, 21.0]); // Press
    mv(&mut t, [300.0, 20.0]); // Leave, Drag
    up(&mut t, [300.0, 20.0]); // Drag, Release (outside)
    let got = t.control_mut::<Pointer>(a).map(|p| p.0.clone());
    assert_eq!(
        got,
        Some(vec![
            Some([20.0, 20.0]),
            Some([30.0, 21.0]),
            None,
            None,
            None,
            None
        ])
    );
}

#[test]
fn captured_frame_gets_absolute_drags_until_release() {
    let mut t = tree();
    let s = t.add(
        ROOT,
        FrameSpec::new(Rect::new(10.0, 10.0, 100.0, 24.0), probe(1)),
    );
    let other = t.add(
        ROOT,
        FrameSpec::new(Rect::new(300.0, 10.0, 100.0, 24.0), probe(2)),
    );
    mv(&mut t, [20.0, 20.0]);
    assert!(
        !log(&mut t, s)
            .iter()
            .any(|e| matches!(e, FrameEvent::Drag(_))),
        "no drag without capture"
    );
    down(&mut t, [20.0, 20.0]);
    mv(&mut t, [60.0, 22.0]);
    mv(&mut t, [310.0, 20.0]);
    up(&mut t, [310.0, 20.0]);
    mv(&mut t, [320.0, 20.0]);
    let drags: Vec<_> = t.control_mut::<Probe>(s).map_or_default(|p| {
        p.log
            .iter()
            .filter_map(|e| match e {
                FrameEvent::Drag(d) => Some(*d),
                _ => None,
            })
            .collect()
    });
    assert_eq!(
        drags,
        vec![[60.0, 22.0], [310.0, 20.0], [310.0, 20.0]],
        "absolute, also outside, none after release"
    );
    assert!(
        !t.control_mut::<Probe>(other)
            .is_some_and(|p| p.log.iter().any(|e| matches!(e, FrameEvent::Drag(_))))
    );
}

#[test]
fn camera_viewport_gets_hover_drag_wheel_and_leave() {
    let mut t = tree();
    let doll = t.add(
        ROOT,
        FrameSpec::new(
            Rect::new(100.0, 100.0, 200.0, 150.0),
            Box::new(Scene {
                id: ViewportId(7),
                camera: true,
            }),
        ),
    );
    let _model = t.add(
        ROOT,
        FrameSpec::new(
            Rect::new(400.0, 100.0, 100.0, 100.0),
            Box::new(Scene {
                id: ViewportId(8),
                camera: false,
            }),
        ),
    );
    let wheel = |t: &mut Tree, pos, delta| t.input(GameInput::Wheel { pos, delta });
    mv(&mut t, [110.0, 120.0]);
    down(&mut t, [110.0, 120.0]);
    mv(&mut t, [115.0, 118.0]);
    mv(&mut t, [700.0, 700.0]); // off the viewport: the capture still drags
    up(&mut t, [700.0, 700.0]);
    mv(&mut t, [150.0, 150.0]);
    wheel(&mut t, [150.0, 150.0], -1.5);
    mv(&mut t, [450.0, 150.0]); // onto the non-camera viewport
    wheel(&mut t, [450.0, 150.0], 2.0);
    let got = t.take_viewport_events();
    let id = ViewportId(7);
    assert_eq!(
        got,
        vec![
            ViewportEvent::Hover {
                id,
                pos: [10.0, 20.0]
            },
            ViewportEvent::Drag {
                id,
                delta: [5.0, -2.0],
                buttons: super::super::super::DRAG_LEFT
            },
            ViewportEvent::Drag {
                id,
                delta: [585.0, 582.0],
                buttons: super::super::super::DRAG_LEFT
            },
            ViewportEvent::Leave { id },
            ViewportEvent::Hover {
                id,
                pos: [50.0, 50.0]
            },
            // The wheel at the same position adds no second Hover.
            ViewportEvent::Wheel { id, delta: -1.5 },
            ViewportEvent::Leave { id },
        ]
    );
    assert!(t.take_viewport_events().is_empty(), "taken");
    let mut res = crate::game::test_support::resources();
    let f = t.frame(&mut res);
    // The press raised the doll, so it paints (and slots) after the model.
    assert_eq!(
        f.viewports.iter().map(|v| (v.id, v.at)).collect::<Vec<_>>(),
        vec![(ViewportId(8), 0), (ViewportId(7), 0)]
    );
    assert_eq!(t.children(ROOT).last(), Some(&doll));
}

/// A right or middle press on a camera viewport holds it as the primary's
/// does, and its drags carry the mask of held buttons (left 1, middle 2,
/// right 4), both buttons at once in one mask; the release ends it.
#[test]
fn right_and_middle_drags_reach_a_camera_viewport_with_their_mask() {
    use super::super::super::{DRAG_MIDDLE, DRAG_RIGHT};
    let mut t = tree();
    let _doll = t.add(
        ROOT,
        FrameSpec::new(
            Rect::new(100.0, 100.0, 200.0, 150.0),
            Box::new(Scene {
                id: ViewportId(7),
                camera: true,
            }),
        ),
    );
    let button = |t: &mut Tree, pos, button, pressed| {
        t.input(GameInput::Button {
            pos,
            button,
            pressed,
        })
    };
    mv(&mut t, [110.0, 120.0]);
    button(&mut t, [110.0, 120.0], MouseButton::Secondary, true);
    let _ = t.take_viewport_events();
    mv(&mut t, [120.0, 125.0]);
    button(&mut t, [120.0, 125.0], MouseButton::Middle, true);
    mv(&mut t, [118.0, 135.0]);
    button(&mut t, [118.0, 135.0], MouseButton::Secondary, false);
    mv(&mut t, [118.0, 140.0]);
    button(&mut t, [118.0, 140.0], MouseButton::Middle, false);
    mv(&mut t, [118.0, 150.0]);
    let drags: Vec<_> = t
        .take_viewport_events()
        .into_iter()
        .filter_map(|e| match e {
            ViewportEvent::Drag { delta, buttons, .. } => Some((delta, buttons)),
            _ => None,
        })
        .collect();
    assert_eq!(
        drags,
        vec![
            ([10.0, 5.0], DRAG_RIGHT),
            ([-2.0, 10.0], DRAG_RIGHT | DRAG_MIDDLE),
            ([0.0, 5.0], DRAG_MIDDLE),
        ]
    );
}

/// A hover position is relative to the slot's own snapped
/// origin, which `to_device`'s D3D9 centre bias must not move. At x
/// 100.7 the slot starts at 101. With the origin snapped with the bias (102)
/// the hover would read 8, not 9.
#[test]
fn a_viewport_hover_is_relative_to_its_slot() {
    let mut t = tree();
    t.add(
        ROOT,
        FrameSpec::new(
            Rect::new(100.7, 100.7, 200.0, 150.0),
            Box::new(Scene {
                id: ViewportId(7),
                camera: true,
            }),
        ),
    );
    let mut res = crate::game::test_support::resources();
    let slot = t.frame(&mut res).viewports[0].rect;
    assert_eq!([slot.x, slot.y], [101.0, 101.0]);
    mv(&mut t, [110.0, 120.0]);
    assert_eq!(
        t.take_viewport_events(),
        vec![ViewportEvent::Hover {
            id: ViewportId(7),
            pos: [9.0, 19.0]
        }]
    );
}

#[test]
fn focused_window_is_the_last_pressed_top_level_frame() {
    let mut t = tree();
    let a = t.add(
        ROOT,
        FrameSpec::new(Rect::new(0.0, 0.0, 200.0, 200.0), probe(1)),
    );
    let a_btn = t.add(
        a,
        FrameSpec::new(Rect::new(10.0, 10.0, 50.0, 20.0), probe(1)),
    );
    let b = t.add(
        ROOT,
        FrameSpec::new(Rect::new(300.0, 0.0, 200.0, 200.0), probe(1)),
    );
    assert_eq!(t.focused_window(), None, "nothing pressed yet");
    down(&mut t, [350.0, 50.0]);
    up(&mut t, [350.0, 50.0]);
    assert_eq!(t.focused_window(), Some(b));
    down(&mut t, [20.0, 15.0]); // a child: its top-level window activates
    up(&mut t, [20.0, 15.0]);
    assert_eq!(t.focused_window(), Some(a));
    down(&mut t, [20.0, 15.0]); // pressed again while already on top
    up(&mut t, [20.0, 15.0]);
    assert_eq!(t.focused_window(), Some(a));
    down(&mut t, [900.0, 800.0]); // the root: no change
    assert_eq!(t.focused_window(), Some(a));
    t.set_visible(a, false);
    assert_eq!(t.focused_window(), None, "hidden");
    t.set_visible(a, true);
    t.remove(a);
    assert_eq!(t.focused_window(), None, "removed");
    // Probe rows carry parent, depth and the focus flag.
    down(&mut t, [350.0, 50.0]);
    let rows = crate::game::inspect::snapshot(&t).rows;
    let row = |id| {
        rows.iter()
            .find(|r| r.id == id)
            .map(|r| (r.parent, r.depth, r.focused))
    };
    assert_eq!(row(ROOT), Some((None, 0, false)));
    assert_eq!(row(b), Some((Some(ROOT), 1, true)));
    assert_eq!(row(a_btn), None, "removed with its window");
}

#[test]
fn a_press_gives_keyboard_focus_and_keys_and_text_follow_it() {
    let mut t = tree();
    let w = panel(&mut t);
    let a = field(&mut t, w, 10.0);
    let b = field(&mut t, w, 100.0);
    let label = t.add(
        w,
        FrameSpec::new(Rect::new(200.0, 40.0, 50.0, 20.0), probe(2)),
    );
    assert_eq!(t.key_focus(), None);
    assert!(!t.text('x').consumed, "nothing focused: not consumed");
    down(&mut t, [20.0, 50.0]);
    up(&mut t, [20.0, 50.0]);
    assert_eq!(t.key_focus(), Some(a));
    assert_eq!(field_log(&mut t, a), vec!["focus true"]);
    assert_eq!(
        t.text('q'),
        KeyResult {
            consumed: true,
            notifies: vec![Notify::EditChanged(a)]
        },
        "the control's notify comes back with the character"
    );
    assert!(press_key(&mut t, UiKey::Left, false).consumed);
    assert!(
        press_key(&mut t, UiKey::Char('m'), false).consumed,
        "a focused control swallows even the keys it ignores"
    );
    assert_eq!(field_log(&mut t, a), vec!["text q", "left"]);
    // Drawn with the focus flag.
    let mut res = crate::game::test_support::resources();
    let _ = t.frame(&mut res);
    assert!(
        t.control_mut::<Field>(a)
            .is_some_and(|f| f.drawn_focused.get())
    );
    // A press on a non-focusable UI frame keeps the focus.
    down(&mut t, [210.0, 50.0]);
    up(&mut t, [210.0, 50.0]);
    assert_eq!(t.key_focus(), Some(a));
    let _ = label;
    // A press on another field moves it.
    down(&mut t, [110.0, 50.0]);
    up(&mut t, [110.0, 50.0]);
    assert_eq!(t.key_focus(), Some(b));
    assert_eq!(field_log(&mut t, a), vec!["focus false"]);
    assert_eq!(field_log(&mut t, b), vec!["focus true"]);
    // A press on the world clears it (the game's left mouse down).
    down(&mut t, [900.0, 800.0]);
    assert_eq!(t.key_focus(), None);
    assert_eq!(field_log(&mut t, b), vec!["focus false"]);
}

#[test]
fn tab_cycles_focus_within_the_window_in_child_order() {
    let mut t = tree();
    let w = panel(&mut t);
    let a = field(&mut t, w, 10.0);
    let b = field(&mut t, w, 100.0);
    let disabled = field(&mut t, w, 200.0);
    let other = t.add(
        ROOT,
        FrameSpec::new(Rect::new(500.0, 0.0, 300.0, 300.0), probe(1)),
    );
    let elsewhere = field(&mut t, other, 10.0);
    t.set_enabled(disabled, false);
    down(&mut t, [20.0, 50.0]);
    up(&mut t, [20.0, 50.0]);
    assert!(press_key(&mut t, UiKey::Tab, false).consumed);
    assert_eq!(t.key_focus(), Some(b));
    assert!(press_key(&mut t, UiKey::Tab, false).consumed);
    assert_eq!(
        t.key_focus(),
        Some(a),
        "wraps, skipping the disabled field and the other window"
    );
    assert!(press_key(&mut t, UiKey::Tab, true).consumed);
    assert_eq!(t.key_focus(), Some(b), "Shift+Tab goes back");
    let _ = field_log(&mut t, b);
    t.set_visible(b, false);
    assert_eq!(
        t.key_focus(),
        None,
        "hiding the focused control drops the focus"
    );
    assert_eq!(field_log(&mut t, b), vec!["focus false"], "and tells it");
    t.set_visible(b, true);
    assert_eq!(
        t.key_focus(),
        None,
        "showing it again does not bring the focus back"
    );
    let _ = elsewhere;
}

#[test]
fn enter_and_escape_reach_the_default_and_cancel_buttons() {
    let mut t = tree();
    let w = panel(&mut t);
    let a = field(&mut t, w, 10.0);
    let ok = t.add(
        w,
        FrameSpec::new(Rect::new(200.0, 250.0, 80.0, 24.0), probe(2)),
    );
    let cancel = t.add(
        w,
        FrameSpec::new(Rect::new(300.0, 250.0, 80.0, 24.0), probe(2)),
    );
    assert!(
        !press_key(&mut t, UiKey::Enter, false).consumed,
        "no window focused yet"
    );
    t.set_default_button(w, Some(ok));
    t.set_cancel_button(w, Some(cancel));
    down(&mut t, [20.0, 50.0]);
    up(&mut t, [20.0, 50.0]);
    assert_eq!(
        press_key(&mut t, UiKey::Enter, false),
        KeyResult {
            consumed: true,
            notifies: vec![Notify::Activated(ok)]
        }
    );
    assert_eq!(
        press_key(&mut t, UiKey::Escape, false).notifies,
        vec![Notify::Activated(cancel)]
    );
    // A popup takes Escape first.
    t.open_popup(a, [50.0, 50.0], probe(3));
    assert_eq!(
        press_key(&mut t, UiKey::Escape, false),
        KeyResult {
            consumed: true,
            notifies: vec![]
        }
    );
    // A release goes where its press went, and is consumed once.
    let up_key = KeyEvent {
        key: UiKey::Enter,
        pressed: false,
        mods: Modifiers::default(),
        repeat: false,
    };
    assert!(t.key(up_key).consumed);
    assert!(!t.key(up_key).consumed, "no press left to pair with");
    // A disabled default button does not take it: the focused field does.
    t.set_enabled(ok, false);
    assert_eq!(
        press_key(&mut t, UiKey::Enter, false),
        KeyResult {
            consumed: true,
            notifies: vec![]
        }
    );
    assert!(t.key(up_key).consumed);
    // With no focus either, it goes on to the game.
    t.set_key_focus(None);
    assert!(!press_key(&mut t, UiKey::Enter, false).consumed);
    assert!(!t.key(up_key).consumed);
}

/// A default button takes Space: with nothing focused Space presses it; a
/// focused control keeps Space. Fails without the Space arm in `key_inner`.
#[test]
fn space_presses_the_default_button_when_nothing_is_focused() {
    let mut t = tree();
    let w = panel(&mut t);
    let a = field(&mut t, w, 10.0);
    let ok = t.add(
        w,
        FrameSpec::new(Rect::new(200.0, 250.0, 80.0, 24.0), probe(2)),
    );
    t.set_default_button(w, Some(ok));
    t.set_key_focus(None);
    assert_eq!(
        press_key(&mut t, UiKey::Space, false).notifies,
        vec![Notify::Activated(ok)]
    );
    t.set_key_focus(Some(a));
    assert!(
        press_key(&mut t, UiKey::Space, false).notifies.is_empty(),
        "nothing notifies"
    );
}

#[test]
fn default_and_cancel_buttons_beat_a_focused_control_and_escape_closes_the_dialog() {
    let mut t = tree();
    let w = window(&mut t, Rect::new(0.0, 0.0, 400.0, 300.0));
    let edit = field(&mut t, w, 10.0);
    let ok = t.add(
        w,
        FrameSpec::new(Rect::new(200.0, 250.0, 80.0, 24.0), probe(2)),
    );
    let cancel = t.add(
        w,
        FrameSpec::new(Rect::new(300.0, 250.0, 80.0, 24.0), probe(2)),
    );
    t.set_default_button(w, Some(ok));
    t.set_cancel_button(w, Some(cancel));
    click(&mut t, [20.0, 50.0]);
    assert_eq!(t.key_focus(), Some(edit));
    let _ = field_log(&mut t, edit);
    assert_eq!(
        press_key(&mut t, UiKey::Enter, false).notifies,
        vec![Notify::Activated(ok)],
        "the default button beats the focus"
    );
    assert_eq!(
        press_key(&mut t, UiKey::Escape, false).notifies,
        vec![Notify::Activated(cancel)]
    );
    assert_eq!(
        field_log(&mut t, edit),
        <[std::string::String; 0]>::default()
    );
    // An auto-repeat reaches no button, and is dropped.
    let repeat = t.key(KeyEvent {
        key: UiKey::Enter,
        pressed: true,
        mods: Modifiers::default(),
        repeat: true,
    });
    assert_eq!(
        repeat,
        KeyResult {
            consumed: true,
            notifies: vec![]
        }
    );
    // Without the buttons the focused control gets them.
    t.set_default_button(w, None);
    t.set_cancel_button(w, None);
    press_key(&mut t, UiKey::Enter, false);
    assert!(press_key(&mut t, UiKey::Escape, false).consumed);
    assert_eq!(field_log(&mut t, edit), vec!["enter", "escape"]);
    assert!(t.visible(w), "Escape went to the edit, not the dialog");
    // No focus: the dialog's own Escape hides it. A captionless frame in
    // front is not a dialog (assumed).
    let plain = t.add(
        ROOT,
        FrameSpec::new(Rect::new(500.0, 0.0, 100.0, 100.0), probe(1)),
    );
    t.set_key_focus(None);
    t.set_close_on_escape(false);
    assert!(
        !press_key(&mut t, UiKey::Escape, false).consumed,
        "pref 0x45"
    );
    t.set_close_on_escape(true);
    // A dialog without the close box (the probe answers no
    // `escape_point`) never takes Escape.
    assert!(
        !press_key(&mut t, UiKey::Escape, false).consumed,
        "no close box"
    );
    assert!(t.visible(w));
    assert!(t.visible(plain));
}

#[test]
fn with_no_focus_enter_reaches_the_frontmost_window_with_a_default_button() {
    let mut t = tree();
    let back = t.add(
        ROOT,
        FrameSpec::new(Rect::new(0.0, 0.0, 400.0, 300.0), probe(1)),
    );
    let back_ok = t.add(
        back,
        FrameSpec::new(Rect::new(10.0, 10.0, 80.0, 24.0), probe(2)),
    );
    let front = t.add(
        ROOT,
        FrameSpec::new(Rect::new(500.0, 0.0, 400.0, 300.0), probe(1)),
    );
    let front_ok = t.add(
        front,
        FrameSpec::new(Rect::new(10.0, 10.0, 80.0, 24.0), probe(2)),
    );
    t.set_default_button(back, Some(back_ok));
    t.set_default_button(front, Some(front_ok));
    assert_eq!(
        press_key(&mut t, UiKey::Enter, false).notifies,
        vec![Notify::Activated(front_ok)]
    );
    t.raise_top_level(back);
    assert_eq!(
        press_key(&mut t, UiKey::Enter, false).notifies,
        vec![Notify::Activated(back_ok)]
    );
    t.set_visible(back, false);
    assert_eq!(
        press_key(&mut t, UiKey::Enter, false).notifies,
        vec![Notify::Activated(front_ok)],
        "a hidden window's button does not take it"
    );
}

#[test]
fn a_key_release_goes_to_the_control_that_took_the_press() {
    let mut t = tree();
    let w = panel(&mut t);
    let first = field(&mut t, w, 10.0);
    let second = field(&mut t, w, 100.0);
    click(&mut t, [20.0, 50.0]);
    assert!(press_key(&mut t, UiKey::Left, false).consumed);
    click(&mut t, [110.0, 50.0]);
    let _ = (field_log(&mut t, first), field_log(&mut t, second));
    assert!(release(&mut t, UiKey::Left).consumed);
    assert_eq!(field_log(&mut t, first), vec!["left up"]);
    assert_eq!(
        field_log(&mut t, second),
        <[std::string::String; 0]>::default()
    );
}

#[test]
fn tab_needs_the_focus_and_ignores_ctrl_and_alt() {
    let mut t = tree();
    let w = panel(&mut t);
    let first = field(&mut t, w, 10.0);
    let second = field(&mut t, w, 100.0);
    t.raise_top_level(w);
    assert!(!press_key(&mut t, UiKey::Tab, false).consumed, "no focus");
    t.set_key_focus(Some(first));
    for mods in [
        Modifiers {
            ctrl: true,
            ..Modifiers::default()
        },
        Modifiers {
            alt: true,
            ..Modifiers::default()
        },
    ] {
        let r = t.key(KeyEvent {
            key: UiKey::Tab,
            pressed: true,
            mods,
            repeat: false,
        });
        assert!(r.consumed, "the focus swallows it");
        assert_eq!(t.key_focus(), Some(first), "but does not move");
    }
    assert!(press_key(&mut t, UiKey::Tab, false).consumed);
    assert_eq!(t.key_focus(), Some(second));
}

#[test]
fn a_press_on_a_dialog_without_the_focus_focuses_its_first_tab_stop() {
    let mut t = tree();
    let w = panel(&mut t);
    let other = t.add(
        ROOT,
        FrameSpec::new(Rect::new(500.0, 0.0, 300.0, 300.0), probe(1)),
    );
    // Child order, not position: the field created first is first.
    let right = field(&mut t, w, 200.0);
    let left = field(&mut t, w, 10.0);
    let elsewhere = field(&mut t, other, 10.0);
    click(&mut t, [300.0, 200.0]);
    assert_eq!(t.key_focus(), Some(right));
    click(&mut t, [20.0, 50.0]);
    assert_eq!(t.key_focus(), Some(left));
    // The focus is inside: a press on the dialog keeps it.
    click(&mut t, [300.0, 200.0]);
    assert_eq!(t.key_focus(), Some(left));
    // Another window clicked to the front is raised; the focus stays in the edit.
    click(&mut t, [700.0, 200.0]);
    assert_eq!(t.children(ROOT).last(), Some(&other));
    assert_eq!(t.key_focus(), Some(left));
    // With nothing focused, a press on it gives it the focus.
    click(&mut t, [900.0, 800.0]);
    assert_eq!(t.key_focus(), None, "the game view clears it");
    click(&mut t, [700.0, 200.0]);
    assert_eq!(t.key_focus(), Some(elsewhere));
    // A right press never moves it.
    t.set_key_focus(None);
    button(&mut t, [300.0, 200.0], MouseButton::Secondary, true);
    button(&mut t, [300.0, 200.0], MouseButton::Secondary, false);
    assert_eq!(t.key_focus(), None);
}

/// OURS: a left press on another dialog, on its background, its caption or a
/// control of its own, ends the typing in the first one's edit: the text goes
/// to neither and the keys are the game's. Not a press on the edit's own
/// dialog or on the HUD, not a right press; and the chat's box, which stands
/// in no dialog, keeps the focus, also while its place is being edited.
///
/// Fails when `on_press` lacks `leave_text_of_other_dialog`, or that lacks the
/// test for a dialog (the HUD) or for `Customize` (the chat).
#[test]
fn a_press_on_another_dialog_ends_the_typing_in_the_first() {
    use crate::game::window_styles::WindowKind;
    fn add(t: &mut Tree, x: Unit, kind: Option<WindowKind>) -> FrameId {
        let mut spec = FrameSpec::new(Rect::new(x, 0.0, 200.0, 200.0), probe(1));
        let caption = Rect::new(0.0, 0.0, 0.0, 30.0);
        spec.nonclient = kind.map(|kind| Nonclient::new(caption, kind, [0.0; 2]));
        t.add(ROOT, spec)
    }
    let edit_in = |t: &mut Tree, parent| {
        let edit = recorder(t, parent, Rect::new(10.0, 40.0, 50.0, 20.0));
        rec(t, edit).text = true;
        edit
    };
    let mut t = tree();
    let options = add(&mut t, 0.0, Some(WindowKind::Toolbox));
    let search = edit_in(&mut t, options);
    let other = add(&mut t, 300.0, Some(WindowKind::Toolbox));
    t.add(
        other,
        FrameSpec::new(Rect::new(100.0, 100.0, 50.0, 20.0), probe(2)),
    );
    let chat = add(&mut t, 600.0, None);
    let line = edit_in(&mut t, chat);

    for at in [[320.0, 180.0], [400.0, 10.0], [420.0, 110.0]] {
        click(&mut t, [20.0, 50.0]);
        assert_eq!(t.key_focus(), Some(search));
        assert!(press_key(&mut t, UiKey::Tab, false).consumed);
        click(&mut t, at);
        assert_eq!(t.key_focus(), None, "{at:?}");
        assert!(!t.text('x').consumed, "{at:?}");
        assert!(!t.keyboard_captured(), "{at:?}");
        assert!(!press_key(&mut t, UiKey::Left, false).consumed, "{at:?}");
    }

    click(&mut t, [20.0, 50.0]);
    click(&mut t, [150.0, 150.0]);
    assert_eq!(t.key_focus(), Some(search), "its own dialog");
    click(&mut t, [750.0, 150.0]);
    assert_eq!(t.key_focus(), Some(search), "the HUD");
    button(&mut t, [320.0, 180.0], MouseButton::Secondary, true);
    button(&mut t, [320.0, 180.0], MouseButton::Secondary, false);
    assert_eq!(t.key_focus(), Some(search), "a right press");

    let editing = Nonclient::new(Rect::default(), WindowKind::Customize, [0.0; 2]);
    for nonclient in [None, Some(editing)] {
        t.set_nonclient(chat, nonclient);
        click(&mut t, [620.0, 50.0]);
        assert_eq!(t.key_focus(), Some(line));
        click(&mut t, [320.0, 180.0]);
        assert_eq!(t.key_focus(), Some(line), "the chat's box");
    }
}

#[test]
fn the_global_blink_phase_flips_after_half_a_second_and_restarts_on_focus() {
    let mut t = tree();
    let w = panel(&mut t);
    let first = recorder(&mut t, w, Rect::new(10.0, 10.0, 50.0, 20.0));
    let second = recorder(&mut t, w, Rect::new(100.0, 10.0, 50.0, 20.0));
    rec(&mut t, first).text = true;
    assert!(t.blink_on());
    assert_eq!(t.next_tick(), None, "no caret: nothing timed");
    click(&mut t, [20.0, 20.0]);
    assert_eq!(
        t.next_tick(),
        Some(BLINK_HALF_PERIOD),
        "a caret: the next flip"
    );
    t.advance(0.5);
    assert!(t.blink_on(), "not MORE than half a second yet");
    t.advance(0.25);
    assert!(!t.blink_on());
    assert_eq!(
        t.next_tick(),
        Some(BLINK_HALF_PERIOD),
        "the overshoot is dropped"
    );
    // Typing does not restart it; a focus change does.
    t.text('x');
    assert!(!t.blink_on());
    click(&mut t, [110.0, 20.0]);
    assert!(t.blink_on());
    // The caret flag is the focus AND the phase.
    let caret = |t: &mut Tree, id| t.call(id, |_, v| v.caret_on);
    assert_eq!(caret(&mut t, second), Some(true));
    assert_eq!(caret(&mut t, first), Some(false));
    t.advance(0.75);
    assert_eq!(caret(&mut t, second), Some(false));
}

#[test]
fn removing_a_captured_frame_drops_the_capture() {
    let mut t = tree();
    let b = t.add(
        ROOT,
        FrameSpec::new(Rect::new(10.0, 10.0, 100.0, 24.0), probe(1)),
    );
    down(&mut t, [20.0, 20.0]);
    t.remove(b);
    assert!(!t.has_capture());
    assert_eq!(up(&mut t, [20.0, 20.0]), []);
    t.remove(ROOT);
    assert_eq!(t.paint_order(), vec![ROOT]);
}

fn press_at(t: &mut Tree, p: [f32; 2], button: MouseButton, pressed: bool) -> Vec<Notify> {
    t.input(GameInput::Button {
        pos: p,
        button,
        pressed,
    })
}

#[test]
fn double_click_needs_the_same_button_within_the_time_and_slop() {
    let mut t = tree();
    let a = recorder(&mut t, ROOT, Rect::new(100.0, 100.0, 100.0, 100.0));
    let downs = |t: &mut Tree| -> Vec<bool> {
        rec_log(t, a)
            .iter()
            .filter(|l| l.contains("down"))
            .map(|l| l.ends_with("double true"))
            .collect()
    };
    click(&mut t, [150.0, 150.0]);
    t.advance(0.25);
    click(&mut t, [151.5, 148.5]);
    // A third quick click is single again.
    t.advance(0.125);
    click(&mut t, [151.5, 148.5]);
    assert_eq!(downs(&mut t), vec![false, true, false]);
    // Too late.
    t.advance(0.75);
    click(&mut t, [151.5, 148.5]);
    assert_eq!(downs(&mut t), vec![false]);
    // Too far: 2.5 device px.
    t.advance(0.125);
    click(&mut t, [154.0, 148.5]);
    assert_eq!(downs(&mut t), vec![false]);
    // Another button in between breaks the pair.
    t.advance(0.125);
    press_at(&mut t, [154.0, 148.5], MouseButton::Secondary, true);
    press_at(&mut t, [154.0, 148.5], MouseButton::Secondary, false);
    click(&mut t, [154.0, 148.5]);
    assert_eq!(downs(&mut t), vec![false, false]);
    // Exactly at the limits still counts.
    t.advance(0.5);
    click(&mut t, [156.0, 150.5]);
    assert_eq!(downs(&mut t), vec![true]);
}

#[test]
fn primary_press_gets_the_frame_event_then_the_button_hook() {
    let mut t = tree();
    let a = recorder(&mut t, ROOT, Rect::new(100.0, 100.0, 100.0, 100.0));
    down(&mut t, [110.0, 120.0]);
    mv(&mut t, [300.0, 120.0]);
    up(&mut t, [300.0, 120.0]);
    assert_eq!(
        rec_log(&mut t, a),
        vec![
            "press",
            "Primary down at [10.0, 20.0] inside true double false",
            "Primary up at [200.0, 20.0] inside false double false",
        ]
    );
}

#[test]
fn right_and_middle_take_the_left_path_but_never_move_the_focus() {
    assert_eq!(
        [
            MouseButton::Primary,
            MouseButton::Middle,
            MouseButton::Secondary
        ]
        .map(MouseButton::index),
        [0, 1, 2],
        "the client's numbering: left 0, middle 1, right 2"
    );
    let mut t = tree();
    let back = recorder(&mut t, ROOT, Rect::new(0.0, 0.0, 400.0, 400.0));
    let front = recorder(&mut t, ROOT, Rect::new(300.0, 300.0, 200.0, 200.0));
    let field = recorder(&mut t, ROOT, Rect::new(500.0, 0.0, 50.0, 20.0));
    let a = recorder(&mut t, ROOT, Rect::new(600.0, 100.0, 100.0, 100.0));
    click(&mut t, [510.0, 10.0]);
    assert_eq!(t.key_focus(), Some(field));
    t.advance(1.0);
    mv(&mut t, [50.0, 50.0]);
    press_at(&mut t, [50.0, 50.0], MouseButton::Secondary, true);
    assert!(t.has_capture(), "a per-button capture");
    assert_eq!(t.children(ROOT).last(), Some(&back), "raised");
    assert_eq!(t.key_focus(), Some(field), "no focus change");
    // Hover is frozen while it is held.
    mv(&mut t, [650.0, 150.0]);
    assert_eq!(t.hovered(), Some(back));
    // The release goes to the frame the press went to, wherever it is.
    press_at(&mut t, [650.0, 150.0], MouseButton::Secondary, false);
    assert!(!t.has_capture());
    assert_eq!(
        rec_log(&mut t, back),
        vec![
            "Secondary down at [50.0, 50.0] inside true double false",
            "Secondary held at [650.0, 150.0] inside false",
            "Secondary up at [650.0, 150.0] inside false double false",
        ]
    );
    assert_eq!(rec_log(&mut t, a), <[std::string::String; 0]>::default());
    let _ = front;
    // Middle, and the `primary: false` shorthand is the secondary.
    press_at(&mut t, [650.0, 150.0], MouseButton::Middle, true);
    press_at(&mut t, [650.0, 150.0], MouseButton::Middle, false);
    t.input(GameInput::PointerButton {
        pos: [650.0, 150.0],
        primary: false,
        pressed: true,
    });
    assert_eq!(
        rec_log(&mut t, a),
        vec![
            "Middle down at [50.0, 50.0] inside true double false",
            "Middle up at [50.0, 50.0] inside true double false",
            "Secondary down at [50.0, 50.0] inside true double false",
        ]
    );
    assert_eq!(t.key_focus(), Some(field), "a is focusable, still no focus");
    // A removed target gets no release and holds no capture.
    t.remove(a);
    assert!(!t.has_capture());
    press_at(&mut t, [150.0, 150.0], MouseButton::Secondary, false);
    assert_eq!(rec_log(&mut t, back), <[std::string::String; 0]>::default());
}

/// A wheel the hovered frame leaves unused
/// goes up its ancestors, no opt-in, to the first that uses it; a
/// mouse-disabled ancestor is skipped; it stops at the top-level window
/// (another window is never asked); a descendant that uses it keeps it. It
/// stays under the pointer while a button is held elsewhere, and over the
/// world nobody takes it.
/// Fails without the walk.
#[test]
fn an_unused_wheel_goes_to_the_first_ancestor_that_uses_it() {
    let mut t = tree();
    let window = recorder(&mut t, ROOT, Rect::new(10.0, 10.0, 300.0, 300.0));
    let view = recorder(&mut t, window, Rect::new(0.0, 0.0, 300.0, 300.0));
    let off = recorder(&mut t, view, Rect::new(0.0, 0.0, 300.0, 300.0));
    let item = recorder(&mut t, off, Rect::new(10.0, 10.0, 100.0, 20.0));
    let other = recorder(&mut t, ROOT, Rect::new(500.0, 0.0, 100.0, 100.0));
    t.set_mouse_enabled(off, false);
    rec(&mut t, view).takes_wheel = true;
    let wheel = |t: &mut Tree, pos| t.input(GameInput::Wheel { pos, delta: -1.0 });
    wheel(&mut t, [30.0, 30.0]);
    assert_eq!(rec_log(&mut t, item), vec!["wheel -1"]);
    assert!(rec_log(&mut t, off).is_empty(), "mouse-disabled: skipped");
    assert_eq!(rec_log(&mut t, view), vec!["wheel -1"], "the scroller");
    assert!(rec_log(&mut t, window).is_empty(), "the view used it");
    rec(&mut t, view).takes_wheel = false;
    wheel(&mut t, [30.0, 30.0]);
    let _ = rec_log(&mut t, view);
    assert_eq!(
        rec_log(&mut t, window),
        vec!["wheel -1"],
        "up to the window"
    );
    assert!(rec_log(&mut t, other).is_empty(), "never another window");
    let _ = rec_log(&mut t, item);
    rec(&mut t, item).takes_wheel = true;
    wheel(&mut t, [30.0, 30.0]);
    assert_eq!(rec_log(&mut t, item), vec!["wheel -1"]);
    assert!(rec_log(&mut t, view).is_empty(), "the item used it");
    // Under the pointer only: beside the item, the view.
    rec(&mut t, view).takes_wheel = true;
    wheel(&mut t, [200.0, 200.0]);
    assert_eq!(rec_log(&mut t, view), vec!["wheel -1"]);
    // A press held on `other`: the wheel still goes under the pointer.
    down(&mut t, [510.0, 10.0]);
    let _ = rec_log(&mut t, other);
    wheel(&mut t, [30.0, 30.0]);
    assert_eq!(rec_log(&mut t, item), vec!["wheel -1"]);
    assert!(rec_log(&mut t, other).is_empty(), "the held frame");
    // Over the world: nobody.
    wheel(&mut t, [900.0, 800.0]);
    assert!(rec_log(&mut t, other).is_empty(), "over the world");
}

/// The gamepad stick's scroll reaches a frame that scrolls one way as a
/// wheel of its upward half, up the ancestors like one.
#[test]
fn the_sticks_scroll_is_a_wheel_to_a_list() {
    let mut t = tree();
    let view = recorder(&mut t, ROOT, Rect::new(10.0, 10.0, 300.0, 300.0));
    let item = recorder(&mut t, view, Rect::new(10.0, 10.0, 100.0, 20.0));
    rec(&mut t, view).takes_wheel = true;
    t.input(GameInput::PadScroll {
        pos: [30.0, 30.0],
        delta: [7.0, -2.0],
    });
    assert_eq!(rec_log(&mut t, item), vec!["wheel -2"]);
    assert_eq!(rec_log(&mut t, view), vec!["wheel -2"]);
}

#[test]
fn keyboard_capture_follows_the_focused_control() {
    let mut t = tree();
    let a = recorder(&mut t, ROOT, Rect::new(100.0, 100.0, 50.0, 20.0));
    assert!(!t.keyboard_captured());
    assert!(!t.ime_preedit("x"));
    click(&mut t, [110.0, 110.0]);
    assert!(t.keyboard_captured());
    assert_eq!(
        t.key_focus_rect(),
        Some(t.scale.to_device(Rect::new(100.0, 100.0, 50.0, 20.0)))
    );
    assert!(!t.ime_preedit("ab"), "no IME for a control taking no text");
    rec(&mut t, a).text = true;
    assert!(t.ime_preedit("ab"));
    assert!(rec_log(&mut t, a).contains(&"preedit 2".to_string()));
    t.set_visible(a, false);
    assert!(!t.keyboard_captured());
    assert_eq!(t.key_focus_rect(), None);
}

#[test]
fn hiding_or_disabling_a_captured_frame_sends_its_release_outside() {
    let mut t = tree();
    let a = recorder(&mut t, ROOT, Rect::new(0.0, 0.0, 100.0, 100.0));
    let b = recorder(&mut t, ROOT, Rect::new(200.0, 0.0, 100.0, 100.0));
    down(&mut t, [10.0, 10.0]);
    press_at(&mut t, [210.0, 10.0], MouseButton::Secondary, true);
    let _ = (rec_log(&mut t, a), rec_log(&mut t, b));
    t.set_visible(a, false);
    assert_eq!(
        rec_log(&mut t, a),
        vec!["Primary up at [210.0, 10.0] inside false double false"],
        "no frame misses its up (at the pointer)"
    );
    assert!(t.has_capture(), "b still holds the right button");
    t.set_enabled(b, false);
    assert_eq!(
        rec_log(&mut t, b),
        vec!["Secondary up at [10.0, 10.0] inside false double false"]
    );
    assert!(!t.has_capture());
    // The real releases later reach nobody.
    up(&mut t, [10.0, 10.0]);
    press_at(&mut t, [210.0, 10.0], MouseButton::Secondary, false);
    assert!(rec_log(&mut t, a).is_empty() && rec_log(&mut t, b).is_empty());
    // A window focus loss cancels everything.
    t.set_visible(a, true);
    down(&mut t, [10.0, 10.0]);
    let _ = rec_log(&mut t, a);
    t.cancel_pointer();
    assert_eq!(
        rec_log(&mut t, a),
        vec!["Primary up at [10.0, 10.0] inside false double false"]
    );
    assert!(!t.has_capture());
}

#[test]
fn held_secondary_moves_reach_their_capture_with_inside() {
    let mut t = tree();
    let a = recorder(&mut t, ROOT, Rect::new(0.0, 0.0, 100.0, 100.0));
    press_at(&mut t, [10.0, 10.0], MouseButton::Middle, true);
    mv(&mut t, [20.0, 10.0]);
    mv(&mut t, [300.0, 10.0]);
    let log = rec_log(&mut t, a);
    assert_eq!(
        log[1..],
        [
            "Middle held at [20.0, 10.0] inside true",
            "Middle held at [300.0, 10.0] inside false"
        ]
    );
}

#[test]
fn text_taking_focus_and_the_clipboard_request_come_from_the_focused_control() {
    let mut t = tree();
    let button_like = recorder(&mut t, ROOT, Rect::new(0.0, 0.0, 50.0, 20.0));
    let edit = recorder(&mut t, ROOT, Rect::new(100.0, 0.0, 50.0, 20.0));
    rec(&mut t, edit).text = true;
    rec(&mut t, edit).clip = Some(ClipboardRequest::Copy(CopiedText::new("x".into())));
    click(&mut t, [10.0, 10.0]);
    assert!(t.keyboard_captured());
    assert!(!t.key_focus_takes_text(), "a focused button: no IME");
    assert_eq!(t.take_clipboard_request(), None);
    let _ = button_like;
    click(&mut t, [110.0, 10.0]);
    assert!(t.key_focus_takes_text());
    let req = t.take_clipboard_request();
    assert_eq!(format!("{req:?}"), "Some(Copy(CopiedText([redacted])))");
    assert_eq!(
        req.map(|r| match r {
            ClipboardRequest::Copy(c) => c.into_string(),
            ClipboardRequest::Paste => String::new(),
        }),
        Some("x".to_owned())
    );
    assert_eq!(t.take_clipboard_request(), None, "taken once");
}

#[test]
fn a_control_refusing_the_ime_takes_text_but_gets_no_preedit() {
    let mut t = tree();
    let edit = recorder(&mut t, ROOT, Rect::new(0.0, 0.0, 50.0, 20.0));
    let masked = recorder(&mut t, ROOT, Rect::new(100.0, 0.0, 50.0, 20.0));
    rec(&mut t, edit).text = true;
    rec(&mut t, masked).text = true;
    rec(&mut t, masked).no_ime = true;
    assert!(!t.key_focus_ime_allowed(), "nothing focused");
    let plain = field(&mut t, ROOT, 300.0);
    t.set_key_focus(Some(plain));
    assert!(!t.key_focus_ime_allowed(), "by default only a text taker");
    click(&mut t, [10.0, 10.0]);
    assert!(t.key_focus_takes_text() && t.key_focus_ime_allowed());
    click(&mut t, [110.0, 10.0]);
    let _ = rec_log(&mut t, masked);
    assert!(t.key_focus_takes_text(), "typed text still reaches it");
    assert!(!t.key_focus_ime_allowed(), "the shell keeps the OS IME off");
    assert!(!t.ime_preedit("ab"), "a preedit is dropped by the tree");
    assert!(
        !rec_log(&mut t, masked)
            .iter()
            .any(|l| l.starts_with("preedit"))
    );
}

#[test]
fn caps_lock_reaches_the_focused_control_on_change_and_on_focus_gain() {
    let mut t = tree();
    let (a, alog) = spy(&mut t, ROOT, Rect::new(0.0, 0.0, 50.0, 20.0), true);
    let (b, blog) = spy(&mut t, ROOT, Rect::new(100.0, 0.0, 50.0, 20.0), true);
    t.set_caps_lock(true);
    assert!(t.caps_lock());
    assert!(taken(&alog).is_empty(), "nothing focused: stored only");
    t.set_key_focus(Some(a));
    assert_eq!(taken(&alog), vec!["focus true", "caps true"]);
    t.set_caps_lock(true);
    assert!(taken(&alog).is_empty(), "no change, no call");
    t.set_caps_lock(false);
    assert_eq!(taken(&alog), vec!["caps false"]);
    assert!(taken(&blog).is_empty(), "only the focused control hears it");
    t.set_key_focus(Some(b));
    assert_eq!(taken(&alog), vec!["focus false"]);
    assert_eq!(taken(&blog), vec!["focus true", "caps false"]);
}

#[test]
fn a_default_button_registered_inside_a_screen_takes_enter() {
    let mut t = tree();
    let mut ids = None;
    let _ = t.set_screen(screen_spec(), |t, s| {
        let dialog = t.add(
            s,
            FrameSpec::new(Rect::new(100.0, 100.0, 300.0, 200.0), probe(2)),
        );
        let (ok, _) = spy(t, dialog, Rect::new(10.0, 10.0, 80.0, 24.0), false);
        t.set_default_button(dialog, Some(ok));
        ids = Some((dialog, ok));
    });
    let Some((dialog, ok)) = ids else {
        panic!("build ran");
    };
    let r = press_key(&mut t, UiKey::Enter, false);
    assert_eq!(r.notifies, vec![Notify::Activated(ok)]);
    let _ = release(&mut t, UiKey::Enter);
    // A root window above the screen with its own default wins.
    let w = t.add(
        ROOT,
        FrameSpec::new(Rect::new(500.0, 100.0, 100.0, 100.0), probe(3)),
    );
    let (b, _) = spy(&mut t, w, Rect::new(0.0, 0.0, 50.0, 20.0), false);
    t.set_default_button(w, Some(b));
    let r = press_key(&mut t, UiKey::Enter, false);
    assert_eq!(r.notifies, vec![Notify::Activated(b)]);
    let _ = release(&mut t, UiKey::Enter);
    t.remove(w);
    t.set_visible(dialog, false);
    assert!(
        !press_key(&mut t, UiKey::Enter, false).consumed,
        "a hidden panel's is not"
    );
}

/// A modal takes the key focus when it is made, and gives it back when it goes.
#[test]
fn a_modal_takes_the_key_focus_and_gives_it_back() {
    let mut t = tree();
    let w = panel(&mut t);
    let edit = field(&mut t, w, 10.0);
    t.set_key_focus(Some(edit));
    let mut spec = FrameSpec::new(Rect::new(500.0, 0.0, 400.0, 300.0), probe(2));
    spec.modal = true;
    let modal = t.add(ROOT, spec);
    assert_eq!(t.key_focus(), None, "taken");
    t.remove(modal);
    assert_eq!(t.key_focus(), Some(edit), "given back");
}

/// While a modal is up, a default or cancel
/// button and a dialog's Escape count only inside it; the focused
/// control is exempt.
#[test]
fn keys_reach_only_the_topmost_modal_and_the_focus() {
    let mut t = tree();
    let (below, modal) = modal_over_window(&mut t);
    let edit = field(&mut t, below, 10.0);
    let below_ok = t.add(
        below,
        FrameSpec::new(Rect::new(200.0, 250.0, 80.0, 24.0), probe(4)),
    );
    let modal_ok = t.add(
        modal,
        FrameSpec::new(Rect::new(200.0, 250.0, 80.0, 24.0), probe(5)),
    );
    t.set_default_button(below, Some(below_ok));
    t.raise_top_level(below);
    assert_eq!(
        press_key(&mut t, UiKey::Enter, false),
        KeyResult::default(),
        "the window's default is outside the modal: dropped"
    );
    t.set_default_button(modal, Some(modal_ok));
    assert_eq!(
        press_key(&mut t, UiKey::Enter, false).notifies,
        vec![Notify::Activated(modal_ok)],
        "the modal's own default, though the window is in front"
    );
    let _ = release(&mut t, UiKey::Enter);
    t.set_key_focus(Some(edit));
    assert!(
        press_key(&mut t, UiKey::Char('a'), false).consumed,
        "the focus is exempt"
    );
}

/// The phone's Back has something to close: a cancel button's box, a popup
/// (both keep the focus), never a plain field.
#[test]
fn back_closes_a_popup_or_a_box_and_nothing_else() {
    let mut t = tree();
    let w = panel(&mut t);
    let edit = field(&mut t, w, 10.0);
    t.set_key_focus(Some(edit));
    assert!(!t.back_closes(), "a focused field is nothing to close");
    let popup = t.open_popup(w, [60.0, 100.0], probe(2)).unwrap_or(ROOT);
    assert!(t.back_closes());
    t.close_popup(popup);
    assert!(!t.back_closes());
    let cancel = t.add(
        w,
        FrameSpec::new(Rect::new(200.0, 250.0, 80.0, 24.0), probe(3)),
    );
    t.set_cancel_button(w, Some(cancel));
    assert!(t.back_closes());
    assert_eq!(t.key_focus(), Some(edit), "the focus stays");
}

/// A right press on the game view is a look. While it holds, the hidden
/// cursor's moves over an edit field change no hover, the game-UI layer does
/// not want the pointer there (the camera keeps it), and a left press lands at
/// the frozen point, the game view, so the field never takes the focus. After
/// the release the field hovers and focuses as before. Fails when the move
/// hovers the field and the left press focuses it.
#[test]
fn a_world_look_keeps_the_pointer_from_an_edit_field() {
    let mut t = tree();
    let edit = field(&mut t, ROOT, 100.0);
    let world = [500.0, 500.0];
    let over_edit = [120.0, 50.0];
    mv(&mut t, world);
    press_at(&mut t, world, MouseButton::Secondary, true);
    assert_eq!(t.world_held(), 1 << MouseButton::Secondary.index());
    assert!(t.look_point().is_some());
    mv(&mut t, over_edit);
    assert_eq!(t.hovered(), None, "no hover while the look holds");
    assert!(!t.wants_pointer(over_edit), "the camera keeps the pointer");
    assert!(!t.wants_wheel(over_edit), "the wheel is the game view's");
    press_at(&mut t, over_edit, MouseButton::Primary, true);
    press_at(&mut t, over_edit, MouseButton::Primary, false);
    assert_eq!(t.key_focus(), None, "the left press went to the game view");
    press_at(&mut t, over_edit, MouseButton::Secondary, false);
    assert_eq!((t.world_held(), t.look_point()), (0, None));
    mv(&mut t, [121.0, 50.0]);
    assert_eq!(t.hovered(), Some(edit), "the hover follows again");
    assert!(t.wants_pointer(over_edit));
    click(&mut t, over_edit);
    assert_eq!(t.key_focus(), Some(edit));
}

/// The left button held on the game view (the hold-to-walk
/// steer) freezes the hover too (any button held), but is no look: the cursor
/// is not frozen.
#[test]
fn a_world_left_hold_freezes_the_hover_but_is_no_look() {
    let mut t = tree();
    let edit = field(&mut t, ROOT, 100.0);
    mv(&mut t, [500.0, 500.0]);
    down(&mut t, [500.0, 500.0]);
    assert_eq!(t.world_held(), 1);
    assert_eq!(t.look_point(), None);
    mv(&mut t, [120.0, 50.0]);
    assert_eq!(t.hovered(), None);
    up(&mut t, [120.0, 50.0]);
    assert_eq!(t.world_held(), 0);
    assert_eq!(t.hovered(), Some(edit), "the release re-hovers");
}

/// The pregame orbit: a right press on a camera viewport is
/// a look too: the drag keeps reaching the viewport while the cursor
/// crosses an edit field, no hover, and a left press goes to the
/// viewport, never focusing the field.
#[test]
fn a_viewport_orbit_keeps_the_pointer_from_an_edit_field() {
    let mut t = tree();
    let _scene = t.add(
        ROOT,
        FrameSpec::new(
            Rect::new(300.0, 300.0, 600.0, 400.0),
            Box::new(Scene {
                id: ViewportId(9),
                camera: true,
            }),
        ),
    );
    let edit = field(&mut t, ROOT, 100.0);
    let on_scene = [500.0, 500.0];
    mv(&mut t, on_scene);
    press_at(&mut t, on_scene, MouseButton::Secondary, true);
    assert!(t.look_point().is_some());
    let _ = t.take_viewport_events();
    mv(&mut t, [120.0, 50.0]);
    assert_eq!(t.hovered().filter(|h| *h == edit), None);
    assert!(
        t.take_viewport_events().iter().any(|e| matches!(
            e,
            ViewportEvent::Drag {
                id: ViewportId(9),
                ..
            }
        )),
        "the orbit keeps its drag"
    );
    press_at(&mut t, [120.0, 50.0], MouseButton::Primary, true);
    press_at(&mut t, [120.0, 50.0], MouseButton::Primary, false);
    assert_ne!(t.key_focus(), Some(edit));
    press_at(&mut t, [120.0, 50.0], MouseButton::Secondary, false);
    assert_eq!(t.look_point(), None);
}

/// A style-registered default never takes Space from a focused control (Space
/// reaches a default only with nothing focused: typing a name keeps its
/// spaces), while Enter beats the focus as before; two defaults in one parent
/// (a paged dialog's Next and Create): the newest shown, enabled one takes
/// Enter, a hidden one yields to the older.
///
/// Fails if the Space arm ran ahead of the focused control.
#[test]
fn a_styled_default_leaves_space_to_the_focus_and_the_newest_shown_wins() {
    use super::super::super::ui_art::RichText;
    use super::super::super::widgets::button::{Button, ButtonSkin, style};
    let mut t = tree();
    let w = window(&mut t, Rect::new(0.0, 0.0, 400.0, 300.0));
    let edit = field(&mut t, w, 10.0);
    let styled = |t: &mut Tree, x: Unit| {
        t.add(
            w,
            FrameSpec::new(
                Rect::new(x, 250.0, 80.0, 24.0),
                Box::new(
                    Button::new(RichText::default(), TextSource::None, ButtonSkin::Standard)
                        .with_style(style::DEFAULT),
                ),
            ),
        )
    };
    let next = styled(&mut t, 200.0);
    let create = styled(&mut t, 300.0);
    click(&mut t, [20.0, 50.0]);
    assert_eq!(t.key_focus(), Some(edit));
    let space = press_key(&mut t, UiKey::Space, false);
    assert!(
        !space
            .notifies
            .iter()
            .any(|n| matches!(n, Notify::Activated(_))),
        "Space stays with the focus: {:?}",
        space.notifies
    );
    release(&mut t, UiKey::Space);
    assert_eq!(
        press_key(&mut t, UiKey::Enter, false).notifies,
        vec![Notify::Activated(create)],
        "the newest default"
    );
    release(&mut t, UiKey::Enter);
    t.set_visible(create, false);
    assert_eq!(
        press_key(&mut t, UiKey::Enter, false).notifies,
        vec![Notify::Activated(next)],
        "a hidden default yields to the older"
    );
}

/// A control whose key focus is navigation only (the card ring's).
#[derive(Debug)]
struct Navigation;

impl Control for Navigation {
    fn draw(&self, _: &FrameView<'_>, _: &mut DrawList, _: &mut Resources) {}
    fn focus_is_navigation(&self) -> bool {
        true
    }
}

/// Catches a button's mnemonic (`"_Play"` → P) not pressing it alone with
/// nothing focused or with Alt whatever is focused, a typing focus not keeping
/// the plain letter, another modifier or a disabled button pressing it, or a
/// navigation-only focus swallowing it.
#[test]
fn a_button_mnemonic_presses_it_alone_or_with_alt() {
    use crate::game::widgets::button::{Button, ButtonSkin};
    use eden_client::ui_strings::{Landed, StringKey, UiText};
    let mut t = tree();
    let w = panel(&mut t);
    let label = crate::game::text::LabelText::client(0x1c3);
    let play = t.add(
        w,
        FrameSpec::new(
            Rect::new(200.0, 250.0, 80.0, 24.0),
            Box::new(Button::new(label, TextSource::None, ButtonSkin::Standard)),
        ),
    );
    // Runtime or Eden text ("_Build", a typed title) never takes a key.
    let typed = crate::game::ui_art::RichText::from_text("_Build");
    let _build = t.add(
        w,
        FrameSpec::new(
            Rect::new(100.0, 250.0, 80.0, 24.0),
            Box::new(Button::new(
                typed,
                TextSource::Runtime,
                ButtonSkin::Standard,
            )),
        ),
    );
    let mut res = crate::game::test_support::resources();
    let strings = res.strings();
    let _ = strings.get(StringKey::Id(0x1c3));
    let epoch = strings.epoch();
    strings.land(Landed {
        key: StringKey::Id(0x1c3),
        epoch,
        result: Ok(std::sync::Arc::new(UiText::from_rich(
            crate::game::ui_art::RichText::plain("_Play"),
        ))),
    });
    t.frame(&mut res);
    let b = t.key(KeyEvent {
        key: UiKey::Char('b'),
        pressed: true,
        mods: Modifiers::default(),
        repeat: false,
    });
    assert!(
        b.notifies.is_empty(),
        "an authored '_' label registers nothing"
    );
    assert_eq!(
        t.mnemonic_target(UiKey::Char('b'), Modifiers::default()),
        None
    );
    let key = |t: &mut Tree, alt, shift| {
        t.key(KeyEvent {
            key: UiKey::Char('p'),
            pressed: true,
            mods: Modifiers {
                alt,
                shift,
                ctrl: false,
            },
            repeat: false,
        })
        .notifies
    };
    let pressed = vec![Notify::Activated(play)];
    assert_eq!(
        key(&mut t, false, false),
        pressed,
        "P alone, nothing focused"
    );
    assert!(key(&mut t, false, true).is_empty(), "Shift+P: no");
    let f = field(&mut t, w, 10.0);
    t.set_key_focus(Some(f));
    assert!(
        !key(&mut t, false, false).contains(&Notify::Activated(play)),
        "typing"
    );
    assert_eq!(key(&mut t, true, false), pressed, "Alt+P past the focus");
    let nav = t.add(
        w,
        FrameSpec::new(Rect::new(10.0, 100.0, 50.0, 20.0), Box::new(Navigation)),
    );
    t.set_key_focus(Some(nav));
    assert_eq!(
        key(&mut t, false, false),
        pressed,
        "a navigation focus passes it on"
    );
    t.set_enabled(play, false);
    assert!(key(&mut t, true, false).is_empty(), "disabled");
}

/// A right or middle press goes through a window and its children to the game
/// view: a look, the window not raised, an open popup closed. A frame that
/// uses the button keeps it, also inside such a window; a left press and a
/// press outside a modal window stay the UI's.
///
/// Fails when the default of `Control::takes_other_buttons` is `true`.
#[test]
fn a_right_press_goes_through_an_ordinary_window() {
    for which in [MouseButton::Secondary, MouseButton::Middle] {
        let (mut t, w, owner, popup) = with_popup();
        let later = window(&mut t, Rect::new(600.0, 100.0, 300.0, 300.0));
        for at in [[380.0, 380.0], [120.0, 150.0], [150.0, 250.0]] {
            assert!(!t.wants_press(at, which), "{which:?} {at:?}");
            assert!(t.wants_press(at, MouseButton::Primary), "{at:?}");
        }
        assert_eq!(t.popup_of(owner), Some(popup));
        press_at(&mut t, [380.0, 380.0], which, true);
        assert_eq!(t.world_held(), 1 << which.index());
        assert!(t.look_point().is_some() && !t.has_capture());
        assert_eq!(t.popup_of(owner), None, "the popup closes");
        assert_eq!(t.children(ROOT).last(), Some(&later), "not raised");
        press_at(&mut t, [500.0, 500.0], which, false);
        assert_eq!((t.world_held(), t.look_point()), (0, None));

        let user = recorder(&mut t, w, Rect::new(10.0, 200.0, 50.0, 50.0));
        assert!(t.wants_press([120.0, 310.0], which));
        press_at(&mut t, [120.0, 310.0], which, true);
        assert_eq!(rec_log(&mut t, user).len(), 1);
        assert_eq!((t.world_held(), t.look_point()), (0, None));
    }
    let (mut t, ..) = with_popup();
    let mut spec = FrameSpec::new(Rect::new(600.0, 500.0, 100.0, 100.0), probe(9));
    spec.modal = true;
    t.add(ROOT, spec);
    assert!(t.wants_press([380.0, 380.0], MouseButton::Secondary));
}

/// The frames that act on a right or middle press keep it.
///
/// Fails when any one's `takes_other_buttons` is left at the default.
#[test]
fn the_frames_that_use_the_right_button_keep_it() {
    use crate::game::ui_art::RichText;
    use crate::game::widgets::{drop_list::DropList, list_box::ListBox, tab_strip::TabStrip};
    let bar: DropList = DropList::new(vec![RichText::plain("a")], TextSource::None, 0);
    let frames: [Box<dyn Control>; 7] = [
        Box::new(crate::game::world_map::WorldMapFrame::map_window()),
        Box::new(crate::game::bug_report::mark::MarkOverlay::new(
            TextureRef(1),
            [8, 8],
        )),
        Box::new(crate::game::main_window::MainIcon::new(
            eden_client::eden_text::EdenText::DayNightWindowOwnSky,
            false,
        )),
        Box::new(crate::game::playbook_editor::canvas::MapCanvas::new(0)),
        Box::new(TabStrip::new()),
        Box::new(ListBox::new(Vec::new())),
        Box::new(bar.popup(ROOT)),
    ];
    for f in frames {
        assert!(f.takes_other_buttons(), "{}", f.kind());
    }
}
