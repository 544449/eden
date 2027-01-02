//! The agent dialogue panel, the dialogue frame of the two dialogue windows. The rules (the window,
//! the times, the cut) are `eden_client::agent_dialogue`'s; the queue is
//! `eden_client::qol::hints::HintQueue` (the same frame queue).
//!
//! - [`DialogueWindow`]: one window, a queue of items; `262,110 500x100`, centred across,
//!   top-locked.
//! - The item: the name (multi-line text, text style 8) and the line (style 7), neither takes
//!   the mouse; opacity 0 at first.
//! - `DialogueChrome`: the tooltip's box, the skin 143005 over the frame rect, the close box
//!   (list 134733, 16 × 16 cells of a 128 × 16 sheet) at `{x1−20, y1−20, x1−4, y1−4}` y-up;
//!   client border `{7, 9, 7, 20}` (left, bottom, right, top with the box).
//! - The portrait: a doll under a border (template 144524 on layer 9), the agent's model
//!   (appearance, composite and colour overrides), the posse dolls' head camera; its opacity
//!   follows the frame's.
//! - [`DialogueWindow::layout`]: the portrait 70 × 70 at the top, left or right, 4 off that
//!   side; the name across the top at its native height; a blank default-text-height line; the
//!   body across below; height `max(70, name + line + body)`.
//!
//! Assumed: the queue's items sit at the window's top-left at its width (as
//! `eden_ui::game::hint`); the reading time counts the resolved body's
//! characters. **Eden**: the close box's pressed cell is not drawn (cell 0
//! always); the portrait scene draws at full opacity during the fades.

use eden_client::agent_dialogue::{
    BODY_STYLE, Behind, CUT, FADE, NAME_STYLE, OPEN_SOUND, behind, reading_time, shown_secs,
};
use eden_client::qol::hints::{HintQueue, Step};
use eden_client::ui_art::RunContent;

use super::layout::frame_flags::TOP;
use super::measure::{Measure, label_size};
use super::skin::{self, ImageCell};
use super::text::{LabelText, LayoutFlags};
use super::tree::{FADE_DESTROY, FADE_FROM_SOURCE};
use super::widgets::label::Label;
use super::{
    Blend, Control, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, Notify, Rect, Resources,
    TextSource, Tree, UiSound, Unit, ViewportId, WindowKey,
};

/// The first dialogue window's code (the second's is `0x6a`).
pub const FIRST_CODE: u32 = 0x69;

/// The dialogue windows' rect (1024 × 768, top-locked).
pub const WINDOW_RECT: Rect = Rect {
    x: 262.0,
    y: 110.0,
    w: 500.0,
    h: 100.0,
};
/// The tooltip's skin.
pub const SKIN: u32 = super::widgets::tooltip::SKIN;
/// The close box's art.
pub const CLOSE_LIST: u32 = 134_733;
/// The close box's side.
pub const CLOSE: Unit = 16.0;
/// The close box's inset from the right and top edges.
pub const CLOSE_INSET: Unit = 4.0;
/// The client border, y down: left, top (with the close box), right,
/// bottom.
pub const BORDER: [Unit; 4] = [7.0, 20.0, 7.0, 9.0];
/// The portrait's side.
pub const PORTRAIT: Unit = 70.0;
/// The gap the portrait leaves.
pub const PORTRAIT_GAP: Unit = 4.0;
/// The border template over the portrait.
pub const PORTRAIT_BORDER: u32 = 144_524;

/// The item's frame: the tooltip box with its close box.
#[derive(Debug, Default)]
pub(crate) struct DialogueChrome {
    sounds: Vec<UiSound>,
}

impl DialogueChrome {
    /// The close box, frame-local (y down).
    fn close_rect(w: Unit) -> Rect {
        Rect::new(w - CLOSE_INSET - CLOSE, CLOSE_INSET, CLOSE, CLOSE)
    }
}

impl Control for DialogueChrome {
    fn kind(&self) -> &'static str {
        "agent_dialogue"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let r = super::widgets::tooltip::draw_box(out, res, view.rect, view.scale, [255; 4], None);
        let c = Self::close_rect(r.w);
        let at = Rect::new(r.x + c.x, r.y + c.y, c.w, c.h);
        let cell = ImageCell {
            index: 0,
            cell: [16, 16],
            sheet: [128, 16],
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

    fn take_sounds(&mut self, out: &mut Vec<UiSound>) {
        out.append(&mut self.sounds);
    }
}

/// The portrait: the speaker's doll scene under the 144524 border.
#[derive(Debug)]
pub(crate) struct DialoguePortrait {
    pub(crate) doll: Option<ViewportId>,
}

impl Control for DialoguePortrait {
    fn kind(&self) -> &'static str {
        "agent_dialogue_portrait"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        if let Some(id) = self.doll {
            out.push_viewport(id, view.scale.to_device(view.rect));
        }
        skin::nine_slice(
            out,
            res,
            PORTRAIT_BORDER,
            view.rect,
            view.scale,
            [255; 4],
            Blend::Alpha,
        );
    }
}

/// A portrait's scene, set while its item is shown and cleared
/// when it fades out, so one viewport is drawn once a frame.
pub(crate) fn set_doll(tree: &mut Tree, portrait: FrameId, doll: Option<ViewportId>) {
    if let Some(p) = tree.control_mut::<DialoguePortrait>(portrait) {
        p.doll = doll;
    }
}

/// The window's empty frame.
#[derive(Debug, Default)]
pub(crate) struct Area;

impl Control for Area {
    fn kind(&self) -> &'static str {
        "agent_dialogue_window"
    }

    fn draw(&self, _view: &FrameView<'_>, _out: &mut DrawList, _res: &mut Resources) {}
}

/// One dialogue's frame.
#[derive(Debug)]
struct Item {
    id: u32,
    agent: u32,
    frame: FrameId,
    name: (FrameId, LabelText),
    body: (FrameId, LabelText),
    portrait: FrameId,
    /// The portrait's scene, drawn only while this item is shown (else
    /// two items drawing one viewport failed the map frame).
    doll: Option<ViewportId>,
    right: bool,
    /// The body's reading time, once resolved.
    secs: Option<f32>,
    /// The showing's span, once shown.
    timer_secs: f32,
    /// When the showing runs out.
    out_at: Option<f64>,
    /// When it was shown.
    shown_at: Option<f64>,
    /// Current, waiting on its text.
    waiting: bool,
}

/// What happened to a dialogue this frame, for the host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DialogueEvent {
    /// Shown: the host writes the chat line.
    Shown {
        /// The item.
        id: u32,
        /// The speaker.
        agent: u32,
    },
    /// Its frame is gone.
    Gone(u32),
}

/// One of the two dialogue windows.
#[derive(Debug)]
pub struct DialogueWindow {
    /// The window frame.
    pub window: FrameId,
    /// Its placement key.
    key: WindowKey,
    queue: HintQueue,
    items: Vec<Item>,
    next: u32,
    /// Seconds since the window opened. `f64`: the window lives for the
    /// session, and an `f32` stops taking a frame's `dt` after about 36 hours.
    t: f64,
}

impl DialogueWindow {
    /// The window `code` (`0x69` / `0x6a`) at its default place over the
    /// root.
    pub fn open(tree: &mut Tree, code: u32, name: &'static str) -> Self {
        let root = tree.root();
        let screen = tree.rect(root).unwrap_or_default();
        let rect = Rect::new(
            ((screen.w - WINDOW_RECT.w) * 0.5).trunc().max(0.0),
            WINDOW_RECT.y,
            WINDOW_RECT.w,
            WINDOW_RECT.h,
        );
        let window = tree.add_anchored(root, FrameSpec::new(rect, Box::new(Area)), TOP);
        tree.set_identity(window, Some(code), Some(name));
        tree.set_mouse_enabled(window, false);
        // Its saved row, `0x00` / `0x01` by code.
        let key = if code == FIRST_CODE {
            super::layout::hud::NPC_DIALOGUE_1
        } else {
            super::layout::hud::NPC_DIALOGUE_2
        };
        tree.set_hud_key(window, key);
        Self {
            window,
            key,
            queue: HintQueue::default(),
            items: Vec::new(),
            next: 1,
            t: 0.0,
        }
    }

    /// A new item (hidden, opacity 0) queued; the current one, if any, is told, else the new one
    /// shows. Its id.
    pub fn add(
        &mut self,
        tree: &mut Tree,
        agent: u32,
        right: bool,
        name: LabelText,
        body: LabelText,
        doll: Option<ViewportId>,
    ) -> u32 {
        let id = self.next;
        self.next = self.next.wrapping_add(1).max(1);
        let current = self.queue.current();
        let (_, steps) = self.queue.add(id);
        let frame = tree.add(
            self.window,
            FrameSpec::new(
                Rect::new(0.0, 0.0, WINDOW_RECT.w, WINDOW_RECT.h),
                Box::new(DialogueChrome::default()),
            ),
        );
        tree.set_opacity(frame, 0.0);
        let label = |tree: &mut Tree, text: &LabelText, style: u32| {
            let l = Label::new(text.clone(), TextSource::Runtime, style, 0, LayoutFlags(0));
            let id = tree.add(frame, FrameSpec::new(Rect::default(), Box::new(l)));
            tree.set_mouse_enabled(id, false);
            id
        };
        let name_id = label(tree, &name, NAME_STYLE);
        let body_id = label(tree, &body, BODY_STYLE);
        let portrait = tree.add(
            frame,
            FrameSpec::new(
                Rect::new(0.0, 0.0, PORTRAIT, PORTRAIT),
                Box::new(DialoguePortrait { doll: None }),
            ),
        );
        tree.set_mouse_enabled(portrait, false);
        self.items.push(Item {
            id,
            agent,
            frame,
            name: (name_id, name),
            body: (body_id, body),
            portrait,
            doll,
            right,
            secs: None,
            timer_secs: 0.0,
            out_at: None,
            shown_at: None,
            waiting: false,
        });
        self.run(tree, &steps);
        if let Some(cur) = current {
            self.sibling_enqueued(tree, cur);
        }
        id
    }

    /// Another item was queued behind the current one.
    fn sibling_enqueued(&mut self, tree: &mut Tree, id: u32) {
        let t = self.t;
        let Some(i) = self.items.iter_mut().find(|i| i.id == id) else {
            return;
        };
        match behind(i.shown_at.map(|s| secs_f32(t - s)), i.timer_secs) {
            Behind::Now => {
                let steps = self.queue.expire(id);
                self.run(tree, &steps);
            }
            Behind::Cut(r) => {
                i.timer_secs = r;
                i.out_at = Some(t + f64::from(r));
            }
            Behind::Keep => {}
        }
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
                        set_doll(tree, i.portrait, None);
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

    /// The items' frames, oldest first (a probe).
    #[must_use]
    pub fn frames(&self) -> Vec<(u32, FrameId)> {
        self.items.iter().map(|i| (i.id, i.frame)).collect()
    }

    /// The current item and its speaker (the portrait's scene).
    #[must_use]
    pub fn current(&self) -> Option<(u32, u32)> {
        let id = self.queue.current()?;
        self.items
            .iter()
            .find(|i| i.id == id)
            .map(|i| (i.id, i.agent))
    }

    /// The items' speakers, oldest first, with their item ids.
    #[must_use]
    pub fn agents(&self) -> Vec<(u32, u32)> {
        self.items.iter().map(|i| (i.id, i.agent)).collect()
    }

    /// Runs the timers `dt` seconds on: a body that resolved takes its
    /// reading time; a current item with one shows; timer 0 fades it out and
    /// the next shows; a gone frame is dropped.
    pub fn advance(&mut self, tree: &mut Tree, res: &mut Resources, dt: f32) -> Vec<DialogueEvent> {
        self.t += f64::from(dt.max(0.0));
        let mut events = Vec::new();
        for i in &mut self.items {
            if i.secs.is_none()
                && let Some((now, _)) = i.body.1.resolve(res)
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
                i.secs = Some(reading_time(len));
            }
        }
        let ready: Vec<u32> = self
            .items
            .iter()
            .filter(|i| i.waiting && i.secs.is_some())
            .map(|i| i.id)
            .collect();
        for id in ready {
            self.activate(tree, id, &mut events);
        }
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
        // A next one shown by a retire activates at once when it can.
        let ready: Vec<u32> = self
            .items
            .iter()
            .filter(|i| i.waiting && i.secs.is_some())
            .map(|i| i.id)
            .collect();
        for id in ready {
            self.activate(tree, id, &mut events);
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
            events.push(DialogueEvent::Gone(id));
        }
        events
    }

    /// Shows it: fade in, the timer, the sound.
    fn activate(&mut self, tree: &mut Tree, id: u32, events: &mut Vec<DialogueEvent>) {
        let t = self.t;
        let sibling = self.queue.waiting();
        let Some(i) = self.items.iter_mut().find(|i| i.id == id) else {
            return;
        };
        let Some(secs) = i.secs else {
            return;
        };
        i.waiting = false;
        tree.fade(i.frame, 0.0, 1.0, FADE, FADE_FROM_SOURCE);
        set_doll(tree, i.portrait, i.doll);
        i.timer_secs = shown_secs(secs, sibling);
        i.out_at = Some(t + f64::from(i.timer_secs));
        i.shown_at = Some(t);
        if let Some(c) = tree.control_mut::<DialogueChrome>(i.frame) {
            c.sounds.push(UiSound {
                file_id: OPEN_SOUND,
            });
        }
        events.push(DialogueEvent::Shown { id, agent: i.agent });
    }

    /// Sizes and places each item.
    pub fn layout(&self, tree: &mut Tree, res: &mut Resources) {
        let scale = *tree.scale();
        let line = super::screens::char_select::text_height(u32::MAX, &scale);
        let [left, top, right, bottom] = BORDER;
        // The window's width: its place's, a resize's or the mobile interface's.
        let w = tree.rect(self.window).map_or(WINDOW_RECT.w, |r| {
            r.w.max(left + right + 2.0 * PORTRAIT + PORTRAIT_GAP)
        });
        let mut tallest: Unit = 0.0;
        for i in &self.items {
            let inner_w = w - left - right;
            let text_w = (inner_w - PORTRAIT - PORTRAIT_GAP).max(0.0);
            let text_x = if i.right {
                left
            } else {
                left + PORTRAIT + PORTRAIT_GAP
            };
            // Measured through each label's own slot (a clone of
            // a client slot never saw the landed text: the body measured a
            // line, hidden by the portrait's 70).
            let mut measure = |tree: &mut Tree, id: FrameId, style: u32| {
                tree.control_mut::<Label>(id)
                    .and_then(|l| {
                        label_size(
                            res,
                            &scale,
                            Label::text(l),
                            &[],
                            Measure::wrapped(style, text_w),
                        )
                    })
                    .map_or(line, |s| s[1])
            };
            let name_h = measure(tree, i.name.0, NAME_STYLE);
            let body_h = measure(tree, i.body.0, BODY_STYLE);
            let content_h = PORTRAIT.max(name_h + line + body_h);
            let h = top + content_h + bottom;
            let place = |tree: &mut Tree, id: FrameId, r: Rect| {
                if tree.rect(id) != Some(r) {
                    tree.set_rect(id, r);
                }
            };
            place(tree, i.frame, Rect::new(0.0, 0.0, w, h));
            place(tree, i.name.0, Rect::new(text_x, top, text_w, name_h));
            place(
                tree,
                i.body.0,
                Rect::new(text_x, top + name_h + line, text_w, body_h),
            );
            let px = if i.right { w - right - PORTRAIT } else { left };
            place(tree, i.portrait, Rect::new(px, top, PORTRAIT, PORTRAIT));
            tallest = tallest.max(h);
        }
        // **OURS**: on the mobile interface's narrow place a line takes more
        // rows than the place is high; the empty window grows with it, so a
        // press on the panel's lower part is the panel's.
        if let Some(at) = tree.mobile_place(self.key)
            && let Some(r) = tree.rect(self.window)
        {
            let below = (tallest - at.h).max(0.0);
            if (r.h - at.h - below).abs() > 0.01 {
                tree.set_hud_key_outset(self.window, self.key, [0.0, 0.0, 0.0, below]);
            }
        }
    }
}

/// The cut, for the host's probe.
pub const SIBLING_CUT: f32 = CUT;

/// A difference of two clock readings as the `f32` seconds the timers take.
#[expect(
    clippy::cast_possible_truncation,
    reason = "a span of seconds between two readings of one window's clock"
)]
const fn secs_f32(span: f64) -> f32 {
    span as f32
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

    use super::*;
    use eden_client::ui_art::RichText;

    fn res() -> Resources {
        crate::game::test_support::stepped_resources()
    }

    fn text(s: &str) -> LabelText {
        LabelText::Authored(RichText::from_text(s))
    }

    /// A line shows at once for its reading time + 1 (`len · 0.075 +
    /// 1`, + 1), a second waits behind it and cuts the first to 4 s from its
    /// showing; the close box takes an item away at once and the next shows;
    /// the portrait sits right for a `flag == 0` line. Fails without the cut on
    /// the enqueue.
    #[test]
    #[allow(
        clippy::many_single_char_names,
        reason = "fixture tree, scale and rects"
    )]
    fn dialogues_queue_cut_and_close() {
        let mut res = res();
        let mut t = crate::game::test_support::stepped_tree([1280, 800]);
        let mut w = DialogueWindow::open(&mut t, 0x6a, "NpcDialogue2");
        let long = "x".repeat(80);
        let a = w.add(&mut t, 1, true, text("A"), text(&long), None);
        let e = w.advance(&mut t, &mut res, 0.0);
        assert_eq!(e, [DialogueEvent::Shown { id: a, agent: 1 }]);
        w.advance(&mut t, &mut res, 1.0);
        let b = w.add(&mut t, 2, true, text("B"), text("short"), None);
        assert_eq!(w.current().map(|c| c.0), Some(a));
        w.advance(&mut t, &mut res, 2.9);
        assert_eq!(w.current().map(|c| c.0), Some(a), "cut to 4 s from 0");
        let e = w.advance(&mut t, &mut res, 0.2);
        assert!(e.contains(&DialogueEvent::Shown { id: b, agent: 2 }));
        w.layout(&mut t, &mut res);
        let item = w.items.iter().find(|i| i.id == b).expect("b");
        let px = t.rect(item.portrait).map(|r| r.x);
        assert_eq!(px, Some(WINDOW_RECT.w - BORDER[2] - PORTRAIT), "right");
        let fb = item.frame;
        // A customize resize, or a saved place's width.
        let r = t.rect(w.window).expect("placed");
        let at = Rect::new(r.x, r.y, 360.0, r.h);
        let at = super::super::layout::FramePosition::from_rect(at, t.scale().screen, TOP);
        t.set_position(w.window, at);
        w.layout(&mut t, &mut res);
        assert_eq!(t.rect(fb).map(|r| r.w), Some(360.0), "its window's width");
        assert!(w.close_clicked(&mut t, fb));
        assert!(t.rect(fb).is_none());
        assert_eq!(w.current(), None);
    }

    /// On the mobile interface the window is as high as its panel where the
    /// text needs more than the place, and the place's height again once the
    /// panel is gone; its top edge stays.
    /// Fails without the growth (the panel runs out below).
    #[test]
    fn the_mobile_window_grows_with_its_panel() {
        let mut res = res();
        let mut t = crate::game::test_support::stepped_tree([1280, 800]);
        let at = Rect::new(200.0, 60.0, 260.0, 60.0);
        let key = crate::game::layout::hud::NPC_DIALOGUE_2;
        t.set_mobile_places(&[(key, at)]);
        let mut w = DialogueWindow::open(&mut t, 0x6a, "NpcDialogue2");
        w.layout(&mut t, &mut res);
        assert_eq!(t.rect(w.window), Some(at), "empty: its place");
        let long = "many words ".repeat(20);
        let a = w.add(&mut t, 1, true, text("A"), text(&long), None);
        w.advance(&mut t, &mut res, 0.0);
        w.layout(&mut t, &mut res);
        let item = w.items.iter().find(|i| i.id == a).expect("a").frame;
        let panel = t.rect(item).expect("placed");
        let window = t.rect(w.window).expect("placed");
        assert!(panel.h > at.h, "{panel:?}");
        assert_eq!(window, Rect { h: panel.h, ..at });
        t.set_mobile_places(&[(key, at)]);
        assert_eq!(t.rect(w.window), Some(window), "placed again");
        assert!(w.close_clicked(&mut t, item));
        w.advance(&mut t, &mut res, 0.1);
        w.layout(&mut t, &mut res);
        assert_eq!(t.rect(w.window), Some(at), "gone: its place again");
    }

    /// After about 36 hours open (2^17 s), a 150 fps frame's `dt` still moves
    /// the clock, so a shown dialogue still runs out. Fails with an `f32`
    /// clock: the frame's `dt` is under half its step and is lost.
    #[test]
    fn a_dialogue_still_runs_out_after_a_long_session() {
        let mut res = res();
        let mut t = crate::game::test_support::stepped_tree([1280, 800]);
        let mut w = DialogueWindow::open(&mut t, 0x6a, "NpcDialogue2");
        w.t = f64::from(1u32 << 17);
        let a = w.add(&mut t, 1, true, text("A"), text("one"), None);
        w.advance(&mut t, &mut res, 0.0);
        assert_eq!(w.current().map(|c| c.0), Some(a));
        for _ in 0..150 * 60 {
            w.advance(&mut t, &mut res, 1.0 / 150.0);
        }
        assert_ne!(w.current().map(|c| c.0), Some(a), "a minute later");
    }

    /// A queued item draws no portrait scene; only the shown one does.
    /// Fails when the portrait is created with its doll.
    #[test]
    fn only_the_shown_dialogue_draws_its_portrait() {
        let mut res = res();
        let mut t = crate::game::test_support::stepped_tree([1280, 800]);
        let mut w = DialogueWindow::open(&mut t, 0x6a, "NpcDialogue2");
        let vp = Some(ViewportId(0x2101));
        // A shows before B is queued: an item never activated is cut at
        // once by a queued sibling (`behind(None, _)` = Now), and B would
        // be the shown one.
        w.add(&mut t, 1, true, text("A"), text("one"), vp);
        w.advance(&mut t, &mut res, 0.0);
        w.add(&mut t, 2, true, text("B"), text("two"), vp);
        w.advance(&mut t, &mut res, 0.0);
        let drawn: Vec<bool> = w
            .items
            .iter()
            .map(|i| {
                t.control_mut::<DialoguePortrait>(i.portrait)
                    .is_some_and(|p| p.doll.is_some())
            })
            .collect();
        assert_eq!(drawn, [true, false]);
    }
}
