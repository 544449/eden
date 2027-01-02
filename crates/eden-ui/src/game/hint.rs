//! The Hint window (the queue and timing rules are `eden_client::qol::hints`').
//!
//! - [`HintWindow`]: `"Hint"`, title `0x2e5`, the queue of hints; its default
//!   place is `10,135 250×200 lt`.
//! - The chrome: the nine-slice 151817 (cyan; 344369 / 151819 are the red
//!   styles, unused by hints) over the hint; the close box (✕ list 151818,
//!   16 × 16 cells of a 32 × 16 sheet, cell 1 hot) 2 in from the right and 10
//!   down; a border of 10 left and right, 12 below, 26 above with the box (12
//!   without).
//! - The layout: the image (96 × 96; a skill badge is 64 × 64) at the content's
//!   top, left when the window's centre is left of the screen's, else right; 4
//!   off that side; the text (multi-line, style 7, ignores the mouse) at the
//!   top, filling across. A hint is as tall as the taller of text and image.
//! - The timers: a hint fades in over 1 s; at its duration + 1 it fades out
//!   over 1 s and goes.
//!
//! **Assumed**: the close box sits in the 26-unit edge, so that edge is the top;
//! the queue's items sit at the window's top-left at its width; the reading
//! time counts the resolved text's characters.

use eden_client::qol::hints::{FADE, Hint, HintQueue, Step, TEXT_STYLE, reading_time, shown_for};
use eden_client::ui_art::RunContent;

use super::measure::{Measure, label_size};
use super::skin::{self, ImageCell};
use super::text::{LabelText, LayoutFlags};
use super::tree::{FADE_DESTROY, FADE_FROM_SOURCE};
use super::widgets::label::Label;
use super::{
    Blend, Control, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, Notify, Rect, Resources,
    TextSource, Tree, Unit,
};

/// The window's name and code.
pub const WINDOW_NAME: &str = "Hint";
/// See [`WINDOW_NAME`].
pub const WINDOW_CODE: u32 = 0x6c;
/// Its default top-left and size (at 1024 × 768).
pub const WINDOW_RECT: Rect = Rect {
    x: 10.0,
    y: 135.0,
    w: 250.0,
    h: 200.0,
};
/// The least width a resize leaves.
const WIDTH_MIN: Unit = 250.0;
/// The chrome's nine-slice.
pub const SKIN: u32 = 151_817;
/// The close box's image list.
pub const CLOSE_LIST: u32 = 151_818;
/// The close box's side.
pub const CLOSE: Unit = 16.0;
/// The close box's inset from the right edge.
pub const CLOSE_RIGHT: Unit = 2.0;
/// The close box's inset from the top edge.
pub const CLOSE_TOP: Unit = 10.0;
/// The client border's left and right.
pub const BORDER_SIDE: Unit = 10.0;
/// The client border's bottom (and top without the close box).
pub const BORDER_EDGE: Unit = 12.0;
/// The client border's top with the close box.
pub const BORDER_CLOSE: Unit = 26.0;
/// The image's side.
pub const IMAGE: Unit = 96.0;
/// The gap the image leaves.
pub const IMAGE_GAP: Unit = 4.0;

/// The hint's frame: the chrome and the close box.
#[derive(Debug, Default)]
struct HintChrome;

impl HintChrome {
    /// The close box, frame-local.
    fn close_rect(w: Unit) -> Rect {
        Rect::new(w - CLOSE_RIGHT - CLOSE, CLOSE_TOP, CLOSE, CLOSE)
    }
}

impl Control for HintChrome {
    fn kind(&self) -> &'static str {
        "hint"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let r = view.rect;
        skin::nine_slice(out, res, SKIN, r, view.scale, [255; 4], Blend::Alpha);
        let close = Self::close_rect(r.w);
        let at = Rect::new(r.x + close.x, r.y + close.y, close.w, close.h);
        let hot = view
            .pointer
            .is_some_and(|[x, y]| x >= at.x && x < at.x + at.w && y >= at.y && y < at.y + at.h);
        let cell = ImageCell {
            index: u32::from(hot),
            cell: [16, 16],
            sheet: [32, 16],
        };
        skin::image(
            out,
            res,
            CLOSE_LIST,
            Some(cell),
            at,
            view.scale,
            [255; 4],
            Blend::Alpha,
        );
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        let FrameEvent::Press([x, y]) = ev else {
            return None;
        };
        let c = Self::close_rect(view.rect.w);
        (x >= c.x && x < c.x + c.w && y >= c.y && y < c.y + c.h)
            .then_some(Notify::CloseClicked(view.id))
    }
}

/// The hint's image (a server-chosen file id; one that will not read draws
/// nothing).
#[derive(Debug)]
struct HintImage {
    file: u32,
}

impl Control for HintImage {
    fn kind(&self) -> &'static str {
        "hint_image"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        skin::image(
            out,
            res,
            self.file,
            None,
            view.rect,
            view.scale,
            [255; 4],
            Blend::Alpha,
        );
    }
}

/// The window's empty frame.
#[derive(Debug, Default)]
struct Area;

impl Control for Area {
    fn kind(&self) -> &'static str {
        "hint_window"
    }

    fn draw(&self, _view: &FrameView<'_>, _out: &mut DrawList, _res: &mut Resources) {}
}

/// One hint's frame.
#[derive(Debug)]
struct Item {
    id: u32,
    frame: FrameId,
    text: Option<(FrameId, LabelText)>,
    image: Option<FrameId>,
    /// `None`: the text's reading time, once resolved.
    duration: Option<f32>,
    /// When its time is up, once shown.
    out_at: Option<f64>,
    /// Waiting on its text for the reading time.
    waiting: bool,
    /// When it began waiting on its text (the window's clock).
    waiting_since: f64,
}

/// Seconds a hint waits on a text that never arrives before it shows for an
/// empty text's reading time and leaves the queue (Eden's own), so later hints
/// are not stuck behind it.
pub const TEXT_WAIT: f64 = 5.0;

/// What happened to a hint this frame, for the host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HintEvent {
    /// Shown (its fade in began).
    Shown(u32),
    /// Its frame is gone.
    Gone(u32),
}

/// The Hint window.
#[derive(Debug)]
pub struct HintWindow {
    /// The window frame.
    pub window: FrameId,
    queue: HintQueue,
    items: Vec<Item>,
    /// Seconds since the window opened. `f64`: the window lives for the
    /// session, and an `f32` stops taking a frame's `dt` after about 36 hours.
    t: f64,
}

/// When a hint shown at `t` for `secs` runs out ([`shown_for`]'s span, added
/// to the window's `f64` clock).
fn expires_at(t: f64, secs: f32) -> f64 {
    t + f64::from(shown_for(0.0, secs))
}

impl HintWindow {
    /// The window at its default place over `parent`.
    pub fn open(tree: &mut Tree, parent: FrameId) -> Self {
        let window = tree.add(parent, FrameSpec::new(WINDOW_RECT, Box::new(Area)));
        tree.set_identity(window, Some(WINDOW_CODE), Some(WINDOW_NAME));
        // Its saved place.
        tree.set_hud_key(window, super::layout::hud::HINT);
        tree.set_mouse_enabled(window, false);
        Self {
            window,
            queue: HintQueue::default(),
            items: Vec::new(),
            t: 0.0,
        }
    }

    /// Adds a hint: one whose id is still there is dropped (`false`); else its
    /// frame is made hidden (opacity 0) and queued.
    pub fn add(&mut self, tree: &mut Tree, hint: &Hint, text: Option<LabelText>) -> bool {
        let (added, steps) = self.queue.add(hint.id);
        if !added {
            return false;
        }
        let w = WINDOW_RECT.w;
        let frame = tree.add(
            self.window,
            FrameSpec::new(
                Rect::new(0.0, 0.0, w, BORDER_CLOSE + BORDER_EDGE),
                Box::new(HintChrome),
            ),
        );
        tree.set_opacity(frame, 0.0);
        let text = text.map(|t| {
            let label = Label::new(
                t.clone(),
                TextSource::Runtime,
                TEXT_STYLE,
                0,
                LayoutFlags(0),
            );
            let id = tree.add(frame, FrameSpec::new(Rect::default(), Box::new(label)));
            tree.set_mouse_enabled(id, false);
            (id, t)
        });
        let image = hint.image_file().map(|file| {
            let id = tree.add(
                frame,
                FrameSpec::new(
                    Rect::new(0.0, 0.0, IMAGE, IMAGE),
                    Box::new(HintImage { file }),
                ),
            );
            tree.set_mouse_enabled(id, false);
            id
        });
        self.items.push(Item {
            id: hint.id,
            frame,
            text,
            image,
            duration: hint.duration(),
            out_at: None,
            waiting: false,
            waiting_since: 0.0,
        });
        self.run(tree, &steps);
        true
    }

    /// `123 HintCancel(id)`.
    pub fn cancel(&mut self, tree: &mut Tree, id: u32) {
        let steps = self.queue.cancel(id);
        self.run(tree, &steps);
    }

    /// A close box press (`Notify::CloseClicked` on a hint): `true` when it
    /// was one of this window's.
    pub fn close_clicked(&mut self, tree: &mut Tree, frame: FrameId) -> bool {
        let Some(id) = self.items.iter().find(|i| i.frame == frame).map(|i| i.id) else {
            return false;
        };
        let steps = self.queue.close(id);
        self.run(tree, &steps);
        true
    }

    fn run(&mut self, tree: &mut Tree, steps: &[Step]) {
        for &step in steps {
            match step {
                Step::Show(id) => {
                    let t = self.t;
                    if let Some(i) = self.items.iter_mut().find(|i| i.id == id) {
                        if let Some(d) = i.duration {
                            tree.fade(i.frame, 0.0, 1.0, FADE, FADE_FROM_SOURCE);
                            i.out_at = Some(expires_at(t, d));
                        } else {
                            i.waiting = true;
                            i.waiting_since = t;
                        }
                    }
                }
                Step::FadeOut(id) => {
                    if let Some(i) = self.items.iter_mut().find(|i| i.id == id) {
                        i.out_at = None;
                        i.waiting = false;
                        tree.fade(i.frame, 1.0, 0.0, FADE, FADE_DESTROY);
                    }
                }
                Step::Remove(id) => {
                    if let Some(i) = self.items.iter().find(|i| i.id == id) {
                        tree.remove(i.frame);
                    }
                }
            }
        }
    }

    /// The hints' frames, in arrival order (a probe).
    #[must_use]
    pub fn frames(&self) -> Vec<(u32, FrameId)> {
        self.items.iter().map(|i| (i.id, i.frame)).collect()
    }

    /// The current hint (a probe).
    #[must_use]
    pub const fn current(&self) -> Option<u32> {
        self.queue.current()
    }

    /// Runs the timers `dt` seconds on: a waiting hint whose text resolved
    /// takes its reading time; a hint whose time is up fades out and the next
    /// shows; a gone frame frees its id.
    pub fn advance(&mut self, tree: &mut Tree, res: &mut Resources, dt: f32) -> Vec<HintEvent> {
        self.t += f64::from(dt.max(0.0));
        let t = self.t;
        let mut events = Vec::new();
        for i in &mut self.items {
            if !i.waiting {
                continue;
            }
            let len = i
                .text
                .as_ref()
                .and_then(|(_, l)| l.resolve(res))
                .map(|(now, _)| {
                    now.rich()
                        .runs
                        .iter()
                        .map(|r| match &r.content {
                            RunContent::Text(c) => c.len(),
                            RunContent::Slot(_) => 0,
                        })
                        .sum::<usize>()
                });
            // A text still missing after [`TEXT_WAIT`] reads as empty.
            let len = match (&i.text, len) {
                (None, _) => Some(0),
                (Some(_), None) if t - i.waiting_since >= TEXT_WAIT => Some(0),
                (Some(_), l) => l,
            };
            if let Some(len) = len {
                i.waiting = false;
                tree.fade(i.frame, 0.0, 1.0, FADE, FADE_FROM_SOURCE);
                i.out_at = Some(expires_at(t, reading_time(len)));
                events.push(HintEvent::Shown(i.id));
            }
        }
        let due: Vec<u32> = self
            .items
            .iter()
            .filter(|i| i.out_at.is_some_and(|at| t >= at))
            .map(|i| i.id)
            .collect();
        for id in due {
            let steps = self.queue.expire(id);
            self.run(tree, &steps);
            for s in steps {
                if let Step::Show(n) = s
                    && self.items.iter().any(|i| i.id == n && !i.waiting)
                {
                    events.push(HintEvent::Shown(n));
                }
            }
        }
        let gone: Vec<u32> = self
            .items
            .iter()
            .filter(|i| tree.rect(i.frame).is_none())
            .map(|i| i.id)
            .collect();
        for id in gone {
            self.queue.gone(id);
            self.items.retain(|i| i.id != id);
            events.push(HintEvent::Gone(id));
        }
        events
    }

    /// Lays out each hint: the image at the top (left on the screen's left
    /// half), the text beside it, the hint as tall as the taller plus the
    /// border.
    pub fn layout(&self, tree: &mut Tree, res: &mut Resources) {
        let scale = *tree.scale();
        let left_half = tree
            .abs_rect(self.window)
            .is_some_and(|r| r.x + r.w * 0.5 < scale.screen[0] * 0.5);
        let w = tree
            .rect(self.window)
            .map_or(WINDOW_RECT.w, |r| r.w.max(WIDTH_MIN));
        for i in &self.items {
            let inner_w = w - 2.0 * BORDER_SIDE;
            let side = if i.image.is_some() {
                IMAGE + IMAGE_GAP
            } else {
                0.0
            };
            let text_w = (inner_w - side).max(0.0);
            let text_x = BORDER_SIDE + if left_half { side } else { 0.0 };
            let text_h = i.text.as_ref().map_or(0.0, |(_, l)| {
                label_size(res, &scale, l, &[], Measure::wrapped(TEXT_STYLE, text_w))
                    .map_or(0.0, |s| s[1])
            });
            let image_h = if i.image.is_some() { IMAGE } else { 0.0 };
            let h = BORDER_CLOSE + text_h.max(image_h) + BORDER_EDGE;
            let place = |tree: &mut Tree, id: FrameId, r: Rect| {
                if tree.rect(id) != Some(r) {
                    tree.set_rect(id, r);
                }
            };
            place(tree, i.frame, Rect::new(0.0, 0.0, w, h));
            if let Some((id, _)) = i.text {
                place(tree, id, Rect::new(text_x, BORDER_CLOSE, text_w, text_h));
            }
            if let Some(id) = i.image {
                let x = if left_half {
                    BORDER_SIDE
                } else {
                    w - BORDER_SIDE - IMAGE
                };
                place(tree, id, Rect::new(x, BORDER_CLOSE, IMAGE, IMAGE));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

    use super::*;
    use eden_client::ui_art::RichText;

    fn res() -> Resources {
        crate::game::test_support::stepped_resources()
    }

    fn hint(id: u32, ms: u32, image: u32) -> Hint {
        Hint {
            id,
            text: Vec::new(),
            image,
            duration_ms: ms,
            point: 0,
        }
    }

    #[allow(
        clippy::unnecessary_wraps,
        reason = "the view's optional text, always set here"
    )]
    fn text(s: &str) -> Option<LabelText> {
        Some(LabelText::Authored(RichText::from_text(s)))
    }

    /// A hint fades in, holds its duration, fades out and goes, and the
    /// next one waiting shows then. Fails when the time runs out at the duration
    /// without the fade's second.
    #[test]
    fn hints_show_in_turn_for_their_duration() {
        let mut res = res();
        let mut t = crate::game::test_support::stepped_tree([1280, 800]);
        let root = t.root();
        let mut w = HintWindow::open(&mut t, root);
        assert!(w.add(&mut t, &hint(1, 2000, 0), text("one")));
        assert!(w.add(&mut t, &hint(2, 2000, 0), text("two")));
        assert!(
            !w.add(&mut t, &hint(1, 2000, 0), text("again")),
            "id still there"
        );
        let f1 = w.frames()[0].1;
        assert!(t.is_fading(f1));
        // As wide as its window is made, no narrower than its least.
        for (width, drawn) in [(400.0, 400.0), (100.0, WIDTH_MIN)] {
            t.set_rect(w.window, Rect::new(10.0, 135.0, width, 200.0));
            w.layout(&mut t, &mut res);
            assert_eq!(t.rect(f1).map(|r| r.w), Some(drawn));
        }
        let mut step = |w: &mut HintWindow, t: &mut Tree, s: f32| {
            let e = w.advance(t, &mut res, s);
            t.advance(s);
            e
        };
        step(&mut w, &mut t, 2.9);
        assert_eq!(w.current(), Some(1));
        let e = step(&mut w, &mut t, 0.1);
        assert_eq!(e, [HintEvent::Shown(2)], "out at 2 + 1 s, the next shows");
        assert!(t.is_fading(f1));
        step(&mut w, &mut t, 1.1);
        let e = step(&mut w, &mut t, 0.0);
        assert!(e.contains(&HintEvent::Gone(1)) || t.rect(f1).is_none());
    }

    /// After about 36 hours open (2^17 s), a 150 fps frame's `dt` still moves
    /// the clock, so a hint still runs out. Fails with an `f32` clock: the
    /// frame's `dt` is under half its step and is lost.
    #[test]
    fn a_hint_still_runs_out_after_a_long_session() {
        let mut res = res();
        let mut t = crate::game::test_support::stepped_tree([1280, 800]);
        let root = t.root();
        let mut w = HintWindow::open(&mut t, root);
        w.t = f64::from(1u32 << 17);
        assert!(w.add(&mut t, &hint(1, 2000, 0), text("one")));
        assert_eq!(w.current(), Some(1));
        for _ in 0..150 * 10 {
            w.advance(&mut t, &mut res, 1.0 / 150.0);
        }
        assert_eq!(w.current(), None, "ten seconds later");
    }

    /// A hint with no duration waits for its text, then stays its reading
    /// time (`len · 0.075 + 1`, plus the fade's second); the close box
    /// closes it; the layout puts the image on the screen's left side, the
    /// text beside it. Fails when the reading time is not added.
    #[test]
    fn a_hint_reads_for_its_length_and_closes_by_its_box() {
        let mut res = res();
        let mut t = crate::game::test_support::stepped_tree([1280, 800]);
        let root = t.root();
        let mut w = HintWindow::open(&mut t, root);
        w.add(
            &mut t,
            &hint(3, 0, 1234),
            text("abcdefghijklmnopqrstuvwxyzabcdefghijklmn"),
        );
        let f = w.frames()[0].1;
        assert!(!t.is_fading(f), "waits for its text");
        assert_eq!(w.advance(&mut t, &mut res, 0.0), [HintEvent::Shown(3)]);
        w.advance(&mut t, &mut res, 4.9);
        assert_eq!(w.current(), Some(3), "4 s of reading + 1");
        w.advance(&mut t, &mut res, 0.2);
        assert_eq!(w.current(), None);
        w.add(&mut t, &hint(4, 1000, 1234), text("x"));
        w.layout(&mut t, &mut res);
        let (_, f4) = *w.frames().last().expect("hint 4");
        let image = w.items.last().and_then(|i| i.image).expect("image");
        assert_eq!(t.rect(image).map(|r| r.x), Some(BORDER_SIDE), "left half");
        assert!(w.close_clicked(&mut t, f4));
        assert!(t.rect(f4).is_none());
        assert_eq!(w.current(), None);
    }

    /// A hint whose text never arrives waits [`TEXT_WAIT`], shows for an
    /// empty text's reading time, then leaves and the next hint shows.
    /// **Fails if** it waits forever (the next hint never shows).
    #[test]
    fn a_hint_whose_text_never_arrives_lets_the_next_one_show() {
        let mut res = res();
        let mut t = crate::game::test_support::stepped_tree([1280, 800]);
        let root = t.root();
        let mut w = HintWindow::open(&mut t, root);
        w.add(&mut t, &hint(5, 0, 0), Some(LabelText::client(0x7fff_0001)));
        w.add(&mut t, &hint(6, 1000, 0), text("next"));
        assert!(w.advance(&mut t, &mut res, 4.9).is_empty(), "still waiting");
        assert_eq!(w.current(), Some(5));
        assert_eq!(w.advance(&mut t, &mut res, 0.2), [HintEvent::Shown(5)]);
        let mut shown = Vec::new();
        for _ in 0..25 {
            shown.extend(w.advance(&mut t, &mut res, 0.1));
        }
        assert!(shown.contains(&HintEvent::Shown(6)), "{shown:?}");
        assert_eq!(w.current(), Some(6));
    }
}
