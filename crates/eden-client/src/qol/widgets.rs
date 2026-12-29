//! GWToolbox's Health and Distance widgets (`Widgets/HealthWidget.cpp`,
//! `Widgets/DistanceWidget.cpp`, `Draw`): the target's health as a percent
//! and as points, and its distance from the observed agent as a percent of
//! the compass range and in game units. The texts only; `eden-ui`'s
//! `line_widget` draws them.
//!
//! Not ported: the health thresholds' colours (GWToolbox ships two, both
//! inactive), the distance bands' colours (all white by default,
//! `DistanceWidget.h`), the text sizes, and the health widget's Ctrl+click chat
//! send.
//!
//! Source: transcribed from GWToolbox++ `HealthWidget.cpp`,
//! `DistanceWidget.cpp` (`origin/dev` `090f4ef59`, MIT). The compass range is
//! the client's 5000 (its skill table's largest radius);
//! GWCA's `Range::Compass` agrees.

/// A widget's two switches.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WidgetPrefs {
    /// Shown (`ToolboxUIElement::visible`).
    pub shown: bool,
    /// `Settings::hide_in_outpost`.
    pub hide_in_outpost: bool,
}

impl WidgetPrefs {
    /// `Draw`'s first two returns.
    #[must_use]
    pub const fn drawn(&self, outpost: bool) -> bool {
        self.shown && !(self.hide_in_outpost && outpost)
    }
}

/// The compass range (the client's 5000; GWCA `Range::Compass`): the
/// distance percent's base.
pub const COMPASS_RANGE: f32 = 5000.0;

/// The placeholder `HealthWidget` draws for an unknown value.
pub const UNKNOWN: &str = "-";

/// `HealthWidget`'s percent line: `{:.0f}%` of the fraction, `-` below 0.
#[must_use]
pub fn health_percent(fraction: f32) -> String {
    if fraction >= 0.0 {
        format!("{:.0}%", fraction * 100.0)
    } else {
        UNKNOWN.to_owned()
    }
}

/// `HealthWidget`'s points line: `{:.0f} / {max}`, `-` without a maximum
/// (`PartyDamage::GetMaxHp`; Eden's is the agent's `0x2a` maximum).
#[must_use]
pub fn health_points(fraction: f32, max: u32) -> String {
    if max == 0 {
        return UNKNOWN.to_owned();
    }
    #[allow(clippy::cast_precision_loss, reason = "health points")]
    let points = fraction * max as f32;
    format!("{points:.0} / {max}")
}

/// The game-plane distance (`GetDistance(me->pos, target->pos)`).
#[must_use]
pub fn distance(a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// `DistanceWidget`'s percent line: `{:2.0f} %` of the compass range.
#[must_use]
pub fn distance_percent(d: f32) -> String {
    format!("{:2.0} %", d * 100.0 / COMPASS_RANGE)
}

/// `DistanceWidget`'s units line: `{:.0f}`.
#[must_use]
pub fn distance_units(d: f32) -> String {
    format!("{d:.0}")
}
