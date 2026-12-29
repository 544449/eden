//! Parser tests.
//!
//! **Where expected values come from.** Each test below says what its expected values rest on:
//!
//! 1. [`expected_verdicts`] — Eden's own regression vectors: input code units
//!    -> accept or reject, one vector per case. They catch a change in what
//!    the parser accepts, and prove nothing beyond that.
//! 2. Structural tests whose expected values come from the client's
//!    behaviour, or from concrete annotated examples (real strings from
//!    shipped code).
//! 3. Round-trip and property tests. These prove self-consistency only, and
//!    are labelled as such where they appear.

use crate::MAX_NESTING_DEPTH;
use crate::error::{EncStrError, Production};
use crate::parse::{Coded, CodedString, Param, Piece, parse};
use crate::test_support::le_bytes;

fn p(units: &[u16]) -> Result<CodedString, EncStrError> {
    parse(&le_bytes(units))
}

// ---------------------------------------------------------------------------
// 1. The expected verdicts
// ---------------------------------------------------------------------------

/// Eden's own parser verdicts: input -> accept or reject, one line per case.
/// The file's `origin:` line is `eden`.
const VERDICTS_FIXTURE: &str = include_str!("fixtures/encoded_string_validate.fixture");

/// Everything in the fixture above the first case.
const VERDICTS_HEAD: &str = "\
# Eden's own regression vectors: the encoded-string parser's expected verdicts.
# Input-to-output pairs.
origin: eden

# case\tinput\toutput
";

/// Each case line's id, input field and output field.
fn fixture_lines() -> Vec<(&'static str, &'static str, &'static str)> {
    let mut lines = Vec::new();
    for line in VERDICTS_FIXTURE.lines() {
        if line.is_empty() || line.starts_with('#') || line.starts_with("origin:") {
            continue;
        }
        let mut fields = line.split('\t');
        let (Some(id), Some(input), Some(output)) = (fields.next(), fields.next(), fields.next())
        else {
            panic!("malformed fixture line: {line}");
        };
        lines.push((id, input, output));
    }
    lines
}

/// The code units of an input field's `units=` list.
fn units_of(input: &str) -> Vec<u16> {
    input
        .split_whitespace()
        .find_map(|f| f.strip_prefix("units="))
        .unwrap_or("")
        .split(',')
        .filter(|s| !s.is_empty())
        .map(|s| u16::from_str_radix(s, 16).expect("units are hex code units"))
        .collect()
}

/// One expected case: the input code units, and whether [`parse`] accepted
/// them.
struct VerdictCase {
    id: String,
    units: Vec<u16>,
    accepts: bool,
}

fn verdict_cases() -> Vec<VerdictCase> {
    fixture_lines()
        .into_iter()
        .map(|(id, input, output)| VerdictCase {
            id: id.to_owned(),
            units: units_of(input),
            accepts: match output {
                "parse=accept" => true,
                "parse=reject" => false,
                _ => panic!("malformed verdict for {id}: {output}"),
            },
        })
        .collect()
}

/// Eden's parser still gives every case its expected verdict.
#[test]
fn expected_verdicts() {
    let cases = verdict_cases();
    let mut mismatches = Vec::new();
    for case in &cases {
        let got = p(&case.units);
        if got.is_ok() != case.accepts {
            mismatches.push(format!(
                "  {}: expected={} eden={} ({:?})",
                case.id,
                if case.accepts { "accept" } else { "reject" },
                if got.is_ok() { "accept" } else { "reject" },
                got.err(),
            ));
        }
    }
    assert!(
        mismatches.is_empty(),
        "Eden's verdict changed on {} of {} cases:\n{}",
        mismatches.len(),
        cases.len(),
        mismatches.join("\n"),
    );
}

/// With `EDEN_BLESS` set, rewrites the fixture with Eden's own
/// verdict for every case's input; otherwise does nothing.
#[test]
fn bless_verdict_fixtures() {
    use std::fmt::Write as _;
    if std::env::var_os("EDEN_BLESS").is_none() {
        return;
    }
    let mut text = String::from(VERDICTS_HEAD);
    for (id, input, _) in fixture_lines() {
        let units = units_of(input);
        let list: Vec<String> = units.iter().map(|u| format!("{u:04x}")).collect();
        let verdict = if p(&units).is_ok() {
            "accept"
        } else {
            "reject"
        };
        let _ = writeln!(text, "{id}\tunits={}\tparse={verdict}", list.join(","));
    }
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/src/fixtures/encoded_string_validate.fixture"
    );
    let wrote = std::fs::write(path, text);
    assert!(wrote.is_ok(), "{path}: {wrote:?}");
}

// ---------------------------------------------------------------------------
// 2. Structure — the tree, not just the verdict
// ---------------------------------------------------------------------------

/// Expected: an annotated real string, from GWToolbox's chat-filter comments:
/// `0x8101 0x7B91 0xC686 0xE490 0x6922 0x101 0x100+value` = id, password,
/// `%num1%`. The id and security values were computed independently of this
/// implementation.
#[test]
fn the_annotated_chat_filter_string_parses_as_id_security_and_num1() {
    let parsed = p(&[
        0x8101, 0x7B91, 0xC686, 0xE490, 0x6922, 0x0101, 0x0105, 0x0000,
    ])
    .unwrap();
    assert_eq!(
        parsed,
        CodedString {
            pieces: vec![Piece::Coded(Coded {
                id: 63889,
                security: Some(18_813_851_195_426),
                params: vec![Param::Number { slot: 1, value: 5 }],
            })],
        }
    );
}

/// Expected: a worked example, hand-built by
/// shipped GWToolbox code (`Utils/ToolboxUtils.cpp:1333`):
/// `L"\x108\x107, q%d \x1\x2%c"` — id 8, literal param slot 7, then a
/// concatenated coded piece.
#[test]
fn the_toolbox_wrap_literal_parses_as_two_pieces() {
    // "\x108\x107, q\x1\x2\x109" — the %d/%c are filled by swprintf at
    // runtime; the shape is what the grammar sees.
    let parsed = p(&[
        0x0108, 0x0107, 0x002C, 0x0020, 0x0071, 0x0001, 0x0002, 0x0109, 0x0000,
    ])
    .unwrap();
    assert_eq!(
        parsed,
        CodedString {
            pieces: vec![
                Piece::Coded(Coded {
                    id: 8,
                    security: None,
                    params: vec![Param::Literal {
                        slot: 7,
                        text: vec![0x002C, 0x0020, 0x0071],
                    }],
                }),
                Piece::Coded(Coded {
                    id: 9,
                    security: None,
                    params: vec![],
                }),
            ],
        }
    );
}

/// Expected: the numeric-parameter codes are
/// `0x0101..=0x010F` minus `0x0107..=0x0109` minus `0x010A..=0x010C`.
#[test]
fn every_parameter_code_maps_to_its_documented_slot_and_kind() {
    for unit in 0x0101_u16..=0x010F {
        let units: Vec<u16> = if (0x0107..=0x0109).contains(&unit) {
            vec![0x0108, unit, 0x0041, 0x0001, 0x0000]
        } else if (0x010A..=0x010C).contains(&unit) {
            vec![0x0108, unit, 0x0109, 0x0001, 0x0000]
        } else {
            vec![0x0108, unit, 0x0100, 0x0000]
        };
        let parsed = p(&units).unwrap_or_else(|e| panic!("{unit:#06x}: {e}"));
        let Piece::Coded(coded) = &parsed.pieces[0] else {
            panic!("expected a coded piece")
        };
        match (&coded.params[0], unit) {
            (Param::Number { slot, .. }, 0x0101..=0x0106 | 0x010D..=0x010F)
            | (Param::Literal { slot, .. }, 0x0107..=0x0109) => {
                assert_eq!(u16::from(*slot), unit - 0x0100);
            }
            (Param::Segment { slot, .. }, 0x010A..=0x010C) => {
                assert_eq!(u16::from(*slot), unit - 0x0103);
            }
            (other, _) => panic!("{unit:#06x} produced the wrong kind: {other:?}"),
        }
    }
}

/// The central trap. The same code units mean three different things in
/// three positions, and a `wcschr`-style scan gets all three wrong.
///
/// Expected: the fixture rows `ctx_*`, plus the value codec.
#[test]
fn the_same_code_unit_means_different_things_in_different_positions() {
    // 0x010A in *value* position is digit 10, not a segment parameter.
    let as_digit = p(&[0x810A, 0x0100, 0x0000]).unwrap();
    let Piece::Coded(coded) = &as_digit.pieces[0] else {
        panic!("expected coded")
    };
    assert_eq!(coded.id, 10 * 0x7F00, "0x810A is digit 10 with MORE set");
    assert_eq!(coded.params, []);

    // 0x010A in *literal* position is the character U+010A.
    let as_char = p(&[0x0108, 0x0107, 0x010A, 0x0001, 0x0000]).unwrap();
    let Piece::Coded(coded) = &as_char.pieces[0] else {
        panic!("expected coded")
    };
    assert_eq!(
        coded.params,
        vec![Param::Literal {
            slot: 7,
            text: vec![0x010A],
        }],
        "inside a literal run 0x010A is an ordinary character"
    );

    // 0x010A in *parameter* position introduces a nested segment.
    let as_param = p(&[0x0108, 0x010A, 0x0109, 0x0001, 0x0000]).unwrap();
    let Piece::Coded(coded) = &as_param.pieces[0] else {
        panic!("expected coded")
    };
    assert!(matches!(coded.params[0], Param::Segment { .. }));
}

/// Expected: the second chain is read iff the unit after the id has bit
/// `0x8000`, which a parameter code never has.
#[test]
fn the_security_field_is_detected_only_by_the_more_bit() {
    let with = p(&[0x0108, 0x8686, 0x0100, 0x0000]).unwrap();
    let Piece::Coded(coded) = &with.pieces[0] else {
        panic!()
    };
    assert!(coded.security.is_some());
    assert!(coded.params.is_empty(), "the chain is not a parameter");

    // 0x0101 has no MORE bit, so it is a parameter, not a security field.
    let without = p(&[0x0108, 0x0101, 0x0100, 0x0000]).unwrap();
    let Piece::Coded(coded) = &without.pieces[0] else {
        panic!()
    };
    assert_eq!(coded.security, None);
    assert_eq!(coded.params, vec![Param::Number { slot: 1, value: 0 }]);
}

/// Expected: a `CONCAT_LITERAL` piece is followed by more pieces, so they
/// alternate freely.
#[test]
fn pieces_concatenate_in_wire_order() {
    let parsed = p(&[0x0108, 0x0003, 0x0041, 0x0001, 0x0002, 0x0109, 0x0000]).unwrap();
    assert_eq!(
        parsed,
        CodedString {
            pieces: vec![
                Piece::Coded(Coded {
                    id: 8,
                    security: None,
                    params: vec![]
                }),
                Piece::Literal(vec![0x0041]),
                Piece::Coded(Coded {
                    id: 9,
                    security: None,
                    params: vec![]
                }),
            ],
        }
    );
}

// ---------------------------------------------------------------------------
// 3. Malformed input — a specification, not trivia
// ---------------------------------------------------------------------------

/// Expected: the API door. The grammar itself accepts these; the door does
/// not.
#[test]
fn a_string_not_starting_with_a_value_word_is_rejected_at_the_door() {
    for unit in [0x0000_u16, 0x0001, 0x0002, 0x0003, 0x0009, 0x0041, 0x00FF] {
        let units = [unit, 0x0108, 0x0000];
        assert_eq!(
            p(&units).unwrap_err(),
            EncStrError::LeadingUnitNotValueWord { unit },
            "unit {unit:#06x}"
        );
    }
    // The MORE bit alone does not make a value word.
    assert_eq!(
        p(&[0x8000, 0x0100, 0x0000]).unwrap_err(),
        EncStrError::LeadingUnitNotValueWord { unit: 0x8000 }
    );
}

/// Expected: the retail client aborts on each of these; Eden names them.
#[test]
fn each_client_assertion_maps_to_a_named_error() {
    // TERM_FINAL must be the last unit.
    assert_eq!(
        p(&[0x0108, 0x0000, 0x0000]).unwrap_err(),
        EncStrError::TermFinalNotLast { at: 1, len: 3 }
    );
    // TERM_INTERMEDIATE must not be the last unit.
    assert_eq!(
        p(&[0x0108, 0x0001]).unwrap_err(),
        EncStrError::TermIntermediateAtEnd { at: 1 }
    );
    // The API door — the segment closed early and left a tail.
    assert_eq!(
        p(&[0x0108, 0x0001, 0x0041, 0x0000]).unwrap_err(),
        EncStrError::TrailingUnits { at: 2, len: 4 }
    );
    // Below STRING_CHAR_FIRST inside a literal run.
    assert_eq!(
        p(&[0x0108, 0x0107, 0x0009, 0x0001, 0x0000]).unwrap_err(),
        EncStrError::InvalidLiteralChar {
            at: 2,
            unit: 0x0009
        }
    );
    // Not a parameter introducer.
    assert_eq!(
        p(&[0x0108, 0x0110, 0x0100, 0x0000]).unwrap_err(),
        EncStrError::ExpectedParam {
            at: 1,
            unit: 0x0110
        }
    );
    // Not a value word where one was required.
    assert_eq!(
        p(&[0x0108, 0x0101, 0x00FF, 0x0000]).unwrap_err(),
        EncStrError::ExpectedValueWord {
            at: 2,
            unit: 0x00FF
        }
    );
    // The input ended right after the id.
    assert_eq!(
        p(&[0x0108]).unwrap_err(),
        EncStrError::UnexpectedEnd {
            at: 1,
            while_parsing: Production::StringId
        }
    );
}

/// `STRING_CHAR_FIRST` is `0x000A`, not GWCA's `0x0010`, and surrogates are
/// not paired up.
///
/// Expected: units below `0x000A` are refused, plus the fixture's `litchar_*`
/// rows. GWCA rejects `U+000A`–`U+000F`, **including a plain newline**, that
/// the game accepts. This test fails against GWCA's constant.
#[test]
fn a_literal_takes_any_unit_from_0x000a_up_verbatim() {
    for ch in [
        0x000A_u16, 0x000B, 0x000C, 0x000D, 0x000E, 0x000F, 0xD800, 0xDBFF, 0xDC00, 0xDFFF, 0xFFFE,
        0xFFFF,
    ] {
        let parsed = p(&[0x0108, 0x0107, ch, 0x0001, 0x0000])
            .unwrap_or_else(|e| panic!("{ch:#06x} must be accepted, got {e}"));
        let Piece::Coded(coded) = &parsed.pieces[0] else {
            panic!("{ch:#06x}: not a coded piece")
        };
        assert_eq!(
            coded.params,
            vec![Param::Literal {
                slot: 7,
                text: vec![ch]
            }],
            "{ch:#06x} must survive verbatim"
        );
    }
    // 0x0002..=0x0009 remain invalid; 0x0001 terminates rather than failing.
    for ch in 0x0002_u16..=0x0009 {
        assert_eq!(
            p(&[0x0108, 0x0107, ch, 0x0001, 0x0000]).unwrap_err(),
            EncStrError::InvalidLiteralChar { at: 2, unit: ch },
        );
    }
}

/// Eden takes bytes, so it must reject a half unit.
#[test]
fn an_odd_byte_count_is_rejected_rather_than_silently_truncated() {
    assert_eq!(
        parse(&[0x08, 0x01, 0x00, 0x00, 0x41]).unwrap_err(),
        EncStrError::OddByteLength { len: 5 }
    );
}

/// Truncating a valid string at **every** offset must fail cleanly.
///
/// Expected: the fixture's `rich_trunc_*` rows — all rejected — combined with the
/// invariant that Eden must never panic.
#[test]
fn truncation_at_every_offset_is_a_typed_error_never_a_panic() {
    const RICH: &[u16] = &[
        0x0108, 0xC686, 0x0100, 0x0101, 0x8101, 0x0100, 0x0107, 0x0041, 0x0001, 0x010A, 0x0109,
        0x0001, 0x0003, 0x0042, 0x0001, 0x0002, 0x0108, 0x010F, 0x0100, 0x0000,
    ];
    assert!(p(RICH).is_ok(), "the full string must parse");
    for n in 0..RICH.len() {
        assert!(
            p(&RICH[..n]).is_err(),
            "prefix of {n} units must be rejected"
        );
    }
    // Byte-level truncation too, including the odd-length boundaries.
    let bytes = le_bytes(RICH);
    for n in 0..bytes.len() {
        assert!(parse(&bytes[..n]).is_err(), "prefix of {n} bytes");
    }
}

/// Expected: Eden-only. Neither retail nor GWCA caps the depth, so this
/// documents a deliberate incompatibility rather than a shared rule.
#[test]
fn nesting_past_the_cap_is_refused_instead_of_overflowing_the_stack() {
    fn nested(depth: usize) -> Vec<u16> {
        let mut units = vec![0x0108];
        for _ in 0..depth {
            units.extend_from_slice(&[0x010A, 0x0108]);
        }
        units.extend(std::iter::repeat_n(0x0001, depth));
        units.push(0x0000);
        units
    }

    // At the cap it still parses.
    let ok = usize::try_from(MAX_NESTING_DEPTH).unwrap();
    assert!(p(&nested(ok)).is_ok(), "depth {ok} must still parse");

    // Past it, a typed error rather than a crash.
    let err = p(&nested(ok + 8)).unwrap_err();
    assert!(
        matches!(err, EncStrError::NestingTooDeep { .. }),
        "expected NestingTooDeep, got {err:?}"
    );

    // And a pathological input does not blow the stack.
    let mut bomb = vec![0x0108];
    for _ in 0..50_000 {
        bomb.extend_from_slice(&[0x010A, 0x0108]);
    }
    bomb.push(0x0000);
    assert!(matches!(
        p(&bomb).unwrap_err(),
        EncStrError::NestingTooDeep { .. }
    ));
}

// ---------------------------------------------------------------------------
// 4. Properties — weaker checks, but they run on every push
// ---------------------------------------------------------------------------
//
// Quickcheck on stable is the primary defence, cargo-fuzz the deeper sweep.
mod properties {
    use super::{le_bytes, p, parse};
    use crate::cursor::UnitCursor;
    use crate::value::{encode_u32, read_u32};

    quickcheck::quickcheck! {
        /// Arbitrary bytes never panic and never hang: the parser either
        /// returns a tree or a typed error.
        fn qc_arbitrary_bytes_never_panic(bytes: Vec<u8>) -> bool {
            let _ = parse(&bytes);
            true
        }

        /// Arbitrary *code units* -- a much denser generator than random
        /// bytes, which almost never produce a legal leading value word.
        fn qc_arbitrary_units_never_panic(units: Vec<u16>) -> bool {
            let _ = p(&units);
            true
        }

        /// Structured-random units drawn from the control vocabulary, so the
        /// generator actually reaches deep parser states instead of bouncing
        /// off the door rule.
        fn qc_structured_units_never_panic(seed: Vec<u8>) -> bool {
            const ALPHABET: [u16; 16] = [
                0x0000, 0x0001, 0x0002, 0x0003, 0x0009, 0x000A, 0x0041, 0x00FF,
                0x0100, 0x0101, 0x0107, 0x010A, 0x010F, 0x0110, 0x7FFF, 0x8101,
            ];
            let mut units = vec![0x0108u16];
            units.extend(seed.iter().map(|&b| ALPHABET[usize::from(b) & 0x0F]));
            let _ = p(&units);
            true
        }

        /// Truncating any input at any offset still never panics -- the
        /// property that the GWCA overread would violate.
        fn qc_truncation_never_panics(units: Vec<u16>, cut: usize) -> bool {
            let bytes = le_bytes(&units);
            if bytes.is_empty() {
                return parse(&bytes).is_err();
            }
            let Some(at) = cut.checked_rem(bytes.len()) else { return true };
            let _ = parse(&bytes[..at]);
            true
        }

        /// Self-consistency only: the value codec round-trips every u32.
        /// This proves neither direction correct on its own -- the
        /// client-derived vectors in `value.rs` do that -- but it covers the
        /// whole 32-bit range instead of nine hand-picked values.
        fn qc_value_codec_round_trips(value: u32) -> bool {
            let words = encode_u32(value);
            if words.len() > 3 {
                return false;
            }
            let bytes = le_bytes(&words);
            let Ok(mut cur) = UnitCursor::new(&bytes) else {
                return false;
            };
            read_u32(&mut cur) == Ok(value) && cur.index() == words.len()
        }

        /// Every word an encoded chain produces is a legal value word, so an
        /// encoded id can always be embedded in a string the parser accepts.
        fn qc_encoded_words_are_all_value_words(value: u32) -> bool {
            let words = encode_u32(value);
            let all_legal = words
                .iter()
                .all(|w| w & 0x7FFF >= 0x0100);
            let more_bits_ok = words
                .iter()
                .enumerate()
                .all(|(i, w)| (w & 0x8000 != 0) == (i.saturating_add(1) < words.len()));

            let mut units = words.clone();
            units.push(0x0000);
            all_legal && more_bits_ok && p(&units).is_ok()
        }
    }
}
