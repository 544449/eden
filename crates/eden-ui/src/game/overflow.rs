//! The overflow census: content that shows past the window it belongs to.
//!
//! The client never relies on a window to clip. A window does not clip
//! (`widgets/window_frame.rs` `Window::clips_self`), so its children draw under
//! the parent's clip; only a clipping frame or a scroll view ([`ScrollView`])
//! narrows it. Each window LAYS OUT its content
//! to fit instead: text wraps in its rect, long content sits in a scroll
//! view. So an overflow is a per-window layout defect, and [`census`] finds
//! the three kinds:
//!
//! - [`OverflowKind::Rect`]: a frame's rect is not inside its window's
//!   client rect and no frame between them clips. Only the outermost such
//!   frame is reported, not each of its descendants.
//! - [`OverflowKind::Text`]: a string laid out to wrap (no `NO_WRAP`) shows
//!   past its own frame's rect: it did not fit and nothing clipped it. A
//!   `NO_WRAP` label running past its button is the client's own behaviour
//!   (`text::client_clip`) and is not flagged unless it leaves the window.
//! - [`OverflowKind::TextWindow`]: any string a frame inside a window drew
//!   shows past that window's client rect.
//! - [`OverflowKind::Scroll`]: a scroll view's children reach past both the
//!   view and the content height its scroll range was given: content no
//!   scrolling reaches.
//! - [`OverflowKind::Control`], a control's text (a button,
//!   an edit, a check box, a drop list; wrapping or not) wider than the
//!   control; [`OverflowKind::Wrapped`], a one-line label, check box or
//!   button whose text broke onto more lines. Report-only in the census
//!   (`eden-cli ui_demo::overflow`); the converted toolbox windows must
//!   have none.
//!
//! A frame's window is its nearest ancestor that is a [`Window`] (kind
//! `window`); a frame with none belongs to its top-level frame (a HUD
//! frame, a pregame screen). Text comes from [`TextInk`]s recorded while the
//! tree painted ([`Tree::paint_text_inks`]): the visible bounds of each
//! string's quads, each within its own scissor.
//!
//! [`Window`]: super::widgets::window_frame::Window

use std::collections::{BTreeMap, BTreeSet};

use super::scale::{DeviceRect, Rect};
use super::tree::{FrameId, Tree};
use super::widgets::scroll_view::ScrollView;

/// What a rect may stick out by before it counts, device px: a soft
/// shadow's pixel, a rounding to whole pixels.
pub const SLACK_PX: f32 = 2.0;

/// The [`Window`](super::widgets::window_frame::Window) control's kind tag.
const WINDOW_KIND: &str = "window";
/// The [`ScrollView`] control's kind tag.
const SCROLL_VIEW_KIND: &str = "scroll_view";

/// One drawn string (`text::text_runs`), recorded while the tree paints.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextInk {
    /// The frame that drew it (`TextRequest::frame`).
    pub frame: FrameId,
    /// Its quads' bounds, each within its scissor, device px.
    pub visible: DeviceRect,
    /// Laid out to wrap (no `LayoutFlags::NO_WRAP`).
    pub wraps: bool,
    /// Its laid-out lines.
    pub lines: usize,
    /// A one-line `V_CENTRE` or `NO_WRAP` text in a box at most two lines
    /// high: where its cap band is drawn and its box, for [`off_centre`]
    /// and the interface size guard.
    pub centring: Option<Centring>,
}

/// A one-line text's drawn cap band and its box,
/// device px.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Centring {
    /// The cap band ('H' top to baseline) across the text's box.
    pub cap: DeviceRect,
    /// The text's layout rect.
    pub own: DeviceRect,
    /// The rule it was placed by.
    pub placement: super::text::LinePlacement,
    /// Its first run's face.
    pub face: u32,
    /// Where the rule puts the cap band's middle before the line snaps to
    /// the glyph texel (`cap`'s middle is this within half a texel).
    pub ideal: f32,
    /// The point of `own` the line is placed from: its middle (`V_CENTRE`),
    /// its bottom (`BOTTOM`) or its top.
    pub anchor: f32,
    /// Drawn at a face step of its own (a text-size offset), not the
    /// interface size's.
    pub own_size: bool,
}

/// The one-line texts placed by their cap band
/// ([`super::text::LinePlacement::CapBand`]: the toolbox look's, a bar's)
/// whose cap band's middle sits more than [`OFF_CENTRE_PX`] off their box's
/// middle, `px` the distance ([`OverflowKind::OffCentre`]; `inner` the band,
/// `outer` the box). Not part of [`census`].
pub fn off_centre(tree: &Tree, inks: &[TextInk]) -> Vec<Overflow> {
    let mut found = Findings::default();
    for ink in inks {
        let Some(c) = ink.centring else { continue };
        if c.placement != super::text::LinePlacement::CapBand || !tree.shown(ink.frame) {
            continue;
        }
        let px = ((c.cap.y + c.cap.h * 0.5) - (c.own.y + c.own.h * 0.5)).abs();
        if px > OFF_CENTRE_PX {
            found.keep(Overflow {
                window: window_of(tree, ink.frame).unwrap_or(ink.frame),
                frame: ink.frame,
                kind: OverflowKind::OffCentre,
                px,
                inner: c.cap,
                outer: c.own,
            });
        }
    }
    found.0.into_values().collect()
}

/// The most a cap band's middle may sit off its
/// box's middle, device px (the glyph origin snaps to whole font pixels).
pub const OFF_CENTRE_PX: f32 = 1.0;

/// What overflows. See the module docs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum OverflowKind {
    /// A frame rect past its window's client rect, unclipped.
    Rect,
    /// Wrapping text past its own frame's rect, unclipped.
    Text,
    /// Text past its window's client rect.
    TextWindow,
    /// Scroll-view content past the view's scroll range.
    Scroll,
    /// A control's text wider than the control.
    Control,
    /// A one-line control's text on more lines.
    Wrapped,
    /// A one-line toolbox text's cap band off its box's middle
    /// ([`off_centre`]).
    OffCentre,
}

impl OverflowKind {
    /// The census table's tag.
    pub fn label(self) -> &'static str {
        match self {
            Self::Rect => "rect",
            Self::Text => "text",
            Self::TextWindow => "text_window",
            Self::Scroll => "scroll",
            Self::Control => "control",
            Self::Wrapped => "wrapped",
            Self::OffCentre => "off_centre",
        }
    }
}

/// One finding.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Overflow {
    /// The window (or top-level frame) the frame belongs to.
    pub window: FrameId,
    /// The frame that overflows (for text, the frame that drew it).
    pub frame: FrameId,
    /// What overflows.
    pub kind: OverflowKind,
    /// By how much, device px: the largest side's excess.
    pub px: f32,
    /// What overflows, device px: the frame rect, the string's ink, or the
    /// view with its children's reach.
    pub inner: DeviceRect,
    /// What it should fit, device px: the window's client rect, the frame's
    /// rect, or the view with its scroll range.
    pub outer: DeviceRect,
}

/// The smallest rect holding both.
pub fn union(a: DeviceRect, b: DeviceRect) -> DeviceRect {
    let x = a.x.min(b.x);
    let y = a.y.min(b.y);
    DeviceRect {
        x,
        y,
        w: (a.x + a.w).max(b.x + b.w) - x,
        h: (a.y + a.h).max(b.y + b.h) - y,
    }
}

/// How far `inner` sticks out of `outer` on its worst side, device px; 0
/// when it is inside.
pub fn overhang(inner: DeviceRect, outer: DeviceRect) -> f32 {
    [
        outer.x - inner.x,
        outer.y - inner.y,
        (inner.x + inner.w) - (outer.x + outer.w),
        (inner.y + inner.h) - (outer.y + outer.h),
    ]
    .into_iter()
    .fold(0.0, f32::max)
}

/// The window frame `id` belongs to: its nearest ancestor of kind `window`,
/// else its top-level ancestor. `None` for the root and a top-level frame
/// outside any window.
pub fn window_of(tree: &Tree, id: FrameId) -> Option<FrameId> {
    let root = tree.root();
    let mut top = None;
    let mut cur = tree.parent(id);
    while let Some(p) = cur {
        if p == root {
            break;
        }
        if tree.facts(p).is_some_and(|f| f.0 == WINDOW_KIND) {
            return Some(p);
        }
        top = Some(p);
        cur = tree.parent(p);
    }
    top
}

/// `id`'s client rect (its rect less the content inset), device px.
fn client_device(tree: &Tree, id: FrameId) -> Option<DeviceRect> {
    let r = tree.abs_rect(id)?;
    let [l, t, rr, b] = tree.content_inset(id);
    let client = Rect::new(
        r.x + l,
        r.y + t,
        (r.w - l - rr).max(0.0),
        (r.h - t - b).max(0.0),
    );
    Some(tree.scale().to_device(client))
}

/// The frames strictly between `id` and its ancestor `window`, nearest
/// first.
fn between(tree: &Tree, id: FrameId, window: FrameId) -> Vec<FrameId> {
    let mut out = Vec::new();
    let mut cur = tree.parent(id);
    while let Some(p) = cur {
        if p == window {
            break;
        }
        out.push(p);
        cur = tree.parent(p);
    }
    out
}

/// One finding per frame and kind, the largest.
#[derive(Default)]
struct Findings(BTreeMap<(u64, OverflowKind), Overflow>);

impl Findings {
    fn keep(&mut self, o: Overflow) {
        let slot = self.0.entry((o.frame.0, o.kind)).or_insert(o);
        if o.px > slot.px {
            *slot = o;
        }
    }
}

/// Every overflow in the tree as it stands, with `inks` the strings its
/// last paint recorded. One finding per frame and kind, the largest.
pub fn census(tree: &mut Tree, inks: &[TextInk]) -> Vec<Overflow> {
    let mut found = Findings::default();
    let views = rects(tree, &mut found);
    texts(tree, inks, &mut found);
    scrolls(tree, &views, &mut found);
    found.0.into_values().collect()
}

/// [`OverflowKind::Rect`]; returns the shown scroll views, for [`scrolls`].
fn rects(tree: &Tree, found: &mut Findings) -> Vec<FrameId> {
    let root = tree.root();
    let order = tree.paint_order();
    let mut flagged = BTreeSet::new();
    let mut views = Vec::new();
    for &id in &order {
        if id == root || !tree.shown(id) {
            continue;
        }
        if tree.facts(id).is_some_and(|f| f.0 == SCROLL_VIEW_KIND) {
            views.push(id);
        }
        let Some(window) = window_of(tree, id) else {
            continue;
        };
        let Some(rect) = tree.abs_rect(id) else {
            continue;
        };
        if rect.w <= 0.0 || rect.h <= 0.0 {
            continue;
        }
        let path = between(tree, id, window);
        if path
            .iter()
            .any(|&p| tree.clips_children(p) || flagged.contains(&p))
        {
            continue;
        }
        let Some(client) = client_device(tree, window) else {
            continue;
        };
        let inner = tree.scale().to_device(rect);
        let px = overhang(inner, client);
        if px > SLACK_PX {
            flagged.insert(id);
            found.keep(Overflow {
                window,
                frame: id,
                kind: OverflowKind::Rect,
                px,
                inner,
                outer: client,
            });
        }
    }
    views
}

/// [`OverflowKind::Text`] and [`OverflowKind::TextWindow`]. The slack grows
/// by the text effects' reach at the interface size (they scale with it,
/// `text::effect_extra_px`): Normal's placement scaled, halo and all.
fn texts(tree: &Tree, inks: &[TextInk], found: &mut Findings) {
    let slack = SLACK_PX + super::text::effect_extra_px(tree.scale());
    for ink in inks {
        if !tree.shown(ink.frame) {
            continue;
        }
        control_text(tree, ink, found);
        // A frame with no area lays nothing out to fit: only its window
        // bounds its text.
        if ink.wraps
            && let Some(own) = tree.abs_rect(ink.frame)
            && own.w > 0.0
            && own.h > 0.0
        {
            let own = tree.scale().to_device(own);
            let px = overhang(ink.visible, own);
            if px > slack {
                found.keep(Overflow {
                    window: window_of(tree, ink.frame).unwrap_or(ink.frame),
                    frame: ink.frame,
                    kind: OverflowKind::Text,
                    px,
                    inner: ink.visible,
                    outer: own,
                });
            }
        }
        if let Some(window) = window_of(tree, ink.frame)
            && let Some(client) = client_device(tree, window)
        {
            let px = overhang(ink.visible, client);
            if px > slack {
                found.keep(Overflow {
                    window,
                    frame: ink.frame,
                    kind: OverflowKind::TextWindow,
                    px,
                    inner: ink.visible,
                    outer: client,
                });
            }
        }
    }
}

/// The controls whose text must fit them
/// ([`OverflowKind::Control`]) and the one-line ones
/// ([`OverflowKind::Wrapped`]).
const TEXT_CONTROLS: [&str; 5] = ["button", "edit", "check_box", "drop_list", "label"];

/// [`OverflowKind::Control`] / [`OverflowKind::Wrapped`] for one ink.
fn control_text(tree: &Tree, ink: &TextInk, found: &mut Findings) {
    let Some((kind, own, ..)) = tree.facts(ink.frame) else {
        return;
    };
    if !TEXT_CONTROLS.contains(&kind) || own.w <= 0.0 || own.h <= 0.0 {
        return;
    }
    let scale = *tree.scale();
    let own = scale.to_device(own);
    let window = window_of(tree, ink.frame).unwrap_or(ink.frame);
    // Sideways only: a label's text may sit above or below a short rect.
    let wide = [
        own.x - ink.visible.x,
        (ink.visible.x + ink.visible.w) - (own.x + own.w),
    ]
    .into_iter()
    .fold(0.0, f32::max);
    if kind != "label" && wide > SLACK_PX {
        found.keep(Overflow {
            window,
            frame: ink.frame,
            kind: OverflowKind::Control,
            px: wide,
            inner: ink.visible,
            outer: own,
        });
    }
    // One line of the default style, device px; a rect without the room for
    // two lines is a one-line control (one made as high as its two lines has
    // it, but for a rounding). Laid out on one line it did not wrap, however
    // tall a header face or a CJK glyph inks.
    let line = super::screens::char_select::text_height(u32::MAX, &scale) * scale.px_per_unit;
    let one_line = kind != "edit" && kind != "drop_list" && own.h + SLACK_PX < 2.0 * line;
    if one_line && ink.lines > 1 && ink.visible.h > 1.5 * line {
        found.keep(Overflow {
            window,
            frame: ink.frame,
            kind: OverflowKind::Wrapped,
            px: ink.visible.h - line,
            inner: ink.visible,
            outer: own,
        });
    }
}

/// [`OverflowKind::Scroll`] over the shown scroll views `views`.
fn scrolls(tree: &mut Tree, views: &[FrameId], found: &mut Findings) {
    let px_per_unit = tree.scale().px_per_unit;
    for &view in views {
        let Some(rect) = tree.rect(view) else {
            continue;
        };
        // The children's far edges, [right, bottom], in content units.
        let reach = tree
            .children(view)
            .iter()
            .filter(|&&c| tree.shown(c))
            .filter_map(|&c| tree.rect(c))
            .filter(|r| r.w > 0.0 && r.h > 0.0)
            .fold([0.0_f32; 2], |[x, y], r| {
                [x.max(r.right()), y.max(r.bottom())]
            });
        let Some(sv) = tree.control_mut::<ScrollView>(view) else {
            continue;
        };
        let horizontal = sv.is_horizontal();
        let content = sv.content_height();
        let (along, reach) = if horizontal {
            (rect.w, reach[0])
        } else {
            (rect.h, reach[1])
        };
        let px = (reach - content.max(along)) * px_per_unit;
        if px > SLACK_PX
            && let Some(abs) = tree.abs_rect(view)
        {
            let along_rect = |len: f32| {
                if horizontal {
                    Rect { w: len, ..abs }
                } else {
                    Rect { h: len, ..abs }
                }
            };
            found.keep(Overflow {
                window: window_of(tree, view).unwrap_or(view),
                frame: view,
                kind: OverflowKind::Scroll,
                px,
                inner: tree.scale().to_device(along_rect(reach)),
                outer: tree.scale().to_device(along_rect(content.max(along))),
            });
        }
    }
}

/// A frame's name for the census table: its authored name, else its kind
/// and child code (`label#3`).
pub fn frame_label(tree: &Tree, id: FrameId) -> String {
    if let Some(name) = tree.name(id) {
        return name.to_owned();
    }
    let kind = tree.facts(id).map_or("?", |f| f.0);
    match tree.code(id) {
        Some(code) => format!("{kind}#{code}"),
        None => kind.to_owned(),
    }
}

/// `id`'s path below `window`, `/`-joined [`frame_label`]s; empty for the
/// window itself.
pub fn frame_path(tree: &Tree, window: FrameId, id: FrameId) -> String {
    if id == window {
        return String::new();
    }
    let mut parts: Vec<String> = between(tree, id, window)
        .into_iter()
        .rev()
        .map(|p| frame_label(tree, p))
        .collect();
    parts.push(frame_label(tree, id));
    parts.join("/")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::scale::Unit;
    use crate::game::tree::{control::Control, control::FrameView, spec::FrameSpec};
    use crate::game::{DrawList, Resources};

    /// A frame of any kind; `clips` = it clips its children; `border` = its
    /// client border.
    #[derive(Debug)]
    struct Plain {
        kind: &'static str,
        clips: bool,
        border: Option<[Unit; 4]>,
    }

    impl Control for Plain {
        fn draw(&self, _: &FrameView<'_>, _: &mut DrawList, _: &mut Resources) {}
        fn kind(&self) -> &'static str {
            self.kind
        }
        fn clips_self(&self) -> bool {
            self.clips
        }
        fn client_border(&self) -> Option<[Unit; 4]> {
            self.border
        }
    }

    #[allow(
        clippy::unnecessary_box_returns,
        reason = "`FrameSpec::new` takes the box"
    )]
    fn plain(kind: &'static str) -> Box<Plain> {
        Box::new(Plain {
            kind,
            clips: false,
            border: None,
        })
    }

    /// 1 unit = 1 px.
    fn tree() -> Tree {
        crate::game::test_support::tree([1280, 800])
    }

    /// A window at (100, 100) 200 × 100 with a {10, 20, 10, 10} client
    /// border: client (110, 120) 180 × 70.
    fn window(t: &mut Tree) -> FrameId {
        let root = t.root();
        let w = t.add(
            root,
            FrameSpec::new(
                Rect::new(100.0, 100.0, 200.0, 100.0),
                Box::new(Plain {
                    kind: WINDOW_KIND,
                    clips: false,
                    border: Some([10.0, 20.0, 10.0, 10.0]),
                }),
            ),
        );
        assert!(
            (t.scale().px_per_unit - 1.0).abs() < 1e-6,
            "the tests read units as px"
        );
        w
    }

    /// A window does not clip, so a child past its client rect
    /// shows past it. Only the outermost such frame is reported, by its
    /// worst side; a child inside is not. Fails without the rect pass, or with
    /// every descendant reported.
    #[test]
    fn a_child_past_the_window_client_rect_is_flagged_once() {
        let mut t = tree();
        let w = window(&mut t);
        // Local to the window rect; the client is x 10..190, y 20..90.
        let inside = t.add(
            w,
            FrameSpec::new(Rect::new(10.0, 20.0, 170.0, 60.0), plain("label")),
        );
        // 160 + 60 = 220 > 190: 30 past the right edge.
        let wide = t.add(
            w,
            FrameSpec::new(Rect::new(160.0, 20.0, 60.0, 20.0), plain("panel")),
        );
        let under = t.add(
            wide,
            FrameSpec::new(Rect::new(0.0, 0.0, 60.0, 20.0), plain("label")),
        );
        let found = census(&mut t, &[]);
        assert_eq!(found.len(), 1, "{found:?}");
        let o = found[0];
        assert_eq!((o.window, o.frame, o.kind), (w, wide, OverflowKind::Rect));
        assert!((o.px - 30.0).abs() < 0.01, "{}", o.px);
        assert!(!found.iter().any(|o| o.frame == inside || o.frame == under));
        assert_eq!(frame_path(&t, w, under), "panel/label");
    }

    /// A clipping frame (a view) between the window and the
    /// frame stops what shows: not flagged. The clipping frame itself is
    /// still checked. Fails when clips are ignored.
    #[test]
    fn a_clipping_frame_between_hides_the_overflow() {
        let mut t = tree();
        let w = window(&mut t);
        let view = t.add(
            w,
            FrameSpec::new(
                Rect::new(10.0, 20.0, 100.0, 50.0),
                Box::new(Plain {
                    kind: "panel",
                    clips: true,
                    border: None,
                }),
            ),
        );
        let _tall = t.add(
            view,
            FrameSpec::new(Rect::new(0.0, 0.0, 400.0, 400.0), plain("label")),
        );
        assert_eq!(census(&mut t, &[]), Vec::new());
    }

    /// A wrapping string showing past its own frame overflows it; a
    /// `NO_WRAP` one may run past (the client's button labels do) until it
    /// leaves the window. The window's own text (its title) is never
    /// checked against its client rect. Fails when `wraps` is ignored, or the
    /// window's own ink is checked.
    #[test]
    fn text_past_its_frame_or_its_window_is_flagged() {
        let mut t = tree();
        let w = window(&mut t);
        let label = t.add(
            w,
            FrameSpec::new(Rect::new(10.0, 20.0, 50.0, 20.0), plain("label")),
        );
        // The ink as the frames' quads land: with `to_device`'s D3D9 centre
        // bias. A text band takes it back (`text::draw_band`),
        // which leaves its ink half a pixel left, inside `SLACK_PX`.
        let b = crate::game::scale::PIXEL_CENTRE_BIAS;
        let ink = |x: f32, w: f32| DeviceRect {
            x: x + b,
            y: 120.0 + b,
            w,
            h: 12.0,
        };
        // Label at (110, 120) 50 wide; ink to 190: 30 past the label, in
        // the window (client to 290).
        let wrapping = TextInk {
            frame: label,
            visible: ink(110.0, 80.0),
            wraps: true,
            lines: 1,
            centring: None,
        };
        let found = census(&mut t, &[wrapping]);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].kind, OverflowKind::Text);
        assert!((found[0].px - 30.0).abs() < 0.01);
        let no_wrap = TextInk {
            wraps: false,
            ..wrapping
        };
        assert_eq!(census(&mut t, &[no_wrap]), Vec::new());
        // To 300: 10 past the client's right edge (290).
        let far = TextInk {
            visible: ink(110.0, 190.0),
            ..no_wrap
        };
        let found = census(&mut t, &[far]);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].kind, OverflowKind::TextWindow);
        assert!((found[0].px - 10.0).abs() < 0.01);
        // The window's title, above the client rect.
        let title = TextInk {
            frame: w,
            visible: DeviceRect {
                x: 110.0,
                y: 102.0,
                w: 60.0,
                h: 12.0,
            },
            wraps: false,
            lines: 1,
            centring: None,
        };
        assert_eq!(census(&mut t, &[title]), Vec::new());
    }

    /// Text drawn 3 px past its window's client counts at the default size;
    /// at an interface size whose text effects reach 2 px further (halo
    /// scaled with the text) it does not, and 5 px past still counts.
    /// Fails with the slack kept at `SLACK_PX` (the 3 px at size 2).
    #[test]
    fn text_slack_grows_with_the_scaled_text_effects() {
        let mut t = tree();
        let w = window(&mut t);
        let label = t.add(
            w,
            FrameSpec::new(Rect::new(10.0, 20.0, 50.0, 20.0), plain("label")),
        );
        // The client starts at x = 110.
        let past = |by: f32| TextInk {
            frame: label,
            visible: DeviceRect {
                x: 110.0 - by,
                y: 125.0,
                w: 40.0,
                h: 12.0,
            },
            wraps: false,
            lines: 1,
            centring: None,
        };
        assert_eq!(census(&mut t, &[past(3.0)]).len(), 1);
        let scale = crate::game::UiScale {
            chrome: 2.0,
            ..*t.scale()
        };
        t.set_scale(scale);
        assert_eq!(crate::game::text::effect_extra_px(t.scale()), 2.0);
        assert_eq!(census(&mut t, &[past(3.0)]), Vec::new());
        assert_eq!(census(&mut t, &[past(5.0)]).len(), 1);
    }

    /// A one-line label's text inked taller than 1.5 lines (a header face,
    /// a CJK glyph) is wrapped only when it was laid out on more lines.
    /// Fails when the line count is ignored.
    #[test]
    fn a_tall_one_line_ink_is_not_wrapped() {
        let mut t = tree();
        let w = window(&mut t);
        let label = t.add(
            w,
            FrameSpec::new(Rect::new(10.0, 20.0, 50.0, 20.0), plain("label")),
        );
        let scale = *t.scale();
        let line =
            crate::game::screens::char_select::text_height(u32::MAX, &scale) * scale.px_per_unit;
        let tall = |lines: usize| TextInk {
            frame: label,
            visible: DeviceRect {
                x: 112.0,
                y: 121.0,
                w: 40.0,
                h: 2.5 * line,
            },
            wraps: false,
            lines,
            centring: None,
        };
        let mut wrapped = |lines: usize| {
            census(&mut t, &[tall(lines)])
                .iter()
                .filter(|o| o.kind == OverflowKind::Wrapped)
                .count()
        };
        assert_eq!(wrapped(1), 0);
        assert_eq!(wrapped(2), 1);
    }

    /// A label made as high as its two lines (a status line at a small
    /// interface size) has room for them; one a line high has not.
    /// Fails when the rect is held against two whole lines.
    #[test]
    fn a_label_as_high_as_its_two_lines_is_not_wrapped() {
        let mut t = tree();
        let w = window(&mut t);
        let scale = *t.scale();
        let line = crate::game::screens::char_select::text_height(u32::MAX, &scale);
        let mut wrapped = |high: f32| {
            let rect = Rect::new(10.0, 20.0, 50.0, high);
            let label = t.add(w, FrameSpec::new(rect, plain("label")));
            let own = scale.to_device(t.abs_rect(label).expect("placed"));
            let ink = TextInk {
                frame: label,
                visible: DeviceRect {
                    h: 2.0 * line * scale.px_per_unit,
                    ..own
                },
                wraps: true,
                lines: 2,
                centring: None,
            };
            census(&mut t, &[ink])
                .iter()
                .any(|o| o.kind == OverflowKind::Wrapped)
        };
        assert!(!wrapped(2.0 * line - 0.5 / scale.px_per_unit));
        assert!(wrapped(line));
    }

    /// A view whose children reach past the content height its range was
    /// given cannot scroll to them; told the height, it can. Fails without the
    /// scroll pass.
    #[test]
    fn scroll_content_past_the_range_is_flagged() {
        let mut t = tree();
        let w = window(&mut t);
        let view = t.add(
            w,
            FrameSpec::new(
                Rect::new(10.0, 20.0, 170.0, 60.0),
                Box::new(ScrollView::new(60.0)),
            ),
        );
        let _body = t.add(
            view,
            FrameSpec::new(Rect::new(0.0, 0.0, 150.0, 200.0), plain("label")),
        );
        let found = census(&mut t, &[]);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(
            (found[0].frame, found[0].kind),
            (view, OverflowKind::Scroll)
        );
        assert!((found[0].px - 140.0).abs() < 0.01);
        t.control_mut::<ScrollView>(view)
            .expect("the view")
            .set_content_height(200.0);
        assert_eq!(census(&mut t, &[]), Vec::new());
    }

    /// A HUD frame outside any window belongs to its top-level frame.
    #[test]
    fn a_frame_outside_a_window_belongs_to_its_top_level_frame() {
        let mut t = tree();
        let root = t.root();
        let hud = t.add(
            root,
            FrameSpec::new(Rect::new(0.0, 0.0, 100.0, 40.0), plain("bar")),
        );
        let inner = t.add(
            hud,
            FrameSpec::new(Rect::new(0.0, 0.0, 10.0, 10.0), plain("panel")),
        );
        let deep = t.add(
            inner,
            FrameSpec::new(Rect::new(0.0, 0.0, 10.0, 10.0), plain("label")),
        );
        assert_eq!(window_of(&t, hud), None);
        assert_eq!(window_of(&t, inner), Some(hud));
        assert_eq!(window_of(&t, deep), Some(hud));
        let w = window(&mut t);
        let in_window = t.add(
            w,
            FrameSpec::new(Rect::new(0.0, 0.0, 10.0, 10.0), plain("panel")),
        );
        assert_eq!(window_of(&t, in_window), Some(w));
    }
}
