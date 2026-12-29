//! GWToolbox's widget text sizes (`eden_client::qol::
//! text_size`) handed to the open Health, Distance and Exploitable Corpses
//! widgets and the Notepad every frame, so a changed size shows at once
//! (GWToolbox reads `settings.font_size*` in each `Draw`). The Timer and
//! Latency widgets take theirs in `super::super::timers`, the effect monitor
//! through `TimerPrefs::effect_text_px`.
//!
//! Eden-original glue; the rules are `eden_client::qol::text_size`'s.

use eden_client::eden_text::{EdenText, resolve};
use eden_client::qol::text_size::{NOT_DRAWN, ThreeSizes, WidgetTextSizes, font_size};
use eden_client::qol::widgets;
use eden_client::ui_strings::Language;
use eden_ui::game::Tree;
use eden_ui::game::line_widget::{DISTANCE_RECT, HEALTH_RECT, LineWidget};
use eden_ui::game::timer_widget::{TIMER_RECT, TimerWidget};

use crate::world_ui::WorldUi;

/// The `hud_qol_text_sizes` page (`small`: `hud_qol_text_small`): the
/// Health and Distance widgets (invented 62 % of 480, 1012 units) and the
/// Timer (an invented 0:12:34.5 run and an Urgoz door line) at GWToolbox's
/// default sizes, or every size at 16 px with the Health header not drawn.
pub(in crate::world_ui::hud) fn shot_widgets(
    tree: &mut Tree,
    small: bool,
) -> (LineWidget, LineWidget, TimerWidget) {
    use eden_client::timers;
    const FRACTION: f32 = 0.62;
    const MAX: u32 = 480;
    const UNITS: f32 = 1012.0;
    let english = Language::ENGLISH;
    let (health_px, distance_px, timer_px) = if small {
        let t = font_size::TEXT;
        ([NOT_DRAWN, t, t], [t; 3], [t; 2])
    } else {
        let d = WidgetTextSizes::default();
        (
            ThreeSizes::DEFAULT.lines(),
            ThreeSizes::DEFAULT.lines(),
            [d.timer, d.timer_extra],
        )
    };
    let mut health = LineWidget::new(HEALTH_RECT, "QolHealth");
    health.set(
        tree,
        &[
            resolve(EdenText::QolHealthHeader, None, english),
            widgets::health_percent(FRACTION),
            widgets::health_points(FRACTION, MAX),
        ],
    );
    health.set_sizes(tree, &health_px);
    // Beside the Health widget, not under it: the defaults stack 100 tall.
    let at = eden_ui::game::Rect {
        x: DISTANCE_RECT.x + 180.0,
        y: HEALTH_RECT.y,
        ..DISTANCE_RECT
    };
    let mut distance = LineWidget::new(at, "QolDistance");
    distance.set(
        tree,
        &[
            resolve(EdenText::QolDistanceHeader, None, english),
            widgets::distance_percent(UNITS),
            widgets::distance_units(UNITS),
        ],
    );
    distance.set_sizes(tree, &distance_px);
    let mut lines = vec![(
        timers::print_time(754_500, timers::DEFAULT_DECIMALS),
        timers::colour::WHITE,
    )];
    lines.extend(
        timers::urgoz(timers::map::URGOZS_WARREN, true, 9_000, english).map(|l| (l.text, l.colour)),
    );
    let mut timer = TimerWidget::new(TIMER_RECT, "TimerWidget");
    timer.set(tree, &lines);
    timer.set_sizes(tree, &timer_px);
    // Where the HUD's placement puts them.
    for body in [
        health.body_frame(),
        distance.body_frame(),
        timer.body_frame(),
    ]
    .into_iter()
    .flatten()
    {
        eden_ui::game::widget_place::place_default(tree, body);
    }
    (health, distance, timer)
}

impl WorldUi {
    /// Every open qol widget at its text sizes.
    pub(super) fn qol_text_sizes(&mut self, tree: &mut Tree) {
        let sizes = WidgetTextSizes::from_prefs(self.options.prefs());
        let qol = &mut self.hud.qol;
        if let Some(w) = qol.health.as_mut() {
            w.set_sizes(tree, &sizes.health.lines());
        }
        if let Some(w) = qol.distance.as_mut() {
            w.set_sizes(tree, &sizes.distance.lines());
        }
        if let Some(w) = qol.corpses.as_mut() {
            w.set_sizes(tree, &[sizes.corpses]);
        }
        if let Some(w) = qol.notepad.window.as_ref() {
            w.set_text_px(tree, sizes.notepad);
        }
    }
}
