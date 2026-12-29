#![no_main]

use eden_text::markup::{
    Break, MAX_NESTING_DEPTH, Markup, SLOT_MARKER, SpanStyle, parse, parse_template,
};
use eden_text::{Origin, Resolved, Run};
use libfuzzer_sys::fuzz_target;

// The text-markup scanner.
//
// Through `eden-client` it sees authored templates only. It is still
// attacker-reachable: in the game every chat log line is markup. Retail never
// crashes on malformed markup, so Eden must not crash either.
//
// The input is little-endian UTF-16, as `fuzz_target_1` reads it. Seed the
// corpus with: recolour, `@Warning`, breaks, `<a text=…>`,
// `<img fileId=…>`, and deep nesting. Five things are hunted:
//
//   1. A panic of any kind: an index, an arithmetic overflow, an `unwrap`.
//   2. A hang. Every scanner loop advances its cursor or stops at a
//      terminator; the parameter loop carries a stall guard, and a libFuzzer
//      timeout catches a new loop that lacks one.
//   3. Output that is not linear in the input, or a range that points outside
//      it. The bounds come from the module docs.
//   4. The parameter escape leaking. The same units, wrapped by `Resolved` as one
//      substituted parameter, must come back as exactly those characters,
//      unstyled.
//   5. A template slot being lost, misplaced or restyled. `parse_template`
//      must split out a `U+FFFF` marker as a one-unit span exactly where a
//      plain character would be drawn, with that character's style and indent.
//
// PERSONAL DATA: the input stands in for chat text. Nothing here prints it.
fuzz_target!(|data: &[u8]| {
    let units: Vec<u16> = data
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&pair| u16::from_le_bytes(pair))
        .collect();

    check_bounds(&units, &parse(&units));
    check_slots(&units);

    // NUL ends the scan, so the comparison uses the units before the first one.
    let visible: Vec<u16> = units.iter().copied().take_while(|&u| u != 0).collect();
    if !visible.is_empty() {
        let resolved = Resolved {
            runs: vec![Run {
                origin: Origin::Coded,
                text: visible.clone(),
            }],
        };
        let source = resolved.to_markup_source();
        let quoted = parse(source.units());
        match quoted.spans.as_slice() {
            [span] => {
                assert_eq!(
                    &source.units()[span.units.clone()],
                    visible.as_slice(),
                    "a quoted parameter did not come back verbatim"
                );
                assert_eq!(
                    span.style,
                    SpanStyle::default(),
                    "a quoted parameter was styled"
                );
                assert_eq!(
                    span.break_before,
                    Break::None,
                    "a quoted parameter broke a line"
                );
            }
            other => panic!("a quoted parameter produced {} spans", other.len()),
        }
    }
});

/// `parse_template` against `parse` with every marker replaced by `x`.
fn check_slots(units: &[u16]) {
    let parsed = parse_template(units);
    check_bounds(units, &parsed.markup);
    let plain_units: Vec<u16> = units
        .iter()
        .map(|&u| if u == SLOT_MARKER { u16::from(b'x') } else { u })
        .collect();
    let plain = parse(&plain_units);
    let drawn = |&(at, &u): &(usize, &u16)| {
        u == SLOT_MARKER && plain.spans.iter().any(|s| s.units.contains(&at))
    };
    let drawn = units.iter().enumerate().filter(drawn).count();
    assert_eq!(parsed.slots.len(), drawn, "a slot was lost or made up");
    for &index in &parsed.slots {
        let slot = &parsed.markup.spans[index];
        assert_eq!(slot.units.len(), 1, "a slot span is not one unit");
        assert_eq!(
            units[slot.units.start], SLOT_MARKER,
            "a slot span misses its marker"
        );
        let expected = plain
            .spans
            .iter()
            .find(|s| s.units.contains(&slot.units.start))
            .map(|s| (s.style, s.indent));
        assert_eq!(
            expected,
            Some((slot.style, slot.indent)),
            "a slot was restyled"
        );
    }
}

/// The bounds `eden_text::markup`'s module docs state.
fn check_bounds(input: &[u16], parsed: &Markup) {
    let n = input.len();
    let mut previous_end = 0usize;
    for span in &parsed.spans {
        assert!(span.units.start <= span.units.end, "backwards span");
        assert!(span.units.end <= n, "span past the input");
        assert!(span.units.start >= previous_end, "spans overlap");
        previous_end = span.units.end;
        if span.units.is_empty() {
            assert!(
                span.break_before != Break::None || span.bullet,
                "an empty span carries nothing"
            );
        }
        if let Some(i) = span.style.anchor {
            assert!(
                usize::from(i) < parsed.anchors.len(),
                "dangling anchor index"
            );
        }
        assert!(
            usize::from(span.indent) <= MAX_NESTING_DEPTH,
            "indent past the cap"
        );
    }
    assert!(
        parsed.spans.len() <= n.saturating_add(1),
        "more spans than input"
    );
    assert!(
        parsed.anchors.len().saturating_mul(2) <= n,
        "anchors not bounded by input"
    );
    for anchor in &parsed.anchors {
        for range in [&anchor.target, &anchor.text].into_iter().flatten() {
            assert!(range.end <= n, "anchor range past the input");
        }
    }
    for image in &parsed.images {
        assert!(image.at_span <= parsed.spans.len(), "image past the spans");
    }
}
