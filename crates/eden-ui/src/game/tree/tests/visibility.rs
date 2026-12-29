//! The tree's visibility tests: disabled frames, the credential gate, the UI toggles.

use super::*;

#[test]
fn disabled_frames_block_but_get_nothing() {
    let mut t = tree();
    let w = t.add(
        ROOT,
        FrameSpec::new(Rect::new(0.0, 0.0, 300.0, 300.0), probe(1)),
    );
    let b = t.add(
        w,
        FrameSpec::new(Rect::new(10.0, 10.0, 100.0, 24.0), probe(2)),
    );
    t.set_enabled(b, false);
    mv(&mut t, [20.0, 20.0]);
    assert_eq!(down(&mut t, [20.0, 20.0]), []);
    up(&mut t, [20.0, 20.0]);
    assert_eq!(log(&mut t, b), []);
    assert!(
        log(&mut t, w).is_empty(),
        "the pointer does not fall through to the parent"
    );
    t.set_enabled(b, true);
    t.set_enabled(w, false);
    mv(&mut t, [21.0, 20.0]);
    assert!(
        log(&mut t, b).is_empty(),
        "a disabled ancestor disables the child"
    );
}

#[test]
fn a_mouse_disabled_frame_is_skipped_by_the_wheel_press_and_hover() {
    let mut t = tree();
    let view = recorder(&mut t, ROOT, Rect::new(10.0, 10.0, 300.0, 300.0));
    let row = recorder(&mut t, view, Rect::new(0.0, 0.0, 300.0, 20.0));
    let link = recorder(&mut t, row, Rect::new(200.0, 0.0, 50.0, 20.0));
    rec(&mut t, view).takes_wheel = true;
    assert!(t.mouse_enabled(row), "on by default");
    t.set_mouse_enabled(row, false);
    t.input(GameInput::Wheel {
        pos: [30.0, 15.0],
        delta: -1.0,
    });
    assert_eq!(
        rec_log(&mut t, view),
        vec!["wheel -1"],
        "the wheel reaches the view"
    );
    assert_eq!(rec_log(&mut t, row), <[std::string::String; 0]>::default());
    mv(&mut t, [30.0, 15.0]);
    assert_eq!(t.hovered(), Some(view));
    down(&mut t, [30.0, 15.0]);
    up(&mut t, [30.0, 15.0]);
    assert!(rec_log(&mut t, view).contains(&"press".to_string()));
    assert_eq!(rec_log(&mut t, row), <[std::string::String; 0]>::default());
    // Its children stay hittable.
    mv(&mut t, [220.0, 15.0]);
    assert_eq!(t.hovered(), Some(link));
    t.set_mouse_enabled(row, true);
    mv(&mut t, [30.0, 15.0]);
    assert_eq!(t.hovered(), Some(row));
}

/// As [`Probe`], drawing texture 1 enabled and 2 disabled; focusable, and
/// Space activates it.
#[derive(Debug, Default)]
struct EnableArt(Probe);

impl Control for EnableArt {
    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let tex = if view.enabled { 1 } else { 2 };
        Probe {
            log: Vec::new(),
            tex,
        }
        .draw(view, out, res);
    }
    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        self.0.event(view, ev)
    }
    fn focusable(&self) -> bool {
        true
    }
    fn key(&mut self, view: &FrameView<'_>, ev: KeyEvent) -> KeyOutcome {
        if ev.key == UiKey::Space && ev.pressed {
            KeyOutcome::Consumed(Some(Notify::Activated(view.id)))
        } else {
            KeyOutcome::Ignored
        }
    }
}

#[test]
fn a_closed_credential_gate_only_draws_skips_enter_and_drops_activation() {
    let mut t = tree();
    let w = t.add(
        ROOT,
        FrameSpec::new(Rect::new(0.0, 0.0, 400.0, 300.0), probe(1)),
    );
    let edit = field(&mut t, w, 10.0);
    let b = t.add(
        w,
        FrameSpec::new(
            Rect::new(200.0, 250.0, 80.0, 24.0),
            Box::<EnableArt>::default(),
        ),
    );
    t.set_default_button(w, Some(b));
    click(&mut t, [20.0, 50.0]);
    assert_eq!(t.key_focus(), Some(edit));
    let _ = field_log(&mut t, edit);
    let mut res = crate::game::test_support::resources();
    let drawn =
        |t: &mut Tree, res: &mut Resources| t.frame(res).draws.last().map(|d| d.mesh.texture_id);
    let events = |t: &mut Tree| {
        t.control_mut::<EnableArt>(b)
            .map_or_default(|c| std::mem::take(&mut c.0.log))
            .into_iter()
            .filter(|e| !matches!(e, FrameEvent::Drag(_)))
            .collect::<Vec<_>>()
    };
    for open in [false, true] {
        t.set_credential_gate(b, open);
        assert_eq!(
            drawn(&mut t, &mut res),
            Some(TextureRef(if open { 1 } else { 2 }).texture_id()),
            "open {open}: drawn by the gate"
        );
        // The pointer path is ungated: the same events either way.
        mv(&mut t, [210.0, 260.0]);
        assert_eq!(down(&mut t, [210.0, 260.0]), []);
        let activated = up(&mut t, [210.0, 260.0]);
        assert_eq!(activated.is_empty(), !open, "open {open}: activation");
        assert_eq!(
            events(&mut t),
            vec![
                FrameEvent::Enter,
                FrameEvent::Press([10.0, 10.0]),
                FrameEvent::Release { inside: true }
            ],
            "open {open}"
        );
        mv(&mut t, [20.0, 50.0]);
        let _ = events(&mut t);
        // Closed, Enter falls through to the focused edit.
        t.set_key_focus(Some(edit));
        let r = press_key(&mut t, UiKey::Enter, false);
        assert!(r.consumed);
        assert_eq!(r.notifies.is_empty(), !open, "open {open}: Enter");
        let _ = release(&mut t, UiKey::Enter);
        let took = field_log(&mut t, edit).contains(&"enter".to_owned());
        assert_eq!(took, !open, "open {open}: the edit took Enter");
        // Its own key activation (Space while focused) is dropped too.
        t.set_key_focus(Some(b));
        let r = press_key(&mut t, UiKey::Space, false);
        assert!(r.consumed);
        assert_eq!(r.notifies.is_empty(), !open, "open {open}: Space");
        let _ = release(&mut t, UiKey::Space);
    }
    // No dump carries the bit.
    t.set_credential_gate(b, false);
    let closed = format!("{t:?}");
    t.set_credential_gate(b, true);
    assert_eq!(format!("{t:?}"), closed);
    assert!(closed.contains("CredentialGate(..)"));
    assert!(t.is_credential_gated(b) && !t.is_credential_gated(w));
}

/// Counts [`InputActivity`] messages.
#[derive(Debug, Default)]
struct Activity(Vec<bool>);

impl Control for Activity {
    fn draw(&self, _: &FrameView<'_>, _: &mut DrawList, _: &mut Resources) {}
    fn message(&mut self, _: &FrameView<'_>, msg: &dyn Any) -> Option<Notify> {
        msg.downcast_ref::<InputActivity>()?;
        self.0.push(true);
        None
    }
}

#[test]
fn hiding_the_ui_leaves_non_ui_frames_and_input_activity_shows_it_again() {
    let mut t = tree();
    let screen = t.add(
        ROOT,
        FrameSpec::new(Rect::new(0.0, 0.0, 1600.0, 900.0), probe(1)),
    );
    let scene = t.add(
        screen,
        FrameSpec::new(Rect::new(0.0, 0.0, 1600.0, 900.0), probe(2)),
    );
    t.set_ui(scene, false);
    let edit = field(&mut t, screen, 10.0);
    let hider = t.add(
        screen,
        FrameSpec::new(
            Rect::new(500.0, 500.0, 10.0, 10.0),
            Box::<Activity>::default(),
        ),
    );
    assert!(t.subscribe::<InputActivity>(hider));
    t.set_key_focus(Some(edit));
    assert!(t.is_ui(screen) && !t.is_ui(scene) && t.ui_shown());
    let mut res = crate::game::test_support::resources();
    let textures = |t: &mut Tree, res: &mut Resources| {
        let f = t.frame(res);
        let tex: Vec<_> = f.draws.iter().map(|d| d.mesh.texture_id).collect();
        (tex, f.cursor)
    };
    let heard = |t: &mut Tree| {
        t.control_mut::<Activity>(hider)
            .map_or_default(|a| std::mem::take(&mut a.0).len())
    };
    mv(&mut t, [20.0, 50.0]);
    assert_eq!(heard(&mut t), 1, "a move to a new position");
    mv(&mut t, [20.0, 50.0]);
    assert_eq!(heard(&mut t), 0, "the same position is no move");
    t.set_ui_shown(false);
    let (tex, cursor) = textures(&mut t, &mut res);
    assert_eq!(
        tex,
        vec![TextureRef(2).texture_id()],
        "only the scene draws"
    );
    assert_eq!(cursor, CursorKind::Hidden);
    assert_eq!(
        t.hit([20.0, 50.0]).map(|h| h.0),
        Some(scene),
        "UI frames are not hit"
    );
    assert_eq!(t.key_focus(), None, "a hidden edit takes no key");
    // Releases and the wheel are no activity; the UI stays hidden.
    for ev in [
        GameInput::PointerButton {
            pos: [20.0, 50.0],
            primary: true,
            pressed: false,
        },
        GameInput::Wheel {
            pos: [20.0, 50.0],
            delta: 1.0,
        },
        GameInput::PointerLeft,
    ] {
        let _ = t.input(ev);
        assert!(!t.ui_shown(), "{ev:?}");
    }
    let release = KeyEvent {
        key: UiKey::Left,
        pressed: false,
        mods: Modifiers::default(),
        repeat: false,
    };
    let _ = t.key(release);
    assert!(!t.ui_shown() && heard(&mut t) == 0, "a key release");
    // A key press: shown again before dispatch, so the edit takes it.
    let _ = field_log(&mut t, edit);
    let r = press_key(&mut t, UiKey::Left, false);
    assert!(t.ui_shown() && r.consumed);
    assert_eq!(heard(&mut t), 1);
    assert_eq!(field_log(&mut t, edit), vec!["left".to_owned()]);
    let (tex, cursor) = textures(&mut t, &mut res);
    assert_eq!(tex.len(), 2, "the screen and the scene draw again");
    assert_ne!(cursor, CursorKind::Hidden);
    // Any button press, and a move, restore it too.
    for ev in [
        GameInput::Button {
            pos: [700.0, 700.0],
            button: MouseButton::Middle,
            pressed: true,
        },
        GameInput::PointerMoved([30.0, 50.0]),
    ] {
        t.set_ui_shown(false);
        let _ = t.input(ev);
        assert!(t.ui_shown(), "{ev:?}");
        assert_eq!(heard(&mut t), 1, "{ev:?}");
    }
}

/// **a cinematic's control hide takes every top-level UI frame
/// and its subtree but the cinematic's own**: a window and its button neither
/// draw nor hit-test, the cinematic's layer (not a control) and its child draw
/// on, a window hidden before stays hidden after, and clearing it shows the
/// rest as they were. Fails without the rule (the window still draws) or with
/// it applied per frame only (the button still draws).
#[test]
fn the_cinematic_hides_the_game_controls_and_keeps_its_own_frames() {
    let mut t = tree();
    let window = t.add(
        ROOT,
        FrameSpec::new(Rect::new(0.0, 0.0, 400.0, 300.0), probe(1)),
    );
    let button = t.add(
        window,
        FrameSpec::new(Rect::new(20.0, 40.0, 100.0, 30.0), probe(2)),
    );
    let closed = t.add(
        ROOT,
        FrameSpec::new(Rect::new(500.0, 0.0, 100.0, 100.0), probe(3)),
    );
    t.set_visible(closed, false);
    let layer = t.add(
        ROOT,
        FrameSpec::new(Rect::new(0.0, 600.0, 800.0, 100.0), probe(4)),
    );
    let subtitle = t.add(
        layer,
        FrameSpec::new(Rect::new(10.0, 10.0, 200.0, 20.0), probe(5)),
    );
    t.set_not_a_control(layer);
    let mut res = crate::game::test_support::resources();
    let drawn = |t: &mut Tree, res: &mut Resources| {
        let f = t.frame(res);
        let mut tex: Vec<_> = f.draws.iter().map(|d| d.mesh.texture_id).collect();
        tex.sort_unstable();
        tex.dedup();
        tex
    };
    let ids = |k: &[u64]| {
        let mut v: Vec<_> = k.iter().map(|&k| TextureRef(k).texture_id()).collect();
        v.sort_unstable();
        v
    };
    assert_eq!(drawn(&mut t, &mut res), ids(&[1, 2, 4, 5]));
    t.set_controls_hidden(true);
    assert!(t.controls_hidden());
    assert_eq!(drawn(&mut t, &mut res), ids(&[4, 5]), "the cinematic's own");
    assert!(!t.shown(window) && !t.shown(button) && t.shown(subtitle));
    assert_eq!(
        t.hit([30.0, 50.0]).map(|h| h.0),
        Some(ROOT),
        "the game view, not the hidden button"
    );
    t.set_controls_hidden(false);
    assert_eq!(drawn(&mut t, &mut res), ids(&[1, 2, 4, 5]), "as they were");
    assert!(!t.shown(closed), "a window hidden before stays hidden");
}

/// **a detached view's keep-list hides every named
/// top-level window but the kept ones**: the kept window and its child
/// draw, another named window and its child do not, a frame with no name
/// (a popup) and a non-control stay, and `None` shows all again.
#[test]
fn a_kept_list_hides_the_other_named_windows() {
    let mut t = tree();
    let add = |t: &mut Tree, parent, key, name: Option<&'static str>| {
        let id = t.add(
            parent,
            FrameSpec::new(Rect::new(0.0, 0.0, 50.0, 50.0), probe(key)),
        );
        t.set_identity(id, None, name);
        id
    };
    let chat = add(&mut t, ROOT, 1, Some("Chat"));
    let line = add(&mut t, chat, 2, Some("Line"));
    let bar = add(&mut t, ROOT, 3, Some("Skillbar"));
    let slot = add(&mut t, bar, 4, None);
    let popup = add(&mut t, ROOT, 5, None);
    let label = add(&mut t, ROOT, 6, Some("GameLabel"));
    t.set_not_a_control(label);
    t.set_hud_kept(Some(&["Chat"]));
    assert!(t.shown(chat) && t.shown(line) && t.shown(popup) && t.shown(label));
    assert!(!t.shown(bar) && !t.shown(slot));
    t.set_hud_kept(None);
    assert!(t.shown(bar) && t.shown(slot));
}

/// Ctrl+Shift+H's hide: the scene draws on and takes
/// the pointer, the UI neither draws nor hit-tests, **the cursor stays**,
/// and input does not bring it back — only the toggle does. The login's
/// countdown hide and this one are independent.
///
/// Fails when `ui_visible` ignores `interface_hidden` (the screen still draws).
#[test]
fn the_interface_toggle_hides_ui_frames_keeps_the_cursor_and_survives_input() {
    let mut t = tree();
    let screen = t.add(
        ROOT,
        FrameSpec::new(Rect::new(0.0, 0.0, 1600.0, 900.0), probe(1)),
    );
    let scene = t.add(
        screen,
        FrameSpec::new(Rect::new(0.0, 0.0, 1600.0, 900.0), probe(2)),
    );
    t.set_ui(scene, false);
    let button = t.add(
        screen,
        FrameSpec::new(Rect::new(20.0, 40.0, 100.0, 30.0), probe(3)),
    );
    let mut res = crate::game::test_support::resources();
    let drawn = |t: &mut Tree, res: &mut Resources| {
        let f = t.frame(res);
        let tex: Vec<_> = f.draws.iter().map(|d| d.mesh.texture_id).collect();
        (tex, f.cursor)
    };
    assert_eq!(t.hit([30.0, 50.0]).map(|h| h.0), Some(button));
    t.set_interface_hidden(true);
    assert!(t.interface_hidden() && t.ui_shown());
    let (tex, cursor) = drawn(&mut t, &mut res);
    assert_eq!(tex, vec![TextureRef(2).texture_id()], "only the scene");
    assert_ne!(cursor, CursorKind::Hidden, "the cursor stays");
    assert_eq!(t.hit([30.0, 50.0]).map(|h| h.0), Some(scene));
    for ev in [
        GameInput::PointerMoved([31.0, 50.0]),
        GameInput::Button {
            pos: [30.0, 50.0],
            button: MouseButton::Primary,
            pressed: true,
        },
    ] {
        let _ = t.input(ev);
        assert!(t.interface_hidden(), "{ev:?}");
    }
    let _ = press_key(&mut t, UiKey::Left, false);
    assert!(t.interface_hidden(), "a key press");
    // The countdown's hide and show leave the toggle's alone.
    t.set_ui_shown(false);
    t.set_ui_shown(true);
    assert_eq!(drawn(&mut t, &mut res).0.len(), 1, "still hidden");
    t.set_interface_hidden(false);
    assert_eq!(drawn(&mut t, &mut res).0.len(), 3, "screen, scene, button");
    assert_eq!(t.hit([30.0, 50.0]).map(|h| h.0), Some(button));
}

/// The fade pass visits the frames that fade, not every frame ever made:
/// 300 short-lived frames made and removed, then one fade, visit one slot
/// a tick; the fade still runs, ends, and removes its frame
/// ([`FADE_DESTROY`]). Fails if the pass walks the whole arena.
#[test]
fn the_fade_pass_visits_only_running_fades() {
    let mut t = tree();
    for _ in 0..300 {
        let f = t.add(
            ROOT,
            FrameSpec::new(Rect::new(0.0, 0.0, 10.0, 10.0), probe(1)),
        );
        t.remove(f);
    }
    let w = t.add(
        ROOT,
        FrameSpec::new(Rect::new(0.0, 0.0, 10.0, 10.0), probe(1)),
    );
    assert_eq!(t.next_tick(), None, "nothing fades");
    t.fade(w, 1.0, 0.0, 1.0, FADE_DESTROY);
    assert_eq!(t.next_tick(), Some(0.0), "a fade ticks every frame");
    let before = super::super::fade::FADE_VISITS.get();
    let _ = t.advance(0.5);
    assert_eq!(
        super::super::fade::FADE_VISITS.get() - before,
        1,
        "one slot"
    );
    assert!((t.opacity(w) - 0.5).abs() < 1e-6, "half way");
    let _ = t.advance(0.6);
    assert!(t.node(w).is_none(), "the ended fade removed its frame");
    assert_eq!(t.next_tick(), None, "no fade left");
}

/// A removed frame's slot is reused, and its old id names nothing: 200
/// open / close cycles of a window with a child and a popup keep the arena
/// at its size after the first; a stale id held across reuse finds no
/// frame (not the new one), and removing through it removes nothing.
/// Fails if slots are never freed (the arena grows each cycle) or a
/// reused slot answers to its old id.
#[test]
fn removed_slots_are_reused_and_stale_ids_name_nothing() {
    let mut t = tree();
    let cycle = |t: &mut Tree| {
        let w = t.add(
            ROOT,
            FrameSpec::new(Rect::new(0.0, 0.0, 100.0, 100.0), probe(1)),
        );
        let c = t.add(
            w,
            FrameSpec::new(Rect::new(10.0, 10.0, 20.0, 20.0), probe(2)),
        );
        let p = t.open_popup(c, [40.0, 40.0], probe(3));
        t.remove(w);
        (w, c, p)
    };
    let (w0, c0, _) = cycle(&mut t);
    let size = t.nodes.len();
    for _ in 0..200 {
        let _ = cycle(&mut t);
    }
    assert_eq!(t.nodes.len(), size, "the arena stays its size");
    let fresh = t.add(
        ROOT,
        FrameSpec::new(Rect::new(5.0, 5.0, 50.0, 50.0), probe(4)),
    );
    assert!(
        t.rect(w0).is_none() && t.rect(c0).is_none(),
        "stale ids name nothing"
    );
    assert_ne!(fresh, w0);
    t.remove(w0);
    t.remove(c0);
    assert_eq!(
        t.rect(fresh),
        Some(Rect::new(5.0, 5.0, 50.0, 50.0)),
        "the new frame stays"
    );
}

/// The clock does not visit what is under a hidden frame, and ticks it again
/// once shown.
///
/// Fails when `advance` walks `paint_order` (the hidden subtree is visited).
#[test]
fn the_clock_passes_over_a_hidden_subtree() {
    let mut t = tree();
    let page = t.add(
        ROOT,
        FrameSpec::new(Rect::new(0.0, 0.0, 100.0, 100.0), probe(1)),
    );
    for _ in 0..3 {
        t.add(
            page,
            FrameSpec::new(Rect::new(0.0, 0.0, 10.0, 10.0), probe(1)),
        );
    }
    let visits = |t: &mut Tree| {
        let before = super::super::CLOCK_VISITS.get();
        let _ = t.advance(0.01);
        super::super::CLOCK_VISITS.get() - before
    };
    assert_eq!(visits(&mut t), 5, "the root, the page and its three");
    t.set_visible(page, false);
    assert_eq!(visits(&mut t), 1, "the root alone");
    t.set_visible(page, true);
    assert_eq!(visits(&mut t), 5);
}
