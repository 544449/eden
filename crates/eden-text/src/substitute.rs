//! Substitution and flattening — the stage after [`mod@crate::parse`].
//!
//! A parsed [`CodedString`] names *templates*; this module fills them in and
//! produces plain UTF-16 text. Where the templates come from is deliberately
//! not this crate's business: the caller supplies a [`TemplateSource`], and
//! `eden-locale` (which owns the per-language text tables) implements it. The
//! edge points that way and the crate-boundary check enforces it — a
//! `eden-text` -> `eden-locale` dependency is the shape to refuse.
//!
//! # Eden does not rewrite a buffer, and that is the termination argument
//!
//! **Retail substitutes by rewriting the wire form.** Its substitution takes one
//! `(id, template)` pair, the recursion rewrites every *leaf* segment
//! carrying that id as `CONCAT_LITERAL <expanded text> TERM_INTERMEDIATE` into
//! an alternate buffer, and the caller repeats — fetching the ids that became
//! leaves this round — until no ids remain. A *leaf* is a segment with no
//! coded segment anywhere in its parameters.
//!
//! **The client's termination argument is that templates are plain text and so
//! cannot introduce new ids. Eden does not inherit it**, for the reason
//! [`crate::MAX_NESTING_DEPTH`] exists: a template arriving from a malformed
//! archive is attacker-influenced, and the argument is false the moment one is.
//! A template containing `TERM_INTERMEDIATE` (`0x0001`) closes the rewritten
//! literal run early, so the units after it are re-read *as grammar* on the
//! next round — which is exactly how a template introduces a string id in an
//! implementation that repeats over a buffer.
//!
//! **So Eden substitutes over the tree instead, bottom-up, and the vector stops
//! existing.** A template is copied into the output as text and is never
//! re-parsed, so no template can add a node to the tree being walked. The tree
//! itself is fixed before substitution starts. Termination is therefore
//! structural rather than argued, and
//! `tests::a_template_cannot_reintroduce_a_string_id` is the test that would
//! fail if anyone reintroduced the buffer-rewriting shape.
//!
//! Resolving bottom-up is *equivalent* to retail's rounds, not merely similar:
//! retail's round order exists only because a leaf's text must be in place
//! before its parent is expanded, and a depth-first walk of the tree gives that
//! ordering directly.
//!
//! # What is bounded, and by what
//!
//! Structural termination is not enough on its own, because **expansion
//! amplifies**. A template may name `%str1%` many times, and every occurrence
//! expands the same nested segment — so a segment nested `d` deep under
//! templates with `k` placeholders each costs `k^d` expansions from an input of
//! `2d` code units. The
//! parse-time allocation bound is `O(input)`, but during flattening it is
//! unbounded without a cap on template expansion.
//!
//! Three caps, each bounding a different quantity, all of them deliberate
//! incompatibilities with a client that has none of them:
//!
//! | Cap | Bounds | Error |
//! |---|---|---|
//! | [`crate::MAX_NESTING_DEPTH`] | recursion depth | [`SubstituteError::NestingTooDeep`] |
//! | [`MAX_TEMPLATE_EXPANSIONS`] | template lookups, i.e. *work* | [`SubstituteError::TooManyExpansions`] |
//! | [`MAX_EXPANDED_UNITS`] | output units, i.e. *allocation* | [`SubstituteError::ExpansionTooLarge`] |
//!
//! The depth cap is not redundant with the other two: [`CodedString`]'s fields
//! are public, so a caller can hand [`substitute`] a tree deeper than
//! [`fn@crate::parse`] would ever build.
//!
//! **Maximum allocation.** [`MAX_EXPANDED_UNITS`] units of output, plus one
//! template held at a time. **Maximum work.** [`MAX_TEMPLATE_EXPANSIONS`] scans
//! of the longest template the source returns. Both are independent of the
//! input's size.
//!
//! # The markup divergence, enforced here
//!
//! **Markup is HONOURED in text that came
//! from a localised template, and text that came from a substituted parameter is
//! LITERAL.** This module is the single place it is enforced.
//!
//! **Why the flattener and nowhere else.** Retail's markup vulnerability
//! is not that the client honours tags, it is that its resolver flattens a
//! tree into one `wchar_t*` and thereby **forgets which characters came from a
//! client-shipped template and which came from a parameter**, one stage before
//! the parser that needs to know. Player-supplied names and chat text arrive as
//! *parameters*, so making parameters literal closes the whole
//! player-input class **by construction**: `<img fileId=N>` in a player's name renders
//! as those characters instead of making the client fetch an archive file. A
//! defence that exists because of where the data flows cannot be forgotten at a
//! call site; a sanitiser can. Two homes for the rule would let either rot
//! independently, so there is one.
//!
//! **The cost, stated plainly, in [`crate::MAX_NESTING_DEPTH`]'s voice: a client
//! string that deliberately puts markup inside a parameter will render wrong.**
//! Eden shows the tag as characters where retail would obey it. This is a
//! **deliberate incompatibility with the retail client**, accepted for the
//! injection surface it closes. Nothing on the pregame path does it — items,
//! skills and links are *nested coded segments*, not markup, and
//! a nested segment's own template text keeps [`Origin::Template`], so the
//! legitimate cases are untouched. It is not known whether any localised
//! template in the archive puts markup in a parameter, or uses `<img fileId=…>`
//! at all.
//!
//! **How the two flatteners differ, because a caller must not be able to get the
//! wrong answer by picking the obvious one:**
//!
//! - [`Resolved::to_units`] is **plain text** — the characters, nothing added.
//!   It is what a label, a log line or a test wants. It is *not* markup input
//!   and its docs say so.
//! - [`Resolved::to_markup_source`] is the markup path, and it is the one that
//!   applies the rule: every [`Origin::Coded`] run is wrapped in retail's own
//!   `<quote=N>`, whose scope is a **code-unit count and not a closing
//!   tag**, so nothing a parameter contains can end its own quoted span. It
//!   returns [`MarkupSource`], a newtype whose units can be obtained no other
//!   way — so a future `eden-text::markup` scanner taking `&MarkupSource`
//!   **cannot be handed unprotected text**, which is the structural half of the
//!   defence. That is `CharacterName`'s pattern in `eden-client`, applied here.
//!
//! **A requirement this hands to whoever writes that scanner**, recorded here
//! because it is the kind of cross-stage constraint that is correct on
//! both pages and wrong between them: **decrement the `<quote=N>` budget by the
//! units actually consumed, not by the units requested.** Retail is assumed to
//! decrement by the *requested* run length before the text callback reports what
//! it took, so a quoted span crossing a line wrap over-decrements and tag
//! parsing resumes early. Reproduce that and the escape leaks on exactly the
//! long attacker-controlled strings it exists for. Eden implements the *correct*
//! budget, which is a second deliberate divergence.

use crate::MAX_NESTING_DEPTH;
use crate::parse::{Coded, CodedString, Param, Piece};

/// `%`, which introduces a placeholder in a template.
const PERCENT: u16 = 0x0025;
/// The NUL that ends a template. Retail templates are `wchar_t const*`.
const NUL: u16 = 0x0000;
/// ASCII `0`, the base of a rendered decimal digit.
const ASCII_ZERO: u16 = 0x0030;

/// The digit-group separator the numeric renderer emits, as a fixup directive.
const SEP: [u16; 5] = [0x005B, 0x0073, 0x0065, 0x0070, 0x005D];
/// The plurality marker for a value that is not 1.
const PLUR: [u16; 6] = [0x005B, 0x0070, 0x006C, 0x0075, 0x0072, 0x005D];
/// The plurality marker for a value that is exactly 1.
const SING: [u16; 6] = [0x005B, 0x0073, 0x0069, 0x006E, 0x0067, 0x005D];

/// `<quote=` — the opening of retail's literal-budget tag
/// (markup id 4). `quote` is **void**: there is no
/// `</quote`, and the span is closed by a code-unit count rather than by a
/// closing tag, which is exactly the property that makes it usable as an
/// escape — nothing the quoted text contains can end its own span.
///
/// `N` rides in parameter slot 10, the **anonymous `=`**, which is the
/// same slot `<c=…>`, `<font=…>` and `<img=…>` use.
const QUOTE_OPEN: [u16; 7] = [0x003C, 0x0071, 0x0075, 0x006F, 0x0074, 0x0065, 0x003D];

/// `>`, which ends a tag's parameter list, as NUL does.
const TAG_CLOSE: u16 = 0x003E;

/// Maximum code units [`substitute`] will produce.
///
/// **A deliberate incompatibility**, in the same class as
/// [`crate::MAX_NESTING_DEPTH`]: retail grows its substitution buffer without
/// limit, so template amplification (see the module docs) turns a few hundred
/// units of input into arbitrarily much output.
///
/// `2^18` units is 512 KB. The largest *single* template retail can represent
/// is bounded by the string header's `u16` size field,
/// so one record cannot exceed 65,535 bytes,
/// i.e. 32,767 units — this cap is eight times that, which no legitimate
/// string approaches and no amplification survives.
pub const MAX_EXPANDED_UNITS: usize = 1 << 18;

/// Maximum number of templates [`substitute`] will expand in one call.
///
/// **A deliberate incompatibility**, and the cap that bounds *work* rather than
/// output: a template whose placeholders all resolve to nothing emits no units
/// at all, so [`MAX_EXPANDED_UNITS`] alone would let `k^d` no-op expansions run
/// (module docs). Retail has no such counter — it repeats until no ids remain
/// and relies on templates being inert.
///
/// A real string expands a handful.
pub const MAX_TEMPLATE_EXPANSIONS: u32 = 4096;

/// Supplies the localized template for a string id.
///
/// Implemented by `eden-locale`, which owns the per-language text tables and
/// the language selection retail keeps in global state.
/// The *same*
/// coded string yields different text per language, so a source is
/// language-bound and this crate never sees the language.
pub trait TemplateSource {
    /// The localized template for `id`, or `None` when the id has no entry.
    /// The returned units are the template's TEXT, already decoded.
    fn template(&self, id: u32) -> Option<Vec<u16>>;

    /// The template for a coded piece that carried `security` (its 64-bit
    /// security field, [`crate::Coded::security`]): the client's decrypt
    /// decrypts the record with it when non-zero. The default is a
    /// source with no ciphertext: [`Self::template`].
    fn template_secured(&self, id: u32, security: Option<u64>) -> Option<Vec<u16>> {
        let _ = security;
        self.template(id)
    }
}

/// Where a run of resolved text came from.
///
/// This is the provenance retail destroys and
/// the reason [`Resolved`] is a run list rather than a string. It is
/// deliberately **not** `#[non_exhaustive]`: a caller applying the parameter-escape rule must
/// handle both cases explicitly, and a `_` arm is exactly the mistake.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Origin {
    /// Text copied from a localized template — client-shipped data.
    Template,
    /// Text carried inside the coded string itself: a literal piece, a literal
    /// parameter, or the rendering of a numeric parameter. For a string that
    /// arrived from the network this is the attacker-influenced half.
    Coded,
}

/// A maximal run of resolved text with a single [`Origin`].
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Run {
    /// Where the text came from.
    pub origin: Origin,
    /// The text, as UTF-16 code units. Never empty.
    pub text: Vec<u16>,
}

/// The output of [`substitute`]: plain text with its provenance intact.
///
/// Runs are **maximal** — never empty, and no two adjacent runs share an
/// [`Origin`] — so the run list is a canonical partition of the text rather
/// than an artefact of the order templates happened to be walked in.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Resolved {
    /// The runs, in output order.
    pub runs: Vec<Run>,
}

impl Resolved {
    /// The resolved text as one flat code-unit sequence — **plain text**.
    ///
    /// The characters and nothing else: no escape syntax is added, so this is
    /// what a button label, a log line or a test wants, and it is what
    /// `eden-cli`'s pregame labels take.
    ///
    /// **This is NOT markup input, and it is not the wrong answer for one
    /// reason: nothing honours markup in it.** Calling it discards the
    /// provenance — the exact loss behind the
    /// markup vulnerability — so a `<img fileId=7>` that arrived in a parameter
    /// comes out of here as those fourteen characters. For a plain-text
    /// consumer that *is* the markup rule's outcome. **A markup scanner must
    /// take [`MarkupSource`] from [`Resolved::to_markup_source`] instead**,
    /// which is a different type precisely so this one cannot reach it.
    ///
    /// The units are UTF-16 with no surrogate-pair validation — retail has
    /// none either, so a lone surrogate
    /// survives verbatim. Use `String::from_utf16_lossy` if a `String` is
    /// wanted; this crate does not choose between lossy and fallible for you.
    #[must_use]
    pub fn to_units(&self) -> Vec<u16> {
        let mut out = Vec::with_capacity(self.len());
        for run in &self.runs {
            out.extend_from_slice(&run.text);
        }
        out
    }

    /// The resolved text prepared for a markup scanner, **with the markup
    /// rule already applied**.
    ///
    /// Template text is emitted verbatim, so its tags are there to be honoured.
    /// Every [`Origin::Coded`] run — a literal piece, a literal parameter, or a
    /// rendered numeric parameter, which is to say every character that came
    /// off the wire — is preceded by `<quote=N>` with `N` its exact code-unit
    /// length, so a scanner that implements `<quote` treats all of it as
    /// characters.
    ///
    /// **`<quote`'s scope is a count, not a closing tag**, which is what makes
    /// it safe here: a parameter containing `<quote>`, `>` or any tag cannot end
    /// its own span, because the span ends after `N` units regardless of
    /// content. It is the structural form of retail's own `<quote`
    /// primitive, applied where retail never applies it — retail emits it on
    /// no chat path at all.
    ///
    /// See the module docs for the two divergences this creates: markup
    /// deliberately placed inside a parameter by a client string renders wrong,
    /// and Eden's scanner must decrement the quote budget by units *consumed*
    /// rather than *requested*.
    ///
    /// # Allocation
    ///
    /// At most `10 × ` [`Resolved::len`]. A wrapper is `<quote=` (7) + the
    /// decimal count + `>` (1), so a run of `L` units costs `L + 8 +
    /// digits(L)`; the ratio is worst at `L == 1`, where `<quote=1>x` is ten
    /// units for one. Longer runs amortise it away, and template runs cost
    /// nothing. The fuzz target asserts this bound.
    #[must_use]
    pub fn to_markup_source(&self) -> MarkupSource {
        let mut units = Vec::with_capacity(self.len());
        for run in &self.runs {
            if run.origin == Origin::Coded {
                units.extend_from_slice(&QUOTE_OPEN);
                units.extend(decimal_units(run.text.len()));
                units.push(TAG_CLOSE);
            }
            units.extend_from_slice(&run.text);
        }
        MarkupSource { units }
    }

    /// Total code units across every run.
    #[must_use]
    pub fn len(&self) -> usize {
        self.runs
            .iter()
            .fold(0usize, |acc, run| acc.saturating_add(run.text.len()))
    }

    /// Whether the resolved text is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.runs.is_empty()
    }
}

/// Resolved text with the markup rule applied, ready for a markup scanner.
///
/// **The field is private and [`Resolved::to_markup_source`] is the only
/// constructor, and that is the whole point of the type.** A scanner written as
/// `fn markup(source: &MarkupSource)` cannot be handed plain text: the caller
/// has to go through the function that wraps parameter runs in `<quote=N>`, so
/// the markup rule is enforced by the type rather than remembered at a call
/// site. `eden-client`'s `CharacterName` uses the same shape for the same
/// reason — a capability reachable only through one narrowly-named reader.
///
/// Whoever writes `eden-text::markup` should
/// take this by reference and read [`MarkupSource::units`] once, at the top.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct MarkupSource {
    units: Vec<u16>,
}

impl MarkupSource {
    /// The prepared code units.
    ///
    /// Distinct from [`Resolved::to_units`]: this sequence carries `<quote=N>`
    /// wrappers and is meant to be *parsed*, not displayed. Showing it to a
    /// user would show the wrappers.
    #[must_use]
    pub fn units(&self) -> &[u16] {
        &self.units
    }

    /// Total code units, wrappers included.
    #[must_use]
    pub fn len(&self) -> usize {
        self.units.len()
    }

    /// Whether there is nothing to scan.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.units.is_empty()
    }
}

/// `value` as ASCII decimal code units, for a `<quote=N>` parameter.
///
/// Goes through `to_string` deliberately: the digit extraction is the one place
/// an off-by-one would silently widen or narrow a quoted span, and `std`'s
/// formatter is a better reference than a hand-rolled loop with two lint
/// suppressions on it.
fn decimal_units(value: usize) -> Vec<u16> {
    value.to_string().encode_utf16().collect()
}

/// Why substitution could not finish.
///
/// Retail has no counterpart to any of these: it asserts fatally on a missing
/// id and has no cap to exceed. Every
/// variant is `Copy` and carries plain scalars, matching
/// [`crate::EncStrError`].
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum SubstituteError {
    /// The [`TemplateSource`] has no entry for this string id.
    ///
    /// Structural validity does not imply a usable id. Retail asserts on an
    /// out-of-range id in its text cache and GWCA range-checks before every
    /// `AsyncDecodeStr` for the same reason.
    #[error("no template for string id {id}")]
    MissingTemplate {
        /// The id with no entry.
        id: u32,
    },

    /// Segment nesting exceeded [`crate::MAX_NESTING_DEPTH`].
    ///
    /// Reachable only from a hand-built tree: [`fn@crate::parse`] refuses to
    /// produce one this deep. [`CodedString`]'s fields are public, so the guard
    /// is not redundant.
    #[error("nesting deeper than the {limit}-level cap")]
    NestingTooDeep {
        /// The cap that was exceeded.
        limit: u32,
    },

    /// The resolved text exceeded [`MAX_EXPANDED_UNITS`].
    #[error("expansion exceeded the {limit}-unit output cap")]
    ExpansionTooLarge {
        /// The cap that was exceeded.
        limit: usize,
    },

    /// More than [`MAX_TEMPLATE_EXPANSIONS`] templates were expanded.
    #[error("expansion exceeded the {limit}-template work cap")]
    TooManyExpansions {
        /// The cap that was exceeded.
        limit: u32,
    },
}

/// Resolves `string` against `templates`, producing plain text with provenance.
///
/// Depth-first over the tree: a nested coded parameter is resolved before the
/// template that names it is expanded, which is what retail's round structure
/// achieves by fetching leaf ids first (module docs).
///
/// # Errors
///
/// [`SubstituteError::MissingTemplate`] for an id the source does not have, and
/// one of the three cap variants for an input that tries to run away. It cannot
/// fail in any other way: template text is copied, never re-parsed.
pub fn substitute<S>(string: &CodedString, templates: &S) -> Result<Resolved, SubstituteError>
where
    S: TemplateSource + ?Sized,
{
    let mut out = Builder::default();
    resolve_string(string, templates, 0, &mut out)?;
    Ok(Resolved { runs: out.runs })
}

/// Accumulates runs while enforcing the output and work caps.
#[derive(Debug, Default)]
struct Builder {
    runs: Vec<Run>,
    units: usize,
    expansions: u32,
}

impl Builder {
    /// Appends `text`, merging into the previous run when the origin matches.
    ///
    /// The cap is checked *before* the copy, so the peak allocation is
    /// [`MAX_EXPANDED_UNITS`] plus the one slice being appended.
    fn push(&mut self, origin: Origin, text: &[u16]) -> Result<(), SubstituteError> {
        if text.is_empty() {
            return Ok(());
        }
        let total = self.units.saturating_add(text.len());
        if total > MAX_EXPANDED_UNITS {
            return Err(SubstituteError::ExpansionTooLarge {
                limit: MAX_EXPANDED_UNITS,
            });
        }
        self.units = total;
        match self.runs.last_mut() {
            Some(run) if run.origin == origin => run.text.extend_from_slice(text),
            _ => self.runs.push(Run {
                origin,
                text: text.to_vec(),
            }),
        }
        Ok(())
    }

    /// Charges one template expansion against the work cap.
    fn charge_expansion(&mut self) -> Result<(), SubstituteError> {
        self.expansions = self.expansions.saturating_add(1);
        if self.expansions > MAX_TEMPLATE_EXPANSIONS {
            return Err(SubstituteError::TooManyExpansions {
                limit: MAX_TEMPLATE_EXPANSIONS,
            });
        }
        Ok(())
    }
}

/// Resolves every piece of one segment, in wire order.
///
/// Wire order is retail's output order: the fixup span builder walks
/// the final substituted buffer left to right and treats the leftover
/// `CONCAT_LITERAL` / `TERM_INTERMEDIATE` markers as stray punctuation,
/// so the plain text is the concatenation of
/// the literal runs and the expanded templates in the order they appear.
fn resolve_string<S>(
    string: &CodedString,
    templates: &S,
    depth: u32,
    out: &mut Builder,
) -> Result<(), SubstituteError>
where
    S: TemplateSource + ?Sized,
{
    if depth > MAX_NESTING_DEPTH {
        return Err(SubstituteError::NestingTooDeep {
            limit: MAX_NESTING_DEPTH,
        });
    }
    for piece in &string.pieces {
        match piece {
            Piece::Literal(text) => out.push(Origin::Coded, text)?,
            Piece::Coded(coded) => {
                out.charge_expansion()?;
                let template = templates
                    .template_secured(coded.id, coded.security)
                    .ok_or(SubstituteError::MissingTemplate { id: coded.id })?;
                expand_template(&template, coded, templates, depth, out)?;
            }
        }
    }
    Ok(())
}

/// Walks one template, filling its placeholders from `coded`'s parameters.
///
/// Mirrors the client's string substitution: copy verbatim
/// until `%` or the terminating NUL; classify the next five units; `%%` emits
/// one `%`; anything else consumes through the next `%`, and an unrecognised
/// token therefore **drops the whole `%...%` run**. A token with no matching
/// parameter emits nothing.
fn expand_template<S>(
    template: &[u16],
    coded: &Coded,
    templates: &S,
    depth: u32,
    out: &mut Builder,
) -> Result<(), SubstituteError>
where
    S: TemplateSource + ?Sized,
{
    let mut at = 0usize;
    loop {
        let start = at;
        while let Some(&unit) = template.get(at) {
            if unit == NUL || unit == PERCENT {
                break;
            }
            at = at.saturating_add(1);
        }
        out.push(Origin::Template, template.get(start..at).unwrap_or(&[]))?;

        // Either the end of the template or a `%`. An embedded NUL ends it:
        // retail's template is a `wchar_t const*` and cannot carry one, so
        // stopping is the only behaviour that has a counterpart.
        match template.get(at) {
            Some(&unit) if unit == PERCENT => {}
            _ => return Ok(()),
        }

        let after = at.saturating_add(1);
        // The client hashes the next five units *before* testing for `%%`, so
        // the classification is computed here for the same reason.
        let slot = placeholder_slot(token_window(template, after));

        if template.get(after) == Some(&PERCENT) {
            out.push(Origin::Template, &[PERCENT])?;
            at = after.saturating_add(1);
        } else {
            let mut end = after;
            while let Some(&unit) = template.get(end) {
                if unit == NUL || unit == PERCENT {
                    break;
                }
                end = end.saturating_add(1);
            }
            match template.get(end) {
                Some(&unit) if unit == PERCENT => at = end.saturating_add(1),
                // An unterminated `%token` ends the template, exactly as
                // the client does.
                _ => return Ok(()),
            }
        }

        if let Some(slot) = slot {
            expand_param(coded, slot, templates, depth, out)?;
        }
    }
}

/// The five-unit window the client's name hash covers, stopping short at a NUL.
///
/// The hash loop breaks on a NUL before consuming it, so a template ending
/// `"…%"` yields a short window rather than reading past the terminator.
fn token_window(template: &[u16], at: usize) -> &[u16] {
    let end = at.saturating_add(5).min(template.len());
    let window = template.get(at..end).unwrap_or(&[]);
    let stop = window
        .iter()
        .position(|&unit| unit == NUL)
        .unwrap_or(window.len());
    window.get(..stop).unwrap_or(&[])
}

/// Maps a template token window to the logical parameter slot it names.
///
/// `%num1%`-`%num6%` are slots 1-6 and `%str1%`-`%str3%` are slots 7-9;
/// every name is exactly four characters
/// plus its closing `%`, which is why the client's window is five units wide.
///
/// **A deliberate, documented divergence.** Retail hashes the window and
/// compares against nine constants; Eden compares the
/// names. The two differ only on a hash collision, where retail would expand a
/// parameter for a token that is not one of the nine. Comparing needs no
/// copy of the hash's 16-entry table, and is
/// obviously correct where an ad-hoc hash is not.
///
/// Case folding is retail's: ASCII lowercase only, so `%NUM1%` matches and a
/// non-ASCII unit is untouched.
fn placeholder_slot(window: &[u16]) -> Option<u8> {
    let [a, b, c, digit, close] = <[u16; 5]>::try_from(window).ok()?;
    if close != PERCENT {
        return None;
    }
    let digit = u8::try_from(digit.wrapping_sub(ASCII_ZERO)).ok()?;
    match [fold(a), fold(b), fold(c)] {
        [0x004E, 0x0055, 0x004D] if (1..=6).contains(&digit) => Some(digit),
        // Slots 7-9. `%str1%` is slot 7, matching `Param::Literal`'s and
        // `Param::Segment`'s `slot` fields.
        [0x0053, 0x0054, 0x0052] if (1..=3).contains(&digit) => Some(digit.saturating_add(6)),
        _ => None,
    }
}

/// Retail's case fold: ASCII `a`-`z` to upper case, everything else unchanged.
fn fold(unit: u16) -> u16 {
    if (0x0061..=0x007A).contains(&unit) {
        unit.wrapping_sub(0x0020)
    } else {
        unit
    }
}

/// Expands the first parameter of `coded` whose logical slot is `slot`.
///
/// Retail scans the segment's own parameter list left to right and stops at the
/// first match; if it reaches a terminator or concatenator first it emits
/// nothing and carries on with the template. It does not descend into nested
/// segments looking for a slot.
fn expand_param<S>(
    coded: &Coded,
    slot: u8,
    templates: &S,
    depth: u32,
    out: &mut Builder,
) -> Result<(), SubstituteError>
where
    S: TemplateSource + ?Sized,
{
    for param in &coded.params {
        match param {
            Param::Number {
                slot: at,
                value: number,
            } if *at == slot => return out.push(Origin::Coded, &render_number(*number)),
            Param::Literal { slot: at, text } if *at == slot => {
                return out.push(Origin::Coded, text);
            }
            Param::Segment { slot: at, inner } if *at == slot => {
                return resolve_string(inner, templates, depth.saturating_add(1), out);
            }
            _ => {}
        }
    }
    Ok(())
}

/// Renders a numeric parameter — the client's numeric renderer.
///
/// Decimal, no leading zeros, the fixup directive `[sep]` before every
/// remaining group of three digits, then `[plur]` unless the value is exactly
/// `1`, in which case `[sing]`. Those three markers are **emitted by the
/// parser itself** and are resolved later by the fixup engine,
/// which is `eden-locale`'s stage, not this
/// one.
///
/// A note for that stage: retail's encoder escapes `[`, `]` and `\` when it
/// writes a *literal parameter*, so a player's literal
/// bracket arrives escaped and these unescaped markers are unambiguous.
#[expect(
    clippy::integer_division,
    clippy::arithmetic_side_effects,
    reason = "`scale` is a power of ten that starts at 10^(digits-1) and is \
              only ever divided by ten `digits` times, so it is never zero; \
              `rest -= digit * scale` and `remaining -= 1` are the reference's \
              own digit extraction and cannot underflow, `digit` being \
              `rest / scale` and the loop running exactly `digits` times"
)]
fn render_number(value: u32) -> Vec<u16> {
    let (digits, mut scale) = decimal_shape(value);
    let mut out = Vec::with_capacity(16);
    let mut rest = value;
    let mut remaining = digits;
    while remaining != 0 {
        let digit = rest / scale;
        out.push(ascii_digit(digit));
        rest -= digit * scale;
        scale /= 10;
        remaining -= 1;
        if remaining != 0 && remaining % 3 == 0 {
            out.extend_from_slice(&SEP);
        }
    }
    out.extend_from_slice(if value == 1 { &SING } else { &PLUR });
    out
}

/// Decimal digit count and the matching leading power of ten.
///
/// The reference's own loop: start at `10^9` with a count of ten and divide
/// while the value is below the scale, never going below one digit — which is
/// what makes `0` render as `"0"` rather than as nothing.
#[expect(
    clippy::arithmetic_side_effects,
    reason = "`scale` is divided by ten at most nine times from 10^9, so it \
              stays a positive power of ten, and `digits` is decremented only \
              while it is greater than one. `integer_division` is deliberately \
              NOT expected here: it does not fire on `/=`, only on `/`, so \
              listing it would be an unfulfilled expectation"
)]
fn decimal_shape(value: u32) -> (u32, u32) {
    let mut scale = 1_000_000_000u32;
    let mut digits = 10u32;
    while digits > 1 && value < scale {
        digits -= 1;
        scale /= 10;
    }
    (digits, scale)
}

/// Narrows a decimal digit to its ASCII code unit.
///
/// `digit` is `rest / scale` with `scale` the leading power of ten, so it is
/// `0..=9` by construction; the fallback keeps the narrowing total without an
/// `unwrap` on a production path.
fn ascii_digit(digit: u32) -> u16 {
    ASCII_ZERO.wrapping_add(u16::try_from(digit).unwrap_or(9))
}

#[cfg(test)]
mod tests;
