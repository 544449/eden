use super::{
    MAX_EXPANDED_UNITS, MAX_TEMPLATE_EXPANSIONS, Origin, Resolved, Run, SubstituteError,
    TemplateSource, substitute,
};
use crate::MAX_NESTING_DEPTH;
use crate::parse::{Coded, CodedString, Param, Piece, parse};
use crate::test_support::le_bytes;
use crate::value::encode_u32;

/// A template table built from `&str` for readability. Every test names its
/// own ids, so nothing here is shared state a test could depend on
/// accidentally.
struct Table(Vec<(u32, Vec<u16>)>);

impl TemplateSource for Table {
    fn template(&self, id: u32) -> Option<Vec<u16>> {
        self.0
            .iter()
            .find(|(key, _)| *key == id)
            .map(|(_, text)| text.clone())
    }
}

fn table(rows: &[(u32, &str)]) -> Table {
    Table(
        rows.iter()
            .map(|(id, text)| (*id, text.encode_utf16().collect()))
            .collect(),
    )
}

/// Parses `units` and resolves it against `rows`.
fn resolve(units: &[u16], rows: &[(u32, &str)]) -> Result<Resolved, SubstituteError> {
    let tree = parse(&le_bytes(units)).expect("the fixture must parse");
    substitute(&tree, &table(rows))
}

/// The flattened text, for tests whose subject is the text and not the
/// provenance.
fn text(units: &[u16], rows: &[(u32, &str)]) -> String {
    String::from_utf16_lossy(&resolve(units, rows).expect("substitution").to_units())
}

/// `id 8` with one numeric parameter in slot 1.
fn num1(value: u32) -> Vec<u16> {
    let mut units = vec![0x0108, 0x0101];
    units.extend(encode_u32(value));
    units.push(0x0000);
    units
}

// -----------------------------------------------------------------------
// Numeric rendering — expected: the client's numeric renderer. The expected
// strings follow it (`[sep]` when `remaining % 3 == 0 && remaining != 0`, then
// `[sing]` iff the value is 1), not this implementation.
// -----------------------------------------------------------------------

#[test]
fn a_numeric_parameter_renders_as_decimal_with_sep_groups() {
    for (value, expected) in [
        (0u32, "0[plur]"),
        (1, "1[sing]"),
        (2, "2[plur]"),
        (9, "9[plur]"),
        (10, "10[plur]"),
        (100, "100[plur]"),
        (999, "999[plur]"),
        (1_000, "1[sep]000[plur]"),
        (1_001, "1[sep]001[plur]"),
        (12_345, "12[sep]345[plur]"),
        (1_234_567, "1[sep]234[sep]567[plur]"),
        (1_000_000_000, "1[sep]000[sep]000[sep]000[plur]"),
        (u32::MAX, "4[sep]294[sep]967[sep]295[plur]"),
    ] {
        assert_eq!(text(&num1(value), &[(8, "%num1%")]), expected, "{value}");
    }
}

// -----------------------------------------------------------------------
// Template scanning — expected: the client's string substitution.
// -----------------------------------------------------------------------

/// `%%` emits one `%`.
#[test]
fn a_doubled_percent_emits_one_percent() {
    assert_eq!(text(&num1(5), &[(8, "a%%b")]), "a%b");
    assert_eq!(text(&num1(5), &[(8, "%%")]), "%");
    assert_eq!(text(&num1(5), &[(8, "%%%num1%")]), "%5[plur]");
}

/// The unrecognised branch scans to the next `%` and emits nothing between
/// them, so the whole run disappears rather than surviving as text.
#[test]
fn an_unrecognised_token_drops_the_whole_percent_run() {
    assert_eq!(text(&num1(5), &[(8, "a%bogus%b")]), "ab");
    // `%num7%` is not one of the nine: numeric slots stop at 6.
    assert_eq!(text(&num1(5), &[(8, "a%num7%b")]), "ab");
    // `%str4%` likewise: text slots stop at 3.
    assert_eq!(text(&num1(5), &[(8, "a%str4%b")]), "ab");
    // A token of the wrong width never hashes to one of the nine.
    assert_eq!(text(&num1(5), &[(8, "a%num%b")]), "ab");
    assert_eq!(text(&num1(5), &[(8, "a%num11%b")]), "ab");
}

/// Running off the end of the template while looking for
/// the closing `%` finishes the substitution.
#[test]
fn an_unterminated_token_ends_the_template() {
    assert_eq!(text(&num1(5), &[(8, "a%num1")]), "a");
    assert_eq!(text(&num1(5), &[(8, "a%")]), "a");
    assert_eq!(text(&num1(5), &[(8, "a%num1%b%num1")]), "a5[plur]b");
}

/// The client's name hash folds `a`-`z` before hashing, so the token names are
/// case-insensitive. A byte-for-byte comparison would fail this.
#[test]
fn token_names_are_case_insensitive() {
    for template in ["%num1%", "%NUM1%", "%NuM1%", "%nUm1%"] {
        assert_eq!(text(&num1(5), &[(8, template)]), "5[plur]", "{template}");
    }
}

/// The scan stops at the first matching slot; a second parameter in the
/// same slot is unreachable. Wire: id 8, `%num1%` = 1, then `%num1%` = 2.
#[test]
fn the_first_parameter_with_a_matching_slot_wins() {
    let units = [0x0108, 0x0101, 0x0101, 0x0101, 0x0102, 0x0000];
    assert_eq!(text(&units, &[(8, "%num1%")]), "1[sing]");
}

/// Reaching a terminator without finding the slot emits nothing and the
/// template carries on — it is not an error.
#[test]
fn a_token_with_no_matching_parameter_emits_nothing() {
    assert_eq!(text(&num1(5), &[(8, "[%num2%]")]), "[]");
    assert_eq!(text(&num1(5), &[(8, "%num2%%num1%%num3%")]), "5[plur]");
}

/// `%str2%`/`%str3%` are slots 8 and 9, and the numeric slots reach 6.
#[test]
fn every_placeholder_name_maps_to_its_documented_slot() {
    let units = [
        0x0108, 0x0101, 0x0101, 0x0106, 0x0106, 0x0107, 0x0041, 0x0001, 0x0108, 0x0042, 0x0001,
        0x0109, 0x0043, 0x0001, 0x0000,
    ];
    let rows = &[(8, "%num1%|%num6%|%str1%%str2%%str3%")];
    assert_eq!(text(&units, rows), "1[sing]|6[plur]|ABC");
}

// -----------------------------------------------------------------------
// Recursion, and the shape that makes termination structural.
// -----------------------------------------------------------------------

/// A nested coded parameter is resolved before the template naming it is
/// expanded — retail's leaf-first round order, obtained by walking the tree
/// depth-first.
#[test]
fn a_nested_segment_parameter_is_resolved_recursively() {
    // id 8 { %str1% = segment id 9 { %str1% = segment id 10 } }
    let units = [
        0x0108, 0x010A, 0x0109, 0x010A, 0x010A, 0x0001, 0x0001, 0x0000,
    ];
    let rows = &[(8, "a<%str1%>"), (9, "b<%str1%>"), (10, "c")];
    assert_eq!(text(&units, rows), "a<b<c>>");
}

/// **The termination test.** A template is text, not grammar: control units
/// inside one are copied verbatim and never re-enter the parser. A
/// buffer-rewriting implementation — retail's shape — would close the
/// rewritten literal run at the `0x0001` and re-read `0x0108` as a string
/// id on its next round.
#[test]
fn a_template_cannot_reintroduce_a_string_id() {
    let hostile: Vec<u16> = vec![0x0041, 0x0003, 0x0108, 0x0002, 0x0001, 0x0042];
    let source = Table(vec![(8, hostile.clone())]);
    let tree = parse(&le_bytes(&num1(5))).expect("fixture parses");
    let resolved = substitute(&tree, &source).expect("substitution");
    assert_eq!(
        resolved.to_units(),
        hostile,
        "control units in a template are text, not grammar"
    );
    assert_eq!(
        resolved.runs.len(),
        1,
        "and they are one template-origin run, not a re-parse"
    );
}

/// Retail's template is a NUL-terminated `wchar_t const*` and cannot carry
/// an embedded NUL, so the only behaviour with a counterpart is to stop.
#[test]
fn an_embedded_nul_ends_a_template() {
    let source = Table(vec![(8, vec![0x0041, 0x0000, 0x0042])]);
    let tree = parse(&le_bytes(&num1(5))).expect("fixture parses");
    let resolved = substitute(&tree, &source).expect("substitution");
    assert_eq!(resolved.to_units(), vec![0x0041]);

    // Including inside a token window: the hash loop breaks on the NUL
    // before consuming it, so `%nu\0m1%` is not `%num1%`.
    let split = Table(vec![(8, vec![0x0025, 0x006E, 0x0075, 0x0000, 0x0031])]);
    let tree = parse(&le_bytes(&num1(5))).expect("fixture parses");
    assert!(substitute(&tree, &split).expect("substitution").is_empty());
}

// -----------------------------------------------------------------------
// Provenance — the seam the markup question turns on.
// -----------------------------------------------------------------------

/// Template text and coded text stay apart, and the runs are maximal.
#[test]
fn provenance_separates_template_text_from_coded_text() {
    // id 8 { %str1% = "<b>" }, then a top-level literal "!".
    let units = [
        0x0108, 0x0107, 0x003C, 0x0062, 0x003E, 0x0001, 0x0003, 0x0021, 0x0001, 0x0000,
    ];
    let resolved = resolve(&units, &[(8, "[%str1%]")]).expect("substitution");
    let run = |origin, s: &str| Run {
        origin,
        text: s.encode_utf16().collect(),
    };
    assert_eq!(
        resolved.runs,
        vec![
            run(Origin::Template, "["),
            run(Origin::Coded, "<b>"),
            run(Origin::Template, "]"),
            // The trailing literal piece merges with nothing: the run
            // before it is template text.
            run(Origin::Coded, "!"),
        ],
    );
    assert_eq!(String::from_utf16_lossy(&resolved.to_units()), "[<b>]!");
}

/// Runs are a canonical partition: never empty, never two adjacent with the
/// same origin. A template whose placeholder resolves to nothing would
/// otherwise split one template run in two.
#[test]
fn runs_are_maximal() {
    let resolved = resolve(&num1(5), &[(8, "a%num2%b%num3%c%num1%d")]).expect("substitution");
    assert_eq!(
        resolved.runs.len(),
        3,
        "abc / 5[plur] / d, not five runs: {:?}",
        resolved.runs
    );
    assert_maximal(&resolved);
}

fn assert_maximal(resolved: &Resolved) {
    for (index, run) in resolved.runs.iter().enumerate() {
        assert!(!run.text.is_empty(), "run {index} is empty");
        if let Some(previous) = index.checked_sub(1).and_then(|i| resolved.runs.get(i)) {
            assert_ne!(
                previous.origin, run.origin,
                "run {index} shares an origin with the run before it"
            );
        }
    }
    assert_eq!(
        resolved.len(),
        resolved.to_units().len(),
        "len() must agree with the flattened output"
    );
}

// -----------------------------------------------------------------------
// The markup rule: honour markup in templates, treat
// substituted parameters as literal.
//
// Basis for the escape mechanism: the client's markup (`<quote` is void;
// `<quote=N>` makes the next N code units literal, budget-scoped rather than closed
// by a tag), with `N` riding in the anonymous `=` parameter. `decode_quoted` below
// reads the output back the way a scanner implementing the budget rule would, so
// the expected partition is not simply this implementation restated.
// -----------------------------------------------------------------------

/// **The assertion the rule exists for.** A `<img fileId=…>` that arrived
/// in a player-supplied parameter must reach a markup scanner as
/// characters, never as a tag — markup's only
/// unbounded archive-read capability.
#[test]
fn an_img_fileid_in_a_parameter_is_literal_not_a_tag() {
    // id 8 { %str1% = "<img fileId=7>" }, template "Hi %str1%!".
    let injected = "<img fileId=7>";
    let mut units = vec![0x0108, 0x0107];
    units.extend(injected.encode_utf16());
    units.extend_from_slice(&[0x0001, 0x0000]);

    let resolved = resolve(&units, &[(8, "Hi %str1%!")]).expect("substitution");

    // Plain text: the tag is characters, which is already the rule's
    // outcome for a consumer with no markup pass.
    assert_eq!(
        String::from_utf16_lossy(&resolved.to_units()),
        "Hi <img fileId=7>!"
    );

    // Markup source: the tag sits inside a counted quote span, so a scanner
    // never sees a `<` it may open.
    let source = resolved.to_markup_source();
    assert_eq!(
        String::from_utf16_lossy(source.units()),
        "Hi <quote=14><img fileId=7>!",
        "the parameter must be wrapped, and 14 is its exact unit length"
    );
    assert_eq!(
        decode_quoted(source.units()),
        resolved.runs,
        "reading it back with the budget rule must recover the partition"
    );
}

/// The other half of the rule: a template's own markup is untouched, with
/// no wrapper and no escaping.
#[test]
fn markup_in_a_template_is_honoured_and_left_verbatim() {
    let resolved = resolve(&num1(5), &[(8, "<c=@ItemRare><b>x</b></c>")]).expect("substitution");
    let source = resolved.to_markup_source();
    assert_eq!(
        String::from_utf16_lossy(source.units()),
        "<c=@ItemRare><b>x</b></c>",
        "template text must reach the scanner unmodified"
    );
    assert_eq!(source.units(), resolved.to_units());
}

/// **A run's origin is its provenance, never its content.** Parameter text
/// that *looks* like a template — placeholders, tags — stays `Coded` and
/// stays quoted, and its `%num1%` is not expanded, because template text is
/// the only thing ever scanned for `%`.
#[test]
fn a_parameters_origin_is_its_provenance_not_its_content() {
    let hostile = "%num1%<b>";
    let mut units = vec![0x0108, 0x0107];
    units.extend(hostile.encode_utf16());
    units.extend_from_slice(&[0x0001, 0x0101, 0x0109, 0x0000]);

    let resolved = resolve(&units, &[(8, "[%str1%]")]).expect("substitution");
    assert_eq!(
        String::from_utf16_lossy(&resolved.to_units()),
        "[%num1%<b>]",
        "a parameter is never rescanned for placeholders"
    );
    assert_eq!(
        resolved.runs.iter().map(|r| r.origin).collect::<Vec<_>>(),
        vec![Origin::Template, Origin::Coded, Origin::Template],
    );
    assert_eq!(
        String::from_utf16_lossy(resolved.to_markup_source().units()),
        "[<quote=9>%num1%<b>]",
    );
}

/// Nesting: a nested segment's template text is template text and is NOT
/// quoted, while the parameter *inside* it still is. Promotion cannot
/// happen in either direction.
#[test]
fn nesting_does_not_promote_parameter_text_to_template_status() {
    // id 8 { %str1% = segment id 9 { %str1% = "<b>" } }
    let mut units = vec![0x0108, 0x010A, 0x0109, 0x0107];
    units.extend("<b>".encode_utf16());
    units.extend_from_slice(&[0x0001, 0x0001, 0x0000]);

    let resolved = resolve(&units, &[(8, "a%str1%c"), (9, "<u>%str1%</u>")]).expect("substitution");
    assert_eq!(
        String::from_utf16_lossy(resolved.to_markup_source().units()),
        "a<u><quote=3><b></u>c",
        "the nested template's <u> is honoured; the parameter's <b> is not"
    );
    assert_eq!(
        decode_quoted(resolved.to_markup_source().units()),
        resolved.runs
    );
}

/// A parameter carrying the escape syntax itself cannot break out: `<quote`
/// is void and its span is a **count**, so nothing in the quoted text ends
/// it early.
#[test]
fn a_parameter_containing_quote_syntax_cannot_end_its_own_span() {
    let breakout = "<quote=1>>x";
    let mut units = vec![0x0108, 0x0107];
    units.extend(breakout.encode_utf16());
    units.extend_from_slice(&[0x0001, 0x0000]);

    let resolved = resolve(&units, &[(8, "%str1%<b>")]).expect("substitution");
    let source = resolved.to_markup_source();
    assert_eq!(
        String::from_utf16_lossy(source.units()),
        "<quote=11><quote=1>>x<b>",
        "one wrapper, counting all 11 units of the parameter"
    );
    // The decoder proves it: everything the attacker wrote lands in ONE
    // Coded run, and the template's <b> is the only honoured markup.
    assert_eq!(decode_quoted(source.units()), resolved.runs);
}

/// Reads a [`MarkupSource`] the way the retail scanner
/// would: `<quote=N>` makes the next N units
/// literal, everything else is honoured markup. Independent of
/// `to_markup_source` — it parses digits and counts, it does not consult
/// the run list.
///
/// Ambiguous only if *template* text itself spells `<quote=`, which is
/// honoured markup by the rule; every caller here avoids that, and the
/// property test guards on it.
fn decode_quoted(units: &[u16]) -> Vec<Run> {
    let open: Vec<u16> = "<quote=".encode_utf16().collect();
    let mut runs: Vec<Run> = Vec::new();
    let mut at = 0usize;
    while at < units.len() {
        if let Some((text, next)) = quoted_span(units, at, &open) {
            runs.push(Run {
                origin: Origin::Coded,
                text,
            });
            at = next;
            continue;
        }
        let unit = units.get(at).copied().unwrap_or(0);
        match runs.last_mut() {
            Some(run) if run.origin == Origin::Template => run.text.push(unit),
            _ => runs.push(Run {
                origin: Origin::Template,
                text: vec![unit],
            }),
        }
        at = at.saturating_add(1);
    }
    runs
}

/// A `<quote=N>` span starting at `at`, as its N literal units and the
/// index just past them. `None` if there is no well-formed span here.
///
/// `>` is spelled as a literal rather than taken from the implementation's
/// `TAG_CLOSE`, so this check shares no constant with the code it checks.
fn quoted_span(units: &[u16], at: usize, open: &[u16]) -> Option<(Vec<u16>, usize)> {
    const CLOSE: u16 = 0x003E;
    if !units.get(at..)?.starts_with(open) {
        return None;
    }
    let mut cursor = at.checked_add(open.len())?;
    let mut digits = String::new();
    while let Some(&unit) = units.get(cursor) {
        if unit == CLOSE {
            break;
        }
        digits.push(char::from_u32(u32::from(unit))?);
        cursor = cursor.checked_add(1)?;
    }
    if units.get(cursor) != Some(&CLOSE) {
        return None;
    }
    let start = cursor.checked_add(1)?;
    let end = start.checked_add(digits.parse::<usize>().ok()?)?;
    Some((units.get(start..end)?.to_vec(), end))
}

// -----------------------------------------------------------------------
// Malformed input.
// -----------------------------------------------------------------------

/// An id the table does not have
/// is a domain error, not a panic and not an empty string. Retail asserts
/// fatally in its text cache.
#[test]
fn an_id_with_no_entry_is_a_typed_error() {
    assert_eq!(
        resolve(&num1(5), &[]).unwrap_err(),
        SubstituteError::MissingTemplate { id: 8 }
    );
    // Including one reached only through a nested segment.
    let units = [0x0108, 0x010A, 0x0109, 0x0001, 0x0000];
    assert_eq!(
        resolve(&units, &[(8, "%str1%")]).unwrap_err(),
        SubstituteError::MissingTemplate { id: 9 }
    );
}

/// The work cap. Four `%str1%` per template over a nested chain is `4^d`
/// expansions from `2d` units of input — the amplification the module docs
/// describe, and it emits nothing at all, so the output cap never sees it.
#[test]
fn amplification_that_emits_nothing_still_hits_the_work_cap() {
    const DEPTH: usize = 24;
    let mut units = vec![0x0108];
    for _ in 0..DEPTH {
        units.extend_from_slice(&[0x010A, 0x0108]);
    }
    units.extend(std::iter::repeat_n(0x0001, DEPTH));
    units.push(0x0000);

    let rows = &[(8, "%str1%%str1%%str1%%str1%")];
    assert_eq!(
        resolve(&units, rows).unwrap_err(),
        SubstituteError::TooManyExpansions {
            limit: MAX_TEMPLATE_EXPANSIONS
        },
    );
}

/// The output cap, reached without deep nesting: three pieces naming one
/// oversized template. `MAX_EXPANDED_UNITS` is a bound on allocation, so it
/// must hold whatever the source returns.
#[test]
fn oversized_templates_hit_the_output_cap() {
    let units = [0x0108, 0x0002, 0x0108, 0x0002, 0x0108, 0x0000];
    let big = vec![0x0041u16; MAX_EXPANDED_UNITS.div_euclid(2)];
    let source = Table(vec![(8, big)]);
    let tree = parse(&le_bytes(&units)).expect("fixture parses");
    assert_eq!(
        substitute(&tree, &source).unwrap_err(),
        SubstituteError::ExpansionTooLarge {
            limit: MAX_EXPANDED_UNITS
        },
    );
}

/// Exactly at the output cap is accepted; one unit past it is not. Without
/// this pair the cap could be off by one in either direction and every
/// other test would still pass.
#[test]
fn the_output_cap_is_inclusive() {
    let tree = parse(&le_bytes(&num1(5))).expect("fixture parses");

    let at = Table(vec![(8, vec![0x0041u16; MAX_EXPANDED_UNITS])]);
    assert_eq!(
        substitute(&tree, &at).expect("at the cap").len(),
        MAX_EXPANDED_UNITS
    );

    let past = Table(vec![(
        8,
        vec![0x0041u16; MAX_EXPANDED_UNITS.saturating_add(1)],
    )]);
    assert_eq!(
        substitute(&tree, &past).unwrap_err(),
        SubstituteError::ExpansionTooLarge {
            limit: MAX_EXPANDED_UNITS
        },
    );
}

/// `parse` cannot build a tree past the depth cap, but `CodedString`'s
/// fields are public, so `substitute` carries its own guard. Without it a
/// hand-built tree is a stack overflow.
#[test]
fn a_hand_built_tree_past_the_depth_cap_is_refused() {
    fn nest(depth: u32) -> CodedString {
        let mut inner = CodedString {
            pieces: vec![Piece::Coded(Coded {
                id: 9,
                security: None,
                params: Vec::new(),
            })],
        };
        for _ in 0..depth {
            inner = CodedString {
                pieces: vec![Piece::Coded(Coded {
                    id: 8,
                    security: None,
                    params: vec![Param::Segment { slot: 7, inner }],
                })],
            };
        }
        inner
    }

    let rows = table(&[(8, "%str1%"), (9, "x")]);
    assert!(substitute(&nest(MAX_NESTING_DEPTH), &rows).is_ok());
    assert_eq!(
        substitute(&nest(MAX_NESTING_DEPTH + 2), &rows).unwrap_err(),
        SubstituteError::NestingTooDeep {
            limit: MAX_NESTING_DEPTH
        },
    );

    // And a much deeper one is refused at the same depth rather than
    // recursing to the bottom of it.
    //
    // The depth here is bounded by `CodedString`'s **`Drop`**, not by
    // `substitute`: `Param::Segment` owns its `inner`, so dropping a
    // hand-built tree recurses once per level and a 20,000-level one
    // overflows the stack in this test's own teardown, before `substitute`
    // is reached. `parse` caps at `MAX_NESTING_DEPTH`, so no parsed tree
    // can reach that; a hand-built one can, and that is a hazard of the
    // type rather than of this module.
    assert_eq!(
        substitute(&nest(1_000), &rows).unwrap_err(),
        SubstituteError::NestingTooDeep {
            limit: MAX_NESTING_DEPTH
        },
    );
}

/// An empty coded string resolves to nothing rather than failing.
#[test]
fn an_empty_tree_resolves_to_empty_text() {
    let resolved = substitute(&CodedString::default(), &table(&[])).expect("substitution");
    assert!(resolved.is_empty());
    assert_eq!(resolved.to_units(), []);
    assert_eq!(resolved.len(), 0);
}

// -----------------------------------------------------------------------
// Properties. Weaker checks, but they run on every push, and the caps are
// exactly the kind of invariant a hand-written case set misses.
// -----------------------------------------------------------------------
mod properties {
    use super::super::{MAX_EXPANDED_UNITS, Origin, SubstituteError, TemplateSource, substitute};
    use crate::parse::parse;
    use crate::test_support::le_bytes;

    /// A template source the generator controls. `shape` selects between
    /// template bodies that are progressively nastier: a plain one, one
    /// that re-expands its own slot several times (amplification), one
    /// carrying encoded-string control units, and one that is missing.
    struct Generated {
        shape: u8,
        body: Vec<u16>,
    }

    impl TemplateSource for Generated {
        fn template(&self, id: u32) -> Option<Vec<u16>> {
            if self.shape & 0x80 != 0 && id.is_multiple_of(3) {
                return None;
            }
            let mut out = self.body.clone();
            match self.shape & 0x03 {
                0 => {}
                1 => out.extend("%str1%%str1%%str2%%num1%".encode_utf16()),
                2 => out.extend([0x0000, 0x0001, 0x0003, 0x010A, 0x0025]),
                _ => {
                    for _ in 0..4 {
                        out.extend("%str1%".encode_utf16());
                    }
                }
            }
            Some(out)
        }
    }

    quickcheck::quickcheck! {
        /// Substitution never panics and never hangs on a parsed tree,
        /// whatever the source returns.
        fn qc_substitution_never_panics(units: Vec<u16>, shape: u8, body: Vec<u16>) -> bool {
            let Ok(tree) = parse(&le_bytes(&units)) else { return true };
            let _ = substitute(&tree, &Generated { shape, body });
            true
        }

        /// Success implies the output cap held. This is the property the
        /// cap exists for, and it fails if the check ever moves after the
        /// copy.
        fn qc_output_respects_the_cap(units: Vec<u16>, shape: u8, body: Vec<u16>) -> bool {
            let Ok(tree) = parse(&le_bytes(&units)) else { return true };
            match substitute(&tree, &Generated { shape, body }) {
                Ok(resolved) => resolved.len() <= MAX_EXPANDED_UNITS
                    && resolved.to_units().len() == resolved.len(),
                Err(_) => true,
            }
        }

        /// Runs stay maximal however the generator interleaves origins.
        fn qc_runs_stay_maximal(units: Vec<u16>, shape: u8, body: Vec<u16>) -> bool {
            let Ok(tree) = parse(&le_bytes(&units)) else { return true };
            let Ok(resolved) = substitute(&tree, &Generated { shape, body }) else {
                return true;
            };
            let mut previous: Option<Origin> = None;
            for run in &resolved.runs {
                if run.text.is_empty() || previous == Some(run.origin) {
                    return false;
                }
                previous = Some(run.origin);
            }
            true
        }

        /// **The markup rule holds for every input the fuzzer reaches.**
        /// Reading the markup source back with the budget rule must
        /// recover exactly the run partition, which fails on a wrong
        /// `<quote=N>` count, a missing wrapper, or a wrapper placed on a
        /// template run.
        ///
        /// Guarded on no *template* run spelling `<quote=` — a template
        /// that does is honoured markup by the rule, and the ambiguity is
        /// in this check, not in the code. A quoted run may contain it
        /// freely; that is the point, and
        /// `a_parameter_containing_quote_syntax_cannot_end_its_own_span`
        /// covers it directly.
        fn qc_markup_source_round_trips(units: Vec<u16>, shape: u8, body: Vec<u16>) -> bool {
            let Ok(tree) = parse(&le_bytes(&units)) else { return true };
            let Ok(resolved) = substitute(&tree, &Generated { shape, body }) else {
                return true;
            };
            let open: Vec<u16> = "<quote=".encode_utf16().collect();
            let ambiguous = resolved.runs.iter().any(|run| {
                run.origin == Origin::Template
                    && run.text.windows(open.len()).any(|w| w == open.as_slice())
            });
            if ambiguous {
                return true;
            }
            super::decode_quoted(resolved.to_markup_source().units()) == resolved.runs
        }

        /// A missing id is reported as a missing id, never as a cap.
        fn qc_an_empty_source_reports_a_missing_template(units: Vec<u16>) -> bool {
            let Ok(tree) = parse(&le_bytes(&units)) else { return true };
            struct Empty;
            impl TemplateSource for Empty {
                fn template(&self, _id: u32) -> Option<Vec<u16>> { None }
            }
            match substitute(&tree, &Empty) {
                Ok(resolved) => resolved.runs.iter().all(|r| r.origin == Origin::Coded),
                Err(err) => matches!(err, SubstituteError::MissingTemplate { .. }),
            }
        }
    }
}
