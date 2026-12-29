use super::{InteractMessage as I, InteractSource as Src};
use crate::game::typed::tests::marked as t;
use crate::game::typed::{GameMessage, ItemMessage};

/// One sample per interaction opcode (`126`, `128`–`130`, `266`–`268`).
/// `266`'s last field is a `u16` on the wire, so its word fits one.
pub(in crate::game::typed) fn samples() -> Vec<GameMessage> {
    [
        I::Button {
            source: Src::Npc,
            icon: 0x0c,
            text: t(0x401),
            id: 0x0401_0001,
            word: u32::MAX,
        },
        I::Data {
            source: Src::Npc,
            text: t(0x402),
        },
        I::Finalize {
            source: Src::Npc,
            agent: 0x0401_0002,
        },
        I::PlaceSkill {
            agent: 0x0401_0003,
            value: 0x0404,
        },
        I::Button {
            source: Src::Gadget,
            icon: 3,
            text: t(0x403),
            id: 0x0401_0004,
            word: 0xfffe,
        },
        I::Data {
            source: Src::Gadget,
            text: t(0x404),
        },
        I::Finalize {
            source: Src::Gadget,
            agent: 0x0401_0005,
        },
    ]
    .into_iter()
    .map(|m| GameMessage::Item(ItemMessage::Interact(m)))
    .collect()
}
