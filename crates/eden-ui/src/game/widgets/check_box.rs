//! The check box.
//!
//! - Check box: glyph cell of image list 134699 (six 21×21 cells in 128×32):
//!   `pushed + 2·checked` when enabled, else `checked ? 4 : 5`. The label is
//!   white, or `0xffa0a0a0` disabled, with a soft shadow.

use super::{GREY, WHITE};
use crate::game::skin::{self, ImageCell};
use crate::game::text::{self, LabelText, LayoutFlags, TextRequest, effect};
use crate::game::widgets::button::ButtonState;
use crate::game::{
    Blend, Control, DrawList, FrameEvent, FrameId, FrameView, KeyEvent, KeyOutcome, Notify, Rect,
    Resources, TextSource, UiKey, Unit,
};

// ---- check box ----------------------------------------------------------------

/// The check-glyph image list: six 21×21 cells in 128×32.
pub const CHECK_GLYPHS: u32 = 134_699;
/// The glyph's side, frame units: `18 × 18`, with a gap of 4 after it. The 21×21
/// cell is drawn into an 18×18 rect at the client's left, centred vertically.
pub const CHECK_SIZE: Unit = 18.0;
/// Gap between glyph and label.
pub const CHECK_GAP: Unit = 4.0;
/// The label's layout flags: left, centred vertically, wrapping. Eden adds
/// [`LayoutFlags::TIGHT_WRAP`],
/// as the push button's label.
pub const CHECK_LABEL_FLAGS: LayoutFlags =
    LayoutFlags(LayoutFlags::V_CENTRE | LayoutFlags::TIGHT_WRAP);

/// `pushed + 2·checked` enabled, else
/// `checked ? 4 : 5`.
pub const fn check_cell(enabled: bool, checked: bool, pushed: bool) -> u32 {
    if enabled {
        (pushed as u32) | ((checked as u32) << 1)
    } else if checked {
        4
    } else {
        5
    }
}

/// The glyph rect and the label rect inside a check-box rect: the glyph
/// `{0, h/2 − 9, 18, h/2 + 9}`, the label from
/// `18 + 4` to the right edge, full height. An unskinned check box (style
/// `0x10000` without `0x40000`) has no client border.
pub fn check_rects(r: Rect) -> (Rect, Rect) {
    let glyph = Rect {
        x: r.x,
        y: r.y + (r.h - CHECK_SIZE) / 2.0,
        w: CHECK_SIZE,
        h: CHECK_SIZE,
    };
    let text = Rect {
        x: r.x + CHECK_SIZE + CHECK_GAP,
        y: r.y,
        w: (r.w - CHECK_SIZE - CHECK_GAP).max(0.0),
        h: r.h,
    };
    (glyph, text)
}

/// A check button:
/// click toggles and notifies [`Notify::CheckedOn`] / [`Notify::CheckedOff`].
#[derive(Debug)]
pub struct CheckBox {
    label: LabelText,
    source: TextSource,
    checked: bool,
    state: ButtonState,
    /// The tip's lines drawn while hovered (**OURS**: GWToolbox's
    /// `SetTooltip`; empty: none).
    tip: Vec<eden_client::ui_strings::StringKey>,
    /// The label on one line, cut at the box's right (`ImGui::Checkbox`'s,
    /// in a GWToolbox window narrower than it; [`Self::one_line`]).
    one_line: bool,
}

impl CheckBox {
    /// Its label on one line, cut at its right edge, as `ImGui::Checkbox`
    /// draws one in a window narrower than it (no wrap).
    #[must_use]
    pub const fn one_line(mut self) -> Self {
        self.one_line = true;
        self
    }

    /// The tip's lines.
    #[must_use]
    pub fn tip(&self) -> &[eden_client::ui_strings::StringKey] {
        &self.tip
    }

    /// Sets the tip's lines (empty: none).
    pub fn set_tip(&mut self, tip: Vec<eden_client::ui_strings::StringKey>) {
        self.tip = tip;
    }

    /// Its label (its own slot: a caller measures it).
    #[must_use]
    pub const fn label(&self) -> &LabelText {
        &self.label
    }

    /// Sets its label (a name composed after it opened).
    pub fn set_label(&mut self, label: impl Into<LabelText>) {
        self.label = label.into();
    }

    /// Shows the client string `key` as its label, the old text until it lands.
    pub fn set_client_label(&mut self, key: eden_client::ui_strings::StringKey) {
        self.label.set_client(key);
    }

    /// A check box with an authored label
    /// ([`RichText`](crate::game::ui_art::RichText)) or a client string
    /// ([`LabelText::client`]).
    pub fn new(label: impl Into<LabelText>, source: TextSource, checked: bool) -> Self {
        Self {
            label: label.into(),
            source,
            checked,
            state: ButtonState::default(),
            tip: Vec::new(),
            one_line: false,
        }
    }

    /// Whether it is checked.
    pub fn checked(&self) -> bool {
        self.checked
    }

    /// Sets it.
    pub fn set_checked(&mut self, checked: bool) {
        self.checked = checked;
    }

    /// The button's click on a check button: the state flips, and its notify.
    fn toggle(&mut self, id: FrameId) -> Notify {
        self.checked = !self.checked;
        if self.checked {
            Notify::CheckedOn(id)
        } else {
            Notify::CheckedOff(id)
        }
    }
}

impl Control for CheckBox {
    fn kind(&self) -> &'static str {
        "check_box"
    }

    /// A one-line label is cut at the box's right (`ImGui`'s window clip).
    fn clips_self(&self) -> bool {
        self.one_line
    }

    fn text_source(&self) -> TextSource {
        self.source
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let (glyph, text_rect) = check_rects(view.rect);
        let cell = ImageCell {
            index: check_cell(view.enabled, self.checked, self.state.down()),
            cell: [21, 21],
            sheet: [128, 32],
        };
        skin::image(
            out,
            res,
            CHECK_GLYPHS,
            Some(cell),
            glyph,
            view.scale,
            WHITE,
            Blend::Alpha,
        );
        let colour = if view.enabled { WHITE } else { GREY };
        // The label, as the push button's: soft shadow and the
        // `'_'` mnemonic flag, in [`CHECK_LABEL_FLAGS`].
        let Some((now, generation)) = self.label.resolve(res) else {
            return;
        };
        let req = TextRequest {
            text: now.rich(),
            rect: text_rect,
            style: u32::MAX,
            extra_effects: effect::SOFT_SHADOW | effect::MNEMONIC,
            colour: Some(colour),
            flags: if self.one_line {
                LayoutFlags(LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP)
            } else {
                CHECK_LABEL_FLAGS
            },
            hovered_anchor: None,
            slots: &[],
            frame: view.id,
            generation,
        };
        // In a toolbox window the label's cap band sits
        // on the box's middle (`text::text_runs`' toolbox centring).
        text::frame_text(out, res, &req, view);
        if view.hovered && !self.tip.is_empty() {
            super::tooltip::draw_line_tip(out, res, view.scale, view.rect, &self.tip);
        }
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        if !self.state.on(ev, view.enabled) {
            return None;
        }
        Some(self.toggle(view.id))
    }

    /// Key down: **every** key the focused button gets is the
    /// button's click (enabled only; a check button toggles and notifies),
    /// and Tab still walks. Eden's one exception (OURS): Tab and
    /// the unnamed keys (the modifiers arrive as [`UiKey::Other`]) only walk or
    /// pass, so Shift+Tab leaves the box as it was.
    fn key(&mut self, view: &FrameView<'_>, ev: KeyEvent) -> KeyOutcome {
        if !ev.pressed || !view.enabled || matches!(ev.key, UiKey::Tab | UiKey::Other(_)) {
            return KeyOutcome::Ignored;
        }
        KeyOutcome::Consumed(Some(self.toggle(view.id)))
    }
}
