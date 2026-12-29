//! A row's member tip, drawn by the row while hovered, above every frame. Its
//! layout: the medal top-left, then 4; the mission's name (style 8) at the top,
//! 2 under it the summary (style 7), a default text height under that the member
//! names left to right at their native sizes, a 7 × 7 bullet between two on one
//! line (2 before it, 2 after), wrapping when the next name and a bullet do not
//! fit. At least 224 wide for the texts, 68 more for the medal column, at least
//! 96 tall.
//!
//! The bullet is an image list of file 108147 (two 13 × 13 cells in 32 × 16),
//! drawn at 7 × 7. Assumed: cell 0; the bullet's 2 of right border is not
//! applied. The medal is drawn at its 32 × 32 cell (assumed from the 68).

use std::cell::RefCell;

use eden_client::ui_strings::StringKey;

use super::super::screens::char_select::text_height;
use super::super::strings::{Shown, TextSlot, shown};
use super::super::text::{self, LayoutFlags, SlotValue, TextRequest};
use super::super::widgets::tooltip::{BORDER, SKIN, TipPlacement, place_in};
use super::super::{Blend, DrawList, FrameId, Rect, Resources, UiScale, Unit, skin};
use super::MEDAL_ART;

/// What a row's tip shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FeatTipView {
    /// The current mission's name (`None`: the line is left out).
    pub mission: Option<StringKey>,
    /// "`cycle` `rank`: `score`" (the client string `0x84f2`).
    pub summary: StringKey,
    /// The member names (at most 8).
    pub members: Vec<StringKey>,
}

/// The texts' least width.
const MIN_TEXT_W: Unit = 224.0;
/// The medal column's width past the texts.
const MEDAL_COLUMN: Unit = 68.0;
/// The tip's least height.
const MIN_H: Unit = 96.0;
/// The medal cell's side.
const MEDAL: Unit = 32.0;
/// The gap right of the medal.
const MEDAL_GAP: Unit = 4.0;
/// The gap under the mission's name.
const MISSION_GAP: Unit = 2.0;
/// The bullet's side and the gaps around it.
const BULLET: Unit = 7.0;
const BULLET_GAP: Unit = 2.0;
/// The bullet control's image list: file, cell, sheet.
const BULLET_ART: u32 = 108_147;
const BULLET_CELL: [u32; 2] = [13, 13];
const BULLET_SHEET: [u32; 2] = [32, 16];
/// A name's client border `[left, top, right, bottom]`.
const NAME_BORDER: [Unit; 4] = [2.0, 4.0, 2.0, 4.0];
/// The texts' styles.
const MISSION_STYLE: u32 = 8;
const SUMMARY_STYLE: u32 = 7;
const NAME_STYLE: u32 = 0;
/// The band cache keys' base (one synthetic frame per line).
const FRAME_BASE: u32 = u32::MAX - 0x40;

/// Where each part goes, relative to the detail frame's top-left.
#[derive(Clone, Debug, PartialEq)]
pub struct TipLayout {
    /// The detail frame's size.
    pub size: [Unit; 2],
    /// The medal.
    pub medal: Rect,
    /// The mission's name, the summary.
    pub mission: Option<Rect>,
    /// See [`TipLayout::mission`].
    pub summary: Rect,
    /// The names (their text inside [`NAME_BORDER`]).
    pub names: Vec<Rect>,
    /// The bullets shown.
    pub bullets: Vec<Rect>,
}

/// The layout for the texts' measured sizes (`names` with their border).
#[must_use]
pub fn layout(
    mission: Option<[Unit; 2]>,
    summary: [Unit; 2],
    names: &[[Unit; 2]],
    line: Unit,
) -> TipLayout {
    let text_w = MIN_TEXT_W
        .max(mission.map_or(0.0, |m| m[0]))
        .max(summary[0]);
    let w = text_w + MEDAL_COLUMN;
    let left = MEDAL + MEDAL_GAP;
    let right = w;
    let mut y = 0.0;
    let mission = mission.map(|[mw, mh]| {
        let r = Rect::new(left, y, (right - left).max(mw), mh);
        y += mh + MISSION_GAP;
        r
    });
    let summary_rect = Rect::new(left, y, (right - left).max(summary[0]), summary[1]);
    y += summary[1] + line;
    let mut out_names = Vec::new();
    let mut bullets = Vec::new();
    let (mut x, mut prev): (Unit, Option<[Unit; 2]>) = (left, None);
    for &[nw, nh] in names.iter().take(8) {
        if let Some([pw, ph]) = prev {
            x += pw + BULLET_GAP;
            // A wrap steps down by the NEW name's height.
            if x + nw + BULLET + BULLET_GAP > right {
                x = left;
                y += nh;
            } else {
                bullets.push(Rect::new(x, y + (ph - BULLET) * 0.5 - 1.0, BULLET, BULLET));
                x += BULLET + BULLET_GAP;
            }
        }
        out_names.push(Rect::new(x, y, nw, nh));
        prev = Some([nw, nh]);
    }
    let bottom = prev.map_or(y, |[_, h]| y + h);
    TipLayout {
        size: [w, bottom.max(MIN_H)],
        medal: Rect::new(0.0, 0.0, MEDAL, MEDAL),
        mission,
        summary: summary_rect,
        names: out_names,
        bullets,
    }
}

/// A line's request: `t`'s runs with its wire values in their slots.
fn request<'a>(
    t: &'a Shown,
    values: &'a [SlotValue<'a>],
    rect: Rect,
    style: u32,
    (frame, generation): (u32, u32),
) -> TextRequest<'a> {
    TextRequest {
        text: t.rich(),
        rect,
        style,
        extra_effects: 0,
        colour: None,
        flags: LayoutFlags(0),
        hovered_anchor: None,
        slots: values,
        frame: FrameId::synthetic(frame),
        generation,
    }
}

/// The medal cell `index` (ranks past 3 share the 4th) in `rect`.
fn paint_medal(out: &mut DrawList, res: &mut Resources, scale: &UiScale, index: u8, rect: Rect) {
    skin::image(
        out,
        res,
        MEDAL_ART,
        Some(skin::ImageCell {
            index: u32::from(index.min(3)),
            cell: [32, 32],
            sheet: [128, 32],
        }),
        rect,
        scale,
        [0xff; 4],
        Blend::Alpha,
    );
}

/// The tip of the row at `owner` (absolute), the medal cell `index`'s
/// (ranks past 3 share the 4th). Nothing until the summary has landed.
pub(super) fn paint(
    out: &mut DrawList,
    res: &mut Resources,
    scale: &UiScale,
    owner: Rect,
    index: u8,
    tip: &FeatTipView,
    slots: &RefCell<Vec<TextSlot>>,
) {
    let mut keys: Vec<(StringKey, u32)> = Vec::new();
    if let Some(m) = &tip.mission {
        keys.push((*m, MISSION_STYLE));
    }
    keys.push((tip.summary, SUMMARY_STYLE));
    keys.extend(tip.members.iter().take(8).map(|&k| (k, NAME_STYLE)));
    let mut slots = slots.borrow_mut();
    slots.truncate(keys.len());
    for (i, (key, _)) in keys.iter().enumerate() {
        match slots.get_mut(i) {
            Some(s) => s.set_key(*key),
            None => slots.push(TextSlot::new(*key)),
        }
    }
    let texts: Vec<_> = slots.iter().map(|s| shown(s, res.strings())).collect();
    let summary_at = usize::from(tip.mission.is_some());
    if texts.get(summary_at).is_none_or(Option::is_none) {
        return;
    }
    let wide = Rect::new(0.0, 0.0, 4096.0, 0.0);
    let mut sizes = Vec::new();
    for (i, (t, (_, style))) in texts.iter().zip(&keys).enumerate() {
        let frame = FRAME_BASE.saturating_sub(u32::try_from(i).unwrap_or(0));
        sizes.push(t.as_ref().map_or([0.0, 0.0], |(t, g)| {
            let values = t.slots();
            text::measure(res, &request(t, &values, wide, *style, (frame, *g)), scale)
        }));
    }
    let [l, t, r, b] = NAME_BORDER;
    let names: Vec<[Unit; 2]> = sizes
        .iter()
        .skip(summary_at.saturating_add(1))
        .map(|s| [s[0] + l + r, s[1] + t + b])
        .collect();
    let mission = tip.mission.as_ref().and_then(|_| sizes.first().copied());
    let summary = sizes.get(summary_at).copied().unwrap_or_default();
    let lay = layout(mission, summary, &names, text_height(0, scale));
    let size = [
        lay.size[0] + BORDER[0] + BORDER[2],
        lay.size[1] + BORDER[1] + BORDER[3],
    ];
    let screen = Rect::new(0.0, 0.0, scale.screen[0], scale.screen[1]);
    let frame = place_in(owner, size, &TipPlacement::default(), screen, scale);
    let origin = [frame.x + BORDER[0], frame.y + BORDER[1]];
    let at = |r: Rect| Rect::new(origin[0] + r.x, origin[1] + r.y, r.w, r.h);
    let mut rects: Vec<Rect> = Vec::new();
    rects.extend(lay.mission.map(at));
    rects.push(at(lay.summary));
    rects.extend(lay.names.iter().map(|&n| {
        Rect::new(
            origin[0] + n.x + l,
            origin[1] + n.y + t,
            n.w - l - r,
            n.h - t - b,
        )
    }));
    out.on_top(|out| {
        skin::nine_slice(out, res, SKIN, frame, scale, [0xff; 4], Blend::Alpha);
        paint_medal(out, res, scale, index, at(lay.medal));
        for (i, ((txt, (_, style)), rect)) in texts.iter().zip(&keys).zip(&rects).enumerate() {
            if let Some((txt, g)) = txt {
                let frame = FRAME_BASE.saturating_sub(u32::try_from(i).unwrap_or(0));
                let values = txt.slots();
                text::text(
                    out,
                    res,
                    &request(txt, &values, *rect, *style, (frame, *g)),
                    scale,
                );
            }
        }
        for &bullet in &lay.bullets {
            skin::image(
                out,
                res,
                BULLET_ART,
                Some(skin::ImageCell {
                    index: 0,
                    cell: BULLET_CELL,
                    sheet: BULLET_SHEET,
                }),
                at(bullet),
                scale,
                [0xff; 4],
                Blend::Alpha,
            );
        }
    });
}
