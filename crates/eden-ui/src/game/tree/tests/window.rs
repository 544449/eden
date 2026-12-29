//! The tree's window tests: caption drag, grips and resize, anchoring, content inset, collapse.

use super::*;
use crate::game::window_styles::WindowKind;

#[test]
fn caption_drag_threshold_is_checked_every_move() {
    let mut t = tree();
    let w = window(&mut t, Rect::new(100.0, 100.0, 400.0, 280.0));
    down(&mut t, [200.0, 110.0]);
    mv(&mut t, [204.0, 110.0]); // d² = 16: not > 16
    assert_eq!(t.rect(w), Some(Rect::new(100.0, 100.0, 400.0, 280.0)));
    mv(&mut t, [204.0, 111.0]); // d² = 17
    assert_eq!(
        t.rect(w),
        Some(Rect::new(104.0, 101.0, 400.0, 280.0)),
        "full delta, no snap"
    );
    mv(&mut t, [250.0, 110.0]);
    mv(&mut t, [201.0, 111.0]); // back inside the gate: nothing happens
    assert_eq!(t.rect(w), Some(Rect::new(150.0, 100.0, 400.0, 280.0)));
    assert_eq!(up(&mut t, [201.0, 111.0]), vec![Notify::Moved(w)]);
    assert!(t.placements().rows.contains_key(&KEY));
}

#[test]
fn caption_drag_keeps_the_window_in_view() {
    let mut t = tree();
    let w = window(&mut t, Rect::new(100.0, 100.0, 400.0, 280.0));
    down(&mut t, [200.0, 110.0]);
    mv(&mut t, [5000.0, -300.0]);
    // Cursor clamped to (1600, 0): the unclamped move would be (1400, −110),
    // off the right edge; `KEEP_WINDOWS_IN_VIEW` stops the window at the right
    // and top edges.
    assert_eq!(t.rect(w), Some(Rect::new(1200.0, 0.0, 400.0, 280.0)));
    up(&mut t, [5000.0, -300.0]);
}

#[test]
fn resize_raises_to_the_minimum_and_keeps_the_top_left() {
    let mut t = tree();
    let w = window(&mut t, Rect::new(100.0, 100.0, 400.0, 280.0));
    // The one grip, bottom-right.
    down(&mut t, [498.0, 378.0]);
    mv(&mut t, [100.0, 370.0]);
    assert_eq!(
        t.rect(w),
        Some(Rect::new(100.0, 100.0, 200.0, 272.0)),
        "width raised to min 200, top-left kept"
    );
    assert_eq!(up(&mut t, [100.0, 370.0]), vec![Notify::Resized(w)]);
}

#[test]
fn resize_floors_at_ten_before_the_minimum() {
    let r = resize(
        Rect::new(0.0, 0.0, 100.0, 100.0),
        [-500.0, 0.0],
        1,
        0,
        [0.0, 0.0],
    );
    assert_eq!(r.w, SIZE_FLOOR);
    let r = resize(
        Rect::new(0.0, 0.0, 100.0, 100.0),
        [0.0, 500.0],
        0,
        -1,
        [0.0, 30.0],
    );
    assert_eq!((r.y, r.h), (70.0, 30.0));
}

#[test]
fn press_raises_the_top_level_window() {
    let mut t = tree();
    let a = t.add(
        ROOT,
        FrameSpec::new(Rect::new(0.0, 0.0, 200.0, 200.0), probe(1)),
    );
    let a_child = t.add(
        a,
        FrameSpec::new(Rect::new(10.0, 10.0, 20.0, 20.0), probe(1)),
    );
    let b = t.add(
        ROOT,
        FrameSpec::new(Rect::new(100.0, 100.0, 200.0, 200.0), probe(2)),
    );
    assert_eq!(t.hit([150.0, 150.0]).map(|h| h.0), Some(b));
    down(&mut t, [15.0, 15.0]);
    up(&mut t, [15.0, 15.0]);
    assert_eq!(t.hit([150.0, 150.0]).map(|h| h.0), Some(a));
    let order = t.paint_order();
    assert_eq!(
        order,
        vec![ROOT, b, a, a_child],
        "parents before children, raised last"
    );
}

#[test]
fn scale_change_keeps_the_right_offset_in_units() {
    let mut t = tree();
    let w = window(&mut t, Rect::new(100.0, 100.0, 400.0, 280.0));
    // Drag so the window sits 20 units from the right edge of 1600.
    down(&mut t, [200.0, 110.0]);
    mv(&mut t, [1280.0, 110.0]);
    up(&mut t, [1280.0, 110.0]);
    assert_eq!(t.rect(w), Some(Rect::new(1180.0, 100.0, 400.0, 280.0)));
    // Larger: 1600 px / (16/12) = 1200 units wide.
    t.set_scale(scale(UiScaleLevel::Larger, [1600, 900]));
    let r = t.rect(w).unwrap_or_default();
    assert_eq!((r.x, r.w), (1200.0 - 20.0 - 400.0, 400.0));
}

/// A zero-width caption spans the frame. Catches a move-locked window's caption
/// still starting a move, or the lock not undoing.
#[test]
fn a_zero_width_caption_spans_the_frame_until_the_window_is_move_locked() {
    let mut t = tree();
    let w = t.add(
        ROOT,
        FrameSpec {
            rect: Rect::new(100.0, 100.0, 400.0, 280.0),
            control: probe(1),
            enabled: true,
            nonclient: Some(Nonclient::new(
                Rect::new(0.0, 0.0, 0.0, 20.0),
                WindowKind::Prompt,
                [0.0, 0.0],
            )),
            window: None,
            modal: false,
        },
    );
    assert_eq!(t.hit([450.0, 110.0]), Some((w, Element::Caption)));
    assert_eq!(t.hit([450.0, 130.0]), Some((w, Element::Client)));
    t.set_move_locked(w, true);
    assert_eq!(t.hit([450.0, 110.0]), Some((w, Element::Client)));
    t.set_move_locked(w, false);
    assert_eq!(t.hit([450.0, 110.0]), Some((w, Element::Caption)));
}

#[test]
fn anchored_children_follow_a_resize_and_the_min_size_stops_it() {
    use crate::game::layout::frame_flags::{BOTTOM, LEFT, RIGHT, TOP};
    let mut t = tree();
    let w = window(&mut t, Rect::new(100.0, 100.0, 400.0, 280.0)); // min 200 × 150
    let bar = t.add_anchored(
        w,
        FrameSpec::new(Rect::new(10.0, 40.0, 380.0, 20.0), probe(1)),
        LEFT | RIGHT | TOP,
    );
    let ok = t.add_anchored(
        w,
        FrameSpec::new(Rect::new(290.0, 240.0, 100.0, 24.0), probe(1)),
        RIGHT | BOTTOM,
    );
    let mid = t.add_anchored(
        w,
        FrameSpec::new(Rect::new(150.0, 120.0, 100.0, 20.0), probe(1)),
        0,
    );
    let fixed = t.add(
        w,
        FrameSpec::new(Rect::new(10.0, 240.0, 100.0, 24.0), probe(1)),
    );
    assert_eq!(
        t.rect(ok),
        Some(Rect::new(290.0, 240.0, 100.0, 24.0)),
        "placed where asked"
    );
    // Bottom-right grip, +100 × +50.
    down(&mut t, [498.0, 378.0]);
    mv(&mut t, [598.0, 428.0]);
    assert_eq!(t.rect(w).map(|r| (r.w, r.h)), Some((500.0, 330.0)));
    assert_eq!(
        t.rect(bar),
        Some(Rect::new(10.0, 40.0, 480.0, 20.0)),
        "stretch"
    );
    assert_eq!(
        t.rect(ok),
        Some(Rect::new(390.0, 290.0, 100.0, 24.0)),
        "right + bottom margins kept"
    );
    assert_eq!(
        t.rect(mid),
        Some(Rect::new(200.0, 145.0, 100.0, 20.0)),
        "centred"
    );
    assert_eq!(
        t.rect(fixed),
        Some(Rect::new(10.0, 240.0, 100.0, 24.0)),
        "the fixed path does not move"
    );
    // Far past the minimum: the window stops at 200 × 150 and the button stays inside.
    mv(&mut t, [0.0, 0.0]);
    up(&mut t, [0.0, 0.0]);
    assert_eq!(t.rect(w).map(|r| (r.w, r.h)), Some((200.0, 150.0)));
    let b = t.rect(ok).unwrap_or_default();
    assert_eq!(b, Rect::new(90.0, 110.0, 100.0, 24.0));
    assert!(b.right() <= 200.0 && b.bottom() <= 150.0);
}

#[test]
fn anchored_top_level_frame_follows_the_screen() {
    use crate::game::layout::frame_flags::{BOTTOM, RIGHT};
    let mut t = tree();
    let hud = t.add_anchored(
        ROOT,
        FrameSpec::new(Rect::new(1500.0, 850.0, 90.0, 40.0), probe(1)),
        RIGHT | BOTTOM,
    );
    // Larger: 1600 × 900 px is 1200 × 675 units.
    t.set_scale(scale(UiScaleLevel::Larger, [1600, 900]));
    let r = t.rect(hud).unwrap_or_default();
    assert!(
        (r.right() - (1200.0 - 10.0)).abs() < 1e-3 && (r.bottom() - (675.0 - 10.0)).abs() < 1e-3,
        "{r:?}"
    );
}

fn nc_window(t: &mut Tree, rect: Rect, resizable: [bool; 2]) -> FrameId {
    t.add(
        ROOT,
        FrameSpec {
            rect,
            control: probe(1),
            enabled: true,
            nonclient: Some(Nonclient::new(
                Rect::new(0.0, 0.0, 0.0, 20.0),
                WindowKind::Style(crate::game::widgets::window_frame::style::resizable(
                    resizable,
                )),
                [0.0, 0.0],
            )),
            window: None,
            modal: false,
        },
    )
}

#[test]
fn client_grip_is_one_bottom_right_box() {
    let mut t = tree();
    // Frame 100..500 × 100..380: the grip is x [472, 500), y (356, 380].
    let w = nc_window(&mut t, Rect::new(100.0, 100.0, 400.0, 280.0), [true, true]);
    let el = |t: &Tree, p| t.hit(p);
    assert_eq!(
        el(&t, [495.0, 375.0]),
        Some((w, Element::Grip { x: 1, y: 1 }))
    );
    assert_eq!(
        el(&t, [472.0, 357.0]),
        Some((w, Element::Grip { x: 1, y: 1 })),
        "the box's corner"
    );
    assert_eq!(
        el(&t, [471.0, 375.0]),
        Some((w, Element::Client)),
        "left of the box"
    );
    assert_eq!(
        el(&t, [495.0, 356.0]),
        Some((w, Element::Client)),
        "above the box"
    );
    assert_eq!(
        el(&t, [101.0, 250.0]),
        Some((w, Element::Client)),
        "no left edge grip"
    );
    assert_eq!(
        el(&t, [499.0, 250.0]),
        Some((w, Element::Client)),
        "no right edge grip"
    );
    assert_eq!(
        el(&t, [101.0, 379.0]),
        Some((w, Element::Client)),
        "no bottom-left grip"
    );
    assert_eq!(
        el(&t, [501.0, 375.0]),
        Some((ROOT, Element::Client)),
        "the skin overhang is not hittable"
    );
    assert_eq!(el(&t, [300.0, 383.0]), Some((ROOT, Element::Client)));
    assert_eq!(
        el(&t, [300.0, 95.0]),
        Some((ROOT, Element::Client)),
        "nor the title overhang"
    );
    assert_eq!(el(&t, [300.0, 110.0]), Some((w, Element::Caption)));
    let wide = nc_window(&mut t, Rect::new(600.0, 100.0, 200.0, 200.0), [true, false]);
    assert_eq!(
        el(&t, [795.0, 295.0]),
        Some((wide, Element::Grip { x: 1, y: 0 })),
        "width only: ↔"
    );
    let tall = nc_window(&mut t, Rect::new(900.0, 100.0, 200.0, 200.0), [false, true]);
    assert_eq!(
        el(&t, [1095.0, 295.0]),
        Some((tall, Element::Grip { x: 0, y: 1 })),
        "height only: ↕"
    );
    let fixed = nc_window(
        &mut t,
        Rect::new(1200.0, 100.0, 200.0, 200.0),
        [false, false],
    );
    assert_eq!(
        el(&t, [1395.0, 295.0]),
        Some((fixed, Element::Client)),
        "not resizable: no grip"
    );
}

#[test]
fn children_win_over_the_grip_and_the_caption() {
    let mut t = tree();
    let w = nc_window(&mut t, Rect::new(100.0, 100.0, 400.0, 280.0), [true, true]);
    let corner = t.add(
        w,
        FrameSpec::new(Rect::new(380.0, 250.0, 20.0, 30.0), probe(2)),
    );
    let title_btn = t.add(
        w,
        FrameSpec::new(Rect::new(376.0, 2.0, 16.0, 16.0), probe(3)),
    );
    assert_eq!(
        t.hit([495.0, 375.0]).map(|h| h.0),
        Some(corner),
        "a child over the corner wins"
    );
    assert_eq!(
        t.hit([485.0, 110.0]).map(|h| h.0),
        Some(title_btn),
        "a child in the caption band wins"
    );
    assert_eq!(
        t.hit([475.0, 375.0]),
        Some((w, Element::Grip { x: 1, y: 1 })),
        "the rest of the box is still the grip"
    );
}

#[test]
fn resize_mode_edges_adds_border_bands() {
    let mut t = tree();
    let w = nc_window(&mut t, Rect::new(100.0, 100.0, 400.0, 280.0), [true, true]);
    let client_rects = t.grip_rects(w);
    t.set_resize_mode(ResizeMode::Edges);
    let el = |t: &Tree, p| t.hit(p).map(|h| h.1);
    assert_eq!(
        el(&t, [106.5, 250.0]),
        Some(Element::Grip { x: -1, y: 0 }),
        "on the left line"
    );
    assert_eq!(
        el(&t, [98.0, 250.0]),
        Some(Element::Grip { x: -1, y: 0 }),
        "in the overhang"
    );
    assert_eq!(
        el(&t, [111.0, 250.0]),
        Some(Element::Client),
        "4.5 past the line"
    );
    assert_eq!(el(&t, [493.5, 250.0]), Some(Element::Grip { x: 1, y: 0 }));
    assert_eq!(el(&t, [300.0, 373.5]), Some(Element::Grip { x: 0, y: 1 }));
    assert_eq!(el(&t, [300.0, 99.5]), Some(Element::Grip { x: 0, y: -1 }));
    assert_eq!(
        el(&t, [300.0, 104.0]),
        Some(Element::Caption),
        "the caption is unchanged below the band"
    );
    assert_eq!(
        el(&t, [125.0, 372.0]),
        Some(Element::Grip { x: -1, y: 1 }),
        "corner reach 20"
    );
    assert_eq!(
        el(&t, [495.0, 375.0]),
        Some(Element::Grip { x: 1, y: 1 }),
        "the client box stays"
    );
    // Switching modes changes what F6 draws.
    assert_ne!(t.grip_rects(w), client_rects);
    assert!(t.grip_rects(w).len() > client_rects.len());
    // Children still win inside the frame.
    let kid = t.add(
        w,
        FrameSpec::new(Rect::new(4.0, 140.0, 20.0, 20.0), probe(2)),
    );
    assert_eq!(
        t.hit([106.5, 250.0]).map(|h| h.0),
        Some(kid),
        "a child over the band wins"
    );
    t.remove(kid);
    // An edge press on the border resizes that edge.
    down(&mut t, [106.5, 250.0]);
    mv(&mut t, [86.5, 250.0]);
    up(&mut t, [86.5, 250.0]);
    assert_eq!(t.rect(w).map(|r| (r.x, r.w)), Some((80.0, 420.0)));
    // It persists with the layout, and a width-only window gets no top/bottom bands.
    assert_eq!(t.placements().resize_mode, ResizeMode::Edges);
    let wide = nc_window(&mut t, Rect::new(600.0, 100.0, 200.0, 200.0), [true, false]);
    assert_eq!(
        el(&t, [601.0, 250.0]),
        Some(Element::Grip { x: -1, y: 0 }),
        "a width-only window keeps its side bands"
    );
    assert_ne!(
        t.hit([700.0, 99.5]).map(|h| h.0),
        Some(wide),
        "no top band above a width-only window"
    );
}

/// A frame with a minimum (the layout engine's native size stand-in).
#[derive(Debug)]
struct Sized([Unit; 2]);

impl Control for Sized {
    fn draw(&self, _: &FrameView<'_>, _: &mut DrawList, _: &mut Resources) {}
    fn min_size(&self) -> [Unit; 2] {
        self.0
    }
}

#[test]
fn a_code_layout_keeps_its_row_bottom_right_through_a_resize() {
    use crate::game::layout_engine::{LayoutH as H, LayoutV as V};
    let mut t = tree();
    let w = window(&mut t, Rect::new(100.0, 100.0, 400.0, 280.0));
    let ok = t.add(
        w,
        FrameSpec::new(
            Rect::new(0.0, 0.0, 10.0, 10.0),
            Box::new(Sized([80.0, 24.0])),
        ),
    );
    let cancel = t.add(
        w,
        FrameSpec::new(
            Rect::new(0.0, 0.0, 10.0, 10.0),
            Box::new(Sized([80.0, 24.0])),
        ),
    );
    t.set_identity(ok, Some(1), None);
    t.set_identity(cancel, Some(2), None);
    let mut bad = ControlLayout::new();
    bad.end();
    assert!(t.set_code_layout(w, Some(bad)).is_err());
    assert_eq!(
        t.rect(ok),
        Some(Rect::new(0.0, 0.0, 10.0, 10.0)),
        "nothing stored"
    );
    let mut l = ControlLayout::new();
    l.row(H::Right, V::Bottom, true);
    l.child(1, H::Left, V::Top, true);
    l.gap(5.0, H::Left, V::Top);
    l.child(2, H::Left, V::Top, true);
    l.end();
    assert!(t.set_code_layout(w, Some(l)).is_ok());
    let check = |t: &Tree| {
        let win = t.rect(w).unwrap_or_default();
        let first = t.rect(ok).unwrap_or_default();
        let last = t.rect(cancel).unwrap_or_default();
        assert_eq!([first.w, first.h, last.w, last.h], [80.0, 24.0, 80.0, 24.0]);
        assert!((last.right() - win.w).abs() < 1e-3, "{last:?} in {win:?}");
        assert!((last.bottom() - win.h).abs() < 1e-3, "{last:?} in {win:?}");
        assert!(
            (last.x - first.right() - 5.0).abs() < 1e-3,
            "{first:?} {last:?}"
        );
    };
    check(&t);
    // Resized (the row covers the grip, so not by a drag): it follows.
    t.set_rect(w, Rect::new(100.0, 100.0, 500.0, 360.0));
    check(&t);
    // And through a re-scale.
    t.set_scale(scale(UiScaleLevel::Large, [1600, 900]));
    check(&t);
    // Removing it leaves the children where they are.
    let before = t.rect(ok);
    assert!(t.set_code_layout(w, None).is_ok());
    assert_eq!(t.rect(ok), before);
}

#[test]
fn a_frame_minimum_holds_an_anchored_child_and_content_size_is_public() {
    use crate::game::layout::frame_flags::{LEFT, RIGHT, TOP};
    let mut t = tree();
    let w = window(&mut t, Rect::new(100.0, 100.0, 400.0, 280.0));
    t.set_content_inset(w, [10.0, 30.0, 10.0, 10.0]);
    assert_eq!(t.content_size(w), [380.0, 240.0]);
    let bar = t.add_anchored(
        w,
        FrameSpec::new(Rect::new(0.0, 0.0, 380.0, 20.0), probe(1)),
        LEFT | RIGHT | TOP,
    );
    t.set_min_size(bar, [300.0, 0.0]);
    t.set_rect(w, Rect::new(100.0, 100.0, 220.0, 280.0));
    assert_eq!(t.rect(bar).map(|r| r.w), Some(300.0), "held at its minimum");
    t.set_min_size(bar, [0.0, 0.0]);
    assert_eq!(
        t.rect(bar).map(|r| r.w),
        Some(200.0),
        "cleared: it stretches"
    );
}

/// The same rect sets lay every frame alike one by one (the whole tree
/// re-laid per set) and inside [`Tree::batch_layout`] (one relayout at its
/// end): anchored bars on a window and on an unanchored panel in it, a code
/// layout row, a nested batch, and a set on an anchored frame (the relayout
/// puts it back). Inside the batch the anchored bar keeps its old rect.
/// Catches a batch that lays nothing at its end, lays before the outermost
/// batch ends, or lays differently.
#[test]
fn rect_sets_in_a_batch_lay_every_frame_as_they_do_one_by_one() {
    use crate::game::layout::frame_flags::{BOTTOM, LEFT, RIGHT, TOP};
    use crate::game::layout_engine::{LayoutH as H, LayoutV as V};
    let build = |t: &mut Tree| {
        let w = window(t, Rect::new(100.0, 100.0, 400.0, 280.0));
        t.set_content_inset(w, [10.0, 30.0, 10.0, 10.0]);
        let bar = t.add_anchored(
            w,
            FrameSpec::new(Rect::new(0.0, 0.0, 380.0, 20.0), probe(1)),
            LEFT | RIGHT | TOP,
        );
        let panel = t.add(
            w,
            FrameSpec::new(Rect::new(0.0, 30.0, 200.0, 150.0), probe(2)),
        );
        let fill = t.add_anchored(
            panel,
            FrameSpec::new(Rect::new(5.0, 5.0, 190.0, 140.0), probe(3)),
            LEFT | RIGHT | TOP | BOTTOM,
        );
        let ok = t.add(
            w,
            FrameSpec::new(
                Rect::new(0.0, 0.0, 10.0, 10.0),
                Box::new(Sized([80.0, 24.0])),
            ),
        );
        t.set_identity(ok, Some(1), None);
        let mut l = ControlLayout::new();
        l.row(H::Right, V::Bottom, true);
        l.child(1, H::Left, V::Top, true);
        l.end();
        assert!(t.set_code_layout(w, Some(l)).is_ok());
        [w, bar, panel, fill, ok]
    };
    let sets = |t: &mut Tree, [w, bar, panel, fill, _]: [FrameId; 5]| {
        t.set_rect(w, Rect::new(120.0, 90.0, 500.0, 360.0));
        t.set_rect(panel, Rect::new(0.0, 40.0, 260.0, 180.0));
        t.set_rect(fill, Rect::new(1.0, 1.0, 2.0, 2.0));
        t.set_rect(bar, Rect::new(0.0, 0.0, 50.0, 50.0));
        t.set_rect(w, Rect::new(110.0, 95.0, 450.0, 330.0));
    };
    let rects = |t: &Tree, ids: [FrameId; 5]| ids.map(|id| t.abs_rect(id));
    let mut one = tree();
    let ids = build(&mut one);
    sets(&mut one, ids);
    let mut batched = tree();
    let ids_b = build(&mut batched);
    assert_eq!(ids, ids_b);
    batched.settle_layout();
    let passes = batched.layout_passes();
    batched.batch_layout(|t| {
        t.batch_layout(|t| sets(t, ids));
        // Read before any pass: resolved through the parents.
        assert_eq!(rects(t, ids), rects(&one, ids), "laid when read");
    });
    assert_eq!(batched.layout_passes(), passes, "no pass yet");
    batched.settle_layout();
    assert_eq!(
        batched.layout_passes(),
        passes + 1,
        "one pass for five sets"
    );
    assert_eq!(rects(&batched, ids), rects(&one, ids));
    assert_eq!(batched.rect(ids[1]).map(|r| r.w), Some(430.0), "stretched");
}

/// The layout is lazy: sets mark the tree, the first input / advance /
/// paint lays it once, and a read before then sees what the pass will
/// lay (an anchored child, a code-laid child, inside an inset). Catches a pass
/// per set, a read of the stale rect, or a change never laid.
#[test]
fn changes_lay_the_tree_once_at_the_next_input_or_frame() {
    use crate::game::layout::frame_flags::{LEFT, RIGHT, TOP};
    let mut t = tree();
    let w = window(&mut t, Rect::new(100.0, 100.0, 400.0, 280.0));
    t.set_content_inset(w, [10.0, 30.0, 10.0, 10.0]);
    let bar = t.add_anchored(
        w,
        FrameSpec::new(Rect::new(0.0, 0.0, 380.0, 20.0), probe(1)),
        LEFT | RIGHT | TOP,
    );
    let _ = t.advance(0.0);
    let passes = t.layout_passes();
    for k in 0..10_u8 {
        t.set_rect(w, Rect::new(100.0, 100.0, 400.0 + f32::from(k), 280.0));
    }
    assert_eq!(t.layout_passes(), passes, "marked, not laid");
    assert_eq!(t.rect(bar).map(|r| r.w), Some(389.0), "read as laid");
    let read = t.abs_rect(bar);
    let _ = t.advance(0.0);
    assert_eq!(t.layout_passes(), passes + 1, "one pass");
    assert_eq!(t.rect(bar).map(|r| r.w), Some(389.0));
    assert_eq!(t.abs_rect(bar), read, "the pass lays what was read");
    let _ = t.input(crate::game::GameInput::PointerMoved([1.0, 1.0]));
    assert_eq!(t.layout_passes(), passes + 1, "nothing changed since");
}

/// A skinned window stand-in with a client border.
#[derive(Debug)]
struct Bordered;

impl Control for Bordered {
    fn draw(&self, _: &FrameView<'_>, _: &mut DrawList, _: &mut Resources) {}
    fn client_border(&self) -> Option<[Unit; 4]> {
        Some([14.0, 30.0, 14.0, 16.0])
    }
}

#[test]
fn a_skinned_window_takes_its_client_border_as_its_content_inset() {
    let mut t = tree();
    let w = t.add(
        ROOT,
        FrameSpec::new(Rect::new(100.0, 100.0, 300.0, 200.0), Box::new(Bordered)),
    );
    assert_eq!(t.content_size(w), [300.0 - 28.0, 200.0 - 46.0]);
    assert_eq!(t.content_inset(w), [14.0, 30.0, 14.0, 16.0]);
    assert_eq!(t.content_inset(FrameId(9999)), [0.0; 4], "unknown frame");
    let top_left = t.add_anchored(
        w,
        FrameSpec::new(Rect::new(0.0, 0.0, 50.0, 20.0), probe(1)),
        layout::frame_flags::LEFT | layout::frame_flags::TOP,
    );
    assert_eq!(
        t.abs_rect(top_left),
        Some(Rect::new(114.0, 130.0, 50.0, 20.0)),
        "children lay out inside the border"
    );
    let plain = t.add(
        ROOT,
        FrameSpec::new(Rect::new(0.0, 0.0, 80.0, 40.0), probe(2)),
    );
    assert_eq!(t.content_size(plain), [80.0, 40.0], "no border, no inset");
    let popup = t.open_popup(plain, [100.0, 60.0], Box::new(Bordered));
    assert_eq!(
        popup.map(|p| t.content_size(p)),
        Some([100.0 - 28.0, 60.0 - 46.0])
    );
    t.set_content_inset(w, [0.0; 4]);
    assert_eq!(
        t.content_size(w),
        [300.0, 200.0],
        "an explicit inset overrides"
    );
}

/// As [`Probe`], claiming a 16² close box at `{w − 24, 2}` in its caption.
#[derive(Debug, Default)]
struct CloseBox(Probe);

impl Control for CloseBox {
    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        self.0.draw(view, out, res);
    }
    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        self.0.event(view, ev)
    }
    fn claims_point(&self, local: [Unit; 2], size: [Unit; 2]) -> bool {
        Rect::new(size[0] - 24.0, 2.0, 16.0, 16.0).hit(local)
    }
}

#[test]
fn a_claimed_caption_point_reaches_the_control_not_the_drag() {
    let mut t = tree();
    let rect = Rect::new(100.0, 100.0, 400.0, 280.0);
    let w = window_with(&mut t, rect, Box::<CloseBox>::default());
    let events = |t: &mut Tree| {
        t.control_mut::<CloseBox>(w)
            .map_or_default(|c| std::mem::take(&mut c.0.log))
            .into_iter()
            .filter(|e| !matches!(e, FrameEvent::Drag(_)))
            .collect::<Vec<_>>()
    };
    // The close box: 100 + 400 − 24 + 8 = 484, 100 + 2 + 8 = 110.
    let close = [484.0, 110.0];
    assert_eq!(t.hit(close), Some((w, Element::Client)));
    assert_eq!(t.hit([200.0, 110.0]), Some((w, Element::Caption)));
    mv(&mut t, close);
    let _ = events(&mut t);
    assert_eq!(down(&mut t, close), []);
    mv(&mut t, [300.0, 200.0]);
    assert_eq!(t.rect(w), Some(rect), "no caption drag from the close box");
    mv(&mut t, close);
    assert_eq!(up(&mut t, close), vec![Notify::Activated(w)]);
    assert_eq!(
        events(&mut t),
        vec![
            FrameEvent::Press([384.0, 10.0]),
            FrameEvent::Release { inside: true }
        ],
        "press, capture and release reach the control"
    );
    // The rest of the caption still drags.
    down(&mut t, [200.0, 110.0]);
    mv(&mut t, [260.0, 150.0]);
    assert_eq!(t.rect(w), Some(Rect::new(160.0, 140.0, 400.0, 280.0)));
    let _ = up(&mut t, [260.0, 150.0]);
}

/// A close-box window under a host's chrome that names only its window
/// ([`Control::window`]): no Escape point or close flag of its own.
#[derive(Debug)]
struct Wrapped(crate::game::widgets::window_frame::Window);

impl Control for Wrapped {
    fn window(&self) -> Option<&crate::game::widgets::window_frame::Window> {
        Some(&self.0)
    }
    fn claims_point(&self, local: [Unit; 2], size: [Unit; 2]) -> bool {
        self.0.claims_point(local, size)
    }
    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        self.0.draw(view, out, res);
    }
    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        self.0.event(view, ev)
    }
}

/// The tree owns the close: a window's close box and Escape each give one
/// [`Notify::CloseClicked`] and one [`Tree::take_closed`], bare or wrapped;
/// [`Tree::close`] (the close-UI key) is the same record.
///
/// Fails without `note_close` in `Tree::send` (the click's `take_closed` is
/// false) or without `Control::escape_point`'s default (the wrapped window
/// takes no Escape).
#[test]
fn the_tree_owns_close_box_escape_and_close() {
    use crate::game::widgets::window_frame::{Window, style};
    let closes =
        |n: &[Notify], w: FrameId| n.iter().filter(|&&n| n == Notify::CloseClicked(w)).count();
    for wrapped in [false, true] {
        let mut t = tree();
        let rect = Rect::new(100.0, 100.0, 400.0, 280.0);
        let chrome = Window::new(
            crate::game::text::LabelText::client(1),
            crate::game::TextSource::Authored(1),
            style::CAPTION | style::BUTTON_AREA,
            [0; 4],
        );
        let control: Box<dyn Control> = if wrapped {
            Box::new(Wrapped(chrome))
        } else {
            Box::new(chrome)
        };
        let w = window_with(&mut t, rect, control);
        let at = t
            .window_chrome(w)
            .and_then(|c| c.escape_point([rect.w, rect.h]))
            .expect("a close box");
        let close = [rect.x + at[0], rect.y + at[1]];
        mv(&mut t, close);
        let mut click = down(&mut t, close);
        click.extend(up(&mut t, close));
        assert_eq!(
            closes(&click, w),
            1,
            "one close per click (wrapped {wrapped})"
        );
        assert!(
            t.take_closed(w),
            "the click is recorded (wrapped {wrapped})"
        );
        assert!(!t.take_closed(w), "and taken once");
        let esc = press_key(&mut t, UiKey::Escape, false);
        assert!(
            esc.consumed,
            "Escape reaches the window (wrapped {wrapped})"
        );
        assert_eq!(
            closes(&esc.notifies, w),
            1,
            "one close per Escape (wrapped {wrapped})"
        );
        assert!(t.take_closed(w) && !t.take_closed(w));
        assert_eq!(t.close(w), Notify::CloseClicked(w));
        assert!(t.take_closed(w) && !t.take_closed(w));
    }
}

/// After a minimise (no infinite width): a 0 × 0 surface lays nothing out — the scale and
/// every window's rect stay as they were — and a non-finite rect is never
/// stored; back at the old size every window is finite and where it was.
///
/// Fails when `set_scale` takes the empty screen.
#[test]
fn a_minimised_surface_keeps_every_window_finite() {
    let mut t = tree();
    let plain = window(&mut t, Rect::new(40.0, 40.0, 200.0, 120.0));
    let right = window(&mut t, Rect::new(900.0, 60.0, 240.0, 160.0));
    t.set_default_anchor(
        right,
        crate::game::layout::frame_flags::RIGHT | crate::game::layout::frame_flags::TOP,
    );
    let stretched = t.add_anchored(
        plain,
        FrameSpec::new(Rect::new(4.0, 20.0, 192.0, 96.0), probe(1)),
        crate::game::layout::frame_flags::LEFT
            | crate::game::layout::frame_flags::RIGHT
            | crate::game::layout::frame_flags::TOP
            | crate::game::layout::frame_flags::BOTTOM,
    );
    let list = crate::game::skill_stats::SkillStatsWindow::open(&mut t, &[]);
    let ids = [plain, right, stretched, list.window];
    let rects = |t: &Tree| ids.map(|id| t.abs_rect(id).unwrap());
    let before = rects(&t);
    let normal = *t.scale();
    t.set_scale(scale(UiScaleLevel::Normal, [0, 0]));
    assert_eq!(*t.scale(), normal, "the last scale is kept");
    assert_eq!(rects(&t), before, "nothing laid out at 0 x 0");
    t.set_rect(plain, Rect::new(40.0, 40.0, f32::INFINITY, 120.0));
    t.set_window_rect(list.window, Rect::new(0.0, 0.0, f32::NAN, 10.0));
    t.set_scale(scale(UiScaleLevel::Normal, [1600, 900]));
    let after = rects(&t);
    assert!(after.iter().all(Rect::is_finite), "{after:?}");
    assert_eq!(after, before);
}

/// A double click on a collapsible window's caption
/// collapses it to the caption band, its children hidden; another
/// restores the height and each child's visibility; a window not marked
/// collapsible only drags. Fails when the children are not hidden.
#[test]
fn a_caption_double_click_collapses_a_collapsible_window() {
    let mut t = tree();
    let full = Rect::new(100.0, 100.0, 400.0, 280.0);
    let w = window(&mut t, full);
    let shown = t.add(
        w,
        FrameSpec::new(Rect::new(10.0, 40.0, 50.0, 20.0), probe(2)),
    );
    let hidden = t.add(
        w,
        FrameSpec::new(Rect::new(10.0, 70.0, 50.0, 20.0), probe(3)),
    );
    t.set_visible(hidden, false);
    let double = |t: &mut Tree| {
        for _ in 0..2 {
            down(t, [200.0, 110.0]);
            up(t, [200.0, 110.0]);
        }
    };
    double(&mut t);
    assert!(!t.is_collapsed(w), "not collapsible yet");
    assert_eq!(t.rect(w), Some(full));
    t.set_collapsible(w, true);
    double(&mut t);
    assert!(t.is_collapsed(w));
    // The title strip's height, not the caption's.
    let strip = crate::game::widgets::window_frame::CAPTION_STRIP;
    assert_eq!(t.rect(w), Some(Rect::new(100.0, 100.0, 400.0, strip)));
    assert!(!t.visible(shown));
    double(&mut t);
    assert!(!t.is_collapsed(w));
    assert_eq!(t.rect(w), Some(full));
    assert!(
        t.visible(shown) && !t.visible(hidden),
        "each child as it was"
    );
    assert!(
        t.set_collapsed(w, true) && !t.set_collapsed(w, true),
        "once"
    );
}

/// A collapsed window dropped somewhere else saves the height it opens to:
/// it has it after a re-scale and an expand, and when it is opened again.
/// Fails if the drop saves the title strip's height: both come back at the
/// window's least height, 150.
#[test]
fn a_collapsed_window_dropped_elsewhere_keeps_its_full_height() {
    let mut t = tree();
    let w = window(&mut t, Rect::new(100.0, 100.0, 400.0, 280.0));
    t.set_collapsible(w, true);
    assert!(t.set_collapsed(w, true));
    caption_drag(&mut t, [200.0, 110.0], [60.0, 40.0]);
    let dropped = Rect::new(160.0, 140.0, 400.0, 280.0);
    let same = *t.scale();
    t.set_scale(same);
    assert!(t.set_collapsed(w, false));
    assert_eq!(t.rect(w), Some(dropped), "expanded");
    assert!(t.set_collapsed(w, true));
    t.remove(w);
    let again = window(&mut t, Rect::new(100.0, 100.0, 400.0, 280.0));
    assert_eq!(t.rect(again), Some(dropped), "opened again");
}

/// Whatever places the windows again leaves a collapsed one collapsed, and
/// it still opens to its full height. Fails for a way that restores the full
/// rect only: the children stay hidden under an empty window.
#[test]
fn a_collapsed_window_stays_collapsed_however_it_is_placed_again() {
    type Way = (&'static str, fn(&mut Tree));
    let ways: [Way; 6] = [
        ("scale", |t| {
            let same = *t.scale();
            t.set_scale(same);
        }),
        ("mobile on", |t| t.set_mobile_places(&[])),
        ("mobile off", |t| {
            t.set_mobile_places(&[]);
            t.end_mobile_places();
        }),
        ("layout file", |t| {
            let file = t.placements().clone();
            t.apply_placements(&file);
        }),
        ("reset all", Tree::reset_places),
        ("reset one", |t| {
            t.reset_window(KEY);
        }),
    ];
    let strip = crate::game::widgets::window_frame::CAPTION_STRIP;
    let full = Rect::new(100.0, 100.0, 400.0, 280.0);
    let mut wrong = Vec::new();
    for (name, place) in ways {
        let mut t = tree();
        let w = window(&mut t, full);
        t.set_collapsible(w, true);
        assert!(t.set_collapsed(w, true));
        place(&mut t);
        let shut = t.rect(w);
        assert!(t.set_collapsed(w, false), "{name}");
        if shut != Some(Rect { h: strip, ..full }) || t.rect(w) != Some(full) {
            wrong.push((name, shut, t.rect(w)));
        }
    }
    assert_eq!(wrong, []);
}

/// A title strip left at the bottom of the screen stays there when the
/// windows are placed again. Fails if the window is fitted to the screen at
/// its full height first: the strip jumps up.
#[test]
fn a_strip_at_the_bottom_of_the_screen_stays_there() {
    let mut t = tree();
    let w = window(&mut t, Rect::new(100.0, 100.0, 400.0, 280.0));
    t.set_collapsible(w, true);
    assert!(t.set_collapsed(w, true));
    caption_drag(&mut t, [200.0, 110.0], [0.0, 780.0]);
    let strip = t.rect(w).expect("open");
    assert!(strip.y > 860.0, "{strip:?}: at the bottom of 900");
    let same = *t.scale();
    t.set_scale(same);
    assert_eq!(t.rect(w), Some(strip));
    assert!(t.set_collapsed(w, false));
    let open = t.rect(w).expect("open");
    assert_eq!((open.h, open.bottom()), (280.0, 900.0), "opens in view");
}

/// Two 300 × 150 windows, `a` at (100, 100) and `b` at (600, 400), in snap
/// group 1 when `grouped`.
fn snap_pair(grouped: bool) -> (Tree, FrameId, FrameId) {
    let mut t = tree();
    let a = window(&mut t, Rect::new(100.0, 100.0, 300.0, 150.0));
    let b = window(&mut t, Rect::new(600.0, 400.0, 300.0, 150.0));
    if grouped {
        t.set_snap_group(a, Some(1));
        t.set_snap_group(b, Some(1));
    }
    (t, a, b)
}

/// Drags the caption grabbed at `from` by `d` and drops it.
fn caption_drag(t: &mut Tree, from: [f32; 2], d: [f32; 2]) -> Vec<Notify> {
    let to = [from[0] + d[0], from[1] + d[1]];
    down(t, from);
    mv(t, to);
    up(t, to)
}

/// A member dropped within reach of another's bottom edge snaps flush under
/// it, left edges aligned, and the two join; outside a group the same drag
/// lands where the cursor put it.
///
/// Fails when `stack_drag` returns `moved` unsnapped.
#[test]
fn a_snap_member_dropped_near_another_snaps_flush_and_joins() {
    let near = [-494.0, -144.0];
    let (mut t, a, b) = snap_pair(false);
    caption_drag(&mut t, [650.0, 410.0], near);
    assert_eq!(
        t.rect(b),
        Some(Rect::new(106.0, 256.0, 300.0, 150.0)),
        "no group"
    );
    assert_eq!(t.snap_joins(a), [false; 2]);
    let (mut t, a, b) = snap_pair(true);
    assert_eq!(
        caption_drag(&mut t, [650.0, 410.0], near),
        vec![Notify::Moved(b)]
    );
    assert_eq!(t.rect(b), Some(Rect::new(100.0, 250.0, 300.0, 150.0)));
    assert_eq!(
        (t.snap_joins(a), t.snap_joins(b)),
        ([false, true], [true, false])
    );
}

/// **OURS**: in a stack, the lower member always draws over the upper one (its
/// caption cap over the upper body, the focused look), whichever is raised or
/// dropped last.
///
/// Fails when `raise_stack` is a no-op.
#[test]
fn a_stacks_lower_member_draws_over_the_upper_one() {
    let (mut t, a, b) = snap_pair(true);
    let z = |t: &Tree, id| t.children(t.root()).iter().position(|&c| c == id);
    // `a` dropped flush over `b` (`b` was the top before).
    caption_drag(&mut t, [150.0, 110.0], [500.0, 150.0]);
    assert_eq!(t.snap_joins(a), [false, true], "{:?}", t.rect(a));
    assert!(z(&t, b) > z(&t, a), "dropped over it");
    // The upper member raised (a click on it).
    t.raise_top_level(a);
    assert!(z(&t, b) > z(&t, a), "raised");
    t.raise_top_level(b);
    assert!(z(&t, b) > z(&t, a), "lower raised");
}

/// The stack's top member carries the members joined under it (each one
/// Moved at the drop); a lower member's drag pulls it out alone and the
/// join ends.
///
/// Fails when `stack_start` collects nothing.
#[test]
fn the_stack_moves_with_its_top_and_a_lower_member_pulls_out() {
    let (mut t, a, b) = snap_pair(true);
    caption_drag(&mut t, [650.0, 410.0], [-494.0, -144.0]);
    let moved = caption_drag(&mut t, [150.0, 110.0], [200.0, 50.0]);
    assert_eq!(moved, vec![Notify::Moved(a), Notify::Moved(b)]);
    assert_eq!(t.rect(a), Some(Rect::new(300.0, 150.0, 300.0, 150.0)));
    assert_eq!(t.rect(b), Some(Rect::new(300.0, 300.0, 300.0, 150.0)));
    assert_eq!(t.snap_joins(b), [true, false], "still joined");
    assert_eq!(
        caption_drag(&mut t, [350.0, 310.0], [500.0, 200.0]),
        vec![Notify::Moved(b)]
    );
    assert_eq!(
        t.rect(a),
        Some(Rect::new(300.0, 150.0, 300.0, 150.0)),
        "a stays"
    );
    assert_eq!(t.rect(b), Some(Rect::new(800.0, 500.0, 300.0, 150.0)));
    assert_eq!((t.snap_joins(a), t.snap_joins(b)), ([false; 2], [false; 2]));
}

/// With no member in reach, a member goes onto the screen edges in reach;
/// outside a group it does not.
///
/// Fails when `stack_drag` lacks `snap_screen`.
#[test]
fn a_snap_member_goes_onto_the_screen_edges_in_reach() {
    for (grouped, want) in [(true, [0.0, 0.0]), (false, [8.0, 5.0])] {
        let (mut t, a, _) = snap_pair(grouped);
        caption_drag(&mut t, [150.0, 110.0], [-92.0, -95.0]);
        let at = t.rect(a).map(|r| [r.x, r.y]);
        assert_eq!(at, Some(want), "grouped {grouped}");
    }
    let (mut t, a, _) = snap_pair(true);
    caption_drag(&mut t, [150.0, 110.0], [1195.0, 645.0]);
    assert_eq!(t.rect(a), Some(Rect::new(1300.0, 750.0, 300.0, 150.0)));
}

/// A place in reach that another member already holds is not taken: the
/// next free edge in reach is, or none.
///
/// Fails when `snap_rect` lacks the `free` check.
#[test]
fn a_snap_never_lands_on_another_member() {
    use super::super::snap::snap_rect;
    let top = Rect::new(0.0, 0.0, 300.0, 150.0);
    let under = Rect::new(0.0, 150.0, 300.0, 150.0);
    let dragged = Rect::new(5.0, 155.0, 300.0, 150.0);
    assert_eq!(
        snap_rect(dragged, &[top, under]),
        dragged,
        "both edges in reach are taken"
    );
    let across = Rect::new(100.0, 200.0, 300.0, 150.0);
    assert_eq!(
        snap_rect(dragged, &[top, across]),
        under,
        "a member only overlapping the place does not hold it"
    );
    let low = Rect::new(4.0, 300.0, 300.0, 150.0);
    assert_eq!(
        snap_rect(low, &[top, under]),
        Rect::new(0.0, 300.0, 300.0, 150.0),
        "under the stack"
    );
}
