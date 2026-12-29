//! The agent notifications without a consumer in Eden yet (character block: 157,
//! 158, 161, 164, 165, 167, 168): point effects, projectiles, speech, sounds.
//! The field order and the argument types are:
//!
//! | Opcode | Message (parameters) |
//! |---|---|
//! | 157 | `NotifyCapEnergy(agent, float, float)` |
//! | 158 | `NotifyDialogue(agent, wchar_t*, wchar_t*, int)` |
//! | 161 | `NotifyEffectPoint(MapPoint, agent, u16, u8, u8)` |
//! | 164 | `NotifyLaunchPoint(agent, MapPoint, float, unsigned long, u32, int)` |
//! | 165 | `NotifyMonolog(agent, wchar_t*)` |
//! | 167 | `NotifyProjectileLand(agent, u32, damage type)` |
//! | 168 | `NotifySoundPoint(MapPoint, u32)` |
//!
//! Meanings past the types are not known unless a field says otherwise. Texts
//! are encoded strings ([`EncodedText`]), never printed.

use super::wire::{Value, co, text, u};
use super::{Coord, EncodedText, Reader, TypedError};
use crate::game::opcode::StocOpcode;

/// A `MapPoint` as the wire has it: a coordinate pair and a plane.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MapPoint {
    /// The point.
    pub point: Coord,
    /// The plane.
    pub plane: u16,
}

/// One notification.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum NotifyMessage {
    /// `157 NotifyCapEnergy`.
    CapEnergy {
        /// The agent.
        agent: u32,
        /// The first float.
        a: f32,
        /// The second float.
        b: f32,
    },
    /// `158 NotifyDialogue`: a speech bubble.
    Dialogue {
        /// The speaker.
        agent: u32,
        /// The `wstr[32]` (Assumed: the speaker's name).
        name: EncodedText,
        /// The byte.
        flag: u8,
        /// The `wstr[122]` (Assumed: the line).
        line: EncodedText,
    },
    /// `161 NotifyEffectPoint`: an effect at a point.
    EffectPoint {
        /// Where.
        at: MapPoint,
        /// The agent (`unsigned long`).
        agent: u32,
        /// The effect.
        effect: u16,
        /// A byte.
        byte_18: u8,
        /// A second byte.
        byte_1c: u8,
    },
    /// `164 NotifyLaunchPoint`: a projectile launched toward a point.
    /// The `int` is not used.
    LaunchPoint {
        /// The launcher.
        agent: u32,
        /// The target point.
        at: MapPoint,
        /// The flight time, seconds (the projectile's flight `T`).
        flight: f32,
        /// The effect whose model flies.
        effect: u32,
        /// The land trigger's parameter.
        word: u32,
        /// The `int` (a byte on the wire).
        flag: u8,
    },
    /// `165 NotifyMonolog`: an agent's monolog.
    Monolog {
        /// The agent.
        agent: u32,
        /// The text.
        text: EncodedText,
    },
    /// `167 NotifyProjectileLand`.
    ProjectileLand {
        /// The agent.
        agent: u32,
        /// The `u32`.
        word: u32,
        /// The damage type.
        damage: u32,
    },
    /// `168 NotifySoundPoint`: a sound at a point.
    SoundPoint {
        /// Where.
        at: MapPoint,
        /// The sound (a `u32`).
        sound: u32,
    },
}

impl NotifyMessage {
    /// The message `named` is, if it is one of these.
    pub(super) fn read(
        named: StocOpcode,
        r: &mut Reader<'_, '_>,
    ) -> Result<Option<Self>, TypedError> {
        use StocOpcode as S;
        let point = |r: &mut Reader<'_, '_>| {
            Ok::<_, TypedError>(MapPoint {
                point: r.coord()?,
                plane: r.u16()?,
            })
        };
        Ok(Some(match named {
            S::NotifyCapEnergy => Self::CapEnergy {
                agent: r.u32()?,
                a: f32::from_bits(r.u32()?),
                b: f32::from_bits(r.u32()?),
            },
            S::NotifyDialogue => Self::Dialogue {
                agent: r.u32()?,
                name: EncodedText(r.units()?),
                flag: r.u8()?,
                line: EncodedText(r.units()?),
            },
            S::NotifyEffectPoint => Self::EffectPoint {
                at: point(r)?,
                agent: r.u32()?,
                effect: r.u16()?,
                byte_18: r.u8()?,
                byte_1c: r.u8()?,
            },
            S::NotifyLaunchPoint => Self::LaunchPoint {
                agent: r.u32()?,
                at: point(r)?,
                flight: f32::from_bits(r.u32()?),
                effect: r.u32()?,
                word: r.u32()?,
                flag: r.u8()?,
            },
            S::NotifyMonolog => Self::Monolog {
                agent: r.u32()?,
                text: EncodedText(r.units()?),
            },
            S::NotifyProjectileLand => Self::ProjectileLand {
                agent: r.u32()?,
                word: r.u32()?,
                damage: r.u32()?,
            },
            S::NotifySoundPoint => Self::SoundPoint {
                at: point(r)?,
                sound: r.u32()?,
            },
            _ => return Ok(None),
        }))
    }

    /// The opcode and the values in descriptor order.
    pub(super) fn values(&self) -> (StocOpcode, Vec<Value>) {
        use StocOpcode as S;
        let f = |v: f32| u(v.to_bits());
        match self {
            Self::CapEnergy { agent, a, b } => (S::NotifyCapEnergy, vec![u(*agent), f(*a), f(*b)]),
            Self::Dialogue {
                agent,
                name,
                flag,
                line,
            } => (
                S::NotifyDialogue,
                vec![u(*agent), text(&name.0), u(*flag), text(&line.0)],
            ),
            Self::EffectPoint {
                at,
                agent,
                effect,
                byte_18,
                byte_1c,
            } => (
                S::NotifyEffectPoint,
                vec![
                    co(at.point),
                    u(at.plane),
                    u(*agent),
                    u(*effect),
                    u(*byte_18),
                    u(*byte_1c),
                ],
            ),
            Self::LaunchPoint {
                agent,
                at,
                flight,
                effect,
                word,
                flag,
            } => (
                S::NotifyLaunchPoint,
                vec![
                    u(*agent),
                    co(at.point),
                    u(at.plane),
                    f(*flight),
                    u(*effect),
                    u(*word),
                    u(*flag),
                ],
            ),
            Self::Monolog { agent, text: t } => (S::NotifyMonolog, vec![u(*agent), text(&t.0)]),
            Self::ProjectileLand {
                agent,
                word,
                damage,
            } => (
                S::NotifyProjectileLand,
                vec![u(*agent), u(*word), u(*damage)],
            ),
            Self::SoundPoint { at, sound } => (
                S::NotifySoundPoint,
                vec![co(at.point), u(at.plane), u(*sound)],
            ),
        }
    }
}

#[cfg(test)]
pub(super) mod tests;
