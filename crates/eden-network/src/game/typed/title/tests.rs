use super::{TitleInv, TitleMessage as T};
use crate::game::typed::tests::marked as t;
use crate::game::typed::{GameMessage, ItemMessage};

/// One sample per title opcode (`243`–`246`), the nine title inventory words
/// distinct so a shifted word shows up.
pub(in crate::game::typed) fn samples() -> Vec<GameMessage> {
    [
        T::Tier {
            tier: 0x0301_0001,
            flags: 1,
            rank: 0x0301_0002,
            name: t(0x301),
        },
        T::TierSelected {
            player: 0x0302,
            tier: 0x0301_0003,
        },
        T::UpdateFast {
            title: 0x0301_0004,
            points: 0x0301_0005,
        },
        T::UpdateFull {
            title: 0x0301_0006,
            inv: TitleInv {
                flags: 0x11,
                points: 0x12,
                tier: 0x13,
                tier_points: 0x14,
                list_flags: 0x15,
                field_14: 0x16,
                next_points: u32::MAX,
                field_1c: 0x17,
                display_tier: 0x18,
            },
            progress: t(0x302),
            name: t(0x303),
        },
    ]
    .into_iter()
    .map(|m| GameMessage::Item(ItemMessage::Title(m)))
    .collect()
}
