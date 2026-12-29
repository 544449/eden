//! Codec and atlas tests on hand-encoded records. No retail bytes: every
//! record here is built by [`Enc`], an encoder written from the client's format.

#![allow(
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    reason = "test encoders on nibble-sized values"
)]

use super::*;
use quickcheck::quickcheck;

/// Builds a nibble stream low-nibble-first, the inverse of the decoder.
#[derive(Default)]
struct Enc {
    nibbles: Vec<u8>,
}

impl Enc {
    fn nib(&mut self, n: u8) -> &mut Self {
        assert!(n < 16);
        self.nibbles.push(n);
        self
    }

    /// The variable nibble read's three forms.
    fn var(&mut self, v: u16) -> &mut Self {
        assert!(v <= 2047);
        if v < 8 {
            self.nib(v as u8)
        } else if v < 120 {
            self.nib(8 | (v & 7) as u8).nib((v >> 3) as u8)
        } else {
            self.nib(8 | (v & 7) as u8)
                .nib(0xf)
                .nib(((v >> 3) & 0xf) as u8)
                .nib((v >> 7) as u8)
        }
    }

    /// The run-length read's inverse, `len >= 1`.
    fn run(&mut self, len: usize) -> &mut Self {
        assert!(len >= 1);
        let first = len - 1;
        if first < 15 {
            return self.nib(first as u8);
        }
        self.nib(0xf);
        let mut rest = len - 16;
        while rest >= 15 {
            self.nib(0xf);
            rest -= 15;
        }
        self.nib(rest as u8)
    }

    /// `lead`, `width - 1`, `height - 1`, `mode`.
    fn header(&mut self, lead: u16, width: u16, height: u16, mode: u8) -> &mut Self {
        self.var(lead).var(width - 1).var(height - 1).nib(mode)
    }

    /// Packs to bytes, low nibble first, a trailing half-byte zero-padded.
    fn bytes(&self) -> Vec<u8> {
        self.nibbles
            .chunks(2)
            .map(|pair| pair[0] | pair.get(1).map_or(0, |hi| hi << 4))
            .collect()
    }
}

fn range(first: u32, term: u32) -> CodeRange {
    CodeRange { first, term }
}

// ---- the readers --------------------------------------------------------

#[test]
fn var_nibble_round_trips_all_three_forms() {
    for v in [0u16, 7, 8, 63, 119, 120, 1000, 2047] {
        let mut e = Enc::default();
        e.header(v, 1, 1, 0).run(1);
        let (g, _) = decode_glyph(&e.bytes(), 0).unwrap();
        assert_eq!(g.lead, v, "lead {v}");
    }
}

#[test]
fn run_length_continues_through_every_0xf() {
    // 16 + 15 + 3 = 34 pixels: one run of `0xf 0xf 3`.
    let mut e = Enc::default();
    e.header(0, 34, 1, 0).nib(0xf).nib(0xf).nib(3);
    let (g, _) = decode_glyph(&e.bytes(), 0).unwrap();
    assert_eq!(g.coverage, vec![0; 34]);
}

// ---- the three modes ----------------------------------------------------

#[test]
fn mode_0_alternates_from_clear() {
    let mut e = Enc::default();
    e.header(2, 3, 2, 0).run(2).run(3).run(1);
    let (g, _) = decode_glyph(&e.bytes(), 0).unwrap();
    assert_eq!((g.lead, g.width, g.height), (2, 3, 2));
    assert_eq!(g.mode, GlyphMode::RunsFromClear);
    assert_eq!(g.coverage, vec![0, 0, 0xff, 0xff, 0xff, 0]);
}

#[test]
fn mode_0xf_alternates_from_opaque() {
    let mut e = Enc::default();
    e.header(0, 2, 2, 0xf).run(1).run(2).run(1);
    let (g, _) = decode_glyph(&e.bytes(), 0).unwrap();
    assert_eq!(g.mode, GlyphMode::RunsFromOpaque);
    assert_eq!(g.coverage, vec![0xff, 0, 0, 0xff]);
}

#[test]
fn mode_1_levels_are_single_pixels_and_extremes_are_runs() {
    // level 5 (one px), level 0 run of 2, level 15 run of 3, level 1 (one px).
    let mut e = Enc::default();
    e.header(0, 7, 1, 1)
        .nib(5)
        .nib(0)
        .run(2)
        .nib(0xf)
        .run(3)
        .nib(1);
    let (g, _) = decode_glyph(&e.bytes(), 0).unwrap();
    assert_eq!(g.mode, GlyphMode::PerSpanLevel);
    assert_eq!(
        g.coverage,
        vec![COVERAGE_RAMP[5], 0, 0, 0xff, 0xff, 0xff, COVERAGE_RAMP[1]]
    );
}

/// An orthogonal pair: `'_'` is one row, `'|'` one column
/// pair. A transposed decode would swap their shapes.
#[test]
fn row_major_scan_order() {
    let mut e = Enc::default();
    // 3x2, opaque first row only.
    e.header(0, 3, 2, 0xf).run(3).run(3);
    let (g, _) = decode_glyph(&e.bytes(), 0).unwrap();
    assert_eq!(g.coverage_at(2, 0), Some(0xff));
    assert_eq!(g.coverage_at(0, 1), Some(0));
    assert_eq!(g.coverage_at(3, 0), None);
}

// ---- framing ------------------------------------------------------------

#[test]
fn a_record_ending_mid_byte_consumes_the_whole_byte() {
    // 5 nibbles -> 3 bytes, the last half padding.
    let mut e = Enc::default();
    e.header(0, 1, 1, 0).run(1);
    assert_eq!(e.nibbles.len(), 5);
    let (_, end) = decode_glyph(&e.bytes(), 0).unwrap();
    assert_eq!(end, 3);
}

#[test]
fn a_range_file_is_records_back_to_back_from_first() {
    let mut bytes = Vec::new();
    for w in [1u16, 2, 3] {
        let mut e = Enc::default();
        e.header(0, w, 1, 0xf).run(usize::from(w));
        bytes.extend(e.bytes());
    }
    let r = DecodedRange::decode(&bytes, range(0x41, 0x44)).unwrap();
    assert_eq!(r.glyphs().len(), 3);
    assert_eq!(r.consumed(), bytes.len());
    assert_eq!(r.get('C').map(|g| g.width), Some(3));
    assert_eq!(r.get('D'), None);
    let chars: String = r.iter().map(|(c, _)| c).collect();
    assert_eq!(chars, "ABC");
}

#[test]
fn an_empty_range_file_has_no_glyphs() {
    let r = DecodedRange::decode(&[], range(0x21, 0x7f)).unwrap();
    assert_eq!(r.glyphs(), []);
}

#[test]
fn a_short_range_file_is_accepted_as_the_client_accepts_it() {
    let mut e = Enc::default();
    e.header(0, 1, 1, 0).run(1);
    let r = DecodedRange::decode(&e.bytes(), range(0x21, 0x7f)).unwrap();
    assert_eq!(r.glyphs().len(), 1);
}

#[test]
fn the_retail_range_table_is_well_formed_and_totals_every_glyph() {
    let total: u32 = GLYPH_RANGES.iter().map(|r| r.glyph_count().unwrap()).sum();
    // 35,171 glyphs across the 13 files of one face.
    assert_eq!(total, 35_171);
}

#[test]
fn the_coverage_ramp_rises_from_clear_to_opaque() {
    assert_eq!((COVERAGE_RAMP[0], COVERAGE_RAMP[15]), (0, 0xff));
    assert!(COVERAGE_RAMP.windows(2).all(|w| w[0] < w[1]));
}

// ---- malformed input ----------------------------------------------------

#[test]
fn a_truncated_header_is_refused() {
    let mut e = Enc::default();
    e.var(0).var(3);
    assert_eq!(
        decode_glyph(&e.bytes(), 0),
        Err(FontError::Truncated {
            offset: 0,
            part: "header"
        })
    );
}

#[test]
fn truncated_spans_are_refused() {
    // 4x4 = 16 pixels, only one 8-pixel run present.
    let mut e = Enc::default();
    e.header(0, 4, 4, 0).run(8);
    let err = decode_glyph(&e.bytes(), 0).unwrap_err();
    assert!(
        matches!(
            err,
            FontError::Truncated { part: "spans", .. } | FontError::PixelsExceedInput { .. }
        ),
        "{err:?}"
    );
    // With room to encode it but the spans cut short: truncated spans.
    let mut e = Enc::default();
    e.header(0, 4, 1, 1).nib(3).nib(3);
    assert_eq!(
        decode_glyph(&e.bytes(), 0),
        Err(FontError::Truncated {
            offset: 0,
            part: "spans"
        })
    );
}

#[test]
fn an_offset_past_the_end_is_truncation() {
    assert_eq!(
        decode_glyph(&[0, 0, 0], 4),
        Err(FontError::Truncated {
            offset: 4,
            part: "header"
        })
    );
}

#[test]
fn an_unknown_mode_is_refused() {
    let mut e = Enc::default();
    e.header(0, 1, 1, 2).run(1);
    assert_eq!(
        decode_glyph(&e.bytes(), 0),
        Err(FontError::InvalidMode { offset: 0, mode: 2 })
    );
}

#[test]
fn a_span_past_the_glyph_is_refused() {
    let mut e = Enc::default();
    e.header(0, 2, 2, 0).run(3).run(2);
    assert_eq!(
        decode_glyph(&e.bytes(), 0),
        Err(FontError::SpanOverrun {
            offset: 0,
            run: 2,
            remaining: 1
        })
    );
}

#[test]
fn a_header_claiming_more_than_the_input_can_encode_is_refused_before_allocating() {
    // 2048 x 2048 = 4 Mi pixels from a 6-byte record.
    let mut e = Enc::default();
    e.header(0, 2048, 2048, 0).run(1);
    let err = decode_glyph(&e.bytes(), 0).unwrap_err();
    assert!(
        matches!(
            err,
            FontError::PixelsExceedInput {
                width: 2048,
                height: 2048,
                ..
            }
        ),
        "{err:?}"
    );
}

#[test]
fn a_record_past_the_range_end_is_refused() {
    let mut bytes = Vec::new();
    for _ in 0..3 {
        let mut e = Enc::default();
        e.header(0, 1, 1, 0).run(1);
        bytes.extend(e.bytes());
    }
    assert_eq!(
        DecodedRange::decode(&bytes, range(0x41, 0x43)),
        Err(FontError::TooManyGlyphs {
            first: 0x41,
            term: 0x43,
            offset: 6
        })
    );
}

#[test]
fn an_invalid_code_range_is_refused() {
    for (first, term) in [(5, 5), (6, 5), (0xd000, 0xe000), (0x10_ffff, 0x11_0001)] {
        assert_eq!(
            DecodedRange::decode(&[], range(first, term)),
            Err(FontError::InvalidRange { first, term }),
            "{first:#x}..{term:#x}"
        );
    }
}

quickcheck! {
    /// Arbitrary bytes never panic, and anything accepted is self-consistent.
    fn arbitrary_bytes_decode_consistently(bytes: Vec<u8>) -> bool {
        match DecodedRange::decode(&bytes, range(0x21, 0x7f)) {
            Ok(r) => {
                r.consumed() == bytes.len()
                    && r.glyphs().len() <= 0x7f - 0x21
                    && r.glyphs().iter().all(|g| {
                        g.coverage.len() == usize::from(g.width) * usize::from(g.height)
                    })
            }
            Err(_) => true,
        }
    }
}

// ---- atlas and per-code-point lookup ------------------------------------

/// `'A'` 3x2 at lead 1, `'B'` 2x3 at lead 0, `'C'` 1x1 at lead 4.
fn abc() -> DecodedRange {
    let mut bytes = Vec::new();
    let mut a = Enc::default();
    a.header(1, 3, 2, 0xf).run(6);
    let mut b = Enc::default();
    b.header(0, 2, 3, 0).run(1).run(5);
    let mut c = Enc::default();
    c.header(4, 1, 1, 1).nib(7);
    for e in [a, b, c] {
        bytes.extend(e.bytes());
    }
    DecodedRange::decode(&bytes, range(0x41, 0x44)).unwrap()
}

fn options(width: u16) -> AtlasOptions {
    AtlasOptions {
        width,
        padding: 1,
        max_height: 64,
        cell_height: None,
    }
}

#[test]
fn atlas_places_every_glyph_where_its_metrics_say() {
    let r = abc();
    let atlas = FontAtlas::build(&[&r], options(16)).unwrap();
    assert_eq!(atlas.pixels().len(), 16 * usize::from(atlas.height()));
    for (ch, glyph) in r.iter() {
        let m = atlas.glyph(ch).unwrap();
        assert_eq!((m.rect.width, m.rect.height), (glyph.width, glyph.height));
        assert_eq!((m.bearing_y, m.advance), (glyph.lead, glyph.width));
        for y in 0..glyph.height {
            for x in 0..glyph.width {
                let at = usize::from(m.rect.y + y) * 16 + usize::from(m.rect.x + x);
                assert_eq!(atlas.pixels()[at], glyph.coverage_at(x, y).unwrap());
            }
        }
        let expect_u0 = f32::from(m.rect.x) / 16.0;
        assert!((m.uv.u0 - expect_u0).abs() < 1e-6);
    }
    // Tallest-first shelf: 'B' (3 rows) is placed first, at the padding.
    assert_eq!(atlas.glyph('B').unwrap().rect.x, 1);
    assert_eq!(atlas.cell_height(), 5);
}

#[test]
fn atlas_rects_never_overlap_and_keep_their_padding() {
    let r = abc();
    let atlas = FontAtlas::build(&[&r], options(6)).unwrap();
    let rects: Vec<_> = atlas
        .chars()
        .map(|c| atlas.glyph(c).unwrap().rect)
        .collect();
    for (i, a) in rects.iter().enumerate() {
        for b in &rects[i + 1..] {
            let apart = a.x + a.width < b.x
                || b.x + b.width < a.x
                || a.y + a.height < b.y
                || b.y + b.height < a.y;
            assert!(apart, "{a:?} vs {b:?}");
        }
    }
}

#[test]
fn atlas_refuses_a_glyph_wider_than_itself() {
    let r = abc();
    assert!(matches!(
        FontAtlas::build(&[&r], options(4)),
        Err(AtlasError::GlyphTooWide { ch: 'A', .. })
    ));
}

#[test]
fn atlas_refuses_to_grow_past_its_ceiling() {
    let r = abc();
    let mut o = options(6);
    o.max_height = 4;
    assert!(matches!(
        FontAtlas::build(&[&r], o),
        Err(AtlasError::TooTall { max_height: 4, .. })
    ));
}

#[test]
fn atlas_refuses_out_of_range_options() {
    let r = abc();
    for (width, max_height) in [(0, 64), (16, 0), (MAX_ATLAS_SIDE + 1, 64)] {
        let o = AtlasOptions {
            width,
            padding: 1,
            max_height,
            cell_height: None,
        };
        assert_eq!(
            FontAtlas::build(&[&r], o),
            Err(AtlasError::InvalidOptions { width, max_height })
        );
    }
}

#[test]
fn a_glyph_quad_at_scale_1_is_the_record_geometry() {
    let r = abc();
    let atlas = FontAtlas::build(&[&r], options(16)).unwrap();
    let q = atlas.scaled(1.0).glyph('A').unwrap();
    assert_eq!(
        (q.x, q.y, q.width, q.height, q.advance, q.extra_scale),
        (0.0, 1.0, 3.0, 2.0, 3.0, 1.0)
    );
    assert_eq!(q.uv, atlas.glyph('A').unwrap().uv);
    assert_eq!(atlas.scaled(1.0).glyph('\u{263a}'), None);
}

#[test]
fn a_glyph_quad_carries_and_applies_the_extra_scale() {
    let r = abc();
    let mut atlas = FontAtlas::build(&[&r], options(16)).unwrap();
    atlas.set_space_advance(4);
    let font = atlas.scaled(1.3);
    let q = font.glyph('B').unwrap();
    let close = |a: f32, b: f32| (a - b).abs() < 1e-5;
    assert!(close(q.width, 2.6) && close(q.height, 3.9) && close(q.advance, 2.6));
    assert!(close(q.y, 0.0) && close(q.extra_scale, 1.3));
    // UVs are not scaled: the renderer magnifies the quad, not the texture.
    assert_eq!(q.uv, atlas.glyph('B').unwrap().uv);
    assert!(close(font.cell_height(), 6.5) && close(font.space_advance(), 5.2));
}

// ---- size-step and face resolution ------------------------

fn rec(language: u32, size_step: u32, face: u32) -> FontRecord {
    FontRecord {
        language,
        size_step,
        face,
        extents: [0, 12 + 2 * size_step],
        files: [Some(1000 + 100 * size_step + face.min(99)); RANGE_COUNT],
    }
}

/// Language 0: steps 0..=4, faces 0..=7 except face 5 at every step.
/// Language 1: step 0 face 0 only.
fn table() -> FontTable {
    let mut records = Vec::new();
    for step in 0..5 {
        for face in (0..8).filter(|&f| f != 5) {
            records.push(rec(0, step, face));
        }
    }
    records.push(rec(1, 0, 0));
    FontTable::new(records).unwrap()
}

fn picked(s: FontSelection) -> Option<(u32, u32, u32)> {
    s.record().map(|r| (r.language, r.size_step, r.face))
}

#[test]
fn a_registered_request_resolves_to_itself_at_scale_1() {
    let s = table().select(0, 2, 3);
    assert_eq!(picked(s), Some((0, 2, 3)));
    assert!((s.extra_scale() - 1.0).abs() < f32::EPSILON);
}

#[test]
fn a_step_past_the_last_clamps_and_magnifies_by_15_percent_per_step() {
    let t = table();
    for (step, want) in [(4, 1.0f32), (5, 1.15), (6, 1.30), (9, 1.75)] {
        let s = t.select(0, step, 0);
        assert_eq!(picked(s), Some((0, 4, 0)), "step {step}");
        assert!((s.extra_scale() - want).abs() < 1e-5, "step {step}: {s:?}");
    }
}

#[test]
fn a_negative_step_clamps_to_0() {
    let s = table().select(0, -3, 0);
    assert_eq!(picked(s), Some((0, 0, 0)));
    assert!((s.extra_scale() - 1.0).abs() < f32::EPSILON);
}

#[test]
fn an_unregistered_language_falls_back_to_language_0() {
    let t = table();
    // 2..=5 are gaps below the highest registered language; 9 is past it.
    for language in [2, 5, 9] {
        assert_eq!(
            picked(t.select(language, 1, 2)),
            Some((0, 1, 2)),
            "{language}"
        );
    }
    // A registered language keeps its own rows, and its own step clamp.
    let s = t.select(1, 3, 0);
    assert_eq!(picked(s), Some((1, 0, 0)));
    assert!((s.extra_scale() - 1.45).abs() < 1e-5);
}

#[test]
fn the_face_clamps_then_walks_down_to_a_registered_one() {
    let t = table();
    assert_eq!(picked(t.select(0, 0, 5)), Some((0, 0, 4)));
    assert_eq!(picked(t.select(0, 0, 99)), Some((0, 0, 7)));
    // Language 1 has face 0 only.
    assert_eq!(picked(t.select(1, 0, 6)), Some((1, 0, 0)));
}

#[test]
fn nothing_registered_is_the_system_font() {
    let empty = FontTable::new([]).unwrap();
    assert_eq!(
        empty.select(0, 7, 0),
        FontSelection::System { extra_scale: 1.0 }
    );
    // Language 0 missing entirely: a fallback has nowhere to land.
    let only_1 = FontTable::new([rec(1, 0, 0)]).unwrap();
    assert_eq!(
        only_1.select(3, 0, 0),
        FontSelection::System { extra_scale: 1.0 }
    );
}

#[test]
fn a_face_walk_that_runs_out_is_the_system_font_with_the_step_scale() {
    // Step 0 registers face 2 only; face 1 walks down past 0 to -1.
    let t = FontTable::new([rec(0, 0, 2)]).unwrap();
    assert_eq!(
        t.select(0, 0, 1),
        FontSelection::System { extra_scale: 1.0 }
    );
    let s = t.select(0, 1, 1);
    assert!(s.record().is_none());
    assert!((s.extra_scale() - 1.15).abs() < 1e-5);
}

#[test]
fn a_sparse_face_index_walks_down_in_one_step() {
    // A walk one face at a time would take four billion iterations here.
    let t = FontTable::new([rec(0, 0, 0), rec(0, 0, u32::MAX)]).unwrap();
    assert_eq!(picked(t.select(0, 0, u32::MAX - 1)), Some((0, 0, 0)));
    assert_eq!(picked(t.select(0, 0, u32::MAX)), Some((0, 0, u32::MAX)));
}

#[test]
fn a_duplicate_record_is_refused() {
    assert_eq!(
        FontTable::new([rec(0, 1, 2), rec(0, 1, 2)]),
        Err(DuplicateFontRecord {
            language: 0,
            size_step: 1,
            face: 2
        })
    );
}

#[test]
fn the_first_range_wins_a_shared_code_point() {
    let first = abc();
    let mut e = Enc::default();
    e.header(0, 9, 1, 0).run(9);
    let second = DecodedRange::decode(&e.bytes(), range(0x41, 0x42)).unwrap();
    let atlas = FontAtlas::build(&[&first, &second], options(16)).unwrap();
    assert_eq!(atlas.glyph('A').unwrap().advance, 3);
}

// ---- kerning metrics -------------------------------------

fn glyph(lead: u16, width: u16, height: u16, ink: &[(u16, u16, u8)]) -> Glyph {
    let mut coverage = vec![0u8; usize::from(width) * usize::from(height)];
    for &(x, y, c) in ink {
        coverage[usize::from(y) * usize::from(width) + usize::from(x)] = c;
    }
    Glyph {
        lead,
        width,
        height,
        mode: GlyphMode::PerSpanLevel,
        coverage,
    }
}

#[test]
fn only_latin_letters_kern() {
    for ch in ['A', 'Z', 'a', 'z', '\u{c0}', '\u{d7}', '\u{17f}', '\u{141}'] {
        assert!(kerns(ch), "{ch:?}");
    }
    for ch in [
        '@', '[', '`', '{', '0', '.', '\u{bf}', '\u{180}', '\u{416}', '\u{65e5}',
    ] {
        assert!(!kerns(ch), "{ch:?}");
    }
}

#[test]
fn spacing_and_space_derive_from_the_cell_height() {
    let pairs: Vec<(u16, u16)> = [12, 24, 25, 26]
        .iter()
        .map(|&y| (letter_spacing(y), space_gap(y)))
        .collect();
    assert_eq!(pairs, vec![(1, 3), (1, 6), (2, 7), (2, 7)]);
}

#[test]
fn a_kern_profile_takes_ink_at_the_threshold_per_quarter_band() {
    // Cell 8: rows 0-1 band 0, 2-3 band 1, 4-5 band 2, 6-7 band 3.
    let g = glyph(
        0,
        5,
        8,
        &[
            (1, 0, 255),
            (3, 1, KERN_THRESHOLD),
            (2, 2, KERN_THRESHOLD - 1),
            (0, 4, 200),
            (4, 5, 200),
        ],
    );
    let p = KernProfile::compile(&g, 8);
    assert_eq!(p.left, [1, u32::MAX, 0, u32::MAX]);
    assert_eq!(p.width, [3, 0, 5, 0]);
    assert!(p.kerned);
}

#[test]
fn a_kern_band_counts_from_the_cell_top_and_clamps_at_the_last() {
    // lead 4 in a cell of 8: rows 0..4 of the glyph are cell rows 4..8.
    let low = glyph(4, 2, 4, &[(0, 0, 255), (1, 3, 255)]);
    let p = KernProfile::compile(&low, 8);
    assert_eq!((p.width[0], p.width[1]), (0, 0));
    assert_eq!((p.left[2], p.left[3]), (0, 1));
    // A glyph taller than its cell: row 10 of a 12-row glyph in a cell of 8.
    let tall = glyph(0, 1, 12, &[(0, 10, 255)]);
    assert_eq!(KernProfile::compile(&tall, 8).width, [0, 0, 0, 1]);
}

#[test]
fn a_non_letter_gets_the_blank_profile() {
    let g = glyph(0, 6, 4, &[(2, 1, 255)]);
    assert_eq!(
        KernProfile::for_glyph('1', &g, 4),
        KernProfile {
            left: [0; KERN_BANDS],
            width: [6; KERN_BANDS],
            kerned: false
        }
    );
    assert!(KernProfile::for_glyph('a', &g, 4).kerned);
}

#[test]
fn atlas_metrics_carry_the_kern_profile_at_the_given_cell_height() {
    let r = abc();
    let mut o = options(16);
    o.cell_height = Some(20);
    let atlas = FontAtlas::build(&[&r], o).unwrap();
    assert_eq!(atlas.cell_height(), 20);
    let a = r.get('A').unwrap();
    assert_eq!(
        atlas.glyph('A').unwrap().kern,
        KernProfile::for_glyph('A', a, 20)
    );
    // Default: the tallest `lead + height`.
    let atlas = FontAtlas::build(&[&r], options(16)).unwrap();
    assert_eq!(atlas.cell_height(), 5);
    assert_eq!(atlas.space_advance(), space_gap(5));
}
