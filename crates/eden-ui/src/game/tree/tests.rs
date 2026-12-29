#![allow(clippy::float_cmp, clippy::indexing_slicing)]

use std::any::Any;

use super::*;
use super::{control::*, input::*, spec::*};
use crate::game::scale::{ScaleInputs, UiScaleLevel};
use crate::game::{Blend, HAnchor, TextureRef, UiSound};

mod conformance;
mod finger;
mod hit;
mod input;
mod placement;
mod query;
mod visibility;
mod window;

/// Records events; activates on release inside; draws one quad.
#[derive(Debug, Default)]
struct Probe {
    log: Vec<FrameEvent>,
    tex: u64,
}

impl Control for Probe {
    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, _: &mut Resources) {
        out.push_quad(
            view.scale.to_device(view.rect),
            [0.0, 0.0, 1.0, 1.0],
            TextureRef(self.tex),
            [255; 4],
            Blend::Alpha,
        );
    }
    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        self.log.push(ev);
        matches!(ev, FrameEvent::Release { inside: true }).then_some(Notify::Activated(view.id))
    }
}

fn scale(level: UiScaleLevel, device: [u32; 2]) -> UiScale {
    UiScale::new(
        ScaleInputs::desktop(level),
        &crate::game::test_support::stepped_heights(),
        device,
    )
}

fn tree() -> Tree {
    Tree::new(scale(UiScaleLevel::Normal, [1600, 900]))
}

fn probe(tex: u64) -> Box<dyn Control> {
    Box::new(Probe {
        log: Vec::new(),
        tex,
    })
}

/// The events a probe saw, `Drag` left out (it has its own test).
fn log(t: &mut Tree, id: FrameId) -> Vec<FrameEvent> {
    t.control_mut::<Probe>(id)
        .map_or_default(|p| std::mem::take(&mut p.log))
        .into_iter()
        .filter(|e| !matches!(e, FrameEvent::Drag(_)))
        .collect()
}

const KEY: WindowKey = WindowKey(0xE000);

fn window(t: &mut Tree, rect: Rect) -> FrameId {
    window_with(t, rect, probe(1))
}

fn window_with(t: &mut Tree, rect: Rect, control: Box<dyn Control>) -> FrameId {
    t.add(
        ROOT,
        FrameSpec {
            rect,
            control,
            enabled: true,
            // A client window resizable both ways (a GWToolbox window keeps
            // the safe padding, `Tree::keep_area`).
            nonclient: Some(Nonclient::new(
                Rect::new(0.0, 0.0, rect.w, 32.0),
                crate::game::window_styles::WindowKind::Style(
                    crate::game::widgets::window_frame::style::resizable([true, true]),
                ),
                [200.0, 150.0],
            )),
            window: Some(KEY),
            modal: false,
        },
    )
}

fn mv(t: &mut Tree, p: [f32; 2]) -> Vec<Notify> {
    t.input(GameInput::PointerMoved(p))
}
fn down(t: &mut Tree, p: [f32; 2]) -> Vec<Notify> {
    t.input(GameInput::PointerButton {
        pos: p,
        primary: true,
        pressed: true,
    })
}
fn up(t: &mut Tree, p: [f32; 2]) -> Vec<Notify> {
    t.input(GameInput::PointerButton {
        pos: p,
        primary: true,
        pressed: false,
    })
}

/// A window at (100,100,300,300) holding a droplist-like owner at local
/// (10,10,120,20), with a 120×200 popup open under it.
fn with_popup() -> (Tree, FrameId, FrameId, FrameId) {
    let mut t = tree();
    let w = window(&mut t, Rect::new(100.0, 100.0, 300.0, 300.0));
    let owner = t.add(
        w,
        FrameSpec::new(Rect::new(10.0, 40.0, 120.0, 20.0), probe(2)),
    );
    let popup = t.open_popup(owner, [120.0, 200.0], probe(3));
    (t, w, owner, popup.unwrap_or(ROOT))
}

#[test]
fn popup_opens_below_its_owner_draws_last_and_hits_first() {
    let (mut t, _, owner, popup) = with_popup();
    assert_eq!(
        t.abs_rect(popup),
        Some(Rect::new(110.0, 160.0, 120.0, 200.0))
    );
    // A window added afterwards still draws under the popup.
    let later = t.add(
        ROOT,
        FrameSpec::new(Rect::new(150.0, 200.0, 400.0, 400.0), probe(4)),
    );
    assert_eq!(t.paint_order().last(), Some(&popup));
    assert_eq!(t.hit([160.0, 250.0]).map(|h| h.0), Some(popup));
    assert_eq!(t.hit([500.0, 500.0]).map(|h| h.0), Some(later));
    let mut res = crate::game::test_support::resources();
    let f = t.frame(&mut res);
    assert_eq!(
        f.draws.last().map(|d| d.mesh.texture_id),
        Some(TextureRef(3).texture_id())
    );
    assert_eq!(t.popup_of(owner), Some(popup));
}

#[test]
fn popup_flips_above_only_when_it_fits_there() {
    let mut t = tree();
    let low = t.add(
        ROOT,
        FrameSpec::new(Rect::new(10.0, 800.0, 120.0, 20.0), probe(1)),
    );
    let p = t.open_popup(low, [120.0, 200.0], probe(2)).unwrap_or(ROOT);
    assert_eq!(
        t.abs_rect(p).map(|r| r.y),
        Some(600.0),
        "no room below 820 + 200 > 900"
    );
    let tall = t.open_popup(low, [120.0, 850.0], probe(2)).unwrap_or(ROOT);
    assert_eq!(
        t.abs_rect(tall).map(|r| r.y),
        Some(820.0),
        "fits nowhere: stays below, no clamp"
    );
    assert_eq!(
        t.abs_rect(p),
        None,
        "reopening for the same owner closed the first"
    );
}

/// A popup that runs past the screen's right
/// opens to the left (right edges aligned), when it is opened so wide and
/// when it is grown to that width later; one that fits keeps the owner's
/// left. Fails when `popup_x` returns `anchor.x`.
#[test]
fn popup_opens_to_the_left_when_it_does_not_fit_to_the_right() {
    let mut t = tree();
    let right = t.add(
        ROOT,
        FrameSpec::new(Rect::new(1500.0, 100.0, 80.0, 20.0), probe(1)),
    );
    let p = t.open_popup(right, [60.0, 100.0], probe(2)).unwrap_or(ROOT);
    assert_eq!(t.abs_rect(p).map(|r| r.x), Some(1500.0), "60 fits");
    t.set_popup_width(p, 200.0);
    assert_eq!(
        t.abs_rect(p),
        Some(Rect::new(1380.0, 120.0, 200.0, 100.0)),
        "grown past 1600: its right at the owner's"
    );
    let wide = t
        .open_popup(right, [300.0, 100.0], probe(2))
        .unwrap_or(ROOT);
    assert_eq!(t.abs_rect(wide).map(|r| r.x), Some(1280.0));
}

#[test]
fn outside_click_closes_the_popup_and_still_reaches_the_frame() {
    let (mut t, _, owner, popup) = with_popup();
    let other = t.add(
        ROOT,
        FrameSpec::new(Rect::new(800.0, 10.0, 100.0, 24.0), probe(5)),
    );
    assert_eq!(down(&mut t, [810.0, 20.0]), []);
    assert_eq!(t.popup_of(owner), None);
    assert_eq!(t.abs_rect(popup), None);
    assert_eq!(
        up(&mut t, [810.0, 20.0]),
        vec![Notify::Activated(other)],
        "the press is not swallowed"
    );
    // A right press outside closes it too.
    let (mut t, _, owner, _) = with_popup();
    button(&mut t, [900.0, 800.0], MouseButton::Secondary, true);
    assert_eq!(t.popup_of(owner), None);
    // Pressing the owner leaves it open: the owner toggles it itself.
    let (mut t, _, owner, popup) = with_popup();
    down(&mut t, [120.0, 150.0]);
    assert_eq!(t.popup_of(owner), Some(popup));
    assert_eq!(up(&mut t, [120.0, 150.0]), vec![Notify::Activated(owner)]);
}

#[test]
fn a_click_inside_the_popup_reaches_its_item() {
    let (mut t, _, owner, popup) = with_popup();
    let item = t.add(
        popup,
        FrameSpec::new(Rect::new(0.0, 20.0, 120.0, 20.0), probe(6)),
    );
    down(&mut t, [120.0, 190.0]);
    assert_eq!(up(&mut t, [120.0, 190.0]), vec![Notify::Activated(item)]);
    assert_eq!(
        t.popup_of(owner),
        Some(popup),
        "the tree does not close it: the droplist does"
    );
    assert!(t.close_popup(popup));
    assert_eq!(
        t.abs_rect(item),
        None,
        "closing removes the popup's children"
    );
}

#[test]
fn escape_closes_the_newest_popup() {
    let (mut t, _, owner, _) = with_popup();
    assert!(t.escape());
    assert_eq!(t.popup_of(owner), None);
    assert!(!t.escape(), "nothing open: Esc passes on");
}

#[test]
fn popup_closes_when_its_owner_hides_or_moves() {
    let (mut t, w, owner, _) = with_popup();
    t.set_visible(w, false);
    assert_eq!(t.popup_of(owner), None);
    let (mut t, _, owner, _) = with_popup();
    // A caption drag is an outside click, so it closes first; move by set_rect.
    let r = t.rect(owner).unwrap_or_default();
    t.set_rect(owner, r.translate([0.0, 5.0]));
    assert_eq!(t.popup_of(owner), None);
    let (mut t, _, owner, _) = with_popup();
    t.set_scale(scale(UiScaleLevel::Larger, [1600, 900]));
    mv(&mut t, [1.0, 1.0]);
    assert!(
        t.popup_of(owner).is_some(),
        "a window at defaults keeps its units: the owner did not move"
    );
}

#[test]
fn owner_view_reports_popup_open() {
    #[derive(Debug, Default)]
    struct Seen(Vec<bool>);
    impl Control for Seen {
        fn draw(&self, _: &FrameView<'_>, _: &mut DrawList, _: &mut Resources) {}
        fn event(&mut self, view: &FrameView<'_>, _: FrameEvent) -> Option<Notify> {
            self.0.push(view.popup_open);
            None
        }
    }
    let mut t = tree();
    let owner = t.add(
        ROOT,
        FrameSpec::new(Rect::new(10.0, 10.0, 100.0, 20.0), Box::<Seen>::default()),
    );
    mv(&mut t, [20.0, 20.0]);
    t.open_popup(owner, [100.0, 50.0], probe(1));
    mv(&mut t, [21.0, 20.0]);
    mv(&mut t, [300.0, 300.0]);
    assert_eq!(
        t.control_mut::<Seen>(owner).map(|s| s.0.clone()),
        Some(vec![false, true])
    );
}

/// A camera-input 3D viewport frame (the client's doll), or a plain one.
#[derive(Debug)]
struct Scene {
    id: ViewportId,
    camera: bool,
}

impl Control for Scene {
    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, _: &mut Resources) {
        out.push_viewport(self.id, view.scale.to_device(view.rect));
    }
    fn camera_viewport(&self) -> Option<ViewportId> {
        self.camera.then_some(self.id)
    }
}

/// A focusable control that records focus, keys and text; it uses Left and
/// every character, and ignores everything else.
#[derive(Debug, Default)]
struct Field {
    log: Vec<String>,
    drawn_focused: std::cell::Cell<bool>,
    changed: Option<Notify>,
}

impl Control for Field {
    fn draw(&self, view: &FrameView<'_>, _: &mut DrawList, _: &mut Resources) {
        self.drawn_focused.set(view.focused);
    }
    fn focusable(&self) -> bool {
        true
    }
    fn focus_changed(&mut self, _: &FrameView<'_>, focused: bool) {
        self.log.push(format!("focus {focused}"));
    }
    fn key(&mut self, _: &FrameView<'_>, ev: KeyEvent) -> KeyOutcome {
        let name = match ev.key {
            UiKey::Left => "left",
            UiKey::Enter => "enter",
            UiKey::Escape => "escape",
            _ => return KeyOutcome::Ignored,
        };
        self.log.push(if ev.pressed {
            name.to_owned()
        } else {
            format!("{name} up")
        });
        KeyOutcome::Consumed(None)
    }
    fn text(&mut self, view: &FrameView<'_>, ch: char) -> bool {
        self.log.push(format!("text {ch}"));
        self.changed = Some(Notify::EditChanged(view.id));
        true
    }
    fn take_notify(&mut self) -> Option<Notify> {
        self.changed.take()
    }
}

fn field(t: &mut Tree, parent: FrameId, x: Unit) -> FrameId {
    t.add(
        parent,
        FrameSpec::new(Rect::new(x, 40.0, 50.0, 20.0), Box::<Field>::default()),
    )
}

fn field_log(t: &mut Tree, id: FrameId) -> Vec<String> {
    t.control_mut::<Field>(id)
        .map_or_default(|f| std::mem::take(&mut f.log))
}

fn press_key(t: &mut Tree, key: UiKey, shift: bool) -> KeyResult {
    t.key(KeyEvent {
        key,
        pressed: true,
        mods: Modifiers {
            shift,
            ..Modifiers::default()
        },
        repeat: false,
    })
}

/// `key` comes up, no modifier held.
fn release(t: &mut Tree, key: UiKey) -> KeyResult {
    t.key(KeyEvent {
        key,
        pressed: false,
        mods: Modifiers::default(),
        repeat: false,
    })
}

#[test]
fn frame_paints_in_order_with_clips() {
    let mut t = tree();
    let a = t.add(
        ROOT,
        FrameSpec::new(Rect::new(0.0, 0.0, 100.0, 100.0), probe(1)),
    );
    t.add(
        a,
        FrameSpec::new(Rect::new(50.0, 50.0, 100.0, 100.0), probe(2)),
    );
    t.add(
        ROOT,
        FrameSpec::new(Rect::new(10.0, 10.0, 10.0, 10.0), probe(3)),
    );
    let mut res = crate::game::test_support::resources();
    let f = t.frame(&mut res);
    let tex: Vec<_> = f.draws.iter().map(|d| d.mesh.texture_id).collect();
    assert_eq!(
        tex,
        vec![
            TextureRef(1).texture_id(),
            TextureRef(2).texture_id(),
            TextureRef(3).texture_id()
        ]
    );
    // `a` does not clip (no style 0x40, not a view), so its
    // child draws under the screen's viewport. The clip is as
    // `to_device` hands it, with the D3D9 centre bias
    // (`eden-cli` `UiFrame::from_game_ui` takes it back).
    let screen = t.scale.to_device(Rect::new(0.0, 0.0, 1600.0, 900.0));
    assert_eq!(screen.w, 1600.0);
    assert_eq!(f.draws[1].clip, screen);
    assert_eq!(f.draws[0].clip, screen);
}

/// Records the input hooks; wheel use, scroll offset and child clip are set per test.
#[derive(Debug, Default)]
#[allow(clippy::struct_excessive_bools)] // independent test switches
struct Recorder {
    log: Vec<String>,
    takes_wheel: bool,
    offset: [Unit; 2],
    clip_inset: Unit,
    ticks: Vec<f32>,
    /// A notify answered to every message.
    answer: Option<Notify>,
    /// Its `next_tick`.
    tick_in: Option<f32>,
    /// Its `takes_text`.
    text: bool,
    /// Its pending clipboard request.
    clip: Option<ClipboardRequest>,
    /// Takes text but refuses the IME (a masked credential edit).
    no_ime: bool,
    /// Its `clips_self` (a view frame).
    view: bool,
}

impl Control for Recorder {
    fn clips_self(&self) -> bool {
        self.view
    }
    fn ime_allowed(&self) -> bool {
        self.text && !self.no_ime
    }
    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, _: &mut Resources) {
        out.push_quad(
            view.scale.to_device(view.rect),
            [0.0, 0.0, 1.0, 1.0],
            TextureRef(9),
            [255; 4],
            Blend::Alpha,
        );
    }
    fn event(&mut self, _: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        if matches!(ev, FrameEvent::Press(_)) {
            self.log.push("press".into());
        }
        None
    }
    fn takes_other_buttons(&self) -> bool {
        true
    }

    fn button(&mut self, _: &FrameView<'_>, ev: ButtonEvent) -> Option<Notify> {
        self.log.push(format!(
            "{:?} {} at {:?} inside {} double {}",
            ev.button,
            if ev.pressed { "down" } else { "up" },
            ev.pos,
            ev.inside,
            ev.double
        ));
        None
    }
    fn wheel(&mut self, _: &FrameView<'_>, delta: f32) -> bool {
        self.log.push(format!("wheel {delta}"));
        self.takes_wheel
    }
    fn advance(&mut self, _: &FrameView<'_>, dt: f32) -> Option<Notify> {
        self.ticks.push(dt);
        None
    }
    fn child_offset(&self) -> [Unit; 2] {
        self.offset
    }
    fn child_clip(&self, rect: Rect) -> Rect {
        Rect::new(
            rect.x,
            rect.y + self.clip_inset,
            rect.w,
            rect.h - 2.0 * self.clip_inset,
        )
    }
    fn message(&mut self, view: &FrameView<'_>, msg: &dyn Any) -> Option<Notify> {
        let n = msg.downcast_ref::<u8>()?;
        self.log.push(format!("msg {n} to {}", view.id.0));
        self.answer
    }
    fn ime_preedit(&mut self, _: &FrameView<'_>, text: &str) -> bool {
        self.log.push(format!("preedit {}", text.len()));
        true
    }
    fn focusable(&self) -> bool {
        true
    }
    fn next_tick(&self) -> Option<f32> {
        self.tick_in
    }
    fn held_move(
        &mut self,
        _: &FrameView<'_>,
        button: MouseButton,
        pos: [Unit; 2],
        inside: bool,
    ) -> Option<Notify> {
        self.log
            .push(format!("{button:?} held at {pos:?} inside {inside}"));
        None
    }
    fn takes_text(&self) -> bool {
        self.text
    }
    fn take_clipboard_request(&mut self) -> Option<ClipboardRequest> {
        self.clip.take()
    }
}

fn recorder(t: &mut Tree, parent: FrameId, rect: Rect) -> FrameId {
    t.add(parent, FrameSpec::new(rect, Box::<Recorder>::default()))
}

fn rec(t: &mut Tree, id: FrameId) -> &mut Recorder {
    t.control_mut::<Recorder>(id).expect("a recorder")
}

fn rec_log(t: &mut Tree, id: FrameId) -> Vec<String> {
    std::mem::take(&mut rec(t, id).log)
}

fn click(t: &mut Tree, p: [f32; 2]) {
    down(t, p);
    up(t, p);
}

/// Asks the string store for one key while drawing.
#[derive(Debug)]
struct Asks(eden_client::ui_strings::StringKey);

impl Control for Asks {
    fn draw(&self, _: &FrameView<'_>, _: &mut DrawList, res: &mut Resources) {
        let _ = res.strings().get(self.0);
    }
}

#[test]
fn a_string_first_asked_for_while_drawing_leaves_in_that_frame_once() {
    use eden_client::ui_strings::StringKey;
    let mut t = tree();
    t.add(
        ROOT,
        FrameSpec::new(
            Rect::new(0.0, 0.0, 10.0, 10.0),
            Box::new(Asks(StringKey::Id(5))),
        ),
    );
    let mut res = crate::game::test_support::resources();
    assert_eq!(t.frame(&mut res).string_requests, vec![StringKey::Id(5)]);
    assert!(
        t.frame(&mut res).string_requests.is_empty(),
        "pending, not re-asked"
    );
}

#[test]
fn overlay_paints_after_popups_and_uploads_in_the_same_frame() {
    let mut t = tree();
    let owner = t.add(
        ROOT,
        FrameSpec::new(Rect::new(10.0, 10.0, 50.0, 20.0), probe(1)),
    );
    t.open_popup(owner, [50.0, 50.0], probe(2));
    let mut res = crate::game::test_support::resources();
    let mut tip_tex = None;
    let f = t.frame_with(&mut res, |tree, out, res| {
        let tex = res.register([1, 1], std::sync::Arc::from([0_u8; 4].as_slice()));
        tip_tex = Some(tex);
        out.push_quad(
            tree.scale().to_device(Rect::new(0.0, 0.0, 5.0, 5.0)),
            [0.0, 0.0, 1.0, 1.0],
            tex,
            [255; 4],
            Blend::Alpha,
        );
    });
    let tip = tip_tex.expect("overlay ran");
    let tex: Vec<_> = f.draws.iter().map(|d| d.mesh.texture_id).collect();
    assert_eq!(
        tex,
        vec![
            TextureRef(1).texture_id(),
            TextureRef(2).texture_id(),
            tip.texture_id()
        ]
    );
    assert!(
        f.uploads.iter().any(|u| u.tex == tip),
        "uploaded this frame"
    );
}

#[test]
fn advance_ticks_shown_enabled_frames_and_clamps_dt() {
    let mut t = tree();
    let a = recorder(&mut t, ROOT, Rect::new(0.0, 0.0, 50.0, 50.0));
    let hidden = recorder(&mut t, ROOT, Rect::new(0.0, 0.0, 50.0, 50.0));
    let off = recorder(&mut t, ROOT, Rect::new(0.0, 0.0, 50.0, 50.0));
    t.set_visible(hidden, false);
    t.set_enabled(off, false);
    t.advance(0.25);
    t.advance(-1.0);
    t.advance(f32::NAN);
    assert_eq!(rec(&mut t, a).ticks, vec![0.25, 0.0, 0.0]);
    assert_eq!(rec(&mut t, hidden).ticks, []);
    assert_eq!(rec(&mut t, off).ticks, []);
}

#[test]
fn subscription_is_a_set_snapshotted_at_send_and_unsubscribe_suppresses() {
    let mut t = tree();
    let a = recorder(&mut t, ROOT, Rect::new(0.0, 0.0, 10.0, 10.0));
    let b = recorder(&mut t, ROOT, Rect::new(0.0, 0.0, 10.0, 10.0));
    let c = recorder(&mut t, ROOT, Rect::new(0.0, 0.0, 10.0, 10.0));
    let late = recorder(&mut t, ROOT, Rect::new(0.0, 0.0, 10.0, 10.0));
    // A set.
    assert!(t.subscribe::<u8>(a));
    assert!(!t.subscribe::<u8>(a));
    assert!(t.subscribe::<u8>(b));
    assert!(t.subscribe::<u8>(c));
    assert!(!t.subscribe::<u8>(FrameId(999)));
    // Hidden frames still hear.
    t.set_visible(c, false);
    rec(&mut t, a).answer = Some(Notify::Activated(a));
    let mut seen = Vec::new();
    t.broadcast(&7_u8, |t, n| {
        seen.push(n);
        // Subscribed during the dispatch → not this message.
        t.subscribe::<u8>(late);
        // Unsubscribed during it → suppressed.
        t.unsubscribe::<u8>(b);
    });
    assert_eq!(seen, vec![Notify::Activated(a)], "handed over at once");
    assert_eq!(rec_log(&mut t, a), vec!["msg 7 to 1"]);
    assert_eq!(rec_log(&mut t, b), <[std::string::String; 0]>::default());
    assert_eq!(rec_log(&mut t, c), vec!["msg 7 to 3"]);
    assert_eq!(rec_log(&mut t, late), <[std::string::String; 0]>::default());
    // Another type reaches nobody; the next send reaches `late`.
    t.broadcast(&7_u16, |_, _| {});
    t.broadcast(&8_u8, |_, _| {});
    assert_eq!(rec_log(&mut t, late), vec!["msg 8 to 4"]);
    t.remove(late);
    assert!(!t.subscribed::<u8>(late));
}

#[test]
fn advance_is_capped_and_next_tick_is_the_soonest_timed_control() {
    let mut t = tree();
    let a = recorder(&mut t, ROOT, Rect::new(0.0, 0.0, 10.0, 10.0));
    let b = recorder(&mut t, ROOT, Rect::new(0.0, 0.0, 10.0, 10.0));
    t.advance(f32::INFINITY);
    t.advance(1e30);
    assert_eq!(rec(&mut t, a).ticks, vec![MAX_TICK, MAX_TICK]);
    assert_eq!(t.next_tick(), None, "nothing timed: sleep");
    rec(&mut t, a).tick_in = Some(0.5);
    rec(&mut t, b).tick_in = Some(0.1);
    assert_eq!(t.next_tick(), Some(0.1));
    t.set_visible(b, false);
    assert_eq!(t.next_tick(), Some(0.5), "a hidden control is not ticked");
}

#[test]
fn removing_a_screen_whose_edit_has_focus_leaves_nothing_behind() {
    let mut t = tree();
    let screen = t.add(
        ROOT,
        FrameSpec::new(Rect::new(0.0, 0.0, 800.0, 600.0), probe(1)),
    );
    let (edit, elog) = spy(&mut t, screen, Rect::new(10.0, 10.0, 100.0, 20.0), true);
    let (held, hlog) = spy(&mut t, screen, BUTTON, false);
    let sub = recorder(&mut t, screen, Rect::new(300.0, 300.0, 50.0, 20.0));
    let backdrop = |id| Scene {
        id: ViewportId(id),
        camera: true,
    };
    let _ = t.add(
        screen,
        FrameSpec::new(Rect::new(400.0, 400.0, 100.0, 100.0), Box::new(backdrop(1))),
    );
    let dialog = t.add(
        ROOT,
        FrameSpec::new(Rect::new(500.0, 10.0, 200.0, 100.0), probe(2)),
    );
    assert!(t.subscribe::<u8>(sub));
    t.set_default_button(screen, Some(held));
    let _ = t.add(
        dialog,
        FrameSpec::new(Rect::new(10.0, 10.0, 50.0, 50.0), Box::new(backdrop(2))),
    );
    // Camera input queued for both scenes, not yet taken.
    mv(&mut t, [450.0, 450.0]);
    mv(&mut t, [520.0, 30.0]);
    mv(&mut t, [110.0, 110.0]);
    down(&mut t, [110.0, 110.0]);
    let popup = t.open_popup(held, [50.0, 50.0], probe(3));
    t.set_key_focus(Some(edit));
    let r = press_key(&mut t, UiKey::Left, false);
    assert!(r.consumed, "the edit holds the Left press");
    assert!(t.keyboard_captured() && t.has_capture() && popup.is_some());
    taken(&elog);
    taken(&hlog);

    t.remove(screen);

    assert!(!t.keyboard_captured());
    assert_eq!(t.key_focus(), None);
    assert!(!t.has_capture());
    assert_eq!(t.hovered(), None);
    assert!(
        popup.is_some_and(|p| t.rect(p).is_none()),
        "its popup closed"
    );
    assert!(!t.subscribed::<u8>(sub));
    let cams: BTreeSet<ViewportId> = t
        .take_viewport_events()
        .iter()
        .map(ViewportEvent::id)
        .collect();
    assert_eq!(
        cams,
        BTreeSet::from([ViewportId(2)]),
        "its scene's events drop"
    );
    assert_eq!(taken(&elog), vec!["focus false"]);
    assert_eq!(taken(&hlog), vec!["Release { inside: false }"]);
    assert_eq!(t.children(ROOT), &[dialog], "a frame outside it stays");
    // Enter has no default button left; the held Left's release is the
    // tree's; the next input reaches what is there now.
    assert!(!press_key(&mut t, UiKey::Enter, false).consumed);
    let up_left = release(&mut t, UiKey::Left);
    assert!(up_left.consumed && up_left.notifies.is_empty());
    assert_eq!(up(&mut t, [110.0, 110.0]), []);
    mv(&mut t, [650.0, 100.0]);
    assert_eq!(t.hovered(), Some(dialog));
}

/// Records into a log that outlives the control (a screen switch drops it).
#[derive(Debug, Default)]
struct Spy {
    log: std::rc::Rc<std::cell::RefCell<Vec<String>>>,
    focusable: bool,
}

impl Spy {
    fn push(&self, s: String) {
        self.log.borrow_mut().push(s);
    }
}

impl Control for Spy {
    fn draw(&self, _: &FrameView<'_>, _: &mut DrawList, _: &mut Resources) {}
    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        match ev {
            FrameEvent::Drag(_) => {}
            FrameEvent::Press(_) => self.push("Press".to_owned()),
            _ => self.push(format!("{ev:?}")),
        }
        matches!(ev, FrameEvent::Release { inside: true }).then_some(Notify::Activated(view.id))
    }
    fn focusable(&self) -> bool {
        self.focusable
    }
    fn focus_changed(&mut self, _: &FrameView<'_>, focused: bool) {
        self.push(format!("focus {focused}"));
    }
    fn caps_lock(&mut self, _: &FrameView<'_>, on: bool) {
        self.push(format!("caps {on}"));
    }
    fn key(&mut self, _: &FrameView<'_>, ev: KeyEvent) -> KeyOutcome {
        self.push(format!("key {:?} {}", ev.key, ev.pressed));
        KeyOutcome::Consumed(None)
    }
    fn button(&mut self, _: &FrameView<'_>, ev: ButtonEvent) -> Option<Notify> {
        if ev.pressed {
            self.push(format!("down double={}", ev.double));
        }
        None
    }
}

type Log = std::rc::Rc<std::cell::RefCell<Vec<String>>>;

fn spy(t: &mut Tree, parent: FrameId, rect: Rect, focusable: bool) -> (FrameId, Log) {
    let log = Log::default();
    let control = Spy {
        log: log.clone(),
        focusable,
    };
    (t.add(parent, FrameSpec::new(rect, Box::new(control))), log)
}

fn taken(log: &Log) -> Vec<String> {
    std::mem::take(&mut *log.borrow_mut())
}

fn screen_spec() -> FrameSpec {
    FrameSpec::new(Rect::default(), probe(9))
}

const BUTTON: Rect = Rect::new(100.0, 100.0, 80.0, 24.0);

#[test]
fn a_screen_switch_cancels_the_pointer_drops_focus_popups_and_the_old_frames() {
    let mut t = tree();
    let mut ids = None;
    let (old, _) = t.set_screen(screen_spec(), |t, s| {
        let (b, blog) = spy(t, s, BUTTON, false);
        let (f, flog) = spy(t, s, Rect::new(100.0, 200.0, 80.0, 20.0), true);
        let d = window(t, Rect::new(600.0, 100.0, 300.0, 200.0));
        t.set_key_focus(Some(f));
        ids = Some((b, blog, f, flog, d));
    });
    let Some((b, blog, f, flog, d)) = ids else {
        panic!("build ran");
    };
    assert_eq!(t.key_focus(), Some(f));
    assert_eq!(taken(&flog), vec!["focus true", "caps false"]);
    down(&mut t, [110.0, 110.0]);
    let popup = t.open_popup(b, [80.0, 60.0], probe(3));
    assert!(popup.is_some() && t.has_capture());
    taken(&blog);

    let (new, _) = t.set_screen(screen_spec(), |t, s| {
        let _ = spy(t, s, BUTTON, false);
    });
    assert_ne!(new, old);
    assert_eq!(t.screen(), Some(new));
    assert_eq!(
        t.children(ROOT),
        &[new],
        "the old screen and its dialog are gone"
    );
    for gone in [old, b, f, d] {
        assert_eq!(t.rect(gone), None);
    }
    assert_eq!(t.popup_of(b), None);
    assert!(!t.has_capture());
    assert_eq!(t.key_focus(), None);
    assert_eq!(t.focused_window(), None);
    assert_eq!(
        taken(&blog),
        vec!["Release { inside: false }", "Leave"],
        "the held button hears its cancel (never a click), then hover leaves"
    );
    assert_eq!(
        taken(&flog),
        vec!["focus false"],
        "focus loss before the drop"
    );
    // The release that follows completes nothing on the new screen.
    assert_eq!(up(&mut t, [110.0, 110.0]), []);
}

#[test]
fn the_new_screen_takes_hover_at_a_still_pointer_and_no_double_click_spans_it() {
    let mut t = tree();
    let _ = t.set_screen(screen_spec(), |t, s| {
        let _ = spy(t, s, BUTTON, false);
    });
    down(&mut t, [110.0, 110.0]);
    up(&mut t, [110.0, 110.0]);
    let mut nb = None;
    let _ = t.set_screen(screen_spec(), |t, s| {
        nb = Some(spy(t, s, BUTTON, false));
    });
    let Some((nb, nlog)) = nb else {
        panic!("build ran");
    };
    assert_eq!(t.hovered(), Some(nb), "hover without a move");
    assert_eq!(taken(&nlog), vec!["Enter"]);
    down(&mut t, [110.0, 110.0]);
    assert_eq!(
        taken(&nlog),
        vec!["Press", "down double=false"],
        "the first press on the new screen is not a double click"
    );
}

#[test]
fn the_screen_fills_the_root_and_stays_under_the_dialogs_it_opened() {
    let mut t = tree();
    let (s, _) = t.set_screen(screen_spec(), |_, _| {});
    let root = t.rect(ROOT);
    assert_eq!(t.rect(s), root);
    t.set_scale(scale(UiScaleLevel::Normal, [1024, 768]));
    assert_eq!(t.rect(s), t.rect(ROOT), "follows a resize");
    assert_ne!(t.rect(s), root);
    let d = window(&mut t, Rect::new(300.0, 100.0, 300.0, 200.0));
    down(&mut t, [10.0, 10.0]);
    up(&mut t, [10.0, 10.0]);
    assert_eq!(
        t.children(ROOT),
        &[s, d],
        "a press on the screen never raises it"
    );
    assert_eq!(t.focused_window(), Some(s), "but activates it");
    down(&mut t, [310.0, 150.0]);
    assert_eq!(t.focused_window(), Some(d));
}

#[test]
fn a_key_held_across_the_switch_is_consumed_and_never_reaches_the_next_screen() {
    let mut t = tree();
    let _ = t.set_screen(screen_spec(), |t, s| {
        let (b, _) = spy(t, s, BUTTON, false);
        t.set_default_button(s, Some(b));
    });
    let r = press_key(&mut t, UiKey::Enter, false);
    assert!(matches!(r.notifies.as_slice(), [Notify::Activated(_)]));
    let mut next = None;
    let _ = t.set_screen(screen_spec(), |t, s| {
        let (f, flog) = spy(t, s, Rect::new(100.0, 200.0, 80.0, 20.0), true);
        let (b, _) = spy(t, s, BUTTON, false);
        t.set_default_button(s, Some(b));
        t.set_key_focus(Some(f));
        next = Some(flog);
    });
    let Some(flog) = next else {
        panic!("build ran");
    };
    taken(&flog);
    let up = release(&mut t, UiKey::Enter);
    assert!(up.consumed && up.notifies.is_empty());
    assert!(
        taken(&flog).is_empty(),
        "the release is not the new focus's"
    );
}

/// Queues two sounds on every press.
#[derive(Debug, Default)]
struct Chime(Vec<UiSound>);

impl Control for Chime {
    fn draw(&self, _: &FrameView<'_>, _: &mut DrawList, _: &mut Resources) {}
    fn event(&mut self, _: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        if matches!(ev, FrameEvent::Press(_)) {
            self.0.push(UiSound { file_id: 1 });
            self.0.push(UiSound { file_id: 2 });
        }
        None
    }
    fn take_sounds(&mut self, out: &mut Vec<UiSound>) {
        out.append(&mut self.0);
    }
}

#[test]
fn queued_sounds_reach_the_next_frame_once_in_order() {
    let mut t = tree();
    let mut res = crate::game::test_support::resources();
    let a = t.add(
        ROOT,
        FrameSpec::new(Rect::new(0.0, 0.0, 50.0, 20.0), Box::<Chime>::default()),
    );
    let b = t.add(
        ROOT,
        FrameSpec::new(Rect::new(100.0, 0.0, 50.0, 20.0), Box::<Chime>::default()),
    );
    down(&mut t, [10.0, 10.0]);
    up(&mut t, [10.0, 10.0]);
    let ids = |f: GameFrame| f.sounds.iter().map(|s| s.file_id).collect::<Vec<_>>();
    assert_eq!(ids(t.frame(&mut res)), vec![1, 2]);
    assert!(ids(t.frame(&mut res)).is_empty(), "drained once");
    // A hidden control's queue still drains, in paint order.
    down(&mut t, [110.0, 10.0]);
    up(&mut t, [110.0, 10.0]);
    if let Some(c) = t.control_mut::<Chime>(a) {
        c.0.push(UiSound { file_id: 7 });
    }
    t.set_visible(a, false);
    assert_eq!(ids(t.frame(&mut res)), vec![7, 1, 2]);
    // A removed control's undrained sounds go with it.
    down(&mut t, [110.0, 10.0]);
    t.remove(b);
    assert_eq!(ids(t.frame(&mut res)), []);
}

/// A modal root child ([`FrameSpec::modal`]) over a window, both 400 × 300.
fn modal_over_window(t: &mut Tree) -> (FrameId, FrameId) {
    let below = t.add(
        ROOT,
        FrameSpec::new(Rect::new(0.0, 0.0, 400.0, 300.0), probe(1)),
    );
    let mut spec = FrameSpec::new(Rect::new(500.0, 0.0, 400.0, 300.0), probe(2));
    spec.modal = true;
    let modal = t.add(ROOT, spec);
    (below, modal)
}

fn button(t: &mut Tree, p: [f32; 2], button: MouseButton, pressed: bool) -> Vec<Notify> {
    t.input(GameInput::Button {
        pos: p,
        button,
        pressed,
    })
}
