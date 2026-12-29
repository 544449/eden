//! A laid-out line's run segments: their bands drawn, their anchor rects.

use super::{
    Band, BandKey, Blend, DeviceRect, DrawList, FaceId, Laid, Line, LinePlacement, Rect, Resources,
    TextLayout, TextRequest, TextRun, UiScale, bake_band_scaled, effect, effect_scale, line_start,
    to_f32,
};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

/// One run's stretch of one line.
pub(super) struct Segment {
    pub(super) run: usize,
    /// Index into `Line::items` of its first item, and how many.
    pub(super) items: [usize; 2],
    /// `[start, end)` in glyph pixels from the line start.
    pub(super) span: [u32; 2],
    /// Where the run's band starts: the pen where the run began
    /// (the previous run's end, 0 at the line start), so an outline left of
    /// the first glyph's ink stays inside the band (the
    /// effect is clipped to the run's band).
    pub(super) band_from: u32,
}

pub(super) fn segments(line: &Line) -> Vec<Segment> {
    let mut segs: Vec<Segment> = Vec::new();
    for (i, &(item, placed)) in line.items.iter().enumerate() {
        match segs.last_mut() {
            Some(s) if s.run == item.run => {
                s.items[1] = s.items[1].saturating_add(1);
                s.span[0] = s.span[0].min(placed.span[0]);
                s.span[1] = s.span[1].max(placed.span[1]);
                s.band_from = s.band_from.min(placed.span[0]);
            }
            last => {
                let pen = last.map_or(0, |s| s.span[1]);
                segs.push(Segment {
                    run: item.run,
                    items: [i, 1],
                    span: placed.span,
                    band_from: pen.min(placed.span[0]),
                });
            }
        }
    }
    segs
}

/// Each anchor run's rect per line, frame units, where `req` draws it.
pub(super) fn anchor_rects(
    laid: &Laid,
    runs: &[TextRun],
    req: &TextRequest<'_>,
    placement: LinePlacement,
) -> TextLayout {
    let line_h = f32::from(laid.cell) * laid.fpx;
    let mut layout = TextLayout::default();
    for line in &laid.lines {
        let [x, y] = line_start(laid, line, req, placement);
        for seg in segments(line) {
            if let Some(a) = runs.get(seg.run).and_then(|r| r.style.anchor) {
                let [x0, x1] = seg.span;
                layout.anchors.push((
                    a,
                    Rect {
                        x: x + to_f32(x0) * laid.fpx,
                        y,
                        w: to_f32(x1.saturating_sub(x0)) * laid.fpx,
                        h: line_h,
                    },
                ));
            }
        }
    }
    layout
}

/// Bakes (or reuses) the band of one segment of `line` and draws it as one
/// quad.
pub(super) fn draw_band(
    out: &mut DrawList,
    res: &mut Resources,
    laid: &Laid,
    line: &Line,
    seg: &Segment,
    [ox, oy]: [f32; 2],
    scale: &UiScale,
) {
    let Some(info) = laid.runs.get(seg.run) else {
        return;
    };
    let Some(face) = &info.face else {
        return;
    };
    let items = line
        .items
        .get(seg.items[0]..seg.items[0].saturating_add(seg.items[1]))
        .unwrap_or_default();
    // A mnemonic underline: only the band's FIRST
    // armed glyph gets one, from its draw column, as wide as its bitmap
    // (the glyph header's width) and cut at the band's right edge, on the
    // band's last row. None when the run is underlined whole (`0x100`). A code
    // point the face lacks (a space) spends the arm and records nothing: the
    // column is taken only for a found glyph.
    let whole = info.resolved.effects & effect::UNDERLINE != 0;
    let underlines: Vec<[u32; 2]> = items
        .iter()
        .filter(|_| !whole)
        .filter_map(|(i, p)| {
            let from = p.x.filter(|_| i.underline)?;
            let w = u32::from(face.glyphs.get(&i.ch)?.atlas[2]);
            let x0 = from.saturating_sub(seg.band_from);
            Some([x0, x0.saturating_add(w)])
        })
        .take(1)
        .collect();
    let rows = effect::STRIKE | effect::UNDERLINE;
    if items.iter().all(|(_, p)| p.x.is_none())
        && info.resolved.effects & rows == 0
        && underlines.is_empty()
    {
        return;
    }
    let width = seg.span[1].saturating_sub(seg.band_from);
    let mut text = DefaultHasher::new();
    for (i, p) in items {
        if let Some(x) = p.x {
            (i.ch, x.saturating_sub(seg.band_from)).hash(&mut text);
        }
    }
    (&underlines, width).hash(&mut text);
    let reach = effect_scale(scale);
    let key = BandKey {
        face: FaceId(Arc::clone(face)),
        text: text.finish(),
        effects: info.resolved.effects,
        colour: info.resolved.colour,
        reach,
    };
    let band = if let Some(b) = res.sheets().get(&key) {
        b
    } else {
        let glyphs: Vec<(char, u32)> = items
            .iter()
            .filter_map(|(i, p)| p.x.map(|x| (i.ch, x.saturating_sub(seg.band_from))))
            .collect();
        let (baked, pad) =
            bake_band_scaled(face, &glyphs, &underlines, width, info.resolved, reach);
        let tex = res.register(baked.size, Arc::from(baked.rgba));
        let band = Arc::new(Band {
            tex,
            size: baked.size,
            pad,
        });
        res.sheets().insert(key, Arc::clone(&band));
        band
    };
    let gpx = laid.fpx * scale.px_per_unit;
    let [w, h] = band.size.map(to_f32);
    // A band's UVs span its whole texture (no half-texel inset),
    // so it keeps Vulkan's centres: `to_device`'s D3D9 bias is taken back.
    let bias = crate::game::scale::PIXEL_CENTRE_BIAS;
    let [pad_x, pad_y] = band.pad.map(to_f32);
    let dev = DeviceRect {
        x: ox - bias + (to_f32(seg.band_from) - pad_x) * gpx,
        y: oy - bias - pad_y * gpx,
        w: w * gpx,
        h: h * gpx,
    };
    out.push_quad(dev, [0.0, 0.0, 1.0, 1.0], band.tex, [255; 4], Blend::Alpha);
}
