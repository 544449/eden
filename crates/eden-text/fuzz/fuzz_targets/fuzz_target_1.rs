#![no_main]

use eden_text::{
    MAX_EXPANDED_UNITS, Origin, Piece, Resolved, Run, SubstituteError, TemplateSource, parse,
    substitute,
};
use libfuzzer_sys::fuzz_target;

// The encoded-string parser and the substitution pass that follows it.
// A coded string is the most plausible route by which attacker-influenced bytes
// reach a parser in this client. The retail client aborts the process on a
// malformed string, and server-supplied strings are not to be trusted, so
// "it never panics" is the property that matters most here.
//
// `parse` takes the little-endian UTF-16 bytes directly, so the fuzz input is
// the wire form with no adapter in between. Three things are being hunted in
// the parser:
//
//   1. A panic of any kind -- index, arithmetic overflow in the base-0x7F00
//      accumulate (which is deliberately wrapping, so a plain `*` here would
//      be a debug-build panic), or an `unwrap` on a production path.
//   2. A stack overflow from nested segments. `0x010A`-`0x010C` recurse, and
//      `MAX_NESTING_DEPTH` is Eden's deliberate cap (GWCA has none);
//      libFuzzer's own stack check is what would catch it going missing.
//   3. Unbounded allocation. Every Vec element the parser pushes consumes at
//      least one code unit first, so the tree is O(input) by construction --
//      the assertion below is that invariant made checkable, and it is what
//      would fail if a future edit ever sized an allocation from the input
//      rather than from what the input actually contains.
//
// And three more in `substitute`, which is where the interesting failure now
// lives, because **the templates are a second input and they are not bounded by
// the first one**:
//
//   4. Non-termination or runaway allocation from template amplification. A
//      template naming `%str1%` k times re-expands the same nested segment k
//      times, so a segment nested d deep costs k^d expansions from 2d code
//      units of input. `MAX_TEMPLATE_EXPANSIONS` and `MAX_EXPANDED_UNITS` are
//      the caps; a libFuzzer timeout or OOM is what catches either going
//      missing, and the length assertion below catches the output cap being
//      checked one copy too late.
//   5. A template that reintroduces a string id. If substitution rewrote the
//      wire form, a template carrying `TERM_INTERMEDIATE` would close the
//      literal run early and the units after it would be re-read as grammar.
//      `Generated` below deliberately emits those control units into
//      templates: Eden copies them as text, and if anyone ever introduces the
//      buffer-rewriting shape this target is where the resulting loop shows up.
//   6. Provenance being lost or smeared, and with it the markup rule --
//      markup honoured in template text, literal in
//      substituted parameters. `Resolved::to_markup_source` enforces it by
//      wrapping every `Origin::Coded` run in `<quote=N>`, so the run
//      maximality AND the round trip through the `<quote=N>` budget rule are asserted
//      rather than assumed. `Generated` emits `<`, `>` and whole tags into
//      both templates and parameters, which is what makes the round trip a
//      real test of the counts rather than of ASCII text.
//
// The template source is driven by the fuzz input itself, so the corpus
// continues to be a corpus of *coded strings* -- every existing entry still
// exercises the parser exactly as before -- while additionally driving a
// different template table per entry.
//
// Note the property tests in `crates/eden-text/src/tests.rs` and
// `crates/eden-text/src/substitute.rs` cover the same invariants on stable and
// run on every push; this target is the deeper sweep that can spend hours on
// the corpus, following the pattern set by `crates/eden-core` and
// `crates/eden-container`.
fuzz_target!(|data: &[u8]| {
    let Ok(tree) = parse(data) else {
        return;
    };

    // A successful parse must not have invented data. Counting nodes also
    // walks the whole tree, which is what makes a cyclic or absurdly deep
    // structure show up as a hang or a stack overflow rather than passing
    // silently.
    let units = data.len() / 2;
    assert!(
        count_nodes(&tree.pieces) <= units,
        "tree has more nodes than the input has code units ({units})"
    );

    let source = Generated::from(data);
    match substitute(&tree, &source) {
        Ok(resolved) => check_resolved(&resolved),
        // Every failure must be one of the four named ones. A different
        // variant reaching here means a new failure mode arrived without
        // anyone deciding what it is.
        Err(
            SubstituteError::MissingTemplate { .. }
            | SubstituteError::NestingTooDeep { .. }
            | SubstituteError::ExpansionTooLarge { .. }
            | SubstituteError::TooManyExpansions { .. },
        ) => {}
        Err(other) => panic!("unclassified substitution failure: {other:?}"),
    }
});

/// The invariants `Resolved` and `MarkupSource` promise.
fn check_resolved(resolved: &Resolved) {
    // The allocation cap. This fails if the check ever moves after the copy.
    assert!(
        resolved.len() <= MAX_EXPANDED_UNITS,
        "resolved {} units, past the {MAX_EXPANDED_UNITS}-unit cap",
        resolved.len()
    );
    assert_eq!(
        resolved.to_units().len(),
        resolved.len(),
        "len() disagrees with the flattened output"
    );

    // Runs are maximal: never empty, never two adjacent sharing an origin.
    let mut previous: Option<Origin> = None;
    for (index, run) in resolved.runs.iter().enumerate() {
        assert!(!run.text.is_empty(), "run {index} is empty");
        assert!(
            previous != Some(run.origin),
            "runs {index} and its predecessor share an origin"
        );
        previous = Some(run.origin);
    }

    check_markup_source(resolved);
}

/// The markup rule, asserted end to end.
fn check_markup_source(resolved: &Resolved) {
    let source = resolved.to_markup_source();

    // The stated allocation bound: a wrapper is `<quote=` + digits + `>`, and
    // the ratio is worst at a one-unit run (`<quote=1>x`, ten for one).
    assert!(
        source.len() <= resolved.len().saturating_mul(10),
        "markup source is {} units for {} of text, past the 10x bound",
        source.len(),
        resolved.len()
    );

    // Reading it back the way a markup scanner reads it
    // must recover the exact partition -- this fails on a wrong count, a
    // missing wrapper, or a wrapper on a template run.
    //
    // Guarded on no TEMPLATE run spelling `<quote=`: such a template is
    // honoured markup by the rule, so the ambiguity is in this check and
    // not in the code. A quoted run may contain it freely, and that is the
    // case worth reaching.
    let open: Vec<u16> = "<quote=".encode_utf16().collect();
    let ambiguous = resolved.runs.iter().any(|run| {
        run.origin == Origin::Template && run.text.windows(open.len()).any(|w| w == open.as_slice())
    });
    if !ambiguous {
        assert_eq!(
            decode_quoted(source.units()),
            resolved.runs,
            "the markup source does not read back as the runs that built it"
        );
    }
}

/// Reads a markup source back: `<quote=N>` makes the next N code units
/// literal; everything else is honoured markup. Independent of `to_markup_source` -- it parses
/// digits and counts, and never consults the run list.
fn decode_quoted(units: &[u16]) -> Vec<Run> {
    let open: Vec<u16> = "<quote=".encode_utf16().collect();
    let mut runs: Vec<Run> = Vec::new();
    let mut at = 0usize;
    while at < units.len() {
        if units.get(at..).is_some_and(|rest| rest.starts_with(&open)) {
            let mut cursor = at + open.len();
            let mut count = String::new();
            while let Some(&unit) = units.get(cursor) {
                if unit == 0x003E {
                    break;
                }
                count.push(char::from_u32(u32::from(unit)).unwrap_or('?'));
                cursor += 1;
            }
            if units.get(cursor) == Some(&0x003E) {
                if let Ok(count) = count.parse::<usize>() {
                    let start = cursor + 1;
                    if let Some(text) = start.checked_add(count).and_then(|e| units.get(start..e)) {
                        runs.push(Run {
                            origin: Origin::Coded,
                            text: text.to_vec(),
                        });
                        at = start + count;
                        continue;
                    }
                }
            }
        }
        let unit = units.get(at).copied().unwrap_or(0);
        match runs.last_mut() {
            Some(run) if run.origin == Origin::Template => run.text.push(unit),
            _ => runs.push(Run {
                origin: Origin::Template,
                text: vec![unit],
            }),
        }
        at += 1;
    }
    runs
}

/// A template table the fuzzer controls.
///
/// `shape` picks the template body; the body itself is drawn from the input, so
/// a template can carry any code unit including the control vocabulary. The
/// body is deliberately short -- a long one would make each run scan
/// `MAX_TEMPLATE_EXPANSIONS` times over it and destroy throughput without
/// reaching a state a short one cannot.
struct Generated {
    shape: u8,
    body: Vec<u16>,
}

impl Generated {
    const BODY_UNITS: usize = 32;
}

impl From<&[u8]> for Generated {
    fn from(data: &[u8]) -> Self {
        // The first byte is also the low half of the leading value word, so
        // reusing it keeps the corpus a corpus of coded strings while still
        // varying the table across entries.
        let shape = data.first().copied().unwrap_or(0);
        let body = data
            .chunks_exact(2)
            .take(Self::BODY_UNITS)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        Self { shape, body }
    }
}

impl TemplateSource for Generated {
    fn template(&self, id: u32) -> Option<Vec<u16>> {
        // A table with holes: `MissingTemplate` is a reachable outcome, and an
        // id reached only through a nested segment must report it too.
        if self.shape & 0x80 != 0 && id % 3 == 0 {
            return None;
        }
        let mut out = self.body.clone();
        match self.shape & 0x07 {
            0 => {}
            // Ordinary placeholders across both slot families.
            1 => out.extend("%num1%%num6%%str1%%str2%%str3%".encode_utf16()),
            // Tokens that do not resolve, plus the doubled-percent case.
            2 => out.extend("%%%bogus%%num7%%str4%%".encode_utf16()),
            // Encoded-string control units inside a template. These are text
            // here; in a buffer-rewriting implementation they are grammar.
            3 => out.extend([0x0000, 0x0001, 0x0002, 0x0003, 0x010A, 0x0025]),
            // Real markup on the template side, plus a slot whose parameter
            // carries attacker-shaped markup -- the rule's exact case.
            6 => out.extend("<c=@Warning><b>%str1%</b><img fileId=7>".encode_utf16()),
            // Amplification: one slot expanded many times per level.
            4 | 5 => {
                for _ in 0..8 {
                    out.extend("%str1%".encode_utf16());
                }
            }
            // Amplification with output, so the output cap is the one that
            // trips rather than the work cap.
            _ => {
                out.extend([0x0041; 64]);
                for _ in 0..4 {
                    out.extend("%str1%%str2%".encode_utf16());
                }
            }
        }
        Some(out)
    }
}

/// Total tree nodes: every piece, parameter and literal code unit.
fn count_nodes(pieces: &[Piece]) -> usize {
    let mut total = 0usize;
    for piece in pieces {
        total = total.saturating_add(1);
        match piece {
            Piece::Literal(text) => total = total.saturating_add(text.len()),
            Piece::Coded(coded) => {
                for param in &coded.params {
                    total = total.saturating_add(1);
                    match param {
                        eden_text::Param::Literal { text, .. } => {
                            total = total.saturating_add(text.len());
                        }
                        eden_text::Param::Segment { inner, .. } => {
                            total = total.saturating_add(count_nodes(&inner.pieces));
                        }
                        eden_text::Param::Number { .. } => {}
                    }
                }
            }
        }
    }
    total
}
