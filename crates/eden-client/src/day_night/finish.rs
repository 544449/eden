//! How the finished picture is sharpened and graded.
//!
//! Source: GWToolbox++ `Windows/GwForever/SceneRenderer.{h,cpp}` (MIT): the
//! settings, their defaults and the shader's constants.

/// The settings of the picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ImageSettings {
    /// Sharpen the picture.
    pub sharpen: bool,
    /// By how much, `0..=1`.
    pub sharpen_strength: f32,
    /// Grade its colours.
    pub grade: bool,
    /// 1: as drawn.
    pub exposure: f32,
    /// 0: none added.
    pub contrast: f32,
    /// Colour added where there is little; 0: none.
    pub vibrance: f32,
    /// Warmer lights, cooler shadows; 0: none.
    pub warmth: f32,
    /// How strongly flames and spells glow, `0..=1`; 0: they do not.
    pub glow: f32,
    /// OURS, not in the source: what glows in the picture lights the surfaces
    /// around it where no light of the list does. Also without a day
    /// (`crate::options::EdenPref::ScreenLight`).
    pub screen_light: bool,
}

impl Default for ImageSettings {
    fn default() -> Self {
        Self {
            sharpen: true,
            sharpen_strength: 0.30,
            grade: true,
            exposure: 1.0,
            contrast: 1.0,
            vibrance: 1.0,
            warmth: 1.0,
            glow: 0.8,
            screen_light: false,
        }
    }
}

/// What the finish draws.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FinishTerms {
    /// The strength of the sharpening; 0: none.
    pub sharpen: f32,
    /// The exposure and the added contrast, vibrance and warmth; `None`: no
    /// grading.
    pub grade: Option<[f32; 4]>,
    /// The strength of the glow; 0: none.
    pub glow: f32,
}

impl ImageSettings {
    /// The finish of these settings, `None` when it would leave the picture
    /// as it is.
    #[must_use]
    pub fn terms(&self) -> Option<FinishTerms> {
        let sharpen = if self.sharpen {
            self.sharpen_strength
        } else {
            0.0
        };
        let grade = self.grade.then_some([
            self.exposure,
            0.12 * self.contrast,
            0.02 * self.vibrance,
            0.006 * self.warmth,
        ]);
        // A glow has no other way onto the picture.
        (sharpen > 0.0 || grade.is_some() || self.glow > 0.0).then_some(FinishTerms {
            sharpen,
            grade,
            glow: self.glow,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// GWToolbox's constants at its defaults; a part switched off is no
    /// part of the finish, and with all off there is none.
    ///
    /// Fails when a constant is changed or `terms` is always `Some`.
    #[test]
    fn the_terms_are_gwtoolboxs_and_none_when_nothing_is_on() {
        let on = ImageSettings::default();
        let terms = on.terms().expect("every part is on");
        assert!((terms.glow - 0.8).abs() < 1e-6);
        assert!((terms.sharpen - 0.3).abs() < 1e-6);
        let grade = terms.grade.expect("graded");
        for (got, want) in grade.into_iter().zip([1.0, 0.12, 0.02, 0.006]) {
            assert!((got - want).abs() < 1e-6, "{grade:?}");
        }
        let plain = ImageSettings { grade: false, ..on };
        assert_eq!(plain.terms().map(|t| t.grade), Some(None));
        let soft = ImageSettings {
            sharpen: false,
            ..on
        };
        assert!(soft.terms().is_some_and(|t| t.sharpen <= 0.0));
        let glow = ImageSettings {
            sharpen: false,
            ..plain
        };
        assert!(glow.terms().is_some(), "the glow alone is a finish");
        let none = ImageSettings { glow: 0.0, ..glow };
        assert_eq!(none.terms(), None);
        let zero = ImageSettings {
            sharpen_strength: 0.0,
            glow: 0.0,
            ..plain
        };
        assert_eq!(zero.terms(), None, "a strength of 0 is off");
    }
}
