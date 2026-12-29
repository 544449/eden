//! GWToolbox's `ImGui::Button(ICON_FA_...)`: the client's standard button
//! with a bare Font Awesome glyph (`main_window::icons::Glyph`) centred on
//! its body, in the label's colour (grey while disabled); its tip names it.
//!
//! Source: Eden's own, the glyphs as GWToolbox++ draws its icon buttons.

use eden_client::ui_art::RichText;
use eden_client::ui_strings::StringKey;

use super::super::main_window::icons::{GLYPHS_KEY, Glyph, stage_glyphs};
use super::super::text::LabelText;
use super::super::{
    Blend, Control, DrawList, FrameEvent, FrameView, Notify, Rect, Resources, TextSource, Unit,
};
use super::button::{Button, ButtonSkin, LABEL_COLOUR, LABEL_DISABLED};

/// The glyph's side: this share of the button body's height.
const GLYPH_SHARE: Unit = 0.62;

/// A standard button showing `glyph`.
#[derive(Debug)]
pub struct GlyphButton {
    button: Button,
    glyph: Glyph,
}

impl GlyphButton {
    /// A button with `glyph` and the tip `tip`.
    #[must_use]
    pub fn new(glyph: Glyph, tip: StringKey) -> Self {
        let mut button = Button::new(
            LabelText::Authored(RichText::from_text("")),
            TextSource::Runtime,
            ButtonSkin::Standard,
        );
        button.set_tip(Some(tip));
        Self { button, glyph }
    }

    /// The glyph shown.
    #[must_use]
    pub const fn glyph(&self) -> Glyph {
        self.glyph
    }
}

/// The glyph's square in button body `body`: [`GLYPH_SHARE`] of its height,
/// centred, on whole device pixels at `px_per_unit`.
#[must_use]
pub fn glyph_rect(body: Rect, px_per_unit: f32) -> Rect {
    let k = px_per_unit.max(f32::EPSILON);
    let side = (body.h * GLYPH_SHARE * k).round().max(1.0);
    let x = (body.x * k + (body.w * k - side) * 0.5).round();
    let y = (body.y * k + (body.h * k - side) * 0.5).round();
    Rect::new(x / k, y / k, side / k, side / k)
}

/// `glyph` on the body of the standard button `view` shows.
pub(super) fn draw_glyph(
    glyph: Glyph,
    view: &FrameView<'_>,
    out: &mut DrawList,
    res: &mut Resources,
) {
    stage_glyphs(res);
    let at = glyph_rect(
        super::super::toolbox::button_body(view.rect),
        view.scale.px_per_unit,
    );
    let colour = if view.enabled {
        LABEL_COLOUR
    } else {
        LABEL_DISABLED
    };
    super::super::skin::image(
        out,
        res,
        GLYPHS_KEY,
        Some(glyph.cell()),
        at,
        view.scale,
        colour,
        Blend::Alpha,
    );
}

impl Control for GlyphButton {
    fn kind(&self) -> &'static str {
        "glyph_button"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        self.button.draw(view, out, res);
        draw_glyph(self.glyph, view, out, res);
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        self.button.event(view, ev)
    }
}
