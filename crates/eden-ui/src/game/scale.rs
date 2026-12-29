//! Frame units and the client's GUI-size model (`UiScale`).
//!
//! **Frame units** are the client's logical units. Eden
//! stores them top-left origin, y down. The client's frame space is y-up;
//! only `layout.rs` converts.
//!
//! The model:
//!
//! | Step | Here |
//! |---|---|
//! | Chrome factor | [`chrome_factor`] |
//! | Screen adjust | [`screen_adjust`] |
//! | Frame units per glyph texel | [`UiScale::font_unit`] |
//! | Pixel snap | [`UiScale::align_ceil`] |
//!
//! The DPI step is an input fixed at 0.

use super::ui_art::FaceHeights;

/// A length or coordinate in frame units.
pub type Unit = f32;

/// A rect in frame units, top-left origin, y down.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Rect {
    /// Left edge.
    pub x: Unit,
    /// Top edge.
    pub y: Unit,
    /// Width.
    pub w: Unit,
    /// Height.
    pub h: Unit,
}

impl Rect {
    /// A rect from its top-left corner and size.
    pub const fn new(x: Unit, y: Unit, w: Unit, h: Unit) -> Self {
        Self { x, y, w, h }
    }

    /// The right edge.
    pub fn right(&self) -> Unit {
        self.x + self.w
    }

    /// The bottom edge.
    pub fn bottom(&self) -> Unit {
        self.y + self.h
    }

    /// Every field finite (the tree stores no other).
    #[must_use]
    pub fn is_finite(&self) -> bool {
        self.x.is_finite() && self.y.is_finite() && self.w.is_finite() && self.h.is_finite()
    }

    /// This rect moved by `d`.
    #[must_use]
    pub fn translate(self, d: [Unit; 2]) -> Self {
        Self {
            x: self.x + d[0],
            y: self.y + d[1],
            ..self
        }
    }

    /// The overlap of two rects; an empty overlap has zero width or height.
    #[must_use]
    pub fn intersect(self, o: Self) -> Self {
        let x0 = self.x.max(o.x);
        let y0 = self.y.max(o.y);
        let x1 = self.right().min(o.right());
        let y1 = self.bottom().min(o.bottom());
        Self {
            x: x0,
            y: y0,
            w: (x1 - x0).max(0.0),
            h: (y1 - y0).max(0.0),
        }
    }

    /// The client's hit rule:
    /// half-open `left <= x < right` and, in its y-up space, `bottom <= y < top`.
    /// Flipped to y-down that is `top < y <= bottom`.
    pub fn hit(&self, p: [Unit; 2]) -> bool {
        p[0] >= self.x && p[0] < self.right() && p[1] > self.y && p[1] <= self.bottom()
    }
}

/// A rect in device pixels, top-left origin, y down.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct DeviceRect {
    /// Left edge.
    pub x: f32,
    /// Top edge.
    pub y: f32,
    /// Width.
    pub w: f32,
    /// Height.
    pub h: f32,
}

impl DeviceRect {
    /// The overlap of two rects; an empty overlap has zero width or height.
    #[must_use]
    pub fn intersect(self, o: Self) -> Self {
        let x0 = self.x.max(o.x);
        let y0 = self.y.max(o.y);
        let x1 = (self.x + self.w).min(o.x + o.w);
        let y1 = (self.y + self.h).min(o.y + o.h);
        Self {
            x: x0,
            y: y0,
            w: (x1 - x0).max(0.0),
            h: (y1 - y0).max(0.0),
        }
    }

    /// Whether the pixel position `p` lies inside, half-open on the far edges.
    pub fn contains(&self, p: [f32; 2]) -> bool {
        p[0] >= self.x && p[0] < self.x + self.w && p[1] >= self.y && p[1] < self.y + self.h
    }

    /// Snapped outward to whole device pixels (floor the near edges, ceil the
    /// far ones), as a 3D viewport rect is.
    #[must_use]
    pub fn snap_out(self) -> Self {
        let (x0, y0) = (self.x.floor(), self.y.floor());
        let (x1, y1) = ((self.x + self.w).ceil(), (self.y + self.h).ceil());
        Self {
            x: x0,
            y: y0,
            w: x1 - x0,
            h: y1 - y0,
        }
    }

    /// The whole pixels a picture on this rect covers: those whose centre lies
    /// in it once [`PIXEL_CENTRE_BIAS`] is added. **OURS**: the client rounds
    /// a scene's rect outward, and between two pixels its first row then shows
    /// past the frame drawn over it. A rect under a pixel keeps one.
    #[must_use]
    pub fn snap_covered(self) -> Self {
        let edge = |v: f32| (v - 0.01).ceil();
        let (x0, y0) = (edge(self.x), edge(self.y));
        let far = |near: f32, end: f32, size: f32| {
            (edge(end) - near).max(if size > 0.0 { 1.0 } else { 0.0 })
        };
        Self {
            x: x0,
            y: y0,
            w: far(x0, self.x + self.w, self.w),
            h: far(y0, self.y + self.h, self.h),
        }
    }
}

/// The D3D9 pixel-centre bias, in device pixels, added to
/// device positions. The client's UVs carry the half-texel inset (`(O + 0.5) / S`,
/// [`super::skin::image_uv`]) for D3D9, whose pixel centres sit on integer positions;
/// under Vulkan's `+0.5` centres the inset put the first row and column halfway between
/// two texels (half-drawn top rows: a bar fill's first row read 143 against 205 below
/// it, the row above blended in). Half a pixel puts Vulkan's centres where D3D9's are.
/// Assumed: the client adds no offset of its own.
pub const PIXEL_CENTRE_BIAS: f32 = 0.5;

/// The client's interface size: SIX levels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UiScaleLevel {
    /// −1, factor 0.9. Keeps Normal's glyphs.
    Small = -1,
    /// 0, factor 1.
    Normal = 0,
    /// 1, factor 14/12.
    Large = 1,
    /// 2, factor 16/12.
    Larger = 2,
    /// 3, factor 22/12 (text id `0x13701`).
    Level3 = 3,
    /// 4, factor 26/12 (text id `0x13702`).
    Level4 = 4,
}

impl UiScaleLevel {
    /// All six, in pref-value order.
    pub const ALL: [Self; 6] = [
        Self::Small,
        Self::Normal,
        Self::Large,
        Self::Larger,
        Self::Level3,
        Self::Level4,
    ];

    /// The pref value, −1..=4.
    pub const fn value(self) -> i32 {
        self as i32
    }

    /// The level with pref value `v`, if it is one of the six.
    pub const fn from_value(v: i32) -> Option<Self> {
        match v {
            -1 => Some(Self::Small),
            0 => Some(Self::Normal),
            1 => Some(Self::Large),
            2 => Some(Self::Larger),
            3 => Some(Self::Level3),
            4 => Some(Self::Level4),
            _ => None,
        }
    }

    /// The next larger level; wraps from `Level4` to `Small` (the demo cycles).
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::Small => Self::Normal,
            Self::Normal => Self::Large,
            Self::Large => Self::Larger,
            Self::Larger => Self::Level3,
            Self::Level3 => Self::Level4,
            Self::Level4 => Self::Small,
        }
    }

    /// The next smaller level; wraps from `Small` to `Level4`.
    #[must_use]
    pub const fn prev(self) -> Self {
        match self {
            Self::Small => Self::Level4,
            Self::Normal => Self::Small,
            Self::Large => Self::Normal,
            Self::Larger => Self::Large,
            Self::Level3 => Self::Larger,
            Self::Level4 => Self::Level3,
        }
    }
}

/// The three step inputs plus the language.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScaleInputs {
    /// The `UiScale` pref.
    pub level: UiScaleLevel,
    /// The text size adjustment: 0 on desktop.
    pub text_adjust: i32,
    /// The DPI step: fixed at 0; its rule is not built.
    pub dpi_step: i32,
    /// Font language; 0 for western.
    pub language: u32,
}

impl ScaleInputs {
    /// Desktop, language 0, no DPI step.
    pub const fn desktop(level: UiScaleLevel) -> Self {
        Self {
            level,
            text_adjust: 0,
            dpi_step: 0,
            language: 0,
        }
    }
}

/// The resolved scale: every number the tree and the draw code need.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UiScale {
    /// The inputs, with `level` as applied (see [`UiScale::new`]).
    pub inputs: ScaleInputs,
    /// The scale.
    pub chrome: f32,
    /// Device pixels per frame unit: chrome × fit × small-screen.
    pub px_per_unit: f32,
    /// Frame units per glyph texel, `1 / (chrome × small-screen)`, so text
    /// lands 1:1.
    pub font_unit: f32,
    /// The logical screen (root frame) in frame units.
    pub screen: [Unit; 2],
    /// The device (window) size in pixels.
    pub device: [u32; 2],
}

impl UiScale {
    /// Resolves the scale for a device size. The level is `inputs.level`
    /// whatever the size: the client never changes it for a window size. Only
    /// the fit and the ×0.9 of [`ScreenAdjust`] follow the size.
    pub fn new(inputs: ScaleInputs, heights: &FaceHeights, device: [u32; 2]) -> Self {
        let s = inputs.level.value().saturating_add(inputs.dpi_step);
        let chrome = chrome_factor_for(s, heights, inputs.language == 0);
        let adj = screen_adjust(device);
        let px_per_unit = chrome * adj.fit * adj.small_screen;
        let font_unit = 1.0 / (chrome * adj.small_screen);
        let [dw, dh] = device_f32(device);
        Self {
            inputs,
            chrome,
            px_per_unit,
            font_unit,
            screen: [dw / px_per_unit, dh / px_per_unit],
            device,
        }
    }

    /// The font size step: text adjust + UI step + DPI step.
    /// Not clamped: the font resolver clamps below 0 (Small keeps Normal's glyphs).
    pub fn text_step(&self) -> i32 {
        self.inputs
            .text_adjust
            .saturating_add(self.inputs.level.value())
            .saturating_add(self.inputs.dpi_step)
    }

    /// Frame units to device pixels: × `px_per_unit`, no rounding (only the
    /// places that snap do).
    pub fn to_device(&self, r: Rect) -> DeviceRect {
        let k = self.px_per_unit;
        DeviceRect {
            x: r.x * k + PIXEL_CENTRE_BIAS,
            y: r.y * k + PIXEL_CENTRE_BIAS,
            w: r.w * k,
            h: r.h * k,
        }
    }

    /// `v` at the nearest whole device pixel.
    pub fn whole_pixel(&self, v: Unit) -> Unit {
        (v * self.px_per_unit).round() / self.px_per_unit
    }

    /// A line `width` frame units wide, never thinner than one device pixel.
    pub fn at_least_a_pixel(&self, width: Unit) -> Unit {
        width.max(1.0 / self.px_per_unit)
    }

    /// Device pixels to frame units.
    pub fn to_frame(&self, p: [f32; 2]) -> [Unit; 2] {
        [p[0] / self.px_per_unit, p[1] / self.px_per_unit]
    }

    /// Rounds up to a whole pixel, exactly:
    /// `ceil(v / pixel − 0.01) × pixel` with `pixel` = [`Self::font_unit`]
    /// (which excludes the small-window fit). Call it only where the client
    /// snaps.
    pub fn align_ceil(&self, v: Unit) -> Unit {
        (v / self.font_unit - 0.01).ceil() * self.font_unit
    }
}

#[allow(clippy::cast_precision_loss)] // the client's own int -> float
fn device_f32(device: [u32; 2]) -> [f32; 2] {
    [device[0] as f32, device[1] as f32]
}

/// The scale, for language 0. `s < 0` → `1 + 0.1·s`; else
/// `trunc(h[min(s, max)] × (1 + 0.15·overflow)) / base`, and the bare overflow
/// when the resolved face is language 0 step 0 (the base face itself).
pub fn chrome_factor(s: i32, heights: &FaceHeights) -> f32 {
    chrome_factor_for(s, heights, true)
}

#[allow(clippy::cast_precision_loss)] // small step counts
fn chrome_factor_for(s: i32, heights: &FaceHeights, language_zero: bool) -> f32 {
    debug_assert!(s > -10, "the scale step is above -10");
    if s < 0 {
        return 1.0 + 0.1 * s as f32;
    }
    let Some(max) = heights.per_step.len().checked_sub(1) else {
        return 1.0;
    };
    if heights.base == 0 {
        return 1.0;
    }
    let step = usize::try_from(s).unwrap_or(usize::MAX);
    let idx = step.min(max);
    let over_steps = step.saturating_sub(max) as f32;
    let overflow = 1.0 + 0.15 * over_steps;
    if language_zero && idx == 0 {
        return overflow;
    }
    let h = heights.per_step.get(idx).copied().unwrap_or(heights.base);
    // A zero face height (a damaged font record) would make the chrome, and
    // with it every unit's pixel size, zero: it keeps the base step's.
    if h == 0 {
        return overflow;
    }
    (f32::from(h) * overflow).trunc() / f32::from(heights.base)
}

/// The two screen adjustments: `px_per_unit = chrome × fit × small_screen`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScreenAdjust {
    /// `min(w/792, h/536)` when the device is under 792 × 536, else 1.
    pub fit: f32,
    /// 0.9 when `w² + h² < 1280²` (and the fit arm did not run), else 1.
    pub small_screen: f32,
}

/// `w < 792 || h < 536` → fit to 792 × 536 (no 0.9); else `w² + h² <
/// 1280²` → × 0.9.
pub fn screen_adjust(device: [u32; 2]) -> ScreenAdjust {
    let [w, h] = device;
    if w < 792 || h < 536 {
        let [wf, hf] = device_f32(device);
        let f = (wf / 792.0).min(hf / 536.0);
        return ScreenAdjust {
            fit: if f > 0.0 { f } else { 1.0 },
            small_screen: 1.0,
        };
    }
    let d2 = u64::from(w)
        .saturating_mul(u64::from(w))
        .saturating_add(u64::from(h).saturating_mul(u64::from(h)));
    let small_screen = if d2 < 1280 * 1280 { 0.9 } else { 1.0 };
    ScreenAdjust {
        fit: 1.0,
        small_screen,
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::float_cmp)] // the client's arithmetic, compared exactly

    use super::*;

    fn heights() -> FaceHeights {
        FaceHeights {
            per_step: vec![12, 14, 16, 22, 26],
            base: 12,
        }
    }

    const BIG: [u32; 2] = [1920, 1080];

    #[test]
    fn factor_table_language_zero() {
        let h = heights();
        let want = [
            0.9_f32,
            1.0,
            14.0 / 12.0,
            16.0 / 12.0,
            22.0 / 12.0,
            26.0 / 12.0,
        ];
        for (level, want) in UiScaleLevel::ALL.iter().zip(want) {
            assert_eq!(chrome_factor(level.value(), &h), want, "{level:?}");
            let s = UiScale::new(ScaleInputs::desktop(*level), &h, BIG);
            assert_eq!(s.chrome, want, "{level:?}");
            assert_eq!(
                s.px_per_unit, want,
                "{level:?} at 1920x1080 has no screen adjust"
            );
        }
    }

    /// A zero face height keeps the base step's chrome, so the scale stays
    /// finite. Fails if it divides through: chrome 0, then a pixel size of 0
    /// and an infinite screen.
    #[test]
    fn a_zero_face_height_keeps_a_finite_scale() {
        let h = FaceHeights {
            per_step: vec![12, 0, 16, 22, 26],
            base: 12,
        };
        assert_eq!(chrome_factor(1, &h), 1.0);
        let s = UiScale::new(ScaleInputs::desktop(UiScaleLevel::ALL[2]), &h, BIG);
        assert!(
            s.px_per_unit > 0.0 && s.screen.iter().all(|v| v.is_finite()),
            "{s:?}"
        );
    }

    #[test]
    fn overflow_past_the_top_step() {
        // s = 5 only via the DPI step: trunc(26 × 1.15) / 12 = 29/12.
        assert_eq!(chrome_factor(5, &heights()), 29.0 / 12.0);
        let mut i = ScaleInputs::desktop(UiScaleLevel::Level4);
        i.dpi_step = 1;
        assert_eq!(UiScale::new(i, &heights(), BIG).chrome, 29.0 / 12.0);
    }

    #[test]
    fn one_step_language_returns_bare_overflow() {
        // The resolved face is the base face: the bare overflow, not trunc(12 × 1.3) / 12.
        let h = crate::game::test_support::heights();
        assert_eq!(chrome_factor(2, &h), 1.0 + 0.15 * 2.0);
    }

    #[test]
    fn screen_adjust_branches() {
        // Fit arm: no 0.9.
        let a = screen_adjust([700, 500]);
        assert_eq!(
            a,
            ScreenAdjust {
                fit: (700.0_f32 / 792.0).min(500.0 / 536.0),
                small_screen: 1.0
            }
        );
        assert_eq!(screen_adjust([791, 600]).small_screen, 1.0);
        // 792 × 536 is not in the fit arm; its diagonal is under 1280.
        assert_eq!(
            screen_adjust([792, 536]),
            ScreenAdjust {
                fit: 1.0,
                small_screen: 0.9
            }
        );
        // 1024 × 768 has d² == 1280² exactly: strict `<`, so no 0.9.
        assert_eq!(
            screen_adjust([1024, 768]),
            ScreenAdjust {
                fit: 1.0,
                small_screen: 1.0
            }
        );
        assert_eq!(screen_adjust([1023, 768]).small_screen, 0.9);
        // Zero device: f = 0 skips the divide.
        assert_eq!(screen_adjust([0, 0]).fit, 1.0);
    }

    #[test]
    fn logical_screen_and_font_unit() {
        let s = UiScale::new(
            ScaleInputs::desktop(UiScaleLevel::Large),
            &heights(),
            [1145, 1360],
        );
        assert_eq!(s.px_per_unit, 14.0 / 12.0);
        assert_eq!(s.screen, [1145.0 / (14.0 / 12.0), 1360.0 / (14.0 / 12.0)]);
        // 1000 × 700: under the 1280 diagonal, × 0.9 on chrome and font unit.
        let s = UiScale::new(
            ScaleInputs::desktop(UiScaleLevel::Normal),
            &heights(),
            [1000, 700],
        );
        assert_eq!(s.px_per_unit, 0.9);
        assert_eq!(s.at_least_a_pixel(1.0) * s.px_per_unit, 1.0);
        assert_eq!(s.at_least_a_pixel(2.0), 2.0);
        assert_eq!(s.font_unit, 1.0 / 0.9);
        // Fit arm: the font unit excludes the fit, the pixel factor includes it.
        let s = UiScale::new(
            ScaleInputs::desktop(UiScaleLevel::Normal),
            &heights(),
            [900, 500],
        );
        assert_eq!(s.inputs.level, UiScaleLevel::Normal, "no forced level");
        let fit = (900.0_f32 / 792.0).min(500.0 / 536.0);
        assert_eq!(s.px_per_unit, fit);
        assert_eq!(s.font_unit, 1.0);
    }

    /// No window size changes the level.
    #[test]
    fn a_small_window_keeps_its_level() {
        let h = heights();
        for level in [UiScaleLevel::Larger, UiScaleLevel::Level4] {
            for d in [[800, 900], [900, 600], [640, 480], [300, 200], [801, 601]] {
                let s = UiScale::new(ScaleInputs::desktop(level), &h, d);
                assert_eq!(s.inputs.level, level, "{d:?}");
            }
        }
    }

    #[test]
    fn align_ceil_is_the_clients_formula() {
        let n = UiScale::new(ScaleInputs::desktop(UiScaleLevel::Normal), &heights(), BIG);
        assert_eq!(n.align_ceil(5.0), 5.0);
        assert_eq!(n.align_ceil(5.005), 5.0, "the −0.01 tolerance");
        assert_eq!(n.align_ceil(5.02), 6.0);
        let l = UiScale::new(ScaleInputs::desktop(UiScaleLevel::Large), &heights(), BIG);
        // 10 units = 11.67 px → 12 px → 12 × (12/14) units.
        assert_eq!(l.align_ceil(10.0), 12.0 * l.font_unit);
    }

    #[test]
    fn text_step_sums_three_inputs() {
        let mut i = ScaleInputs::desktop(UiScaleLevel::Small);
        let h = heights();
        assert_eq!(UiScale::new(i, &h, BIG).text_step(), -1);
        i.text_adjust = 1;
        i.level = UiScaleLevel::Larger;
        assert_eq!(UiScale::new(i, &h, BIG).text_step(), 3);
    }

    #[test]
    fn level_cycle_visits_all_six() {
        let mut l = UiScaleLevel::Small;
        for want in UiScaleLevel::ALL
            .iter()
            .skip(1)
            .chain(std::iter::once(&UiScaleLevel::Small))
        {
            l = l.next();
            assert_eq!(l, *want);
            assert_eq!(l.prev().next(), l);
        }
        for l in UiScaleLevel::ALL {
            assert_eq!(UiScaleLevel::from_value(l.value()), Some(l));
        }
        assert_eq!(UiScaleLevel::from_value(5), None);
    }

    #[test]
    fn device_round_trip() {
        let s = UiScale::new(ScaleInputs::desktop(UiScaleLevel::Large), &heights(), BIG);
        let d = s.to_device(Rect::new(12.0, 24.0, 120.0, 36.0));
        // Positions carry the D3D9 centre bias, sizes do not;
        // a pointer's device position has none (`to_frame` takes no bias).
        let bias = PIXEL_CENTRE_BIAS;
        let want = DeviceRect {
            x: 14.0 + bias,
            y: 28.0 + bias,
            w: 140.0,
            h: 42.0,
        };
        for (got, want) in [(d.x, want.x), (d.y, want.y), (d.w, want.w), (d.h, want.h)] {
            assert!((got - want).abs() < 1e-4, "{got} vs {want}");
        }
        let f = s.to_frame([d.x - bias, d.y - bias]);
        assert!((f[0] - 12.0).abs() < 1e-4 && (f[1] - 24.0).abs() < 1e-4);
    }

    #[test]
    fn hit_is_half_open_as_the_client_flips_it() {
        let r = Rect::new(10.0, 10.0, 5.0, 5.0);
        assert!(r.hit([10.0, 15.0]));
        assert!(!r.hit([15.0, 12.0]), "right edge excluded");
        assert!(!r.hit([12.0, 10.0]), "top edge excluded (y-up top is open)");
    }
}
