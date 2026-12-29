//! The step bar: its six state buttons, and the title frame both creation
//! screens use.
//!
//! | Here | Client |
//! |---|---|
//! | [`StateBar`] | six buttons, one per state ([`button_rects`]) |
//! | one button's draw ([`StateBar::draw`]) | a button's image list and text background |
//! | [`camera_mode`] | the scene's camera mode |
//! | [`TitleFrame`] | the title band |
//!
//! - The bar places the buttons in a row, each at its native size, the row
//!   centred (`x0 = (W − Σw) / 2`), their bottoms on the bar's bottom. A
//!   button's native size is 32 × 32, plus its label's native width when it is
//!   the current state.
//! - A button that is not current draws image-list cell 2 (the box), 32 × 32,
//!   centred; one before the current state adds cell 1 (the check) over it.
//!   The list is cells 32 × 32 in a 64 × 64 sheet, `fileId 144533`.
//! - The current button draws the text background: `fileId 164424` as three
//!   quads over the button's full height — `x 0 → 16` with `u 1/64 → 0.5`,
//!   `16 → lw + 16` at `u 0.5`, `lw + 16 → W` with `u 0.5 → 0` — `v 1/64` at
//!   the top to `63/64` at the bottom (`lw` = the label's native width). Then
//!   its label (text style 7) shows, at `x = (W − lw) / 2`, its bottom 9 above
//!   the button's bottom (`(H − 32) / 2 + 9`, y-up).
//! - The title band: `fileId 164469` as a 512 × 32 nine-slice over its rect;
//!   the text white, effects `0x10`, text style 8, inside a `{12, 8, 12, 8}`
//!   border.

use eden_client::ui_strings::StringKey;

use super::super::super::measure::{self, Measure};
use super::super::super::skin::{self, ImageCell};
use super::super::super::strings::TextSlot;
use super::super::super::text::{self, LabelText, LayoutFlags, TextRequest, effect};
use super::super::super::{Blend, Control, DrawList, FrameView, Rect, Resources, UiScale, Unit};
use super::context::CreateState;

/// The step labels, by state.
pub const STEP_LABELS: [u32; 6] = [0x15c, 0x15d, 0x15f, 0x15a, 0x15b, 0x15e];
/// The image list's file: 64 × 64, four 32 × 32 cells.
pub const ART_STEPS: u32 = 144_533;
/// The image list's sheet and cell sizes.
pub const STEP_SHEET: [u32; 2] = [64, 64];
/// One cell.
pub const STEP_CELL: [u32; 2] = [32, 32];
/// Cell 1: the check.
pub const CELL_CHECK: u32 = 1;
/// Cell 2: the empty box.
pub const CELL_BOX: u32 = 2;
/// A button's native size without its label.
pub const BUTTON: Unit = 32.0;
/// The text background's art.
pub const ART_TEXT_BACKGROUND: u32 = 164_424;
/// The text background's end caps, frame units.
pub const CAP: Unit = 16.0;
/// The label's bottom above the button's bottom.
pub const LABEL_RISE: Unit = 9.0;
/// The label's text style.
pub const LABEL_STYLE: u32 = 7;

/// The title frame's template art.
pub const ART_TITLE: u32 = 164_469;
/// The title's text style.
pub const TITLE_STYLE: u32 = 8;
/// The title's text border, `[left, top, right, bottom]` top-down.
pub const TITLE_BORDER: [Unit; 4] = [12.0, 8.0, 12.0, 8.0];

/// The scene camera mode for `state`: 0 for Campaign, Profession and Sex until
/// the Appearance page has been seen, 3 after; 2 on Appearance, 1 on Body, 3 on
/// Name. Also returns whether the Appearance page has now been seen.
pub const fn camera_mode(state: CreateState, seen: bool) -> (u8, bool) {
    match state {
        CreateState::Campaign | CreateState::Profession | CreateState::Sex => {
            (if seen { 3 } else { 0 }, seen)
        }
        CreateState::Appearance => (2, true),
        CreateState::Body => (1, true),
        CreateState::Name => (3, true),
    }
}

/// The six buttons' rects in a bar at `bar` (top-down frame units), the
/// current one `label_w` wider: a centred row, bottoms on the bar's bottom.
pub fn button_rects(bar: Rect, current: Option<CreateState>, label_w: Unit) -> [Rect; 6] {
    let widths = CreateState::ALL.map(|s| {
        if Some(s) == current {
            BUTTON + label_w
        } else {
            BUTTON
        }
    });
    let total: Unit = widths.iter().sum();
    let mut x = bar.x + (bar.w - total) * 0.5;
    let y = bar.y + bar.h - BUTTON;
    widths.map(|w| {
        let r = Rect::new(x, y, w, BUTTON);
        x += w;
        r
    })
}

/// The step bar and its six buttons, drawn by one control. The buttons take no
/// input.
#[derive(Debug)]
pub struct StateBar {
    state: Option<CreateState>,
    labels: [LabelText; 6],
}

impl Default for StateBar {
    fn default() -> Self {
        Self::new()
    }
}

impl StateBar {
    /// Six buttons, no state yet.
    pub fn new() -> Self {
        Self {
            state: None,
            labels: STEP_LABELS.map(LabelText::client),
        }
    }

    /// Every button's state.
    pub fn set_state(&mut self, state: Option<CreateState>) {
        self.state = state;
    }

    /// The state it shows.
    pub fn state(&self) -> Option<CreateState> {
        self.state
    }

    /// The current label's native width, `None` while it loads.
    fn label_size(&self, res: &mut Resources, scale: &UiScale) -> Option<[Unit; 2]> {
        let s = self.state?;
        let label = self.labels.get(s.index())?;
        measure::label_size(res, scale, label, &[], Measure::line(LABEL_STYLE))
    }

    /// The buttons' rects for a bar at `bar`, measured.
    pub fn rects(&self, res: &mut Resources, scale: &UiScale, bar: Rect) -> [Rect; 6] {
        let lw = self.label_size(res, scale).map_or(0.0, |s| s[0]);
        button_rects(bar, self.state, lw)
    }
}

/// The text background's three quads over `r` for a label `lw` wide.
fn text_background(out: &mut DrawList, res: &mut Resources, r: Rect, lw: Unit, scale: &UiScale) {
    let Some((tex, _)) = res.image(ART_TEXT_BACKGROUND) else {
        return;
    };
    let (v0, v1) = (1.0 / 64.0, 63.0 / 64.0);
    let mid = (lw + CAP).min(r.w);
    let quads = [
        (0.0, CAP.min(r.w), [1.0 / 64.0, v0, 0.5, v1]),
        (CAP.min(r.w), mid, [0.5, v0, 0.5, v1]),
        (mid, r.w, [0.5, v0, 0.0, v1]),
    ];
    for (x0, x1, uv) in quads {
        if x1 > x0 {
            let q = Rect::new(r.x + x0, r.y, x1 - x0, r.h);
            out.push_quad(scale.to_device(q), uv, tex, [255; 4], Blend::Alpha);
        }
    }
}

impl Control for StateBar {
    fn kind(&self) -> &'static str {
        "state_bar"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let scale = view.scale;
        let size = self.label_size(res, scale);
        let lw = size.map_or(0.0, |s| s[0]);
        let rects = button_rects(view.rect, self.state, lw);
        let current = self.state.map(CreateState::index);
        for (i, r) in rects.into_iter().enumerate() {
            if Some(i) == current {
                text_background(out, res, r, lw, scale);
                let (Some(label), Some([_, lh])) = (self.labels.get(i), size) else {
                    continue;
                };
                let Some((now, generation)) = label.resolve(res) else {
                    continue;
                };
                let at = Rect::new(r.x + (r.w - lw) * 0.5, r.y + r.h - LABEL_RISE - lh, lw, lh);
                let req = TextRequest {
                    text: now.rich(),
                    rect: at,
                    style: LABEL_STYLE,
                    extra_effects: 0,
                    colour: None,
                    flags: LayoutFlags(LayoutFlags::NO_WRAP),
                    hovered_anchor: None,
                    slots: &[],
                    frame: view.id,
                    generation,
                };
                text::frame_text(out, res, &req, view);
                continue;
            }
            let cell = |index| {
                Some(ImageCell {
                    index,
                    cell: STEP_CELL,
                    sheet: STEP_SHEET,
                })
            };
            let bx = Rect::new(
                r.x + (r.w - BUTTON) * 0.5,
                r.y + (r.h - BUTTON) * 0.5,
                BUTTON,
                BUTTON,
            );
            skin::image(
                out,
                res,
                ART_STEPS,
                cell(CELL_BOX),
                bx,
                scale,
                [255; 4],
                Blend::Alpha,
            );
            if current.is_some_and(|c| i < c) {
                skin::image(
                    out,
                    res,
                    ART_STEPS,
                    cell(CELL_CHECK),
                    bx,
                    scale,
                    [255; 4],
                    Blend::Alpha,
                );
            }
        }
    }
}

/// The title band ([`ART_TITLE`] as a template over the frame) and its text,
/// centred on both axes inside [`TITLE_BORDER`], wrapping.
#[derive(Debug)]
pub struct TitleFrame {
    text: TextSlot,
}

impl TitleFrame {
    /// A title showing client string `id`.
    pub fn new(id: u32) -> Self {
        Self {
            text: TextSlot::new(StringKey::Id(id)),
        }
    }

    /// A new text.
    pub fn set_text(&mut self, id: u32) {
        self.text.set_key(StringKey::Id(id));
    }

    /// The string shown.
    pub fn text_key(&self) -> StringKey {
        self.text.key()
    }
}

impl Control for TitleFrame {
    fn kind(&self) -> &'static str {
        "title"
    }

    fn text_source(&self) -> super::super::super::TextSource {
        match self.text.key() {
            StringKey::Id(id) => super::super::super::TextSource::Authored(id),
            _ => super::super::super::TextSource::None,
        }
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        skin::nine_slice(
            out,
            res,
            ART_TITLE,
            view.rect,
            view.scale,
            [255; 4],
            Blend::Alpha,
        );
        let Some((shown, generation)) =
            super::super::super::strings::shown(&self.text, res.strings())
        else {
            return;
        };
        let [l, t, r, b] = TITLE_BORDER;
        let inner = Rect::new(
            view.rect.x + l,
            view.rect.y + t,
            (view.rect.w - l - r).max(0.0),
            (view.rect.h - t - b).max(0.0),
        );
        let req = TextRequest {
            text: shown.rich(),
            rect: inner,
            style: TITLE_STYLE,
            extra_effects: effect::SHADOW,
            colour: Some([255; 4]),
            flags: LayoutFlags(LayoutFlags::H_CENTRE | LayoutFlags::V_CENTRE),
            hovered_anchor: None,
            slots: &[],
            frame: view.id,
            generation,
        };
        text::frame_layer_text(out, res, &req, view);
    }
}

#[cfg(test)]
#[allow(clippy::float_cmp)] // exact sums of whole units
mod tests {
    use super::*;

    #[test]
    fn the_row_is_centred_and_the_current_button_carries_its_label() {
        let bar = Rect::new(0.0, 730.0, 1024.0, 38.0);
        let none = button_rects(bar, None, 50.0);
        assert!(none.iter().all(|r| r.w == BUTTON && r.h == BUTTON));
        assert!((none[0].x - (1024.0 - 6.0 * 32.0) / 2.0).abs() < 1e-3);
        assert!(
            none.iter().all(|r| (r.y + r.h - 768.0).abs() < 1e-3),
            "bottoms on the bar's"
        );
        let on = button_rects(bar, Some(CreateState::Sex), 50.0);
        assert_eq!(on[2].w, 82.0);
        assert!((on[0].x - (1024.0 - 5.0 * 32.0 - 82.0) / 2.0).abs() < 1e-3);
        for w in on.windows(2) {
            assert!((w[0].x + w[0].w - w[1].x).abs() < 1e-3, "no gap");
        }
    }
}
