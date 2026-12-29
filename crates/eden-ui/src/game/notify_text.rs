//! The client's `NotifyText` window: the mission's blurb lines
//! (`379 BlurbFinalize` over `431`'s text buffer), one at a time in the
//! middle of the screen's top.
//!
//! | Part | What |
//! |---|---|
//! | [`NotifyTextWindow`] | `NotifyText`, title `0xca3b`, a queue of lines; its default place `262,200 500×100 t` |
//! | [`NotifyTextWindow::add`] | queues a line |
//! | a line | centred both ways, several lines, text style 8, outline, colour `0xf0f0f0`; no mouse; starts invisible |
//! | [`shown_secs`] | the current line only, once its text resolves: its reading time `t`, fade in over 1 s, its time up at `max(t + 1, 4)` |
//! | the time up | fade out over 1 s and go; the next one shows |
//! | the layout | each line is as tall as its wrapped text at the window's width |
//!
//! Assumed (as for the Hint window): the queue's items sit at the window's top
//! at its width.

use eden_client::qol::hints::{FADE, HintQueue, Step, reading_time};
use eden_client::ui_art::RunContent;

use super::layout::frame_flags::TOP;
use super::measure::{Measure, label_size};
use super::text::{LabelText, LayoutFlags, effect};
use super::tree::{FADE_DESTROY, FADE_FROM_SOURCE};
use super::widgets::label::Label;
use super::{Control, DrawList, FrameId, FrameSpec, FrameView, Rect, Resources, TextSource, Tree};

/// The window's name and code.
pub const WINDOW_NAME: &str = "NotifyText";
/// See [`WINDOW_NAME`].
pub const WINDOW_CODE: u32 = 0x6d;
/// Its default top-left and size (`[GmView]`, 1024 × 768; `t`: centred
/// across).
pub const WINDOW_RECT: Rect = Rect {
    x: 262.0,
    y: 200.0,
    w: 500.0,
    h: 100.0,
};
/// The text's default style.
pub const TEXT_STYLE: u32 = 8;
/// The text's colour.
pub const TEXT_COLOUR: [u8; 4] = [0xf0, 0xf0, 0xf0, 0xff];
/// The least time shown, seconds.
pub const MIN_SHOWN: f32 = 4.0;
/// Seconds a line waits on a text that never resolves before it shows for
/// an empty text's reading time (Eden's own, as the Hint window's).
pub const TEXT_WAIT: f64 = 5.0;

/// How long a text of reading time `reading` shows.
#[must_use]
pub fn shown_secs(reading: f32) -> f32 {
    (reading + FADE).max(MIN_SHOWN)
}

/// The window's empty frame.
#[derive(Debug, Default)]
struct Area;

impl Control for Area {
    fn kind(&self) -> &'static str {
        "notify_text_window"
    }

    fn draw(&self, _view: &FrameView<'_>, _out: &mut DrawList, _res: &mut Resources) {}
}

/// One line's frame.
#[derive(Debug)]
struct Item {
    id: u32,
    frame: FrameId,
    text: LabelText,
    /// When its time is up, once shown.
    out_at: Option<f64>,
    /// Current, waiting on its text for the reading time.
    waiting: bool,
    waiting_since: f64,
}

/// What happened to a line this frame, for the host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotifyTextEvent {
    /// Shown (its fade in began).
    Shown(u32),
    /// Its frame is gone.
    Gone(u32),
}

/// The `NotifyText` window.
#[derive(Debug)]
pub struct NotifyTextWindow {
    /// The window frame.
    pub window: FrameId,
    queue: HintQueue,
    items: Vec<Item>,
    /// The next line's id.
    next: u32,
    /// Seconds since the window opened.
    t: f64,
}

impl NotifyTextWindow {
    /// The window at its default place over the root.
    pub fn open(tree: &mut Tree) -> Self {
        let root = tree.root();
        let screen = tree.rect(root).unwrap_or_default();
        let rect = Rect::new(
            ((screen.w - WINDOW_RECT.w) * 0.5).trunc().max(0.0),
            WINDOW_RECT.y,
            WINDOW_RECT.w,
            WINDOW_RECT.h,
        );
        let window = tree.add_anchored(root, FrameSpec::new(rect, Box::new(Area)), TOP);
        tree.set_identity(window, Some(WINDOW_CODE), Some(WINDOW_NAME));
        tree.set_mouse_enabled(window, false);
        // Its saved row, preference-window id `0x12`.
        tree.set_hud_key(window, super::layout::hud::NOTIFY_TEXT);
        Self {
            window,
            queue: HintQueue::default(),
            items: Vec::new(),
            next: 1,
            t: 0.0,
        }
    }

    /// One line queued (hidden until it is current and its text resolves);
    /// its id.
    pub fn add(&mut self, tree: &mut Tree, text: LabelText) -> u32 {
        let id = self.next;
        self.next = self.next.wrapping_add(1).max(1);
        let label = Label::new(
            text.clone(),
            TextSource::Runtime,
            TEXT_STYLE,
            effect::OUTLINE,
            LayoutFlags(LayoutFlags::H_CENTRE | LayoutFlags::V_CENTRE),
        )
        .with_colour(TEXT_COLOUR);
        let frame = tree.add(
            self.window,
            FrameSpec::new(Rect::new(0.0, 0.0, WINDOW_RECT.w, 0.0), Box::new(label)),
        );
        tree.set_mouse_enabled(frame, false);
        tree.set_opacity(frame, 0.0);
        self.items.push(Item {
            id,
            frame,
            text,
            out_at: None,
            waiting: false,
            waiting_since: 0.0,
        });
        let (_, steps) = self.queue.add(id);
        self.run(tree, &steps);
        id
    }

    fn run(&mut self, tree: &mut Tree, steps: &[Step]) {
        for &step in steps {
            match step {
                Step::Show(id) => {
                    let t = self.t;
                    if let Some(i) = self.items.iter_mut().find(|i| i.id == id) {
                        i.waiting = true;
                        i.waiting_since = t;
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

    /// The lines' frames, in arrival order (a probe).
    #[must_use]
    pub fn frames(&self) -> Vec<(u32, FrameId)> {
        self.items.iter().map(|i| (i.id, i.frame)).collect()
    }

    /// The current line (a probe).
    #[must_use]
    pub const fn current(&self) -> Option<u32> {
        self.queue.current()
    }

    /// Whether a line is queued or shown.
    #[must_use]
    pub fn busy(&self) -> bool {
        !self.items.is_empty()
    }

    /// Runs the timers `dt` seconds on: the current line whose text resolved
    /// shows; a line whose time is up fades out and the next is current; a gone
    /// frame frees its id.
    pub fn advance(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        dt: f32,
    ) -> Vec<NotifyTextEvent> {
        self.t += f64::from(dt.max(0.0));
        let t = self.t;
        let mut events = Vec::new();
        // Lines whose time is up first: the next line is current this frame.
        let due: Vec<u32> = self
            .items
            .iter()
            .filter(|i| i.out_at.is_some_and(|at| t >= at))
            .map(|i| i.id)
            .collect();
        for id in due {
            let steps = self.queue.expire(id);
            self.run(tree, &steps);
        }
        for i in &mut self.items {
            if !i.waiting {
                continue;
            }
            let len = i.text.resolve(res).map(|(now, _)| {
                now.rich()
                    .runs
                    .iter()
                    .map(|r| match &r.content {
                        RunContent::Text(c) => c.len(),
                        RunContent::Slot(_) => 0,
                    })
                    .sum::<usize>()
            });
            let len = len.or_else(|| (t - i.waiting_since >= TEXT_WAIT).then_some(0));
            if let Some(len) = len {
                i.waiting = false;
                tree.fade(i.frame, 0.0, 1.0, FADE, FADE_FROM_SOURCE);
                i.out_at = Some(t + f64::from(shown_secs(reading_time(len))));
                events.push(NotifyTextEvent::Shown(i.id));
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
            events.push(NotifyTextEvent::Gone(id));
        }
        events
    }

    /// Sizes each line to its text's wrapped height at the window's width, at
    /// the window's top.
    pub fn layout(&self, tree: &mut Tree, res: &mut Resources) {
        let scale = *tree.scale();
        let w = tree.rect(self.window).map_or(WINDOW_RECT.w, |r| r.w);
        for i in &self.items {
            let h = label_size(
                res,
                &scale,
                &i.text,
                &[],
                Measure::wrapped(TEXT_STYLE, w).effects(effect::OUTLINE),
            )
            .map_or(0.0, |s| s[1]);
            let r = Rect::new(0.0, 0.0, w, h);
            if tree.rect(i.frame) != Some(r) {
                tree.set_rect(i.frame, r);
            }
        }
    }

    /// The window and its lines removed.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

#[cfg(test)]
mod tests;
