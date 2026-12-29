//! The client's scroll bar and the rules it shares with the scrolled view.
//!
//! What is reproduced:
//!
//! - Parts: bottom arrow, top arrow, track below / above the thumb, thumb.
//! - Thumb length `page / positions × track`, raised to `min(track / 2, 32)`;
//!   step `(track − thumb) / (positions − page)`.
//! - Position clamped to `[min, max − page + 1]` while `page < max − min + 1`.
//! - Line ±32 (the default increment), page ±(page − increment), thumb drag sets
//!   the position.
//! - Line and page moves glide: a critically damped spring, time 0.08 s.
//! - Wheel: 120 per detent, remainder kept, ONE increment per event.
//! - A held arrow or track repeats after 0.5 s, then every 0.1 s, while the
//!   pointer stays on that part.
//! - The bar is 16 wide on the right, 4 units from the content; hidden while the
//!   content fits (+0.1).
//! - The horizontal bar: along the top or the bottom, trimmed 4 from the
//!   content, with its own art (134724 / 134726 / 134728).
//!
//! Eden divergence: the client's bar is a frame of its own that notifies its
//! view. Here [`ScrollView`] draws and hit-tests its [`ScrollBar`]
//! itself, so no new [`Notify`] variants are needed; the content is the
//! view's child frames, shifted by [`ScrollView::content_offset`].
//! Assumed: the horizontal bar is the vertical one's geometry along x, its
//! decreasing arrow (cell 0, a left arrow in 134724) on the left. Not
//! implemented: the thin bar (preference flag `0x71`), a view with both bars,
//! the header frame.
//!
//! [`ScrollView`]: super::scroll_view::ScrollView
//! [`ScrollView::content_offset`]: super::scroll_view::ScrollView::content_offset
//! [`Notify`]: crate::game::tree::input::Notify

use crate::game::scale::{Rect, Unit};
use crate::game::skin::{self, ImageCell};
use crate::game::{Blend, DrawList, Resources};

/// The arrow image list: 64 × 16, four 16 × 16 cells (up, down, up pressed,
/// down pressed), layer 4.
pub const ART_ARROWS: u32 = 134_723;
/// The shaft, the whole image stretched over the track, layer 4.
pub const ART_SHAFT: u32 = 134_725;
/// The thumb, a 16 × 16 nine-slice, layer 5.
pub const ART_THUMB: u32 = 134_727;
/// The horizontal bar's arrows: 64 × 16, cells left, right, left pressed,
/// right pressed.
pub const ART_ARROWS_H: u32 = 134_724;
/// The horizontal bar's shaft.
pub const ART_SHAFT_H: u32 = 134_726;
/// The horizontal bar's thumb, a 16 × 16 nine-slice.
pub const ART_THUMB_H: u32 = 134_728;
/// How far a horizontal arrow cell's clear notch
/// corners reach in from its track side (columns 12-15 of 134724's cells).
const NOTCH: Unit = 4.0;
/// One texel row of the 16-unit horizontal art.
const TOOLBOX_ROW: Unit = 1.0;
/// The bar's width (the classic metric `{16, 16}`).
pub const BAR_WIDTH: Unit = 16.0;
/// An arrow's length; a bar shorter than two arrows gives each half.
pub const ARROW_LEN: Unit = 16.0;
/// Between the content and the bar.
pub const CONTENT_GAP: Unit = 4.0;
/// A thumb shorter than this is raised to `min(track / 2, MIN_THUMB)`.
pub const MIN_THUMB: Unit = 32.0;
/// The default increment: one line move, one wheel detent.
pub const DEFAULT_INCREMENT: i32 = 32;
/// The detent tracker's unit: one wheel notch.
pub const WHEEL_DETENT: f32 = 120.0;
/// A held arrow or track first repeats after this, seconds.
pub const REPEAT_DELAY: f32 = 0.5;
/// Then repeats every this, seconds.
pub const REPEAT_INTERVAL: f32 = 0.1;
/// The glide's smooth time, seconds.
pub const SMOOTH_TIME: f32 = 0.08;
/// The bar is hidden while the content is at most this much taller than the view.
pub const HIDE_SLACK: Unit = 0.1;

/// A scroll range: positions `min..=max`, `page` of them visible.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScrollRange {
    /// First position.
    pub min: i32,
    /// Last position.
    pub max: i32,
    /// Visible positions, at least 1.
    pub page: u32,
}

impl ScrollRange {
    /// A range; `page` below 1 becomes 1.
    pub fn new(min: i32, max: i32, page: u32) -> Self {
        Self {
            min,
            max,
            page: page.max(1),
        }
    }

    /// `max − min + 1`.
    pub fn positions(&self) -> i64 {
        i64::from(self.max)
            .saturating_sub(i64::from(self.min))
            .saturating_add(1)
    }

    /// Whether there is anything to scroll: `page < positions`.
    pub fn can_scroll(&self) -> bool {
        i64::from(self.page) < self.positions()
    }

    /// The last position the top can take: `max − page + 1`. The client's
    /// `+ 1` lets a view scroll one unit past its content.
    pub fn max_pos(&self) -> i32 {
        let top = i64::from(self.max)
            .saturating_sub(i64::from(self.page))
            .saturating_add(1);
        i32::try_from(top.max(i64::from(self.min))).unwrap_or(self.min)
    }

    /// `pos` clamped to `[min, max_pos]`; unchanged when nothing scrolls.
    pub fn clamp(&self, pos: i32) -> i32 {
        if self.can_scroll() {
            pos.clamp(self.min, self.max_pos())
        } else {
            pos
        }
    }
}

/// The thumb's length and how far it moves per position, frame units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThumbMetrics {
    /// Length.
    pub len: Unit,
    /// Travel per position; 0 when nothing scrolls.
    pub step: Unit,
}

/// The client's thumb over a `track`-long track.
#[expect(
    clippy::cast_precision_loss,
    reason = "positions are frame units, far below f32's exact range"
)]
pub fn thumb_metrics(track: Unit, range: ScrollRange) -> ThumbMetrics {
    let n = range.positions() as f32;
    let p = range.page as f32;
    if !range.can_scroll() {
        return ThumbMetrics {
            len: track,
            step: 0.0,
        };
    }
    let mut len = p / n * track;
    if len < MIN_THUMB {
        len = (track / 2.0).min(MIN_THUMB);
    }
    ThumbMetrics {
        len,
        step: (track - len) / (n - p),
    }
}

/// A bar's parts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// The bottom arrow: one line down.
    LineDown,
    /// The top arrow: one line up.
    LineUp,
    /// The track below the thumb: one page down.
    PageDown,
    /// The track above the thumb: one page up.
    PageUp,
    /// The thumb: drag.
    Thumb,
}

/// What a bar asks its view to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BarAction {
    /// One line down.
    LineDown,
    /// One line up.
    LineUp,
    /// One page down.
    PageDown,
    /// One page up.
    PageUp,
    /// This position, now.
    SetPos(i32),
}

impl Part {
    fn action(self) -> Option<BarAction> {
        match self {
            Self::LineDown => Some(BarAction::LineDown),
            Self::LineUp => Some(BarAction::LineUp),
            Self::PageDown => Some(BarAction::PageDown),
            Self::PageUp => Some(BarAction::PageUp),
            Self::Thumb => None,
        }
    }
}

/// A vertical bar's layout along its height, bar-local, y down.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BarLayout {
    /// The bar's height.
    pub height: Unit,
    /// Each arrow's length: `min(16, height / 2)`.
    pub arrow: Unit,
    /// The thumb.
    pub thumb: ThumbMetrics,
}

impl BarLayout {
    /// The layout of a `height`-tall bar over `range`.
    pub fn new(height: Unit, range: ScrollRange) -> Self {
        let arrow = ARROW_LEN.min(height * 0.5).max(0.0);
        let track = (height - 2.0 * arrow).max(0.0);
        Self {
            height,
            arrow,
            thumb: thumb_metrics(track, range),
        }
    }

    /// The track's length, between the arrows.
    pub fn track(&self) -> Unit {
        (self.height - 2.0 * self.arrow).max(0.0)
    }

    /// The thumb's top at `pos`: `arrow + (pos − min) × step`.
    #[expect(
        clippy::cast_precision_loss,
        reason = "positions are frame units, far below f32's exact range"
    )]
    pub fn thumb_top(&self, range: ScrollRange, pos: i32) -> Unit {
        let rel = i64::from(pos).saturating_sub(i64::from(range.min));
        self.arrow + rel as f32 * self.thumb.step
    }

    /// The part at `y`, or `None` outside the bar.
    pub fn hit(&self, range: ScrollRange, pos: i32, y: Unit) -> Option<Part> {
        if !(0.0..self.height).contains(&y) {
            return None;
        }
        if y < self.arrow {
            return Some(Part::LineUp);
        }
        if y >= self.height - self.arrow {
            return Some(Part::LineDown);
        }
        let top = self.thumb_top(range, pos);
        Some(if y < top {
            Part::PageUp
        } else if y < top + self.thumb.len {
            Part::Thumb
        } else {
            Part::PageDown
        })
    }

    /// The position for a thumb dragged to `top`:
    /// the top clamped to the track, `roundf((top − arrow) / step)`, clamped.
    #[expect(
        clippy::cast_possible_truncation,
        reason = "rounded, then clamped to the range"
    )]
    pub fn pos_at(&self, range: ScrollRange, top: Unit) -> i32 {
        if self.thumb.step <= 0.0 {
            return range.min;
        }
        let hi = self.arrow + self.track() - self.thumb.len;
        let top = top.clamp(self.arrow, hi.max(self.arrow));
        let rel = ((top - self.arrow) / self.thumb.step).round();
        range.clamp(range.min.saturating_add(rel as i32))
    }
}

/// Adds `delta` to the wheel's remainder `acc`, takes out whole
/// detents and returns them (a signed multiple of [`WHEEL_DETENT`]). The
/// remainder stays, whichever way the wheel turns next.
pub fn detent(acc: &mut f32, delta: f32) -> f32 {
    if delta == 0.0 {
        return 0.0;
    }
    *acc += delta;
    let mut out = 0.0;
    while *acc >= WHEEL_DETENT {
        out += WHEEL_DETENT;
        *acc -= WHEEL_DETENT;
    }
    while *acc <= -WHEEL_DETENT {
        out -= WHEEL_DETENT;
        *acc += WHEEL_DETENT;
    }
    out
}

/// The glide: a critically damped spring toward
/// `target`, the exponential taken to third order as the client does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glide {
    /// Where the position is, fractional.
    pub current: f32,
    /// Where it is going.
    pub target: f32,
    /// Units per second.
    pub velocity: f32,
}

impl Glide {
    /// One advance of `dt` seconds.
    pub fn step(&mut self, dt: f32) {
        let omega = 2.0 / SMOOTH_TIME;
        let change = self.current - self.target;
        let temp = dt * (self.velocity + omega * change);
        let x = dt * omega;
        let k = 1.0 / (x * (x * (x * (1.0 / 6.0) + 0.5) + 1.0) + 1.0);
        self.velocity = (self.velocity - omega * temp) * k;
        self.current = self.target + (change + temp) * k;
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Held {
    part: Part,
    /// The thumb: the pointer's offset below the thumb's top at the press.
    grab: Unit,
    /// Seconds until the next repeat.
    wait: f32,
    /// The pointer, bar-local y; negative when it is off the bar sideways.
    y: Unit,
    /// The part under the pointer now.
    under: Option<Part>,
}

/// A vertical scroll's state: position, glide, press and repeat.
#[derive(Clone, Debug, PartialEq)]
pub struct ScrollBar {
    range: ScrollRange,
    pos: i32,
    glide: Option<Glide>,
    held: Option<Held>,
}

impl ScrollBar {
    /// A bar over `range` at its first position.
    pub fn new(range: ScrollRange) -> Self {
        Self {
            range,
            pos: range.min,
            glide: None,
            held: None,
        }
    }

    /// The range.
    pub fn range(&self) -> ScrollRange {
        self.range
    }

    /// The position (integer; a glide moves it a step per advance).
    pub fn pos(&self) -> i32 {
        self.pos
    }

    /// A new range; the position and any glide target are re-clamped.
    pub fn set_range(&mut self, range: ScrollRange) {
        self.range = range;
        self.pos = range.clamp(self.pos);
        if let Some(g) = &mut self.glide {
            g.target = to_f32(range.clamp(round(g.target)));
        }
    }

    /// Jumps to `pos`, ending any glide.
    pub fn set_pos(&mut self, pos: i32) {
        self.glide = None;
        self.pos = self.range.clamp(pos);
    }

    /// A finger moves the content `steps` units on ([`super::glide`]).
    pub fn go(&mut self, steps: i32) -> super::glide::Ends {
        self.set_pos(self.pos.saturating_add(steps));
        [self.pos <= self.range.min, self.pos >= self.range.max_pos()]
    }

    /// Glides by `delta` from where the current glide
    /// is heading (or from the position).
    pub fn inc_pos(&mut self, delta: i32) {
        let from = self.glide.map_or(self.pos, |g| round(g.target));
        let target = self.range.clamp(from.saturating_add(delta));
        if target == self.pos && self.glide.is_none() {
            return;
        }
        let g = self.glide.get_or_insert(Glide {
            current: to_f32(self.pos),
            target: 0.0,
            velocity: 0.0,
        });
        g.target = to_f32(target);
    }

    /// Whether a glide is running.
    pub fn gliding(&self) -> bool {
        self.glide.is_some()
    }

    /// The part held down, if any.
    pub fn held(&self) -> Option<Part> {
        self.held.map(|h| h.part)
    }

    /// Whether `part` draws pressed: held, with the pointer still on it.
    pub fn shows_pressed(&self, part: Part) -> bool {
        self.held
            .is_some_and(|h| h.part == part && h.under == Some(part))
    }

    /// A press at bar-local `y`: an arrow or the track acts at once; the
    /// thumb is grabbed.
    pub fn press(&mut self, layout: &BarLayout, y: Unit) -> Option<BarAction> {
        let part = layout.hit(self.range, self.pos, y)?;
        let grab = y - layout.thumb_top(self.range, self.pos);
        self.held = Some(Held {
            part,
            grab,
            wait: REPEAT_DELAY,
            y,
            under: Some(part),
        });
        part.action()
    }

    /// The pointer moved to bar-local `y` (negative: off the bar sideways)
    /// while pressed. A thumb drag returns the new position.
    pub fn drag(&mut self, layout: &BarLayout, y: Unit) -> Option<BarAction> {
        let under = layout.hit(self.range, self.pos, y);
        let held = self.held.as_mut()?;
        held.y = y;
        held.under = under;
        if held.part != Part::Thumb {
            return None;
        }
        let pos = layout.pos_at(self.range, y - held.grab);
        (pos != self.pos).then_some(BarAction::SetPos(pos))
    }

    /// The press ended.
    pub fn release(&mut self) {
        self.held = None;
    }

    /// Advances the repeat timer and the glide by `dt` seconds. A held arrow
    /// or track part repeats while the part under the pointer, hit-tested
    /// again as the thumb moves, is that part.
    pub fn advance(&mut self, layout: &BarLayout, dt: f32) -> Vec<BarAction> {
        let mut out = Vec::new();
        let (range, pos) = (self.range, self.pos);
        if let Some(h) = &mut self.held
            && let Some(action) = h.part.action()
        {
            h.wait -= dt;
            while h.wait <= 0.0 {
                h.wait += REPEAT_INTERVAL;
                h.under = layout.hit(range, pos, h.y);
                if h.under == Some(h.part) {
                    out.push(action);
                }
            }
        }
        if let Some(g) = &mut self.glide {
            g.step(dt);
            self.pos = self.range.clamp(round(g.current));
            if self.pos == round(g.target) {
                self.glide = None;
            }
        }
        out
    }
}

/// A vertical bar at `bar` (16 wide; [`ScrollView::bar_rect`])
/// over `range`: the shaft, the two arrows (pressed while held under the
/// pointer), and the thumb while the range scrolls.
///
/// [`ScrollView::bar_rect`]: super::scroll_view::ScrollView::bar_rect
pub fn draw_bar(
    state: &ScrollBar,
    range: ScrollRange,
    bar: Rect,
    scale: &crate::game::UiScale,
    out: &mut DrawList,
    res: &mut Resources,
) {
    draw_along(state, range, bar, false, scale, out, res);
}

/// A horizontal bar at `bar` (16 tall;
/// [`ScrollView::hbar_rect`]): [`draw_bar`]'s parts along x, with the
/// horizontal art.
///
/// [`ScrollView::hbar_rect`]: super::scroll_view::ScrollView::hbar_rect
pub fn draw_hbar(
    state: &ScrollBar,
    range: ScrollRange,
    bar: Rect,
    scale: &crate::game::UiScale,
    out: &mut DrawList,
    res: &mut Resources,
) {
    draw_along(state, range, bar, true, scale, out, res);
}

/// `bar`'s span `[start, start + len)` along its axis, as a rect.
fn span(bar: Rect, horizontal: bool, start: Unit, len: Unit) -> Rect {
    if horizontal {
        Rect {
            x: bar.x + start,
            w: len,
            ..bar
        }
    } else {
        Rect {
            y: bar.y + start,
            h: len,
            ..bar
        }
    }
}

/// Where a bar's parts draw: the shaft, the two arrows (decreasing first),
/// the thumb while the range scrolls.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct BarParts {
    pub track: Rect,
    pub arrows: [Rect; 2],
    pub thumb: Option<Rect>,
}

/// `bar`'s parts along its axis at `pos` of `range`.
/// (**OURS**, `fit`: a horizontal bar in a toolbox window; the client's own
/// horizontal bars, the guild tabard's, keep the client's draw): the art of
/// 134724-134728 does not line up across. The shaft shows rows 0-14 of 16
/// (row 15 is nearly clear), the arrows all 16 rows with clear notch corners
/// where they meet the shaft, and the thumb's solid rows 2-13 sit one row
/// low inside the shaft's rims (rows 1-13). So when fitted the shaft runs on
/// under the arrows' notches ([`NOTCH`]), the arrows are one row shorter and
/// the thumb sits one row higher.
pub(crate) fn bar_parts(
    bar: Rect,
    horizontal: bool,
    range: ScrollRange,
    pos: i32,
    fit: bool,
) -> BarParts {
    let len = if horizontal { bar.w } else { bar.h };
    let layout = BarLayout::new(len, range);
    let track = if fit {
        let under = layout.arrow - NOTCH;
        span(bar, horizontal, under, len - 2.0 * under)
    } else {
        span(bar, horizontal, layout.arrow, layout.track())
    };
    let arrows = [0.0, len - layout.arrow].map(|start| {
        let mut at = span(bar, horizontal, start, layout.arrow);
        if fit {
            at.h -= TOOLBOX_ROW;
        }
        at
    });
    let thumb = range.can_scroll().then(|| {
        let mut at = span(
            bar,
            horizontal,
            layout.thumb_top(range, pos),
            layout.thumb.len,
        );
        if fit {
            at.y -= TOOLBOX_ROW;
        }
        at
    });
    BarParts {
        track,
        arrows,
        thumb,
    }
}

fn draw_along(
    state: &ScrollBar,
    range: ScrollRange,
    bar: Rect,
    horizontal: bool,
    scale: &crate::game::UiScale,
    out: &mut DrawList,
    res: &mut Resources,
) {
    let (arrows_art, shaft_art, thumb_art) = if horizontal {
        (ART_ARROWS_H, ART_SHAFT_H, ART_THUMB_H)
    } else {
        (ART_ARROWS, ART_SHAFT, ART_THUMB)
    };
    let pos = range.clamp(state.pos());
    let fit = horizontal && out.toolbox_look();
    let parts = bar_parts(bar, horizontal, range, pos, fit);
    skin::image(
        out,
        res,
        shaft_art,
        None,
        parts.track,
        scale,
        [255; 4],
        Blend::Alpha,
    );
    let arrows = [(Part::LineUp, 0, 2), (Part::LineDown, 1, 3)];
    for ((part, idle, pressed), at) in arrows.into_iter().zip(parts.arrows) {
        let index = if state.shows_pressed(part) {
            pressed
        } else {
            idle
        };
        let cell = ImageCell {
            index,
            cell: [16, 16],
            sheet: [64, 16],
        };
        skin::image(
            out,
            res,
            arrows_art,
            Some(cell),
            at,
            scale,
            [255; 4],
            Blend::Alpha,
        );
    }
    if let Some(thumb) = parts.thumb {
        skin::nine_slice(out, res, thumb_art, thumb, scale, [255; 4], Blend::Alpha);
    }
}

/// Applies a bar action to `bar`: line moves by
/// `increment`, page moves by the page less one increment.
pub fn apply_action(bar: &mut ScrollBar, increment: i32, action: BarAction) {
    let page = i32::try_from(bar.range().page).unwrap_or(i32::MAX);
    match action {
        BarAction::LineDown => bar.inc_pos(increment),
        BarAction::LineUp => bar.inc_pos(increment.saturating_neg()),
        BarAction::PageDown => bar.inc_pos(page.saturating_sub(increment)),
        BarAction::PageUp => bar.inc_pos(increment.saturating_sub(page)),
        BarAction::SetPos(p) => bar.set_pos(p),
    }
}

pub(super) fn to_f32(v: i32) -> f32 {
    // Positions are frame units: exact in f32 far beyond any view.
    #[expect(clippy::cast_precision_loss, reason = "see above")]
    let f = v as f32;
    f
}

/// Rounds to the nearest, half away from zero (`roundf`).
#[expect(
    clippy::cast_possible_truncation,
    reason = "positions are frame units, within i32"
)]
pub(super) fn round(v: f32) -> i32 {
    v.round() as i32
}

#[cfg(test)]
#[allow(clippy::float_cmp, reason = "exactly representable fixture values")]
mod tests;
