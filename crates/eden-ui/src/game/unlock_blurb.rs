//! The unlock blurb ("Hero Unlocked!"), shown in the `UnlockBlurb` window.
//!
//! - [`UnlockBlurbWindow`]: the window, placed by
//!   `[GmView-Popup] UnlockBlurb = 10, 135, 400, 100, lzt` (the forms file
//!   96337); each unlock queues a blurb.
//! - The chrome: the tip frame with its close box, [`super::agent_dialogue`]'s.
//! - The parts: the title (multi-line, text style 9), the name (style 8, colour
//!   `0xffffeab8`), the description (style 0), none taking the mouse; they
//!   start at opacity 0.
//! - [`UnlockBlurb::hero`]: title string `0xd9e9`, name and description the
//!   hero's; the portrait a bordered 3D model of the hero's head.
//! - [`UnlockBlurbWindow::layout`]: the icon 64 × 64 at the top left, 8 off the
//!   left; the title across the top, then 2; the name, then a
//!   default-text-height line; the description fills. Width the widest of the
//!   title, the name and the description wrapped at `max(title, name, 200)`,
//!   plus `64 + 8`; height `max(title + name + 4 + line + description, 64)`.
//! - The timers: holds `max(reading_time(description), 6)`; fade in over 1 s,
//!   the timer at that + 1, the chat line, no sound; fades out over 1 s and
//!   goes; a newer blurb does not cut it.
//!
//! Assumed: the queued blurbs sit at the window's top-left at their native size; the
//! close box takes the blurb away at once, as the agent
//! dialogue's; the frame's border is added to the content's size.

use eden_client::agent_dialogue::FADE;
use eden_client::qol::hints::{HintQueue, Step, reading_time};
use eden_client::ui_art::RunContent;
use eden_client::ui_strings::StringKey;

use super::agent_dialogue::{Area, BORDER, DialogueChrome, DialoguePortrait, set_doll};
use super::layout::FramePosition;
use super::layout::frame_flags::{LEFT, TOP};
use super::measure::{Measure, label_size};
use super::strings::TextSlot;
use super::text::{LabelText, LayoutFlags};
use super::tree::{FADE_DESTROY, FADE_FROM_SOURCE};
use super::widgets::label::Label;
use super::{FrameId, FrameSpec, Rect, Resources, TextSource, Tree, Unit, ViewportId};

/// `[GmView-Popup] UnlockBlurb` (1024 × 768, `lzt`).
pub const WINDOW_RECT: Rect = Rect {
    x: 10.0,
    y: 135.0,
    w: 400.0,
    h: 100.0,
};
/// The window's code and name.
pub const WINDOW_CODE: u32 = 0x6e;
/// See [`WINDOW_CODE`].
pub const WINDOW_NAME: &str = "UnlockBlurb";
/// The hero blurb's title, string `0xd9e9`: "Hero Unlocked!".
pub const HERO_TITLE: u32 = 0xd9e9;
/// The chat line's template for a hero.
pub const HERO_CHAT: u32 = 0xd9ea;
/// The title's text style.
pub const TITLE_STYLE: u32 = 9;
/// The name's text style and colour (`0xffffeab8`).
pub const NAME_STYLE: u32 = 8;
const NAME_COLOUR: [u8; 4] = [0xff, 0xea, 0xb8, 0xff];
/// The description's text style.
pub const DESC_STYLE: u32 = 0;
/// The icon's side.
pub const ICON: Unit = 64.0;
/// The gap the icon leaves.
pub const ICON_GAP: Unit = 8.0;
/// Below the title.
const TITLE_GAP: Unit = 2.0;
/// The gap between the title and name rows in the asked size.
const QUERY_HEAD_GAP: Unit = 4.0;
/// The description wraps at least this wide.
pub const DESC_MIN_WRAP: Unit = 200.0;
/// The least time a blurb holds, seconds.
pub const MIN_SECS: f32 = 6.0;

/// One unlock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnlockBlurb {
    /// The title.
    pub title: StringKey,
    /// The name.
    pub name: StringKey,
    /// The description.
    pub desc: StringKey,
    /// The portrait's scene, if any.
    pub doll: Option<ViewportId>,
}

impl UnlockBlurb {
    /// A hero's blurb: "Hero Unlocked!", the hero's name and description.
    #[must_use]
    pub const fn hero(name: StringKey, desc: StringKey, doll: Option<ViewportId>) -> Self {
        Self {
            title: StringKey::Id(HERO_TITLE),
            name,
            desc,
            doll,
        }
    }
}

/// `max(reading_time(description), 6)`.
#[must_use]
pub fn blurb_secs(desc_units: usize) -> f32 {
    reading_time(desc_units).max(MIN_SECS)
}

#[derive(Debug)]
struct Item {
    id: u32,
    frame: FrameId,
    title: (FrameId, LabelText),
    name: (FrameId, LabelText),
    desc: (FrameId, LabelText),
    icon: FrameId,
    doll: Option<ViewportId>,
    secs: Option<f32>,
    out_at: Option<f32>,
    waiting: bool,
}

/// What happened to a blurb this frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlurbEvent {
    /// Shown: the host writes the chat line.
    Shown(u32),
    /// Its frame is gone.
    Gone(u32),
}

/// The `UnlockBlurb` window.
#[derive(Debug)]
pub struct UnlockBlurbWindow {
    /// The window frame.
    pub window: FrameId,
    queue: HintQueue,
    items: Vec<Item>,
    next: u32,
    t: f32,
}

/// One blurb's probe: its frame and description rects and the description's
/// measured size ([`UnlockBlurbWindow::probe`]).
pub type BlurbProbe = (Option<Rect>, Option<Rect>, Option<[Unit; 2]>);

impl UnlockBlurbWindow {
    /// The window at its form's place over the root.
    pub fn open(tree: &mut Tree) -> Self {
        let root = tree.root();
        let window = tree.add_anchored(
            root,
            FrameSpec::new(WINDOW_RECT, Box::new(Area)),
            LEFT | TOP,
        );
        tree.set_identity(window, Some(WINDOW_CODE), Some(WINDOW_NAME));
        tree.set_mouse_enabled(window, false);
        Self {
            window,
            queue: HintQueue::default(),
            items: Vec::new(),
            next: 1,
            t: 0.0,
        }
    }

    /// A blurb queued (hidden, opacity 0); it shows when it is
    /// current and its description has resolved. Its id.
    pub fn add(&mut self, tree: &mut Tree, blurb: &UnlockBlurb) -> u32 {
        let id = self.next;
        self.next = self.next.wrapping_add(1).max(1);
        let (_, steps) = self.queue.add(id);
        let frame = tree.add(
            self.window,
            FrameSpec::new(
                Rect::new(0.0, 0.0, WINDOW_RECT.w, WINDOW_RECT.h),
                Box::new(DialogueChrome::default()),
            ),
        );
        tree.set_opacity(frame, 0.0);
        let label = |tree: &mut Tree, key: StringKey, style: u32, colour: Option<[u8; 4]>| {
            let text = LabelText::Client(TextSlot::new(key));
            let mut l = Label::new(text.clone(), TextSource::Runtime, style, 0, LayoutFlags(0));
            if let Some(c) = colour {
                l = l.with_colour(c);
            }
            let id = tree.add(frame, FrameSpec::new(Rect::default(), Box::new(l)));
            tree.set_mouse_enabled(id, false);
            (id, text)
        };
        let title = label(tree, blurb.title, TITLE_STYLE, None);
        let name = label(tree, blurb.name, NAME_STYLE, Some(NAME_COLOUR));
        let desc = label(tree, blurb.desc, DESC_STYLE, None);
        let icon = tree.add(
            frame,
            FrameSpec::new(
                Rect::new(0.0, 0.0, ICON, ICON),
                Box::new(DialoguePortrait { doll: None }),
            ),
        );
        tree.set_mouse_enabled(icon, false);
        self.items.push(Item {
            id,
            frame,
            title,
            name,
            desc,
            icon,
            doll: blurb.doll,
            secs: None,
            out_at: None,
            waiting: false,
        });
        self.run(tree, &steps);
        id
    }

    /// A close box press: `true` when it was one of this window's.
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
                    if let Some(i) = self.items.iter_mut().find(|i| i.id == id) {
                        i.waiting = true;
                    }
                }
                Step::FadeOut(id) => {
                    if let Some(i) = self.items.iter_mut().find(|i| i.id == id) {
                        i.out_at = None;
                        i.waiting = false;
                        tree.fade(i.frame, 1.0, 0.0, FADE, FADE_DESTROY);
                        set_doll(tree, i.icon, None);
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

    /// The blurbs' frames, oldest first (a probe).
    #[must_use]
    pub fn frames(&self) -> Vec<(u32, FrameId)> {
        self.items.iter().map(|i| (i.id, i.frame)).collect()
    }

    /// Each blurb's frame and description rects and the description's
    /// measured size at its column (a probe).
    #[must_use]
    pub fn probe(&self, tree: &Tree, res: &mut Resources) -> Vec<BlurbProbe> {
        let scale = *tree.scale();
        self.items
            .iter()
            .map(|i| {
                let d = tree.rect(i.desc.0);
                let m = d.and_then(|r| {
                    label_size(
                        res,
                        &scale,
                        &i.desc.1,
                        &[],
                        Measure::wrapped(DESC_STYLE, r.w),
                    )
                });
                (tree.rect(i.frame), d, m)
            })
            .collect()
    }

    /// The current blurb (a probe).
    #[must_use]
    pub const fn current(&self) -> Option<u32> {
        self.queue.current()
    }

    /// Runs the timers `dt` seconds on: a description that resolved takes
    /// its time; a current blurb with one shows; timer 0 fades it out and
    /// the next shows; a gone frame is dropped.
    pub fn advance(&mut self, tree: &mut Tree, res: &mut Resources, dt: f32) -> Vec<BlurbEvent> {
        self.t += dt.max(0.0);
        let mut events = Vec::new();
        for i in &mut self.items {
            if i.secs.is_none()
                && let Some((now, _)) = i.desc.1.resolve(res)
            {
                let len: usize = now
                    .rich()
                    .runs
                    .iter()
                    .map(|r| match &r.content {
                        RunContent::Text(c) => c.len(),
                        RunContent::Slot(_) => 0,
                    })
                    .sum();
                i.secs = Some(blurb_secs(len));
            }
        }
        self.activate_ready(tree, &mut events);
        let t = self.t;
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
        self.activate_ready(tree, &mut events);
        let gone: Vec<u32> = self
            .items
            .iter()
            .filter(|i| tree.rect(i.frame).is_none())
            .map(|i| i.id)
            .collect();
        for id in gone {
            self.queue.gone(id);
            self.items.retain(|i| i.id != id);
            events.push(BlurbEvent::Gone(id));
        }
        events
    }

    /// Shows each current blurb whose time is known: fade in over 1 s, timer 0
    /// at the time + 1.
    fn activate_ready(&mut self, tree: &mut Tree, events: &mut Vec<BlurbEvent>) {
        let t = self.t;
        for i in &mut self.items {
            if !i.waiting {
                continue;
            }
            let Some(secs) = i.secs else {
                continue;
            };
            i.waiting = false;
            tree.fade(i.frame, 0.0, 1.0, FADE, FADE_FROM_SOURCE);
            set_doll(tree, i.icon, i.doll);
            i.out_at = Some(t + secs + FADE);
            events.push(BlurbEvent::Shown(i.id));
        }
    }

    /// Sizes and places each blurb.
    pub fn layout(&self, tree: &mut Tree, res: &mut Resources) {
        let scale = *tree.scale();
        let line = super::screens::char_select::text_height(u32::MAX, &scale);
        let [left, top, right, bottom] = BORDER;
        let mut need = [WINDOW_RECT.w, WINDOW_RECT.h];
        for i in &self.items {
            // Measured through each label's own slot (the one that holds
            // its landed text).
            let mut size = |tree: &mut Tree, id: FrameId, m: Measure| {
                tree.control_mut::<Label>(id)
                    .and_then(|l| label_size(res, &scale, Label::text(l), &[], m))
                    .unwrap_or([0.0, line])
            };
            let [title_w, title_h] = size(tree, i.title.0, Measure::line(TITLE_STYLE));
            let [name_w, name_h] = size(tree, i.name.0, Measure::line(NAME_STYLE));
            let wrap = title_w.max(name_w).max(DESC_MIN_WRAP);
            let [desc_w, _] = size(tree, i.desc.0, Measure::wrapped(DESC_STYLE, wrap));
            let text_w = title_w.max(name_w).max(desc_w);
            // The description's height at the column it is drawn in.
            let [_, desc_h] = size(tree, i.desc.0, Measure::wrapped(DESC_STYLE, text_w));
            let content_h = (title_h + name_h + QUERY_HEAD_GAP + line + desc_h).max(ICON);
            let w = left + ICON + ICON_GAP + text_w + right;
            let h = top + content_h + bottom;
            let place = |tree: &mut Tree, id: FrameId, r: Rect| {
                if tree.rect(id) != Some(r) {
                    tree.set_rect(id, r);
                }
            };
            place(tree, i.frame, Rect::new(0.0, 0.0, w, h));
            place(tree, i.icon, Rect::new(left, top, ICON, ICON));
            let x = left + ICON + ICON_GAP;
            place(tree, i.title.0, Rect::new(x, top, text_w, title_h));
            let name_y = top + title_h + TITLE_GAP;
            place(tree, i.name.0, Rect::new(x, name_y, text_w, name_h));
            let desc_y = name_y + name_h + line;
            let desc_h = (h - bottom - desc_y).max(0.0);
            place(tree, i.desc.0, Rect::new(x, desc_y, text_w, desc_h));
            need = [need[0].max(w), need[1].max(h)];
        }
        // The window grows from its form's place to hold its
        // blurb (a long description at Level4 or Small ran past the
        // `400 × 100` form rect; Assumed: the client's window sizes to its
        // queued blurb).
        let want = Rect::new(WINDOW_RECT.x, WINDOW_RECT.y, need[0], need[1]);
        let parent = tree.parent(self.window).unwrap_or(self.window);
        let size = tree.content_size(parent);
        let position = FramePosition::from_rect(want, size, LEFT | TOP);
        if tree.rect(self.window).map(|r| [r.w, r.h]) != Some(need) {
            tree.set_position(self.window, position);
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

    use super::*;

    /// The time held is `max(reading time, 6)` (`len · 0.075 + 1`):
    /// a short description holds 6 s, a long one its reading time; a blurb
    /// is queued at the form's window and the close box takes it away.
    /// Fails without the 6 s floor.
    #[test]
    fn a_blurb_holds_its_reading_time_at_least_six_seconds() {
        assert!((blurb_secs(10) - MIN_SECS).abs() < 1e-6);
        assert!((blurb_secs(200) - 16.0).abs() < 1e-6);
        let mut tree = crate::game::test_support::stepped_tree([1024, 768]);
        let mut w = UnlockBlurbWindow::open(&mut tree);
        let id = w.add(
            &mut tree,
            &UnlockBlurb::hero(StringKey::Id(1), StringKey::Id(2), None),
        );
        assert_eq!(w.current(), Some(id));
        let frame = w.frames()[0].1;
        assert!(w.close_clicked(&mut tree, frame));
        assert!(tree.rect(frame).is_none());
    }
}
