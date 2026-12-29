//! The chat log rows: the newest row at the bottom, older rows above, each a client-composed line
//! drawn through its `StringKey::Wire` string.
//!
//! Each row is multi-line text: the line's **base colour** is the message colour of its type and
//! its **anchor** (the sender's name) the name colour of its type. The text is the template's runs,
//! markup honoured, with every wire run in a slot drawn literally ([`slot_values`]), so a player's
//! `<c=…>` draws as characters (chat text is never interpreted).
//!
//! A row whose string has not landed draws nothing and takes no space, as a
//! client line has no text until its resolve fires; a row whose string
//! failed draws nothing (a `Wire` key has no id to show). A row that has
//! drawn keeps its text while a language switch has it pending (the
//! `strings` module doc's hold).
//!
//! **The band generation is unique per row and per landing**, from one
//! counter the log owns: the rows share one frame, and a request's origin
//! alone repeats as rows scroll (the same collision, one level up).
//!
//! **Timestamps** (the client's timestamp option, [`ChatLogView::set_timestamps`]): a row starts
//! with `[time]` (string `0x187ae`), ARGB `C8FFFFFF`, and a space before the line. Eden builds
//! those runs itself; the time is the line's arrival ([`ChatLine::received`]) at minute resolution,
//! in local time ([`ChatLogView::set_zone`]), with the AM/PM word (`0x660`/`0x661`) when the flags
//! ask for it.
//!
//! The line and its anchor have an outline and shadow ([`ROW_EFFECTS`]), not another font:
//! rows keep the default style; the anchor's mouse-over colour is red
//! ([`ANCHOR_HOVER`]).
//!
//! **The fade**: states 1, 3 and 4 show the history, the others hide it
//! ([`ChatLogView::show_history`]); each row's 18.5 s timer marks it run out and, while the history
//! is hidden, fades it out over 2.5 s.
//!
//! **A click on the sender's name**: the primary button's **press**, not the release, acts, and
//! only while the history shows. A single press starts a whisper to the sender
//! ([`super::ChatWindow::on_notify`]). A double click's second press does not whisper: it targets
//! the player ([`ChatLogView::take_target_name`]); the host does the lookup and the selection.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use eden_client::chat::ChatLine;
use eden_client::chat::channel::colour;
use eden_client::player_stats::{TimeFlags, clock_reading};
use eden_client::template::TemplateType;
use eden_client::ui_art::{AnchorStyle, RichText, RunContent, TextRun};
use eden_client::ui_strings::{StringKey, UiText};

use super::super::screens::loading::faded;
use super::super::strings::{StringState, slot_values};
use super::super::text::{self, LayoutFlags, SlotValue, TextRequest};
use super::super::tree::input::{Swipe, Swipes};
use super::super::widgets::glide::Glide;
use super::super::widgets::scroll_bar::{self, BarLayout, ScrollBar, ScrollRange};
use super::super::widgets::scroll_view::ScrollView;
use super::super::{
    ButtonEvent, Control, CursorKind, DrawList, FrameEvent, FrameView, MouseButton, Notify, Rect,
    Resources, TextSource, Unit,
};
use super::links::LinkAnchor;
use super::{TemplateLink, WebLink};

/// The height a row is measured in before it is placed: any bound above a
/// wrapped chat line's height (`CHAT_LOG_SIZE` rows never sum near it).
const MEASURE_HEIGHT: Unit = 1.0e6;

/// The log scrolls in frame units, as the client's: an event completing a wheel detent glides the
/// view by the default 32 units (`scroll_bar::DEFAULT_INCREMENT`), range `{0, ceil(rows' height)}`,
/// page `round(view height)`, scrolling only while the rows are taller than the view by more than
/// 0.1, one unit past the oldest row. The rows stay bottom-anchored while they fit.
///
/// **The bar** (`scroll_bar::draw_bar`): 16 wide on the right, 4 clear of the rows, shown only with
/// the history and while the rows do not fit; its arrows, track and thumb move the view (line
/// ±[`INCREMENT`], page ±(page − increment), the thumb dragged, a held arrow or track repeating).
/// Leaving the newest row stops the follow; landing on it follows again.
pub(super) const INCREMENT: i32 = scroll_bar::DEFAULT_INCREMENT;

/// A row's text effects: outline and shadow on the line and on its anchor. Not a font: the row
/// keeps the default style.
const ROW_EFFECTS: u32 = text::effect::OUTLINE | text::effect::SHADOW;

/// The anchor's (the sender's name) mouse-over colour, `0xFFFF0000` (red).
const ANCHOR_HOVER: [u8; 4] = [0xff, 0x00, 0x00, 0xff];

/// A row's anchors in the row's colours: the sender's `name` colour, red under
/// the pointer. A marked link's anchors keep the colours its markup names.
fn colour_anchors(anchors: &mut [AnchorStyle], links: &[LinkAnchor], name: [u8; 4]) {
    for (i, anchor) in anchors.iter_mut().enumerate() {
        if !links.iter().any(|l| l.marked && usize::from(l.anchor) == i) {
            anchor.colour = name;
            anchor.hover = ANCHOR_HOVER;
        }
        anchor.effects = ROW_EFFECTS;
    }
}

/// The timestamp's colour, `0xC8FFFFFF` (ARGB; white at alpha 200),
/// as RGBA.
const TIMESTAMP_COLOUR: [u8; 4] = [0xff, 0xff, 0xff, 0xc8];

/// Where a row is drawn: the list, the y of its bottom, and the anchors it adds to.
type DrawAt<'d> = (&'d mut DrawList, Unit, &'d mut Vec<(Rect, RowAnchor)>);

/// What a row last drew: its line, its AM/PM word, the timestamp flags it
/// was composed under, and the band generation (the `strings` module doc's
/// hold: drawn again while a language switch has the line pending).
#[derive(Clone, Debug)]
struct RowText {
    line: Arc<UiText>,
    am_pm: Option<RichText>,
    /// The decoded texts before a link's name (`super::links::TYPE_TEXT`),
    /// empty for a type the row has no link of.
    type_text: [Vec<char>; 2],
    stamp: Option<TimeFlags>,
    generation: u32,
    /// `Strings::landings` when it was composed.
    landings: u64,
}

/// One row: the line, and the band generation it last drew with.
#[derive(Debug)]
struct Row {
    line: ChatLine,
    /// The `Strings` epoch and version last drawn (a string dropped while the
    /// log was closed starts its versions over).
    seen: Cell<Option<[u32; 2]>>,
    generation: Cell<u32>,
    /// `(generation, (width, scale), height)` the row last measured at the
    /// view's full width and beside the bar: frame units; the interface
    /// size's font scale is part of the key. Both are kept: the newest rows
    /// are asked for at both each frame.
    measured: [Cell<Option<(u32, MeasureKey, Unit)>>; 2],
    /// The texts it last drew.
    held: RefCell<Option<Rc<RowText>>>,
}

/// A row measure's width and the scale's pixels per unit and font unit, as
/// bits.
type MeasureKey = [u32; 3];

/// The key of a measure at `rect`'s width in `view`.
const fn measure_key(rect: Rect, view: &FrameView<'_>) -> MeasureKey {
    [
        rect.w.to_bits(),
        view.scale.px_per_unit.to_bits(),
        view.scale.font_unit.to_bits(),
    ]
}

/// The rows a log with its history hidden measures ahead in a frame
/// ([`ChatLogView::measure_ahead`]).
pub(super) const AHEAD_ROWS: usize = 8;

impl Row {
    fn new(line: ChatLine) -> Self {
        Self {
            line,
            seen: Cell::new(None),
            generation: Cell::new(0),
            measured: Default::default(),
            held: RefCell::new(None),
        }
    }

    /// The height it last measured beside the bar (without one nothing
    /// scrolls); `0` before.
    fn height(&self) -> Unit {
        self.measured[1].get().map_or(0.0, |(_, _, h)| h)
    }

    /// Whether its height beside the bar is known under `key` and the
    /// strings' `epoch`, told without asking for its string.
    fn measured_ahead(&self, key: MeasureKey, epoch: u32) -> bool {
        self.seen.get().is_some_and(|[seen, _]| seen == epoch)
            && self.measured[1]
                .get()
                .is_some_and(|(g, k, _)| g == self.generation.get() && k == key)
    }
}

/// The log control. See the module docs.
#[derive(Debug, Default)]
pub struct ChatLogView {
    /// Shown rows, oldest first.
    rows: Vec<Row>,
    /// The view's position, frame units from the top of the rows ([`INCREMENT`]);
    /// `None` until the first draw sizes it.
    bar: RefCell<Option<ScrollBar>>,
    /// The user scrolled away from the newest: new rows do not pull the view
    /// down.
    away: Cell<bool>,
    /// Height of rows evicted from the top since the last draw: the position
    /// moves up by it, so the rows in view stay.
    evicted: Cell<Unit>,
    /// The detent tracker's remainder.
    wheel_acc: f32,
    /// A finger's scrolling.
    glide: Glide,
    /// The bar showed at the last draw (its press and drag hit-test it).
    bar_shown: Cell<bool>,
    /// Where [`Self::measure_ahead`] goes on, rows from the newest.
    ahead: Cell<usize>,
    /// The next band generation any row takes.
    next_generation: Cell<u32>,
    /// Timestamps on: each row starts with its arrival time, formatted so.
    timestamps: Option<TimeFlags>,
    /// The shown history: `None` shows every row; `Some(t)` hides the history since `FILETIME` `t`
    /// ([`Self::show_history`]).
    hidden_since: Option<u64>,
    /// The `FILETIME` the rows' timers are read against ([`Self::set_now`]).
    now: u64,
    /// The local zone, seconds east of UTC ([`Self::set_zone`]).
    zone: i64,
    /// The last draw's anchors and where each is (one per line it covers): a
    /// touch moves the pointer and presses with no draw between, so a press
    /// looks here with its own position.
    anchors: RefCell<Vec<(Rect, RowAnchor)>>,
    /// Where the log was at that draw: its anchors' places are the screen's.
    drawn_at: Cell<[Unit; 2]>,
    /// A clicked sender's name, until [`Self::take_clicked_name`].
    clicked: Option<PlayerName>,
    /// A double-clicked sender's name, until [`Self::take_target_name`].
    target: Option<PlayerName>,
    /// A clicked web link, until [`Self::take_clicked_link`].
    link: Option<WebLink>,
    /// A clicked template link, until [`Self::take_clicked_template`].
    template: Option<TemplateLink>,
    /// GWToolbox's channel colours (`None`: the client's,
    /// `CommType::name_colour` / `message_colour`).
    colours: Option<eden_client::qol::chat_colours::ChatColours>,
    /// GWToolbox's "Chat window font size" index
    /// ([`FONT_STYLES`]).
    font_size: usize,
    /// The skill tables a link's skill code decodes against
    /// ([`Self::set_template_tables`]); none yet: equipment codes only.
    tables: Option<eden_client::skill::SkillData>,
    /// "Open web links from templates" is off ([`Self::set_open_links`]).
    links_closed: bool,
}

/// GWToolbox's "Chat window font size" (`ChatSettings.cpp` 30-31, 85: Default, Large, Larger,
/// Largest), the font ids its log lines take (the default is
/// [`super::super::text::DEFAULT_STYLE`]).
const FONT_STYLES: [u32; 4] = [0, 7, 8, 9];

/// A row's anchor: the row, the anchor's index in its runs, and the
/// cleaned sender's name when it is anchor [`NAME_ANCHOR`].
#[derive(Clone, Debug, PartialEq)]
struct RowAnchor {
    seq: u64,
    index: u16,
    name: Option<PlayerName>,
    /// The address when it is a web link (`super::links`).
    link: Option<WebLink>,
    /// The template when it is a template link (`super::links`).
    template: Option<TemplateLink>,
}

/// A player's name taken from a row: UTF-16 units. Its `Debug` shows no text
/// (redaction).
#[derive(Clone, PartialEq, Eq)]
pub struct PlayerName(Vec<u16>);

impl PlayerName {
    /// The name's units.
    pub fn units(&self) -> &[u16] {
        &self.0
    }
}

impl std::fmt::Debug for PlayerName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PlayerName(..)")
    }
}

/// The anchor whose text is the sender's name (`<a=1>%str1%</a>`).
const NAME_ANCHOR: u32 = 1;

/// The player-name cleanup: the name's words, each
/// with the whitespace before it, up to the first word that starts with `(`
/// or `[` (a guild tag) or the end; whitespace = `\t`..`\r` and space.
fn clean_player_name(units: &[u16]) -> Vec<u16> {
    let space = |u: u16| (0x9..=0xd).contains(&u) || u == 0x20;
    let mut out = Vec::new();
    let mut rest = units;
    loop {
        let lead = rest.iter().take_while(|&&u| space(u)).count();
        let word = rest.get(lead..).unwrap_or_default();
        if matches!(word.first(), None | Some(&(0x28 | 0x5b))) {
            break;
        }
        let end = lead.saturating_add(word.iter().take_while(|&&u| !space(u)).count());
        out.extend_from_slice(rest.get(..end).unwrap_or_default());
        rest = rest.get(end..).unwrap_or_default();
    }
    out
}

/// Anchor `index`'s text in `rich`: its authored runs and filled slots.
fn anchor_text(rich: &RichText, index: u16, slots: &[SlotValue<'_>]) -> Vec<u16> {
    let mut out = Vec::new();
    for run in rich.runs.iter().filter(|r| r.style.anchor == Some(index)) {
        match &run.content {
            RunContent::Text(chars) => {
                for c in chars {
                    let mut buf = [0; 2];
                    out.extend_from_slice(c.encode_utf16(&mut buf));
                }
            }
            RunContent::Slot(n) => {
                if let Some(v) = slots.get(usize::from(*n)) {
                    out.extend(v.literal().encode_utf16());
                }
            }
        }
    }
    out
}

/// A row's timer, 18.5 s from when it is added, in `FILETIME` ticks.
const ROW_LIFE: u64 = 185_000_000;
/// The fade a run-out row takes while the history is hidden (1.0 to 0.0 over 2.5 s), in
/// milliseconds.
const ROW_FADE_MS: u16 = 2_500;
/// `FILETIME` ticks per millisecond.
const TICKS_PER_MS: u64 = 10_000;

/// `[time]` in [`TIMESTAMP_COLOUR`], then a space. The time is template `0x662` "%str1%:%str2%
/// %str3%" with the AM/PM string (`0x660`/`0x661`, hour > 11) when flag 2 is set, else `0x187b3`
/// "%str1%:%str2%"; `am_pm` is that string's text. `received` is local time.
fn timestamp_runs(
    received: u64,
    (flags, colour): (TimeFlags, [u8; 4]),
    am_pm: Option<&RichText>,
) -> Vec<TextRun> {
    let reading = clock_reading(received, flags);
    let mut runs = RichText::from_text(&format!("[{}:{}", reading.hour, reading.minute)).runs;
    // GWToolbox's `show_timestamp_seconds` (Eden's flag,
    // `eden_client::qol::clock`).
    if flags.0 & TimeFlags::SECONDS != 0 {
        let second = eden_client::qol::clock::second_of(received);
        runs.extend(RichText::from_text(&format!(":{second:02}")).runs);
    }
    if let Some(word) = am_pm {
        runs.extend(RichText::from_text(" ").runs);
        runs.extend(word.runs.iter().cloned());
    }
    runs.extend(RichText::from_text("]").runs);
    for run in &mut runs {
        run.style.colour = Some(colour);
    }
    runs.extend(RichText::from_text(" ").runs);
    runs
}

impl ChatLogView {
    /// An empty log.
    pub fn new() -> Self {
        Self::default()
    }

    /// Shows `lines` (oldest first; the model's shown rows). A row already
    /// shown keeps its generation. While the user has scrolled away, the
    /// view stays on the same rows as new ones arrive.
    pub fn set_lines<'a>(&mut self, lines: impl IntoIterator<Item = &'a ChatLine>) {
        let mut old = std::mem::take(&mut self.rows).into_iter().peekable();
        let mut evicted = 0.0;
        for &line in lines {
            while let Some(gone) = old.next_if(|r| r.line.seq < line.seq) {
                evicted += gone.height();
            }
            let row = old
                .next_if(|r| r.line.seq == line.seq)
                .unwrap_or_else(|| Row::new(line));
            self.rows.push(row);
        }
        self.evicted.set(self.evicted.get() + evicted);
    }

    /// Rows start with their arrival time (`Some`, formatted with these flags) or not. A change
    /// re-measures every row.
    pub fn set_timestamps(&mut self, timestamps: Option<TimeFlags>) {
        if self.timestamps != timestamps {
            self.timestamps = timestamps;
            for row in &self.rows {
                row.seen.set(None);
            }
        }
    }

    /// `show` (states 1, 3, 4) draws every row at full alpha and takes the wheel; hidden (0, 2)
    /// keeps only rows whose 18.5 s timer is still running, a row whose timer runs out while hidden
    /// fades out over 2.5 s, and the log takes the mouse on its anchors alone (rows whose timer is
    /// done are hidden).
    pub fn show_history(&mut self, show: bool) {
        if !show {
            self.glide.stop();
        }
        match (show, self.hidden_since) {
            (true, _) => self.hidden_since = None,
            (false, None) => self.hidden_since = Some(self.now),
            (false, Some(_)) => {}
        }
    }

    /// The exe's skill tables, for the template links' skill codes
    /// (`super::links`); taken once, every row then marks again.
    pub fn set_template_tables(&mut self, tables: eden_client::skill::SkillData) {
        if self.tables.is_none() {
            self.tables = Some(tables);
            for row in &self.rows {
                row.seen.set(None);
            }
        }
    }

    /// Whether [`Self::set_template_tables`] has been called.
    pub fn has_template_tables(&self) -> bool {
        self.tables.is_some()
    }

    /// GWToolbox's channel colours (`ChatSettings` rows; read each
    /// frame, every row draws in them at once, as the hooked
    /// `ChatCalcBase*Color` answer every line).
    pub fn set_colours(&mut self, colours: eden_client::qol::chat_colours::ChatColours) {
        if self.colours != Some(colours) {
            self.colours = Some(colours);
            // A new colour is a new band (as a timestamp change).
            for row in &self.rows {
                row.seen.set(None);
            }
        }
    }

    /// GWToolbox's "Open web links from templates" (`openlinks`,
    /// `super::links::Marks::open_links`); a change marks every row again.
    pub fn set_open_links(&mut self, open: bool) {
        if self.links_closed == open {
            self.links_closed = !open;
            for row in &self.rows {
                row.seen.set(None);
            }
        }
    }

    /// The log's lines at `FONT_STYLES[index]`
    /// (clamped); a change re-measures every row.
    pub fn set_font_size(&mut self, index: usize) {
        let index = index.min(FONT_STYLES.len().saturating_sub(1));
        if self.font_size != index {
            self.font_size = index;
            for row in &self.rows {
                row.seen.set(None);
            }
        }
    }

    /// The time now (`FILETIME`, as [`ChatLine::received`]): call each frame.
    pub fn set_now(&mut self, now: u64) {
        self.now = now;
    }

    /// The local zone, seconds east of UTC: a row keeps its arrival in UTC
    /// and its timestamp shows it in local time, as the client's does
    /// whatever the clock shows. A change writes every row's again.
    pub fn set_zone(&mut self, seconds: i64) {
        if self.zone != seconds {
            self.zone = seconds;
            for row in &self.rows {
                row.seen.set(None);
            }
        }
    }

    /// An arrival in local time.
    fn local(&self, received: u64) -> u64 {
        eden_client::qol::clock::local_filetime(received, self.zone)
    }

    /// The [`timestamp_runs`] of a row that arrived at `received` (UTC).
    fn stamp(
        &self,
        received: u64,
        look: (TimeFlags, [u8; 4]),
        am_pm: Option<&RichText>,
    ) -> Vec<TextRun> {
        timestamp_runs(self.local(received), look, am_pm)
    }

    /// The sender's name a click on a row's name anchor took (the log then
    /// notified [`Notify::Activated`]), cleaned as the player-name cleanup;
    /// taken once.
    pub fn take_clicked_name(&mut self) -> Option<PlayerName> {
        self.clicked.take()
    }

    /// The sender's name a double click's second press on a name anchor took
    /// (word 4 non-zero: target the player, no whisper); taken once.
    pub fn take_target_name(&mut self) -> Option<PlayerName> {
        self.target.take()
    }

    /// The web link a click took (`super::links`); taken once.
    pub fn take_clicked_link(&mut self) -> Option<WebLink> {
        self.link.take()
    }

    /// The template link a click took (`super::links`); taken once.
    pub fn take_clicked_template(&mut self) -> Option<TemplateLink> {
        self.template.take()
    }

    /// A row's alpha (see [`Self::show_history`]).
    fn row_opacity(&self, received: u64) -> f32 {
        let Some(since) = self.hidden_since else {
            return 1.0;
        };
        let expiry = received.saturating_add(ROW_LIFE);
        if self.now < expiry {
            return 1.0;
        }
        if expiry < since {
            // Ran out while shown: hidden when the history was hidden.
            return 0.0;
        }
        // `now ≥ expiry` here; TICKS_PER_MS is a non-zero constant.
        let ticks = self.now.saturating_sub(expiry);
        let ms = u16::try_from(ticks.checked_div(TICKS_PER_MS).unwrap_or(0)).unwrap_or(u16::MAX);
        (1.0 - f32::from(ms) / f32::from(ROW_FADE_MS)).max(0.0)
    }

    /// The rows shown, oldest first.
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// Whether no row is shown.
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// How far the view is above the newest row, frame units (`0` follows
    /// the newest), as of the last draw.
    pub fn scroll(&self) -> i32 {
        self.bar
            .borrow()
            .as_ref()
            .map_or(0, |b| b.range().max_pos().saturating_sub(b.pos()))
    }

    /// Glides `units` older (positive) or newer (negative), clamped to the range the last draw
    /// measured.
    pub fn scroll_by(&mut self, units: i32) {
        self.glide.stop();
        let bar = self.bar.get_mut();
        if let Some(b) = bar.as_mut().filter(|b| b.range().can_scroll()) {
            b.inc_pos(units.saturating_neg());
            self.away.set(true);
        }
    }

    /// Whether the user looks at older rows, now that the position moved.
    fn note_away(&self) {
        if let Some(b) = self.bar.borrow().as_ref() {
            self.away.set(b.gliding() || b.pos() < b.range().max_pos());
        }
    }

    /// The view's range for rows `content` high in a view `page` high: `{0, ceil(content)}`, page
    /// `round(page)`; nothing scrolls while the rows fit (+0.1).
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "frame-unit heights, clamped non-negative"
    )]
    fn range(content: Unit, page: Unit) -> ScrollRange {
        if content <= page + scroll_bar::HIDE_SLACK {
            return ScrollRange::new(0, 0, 1);
        }
        ScrollRange::new(
            0,
            content.max(0.0).ceil() as i32,
            page.max(0.0).round() as u32,
        )
    }

    /// Whether the bar showed at the last draw (tests).
    #[cfg(test)]
    pub(super) fn shows_bar(&self) -> bool {
        self.bar_shown.get()
    }

    /// Every row's band generation now, oldest first (tests).
    #[cfg(test)]
    pub(super) fn generations(&self, res: &mut Resources) -> Vec<u32> {
        self.rows
            .iter()
            .map(|row| {
                let strings = res.strings();
                self.generation(row, [strings.epoch(), strings.version(row.line.key())])
            })
            .collect()
    }

    /// The template types of `row`'s links (`super::links`), each once.
    fn link_kinds(&self, row: &Row, line: &UiText) -> Vec<TemplateType> {
        if !super::links::channel_links(row.line.comm) {
            return Vec::new();
        }
        let kind_of = |code: &str| super::links::kind_of(code, self.tables.as_ref());
        super::links::kinds(line.rich(), &slot_values(line), &kind_of)
    }

    /// A row's band generation: a fresh one from the log's counter whenever
    /// its strings' epoch or version moved.
    fn generation(&self, row: &Row, seen: [u32; 2]) -> u32 {
        if row.seen.get() != Some(seen) {
            row.seen.set(Some(seen));
            let next = self.next_generation.get().wrapping_add(1);
            self.next_generation.set(next);
            row.generation.set(next);
        }
        row.generation.get()
    }
}

impl Control for ChatLogView {
    fn kind(&self) -> &'static str {
        "chat_log"
    }

    fn text_source(&self) -> TextSource {
        if self.rows.is_empty() {
            TextSource::None
        } else {
            TextSource::Runtime
        }
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        // The view's size: with the bar, the rows take the
        // width left of it and its gap. The newest rows that fill the view
        // tell whether all fit: no older one is measured at the full width.
        let full = view.rect;
        let narrow = Rect {
            w: (full.w - scroll_bar::BAR_WIDTH - scroll_bar::CONTENT_GAP).max(0.0),
            ..full
        };
        let mut filled = 0.0;
        let bar_shown = self.hidden_since.is_none()
            && !self.heights(view, full, res).all(|(_, h)| {
                filled += h;
                filled <= full.h + scroll_bar::HIDE_SLACK
            });
        self.bar_shown.set(bar_shown);
        let rect = if bar_shown { narrow } else { full };
        let heights: Vec<(&Row, Unit)> = self.heights(view, rect, res).collect();
        let content = heights.iter().map(|&(_, h)| h).sum();
        let offset = self.sync_bar(content, rect.h);
        if bar_shown && let Some(bar) = self.bar.borrow().as_ref() {
            let at = ScrollView::bar_rect(view.rect);
            scroll_bar::draw_bar(bar, bar.range(), at, view.scale, out, res);
        }
        let mut bottom = rect.y + rect.h + offset;
        self.drawn_at.set([view.rect.x, view.rect.y]);
        let mut anchors = self.anchors.borrow_mut();
        anchors.clear();
        for (row, h) in heights {
            if bottom <= rect.y {
                break;
            }
            bottom -= h;
            if bottom >= rect.y + rect.h {
                continue;
            }
            self.lay_row(row, view, rect, res, Some((out, bottom, &mut anchors)));
        }
        if self.hidden_since.is_some() {
            self.measure_ahead(view, narrow, res);
        }
    }

    /// Hidden history: a name or a link still takes the click, the rest of the
    /// rows lets it through to the world.
    fn hit_test(&self, local: [Unit; 2], _size: [Unit; 2]) -> bool {
        let [x, y] = self.drawn_at.get();
        self.hidden_since.is_none() || self.on_anchor([x + local[0], y + local[1]])
    }

    /// The hand over a name or a link.
    fn cursor_at(&self, p: [Unit; 2]) -> Option<CursorKind> {
        self.on_anchor(p).then_some(CursorKind::HAND)
    }

    /// Hidden history: the wheel is the camera's, over a link too.
    fn takes_wheel(&self) -> bool {
        self.hidden_since.is_none()
    }

    /// A press on the bar (an arrow, the track, the thumb), its drag and release
    /// (`scroll_bar::ScrollBar`).
    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        let shown = self.bar_shown.get() && self.hidden_since.is_none();
        let at = ScrollView::bar_rect(view.rect);
        let bar = self.bar.get_mut().as_mut()?;
        if !shown {
            bar.release();
            return None;
        }
        let layout = BarLayout::new(at.h, bar.range());
        let action = match ev {
            // Press is frame-local, Drag absolute.
            FrameEvent::Press(p) => {
                if view.rect.x + p[0] < at.x {
                    return None;
                }
                self.glide.stop();
                bar.press(&layout, view.rect.y + p[1] - at.y)
            }
            FrameEvent::Drag(p) => {
                let on_bar = p[0] >= at.x && p[0] < at.x + at.w;
                let y = if on_bar || bar.held() == Some(scroll_bar::Part::Thumb) {
                    p[1] - at.y
                } else {
                    -1.0
                };
                bar.drag(&layout, y)
            }
            FrameEvent::Release { .. } => {
                bar.release();
                None
            }
            FrameEvent::Enter | FrameEvent::Leave => None,
        };
        if let Some(a) = action {
            scroll_bar::apply_action(bar, INCREMENT, a);
            self.away
                .set(bar.gliding() || bar.pos() < bar.range().max_pos());
        }
        None
    }

    /// A primary press on a name anchor (module docs): a single press whispers, a double
    /// click's second press targets. In a hidden history too.
    fn button(&mut self, view: &FrameView<'_>, ev: ButtonEvent) -> Option<Notify> {
        if ev.button != MouseButton::Primary || !ev.pressed {
            return None;
        }
        let at = [view.rect.x + ev.pos[0], view.rect.y + ev.pos[1]];
        let hot = self
            .anchors
            .borrow()
            .iter()
            .find(|(r, _)| r.hit(at))
            .map(|(_, a)| a.clone())?;
        if let Some(template) = hot.template {
            // Every press, a double click's second too (a template anchor ignores the click count).
            self.template = Some(template);
            return Some(Notify::Activated(view.id));
        }
        if let Some(link) = hot.link {
            // One open per click: a double click's second press opens nothing.
            if ev.double {
                return None;
            }
            self.link = Some(link);
            return Some(Notify::Activated(view.id));
        }
        let name = hot.name?;
        if ev.double {
            self.target = Some(name);
        } else {
            self.clicked = Some(name);
        }
        Some(Notify::Activated(view.id))
    }

    /// The rows follow a finger that is not on the bar.
    fn swipes(&self, view: &FrameView<'_>, p: [Unit; 2]) -> Swipes {
        if !self.bar_shown.get() || self.hidden_since.is_some() {
            Swipes::No
        } else if ScrollView::bar_rect(view.rect).hit(p) {
            Swipes::Bar
        } else {
            Swipes::Down
        }
    }

    fn swipe(&mut self, _view: &FrameView<'_>, ev: Swipe) -> bool {
        let Some(bar) = self.bar.get_mut().as_mut() else {
            return false;
        };
        let ran = self.glide.swipe(ev, 1.0, |n| bar.go(n));
        self.note_away();
        ran
    }

    /// The wheel: one `INCREMENT` per event that completes a detent, up (older) for a turn away
    /// from the user.
    fn wheel(&mut self, _view: &FrameView<'_>, delta: f32) -> bool {
        if self.hidden_since.is_some() {
            return false;
        }
        let d = scroll_bar::detent(&mut self.wheel_acc, delta * scroll_bar::WHEEL_DETENT);
        if d > 0.0 {
            self.scroll_by(INCREMENT);
        } else if d < 0.0 {
            self.scroll_by(INCREMENT.saturating_neg());
        }
        delta != 0.0
    }

    /// The glide and a held part's repeat; landing on the newest follows new rows again.
    fn advance(&mut self, view: &FrameView<'_>, dt: f32) -> Option<Notify> {
        if self.glide.runs()
            && let Some(bar) = self.bar.get_mut().as_mut()
        {
            self.glide.advance(dt, 1.0, |n| bar.go(n));
            self.note_away();
        }
        if let Some(bar) = self.bar.get_mut().as_mut()
            && (bar.gliding() || bar.held().is_some())
        {
            let layout = BarLayout::new(view.rect.h, bar.range());
            for action in bar.advance(&layout, dt) {
                scroll_bar::apply_action(bar, INCREMENT, action);
            }
            if !bar.gliding() {
                self.away.set(bar.pos() < bar.range().max_pos());
            }
        }
        None
    }

    fn next_tick(&self) -> Option<f32> {
        let bar = self.bar.borrow();
        let moves = |b: &ScrollBar| b.gliding() || b.held().is_some();
        (self.glide.runs() || bar.as_ref().is_some_and(moves)).then_some(0.0)
    }
}

impl ChatLogView {
    /// Whether an anchor of the last draw is at `p`.
    fn on_anchor(&self, p: [Unit; 2]) -> bool {
        self.anchors.borrow().iter().any(|(r, _)| r.hit(p))
    }

    /// Every shown row's height at `rect`'s width, newest first; a pending
    /// row, or one hidden with the history, takes no space.
    fn heights(
        &self,
        view: &FrameView<'_>,
        rect: Rect,
        res: &mut Resources,
    ) -> impl Iterator<Item = (&Row, Unit)> {
        self.rows
            .iter()
            .rev()
            .filter(|row| self.row_opacity(row.line.received) > 0.0)
            .filter_map(move |row| Some((row, self.row_height(row, view, rect, res)?)))
    }

    /// Measures up to [`AHEAD_ROWS`] rows whose height at `rect`'s width is
    /// not known, newest first, so the history opens with its rows measured:
    /// all of them in the opening frame took too long. A row still waiting
    /// for its string is asked for again in the next round, which starts at
    /// the newest.
    fn measure_ahead(&self, view: &FrameView<'_>, rect: Rect, res: &mut Resources) {
        let (key, epoch) = (measure_key(rect, view), res.strings().epoch());
        let rows = self.rows.iter().rev().enumerate().skip(self.ahead.get());
        let mut unknown = rows.filter(|(_, row)| !row.measured_ahead(key, epoch));
        for (_, row) in unknown.by_ref().take(AHEAD_ROWS) {
            self.row_height(row, view, rect, res);
        }
        self.ahead.set(unknown.next().map_or(0, |(at, _)| at));
    }

    /// The bar's range for `content` rows in a view `page` high: moves the position up by the rows
    /// evicted from the top, follows the newest unless the user scrolled away, and returns how far
    /// the view is above the newest row (whole units).
    fn sync_bar(&self, content: Unit, page: Unit) -> Unit {
        let range = Self::range(content, page);
        let mut slot = self.bar.borrow_mut();
        let bar = slot.get_or_insert_with(|| ScrollBar::new(range));
        let evicted = self.evicted.replace(0.0);
        if evicted > 0.0 && self.away.get() {
            #[expect(
                clippy::cast_possible_truncation,
                reason = "frame-unit heights of at most CHAT_LOG_SIZE rows"
            )]
            let up = evicted.round() as i32;
            bar.set_pos(bar.pos().saturating_sub(up));
        }
        bar.set_range(range);
        if !self.away.get() || !range.can_scroll() {
            bar.set_pos(range.max_pos());
            self.away.set(false);
        }
        #[expect(
            clippy::cast_precision_loss,
            reason = "a frame-unit offset, exact in f32 below 2^24"
        )]
        let above = range.max_pos().saturating_sub(bar.pos()).max(0) as f32;
        above
    }

    /// What a row draws (its line and AM/PM word) and the band generation,
    /// whose version is the line's plus the word's. While either is pending
    /// the row's held texts, if they were composed under the current
    /// timestamp flags (the `strings` module doc's hold); `None` before its
    /// first draw, or when either failed.
    fn row_text(&self, row: &Row, res: &mut Resources) -> Option<Rc<RowText>> {
        let held = || {
            row.held
                .borrow()
                .clone()
                .filter(|h| h.stamp == self.timestamps)
        };
        let key = row.line.key();
        let line = match res.strings().get(key) {
            StringState::Ready(line) => line,
            StringState::Pending => return held(),
            StringState::Failed(_) => {
                *row.held.borrow_mut() = None;
                return None;
            }
        };
        // Nothing landed and no setting moved since it was composed. (The
        // line is asked for above in any case: an unasked string is dropped.)
        let landings = res.strings().landings();
        if row.seen.get().is_some()
            && let Some(same) = held().filter(|h| h.landings == landings)
        {
            return Some(same);
        }
        let mut version = res.strings().version(key);
        let mut am_pm = None;
        if let Some(id) = self
            .timestamps
            .and_then(|flags| clock_reading(self.local(row.line.received), flags).am_pm)
        {
            let word = StringKey::Id(id);
            match res.strings().get(word) {
                StringState::Ready(text) => am_pm = Some(text.rich().clone()),
                StringState::Pending => return held(),
                StringState::Failed(_) => return None,
            }
            version = version.wrapping_add(res.strings().version(word));
        }
        // A link's type text is part of the row as the AM/PM word is.
        let mut type_text: [Vec<char>; 2] = Default::default();
        for kind in self.link_kinds(row, &line) {
            let i = super::links::type_index(kind);
            let (Some(&id), Some(slot)) = (super::links::TYPE_TEXT.get(i), type_text.get_mut(i))
            else {
                continue;
            };
            let word = StringKey::Id(id);
            match res.strings().get(word) {
                StringState::Ready(text) => {
                    *slot = super::super::strings::plain_text(&text).chars().collect();
                }
                StringState::Pending => return held(),
                StringState::Failed(_) => {}
            }
            version = version.wrapping_add(res.strings().version(word));
        }
        let text = Rc::new(RowText {
            line,
            am_pm,
            type_text,
            stamp: self.timestamps,
            generation: self.generation(row, [res.strings().epoch(), version]),
            landings,
        });
        *row.held.borrow_mut() = Some(Rc::clone(&text));
        Some(text)
    }

    /// A row's height at `rect`'s width: the last measure while its
    /// generation, the width and the scale hold, else measured now.
    fn row_height(
        &self,
        row: &Row,
        view: &FrameView<'_>,
        rect: Rect,
        res: &mut Resources,
    ) -> Option<Unit> {
        let generation = self.row_text(row, res)?.generation;
        let key = measure_key(rect, view);
        let [full, narrow] = &row.measured;
        let measured = if rect.w < view.rect.w { narrow } else { full };
        if let Some((g, k, h)) = measured.get()
            && g == generation
            && k == key
        {
            return Some(h);
        }
        let h = self.lay_row(row, view, rect, res, None)?;
        measured.set(Some((generation, key, h)));
        Some(h)
    }

    /// Composes a row's request at `rect`'s left and width and measures it;
    /// with `draw`, also draws it with its bottom at the given y and adds its
    /// anchors. Returns its height.
    fn lay_row(
        &self,
        row: &Row,
        view: &FrameView<'_>,
        rect: Rect,
        res: &mut Resources,
        draw: Option<DrawAt<'_>>,
    ) -> Option<Unit> {
        // The AM/PM word is part of the row's one composed string: the row
        // waits for it as for the line.
        let composed = self.row_text(row, res)?;
        let comm = row.line.comm;
        let mut rich = composed.line.rich().clone();
        let (name_argb, message_argb) = self
            .colours
            .as_ref()
            .map_or((comm.name_colour(), comm.message_colour()), |c| {
                (c.name_colour(comm), c.message_colour(comm))
            });
        let mut slots = slot_values(&composed.line);
        let kind_of = |code: &str| super::links::kind_of(code, self.tables.as_ref());
        let marks = super::links::Marks {
            kind_of: &kind_of,
            type_text: &composed.type_text,
            base: colour::rgba(message_argb),
            client: super::links::channel_links(comm),
            open_links: !self.links_closed,
        };
        let links = super::links::link(&mut rich, &mut slots, &marks);
        // Not before the links: its bracket is no link's.
        if let Some(flags) = composed.stamp {
            // GWToolbox's `timestamps_color` when set.
            let colour = self
                .colours
                .as_ref()
                .map_or(TIMESTAMP_COLOUR, |c| colour::rgba(c.timestamp));
            let am_pm = composed.am_pm.as_ref();
            let mut runs = self.stamp(row.line.received, (flags, colour), am_pm);
            runs.append(&mut rich.runs);
            rich.runs = runs;
        }
        let name = colour::rgba(name_argb);
        colour_anchors(&mut rich.anchors, &links, name);
        let mut req = TextRequest {
            text: &rich,
            rect: Rect::new(rect.x, rect.y, rect.w, MEASURE_HEIGHT),
            style: FONT_STYLES.get(self.font_size).copied().unwrap_or(0),
            extra_effects: ROW_EFFECTS,
            colour: Some(colour::rgba(message_argb)),
            flags: LayoutFlags(0),
            hovered_anchor: None,
            slots: &slots,
            frame: view.id,
            generation: composed.generation,
        };
        let [_, h] = text::measure(res, &req, view.scale);
        let Some((out, bottom, anchors)) = draw else {
            return Some(h);
        };
        req.rect = Rect::new(rect.x, bottom, rect.w, h);
        // The anchor under the pointer draws in its hover colour.
        if let Some(p) = view.pointer.filter(|p| req.rect.hit(*p))
            && !rich.anchors.is_empty()
        {
            req.hovered_anchor = text::anchors(out, res, &req, view.scale).anchor_at(p);
        }
        let opacity = self.row_opacity(row.line.received);
        let mut drawn = text::TextLayout::default();
        faded(opacity, out, |out| {
            drawn = text::frame_text(out, res, &req, view);
        });
        anchors.extend(drawn.anchors.into_iter().map(|(index, at)| {
            let found = links.iter().find(|l| l.anchor == index);
            let anchor = RowAnchor {
                seq: row.line.seq,
                index,
                name: rich
                    .anchors
                    .get(usize::from(index))
                    .filter(|a| a.id == Some(NAME_ANCHOR))
                    .map(|_| PlayerName(clean_player_name(&anchor_text(&rich, index, &slots)))),
                link: found.and_then(|l| l.web.clone()),
                template: found.and_then(|l| l.template.clone()),
            };
            (at, anchor)
        }));
        Some(h)
    }
}

#[cfg(test)]
mod qol_tests {
    use eden_client::player_stats::TimeFlags;
    use eden_client::ui_art::RunContent;

    use super::{ANCHOR_HOVER, AnchorStyle, LinkAnchor, colour_anchors, timestamp_runs};

    /// The sender's name turns red under the pointer, a template link's name
    /// lighter as its markup says, not red. **Fails if** every anchor takes the
    /// row's own colours.
    #[test]
    fn a_marked_link_keeps_its_own_colour_under_the_pointer() {
        let own = AnchorStyle {
            colour: [0xe0, 0xe0, 0xe0, 0xff],
            hover: [0xfe, 0xfe, 0xfe, 0xff],
            id: None,
            effects: 0,
        };
        let link = LinkAnchor {
            anchor: 1,
            web: None,
            marked: true,
            template: None,
        };
        let mut anchors = [own; 2];
        let name = [1, 2, 3, 0xff];
        colour_anchors(&mut anchors, &[link], name);
        let seen = anchors.map(|a| (a.colour, a.hover));
        assert_eq!(seen, [(name, ANCHOR_HOVER), (own.colour, own.hover)]);
    }

    /// A log taller than 32767 units scrolled to its top reports the whole
    /// depth above the newest row. Fails if the offset is clamped to `i16`:
    /// the view stops at 32767 and the oldest rows cannot be reached.
    #[test]
    #[allow(clippy::float_cmp, reason = "whole frame units, exact")]
    fn a_log_deeper_than_32767_units_scrolls_to_its_top() {
        let log = super::ChatLogView::new();
        assert_eq!(log.sync_bar(40_000.0, 100.0), 0.0, "follows the newest");
        log.away.set(true);
        if let Some(bar) = log.bar.borrow_mut().as_mut() {
            bar.set_pos(0);
        }
        // `max_pos` is `content - page + 1`.
        assert_eq!(log.sync_bar(40_000.0, 100.0), 39_901.0);
    }

    /// The stamp is local time, over midnight too. Fails if a row shows its
    /// arrival's UTC time.
    #[test]
    fn a_timestamp_shows_local_time() {
        let mut log = super::ChatLogView::new();
        // 23:02 UTC of a day.
        let received = (100 * 86_400 + 23 * 3600 + 2 * 60) * 10_000_000_u64;
        for (zone, want) in [(0, "[23:02] "), (7200, "[01:02] "), (-12_600, "[19:32] ")] {
            log.set_zone(zone);
            let flags = TimeFlags(TimeFlags::H24 | TimeFlags::PAD);
            let text: String = log
                .stamp(received, (flags, super::TIMESTAMP_COLOUR), None)
                .iter()
                .filter_map(|r| match &r.content {
                    RunContent::Text(c) => Some(c.iter().collect::<String>()),
                    RunContent::Slot(_) => None,
                })
                .collect();
            assert_eq!(text, want);
        }
    }

    /// GWToolbox's 24 h / seconds timestamp, `[13:05:09] `.
    #[test]
    fn the_seconds_follow_the_minutes() {
        let t = (13 * 3600 + 5 * 60 + 9) * 10_000_000_u64;
        let text = |flags| -> String {
            timestamp_runs(t, (TimeFlags(flags), super::TIMESTAMP_COLOUR), None)
                .iter()
                .filter_map(|r| {
                    if let RunContent::Text(c) = &r.content {
                        Some(c.iter().collect::<String>())
                    } else {
                        None
                    }
                })
                .collect()
        };
        let base = TimeFlags::PAD | TimeFlags::H24;
        assert_eq!(text(base), "[13:05] ");
        assert_eq!(text(base | TimeFlags::SECONDS), "[13:05:09] ");
    }

    /// GWToolbox's `timestamps_color` paints the bracketed time, not the
    /// space after it. **Fails if** the colour handed in is ignored.
    #[test]
    fn the_timestamp_takes_its_colour() {
        let red = [0xff, 0, 0, 0xff];
        let runs = timestamp_runs(0, (TimeFlags(TimeFlags::H24), red), None);
        let (last, stamp) = runs.split_last().expect("runs");
        assert!(stamp.iter().all(|r| r.style.colour == Some(red)));
        assert_ne!(last.style.colour, Some(red), "the space after");
    }
}
