use super::{MapPoint, NotifyMessage as N};
use crate::game::typed::tests::marked as t;
use crate::game::typed::{Coord, GameMessage};

fn at(n: u16) -> MapPoint {
    MapPoint {
        point: Coord {
            x: 1000.5 + f32::from(n),
            y: -2000.25 - f32::from(n),
        },
        plane: n,
    }
}

/// One sample per notify opcode (`157`, `158`, `161`, `164`, `165`, `167`,
/// `168`), fields distinct and every text marked.
pub(in crate::game::typed) fn samples() -> Vec<GameMessage> {
    [
        N::CapEnergy {
            agent: 0x0801_0001,
            a: 0.25,
            b: 0.75,
        },
        N::Dialogue {
            agent: 0x0801_0002,
            name: t(0x801),
            flag: 3,
            line: t(0x802),
        },
        N::EffectPoint {
            at: at(5),
            agent: 0x0801_0003,
            effect: 0x0492,
            byte_18: 6,
            byte_1c: 7,
        },
        N::LaunchPoint {
            agent: 0x0801_0004,
            at: at(8),
            flight: 1.5,
            effect: 0x0801_0005,
            word: 0x0801_0006,
            flag: 9,
        },
        N::Monolog {
            agent: 0x0801_0007,
            text: t(0x803),
        },
        N::ProjectileLand {
            agent: 0x0801_0008,
            word: 0x0801_0009,
            damage: 0x0801_000a,
        },
        N::SoundPoint {
            at: at(10),
            sound: 0x0801_000b,
        },
    ]
    .into_iter()
    .map(GameMessage::Notify)
    .collect()
}
