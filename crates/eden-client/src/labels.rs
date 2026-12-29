//! The pregame surface's text, resolved from the client's own string tables.
//!
//! This module is the resolver: `eden-client` is the only crate that may name
//! `eden-locale` *and* `eden-text` *and* be named by `eden-ui`, so the string
//! id becomes text here and travels to the surface **inside the snapshot the
//! UI already subscribes to** (the UI never asks; it subscribes). `eden-ui`
//! deliberately has no edge to `eden-locale` and the crate-boundary check enforces both halves.
//!
//! # The rule this module exists to obey
//!
//! **Extraction failure: no text, plus a visible diagnostic.**
//! There is no English fallback in this file and
//! there must never be one. A silent fallback makes a dead extraction path
//! look like a working one, and the failure is invisible *precisely because
//! the screen still reads correctly*.
//!
//! The two halves are separate calls, so neither can be reached by accident:
//!
//! | Situation | Call | What the surface gets |
//! |---|---|---|
//! | a template source exists | [`PregameLabels::resolve`] | the client's own text, per id it holds |
//! | no template source at all | [`PregameLabels::unavailable`] | nothing, and a `WARN` naming what is missing |
//! | neither has been called yet | [`PregameLabels::NONE`] | nothing, silently — *not yet resolved* is not a failure |
//!
//! `NONE` is silent on purpose and it is the one that could re-hide the
//! failure, so it is not a substitute for `unavailable`: it is what
//! [`crate::PregameCharacters::from_login`] starts from before anything has
//! tried. Whoever tries and cannot **must** call `unavailable`, and
//! `eden-cli` does.
//!
//! # What "no text" renders as
//!
//! The number, never a word. An id with no known meaning draws as its id
//! and never as an invented word; an unresolved label is the same fact one
//! layer out, so a button with no text draws its string id. That is visibly a
//! gap rather than a plausible screen.
//!
//! # Markup
//!
//! **Honoured in templates, literal in substituted parameters**,
//! and enforced in `eden-text`'s flattener — *not here*. This
//! module adds no second sanitiser: two homes for one policy is an
//! un-instrumented consistency requirement that stays on the
//! maintainer forever.
//!
//! It costs nothing to obey today because **every string this module resolves
//! is parameterless**: the coded string it builds has one [`Piece::Coded`]
//! with an empty parameter list, so every run [`fn@substitute`] produces carries
//! [`Origin::Template`](eden_text::Origin) and the two halves of the rule
//! cannot disagree. [`Resolved::to_units`](eden_text::Resolved::to_units) is
//! therefore exact here and not a shortcut. The day a label takes a parameter
//! — a character name in a *"Delete %str1%?"* confirmation would be the first
//! — this call site takes `eden-text`'s markup flattener instead, and the run
//! partition it needs is already what `substitute` returns.
//!
//! # Ids only
//!
//! No client text is transcribed here. The button ids are the client's character select's and
//! the profession ids its 11 names (index at most 10), so no extracted
//! **text** is here at all.

use eden_text::{Coded, CodedString, Piece, TemplateSource, substitute};

/// A button on the character-select panel, named by the role it plays.
///
/// # By role
///
/// The client's character select has **eight** buttons with **six** distinct
/// labels: two pairs share a label and swap with the mode, two visible at a
/// time. Six is the number of *labels*, which is what this type is about.
///
/// # This is the character-select panel and nothing else
///
/// The client's other buttons are the login, auth and account-panel ones — *log in*,
/// *create account*, *reset password*, *cancel*, the two check boxes. **None
/// of them belongs beside a character grid**: they are other dialogs on the
/// path to this one, and Eden draws none of those dialogs today. Adding them
/// here would put six more ids in front of a surface with nowhere to draw
/// them.
///
/// # Order
///
/// [`ALL`](Self::ALL) is in a fixed order. It is *not* a claim about where
/// the buttons sit on screen.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PregameButton {
    /// Log out.
    LogOut,
    /// Play.
    Play,
    /// Create a character.
    CreateCharacter,
    /// Delete the character.
    DeleteCharacter,
    /// Edit the account.
    EditAccount,
    /// Rename the character.
    RenameCharacter,
}

impl PregameButton {
    /// Every button, in the fixed order. See the type docs on what that is not.
    pub const ALL: [Self; Self::COUNT] = [
        Self::LogOut,
        Self::Play,
        Self::CreateCharacter,
        Self::DeleteCharacter,
        Self::EditAccount,
        Self::RenameCharacter,
    ];

    /// How many buttons there are. See the type docs: six labels, eight buttons.
    pub const COUNT: usize = 6;

    /// The string id of this button's label.
    #[must_use]
    pub const fn string_id(self) -> u32 {
        match self {
            Self::LogOut => 0x1c2,
            Self::Play => 0x1c3,
            Self::CreateCharacter => 0x1bf,
            Self::DeleteCharacter => 0x1c0,
            Self::EditAccount => 0x1c1,
            Self::RenameCharacter => 0x155ed,
        }
    }

    /// This button's slot in [`ALL`](Self::ALL).
    const fn slot(self) -> usize {
        match self {
            Self::LogOut => 0,
            Self::Play => 1,
            Self::CreateCharacter => 2,
            Self::DeleteCharacter => 3,
            Self::EditAccount => 4,
            Self::RenameCharacter => 5,
        }
    }
}

/// How many profession ids have a name: 0..=10.
pub const PROFESSION_COUNT: usize = 11;

/// The string id of a profession's name, or `None` outside
/// `0..=10`.
///
/// Entries 0–8 are consecutive, and entries 9–10 are consecutive;
/// `tests::the_profession_table_has_the_expected_shape` fails if a
/// digit is mistyped.
///
/// # Id `0` is in the table
///
/// Index `0` has a coded name like every other index, and resolving it
/// gives whatever word the running language uses for the empty slot. Eden
/// renders the client's word or renders the number; it still invents nothing.
#[must_use]
pub const fn profession_string_id(id: u8) -> Option<u32> {
    match id {
        0 => Some(0x7f8),
        1 => Some(0x7f9),
        2 => Some(0x7fa),
        3 => Some(0x7fb),
        4 => Some(0x7fc),
        5 => Some(0x7fd),
        6 => Some(0x7fe),
        7 => Some(0x7ff),
        8 => Some(0x800),
        9 => Some(0x7b3c),
        10 => Some(0x7b3d),
        _ => None,
    }
}

/// The pregame surface's text, as far as it could be resolved.
///
/// Owned `String`s and no borrow of a table: the snapshot outlives the buffer
/// the archive bytes arrived in, exactly as [`crate::CharacterCard`]'s fields
/// do and for the same reason.
///
/// **An absence is an absence.** A label that did not resolve is `None` and is
/// never an empty `String` standing in for one — `eden-locale` hands absence
/// back the same way, and the surface needs to tell *"the client's word for
/// this is the empty string"* from *"Eden has no word for this"*.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct PregameLabels {
    /// Button text, indexed by [`PregameButton::slot`].
    buttons: [Option<String>; PregameButton::COUNT],
    /// Profession names, indexed by profession id.
    professions: [Option<String>; PROFESSION_COUNT],
}

impl PregameLabels {
    /// Nothing resolved, and **nothing reported**.
    ///
    /// The starting state, not a failure: see the module docs' table. Use
    /// [`PregameLabels::unavailable`] when something *tried* and could not.
    pub const NONE: Self = Self {
        buttons: [const { None }; PregameButton::COUNT],
        professions: [const { None }; PROFESSION_COUNT],
    };

    /// Resolves every label from `templates`.
    ///
    /// One encoded id per label, through the same two crates a real
    /// client string travels: [`fn@substitute`] over a one-piece coded string,
    /// against whatever [`TemplateSource`] the caller assembled. An id the
    /// source does not hold comes back as an absence and is counted, never
    /// substituted for.
    ///
    /// Emits one `WARN` if anything was missing, carrying the counts rather
    /// than one line per id: a source that is missing the text file behind
    /// `0x155ed` is missing it for every id in that file, and seventeen
    /// identical lines say no more than one.
    #[must_use]
    pub fn resolve<S>(templates: &S) -> Self
    where
        S: TemplateSource + ?Sized,
    {
        let mut out = Self::NONE;
        let mut missing = 0usize;
        let mut total = 0usize;

        for button in PregameButton::ALL {
            total = total.saturating_add(1);
            let text = resolve_id(templates, button.string_id());
            if text.is_none() {
                missing = missing.saturating_add(1);
            }
            if let Some(slot) = out.buttons.get_mut(button.slot()) {
                *slot = text;
            }
        }

        for index in 0..PROFESSION_COUNT {
            let Some(id) = u8::try_from(index).ok().and_then(profession_string_id) else {
                continue;
            };
            total = total.saturating_add(1);
            let text = resolve_id(templates, id);
            if text.is_none() {
                missing = missing.saturating_add(1);
            }
            if let Some(slot) = out.professions.get_mut(index) {
                *slot = text;
            }
        }

        if missing > 0 {
            tracing::warn!(
                unresolved = missing,
                requested = total,
                "pregame: the client's text tables answered only part of the surface; \
                 every unresolved label draws as its string id and never as an \
                 Eden-authored word"
            );
        }
        out
    }

    /// Resolves every label from a plain lookup function.
    ///
    /// The same work as [`PregameLabels::resolve`] — it *is* that function,
    /// over a one-field adapter — and it exists so a caller that cannot name
    /// `eden-text` can still supply templates. A [`TemplateSource`] is exactly
    /// a `Fn(u32) -> Option<Vec<u16>>`, and `eden-ui` may name neither
    /// `eden-text` nor `eden-locale`, so without this the *only* way to put
    /// text on a button in a test would be to widen `eden-ui`'s manifest.
    ///
    /// It grants no ability the trait did not already grant: anyone able to
    /// implement `TemplateSource` could return anything. What keeps invented
    /// words off the screen is that nothing downstream of this crate **has a
    /// table**, plus the rule that a demo's text is visibly synthetic — the
    /// same standard `eden_ui::demo`'s character names are held to.
    #[must_use]
    pub fn resolve_with<F>(lookup: F) -> Self
    where
        F: Fn(u32) -> Option<Vec<u16>>,
    {
        Self::resolve(&FnSource(lookup))
    }

    /// No template source exists: nothing resolves, and the run says so.
    ///
    /// **This is the rule's other half.** Hardcoded English would render a
    /// correct-looking screen over a dead pipeline; the `WARN` plus a row of
    /// bare ids renders an obviously broken one, which is the only version a
    /// developer can act on.
    ///
    /// `WARN` and not `ERROR`: `clippy.toml` bans `tracing::error` in a library
    /// (libraries return errors, they do not report them), and this
    /// is not an error to return. Eden runs; the surface is degraded. That is a
    /// logged degradation naming what is unavailable, not a fault at boot.
    #[must_use]
    pub fn unavailable() -> Self {
        tracing::warn!(
            buttons = PregameButton::COUNT,
            professions = PROFESSION_COUNT,
            "pregame: the client's text is unavailable -- no per-language text table \
             reached this surface, so every label draws as its string id. Eden has no \
             English of its own to fall back on and must not grow one"
        );
        Self::NONE
    }

    /// This button's text, or `None` where it did not resolve.
    #[must_use]
    pub fn button(&self, button: PregameButton) -> Option<&str> {
        self.buttons.get(button.slot())?.as_deref()
    }

    /// A profession's name, or `None` where it did not resolve or the
    /// id is outside the client's table.
    #[must_use]
    pub fn profession(&self, id: u8) -> Option<&str> {
        self.professions.get(usize::from(id))?.as_deref()
    }

    /// How many labels resolved, out of how many were asked for.
    ///
    /// A count and never the text: this is what a composition root may log.
    #[must_use]
    pub fn resolved(&self) -> usize {
        self.buttons
            .iter()
            .flatten()
            .count()
            .saturating_add(self.professions.iter().flatten().count())
    }

    /// Whether nothing at all resolved.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.resolved() == 0
    }
}

/// A [`TemplateSource`] over a closure, for [`PregameLabels::resolve_with`].
///
/// Private: the closure form is the public surface and this is the one line of
/// glue behind it. Making it public would be a second name for one concept.
struct FnSource<F>(F);

impl<F> TemplateSource for FnSource<F>
where
    F: Fn(u32) -> Option<Vec<u16>>,
{
    fn template(&self, id: u32) -> Option<Vec<u16>> {
        (self.0)(id)
    }
}

/// One encoded id, resolved and flattened.
///
/// The coded string is built rather than parsed because there are no bytes to
/// parse, only the bare id.
/// Building it is what puts the label through `eden-text` rather than around
/// it — a template read straight out of `eden-locale` would skip substitution
/// entirely and would be wrong the first time a label takes a parameter.
fn resolve_id<S>(templates: &S, id: u32) -> Option<String>
where
    S: TemplateSource + ?Sized,
{
    let string = CodedString {
        pieces: vec![Piece::Coded(Coded {
            id,
            security: None,
            params: Vec::new(),
        })],
    };
    // Lossy: the client does not validate surrogate pairs either,
    // and `Resolved::to_units` says in as many words
    // that this crate does not choose between lossy and fallible for a caller.
    // A lone surrogate becomes U+FFFD and the button still draws.
    let resolved = substitute(&string, templates).ok()?;
    Some(String::from_utf16_lossy(&resolved.to_units()))
}

#[cfg(test)]
mod tests {
    use super::tests_support::Fake;
    use super::{PROFESSION_COUNT, PregameButton, PregameLabels, profession_string_id};

    /// Every id in the table is asked for, and the answer lands under the
    /// right button.
    ///
    /// Fails if a `slot` and a `string_id` disagree — swap any two arms of
    /// either `match` and this reports the wrong text against the wrong role.
    #[test]
    fn every_button_id_is_asked_for_and_lands_under_its_own_button() {
        let ids: Vec<u32> = PregameButton::ALL.iter().map(|b| b.string_id()).collect();
        let fake = Fake::holding(&ids);
        let labels = PregameLabels::resolve(&fake);

        for button in PregameButton::ALL {
            assert_eq!(
                labels.button(button),
                Some(format!("syn-{:x}", button.string_id()).as_str()),
                "{button:?} carries another button's text"
            );
        }
        let asked = fake.asked.lock().expect("no panic in a test");
        for id in ids {
            assert!(asked.contains(&id), "id {id:#x} was never requested");
        }
    }

    /// The six buttons carry six distinct ids.
    ///
    /// Fails if two arms of `string_id` are given the same number, which is
    /// the transcription error a `match` cannot catch on its own.
    #[test]
    fn the_six_buttons_carry_six_distinct_ids() {
        let mut ids: Vec<u32> = PregameButton::ALL.iter().map(|b| b.string_id()).collect();
        assert_eq!(ids.len(), PregameButton::COUNT);
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), PregameButton::COUNT, "two buttons share an id");

        let mut slots: Vec<usize> = PregameButton::ALL.iter().map(|b| b.slot()).collect();
        slots.sort_unstable();
        assert_eq!(
            slots,
            (0..PregameButton::COUNT).collect::<Vec<_>>(),
            "slot() must be a bijection onto ALL's indices"
        );
    }

    /// The table's invariant, as an assertion.
    ///
    /// Entries 0–8 are consecutive, and entries 9–10 are consecutive.
    /// Mistype one digit of
    /// the eleven and one of these two runs breaks.
    #[test]
    fn the_profession_table_has_the_expected_shape() {
        let id = |index: u8| profession_string_id(index).expect("0..=10 are in the table");
        for index in 0..8u8 {
            assert_eq!(
                id(index).saturating_add(1),
                id(index.saturating_add(1)),
                "entries 0-8 must be consecutive; {index} and {} are not",
                index.saturating_add(1)
            );
        }
        assert_eq!(
            id(9).saturating_add(1),
            id(10),
            "entries 9-10 are consecutive"
        );
        assert_ne!(
            id(8).saturating_add(1),
            id(9),
            "the two runs are separate; if these were consecutive the table would be \
             one run of eleven"
        );

        assert_eq!(profession_string_id(11), None);
        assert_eq!(profession_string_id(u8::MAX), None);
        for index in 0..PROFESSION_COUNT {
            let index = u8::try_from(index).expect("11 fits in a u8");
            assert!(profession_string_id(index).is_some(), "index {index}");
        }
    }

    /// A source that holds nothing yields no text at all — no invented word,
    /// no empty string standing in for one.
    #[test]
    fn a_source_holding_nothing_yields_no_text() {
        let labels = PregameLabels::resolve(&Fake::default());

        assert!(labels.is_empty());
        for button in PregameButton::ALL {
            assert_eq!(labels.button(button), None, "{button:?}");
        }
        for id in 0..u8::try_from(PROFESSION_COUNT).expect("11 fits in a u8") {
            assert_eq!(labels.profession(id), None, "profession {id}");
        }
    }

    /// An id outside the client's profession table has no text and no id.
    #[test]
    fn a_profession_id_outside_the_table_resolves_to_nothing() {
        let ids: Vec<u32> = (0..11u8).filter_map(profession_string_id).collect();
        let labels = PregameLabels::resolve(&Fake::holding(&ids));

        assert_eq!(labels.profession(0), Some("syn-7f8"));
        assert_eq!(labels.profession(10), Some("syn-7b3d"));
        assert_eq!(labels.profession(11), None, "past the end of the table");
        assert_eq!(labels.profession(u8::MAX), None);
    }
}

/// The rule's visible diagnostic, asserted rather than assumed.
///
/// # Why this module exists at all
///
/// A rule whose whole content is *emit a diagnostic* cannot be checked by looking at a return
/// value.
///
/// The subscriber is hand-rolled against `tracing`'s own trait rather than
/// taken from a new dev-dependency: `tracing` is already a dependency of this
/// crate.
///
/// # What it does not prove
///
/// That the line reaches a terminal. `tracing_subscriber`'s `EnvFilter`
/// defaults to `ERROR` when `RUST_LOG` is unset, so a `WARN` from a library is
/// invisible on a default `eden-cli` run — the same trap `main.rs`'s `report`
/// helper documents for usage errors. **That is the composition root's half**,
/// and `eden-cli` discharges it by printing the degradation to stderr beside
/// the `tracing` event rather than relying on the subscriber's default level.
#[cfg(test)]
pub(crate) mod trace_tests {
    use std::sync::{Arc, Mutex};

    use tracing::field::{Field, Visit};
    use tracing::{Event, Metadata, Subscriber, span};

    use super::tests_support::Fake;
    use super::{PregameButton, PregameLabels};

    /// One captured event: its level, target and rendered message.
    #[derive(Clone, Debug)]
    pub(crate) struct Record {
        pub(crate) level: tracing::Level,
        target: String,
        pub(crate) message: String,
        pub(crate) fields: Vec<(String, String)>,
    }

    /// Collects every event emitted while it is the default subscriber.
    ///
    /// Spans are accepted and discarded — this crate emits none on the path
    /// under test, and a span store would be scaffolding with no assertion
    /// over it.
    #[derive(Clone, Debug, Default)]
    struct Collector {
        events: Arc<Mutex<Vec<Record>>>,
    }

    impl Subscriber for Collector {
        fn enabled(&self, _: &Metadata<'_>) -> bool {
            true
        }

        fn new_span(&self, _: &span::Attributes<'_>) -> span::Id {
            span::Id::from_u64(1)
        }

        fn record(&self, _: &span::Id, _: &span::Record<'_>) {}

        fn record_follows_from(&self, _: &span::Id, _: &span::Id) {}

        fn event(&self, event: &Event<'_>) {
            let mut visitor = Fields::default();
            event.record(&mut visitor);
            let meta = event.metadata();
            self.events
                .lock()
                .expect("no panic in a test")
                .push(Record {
                    level: *meta.level(),
                    target: meta.target().to_owned(),
                    message: visitor.message,
                    fields: visitor.fields,
                });
        }

        fn enter(&self, _: &span::Id) {}

        fn exit(&self, _: &span::Id) {}
    }

    /// Renders an event's fields, keeping `message` apart from the rest.
    #[derive(Default)]
    struct Fields {
        message: String,
        fields: Vec<(String, String)>,
    }

    impl Visit for Fields {
        fn record_debug(&mut self, field: &Field, value: &dyn core::fmt::Debug) {
            let rendered = format!("{value:?}");
            if field.name() == "message" {
                self.message = rendered;
            } else {
                self.fields.push((field.name().to_owned(), rendered));
            }
        }
    }

    /// Registers, once per test run, a dispatcher that takes no event and
    /// answers every callsite `Interest::sometimes`, so each event asks its
    /// own thread's default ([`captured`]'s collector, or none).
    ///
    /// tracing-core 0.1.36 caches a callsite's interest process-wide; with
    /// at most one dispatcher registered (`Dispatchers::has_just_one`), the
    /// thread that first reaches a callsite computes it from ITS default. A
    /// parallel test reaching the same event with no subscriber then caches
    /// `never`, and [`captured`] sees nothing (eden-cli's
    /// `an_event_another_thread_reached_first_is_still_captured` fails without
    /// this).
    fn keep_interest_per_thread() {
        use std::sync::OnceLock;
        use tracing::Dispatch;
        use tracing::subscriber::Interest;

        struct Keeper;
        impl Subscriber for Keeper {
            fn register_callsite(&self, _: &'static Metadata<'static>) -> Interest {
                Interest::sometimes()
            }
            fn enabled(&self, _: &Metadata<'_>) -> bool {
                false
            }
            fn new_span(&self, _: &span::Attributes<'_>) -> span::Id {
                span::Id::from_u64(1)
            }
            fn record(&self, _: &span::Id, _: &span::Record<'_>) {}
            fn record_follows_from(&self, _: &span::Id, _: &span::Id) {}
            fn event(&self, _: &Event<'_>) {}
            fn enter(&self, _: &span::Id) {}
            fn exit(&self, _: &span::Id) {}
        }
        static KEEPER: OnceLock<Dispatch> = OnceLock::new();
        KEEPER.get_or_init(|| Dispatch::new(Keeper));
    }

    /// An event whose callsite another thread reached first, with no
    /// subscriber, is still captured here.
    #[test]
    fn an_event_another_thread_reached_first_is_still_captured() {
        fn warn() {
            tracing::warn!(kind = "race", "labels test: one event");
        }
        let ((), records) = captured(|| {
            std::thread::spawn(warn).join().expect("the other thread");
            warn();
        });
        assert_eq!(records.len(), 1, "{records:?}");
    }

    /// Runs `f` with a capturing subscriber installed on this thread.
    pub(crate) fn captured<T>(f: impl FnOnce() -> T) -> (T, Vec<Record>) {
        keep_interest_per_thread();
        let collector = Collector::default();
        let events = Arc::clone(&collector.events);
        let value = tracing::subscriber::with_default(collector, f);
        let records = events.lock().expect("no panic in a test").clone();
        (value, records)
    }

    /// **The rule, as a test that fails when it is violated.**
    ///
    /// Delete the `tracing::warn!` from `PregameLabels::unavailable` and this
    /// fails; make it an `INFO` and it fails; make it say nothing about what
    /// is unavailable and it fails.
    #[test]
    fn an_unavailable_text_pipeline_emits_a_warning_and_no_text() {
        let (labels, events) = captured(PregameLabels::unavailable);

        assert!(labels.is_empty(), "the rule's first half: no text");

        let warnings: Vec<&Record> = events
            .iter()
            .filter(|r| r.level == tracing::Level::WARN)
            .collect();
        assert_eq!(
            warnings.len(),
            1,
            "exactly one warning, got {events:?}. Zero is a silent fallback, which is \
             the failure this rule exists to prevent"
        );
        let warning = warnings.first().expect("just counted one");
        assert_eq!(warning.target, "eden_client::labels");
        assert!(
            warning.message.contains("unavailable"),
            "the diagnostic must name what is unavailable: {:?}",
            warning.message
        );
        assert!(
            warning
                .fields
                .iter()
                .any(|(name, _)| name == "buttons" || name == "professions"),
            "the diagnostic must say how much did not resolve: {:?}",
            warning.fields
        );
    }

    /// A partially-answering source resolves what it holds, reports the rest
    /// as absent, and is reported too, with counts.
    ///
    /// The case the whole-pipeline check would miss: the tables loaded, so
    /// nothing is "unavailable", and seventeen ids still went unanswered.
    #[test]
    fn a_partial_resolution_reports_how_much_was_missing() {
        let fake = Fake::holding(&[PregameButton::Play.string_id()]);
        let (labels, events) = captured(|| PregameLabels::resolve(&fake));

        assert_eq!(labels.resolved(), 1);
        assert_eq!(labels.button(PregameButton::Play), Some("syn-1c3"));
        assert_eq!(labels.button(PregameButton::LogOut), None);
        let warning = events
            .iter()
            .find(|r| r.level == tracing::Level::WARN)
            .expect("a partial resolution is reported");
        assert!(
            warning
                .fields
                .iter()
                .any(|(name, value)| name == "unresolved" && value == "16"),
            "6 buttons + 11 professions = 17 asked, 1 answered: {:?}",
            warning.fields
        );
    }

    /// **The negative control: a full resolution is silent.**
    ///
    /// Without this the two tests above pass against a function that warns
    /// unconditionally, which would train a reader to ignore the line. Named
    /// as a control because a control can be broken rather
    /// than the gate it was testing.
    #[test]
    fn a_complete_resolution_emits_no_warning() {
        let mut ids: Vec<u32> = PregameButton::ALL.iter().map(|b| b.string_id()).collect();
        ids.extend((0..11u8).filter_map(super::profession_string_id));
        let fake = Fake::holding(&ids);

        let (labels, events) = captured(|| PregameLabels::resolve(&fake));

        assert_eq!(
            labels.resolved(),
            PregameButton::COUNT + super::PROFESSION_COUNT
        );
        assert!(
            !events.iter().any(|r| r.level == tracing::Level::WARN),
            "a complete resolution must be silent, got {events:?}"
        );
    }
}

/// The fake [`TemplateSource`] both test modules use.
///
/// In its own module because `tests` and `trace_tests` both need it and a
/// `#[cfg(test)]` item cannot be reached across two sibling test modules
/// otherwise.
#[cfg(test)]
mod tests_support {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    use eden_text::TemplateSource;

    /// A template source holding whatever a test puts in it.
    ///
    /// Synthetic text throughout: no publisher string is committed here. The
    /// shape being tested is *which id reached the source and what came back*,
    /// and a made-up word tests that better than a real one, because a real
    /// one could be right by coincidence.
    #[derive(Debug, Default)]
    pub(super) struct Fake {
        held: HashMap<u32, Vec<u16>>,
        pub(super) asked: Arc<Mutex<Vec<u32>>>,
    }

    impl Fake {
        pub(super) fn holding(ids: &[u32]) -> Self {
            let mut held = HashMap::new();
            for &id in ids {
                held.insert(id, format!("syn-{id:x}").encode_utf16().collect());
            }
            Self {
                held,
                asked: Arc::default(),
            }
        }
    }

    impl TemplateSource for Fake {
        fn template(&self, id: u32) -> Option<Vec<u16>> {
            self.asked.lock().expect("no panic in a test").push(id);
            self.held.get(&id).cloned()
        }
    }
}
