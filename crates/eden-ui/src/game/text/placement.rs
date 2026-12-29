//! Where a laid-out text and its ink sit down and across its box.

use super::{
    DeviceRect, Laid, LayoutFlags, Line, Rect, Resources, TextRequest, UiGlyphFace, UiScale, Unit,
    lay_out, layout_size, style_row, to_f32,
};

/// The reference glyph for a face's cap band (top of the capitals to the
/// baseline): `H`.
pub(super) const CAP_GLYPH: char = 'H';

///How far to move
/// a one-line `req`, frame units `[dx, dy]`, so its ink sits centred where
/// the layout centres its line box: horizontally the glyphs' drawn columns
/// (the box ends one letter gap past the last glyph), vertically the base
/// face's cap band (`CAP_GLYPH`: descenders hang below, so every label of
/// a face shares one baseline). Zero for wrapped text or a missing face.
pub fn ink_centring(res: &mut Resources, req: &TextRequest<'_>, scale: &UiScale) -> [Unit; 2] {
    let Some(laid) = lay_out(res, &req.text.runs, req, scale) else {
        return [0.0, 0.0];
    };
    let [line] = laid.lines.as_slice() else {
        return [0.0, 0.0];
    };
    let box_end = line.items.iter().map(|(_, p)| p.span[1]).max();
    let dx = ink_columns(&laid, line, false).map_or(0.0, |(l, r)| {
        (to_f32(box_end.unwrap_or(0)) - to_f32(l) - to_f32(r)) * 0.5 * laid.fpx
    });
    [dx, cap_dy(&laid)]
}

/// The first column `line`'s glyphs draw in and the one past their last,
/// glyph pixels from the line's start; `None` when it draws none. `tight`
/// leaves out the empty columns a glyph's picture has at its sides.
pub(super) fn ink_columns(laid: &Laid, line: &Line, tight: bool) -> Option<(u32, u32)> {
    let mut cols: Option<(u32, u32)> = None;
    for &(item, placed) in &line.items {
        let (Some(x), Some(face)) = (placed.x, laid.face(item.run)) else {
            continue;
        };
        let Some(glyph) = face.glyphs.get(&item.ch) else {
            continue;
        };
        let whole = [0, u32::from(glyph.atlas[2])];
        let [from, to] = if tight {
            inked(face, glyph).unwrap_or(whole)
        } else {
            whole
        };
        let (l, r) = (x.saturating_add(from), x.saturating_add(to));
        cols = Some(cols.map_or((l, r), |(a, b)| (a.min(l), b.max(r))));
    }
    cols
}

/// The first and one past the last column of `glyph`'s picture with ink.
pub(super) fn inked(face: &UiGlyphFace, glyph: &crate::game::ui_art::UiGlyph) -> Option<[u32; 2]> {
    let [x, y, w, h] = glyph.atlas.map(usize::from);
    let wide = usize::try_from(face.atlas_size[0]).ok()?;
    let mut cols: Option<[u32; 2]> = None;
    for row in y..y.checked_add(h)? {
        let from = row.checked_mul(wide)?.checked_add(x)?;
        let texels = face.coverage.get(from..from.checked_add(w)?)?;
        for (col, _) in (0_u32..).zip(texels).filter(|(_, c)| **c > 0) {
            let past = col.saturating_add(1);
            cols = Some(cols.map_or([col, past], |[l, r]| [l.min(col), r.max(past)]));
        }
    }
    cols
}

/// Where a one-line `req` is drawn after the snap to the glyph grid, frame
/// units: across from its first column with ink to its last, down
/// the base face's cap band. `None` for wrapped text, one that draws nothing
/// or a missing face.
pub(in crate::game) fn drawn_ink(
    res: &mut Resources,
    req: &TextRequest<'_>,
    scale: &UiScale,
) -> Option<Rect> {
    let laid = lay_out(res, &req.text.runs, req, scale)?;
    let [line] = laid.lines.as_slice() else {
        return None;
    };
    let (left, right) = ink_columns(&laid, line, true)?;
    let cap = laid.cap()?;
    let placement = LinePlacement::of(&laid, req, false);
    let [x, y] = snapped(line_start(&laid, line, req, placement), scale)
        .map(|v| (v - crate::game::scale::PIXEL_CENTRE_BIAS) / scale.px_per_unit.max(f32::EPSILON));
    Some(Rect::new(
        x + to_f32(left) * laid.fpx,
        y + f32::from(cap.bearing_y) * laid.fpx,
        to_f32(right.saturating_sub(left)) * laid.fpx,
        f32::from(cap.atlas[3]) * laid.fpx,
    ))
}

/// A one-line `laid` text's cap band as drawn (its
/// snapped line origin) and `req`'s rect, device px, when the text is a
/// one-liner by its flags (`V_CENTRE` or `NO_WRAP`: not a paragraph that
/// happens to fit) in a rect at most two lines high (a row, a button, a bar:
/// not a page); else `None`.
pub(super) fn drawn_cap_band(
    laid: &Laid,
    req: &TextRequest<'_>,
    scale: &UiScale,
    placement: LinePlacement,
) -> Option<crate::game::overflow::Centring> {
    let [line] = laid.lines.as_slice() else {
        return None;
    };
    if !one_liner(laid, req) {
        return None;
    }
    let (face, g) = (laid.face(0)?, laid.cap()?);
    let own = scale.to_device(req.rect);
    let k = scale.px_per_unit;
    let start = line_start(laid, line, req, placement);
    let top = snapped(start, scale)[1] + f32::from(g.bearing_y) * laid.fpx * k;
    let h = f32::from(g.atlas[3]) * laid.fpx * k;
    let unsnapped = Rect {
        x: 0.0,
        y: start[1] + cap_middle(g) * laid.fpx,
        w: 0.0,
        h: 0.0,
    };
    Some(crate::game::overflow::Centring {
        cap: DeviceRect {
            x: own.x,
            y: top,
            w: own.w,
            h,
        },
        own,
        placement,
        face: face.face,
        ideal: scale.to_device(unsnapped).y,
        anchor: if req.flags.has(LayoutFlags::V_CENTRE) {
            own.y + own.h * 0.5
        } else if req.flags.has(LayoutFlags::BOTTOM) {
            own.y + own.h
        } else {
            own.y
        },
        own_size: own_size(scale),
    })
}

/// How far `laid`'s line box moves down so its first face's cap band
/// ([`CAP_GLYPH`]) sits on its middle, frame units; 0 without the face or the
/// glyph.
pub(super) fn cap_dy(laid: &Laid) -> Unit {
    let (cell, fpx) = (laid.cell, laid.fpx);
    laid.cap().map_or(0.0, |g| {
        let top = f32::from(g.bearing_y);
        let bottom = top + f32::from(g.atlas[3]);
        (f32::from(cell) - top - bottom) * 0.5 * fpx
    })
}

/// Where a laid-out text sits down its box: the one placement rule every
/// widget's text goes through (drawn text and its links' hit rects alike).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinePlacement {
    /// The client's: the block of line boxes (`cell` glyph rows each)
    /// centred in the rect for `V_CENTRE`, else on its top (or bottom).
    /// The face per interface size keeps step 0's cap at the same fraction
    /// of the cell (`UiArt::face_covering`), and the cell grows with the
    /// size, so a label sits as step 0's does, scaled.
    LineBox,
    /// Eden's: a one-liner's cap band (`CAP_GLYPH`) centred on the
    /// rect, for a box that is the art the text labels
    /// ([`LayoutFlags::CAP_BAND`]: a bar's readout) and for every `V_CENTRE`
    /// one-liner under the toolbox look; the line box left them high by
    /// the face's descent.
    CapBand,
}

impl LinePlacement {
    /// The rule `req` follows once laid out as `laid`.
    pub(super) fn of(laid: &Laid, req: &TextRequest<'_>, toolbox_look: bool) -> Self {
        let art = req.flags.has(LayoutFlags::CAP_BAND) && one_liner(laid, req);
        if art || (toolbox_look && req.flags.has(LayoutFlags::V_CENTRE)) {
            Self::CapBand
        } else {
            Self::LineBox
        }
    }
}

/// Where `line` of `laid` starts for `req`, frame units before the pixel
/// snap: its origin in the layout from the rect's corner. The layout already
/// put the line boxes; the cap band rule moves a single line onto its cap's
/// middle. At any other interface size than Normal a line box one-liner's cap
/// middle goes where Normal puts it ([`Laid::normal_cap`]), so the label is
/// Normal's scaled up to the pixel snap, not off by the face's whole-texel
/// metrics at each size.
pub(super) fn line_start(
    laid: &Laid,
    line: &Line,
    req: &TextRequest<'_>,
    placement: LinePlacement,
) -> [Unit; 2] {
    let [x, mut y] = line.origin;
    if laid.lines.len() == 1 {
        match placement {
            LinePlacement::LineBox => {
                let cap = laid.cap().map(cap_middle);
                if let (Some(target), Some(cap)) = (laid.normal_cap, cap) {
                    y = target - cap * laid.fpx;
                }
            }
            LinePlacement::CapBand => y += cap_dy(laid),
        }
    }
    [req.rect.x + x, req.rect.y + y]
}

/// One line laid out by its flags (`V_CENTRE` or `NO_WRAP`) in a rect at
/// most two lines high: a button, a check box, a tab, a list row, a title.
pub(super) fn one_liner(laid: &Laid, req: &TextRequest<'_>) -> bool {
    laid.lines.len() == 1
        && (req.flags.has(LayoutFlags::V_CENTRE) || req.flags.has(LayoutFlags::NO_WRAP))
        && req.rect.h <= 2.0 * f32::from(laid.cell) * laid.fpx
}

/// Where interface size Normal (same text adjust) draws a one-line `laid`'s
/// cap middle ([`CAP_GLYPH`] of its first run), frame units from the rect's
/// top: its [`LinePlacement::LineBox`] line box before the pixel snap (where
/// Normal's snap lands depends on where its window sits, not on the text).
/// `None` at Normal, for [`own_size`] text, or for wrapped text.
pub(super) fn normal_cap_middle(
    res: &mut Resources,
    laid: &Laid,
    req: &TextRequest<'_>,
    scale: &UiScale,
) -> Option<Unit> {
    let level = scale.inputs.level.value();
    if level == 0 || own_size(scale) || !one_liner(laid, req) {
        return None;
    }
    let step = scale.text_step().saturating_sub(level);
    let base = res.face_covering(laid.language, step, style_row(req.style).face, &[])?;
    let first = laid.runs.first()?;
    let face = res.face_covering(laid.language, step, first.resolved.face, &[CAP_GLYPH])?;
    let g = face.glyphs.get(&CAP_GLYPH)?;
    // Normal's chrome factor is 1, so its glyph texel is this size's
    // texel times this size's chrome.
    let unit = scale.font_unit * scale.chrome;
    let fpx = base.extra_scale * unit;
    let line_h = f32::from(base.cell_height) * fpx;
    let [_, height] = layout_size(req.rect);
    Some(req.flags.top(height, line_h) + cap_middle(g) * fpx)
}

/// Text whose face step is not the interface size's own: a DPI step, or a
/// text-size offset a widget picks to fit a pixel size (the effect
/// timers). Normal's look is not its look at another size.
pub(super) fn own_size(scale: &UiScale) -> bool {
    scale.inputs.dpi_step != 0 || scale.inputs.text_adjust != 0
}

/// A cap glyph's middle below its cell top, glyph pixels.
pub(super) fn cap_middle(g: &crate::game::ui_art::UiGlyph) -> Unit {
    f32::from(g.bearing_y) + f32::from(g.atlas[3]) * 0.5
}

/// The snapped device origin of a line's `start` ([`line_start`]): each line's
/// frame-unit origin rounds to a multiple of the glyph texel
/// ([`UiScale::font_unit`]), then maps to the device unrounded. **OURS**: a
/// place halfway between two texels goes up whatever its float noise
/// ([`HALF_SLACK`]), so the texts of a dragged window move together. While the
/// window fit is 1 that grid is whole device pixels (band texels land 1:1); off
/// it the client's grid is kept, not the device's.
pub(super) fn snapped([x, y]: [Unit; 2], scale: &UiScale) -> [f32; 2] {
    /// How far under a half still counts as one: over the noise of a place on
    /// a wide screen, far under what an eye sees.
    const HALF_SLACK: Unit = 0.01;
    let unit = scale.font_unit;
    let snap = |v: Unit| {
        if unit > 0.0 {
            (v / unit + 0.5 + HALF_SLACK).floor() * unit
        } else {
            (v + 0.5 + HALF_SLACK).floor()
        }
    };
    let o = scale.to_device(Rect {
        x: snap(x),
        y: snap(y),
        w: 0.0,
        h: 0.0,
    });
    // Float noise off a whole pixel (fit 1) is not a grid of its own.
    let whole = |d: f32| {
        if (d - d.round()).abs() < 1.0e-3 {
            d.round()
        } else {
            d
        }
    };
    [whole(o.x), whole(o.y)]
}
