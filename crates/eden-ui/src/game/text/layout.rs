//! [`lay_out`]: every run resolved, wrapped and stacked into lines.

use super::{
    Break, CAP_GLYPH, Item, LIST_IMAGE_RAISE, LIST_IMAGE_SIZE, LayoutFlags, LayoutKey, Placed,
    Resources, RunInfo, TextRequest, TextRun, UiGlyphFace, UiScale, Unit, layout_hash, layout_size,
    normal_cap_middle, paragraphs, place, resolve_run, run_chars, style_row, to_f32, wrap,
};
use crate::game::ui_art::UiGlyph;
use std::sync::Arc;

/// The client's gap between wrapped lines, glyph texels: line pitch is
/// `fontHeight + 2`.
pub(super) const LINE_GAP_TEXELS: Unit = 2.0;

/// Eden's gap between the lines of a [`LayoutFlags::TIGHT_WRAP`] control
/// label, glyph texels: the cell height alone, 2 texels tighter than the
/// client's, so a wrapped button label reads as one block. Eden's own: the
/// client steps every text by [`LINE_GAP_TEXELS`].
pub const TIGHT_LINE_GAP_TEXELS: Unit = 0.0;

/// `v` up to the next whole texel of `unit` frame units, a hundredth of a
/// texel forgiven (the client's frame-scale ceil to the pixel).
pub(super) fn texel_ceil(v: Unit, unit: Unit) -> Unit {
    (v / unit - 0.01).ceil() * unit
}

/// One placed line.
pub(super) struct Line {
    pub(super) items: Vec<(Item, Placed)>,
    /// Line origin from the rect's corner, frame units (top-left of the cell
    /// row); [`line_start`] is where it draws.
    pub(super) origin: [Unit; 2],
}

/// Everything drawing needs, positions from the request's rect's corner: the
/// same wherever the rect is.
pub(super) struct Laid {
    pub(super) runs: Vec<RunInfo>,
    pub(super) lines: Vec<Line>,
    /// Frame units per glyph pixel: `extra_scale × font_unit`.
    pub(super) fpx: Unit,
    /// The base face's cell height in glyph pixels.
    pub(super) cell: u16,
    /// Top-left of each `<li>` bullet's [`LIST_IMAGE`], frame units.
    pub(super) bullets: Vec<[Unit; 2]>,
    pub(super) size: [Unit; 2],
    pub(super) language: u32,
    /// Where interface size Normal draws this one-liner's cap middle
    /// (frame units, [`normal_cap_middle`]); `None` at Normal itself.
    pub(super) normal_cap: Option<Unit>,
    /// A word wider than the width was cut between characters ([`wrap`]).
    pub(super) split_word: bool,
}

impl Laid {
    /// The face run `run`'s glyphs come from.
    pub(super) fn face(&self, run: usize) -> Option<&UiGlyphFace> {
        self.runs.get(run)?.face.as_deref()
    }

    /// The first run's cap glyph ([`CAP_GLYPH`]).
    pub(super) fn cap(&self) -> Option<&UiGlyph> {
        self.face(0)?.glyphs.get(&CAP_GLYPH)
    }
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// How many layouts this thread ran (tests count a widget's cost).
    pub static LAYOUTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Resolve every run, wrap, and place lines per `req.flags`. `None` when the
/// base face is not available.
pub(super) fn lay_out(
    res: &mut Resources,
    runs: &[TextRun],
    req: &TextRequest<'_>,
    scale: &UiScale,
) -> Option<Arc<Laid>> {
    let hash = layout_hash(runs, req, scale);
    let faces = res.faces_version;
    if let Some(laid) = res.layouts.get(hash, runs, req, scale, faces) {
        return Some(laid);
    }
    #[cfg(any(test, feature = "test-support"))]
    LAYOUTS.set(LAYOUTS.get().saturating_add(1));
    let (language, step) = (scale.inputs.language, scale.text_step());
    let mut laid = lay_out_with(
        &mut |face, chars| res.face_covering(language, step, face, chars),
        runs,
        req,
        scale,
    )?;
    laid.normal_cap = normal_cap_middle(res, &laid, req, scale);
    crate::game::work::layout();
    let laid = Arc::new(laid);
    // A run without its face lays out again once the face arrives.
    if laid.runs.iter().all(|run| run.face.is_some()) {
        let key = LayoutKey::of(runs, req, scale, res.faces_version);
        res.layouts.insert(hash, key, Arc::clone(&laid));
    }
    Some(laid)
}

/// `(face index, the run's characters) → face` at the scale's language and
/// step, with the characters' ranges loaded.
pub(super) type FaceSource<'a> = dyn FnMut(u32, &[char]) -> Option<Arc<UiGlyphFace>> + 'a;

/// [`lay_out`] over any [`FaceSource`], so it is testable without an archive.
/// Of `req.rect` it reads the size alone.
#[allow(clippy::too_many_lines, reason = "one line-breaking pass")]
pub(super) fn lay_out_with(
    faces: &mut FaceSource<'_>,
    runs: &[TextRun],
    req: &TextRequest<'_>,
    scale: &UiScale,
) -> Option<Laid> {
    let base = style_row(req.style);
    let base_face = faces(base.face, &[])?;
    let fpx = base_face.extra_scale * scale.font_unit;
    let cell = base_face.cell_height;
    let line_h = f32::from(cell) * fpx;
    // Line pitch is `fontHeight + 2 · font_unit` frame units: `+ 2` glyph
    // texels, `+ 2` units at the default scale. A [`LayoutFlags::TIGHT_WRAP`]
    // control label steps by Eden's tighter gap.
    let gap = if req.flags.has(LayoutFlags::TIGHT_WRAP) {
        TIGHT_LINE_GAP_TEXELS
    } else {
        LINE_GAP_TEXELS
    };
    let pitch = line_h + gap * scale.font_unit;
    let [width, height] = layout_size(req.rect);

    let infos: Vec<RunInfo> = runs
        .iter()
        .map(|run| {
            let anchor = run
                .style
                .anchor
                .and_then(|a| req.text.anchors.get(usize::from(a)));
            let hovered = run.style.anchor.is_some() && run.style.anchor == req.hovered_anchor;
            let resolved = resolve_run(
                req.style,
                req.extra_effects,
                req.colour,
                &run.style,
                anchor,
                hovered,
            );
            // The font lookup loads a range on its first miss: every
            // range this run's characters need, before measuring.
            let face = faces(resolved.face, &run_chars(run, req.slots));
            RunInfo { resolved, face }
        })
        .collect();

    // Wrap, then stack lines top-down from 0: (items, top, indent).
    let mut stacked: Vec<(Vec<Item>, Unit, Unit)> = Vec::new();
    // Bulleted paragraphs: (index of their first line in `stacked`, indent).
    let mut bulleted: Vec<(usize, Unit)> = Vec::new();
    let mut top: Unit = 0.0;
    // The last line the block's height reaches: break tags with nothing
    // after them (a quest offer's body with its answers stripped) add none.
    let mut last_top: Unit = 0.0;
    let mut split_word = false;
    for (pi, para) in paragraphs(runs, &infos, req.slots).into_iter().enumerate() {
        // Indent is `indent × 3 × base line height`.
        let indent = f32::from(para.indent) * 3.0 * line_h;
        if para.bullet {
            bulleted.push((stacked.len(), indent));
        }
        let max = (!req.flags.has(LayoutFlags::NO_WRAP))
            .then(|| wrap_limit(width - indent, cell, line_h));
        for (li, items) in wrap(&para.items, &infos, max, &mut split_word)
            .into_iter()
            .enumerate()
        {
            if pi > 0 || li > 0 {
                top += if li > 0 {
                    pitch
                } else {
                    // A break tag steps by the font height, without the
                    // wrapped lines' gap; `'\n'` steps the pitch.
                    match para.brk {
                        Break::Line => line_h,
                        Break::LineAndHalf => texel_ceil(line_h * 1.5, scale.font_unit),
                        Break::Paragraph => line_h * 2.0,
                        Break::None => pitch,
                    }
                };
            }
            if !items.is_empty() || para.brk == Break::None || para.bullet {
                last_top = top;
            }
            stacked.push((items, top, indent));
        }
    }
    let block_h = last_top + line_h;
    let y0 = req.flags.top(height, block_h);
    // Markup tag 10: after the item's line break, the image is placed at
    // `(left + 3h − h/2 − size.x + off.x, top − size.y + off.y)` (y-up), `left` the
    // pre-item indent and `h` the base line height: its right edge h/2 before
    // the item's text, raised 3 over the line top.
    let bullets = bulleted
        .iter()
        .filter_map(|&(line, indent)| {
            let &(_, top, _) = stacked.get(line)?;
            Some([
                indent - line_h * 0.5 - LIST_IMAGE_SIZE,
                y0 + top - LIST_IMAGE_RAISE,
            ])
        })
        .collect();

    let mut widest: Unit = 0.0;
    let lines = stacked
        .into_iter()
        .map(|(items, top, indent)| {
            let (placed, end) = place(&items, &infos);
            let w = to_f32(end) * fpx;
            widest = widest.max(w + indent);
            let x = if req.flags.has(LayoutFlags::H_CENTRE) {
                indent + (width - indent - w) / 2.0
            } else if req.flags.has(LayoutFlags::RIGHT) {
                width - w
            } else {
                indent
            };
            Line {
                items: items.into_iter().zip(placed).collect(),
                origin: [x, y0 + top],
            }
        })
        .collect();

    Some(Laid {
        runs: infos,
        lines,
        fpx,
        cell,
        bullets,
        size: [widest, block_h],
        language: scale.inputs.language,
        normal_cap: None,
        split_word,
    })
}

/// `u32::MAX` as the client's `f32` bound (`4.2949673e9`).
pub(super) const U32_MAX_F32: f32 = 4_294_967_296.0;

/// The glyph-pixel limit a line wraps at: `(width · cell + height · 0.5) /
/// height`, truncated, each step in `f32`: the frame-unit `width` in pixels
/// rounded to nearest, so a frame exactly as wide as the text that measured it
/// fits it. Past `u32` (and NaN): no limit. `height` is the font's height in
/// frame units (`cell · fpx`).
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the client's (int) of a value checked ≤ u32::MAX; negative clamped to 0"
)]
pub(super) fn wrap_limit(width: Unit, cell: u16, height: Unit) -> u32 {
    let px = (width * f32::from(cell) + height * 0.5) / height;
    if px <= U32_MAX_F32 {
        px.max(0.0) as u32
    } else {
        u32::MAX
    }
}
