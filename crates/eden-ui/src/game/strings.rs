//! The UI's view of client strings: a store of [`StringKey`] states that
//! controls read while drawing.
//!
//! A control names what it shows by a `Copy` [`StringKey`] and asks
//! [`Strings::get`] for its [`StringState`]. The first ask for an unknown key
//! queues it; the queue leaves the frame in `GameFrame.string_requests`, the
//! composition root hands it to `eden_client::ui_strings::StringService`, and
//! each result comes back through [`Strings::land`], tagged with the language
//! epoch it was resolved under. The client does the same thing asynchronously
//! (a request, then a callback).
//!
//! What the three states draw:
//! - [`StringState::Pending`]: nothing, and no space reserved, as in the
//!   client.
//! - [`StringState::Ready`]: the text.
//! - [`StringState::Failed`]: the id as digits ([`id_digits`]).
//!   Never an English fallback.
//!
//! **A band is never keyed by text.** A control keeps a [`TextSlot`], whose
//! [`TextSlot::generation`] is monotonic and moves whenever the store's
//! version for the key moves (`own ^ version` collides).
//!
//! **The hold (OURS, a deliberate deviation).** Once a slot
//! has drawn, it keeps that text and the generation it drew it with; while
//! its key is `Pending` — a new key from [`TextSlot::set_key`] (a counter, a
//! name), or every key after a language switch — [`shown`] draws the held
//! text until the new key lands. The client's pending window is ~0 frames
//! (its resolve is effectively synchronous); Eden's is at least one (drained
//! at frame end, resolved on the `ui-strings` worker, landed in a later
//! frame), which without the hold blanks a changing string for a frame. A
//! slot's first show still draws nothing while pending (the multi-line text control rule
//! above). A failed `Wire` key drops the held text and draws nothing. A
//! held `Wire` text outlives its handle's [`Strings::release`] until the
//! slot's new key lands or the slot drops (the line moves by that).
//! A control that updates its text keeps its slot and calls `set_key`
//! (or [`TextSlot::renew`] where it rebuilds a row): a fresh slot has no
//! held text.
//!
//! **`Eden` keys resolve inline.** [`Strings::get`] resolves a
//! `StringKey::Eden` the frame it is asked (`eden_client::eden_text`: no file
//! to load) in the language [`Strings::set_language`] named, so Eden's own
//! strings are never pending.
//!
//! This module holds no text of its own and never logs: a resolved string
//! exists here only inside `eden_client::ui_strings::UiText`, whose `Debug`
//! prints `UiText { .. }`.
//!
//! **`Wire` keys.** A server string (a chat line)
//! is a `StringKey::Wire`. Its wire runs are `ParamText`s, and
//! [`slot_values`] is the one place they become `SlotValue::Glyphs`;
//! [`plain_text`] the one place they become a `String`, for the desktop
//! notification and for `/quest`'s party-chat lines (`super::quest_ping`). A
//! failed `Wire` key draws nothing. [`Strings::release`] ends its retention
//! when the owning panel drops the row.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::Arc;

use eden_client::ui_art::{Break, RichText, RunContent, RunStyle, TextRun};
use eden_client::ui_strings::{
    FETCH_RETRY, Landed, Language, StringError, StringKey, UiText, WireHandle,
};

use super::text::SlotValue;

/// What a key shows now.
#[derive(Clone, Debug)]
pub enum StringState {
    /// Asked for, not landed. Draws nothing.
    Pending,
    /// Resolved.
    Ready(Arc<UiText>),
    /// Resolution failed. An `Id`/`Numbered` key draws [`id_digits`].
    Failed(StringError),
}

/// Broadcast (`Tree::broadcast`) when a key lands. Only controls that size to
/// their text subscribe; drawing needs no subscription.
#[derive(Clone, Copy, Debug)]
pub struct TextLanded {
    /// The key that landed.
    pub key: StringKey,
}

/// Broadcast after a language switch.
#[derive(Clone, Copy, Debug)]
pub struct LanguageChanged;

/// Seconds a key may go unasked before `Strings::end_frame` drops it: 600
/// frames at 60 Hz. A bound on retention, not a measured working set.
pub const SWEEP_AFTER: f64 = 10.0;

/// Entries the store keeps at most; past it, the least recently asked go first.
pub const MAX_ENTRIES: usize = 8192;

/// Client string 0: absent from every language's table (a size-6 record;
/// none of the 12 holds it), so asking
/// for it would fail and draw "0". Controls use it as "nothing yet" (a name
/// before it lands, a label before its key is set).
pub const NOTHING_ID: u32 = 0;

/// [`NOTHING_ID`] as a key: ready at once, empty, never requested.
pub const NOTHING: StringKey = StringKey::Id(NOTHING_ID);

#[derive(Debug)]
struct Entry {
    state: StringState,
    /// Bumps on every land and invalidate.
    version: u32,
    /// The frame it was last asked for in.
    asked: u64,
    /// The time it was last asked at, seconds ([`Strings::end_frame`]'s clock).
    asked_at: f64,
    /// In `requests` or sent, under the current epoch.
    queued: bool,
    /// When a key whose text file was not served is asked for again
    /// (`asked_at`'s clock).
    retry_at: Option<f64>,
}

/// The most landed strings kept between two takes.
const LANDED_LOG_MAX: usize = 1024;

/// The store: key → state and version, the request queue, the epoch.
#[derive(Debug, Default)]
pub struct Strings {
    entries: HashMap<StringKey, Entry>,
    requests: Vec<StringKey>,
    epoch: u32,
    frame: u64,
    /// The frame times summed, seconds.
    clock: f64,
    /// What `Eden` keys resolve in; `None` = English.
    language: Option<Language>,
    /// The client strings landed since the last
    /// [`Strings::take_landed`], while recording (the Info window's "Async
    /// Str Log"); `None`: not recording. A wire text (a name, a chat line)
    /// is never kept.
    landed_log: Option<Vec<(u32, String)>>,
    /// Bumped whenever a key's state may have changed (a
    /// result landed, the language switched).
    landings: u64,
    /// Eden strings the client's own text replaces, by language
    /// ([`Strings::set_eden_name`]).
    eden_names: HashMap<(eden_client::eden_text::EdenText, Language), String>,
}

impl Strings {
    /// [`Self::landings`]' count: a run drawn while a string
    /// was pending is tried again only once it changed.
    #[must_use]
    pub const fn landings(&self) -> u64 {
        self.landings
    }

    /// Starts (`true`) or stops recording the landed
    /// client strings.
    pub fn record_landed(&mut self, on: bool) {
        match (on, self.landed_log.is_some()) {
            (true, false) => self.landed_log = Some(Vec::new()),
            (false, true) => self.landed_log = None,
            _ => {}
        }
    }

    /// The client strings landed since the last call
    /// (string id, text), while recording.
    pub fn take_landed(&mut self) -> Vec<(u32, String)> {
        self.landed_log.as_mut().map_or_default(std::mem::take)
    }

    /// The key's state. An unknown key, or one a language switch returned to
    /// `Pending`, is queued for the composition root; an `Eden` key is
    /// resolved here instead, so it is never `Pending`.
    pub fn get(&mut self, key: StringKey) -> StringState {
        let (frame, clock) = (self.frame, self.clock);
        let language = self.language.unwrap_or(Language::ENGLISH);
        let entry = self.entries.entry(key).or_insert(Entry {
            state: StringState::Pending,
            version: 0,
            asked: frame,
            asked_at: clock,
            queued: false,
            retry_at: None,
        });
        entry.asked = frame;
        entry.asked_at = clock;
        // It shows as failed until the second answer.
        if entry.retry_at.is_some_and(|at| clock >= at) {
            entry.retry_at = None;
            entry.queued = true;
            self.requests.push(key);
        }
        if matches!(entry.state, StringState::Pending) && !entry.queued {
            if key == NOTHING || key == StringKey::Plain(NOTHING_ID) {
                entry.state = StringState::Ready(Arc::new(UiText::from_rich(RichText::default())));
                entry.version = entry.version.wrapping_add(1);
            } else if let StringKey::Eden { text, num } = key {
                let named = num
                    .is_none()
                    .then(|| self.eden_names.get(&(text, language)))
                    .flatten();
                let resolved = named.map_or_else(
                    || eden_client::eden_text::resolve(text, num, language),
                    Clone::clone,
                );
                entry.state =
                    StringState::Ready(Arc::new(UiText::from_rich(RichText::from_text(&resolved))));
                entry.version = entry.version.wrapping_add(1);
            } else {
                entry.queued = true;
                self.requests.push(key);
            }
        }
        entry.state.clone()
    }

    /// Shows `name`, the client's own text (a consumable's name decoded from
    /// its item), for Eden string `text` in `language` in place of Eden's
    /// table line. In the current language a held entry changes at once,
    /// so what shows it redraws. An empty name is ignored.
    pub fn set_eden_name(
        &mut self,
        text: eden_client::eden_text::EdenText,
        language: Language,
        name: &str,
    ) {
        if name.is_empty()
            || self
                .eden_names
                .get(&(text, language))
                .is_some_and(|n| n == name)
        {
            return;
        }
        self.eden_names.insert((text, language), name.to_owned());
        if language == self.language()
            && let Some(entry) = self.entries.get_mut(&StringKey::Eden { text, num: None })
        {
            entry.state =
                StringState::Ready(Arc::new(UiText::from_rich(RichText::from_text(name))));
            entry.version = entry.version.wrapping_add(1);
            self.landings = self.landings.wrapping_add(1);
        }
    }

    /// The language `Eden` keys resolve in from the next ask; pair it with
    /// [`Strings::invalidate_all`] on a switch.
    pub fn set_language(&mut self, language: Language) {
        self.language = Some(language);
    }

    /// The language `Eden` keys resolve in (English until set).
    pub fn language(&self) -> Language {
        self.language.unwrap_or(Language::ENGLISH)
    }

    /// The key's version: `0` for a key the store does not hold.
    pub fn version(&self, key: StringKey) -> u32 {
        self.entries.get(&key).map_or(0, |e| e.version)
    }

    /// A result from the service. One from another epoch, or for a key the
    /// store no longer holds, is dropped.
    pub fn land(&mut self, landed: Landed) {
        if landed.epoch != self.epoch {
            return;
        }
        let Some(entry) = self.entries.get_mut(&landed.key) else {
            return;
        };
        if let (Some(log), Ok(text), Some(id)) = (
            self.landed_log.as_mut(),
            landed.result.as_ref(),
            landed.key.table_id(),
        ) && log.len() < LANDED_LOG_MAX
        {
            log.push((id, plain_text(text)));
        }
        entry.retry_at = matches!(landed.result, Err(StringError::NotServed))
            .then(|| self.clock + FETCH_RETRY.as_secs_f64());
        entry.state = match landed.result {
            Ok(text) => StringState::Ready(text),
            Err(error) => StringState::Failed(error),
        };
        entry.version = entry.version.wrapping_add(1);
        entry.queued = false;
        self.landings = self.landings.wrapping_add(1);
    }

    /// The language switch: every key returns to `Pending` with its version
    /// bumped and is asked for again on its next draw. Results tagged with an
    /// older epoch are dropped from now on.
    pub fn invalidate_all(&mut self, epoch: u32) {
        self.epoch = epoch;
        self.landings = self.landings.wrapping_add(1);
        self.requests.clear();
        for entry in self.entries.values_mut() {
            entry.state = StringState::Pending;
            entry.version = entry.version.wrapping_add(1);
            entry.queued = false;
            entry.retry_at = None;
        }
    }

    /// The epoch results must carry to land.
    pub fn epoch(&self) -> u32 {
        self.epoch
    }

    /// Ends a frame that took `dt` seconds: keys unasked for [`SWEEP_AFTER`]
    /// are dropped, then the least recently asked past [`MAX_ENTRIES`].
    pub(crate) fn end_frame(&mut self, dt: f32) {
        let now = self.frame;
        let clock = self.clock;
        self.entries.retain(|_, e| clock - e.asked_at < SWEEP_AFTER);
        self.clock = clock + f64::from(dt.max(0.0));
        if self.entries.len() > MAX_ENTRIES {
            let mut asked: Vec<u64> = self.entries.values().map(|e| e.asked).collect();
            asked.sort_unstable();
            let excess = self.entries.len().saturating_sub(MAX_ENTRIES);
            if let Some(&cut) = asked.get(excess) {
                self.entries.retain(|_, e| e.asked >= cut);
            }
        }
        self.frame = now.saturating_add(1);
    }

    /// The keys queued since the last call, for `GameFrame.string_requests`.
    pub(crate) fn drain_requests(&mut self) -> Vec<StringKey> {
        std::mem::take(&mut self.requests)
    }
}

/// What a control keeps per shown key: the store version it last drew and a
/// **monotonic** band generation, which increments whenever that version
/// differs or the key changes. It never returns an earlier value, so a band
/// cached under an old generation is never looked up again.
/// It also holds the last text it drew, with that text's generation, which
/// [`shown`] draws while the key is pending (the module doc's hold).
#[derive(Debug)]
pub struct TextSlot {
    key: StringKey,
    seen: Cell<Option<u32>>,
    generation: Cell<u32>,
    held: RefCell<Option<(Shown, u32)>>,
}

impl TextSlot {
    /// A slot showing `key`. It holds nothing yet: its first show draws
    /// nothing until the key lands.
    pub fn new(key: StringKey) -> Self {
        Self {
            key,
            seen: Cell::new(None),
            generation: Cell::new(0),
            held: RefCell::new(None),
        }
    }

    /// `old`'s slot moved to `key`: a control that rebuilds a row on every
    /// update keeps the old row's held text and generation this way. `None`
    /// is [`TextSlot::new`].
    pub fn renew(old: Option<Self>, key: StringKey) -> Self {
        match old {
            Some(mut slot) => {
                slot.set_key(key);
                slot
            }
            None => Self::new(key),
        }
    }

    /// The key shown.
    pub fn key(&self) -> StringKey {
        self.key
    }

    /// Shows another key. The generation moves on when it lands; until then
    /// [`shown`] draws the held text.
    pub fn set_key(&mut self, key: StringKey) {
        if key != self.key {
            self.key = key;
            self.seen.set(None);
        }
    }

    /// The held text and the generation it was drawn with, if any.
    pub fn held(&self) -> Option<(Shown, u32)> {
        self.held.borrow().clone()
    }

    fn hold(&self, shown: Option<(Shown, u32)>) {
        *self.held.borrow_mut() = shown;
    }

    /// The band generation to draw with this frame (`TextRequest::generation`).
    pub fn generation(&self, strings: &Strings) -> u32 {
        let version = strings.version(self.key);
        if self.seen.get() != Some(version) {
            self.seen.set(Some(version));
            self.generation.set(self.generation.get().wrapping_add(1));
        }
        self.generation.get()
    }
}

impl Strings {
    /// The owning panel dropped a `Wire` row: its entry, and
    /// with it the resolved `ParamText`s, go now rather than at the sweep.
    /// The composition root releases the service's copy too.
    pub fn release(&mut self, handle: WireHandle) {
        let key = StringKey::Wire(handle);
        self.entries.remove(&key);
        self.requests.retain(|&k| k != key);
    }
}

/// The slot values a resolved string's wire runs fill: the
/// **one** place a `ParamText` becomes a [`SlotValue`], so its glyph reader is
/// called only here, in `eden-ui`. `RunContent::Slot(i)` ↔ the `i`th value.
/// Empty for a string with no wire runs.
pub fn slot_values(text: &UiText) -> Vec<SlotValue<'_>> {
    text.params()
        .iter()
        .map(|p| SlotValue::Glyphs(p.as_str_for_glyph()))
        .collect()
}

/// A resolved string as one line of plain text for
/// the desktop notification (GWToolbox's `AsyncDecodeStr` toast body,
/// `eden_cli::toast_window`): the runs' characters, each slot filled from
/// its wire run, markup dropped, a break as a newline. The OS draws it; the
/// one caller hands it only to the notifier, never to a log:
/// `super::quest_ping::mint` makes `/quest`'s line bodies from it, inside
/// this crate.
pub fn plain_text(text: &UiText) -> String {
    let mut out = String::new();
    for run in &text.rich().runs {
        if !matches!(run.break_before, Break::None) && !out.is_empty() {
            out.push('\n');
        }
        match &run.content {
            RunContent::Text(c) => out.extend(c),
            RunContent::Slot(n) => {
                if let Some(p) = text.params().get(usize::from(*n)) {
                    out.push_str(p.as_str_for_glyph());
                }
            }
        }
    }
    out
}

/// What a control draws for a key this frame.
#[derive(Clone, Debug)]
pub enum Shown {
    /// The resolved string.
    Text(Arc<UiText>),
    /// The id as digits: the key failed.
    Digits(RichText),
}

impl Shown {
    /// The runs for `TextRequest::text`.
    pub fn rich(&self) -> &RichText {
        match self {
            Self::Text(text) => text.rich(),
            Self::Digits(rich) => rich,
        }
    }

    /// The values its wire runs fill ([`slot_values`]; none for digits).
    pub fn slots(&self) -> Vec<SlotValue<'_>> {
        match self {
            Self::Text(text) => slot_values(text),
            Self::Digits(_) => Vec::new(),
        }
    }
}

/// The draw rule in one call: what to draw and the band generation to draw
/// it with. While the key is pending that is the slot's held text with the
/// generation it was drawn with (the module doc's hold), or `None` (draw
/// nothing) for a slot that never drew; `None` too when a `Wire` key failed
/// (it has no id to show).
///
/// ```ignore
/// let Some((shown, generation)) = strings::shown(&self.slot, res.strings()) else { return };
/// let req = TextRequest { text: shown.rich(), generation, /* .. */ };
/// ```
pub fn shown(slot: &TextSlot, strings: &mut Strings) -> Option<(Shown, u32)> {
    let shown = match strings.get(slot.key()) {
        StringState::Pending => return slot.held(),
        StringState::Ready(text) => Shown::Text(text),
        StringState::Failed(_) => {
            if let Some(id) = slot.key().table_id() {
                Shown::Digits(id_digits(id))
            } else {
                slot.hold(None);
                return None;
            }
        }
    };
    let generation = slot.generation(strings);
    // One generation is one text: re-hold only when it moved.
    if slot.held.borrow().as_ref().map(|(_, g)| *g) != Some(generation) {
        slot.hold(Some((shown.clone(), generation)));
    }
    Some((shown, generation))
}

/// The id as authored digits: what a `Failed` `Id`/`Numbered` key draws.
pub fn id_digits(id: u32) -> RichText {
    RichText {
        runs: vec![TextRun {
            content: RunContent::Text(id.to_string().chars().collect()),
            style: RunStyle::default(),
            break_before: Break::None,
            indent: 0,
            bullet: false,
        }],
        anchors: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::panic,
        clippy::expect_used,
        clippy::indexing_slicing,
        reason = "test assertions"
    )]

    use super::*;

    fn ready(key: StringKey, epoch: u32) -> Landed {
        Landed {
            key,
            epoch,
            result: Ok(Arc::new(UiText::from_rich(RichText::plain("x")))),
        }
    }

    #[test]
    fn the_first_ask_queues_once_and_is_pending() {
        let mut s = Strings::default();
        let k = StringKey::Id(7);
        assert!(matches!(s.get(k), StringState::Pending));
        assert!(matches!(s.get(k), StringState::Pending));
        assert_eq!(s.drain_requests(), vec![k]);
        assert_eq!(s.drain_requests(), []);
        assert_eq!(s.version(k), 0);
    }

    #[test]
    fn a_landed_key_is_ready_and_its_version_moves() {
        let mut s = Strings::default();
        let k = StringKey::Id(7);
        s.get(k);
        s.land(ready(k, 0));
        assert!(matches!(s.get(k), StringState::Ready(_)));
        assert_eq!(s.version(k), 1);
        s.land(Landed {
            key: k,
            epoch: 0,
            result: Err(StringError::Absent),
        });
        assert!(matches!(s.get(k), StringState::Failed(StringError::Absent)));
        assert_eq!(s.version(k), 2);
    }

    /// A shown key whose text file was not served is asked for again after
    /// [`FETCH_RETRY`], once; a key that has no text is not.
    /// Catches a label that stays digits after the connection is back.
    #[test]
    fn a_key_that_was_not_served_is_asked_again() {
        let mut s = Strings::default();
        let (lost, absent) = (StringKey::Id(7), StringKey::Id(8));
        for (key, error) in [
            (lost, StringError::NotServed),
            (absent, StringError::Absent),
        ] {
            s.get(key);
            s.land(Landed {
                key,
                epoch: 0,
                result: Err(error),
            });
        }
        let _ = s.drain_requests();
        let ask = |s: &mut Strings| {
            s.get(lost);
            s.get(absent);
            s.drain_requests()
        };
        assert_eq!(ask(&mut s), [], "not at once");
        // Two frames, so the sweep keeps what is asked in between.
        for _ in 0..2 {
            s.end_frame(FETCH_RETRY.as_secs_f32() / 2.0);
            s.get(absent);
            s.entries.get_mut(&lost).expect("held").asked_at = s.clock;
        }
        assert_eq!(ask(&mut s), [lost]);
        assert_eq!(ask(&mut s), [], "once");
        s.land(ready(lost, 0));
        assert!(matches!(s.get(lost), StringState::Ready(_)));
    }

    #[test]
    fn a_language_switch_drops_the_old_epoch_and_requeues() {
        let mut s = Strings::default();
        let k = StringKey::Id(7);
        s.get(k);
        let _ = s.drain_requests();
        s.invalidate_all(1);
        let v = s.version(k);
        // The old epoch's result arrives late: dropped.
        s.land(ready(k, 0));
        assert!(matches!(s.get(k), StringState::Pending));
        assert_eq!(s.version(k), v);
        assert_eq!(s.drain_requests(), vec![k], "re-asked under the new epoch");
        s.land(ready(k, 1));
        assert!(matches!(s.get(k), StringState::Ready(_)));
        assert_ne!(s.version(k), v);
    }

    /// An `Eden` key resolves at once in the language set, and a switch
    /// re-resolves it in the new one (the Armory's dye slot tip, `%num1%`
    /// filled). Catches an Eden key kept from the old language, or one queued
    /// for the service.
    #[test]
    fn a_language_switch_re_resolves_an_eden_key() {
        let mut s = Strings::default();
        let key = StringKey::Eden {
            text: eden_client::eden_text::EdenText::ArmoryDyeSlotTip,
            num: Some(2),
        };
        let text = |s: &mut Strings| match s.get(key) {
            StringState::Ready(text) => text,
            _ => panic!("an Eden key is never pending"),
        };
        let want = |t: &str| Arc::new(UiText::from_rich(RichText::from_text(t)));
        assert_eq!(text(&mut s), want("Dye Slot 2"));
        s.set_language(Language(3));
        s.invalidate_all(1);
        assert_eq!(text(&mut s), want("Farbplatz 2"), "German");
        assert!(s.drain_requests().is_empty(), "never asked of the service");
    }

    /// A consumable's name from the game replaces its Eden line in its own
    /// language only, a held entry at once with its version bumped.
    /// Catches the table line kept, or the name shown in another language.
    #[test]
    fn a_name_from_the_game_replaces_an_eden_line_in_its_language() {
        use eden_client::eden_text::EdenText;
        let mut s = Strings::default();
        let key = StringKey::Eden {
            text: EdenText::PconRefillNamePumpkinCookie,
            num: None,
        };
        let text = |s: &mut Strings| match s.get(key) {
            StringState::Ready(text) => text,
            _ => panic!("an Eden key is never pending"),
        };
        let want = |t: &str| Arc::new(UiText::from_rich(RichText::from_text(t)));
        let table = text(&mut s);
        s.set_eden_name(
            EdenText::PconRefillNamePumpkinCookie,
            Language(3),
            "K\u{fc}rbiskeks",
        );
        assert_eq!(text(&mut s), table, "English still shows the table line");
        let v = s.version(key);
        s.set_eden_name(
            EdenText::PconRefillNamePumpkinCookie,
            Language::ENGLISH,
            "Cookie",
        );
        assert_eq!(text(&mut s), want("Cookie"), "the held entry changes");
        assert_ne!(s.version(key), v);
        s.set_language(Language(3));
        s.invalidate_all(1);
        assert_eq!(text(&mut s), want("K\u{fc}rbiskeks"), "German");
    }

    #[test]
    fn the_band_generation_never_repeats() {
        let mut s = Strings::default();
        let k = StringKey::Id(7);
        let slot = TextSlot::new(k);
        let mut seen = vec![slot.generation(&s)];
        s.get(k);
        s.land(ready(k, 0));
        seen.push(slot.generation(&s));
        assert_eq!(slot.generation(&s), *seen.last().unwrap_or(&0), "stable");
        s.invalidate_all(1);
        seen.push(slot.generation(&s));
        s.get(k);
        s.land(ready(k, 1));
        seen.push(slot.generation(&s));
        let mut sorted = seen.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), seen.len(), "{seen:?}");
        assert!(seen.windows(2).all(|w| w[0] < w[1]), "{seen:?}");
    }

    #[test]
    fn a_new_key_moves_the_generation() {
        let s = Strings::default();
        let mut slot = TextSlot::new(StringKey::Id(1));
        let a = slot.generation(&s);
        slot.set_key(StringKey::Id(2));
        let b = slot.generation(&s);
        assert!(b > a);
    }

    #[test]
    fn an_unasked_key_is_swept() {
        let mut s = Strings::default();
        let k = StringKey::numbered(9, &[3]).unwrap_or(StringKey::Id(9));
        s.get(k);
        s.land(ready(k, 0));
        let dt = 1.0 / 60.0;
        for _ in 0..600 {
            s.end_frame(dt);
        }
        assert_eq!(s.version(k), 1, "unasked for 599 frames at 60 Hz: kept");
        s.end_frame(dt);
        assert_eq!(s.version(k), 0, "unasked for 600: gone");
        // A key asked every frame stays.
        let kept = StringKey::Id(1);
        for _ in 0..1200 {
            s.get(kept);
            s.end_frame(dt);
        }
        assert!(matches!(s.get(kept), StringState::Pending));
        assert_eq!(s.entries.len(), 1);
    }

    /// The sweep is a time, not a frame count: at 240 Hz a key unasked for
    /// 600 frames (2.5 s) stays. **Fails if** the sweep counts frames.
    #[test]
    fn the_sweep_waits_the_same_time_at_any_frame_rate() {
        let mut s = Strings::default();
        let k = StringKey::Id(9);
        s.get(k);
        s.land(ready(k, 0));
        for _ in 0..601 {
            s.end_frame(1.0 / 240.0);
        }
        assert_eq!(s.version(k), 1, "2.5 s unasked: kept");
        for _ in 0..2400 {
            s.end_frame(1.0 / 240.0);
        }
        assert_eq!(s.version(k), 0, "over 10 s unasked: gone");
    }

    #[test]
    fn a_result_for_a_swept_key_is_dropped() {
        let mut s = Strings::default();
        let k = StringKey::Id(3);
        s.land(ready(k, 0));
        assert_eq!(s.version(k), 0);
    }

    #[test]
    fn shown_is_nothing_then_the_text_or_the_digits() {
        let mut s = Strings::default();
        let slot = TextSlot::new(StringKey::Id(12));
        assert!(shown(&slot, &mut s).is_none(), "pending draws nothing");
        s.land(ready(StringKey::Id(12), 0));
        let (text, g1) = shown(&slot, &mut s).expect("ready");
        assert!(matches!(text, Shown::Text(_)));
        s.land(Landed {
            key: StringKey::Id(12),
            epoch: 0,
            result: Err(StringError::NoTable),
        });
        let (digits, g2) = shown(&slot, &mut s).expect("failed");
        assert!(g2 > g1);
        assert_eq!(
            digits.rich().runs[0].content,
            RunContent::Text("12".chars().collect())
        );
    }

    /// A failed `Wire` key draws nothing (it has no id), `release` drops its
    /// entry and its queued request, and a string with no wire runs fills no
    /// slot.
    #[test]
    fn a_wire_key_fails_to_nothing_and_release_drops_it() {
        let mut s = Strings::default();
        let key = StringKey::Wire(WireHandle(5));
        let slot = TextSlot::new(key);
        assert!(shown(&slot, &mut s).is_none(), "pending");
        s.land(Landed {
            key,
            epoch: 0,
            result: Err(StringError::Malformed),
        });
        assert!(
            shown(&slot, &mut s).is_none(),
            "failed: nothing, not digits"
        );
        s.release(WireHandle(5));
        assert_eq!(s.version(key), 0, "the entry is gone");
        s.get(key);
        s.release(WireHandle(5));
        assert!(s.drain_requests().is_empty(), "its request went with it");
        let text = UiText::from_rich(RichText::plain("x"));
        assert!(slot_values(&text).is_empty());
    }

    /// The glyph readers outside this crate are exactly `CharacterName`'s and
    /// `ParamText`'s, and no code outside `crates/eden-ui/` calls one.
    #[test]
    fn glyph_readers_are_two_and_called_only_here() {
        let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("crates/");
        let mut files = Vec::new();
        crate::game::test_support::walk_sources(crates, &mut files);
        let ui = crates.join("eden-ui");
        let reader = ["fn as_str", "_for_glyph("].concat();
        let call = ["_for", "_glyph("].concat();
        let mut defined = Vec::new();
        for (path, text) in &files {
            if path.starts_with(&ui) {
                continue;
            }
            for line in text.lines().filter(|l| !l.trim_start().starts_with("//")) {
                if line.contains(&reader) {
                    defined.push(path.file_name().map(|n| n.to_string_lossy().into_owned()));
                } else if line.contains(&call) && line.contains('.') {
                    panic!("{} calls a glyph reader", path.display());
                }
            }
        }
        defined.sort();
        assert_eq!(
            defined,
            [Some("args.rs".to_owned()), Some("ui_strings.rs".to_owned())]
        );
    }

    /// String 0, the controls' "nothing yet", is ready and empty at once and
    /// never asked of the service. Catches id 0 queued (it fails and draws
    /// "0").
    #[test]
    fn string_zero_draws_nothing_and_is_never_requested() {
        let mut s = Strings::default();
        for key in [NOTHING, StringKey::Plain(NOTHING_ID)] {
            let StringState::Ready(text) = s.get(key) else {
                panic!("{key:?} is not ready");
            };
            assert!(text.rich().runs.is_empty(), "{key:?} draws nothing");
            let slot = TextSlot::new(key);
            assert!(shown(&slot, &mut s).is_some(), "{key:?} shows (empty)");
        }
        assert_eq!(s.drain_requests(), []);
    }

    /// A resolved string's plain text: the runs in order, a
    /// break as a newline (none leading), an unfilled slot empty. Catches a run
    /// dropped, a break lost or leading.
    #[test]
    fn plain_text_joins_the_runs() {
        let run = |content, break_before| TextRun {
            content,
            style: RunStyle::default(),
            break_before,
            indent: 0,
            bullet: false,
        };
        let rich = RichText {
            runs: vec![
                run(RunContent::Text("Ann: ".chars().collect()), Break::Line),
                run(RunContent::Slot(0), Break::None),
                run(RunContent::Text("go".chars().collect()), Break::None),
                run(RunContent::Text("now".chars().collect()), Break::Paragraph),
            ],
            anchors: Vec::new(),
        };
        assert_eq!(plain_text(&UiText::from_rich(rich)), "Ann: go\nnow");
    }
}
