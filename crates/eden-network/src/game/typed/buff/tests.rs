use super::BuffMessage as B;
use crate::game::typed::{AgentId, GameMessage};

/// One sample per buff opcode (`63`–`68`, `147`, `156`), the two agents of `63` and
/// `65` distinct so a swapped pair shows up.
pub(in crate::game::typed) fn samples() -> Vec<GameMessage> {
    [
        B::SourceAdd {
            agent: AgentId(0x0701_0001),
            target: AgentId(0x0701_0002),
            skill: 0x0702,
            value: 0x0701_0003,
            buff_id: 0x0701_0004,
        },
        B::SourceRemove {
            agent: AgentId(0x0701_0005),
            buff_id: 0x0701_0006,
        },
        B::TargetAdd {
            agent: AgentId(0x0701_0007),
            source: AgentId(0x0701_0008),
            skill: 0x0703,
            level: 0x0701_0009,
            buff_id: 0x0701_000a,
        },
        B::TargetAddTimed {
            agent: AgentId(0x0701_000b),
            skill: 0x0704,
            level: 0x0701_000c,
            buff_id: 0x0701_000d,
            duration: 12.5,
        },
        B::TargetExtendTimed {
            agent: AgentId(0x0701_000e),
            level: 0x0701_000f,
            buff_id: 0x0701_0010,
            duration: 30.25,
        },
        B::TargetRemove {
            agent: AgentId(0x0701_0011),
            buff_id: 0x0701_0012,
        },
        B::Morale {
            agent: AgentId(0x0701_0013),
            percent: 90,
        },
        B::Minions {
            agent: AgentId(0x0701_0014),
            count: 0x0701_0015,
        },
    ]
    .into_iter()
    .map(GameMessage::Buff)
    .collect()
}
