//! The mission HUD's state: the
//! goal list, the Mission Goals blurbs, the game clock, the score boxes, the
//! progress bars and the party countdowns. Pure state machines on a
//! millisecond clock the caller supplies; the windows draw what they return.
//!
//! | Here | What it is |
//! |---|---|
//! | [`Goals`] | the quest goals: sorted by id, a duplicate add ignored, complete `kind \|= 2`, no remove; cleared on the instance reset |
//! | [`Blurbs`] | the Mission Goals blurbs: replaced when cleared or flag bit 1; shown 21 s after the newest, 1 s fades |
//! | [`MissionClock`] | the one mission clock: a running refresh only pulls it back; stop is silent; a countdown when `limit != 0` |
//! | [`ScoreTable`] | the score boxes, per position; create with `0x02` starts at 0, `424` resumes, `425` freezes |
//! | [`ProgressBars`] | the progress bars: `id < 32`, `value += dt·rate` clamped |
//! | [`PartyClock`] | `443 EnterCountdown` / `473 RedirectState`: a countdown run from one value |
//! | [`PartyWait`] | which of the two draws, ends or leaves that countdown alone |
//! | [`elapsed_short`] | `MM:SS`, `HH:MM:SS` from an hour |

use std::collections::BTreeMap;

/// An encoded string as the wire has it.
pub type Coded = Vec<u16>;

/// `type` bit 1: completed.
pub const GOAL_DONE: u32 = 0x2;
/// `type` bit 0: the quest log draws the row's bullet (none when clear).
pub const GOAL_BULLET: u32 = 0x1;

/// One goal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Goal {
    /// The id (the sort key).
    pub id: u32,
    /// Its text.
    pub text: Coded,
    /// Bit 1 done, bit 0 the row style.
    pub kind: u32,
}

impl Goal {
    /// Completed (`kind & 2`).
    #[must_use]
    pub const fn done(&self) -> bool {
        self.kind & GOAL_DONE != 0
    }
}

/// The goal list.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Goals(Vec<Goal>);

impl Goals {
    /// `187`: inserted sorted; a present id is left alone. `true` if added.
    pub fn add(&mut self, id: u32, kind: u32, text: Coded) -> bool {
        match self.0.binary_search_by_key(&id, |g| g.id) {
            Ok(_) => false,
            Err(at) => {
                self.0.insert(at, Goal { id, text, kind });
                true
            }
        }
    }

    /// `188`: `kind |= 2` if present.
    pub fn complete(&mut self, id: u32) -> bool {
        self.find(id).map(|g| g.kind |= GOAL_DONE).is_some()
    }

    /// `189`: the text replaced if present.
    pub fn update(&mut self, id: u32, text: Coded) -> bool {
        self.find(id).map(|g| g.text = text).is_some()
    }

    fn find(&mut self, id: u32) -> Option<&mut Goal> {
        let at = self.0.binary_search_by_key(&id, |g| g.id).ok()?;
        self.0.get_mut(at)
    }

    /// In id order.
    #[must_use]
    pub fn all(&self) -> &[Goal] {
        &self.0
    }

    /// The instance reset.
    pub fn clear(&mut self) {
        self.0.clear();
    }
}

/// The blurb window's timer, ms (`21.0 s`).
pub const BLURB_SHOW_MS: u64 = 21_000;
/// Its fades, ms.
pub const BLURB_FADE_MS: u64 = 1_000;
/// Flag bit 1: replace.
pub const BLURB_REPLACE: u32 = 0x2;

/// The Mission Goals window's content and timer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Blurbs {
    entries: Vec<Coded>,
    cleared: bool,
    /// When the newest blurb arrived (the 21 s restarts).
    shown_at: Option<u64>,
    /// When a clear started the fade-out.
    fading_at: Option<u64>,
}

impl Blurbs {
    /// `185` at `now_ms`.
    pub fn add(&mut self, text: Coded, flags: u32, now_ms: u64) {
        if self.cleared || flags & BLURB_REPLACE != 0 {
            self.entries.clear();
            self.cleared = false;
        }
        self.entries.push(text);
        self.shown_at = Some(now_ms);
        self.fading_at = None;
    }

    /// `186` at `now_ms`: the fade-out starts; the next blurb replaces.
    pub fn clear(&mut self, now_ms: u64) {
        self.cleared = true;
        if self.shown_at.is_some() {
            self.fading_at = Some(now_ms);
        }
    }

    /// The texts.
    #[must_use]
    pub fn entries(&self) -> &[Coded] {
        &self.entries
    }

    /// The window's opacity at `now_ms`: fade in 1 s, held to 21 s, fade out
    /// 1 s; 0 hidden.
    #[must_use]
    pub fn opacity(&self, now_ms: u64) -> f32 {
        let Some(at) = self.shown_at else {
            return 0.0;
        };
        let out_from = self
            .fading_at
            .unwrap_or_else(|| at.saturating_add(BLURB_SHOW_MS));
        let fraction = |since: u64| {
            #[allow(clippy::cast_precision_loss, reason = "a second's ms")]
            let f = since.min(BLURB_FADE_MS) as f32 / 1000.0;
            f
        };
        if now_ms >= out_from {
            1.0 - fraction(now_ms.saturating_sub(out_from))
        } else {
            fraction(now_ms.saturating_sub(at))
        }
    }
}

/// The one mission clock.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MissionClock {
    /// Its label.
    pub text: Coded,
    /// Bit 0 highlight, bit 1 label only.
    pub flags: u8,
    limit_ms: u32,
    /// Running: the start tick; stopped: the frozen elapsed.
    t: u32,
    running: bool,
}

/// The `384` flag bit: label only, no time.
pub const CLOCK_LABEL_ONLY: u8 = 0x2;
/// The `384` flag bit: highlight.
pub const CLOCK_HIGHLIGHT: u8 = 0x1;

impl MissionClock {
    /// `384` at `now_ms` (u32 ms ticks, wrapping).
    #[must_use]
    pub fn start(text: Coded, flags: u8, elapsed_ms: u32, limit_ms: u32, now_ms: u32) -> Self {
        Self {
            text,
            flags,
            limit_ms,
            t: now_ms.wrapping_sub(elapsed_ms),
            running: true,
        }
    }

    /// `385`: frozen at the server's value.
    pub fn stop(&mut self, frozen_ms: u32) {
        self.running = false;
        self.t = frozen_ms;
    }

    /// `383`: a running clock accepts only a later start (unsigned compare);
    /// a stopped one takes any different value. `true` when it moved.
    pub fn refresh(&mut self, elapsed_ms: u32, now_ms: u32) -> bool {
        if self.running {
            let s = now_ms.wrapping_sub(elapsed_ms);
            if s <= self.t {
                return false;
            }
            self.t = s;
        } else {
            if elapsed_ms == self.t {
                return false;
            }
            self.t = elapsed_ms;
        }
        true
    }

    /// The shown ms (a countdown when `limit != 0`).
    #[must_use]
    pub fn get(&self, now_ms: u32) -> u32 {
        let e = if self.running {
            now_ms.wrapping_sub(self.t)
        } else {
            self.t
        };
        if self.limit_ms == 0 {
            e
        } else {
            self.limit_ms.saturating_sub(e)
        }
    }

    /// The panel's time text, if it shows one: `roundf(ms / 1000)` seconds.
    #[must_use]
    pub fn seconds(&self, now_ms: u32) -> Option<u32> {
        (self.flags & CLOCK_LABEL_ONLY == 0).then(|| round_seconds(self.get(now_ms)))
    }
}

/// `roundf(ms / 1000)`, half away from zero.
#[must_use]
pub fn round_seconds(ms: u32) -> u32 {
    ms.saturating_add(500).checked_div(1000).unwrap_or(0)
}

/// A score box's flag bits.
pub mod score_flag {
    /// The value in the large style.
    pub const LARGE: u8 = 0x1;
    /// Has a clock.
    pub const CLOCK: u8 = 0x2;
    /// The highlight overlay.
    pub const HIGHLIGHT: u8 = 0x4;
}

/// One score box.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScoreBox {
    /// `flags` (client adds running in `Self::running`).
    pub flags: u8,
    limit_ms: u32,
    /// The label and its colour.
    pub label: (Coded, u32),
    /// The value and its colour.
    pub value: (Coded, u32),
    /// The icon (0x12 none) and its tint.
    pub icon: (u8, u8),
    clock: u32,
    running: bool,
}

impl ScoreBox {
    /// The clock's shown ms, if it has one.
    #[must_use]
    pub fn clock_ms(&self, now_ms: u32) -> Option<u32> {
        if self.flags & score_flag::CLOCK == 0 {
            return None;
        }
        let e = if self.running {
            now_ms.wrapping_sub(self.clock)
        } else {
            self.clock
        };
        Some(if self.limit_ms == 0 {
            e
        } else {
            self.limit_ms.saturating_sub(e)
        })
    }
}

/// The score table, by position.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScoreTable(BTreeMap<u8, ScoreBox>);

/// The fields of a `422`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScoreCreate {
    /// Position.
    pub pos: u8,
    /// Flags.
    pub flags: u8,
    /// Countdown limit, ms.
    pub limit_ms: u32,
    /// Label and colour.
    pub label: (Coded, u32),
    /// Value and colour.
    pub value: (Coded, u32),
    /// Icon and tint.
    pub icon: (u8, u8),
}

impl ScoreTable {
    /// `422` at `now_ms`: a create on an existing position replaces it.
    pub fn create(&mut self, c: ScoreCreate, now_ms: u32) {
        let running = c.flags & score_flag::CLOCK != 0;
        self.0.insert(
            c.pos,
            ScoreBox {
                flags: c.flags,
                limit_ms: c.limit_ms,
                label: c.label,
                value: c.value,
                icon: c.icon,
                clock: now_ms,
                running,
            },
        );
    }

    /// `423`.
    pub fn destroy(&mut self, pos: u8) {
        self.0.remove(&pos);
    }

    /// `424`: resume a stopped clock.
    pub fn clock_start(&mut self, pos: u8, now_ms: u32) {
        if let Some(b) = self.0.get_mut(&pos)
            && b.flags & score_flag::CLOCK != 0
            && !b.running
        {
            b.clock = now_ms.wrapping_sub(b.clock);
            b.running = true;
        }
    }

    /// `425`: freeze at the server's value, only while running.
    pub fn clock_stop(&mut self, pos: u8, frozen_ms: u32) {
        if let Some(b) = self.0.get_mut(&pos)
            && b.flags & score_flag::CLOCK != 0
            && b.running
        {
            b.clock = frozen_ms;
            b.running = false;
        }
    }

    /// The boxes by position.
    #[must_use]
    pub fn boxes(&self) -> &BTreeMap<u8, ScoreBox> {
        &self.0
    }

    /// Forgets everything.
    pub fn clear(&mut self) {
        self.0.clear();
    }
}

/// `id < 32`.
pub const MAX_PROGRESS_BARS: u8 = 32;

/// One progress bar.
#[derive(Clone, Debug, PartialEq)]
pub struct ProgressBar {
    /// Texts A and B.
    pub text: [Coded; 2],
    /// `≤ 1` (1 hides the text).
    pub orientation: u8,
    /// Per second.
    pub rate: f32,
    /// `0..=1`.
    pub value: f32,
    /// The two colours.
    pub colors: [u32; 2],
}

/// The progress bars, by id.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProgressBars(BTreeMap<u8, ProgressBar>);

impl ProgressBars {
    /// `416`: refused past 31 or when present (the client asserts both).
    pub fn create(&mut self, id: u8, bar: ProgressBar) -> bool {
        if id >= MAX_PROGRESS_BARS || self.0.contains_key(&id) {
            return false;
        }
        self.0.insert(id, bar);
        true
    }

    /// `417`.
    pub fn destroy(&mut self, id: u8) {
        self.0.remove(&id);
    }

    /// `418`.
    pub fn update(&mut self, id: u8, orientation: u8, rate: f32, value: f32, colors: [u32; 2]) {
        if let Some(b) = self.0.get_mut(&id) {
            b.orientation = orientation;
            b.rate = rate;
            b.value = value;
            b.colors = colors;
        }
    }

    /// `419`.
    pub fn update_text(&mut self, id: u8, text: [Coded; 2]) {
        if let Some(b) = self.0.get_mut(&id) {
            b.text = text;
        }
    }

    /// Advances the bars: `value += dt·rate`, clamped. A step that is not finite (a NaN or infinite
    /// wire float; `0 · inf` on a first frame) leaves the value as it was, and a value that is not
    /// finite becomes `0` (OURS: `clamp` keeps a NaN).
    pub fn advance(&mut self, dt: f32) {
        for b in self.0.values_mut() {
            let next = b.value + dt * b.rate;
            if next.is_finite() {
                b.value = next.clamp(0.0, 1.0);
            } else if !b.value.is_finite() {
                b.value = 0.0;
            }
        }
    }

    /// The bars by id.
    #[must_use]
    pub fn bars(&self) -> &BTreeMap<u8, ProgressBar> {
        &self.0
    }

    /// Forgets everything.
    pub fn clear(&mut self) {
        self.0.clear();
    }
}

/// The redirect countdown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartyClock {
    /// The label.
    pub text: Coded,
    /// Not 0: it can be cancelled.
    pub flag: u8,
    /// A countdown's end, ms on the caller's clock; `None` label only.
    ends_at: Option<u64>,
}

impl PartyClock {
    /// The countdown of `443` / `473` at `now_ms`.
    #[must_use]
    pub fn new(text: Coded, flag: u8, seconds: u32, now_ms: u64) -> Self {
        Self {
            text,
            flag,
            ends_at: (seconds > 0).then(|| now_ms.saturating_add(u64::from(seconds) * 1000)),
        }
    }

    /// The seconds left, rounded (`max(0, value − dt)`), if it counts.
    #[must_use]
    pub fn seconds(&self, now_ms: u64) -> Option<u32> {
        let left = self.ends_at?.saturating_sub(now_ms);
        let seconds = left.saturating_add(500).checked_div(1000).unwrap_or(0);
        Some(u32::try_from(seconds).unwrap_or(u32::MAX))
    }

    /// The clock has a Cancel button.
    #[must_use]
    pub const fn can_cancel(&self) -> bool {
        self.flag != 0
    }
}

/// The party's clock as `443` and `473` start and end it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PartyWait {
    clock: Option<PartyClock>,
    /// The last `473`'s state (0: the party goes nowhere).
    state: u8,
}

impl PartyWait {
    /// `443 EnterCountdown` at `now_ms`: always a new clock.
    pub fn countdown(&mut self, text: Coded, flag: u8, seconds: u32, now_ms: u64) {
        self.clock = Some(PartyClock::new(text, flag, seconds, now_ms));
    }

    /// `473 RedirectState` at `now_ms`: only a start or an end of the wait
    /// changes the clock, so that a running countdown goes on through a
    /// change from one state to another. `true` when the clock is another.
    pub fn redirect(&mut self, text: Coded, state: u8, flag: u8, now_ms: u64) -> bool {
        let (was, is) = (self.state != 0, state != 0);
        self.state = state;
        if was == is {
            return false;
        }
        if !is {
            self.clock = None;
        } else if text.is_empty() {
            return false;
        } else {
            self.clock = Some(PartyClock::new(text, flag, 0, now_ms));
        }
        true
    }

    /// The clock, if one shows.
    #[must_use]
    pub const fn clock(&self) -> Option<&PartyClock> {
        self.clock.as_ref()
    }
}

/// `MM:SS`, or `HH:MM:SS` from one hour.
#[must_use]
pub fn elapsed_short(seconds: u32) -> String {
    let div = |a: u32, b: u32| a.checked_div(b).unwrap_or(0);
    let rem = |a: u32, b: u32| a.checked_rem(b).unwrap_or(0);
    let (h, m, s) = (
        div(seconds, 3600),
        div(rem(seconds, 3600), 60),
        rem(seconds, 60),
    );
    if h == 0 {
        format!("{m:02}:{s:02}")
    } else {
        format!("{h:02}:{m:02}:{s:02}")
    }
}

#[cfg(test)]
mod tests;
