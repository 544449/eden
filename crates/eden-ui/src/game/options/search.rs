//! The Options window's settings search (**OURS**; GWToolbox's
//! `SettingsWindow.cpp`
//! `MatchScore` / `BuildSearchResults` / the 2 s locate highlight): the
//! scoring, the ranking, the result row, the flash, and where the page
//! scrolls to.
//!
//! What is searched is the text each row already **shows**, resolved in the
//! current language (a client label matches once its string has landed),
//! plus, for an Eden row, its category's name, its registry keywords and its
//! English label; and the windows the host lists by name.
//!
//! Source: the first three scores and the highlight's timing and colour are
//! GWToolbox's (`SettingsWindow.cpp` `MatchScore`, `UpdateLocate`, `origin/dev`
//! `090f4ef59`). That a space or a hyphen does not matter, words in any order
//! and typing slips are Eden's.

use eden_client::ui_strings::StringKey;

use super::super::skin;
use super::super::strings::{StringState, Strings};
use super::super::text::{self, LayoutFlags, TextRequest};
use super::super::ui_art::{RichText, RunContent};
use super::super::{
    Control, DrawList, FrameEvent, FrameView, Notify, Rect, Resources, TextSource, Unit,
};

/// At most this many results (GWToolbox's `max_results`).
pub const MAX_RESULTS: usize = 50;
/// A result row's height.
pub const RESULT_ROW: Unit = 20.0;
/// The flash: full this long, then fading to nothing over as long again
/// (GWToolbox's `highlight_until = Time + 2`, alpha `min(remaining, 1)`).
pub const FLASH_FULL: f32 = 1.0;
/// See [`FLASH_FULL`].
pub const FLASH_FADE: f32 = 1.0;
/// The flash's outline: this far outside the row, this thick.
pub const FLASH_OUTSET: Unit = 4.0;
/// See [`FLASH_OUTSET`].
pub const FLASH_WIDTH: Unit = 2.0;
/// GWToolbox's gold, `(1, 0.85, 0)`.
pub const FLASH_COLOUR: [u8; 3] = [0xff, 0xd9, 0x00];
/// The selected result's fill.
const SELECTED_FILL: [u8; 4] = [0xff, 0xff, 0xff, 0x30];
/// (**OURS**): a result's text starts this far inside its
/// fill, as a list row's text sits inside its selection art
/// (`drop_list::selection_rect`: the art reaches 5 left of the row).
pub const RESULT_TEXT_INSET: Unit = 5.0;

/// A text as it is compared: its letters and digits in lower case, nothing
/// between its words. "Screen-space light" is found as "screen space",
/// "screenspace" and "Screen-Space".
#[derive(Debug)]
struct Folded {
    letters: String,
    /// Where each word starts in it.
    words: Vec<usize>,
}

impl Folded {
    fn new(text: &str) -> Self {
        let (mut letters, mut words) = (String::with_capacity(text.len()), Vec::new());
        let mut between = true;
        for c in text.chars().flat_map(char::to_lowercase) {
            if c.is_alphanumeric() {
                if between {
                    words.push(letters.len());
                }
                letters.push(c);
            }
            between = !c.is_alphanumeric();
        }
        Self { letters, words }
    }

    /// From each word's start to the text's end.
    fn word_starts(&self) -> impl Iterator<Item = &str> {
        self.words.iter().filter_map(|&at| self.letters.get(at..))
    }

    /// Each word.
    fn words(&self) -> impl Iterator<Item = &str> {
        let ends = self.words.iter().skip(1).copied();
        let ends = ends.chain(std::iter::once(self.letters.len()));
        let spans = self.words.iter().copied().zip(ends);
        spans.filter_map(|(from, to)| self.letters.get(from..to))
    }

    /// How well `typed` matches: `0` the text starts with it, `1` a word does
    /// and the ones after it go on, `2` it is inside a word. The three are
    /// GWToolbox's `MatchScore`; lower is better.
    fn score(&self, typed: &str) -> Option<u8> {
        if self.letters.starts_with(typed) {
            Some(0)
        } else if self.word_starts().any(|w| w.starts_with(typed)) {
            Some(1)
        } else {
            self.words().any(|w| w.contains(typed)).then_some(2)
        }
    }
}

/// The score of a thing whose texts hold every typed word, in any order.
const WORDS: u8 = 3;
/// The score of a thing found only with slips in the typed words.
const NEARLY: u8 = 4;

/// How well the thing with these `texts` matches: its best text's
/// [`Folded::score`], else [`WORDS`].
fn score(texts: &[Folded], query: &Folded) -> Option<u8> {
    let best = texts.iter().filter_map(|t| t.score(&query.letters)).min();
    best.or_else(|| {
        let held = |typed| texts.iter().any(|t| t.score(typed).is_some());
        query.words().all(held).then_some(WORDS)
    })
}

/// Whether every typed word is nearly in the `texts`: a slip in a word of four
/// letters, two from eight on.
fn nearly(texts: &[Folded], query: &Folded) -> bool {
    let texts: Vec<Vec<char>> = texts
        .iter()
        .flat_map(|t| t.word_starts().map(|w| w.chars().collect()))
        .collect();
    query.words().all(|typed| {
        let typed: Vec<char> = typed.chars().collect();
        let slips = match typed.len() {
            0..=3 => 0,
            4..=7 => 1,
            _ => 2,
        };
        texts.iter().any(|t| starts_nearly(t, &typed, slips))
    })
}

/// Whether `text` starts with `typed` but for so many `slips`: a letter too
/// many, a wrong one, one left out, or two swapped.
fn starts_nearly(text: &[char], typed: &[char], slips: u8) -> bool {
    let [first, typed_on @ ..] = typed else {
        return true;
    };
    let (next, text_on) = match text {
        [next, on @ ..] => (Some(next), on),
        [] => (None, text),
    };
    if next == Some(first) && starts_nearly(text_on, typed_on, slips) {
        return true;
    }
    let Some(slips) = slips.checked_sub(1) else {
        return false;
    };
    starts_nearly(text, typed_on, slips)
        || starts_nearly(text_on, typed_on, slips)
        || (next.is_some() && starts_nearly(text_on, typed, slips))
        || matches!((text, typed), ([a, b, text @ ..], [c, d, typed @ ..])
            if a == d && b == c && starts_nearly(text, typed, slips))
}

/// One thing the search can find.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    /// What a result activates: the caller's index.
    pub target: usize,
    /// Its place: (tab, row) for an option, after every option for a window.
    pub order: (usize, usize),
    /// The texts it is found by; the best score among them counts.
    pub texts: Vec<String>,
}

/// The candidates `query` matches, best first: by score, then tab, then row;
/// at most [`MAX_RESULTS`]. Each is `(score, index into candidates)`. Slips in
/// the typed words are looked past only when nothing matches without. A query
/// with no letter or digit matches nothing.
#[must_use]
pub fn rank(candidates: &[Candidate], query: &str) -> Vec<(u8, usize)> {
    let query = Folded::new(query);
    if query.letters.is_empty() {
        return Vec::new();
    }
    let texts: Vec<Vec<Folded>> = candidates
        .iter()
        .map(|c| c.texts.iter().map(|t| Folded::new(t)).collect())
        .collect();
    let found = |score: &dyn Fn(&[Folded]) -> Option<u8>| -> Vec<(u8, usize)> {
        let scored = texts.iter().enumerate();
        scored.filter_map(|(i, t)| Some((score(t)?, i))).collect()
    };
    let mut hits = found(&|t| score(t, &query));
    if hits.is_empty() {
        hits = found(&|t| nearly(t, &query).then_some(NEARLY));
    }
    hits.sort_by_key(|&(s, i)| (s, candidates.get(i).map(|c| c.order)));
    hits.truncate(MAX_RESULTS);
    hits
}

/// `key`'s text as it shows now, if it has landed.
#[must_use]
pub fn resolved(strings: &mut Strings, key: StringKey) -> Option<String> {
    match strings.get(key) {
        StringState::Ready(text) => Some(plain(text.rich())),
        StringState::Pending | StringState::Failed(_) => None,
    }
}

/// Whether `key`'s text is still on its way: neither landed nor failed for
/// good.
#[must_use]
pub fn pending(strings: &mut Strings, key: StringKey) -> bool {
    matches!(strings.get(key), StringState::Pending)
}

/// A rich text's characters, markup and slots dropped.
fn plain(rich: &RichText) -> String {
    rich.runs
        .iter()
        .filter_map(|r| match &r.content {
            RunContent::Text(c) => Some(c.iter().collect::<String>()),
            RunContent::Slot(_) => None,
        })
        .collect()
}

/// The flash's opacity `t` seconds after it began: full for [`FLASH_FULL`],
/// then fading linearly to 0 over [`FLASH_FADE`], 0 after.
#[must_use]
pub fn flash_alpha(t: f32) -> f32 {
    if t <= FLASH_FULL {
        1.0
    } else {
        (1.0 - (t - FLASH_FULL) / FLASH_FADE).clamp(0.0, 1.0)
    }
}

/// The scroll position that puts a row whose top is at `row_y` in the
/// middle of a view `view_h` tall over `content_h` of content, clamped to
/// the ends (GWToolbox's `ImGuiScrollFlags_KeepVisibleCenterY`).
#[must_use]
pub fn centre_pos(row_y: Unit, view_h: Unit, content_h: Unit) -> i32 {
    let max = (content_h - view_h).max(0.0);
    let pos = (row_y - view_h / 2.0).clamp(0.0, max).round();
    #[allow(
        clippy::cast_possible_truncation,
        reason = "frame-unit heights, clamped non-negative"
    )]
    let pos = pos as i32;
    pos
}

/// One result line: its text, its selection, a press activates it.
#[derive(Debug)]
pub struct ResultRow {
    text: RichText,
    /// The disabled colour, else the frame's default.
    colour: Option<[u8; 4]>,
    /// Shown as the keyboard's choice.
    pub selected: bool,
}

impl ResultRow {
    /// A row showing `line`.
    #[must_use]
    pub fn new(line: &str, enabled: bool) -> Self {
        Self {
            text: RichText::from_text(line),
            colour: (!enabled).then_some(super::super::widgets::edit_box::TEXT_DISABLED),
            selected: false,
        }
    }
}

impl Control for ResultRow {
    fn kind(&self) -> &'static str {
        "options_result"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        if self.selected || view.hovered {
            skin::solid(out, view.rect, view.scale, SELECTED_FILL);
        }
        let r = view.rect;
        let req = TextRequest {
            text: &self.text,
            rect: Rect::new(
                r.x + RESULT_TEXT_INSET,
                r.y,
                (r.w - RESULT_TEXT_INSET).max(0.0),
                r.h,
            ),
            style: u32::MAX,
            extra_effects: 0,
            colour: self.colour,
            flags: LayoutFlags(LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP),
            hovered_anchor: None,
            slots: &[],
            frame: view.id,
            generation: 0,
        };
        text::frame_text(out, res, &req, view);
    }

    fn text_source(&self) -> TextSource {
        TextSource::Runtime
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        matches!(ev, FrameEvent::Release { inside: true }).then_some(Notify::Activated(view.id))
    }
}

/// The locate flash: a gold outline over its frame (the target's rect grown
/// by [`FLASH_OUTSET`]), fading by [`flash_alpha`] from when it was set.
#[derive(Debug, Default)]
pub struct Flash {
    /// Seconds since it began; `None` when idle.
    pub age: Option<f32>,
}

impl Flash {
    /// Whether it still draws.
    #[must_use]
    pub fn active(&self) -> bool {
        self.age.is_some_and(|t| t < FLASH_FULL + FLASH_FADE)
    }
}

impl Control for Flash {
    fn kind(&self) -> &'static str {
        "options_flash"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, _res: &mut Resources) {
        let Some(age) = self.age.filter(|_| self.active()) else {
            return;
        };
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "0..=1 scaled to a byte"
        )]
        let alpha = (flash_alpha(age) * 255.0).round() as u8;
        let [red, green, blue] = FLASH_COLOUR;
        let colour = [red, green, blue, alpha];
        let outer = view.rect;
        let width = FLASH_WIDTH;
        for edge in [
            Rect::new(outer.x, outer.y, outer.w, width),
            Rect::new(outer.x, outer.y + outer.h - width, outer.w, width),
            Rect::new(outer.x, outer.y, width, outer.h),
            Rect::new(outer.x + outer.w - width, outer.y, width, outer.h),
        ] {
            skin::solid(out, edge, view.scale, colour);
        }
    }

    fn advance(&mut self, _view: &FrameView<'_>, dt: f32) -> Option<Notify> {
        if let Some(t) = self.age.as_mut() {
            *t += dt;
        }
        None
    }

    fn next_tick(&self) -> Option<f32> {
        self.active().then_some(0.0)
    }
}

#[cfg(test)]
mod tests;
