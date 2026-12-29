//! A finger on a scrolling view (`tree::finger`), as made-up touch sequences.
//!
//! All tests but the three where the control gets the press fail when
//! `Tree::finger_press` never holds a press.

use super::super::finger::FINGER_REST;
use super::*;
use crate::game::TextSource;
use crate::game::text::LabelText;
use crate::game::widgets::check_box::CheckBox;
use crate::game::widgets::drop_list::DropList;
use crate::game::widgets::scroll_bar::DEFAULT_INCREMENT;
use crate::game::widgets::scroll_view::ScrollView;
use crate::game::widgets::slider::Slider;

/// The distance a finger is judged after, device pixels.
const SLOP: f32 = 12.0;
const FRAME: f32 = 1.0 / 60.0;

/// A page 300 x 200 at (100, 100) over 1000 units, as a finger's.
fn page() -> (Tree, FrameId) {
    let mut t = tree();
    t.set_touch_slop(Some(SLOP));
    let view = t.add(
        ROOT,
        FrameSpec::new(
            Rect::new(100.0, 100.0, 300.0, 200.0),
            Box::new(ScrollView::new(1000.0)),
        ),
    );
    (t, view)
}

/// `control` in the page at its point (10, 100), 200 x 32: (110, 200) on the
/// screen, its middle at y 216.
fn on_page(t: &mut Tree, view: FrameId, control: Box<dyn Control>) -> FrameId {
    t.add(
        view,
        FrameSpec::new(Rect::new(10.0, 100.0, 200.0, 32.0), control),
    )
}

fn pos(t: &mut Tree, view: FrameId) -> i32 {
    t.control_mut::<ScrollView>(view).expect("a view").pos()
}

/// Comes down at `from`, goes by `step` a frame for `frames` frames; where it
/// is, and every notify.
fn draw(t: &mut Tree, from: [f32; 2], step: [f32; 2], frames: u8) -> ([f32; 2], Vec<Notify>) {
    let mut out = mv(t, from);
    out.extend(down(t, from));
    out.extend(t.advance(FRAME));
    let mut at = from;
    for _ in 0..frames {
        at = [at[0] + step[0], at[1] + step[1]];
        out.extend(mv(t, at));
        out.extend(t.advance(FRAME));
    }
    (at, out)
}

fn wait(t: &mut Tree, secs: f32) -> Vec<Notify> {
    let mut out = Vec::new();
    let mut left = secs;
    while left > 0.0 {
        out.extend(t.advance(FRAME));
        left -= FRAME;
    }
    out
}

/// The page follows the finger, from the move that made it a swipe, and what
/// lies under it hears no press, at the lift neither.
#[test]
fn a_swipe_scrolls_and_presses_nothing() {
    let (mut t, view) = page();
    let row = on_page(&mut t, view, probe(1));
    let (at, mut n) = draw(&mut t, [150.0, 216.0], [0.0, -5.0], 8);
    assert!(t.swiping());
    assert_eq!(t.hovered(), None, "nothing lights while it scrolls");
    // 12 pixels are reached with the third move of 5; six moves scroll.
    assert_eq!(pos(&mut t, view), 30);
    n.extend(up(&mut t, at));
    assert!(!t.swiping() && !t.has_capture());
    n.extend(wait(&mut t, 0.5));
    assert_eq!(n, []);
    assert_eq!(log(&mut t, row), [FrameEvent::Enter, FrameEvent::Leave]);
}

/// A swipe that begins on a control that acts at its press or at its release
/// changes nothing; a tap on the same place does.
#[test]
fn a_swipe_over_a_control_leaves_it_and_a_tap_uses_it() {
    type Used<'a> = &'a dyn Fn(&mut Tree, FrameId) -> bool;
    let text = || LabelText::from(crate::game::ui_art::RichText::plain("x"));
    let slider = |t: &mut Tree, id| t.control_mut::<Slider>(id).unwrap().value() > 0.5;
    let check = |t: &mut Tree, id| t.control_mut::<CheckBox>(id).unwrap().checked();
    let list = |t: &mut Tree, id| t.popup_of(id).is_some();
    let rows: [(Box<dyn Control>, [f32; 2], Used<'_>); 3] = [
        (Box::new(Slider::new(0.0)), [270.0, 216.0], &slider),
        (
            Box::new(CheckBox::new(text(), TextSource::None, false)),
            [118.0, 216.0],
            &check,
        ),
        (
            Box::new(DropList::new(vec![text(), text()], TextSource::None, 0)),
            [150.0, 216.0],
            &list,
        ),
    ];
    for (control, at, used) in rows {
        let kind = control.kind();
        let (mut t, view) = page();
        let id = on_page(&mut t, view, control);
        let (end, mut n) = draw(&mut t, at, [1.0, -6.0], 6);
        assert!(!used(&mut t, id), "{kind}: not even for a moment");
        n.extend(up(&mut t, end));
        assert!(!used(&mut t, id) && n.is_empty(), "{kind}: {n:?}");
        assert!(pos(&mut t, view) > 0, "{kind}");

        let (mut t, view) = page();
        let control: Box<dyn Control> = match kind {
            "slider" => Box::new(Slider::new(0.0)),
            "check_box" => Box::new(CheckBox::new(text(), TextSource::None, false)),
            _ => Box::new(DropList::new(vec![text(), text()], TextSource::None, 0)),
        };
        let id = on_page(&mut t, view, control);
        let (end, mut n) = draw(&mut t, at, [0.0, -1.0], 3);
        n.extend(up(&mut t, end));
        for notify in n {
            crate::game::widgets::drop_list::route(&mut t, notify);
        }
        assert!(used(&mut t, id), "{kind}: a tap");
        assert_eq!(pos(&mut t, view), 0, "{kind}");
    }
}

/// Sideways on a slider in a page that scrolls down: the thumb follows from
/// where the finger came down, the page stays, also when it then goes down.
#[test]
fn a_finger_across_the_page_is_the_controls() {
    let (mut t, view) = page();
    let id = on_page(&mut t, view, Box::new(Slider::new(0.0)));
    let (at, n) = draw(&mut t, [120.0, 216.0], [6.0, 1.0], 10);
    assert!(!n.is_empty() && !t.swiping());
    // 60 of the 168 units of travel, grabbed 10 into the thumb.
    let value = t.control_mut::<Slider>(id).unwrap().value();
    assert!((value - 60.0 / 168.0).abs() < 1e-4, "{value}");
    mv(&mut t, [at[0], at[1] + 60.0]);
    assert_eq!(up(&mut t, [at[0], at[1] + 60.0]).len(), 1, "its release");
    assert_eq!(pos(&mut t, view), 0);
}

/// A finger that rests is the control's: the press comes at 0.3 s, once, and
/// a move along the page is then the control's drag. The tree asks to be
/// ticked meanwhile, and the time before the touch does not count.
#[test]
fn a_resting_finger_is_the_controls() {
    let (mut t, view) = page();
    let row = on_page(&mut t, view, probe(1));
    let at = [150.0, 216.0];
    mv(&mut t, at);
    down(&mut t, at);
    assert_eq!(t.next_tick(), Some(0.0));
    t.advance(5.0);
    assert_eq!(log(&mut t, row), [FrameEvent::Enter], "slept before it");
    wait(&mut t, FINGER_REST - 0.05);
    assert_eq!(log(&mut t, row), []);
    wait(&mut t, 0.1);
    assert_eq!(log(&mut t, row), [FrameEvent::Press([40.0, 16.0])]);
    mv(&mut t, [150.0, 160.0]);
    assert!(!t.swiping());
    assert_eq!(pos(&mut t, view), 0);
    mv(&mut t, at);
    assert_eq!(up(&mut t, at), [Notify::Activated(row)]);
}

/// The page glides on after the lift, slower and slower, and sleeps when it
/// is over; a new touch stops it and presses nothing, but can swipe on.
#[test]
fn a_glide_ends_by_itself_and_at_a_new_touch() {
    let flick = |t: &mut Tree| {
        let (at, _) = draw(t, [150.0, 280.0], [0.0, -8.0], 12);
        up(t, at);
    };
    let (mut t, view) = page();
    flick(&mut t);
    let lifted = pos(&mut t, view);
    let mut steps = Vec::new();
    while t.next_tick().is_some() {
        let before = pos(&mut t, view);
        wait(&mut t, 0.1);
        steps.push(pos(&mut t, view) - before);
        assert!(steps.len() < 50, "it ends");
    }
    assert!(pos(&mut t, view) > lifted + 40, "{lifted} {steps:?}");
    assert!(steps.first() > steps.last(), "{steps:?}");
    assert!(pos(&mut t, view) < 801, "not at the end of the page");

    let (mut t, view) = page();
    let row = t.add(
        view,
        FrameSpec::new(Rect::new(0.0, 0.0, 280.0, 1000.0), probe(1)),
    );
    flick(&mut t);
    wait(&mut t, 0.05);
    let at = [150.0, 200.0];
    mv(&mut t, at);
    down(&mut t, at);
    let caught = pos(&mut t, view);
    wait(&mut t, 0.5);
    assert_eq!(pos(&mut t, view), caught);
    assert_eq!(up(&mut t, at), []);
    assert_eq!(pos(&mut t, view), caught);
    assert!(
        !log(&mut t, row)
            .iter()
            .any(|e| matches!(e, FrameEvent::Press(_)))
    );
    // The next one is an ordinary tap.
    down(&mut t, at);
    assert_eq!(up(&mut t, at), [Notify::Activated(row)]);
}

/// The tap after a touch that stopped a glide is a single click, however
/// quick. Fails when the touch is kept as a double click's first half.
#[test]
fn a_touch_that_stops_a_glide_is_no_half_of_a_double_click() {
    /// Whether each press was a double click's second.
    #[derive(Debug)]
    struct Presses(Vec<bool>);
    impl Control for Presses {
        fn draw(&self, _: &FrameView<'_>, _: &mut DrawList, _: &mut Resources) {}
        fn button(&mut self, _: &FrameView<'_>, ev: ButtonEvent) -> Option<Notify> {
            if ev.pressed {
                self.0.push(ev.double);
            }
            None
        }
    }
    let (mut t, view) = page();
    let row = t.add(
        view,
        FrameSpec::new(
            Rect::new(0.0, 0.0, 280.0, 1000.0),
            Box::new(Presses(Vec::new())),
        ),
    );
    let (at, _) = draw(&mut t, [150.0, 280.0], [0.0, -8.0], 12);
    up(&mut t, at);
    let at = [150.0, 200.0];
    let tap = |t: &mut Tree| {
        down(t, at);
        up(t, at);
        std::mem::take(&mut t.control_mut::<Presses>(row).unwrap().0)
    };
    assert_eq!(tap(&mut t), [], "it stops the glide");
    assert_eq!(tap(&mut t), [false]);
    assert_eq!(tap(&mut t), [true], "two taps are one");
}

/// A swipe and a glide stop at both ends, and the way back begins at once.
#[test]
fn a_page_stops_at_both_ends() {
    let (mut t, view) = page();
    let end = t
        .control_mut::<ScrollView>(view)
        .unwrap()
        .range(200.0)
        .max_pos();
    for _ in 0..12 {
        let (at, _) = draw(&mut t, [150.0, 290.0], [0.0, -15.0], 12);
        up(&mut t, at);
        wait(&mut t, 0.2);
    }
    assert_eq!(pos(&mut t, view), end);
    assert_eq!(t.next_tick(), None, "no glide at the end");
    let (at, _) = draw(&mut t, [150.0, 150.0], [0.0, 15.0], 4);
    assert_eq!(pos(&mut t, view), end - 60);
    up(&mut t, at);
    for _ in 0..12 {
        let (at, _) = draw(&mut t, [150.0, 110.0], [0.0, 15.0], 12);
        up(&mut t, at);
        wait(&mut t, 0.2);
    }
    assert_eq!((pos(&mut t, view), t.next_tick()), (0, None));
}

/// Moves of less than a unit add up.
#[test]
fn a_slow_swipe_is_not_rounded_away() {
    let (mut t, view) = page();
    let (at, _) = draw(&mut t, [150.0, 280.0], [0.0, -13.0], 1);
    let from = pos(&mut t, view);
    for i in 1..=100_u8 {
        mv(&mut t, [at[0], at[1] - 0.25 * f32::from(i)]);
    }
    assert_eq!(pos(&mut t, view) - from, 25);
}

/// Without the distance (a mouse, the PC) a press goes out at once and a drag
/// scrolls nothing.
#[test]
fn a_mouse_presses_at_once() {
    let (mut t, view) = page();
    t.set_touch_slop(None);
    let row = on_page(&mut t, view, probe(1));
    mv(&mut t, [150.0, 216.0]);
    down(&mut t, [150.0, 216.0]);
    assert_eq!(
        log(&mut t, row),
        [FrameEvent::Enter, FrameEvent::Press([40.0, 16.0])]
    );
    mv(&mut t, [150.0, 150.0]);
    assert_eq!(pos(&mut t, view), 0);
}

/// Where nothing scrolls the finger's press goes out at once: a page that
/// fits, the scroll bar.
#[test]
fn a_finger_presses_at_once_where_nothing_scrolls() {
    let (mut t, view) = page();
    let row = on_page(&mut t, view, probe(1));
    let page = |t: &mut Tree, h| {
        t.control_mut::<ScrollView>(view)
            .unwrap()
            .set_content_height(h);
    };
    page(&mut t, 150.0);
    down(&mut t, [150.0, 216.0]);
    assert!(log(&mut t, row).contains(&FrameEvent::Press([40.0, 16.0])));
    up(&mut t, [150.0, 216.0]);

    page(&mut t, 1000.0);
    // The bar's lower arrow, at its bottom right.
    down(&mut t, [392.0, 292.0]);
    up(&mut t, [392.0, 292.0]);
    wait(&mut t, 1.0);
    assert_eq!(pos(&mut t, view), DEFAULT_INCREMENT);
}

/// A view that scrolls sideways around one that scrolls down: the way the
/// finger goes picks the view.
#[test]
fn the_way_picks_the_view() {
    let swipe = |step| {
        let mut t = tree();
        t.set_touch_slop(Some(SLOP));
        let outer = t.add(
            ROOT,
            FrameSpec::new(
                Rect::new(100.0, 100.0, 300.0, 200.0),
                Box::new(ScrollView::horizontal(900.0)),
            ),
        );
        let inner = t.add(
            outer,
            FrameSpec::new(
                Rect::new(0.0, 0.0, 280.0, 180.0),
                Box::new(ScrollView::new(1000.0)),
            ),
        );
        draw(&mut t, [250.0, 200.0], step, 5);
        (pos(&mut t, outer) > 0, pos(&mut t, inner) > 0)
    };
    assert_eq!(swipe([0.0, -10.0]), (false, true));
    assert_eq!(swipe([-10.0, 0.0]), (true, false));
}

/// The system takes the finger back: no press, no glide, nothing held. A
/// view that goes away under it ends the swipe too.
#[test]
fn a_cancelled_finger_leaves_nothing() {
    let (mut t, view) = page();
    let row = on_page(&mut t, view, probe(1));
    down(&mut t, [150.0, 216.0]);
    assert_eq!(t.cancel_pointer(), []);
    assert_eq!(wait(&mut t, 0.5), []);
    assert_eq!(up(&mut t, [150.0, 216.0]), []);
    assert!(
        !log(&mut t, row)
            .iter()
            .any(|e| matches!(e, FrameEvent::Press(_)))
    );
    draw(&mut t, [150.0, 216.0], [0.0, -8.0], 5);
    let at = pos(&mut t, view);
    t.cancel_pointer();
    wait(&mut t, 0.5);
    assert_eq!((pos(&mut t, view), t.swiping()), (at, false));

    draw(&mut t, [150.0, 216.0], [0.0, -8.0], 5);
    assert!(t.swiping());
    t.remove(view);
    assert!(!t.swiping() && !t.wants_pointer([150.0, 216.0]));
}
