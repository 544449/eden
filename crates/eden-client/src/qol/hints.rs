//! The game's Hint window and GWToolbox's "Only show hints
//! once" (`HintsModule.cpp` 202–213, 345–352; its `hints_shown` list,
//! saved with its settings, 361–372).
//!
//! | here | what it does |
//! |---|---|
//! | [`Hint::from_wire`] | `122`: the default text and image; hint points 6–13 a skill hotkey badge instead of the image ([`hotkey_badge`]); duration `ms / 1000` |
//! | [`HintQueue::add`] | one hint per id: an id already there does nothing; else it is queued |
//! | the queue | a new item stays hidden while another is current; else it is current and shown. Next comes the oldest queued one |
//! | [`HintQueue::cancel`] | `123`: a shown hint fades out over 1 s and goes, a queued one is removed at once; when the current one goes the next shows |
//! | [`HintQueue::expire`] | the time is up: the hint fades out over 1 s, the next one shows at once |
//! | [`HintQueue::close`] | the close box: the hint goes, the next one shows (assumed) |
//! | [`shown_for`] | with a duration, fade in over 1 s, fade out at duration + 1; with none, [`reading_time`] of the resolved text (`len · 0.075 + 1`), the same way if the hint is current |
//!
//! The chrome and layout are `eden_ui::game::hint`'s. **Not built**: the skill
//! hotkey badge (the bound key of slot `point − 6`); the touch / gamepad
//! variants; the game's global switch that drops every hint; GWToolbox's own
//! hints and its "Clear cached hints" button.
//!
//! Source: GWToolbox's behaviour.

use std::collections::BTreeSet;
use std::fmt::Write as _;

/// Default text style 7.
pub const TEXT_STYLE: u32 = 7;
/// Every fade in and out, seconds.
pub const FADE: f32 = 1.0;
/// The reading-time rule: seconds per unit of text.
pub const READ_PER_UNIT: f32 = 0.075;
/// The reading-time rule: the base.
pub const READ_BASE: f32 = 1.0;
/// The hint points that name a skill slot (`point − 6`).
pub const HOTKEY_POINTS: std::ops::RangeInclusive<u32> = 6..=13;

/// The reading-time rule of a text `units` long.
#[must_use]
pub fn reading_time(units: usize) -> f32 {
    #[expect(
        clippy::cast_precision_loss,
        reason = "the client's float string length"
    )]
    let n = units as f32;
    n.mul_add(READ_PER_UNIT, READ_BASE)
}

/// Whether `point` asks the skill hotkey badge instead of the image.
#[must_use]
pub fn hotkey_badge(point: u32) -> bool {
    HOTKEY_POINTS.contains(&point)
}

/// One hint as shown on desktop.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hint {
    /// The hint id (GWToolbox's `message_id`).
    pub id: u32,
    /// The default coded text; empty makes no text child.
    pub text: Vec<u16>,
    /// The default image's archive file id (server supplied: a lookup that
    /// may fail); 0 none.
    pub image: u32,
    /// `durationMs`; 0 = the text's reading time.
    pub duration_ms: u32,
    /// The hint point.
    pub point: u32,
}

impl Hint {
    /// `122 Hint(id, texts ×3, {image ×3, durationMs}, point)`.
    #[must_use]
    pub fn from_wire(id: u32, texts: &[Vec<u16>; 3], values: [u32; 4], point: u32) -> Self {
        let text = texts[0].iter().copied().take_while(|&u| u != 0).collect();
        Self {
            id,
            text,
            image: values[0],
            duration_ms: values[3],
            point,
        }
    }

    /// The image shown: none for a hotkey point (the badge) or 0.
    #[must_use]
    pub fn image_file(&self) -> Option<u32> {
        (!hotkey_badge(self.point) && self.image != 0).then_some(self.image)
    }

    /// Its duration in seconds; `None` = the text's reading time.
    #[must_use]
    pub fn duration(&self) -> Option<f32> {
        #[expect(clippy::cast_precision_loss, reason = "the client's (float)ms")]
        let s = self.duration_ms as f32 / 1000.0;
        (self.duration_ms != 0).then_some(s)
    }
}

/// When a hint shown at `t` with duration `secs` fades out.
#[must_use]
pub fn shown_for(t: f32, secs: f32) -> f32 {
    t + secs + FADE
}

/// What the window does to one hint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Show it (fade in, timer 0).
    Show(u32),
    /// Fade it out over [`FADE`] and destroy it.
    FadeOut(u32),
    /// Remove it at once (hidden or queued).
    Remove(u32),
}

/// One item of the queue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Item {
    id: u32,
    /// The queue serial; `None` = retired (`-1`).
    serial: Option<u32>,
    /// It is shown.
    shown: bool,
}

/// The Hint window's queue over hint ids.
#[derive(Clone, Debug, Default)]
pub struct HintQueue {
    items: Vec<Item>,
    current: Option<u32>,
    serial: u32,
}

impl HintQueue {
    /// Adds a hint: `false` when one with `id` is still there (queued,
    /// shown or fading out), else enqueued; the steps to run.
    pub fn add(&mut self, id: u32) -> (bool, Vec<Step>) {
        if self.items.iter().any(|i| i.id == id) {
            return (false, Vec::new());
        }
        let serial = self.serial;
        self.serial = self.serial.wrapping_add(1);
        self.items.push(Item {
            id,
            serial: Some(serial),
            shown: false,
        });
        let mut steps = Vec::new();
        if self.current.is_none() {
            self.activate(id, &mut steps);
        }
        (true, steps)
    }

    fn item(&mut self, id: u32) -> Option<&mut Item> {
        self.items.iter_mut().find(|i| i.id == id)
    }

    fn activate(&mut self, id: u32, steps: &mut Vec<Step>) {
        if let Some(i) = self.item(id) {
            i.shown = true;
            self.current = Some(id);
            steps.push(Step::Show(id));
        }
    }

    /// Shows the oldest live queued hint.
    fn next(&mut self, steps: &mut Vec<Step>) {
        let next = self
            .items
            .iter()
            .filter(|i| i.serial.is_some() && !i.shown)
            .min_by_key(|i| i.serial)
            .map(|i| i.id);
        if let Some(id) = next {
            self.activate(id, steps);
        }
    }

    /// Retires `id`; the next shows when it was current.
    fn retire(&mut self, id: u32, steps: &mut Vec<Step>) {
        if let Some(i) = self.item(id) {
            i.serial = None;
        }
        if self.current == Some(id) {
            self.current = None;
            self.next(steps);
        }
    }

    /// `123 HintCancel(id)`.
    pub fn cancel(&mut self, id: u32) -> Vec<Step> {
        let mut steps = Vec::new();
        let Some(&item) = self.items.iter().find(|i| i.id == id) else {
            return steps;
        };
        if !item.shown {
            self.items.retain(|i| i.id != id);
            steps.push(Step::Remove(id));
            return steps;
        }
        if item.serial.is_some() {
            steps.push(Step::FadeOut(id));
            self.retire(id, &mut steps);
        }
        steps
    }

    /// The hint's time ran out.
    pub fn expire(&mut self, id: u32) -> Vec<Step> {
        let mut steps = vec![Step::FadeOut(id)];
        self.retire(id, &mut steps);
        steps
    }

    /// The close box: hidden and gone, the next shows.
    pub fn close(&mut self, id: u32) -> Vec<Step> {
        let mut steps = vec![Step::Remove(id)];
        self.retire(id, &mut steps);
        self.items.retain(|i| i.id != id);
        steps
    }

    /// The hint `id` is gone (its fade ended): its id is free again.
    pub fn gone(&mut self, id: u32) {
        self.items.retain(|i| i.id != id || i.serial.is_some());
    }

    /// Whether an item is still queued (a live serial, not shown).
    #[must_use]
    pub fn waiting(&self) -> bool {
        self.items.iter().any(|i| i.serial.is_some() && !i.shown)
    }

    /// The current (shown, live) hint.
    #[must_use]
    pub const fn current(&self) -> Option<u32> {
        self.current
    }

    /// The ids still queued, shown or fading, in order of arrival.
    #[must_use]
    pub fn ids(&self) -> Vec<u32> {
        self.items.iter().map(|i| i.id).collect()
    }
}

/// GWToolbox's `hints_shown` list and its rule: a hint seen before is
/// dropped while "Only show hints once" is on; every hint not seen is
/// recorded, switch on or off.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SeenHints {
    ids: BTreeSet<u32>,
}

impl SeenHints {
    /// `OnShowHint_UIMessage`: `false` to drop it.
    pub fn admit(&mut self, id: u32, only_once: bool) -> bool {
        if self.ids.contains(&id) {
            return !only_once;
        }
        self.ids.insert(id);
        true
    }

    /// How many ids it holds ("%d hint(s) have already been shown").
    #[must_use]
    pub fn len(&self) -> usize {
        self.ids.len()
    }

    /// Whether it holds none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    /// "Clear cached hints".
    pub fn clear(&mut self) {
        self.ids.clear();
    }

    /// The file's text: one id per line, decimal.
    #[must_use]
    pub fn encode(&self) -> String {
        self.ids.iter().fold(String::new(), |mut out, id| {
            let _ = writeln!(out, "{id}");
            out
        })
    }

    /// Parses [`Self::encode`]'s text; a line that is not an id is skipped.
    #[must_use]
    pub fn decode(text: &str) -> Self {
        Self {
            ids: text.lines().filter_map(|l| l.trim().parse().ok()).collect(),
        }
    }
}

#[cfg(test)]
mod tests;
