//! `skill`: the row decoder at literal offsets, malformed tables, the
//! parameter's exact rounding, the colour/range rules, the type-line table and
//! the description tree; the retail exe in one `#[ignore]` test. Every row here
//! is synthetic.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "test fixtures"
)]

use eden_text::{CodedString, Param, Piece, TemplateSource, substitute};

mod strings;

use super::text::{CODED1, CODED2, CODED3, LITERAL1, NUM1, NUM2, coded, encode, literal, num};
use super::*;

// ---------------------------------------------------------------------------
// fixtures
// ---------------------------------------------------------------------------

/// A row with `u32` `words` at the given offsets and `bytes` at theirs; the
/// rest `0xEE` so a decoder reading the wrong column sees junk.
fn row(words: &[(usize, u32)], bytes: &[(usize, u8)]) -> [u8; RECORD_LEN] {
    let mut r = [0xEE; RECORD_LEN];
    for &(at, v) in words {
        r[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }
    for &(at, v) in bytes {
        r[at] = v;
    }
    r
}

/// A skill with the description columns set: type `ty`, flags, attribute,
/// title, params, and string ids from `id`.
fn skill(id: u32, ty: u32, flags: u32, attribute: u8, title: u8) -> SkillRecord {
    SkillRecord {
        id: SkillId(id),
        skill_type: SkillType(ty),
        flags: SkillFlags(flags),
        attribute,
        title,
        param1: ParamPair {
            at_rank0: 5,
            at_rank15: 20,
        },
        param2: ParamPair {
            at_rank0: 3,
            at_rank15: 3,
        },
        param3: ParamPair {
            at_rank0: 1,
            at_rank15: 16,
        },
        name_id: 0x1000 + id * 2,
        concise_id: 0x9000 + id,
        description_id: 0x1001 + id * 2,
        ..SkillRecord::default()
    }
}

/// Attribute 4's name is `0x4004`; title 0x10's is `0x7010`.
fn data(records: Vec<SkillRecord>) -> SkillData {
    let attrib = (0..u32::from(ATTRIBUTE_NONE)).map(|a| 0x4000 + a).collect();
    let titles = (0..u32::from(TITLE_NONE)).map(|t| 0x7000 + t).collect();
    SkillData::from_parts(records, vec![0, 1, 5, 10, 15, 25], attrib, titles)
}

const OFF: DescribeContext = DescribeContext {
    concise_pref: false,
    costume_mission: false,
};
const CONCISE: DescribeContext = DescribeContext {
    concise_pref: true,
    costume_mission: false,
};

// ---------------------------------------------------------------------------
// tier 0: the row and the tables
// ---------------------------------------------------------------------------

/// Every decoded column at its literal offset, so a wrong constant goes red.
#[test]
fn each_column_is_read_at_its_offset() {
    let r = row(
        &[
            (0x00, 77),
            (0x08, 3),
            (0x0C, 14),
            (0x10, 0x0080_0004),
            (0x14, 0x12),
            (0x24, 0xb9),
            (0x2C, 3495),
            (0x38, 0x0003_0064),
            (0x3C, 0.75_f32.to_bits()),
            (0x44, 0x44),
            (0x48, 0x48),
            (0x4C, 20),
            (0x5C, 0x5C),
            (0x60, 0x60),
            (0x64, 0x64),
            (0x68, 0x68),
            // `const_effect`.
            (0x70, 45.0_f32.to_bits()),
            (0x74, 2077),
            (0x78, 1),
            (0x7C, 2),
            (0x80, 3),
            (0x84, 4),
            (0x88, 5),
            (0x8C, 0x8C8C),
            (0x90, 0x9090),
            (0x94, 0x9494),
            (0x98, 26312),
            (0x9C, 60295),
            (0xA0, 26313),
        ],
        &[
            (0x28, 1),
            (0x29, 0x11),
            (0x2A, 0x30),
            (0x30, 2),
            (0x31, 5),
            (0x34, 9),
            (0x35, 11),
            (0x36, 17),
        ],
    );
    let s = SkillRecord::decode(&r);
    assert_eq!(s.id, SkillId(77));
    assert_eq!((s.campaign, s.combo_req, s.target), (3, 0x12, 5));
    assert_eq!(s.skill_type, SkillType::ATTACK);
    assert!(s.flags.has(SkillFlags::ELITE) && s.flags.has(SkillFlags::ALT_ENCHANTMENT_LINE));
    assert_eq!(s.attack_compat, 0xb9);
    assert_eq!((s.profession, s.attribute, s.title), (1, 0x11, TITLE_NONE));
    assert_eq!(s.pvp_alias, 3495);
    assert_eq!(
        (s.combo, s.overcast, s.energy_index, s.health_cost),
        (2, 9, 11, 17)
    );
    assert_eq!(s.adrenaline, 0x0003_0064);
    assert!((s.activation - 0.75).abs() < f32::EPSILON);
    assert_eq!(s.recharge, 20);
    assert_eq!((s.param1.at_rank0, s.param1.at_rank15), (0x5C, 0x60));
    assert_eq!((s.param2.at_rank0, s.param2.at_rank15), (0x64, 0x68));
    assert_eq!((s.param3.at_rank0, s.param3.at_rank15), (0x44, 0x48));
    assert_eq!(s.effects, [2077, 1, 2, 3, 4, 5]);
    assert!((s.const_effect - 45.0).abs() < f32::EPSILON);
    assert_eq!(
        (s.icon_file_id, s.icon_file_id_hd, s.icon_file_id_tame),
        (0x8C8C, 0x9090, 0x9494)
    );
    assert_eq!(
        (s.name_id, s.concise_id, s.description_id),
        (26312, 60295, 26313)
    );
    assert!(!s.is_title_scaled());
}

fn raw(count: u32, stride: u32, bytes: &[u8]) -> RawTable<'_> {
    RawTable {
        count,
        stride,
        bytes,
    }
}

/// Two rows, energy, attribute and title tables decode; lookups past each end
/// are `None`.
#[test]
fn the_four_tables_decode_and_bound_their_lookups() {
    let rows = [
        row(&[(0, 0), (0x98, 10)], &[(0x35, 2)]),
        row(&[(0, 1), (0x98, 12)], &[(0x35, 1)]),
    ]
    .concat();
    let energy: Vec<u8> = [0_u32, 5, 10]
        .iter()
        .flat_map(|v| v.to_le_bytes())
        .collect();
    let mut attrib = vec![0xAB; 2 * 0x14];
    attrib[8..12].copy_from_slice(&0x111_u32.to_le_bytes());
    attrib[0x14 + 8..0x14 + 12].copy_from_slice(&0x222_u32.to_le_bytes());
    let mut title = vec![0xCD; 0xc];
    title[8..12].copy_from_slice(&0x333_u32.to_le_bytes());
    let d = SkillData::decode(
        raw(2, 0xa4, &rows),
        raw(3, 4, &energy),
        raw(2, 0x14, &attrib),
        raw(1, 0xc, &title),
    )
    .unwrap();
    assert_eq!(d.len(), 2);
    assert_eq!(d.get(SkillId(1)).unwrap().name_id, 12);
    assert!(d.get(SkillId(2)).is_none());
    assert_eq!(d.energy_cost(SkillId(0)), Some(10), "index 2, not the cost");
    assert_eq!(d.energy_cost(SkillId(1)), Some(5));
    assert_eq!(d.attribute_name_id(1), Some(0x222), "row + 8");
    assert_eq!(d.attribute_name_id(2), None);
    assert_eq!(d.title_name_id(0), Some(0x333), "row + 8");
    assert_eq!(d.title_name_id(1), None);
    assert!(SkillData::empty().get(SkillId(0)).is_none());
}

/// A record's aftercast (`/useskill`'s recast delay); none past the end or on
/// the synthetic path. Fails when another column is read.
#[test]
fn the_aftercast_is_read_at_0x40() {
    let rows = [
        row(&[(0, 0), (0x40, 0.75_f32.to_bits())], &[]),
        row(&[(0, 1), (0x3C, 1.0_f32.to_bits()), (0x40, 0)], &[]),
    ]
    .concat();
    let d = SkillData::decode(
        raw(2, 0xa4, &rows),
        raw(0, 4, &[]),
        raw(0, 0x14, &[]),
        raw(0, 0xc, &[]),
    )
    .unwrap();
    assert_eq!(d.aftercast(SkillId(0)), Some(0.75));
    assert_eq!(d.aftercast(SkillId(1)), Some(0.0));
    assert_eq!(d.aftercast(SkillId(2)), None);
    assert_eq!(
        SkillData::from_parts(Vec::new(), Vec::new(), Vec::new(), Vec::new()).aftercast(SkillId(0)),
        None
    );
}

/// A wrong stride, a count that disagrees with the bytes, and a truncated
/// table are each refused by name; four empty tables are no skills.
#[test]
fn malformed_tables_are_refused_by_name() {
    let rows = row(&[], &[]).repeat(2);
    let e4 = [0u8; 4];
    let a = [0u8; 0x14];
    let t = [0u8; 0xc];
    let ok = |s| SkillData::decode(s, raw(1, 4, &e4), raw(1, 0x14, &a), raw(1, 0xc, &t));
    let shape = |table| Err(SkillDataError::Shape { table });
    assert!(ok(raw(2, 0xa4, &rows)).is_ok());
    // The accessor's own stride must be the record's even when the bytes
    // would cut into whole records.
    assert_eq!(
        ok(raw(2, 0xa0, &rows)).map(|_| ()),
        shape("s_skill"),
        "stride"
    );
    assert_eq!(
        ok(raw(3, 0xa4, &rows)).map(|_| ()),
        shape("s_skill"),
        "count"
    );
    assert_eq!(
        ok(raw(2, 0xa4, &rows[..rows.len() - 1])).map(|_| ()),
        shape("s_skill"),
        "truncated"
    );
    assert_eq!(
        ok(raw(u32::MAX, 0xa4, &rows)).map(|_| ()),
        shape("s_skill"),
        "huge count"
    );
    let skill = raw(2, 0xa4, &rows);
    let bad = [
        (
            raw(1, 8, &e4),
            raw(1, 0x14, &a),
            raw(1, 0xc, &t),
            "s_energyTable",
        ),
        (
            raw(1, 4, &e4),
            raw(1, 0x14, &a[..0x13]),
            raw(1, 0xc, &t),
            "s_attrib",
        ),
        // The older 8-byte title row, bytes sized as 12.
        (
            raw(1, 4, &e4),
            raw(1, 0x14, &a),
            raw(1, 8, &t),
            "s_titleClientData",
        ),
    ];
    for (e, at, ti, name) in bad {
        assert_eq!(SkillData::decode(skill, e, at, ti).map(|_| ()), shape(name));
    }
    let none = SkillData::decode(
        raw(0, 0xa4, &[]),
        raw(0, 4, &[]),
        raw(0, 0x14, &[]),
        raw(0, 0xc, &[]),
    )
    .unwrap();
    assert!(none.is_empty());
}

/// Arbitrary bytes, counts and strides never panic, and anything accepted has
/// exactly `count` rows.
#[test]
fn the_decoder_takes_any_input_without_panicking() {
    let mut seed = 0x9E37_79B9_u32;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed
    };
    let pool: Vec<u8> = (0..0xa4 * 4).map(|_| next().to_le_bytes()[0]).collect();
    let strides = [0, 4, 0xa4, 0xa0, 0x14, 0xc, 1];
    for _ in 0..2000 {
        let count = next() % 4;
        let stride = strides[usize::try_from(next()).unwrap() % strides.len()];
        // Half exact (so some are accepted), half arbitrary.
        let exact = usize::try_from(count * stride).unwrap();
        let len = if next() % 2 == 0 {
            exact
        } else {
            usize::try_from(next()).unwrap() % pool.len()
        };
        let t = raw(count, stride, &pool[..len]);
        let (s, e, a, ti) = (
            raw(0, 0xa4, &[]),
            raw(0, 4, &[]),
            raw(0, 0x14, &[]),
            raw(0, 0xc, &[]),
        );
        if let Ok(d) = SkillData::decode(t, e, a, ti) {
            assert_eq!(d.len(), usize::try_from(count).unwrap());
        }
        let accepted = [
            SkillData::decode(s, t, a, ti),
            SkillData::decode(s, e, t, ti),
            SkillData::decode(s, e, a, t),
        ];
        for d in accepted.into_iter().flatten() {
            assert!(d.is_empty());
        }
    }
}

/// The skill's icon file: tame over the icon, HD over both, each only when non-zero.
#[test]
fn the_icon_is_hd_then_tame_then_plain() {
    let mut s = skill(0, 5, 0, 0, TITLE_NONE);
    s.icon_file_id = 1;
    s.icon_file_id_hd = 2;
    s.icon_file_id_tame = 3;
    let mut bare = s;
    bare.icon_file_id_hd = 0;
    bare.icon_file_id_tame = 0;
    let d = data(vec![s, bare]);
    assert_eq!(d.icon_file_id(SkillId(0), false, false), Some(1));
    assert_eq!(d.icon_file_id(SkillId(0), false, true), Some(3));
    assert_eq!(d.icon_file_id(SkillId(0), true, true), Some(2));
    assert_eq!(d.icon_file_id(SkillId(1), true, true), Some(1));
    assert_eq!(d.icon_file_id(SkillId(2), false, false), None);
}

// ---------------------------------------------------------------------------
// tier 1: the skill param get and encode
// ---------------------------------------------------------------------------

/// The expected values are the client's `f32` steps, evaluated independently in
/// Python with `struct` f32 rounding, not this code.
#[test]
fn skill_param_value_rounds_each_step_in_f32() {
    for ((rank, lo, hi), want) in [
        ((12, 5, 20), 17),
        ((12, 3, 10), 9), // 5.6 rounds up; an integer `/ 15` gives 8
        ((8, 0, 1), 1),   // 0.533 rounds up; truncation gives 0
        ((7, 0, 1), 0),
        ((0, 3, 10), 3),
        ((16, 3, 10), 10),
        ((8, 10, 0), 5), // a falling parameter: -5.33 rounds to -5
        ((15, 10, 0), 0),
        ((15, 0, u32::MAX), 0), // -1 is clamped to 0
        ((8, 0, u32::MAX), 0),
        // The f32 store: 16777267 becomes 16777268, /15 = 1118484.5 in f32,
        // roundf half away -> 1118485; exact arithmetic gives 1118484.
        ((1, 0, 16_777_267), 1_118_485),
    ] {
        assert_eq!(skill_param_value(rank, lo, hi), want, "{rank} {lo} {hi}");
    }
}

/// The colour iff `lo != hi`; a range iff the two ranks differ.
#[test]
fn encode_skill_param_colours_scaling_values_and_ranges_differing_ranks() {
    let open = encode(WRAP_LITERAL, vec![literal(LITERAL1, "<c=#8fff8f>")]);
    let close = encode(WRAP_LITERAL, vec![literal(LITERAL1, "</c>")]);
    let pieces = |parts: Vec<CodedString>| CodedString {
        pieces: parts.into_iter().flat_map(|p| p.pieces).collect(),
    };
    // Scales, two ranks: green "5-17".
    assert_eq!(
        encode_skill_param(5, 20, 0, 12),
        pieces(vec![
            open.clone(),
            encode(NUMBER_RANGE, vec![num(NUM1, 5), num(NUM2, 17)]),
            close.clone()
        ])
    );
    // Scales, one rank: green "17".
    assert_eq!(
        encode_skill_param(5, 20, 12, 12),
        pieces(vec![open, encode(BARE_NUMBER, vec![num(NUM1, 17)]), close])
    );
    // Flat: plain, single even over a range of ranks.
    assert_eq!(
        encode_skill_param(3, 3, 0, 12),
        encode(BARE_NUMBER, vec![num(NUM1, 3)])
    );
    // Scales but both ranks land on one value: still coloured, single.
    assert_eq!(encode_skill_param(0, 1, 0, 7).pieces.len(), 3);
}

/// The literal escape the client's encoder applies: `\` before `[`, `]`, `\`.
#[test]
fn a_literal_parameter_is_escaped_as_the_encoder_escapes_it() {
    let Param::Literal { slot, text } = literal(LITERAL1, r"a[b]\") else {
        panic!("literal");
    };
    assert_eq!(slot, 7);
    assert_eq!(
        String::from_utf16(&text).unwrap(),
        r"a\[b\]\\",
        "the colour constants need none"
    );
}

// ---------------------------------------------------------------------------
// tier 1: the description
// ---------------------------------------------------------------------------

/// The whole tree for an attribute skill with a type line, three deep:
/// `0x36c(type, desc(p1, p2, p3), 0x36e(attribute name))`.
#[test]
fn an_attribute_skill_with_a_type_line_is_type_body_attribute() {
    let d = data(vec![skill(0, 5, SkillFlags::ELITE, 4, TITLE_NONE)]);
    let got = describe_at_rank(&d, SkillId(0), 12, OFF).unwrap();
    let want = encode(
        TYPE_BODY_ATTRIBUTE,
        vec![
            coded(CODED1, encode(0x3b3, vec![])), // elite spell
            coded(
                CODED2,
                encode(
                    0x1001,
                    vec![
                        coded(CODED1, encode_skill_param(5, 20, 12, 12)),
                        coded(CODED2, encode_skill_param(3, 3, 12, 12)),
                        coded(CODED3, encode_skill_param(1, 16, 12, 12)),
                    ],
                ),
            ),
            coded(
                CODED3,
                encode(ATTRIBUTE_LINE, vec![coded(CODED1, encode(0x4004, vec![]))]),
            ),
        ],
    );
    assert_eq!(got, want);
}

/// No type line (`PASSIVE`) is `0x36d(body, attribute)`; no attribute, or a
/// condition, is the empty string `1`; a title skill gets `0x17da6(title)`.
#[test]
fn the_attribute_and_type_slots_follow_the_client_branches() {
    let d = data(vec![
        skill(0, 17, 0, 4, TITLE_NONE),             // passive
        skill(1, 5, 0, ATTRIBUTE_NONE, TITLE_NONE), // no attribute
        skill(2, 8, 0, 4, TITLE_NONE),              // condition
        skill(3, 10, 0, ATTRIBUTE_NONE, 0x10),      // title-scaled
    ]);
    let top = |id| {
        let s = describe_range(&d, SkillId(id), OFF).unwrap();
        let Piece::Coded(c) = &s.pieces[0] else {
            panic!()
        };
        c.clone()
    };
    let last_inner = |c: &eden_text::Coded| match c.params.last().unwrap() {
        Param::Segment { inner, .. } => inner.clone(),
        other => panic!("{other:?}"),
    };
    let passive = top(0);
    assert_eq!(passive.id, BODY_ATTRIBUTE);
    assert_eq!(passive.params.len(), 2);
    assert_eq!(
        last_inner(&passive),
        encode(ATTRIBUTE_LINE, vec![coded(CODED1, encode(0x4004, vec![]))])
    );
    assert_eq!(last_inner(&top(1)), encode(EMPTY_STRING, vec![]));
    assert_eq!(last_inner(&top(2)), encode(EMPTY_STRING, vec![]));
    assert_eq!(
        last_inner(&top(3)),
        encode(TITLE_LINE, vec![coded(CODED1, encode(0x7010, vec![]))])
    );
}

/// `concise` picks the concise text and changes nothing else; the range wrapper
/// runs 0..12, or 0..15 for a title skill; the forced wrapper overrides the
/// pref for the body only.
#[test]
fn concise_and_the_three_wrappers_pass_only_ranks_and_the_text_id() {
    let d = data(vec![
        skill(0, 5, 0, 4, TITLE_NONE),
        skill(1, 5, 0, ATTRIBUTE_NONE, 0x10),
    ]);
    let body_id = |s: &CodedString| {
        let Piece::Coded(top) = &s.pieces[0] else {
            panic!()
        };
        let Param::Segment { inner, .. } = &top.params[1] else {
            panic!()
        };
        let Piece::Coded(body) = &inner.pieces[0] else {
            panic!()
        };
        body.clone()
    };
    assert_eq!(
        body_id(&describe_range(&d, SkillId(0), OFF).unwrap()).id,
        0x1001
    );
    assert_eq!(
        body_id(&describe_range(&d, SkillId(0), CONCISE).unwrap()).id,
        0x9000
    );
    assert_eq!(
        body_id(&describe_forced(&d, SkillId(0), true, OFF).unwrap()).id,
        0x9000
    );
    assert_eq!(
        body_id(&describe_forced(&d, SkillId(0), false, CONCISE).unwrap()).id,
        0x1001
    );
    let first_param = |s: &CodedString| match &body_id(s).params[0] {
        Param::Segment { inner, .. } => inner.clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!(
        first_param(&describe_range(&d, SkillId(0), OFF).unwrap()),
        encode_skill_param(5, 20, 0, 12)
    );
    assert_eq!(
        first_param(&describe_range(&d, SkillId(1), OFF).unwrap()),
        encode_skill_param(5, 20, 0, 15)
    );
    assert_eq!(range_ranks(d.get(SkillId(1)).unwrap()), (0, 15));
    assert_eq!(
        describe_range(&d, SkillId(9), OFF),
        Err(DescribeError::UnknownSkill(SkillId(9)))
    );
}

/// The description resolves through `eden_text::substitute`, nested three
/// deep, with the client's template shapes (text Eden's own).
#[test]
fn the_tree_substitutes_three_levels_deep() {
    struct Templates;
    impl TemplateSource for Templates {
        fn template(&self, id: u32) -> Option<Vec<u16>> {
            let t = match id {
                TYPE_BODY_ATTRIBUTE => "%str1%. %str2% %str3%",
                ATTRIBUTE_LINE => "(%str1%)",
                WRAP_LITERAL => "%str1%",
                BARE_NUMBER => "%num1%",
                NUMBER_RANGE => "%num1%..%num2%",
                0x3b2 => "Spell",
                0x1001 => "Deal %str1% for %str2%s, %str3%.",
                0x4004 => "Fire",
                _ => return None,
            };
            Some(t.encode_utf16().collect())
        }
    }
    let d = data(vec![skill(0, 5, 0, 4, TITLE_NONE)]);
    let tree = describe_range(&d, SkillId(0), OFF).unwrap();
    let text = String::from_utf16(&substitute(&tree, &Templates).unwrap().to_units()).unwrap();
    assert_eq!(
        text,
        "Spell. Deal <c=#8fff8f>5[plur]..17[plur]</c> for 3[plur]s, \
         <c=#8fff8f>1[sing]..13[plur]</c>. (Fire)"
    );
}

/// Missing attribute / title rows are the client's assertions.
#[test]
fn a_missing_attribute_or_title_row_is_an_error() {
    let d = SkillData::from_parts(
        vec![skill(0, 5, 0, 4, TITLE_NONE), skill(1, 5, 0, 4, 0x10)],
        vec![],
        vec![],
        vec![],
    );
    assert_eq!(
        describe_range(&d, SkillId(0), OFF),
        Err(DescribeError::NoAttribute {
            skill: SkillId(0),
            attribute: 4
        })
    );
    assert_eq!(
        describe_range(&d, SkillId(1), OFF),
        Err(DescribeError::NoTitle {
            skill: SkillId(1),
            title: 0x10
        })
    );
}

// ---------------------------------------------------------------------------
// tier 1: skill_type_text
// ---------------------------------------------------------------------------

const E: u32 = SkillFlags::ELITE;
const T: u32 = SkillFlags::TOUCH;
const H: u32 = SkillFlags::HALF_RANGE;

fn type_id(ty: u32, flags: u32, ctx: DescribeContext) -> Result<u32, DescribeError> {
    skill_type_text_id(&skill(7, ty, flags, 0, TITLE_NONE), false, ctx)
}

/// Rows of the client's table, worked out by hand, not taken from the table in
/// this crate.
#[test]
fn the_type_line_ids_follow_the_client_table() {
    for (ty, flags, want) in [
        (3, 0, 0x3bc),
        (3, E, 0x3bd),
        (4, T, 0xfd7b),
        (4, T | E, 0xfd79),
        (4, H, 0xfd7a),
        (4, H | E, 0x11929),
        (5, T, 0xfd78),
        (5, T | E, 0xfd76),
        (5, H, 0xfd77),
        (5, H | E, 0x11928),
        (6, E | SkillFlags::ALT_ENCHANTMENT_LINE, 0x16898),
        (6, T, 0x3b6), // touch is ignored on an enchantment
        (7, H | E, 0x14382),
        (7, T, 0xfd75),
        (9, E, 0x7de1),
        (10, H, 0x1192b),
        (10, T | E, 0xfd7e),
        (11, 0, 0x7dde),
        (13, 0, 0xcc13),
        (19, E, 0x39c),
        (26, E, 0x9b31),
        (27, 0, 0x8e1e),
        (28, E, 0x4813),
        (29, 0, 0xca3d),
        (0, 0, TYPE_TEXT_MISSING),
        (30, 0, TYPE_TEXT_MISSING),
        (17, E, TYPE_TEXT_NONE),
        (18, 0, TYPE_TEXT_NONE),
    ] {
        assert_eq!(
            type_id(ty, flags, CONCISE),
            Ok(want),
            "type {ty} flags {flags:#x}"
        );
    }
    let costume = DescribeContext {
        costume_mission: true,
        ..OFF
    };
    assert_eq!(type_id(29, 0, costume), Ok(TYPE_TEXT_NONE));
}

/// Without the concise pref touch and half-range are dropped before the
/// table (`flags & ~0xa`), so they neither vary the line nor refuse; `strip`
/// drops elite too.
#[test]
fn without_the_concise_pref_touch_and_half_range_are_dropped() {
    assert_eq!(type_id(5, H | E, OFF), Ok(0x3b3));
    assert_eq!(type_id(3, T | H, OFF), Ok(0x3bc), "refused with the pref");
    assert_eq!(
        type_id(3, T, CONCISE),
        Err(DescribeError::TypeLine {
            skill: SkillId(7),
            reason: "the type has no touch line"
        })
    );
    let s = skill(7, 5, E | T, 0, TITLE_NONE);
    assert_eq!(skill_type_text_id(&s, true, CONCISE), Ok(0x3b2));
}

/// Flags a type cannot carry are refused, each with its reason.
#[test]
fn a_flag_the_type_cannot_carry_is_refused() {
    const ELITE: &str = "the type has no elite line";
    const HALF: &str = "the type has no half-range line";
    for (ty, flags, reason) in [
        (1, E, ELITE),
        (2, T, "the type has no touch line"),
        (4, T | H, "touch and half range together"),
        (6, H, "half range on an enchantment"),
        (8, H, HALF),
        (13, E, ELITE),
        (23, E, ELITE),
        (29, E, ELITE),
    ] {
        assert_eq!(
            type_id(ty, flags, CONCISE),
            Err(DescribeError::TypeLine {
                skill: SkillId(7),
                reason
            }),
            "type {ty}"
        );
    }
}

/// (attacks) and the ritual arm of.
#[test]
fn attacks_and_rituals_take_their_own_tables() {
    let attack = |compat, combo, flags| {
        let mut s = skill(7, 14, flags, 0, TITLE_NONE);
        s.attack_compat = compat;
        s.combo = combo;
        skill_type_text_id(&s, false, CONCISE)
    };
    assert_eq!(attack(0x02, 0, H), Ok(0xfd73));
    assert_eq!(attack(0x02, 0, H | E), Ok(0x11925));
    assert_eq!(attack(0x40, 0, T), Ok(0x11927));
    assert_eq!(attack(0x40, 0, T | E), Ok(0x11926));
    assert_eq!(attack(0x08, 1, 0), Ok(0x39f));
    assert_eq!(attack(0x08, 3, E), Ok(0x39e));
    assert_eq!(attack(0xb9, 2, 0), Ok(0x397));
    assert_eq!(
        attack(0x08, 0, 0),
        Ok(TYPE_TEXT_MISSING),
        "dagger with no combo"
    );
    assert_eq!(attack(0x80, 1, 0), Ok(TYPE_TEXT_MISSING));
    assert_eq!(
        attack(0x40, 0, H),
        Err(DescribeError::TypeLine {
            skill: SkillId(7),
            reason: "the type has no half-range line"
        })
    );
    let ritual = |profession, title, flags| {
        let mut s = skill(7, 22, flags, 0, title);
        s.profession = profession;
        skill_type_text_id(&s, false, CONCISE)
    };
    assert_eq!(ritual(2, TITLE_NONE, 0), Ok(0x3a4));
    assert_eq!(ritual(8, TITLE_NONE, E), Ok(0x3a7));
    assert_eq!(ritual(2, 0x28, E), Ok(0x11f37), "the title arm wins");
    assert_eq!(ritual(5, TITLE_NONE, 0), Ok(TYPE_TEXT_MISSING));
}

/// The attributed power level: the level in the skill's attribute, not below 0;
/// a title-scaled skill's title rank, its attribute not asked.
#[test]
fn the_attributed_power_level_is_the_attribute_level_or_the_title_rank() {
    let no_title = |_: u8| -> u32 { panic!("no title") };
    let s = skill(0, 5, 0, 4, TITLE_NONE);
    assert_eq!(
        attributed_power_level(
            &s,
            |a| {
                assert_eq!(a, 4);
                11
            },
            no_title
        ),
        11
    );
    assert_eq!(attributed_power_level(&s, |_| -3, no_title), 0);
    let none = skill(0, 5, 0, ATTRIBUTE_NONE, TITLE_NONE);
    assert_eq!(
        attributed_power_level(&none, |_| panic!("not asked"), no_title),
        0
    );
    let pve = skill(0, 5, 0, 4, 0x10);
    assert_eq!(
        attributed_power_level(
            &pve,
            |_| panic!("not asked"),
            |t| {
                assert_eq!(t, 0x10);
                7
            }
        ),
        7
    );
}

// ---------------------------------------------------------------------------
// retail
// ---------------------------------------------------------------------------

/// A real game executable: `EDEN_GAME_EXE`, else the game executable beside `EDEN_GAME_DAT`.
fn retail_exe() -> Option<std::path::PathBuf> {
    std::env::var_os("EDEN_GAME_EXE")
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var_os("EDEN_GAME_DAT")
                .map(|d| std::path::PathBuf::from(d).with_file_name("Gw.exe"))
        })
        .filter(|p| p.exists())
}

/// The live table decodes; every row's id is its own index; description id == name id + 1 is
/// counted (and holds for rows 0 and 1); and every skill describes, pref on and off, with no
/// client assertion.
#[test]
#[ignore = "requires a real Gw.exe; set EDEN_REQUIRE_GAME_DAT=1 to make a skip a failure"]
fn the_retail_table_decodes_and_every_skill_describes() {
    let required = std::env::var("EDEN_REQUIRE_GAME_DAT").is_ok_and(|v| v == "1");
    let Some(exe) = retail_exe() else {
        assert!(!required, "EDEN_REQUIRE_GAME_DAT=1 but no Gw.exe");
        println!("SKIPPED -- NOT A PASS: no Gw.exe (EDEN_GAME_EXE / EDEN_GAME_DAT)");
        return;
    };
    let d = SkillData::from_exe(&exe).expect("decodes");
    assert!(d.len() >= 3443, "{}", d.len());
    let mut adjacent = 0;
    for i in 0..d.len() {
        let id = SkillId(u32::try_from(i).unwrap());
        let s = d.get(id).unwrap();
        assert_eq!(s.id, id, "row {i}'s own id");
        if s.description_id == s.name_id + 1 {
            adjacent += 1;
        }
        for ctx in [OFF, CONCISE] {
            describe_range(&d, id, ctx).unwrap_or_else(|e| panic!("{e}"));
        }
    }
    for i in [0, 1] {
        let s = d.get(SkillId(i)).unwrap();
        assert_eq!(s.description_id, s.name_id + 1, "row {i}");
    }
    assert!(d.energy_cost(SkillId(1)).is_some());
    println!(
        "{adjacent} of {} rows have description == name + 1",
        d.len()
    );
}

/// Every retail executable in `EDEN_GAME_EXE_DIR` (`crate::retail_exes`, oldest
/// build first): decodes and describes every skill without an assertion, or,
/// before the first build that does, is refused for a known reason (no skill
/// table anchor in older builds, an 8-byte title row in some later ones). At
/// least one describes.
#[test]
#[ignore = "needs the retail executables; set EDEN_GAME_EXE_DIR"]
fn every_retail_build_describes_every_skill() {
    let Some(exes) = crate::retail_exes::executables() else {
        return;
    };
    let mut described = 0;
    for exe in &exes {
        let name = exe.path.display();
        match SkillData::from_exe(&exe.path) {
            Ok(d) => {
                for i in 0..d.len() {
                    let id = SkillId(u32::try_from(i).unwrap());
                    for ctx in [OFF, CONCISE] {
                        describe_range(&d, id, ctx).unwrap_or_else(|e| panic!("{name}: {e}"));
                    }
                }
                described += 1;
            }
            Err(
                SkillDataError::NotLocated(_)
                | SkillDataError::Shape {
                    table: "s_titleClientData",
                },
            ) if described == 0 => {}
            Err(e) => panic!("{name}: {e}"),
        }
    }
    assert!(described > 0, "{described}");
    println!("{described} of {} builds describe every skill", exes.len());
}
