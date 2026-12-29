//! The Effects window's transport row (restart, pause, step, speed, the
//! scrub bar and the time readout) and its camera presets around the dummy.
//! OURS: the client has no effect viewer.
//!
//! The camera row also has **frame** (the camera fits the play's live
//! particles and the dummies, keeping its turn and tilt) and the stage's
//! look: attach-point markers and floor discs.
//!
//! The scrub bar seeks when let go (a seek is a restart and a fast-forward,
//! `agent_view::viewer_play::transport`), not on every drag step.

use eden_render::controls::{ControlError, Orbit, OrbitBasis};

use super::Action;
use crate::agent_view::viewer_play::AttachPoint;
use crate::agent_view::viewer_play::stage::{StageLook, StageStats};
use crate::agent_view::viewer_play::transport::{PlayClock, SPEEDS, TransportCommand};

/// The frame camera's distance per unit of the box's half diagonal (OURS).
const FRAME_FIT: f32 = 2.6;
/// The frame camera's nearest distance (OURS).
const FRAME_MIN: f32 = 150.0;

/// The camera that fits `bounds`, at `yaw` and `pitch`.
#[allow(clippy::indexing_slicing, reason = "fixed [_; 3] arrays")]
pub(super) fn frame_orbit(
    basis: OrbitBasis,
    (yaw, pitch): (f32, f32),
    (lo, hi): ([f32; 3], [f32; 3]),
) -> Result<Orbit, ControlError> {
    let focus = [0, 1, 2].map(|i| lo[i].midpoint(hi[i]));
    let half = [0, 1, 2].map(|i| (hi[i] - lo[i]) * 0.5);
    let radius = half.iter().map(|h| h * h).sum::<f32>().sqrt();
    Orbit::new(
        basis,
        focus,
        yaw,
        pitch,
        (radius * FRAME_FIT).max(FRAME_MIN),
    )
}

/// With two dummies, the camera's distance per unit between them (OURS).
const TWO_DUMMIES: f32 = 1.3;
/// The scrub bar's width, points.
const SCRUB_WIDTH: f32 = 170.0;

/// A camera pose around the dummy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CameraPreset {
    /// In front of it, a little above.
    Front,
    /// At its left side.
    Side,
    /// From high above.
    Top,
    /// Close in front.
    Close,
}

impl CameraPreset {
    /// Every preset, in the row's order.
    pub(super) const ALL: [Self; 4] = [Self::Front, Self::Side, Self::Top, Self::Close];

    /// The button's text.
    pub(super) const fn as_str(self) -> &'static str {
        match self {
            Self::Front => "front",
            Self::Side => "side",
            Self::Top => "top",
            Self::Close => "close",
        }
    }

    /// The eye's ground direction from the dummy facing `facing`, the pitch
    /// (radians, up is positive) and the distance (world units). OURS.
    const fn pose(self, facing: [f32; 2]) -> ([f32; 2], f32, f32) {
        let [fx, fy] = facing;
        match self {
            Self::Front => ([fx, fy], 0.25, 360.0),
            Self::Side => ([-fy, fx], 0.25, 360.0),
            Self::Top => ([fx, fy], 1.3, 560.0),
            Self::Close => ([fx, fy], 0.12, 170.0),
        }
    }

    /// The orbit on the dummy standing at `foot` facing `facing`: its body
    /// point in the middle, or with a `target` dummy the midpoint of the two,
    /// far enough out to hold both.
    #[allow(clippy::indexing_slicing, reason = "fixed [_; 3] arrays")]
    pub(super) fn orbit(
        self,
        basis: OrbitBasis,
        foot: [f32; 3],
        facing: [f32; 2],
        target: Option<[f32; 3]>,
    ) -> Result<Orbit, ControlError> {
        let ([dx, dy], pitch, near) = self.pose(facing);
        let zero = basis.azimuth_zero();
        let quarter = basis.azimuth_quarter();
        let yaw = (dx * quarter[0] + dy * quarter[1]).atan2(dx * zero[0] + dy * zero[1]);
        let body = AttachPoint::Body.at(foot, facing);
        let (focus, distance) = match target {
            Some(t) => {
                let other = AttachPoint::Body.at(t, facing);
                let mid = [0, 1, 2].map(|i| body[i].midpoint(other[i]));
                let apart = ((t[0] - foot[0]).powi(2) + (t[1] - foot[1]).powi(2)).sqrt();
                (mid, near.max(apart * TWO_DUMMIES))
            }
            None => (body, near),
        };
        Orbit::new(basis, focus, yaw, pitch, distance)
    }
}

/// The scrub bar's span, seconds: the length, else what has run (at least
/// a second).
pub(super) fn span(clock: &PlayClock) -> f32 {
    clock.length.max(clock.elapsed).max(1.0)
}

/// Draws the transport row and the camera row; `scrub`: the bar's value
/// while dragged.
#[allow(clippy::float_cmp, reason = "speeds are exact presets")]
pub(super) fn show(
    ui: &mut egui::Ui,
    (clock, stats): (Option<PlayClock>, StageStats),
    (dummy, look): (bool, &mut StageLook),
    scrub: &mut Option<f32>,
    actions: &mut Vec<Action>,
) {
    let shown = clock.unwrap_or(PlayClock {
        speed: 1.0,
        ..PlayClock::default()
    });
    let live = clock.is_some();
    ui.horizontal(|ui| {
        ui.add_enabled_ui(live, |ui| {
            let mut tell = |command| actions.push(Action::Clock(command));
            if ui.button("|<").on_hover_text("restart").clicked() {
                tell(TransportCommand::Seek(0.0));
            }
            let (text, hover) = if shown.paused {
                ("run", "run on")
            } else {
                ("pause", "hold here")
            };
            if ui.button(text).on_hover_text(hover).clicked() {
                tell(TransportCommand::Pause(!shown.paused));
            }
            if ui
                .button(">|")
                .on_hover_text("one frame (1/30 s), held")
                .clicked()
            {
                tell(TransportCommand::Step);
            }
            egui::ComboBox::from_id_salt("effects-speed")
                .width(52.0)
                .selected_text(format!("{}x", shown.speed))
                .show_ui(ui, |ui| {
                    for speed in SPEEDS {
                        let label = format!("{speed}x");
                        if ui.selectable_label(shown.speed == speed, label).clicked() {
                            tell(TransportCommand::Speed(speed));
                        }
                    }
                })
                .response
                .on_hover_text("speed");
            let mut at = scrub.unwrap_or(shown.elapsed);
            ui.spacing_mut().slider_width = SCRUB_WIDTH;
            let bar = ui
                .add(egui::Slider::new(&mut at, 0.0..=span(&shown)).show_value(false))
                .on_hover_text("drag and let go: play again from the start up to there");
            if bar.dragged() {
                *scrub = Some(at);
            }
            if bar.drag_stopped() || (bar.changed() && !bar.dragged()) {
                *scrub = None;
                tell(TransportCommand::Seek(at));
            }
        });
        if live {
            ui.monospace(format!(
                "{}, {} particles",
                shown.readout(),
                stats.particles
            ));
        } else {
            ui.weak("nothing playing");
        }
    });
    ui.horizontal(|ui| {
        ui.label("camera");
        ui.add_enabled_ui(dummy, |ui| {
            for preset in CameraPreset::ALL {
                if ui
                    .small_button(preset.as_str())
                    .on_hover_text("look at the dummy from here")
                    .clicked()
                {
                    actions.push(Action::Camera(preset));
                }
            }
            if ui
                .small_button("frame")
                .on_hover_text("fit the play's particles and the dummies")
                .clicked()
            {
                actions.push(Action::Frame);
            }
            ui.separator();
            let before = *look;
            ui.checkbox(&mut look.markers, "points")
                .on_hover_text("markers at the attach points: ground, body, overhead, launch");
            ui.checkbox(&mut look.floor, "floor")
                .on_hover_text("a dark disc under each dummy");
            ui.checkbox(&mut look.ab, "A/B").on_hover_text(
                "the original (A) and, to its left, the live-edited copy (B), on one clock",
            );
            if *look != before {
                actions.push(Action::Look(*look));
            }
        });
    });
}
