//! GWToolbox's `ShapeGeometry::LineWidth` (`d2c512e62`): a map line's width,
//! in gwinches (game units: the line scales with the map's zoom) or in pixels
//! (fixed). `ToPixels` / `ToGwinches` convert with the surface's pixels per
//! gwinch (`MapOverlay::PixelsPerGwinch`: the screen length of a one-unit
//! step).
//!
//! Stored as two prefs ([`LineWidth::from_prefs`]): the value as its float
//! bits and a "pixels" switch. In a markers file it is the line's `width`
//! member, `{"value":1,"in_gwinches":false}` (glaze's order).

use crate::qol::builds::json::Value;

/// `LineWidthInput`'s `DragFloat` range (0.1 to 1000).
pub const VALUE_RANGE: (f32, f32) = (0.1, 1000.0);

/// A line's width.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LineWidth {
    /// The width, in the unit below.
    pub value: f32,
    /// Gwinches (scales with zoom), else pixels.
    pub in_gwinches: bool,
}

impl Default for LineWidth {
    /// `LineWidth{}`: one pixel.
    fn default() -> Self {
        Self::pixels(1.0)
    }
}

impl LineWidth {
    /// `value` pixels.
    #[must_use]
    pub const fn pixels(value: f32) -> Self {
        Self {
            value,
            in_gwinches: false,
        }
    }

    /// `value` gwinches.
    #[must_use]
    pub const fn gwinches(value: f32) -> Self {
        Self {
            value,
            in_gwinches: true,
        }
    }

    /// `ToPixels`: the width on a surface of `pixels_per_gwinch`.
    #[must_use]
    pub fn to_pixels(self, pixels_per_gwinch: f32) -> f32 {
        if self.in_gwinches {
            self.value * pixels_per_gwinch
        } else {
            self.value
        }
    }

    /// `ToGwinches`: the width in game units (0 on a surface of no scale).
    #[must_use]
    pub fn to_gwinches(self, pixels_per_gwinch: f32) -> f32 {
        if self.in_gwinches {
            self.value
        } else if pixels_per_gwinch > 0.0 {
            self.value / pixels_per_gwinch
        } else {
            0.0
        }
    }

    /// The width drawn on a map surface: [`Self::to_pixels`], never under
    /// one pixel (`std::max(1.f, …)`, `a8be6150a`).
    #[must_use]
    pub fn on_surface(self, pixels_per_gwinch: f32) -> f32 {
        self.to_pixels(pixels_per_gwinch).max(1.0)
    }

    /// From its two prefs: the value's float bits and the pixels switch.
    #[must_use]
    pub fn from_prefs(value_bits: u32, pixels: bool) -> Self {
        Self {
            value: clamp_value(f32::from_bits(value_bits)),
            in_gwinches: !pixels,
        }
    }

    /// A `width` member (`{"value":…,"in_gwinches":…}`); a member missing
    /// or of the wrong type keeps the default's (glaze).
    #[must_use]
    pub fn from_json(v: Option<&Value>) -> Self {
        let d = Self::default();
        let Some(v) = v else {
            return d;
        };
        #[allow(clippy::cast_possible_truncation, reason = "glaze reads a float")]
        let value = match v.get("value") {
            Some(Value::Number(n)) => Some(*n as f32).filter(|x| x.is_finite()),
            _ => None,
        };
        Self {
            value: value.map_or(d.value, clamp_value),
            in_gwinches: v
                .get("in_gwinches")
                .and_then(Value::as_bool)
                .unwrap_or(d.in_gwinches),
        }
    }

    /// The value as glaze prints a float (`1`, `2.5`).
    #[must_use]
    pub fn value_text(self) -> String {
        format!("{}", self.value)
    }
}

/// A value kept in [`VALUE_RANGE`] (`DragFloat`'s clamp); not a number is
/// the default's 1.
#[must_use]
pub fn clamp_value(v: f32) -> f32 {
    if v.is_nan() {
        1.0
    } else {
        v.clamp(VALUE_RANGE.0, VALUE_RANGE.1)
    }
}

/// `MapOverlay::PixelsPerGwinch`: the length of `to_screen`'s one-unit x
/// step at `at`; 0 where it cannot place either point.
#[must_use]
pub fn pixels_per_gwinch(at: [f32; 2], to_screen: &dyn Fn([f32; 2]) -> Option<[f32; 2]>) -> f32 {
    let (Some(o), Some(u)) = (to_screen(at), to_screen([at[0] + 1.0, at[1]])) else {
        return 0.0;
    };
    (u[0] - o[0]).hypot(u[1] - o[1])
}

#[cfg(test)]
mod tests {
    use super::{LineWidth, pixels_per_gwinch};
    use crate::qol::builds::json;

    /// `ToPixels` / `ToGwinches` in both units, and the surface floor.
    /// **Fails if** a pixel width scales with zoom, a gwinch one does not, or
    /// either is drawn under a pixel.
    #[test]
    fn widths_convert_by_their_unit() {
        let ppg = 0.25;
        assert!((LineWidth::gwinches(8.0).to_pixels(ppg) - 2.0).abs() < 1e-6);
        assert!((LineWidth::pixels(3.0).to_pixels(ppg) - 3.0).abs() < 1e-6);
        assert!((LineWidth::pixels(3.0).to_gwinches(ppg) - 12.0).abs() < 1e-6);
        assert!((LineWidth::gwinches(1.0).on_surface(0.01) - 1.0).abs() < 1e-6);
        assert!((LineWidth::pixels(0.5).on_surface(0.01) - 1.0).abs() < 1e-6);
        let scale = |p: [f32; 2]| Some([p[0] * 3.0, p[1] * 4.0]);
        assert!((pixels_per_gwinch([5.0, 5.0], &scale) - 3.0).abs() < 1e-6);
    }

    /// The `width` member as GWToolbox writes it; missing reads one pixel.
    #[test]
    fn the_width_member_reads_with_its_defaults() {
        let v = json::parse(r#"{"value":2.5,"in_gwinches":true}"#).expect("json");
        assert_eq!(LineWidth::from_json(Some(&v)), LineWidth::gwinches(2.5));
        let v = json::parse(r#"{"in_gwinches":true}"#).expect("json");
        assert_eq!(LineWidth::from_json(Some(&v)), LineWidth::gwinches(1.0));
        assert_eq!(LineWidth::from_json(None), LineWidth::pixels(1.0));
        assert_eq!(LineWidth::pixels(2.0).value_text(), "2");
    }
}
