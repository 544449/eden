//! Tooltips: the client's tip frame, its skin and the basic text tip.
//!
//! A frame registers a [`Tip`] and a [`TipPlacement`]; nothing is built until
//! the pointer makes that frame's tip the active one. There is one active tip,
//! shown on the move that reaches its owner and dropped on the move that
//! leaves it: no delay, no fade. It sits against its OWNER's rect, never the
//! pointer, and nothing clamps it to the screen: an owner that wants the flip
//! asks for [`TipPlacement::beside`].
//!
//! | Here | What it is |
//! |---|---|
//! | [`TipLayer::register`] | gives a frame its tip |
//! | [`TipLayer::set_position`] | sets where its tip goes |
//! | [`TipLayer::update`] | picks the active tip from the pointer |
//! | [`place`] | places a tip against its owner |
//! | [`TipPlacement::beside`] | the party list's placement |
//! | [`max_width`] | the wrap width of a tip style |
//! | [`SKIN`], [`BORDER`], [`FILL_INSET`] | the tip's look |
//!
//! The composition root calls [`TipLayer::update`] after input and
//! [`TipLayer::paint`] after the tree's popups (`Tree::frame_with`): the tip is
//! a popup newer than every other.
//!
//! Tip text is [`RichText`]: authored, or markup through
//! `eden_client::ui_art::rich_text`. The client's tip text is multi-line
//! markup, so markup is its native form. Runtime text goes only in
//! [`draw_label_tip_in`]'s lines (Eden's tool windows).

use std::collections::BTreeMap;

use crate::game::skin;
use crate::game::text::{self, LayoutFlags, TextRequest};
use crate::game::tree::{FrameId, Tree};
use crate::game::ui_art::RichText;
use crate::game::{Blend, Control, DrawList, FrameView, Rect, Resources, UiScale, Unit};

/// Placement flag bits, the client's values for both the anchor and the pivot.
/// Names are Eden's screen sides. An axis with neither bit set means its
/// centre.
pub mod side {
    /// The bottom edge (the client's `y0`; it is y-up). Checked before [`TOP`].
    pub const BOTTOM: u32 = 0x1;
    /// The left edge. Checked before [`RIGHT`].
    pub const LEFT: u32 = 0x2;
    /// The right edge.
    pub const RIGHT: u32 = 0x4;
    /// The top edge.
    pub const TOP: u32 = 0x8;
}

/// Tip style bits.
pub mod style {
    /// Wrap at 200 units. Tested first.
    pub const NARROW: u32 = 0x1000;
    /// Wrap at 600 units (web link tips).
    pub const WIDE: u32 = 0x2000;
}

/// The tip skin, a 32 × 32 nine-slice over the tip's frame
/// rect: 143005 when the tip's colour has alpha 0, which is the default.
pub const SKIN: u32 = 143_005;
/// The skin under a coloured tip (alpha ≠ 0), over a solid fill of the colour.
pub const SKIN_COLOURED: u32 = 284_000;
/// The fill of a coloured tip sits this far inside the frame rect, under the
/// skin.
pub const FILL_INSET: Unit = 2.0;
/// The client border, `[left, top, right, bottom]` in Eden's y-down order. The
/// client returns y-up `{7, 9, 7, 9}`. It is 20 at the top with a close button,
/// which a hover tip never has.
pub const BORDER: [Unit; 4] = [7.0, 9.0, 7.0, 9.0];

/// The band cache key for tip text: the tip is its own frame, never its owner.
const TIP_FRAME: FrameId = FrameId::synthetic(u32::MAX);

/// Where a tip goes: an anchor point on the owner's rect, the tip's pivot
/// point placed on it, then an offset.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TipPlacement {
    /// [`side`] bits: the point on the owner.
    pub anchor: u32,
    /// [`side`] bits: the point of the tip placed there.
    pub pivot: u32,
    /// Added last. **Y-up, as the client stores it**: `+y` moves the tip up.
    pub offset: [Unit; 2],
}

impl Default for TipPlacement {
    /// The default: anchor `0xc`, pivot `3`, no offset.
    /// The tip's bottom-left corner sits on the owner's top-right corner.
    fn default() -> Self {
        Self {
            anchor: side::TOP | side::RIGHT,
            pivot: side::BOTTOM | side::LEFT,
            offset: [0.0, 0.0],
        }
    }
}

impl TipPlacement {
    /// The party list's rule: the tip hangs down beside the owner, tops
    /// level. It goes on the owner's left when the owner's centre is right of
    /// the screen's centre, else on its right (anchor `0xa` / pivot `0xc`, or
    /// `0xc` / `0xa`).
    pub fn beside(owner: Rect, screen_w: Unit) -> Self {
        let (anchor, pivot) = if owner.x + owner.w / 2.0 > screen_w / 2.0 {
            (side::LEFT | side::TOP, side::RIGHT | side::TOP)
        } else {
            (side::RIGHT | side::TOP, side::LEFT | side::TOP)
        };
        Self {
            anchor,
            pivot,
            offset: [0.0, 0.0],
        }
    }
}

/// The tip's rect for an owner rect and a tip size.
/// No clamp. The pivot picks which of the tip's edges lands on the anchor.
pub fn place(owner: Rect, size: [Unit; 2], p: &TipPlacement) -> Rect {
    let mid = Unit::midpoint;
    let ax = if p.anchor & side::LEFT != 0 {
        owner.x
    } else if p.anchor & side::RIGHT != 0 {
        owner.right()
    } else {
        mid(owner.x, owner.right())
    };
    let ay = if p.anchor & side::BOTTOM != 0 {
        owner.bottom()
    } else if p.anchor & side::TOP != 0 {
        owner.y
    } else {
        mid(owner.y, owner.bottom())
    };
    let [w, h] = size;
    let x = if p.pivot & side::LEFT != 0 {
        ax
    } else if p.pivot & side::RIGHT != 0 {
        ax - w
    } else {
        ax - w / 2.0
    };
    let top = if p.pivot & side::BOTTOM != 0 {
        ay - h
    } else if p.pivot & side::TOP != 0 {
        ay
    } else {
        ay - h / 2.0
    };
    Rect::new(x + p.offset[0], top - p.offset[1], w, h)
}

/// [`place`], then kept inside `screen` (OURS: the client
/// has no engine clamp and lets
/// a tip run off its full-screen window; Eden's window is smaller). An axis
/// that overflows is flipped to the owner's other side (anchor, pivot and
/// offset mirrored, as the party list's own flip does); what still
/// overflows is pushed back in, the top-left kept on screen first.
///
/// OURS: its edges then lie on whole device pixels ([`on_pixels`]).
#[must_use]
pub fn place_on_screen(owner: Rect, size: [Unit; 2], p: &TipPlacement, scale: &UiScale) -> Rect {
    let [w, h] = scale.screen;
    place_in(owner, size, p, Rect::new(0.0, 0.0, w, h), scale)
}

/// [`place_on_screen`] inside `bounds` (a window's client area, absolute).
#[must_use]
pub fn place_in(
    owner: Rect,
    size: [Unit; 2],
    p: &TipPlacement,
    bounds: Rect,
    scale: &UiScale,
) -> Rect {
    /// Mirrors the `a` / `b` bits of `word`.
    const fn swap(word: u32, a: u32, b: u32) -> u32 {
        let rest = word & !(a | b);
        let mut out = rest;
        if word & a != 0 {
            out |= b;
        }
        if word & b != 0 {
            out |= a;
        }
        out
    }
    let over_x = |r: Rect| r.x < bounds.x || r.right() > bounds.right();
    let over_y = |r: Rect| r.y < bounds.y || r.bottom() > bounds.bottom();
    let mut rect = place(owner, size, p);
    if over_x(rect) {
        let flipped = TipPlacement {
            anchor: swap(p.anchor, side::LEFT, side::RIGHT),
            pivot: swap(p.pivot, side::LEFT, side::RIGHT),
            offset: [-p.offset[0], p.offset[1]],
        };
        let r = place(owner, size, &flipped);
        if !over_x(r) {
            rect.x = r.x;
        }
    }
    if over_y(rect) {
        let flipped = TipPlacement {
            anchor: swap(p.anchor, side::TOP, side::BOTTOM),
            pivot: swap(p.pivot, side::TOP, side::BOTTOM),
            offset: [p.offset[0], -p.offset[1]],
        };
        let r = place(owner, size, &flipped);
        if !over_y(r) {
            rect.y = r.y;
        }
    }
    on_pixels(rect, bounds, scale.px_per_unit)
}

/// `rect` on whole device pixels, `px` to a unit, and inside `bounds`, the
/// top-left first: its size up to the next pixel, its place to the nearest.
/// The skin's border is one texel wide, and between two pixels it smears.
fn on_pixels(rect: Rect, bounds: Rect, px: f32) -> Rect {
    let axis = |at: Unit, len: Unit, least: Unit, most: Unit| {
        let len = whole_length(len, px);
        let (least, most) = ((least * px - NOISE).ceil(), (most * px + NOISE).floor());
        let at = (at * px).round().min(most - len).max(least);
        (at / px, len / px)
    };
    let (x, w) = axis(rect.x, rect.w, bounds.x, bounds.right());
    let (y, h) = axis(rect.y, rect.h, bounds.y, bounds.bottom());
    Rect::new(x, y, w, h)
}

/// Float noise is no pixel of its own.
const NOISE: f32 = 0.01;

/// A box `len` units long in whole device pixels, `k` to a unit.
fn whole_length(len: Unit, k: f32) -> f32 {
    (len * k - NOISE).ceil()
}

/// Draws a box in the tip's skin that is no tip, `fill` behind it, and says
/// where: what it holds goes there.
///
/// OURS: at `rect`, its edges on whole device pixels as a tip's are, but
/// where a window's edge cuts it off, it stays cut off.
pub fn draw_box(
    out: &mut DrawList,
    res: &mut Resources,
    rect: Rect,
    scale: &UiScale,
    tint: [u8; 4],
    fill: Option<[u8; 4]>,
) -> Rect {
    let px = scale.px_per_unit;
    let axis = |at: Unit, len: Unit| ((at * px).round() / px, whole_length(len, px) / px);
    let ((x, w), (y, h)) = (axis(rect.x, rect.w), axis(rect.y, rect.h));
    let rect = Rect::new(x, y, w, h);
    if let Some(fill) = fill {
        let inside = Rect::new(
            x + FILL_INSET,
            y + FILL_INSET,
            w - 2.0 * FILL_INSET,
            h - 2.0 * FILL_INSET,
        );
        skin::solid(out, inside, scale, fill);
    }
    skin::nine_slice(out, res, SKIN, rect, scale, tint, Blend::Alpha);
    rect
}

/// A frame that is only the box of [`draw_box`].
#[derive(Debug)]
pub struct TipBox;

impl Control for TipBox {
    fn kind(&self) -> &'static str {
        "tip_box"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        draw_box(out, res, view.rect, view.scale, [0xff; 4], None);
    }
}

/// The text wrap width for a tip style: 200 with [`style::NARROW`], else 600
/// with [`style::WIDE`], else 400.
pub const fn max_width(style: u32) -> Unit {
    if style & style::NARROW != 0 {
        200.0
    } else if style & style::WIDE != 0 {
        600.0
    } else {
        400.0
    }
}

/// The tip frame size for a laid-out text size: the text plus [`BORDER`].
/// A tip is its text's native size plus the client border.
pub fn frame_size(text: [Unit; 2]) -> [Unit; 2] {
    [
        text[0] + BORDER[0] + BORDER[2],
        text[1] + BORDER[1] + BORDER[3],
    ]
}

/// What a frame's tip shows.
#[derive(Clone, Debug)]
pub struct Tip {
    /// The text: authored or markup, never runtime text.
    pub text: RichText,
    /// [`style`] bits.
    pub style: u32,
    /// Straight RGBA. Alpha 0 (the default) = the plain skin, no fill.
    pub colour: [u8; 4],
}

impl Tip {
    /// A text tip at the default width.
    pub fn text(text: RichText) -> Self {
        Self {
            text,
            style: 0,
            colour: [0; 4],
        }
    }

    /// The same tip with `style` bits.
    #[must_use]
    pub fn with_style(mut self, style: u32) -> Self {
        self.style = style;
        self
    }
}

/// One owner's record. The placement outlives the tip, as the client's does:
/// a position set before the tip is registered is kept.
#[derive(Clone, Debug, Default)]
struct Record {
    tip: Option<Tip>,
    placement: TipPlacement,
}

/// Every frame's tip record and the one active tip.
#[derive(Debug, Default)]
pub struct TipLayer {
    records: BTreeMap<FrameId, Record>,
    /// The owner whose tip is up.
    active: Option<FrameId>,
    /// Bumped whenever the shown tip is rebuilt: the text band key.
    generation: u32,
}

impl TipLayer {
    /// `owner` shows `tip`. Replaces an earlier tip and
    /// keeps its placement; an active tip is rebuilt.
    pub fn register(&mut self, owner: FrameId, tip: Tip) {
        self.records.entry(owner).or_default().tip = Some(tip);
        self.rebuild_if_active(owner);
    }

    /// Removes `owner`'s tip. Returns whether a tip was registered.
    pub fn unregister(&mut self, owner: FrameId) -> bool {
        let had = self
            .records
            .get_mut(&owner)
            .and_then(|r| r.tip.take())
            .is_some();
        self.rebuild_if_active(owner);
        had
    }

    /// Whether `owner` has a tip.
    pub fn is_registered(&self, owner: FrameId) -> bool {
        self.records.get(&owner).is_some_and(|r| r.tip.is_some())
    }

    /// Where `owner`'s tip goes. An active tip is
    /// rebuilt there.
    pub fn set_position(&mut self, owner: FrameId, placement: TipPlacement) {
        self.records.entry(owner).or_default().placement = placement;
        self.rebuild_if_active(owner);
    }

    /// `owner`'s placement ([`TipPlacement::default`] if never set).
    pub fn placement(&self, owner: FrameId) -> TipPlacement {
        self.records
            .get(&owner)
            .map_or_else(TipPlacement::default, |r| r.placement)
    }

    /// The active tip is now the one
    /// under the pointer in `tree`. A different owner drops the old tip at
    /// once and shows its own on the same call (the client's tip has no timer).
    pub fn update(&mut self, tree: &Tree) {
        let owner = self.owner_under(tree);
        if owner != self.active {
            self.active = owner;
            self.generation = self.generation.wrapping_add(1);
        }
    }

    /// The owner whose tip is up: registered, and under the pointer at the
    /// last [`Self::update`].
    pub fn shown(&self) -> Option<FrameId> {
        self.active.filter(|&o| self.is_registered(o))
    }

    /// The frame whose tip the pointer asks for: the frame under the pointer,
    /// and only its own tip — no ancestor walk. On a mouse move the client takes
    /// the frame under the point (mouse-disabled frames are passed through to
    /// what is beneath) and makes that frame's own tip the active one, or none
    /// with no frame. While a press holds the capture the owner does not change.
    fn owner_under(&self, tree: &Tree) -> Option<FrameId> {
        // Android: the touch client's rule:
        // no hover tips; a finger held on a frame shows its tip, a lift hides it.
        #[cfg(target_os = "android")]
        return tree
            .has_capture()
            .then(|| tree.hovered())
            .flatten()
            .filter(|&id| self.is_registered(id));
        #[cfg(not(target_os = "android"))]
        {
            if tree.has_capture() {
                return self.active;
            }
            tree.hovered().filter(|&id| self.is_registered(id))
        }
    }

    /// `owner`'s tip frame rect, frame units, for an owner at `owner_rect`.
    pub fn tip_rect(
        &self,
        owner: FrameId,
        owner_rect: Rect,
        res: &mut Resources,
        scale: &UiScale,
    ) -> Option<Rect> {
        let tip = self.records.get(&owner)?.tip.as_ref()?;
        let wrap = wrap_width(tip.style, scale);
        let req = self.request(tip, Rect::new(0.0, 0.0, wrap, scale.screen[1]));
        let size = frame_size(text::measure(res, &req, scale));
        Some(place_on_screen(
            owner_rect,
            size,
            &self.placement(owner),
            scale,
        ))
    }

    /// Draws the shown tip into `out`, on top of what is there: call it after
    /// the tree's popups.
    pub fn paint(&self, tree: &Tree, out: &mut DrawList, res: &mut Resources) {
        let Some(owner) = self.shown().filter(|&o| shown_in(tree, o)) else {
            return;
        };
        let Some(owner_rect) = tree.abs_rect(owner) else {
            return;
        };
        let scale = *tree.scale();
        if let Some(rect) = self.tip_rect(owner, owner_rect, res, &scale) {
            self.draw(owner, rect, out, res, &scale);
        }
    }

    /// The fill (coloured tips
    /// only), the skin, the text inside [`BORDER`].
    fn draw(
        &self,
        owner: FrameId,
        rect: Rect,
        out: &mut DrawList,
        res: &mut Resources,
        scale: &UiScale,
    ) {
        let Some(tip) = self.records.get(&owner).and_then(|r| r.tip.as_ref()) else {
            return;
        };
        let art = if tip.colour[3] == 0 {
            SKIN
        } else {
            let fill = Rect::new(
                rect.x + FILL_INSET,
                rect.y + FILL_INSET,
                rect.w - 2.0 * FILL_INSET,
                rect.h - 2.0 * FILL_INSET,
            );
            skin::solid(out, fill, scale, tip.colour);
            SKIN_COLOURED
        };
        skin::nine_slice(out, res, art, rect, scale, [255; 4], Blend::Alpha);
        let text_rect = Rect::new(
            rect.x + BORDER[0],
            rect.y + BORDER[1],
            wrap_width(tip.style, scale),
            rect.h - BORDER[1] - BORDER[3],
        );
        text::text(out, res, &self.request(tip, text_rect), scale);
    }

    fn request<'a>(&self, tip: &'a Tip, rect: Rect) -> TextRequest<'a> {
        TextRequest {
            text: &tip.text,
            rect,
            style: u32::MAX,
            extra_effects: 0,
            colour: None,
            flags: LayoutFlags(0),
            hovered_anchor: None,
            slots: &[],
            frame: TIP_FRAME,
            generation: self.generation,
        }
    }

    fn rebuild_if_active(&mut self, owner: FrameId) {
        if self.active == Some(owner) {
            self.generation = self.generation.wrapping_add(1);
        }
    }
}

/// The band cache key for a line tip's text (its own frame, as the tip's).
const LINE_TIP_FRAME: FrameId = FrameId::synthetic(u32::MAX - 1);

/// A tip of client- or wire-string lines, one under the other, for `owner`
/// (absolute rect) at [`TipPlacement::default`], drawn as a text tip is
/// ([`SKIN`], [`BORDER`], [`max_width`] of style 0): what a control whose
/// tip is built from labels (the upkeep info,
/// the experience bar) draws while it is hovered. A line still loading is left
/// out; nothing is drawn until one has landed. **Eden's**: drawn by the
/// owner's control, not as a popup, held back to draw above every frame
/// ([`DrawList::on_top`]).
pub fn draw_line_tip(
    out: &mut DrawList,
    res: &mut Resources,
    scale: &UiScale,
    owner: Rect,
    keys: &[eden_client::ui_strings::StringKey],
) {
    draw_line_tip_placed(out, res, scale, owner, &TipPlacement::default(), keys);
}

/// [`draw_line_tip`] at `placement`.
pub fn draw_line_tip_placed(
    out: &mut DrawList,
    res: &mut Resources,
    scale: &UiScale,
    owner: Rect,
    placement: &TipPlacement,
    keys: &[eden_client::ui_strings::StringKey],
) {
    let lines: Vec<_> = keys.iter().map(|&k| (k, None)).collect();
    draw_line_tip_coloured(out, res, scale, owner, placement, &lines);
}

/// [`draw_line_tip_placed`] with `icon` (an
/// image-list cell) in front of the first line at `1.5 ×` its height
/// (GWToolbox `WorldMapWidget`'s elite tip: the profession icon, `SameLine`,
/// the text). `None` is [`draw_line_tip_placed`].
pub fn draw_line_tip_icon(
    out: &mut DrawList,
    res: &mut Resources,
    scale: &UiScale,
    owner: Rect,
    placement: &TipPlacement,
    keys: &[eden_client::ui_strings::StringKey],
    icon: Option<(u32, crate::game::skin::ImageCell)>,
) {
    let kept = TipSlots::default();
    let mut slots = kept.0.borrow_mut();
    for &key in keys {
        slots.push(crate::game::strings::TextSlot::new(key));
    }
    let shown: Vec<_> = slots
        .iter()
        .filter_map(|slot| crate::game::strings::shown(slot, res.strings()))
        .collect();
    let lines: Vec<_> = shown.iter().map(|(t, g)| TipLine::landed(t, *g)).collect();
    let screen = Rect::new(0.0, 0.0, scale.screen[0], scale.screen[1]);
    paint_lines_icon(out, res, scale, owner, placement, screen, &lines, icon);
}

/// [`draw_line_tip_placed`] with a colour per line: `Some` is that
/// line's own text colour, `None` the
/// text's (white).
pub fn draw_line_tip_coloured(
    out: &mut DrawList,
    res: &mut Resources,
    scale: &UiScale,
    owner: Rect,
    placement: &TipPlacement,
    keys: &[(eden_client::ui_strings::StringKey, Option<[u8; 4]>)],
) {
    draw_line_tip_kept(
        out,
        res,
        scale,
        owner,
        placement,
        keys,
        &TipSlots::default(),
    );
}

/// A text tip: `rich` in a [`SKIN`] box sized to it ([`frame_size`],
/// wrapped at [`max_width`] of style 0) and placed by `placement` beside
/// `owner` on the screen. `frame` and `generation` key its band cache.
/// **Eden's**: drawn by the owner's control, as [`draw_line_tip`].
#[allow(clippy::too_many_arguments, reason = "one tip's inputs")]
pub fn draw_text_tip(
    out: &mut DrawList,
    res: &mut Resources,
    scale: &UiScale,
    owner: Rect,
    placement: &TipPlacement,
    rich: &RichText,
    slots: &[text::SlotValue<'_>],
    frame: FrameId,
    generation: u32,
) {
    let wrap = max_width(0);
    let mut req = TextRequest {
        text: rich,
        rect: Rect::new(0.0, 0.0, wrap, 0.0),
        style: u32::MAX,
        extra_effects: 0,
        colour: None,
        flags: LayoutFlags(0),
        hovered_anchor: None,
        slots,
        frame,
        generation,
    };
    let size = text::measure(res, &req, scale);
    let rect = place_on_screen(owner, frame_size(size), placement, scale);
    // Above every frame, as the client's tip frame is.
    out.on_top(|out| {
        skin::nine_slice(out, res, SKIN, rect, scale, [0xff; 4], Blend::Alpha);
        req.rect = Rect::new(rect.x + BORDER[0], rect.y + BORDER[1], wrap, size[1]);
        let _ = text::text(out, res, &req, scale);
    });
}

/// A line tip's slots, kept by the control that draws the tip: a line whose
/// key changes while it shows (the XP left) keeps its text until the new
/// one lands (the `strings` module doc's hold). Fresh slots, as the other
/// `draw_line_tip*` take, draw a line only once it has landed.
#[derive(Debug, Default)]
pub struct TipSlots(std::cell::RefCell<Vec<crate::game::strings::TextSlot>>);

/// [`draw_line_tip_coloured`] with the owner's kept [`TipSlots`].
pub fn draw_line_tip_kept(
    out: &mut DrawList,
    res: &mut Resources,
    scale: &UiScale,
    owner: Rect,
    placement: &TipPlacement,
    keys: &[(eden_client::ui_strings::StringKey, Option<[u8; 4]>)],
    kept: &TipSlots,
) {
    let mut slots = kept.0.borrow_mut();
    slots.truncate(keys.len());
    for (i, &(key, _)) in keys.iter().enumerate() {
        match slots.get_mut(i) {
            Some(slot) => slot.set_key(key),
            None => slots.push(crate::game::strings::TextSlot::new(key)),
        }
    }
    let shown: Vec<_> = slots
        .iter()
        .zip(keys)
        .filter_map(|(slot, &(_, colour))| {
            let (t, generation) = crate::game::strings::shown(slot, res.strings())?;
            Some((t, generation, colour))
        })
        .collect();
    let lines: Vec<_> = shown
        .iter()
        .map(|(t, g, colour)| TipLine {
            colour: *colour,
            ..TipLine::landed(t, *g)
        })
        .collect();
    let screen = Rect::new(0.0, 0.0, scale.screen[0], scale.screen[1]);
    paint_lines(out, res, scale, owner, placement, screen, &lines);
}

/// A line tip whose lines are labels: a client or Eden string (left out
/// while loading, as [`draw_line_tip`]'s) or a runtime text (Eden's tool
/// windows: a piece's caption, its chat command), placed inside `bounds`
/// (absolute; [`place_in`]). Measured and placed in the paint that draws
/// it, so its first frame is already its size.
pub fn draw_label_tip_in(
    out: &mut DrawList,
    res: &mut Resources,
    scale: &UiScale,
    owner: Rect,
    placement: &TipPlacement,
    bounds: Rect,
    labels: &[text::LabelText],
) {
    /// A line's runs: authored, or a string as it landed.
    enum Line<'a> {
        Authored(&'a RichText),
        Landed(crate::game::strings::Shown),
    }
    let shown: Vec<(Line<'_>, u32)> = labels
        .iter()
        .filter_map(|l| match l {
            text::LabelText::Authored(rich) => Some((Line::Authored(rich), 0)),
            text::LabelText::Client(slot) => {
                let (t, generation) = crate::game::strings::shown(slot, res.strings())?;
                Some((Line::Landed(t), generation))
            }
            text::LabelText::Piece(text) => {
                let text = crate::game::strings::Shown::Text(std::sync::Arc::clone(text));
                Some((Line::Landed(text), 0))
            }
        })
        .collect();
    let lines: Vec<_> = shown
        .iter()
        .map(|(l, g)| match l {
            Line::Authored(text) => TipLine {
                text,
                slots: Vec::new(),
                generation: *g,
                colour: None,
            },
            Line::Landed(t) => TipLine::landed(t, *g),
        })
        .collect();
    paint_lines(out, res, scale, owner, placement, bounds, &lines);
}

/// One line of a line tip.
struct TipLine<'a> {
    text: &'a RichText,
    /// What fills its slots (a wire string's literals: a name).
    slots: Vec<text::SlotValue<'a>>,
    generation: u32,
    /// The line's own colour; `None`: the text's.
    colour: Option<[u8; 4]>,
}

impl<'a> TipLine<'a> {
    /// A string as it landed.
    fn landed(shown: &'a crate::game::strings::Shown, generation: u32) -> Self {
        Self {
            text: shown.rich(),
            slots: shown.slots(),
            generation,
            colour: None,
        }
    }

    fn request(&self, rect: Rect) -> TextRequest<'_> {
        TextRequest {
            text: self.text,
            rect,
            style: u32::MAX,
            extra_effects: 0,
            colour: self.colour,
            flags: LayoutFlags(0),
            hovered_anchor: None,
            slots: &self.slots,
            frame: LINE_TIP_FRAME,
            generation: self.generation,
        }
    }
}

/// The lines in one [`SKIN`] box sized to them ([`frame_size`], wrapped at
/// [`max_width`] of style 0), placed by `placement` inside `bounds`.
fn paint_lines(
    out: &mut DrawList,
    res: &mut Resources,
    scale: &UiScale,
    owner: Rect,
    placement: &TipPlacement,
    bounds: Rect,
    lines: &[TipLine<'_>],
) {
    paint_lines_icon(out, res, scale, owner, placement, bounds, lines, None);
}

/// The gap between a first-line icon and its text.
const ICON_GAP: Unit = 4.0;

/// [`paint_lines`] with an optional icon cell before the first line, `1.5 ×`
/// that line's height; the first row is as tall as the taller of the two,
/// its text centred on the icon.
#[expect(
    clippy::too_many_arguments,
    reason = "paint_lines' arguments and the icon"
)]
fn paint_lines_icon(
    out: &mut DrawList,
    res: &mut Resources,
    scale: &UiScale,
    owner: Rect,
    placement: &TipPlacement,
    bounds: Rect,
    lines: &[TipLine<'_>],
    icon: Option<(u32, crate::game::skin::ImageCell)>,
) {
    if lines.is_empty() {
        return;
    }
    let wrap = max_width(0);
    let sizes: Vec<[Unit; 2]> = lines
        .iter()
        .map(|l| text::measure(res, &l.request(Rect::new(0.0, 0.0, wrap, 0.0)), scale))
        .collect();
    // The icon's side: 1.5 × the first line (GWToolbox), 0 without one.
    let side = icon.map_or(0.0, |_| sizes.first().map_or(0.0, |s| s[1]) * 1.5);
    let indent = if side > 0.0 { side + ICON_GAP } else { 0.0 };
    let w = sizes
        .iter()
        .enumerate()
        .map(|(i, s)| if i == 0 { s[0] + indent } else { s[0] })
        .fold(0.0, Unit::max);
    let first = sizes.first().map_or(0.0, |s| s[1]);
    let h: Unit = sizes.iter().map(|s| s[1]).sum::<Unit>() + (side - first).max(0.0);
    let rect = place_in(owner, frame_size([w, h]), placement, bounds, scale);
    // Above every frame, as the client's tip frame is.
    out.on_top(|out| {
        paint_box(
            out,
            res,
            scale,
            rect,
            lines,
            &sizes,
            icon,
            (side, indent, wrap),
        );
    });
}

/// [`paint_lines_icon`]'s box at `rect`: the skin, the icon, the lines.
#[expect(clippy::too_many_arguments, reason = "paint_lines_icon's measures")]
fn paint_box(
    out: &mut DrawList,
    res: &mut Resources,
    scale: &UiScale,
    rect: Rect,
    lines: &[TipLine<'_>],
    sizes: &[[Unit; 2]],
    icon: Option<(u32, crate::game::skin::ImageCell)>,
    (side, indent, wrap): (Unit, Unit, Unit),
) {
    skin::nine_slice(out, res, SKIN, rect, scale, [0xff; 4], Blend::Alpha);
    let mut y = rect.y + BORDER[1];
    for (i, (line, size)) in lines.iter().zip(sizes).enumerate() {
        let (x, row) = if i == 0 && side > 0.0 {
            if let Some((file, cell)) = icon {
                let at = Rect::new(rect.x + BORDER[0], y, side, side);
                skin::image(
                    out,
                    res,
                    file,
                    Some(cell),
                    at,
                    scale,
                    [0xff; 4],
                    Blend::Alpha,
                );
            }
            (rect.x + BORDER[0] + indent, side.max(size[1]))
        } else {
            (rect.x + BORDER[0], size[1])
        };
        let ty = y + ((row - size[1]) * 0.5).max(0.0);
        let req = line.request(Rect::new(x, ty, wrap, size[1]));
        text::text(out, res, &req, scale);
        y += row;
    }
}

/// Whether `id` and every ancestor are visible: a hidden window's children
/// show no tip.
fn shown_in(tree: &Tree, id: FrameId) -> bool {
    let mut at = Some(id);
    while let Some(f) = at {
        if !tree.visible(f) {
            return false;
        }
        at = tree.parent(f);
    }
    true
}

/// [`max_width`], but never wider than the screen less the border.
fn wrap_width(style: u32, scale: &UiScale) -> Unit {
    max_width(style).min((scale.screen[0] - BORDER[0] - BORDER[2]).max(0.0))
}

#[cfg(test)]
mod tests;
