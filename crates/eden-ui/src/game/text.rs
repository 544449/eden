//! Text: the ONLY place in Eden where a string becomes glyphs.
//!
//! The client's text is pre-coloured bitmaps: each text run is one **band**,
//! its glyph coverage with one effect, coloured through a ramp, at 4 bits per
//! channel. Eden bakes such a band on the CPU: one straight-RGBA8 texture per
//! run segment, drawn as one quad at [`Blend::Alpha`] (per run).
//!
//! | Here | What it is |
//! |---|---|
//! | [`style_row`] | the text-style table (the executable's, `eden_client::text_styles`) |
//! | [`resolve_run`] | the style, colour and effects of a run and its markup |
//! | [`effect::one_of`] | which of the effects is drawn |
//! | the pen (`Pen`) | kerning |
//! | the per-character loop | the text measurement |
//! | [`bake_band`] | the band and its effect |
//! | the ramp (`Ramp`) | the colour ramp; its two ranges [`RAMP_RANGES`] |
//! | the ARGB4444 texels | 4 bits per channel |
//!
//! Glyphs are sized by [`UiScale::font_unit`]: one glyph pixel is
//! `extra_scale × font_unit` frame units, which is one device pixel
//! except under the small-window fit. Line origins snap to whole device
//! pixels, so band texels land 1:1.
//!
//! **Redaction**: run text is laid
//! out and baked and never kept. A band is cached by its look and a hash of
//! its drawn characters ([`BandKey`]), never by the text itself. Parameter slots
//! ([`SlotValue`]) are always literal: markup in them is never parsed.

use super::skin::to_f32;
use super::strings::{Shown, TextSlot, shown};
use super::ui_art::{AnchorStyle, Break, RichText, RunContent, RunStyle, TextRun};
use super::{
    Blend, DeviceRect, DrawList, FrameId, FrameView, Rect, Resources, TextureRef, UiGlyphFace,
    UiScale, Unit,
};
use eden_client::ui_strings::{StringKey, UiText};
#[cfg(test)]
use std::sync::Arc;

mod bake;
mod cache;
mod draw;
mod label;
mod layout;
mod pen;
mod placement;
mod sheets;
mod wrap;

use bake::Converter;
pub use bake::{Baked, RAMP_RANGES, bake_band, bake_band_scaled};
pub use cache::{LAYOUT_CACHE_CAP, LayoutCache};
use cache::{LayoutKey, layout_hash, layout_size};
use draw::{anchor_rects, draw_band, segments};
pub use label::{LabelNow, LabelText};
#[cfg(any(test, feature = "test-support"))]
pub use layout::LAYOUTS;
pub use layout::TIGHT_LINE_GAP_TEXELS;
#[cfg(test)]
use layout::{LINE_GAP_TEXELS, lay_out_with, wrap_limit};
use layout::{Laid, Line, lay_out};
use pen::{Item, Placed, RunInfo, place, width};
use placement::CAP_GLYPH;
pub(in crate::game) use placement::drawn_ink;
pub use placement::{LinePlacement, ink_centring};
use placement::{drawn_cap_band, line_start, normal_cap_middle, snapped};
use sheets::effect_scale;
pub use sheets::{Band, BandKey, FaceId, SheetCache, effect_extra_px};
#[cfg(test)]
use wrap::{NO_BREAK_AFTER, NO_BREAK_BEFORE, can_break_before};
use wrap::{paragraphs, run_chars, wrap};

// ---- styles -------------------------------------------------------------------

/// One text-style row: face, effect bits ([`effect`]) and colour. The table
/// is the executable's (`eden_client::text_styles`).
pub use eden_client::text_styles::TextStyle;

/// The style a request with `style == u32::MAX` gets. Eden keeps no per-frame
/// style: a frame whose ancestors set none draws 0 (Body), and a control whose
/// chain sets one passes it explicitly.
pub const DEFAULT_STYLE: u32 = 0;

/// The style row, with the id clamped to `count − 1`. `u32::MAX` is the frame
/// default. Over an empty (test) table every id is
/// `eden_client::text_styles::FALLBACK_STYLE`.
pub fn style_row(id: u32) -> TextStyle {
    let styles = eden_client::text_styles::text_styles();
    let id = if id == u32::MAX { DEFAULT_STYLE } else { id };
    let last = styles.len().saturating_sub(1);
    let i = usize::try_from(id).map_or(last, |i| i.min(last));
    styles
        .get(i)
        .copied()
        .unwrap_or(eden_client::text_styles::FALLBACK_STYLE)
}

/// Effect bits as the text-style table, the text and markup carry them.
pub mod effect {
    /// Bold; markup `<b>`. Widens the band by 1 px.
    pub const BOLD: u32 = 0x01;
    /// The mnemonic marker: no visual effect of its own. The first `'_'` of a
    /// run draws nothing and underlines the next glyph; `"__"` draws one `'_'`.
    /// It is read from the effect word after [`one_of`]. Styles 3–5 carry it,
    /// and button and tab labels pass it (for hot keys).
    pub const MNEMONIC: u32 = 0x02;
    /// Inverse.
    pub const INVERSE: u32 = 0x04;
    /// Outline.
    pub const OUTLINE: u32 = 0x08;
    /// Hard 1 px shadow, right and down.
    pub const SHADOW: u32 = 0x10;
    /// Hard 1 px shadow, left and up.
    pub const SHADOW_INV: u32 = 0x20;
    /// Soft shadow: a centred 5×5 halo. Styles 6/7/8/11, every button label and
    /// the window title.
    pub const SOFT_SHADOW: u32 = 0x40;
    /// Markup `<s>`: a band row, not a converter.
    pub const STRIKE: u32 = 0x80;
    /// Markup `<u>`: a band row, not a converter.
    pub const UNDERLINE: u32 = 0x100;

    /// The bits that pick the converter.
    pub const CONVERTER_MASK: u32 = 0x7d;

    /// When two or more of Bold, Outline, `SoftShadow` and Shadow are set, keep
    /// one, in priority Bold > Outline > `SoftShadow` > Shadow (strike and
    /// underline always survive).
    pub const fn one_of(e: u32) -> u32 {
        let four = BOLD | OUTLINE | SOFT_SHADOW | SHADOW;
        if (e & four).count_ones() < 2 {
            return e;
        }
        let mask = if e & BOLD != 0 {
            0xa7
        } else if e & OUTLINE != 0 {
            0xae
        } else if e & SOFT_SHADOW != 0 {
            0xe6
        } else {
            0xb6
        };
        e & (mask | !0xff)
    }
}

/// Text layout bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LayoutFlags(pub u32);

impl LayoutFlags {
    /// Centre horizontally.
    pub const H_CENTRE: u32 = 0x1;
    /// Right-align.
    pub const RIGHT: u32 = 0x2;
    /// Centre vertically.
    pub const V_CENTRE: u32 = 0x4;
    /// Bottom-align: the last line on the rect's bottom.
    pub const BOTTOM: u32 = 0x8;
    /// No word wrap.
    pub const NO_WRAP: u32 = 0x10;
    /// Eden's, not a client bit: a one-liner whose box is the art it labels
    /// (a bar's readout, the start bar's caption, a monitor row's name) sits
    /// by [`LinePlacement::CapBand`], not the client's line box.
    pub const CAP_BAND: u32 = 0x8000_0000;
    /// Eden's, not a client bit: a control's label (a push button, a check
    /// box) whose wrapped lines step by [`TIGHT_LINE_GAP_TEXELS`] instead of
    /// the client's `LINE_GAP_TEXELS`, so a two-line label reads as one
    /// block. One-line labels and text windows are unaffected.
    pub const TIGHT_WRAP: u32 = 0x4000_0000;

    const fn has(self, bit: u32) -> bool {
        self.0 & bit != 0
    }

    /// Where a block `block` high starts down a box `height` high.
    fn top(self, height: Unit, block: Unit) -> Unit {
        if self.has(Self::V_CENTRE) {
            (height - block) / 2.0
        } else if self.has(Self::BOTTOM) {
            height - block
        } else {
            0.0
        }
    }
}

/// One run after precedence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResolvedRun {
    /// The font table's face.
    pub face: u32,
    /// Effect bits, after [`effect::one_of`].
    pub effects: u32,
    /// Straight RGBA.
    pub colour: [u8; 4],
}

/// The one place run precedence lives:
///
/// - **style**: the innermost `<font=N>` row, else the control's base style,
///   where `u32::MAX` is the frame default;
/// - **colour**: the innermost `<c=>`, else the control's base colour; if the
///   result's alpha is 0, the style row's colour (a fallback at the end);
/// - **effects**: `extra_effects | run flags | style effects`, then
///   [`effect::one_of`];
/// - **`<a>`**: an anchor draws in the control's base style, not the run's
///   `<font>`, with [`AnchorStyle`]'s effects and colour (the hover colour while
///   it has the mouse); `extra_effects` and `<b>/<s>/<u>` do not reach it.
///   Not modelled: the client hovers each line piece of a wrapped anchor on its
///   own; Eden hovers the whole anchor.
pub fn resolve_run(
    base_style: u32,
    extra_effects: u32,
    base_colour: Option<[u8; 4]>,
    run: &RunStyle,
    anchor: Option<&AnchorStyle>,
    hovered: bool,
) -> ResolvedRun {
    if let Some(a) = anchor {
        let style = style_row(base_style);
        return ResolvedRun {
            face: style.face,
            effects: effect::one_of(a.effects | style.effects),
            colour: if hovered { a.hover } else { a.colour },
        };
    }
    let style = style_row(run.font_slot.unwrap_or(base_style));
    let mut colour = run.colour.or(base_colour).unwrap_or([0; 4]);
    if colour[3] == 0 {
        colour = style.colour;
    }
    ResolvedRun {
        face: style.face,
        effects: effect::one_of(extra_effects | run.flags | style.effects),
        colour,
    }
}

// ---- requests -----------------------------------------------------------------

/// What fills a parameter slot (`RunContent::Slot`). **Always drawn as a
/// literal run**: markup in it is never parsed.
#[derive(Clone, Copy)]
pub enum SlotValue<'a> {
    /// An Eden-authored literal.
    Authored(&'static str),
    /// Runtime text. Only from a `*_for_glyph` reader, called at the eden-ui
    /// call site that builds this request.
    Glyphs(&'a str),
}

impl<'a> SlotValue<'a> {
    /// The characters, taken literally.
    #[expect(
        clippy::match_same_arms,
        reason = "the arms differ in lifetime, so they cannot be one or-pattern"
    )]
    pub(crate) fn literal(&self) -> &'a str {
        match *self {
            Self::Authored(s) => s,
            Self::Glyphs(s) => s,
        }
    }
}

impl std::fmt::Debug for SlotValue<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // No text and no length (redaction).
        f.write_str(match self {
            Self::Authored(_) => "Authored(..)",
            Self::Glyphs(_) => "Glyphs(..)",
        })
    }
}

#[cfg(test)]
mod label_text_tests;

/// One text draw's inputs.
#[derive(Clone, Copy, Debug)]
pub struct TextRequest<'a> {
    /// The text: authored runs and parameter slots.
    pub text: &'a RichText,
    /// Where to lay it out, frame units.
    pub rect: Rect,
    /// The control's base style (text-style row); `u32::MAX` = frame default.
    pub style: u32,
    /// The frame's text effects (every button label passes `SOFT_SHADOW`).
    pub extra_effects: u32,
    /// The control's base colour; alpha 0 = the style colour.
    pub colour: Option<[u8; 4]>,
    /// Alignment and wrap.
    pub flags: LayoutFlags,
    /// The anchor the pointer is over, drawn in its hover colour.
    pub hovered_anchor: Option<u16>,
    /// What fills `RunContent::Slot(n)`: `slots[n]`, literal.
    pub slots: &'a [SlotValue<'a>],
    /// The frame drawing it, for the text census ([`super::overflow`]).
    pub frame: FrameId,
    /// Bumped by the control whenever its text changes. Nothing reads it:
    /// layouts and bands are kept by the text's own hash.
    pub generation: u32,
}

/// What a laid-out string reports back: anchor hit-rects in frame units, for
/// hover and click routing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextLayout {
    /// `(anchor index, rect)`, one per anchor run segment per line.
    pub anchors: Vec<(u16, Rect)>,
}

impl TextLayout {
    /// The anchor under `p` (frame units), if any.
    pub fn anchor_at(&self, p: [Unit; 2]) -> Option<u16> {
        self.anchors
            .iter()
            .find(|(_, r)| p[0] >= r.x && p[0] < r.x + r.w && p[1] >= r.y && p[1] < r.y + r.h)
            .map(|&(id, _)| id)
    }
}

/// A frame's client clip, snapped outward to whole device pixels
/// (floor of `left/px + 0.01`, ceil of `right/px − 0.01`). A window does not
/// clip: text clips to the frame's own client rect ∩ the parent clip only for a
/// frame that clips itself ([`FrameView::own_clip`]); for any other frame it is
/// the parent clip, so an over-long button label runs past its button.
pub fn client_clip(view: &FrameView<'_>) -> DeviceRect {
    let clip = view
        .own_clip
        .map_or(view.clip, |own| own.intersect(view.clip));
    aligned_clip(clip, view.scale)
}

/// `r` in device pixels, snapped outward to whole pixels.
fn aligned_clip(r: Rect, scale: &UiScale) -> DeviceRect {
    let r = scale.to_device(r);
    let (x0, y0) = ((r.x + 0.01).floor(), (r.y + 0.01).floor());
    let (x1, y1) = ((r.x + r.w - 0.01).ceil(), (r.y + r.h - 0.01).ceil());
    DeviceRect {
        x: x0,
        y: y0,
        w: (x1 - x0).max(0.0),
        h: (y1 - y0).max(0.0),
    }
}

/// [`text`] under the frame's [`client_clip`]: how every control draws its
/// text. It re-lays out on every draw, so wrapping follows a resize.
pub fn frame_text(
    out: &mut DrawList,
    res: &mut Resources,
    req: &TextRequest<'_>,
    view: &FrameView<'_>,
) -> TextLayout {
    clipped_text(out, res, req, view, client_clip(view))
}

fn clipped_text(
    out: &mut DrawList,
    res: &mut Resources,
    req: &TextRequest<'_>,
    view: &FrameView<'_>,
    clip: DeviceRect,
) -> TextLayout {
    let mut layout = TextLayout::default();
    out.with_clip(clip, |l| {
        layout = text(l, res, req, view.scale);
    });
    layout
}

/// [`text`] under the parent's clip: for text a control draws outside its own
/// client rect (a window's title sits above it). See [`client_clip`].
pub fn frame_layer_text(
    out: &mut DrawList,
    res: &mut Resources,
    req: &TextRequest<'_>,
    view: &FrameView<'_>,
) -> TextLayout {
    let clip = aligned_clip(view.clip, view.scale);
    clipped_text(out, res, req, view, clip)
}

/// [`frame_text`] clipped further to `client`, the frame's client rect (the
/// frame rect less the client border). A drop list's bar uses it, so its text
/// stops at the arrow.
pub fn client_text(
    out: &mut DrawList,
    res: &mut Resources,
    req: &TextRequest<'_>,
    view: &FrameView<'_>,
    client: Rect,
) -> TextLayout {
    let clip = client.intersect(view.rect).intersect(view.clip);
    clipped_text(out, res, req, view, aligned_clip(clip, view.scale))
}

/// One table cell's text: `rich` on one line, vertically centred in `rect`
/// in `colour`, clipped to the cell within the [`client_clip`].
#[allow(clippy::too_many_arguments, reason = "one text draw's inputs")]
pub fn cell_text(
    out: &mut DrawList,
    res: &mut Resources,
    view: &FrameView<'_>,
    rich: &RichText,
    slots: &[SlotValue<'_>],
    rect: Rect,
    colour: [u8; 4],
    generation: u32,
) {
    let req = TextRequest {
        text: rich,
        rect,
        style: DEFAULT_STYLE,
        extra_effects: 0,
        colour: Some(colour),
        flags: LayoutFlags(LayoutFlags::NO_WRAP | LayoutFlags::V_CENTRE),
        hovered_anchor: None,
        slots,
        frame: view.id,
        generation,
    };
    let clip = client_clip(view).intersect(view.scale.to_device(rect));
    // A cell wholly outside the clip draws nothing (an empty
    // intersection still left a pixel column of its glyphs).
    if clip.w <= 0.0 || clip.h <= 0.0 {
        return;
    }
    let _ = clipped_text(out, res, &req, view, clip);
}

/// Lays out and draws `req.text`.
pub fn text(
    out: &mut DrawList,
    res: &mut Resources,
    req: &TextRequest<'_>,
    scale: &UiScale,
) -> TextLayout {
    text_runs(out, res, &req.text.runs, req, scale)
}

/// Lays out `runs` and draws one band per run segment. Anchor runs are drawn after
/// the others, in their anchor colours.
pub fn text_runs(
    out: &mut DrawList,
    res: &mut Resources,
    runs: &[TextRun],
    req: &TextRequest<'_>,
    scale: &UiScale,
) -> TextLayout {
    let Some(laid) = lay_out(res, runs, req, scale) else {
        return TextLayout::default();
    };
    let placement = LinePlacement::of(&laid, req, out.toolbox_look());
    let centring = out
        .records_text()
        .then(|| drawn_cap_band(&laid, req, scale, placement))
        .flatten();
    let mark = out.records_text().then(|| out.vertex_mark());
    for anchors_pass in [false, true] {
        for line in &laid.lines {
            let origin = snapped(line_start(&laid, line, req, placement), scale);
            for seg in segments(line) {
                let is_anchor = runs.get(seg.run).is_some_and(|r| r.style.anchor.is_some());
                if is_anchor == anchors_pass {
                    draw_band(out, res, &laid, line, &seg, origin, scale);
                }
            }
        }
    }
    for &[x, y] in &laid.bullets {
        let rect =
            Rect::new(x, y, LIST_IMAGE_SIZE, LIST_IMAGE_SIZE).translate([req.rect.x, req.rect.y]);
        super::skin::image(
            out,
            res,
            LIST_IMAGE,
            None,
            rect,
            scale,
            [0xff; 4],
            Blend::Alpha,
        );
    }
    if let Some(visible) = mark.and_then(|mark| out.visible_bounds_since(mark)) {
        out.push_text_ink(super::overflow::TextInk {
            frame: req.frame,
            visible,
            wraps: !req.flags.has(LayoutFlags::NO_WRAP),
            lines: laid.lines.len(),
            centring,
        });
    }
    anchor_rects(&laid, runs, req, placement)
}

/// The laid-out size in frame units: `[widest line, block height]`.
pub fn measure(res: &mut Resources, req: &TextRequest<'_>, scale: &UiScale) -> [Unit; 2] {
    lay_out(res, &req.text.runs, req, scale).map_or([0.0, 0.0], |l| l.size)
}

/// Whether wrapping `req` at its rect's width cuts a word between its
/// characters (a word wider than the width; the client does the same when no
/// break fits).
pub fn splits_a_word(res: &mut Resources, req: &TextRequest<'_>, scale: &UiScale) -> bool {
    lay_out(res, &req.text.runs, req, scale).is_some_and(|l| l.split_word)
}

/// [`measure`]'s block height, or more where a glyph's ink hangs below its
/// line's cell (an interface size's scaled face places its glyphs by the
/// Latin cap, and a CJK or Cyrillic glyph of it can reach past the cell).
/// Frame units; zero without the base face.
pub fn ink_height(res: &mut Resources, req: &TextRequest<'_>, scale: &UiScale) -> Unit {
    let Some(laid) = lay_out(res, &req.text.runs, req, scale) else {
        return 0.0;
    };
    let mut bottom = laid.size[1];
    for line in &laid.lines {
        for &(item, _) in &line.items {
            if let Some(g) = laid.face(item.run).and_then(|f| f.glyphs.get(&item.ch)) {
                let ink = f32::from(g.bearing_y.saturating_add(g.atlas[3])) * laid.fpx;
                bottom = bottom.max(line.origin[1] + ink);
            }
        }
    }
    bottom
}

/// For a one-run, unwrapped (`NO_WRAP`), unindented `req`: the width
/// [`measure`] gives the text cut after each of its characters, in
/// character order, from one layout. A cut at a line break is as wide as
/// the widest line before it; a character the layout drops (a mnemonic
/// `'_'`) keeps the width before it. All zero without the base face.
pub fn prefix_widths(res: &mut Resources, req: &TextRequest<'_>, scale: &UiScale) -> Vec<Unit> {
    let count = req
        .text
        .runs
        .first()
        .map_or(0, |run| run_chars(run, req.slots).len());
    let Some(laid) = lay_out(res, &req.text.runs, req, scale) else {
        return vec![0.0; count];
    };
    // Each character's cut, where it ends an item: the line through it,
    // and the widest finished line before its line.
    let mut cut: Vec<Option<Unit>> = vec![None; count];
    let mut widest: Unit = 0.0;
    for line in &laid.lines {
        let mut through: Unit = 0.0;
        for &(item, placed) in &line.items {
            through = super::skin::to_f32(placed.end) * laid.fpx;
            if item.run == 0
                && let Some(c) = cut.get_mut(item.at)
            {
                *c = Some(widest.max(through));
            }
        }
        widest = widest.max(through);
    }
    let mut last: Unit = 0.0;
    cut.into_iter()
        .map(|c| {
            last = c.unwrap_or(last);
            last
        })
        .collect()
}

/// The anchor rects `req` would produce drawn into `out`, without drawing:
/// for a control that hit-tests its links before drawing them hovered. They
/// are the drawn ones: the same lay-out and the
/// same `line_start` as [`text_runs`].
pub fn anchors(
    out: &DrawList,
    res: &mut Resources,
    req: &TextRequest<'_>,
    scale: &UiScale,
) -> TextLayout {
    lay_out(res, &req.text.runs, req, scale).map_or_else(TextLayout::default, |l| {
        let placement = LinePlacement::of(&l, req, out.toolbox_look());
        anchor_rects(&l, &req.text.runs, req, placement)
    })
}

/// The `<li>` bullet art, the multiline text's default list image (file
/// `0x0102f291` = 192402, 16×16, offset `{0, 3}`).
pub const LIST_IMAGE: u32 = 192_402;

/// [`LIST_IMAGE`]'s placed size, frame units.
const LIST_IMAGE_SIZE: Unit = 16.0;

/// [`LIST_IMAGE`]'s offset, frame units, y-up: 3 above the line top.
const LIST_IMAGE_RAISE: Unit = 3.0;

#[cfg(test)]
#[allow(
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    clippy::float_cmp,
    clippy::many_single_char_names,
    reason = "hand-built fixtures on small exact values; the positions compared are exactly representable"
)]
mod tests;
