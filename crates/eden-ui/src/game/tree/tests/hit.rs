//! The tree's hit tests: the topmost frame, clips, layers, the cursor target, modals.

use super::*;

#[test]
fn hit_takes_topmost_and_clips_children_to_parent() {
    let mut t = tree();
    let a = t.add(
        ROOT,
        FrameSpec::new(Rect::new(0.0, 0.0, 100.0, 100.0), probe(1)),
    );
    let b = t.add(
        ROOT,
        FrameSpec::new(Rect::new(50.0, 50.0, 100.0, 100.0), probe(2)),
    );
    let c = t.add(
        a,
        FrameSpec::new(Rect::new(80.0, 10.0, 100.0, 20.0), probe(3)),
    );
    assert_eq!(
        t.hit([60.0, 60.0]).map(|h| h.0),
        Some(b),
        "later sibling on top"
    );
    assert_eq!(
        t.hit([90.0, 20.0]).map(|h| h.0),
        Some(c),
        "child over parent"
    );
    // Every shown frame is searched, each clipped by its parent's client clip,
    // which a plain parent does not narrow.
    assert_eq!(
        t.hit([120.0, 20.0]).map(|h| h.0),
        Some(c),
        "a child outside a plain parent is still hit"
    );
    t.set_visible(b, false);
    assert_eq!(t.hit([60.0, 60.0]).map(|h| h.0), Some(a));
    assert_eq!(t.hit([-1.0, 5.0]), None, "off the root");
}

#[test]
fn cursor_target_follows_the_hit_and_then_the_capture() {
    let mut t = tree();
    let w = window(&mut t, Rect::new(100.0, 100.0, 400.0, 280.0));
    let b = t.add(
        w,
        FrameSpec::new(Rect::new(10.0, 100.0, 100.0, 24.0), probe(1)),
    );
    let hand = CursorKind::Art {
        file_id: 7,
        hotspot: [1, 2],
    };
    t.set_cursor(b, Some(hand));
    assert_eq!(t.cursor_target(), CursorTarget::Outside, "no pointer yet");
    mv(&mut t, [5.0, 5.0]);
    assert_eq!(
        t.cursor_target(),
        CursorTarget::Outside,
        "the root is outside"
    );
    mv(&mut t, [200.0, 110.0]);
    assert_eq!(t.cursor_target(), CursorTarget::Caption);
    mv(&mut t, [498.0, 378.0]);
    assert_eq!(t.cursor_target(), CursorTarget::Grip { x: 1, y: 1 });
    mv(&mut t, [300.0, 300.0]);
    assert_eq!(t.cursor_target(), CursorTarget::Client { own: None });
    mv(&mut t, [120.0, 210.0]);
    assert_eq!(t.cursor_target(), CursorTarget::Client { own: Some(hand) });
    // Held: the captured frame keeps the cursor wherever the pointer goes.
    down(&mut t, [120.0, 210.0]);
    mv(&mut t, [700.0, 700.0]);
    assert_eq!(t.cursor_target(), CursorTarget::Client { own: Some(hand) });
    up(&mut t, [700.0, 700.0]);
    assert_eq!(t.cursor_target(), CursorTarget::Outside);
    // A grip drag keeps the grip cursor off the window, and frame() reports it.
    down(&mut t, [498.0, 378.0]);
    mv(&mut t, [900.0, 800.0]);
    assert_eq!(t.cursor_target(), CursorTarget::Grip { x: 1, y: 1 });
    let mut res = crate::game::test_support::resources();
    assert_eq!(
        t.frame(&mut res).cursor,
        cursor::select(CursorTarget::Grip { x: 1, y: 1 })
    );
    up(&mut t, [900.0, 800.0]);
    t.set_cursor(b, None);
    mv(&mut t, [120.0, 210.0]);
    assert_eq!(
        t.cursor_target(),
        CursorTarget::Client { own: None },
        "the default cursor"
    );
    input_left(&mut t);
    assert_eq!(t.cursor_target(), CursorTarget::Outside);
}

fn input_left(t: &mut Tree) {
    t.input(GameInput::PointerLeft);
}

#[test]
fn child_offset_and_clip_move_hit_and_paint() {
    let mut t = tree();
    let view = recorder(&mut t, ROOT, Rect::new(100.0, 100.0, 200.0, 200.0));
    let row = recorder(&mut t, view, Rect::new(0.0, 60.0, 200.0, 30.0));
    {
        let v = rec(&mut t, view);
        v.offset = [0.0, -50.0];
        v.clip_inset = 20.0;
        v.view = true;
    }
    // Scrolled up by 50: the row sits at 110..140, clipped at 120.
    assert_eq!(t.abs_rect(row), Some(Rect::new(100.0, 110.0, 200.0, 30.0)));
    assert_eq!(
        t.hit([150.0, 115.0]).map(|h| h.0),
        Some(view),
        "clipped away"
    );
    assert_eq!(t.hit([150.0, 125.0]).map(|h| h.0), Some(row));
    assert_eq!(
        t.hit([150.0, 145.0]).map(|h| h.0),
        Some(view),
        "the old place is empty"
    );
    let mut res = crate::game::test_support::resources();
    let f = t.frame(&mut res);
    let draws: Vec<_> = f
        .draws
        .iter()
        .filter(|d| d.mesh.texture_id == TextureRef(9).texture_id())
        .collect();
    assert_eq!(draws.len(), 2);
    assert_eq!(
        draws[1].clip,
        t.scale.to_device(Rect::new(100.0, 120.0, 200.0, 160.0))
    );
    // Device positions carry the D3D9 centre bias.
    assert_eq!(
        draws[1].mesh.vertices[0].pos.y,
        110.0 + super::super::super::scale::PIXEL_CENTRE_BIAS
    );
    // Events follow it too: a press is row-local.
    down(&mut t, [150.0, 125.0]);
    assert_eq!(
        rec_log(&mut t, row),
        vec![
            "press",
            "Primary down at [50.0, 15.0] inside true double false"
        ]
    );
}

#[test]
#[allow(clippy::many_single_char_names)] // siblings a..e
fn siblings_paint_and_hit_by_layer_then_creation_order() {
    let mut t = tree();
    let parent = t.add(
        ROOT,
        FrameSpec::new(Rect::new(0.0, 0.0, 400.0, 400.0), probe(9)),
    );
    let full = Rect::new(0.0, 0.0, 100.0, 100.0);
    let add = |t: &mut Tree, layer: i32| {
        let f = t.add(parent, FrameSpec::new(full, probe(1)));
        t.set_layer(f, layer);
        f
    };
    let a = add(&mut t, 0);
    let b = add(&mut t, 2);
    let c = add(&mut t, 1);
    let d = add(&mut t, 0);
    let e = add(&mut t, -1);
    assert_eq!(t.children(parent), &[e, a, d, c, b], "linked by layer");
    assert_eq!(t.layer(b), 2);
    let order = t.paint_order();
    let pos = |f: FrameId| order.iter().position(|o| *o == f);
    assert!(pos(e) < pos(a) && pos(d) < pos(c) && pos(c) < pos(b));
    assert_eq!(
        t.hit([50.0, 50.0]).map(|h| h.0),
        Some(b),
        "the top layer is hit"
    );
    // A layer change re-links it last among its new layer.
    t.set_layer(a, 2);
    assert_eq!(t.children(parent), &[e, d, c, b, a]);
    t.set_layer(a, 2);
    assert_eq!(t.children(parent), &[e, d, c, b, a], "no change, no move");
    assert_eq!(t.hit([50.0, 50.0]).map(|h| h.0), Some(a));
    // The root keeps layer 0.
    t.set_layer(ROOT, 5);
    assert_eq!(t.layer(ROOT), 0);
}

#[test]
fn a_raise_goes_to_the_top_of_its_own_layer() {
    let mut t = tree();
    let window = |t: &mut Tree, x: f32| {
        t.add(
            ROOT,
            FrameSpec::new(Rect::new(x, 0.0, 100.0, 100.0), probe(1)),
        )
    };
    let low = window(&mut t, 0.0);
    let high = window(&mut t, 400.0);
    t.set_layer(high, 1);
    let other = window(&mut t, 200.0);
    assert_eq!(t.children(ROOT), &[low, other, high]);
    click(&mut t, [10.0, 10.0]);
    assert_eq!(
        t.children(ROOT),
        &[other, low, high],
        "raised, still under the higher layer"
    );
    assert_eq!(t.focused_window(), Some(low));
    click(&mut t, [410.0, 10.0]);
    assert_eq!(t.children(ROOT), &[other, low, high]);
}

/// Records the `clips_self` and `own_clip` its views carry, drawn and in
/// events; a `{6, 4, 6, 4}` client border.
#[derive(Debug, Default)]
struct ClipBit {
    own: bool,
    drawn: std::cell::Cell<Option<bool>>,
    heard: Option<bool>,
    clips: std::cell::RefCell<Vec<Option<Rect>>>,
    clients: std::cell::RefCell<Vec<Rect>>,
}

impl Control for ClipBit {
    fn draw(&self, view: &FrameView<'_>, _: &mut DrawList, _: &mut Resources) {
        self.drawn.set(Some(view.clips_self));
        self.clips.borrow_mut().push(view.own_clip);
        self.clients.borrow_mut().push(view.client);
    }
    fn event(&mut self, view: &FrameView<'_>, _: FrameEvent) -> Option<Notify> {
        self.heard = Some(view.clips_self);
        self.clips.borrow_mut().push(view.own_clip);
        self.clients.borrow_mut().push(view.client);
        None
    }
    fn clips_self(&self) -> bool {
        self.own
    }
    fn client_border(&self) -> Option<[Unit; 4]> {
        Some([6.0, 4.0, 6.0, 4.0])
    }
}

#[test]
fn the_view_carries_the_frames_clip_to_self_bit() {
    let mut t = tree();
    let spec = |x, own| {
        FrameSpec::new(
            Rect::new(x, 0.0, 100.0, 100.0),
            Box::new(ClipBit {
                own,
                ..ClipBit::default()
            }),
        )
    };
    let plain = t.add(ROOT, spec(0.0, false));
    let clipping = t.add(ROOT, spec(200.0, true));
    let mut res = crate::game::test_support::resources();
    let _ = t.frame(&mut res);
    mv(&mut t, [10.0, 10.0]);
    mv(&mut t, [210.0, 10.0]);
    for (id, bit) in [(plain, false), (clipping, true)] {
        let c = t
            .control_mut::<ClipBit>(id)
            .map(|c| (c.drawn.get(), c.heard));
        assert_eq!(c, Some((Some(bit), Some(bit))), "{id:?}");
    }
    // The clipping frame's client rect: 200,0 100×100 less {6, 4, 6, 4}.
    let client = Rect::new(206.0, 4.0, 88.0, 92.0);
    for (id, own) in [(plain, None), (clipping, Some(client))] {
        let clips = t
            .control_mut::<ClipBit>(id)
            .map_or_default(|c| c.clips.borrow().clone());
        assert!(!clips.is_empty(), "{id:?}");
        assert!(clips.iter().all(|c| *c == own), "{id:?}: {clips:?}");
    }
    let default = FrameView::new(plain, Rect::new(0.0, 0.0, 1.0, 1.0), t.scale());
    assert!(
        !default.clips_self,
        "the client's default: the parent's clip"
    );
    assert_eq!(default.own_clip, None);
    assert_eq!(default.client, default.rect, "no inset: the rect");
    // Every view carries the client rect, clipping or not.
    for (id, x) in [(plain, 6.0), (clipping, 206.0)] {
        let clients = t
            .control_mut::<ClipBit>(id)
            .map_or_default(|c| c.clients.borrow().clone());
        let want = Rect::new(x, 4.0, 88.0, 92.0);
        assert!(
            !clients.is_empty() && clients.iter().all(|c| *c == want),
            "{id:?}"
        );
    }
}

/// The draw and hit clip: only a clipping frame narrows the viewport
/// its subtree draws and is hit under, to its CLIENT rect; a plain frame
/// between lets its children draw and be hit past it.
#[test]
fn only_a_clipping_frame_narrows_the_draw_clip() {
    let mut t = tree();
    let window = t.add(
        ROOT,
        FrameSpec::new(
            Rect::new(100.0, 100.0, 300.0, 200.0),
            Box::new(ClipBit {
                own: true,
                ..ClipBit::default()
            }),
        ),
    );
    let panel = t.add(
        window,
        FrameSpec::new(Rect::new(10.0, 10.0, 50.0, 50.0), probe(1)),
    );
    let label = t.add(
        panel,
        FrameSpec::new(Rect::new(0.0, 0.0, 400.0, 20.0), probe(2)),
    );
    let mut res = crate::game::test_support::resources();
    let f = t.frame(&mut res);
    let clip_of = |tex: u64| {
        f.draws
            .iter()
            .find(|d| d.mesh.texture_id == TextureRef(tex).texture_id())
            .map(|d| d.clip)
    };
    // The window's client rect: 100,100 300×200 less {6, 4, 6, 4}.
    let client = t.scale.to_device(Rect::new(106.0, 104.0, 288.0, 192.0));
    assert_eq!(clip_of(1), Some(client), "the panel, under the window");
    assert_eq!(
        clip_of(2),
        Some(client),
        "the label is not cut at the panel, only at the window"
    );
    // Hits follow the same clip: the label is hit past the panel, up to
    // the window's client rect.
    let abs = t.abs_rect(label).unwrap_or_default();
    assert_eq!(t.hit([abs.x + 5.0, abs.y + 5.0]).map(|h| h.0), Some(label));
    assert_eq!(
        t.hit([abs.x + 100.0, abs.y + 5.0]).map(|h| h.0),
        Some(label),
        "past the panel: still the label"
    );
    assert_eq!(
        t.hit([396.0, abs.y + 5.0]).map(|h| h.0),
        Some(window),
        "past the window's client rect: the window"
    );
}

/// A shown modal frame that misses the point ends
/// the search with no frame — nothing beneath it is hit, and the game-UI layer
/// takes the pointer everywhere (no click reaches the world). A frame
/// above it still hits; a hidden or removed modal blocks nothing.
#[test]
fn a_modal_frame_blocks_the_pointer_beneath_it() {
    let mut t = tree();
    let (below, modal) = modal_over_window(&mut t);
    assert_eq!(t.modal(), Some(modal));
    assert_eq!(t.hit([20.0, 20.0]), None, "beneath the modal: nothing");
    assert_eq!(t.hit([520.0, 20.0]).map(|(f, _)| f), Some(modal));
    assert!(t.wants_pointer([1500.0, 800.0]), "outside every frame too");
    assert_eq!(down(&mut t, [20.0, 20.0]), []);
    assert!(
        log(&mut t, below).is_empty(),
        "the window beneath saw nothing"
    );
    let _ = up(&mut t, [20.0, 20.0]);

    let above = t.add(
        ROOT,
        FrameSpec::new(Rect::new(0.0, 0.0, 100.0, 100.0), probe(3)),
    );
    assert_eq!(t.hit([20.0, 20.0]).map(|(f, _)| f), Some(above), "above it");

    t.set_visible(modal, false);
    assert_eq!(t.modal(), None, "a hidden modal does not count");
    assert_eq!(t.hit([200.0, 200.0]).map(|(f, _)| f), Some(below));
    t.set_visible(modal, true);
    t.remove(modal);
    assert_eq!(t.modal(), None);
    assert_eq!(t.hit([200.0, 200.0]).map(|(f, _)| f), Some(below));
    assert!(!t.wants_pointer([1500.0, 800.0]));
}
