//! A widget line drawn at one of GWToolbox's text sizes
//! (`eden_client::qol::text_size`, `FontLoader::FontSize`, pixels): the
//! Health, Distance, Exploitable Corpses, Timer and Latency widgets' lines
//! ([`SizedLine`], [`line_height`], [`stack`]) and the Notepad's edit.
//!
//! | Here | GWToolbox (`origin/dev` `090f4ef59`) |
//! |---|---|
//! | [`SizedLine::draw`] | `ImGui::PushFont(FontLoader::GetFont(), size)` before each line (`HealthWidget.cpp` 222 / 232 / 244, `TimerWidget.cpp` 631 / 656, `LatencyWidget.cpp` 113, `ExploitableCorpseWidget.cpp` 83) |
//! | [`eden_client::qol::text_size::NOT_DRAWN`]: no line, no room | `if (settings.font_size_* > 0.f)` round each line (`HealthWidget.cpp` 220 / 231 / 243) |
//! | [`line_height`]: the size plus [`ITEM_SPACING_PX`] | `ImGui::Text` advances the cursor by the line (the font size) and `ImGuiStyle::ItemSpacing.y` (4 by default) |
//!
//! Eden's divergence, recorded: Eden draws the client's bitmap faces, so a
//! size is the face step whose digits are as tall as GWToolbox's font's at
//! that size (`super::widgets::countdown`'s measurement, its [`StepCache`]).
//!
//! Source: transcribed from GWToolbox++ (`origin/dev`).

use eden_client::qol::text_size::NOT_DRAWN;

use super::text::{self, TextRequest};
use super::widgets::countdown::{self, LINE_PER_GWTB_SIZE, StepCache};
use super::{DrawList, FrameView, Resources, UiScale, Unit};

/// `ImGuiStyle::ItemSpacing.y`'s default, px.
pub const ITEM_SPACING_PX: f32 = 4.0;

/// A line's height for GWToolbox size `px`, frame units: the size and the
/// item spacing, grown with the interface ([`gwtb_unit`]); none for
/// [`NOT_DRAWN`].
#[must_use]
#[allow(clippy::cast_precision_loss, reason = "a pixel size up to 48")]
pub fn line_height(px: u32, scale: &UiScale) -> Unit {
    if px == NOT_DRAWN {
        return 0.0;
    }
    (px as f32 + ITEM_SPACING_PX) / gwtb_unit(scale)
}

/// Device px per GWToolbox px: a widget's GWToolbox sizes (its text, pads,
/// icons, first box) are taken at the Normal interface size and grow with
/// the interface (`chrome`), as the effect countdowns' (**OURS**: `ImGui`
/// keeps them the same device px at every size; here all
/// UI text scales with the interface). At Normal it is `px_per_unit`.
#[must_use]
pub fn gwtb_unit(scale: &UiScale) -> f32 {
    (scale.px_per_unit / scale.chrome.max(f32::EPSILON)).max(f32::EPSILON)
}

/// Each line's top and height, frame units: a line with a size takes
/// [`line_height`], one without `default_h` (the frame's own style).
#[must_use]
pub fn stack(sizes: &[Option<u32>], default_h: Unit, scale: &UiScale) -> Vec<(Unit, Unit)> {
    let mut y = 0.0;
    sizes
        .iter()
        .map(|s| {
            let h = s.map_or(default_h, |px| line_height(px, scale));
            let at = (y, h);
            y += h;
            at
        })
        .collect()
}

/// One line's text size: `None` draws in the frame's own style (the
/// widgets that have no size row).
#[derive(Clone, Debug, Default)]
pub struct SizedLine {
    px: Option<u32>,
    steps: StepCache,
}

impl SizedLine {
    /// The size it draws at.
    #[must_use]
    pub const fn px(&self) -> Option<u32> {
        self.px
    }

    /// Takes `px`; whether it changed.
    pub fn set(&mut self, px: Option<u32>) -> bool {
        let changed = self.px != px;
        self.px = px;
        changed
    }

    /// The scale text like `req` draws at for the size, its digits as tall
    /// as GWToolbox's at Normal and grown with the interface
    /// ([`gwtb_unit`]): the line widgets', the Active Quest's and the
    /// Notepad's edit; `None` without one (or at [`NOT_DRAWN`]).
    #[must_use]
    #[allow(clippy::cast_precision_loss, reason = "a pixel size up to 48")]
    pub fn grown_scale(
        &self,
        res: &mut Resources,
        req: &TextRequest<'_>,
        scale: &UiScale,
    ) -> Option<UiScale> {
        let px = self.px.filter(|&p| p != NOT_DRAWN)?;
        let target = px as f32 / gwtb_unit(scale) * LINE_PER_GWTB_SIZE;
        Some(countdown::stepped(
            scale,
            self.steps.pick(res, req, scale, target),
        ))
    }

    /// Draws `req` in `view` at the size grown with the interface
    /// ([`Self::grown_scale`]; nothing at [`NOT_DRAWN`]).
    pub fn draw(
        &self,
        out: &mut DrawList,
        res: &mut Resources,
        req: &TextRequest<'_>,
        view: &FrameView<'_>,
    ) {
        if self.px.is_none() {
            let _ = text::frame_text(out, res, req, view);
        } else if let Some(s) = self.grown_scale(res, req, view.scale) {
            out.with_clip(text::client_clip(view), |l| {
                let _ = text::text(l, res, req, &s);
            });
        }
    }
}

#[cfg(test)]
mod tests;
