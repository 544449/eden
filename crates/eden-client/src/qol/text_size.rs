//! GWToolbox's widget text sizes: each one an `EdenPref` that
//! holds a size of GWToolbox's `FontLoader::FontSize` set, in pixels, with
//! the widget's default. `eden-ui`'s `text_size` draws a line at one.
//!
//! | here | GWToolbox (`origin/dev` `090f4ef59`) |
//! |---|---|
//! | [`font_size`], [`SIZES`] | `Utils/FontLoader.h` 12–19 (`enum class FontSize`: 16, 18, 20, 24, 40, 48), 24–32 (`font_sizes`, `font_size_names`) |
//! | [`NOT_DRAWN`], [`SIZES_OR_NOT_DRAWN`] | `HealthWidget.cpp` 111 / `DistanceWidget.cpp` 24: "A text size of 0 means that it's not drawn." (`font_size_* > 0.f` before each `PushFont`, 220 / 231 / 243); `TimerWidget.cpp` 654 (`font_size_extra_timers > 0.f`) |
//! | [`WidgetTextSizes::default`] | `HealthWidget.h` / `DistanceWidget.h` 35–37 / 27–29 (`header1`, `widget_small`, `widget_label`); `TimerWidget.h` 30–31 (`widget_large`, `widget_label`); `LatencyWidget.h` 24 (40); `ExploitableCorpseWidget.h` 28 (24); `NotePadWindow.h` 22 (`text`); `EffectsMonitorWidget.h` 24 (18) |
//!
//! Eden differs: GWToolbox's controls are `DragFloat`s over 0–48
//! (`FontLoader::text_size_min/max`; 16–48 for the corpses, notepad and effect
//! monitor rows); Eden's are drop lists of the named sizes (every GWToolbox
//! default is one of them). The main timer's and the latency's size 0 is not
//! offered: GWToolbox's `PushFont(font, 0)` keeps the current size there (no
//! "not drawn" check, `TimerWidget.cpp` 631, `LatencyWidget.cpp` 113), a size
//! Eden does not know.
//!
//! Source: transcribed from GWToolbox++ (`origin/dev`).

use crate::options::{EdenPref, OptionsPrefs, PrefId};

/// `FontLoader::FontSize`, pixels.
pub mod font_size {
    /// `text`.
    pub const TEXT: u32 = 16;
    /// `header2`.
    pub const HEADER2: u32 = 18;
    /// `header1`.
    pub const HEADER1: u32 = 20;
    /// `widget_label`.
    pub const WIDGET_LABEL: u32 = 24;
    /// `widget_small`.
    pub const WIDGET_SMALL: u32 = 40;
    /// `widget_large`.
    pub const WIDGET_LARGE: u32 = 48;
}

/// A size of 0: the text is not drawn.
pub const NOT_DRAWN: u32 = 0;

/// `FontLoader::font_sizes`, smallest first.
pub const SIZES: [u32; 6] = [
    font_size::TEXT,
    font_size::HEADER2,
    font_size::HEADER1,
    font_size::WIDGET_LABEL,
    font_size::WIDGET_SMALL,
    font_size::WIDGET_LARGE,
];

/// [`NOT_DRAWN`], then [`SIZES`].
pub const SIZES_OR_NOT_DRAWN: [u32; 7] = [
    NOT_DRAWN,
    font_size::TEXT,
    font_size::HEADER2,
    font_size::HEADER1,
    font_size::WIDGET_LABEL,
    font_size::WIDGET_SMALL,
    font_size::WIDGET_LARGE,
];

/// The Health or Distance widget's three sizes (`Settings::font_size_*`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ThreeSizes {
    /// `font_size_header`.
    pub header: u32,
    /// `font_size_perc_value`.
    pub percent: u32,
    /// `font_size_abs_value`.
    pub absolute: u32,
}

impl ThreeSizes {
    /// GWToolbox's defaults (`header1`, `widget_small`, `widget_label`).
    pub const DEFAULT: Self = Self {
        header: font_size::HEADER1,
        percent: font_size::WIDGET_SMALL,
        absolute: font_size::WIDGET_LABEL,
    };

    /// The three lines' sizes, top first.
    #[must_use]
    pub const fn lines(self) -> [u32; 3] {
        [self.header, self.percent, self.absolute]
    }
}

/// Every widget's text sizes, pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WidgetTextSizes {
    /// The Health widget's.
    pub health: ThreeSizes,
    /// The Distance widget's.
    pub distance: ThreeSizes,
    /// `TimerWidget::Settings::font_size` (the run and instance lines).
    pub timer: u32,
    /// `font_size_extra_timers` (Deep, Urgoz, traps, spirits).
    pub timer_extra: u32,
    /// `LatencyWidget::Settings::text_size`.
    pub latency: u32,
    /// `ExploitableCorpseWidget::Settings::font_size`.
    pub corpses: u32,
    /// `NotePadWindow::Settings::font_size`.
    pub notepad: u32,
    /// `EffectsMonitorWidget::Settings::font_effects`.
    pub effects: u32,
}

impl Default for WidgetTextSizes {
    fn default() -> Self {
        Self {
            health: ThreeSizes::DEFAULT,
            distance: ThreeSizes::DEFAULT,
            timer: font_size::WIDGET_LARGE,
            timer_extra: font_size::WIDGET_LABEL,
            latency: LATENCY_DEFAULT,
            corpses: CORPSES_DEFAULT,
            notepad: font_size::TEXT,
            effects: EFFECTS_DEFAULT,
        }
    }
}

/// `LatencyWidget::Settings::text_size` (40 = `widget_small`).
pub const LATENCY_DEFAULT: u32 = 40;
/// `ExploitableCorpseWidget::Settings::font_size` (24 = `widget_label`).
pub const CORPSES_DEFAULT: u32 = 24;
/// `EffectsMonitorWidget::Settings::font_effects` (18 = `header2`).
pub const EFFECTS_DEFAULT: u32 = 18;

/// Every text size pref with its default and whether it offers
/// [`NOT_DRAWN`] (the spec table's rows).
pub const PREFS: [(EdenPref, u32, bool); 15] = [
    (EdenPref::HealthTextHeader, font_size::HEADER1, true),
    (EdenPref::HealthTextPercent, font_size::WIDGET_SMALL, true),
    (EdenPref::HealthTextAbsolute, font_size::WIDGET_LABEL, true),
    (EdenPref::DistanceTextHeader, font_size::HEADER1, true),
    (EdenPref::DistanceTextPercent, font_size::WIDGET_SMALL, true),
    (
        EdenPref::DistanceTextAbsolute,
        font_size::WIDGET_LABEL,
        true,
    ),
    (EdenPref::TimerTextSize, font_size::WIDGET_LARGE, false),
    (EdenPref::TimerExtraTextSize, font_size::WIDGET_LABEL, true),
    (EdenPref::LatencyTextSize, LATENCY_DEFAULT, false),
    (EdenPref::CorpsesTextSize, CORPSES_DEFAULT, false),
    (EdenPref::NotepadTextSize, font_size::TEXT, false),
    (EdenPref::EffectsTextSize, EFFECTS_DEFAULT, false),
    // `FavorTracker`'s `text_size` (24).
    (EdenPref::FavorTextSize, font_size::WIDGET_LABEL, false),
    // `GoldWidget`'s and `FpsWidget`'s `text_size` (24).
    (EdenPref::GoldTextSize, font_size::WIDGET_LABEL, false),
    (EdenPref::FpsTextSize, font_size::WIDGET_LABEL, false),
];

impl WidgetTextSizes {
    /// The sizes in `prefs`.
    #[must_use]
    pub fn from_prefs(prefs: &OptionsPrefs) -> Self {
        let get = |p| prefs.get(PrefId::Eden(p));
        Self {
            health: ThreeSizes {
                header: get(EdenPref::HealthTextHeader),
                percent: get(EdenPref::HealthTextPercent),
                absolute: get(EdenPref::HealthTextAbsolute),
            },
            distance: ThreeSizes {
                header: get(EdenPref::DistanceTextHeader),
                percent: get(EdenPref::DistanceTextPercent),
                absolute: get(EdenPref::DistanceTextAbsolute),
            },
            timer: get(EdenPref::TimerTextSize),
            timer_extra: get(EdenPref::TimerExtraTextSize),
            latency: get(EdenPref::LatencyTextSize),
            corpses: get(EdenPref::CorpsesTextSize),
            notepad: get(EdenPref::NotepadTextSize),
            effects: get(EdenPref::EffectsTextSize),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::options::{Domain, spec};

    /// Every text size row is a set of GWToolbox's named sizes holding the
    /// widget's GWToolbox default, "not drawn" only where GWToolbox draws
    /// nothing at 0, and the prefs read back what is set. Catches a default
    /// that is not GWToolbox's, a size outside `FontSize`, or a pref read into
    /// the wrong field.
    #[test]
    fn every_text_size_is_a_named_size_with_gwtoolboxs_default() {
        for (pref, default, off) in PREFS {
            let s = spec(PrefId::Eden(pref)).expect("a spec");
            assert_eq!(s.default, default, "{pref:?}");
            let Domain::Set(set) = s.domain else {
                panic!("{pref:?} is a set")
            };
            let want: &[u32] = if off { &SIZES_OR_NOT_DRAWN } else { &SIZES };
            assert_eq!(set, want, "{pref:?}");
        }
        let mut prefs = OptionsPrefs::new();
        assert_eq!(
            WidgetTextSizes::from_prefs(&prefs),
            WidgetTextSizes::default()
        );
        prefs.set(PrefId::Eden(EdenPref::DistanceTextPercent), NOT_DRAWN);
        prefs.set(PrefId::Eden(EdenPref::NotepadTextSize), font_size::HEADER1);
        let got = WidgetTextSizes::from_prefs(&prefs);
        assert_eq!(got.distance.lines(), [20, 0, 24]);
        assert_eq!(got.health.lines(), [20, 40, 24]);
        assert_eq!(got.notepad, 20);
    }
}
