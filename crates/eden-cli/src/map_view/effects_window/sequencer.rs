//! The skill sequencer (OURS): the selected skill's composite as one track
//! per role set in the skill, each event a bar from its start for its
//! length (its sequence once played; a projectile's flight), the playhead
//! shared with the transport, a per-track mute (applied by playing again),
//! a click on the time axis seeks, a click on a bar selects that effect in
//! the Effects list.

use eden_client::effect_index::compose::{Composite, SkillShape};
use eden_client::effect_index::{EffectIndex, SkillRole};

use super::Action;
use super::skills_tab::role_short;
use crate::agent_view::viewer_play::transport::{PlayClock, TransportCommand};

/// The window's title.
const TITLE: &str = "Skill sequencer";
/// The tracks' label column, points.
const LABEL_WIDTH: f32 = 150.0;
/// The time area's starting and smallest width, points (it then takes the
/// window's width).
const TIME_WIDTH: f32 = 420.0;
/// The header icon's side, points.
const ICON_SIDE: f32 = 32.0;
/// A track's height, points.
const TRACK_HEIGHT: f32 = 20.0;
/// The width an event of unknown length is drawn, seconds.
const UNKNOWN_LENGTH: f32 = 0.15;
/// The time axis' tick spacing, seconds.
const TICK: f32 = 0.5;
/// The most tick intervals the axis draws: past `MAX_TICKS · TICK` seconds
/// (a play that runs on), the spacing widens instead.
const MAX_TICKS: f32 = 20.0;

/// The tick spacing for a `span`-second axis: [`TICK`], or wider so that at
/// most [`MAX_TICKS`] intervals are drawn.
fn tick_step(span: f32) -> f32 {
    (span / MAX_TICKS).max(TICK)
}

/// What the sequencer shows of one skill.
pub(super) struct Sequence<'a> {
    /// The index (names).
    pub(super) index: &'a EffectIndex,
    /// The skill.
    pub(super) id: u32,
    /// Its icon, once decoded.
    pub(super) icon: Option<egui::TextureId>,
    /// Its shape (which roles it has).
    pub(super) shape: SkillShape,
    /// Its composite with the mutes.
    pub(super) composite: &'a Composite,
    /// Each event's length once played (the composite's order; empty when
    /// not played).
    pub(super) lengths: &'a [Option<f32>],
    /// The play's clock.
    pub(super) clock: Option<PlayClock>,
}

/// The seconds the time axis spans.
pub(super) fn span(seq: &Sequence<'_>) -> f32 {
    let end = seq
        .composite
        .events
        .iter()
        .enumerate()
        .map(|(i, e)| e.start + length_of(seq.lengths, i).unwrap_or(UNKNOWN_LENGTH))
        .fold(0.0, f32::max);
    let elapsed = seq.clock.map_or(0.0, |c| c.elapsed);
    (end + 0.25).max(elapsed).max(1.0)
}

fn length_of(lengths: &[Option<f32>], i: usize) -> Option<f32> {
    lengths
        .get(i)
        .copied()
        .flatten()
        .filter(|l| l.is_finite() && *l > 0.0)
}

/// Draws the window; `muted` is the window's mute set.
pub(super) fn show(
    ctx: &egui::Context,
    open: &mut bool,
    seq: &Sequence<'_>,
    muted: &mut Vec<SkillRole>,
    actions: &mut Vec<Action>,
) {
    egui::Window::new(TITLE)
        .open(open)
        .default_width(LABEL_WIDTH + TIME_WIDTH + 30.0)
        .resizable(true)
        .show(ctx, |ui| contents(ui, seq, muted, actions));
}

#[allow(
    clippy::too_many_lines,
    clippy::indexing_slicing,
    reason = "role indexes its table"
)]
fn contents(
    ui: &mut egui::Ui,
    seq: &Sequence<'_>,
    muted: &mut Vec<SkillRole>,
    actions: &mut Vec<Action>,
) {
    let c = seq.composite;
    let name = seq.index.skill_name(seq.id).unwrap_or("(unnamed)");
    ui.horizontal(|ui| {
        if let Some(icon) = seq.icon {
            ui.add(egui::Image::new((icon, egui::vec2(ICON_SIDE, ICON_SIDE))));
        }
        ui.strong(format!("{name}  s{}", seq.id));
    });
    let time_width = (ui.available_width() - LABEL_WIDTH - 8.0).max(TIME_WIDTH);
    let flight = if c.flight > 0.0 {
        format!(", flight {:.2} s", c.flight)
    } else {
        String::new()
    };
    ui.small(format!(
        "activation {:.2} s{flight}, hit {:.2} s; target {}",
        c.execute,
        c.impact,
        if c.target {
            format!("at {:.0}", c.distance)
        } else {
            "none".to_owned()
        }
    ));
    let span = span(seq);
    let x_of = |rect: egui::Rect, t: f32| rect.left() + rect.width() * (t / span).clamp(0.0, 1.0);
    // The time axis: ticks, labels; a click seeks.
    ui.horizontal(|ui| {
        ui.add_space(LABEL_WIDTH);
        let (rect, response) =
            ui.allocate_exact_size(egui::vec2(time_width, TRACK_HEIGHT), egui::Sense::click());
        let painter = ui.painter_at(rect);
        let stroke = ui.visuals().widgets.noninteractive.fg_stroke;
        let tick = tick_step(span);
        let mut t = 0.0;
        while t <= span + 1e-3 {
            let x = x_of(rect, t);
            painter.line_segment(
                [
                    egui::pos2(x, rect.bottom() - 5.0),
                    egui::pos2(x, rect.bottom()),
                ],
                stroke,
            );
            painter.text(
                egui::pos2(x + 2.0, rect.top()),
                egui::Align2::LEFT_TOP,
                format!("{t:.1}"),
                egui::FontId::monospace(10.0),
                stroke.color,
            );
            t += tick;
        }
        if let Some(at) = response
            .interact_pointer_pos()
            .filter(|_| response.clicked())
        {
            let t = (at.x - rect.left()) / rect.width() * span;
            actions.push(Action::Clock(TransportCommand::Seek(t.max(0.0))));
        }
        response.on_hover_text("click: play again from the start up to here");
    });
    let mut replay = false;
    let mut playhead = Vec::new();
    for role in SkillRole::ALL
        .into_iter()
        .filter(|&r| seq.shape.effects[r as usize] != 0)
    {
        ui.horizontal(|ui| {
            let mut on = !muted.contains(&role);
            let label = format!("{} {}", role_short(role), role.as_str());
            if ui
                .add_sized(
                    [LABEL_WIDTH - 8.0, TRACK_HEIGHT],
                    egui::Checkbox::new(&mut on, label),
                )
                .on_hover_text("off: this role is left out (plays again)")
                .changed()
            {
                if on {
                    muted.retain(|&m| m != role);
                } else {
                    muted.push(role);
                }
                replay = true;
            }
            let (rect, _) =
                ui.allocate_exact_size(egui::vec2(time_width, TRACK_HEIGHT), egui::Sense::hover());
            playhead.push(rect);
            let painter = ui.painter_at(rect);
            painter.rect_filled(rect, 2.0, ui.visuals().extreme_bg_color);
            for (i, e) in c.events.iter().enumerate().filter(|(_, e)| e.role == role) {
                let length = length_of(seq.lengths, i);
                let x0 = x_of(rect, e.start);
                let x1 = x_of(rect, e.start + length.unwrap_or(UNKNOWN_LENGTH)).max(x0 + 3.0);
                let rows = rect.top() + 3.0..=rect.bottom() - 3.0;
                let bar = egui::Rect::from_x_y_ranges(x0..=x1, rows);
                let fill = if length.is_some() {
                    ui.visuals().selection.bg_fill
                } else {
                    ui.visuals().widgets.inactive.bg_fill
                };
                painter.rect_filled(bar, 3.0, fill);
                painter.text(
                    egui::pos2(x0 + 3.0, rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    format!("{} 0x{:X}", e.effect, e.effect),
                    egui::FontId::monospace(10.0),
                    ui.visuals().strong_text_color(),
                );
                let id = ui.scope_id().with(("seq-bar", i));
                let hit = ui.interact(bar, id, egui::Sense::click());
                let hover = match length {
                    Some(l) => format!("starts {:.2} s, {l:.2} s long; click: inspect", e.start),
                    None => format!(
                        "starts {:.2} s (length once played); click: inspect",
                        e.start
                    ),
                };
                if hit.on_hover_text(hover).clicked() {
                    actions.push(Action::SelectEffect(e.effect));
                }
            }
        });
    }
    // The playhead over every track.
    if let (Some(clock), Some(first), Some(last)) = (seq.clock, playhead.first(), playhead.last()) {
        let x = x_of(*first, clock.elapsed);
        ui.painter().line_segment(
            [egui::pos2(x, first.top()), egui::pos2(x, last.bottom())],
            egui::Stroke::new(2.0, egui::Color32::from_rgb(255, 200, 80)),
        );
    }
    if replay {
        actions.push(Action::PlaySkill(seq.id));
    }
}

#[cfg(test)]
mod tick_tests {
    use super::{MAX_TICKS, TICK, tick_step};

    /// A short axis keeps its half-second ticks; a long one (a play that
    /// runs on for minutes) draws at most `MAX_TICKS` intervals, so the
    /// shapes per frame stop growing with the clock. **Fails if** the
    /// spacing stays fixed.
    #[test]
    fn the_time_axis_draws_a_bounded_number_of_ticks() {
        assert_eq!(tick_step(3.0).to_bits(), TICK.to_bits());
        for span in [10.0_f32, 600.0, 36_000.0] {
            let intervals = span / tick_step(span);
            assert!(intervals <= MAX_TICKS + 1e-3, "{span}: {intervals}");
        }
    }
}
