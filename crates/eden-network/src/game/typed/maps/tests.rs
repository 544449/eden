use super::MapMessage as M;
use crate::game::typed::GameMessage;

/// The map opcodes `typed/tests.rs`'s base samples do not carry (`52`,
/// `270`, `273`), fields distinct.
pub(in crate::game::typed) fn samples() -> Vec<GameMessage> {
    [
        M::AssistRequest {
            player: 0x0901,
            agent: 0x0901_0001,
        },
        M::PropAnimation {
            tag: 0x0902,
            a: 0x10,
            b: 0x0901_0002,
        },
        M::PropState {
            tag: 0x0903,
            state: 0x0901_0003,
            changed: 0x0901_0004,
        },
        M::VanquishMission {
            mission: 0x0904,
            a: 0x0901_0005,
            b: 0x0901_0006,
        },
    ]
    .into_iter()
    .map(GameMessage::Map)
    .collect()
}
