//! A cipher book's window (books of [`eden_client::book::Kind::Cipher`]):
//! the cipher case's model at the left, a parchment strip and the shown
//! page unrolled to its right, the close bookmark at the page's foot.
//!
//! - [`CipherWindow`]: the cipher book: native size [`FRAME`], fading in over [`FADE_IN`]; the
//!   case's 3D model (the left half, [`MODEL_VIEWPORT`]); the parchment strip ([`STRIP_ART`], art
//!   1, `128 × 450` from the texture's corner) at `(w / 4, 20)`; the pages, at the strip's right
//!   edge less half a unit, `20` down, `0.75 w × (h - 40)`; the close bookmark at the page's right
//!   less `139`, its bottom `400` up from the foot (frame space is y-up).
//! - The page shown: page 1 while no page is in the book, else the highest page in the book.
//! - A page: inside [`PAGE_BORDER`]: its title (style `0xd`), a text-height gap, the remove button
//!   at the foot ([`REMOVE_TEXT`], at least [`BUTTON_MIN_W`]) enabled on a page in the book
//!   (`CtoS 103`), its third text in a scrolling view between.
//! - The page's background: art 0 ([`PAGE_ART`]), `256 × 450` from the texture's corner
//!   ([`PAGE_REGION`]) over the page.
//! - [`Roll`]: the open amount: a critically damped spring of time [`ROLL_T`] from 1 (open at
//!   first); the remove button sets its target 0 (the model plays its turn sequence); below
//!   [`SWAP_BELOW`] with the page changed it restarts at `0.1` toward 1 on the new page.
//! - [`Roll::geometry`]: the strip `s = max(0, (o − 0.75)·4)` wide `s·w/4`, its view
//!   `−w/4·(1 − o)`; the page at the strip's right, `0.75 w · min(1, o / 0.75)` wide, its view
//!   `−(1 − f)·0.75 w`; the bookmark with the page's right.
//!
//! Assumed: the model's half is the frame's left `w / 2`; the page overhangs
//! the frame's right by `w / 4`, as the client's does. **Not built**: a page
//! added by dropping its item on the cipher.

use super::super::layout_engine::{FrameMargins, MarginParams};
use super::super::measure::Measure;
use super::super::text::LabelText;
use super::super::tree::FADE_FROM_SOURCE;
use super::super::viewport::ViewportFrame;
use super::super::widgets::button::{self, Button, ButtonSkin};
use super::super::widgets::scroll_view::ScrollView;
use super::super::{
    Blend, Control, DrawList, FrameId, FrameSpec, FrameView, Notify, Rect, Resources, TextSource,
    Tree, Unit, ViewportId,
};
use super::{
    BOOKMARK, BUTTON_MIN_W, BookNotify, Bookmark, CLOSE_ART, PAGE_TITLE_STYLE, REMOVE_TEXT,
    TEXT_STYLE, WINDOW_CODE, WINDOW_NAME, heading, wrapped,
};

/// The frame's native size.
pub const FRAME: [Unit; 2] = [512.0, 490.0];
/// The parchment strip (art 1).
pub const STRIP_ART: u32 = 329_763;
/// The strip's size.
pub const STRIP: [Unit; 2] = [128.0, 450.0];
/// The page's background (art 0).
pub const PAGE_ART: u32 = 332_762;
/// The page background's region, stretched over the page.
pub const PAGE_REGION: [Unit; 2] = [256.0, 450.0];
/// The pages' and the strip's top (and foot).
pub const TOP: Unit = 20.0;
/// The close bookmark: in from the page's right, and its bottom up from
/// the frame's foot (so 54 from the top).
pub const CLOSE_IN: [Unit; 2] = [139.0, 400.0];
/// A cipher page's border: `[left, foot, right, top]`; what the page holds sits inside it.
pub const PAGE_BORDER: [Unit; 4] = [8.0, 12.0, 16.0, 24.0];
/// The case's model's scene.
pub const MODEL_VIEWPORT: ViewportId = ViewportId(0x2900);
/// The window's fade in, seconds.
pub const FADE_IN: f32 = 0.5;
/// The roll's spring time, seconds.
pub const ROLL_T: f32 = 1.0;
/// The open amount below which a changed page swaps in.
pub const SWAP_BELOW: f32 = 0.1;

/// What the window shows.
#[derive(Clone, Debug, Default)]
pub struct CipherModel {
    /// The page shown (1-based).
    pub page: u32,
    /// The page is in the book (its remove button enabled).
    pub owned: bool,
    /// The page's title.
    pub title: Option<LabelText>,
    /// The page's text.
    pub body: Option<LabelText>,
}

/// The frame's open amount `x` (0 rolled up, 1 open), springing to
/// `target`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Roll {
    /// The open amount.
    pub x: f32,
    /// Where it springs to.
    pub target: f32,
    v: f32,
}

/// Where [`Roll::geometry`] puts the strip and the page, frame-local.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RollGeometry {
    /// The strip's width.
    pub strip_w: Unit,
    /// The strip's view offset (its art's left, `<= 0`).
    pub strip_shift: Unit,
    /// The page's left.
    pub page_x: Unit,
    /// The page's width.
    pub page_w: Unit,
    /// The page's view offset (its contents' left, `<= 0`).
    pub page_shift: Unit,
}

impl Roll {
    /// Open, at rest (as first shown).
    #[must_use]
    pub const fn open() -> Self {
        Self {
            x: 1.0,
            target: 1.0,
            v: 0.0,
        }
    }

    /// `dt` seconds of the spring (the flip's, time [`ROLL_T`]); at rest
    /// once within `1e-3` and slow.
    pub fn advance(&mut self, dt: f32) {
        let w = 2.0 / ROLL_T;
        let d = self.x - self.target;
        let k = dt * (self.v + w * d);
        let wdt = w * dt;
        let e = 1.0 / (1.0 + wdt + wdt * wdt * 0.5 + wdt * wdt * wdt / 6.0);
        self.v = (self.v - w * k) * e;
        self.x = self.target + (d + k) * e;
        if (self.x - self.target).abs() < 1e-3 && self.v.abs() < 1e-2 {
            self.x = self.target;
            self.v = 0.0;
        }
    }

    /// The spring is at rest.
    #[must_use]
    #[allow(clippy::float_cmp, reason = "the spring is set to rest exactly")]
    pub fn resting(&self) -> bool {
        self.x == self.target && self.v == 0.0
    }

    /// The strip and the page at this open amount in a frame `w` wide.
    #[must_use]
    pub fn geometry(&self, w: Unit) -> RollGeometry {
        let o = self.x;
        let s = ((o - 0.75) * 4.0).max(0.0);
        let strip_w = s * w * 0.25;
        let f = if o <= 0.75 { o / 0.75 } else { 1.0 };
        let full = w * 0.75;
        RollGeometry {
            strip_w,
            strip_shift: -w * 0.25 * (1.0 - o),
            page_x: w * 0.25 + strip_w - 0.5,
            page_w: full * f,
            page_shift: -(1.0 - f) * full,
        }
    }
}

/// The frame itself: it draws nothing; it holds the roll.
#[derive(Debug)]
struct Frame {
    roll: Roll,
}

impl Control for Frame {
    fn kind(&self) -> &'static str {
        "book_cipher"
    }

    fn draw(&self, _view: &FrameView<'_>, _out: &mut DrawList, _res: &mut Resources) {}

    /// The frame takes its native rect; the page overhanging its right is the page's.
    fn hit_test(&self, [x, _]: [Unit; 2], _size: [Unit; 2]) -> bool {
        x < FRAME[0]
    }

    fn advance(&mut self, _view: &FrameView<'_>, dt: f32) -> Option<Notify> {
        self.roll.advance(dt);
        None
    }

    fn next_tick(&self) -> Option<f32> {
        (!self.roll.resting()).then_some(0.0)
    }
}

/// The strip and the page's background: the texture's corner `region`
/// over a frame `full` wide, seen through the frame from `-shift`.
#[derive(Debug)]
struct Art {
    file: u32,
    region: [Unit; 2],
    full: Unit,
    shift: Unit,
}

impl Control for Art {
    fn kind(&self) -> &'static str {
        "book_cipher_art"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        if view.rect.w <= 0.0 || self.full <= 0.0 {
            return;
        }
        let Some((tex, size)) = res.image(self.file) else {
            return;
        };
        let span = |e: Unit, s: u32| e / Unit::from(u16::try_from(s.max(1)).unwrap_or(u16::MAX));
        let across = |x: Unit| span(x / self.full * self.region[0], size[0]);
        let uv = [
            across(-self.shift),
            0.0,
            across(-self.shift + view.rect.w),
            span(self.region[1], size[1]),
        ];
        let rect = view.scale.to_device(view.rect);
        out.push_quad(rect, uv, tex, [255; 4], Blend::Alpha);
    }

    fn child_offset(&self) -> [Unit; 2] {
        [self.shift, 0.0]
    }
}

/// A page's frames.
#[derive(Debug)]
struct PageFrames {
    remove: FrameId,
    title: Option<(FrameId, LabelText)>,
    /// The view, the text in it and the text.
    body: Option<(FrameId, FrameId, LabelText)>,
}

impl PageFrames {
    fn new(tree: &mut Tree, page: FrameId, model: &CipherModel) -> Self {
        let title = model
            .title
            .clone()
            .map(|t| (heading(tree, page, t.clone(), PAGE_TITLE_STYLE, false), t));
        let remove = tree.add(
            page,
            FrameSpec::new(
                Rect::default(),
                Box::new(Button::new(
                    LabelText::client(REMOVE_TEXT),
                    TextSource::Authored(REMOVE_TEXT),
                    ButtonSkin::Standard,
                )),
            ),
        );
        tree.set_enabled(remove, model.owned);
        let body = model.body.clone().map(|t| {
            let view = tree.add(
                page,
                FrameSpec::new(Rect::default(), Box::new(ScrollView::new(0.0))),
            );
            (view, heading(tree, view, t.clone(), TEXT_STYLE, false), t)
        });
        Self {
            remove,
            title,
            body,
        }
    }

    fn remove(self, tree: &mut Tree) {
        if let Some((f, _)) = self.title {
            tree.remove(f);
        }
        tree.remove(self.remove);
        if let Some((f, _, _)) = self.body {
            tree.remove(f);
        }
    }

    /// Lays the page out at its full size `[w, h]`.
    fn layout(&self, tree: &mut Tree, res: &mut Resources, [w, h]: [Unit; 2]) {
        let [left, foot, right, top] = PAGE_BORDER;
        let inset = |tree: &mut Tree, f: FrameId, r: Rect| {
            put(tree, f, Rect::new(r.x + left, r.y + top, r.w, r.h));
        };
        let w = w - left - right;
        let mut m = FrameMargins::new([w, h - top - foot]);
        if let Some((f, t)) = &self.title {
            let r = m.place(0x130, MarginParams::NATIVE, |[w, _]| {
                wrapped(res, tree, t, PAGE_TITLE_STYLE, w)
            });
            inset(tree, *f, r);
        }
        let line = wrapped(res, tree, &LabelText::client(REMOVE_TEXT), TEXT_STYLE, w)[1];
        m.trim(line, 0x10);
        let scale = *tree.scale();
        let label =
            super::super::measure::string_size(res, &scale, REMOVE_TEXT, Measure::line(u32::MAX))
                .unwrap_or_default();
        let params = MarginParams::new(0x4, [BUTTON_MIN_W, 0.0]);
        let r = m.place(0x103, params, |_| button::native_size(label, 0, 0.0));
        inset(tree, self.remove, r);
        if let Some((view, text, t)) = &self.body {
            let r = m.place(0x30, MarginParams::NATIVE, |s| s);
            inset(tree, *view, r);
            let full = wrapped(res, tree, t, TEXT_STYLE, r.w)[1];
            let tw = super::super::announcement::wrap_width(r.w, r.h, full);
            let th = if tw < r.w {
                wrapped(res, tree, t, TEXT_STYLE, tw)[1]
            } else {
                full
            };
            put(tree, *text, Rect::new(0.0, 0.0, tw, th));
            if let Some(v) = tree.control_mut::<ScrollView>(*view) {
                v.set_content_height(th);
            }
        }
    }
}

/// `f` at `r` when it is not there.
fn put(tree: &mut Tree, f: FrameId, r: Rect) {
    if tree.rect(f) != Some(r) {
        tree.set_rect(f, r);
    }
}

/// The open cipher's frames.
#[derive(Debug)]
pub struct CipherWindow {
    /// The window frame.
    pub window: FrameId,
    /// The close bookmark.
    pub close: FrameId,
    model: FrameId,
    strip: FrameId,
    page: FrameId,
    frames: PageFrames,
    shown: u32,
    /// The page to swap in once rolled up.
    pending: Option<CipherModel>,
    /// A roll up began since [`Self::take_rolled`].
    rolled: bool,
}

impl CipherWindow {
    /// The window at the screen's middle, showing `model`, fading in.
    #[allow(
        clippy::needless_pass_by_value,
        reason = "the opener hands its model over"
    )]
    pub fn open(tree: &mut Tree, model: CipherModel) -> Self {
        let root = tree.root();
        let window = tree.add(
            root,
            FrameSpec::new(
                Rect::new(0.0, 0.0, FRAME[0], FRAME[1]),
                Box::new(Frame { roll: Roll::open() }),
            ),
        );
        tree.set_identity(window, Some(WINDOW_CODE), Some(WINDOW_NAME));
        let still = |tree: &mut Tree, parent: FrameId, c: Box<dyn Control>| {
            let f = tree.add(parent, FrameSpec::new(Rect::default(), c));
            tree.set_mouse_enabled(f, false);
            f
        };
        let viewport = still(
            tree,
            window,
            Box::new(ViewportFrame::new(MODEL_VIEWPORT, false)),
        );
        let strip = still(
            tree,
            window,
            Box::new(Art {
                file: STRIP_ART,
                region: STRIP,
                full: STRIP[0],
                shift: 0.0,
            }),
        );
        let page = tree.add(
            window,
            FrameSpec::new(
                Rect::default(),
                Box::new(Art {
                    file: PAGE_ART,
                    region: PAGE_REGION,
                    full: FRAME[0] * 0.75,
                    shift: 0.0,
                }),
            ),
        );
        let frames = PageFrames::new(tree, page, &model);
        let close = tree.add(
            window,
            FrameSpec::new(Rect::default(), Box::new(Bookmark { art: CLOSE_ART })),
        );
        tree.raise_top_level(window);
        tree.fade(window, 0.0, 1.0, FADE_IN, FADE_FROM_SOURCE);
        Self {
            window,
            close,
            model: viewport,
            strip,
            page,
            frames,
            shown: model.page,
            pending: None,
            rolled: false,
        }
    }

    fn roll(&self, tree: &mut Tree) -> Option<Roll> {
        tree.control_mut::<Frame>(self.window).map(|f| f.roll)
    }

    fn set_roll(&self, tree: &mut Tree, roll: Roll) {
        if let Some(f) = tree.control_mut::<Frame>(self.window) {
            f.roll = roll;
        }
    }

    /// The page rolls up (the remove button): the model plays its turn ([`Self::take_rolled`]).
    pub fn roll_up(&mut self, tree: &mut Tree) {
        if let Some(mut r) = self.roll(tree)
            && r.target != 0.0
        {
            r.target = 0.0;
            self.set_roll(tree, r);
            self.rolled = true;
        }
    }

    /// The book's page changed: `model` swaps in once rolled up (a roll
    /// up begins when none runs).
    pub fn set_page(&mut self, tree: &mut Tree, model: CipherModel) {
        self.pending = Some(model);
        self.roll_up(tree);
    }

    /// A roll up began since the last call.
    pub fn take_rolled(&mut self) -> bool {
        std::mem::take(&mut self.rolled)
    }

    /// The open amount (a probe).
    #[must_use]
    pub fn open_amount(&self, tree: &mut Tree) -> f32 {
        self.roll(tree).map_or(1.0, |r| r.x)
    }

    /// Each frame: a pending page swaps in once rolled up below [`SWAP_BELOW`], unrolling from
    /// `0.1`; the frame centred on the screen; the model, the strip, the page and the bookmark
    /// placed by the open amount, then the page's parts.
    pub fn layout(&mut self, tree: &mut Tree, res: &mut Resources) {
        let [w, h] = FRAME;
        let mut roll = self.roll(tree).unwrap_or_else(Roll::open);
        if roll.x < SWAP_BELOW
            && let Some(model) = self.pending.take()
        {
            let old = std::mem::replace(&mut self.frames, PageFrames::new(tree, self.page, &model));
            old.remove(tree);
            self.shown = model.page;
            roll = Roll {
                x: SWAP_BELOW,
                target: 1.0,
                v: 0.0,
            };
            self.set_roll(tree, roll);
        }
        let g = roll.geometry(w);
        let full = Rect::new(0.0, 0.0, w * 0.75, h - 2.0 * TOP);
        // Centred by its native size; Eden's frame reaches the open page's
        // right (the client's page overhangs its frame).
        let screen = tree.rect(tree.root()).unwrap_or_default();
        let at = Rect::new(
            ((screen.w - w) * 0.5).trunc(),
            ((screen.h - h) * 0.5).trunc(),
            w * 0.25 + STRIP[0] - 0.5 + full.w,
            h,
        );
        put(tree, self.window, at);
        put(tree, self.model, Rect::new(0.0, 0.0, w * 0.5, h));
        put(
            tree,
            self.strip,
            Rect::new(w * 0.25, TOP, g.strip_w, STRIP[1]),
        );
        if let Some(a) = tree.control_mut::<Art>(self.strip) {
            a.shift = g.strip_shift;
        }
        let page = Rect::new(g.page_x, TOP, g.page_w, full.h);
        put(tree, self.page, page);
        if let Some(a) = tree.control_mut::<Art>(self.page) {
            a.shift = g.page_shift;
        }
        let mark = [
            Unit::from(u16::try_from(BOOKMARK[0]).unwrap_or(0)),
            Unit::from(u16::try_from(BOOKMARK[1]).unwrap_or(0)),
        ];
        put(
            tree,
            self.close,
            Rect::new(
                page.x + page.w - CLOSE_IN[0],
                h - CLOSE_IN[1] - mark[1],
                mark[0],
                mark[1],
            ),
        );
        self.frames.layout(tree, res, [full.w, full.h]);
    }

    /// The page shown.
    #[must_use]
    pub const fn page(&self) -> u32 {
        self.shown
    }

    /// The remove button.
    #[must_use]
    pub const fn remove(&self) -> FrameId {
        self.frames.remove
    }

    /// The model's frame, the page's frame and its text's view (probes).
    #[must_use]
    pub fn frames(&self) -> (FrameId, FrameId, Option<FrameId>) {
        (
            self.model,
            self.page,
            self.frames.body.as_ref().map(|b| b.0),
        )
    }

    /// The strip's frame and the title's (probes).
    #[must_use]
    pub fn strip_and_title(&self) -> (FrameId, Option<FrameId>) {
        (self.strip, self.frames.title.as_ref().map(|t| t.0))
    }

    /// A notify for the window: the bookmark closes, the remove button
    /// removes the page shown.
    #[must_use]
    pub fn notify(&self, n: Notify) -> BookNotify {
        match n {
            Notify::Activated(f) if f == self.close => BookNotify::Close,
            Notify::Activated(f) if f == self.frames.remove => BookNotify::RemovePage(self.shown),
            _ => BookNotify::Pass,
        }
    }

    /// The window removed.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

#[cfg(test)]
mod tests;
