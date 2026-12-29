//! GWToolbox's Gold and FPS widgets (`Widgets/GoldWidget.cpp`,
//! `Widgets/FpsWidget.cpp`): their lines and the frame rate they show. The
//! rules only, pure; the HUD draws them (`eden-cli`'s `timers` host).
//!
//! | GWToolbox | Eden |
//! |---|---|
//! | `GoldWidget::Draw`: `DrawCurrencyRow("Carried:")`, `("Storage:")`: the label, the ingot and `gold / 1000`, the coins and `gold % 1000` | [`gold_rows`], [`CURRENCY_SPRITES`] |
//! | `FpsWidget::Draw`: `"{:.0f} FPS"` of `ImGui::GetIO().Framerate` | [`fps_line`] |
//! | Dear `ImGui`'s `Framerate`: one over the mean of the last 60 frames' `DeltaTime` | [`FpsMeter`] |
//! | `Settings` (`text_size` 24, `text_color` white), `visible` | [`GoldFpsPrefs`] |
//!
//! OURS: before any frame is counted the meter reads 0 (Dear `ImGui` reads
//! `FLT_MAX`).
//!
//! Source: behaviour transcribed from GWToolbox++ (MIT) `GoldWidget.cpp`,
//! `FpsWidget.cpp`, and Dear `ImGui` (MIT) `NewFrame`'s frame rate.

use crate::eden_text::{EdenText, template};
use crate::options::{EdenPref, OptionsPrefs, PrefId};
use crate::ui_strings::Language;

/// Gold per platinum.
pub const GOLD_PER_PLAT: u32 = 1000;
/// The frames the rate is the mean of (`IM_ARRAYSIZE(FramerateSecPerFrame)`).
pub const FPS_FRAMES: usize = 60;

/// The currency sprites (`kCurrencySpritesFileId`): the platinum ingot in
/// the left half, the gold coins in the right.
pub const CURRENCY_SPRITES: u32 = 0x1_df32;

/// One `DrawCurrencyRow`: its label, then the platinum (`amount / 1000`,
/// after the ingot) and the gold left over (`amount % 1000`, after the
/// coins).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GoldRow {
    /// "Carried:" / "Storage:".
    pub label: String,
    /// `[platinum, gold]`.
    pub amounts: [u32; 2],
}

/// `GoldWidget::Draw`'s two rows: the carried and the storage gold.
#[must_use]
pub fn gold_rows(carried: u32, storage: u32, language: Language) -> [GoldRow; 2] {
    let row = |text, gold: u32| GoldRow {
        label: template(text, language).to_owned(),
        amounts: [
            gold.div_euclid(GOLD_PER_PLAT),
            gold.rem_euclid(GOLD_PER_PLAT),
        ],
    };
    [
        row(EdenText::QolGoldCarried, carried),
        row(EdenText::QolGoldStorage, storage),
    ]
}

/// `FpsWidget::Draw`'s line: the rate to the nearest whole frame.
#[must_use]
pub fn fps_line(rate: f32, language: Language) -> String {
    template(EdenText::QolFps, language).replacen("{}", &format!("{rate:.0}"), 1)
}

/// Dear `ImGui`'s frame rate: the last [`FPS_FRAMES`] frames' seconds summed,
/// the rate one over their mean.
#[derive(Clone, Debug, PartialEq)]
pub struct FpsMeter {
    secs: [f32; FPS_FRAMES],
    at: usize,
    count: usize,
    sum: f32,
}

impl Default for FpsMeter {
    fn default() -> Self {
        Self {
            secs: [0.0; FPS_FRAMES],
            at: 0,
            count: 0,
            sum: 0.0,
        }
    }
}

impl FpsMeter {
    /// One frame of `dt` seconds.
    pub fn frame(&mut self, dt: f32) {
        let dt = dt.max(0.0);
        let Some(slot) = self.secs.get_mut(self.at) else {
            return;
        };
        self.sum += dt - *slot;
        *slot = dt;
        self.at = self.at.saturating_add(1).rem_euclid(FPS_FRAMES);
        self.count = self.count.saturating_add(1).min(FPS_FRAMES);
    }

    /// Frames per second; 0 before a frame with time is counted.
    #[must_use]
    #[allow(clippy::cast_precision_loss, reason = "at most 60 frames counted")]
    pub fn rate(&self) -> f32 {
        if self.count == 0 || self.sum <= 0.0 {
            return 0.0;
        }
        1.0 / (self.sum / self.count as f32)
    }
}

/// One widget's settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextWidgetPrefs {
    /// `visible`.
    pub shown: bool,
    /// `text_size`, pixels.
    pub text_px: u32,
    /// `text_color`, `[r, g, b, a]`.
    pub colour: [u8; 4],
}

/// Both widgets' settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GoldFpsPrefs {
    /// `GoldWidget`.
    pub gold: TextWidgetPrefs,
    /// `FpsWidget`.
    pub fps: TextWidgetPrefs,
}

impl GoldFpsPrefs {
    /// The settings in `prefs`.
    #[must_use]
    pub fn from_prefs(prefs: &OptionsPrefs) -> Self {
        let get = |p| prefs.get(PrefId::Eden(p));
        let widget = |shown, size, colour| TextWidgetPrefs {
            shown: get(shown) != 0,
            text_px: get(size),
            colour: crate::qol::colour::rgba(get(colour)),
        };
        Self {
            gold: widget(
                EdenPref::GoldWidget,
                EdenPref::GoldTextSize,
                EdenPref::GoldTextColour,
            ),
            fps: widget(
                EdenPref::FpsWidget,
                EdenPref::FpsTextSize,
                EdenPref::FpsTextColour,
            ),
        }
    }
}

#[cfg(test)]
mod tests;
