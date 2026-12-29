//! The map's own text: the location tags' names and the status line.

use super::draw::MapLabel;
use crate::game::measure::{Measure, string_size};
use crate::game::text::{self, LabelText, LayoutFlags, TextRequest};
use crate::game::{DrawList, FrameView, Rect, Resources, Unit};
use eden_client::ui_strings::StringKey;

/// The label's colour when green (`0xff00ff00`).
const LABEL_GREEN: [u8; 3] = [0, 0xff, 0];

/// The status line's offset from the frame's left and bottom
/// (`AddText({16.f, rect.y - 48.f}, …)`).
const STATUS_AT: [Unit; 2] = [16.0, 48.0];
/// Its text style (the location tags' name style).
const STATUS_STYLE: u32 = 7;

/// A tag's label rect `[x0, y0, x1, y1]` (frame-local, y up) for a `label`
/// of native size `[w, h]` in a tag centred on `at`.
///
/// The tag is `max(icon.w, label.w)` × `icon.h + 2·label.h`, or the label's
/// size without an icon,
/// centred on the location.
/// The label and the icon each take their native size: the label
/// centred across the tag's bottom band, the icon on the location above it, the top band empty.
#[must_use]
pub fn label_rect(at: [f32; 2], icon: Option<[f32; 2]>, label: [f32; 2]) -> [f32; 4] {
    let [cx, cy] = at;
    let [lw, lh] = label;
    let bottom = match icon {
        Some([_, ih]) => cy - ih * 0.5 - lh,
        None => cy - lh * 0.5,
    };
    [cx - lw * 0.5, bottom, cx + lw * 0.5, bottom + lh]
}

/// The status line ([`WorldMapDraw::status`]): one unwrapped line whose
/// top-left is [`STATUS_AT`] from the frame's bottom-left.
pub(super) fn draw_status(
    view: &FrameView<'_>,
    out: &mut DrawList,
    res: &mut Resources,
    key: StringKey,
    window: bool,
) {
    let text = LabelText::Client(crate::game::strings::TextSlot::new(key));
    let Some((now, generation)) = text.resolve(res) else {
        return;
    };
    let rich = now.rich().clone();
    let r = view.rect;
    let [left, up] = STATUS_AT;
    // The mission map window (the Vanquish overlay's count label,
    // OURS) wraps it inside the frame, right of the skull button and level
    // with it, above the hero flag row (`crate::game::vanquish_button`); the world
    // map keeps GWToolbox's one line at `STATUS_AT`.
    let (rect, flags) = if window {
        let tile = crate::game::hero_flags::TILE;
        let x = r.x + tile + 4.0;
        (
            Rect::new(
                x,
                r.y,
                (r.x + r.w - x - 4.0).max(0.0),
                (r.h - tile - 4.0).max(0.0),
            ),
            LayoutFlags(LayoutFlags::BOTTOM),
        )
    } else {
        (
            Rect::new(r.x + left, r.y + r.h - up, (r.w - 2.0 * left).max(0.0), up),
            LayoutFlags(LayoutFlags::NO_WRAP),
        )
    };
    let req = TextRequest {
        text: &rich,
        rect,
        style: STATUS_STYLE,
        extra_effects: 0,
        colour: Some([0xff; 4]),
        flags,
        hovered_anchor: None,
        slots: &[],
        frame: view.id,
        generation,
    };
    text::frame_layer_text(out, res, &req, view);
}

/// Whether `rect` (absolute frame units) reaches the list's clip.
pub(super) fn reaches(out: &DrawList, scale: &crate::game::UiScale, rect: Rect) -> bool {
    let hit = out.clip().intersect(scale.to_device(rect));
    hit.w > 0.0 && hit.h > 0.0
}

/// A label's shadow reaches this far past its rect at most, frame units.
const LABEL_REACH: Unit = 4.0;

/// One tag's label: measured, placed ([`label_rect`]), drawn on one line
/// (its frame is its native size, so it never wraps). Nothing while the
/// string is pending or the fade is 0.
///
/// `false` while its string is pending. A label off the run's rect draws
/// nothing (its texture is not made).
pub(super) fn draw_label(
    view: &FrameView<'_>,
    out: &mut DrawList,
    res: &mut Resources,
    l: &MapLabel,
) -> bool {
    if l.alpha <= 0.0 {
        return true;
    }
    let Some(size) = string_size(res, view.scale, l.name, Measure::line(l.style)) else {
        return false;
    };
    let [x0, y0, x1, y1] = label_rect(l.at, l.icon, size);
    let r = view.rect;
    // y up → top-down.
    let rect = Rect::new(r.x + x0, r.y + r.h - y1, x1 - x0, y1 - y0);
    let inked = Rect::new(
        rect.x - LABEL_REACH,
        rect.y - LABEL_REACH,
        rect.w + 2.0 * LABEL_REACH,
        rect.h + 2.0 * LABEL_REACH,
    );
    if !reaches(out, view.scale, inked) {
        return true;
    }
    let [cr, cg, cb] = if l.green {
        LABEL_GREEN
    } else {
        let [sr, sg, sb, _] = text::style_row(l.style).colour;
        [sr, sg, sb]
    };
    let text = LabelText::client(l.name);
    let Some((now, generation)) = text.resolve(res) else {
        return false;
    };
    let rich = now.rich().clone();
    let req = TextRequest {
        text: &rich,
        rect,
        style: l.style,
        extra_effects: 0,
        colour: Some([cr, cg, cb, 0xff]),
        flags: LayoutFlags(LayoutFlags::NO_WRAP),
        hovered_anchor: None,
        slots: &[],
        frame: view.id,
        generation,
    };
    // The fade is the vertices': the name's texture is kept through it.
    let mark = out.mark();
    text::frame_layer_text(out, res, &req, view);
    out.fade_from(mark, l.alpha);
    true
}
