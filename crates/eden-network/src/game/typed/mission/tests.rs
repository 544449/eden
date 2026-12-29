use super::MissionMessage as M;
use crate::game::decode::decode;
use crate::game::error::GameDecodeError;
use crate::game::typed::tests::{marked as t, typed};
use crate::game::typed::{EncodedText, GameMessage, ItemMessage};
use eden_core::Cursor;

/// One sample per mission-HUD opcode (`149`–`152`, `185`–`189`, `382`–`386`,
/// `399`–`404`, `416`–`419`, `422`–`425`, `443`, `473`, `485`), fields
/// distinct and every text marked — the typed layer's round-trip and
/// redaction tests take these.
#[allow(clippy::too_many_lines)]
pub(in crate::game::typed) fn samples() -> Vec<GameMessage> {
    [
        M::Blurb {
            text: t(0x101),
            flags: 2,
        },
        M::BlurbsClear,
        M::GoalAdd {
            id: 0x0105_0001,
            kind: 3,
            text: t(0x102),
        },
        M::GoalComplete { id: 0x0105_0002 },
        M::GoalUpdate {
            id: 0x0105_0003,
            text: t(0x103),
        },
        M::ClockClear,
        M::ClockRefresh { elapsed_ms: 11_111 },
        M::ClockStart {
            text: t(0x104),
            flags: 3,
            elapsed_ms: 5_001,
            limit_ms: 60_002,
        },
        M::ClockStop { frozen_ms: 7_003 },
        M::ClockUpdateText {
            text: t(0x105),
            bit: 1,
        },
        M::ProgressCreate {
            id: 31,
            text_a: t(0x106),
            text_b: t(0x107),
            orientation: 1,
            rate_bits: 0.5f32.to_bits(),
            value_bits: 0.25f32.to_bits(),
            colors: [0xff00_ff01, 0xffff_0002],
        },
        M::ProgressDestroy { id: 30 },
        M::ProgressUpdate {
            id: 29,
            orientation: 1,
            rate_bits: 0.125f32.to_bits(),
            value_bits: 0.75f32.to_bits(),
            colors: [0x0a0b_0c0d, 0x0e0f_1011],
        },
        M::ProgressText {
            id: 28,
            text_a: t(0x108),
            text_b: t(0x109),
        },
        M::ScoreCreate {
            pos: 2,
            flags: 7,
            limit_ms: 90_004,
            label: t(0x10a),
            label_color: 0x1111_0005,
            value: t(0x10b),
            value_color: 0x2222_0006,
            icon: 0x12,
            icon_color: 9,
        },
        M::ScoreDestroy { pos: 3 },
        M::ScoreClockStart { pos: 4 },
        M::ScoreClockStop {
            pos: 5,
            frozen_ms: 4_007,
        },
        M::EnterCountdown {
            seconds: 0x0103,
            flag: 6,
            text: t(0x10c),
        },
        M::RedirectState {
            state: 1,
            b: 7,
            text: t(0x10d),
        },
        M::SelectWarning { warning: 8 },
        M::MissionComplete {
            mission: 0x01c1,
            value: 0x3333_0008,
        },
        M::MissionReward {
            a: 0x0401,
            b: 0x0502,
            c: 0x0603,
            d: 0x0704,
            e: 0x0805,
        },
        M::MedalFinalize {
            medal: 3,
            notes: t(0x10e),
        },
        M::MedalList {
            medal: 2,
            values: [0x0901, 0x0a02, 0x0b03],
        },
        M::EnvironmentFade {
            a: 0x0c01,
            b: 0x0d02,
            ms: 2_500,
        },
        M::Event {
            event: 10,
            value: 0x4444_0009,
        },
        M::ErrorRedirect { mission: 0x01c2 },
        M::FeatEntry {
            feat: 0x0e01,
            bytes: [11, 12, 13],
            value: 0x5555_000a,
            name: t(0x10f),
            entries: vec![t(0x110), t(0x111), t(0x112)],
        },
        M::FeatFinalize {
            feat: 0x0e02,
            flag: 14,
        },
        M::LaunchError { code: 2 },
    ]
    .into_iter()
    .map(|m| GameMessage::Item(ItemMessage::Mission(m)))
    .collect()
}

/// `402 FeatEntry`'s repeat group (`REP<8> wstr<20>`) at its maximum: all
/// eight names decode, in order, and nothing is left for `finish()`; a ninth
/// is refused by the encoder, and a count of 9 by the decoder at the count
/// byte.
#[test]
fn a_feat_entry_reads_all_eight_repeated_names_and_refuses_nine() {
    let feat = |entries: Vec<EncodedText>| {
        GameMessage::Item(ItemMessage::Mission(M::FeatEntry {
            feat: 0x0e01,
            bytes: [11, 12, 13],
            value: 0x5555_000a,
            name: t(0x10f),
            entries,
        }))
    };
    let eight: Vec<EncodedText> = (0x120..0x128).map(t).collect();
    let message = feat(eight.clone());
    let decoded = typed(&message.to_wire().expect("eight encode"));
    let GameMessage::Item(ItemMessage::Mission(M::FeatEntry { entries, .. })) = &decoded else {
        panic!("402 types as FeatEntry");
    };
    assert_eq!(entries, &eight);

    let mut nine = eight.clone();
    nine.push(t(0x128));
    assert!(feat(nine).to_wire().is_err(), "nine do not encode");
    // With no entries the count is the wire's last byte.
    let at = feat(Vec::new())
        .to_wire()
        .expect("none")
        .len()
        .saturating_sub(1);
    let mut over = message.to_wire().expect("eight");
    over[at] = 9;
    assert!(matches!(
        decode(&mut Cursor::new(&over)),
        Err(GameDecodeError::RepeatOverMax {
            count: 9,
            max: 8,
            ..
        })
    ));
}
