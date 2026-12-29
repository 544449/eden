//! The Effects window's authoring view (OURS): for the effect playing, per
//! cloud its colour over life (a gradient bar), its size over life (a
//! sparkline), its texture swatch and solo / mute; per emitter a mute and
//! the bands it emitted in on the play's clock, with the playhead.
//!
//! Solo and mute hold emitters off on the stage at once (live particles
//! run out). **Edit** opens a cloud's live sliders: life, size, spawn rate
//! and spread (multipliers) and drag, on an in-memory copy of the cloud's
//! values (nothing is written to the file); Reset puts the authored values
//! back. All of it resets when another effect file plays.

use std::collections::BTreeMap;

use eden_client::agent_model::clouds::CloudEdit;

use crate::agent_view::viewer_play::authoring::{AuthoringFrame, CloudView, MAX_EMITTERS};
use crate::agent_view::viewer_play::transport::PlayClock;

use super::Action;

/// A curve's width and height, points.
const CURVE: egui::Vec2 = egui::vec2(120.0, 18.0);
/// A band bar's width and height, points.
const BAND: egui::Vec2 = egui::vec2(150.0, 8.0);
/// The swatch's side, points.
const SWATCH_SIDE: f32 = 36.0;
/// The sparkline's and the bands' colour (OURS).
const INK: egui::Color32 = egui::Color32::from_rgb(120, 200, 255);

/// The swatches' texture handles, by texture file.
#[derive(Default)]
pub(super) struct Swatches(BTreeMap<u32, egui::TextureHandle>);

impl std::fmt::Debug for Swatches {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Swatches({})", self.0.len())
    }
}

/// A multiplier slider's range (OURS).
const SCALE_RANGE: std::ops::RangeInclusive<f32> = 0.1..=5.0;
/// The drag slider's range (OURS).
const DRAG_RANGE: std::ops::RangeInclusive<f32> = 0.0..=10.0;

/// The window's solo / mute and live edits.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct MuteState {
    /// The live edits, by the view's cloud (never "no change").
    pub(super) edits: BTreeMap<usize, CloudEdit>,
    /// The edits last sent.
    sent_edits: BTreeMap<usize, CloudEdit>,
    /// The cloud whose sliders are open.
    pub(super) editing: Option<usize>,
    /// The file they apply to.
    file: Option<u32>,
    /// The cloud played alone, by its place in the view.
    pub(super) solo: Option<usize>,
    /// Emitters held off, a bit per flat emitter.
    pub(super) muted: u64,
    /// The bits last sent.
    sent: u64,
}

/// Emitters `first..first + count` as bits.
pub(super) fn bits(first: usize, count: usize) -> u64 {
    (first..first.saturating_add(count).min(MAX_EMITTERS)).fold(0, |b, k| b | (1_u64 << k))
}

impl MuteState {
    /// The bits held off: the mutes, and with a solo every emitter outside
    /// that cloud.
    pub(super) fn effective(&self, clouds: &[CloudView]) -> u64 {
        let solo = self.solo.and_then(|s| clouds.get(s)).map_or(0, |c| {
            let all = clouds.iter().fold(0, |b, c| b | bits(c.first, c.emitters));
            all & !bits(c.first, c.emitters)
        });
        self.muted | solo
    }

    /// Empty, for `file`.
    pub(super) fn for_file(file: Option<u32>) -> Self {
        Self {
            file,
            ..Self::default()
        }
    }

    /// Resets on a new file (the bits sent are kept, to let go of them).
    pub(super) fn sync_file(&mut self, frame: &AuthoringFrame) {
        let file = frame.view.as_ref().and_then(|v| v.file);
        if file != self.file {
            *self = Self {
                sent: self.sent,
                ..Self::for_file(file)
            };
        }
    }

    /// Resets on a new file; the bits to send when they changed.
    pub(super) fn frame(&mut self, frame: &AuthoringFrame) -> Option<u64> {
        self.sync_file(frame);
        let clouds = frame.view.as_ref().map_or(&[][..], |v| &v.clouds[..]);
        let now = self.effective(clouds);
        (now != self.sent).then(|| {
            self.sent = now;
            now
        })
    }

    /// Sets cloud `cloud`'s edit (no change: removed).
    pub(super) fn set_edit(&mut self, cloud: usize, edit: CloudEdit) {
        if edit.is_none() {
            self.edits.remove(&cloud);
        } else {
            self.edits.insert(cloud, edit);
        }
    }

    /// The edits to send: each cloud whose edit changed since the last.
    pub(super) fn edit_changes(&mut self) -> Vec<(usize, Option<CloudEdit>)> {
        let keys: std::collections::BTreeSet<usize> = self
            .edits
            .keys()
            .chain(self.sent_edits.keys())
            .copied()
            .collect();
        let changes = keys
            .into_iter()
            .filter(|k| self.edits.get(k) != self.sent_edits.get(k))
            .map(|k| (k, self.edits.get(&k).copied()))
            .collect();
        self.sent_edits.clone_from(&self.edits);
        changes
    }
}

/// One multiplier slider; whether it moved.
fn scale_slider(ui: &mut egui::Ui, value: &mut f32, name: &str, shows: String) -> bool {
    ui.horizontal(|ui| {
        let moved = ui
            .add(
                egui::Slider::new(value, SCALE_RANGE)
                    .logarithmic(true)
                    .text(name),
            )
            .changed();
        ui.weak(shows);
        moved
    })
    .inner
}

/// Cloud `cloud`'s sliders on `edit`; whether any moved or reset.
fn edit_sliders(ui: &mut egui::Ui, cloud: &CloudView, edit: &mut CloudEdit) -> bool {
    let mut moved = false;
    let (lo, hi) = cloud.life;
    let life = format!("{:.2}-{:.2} s", lo * edit.life, hi * edit.life);
    moved |= scale_slider(ui, &mut edit.life, "x life", life);
    let size = cloud
        .curves
        .sizes
        .iter()
        .fold(0.0_f32, |m, s| m.max(s.abs()))
        * edit.size;
    moved |= scale_slider(ui, &mut edit.size, "x size", format!("up to {size:.0}"));
    let (rate, spread) = cloud
        .emitter
        .map_or((String::new(), String::new()), |(r, (a, b))| {
            let s = edit.spread;
            (
                format!("{:.0}/s", r * edit.rate),
                format!("{:.0}-{:.0}", a * s, b * s),
            )
        });
    moved |= scale_slider(ui, &mut edit.rate, "x rate", rate);
    moved |= scale_slider(ui, &mut edit.spread, "x spread", spread);
    ui.horizontal(|ui| {
        let mut own = edit.drag.is_some();
        if ui.checkbox(&mut own, "drag").changed() {
            edit.drag = own.then_some(cloud.drag);
            moved = true;
        }
        if let Some(drag) = edit.drag.as_mut() {
            moved |= ui.add(egui::Slider::new(drag, DRAG_RANGE)).changed();
        } else {
            ui.weak(format!("{:.2} (authored)", cloud.drag));
        }
    });
    if ui
        .button("Reset")
        .on_hover_text("this cloud as authored")
        .clicked()
    {
        *edit = CloudEdit::NONE;
        moved = true;
    }
    moved
}

/// The gradient bar of `colours`.
fn gradient(ui: &mut egui::Ui, colours: &[[u8; 4]]) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(CURVE.x, 10.0), egui::Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, egui::Color32::from_gray(40));
    #[expect(clippy::cast_precision_loss, reason = "a few dozen samples")]
    let w = rect.width() / colours.len().max(1) as f32;
    for (k, &[r, g, b, a]) in colours.iter().enumerate() {
        #[expect(clippy::cast_precision_loss, reason = "a few dozen samples")]
        let x = rect.left() + w * k as f32;
        let cell = egui::Rect::from_min_size(egui::pos2(x, rect.top()), egui::vec2(w + 0.5, 10.0));
        painter.rect_filled(cell, 0.0, egui::Color32::from_rgba_unmultiplied(r, g, b, a));
    }
}

/// The sparkline of `sizes`, scaled to its largest.
fn sparkline(ui: &mut egui::Ui, sizes: &[f32]) {
    let (rect, _) = ui.allocate_exact_size(CURVE, egui::Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, egui::Color32::from_gray(30));
    let top = sizes.iter().fold(0.0_f32, |m, &s| m.max(s.abs()));
    if top <= 0.0 || sizes.len() < 2 {
        return;
    }
    #[expect(clippy::cast_precision_loss, reason = "a few dozen samples")]
    let step = rect.width() / sizes.len().saturating_sub(1) as f32;
    #[expect(clippy::cast_precision_loss, reason = "a few dozen samples")]
    let points: Vec<egui::Pos2> = sizes
        .iter()
        .enumerate()
        .map(|(k, s)| {
            let y = rect.bottom() - 1.0 - (rect.height() - 2.0) * s.abs() / top;
            egui::pos2(rect.left() + step * k as f32, y)
        })
        .collect();
    painter.add(egui::Shape::line(points, egui::Stroke::new(1.5, INK)));
}

/// One emitter's bands over `length` seconds, the playhead at `at`.
fn band_bar(ui: &mut egui::Ui, spans: &[(f32, f32)], length: f32, at: Option<f32>) {
    let (rect, _) = ui.allocate_exact_size(BAND, egui::Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, egui::Color32::from_gray(35));
    let length = length.max(0.1);
    let x = |t: f32| rect.left() + rect.width() * (t / length).clamp(0.0, 1.0);
    for &(from, to) in spans {
        let span = egui::Rect::from_x_y_ranges(x(from)..=x(to).max(x(from) + 1.5), rect.y_range());
        painter.rect_filled(span, 0.0, INK);
    }
    if let Some(at) = at {
        let x = x(at);
        painter.vline(
            x,
            rect.y_range(),
            egui::Stroke::new(1.0, egui::Color32::WHITE),
        );
    }
}

/// Draws the authoring view; `swatches` keeps the texture handles by file.
#[allow(clippy::too_many_lines, reason = "one authoring view, top to bottom")]
pub(super) fn show(
    ui: &mut egui::Ui,
    frame: &AuthoringFrame,
    clock: Option<PlayClock>,
    (mute, swatches): (&mut MuteState, &mut Swatches),
    actions: &mut Vec<Action>,
) {
    let Some(view) = frame.view.as_ref() else {
        ui.weak("play an effect to see its curves, texture and emitters");
        return;
    };
    mute.sync_file(frame);
    let file = view.file.map_or_else(|| "-".to_owned(), |f| f.to_string());
    let (clouds, emitters) = (view.clouds.len(), view.emitters());
    ui.weak(format!(
        "playing file {file}: {clouds} clouds, {emitters} emitters"
    ));
    let length = clock.map_or(1.0, |c| c.length);
    let at = clock.map(|c| c.elapsed);
    for (i, cloud) in view.clouds.iter().enumerate() {
        ui.horizontal(|ui| {
            ui.label(format!("cloud {}.{}", cloud.ghost, cloud.cloud));
            let solo = mute.solo == Some(i);
            if ui
                .selectable_label(solo, "S")
                .on_hover_text("play this cloud alone")
                .clicked()
            {
                mute.solo = (!solo).then_some(i);
            }
            let own = bits(cloud.first, cloud.emitters);
            let muted = own != 0 && mute.muted & own == own;
            if ui
                .selectable_label(muted, "M")
                .on_hover_text("hold this cloud off")
                .clicked()
            {
                mute.muted = if muted {
                    mute.muted & !own
                } else {
                    mute.muted | own
                };
            }
            let editing = mute.editing == Some(i);
            let edited = mute.edits.contains_key(&i);
            let text = if edited { "edit *" } else { "edit" };
            let toggle = ui.selectable_label(editing, text);
            if toggle.on_hover_text("live sliders (not saved)").clicked() {
                mute.editing = (!editing).then_some(i);
            }
            ui.weak(format!("life {:.2} s", cloud.curves.life));
        });
        if mute.editing == Some(i) {
            let mut edit = mute.edits.get(&i).copied().unwrap_or(CloudEdit::NONE);
            if edit_sliders(ui, cloud, &mut edit) {
                mute.set_edit(i, edit);
            }
        }
        ui.horizontal(|ui| {
            if let (Some(texture), Some(swatch)) = (cloud.texture, cloud.swatch.as_ref()) {
                let handle = swatches.0.entry(texture).or_insert_with(|| {
                    let image = egui::ColorImage::from_rgba_unmultiplied(swatch.size, &swatch.rgba);
                    ui.ctx().load_texture(
                        format!("effects-swatch-{texture}"),
                        image,
                        egui::TextureOptions::LINEAR,
                    )
                });
                ui.image((handle.id(), egui::vec2(SWATCH_SIDE, SWATCH_SIDE)))
                    .on_hover_text(format!("texture file {texture}"));
            } else {
                ui.allocate_exact_size(egui::vec2(SWATCH_SIDE, SWATCH_SIDE), egui::Sense::hover());
            }
            ui.vertical(|ui| {
                gradient(ui, &cloud.curves.colours);
                sparkline(ui, &cloud.curves.sizes);
            });
        });
        for e in 0..cloud.emitters {
            let k = cloud.first.saturating_add(e);
            ui.horizontal(|ui| {
                ui.add_space(12.0);
                let bit = if k < MAX_EMITTERS { 1_u64 << k } else { 0 };
                let mut off = mute.muted & bit != 0;
                let text = format!("emitter {e}");
                if ui
                    .add_enabled(bit != 0, egui::Checkbox::new(&mut off, text))
                    .changed()
                {
                    mute.muted = if off {
                        mute.muted | bit
                    } else {
                        mute.muted & !bit
                    };
                }
                let spans = frame.spans.get(k).map_or(&[][..], Vec::as_slice);
                band_bar(ui, spans, length, at);
            });
        }
    }
    if !mute.edits.is_empty()
        && ui
            .button("Reset all")
            .on_hover_text("every cloud as authored")
            .clicked()
    {
        mute.edits.clear();
    }
    if let Some(bits) = mute.frame(frame) {
        actions.push(Action::Mute(bits));
    }
    actions.extend(
        mute.edit_changes()
            .into_iter()
            .map(|(i, e)| Action::Edit(i, e)),
    );
}
