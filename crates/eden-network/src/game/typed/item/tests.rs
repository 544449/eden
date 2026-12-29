use super::{HeroData, HeroMercenary, ItemDetailHigh, ItemDetailLow, ItemMessage as I};
use crate::game::decode::decode;
use crate::game::error::GameDecodeError;
use crate::game::typed::tests::{MARK, typed};
use crate::game::typed::{GameMessage, PlayerName};
use eden_core::Cursor;

pub(in crate::game::typed) fn low(item: u32) -> ItemDetailLow {
    ItemDetailLow {
        item,
        file_id: 0x0501_0001,
        item_type: 0x1e,
        material: 7,
        field_22: 0x0522,
        formula: 0x0523,
        salvageable: 1,
        flags: 0x0501_0002,
        value: 0x0501_0003,
    }
}

/// The high half. Its name is **not** marked: `ItemDetailHigh.name` prints
/// its units (`bug_item_and_marker_names_are_not_printed`).
pub(in crate::game::typed) fn high(n: u16) -> ItemDetailHigh {
    ItemDetailHigh {
        field_28: 0x0502_0000 | u32::from(n),
        field_2c: 0x0503_0000 | u32::from(n),
        name: vec![0x0108, n],
        codes: vec![0x2402_0001, 0x0001_0002, u32::from(n)],
    }
}

/// One sample per inventory-feed opcode of `typed::item`'s own (the trade,
/// mission, quest, title and interaction groups have theirs), fields
/// distinct.
#[allow(clippy::too_many_lines)]
pub(in crate::game::typed) fn samples() -> Vec<GameMessage> {
    let notify = |id, agent, src, value, float| I::AgentNotify {
        id,
        agent,
        src,
        value,
        float,
    };
    [
        I::HeroAiMode {
            agent: 0x0504_0001,
            mode: 2,
        },
        I::HeroPriorityTarget {
            agent: 0x0504_0002,
            target: 0x0504_0003,
        },
        I::HardModeAllowed { allowed: 1 },
        I::HeroActivate {
            hero: 0x0501,
            agent: 0x0504_0004,
            inventory: 0x0504_0005,
            mode: 1,
        },
        I::HeroData(HeroData {
            hero: 0x0502,
            level: 20,
            primary: 6,
            secondary: 3,
            word_14: 0x0504_0006,
            word_18: 0x0504_0007,
            skills: vec![0x0505_0001, 0x0505_0002, 0x0505_0003],
            byte_1c: 4,
            flag: 1,
            mercenary: None,
        }),
        I::HeroData(HeroData {
            hero: 0x0503,
            level: 19,
            primary: 5,
            secondary: 8,
            word_14: 0x0504_0008,
            word_18: 0x0504_0009,
            skills: Vec::new(),
            byte_1c: 9,
            flag: 2,
            mercenary: Some(HeroMercenary {
                id: 0x0504_000a,
                a: [0x0a01, 0x0a02, 0x0a03, 0x0a04, 0x0a05],
                b: [0x0b01, 0x0b02, 0x0b03, 0x0b04, 0x0b05],
                name: PlayerName(vec![MARK, 0x501, 0x502]),
            }),
        }),
        I::HeroDeactivate { agent: 0x0504_000b },
        I::HeroEnabled {
            hero: 0x0504,
            enabled: false,
        },
        I::HeroEnabled {
            hero: 0x0505,
            enabled: true,
        },
        I::InteractUi {
            agent: 0x0504_000c,
            kind: 3,
            flags: 0x0504_000d,
        },
        notify(0x31, 0x0506_0001, 0, 0x0506_0002, false),
        notify(0x32, 0x0506_0003, 0x0506_0004, 0x0506_0005, false),
        notify(0x33, 0x0506_0006, 0, 0.5f32.to_bits(), true),
        notify(0x34, 0x0506_0007, 0x0506_0008, 0.75f32.to_bits(), true),
        I::PlayerStatInit {
            values: [
                0x701, 0x702, 0x703, 0x704, 0x705, 0x706, 0x707, 0x708, 0x709, 0x70a, 0x70b, 0x70c,
                0x70d, 0x70e, 0x70f,
            ],
        },
        I::PlayerStatUpdate {
            stat: 9,
            delta: -38,
        },
        I::StatVis {
            value: 0x0507_0001,
            mask: 0x0507_0002,
        },
        I::AgentStatus {
            agent: 0x0507_0003,
            status: 0x0507_0004,
            init: true,
        },
        I::AgentStatus {
            agent: 0x0507_0005,
            status: 0x0507_0006,
            init: false,
        },
        I::Assign {
            item: 0x0508_0001,
            owner: 0x0509,
            seconds_bits: 10.0f32.to_bits(),
        },
        I::Count {
            item: 0x0508_0002,
            quantity: 250,
        },
        I::Error {
            code: 3,
            value: 0x0508_0003,
        },
        I::Place {
            moved: false,
            inventory: 0x050a,
            item: 0x0508_0004,
            bag_id: 0x050b,
            slot: 12,
        },
        I::AddBag {
            inventory: 0x050c,
            bag_type: 2,
            index: 5,
            bag_id: 0x050d,
            slots: 20,
            item: 0x0508_0005,
        },
        I::Gold {
            inventory: 0x050e,
            account: false,
            add: true,
            amount: 0x0508_0006,
        },
        I::Gold {
            inventory: 0x050f,
            account: true,
            add: true,
            amount: 0x0508_0007,
        },
        I::Create {
            inventory: 0x0510,
            kind: 4,
        },
        I::Destroy { inventory: 0x0511 },
        I::EquipSet {
            inventory: 0x0512,
            set: 3,
            lead: 0x0508_0008,
            off: 0x0508_0009,
        },
        I::EquipSetActivate {
            inventory: 0x0513,
            set: 2,
        },
        I::GrowBag {
            inventory: 0x0514,
            bag_id: 0x0515,
            slots: 25,
        },
        I::Place {
            moved: true,
            inventory: 0x0516,
            item: 0x0508_000a,
            bag_id: 0x0517,
            slot: 13,
        },
        I::Remove {
            inventory: 0x0518,
            item: 0x0508_000b,
        },
        I::RemoveBag {
            inventory: 0x0519,
            bag_id: 0x051a,
        },
        I::Gold {
            inventory: 0x051b,
            account: false,
            add: false,
            amount: 0x0508_000c,
        },
        I::Gold {
            inventory: 0x051c,
            account: true,
            add: false,
            amount: 0x0508_000d,
        },
        I::Swap {
            inventory: 0x051d,
            a: 0x0508_000e,
            b: 0x0508_000f,
        },
        I::DetailLow(low(0x0509_0001)),
        I::DetailHigh {
            item: 0x0509_0002,
            high: high(0x503),
        },
        I::DetailAll(low(0x0509_0003), high(0x504)),
        I::DetailLowReset(low(0x0509_0005)),
        I::DetailAllReset(low(0x0509_0006), high(0x505)),
        I::SalvageBegin {
            session: 0x051e,
            item: 0x0509_0004,
            options: vec![0x0c01, 0x0c02, 0x0c03],
        },
        I::SalvageCancel,
        I::SalvageEnd,
        I::SalvageMaterial,
        I::Pickup {
            item: 0x1621_0003,
            agent: 0x1629,
        },
        I::Clean { inventory: 0x1621 },
        I::Compact {
            inventory: 0x1622,
            bag_id: 0x1623,
        },
        I::EquipBag {
            inventory: 0x1624,
            slot: 3,
            bag_id: 0x1625,
            slots: 15,
            item: 0x1621_0001,
        },
        I::MoveBag {
            inventory: 0x1626,
            from: 2,
            to: 3,
        },
        I::UnequipBag {
            inventory: 0x1627,
            item: 0x1621_0002,
            bag_id: 0x1628,
            slot: 7,
        },
    ]
    .into_iter()
    .map(GameMessage::Item)
    .collect()
}

/// `352 ReportDetailHigh`'s code stream (`REP<64> u32`) at its maximum: all
/// 64 codes decode in order and nothing is left for `finish()`; a 65th is
/// refused by the encoder, and a count of 65 by the decoder at the count
/// byte.
#[test]
fn a_detail_high_reads_all_64_codes_and_refuses_65() {
    let detail = |codes: Vec<u32>| {
        GameMessage::Item(I::DetailHigh {
            item: 0x0509_0002,
            high: ItemDetailHigh {
                codes,
                ..high(0x503)
            },
        })
    };
    let max: Vec<u32> = (0..64).map(|i| 0x2400_0000 | i).collect();
    let message = detail(max.clone());
    let decoded = typed(&message.to_wire().expect("64 encode"));
    let GameMessage::Item(I::DetailHigh { high: got, .. }) = &decoded else {
        panic!("352 types as DetailHigh");
    };
    assert_eq!(got.codes, max);

    let mut over_max = max.clone();
    over_max.push(0x2400_0040);
    assert!(detail(over_max).to_wire().is_err(), "65 do not encode");
    // With no codes the count is the wire's last byte.
    let at = detail(Vec::new())
        .to_wire()
        .expect("none")
        .len()
        .saturating_sub(1);
    let mut over = message.to_wire().expect("64");
    over[at] = 65;
    assert!(matches!(
        decode(&mut Cursor::new(&over)),
        Err(GameDecodeError::RepeatOverMax {
            count: 65,
            max: 64,
            ..
        })
    ));
}
