//! Tests for [`crate::markup`].
//!
//! The example strings are invented, and no chat content appears here.

use super::*;
use crate::substitute::{Origin, Resolved, Run};

fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

/// `(text, style)` for every non-empty span.
fn runs(source: &str) -> Vec<(String, SpanStyle)> {
    let input = units(source);
    parse(&input)
        .spans
        .iter()
        .filter(|s| !s.units.is_empty())
        .map(|s| (String::from_utf16_lossy(&input[s.units.clone()]), s.style))
        .collect()
}

/// `(text, break_before, indent, bullet)` for every span.
fn layout(source: &str) -> Vec<(String, Break, u8, bool)> {
    let input = units(source);
    parse(&input)
        .spans
        .iter()
        .map(|s| {
            (
                String::from_utf16_lossy(&input[s.units.clone()]),
                s.break_before,
                s.indent,
                s.bullet,
            )
        })
        .collect()
}

fn text_of(source: &str) -> String {
    runs(source).into_iter().map(|(t, _)| t).collect()
}

fn plain() -> SpanStyle {
    SpanStyle::default()
}

fn flags(flags: u32) -> SpanStyle {
    SpanStyle {
        flags,
        ..SpanStyle::default()
    }
}

fn colour(argb: u32) -> SpanStyle {
    SpanStyle {
        colour: Some(argb),
        ..SpanStyle::default()
    }
}

fn slice(source: &str, range: Option<Range<usize>>) -> Option<String> {
    range.map(|r| String::from_utf16_lossy(&units(source)[r]))
}

// --- privacy -----------------------------------------------------------------

/// PERSONAL DATA: the parser may one day see runtime text such as chat.
/// Nothing may log that text or anything derived
/// from it, and the simplest proof is that the module names no logger at all.
#[test]
fn the_module_never_names_tracing() {
    let source = include_str!("../markup.rs");
    let forbidden = [
        ["tra", "cing"].concat(),
        ["print", "ln!"].concat(),
        ["dbg", "!"].concat(),
    ];
    for line in source.lines() {
        if line.trim_start().starts_with("//") {
            continue;
        }
        for needle in &forbidden {
            assert!(!line.contains(needle.as_str()), "markup.rs names {needle}");
        }
    }
}

// --- every tag ---------------------------------------------------------------

#[test]
fn plain_text_is_one_unstyled_span() {
    assert_eq!(
        parse(&units("hello")).spans,
        vec![Span {
            units: 0..5,
            style: plain(),
            break_before: Break::None,
            indent: 0,
            bullet: false,
        }]
    );
    assert_eq!(parse(&[]), Markup::default());
}

#[test]
fn flag_tags_accumulate_and_close() {
    assert_eq!(
        runs("<b>a<u>b<s>c</s></u></b>d"),
        vec![
            ("a".into(), flags(BOLD)),
            ("b".into(), flags(BOLD | UNDERLINE)),
            ("c".into(), flags(BOLD | UNDERLINE | STRIKE)),
            ("d".into(), plain()),
        ]
    );
}

#[test]
fn breaks_attach_to_the_next_span() {
    assert_eq!(
        layout("a<br>b<brx>c<p>d"),
        vec![
            ("a".into(), Break::None, 0, false),
            ("b".into(), Break::Line, 0, false),
            ("c".into(), Break::LineAndHalf, 0, false),
            ("d".into(), Break::Paragraph, 0, false),
        ]
    );
}

#[test]
fn consecutive_and_trailing_breaks_become_empty_spans() {
    assert_eq!(
        layout("a<br><p>b<br>"),
        vec![
            ("a".into(), Break::None, 0, false),
            (String::new(), Break::Line, 0, false),
            ("b".into(), Break::Paragraph, 0, false),
            (String::new(), Break::Line, 0, false),
        ]
    );
}

#[test]
fn indent_and_list_items() {
    assert_eq!(
        layout("<indent>a<li>b</li>c</indent>d"),
        vec![
            ("a".into(), Break::None, 1, false),
            ("b".into(), Break::Line, 2, true),
            ("c".into(), Break::None, 1, false),
            ("d".into(), Break::None, 0, false),
        ]
    );
}

#[test]
fn font_slots_nest_and_a_bare_font_is_none() {
    let slots: Vec<Option<u32>> = runs("<font=3>a<font>b</font>c</font>d")
        .into_iter()
        .map(|(_, style)| style.font_slot)
        .collect();
    assert_eq!(slots, vec![Some(3), None, Some(3), None]);
}

#[test]
fn images_are_parsed_and_positioned() {
    let parsed = parse(&units(
        "a<img fileId=123 size=(16, 16) artSize=(8,8) halign=right viewPos=(1,2) \
         viewSize=(3,4) consumeV=1>b",
    ));
    assert_eq!(
        parsed.images,
        vec![ImageSpec {
            at_span: 1,
            file_id: Some(123),
            size: Some([16, 16]),
            art_size: Some([8, 8]),
            view_pos: Some([1, 2]),
            view_size: Some([3, 4]),
            halign: Some(3),
            consume_v: Some(true),
        }]
    );
    // The image separates the text around it, so `at_span` stays true.
    assert_eq!(parsed.spans.len(), 2);
}

// --- every colour syntax -----------------------------------------------------

#[test]
fn the_colour_spellings() {
    for (spelling, argb) in [
        ("#a0A0a0", 0xFFA0_A0A0),
        ("@ItemDull", 0xFFA0_A0A0),
        ("0xff00ff00", 0xFF00_FF00),
        // Alpha-less: alpha 00, so the consumer falls back to the style colour.
        ("0xFF0000", 0x00FF_0000),
        ("4278255360", 0xFF00_FF00),
    ] {
        assert_eq!(
            runs(&format!("<c={spelling}>x")),
            vec![("x".into(), colour(argb))],
            "{spelling}"
        );
    }
    // `$Name` needs the runtime style registry.
    assert_eq!(runs("<c=#ff0000><c=$Big>x"), vec![("x".into(), plain())]);
}

#[test]
fn a_bare_or_failed_colour_writes_no_value_over_the_outer_one() {
    for inner in ["<c>", "<c=@Nope>", "<c=#12345>", "<c=zz>"] {
        assert_eq!(
            runs(&format!("<c=#ff0000>{inner}x</c>y")),
            vec![
                ("x".into(), colour(NO_VALUE)),
                ("y".into(), colour(0xFFFF_0000))
            ],
            "{inner}"
        );
    }
}

#[test]
fn all_eighteen_named_colours_resolve() {
    assert_eq!(NAMED_COLOURS.len(), 18);
    for (name, argb) in NAMED_COLOURS {
        assert_eq!(
            runs(&format!("<c=@{name}>x")),
            vec![("x".into(), colour(argb))],
            "@{name}"
        );
        assert_eq!(named_colour(&units(&name.to_uppercase())), Some(argb));
    }
    assert_eq!(named_colour(&units("ItemDul")), None);
}

/// `@` skips a leading space or `>` before its name (the token reader), so a
/// `<c=@>` reads its name from the text after the `>`, and the tag carries on.
#[test]
fn an_at_colour_skips_a_leading_close_like_retail() {
    assert_eq!(parse(&units("<c=@>Label x")).spans, Vec::new());
}

#[test]
fn hex_numbers_take_a_lowercase_x_only() {
    assert_eq!(runs("<font=0x1F>x")[0].1.font_slot, Some(31));
    assert_eq!(runs("<font=0x>x")[0].1.font_slot, Some(0));
    assert_eq!(runs("<font=0X10>x")[0].1.font_slot, Some(0));
}

#[test]
fn decimal_wraps_and_stops_at_a_separator_like_retail() {
    assert_eq!(runs("<font=4294967297>x")[0].1.font_slot, Some(1));
    assert_eq!(runs("<font=1,000>x")[0].1.font_slot, Some(1));
}

// --- tolerance, one case at a time --------------------------------------------

/// A close removes the nearest open tag of its own id, not everything above
/// it.
#[test]
fn a_mis_nested_close_removes_only_the_nearest_matching_tag() {
    assert_eq!(
        runs("<b><u>x</b>y</u>z"),
        vec![
            ("x".into(), flags(BOLD | UNDERLINE)),
            ("y".into(), flags(UNDERLINE)),
            ("z".into(), plain())
        ]
    );
}

#[test]
fn an_unmatched_close_is_ignored() {
    assert_eq!(
        runs("a</b>b"),
        vec![("a".into(), plain()), ("b".into(), plain())]
    );
}

#[test]
fn an_unclosed_tag_lasts_to_the_end() {
    assert_eq!(
        runs("<c=#ff0000>abc"),
        vec![("abc".into(), colour(0xFFFF_0000))]
    );
}

#[test]
fn an_unknown_tag_is_skipped_to_its_close() {
    assert_eq!(text_of("a<zz>b"), "ab");
    assert_eq!(text_of("a<i>b"), "ab");
}

/// With no `>` after an unknown tag, retail skips to the NUL, so the rest of
/// the string is gone.
#[test]
fn an_unknown_tag_without_a_close_swallows_the_rest() {
    assert_eq!(text_of("a < b"), "a ");
    assert_eq!(text_of("x<"), "x");
    assert_eq!(parse(&units("<")).spans, Vec::new());
}

#[test]
fn a_known_tag_without_a_close_still_applies() {
    assert_eq!(
        layout("x<br"),
        vec![
            ("x".into(), Break::None, 0, false),
            (String::new(), Break::Line, 0, false)
        ]
    );
}

/// The prefix lookup compares each key over its own length, so a tag name
/// matches by prefix.
#[test]
fn a_tag_name_matches_by_prefix_like_retail() {
    assert_eq!(runs("<bogus>x"), vec![("x".into(), flags(BOLD))]);
    assert_eq!(runs("<underline>x"), vec![("x".into(), flags(UNDERLINE))]);
    assert_eq!(
        runs("<b>a</bogus>b"),
        vec![("a".into(), flags(BOLD)), ("b".into(), plain())]
    );
}

#[test]
fn tags_parameters_and_colour_names_are_case_insensitive() {
    let expected = SpanStyle {
        flags: BOLD,
        colour: Some(0xFFFF_D24F),
        ..SpanStyle::default()
    };
    assert_eq!(
        runs("<B><C=@itemRARE>x</C></B>"),
        vec![("x".into(), expected)]
    );
}

#[test]
fn an_unknown_parameter_is_skipped() {
    assert_eq!(
        runs("<c zork=1 =#00ff00>x"),
        vec![("x".into(), colour(0xFF00_FF00))]
    );
}

#[test]
fn a_duplicate_parameter_is_ignored_first_wins_and_its_value_is_reread() {
    assert_eq!(
        runs("<c=#ff0000 =#00ff00>x"),
        vec![("x".into(), colour(0xFFFF_0000))]
    );
    // The re-read can find a real parameter.
    let parsed = parse(&units("<a=1 =color=#010203>x"));
    assert_eq!(parsed.anchors[0].colour, 0xFF01_0203);
}

#[test]
fn a_nul_ends_the_string() {
    assert_eq!(text_of("a<b>\0<u>b"), "a");
}

// --- quote -------------------------------------------------------------------

#[test]
fn quote_n_spanning_a_tag_makes_exactly_n_units_literal() {
    assert_eq!(
        runs("<quote=3><b><u>x"),
        vec![("<b>".into(), plain()), ("x".into(), flags(UNDERLINE))]
    );
}

#[test]
fn a_bare_or_failed_quote_makes_the_rest_literal() {
    assert_eq!(text_of("<quote><b>x</b>"), "<b>x</b>");
    assert_eq!(text_of("<quote=abc><b>x"), "<b>x");
}

#[test]
fn quote_zero_is_no_quote() {
    assert_eq!(runs("<quote=0><b>x"), vec![("x".into(), flags(BOLD))]);
}

/// The parameter escape end to end: markup inside a substituted parameter stays literal.
#[test]
fn a_quote_wrapped_parameter_stays_literal() {
    let resolved = Resolved {
        runs: vec![
            Run {
                origin: Origin::Template,
                text: units("<b>Hi "),
            },
            Run {
                origin: Origin::Coded,
                text: units("<img fileId=7><c=@Warning>"),
            },
            Run {
                origin: Origin::Template,
                text: units("!</b>"),
            },
        ],
    };
    let source = resolved.to_markup_source();
    let parsed = parse(source.units());
    let shown: String = parsed
        .spans
        .iter()
        .map(|s| String::from_utf16_lossy(&source.units()[s.units.clone()]))
        .collect();
    assert_eq!(shown, "Hi <img fileId=7><c=@Warning>!");
    assert!(parsed.spans.iter().all(|s| s.style == flags(BOLD)));
    assert_eq!(parsed.images, []);
}

// --- anchors -----------------------------------------------------------------

#[test]
fn an_anchor_without_colours_takes_the_defaults() {
    let source = "<a>x</a>y";
    let parsed = parse(&units(source));
    assert_eq!(
        parsed.anchors,
        vec![AnchorSpec {
            colour: ANCHOR_COLOUR,
            hover: ANCHOR_HOVER,
            target: None,
            text: None,
        }]
    );
    let linked = SpanStyle {
        anchor: Some(0),
        ..SpanStyle::default()
    };
    assert_eq!(
        runs(source),
        vec![("x".into(), linked), ("y".into(), plain())]
    );
}

#[test]
fn an_anchor_colour_derives_its_hover() {
    let source = "<a=5 color=#102030 text=go>x";
    let parsed = parse(&units(source));
    let anchor = &parsed.anchors[0];
    assert_eq!(anchor.colour, 0xFF10_2030);
    assert_eq!(anchor.hover, 0xFF2E_3E4E);
    assert_eq!(slice(source, anchor.target.clone()).as_deref(), Some("5"));
    assert_eq!(slice(source, anchor.text.clone()).as_deref(), Some("go"));
}

#[test]
fn a_derived_hover_saturates_and_hover_color_overrides() {
    let parsed = parse(&units(
        "<a color=#F0F0F0></a><a color=#000000 hoverColor=#123456></a><a hoverColor=#010101>",
    ));
    assert_eq!(parsed.anchors[0].hover, 0xFFFF_FFFF);
    assert_eq!(parsed.anchors[1].hover, 0xFF12_3456);
    assert_eq!(parsed.anchors[2].colour, ANCHOR_COLOUR);
    assert_eq!(parsed.anchors[2].hover, 0xFF01_0101);
}

#[test]
fn a_nested_anchor_inherits_colours_but_not_target_or_text() {
    let parsed = parse(&units("<a=1 color=#010203 text=t><a=2>x"));
    assert_eq!(parsed.anchors[1].colour, 0xFF01_0203);
    assert_eq!(parsed.anchors[1].hover, 0xFF1F_2021);
    assert_eq!(parsed.anchors[1].text, None);
}

#[test]
fn text_param_reads_to_the_close_and_keeps_127_units() {
    let source = "<a text=hello world color=#fff>x";
    let parsed = parse(&units(source));
    assert_eq!(
        slice(source, parsed.anchors[0].text.clone()).as_deref(),
        Some("hello world color=#fff")
    );
    assert_eq!(parsed.anchors[0].colour, ANCHOR_COLOUR);

    let long = format!("<a text={}>x", "a".repeat(200));
    let parsed = parse(&units(&long));
    assert_eq!(parsed.anchors[0].text.clone().map(|r| r.len()), Some(127));
    assert_eq!(text_of(&long), "x");

    let empty = parse(&units("<a text=>x"));
    assert_eq!(empty.anchors[0].text, Some(8..8));
}

// --- coordinates ---------------------------------------------------------------

/// The coordinate converter returns past a `>` that ends the list, and the parameter
/// list carries on into what follows it.
#[test]
fn a_coordinate_list_ending_in_a_close_consumes_it() {
    let parsed = parse(&units("<img size=(1,2>ab>c"));
    assert_eq!(parsed.images[0].size, Some([1, 2]));
    assert_eq!(text_of("<img size=(1,2>ab>c"), "c");
}

#[test]
fn a_coordinate_missing_a_dimension_fails() {
    let parsed = parse(&units("<img size=(1) artSize=5 viewPos=(1,2,3)>"));
    assert_eq!(parsed.images[0].size, None);
    assert_eq!(parsed.images[0].art_size, None);
    assert_eq!(parsed.images[0].view_pos, None);
}

// --- bounds ------------------------------------------------------------------

#[test]
fn opens_past_the_depth_cap_are_literal() {
    let opens = "<b>".repeat(MAX_NESTING_DEPTH);
    assert_eq!(
        runs(&format!("{opens}<u>x")),
        vec![("<u>x".into(), flags(BOLD))]
    );
    // After a close there is room again.
    assert_eq!(
        runs(&format!("{opens}</b><u>x")),
        vec![("x".into(), flags(BOLD | UNDERLINE))]
    );
}

/// Adversarial shapes finish and stay within the documented bounds.
#[test]
fn adversarial_inputs_stay_linear() {
    for shape in [
        "<b",
        "<b>",
        "<a text=",
        "<a=1>",
        "<zz",
        "<c=@",
        "(",
        "<img size=(1,",
        "<br>",
        "<li>",
    ] {
        let input = units(&shape.repeat(100_000));
        check_invariants(&input, &parse(&input));
    }
}

fn check_invariants(input: &[u16], parsed: &Markup) {
    let n = input.len();
    let mut covered = 0usize;
    let mut previous_end = 0usize;
    for span in &parsed.spans {
        assert!(span.units.start <= span.units.end && span.units.end <= n);
        assert!(
            span.units.start >= previous_end,
            "spans overlap or go backwards"
        );
        previous_end = span.units.end;
        covered = covered.saturating_add(span.units.len());
        if span.units.is_empty() {
            assert!(
                span.break_before != Break::None || span.bullet,
                "empty span carries nothing"
            );
        }
        if let Some(i) = span.style.anchor {
            assert!(usize::from(i) < parsed.anchors.len());
        }
        assert!(usize::from(span.indent) <= MAX_NESTING_DEPTH);
    }
    assert!(covered <= n);
    assert!(parsed.spans.len() <= n.saturating_add(1));
    assert!(parsed.anchors.len().saturating_mul(2) <= n);
    assert!(parsed.images.len().saturating_mul(4) <= n);
    for anchor in &parsed.anchors {
        for range in [&anchor.target, &anchor.text].into_iter().flatten() {
            assert!(range.end <= n);
        }
        assert!(
            anchor
                .text
                .as_ref()
                .is_none_or(|r| r.len() <= TEXT_PARAM_MAX_UNITS)
        );
    }
    for image in &parsed.images {
        assert!(image.at_span <= parsed.spans.len());
    }
}

// --- retail's stack walk, as an independent model ------------------------------

#[derive(Clone, Copy)]
enum Op {
    Text,
    Open(Tag, ModelParams),
    Close(Tag),
}

#[derive(Clone, Copy, Default)]
struct ModelParams {
    value: Option<u32>,
    color: Option<u32>,
    hover: Option<u32>,
    target: Option<&'static str>,
    text: Option<&'static str>,
}

fn alphabet() -> Vec<(&'static str, Op)> {
    let value = |v| ModelParams {
        value: Some(v),
        ..ModelParams::default()
    };
    let none = ModelParams::default();
    vec![
        ("x", Op::Text),
        ("y", Op::Text),
        ("<b>", Op::Open(Tag::B, none)),
        ("</b>", Op::Close(Tag::B)),
        ("<u>", Op::Open(Tag::U, none)),
        ("</u>", Op::Close(Tag::U)),
        ("<s>", Op::Open(Tag::S, none)),
        ("</s>", Op::Close(Tag::S)),
        ("<c=#ff0000>", Op::Open(Tag::C, value(0xFFFF_0000))),
        ("<c=@Quest>", Op::Open(Tag::C, value(0xFF00_FF00))),
        ("<c>", Op::Open(Tag::C, none)),
        ("</c>", Op::Close(Tag::C)),
        ("<font=2>", Op::Open(Tag::Font, value(2))),
        ("<font>", Op::Open(Tag::Font, none)),
        ("</font>", Op::Close(Tag::Font)),
        (
            "<a color=#010203>",
            Op::Open(
                Tag::A,
                ModelParams {
                    color: Some(0xFF01_0203),
                    ..none
                },
            ),
        ),
        (
            "<a hoverColor=#0a0b0c>",
            Op::Open(
                Tag::A,
                ModelParams {
                    hover: Some(0xFF0A_0B0C),
                    ..none
                },
            ),
        ),
        (
            "<a=7 text=t>",
            Op::Open(
                Tag::A,
                ModelParams {
                    target: Some("7"),
                    text: Some("t"),
                    ..none
                },
            ),
        ),
        ("</a>", Op::Close(Tag::A)),
        ("<indent>", Op::Open(Tag::Indent, none)),
        ("</indent>", Op::Close(Tag::Indent)),
        ("<li>", Op::Open(Tag::Li, none)),
        ("</li>", Op::Close(Tag::Li)),
    ]
}

/// A resolved anchor as `(colour, hover, target, text)`.
type ModelAnchor = (u32, u32, Option<String>, Option<String>);
/// A resolved style, comparable between the parser and the model.
type Resolved5 = (Option<u32>, u32, Option<u32>, Option<ModelAnchor>, u8);

/// The stack re-apply: re-applies every open entry over the base, bottom to top.
fn retail_walk(stack: &[(Tag, ModelParams)]) -> Resolved5 {
    let (mut colour, mut font, mut anchor) = (None, None, None::<ModelAnchor>);
    let (mut bits, mut indent) = (0u32, 0u8);
    for (tag, params) in stack {
        match tag {
            Tag::A => {
                let (mut link, mut hover) = anchor
                    .as_ref()
                    .map_or((ANCHOR_COLOUR, ANCHOR_HOVER), |a| (a.0, a.1));
                if let Some(argb) = params.color {
                    link = argb;
                    hover = brighten(argb);
                }
                if let Some(argb) = params.hover {
                    hover = argb;
                }
                anchor = Some((
                    link,
                    hover,
                    params.target.map(String::from),
                    params.text.map(String::from),
                ));
            }
            Tag::B => bits |= BOLD,
            Tag::U => bits |= UNDERLINE,
            Tag::S => bits |= STRIKE,
            Tag::C => colour = Some(params.value.unwrap_or(NO_VALUE)),
            Tag::Font => font = params.value,
            Tag::Indent | Tag::Li => indent = indent.saturating_add(1),
            Tag::Br | Tag::Brx | Tag::Img | Tag::P | Tag::Quote => {}
        }
    }
    (colour, bits, font, anchor, indent)
}

/// Retail's model: one global stack, where a close removes the nearest match.
fn model(ops: &[Op]) -> Vec<Resolved5> {
    let mut stack: Vec<(Tag, ModelParams)> = Vec::new();
    let mut out = Vec::new();
    for op in ops {
        match *op {
            Op::Text => out.push(retail_walk(&stack)),
            Op::Open(tag, params) => stack.push((tag, params)),
            Op::Close(tag) => {
                if let Some(i) = stack.iter().rposition(|(t, _)| *t == tag) {
                    stack.remove(i);
                }
            }
        }
    }
    out
}

fn per_unit(source: &str) -> Vec<Resolved5> {
    let input = units(source);
    let parsed = parse(&input);
    let text = |r: &Option<Range<usize>>| r.clone().map(|r| String::from_utf16_lossy(&input[r]));
    let mut out = Vec::new();
    for span in &parsed.spans {
        let anchor = span.style.anchor.map(|i| {
            let a = &parsed.anchors[usize::from(i)];
            (a.colour, a.hover, text(&a.target), text(&a.text))
        });
        for _ in span.units.clone() {
            out.push((
                span.style.colour,
                span.style.flags,
                span.style.font_slot,
                anchor.clone(),
                span.indent,
            ));
        }
    }
    out
}

#[test]
fn the_per_id_stacks_match_retails_walk_on_a_fixed_case() {
    let table = alphabet();
    let pick = |s: &str| table.iter().find(|(m, _)| *m == s).unwrap().1;
    // `<a color>` sits below `<a=7>`; closing the top one restores the lower.
    let script = [
        "<a color=#010203>",
        "<b>",
        "<a=7 text=t>",
        "x",
        "</a>",
        "x",
        "</b>",
        "x",
    ];
    let ops: Vec<Op> = script.iter().map(|s| pick(s)).collect();
    assert_eq!(per_unit(&script.concat()), model(&ops));
}

fn pick_fragments(picks: &[u8], fragments: &[&str]) -> String {
    picks
        .iter()
        .map(|&i| fragments[usize::from(i).checked_rem(fragments.len()).unwrap_or(0)])
        .collect()
}

quickcheck::quickcheck! {
    /// The per-id stacks this module keeps are exactly retail's global stack
    /// with nearest-match removal and a bottom-to-top re-apply.
    fn qc_matches_retails_stack_walk(picks: Vec<u8>) -> bool {
        let table = alphabet();
        let chosen: Vec<&(&str, Op)> = picks
            .iter()
            .map(|&i| &table[usize::from(i).checked_rem(table.len()).unwrap_or(0)])
            .collect();
        let input: String = chosen.iter().map(|(m, _)| *m).collect();
        let ops: Vec<Op> = chosen.iter().map(|(_, op)| *op).collect();
        // Retail has no depth cap; Eden's (tested on its own above) is out of
        // this model's scope.
        let opens = ops.iter().filter(|op| matches!(op, Op::Open(..))).count();
        if opens >= MAX_NESTING_DEPTH {
            return true;
        }
        per_unit(&input) == model(&ops)
    }

    /// Arbitrary units never panic, and the documented bounds hold.
    fn qc_arbitrary_units_hold_the_bounds(input: Vec<u16>) -> bool {
        check_invariants(&input, &parse(&input));
        true
    }

    /// Markup-shaped fragments reach much deeper than arbitrary units.
    fn qc_fragments_hold_the_bounds(picks: Vec<u8>) -> bool {
        let input = units(&pick_fragments(&picks, &[
            "<", ">", "</", "b", "a", "=", "#", "(", ")", ",", " ", "@", "Quest",
            "quote", "=3", "0x", "1", "text=", "size=", "x", "\0", "img", "li", "br",
        ]));
        check_invariants(&input, &parse(&input));
        true
    }

    /// The parameter escape: a quote-wrapped parameter comes back verbatim and unstyled,
    /// whatever it contains.
    fn qc_a_quoted_parameter_is_verbatim(picks: Vec<u8>) -> bool {
        let text = units(&pick_fragments(&picks, &[
            "<quote=1>", "<quote>", ">", "<b>", "</b>", "<c=@Warning>", "<", "x", " ", "<br>",
        ]));
        if text.is_empty() {
            return true;
        }
        let resolved = Resolved { runs: vec![Run { origin: Origin::Coded, text: text.clone() }] };
        let source = resolved.to_markup_source();
        let parsed = parse(source.units());
        match parsed.spans.as_slice() {
            [span] => source.units()[span.units.clone()] == text[..]
                && span.style == SpanStyle::default()
                && span.break_before == Break::None,
            _ => false,
        }
    }
}

// --- template slots ------------------------------------------------------------

/// `%` in these strings stands for the slot marker.
fn template(source: &str) -> Vec<u16> {
    source
        .encode_utf16()
        .map(|u| if u == u16::from(b'%') { SLOT_MARKER } else { u })
        .collect()
}

fn slot_spans(parsed: &TemplateMarkup) -> Vec<&Span> {
    parsed
        .slots
        .iter()
        .map(|&i| &parsed.markup.spans[i])
        .collect()
}

#[test]
fn a_slot_takes_the_style_open_at_its_position() {
    let parsed = parse_template(&template("Hi <c=@ItemRare><b>%</b></c>!"));
    let slots = slot_spans(&parsed);
    assert_eq!(slots.len(), 1);
    assert_eq!(
        slots[0].style,
        SpanStyle {
            colour: Some(0xFFFF_D24F),
            flags: BOLD,
            ..SpanStyle::default()
        }
    );
    assert_eq!(slots[0].units, 19..20);
    // The text around the slot is ordinary spans.
    assert_eq!(parsed.markup.spans.len(), 3);
}

#[test]
fn adjacent_slots_and_text_never_merge_into_a_slot() {
    let parsed = parse_template(&template("a%%b"));
    let ranges: Vec<Range<usize>> = parsed
        .markup
        .spans
        .iter()
        .map(|s| s.units.clone())
        .collect();
    assert_eq!(ranges, vec![0..1, 1..2, 2..3, 3..4]);
    assert_eq!(parsed.slots, vec![1, 2]);
}

#[test]
fn a_slot_carries_a_pending_break_bullet_and_indent() {
    let parsed = parse_template(&template("a<br>%<li>%"));
    let slots = slot_spans(&parsed);
    assert_eq!(
        (slots[0].break_before, slots[0].bullet, slots[0].indent),
        (Break::Line, false, 0)
    );
    assert_eq!(
        (slots[1].break_before, slots[1].bullet, slots[1].indent),
        (Break::Line, true, 1)
    );
}

#[test]
fn a_slot_inside_a_quote_is_still_a_slot_and_uses_one_budget_unit() {
    // `<quote=3>` covers `a`, the slot, and `<`, so `<b>` is not a tag, but the
    // `<u>` after it is.
    let parsed = parse_template(&template("<quote=3>a%<b><u>c"));
    assert_eq!(parsed.slots.len(), 1);
    let input = template("<quote=3>a%<b><u>c");
    let texts: Vec<(String, u32)> = parsed
        .markup
        .spans
        .iter()
        .map(|s| {
            (
                String::from_utf16_lossy(&input[s.units.clone()]),
                s.style.flags,
            )
        })
        .collect();
    assert_eq!(
        texts,
        vec![
            ("a".into(), 0),
            ("\u{FFFF}".into(), 0),
            ("<b>".into(), 0),
            ("c".into(), UNDERLINE)
        ]
    );
}

#[test]
fn a_marker_consumed_by_a_tag_is_no_slot() {
    for (source, slots) in [
        ("<c=%>x", 0),
        ("%<a text=%>", 1),
        ("<a=%>x</a>%", 1),
        ("a < %", 0),
        ("<zz %>", 0),
    ] {
        let source = template(source);
        let parsed = parse_template(&source);
        assert_eq!(parsed.slots.len(), slots);
        // Nor is it a character.
        let drawn = parsed.markup.spans.iter();
        let markers = drawn.filter(|s| source[s.units.clone()].contains(&SLOT_MARKER));
        assert_eq!(markers.count(), slots);
    }
    let mut after_nul = template("a%");
    after_nul.insert(1, 0);
    assert_eq!(parse_template(&after_nul).slots, []);
}

#[test]
fn plain_parse_treats_the_marker_as_a_character() {
    let input = template("a%b");
    let parsed = parse(&input);
    assert_eq!(parsed.spans.len(), 1);
    assert_eq!(parsed.spans[0].units, 0..3);
}

quickcheck::quickcheck! {
    /// A marker is a slot exactly where a plain character would be drawn, with
    /// that character's style and indent.
    fn qc_slots_match_a_character_in_their_place(picks: Vec<u8>) -> bool {
        let source = pick_fragments(&picks, &[
            "%", "x", "<b>", "</b>", "<c=#ff0000>", "</c>", "<a color=#010203>", "</a>",
            "<li>", "<br>", "<quote=2>", "<", ">", " ", "=", "text=", "<font=3>",
        ]);
        let with_slots = template(&source);
        let parsed = parse_template(&with_slots);
        // The same template with each marker as an `x`, parsed plainly.
        let plain_units: Vec<u16> = with_slots
            .iter()
            .map(|&u| if u == SLOT_MARKER { u16::from(b'x') } else { u })
            .collect();
        let plain = parse(&plain_units);
        let at = |unit: usize| {
            plain
                .spans
                .iter()
                .find(|s| s.units.contains(&unit))
                .map(|s| (s.style, s.indent))
        };
        let slots = slot_spans(&parsed);
        with_slots.iter().enumerate().filter(|&(_, &u)| u == SLOT_MARKER).all(|(unit, _)| {
            let slot = slots.iter().find(|slot| slot.units.start == unit && slot.units.len() == 1);
            slot.map(|slot| (slot.style, slot.indent)) == at(unit)
        })
    }
}

/// GWToolbox's `chat_token_colors` as a palette the parse takes: a
/// set entry answers for its name only, the rest stay the client's, and a parse with the client's
/// palette (the default, and every other test's) is untouched. **Fails if** the palette is
/// ignored, lands on another token, or leaks into a default parse.
#[test]
fn a_set_token_colour_answers_for_its_name_only() {
    let sell = NAMED_COLOURS
        .iter()
        .position(|(n, _)| *n == "ItemSell")
        .expect("listed");
    let mut palette = Palette::CLIENT;
    palette.0[sell] = 0xFF12_3456;
    assert_eq!(palette.named(&units("itemsell")), Some(0xFF12_3456));
    for (i, (name, argb)) in NAMED_COLOURS.iter().enumerate() {
        if i != sell {
            assert_eq!(palette.named(&units(name)), Some(*argb), "{name}");
        }
    }
    let text = units("<c=@ItemSell>x");
    assert_eq!(
        parse_with(&text, &palette).spans[0].style.colour,
        Some(0xFF12_3456)
    );
    assert_eq!(
        parse(&text).spans[0].style.colour,
        Some(NAMED_COLOURS[sell].1)
    );
    assert_eq!(Palette::default(), Palette::CLIENT);
}
