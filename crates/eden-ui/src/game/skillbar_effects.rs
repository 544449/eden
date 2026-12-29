//! GWToolbox's skill bar effect monitor
//! (`SkillbarWidget::DrawEffect`, `Update`, `origin/dev` `e5189c58c`):
//! beside each skill of the player's bar, a box per running
//! effect of that skill — background, the time-left share as a bar, a
//! 1-px border and the time left centred. **OURS** (a GWToolbox widget, off
//! by default); it draws only while the skill bar widget is shown
//! (`EdenSkillRecharge`, GWToolbox's `visible`).
//!
//! | Here | GWToolbox |
//! |---|---|
//! | [`Layout::of`] | `GetSkillbarPos`: Row when slots 0 and 7 share a top, Column when they share a left, Rows when 0 and 3 share a top, else Columns |
//! | [`boxes`] | `DrawEffect`: the base by layout, `effect_monitor_offset` and `effects_symmetric`, each box `max(font_effects, effect_monitor_size)` deep, stacked by `effects_flip_order` |
//! | [`EffectBox`] | `Update`'s `Effect`: `progress` = left / duration (1 with none), the time left |
//! | [`EffectMonitorPrefs`] | `Settings`' effect monitor rows (`SkillbarWidget.h`) |
//! | the draw | `AddRectFilled(background)`, the progress fill (`effect_progress_bar_color` ? `UptimeToColor` : `color_effect_progress`), `AddRect(color_effect_border)`, the text (`skill_cooldown_to_string`, `effect_text_color` ? `FullAlpha(UptimeToColor)` : `color_text_effects`) |
//!
//! GWToolbox's sizes are screen pixels; here they are device pixels turned
//! into frame units by the UI scale. `display_multiple_effects` (Shadow Form's
//! stacked Assassin enchantments) shows one box per skill: Eden's effect list
//! keeps one timer per skill (`eden_client::effects::EffectIcon`).
//! `effects_flip_direction` has no settings row in GWToolbox (always off) and
//! is not included.
//!
//! Source: transcribed from GWToolbox++ `SkillbarWidget.{h,cpp}`
//! (`origin/dev`).

use eden_client::options::{EdenPref, OptionsPrefs, PrefId, TimerPrefs};
use eden_client::qol::colour::rgba;

use super::skillbar::layout::SLOTS;
use super::widgets::countdown::{self, Format, SkillText, StepCache};
use super::{Control, DrawList, FrameId, FrameSpec, FrameView, Rect, Resources, Tree, Unit, skin};

use eden_client::skillbar_effects::OFFSET_BIAS;

/// The effect monitor's settings, read live.
#[derive(Clone, Copy, Debug, PartialEq)]
#[allow(clippy::struct_excessive_bools, reason = "independent settings")]
pub struct EffectMonitorPrefs {
    /// `visible && display_effect_monitor`.
    pub shown: bool,
    /// `effect_monitor_size`, px.
    pub size_px: f32,
    /// `effect_monitor_offset`, px, signed.
    pub offset_px: f32,
    /// `effects_symmetric`.
    pub symmetric: bool,
    /// `display_multiple_effects`.
    pub multiple: bool,
    /// `effects_flip_order`.
    pub flip_order: bool,
    /// `effect_text_color`.
    pub text_by_uptime: bool,
    /// `effect_progress_bar_color`.
    pub bar_by_uptime: bool,
    /// `font_effects`, px.
    pub text_px: u32,
    /// `color_text_effects`, `color_effect_background`,
    /// `color_effect_progress`, `color_effect_border`, RGBA.
    pub colours: [[u8; 4]; 4],
}

impl EffectMonitorPrefs {
    /// From the Options.
    #[must_use]
    pub fn from_prefs(prefs: &OptionsPrefs) -> Self {
        let get = |p| prefs.get(PrefId::Eden(p));
        let on = |p| get(p) != 0;
        #[allow(clippy::cast_precision_loss, reason = "at most 400")]
        let px = |p| get(p) as f32;
        Self {
            shown: on(EdenPref::SkillRecharge) && on(EdenPref::SkillEffectMonitor),
            size_px: px(EdenPref::SkillEffectSize),
            #[allow(clippy::cast_precision_loss, reason = "at most 400")]
            offset_px: px(EdenPref::SkillEffectOffset) - OFFSET_BIAS as f32,
            symmetric: on(EdenPref::SkillEffectSymmetric),
            multiple: on(EdenPref::SkillEffectMultiple),
            flip_order: on(EdenPref::SkillEffectFlipOrder),
            text_by_uptime: on(EdenPref::SkillEffectTextColour),
            bar_by_uptime: on(EdenPref::SkillEffectBarColour),
            text_px: get(EdenPref::SkillEffectTextSize),
            colours: [
                EdenPref::SkillEffectColourText,
                EdenPref::SkillEffectColourBackground,
                EdenPref::SkillEffectColourProgress,
                EdenPref::SkillEffectColourBorder,
            ]
            .map(|p| rgba(get(p))),
        }
    }
}

/// `GetSkillbarPos`'s layout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    /// One row.
    Row,
    /// Two rows of four.
    Rows,
    /// One column.
    Column,
    /// Columns of two.
    Columns,
}

impl Layout {
    /// The layout of the slots' rects (by hotkey).
    #[must_use]
    #[allow(
        clippy::float_cmp,
        reason = "GWToolbox compares the frames' integer edges"
    )]
    pub fn of(slots: &[Rect; SLOTS]) -> Self {
        let [s0, _, _, s3, _, _, _, s7] = slots;
        if s0.y == s7.y {
            Self::Row
        } else if s0.x == s7.x {
            Self::Column
        } else if s0.y == s3.y {
            Self::Rows
        } else {
            Self::Columns
        }
    }

    const fn vertical(self) -> bool {
        matches!(self, Self::Column | Self::Columns)
    }
}

/// `Update`'s `Effect`: one running effect of a bar skill.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EffectBox {
    /// Time left over its duration, 0..=1 (1 without a duration).
    pub progress: f32,
    /// Time left, ms.
    pub remaining_ms: u32,
}

/// `DrawEffect`'s boxes for skill `idx` (slot `slot`) with `n` effects, in
/// the effects' order; `unit` is frame units per pixel.
#[must_use]
#[allow(
    clippy::cast_precision_loss,
    clippy::many_single_char_names,
    reason = "a handful of effects; GWToolbox's x / y / w / h"
)]
pub fn boxes(
    layout: Layout,
    idx: usize,
    slot: Rect,
    n: usize,
    p: &EffectMonitorPrefs,
    unit: Unit,
) -> Vec<Rect> {
    let depth = (p.text_px as f32).max(p.size_px) * unit;
    let offset = p.offset_px * unit;
    let first_half = match layout {
        Layout::Rows => idx < 4,
        Layout::Columns => idx.is_multiple_of(2),
        Layout::Row | Layout::Column => false,
    };
    let [mut x, mut y] = [slot.x, slot.y];
    match layout {
        Layout::Row => y += offset,
        Layout::Rows if p.symmetric && first_half => y += slot.h - depth + offset,
        Layout::Rows => y -= offset,
        Layout::Column => x += offset,
        Layout::Columns if p.symmetric && first_half => x += slot.w - depth + offset,
        Layout::Columns => x -= offset,
    }
    let [w, h] = if layout.vertical() {
        [depth, slot.h]
    } else {
        [slot.w, depth]
    };
    // `shift_offset` (`effects_flip_direction` is always off here).
    let shift = p.symmetric && first_half;
    let flip = p.flip_order != (p.symmetric && !first_half);
    let last_i = n.saturating_sub(1);
    let last = last_i as f32;
    (0..n)
        .map(|i| {
            let index = (if flip { i } else { last_i.saturating_sub(i) }) as f32;
            let back = if shift { last } else { 0.0 };
            if layout.vertical() {
                Rect::new(x + w * (index - back), y, w, h)
            } else {
                Rect::new(x, y + h * (index - back), w, h)
            }
        })
        .collect()
}

/// One skill's boxes as set by the host.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SlotEffects {
    /// The slot's absolute rect.
    pub slot: Rect,
    /// Its effects, longest first.
    pub effects: Vec<EffectBox>,
}

/// The monitor's input for a frame.
#[derive(Clone, Debug, PartialEq)]
pub struct EffectMonitorView {
    /// The slots, by hotkey.
    pub slots: [SlotEffects; SLOTS],
    /// The settings.
    pub prefs: EffectMonitorPrefs,
    /// The bar's thresholds, colours and countdown rules.
    pub timers: TimerPrefs,
}

#[derive(Debug, Default)]
struct MonitorFrame {
    view: Option<EffectMonitorView>,
    steps: StepCache,
}

impl Control for MonitorFrame {
    fn kind(&self) -> &'static str {
        "skillbar_effects"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let Some(v) = self.view.as_ref() else {
            return;
        };
        let rects = v.slots.clone().map(|s| s.slot);
        let layout = Layout::of(&rects);
        let unit = 1.0 / view.scale.px_per_unit.max(f32::EPSILON);
        let [text, background, progress, border] = v.prefs.colours;
        let t = &v.timers;
        // `skill_cooldown_to_string`: the bar's decimal threshold and
        // rounding, whatever its own countdown's switch.
        let format = Format {
            decimal_ms: t.skill_decimal_ms,
            round_up: t.skill_round_up,
            max_ms: countdown::SKILL_MAX_MS,
            double: false,
            text_px: v.prefs.text_px,
        };
        for (idx, s) in v.slots.iter().enumerate() {
            let placed = boxes(layout, idx, s.slot, s.effects.len(), &v.prefs, unit);
            for (e, r) in s.effects.iter().zip(placed) {
                let uptime = countdown::uptime_colour(
                    e.remaining_ms,
                    t.medium_ms,
                    t.short_ms,
                    &t.skill_colours,
                );
                skin::solid(out, r, view.scale, background);
                if (0.0..=1.0).contains(&e.progress) {
                    let fill = if layout.vertical() {
                        let h = r.h * e.progress;
                        Rect::new(r.x, r.bottom() - h, r.w, h)
                    } else {
                        Rect::new(r.x, r.y, r.w * e.progress, r.h)
                    };
                    let colour = if v.prefs.bar_by_uptime {
                        uptime
                    } else {
                        progress
                    };
                    skin::solid(out, fill, view.scale, colour);
                }
                countdown::draw_border(out, r, view.scale, border);
                if let Some(label) = format.text(e.remaining_ms) {
                    let colours = if v.prefs.text_by_uptime {
                        [uptime[0], uptime[1], uptime[2], 0xff]
                    } else {
                        text
                    };
                    let st = SkillText {
                        label: &label,
                        px: v.prefs.text_px,
                        colours,
                        outline: [0; 4],
                    };
                    countdown::draw_skill(out, res, view, r, &st, &self.steps);
                }
            }
        }
    }
}

/// The monitor's frame over the whole screen, named `EdenSkillbarEffects`;
/// it takes no clicks.
#[derive(Debug)]
pub struct SkillbarEffects {
    /// The frame.
    pub frame: FrameId,
}

impl SkillbarEffects {
    /// Opens the monitor.
    pub fn open(tree: &mut Tree) -> Self {
        let root = tree.root();
        let rect = tree.abs_rect(root).unwrap_or_default();
        let frame = tree.add(
            root,
            FrameSpec::new(rect, Box::new(MonitorFrame::default())),
        );
        tree.set_identity(frame, None, Some("EdenSkillbarEffects"));
        tree.set_mouse_enabled(frame, false);
        Self { frame }
    }

    /// Shows `view` (the frame kept over the screen).
    pub fn set(&self, tree: &mut Tree, view: EffectMonitorView) {
        if let Some(rect) = tree.abs_rect(tree.root()) {
            tree.set_rect(self.frame, rect);
        }
        if let Some(c) = tree.control_mut::<MonitorFrame>(self.frame) {
            c.view = Some(view);
        }
    }

    /// Removes the frame.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.frame);
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::float_cmp, reason = "exact fixture values")]

    use super::*;

    fn prefs() -> EffectMonitorPrefs {
        EffectMonitorPrefs::from_prefs(&OptionsPrefs::default())
    }

    fn row(y: f32) -> [Rect; SLOTS] {
        std::array::from_fn(|i| {
            #[allow(clippy::cast_precision_loss, reason = "eight slots")]
            let x = 100.0 + 50.0 * i as f32;
            Rect::new(x, y, 50.0, 50.0)
        })
    }

    /// The layouts as `GetSkillbarPos` tells them.
    #[test]
    fn the_layout_is_read_from_the_slots() {
        assert_eq!(Layout::of(&row(500.0)), Layout::Row);
        let column: [Rect; SLOTS] = std::array::from_fn(|i| {
            #[allow(clippy::cast_precision_loss, reason = "eight slots")]
            let y = 50.0 * i as f32;
            Rect::new(10.0, y, 50.0, 50.0)
        });
        assert_eq!(Layout::of(&column), Layout::Column);
        let mut rows = row(500.0);
        for (i, r) in rows.iter_mut().enumerate().skip(4) {
            #[allow(clippy::cast_precision_loss, reason = "eight slots")]
            let x = 100.0 + 50.0 * (i - 4) as f32;
            *r = Rect::new(x, 550.0, 50.0, 50.0);
        }
        assert_eq!(Layout::of(&rows), Layout::Rows);
    }

    /// GWToolbox's defaults: 100 px above a row's slot, 20 px deep
    /// (`max(16, 20)`), the slot's width; two effects stacked downwards
    /// with the newest (first) nearest the bar under the symmetric flip.
    ///
    /// Fails when the symmetric order flip is dropped (the two swap).
    #[test]
    fn a_row_s_boxes_sit_above_the_slot() {
        let p = prefs();
        assert!(!p.shown, "off by default");
        assert_eq!((p.offset_px, p.size_px, p.text_px), (-100.0, 20.0, 16));
        let slot = Rect::new(100.0, 500.0, 50.0, 50.0);
        assert_eq!(
            boxes(Layout::Row, 0, slot, 1, &p, 1.0),
            [Rect::new(100.0, 400.0, 50.0, 20.0)]
        );
        assert_eq!(
            boxes(Layout::Row, 0, slot, 2, &p, 1.0),
            [
                Rect::new(100.0, 400.0, 50.0, 20.0),
                Rect::new(100.0, 420.0, 50.0, 20.0)
            ]
        );
        // Two rows, symmetric: the top row's stack from its bottom edge
        // (+50 − 20 − 100), growing upwards.
        assert_eq!(
            boxes(Layout::Rows, 1, slot, 2, &p, 1.0),
            [
                Rect::new(100.0, 430.0, 50.0, 20.0),
                Rect::new(100.0, 410.0, 50.0, 20.0)
            ]
        );
    }
}
