use super::{QuestMarker, QuestMessage as Q};
use crate::game::typed::tests::marked as t;
use crate::game::typed::{GameMessage, ItemMessage};

fn marker(n: u16) -> QuestMarker {
    QuestMarker {
        x_bits: (100.5f32 + f32::from(n)).to_bits(),
        y_bits: (-20.25f32 - f32::from(n)).to_bits(),
        plane: n,
        map_to: 0x0100 | n,
    }
}

/// One sample per quest-log opcode (`73`, `74`, `76`, `77`, `80`–`84`),
/// fields distinct and every text marked.
pub(in crate::game::typed) fn samples() -> Vec<GameMessage> {
    [
        Q::Add {
            id: 0x0201_0001,
            marker: marker(1),
            log_state: 0x20,
            location: t(0x201),
            name: t(0x202),
            npc: t(0x203),
            map_from: 194,
        },
        Q::Complete { id: 0x0201_0002 },
        Q::Desc {
            id: 0x0201_0003,
            description: t(0x204),
            objectives: t(0x205),
        },
        Q::Earned {
            id: 0x0201_0004,
            marker: marker(2),
        },
        Q::ListData {
            id: 0x0201_0005,
            log_state: 3,
            location: t(0x206),
            name: t(0x207),
            npc: t(0x208),
            map_from: 218,
        },
        Q::Point {
            id: 0x0201_0006,
            marker: marker(3),
        },
        Q::Remove { id: 0x0201_0007 },
        Q::Select {
            id: 0x0201_0008,
            marker: marker(4),
        },
        Q::Status {
            id: 0x0201_0009,
            objectives: t(0x209),
        },
    ]
    .into_iter()
    .map(|q| GameMessage::Item(ItemMessage::Quest(q)))
    .collect()
}
