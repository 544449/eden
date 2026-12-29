//! GWToolbox's Skill Monitor widget (`Widgets/SkillMonitorWidget.{h,cpp}`,
//! `origin/dev` `e5189c58c`): per party member, the last skills used, as icons
//! beside (or over) the party window's health bars, each framed in its
//! outcome's colour, and a cast bar along the caster's health bar. **OURS** in
//! Eden (a GWToolbox widget); local only, nothing is sent. The rules are here;
//! the frame is `eden_ui::game::skill_monitor`.
//!
//! | Here | GWToolbox |
//! |---|---|
//! | [`SkillHistory::apply`] | `OnPostUIMessage`: `kAgentSkillStartedCast` → `OnSkillStartedCast`; `kAgentSkillActivated` / `…Instantly` (`0x24` / `0x25`) → `OnSkillCompleted`; `kAgentSkillInterrupted` (`0x26`) → `OnSkillStopped`, cancelled unless confirmed interrupted |
//! | [`SkillHistory::interrupted`] | `OnGenericValue`: value id `interrupted` (35) marks the agent |
//! | [`SkillHistory::update`] | `Update`: the oldest beyond `history_length` dropped, then each older than `history_timeout` ms (0: never) |
//! | [`MonitorPrefs`] | `SkillMonitorWidget::Settings` (`SkillMonitorWidget.h`), its defaults |
//! | [`window_x`] | `Draw`: the column's left edge from `overlay_party_window` and `user_offset` |
//! | [`slot_x`] | `Draw`: entry `i` (oldest first) from the right edge, or from the left with `history_flip_direction` |
//! | [`cast_fraction`] | `Draw`: a casting skill whose cast time is at least `cast_indicator_threshold` ms fills `elapsed / cast_time` of the bar |
//!
//! Eden's events are `crate::casting::SkillUsage` (raised by `CastFeed`); Eden
//! raises no cancel event (the client raises none either, `casting`), so a
//! cancel shows only as GWToolbox's `0x26`-without-35 path. Assumed: a status
//! change keeps the entry's `last_update` (GWToolbox never refreshes it), so the
//! timeout runs from the first event.
//!
//! Source: transcribed from GWToolbox++ `SkillMonitorWidget.{h,cpp}`
//! (`origin/dev`).

#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};

use crate::casting::SkillUsage;
use crate::options::{EdenPref, OptionsPrefs, PrefId};
use crate::qol::colour::rgba;
use crate::skill::SkillId;

/// `SkillActivationStatus`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// `CASTING`.
    Casting,
    /// `COMPLETED`.
    Completed,
    /// `CANCELLED`.
    Cancelled,
    /// `INTERRUPTED`.
    Interrupted,
}

/// `SkillActivation`: one skill used.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Activation {
    /// The skill.
    pub skill: SkillId,
    /// Its outcome so far.
    pub status: Status,
    /// `last_update` (= `cast_start`), seconds on the caller's clock.
    pub started: f64,
    /// The cast time, seconds.
    pub cast_time: f32,
}

/// Every caster's history (`history`, `casttime_map`,
/// `confirmed_interrupted`).
#[derive(Clone, Debug, Default)]
pub struct SkillHistory {
    history: BTreeMap<u32, Vec<Activation>>,
    cast_times: BTreeMap<u32, f32>,
    interrupted: BTreeSet<u32>,
}

impl SkillHistory {
    /// Another instance: its agents have cast nothing yet.
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// `OnGenericValue(interrupted)`: `agent`'s next stop is an interrupt.
    pub fn interrupted(&mut self, agent: u32) {
        self.interrupted.insert(agent);
    }

    /// One skill event at `now` (seconds); `activation` is the skill's
    /// table cast time (`GetSkillConstantData(skill)->activation`).
    pub fn apply(&mut self, usage: SkillUsage, now: f64, activation: impl Fn(SkillId) -> f32) {
        match usage {
            SkillUsage::Warmup {
                agent,
                skill,
                duration,
            } => {
                self.cast_times.insert(agent, duration);
                self.history.entry(agent).or_default().push(Activation {
                    skill,
                    status: Status::Casting,
                    started: now,
                    cast_time: duration,
                });
            }
            SkillUsage::Executed { agent, skill } | SkillUsage::Used { agent, skill } => {
                self.stop(agent, skill, Status::Completed, now, activation);
            }
            SkillUsage::Interrupted { agent, skill } => {
                let status = if self.interrupted.remove(&agent) {
                    Status::Interrupted
                } else {
                    Status::Cancelled
                };
                self.stop(agent, skill, status, now, activation);
            }
        }
    }

    /// `OnSkillCompleted` / `OnSkillStopped`: the first casting entry of
    /// `skill` takes `status`, else a new entry is added with it.
    fn stop(
        &mut self,
        agent: u32,
        skill: SkillId,
        status: Status,
        now: f64,
        activation: impl Fn(SkillId) -> f32,
    ) {
        let cast_time = self
            .cast_times
            .get(&agent)
            .copied()
            .unwrap_or_else(|| activation(skill));
        let rows = self.history.entry(agent).or_default();
        if let Some(a) = rows
            .iter_mut()
            .find(|a| a.status == Status::Casting && a.skill == skill)
        {
            a.status = status;
            self.cast_times.remove(&agent);
        } else {
            rows.push(Activation {
                skill,
                status,
                started: now,
                cast_time,
            });
        }
    }

    /// `Update`: at most `length` entries per caster (the newest), and none
    /// older than `timeout_ms` (0: no timeout).
    pub fn update(&mut self, now: f64, length: usize, timeout_ms: u32) {
        for rows in self.history.values_mut() {
            let over = rows.len().saturating_sub(length);
            rows.drain(..over);
            if timeout_ms != 0 {
                let timeout = f64::from(timeout_ms) / 1000.0;
                rows.retain(|a| now - a.started <= timeout);
            }
        }
    }

    /// `agent`'s entries, oldest first.
    #[must_use]
    pub fn rows(&self, agent: u32) -> &[Activation] {
        self.history.get(&agent).map_or(&[], Vec::as_slice)
    }
}

/// `user_offset`'s Options row, stored `+ OFFSET_BIAS` (**OURS**: a pref is
/// unsigned; GWToolbox's default `-1`, its sign picking the side).
pub const OFFSET_BIAS: u32 = 500;
/// `user_offset`: default (`-1` biased), min, max (**OURS** ±500).
pub const OFFSET_ROW: [u32; 3] = [OFFSET_BIAS - 1, 0, 2 * OFFSET_BIAS];
/// `cast_indicator_threshold`, ms: default, min, max (**OURS** max).
pub const THRESHOLD_MS_ROW: [u32; 3] = [1000, 0, 10_000];
/// `cast_indicator_height`, px (**OURS** max).
pub const HEIGHT_PX_ROW: [u32; 3] = [3, 0, 50];
/// `status_border_thickness`, px (negative clamps to 0; **OURS** max).
pub const BORDER_PX_ROW: [u32; 3] = [2, 0, 10];
/// `history_length` (negative clamps to 0; **OURS** max: its fast step).
pub const LENGTH_ROW: [u32; 3] = [5, 0, 25];
/// `history_timeout`, ms (0 disables; **OURS** max).
pub const TIMEOUT_MS_ROW: [u32; 3] = [5000, 0, 60_000];

/// `SkillMonitorWidget::Settings`, read live.
#[derive(Clone, Copy, Debug, PartialEq)]
#[allow(clippy::struct_excessive_bools, reason = "independent settings")]
pub struct MonitorPrefs {
    /// The widget's switch (GWToolbox's `visible`).
    pub shown: bool,
    /// `hide_in_outpost`.
    pub hide_in_outpost: bool,
    /// `show_non_party_members`.
    pub show_allies: bool,
    /// `history_flip_direction`.
    pub flip: bool,
    /// `overlay_party_window`.
    pub overlay: bool,
    /// `user_offset`, signed.
    pub offset: i32,
    /// `cast_indicator_threshold`, ms.
    pub threshold_ms: u32,
    /// `cast_indicator_height`, px.
    pub indicator_height: u32,
    /// `status_border_thickness`, px.
    pub border: u32,
    /// `history_length`.
    pub length: usize,
    /// `history_timeout`, ms.
    pub timeout_ms: u32,
    /// `background`, RGBA.
    pub background: [u8; 4],
    /// `cast_indicator_color`, RGBA.
    pub indicator: [u8; 4],
    /// `status_color_casting`, `…_completed`, `…_cancelled`,
    /// `…_interrupted`, RGBA, in [`Status`] order.
    pub status: [[u8; 4]; 4],
}

impl MonitorPrefs {
    /// From the Options.
    #[must_use]
    pub fn from_prefs(prefs: &OptionsPrefs) -> Self {
        let get = |p| prefs.get(PrefId::Eden(p));
        let on = |p| get(p) != 0;
        let colour = |p| rgba(get(p));
        let offset = i32::try_from(get(EdenPref::SkillMonitorOffset))
            .unwrap_or(0)
            .saturating_sub(i32::try_from(OFFSET_BIAS).unwrap_or(0));
        Self {
            shown: on(EdenPref::SkillMonitorWidget),
            hide_in_outpost: on(EdenPref::SkillMonitorHideOutpost),
            show_allies: on(EdenPref::SkillMonitorAllies),
            flip: on(EdenPref::SkillMonitorFlip),
            overlay: on(EdenPref::SkillMonitorOverlay),
            offset,
            threshold_ms: get(EdenPref::SkillMonitorThreshold),
            indicator_height: get(EdenPref::SkillMonitorIndicatorHeight),
            border: get(EdenPref::SkillMonitorBorder),
            length: usize::try_from(get(EdenPref::SkillMonitorLength)).unwrap_or(0),
            timeout_ms: get(EdenPref::SkillMonitorTimeout),
            background: colour(EdenPref::SkillMonitorBackground),
            indicator: colour(EdenPref::SkillMonitorIndicatorColour),
            status: [
                colour(EdenPref::SkillMonitorCasting),
                colour(EdenPref::SkillMonitorCompleted),
                colour(EdenPref::SkillMonitorCancelled),
                colour(EdenPref::SkillMonitorInterrupted),
            ],
        }
    }

    /// `GetColor(status)`.
    #[must_use]
    pub const fn colour(&self, status: Status) -> [u8; 4] {
        match status {
            Status::Casting => self.status[0],
            Status::Completed => self.status[1],
            Status::Cancelled => self.status[2],
            Status::Interrupted => self.status[3],
        }
    }
}

/// `Draw`'s `window_x`, and whether the column stands on the other side of the
/// party window than the offset asks. Over the bars: from the left by
/// `|offset|`, or from the right with a negative offset. Else left of the
/// party window by `|offset|`, or right of it with a negative one; on the other
/// side when that leaves the `screen` (its width). **OURS**: GWToolbox goes
/// from the left to the right only. With room on neither side, the wider one,
/// kept on the screen.
#[must_use]
pub fn window_x(
    overlay: bool,
    offset: i32,
    bars: [f32; 2],
    width: f32,
    screen: f32,
) -> (f32, bool) {
    #[allow(clippy::cast_precision_loss, reason = "at most 500 px")]
    let off = offset.unsigned_abs() as f32;
    let [left, right] = bars;
    if overlay {
        let x = if offset < 0 {
            right - off - width
        } else {
            left + off
        };
        return (x, false);
    }
    // Free beside the column, left and right of the party window.
    let room = [left - off - width, screen - right - off - width];
    let asked = usize::from(offset < 0);
    let [on_left, on_right] = room;
    let fits = [on_left >= 0.0, on_right >= 0.0];
    let side = match fits {
        [true, true] => asked,
        [true, false] => 0,
        [false, true] => 1,
        [false, false] => usize::from(on_right > on_left),
    };
    let x = if side == 0 { on_left } else { right + off };
    let x = if fits == [false; 2] {
        x.min(screen - width).max(0.0)
    } else {
        x
    };
    (x, side != asked)
}

/// Icon `i`'s left edge in a column at `x` of `width`, icons `size` wide.
#[must_use]
pub fn slot_x(flip: bool, x: f32, width: f32, size: f32, i: usize) -> f32 {
    #[allow(clippy::cast_precision_loss, reason = "at most 25 icons")]
    let i = i as f32;
    if flip {
        x + i * size
    } else {
        x + width - i * size - size
    }
}

/// The cast bar's filled share of a casting entry at `now`, when it is
/// drawn (casting, a cast time of at least `threshold_ms`, a visible
/// colour).
#[must_use]
pub fn cast_fraction(a: &Activation, now: f64, prefs: &MonitorPrefs) -> Option<f32> {
    let cast_ms = f64::from(a.cast_time) * 1000.0;
    if a.status != Status::Casting
        || cast_ms < f64::from(prefs.threshold_ms)
        || prefs.indicator[3] == 0
        || cast_ms <= 0.0
    {
        return None;
    }
    #[allow(clippy::cast_possible_truncation, reason = "a share in 0..=1")]
    let f = (((now - a.started) * 1000.0) / cast_ms).min(1.0) as f32;
    Some(f.max(0.0))
}
