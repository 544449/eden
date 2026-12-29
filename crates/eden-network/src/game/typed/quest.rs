//! The quest-log messages (`StoC` 73–84):
//! what the quest log learns. Carried with the
//! inventory feed ([`super::ItemMessage::Quest`]). Field order is the recv
//! table's; where a field's meaning is not named it takes GWCA's `QuestAdd`
//! name. Text fields are encoded strings.
//!
//! Source: field names from GWCA `Packets/StoC.h` (`QuestAdd`), as labels only.

use super::wire::{Value, text, u};
use super::{EncodedText, Reader, TypedError};
use crate::game::opcode::StocOpcode;

/// A quest marker as the wire sends it: `(x, y)` bits and the plane.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct QuestMarker {
    /// `x`, `f32` bits (`+INF` = none).
    pub x_bits: u32,
    /// `y`, `f32` bits.
    pub y_bits: u32,
    /// The plane.
    pub plane: u16,
    /// The destination's mission id.
    pub map_to: u16,
}

/// One quest-log message.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum QuestMessage {
    /// `73 ChallengeAdd`: added (or found); **becomes the active quest**.
    Add {
        /// The quest.
        id: u32,
        /// Its marker and destination.
        marker: QuestMarker,
        /// `logState` (stored only on insert).
        log_state: u32,
        /// The group key.
        location: EncodedText,
        /// The row text.
        name: EncodedText,
        /// Who gave it.
        npc: EncodedText,
        /// The origin's mission id.
        map_from: u16,
    },
    /// `74 ChallengeComplete`: completed and removed.
    Complete {
        /// The quest.
        id: u32,
    },
    /// `76 ChallengeDesc`: the description and objectives; `logState |= 1`.
    Desc {
        /// The quest.
        id: u32,
        /// The description.
        description: EncodedText,
        /// The status text (`{s}` / `{sc}` steps).
        objectives: EncodedText,
    },
    /// `77 ChallengeEarned`: `logState |= 2`; the marker.
    Earned {
        /// The quest.
        id: u32,
        /// Its marker.
        marker: QuestMarker,
    },
    /// `80 ChallengeListData`: the login / zone list; the active quest is
    /// left alone; the marker none.
    ListData {
        /// The quest.
        id: u32,
        /// `logState`, always overwritten.
        log_state: u32,
        /// The group key.
        location: EncodedText,
        /// The row text.
        name: EncodedText,
        /// Who gave it.
        npc: EncodedText,
        /// The origin's mission id.
        map_from: u16,
    },
    /// `81 ChallengePoint`: the marker.
    Point {
        /// The quest.
        id: u32,
        /// Its marker.
        marker: QuestMarker,
    },
    /// `82 ChallengeRemove`.
    Remove {
        /// The quest.
        id: u32,
    },
    /// `83 ChallengeSelect`: the marker; **the active quest**.
    Select {
        /// The quest.
        id: u32,
        /// Its marker.
        marker: QuestMarker,
    },
    /// `84 ChallengeStatus`: the objectives replaced (only once a
    /// description arrived).
    Status {
        /// The quest.
        id: u32,
        /// The status text.
        objectives: EncodedText,
    },
}

/// Reads `{coord, u16 plane, u16 mapTo}`.
fn marker(r: &mut Reader<'_, '_>) -> Result<QuestMarker, TypedError> {
    let c = r.coord()?;
    Ok(QuestMarker {
        x_bits: c.x.to_bits(),
        y_bits: c.y.to_bits(),
        plane: r.u16()?,
        map_to: r.u16()?,
    })
}

/// The marker's values.
fn marker_values(m: &QuestMarker) -> [Value; 3] {
    [
        super::wire::co(super::Coord {
            x: f32::from_bits(m.x_bits),
            y: f32::from_bits(m.y_bits),
        }),
        u(m.plane),
        u(m.map_to),
    ]
}

impl QuestMessage {
    /// The message `named` is, if it is one of these.
    pub(super) fn read(
        named: StocOpcode,
        r: &mut Reader<'_, '_>,
    ) -> Result<Option<Self>, TypedError> {
        use StocOpcode as S;
        let t = |r: &mut Reader<'_, '_>| r.units().map(EncodedText);
        Ok(Some(match named {
            S::ChallengeAdd => Self::Add {
                id: r.u32()?,
                marker: marker(r)?,
                log_state: r.u32()?,
                location: t(r)?,
                name: t(r)?,
                npc: t(r)?,
                map_from: r.u16()?,
            },
            S::ChallengeComplete => Self::Complete { id: r.u32()? },
            S::ChallengeDesc => Self::Desc {
                id: r.u32()?,
                description: t(r)?,
                objectives: t(r)?,
            },
            S::ChallengeEarned => Self::Earned {
                id: r.u32()?,
                marker: marker(r)?,
            },
            S::ChallengeListData => Self::ListData {
                id: r.u32()?,
                log_state: r.u32()?,
                location: t(r)?,
                name: t(r)?,
                npc: t(r)?,
                map_from: r.u16()?,
            },
            S::ChallengePoint => Self::Point {
                id: r.u32()?,
                marker: marker(r)?,
            },
            S::ChallengeRemove => Self::Remove { id: r.u32()? },
            S::ChallengeSelect => Self::Select {
                id: r.u32()?,
                marker: marker(r)?,
            },
            S::ChallengeStatus => Self::Status {
                id: r.u32()?,
                objectives: t(r)?,
            },
            _ => return Ok(None),
        }))
    }

    /// The opcode and field values.
    pub(super) fn values(&self) -> (StocOpcode, Vec<Value>) {
        use StocOpcode as S;
        let with_marker = |op: StocOpcode, id: u32, m: &QuestMarker| {
            let mut v = vec![u(id)];
            v.extend(marker_values(m));
            (op, v)
        };
        match self {
            Self::Add {
                id,
                marker: m,
                log_state,
                location,
                name,
                npc,
                map_from,
            } => {
                let (op, mut v) = with_marker(S::ChallengeAdd, *id, m);
                v.extend([
                    u(*log_state),
                    text(&location.0),
                    text(&name.0),
                    text(&npc.0),
                    u(*map_from),
                ]);
                (op, v)
            }
            Self::Complete { id } => (S::ChallengeComplete, vec![u(*id)]),
            Self::Desc {
                id,
                description,
                objectives,
            } => (
                S::ChallengeDesc,
                vec![u(*id), text(&description.0), text(&objectives.0)],
            ),
            Self::Earned { id, marker: m } => with_marker(S::ChallengeEarned, *id, m),
            Self::ListData {
                id,
                log_state,
                location,
                name,
                npc,
                map_from,
            } => (
                S::ChallengeListData,
                vec![
                    u(*id),
                    u(*log_state),
                    text(&location.0),
                    text(&name.0),
                    text(&npc.0),
                    u(*map_from),
                ],
            ),
            Self::Point { id, marker: m } => with_marker(S::ChallengePoint, *id, m),
            Self::Remove { id } => (S::ChallengeRemove, vec![u(*id)]),
            Self::Select { id, marker: m } => with_marker(S::ChallengeSelect, *id, m),
            Self::Status { id, objectives } => {
                (S::ChallengeStatus, vec![u(*id), text(&objectives.0)])
            }
        }
    }
}

#[cfg(test)]
pub(super) mod tests;
