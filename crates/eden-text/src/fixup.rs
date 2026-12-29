//! The fixup pass: the client's fixup engine, the stage after substitution.
//!
//! Resolved text carries grammar directives in square brackets: `[sep]`
//! between digit groups and `[plur]`/`[sing]` after a number (both emitted by
//! [`fn@crate::substitute`]), `Item[s]`, `[an] %str1%`, `[the]`, and so on.
//! [`fixup`] replaces them the way the client does, over a [`Resolved`], and
//! **keeps the run partition**: every output unit carries the [`Origin`] of
//! the unit it was copied from, and text the engine writes itself (`,`, `an`,
//! `the`, `s`) is [`Origin::Template`].
//!
//! # What the client does
//!
//! - The span builder: the unit classes and
//!   the span rules in `build_spans`, and the name each directive is hashed
//!   by.
//! - The case-insensitive string hash and its
//!   16-entry table: `hash_any_case`. The fixup table's named rows are keyed by
//!   it.
//! - The lookup over the 59-entry table (the client's table): `lookup`. An
//!   entry matches on its language or *any* (18), and on its position or
//!   *anywhere* (2). A language with no entry falls back to English's.
//! - The fixup itself: text spans copied with `\`
//!   escapes; `[sep]`, `[lbracket]`, `[rbracket]`, and the quoted forms
//!   `["…"]`, `[pl:"…"]`, `[f:"…"]`; then the per-language hook.
//! - The plural and no-digit-separator look-backs.
//! - The English span fixup: `[s]`, `[an]`, `[the]`, with the
//!   strings `the`, `a`, `an`, `a(n)`, `s`.
//!
//! A row is written by its directive name where Eden's hash of the name is
//! the row's hash; the rest (among them the two grammar marks `[f:"…"]`
//! consults) keep their hash.
//!
//! - The French, German and Spanish plural suffixes: `[s]`, French `[x]`,
//!   German `[e]`/`[en]`/`[er]`/`[n]`, Spanish `[es]`, written when the
//!   plural look-back says plural.
//!
//! **Pending**: the rest of French, German and Spanish (articles, `[al]`,
//! gendered forms), and Italian and Korean. A directive that resolves
//! to one of their entries is recognised (it is not shown as literal text)
//! and writes nothing.
//!
//! # Deliberate incompatibilities
//!
//! - A unit `0` or `2`, `4`..=`9` anywhere is [`FixupError::ControlUnit`]. The
//!   client ends the string at `0` and asserts fatally on the others when it
//!   copies them.
//! - A quoted form too short to hold its text writes nothing; the client
//!   asserts.
//!
//! # The parser questions
//!
//! **Minimum input**: none; an empty [`Resolved`] gives an empty one.
//! **Maximum allocation**: the span array is at most one span per unit, and
//! the output is at most as long as the input, because every directive is
//! longer than what replaces it (`[an]` → `a(n)`, `[the]` → `the`, `[s]` →
//! `s`, `[sep]` → `,`, and a quoted form copies a strict part of itself).
//! **Truncation / invalid input**: there is no framing to truncate; an
//! unknown or malformed directive is shown as the characters it is, as the
//! client does after logging it.
//!
//! The hash, its 16 words and seeds, and the 59-entry fixup table's rows are
//! the client's. 51 rows are written by name; 8 keep their hash.

use crate::substitute::{Origin, Resolved, Run};

#[cfg(test)]
mod tests;

/// Why [`fixup`] refused the text. A kind only, carrying no unit and no
/// position.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum FixupError {
    /// A unit the client would end the string at or assert on.
    #[error("a control unit below STRING_CHAR_FIRST in resolved text")]
    ControlUnit,
}

/// The language as the fixup table uses it: `18` matches every language.
const ANY: u8 = 18;
/// Language 0: the fallback table when a language has no entry.
const ENGLISH: u32 = 0;

/// Fixup types the engine tests (names assumed).
const TYPE_STYLE: u8 = 0;
const TYPE_MARK: u8 = 4;
const TYPE_ARTICLE: u8 = 5;

/// Fixup position 2: the entry matches after a word or not.
const ANYWHERE: u8 = 2;

/// The names the engine tests by hash, [`hash_any_case`] of each.
mod name {
    pub(super) const SEP: u32 = 0x782D_2CF2;
    pub(super) const LBRACKET: u32 = 0x69D5_F712;
    pub(super) const RBRACKET: u32 = 0x45FB_21B0;
    pub(super) const QUOTE: u32 = 0xE87B_47C7;
    pub(super) const PL_QUOTE: u32 = 0xF327_AD12;
    pub(super) const F_QUOTE: u32 = 0x81FF_8DB2;
    pub(super) const NOSEP: u32 = 0x2F8D_E7BE;
    pub(super) const SING: u32 = 0x9F43_9ECD;
    /// `plur`, `p`, `pm`, `pf`, `pn`: what the plural look-back answers yes to.
    pub(super) const PLURAL: [u32; 5] = [
        0x48D6_33B8,
        0x9FFD_DB59,
        0xD2D3_1168,
        0x25A1_94EB,
        0x1BFF_DE88,
    ];
    pub(super) const PROPER: u32 = 0x0C5A_EFEC;
    pub(super) const U: u32 = 0x0EE0_5402;
    /// The two unnamed marks `[f:"…"]` consults: no, and yes.
    pub(super) const GENDER_NO: u32 = 0x0477_E01A;
    pub(super) const GENDER_YES: u32 = 0x7E23_DCAA;
    pub(super) const S: u32 = 0x33A5_EAC2;
    pub(super) const AN: u32 = 0x2D18_87E4;
    pub(super) const THE: u32 = 0xC067_241E;
    /// French `[x]` (`jeu[x]`).
    pub(super) const X: u32 = 0xF868_32CC;
    /// Spanish `[es]` (`mes[es]`).
    pub(super) const ES: u32 = 0xAF66_AC63;
    /// German `[e]`, `[en]`, `[er]` and `[n]` (`Tag[e]`, `Minute[n]`).
    pub(super) const E: u32 = 0x0EE0_5432;
    pub(super) const EN: u32 = 0x4798_8030;
    pub(super) const ER: u32 = 0x7754_090C;
    pub(super) const N: u32 = 0x9BB7_CEB3;
}

/// Languages 2, 3 and 5, whose plural suffixes [`plural_suffix`] writes.
const FRENCH: u32 = 2;
const GERMAN: u32 = 3;
const SPANISH: u32 = 5;

/// One fixup-table entry: `{language, type, hash, position}`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Entry {
    language: u8,
    kind: u8,
    hash: u32,
    position: u8,
}

/// What a row's hash comes from: its directive name, hashed by
/// [`hash_any_case`], or the hash itself where the name is not known.
#[derive(Clone, Copy)]
enum Key {
    Name(&'static str),
    Hash(u32),
}

/// One row as written below: `{language, type, key, position}`.
#[derive(Clone, Copy)]
struct Row {
    language: u8,
    kind: u8,
    key: Key,
    position: u8,
}

/// A row whose directive name is known.
const fn n(language: u8, kind: u8, name: &'static str, position: u8) -> Row {
    Row {
        language,
        kind,
        key: Key::Name(name),
        position,
    }
}

/// A row whose directive name is not known: its hash.
const fn h(language: u8, kind: u8, hash: u32, position: u8) -> Row {
    Row {
        language,
        kind,
        key: Key::Hash(hash),
        position,
    }
}

/// The client's fixup table's rows, `{language, kind, name or hash,
/// position}`, in the client's order (by hash; rows of one hash in the order
/// the lookup tries them).
#[rustfmt::skip]
const ROWS: [Row; 59] = [
    h(18, 4, 0x0477_e01a, 1),
    n(18, 4, "m", 1),
    n(18, 4, "proper", 1),
    n(18, 4, "u", 1),
    n(4, 3, "e", 0),
    n(3, 3, "e", 0),
    h(1, 6, 0x0f42_f2a2, 2),
    n(3, 5, "einem", 2),
    n(18, 4, "pn", 1),
    n(18, 4, "pf", 1),
    n(3, 5, "den", 2),
    n(0, 5, "an", 2),
    n(18, 4, "nosep", 1),
    n(5, 3, "s", 0),
    n(0, 3, "s", 0),
    n(2, 3, "s", 0),
    n(3, 3, "s", 0),
    n(4, 3, "_", 0),
    n(18, 4, "f", 1),
    n(18, 1, "rbracket", 2),
    h(1, 6, 0x46e6_b73d, 2),
    n(3, 3, "en", 0),
    n(5, 5, "un", 2),
    n(2, 5, "un", 2),
    n(4, 5, "un", 2),
    n(18, 4, "plur", 2),
    n(4, 3, "a", 0),
    n(3, 5, "eines", 2),
    n(5, 5, "el", 2),
    n(18, 1, "lbracket", 2),
    n(4, 3, "hi", 0),
    n(4, 3, "i", 0),
    h(1, 6, 0x7339_72c1, 2),
    n(3, 3, "er", 0),
    n(18, 1, "sep", 2),
    n(3, 5, "der", 2),
    h(18, 4, 0x7e23_dcaa, 1),
    n(18, 2, "f:\"", 0),
    n(3, 5, "des", 2),
    n(3, 5, "einen", 2),
    n(18, 1, "null", 2),
    n(3, 3, "n", 0),
    n(18, 4, "n", 1),
    n(18, 4, "sing", 2),
    n(2, 5, "le", 2),
    n(18, 4, "p", 1),
    n(5, 3, "es", 0),
    n(3, 5, "ein", 2),
    n(0, 5, "the", 2),
    n(2, 3, "al", 0),
    n(18, 4, "pm", 1),
    n(3, 5, "dem", 2),
    h(1, 6, 0xe55c_d33a, 2),
    n(4, 5, "il", 2),
    n(18, 3, "\"", 0),
    n(18, 0, "b", 2),
    h(1, 6, 0xf29c_088e, 2),
    n(18, 3, "pl:\"", 0),
    n(2, 3, "x", 0),
];

/// The fixup table: [`ROWS`] with each name's hash, sorted by hash (stable,
/// so rows of one hash keep their order); the first match wins.
static TABLE: std::sync::LazyLock<[Entry; 59]> = std::sync::LazyLock::new(|| {
    let mut table = ROWS.map(|r| Entry {
        language: r.language,
        kind: r.kind,
        hash: match r.key {
            Key::Name(name) => hash_any_case(&name.encode_utf16().collect::<Vec<u16>>()),
            Key::Hash(hash) => hash,
        },
        position: r.position,
    });
    table.sort_by_key(|e| e.hash);
    table
});

/// The case-insensitive hash's 16 words, indexed by the low nibble of `mix`.
const HASH_WORDS: [u32; 16] = [
    0x92b9_a528,
    0x25d4_fc88,
    0xedcb_efb8,
    0x5106_3a80, //
    0x9134_1c61,
    0x0261_229d,
    0x726f_48ed,
    0xce1c_088c, //
    0x7625_3eb5,
    0x31e3_a0de,
    0xa2aa_d215,
    0xca7d_6d27, //
    0xa5f9_8970,
    0x0541_c365,
    0x3c14_ff04,
    0x5056_af4f, //
];

/// The hash's start values: `(hash, mix, acc)`.
const HASH_SEEDS: (u32, u32, u32) = (0x325d_1eae, 0xe2c1_5c9d, 0x2170_a28a);

/// The string hash: case-insensitive over ASCII `a`-`z`, stopping at a NUL.
/// Public for the system `Guid` record's computer-name hash
/// (`eden_client::session`'s machine id), so there is one copy.
#[must_use]
pub fn hash_any_case(units: &[u16]) -> u32 {
    let (mut hash, mut mix, mut acc) = HASH_SEEDS;
    for &u in units {
        if u == 0 {
            break;
        }
        let c = if u.wrapping_sub(0x61) <= 0x19 {
            u.wrapping_sub(0x20)
        } else {
            u
        };
        mix = u32::from(c) ^ (mix << 3);
        let slot = usize::try_from(mix & 0xF).unwrap_or(0);
        acc = acc.wrapping_add(HASH_WORDS.get(slot).copied().unwrap_or(0));
        hash ^= acc.wrapping_add(mix);
    }
    hash
}

/// the lookup with `(hash, language, position)`. `not_after_word` is the
/// position the span sits in: `true` unless the span before it was a word.
fn lookup(hash: u32, language: u32, not_after_word: bool) -> Option<&'static Entry> {
    let position = u8::from(not_after_word);
    TABLE.iter().find(|e| {
        e.hash == hash
            && (u32::from(e.language) == language || e.language == ANY)
            && (e.position == position || e.position == ANYWHERE)
    })
}

/// The span builder's span classes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SpanKind {
    /// `[`…`]`, and found in the table.
    Fixup,
    /// `<`…`>`, passed through.
    Markup,
    /// `0-9`, `A-Z`, `a-z`, `>= 0xC0`.
    Word,
    /// Anything else, escaped characters, units `1` and `3`, and a directive
    /// the table does not know.
    Other,
}

/// One span: `start..=end` in the flattened units.
#[derive(Clone, Copy, Debug)]
struct Span {
    start: usize,
    end: usize,
    kind: SpanKind,
    entry: Option<&'static Entry>,
}

const BACKSLASH: u16 = 0x5C;
const LBRACKET: u16 = 0x5B;
const RBRACKET: u16 = 0x5D;
const LT: u16 = 0x3C;
const GT: u16 = 0x3E;
const QUOTE: u16 = 0x22;
const SPACE: u16 = 0x20;

/// A word character: `0-9`, `A-Z`, `a-z`, or `>= 0xC0`.
fn is_word(u: u16) -> bool {
    matches!(u, 0x30..=0x39 | 0x41..=0x5A | 0x61..=0x7A) || u >= 0xC0
}

/// Units `1` and `3`, which every copy loop skips.
fn is_skipped(u: u16) -> bool {
    u & 0xFFFD == 1
}

/// Refuses a unit the client ends the string at or asserts on.
fn is_refused(u: u16) -> bool {
    u == 0 || u == 2 || (4..=9).contains(&u)
}

/// The span builder: classify, merge, then look every directive up.
fn build_spans(units: &[u16], language: u32) -> Vec<Span> {
    let mut spans: Vec<Span> = Vec::new();
    let (mut escape, mut in_bracket, mut in_tag) = (0u8, false, false);
    for (at, &u) in units.iter().enumerate() {
        let mut opens = false;
        let kind = if is_skipped(u) {
            SpanKind::Other
        } else {
            let decayed = escape.saturating_sub(1);
            escape = if u == BACKSLASH && escape < 2 {
                2
            } else {
                decayed
            };
            if escape != 0 {
                SpanKind::Other
            } else if u == LBRACKET || in_bracket {
                in_bracket = u != RBRACKET;
                opens = u == LBRACKET;
                SpanKind::Fixup
            } else if u == LT || in_tag {
                in_tag = u != GT;
                SpanKind::Markup
            } else if is_word(u) {
                SpanKind::Word
            } else {
                SpanKind::Other
            }
        };
        match spans.last_mut() {
            Some(last) if !opens && last.kind == kind => last.end = at,
            _ => spans.push(Span {
                start: at,
                end: at,
                kind,
                entry: None,
            }),
        }
    }

    let mut not_after_word = true;
    for span in &mut spans {
        match span.kind {
            SpanKind::Fixup => {
                let hash = directive_hash(units, span);
                span.entry = lookup(hash, language, not_after_word).or_else(|| {
                    (language != ENGLISH)
                        .then(|| lookup(hash, ENGLISH, not_after_word))
                        .flatten()
                });
                if span.entry.is_none() {
                    span.kind = SpanKind::Other;
                }
            }
            SpanKind::Markup | SpanKind::Other => not_after_word = true,
            SpanKind::Word => not_after_word = false,
        }
    }
    spans
}

/// The name a directive is hashed by: up to and including the first `"` when
/// the span's second-to-last unit is `"`, else everything between the first
/// and the last unit.
fn directive_hash(units: &[u16], span: &Span) -> u32 {
    let (start, end) = (span.start, span.end);
    let before_end = end.checked_sub(1).and_then(|i| units.get(i)).copied();
    let name = if start.saturating_add(2) < end && before_end == Some(QUOTE) {
        let first_quote = (start.saturating_add(1)..end)
            .find(|&i| units.get(i) == Some(&QUOTE))
            .unwrap_or(end);
        units.get(start.saturating_add(1)..=first_quote)
    } else if start.saturating_add(1) < end {
        units.get(start.saturating_add(1)..end)
    } else {
        None
    };
    name.map_or(0, hash_any_case)
}

/// The output: units with the origin of each.
#[derive(Default)]
struct Out {
    units: Vec<u16>,
    origins: Vec<Origin>,
}

impl Out {
    fn push(&mut self, unit: u16, origin: Origin) {
        self.units.push(unit);
        self.origins.push(origin);
    }

    fn authored(&mut self, text: &str) {
        for u in text.encode_utf16() {
            self.push(u, Origin::Template);
        }
    }

    /// Drops trailing word characters: the word a quoted form replaces.
    fn trim_word(&mut self) {
        while self.units.last().is_some_and(|&u| is_word(u)) {
            self.units.pop();
            self.origins.pop();
        }
    }

    /// Copies `from..to` with the copy loops' escape rule: units `1`/`3` are
    /// dropped, and a `\` not itself escaped is dropped and escapes the next.
    fn copy(&mut self, units: &[u16], origins: &[Origin], from: usize, to: usize) {
        let mut escape = 0u8;
        for at in from..to {
            let (Some(&u), Some(&origin)) = (units.get(at), origins.get(at)) else {
                break;
            };
            if is_skipped(u) {
                continue;
            }
            let decayed = escape.saturating_sub(1);
            if u == BACKSLASH && escape < 2 {
                escape = 2;
                continue;
            }
            self.push(u, origin);
            escape = decayed;
        }
    }

    fn into_resolved(self) -> Resolved {
        let mut runs: Vec<Run> = Vec::new();
        for (u, origin) in self.units.into_iter().zip(self.origins) {
            match runs.last_mut() {
                Some(run) if run.origin == origin => run.text.push(u),
                _ => runs.push(Run {
                    origin,
                    text: vec![u],
                }),
            }
        }
        Resolved { runs }
    }
}

/// Applies the client's fixup pass to `resolved`, in `language` (a
/// language id). `feminine_default` is the client's default-gender
/// value, which decides `[f:"…"]` when no grammar mark does.
///
/// # Errors
///
/// [`FixupError::ControlUnit`] for a unit the client cannot fix up (module
/// docs).
pub fn fixup(
    resolved: &Resolved,
    language: u32,
    feminine_default: bool,
) -> Result<Resolved, FixupError> {
    let mut units = Vec::with_capacity(resolved.len());
    let mut origins = Vec::with_capacity(resolved.len());
    for run in &resolved.runs {
        for &u in &run.text {
            if is_refused(u) {
                return Err(FixupError::ControlUnit);
            }
            units.push(u);
            origins.push(run.origin);
        }
    }
    let mut spans = build_spans(&units, language);
    let mut out = Out::default();
    for i in 0..spans.len() {
        let Some(span) = spans.get(i).copied() else {
            break;
        };
        match (span.kind, span.entry) {
            (SpanKind::Fixup, Some(entry)) => {
                directive(
                    &mut out,
                    &spans,
                    i,
                    *entry,
                    &units,
                    &origins,
                    language,
                    feminine_default,
                );
                if entry.language == 0 {
                    english(&mut out, &mut spans, i, *entry, &units);
                } else if u32::from(entry.language) == language {
                    plural_suffix(&mut out, &spans, i, *entry, language);
                }
                // The rest of Korean, French, German, Italian and Spanish
                // (articles, gendered suffixes) is pending. 18: nothing more.
            }
            _ => out.copy(&units, &origins, span.start, span.end.saturating_add(1)),
        }
    }
    Ok(out.into_resolved())
}

/// `Fixup`'s own directives, before the per-language hook.
#[allow(clippy::too_many_arguments, reason = "one call site, the loop above")]
fn directive(
    out: &mut Out,
    spans: &[Span],
    i: usize,
    entry: Entry,
    units: &[u16],
    origins: &[Origin],
    language: u32,
    feminine_default: bool,
) {
    let Some(span) = spans.get(i) else {
        return;
    };
    let quoted = |out: &mut Out, skip: usize| {
        out.trim_word();
        out.copy(
            units,
            origins,
            span.start.saturating_add(skip),
            span.end.saturating_sub(1),
        );
    };
    match entry.hash {
        name::RBRACKET => out.push(RBRACKET, Origin::Template),
        name::LBRACKET => out.push(LBRACKET, Origin::Template),
        name::SEP => {
            if !no_digit_separator_prev(spans, i) {
                // `.` for French, German, Italian and Spanish; `,` otherwise.
                let sep = if (2..=5).contains(&language) {
                    0x2E
                } else {
                    0x2C
                };
                out.push(sep, Origin::Template);
            }
        }
        name::QUOTE if plural_prev(spans, i) => quoted(out, 2),
        name::PL_QUOTE if plural_prev(spans, i) => quoted(out, 5),
        name::F_QUOTE if feminine(spans, feminine_default) => quoted(out, 4),
        _ => {}
    }
}

/// The English fixup: `[s]`, `[an]`, `[the]`.
fn english(out: &mut Out, spans: &mut [Span], i: usize, entry: Entry, units: &[u16]) {
    match entry.hash {
        name::S => {
            if plural_prev(spans, i) {
                out.authored("s");
            }
        }
        name::AN | name::THE => {
            if article_dropped(spans, i) {
                // The article goes, and so does one space after it.
                if let Some(next) = spans.get_mut(i.saturating_add(1))
                    && next.kind == SpanKind::Other
                    && next.start <= next.end
                    && units.get(next.start) == Some(&SPACE)
                {
                    next.start = next.start.saturating_add(1);
                }
            } else if entry.hash == name::THE {
                out.authored("the");
            } else {
                out.authored(indefinite(spans, i, units));
            }
        }
        _ => {}
    }
}

/// The French, German and Spanish plural suffixes: `[s]` (all three), `[x]`
/// (French), `[e]`, `[en]`, `[er]`, `[n]` (German) and `[es]` (Spanish)
/// write themselves when the plural look-back says plural, and nothing
/// otherwise.
fn plural_suffix(out: &mut Out, spans: &[Span], i: usize, entry: Entry, language: u32) {
    let suffix = match (language, entry.hash) {
        (FRENCH | GERMAN | SPANISH, name::S) => "s",
        (FRENCH, name::X) => "x",
        (GERMAN, name::E) => "e",
        (GERMAN, name::EN) => "en",
        (GERMAN, name::ER) => "er",
        (GERMAN, name::N) => "n",
        (SPANISH, name::ES) => "es",
        _ => return,
    };
    if plural_prev(spans, i) {
        out.authored(suffix);
    }
}

/// `a`, `an` before a vowel or an `8`, or `a(n)` with no word to look at.
fn indefinite(spans: &[Span], i: usize, units: &[u16]) -> &'static str {
    let Some(word) = spans
        .iter()
        .skip(i)
        .find(|s| s.kind == SpanKind::Word)
        .and_then(|s| units.get(s.start))
    else {
        return "a(n)";
    };
    let lower = char::from_u32(u32::from(*word))
        .and_then(|c| c.to_lowercase().next())
        .unwrap_or('\u{0}');
    if matches!(lower, 'a' | 'e' | 'i' | 'o' | 'u' | '8') {
        "an"
    } else {
        "a"
    }
}

/// An article is dropped when a `[proper]` or `[u]` mark follows it before
/// the next article or style directive.
fn article_dropped(spans: &[Span], i: usize) -> bool {
    for span in spans.iter().skip(i.saturating_add(1)) {
        let Some(entry) = fixup_entry(span) else {
            continue;
        };
        if entry.hash == name::PROPER || entry.hash == name::U {
            return true;
        }
        if entry.kind == TYPE_ARTICLE || entry.kind == TYPE_STYLE {
            return false;
        }
    }
    false
}

fn fixup_entry(span: &Span) -> Option<&'static Entry> {
    (span.kind == SpanKind::Fixup)
        .then_some(span.entry)
        .flatten()
}

/// The plural look-back: the nearest earlier `[plur]`, `[p]`, `[pm]`, `[pf]` or
/// `[pn]` says plural and `[sing]` says not, back to an article or style
/// directive.
fn plural_prev(spans: &[Span], i: usize) -> bool {
    for span in spans.iter().take(i).rev() {
        let Some(entry) = fixup_entry(span) else {
            continue;
        };
        match entry.kind {
            TYPE_MARK if name::PLURAL.contains(&entry.hash) => return true,
            TYPE_MARK if entry.hash == name::SING => return false,
            TYPE_ARTICLE | TYPE_STYLE => return false,
            _ => {}
        }
    }
    false
}

/// The no-separator look-back: a `[nosep]` before the number, across words and
/// markup only.
fn no_digit_separator_prev(spans: &[Span], i: usize) -> bool {
    for span in spans.iter().take(i).rev() {
        match span.kind {
            SpanKind::Other => return false,
            SpanKind::Markup | SpanKind::Word => {}
            SpanKind::Fixup => match span.entry {
                Some(e) if e.kind == TYPE_MARK && e.hash == name::NOSEP => return true,
                Some(e) if e.kind == TYPE_STYLE => return false,
                _ => {}
            },
        }
    }
    false
}

/// `[f:"…"]` applies when the first gender mark anywhere says so, else by the
/// default gender.
fn feminine(spans: &[Span], default: bool) -> bool {
    for span in spans {
        let Some(entry) = fixup_entry(span) else {
            continue;
        };
        if entry.kind == TYPE_MARK {
            if entry.hash == name::GENDER_NO {
                return false;
            }
            if entry.hash == name::GENDER_YES {
                return true;
            }
        }
    }
    default
}
