//! The client's scrolling view: a [`ScrollBar`] over
//! child frames ([`ScrollView`]). The rules both follow are in
//! [`super::scroll_bar`].

use super::glide::Glide;
use super::scroll_bar::{
    BAR_WIDTH, BarAction, BarLayout, CONTENT_GAP, DEFAULT_INCREMENT, HIDE_SLACK, Part, ScrollBar,
    ScrollRange, WHEEL_DETENT, apply_action, detent, draw_bar, draw_hbar, to_f32,
};
use crate::game::scale::{Rect, Unit};
use crate::game::tree::{
    control::Control, control::FrameView, input::FrameEvent, input::Notify, input::Swipe,
    input::Swipes,
};
use crate::game::{DrawList, Resources};

/// A scrolled view: a vertical [`ScrollBar`] over child frames taller than the
/// view, or ([`Self::horizontal`]) a horizontal one over wider children.
///
/// The owner sizes the content child (width [`Self::content_rect`]'s, height
/// the content's) and tells the view its height with
/// [`Self::set_content_height`]. The tree shifts the children by
/// [`Self::content_offset`] and clips them to [`Self::content_clip`].
#[derive(Debug)]
pub struct ScrollView {
    /// The content's length along the scroll axis.
    content_height: Unit,
    increment: i32,
    always_show: bool,
    /// One horizontal bar along the bottom.
    horizontal: bool,
    wheel_acc: f32,
    bar: ScrollBar,
    /// Whether the bar showed at the last event or advance.
    bar_shown: bool,
    /// A finger's scrolling.
    glide: Glide,
}

impl ScrollView {
    /// A view over `content_height` units of content, scrolled to the top.
    pub fn new(content_height: Unit) -> Self {
        Self {
            content_height,
            increment: DEFAULT_INCREMENT,
            always_show: false,
            horizontal: false,
            wheel_acc: 0.0,
            bar: ScrollBar::new(ScrollRange::new(0, 0, 1)),
            bar_shown: false,
            glide: Glide::default(),
        }
    }

    /// A view scrolling sideways over `content_width` units, its bar along
    /// the bottom (as the guild tabard emblem's), scrolled to the left. The
    /// wheel moves this bar: the view has no vertical one.
    pub fn horizontal(content_width: Unit) -> Self {
        Self {
            horizontal: true,
            ..Self::new(content_width)
        }
    }

    /// The view's length along its scroll axis.
    fn along(&self, rect: Rect) -> Unit {
        if self.horizontal { rect.w } else { rect.h }
    }

    /// The content's width, for a [`Self::horizontal`] view.
    pub fn set_content_width(&mut self, width: Unit) {
        self.content_height = width;
    }

    /// Brings the bar's range and visibility up to a view of `rect`'s size
    /// now (the owner's layout), not at the next event or advance; the
    /// position is re-clamped.
    pub fn fit(&mut self, rect: Rect) {
        self.sync(rect);
    }

    /// The line and wheel step.
    pub fn set_increment(&mut self, increment: i32) {
        self.increment = increment;
    }

    /// Keep the bar when the content fits.
    pub fn set_always_show(&mut self, on: bool) {
        self.always_show = on;
    }

    /// The content's height changed.
    pub fn set_content_height(&mut self, height: Unit) {
        self.content_height = height;
    }

    /// The content's length along the scroll axis, as last set.
    pub fn content_height(&self) -> Unit {
        self.content_height
    }

    /// Whether it scrolls sideways ([`Self::horizontal`]).
    pub fn is_horizontal(&self) -> bool {
        self.horizontal
    }

    /// The position: how far the content is scrolled up.
    pub fn pos(&self) -> i32 {
        self.bar.pos()
    }

    /// The bar's state.
    pub fn bar(&self) -> &ScrollBar {
        &self.bar
    }

    /// Scrolls to `pos`.
    pub fn set_pos(&mut self, pos: i32) {
        if pos != self.bar.pos() {
            self.glide.stop();
        }
        self.bar.set_pos(pos);
    }

    /// Whether a view of `height` shows the bar over this content.
    pub fn shows_bar(&self, height: Unit) -> bool {
        self.always_show || self.content_height > height + HIDE_SLACK
    }

    /// The bar's range for a view of `height`: `{0, ceil(content)}`, page
    /// `round(height)`.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "frame-unit heights, clamped non-negative"
    )]
    pub fn range(&self, height: Unit) -> ScrollRange {
        let max = self.content_height.max(0.0).ceil() as i32;
        let page = height.max(0.0).round() as u32;
        ScrollRange::new(0, max, page)
    }

    /// The bar's rect inside a view at `rect`: 16 wide on the right edge.
    pub fn bar_rect(rect: Rect) -> Rect {
        Rect {
            x: rect.x + rect.w - BAR_WIDTH,
            y: rect.y,
            w: BAR_WIDTH,
            h: rect.h,
        }
    }

    /// The horizontal bar's rect inside a view at `rect`: 16 tall on the
    /// bottom edge.
    pub fn hbar_rect(rect: Rect) -> Rect {
        Rect {
            x: rect.x,
            y: rect.y + rect.h - BAR_WIDTH,
            w: rect.w,
            h: BAR_WIDTH,
        }
    }

    /// This view's bar rect.
    fn own_bar_rect(&self, rect: Rect) -> Rect {
        if self.horizontal {
            Self::hbar_rect(rect)
        } else {
            Self::bar_rect(rect)
        }
    }

    /// Where the content goes in a view at `rect`: left of (or above) the
    /// bar and its 4-unit gap when the bar shows, else the whole rect.
    pub fn content_rect(&self, rect: Rect) -> Rect {
        if !self.shows_bar(self.along(rect)) {
            return rect;
        }
        if self.horizontal {
            Rect {
                h: (rect.h - BAR_WIDTH - CONTENT_GAP).max(0.0),
                ..rect
            }
        } else {
            Rect {
                w: (rect.w - BAR_WIDTH - CONTENT_GAP).max(0.0),
                ..rect
            }
        }
    }

    /// What the tree adds to each child's position: the content scrolled up
    /// (or left) by the position.
    pub fn content_offset(&self) -> [Unit; 2] {
        if !self.bar_shown {
            return [0.0, 0.0];
        }
        let pos = -to_f32(self.bar.pos());
        if self.horizontal {
            [pos, 0.0]
        } else {
            [0.0, pos]
        }
    }

    /// The rect the children are clipped to, for a view at `rect` (absolute).
    pub fn content_clip(&self, rect: Rect) -> Rect {
        self.content_rect(rect)
    }

    /// Brings the range and the bar's visibility up to the view's height.
    fn sync(&mut self, rect: Rect) {
        let along = self.along(rect);
        self.bar_shown = self.shows_bar(along);
        if self.bar_shown {
            self.bar.set_range(self.range(along));
        } else {
            self.bar = ScrollBar::new(ScrollRange::new(0, 0, 1));
            self.glide.stop();
        }
    }

    /// What a finger at absolute `p` scrolls ([`Control::swipes`]).
    pub fn on_swipes(&self, view: &FrameView<'_>, p: [Unit; 2]) -> Swipes {
        let along = self.along(view.rect);
        if !self.shows_bar(along) || !self.range(along).can_scroll() {
            Swipes::No
        } else if self.own_bar_rect(view.rect).hit(p) {
            Swipes::Bar
        } else if self.horizontal {
            Swipes::Across
        } else {
            Swipes::Down
        }
    }

    /// A finger on the content ([`Control::swipe`]).
    pub fn on_swipe(&mut self, view: &FrameView<'_>, ev: Swipe) -> bool {
        self.sync(view.rect);
        self.glide.swipe(ev, 1.0, |n| self.bar.go(n))
    }

    /// Whether a swipe's glide runs.
    pub fn gliding(&self) -> bool {
        self.glide.runs()
    }

    fn apply(&mut self, action: BarAction) {
        apply_action(&mut self.bar, self.increment, action);
    }

    /// The wheel turned `notches` (+ = away from the user) over the view:
    /// one increment per event that completes a detent, up for away.
    /// Returns whether the view used it.
    pub fn on_wheel(&mut self, view: &FrameView<'_>, notches: f32) -> bool {
        self.sync(view.rect);
        if !self.bar_shown {
            return false;
        }
        self.glide.stop();
        let d = detent(&mut self.wheel_acc, notches * WHEEL_DETENT);
        if d > 0.0 {
            self.bar.inc_pos(self.increment.saturating_neg());
        } else if d < 0.0 {
            self.bar.inc_pos(self.increment);
        }
        true
    }

    /// Advances the repeat and the glide by `dt` seconds.
    pub fn on_advance(&mut self, view: &FrameView<'_>, dt: f32) {
        self.sync(view.rect);
        self.glide.advance(dt, 1.0, |n| self.bar.go(n));
        let layout = self.layout(self.own_bar_rect(view.rect));
        for action in self.bar.advance(&layout, dt) {
            self.apply(action);
        }
    }

    /// The bar's layout along its length.
    fn layout(&self, bar: Rect) -> BarLayout {
        BarLayout::new(self.along(bar), self.bar.range())
    }

    /// A pointer at absolute `p` as bar-local `(along, across)`.
    fn bar_local(&self, bar: Rect, p: [Unit; 2]) -> (Unit, Unit) {
        if self.horizontal {
            (p[0] - bar.x, p[1] - bar.y)
        } else {
            (p[1] - bar.y, p[0] - bar.x)
        }
    }

    /// The bar's thickness across its length.
    fn across(&self, bar: Rect) -> Unit {
        if self.horizontal { bar.h } else { bar.w }
    }
}

impl Control for ScrollView {
    fn kind(&self) -> &'static str {
        "scroll_view"
    }

    /// Eden's view is also its content frame, so the view clips.
    fn clips_self(&self) -> bool {
        true
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let along = self.along(view.rect);
        if !self.shows_bar(along) {
            return;
        }
        let range = self.range(along);
        let bar = self.own_bar_rect(view.rect);
        if self.horizontal {
            draw_hbar(&self.bar, range, bar, view.scale, out, res);
        } else {
            draw_bar(&self.bar, range, bar, view.scale, out, res);
        }
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        self.sync(view.rect);
        if !view.enabled || !self.bar_shown {
            self.bar.release();
            return None;
        }
        let bar = self.own_bar_rect(view.rect);
        let layout = self.layout(bar);
        let across = self.across(bar);
        let action = match ev {
            // Press is frame-local, Drag absolute.
            FrameEvent::Press(p) => {
                let (along, side) = self.bar_local(bar, [view.rect.x + p[0], view.rect.y + p[1]]);
                if side < 0.0 {
                    return None;
                }
                self.glide.stop();
                self.bar.press(&layout, along)
            }
            FrameEvent::Drag(p) => {
                let (along, side) = self.bar_local(bar, p);
                let along = if (0.0..across).contains(&side) {
                    along
                } else {
                    // Off the bar sideways: no part is under the pointer,
                    // but a thumb drag still follows the bar's axis.
                    if self.bar.held() == Some(Part::Thumb) {
                        along
                    } else {
                        -1.0
                    }
                };
                self.bar.drag(&layout, along)
            }
            FrameEvent::Release { .. } => {
                self.bar.release();
                None
            }
            FrameEvent::Enter | FrameEvent::Leave => None,
        };
        if let Some(a) = action {
            self.apply(a);
        }
        None
    }

    fn wheel(&mut self, view: &FrameView<'_>, delta: f32) -> bool {
        self.on_wheel(view, delta)
    }

    fn advance(&mut self, view: &FrameView<'_>, dt: f32) -> Option<Notify> {
        self.on_advance(view, dt);
        None
    }

    fn swipes(&self, view: &FrameView<'_>, p: [Unit; 2]) -> Swipes {
        self.on_swipes(view, p)
    }

    fn swipe(&mut self, view: &FrameView<'_>, ev: Swipe) -> bool {
        self.on_swipe(view, ev)
    }

    fn next_tick(&self) -> Option<f32> {
        self.gliding().then_some(0.0)
    }

    fn child_offset(&self) -> [Unit; 2] {
        self.content_offset()
    }

    fn child_clip(&self, rect: Rect) -> Rect {
        self.content_clip(rect)
    }
}
