//! The map surfaces' server messages: the exploration bits (`StoC`
//! 138–140) and the compass strokes and pings
//! other players draw (`StoC` 145–146).
//! Numbers only. Receive side (the stroke's `CtoS 43` is
//! `ctos::GameOrder::DrawMinimap`, a real send).
//!
//! The rows are the receive table's (`table.rs`): 138 `{arr32(64)}`, 139
//! `{u32, u32, u32}`, 140 `{u32, u32, u8}`, 145 `{u16, u32, arr32(16)}`,
//! 146 `{u32, u32, u16}`.
//!
//! The props' state (270 `{u16, u8, u32}`, 273 `{u16, u32, u32}`) rides here
//! too: decoded, state only.
//!
//! Also here, because only the maps read them: the markers (141–144,
//! `CharMarker`), the flag points (102/103,
//! `{agent, coord, u16}` / `{coord, u16}`) and the
//! vanquish bits (250, `{arr32(32)}`) and the completed-challenge bits (75,
//! `{arr32(64)}`). A marker's fields are `(id, point, colour id, flags, file,
//! name)`.
//!
//! Source: GWCA names, as labels only.

use super::wire::{Value, u};
use super::{EncodedText, Reader, TypedError};
use crate::game::opcode::StocOpcode;

/// `MapInit`'s chunk bound.
pub const MAP_INIT_WORDS: usize = 64;
/// `MinimapDraw`'s knot bound.
pub const MINIMAP_KNOTS: usize = 16;
/// `MissionBitsInit`'s per-array bound (`0x202b`: 32 words).
pub const MISSION_BIT_WORDS: usize = 32;
/// `ChallengeCompletedBits`' bound (`0x402b`: 64 words).
pub const CHALLENGE_BIT_WORDS: usize = 64;

/// A `MapPoint` as the wire sends it: `(x, y)` as `f32` bits and the plane.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct MapPointBits {
    /// `x`, `f32` bits (`+INF` = none).
    pub x_bits: u32,
    /// `y`, `f32` bits.
    pub y_bits: u32,
    /// The plane.
    pub plane: u16,
}

impl MapPointBits {
    /// `(x, y)` in game units.
    #[must_use]
    pub fn xy(&self) -> [f32; 2] {
        [f32::from_bits(self.x_bits), f32::from_bits(self.y_bits)]
    }
}

/// Reads `{coord, u16 plane}`.
fn point(r: &mut Reader<'_, '_>) -> Result<MapPointBits, TypedError> {
    let c = r.coord()?;
    Ok(MapPointBits {
        x_bits: c.x.to_bits(),
        y_bits: c.y.to_bits(),
        plane: r.u16()?,
    })
}

/// The point's values.
fn point_values(p: &MapPointBits) -> [Value; 2] {
    [
        super::wire::co(super::Coord {
            x: f32::from_bits(p.x_bits),
            y: f32::from_bits(p.y_bits),
        }),
        u(p.plane),
    ]
}

/// One map message.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum MapMessage {
    /// `138 MapInit`: the next words of the compressed blob.
    Init {
        /// The words, in order (≤ 64).
        words: Vec<u32>,
    },
    /// `139 MapInitStart`: the grid in cells and the blob's byte length.
    InitStart {
        /// The grid `{x, y}`.
        dims: [u32; 2],
        /// The compressed bytes to expect (0: decompress now).
        bytes: u32,
    },
    /// `140 MapUpdate`: reveal around a cell.
    Update {
        /// The cell `{x, y}`.
        cell: [u32; 2],
        /// The radius in cells.
        radius: u8,
    },
    /// `145 MinimapDraw`: a stroke fragment another player drew.
    Draw {
        /// The server's player number.
        player: u16,
        /// The sender's session id.
        session: u32,
        /// Knots, each `(u16)x | y << 16`, signed halves (≤ 16).
        knots: Vec<u32>,
    },
    /// `148 MissionBitsInit`: the five mission bit arrays, in wire order
    /// primary, secondary, hard-mode primary, hard-mode secondary, unlocked.
    MissionBits {
        /// The arrays (≤ 32 words each).
        arrays: [Vec<u32>; 5],
    },
    /// `141 MarkerAdd`: a map marker.
    MarkerAdd {
        /// The marker id (the array index).
        id: u32,
        /// Where.
        point: MapPointBits,
        /// The client's colour id (0 = untinted).
        colour: u8,
        /// Bit 0 always visible, bit 1 compass only.
        flags: u32,
        /// The icon's file id.
        file: u32,
        /// The name, an encoded string (`Debug` prints its length).
        name: EncodedText,
    },
    /// `142 MarkerRemove`.
    MarkerRemove {
        /// The marker id.
        id: u32,
    },
    /// `143 MarkerSetIconColor`.
    MarkerColour {
        /// The marker id.
        id: u32,
        /// The client's colour id.
        colour: u8,
    },
    /// `144 MarkerSetIconFile`.
    MarkerFile {
        /// The marker id.
        id: u32,
        /// The icon's file id.
        file: u32,
    },
    /// `102 CommandMoveToPoint`: a hero's flag (`+∞` = none).
    FlagHero {
        /// The hero's agent.
        agent: u32,
        /// The point.
        point: MapPointBits,
    },
    /// `103 CommandMoveToPointParty`: the all-party flag (`+∞` = none).
    FlagParty {
        /// The point.
        point: MapPointBits,
    },
    /// `250 VanquishBitsInit`: the vanquished-area bits, by mission id.
    VanquishBits {
        /// The words (≤ 32).
        words: Vec<u32>,
    },
    /// `251 VanquishMission` `(mission, u32, u32)`: `mission`'s bit in `250`'s
    /// array is set (the array grows to it), then a quest-complete record of
    /// `a` and `b` (the vanquish completion).
    VanquishMission {
        /// The mission id.
        mission: u16,
        /// The record's first value.
        a: u32,
        /// Its last value.
        b: u32,
    },
    /// `75 ChallengeCompletedBits`: the completed challenges, by id.
    ChallengeCompleted {
        /// The words (≤ 64).
        words: Vec<u32>,
    },
    /// `283 CaptureFinalize`: the end of the capture table's batch
    ///.
    CaptureFinalize {
        /// The first `u32`; its meaning is unknown.
        value: u32,
        /// The capture boundary, compared to find the controlling faction.
        boundary: u32,
    },
    /// `270 PropAnimation {u16 tag, u8, u32}`: a prop starts an animation
    /// (a door opening: `{tag, 0x10, 2}`). Its two values'
    /// meanings are unknown.
    PropAnimation {
        /// The prop's tag.
        tag: u16,
        /// The `u8`.
        a: u8,
        /// The `u32`.
        b: u32,
    },
    /// `273 PropState {u16 tag, state, changedMask}`: each set bit of
    /// `changed` is a layer whose plane opens when `state`'s bit is clear
    /// and closes when set.
    PropState {
        /// The prop's tag.
        tag: u16,
        /// The layers' bits.
        state: u32,
        /// Which bits changed.
        changed: u32,
    },
    /// `153 {u16 mission, u8}` as the link forwards it
    /// to the map surfaces (decoded as [`super::GameMessage::MissionUnlock`],
    /// which the session's sequencing reads): it sets the mission's bit in the
    /// unlocked array (`148`'s fifth array), growing it.
    MissionUnlock {
        /// The mission id.
        mission: u16,
        /// The byte (not stored).
        flag: u8,
    },
    /// `242 TeamToken` as the link forwards it (decoded as
    /// [`super::GameMessage::TeamToken`]): the player's own token, which the
    /// agent relation compares every agent's against.
    OwnTeamToken {
        /// The token.
        token: u32,
    },
    /// `52 AssistRequest {u16 player, agent}`: a call: a ring on the compass that follows `agent`; 0 when the called
    /// target died (the client adds nothing then).
    AssistRequest {
        /// The calling player.
        player: u16,
        /// The called agent.
        agent: u32,
    },
    /// `409 MapData`'s instance fields as the link forwards them to the
    /// maps (decoded as [`super::GameMessage::MapData`]): the mission, the map
    /// type, the district and the language — what the district list reads. `420
    /// Reconnect` carries the same.
    InstanceInfo {
        /// The mission id.
        mission: u16,
        /// The mission-map type (0 outpost).
        map: u8,
        /// The district number.
        district: u32,
        /// The language.
        language: u8,
        /// Non-zero sets observer mode (`eden_client::observer::ObserverMode`);
        /// zero makes `mission` the last unobserved mission.
        observer: u8,
        /// [`super::GameMessage::MapData`]'s seventh field (`tail`); `None`
        /// for `420` and the canonical numbering.
        tail: Option<u8>,
    },
    /// `444 PartyError {u8}` as the link forwards it to the maps (decoded
    /// as [`super::MiscMessage::PartyError`]): the district list ends its
    /// travel wait on it.
    PartyError {
        /// The party error code.
        code: u8,
    },
    /// `486 Warning {u8}` as the link forwards it to the maps (decoded as
    /// [`super::MiscMessage::PartyWarning`]): the travel confirm opens on it.
    PartyWarning {
        /// The party warning.
        warning: u8,
    },
    /// `271 PropColor` as the link forwards it to the map's props
    /// (decoded as [`super::MiscMessage::PropColor`]): `(prop, color)`.
    PropColor {
        /// The map prop's tag.
        tag: u16,
        /// The colour id (0: revert).
        color: u8,
    },
    /// `282 Capture` as the link forwards it to the
    /// maps (decoded as [`super::MiscMessage::GuildCapture`]):
    /// the capture table add mission, rank, faction, faction points (GWCA
    /// `TownAlliance`), name, tag and cape.
    Capture {
        /// The mission id.
        mission: u16,
        /// The rank, then the faction id.
        bytes: [u8; 2],
        /// The faction points.
        value: u32,
        /// The guild's name (`wstr[32]`) and tag (`wstr[6]`, 5 kept), for the
        /// Faction Leaderboard window.
        name: EncodedText,
        /// See `name`.
        tag: EncodedText,
        /// The cape: five bytes (background colour, pattern colour, emblem
        /// colour, background, pattern), the emblem (the guild-emblem file
        /// table's index) and the dye byte.
        tabard: ([u8; 5], u16, u8),
    },
    /// `272 PropTeam` as the link forwards it to the map's props
    /// (decoded as [`super::MiscMessage::PropTeam`]): `(prop, team)`.
    PropTeam {
        /// The map prop's tag.
        tag: u16,
        /// The team token (0: none).
        team: u32,
    },
    /// `146 MinimapPing`: a server ping.
    Ping {
        /// The knot, `(u16)x | y << 16`, signed halves.
        knot: u32,
        /// The colour as its dword.
        colour: u32,
        /// The third field (`u16`); its meaning is unknown (Headquarter's row).
        extra: u16,
    },
}

impl MapMessage {
    pub(super) fn read(
        named: StocOpcode,
        r: &mut Reader<'_, '_>,
    ) -> Result<Option<Self>, TypedError> {
        use StocOpcode as S;
        Ok(Some(match named {
            S::MapInit => {
                let (n, words) = r.dwords::<MAP_INIT_WORDS>()?;
                Self::Init {
                    words: words.get(..usize::from(n)).unwrap_or(&[]).to_vec(),
                }
            }
            S::MapInitStart => Self::InitStart {
                dims: [r.u32()?, r.u32()?],
                bytes: r.u32()?,
            },
            S::MapUpdate => Self::Update {
                cell: [r.u32()?, r.u32()?],
                radius: r.u8()?,
            },
            S::MinimapDraw => {
                let player = r.u16()?;
                let session = r.u32()?;
                let (n, knots) = r.dwords::<MINIMAP_KNOTS>()?;
                Self::Draw {
                    player,
                    session,
                    knots: knots.get(..usize::from(n)).unwrap_or(&[]).to_vec(),
                }
            }
            S::MissionBitsInit => {
                let mut arrays: [Vec<u32>; 5] = Default::default();
                for slot in &mut arrays {
                    let (n, words) = r.dwords::<MISSION_BIT_WORDS>()?;
                    *slot = words.get(..usize::from(n)).unwrap_or(&[]).to_vec();
                }
                Self::MissionBits { arrays }
            }
            S::MinimapPing => Self::Ping {
                knot: r.u32()?,
                colour: r.u32()?,
                extra: r.u16()?,
            },
            S::MarkerAdd => Self::MarkerAdd {
                id: r.u32()?,
                point: point(r)?,
                colour: r.u8()?,
                flags: r.u32()?,
                file: r.u32()?,
                name: EncodedText(r.units()?),
            },
            S::MarkerRemove => Self::MarkerRemove { id: r.u32()? },
            S::MarkerSetIconColor => Self::MarkerColour {
                id: r.u32()?,
                colour: r.u8()?,
            },
            S::MarkerSetIconFile => Self::MarkerFile {
                id: r.u32()?,
                file: r.u32()?,
            },
            S::CommandMoveToPoint => Self::FlagHero {
                agent: r.u32()?,
                point: point(r)?,
            },
            S::CommandMoveToPointParty => Self::FlagParty { point: point(r)? },
            S::VanquishBitsInit => {
                let (n, words) = r.dwords::<MISSION_BIT_WORDS>()?;
                Self::VanquishBits {
                    words: words.get(..usize::from(n)).unwrap_or(&[]).to_vec(),
                }
            }
            S::VanquishMission => Self::VanquishMission {
                mission: r.u16()?,
                a: r.u32()?,
                b: r.u32()?,
            },
            S::ChallengeCompletedBits => {
                let (n, words) = r.dwords::<CHALLENGE_BIT_WORDS>()?;
                Self::ChallengeCompleted {
                    words: words.get(..usize::from(n)).unwrap_or(&[]).to_vec(),
                }
            }
            S::CaptureFinalize => Self::CaptureFinalize {
                value: r.u32()?,
                boundary: r.u32()?,
            },
            S::AssistRequest => Self::AssistRequest {
                player: r.u16()?,
                agent: r.u32()?,
            },
            S::PropAnimation => Self::PropAnimation {
                tag: r.u16()?,
                a: r.u8()?,
                b: r.u32()?,
            },
            S::PropState => Self::PropState {
                tag: r.u16()?,
                state: r.u32()?,
                changed: r.u32()?,
            },
            _ => return Ok(None),
        }))
    }

    #[allow(clippy::too_many_lines, reason = "one arm per map message")]
    pub(super) fn values(&self) -> (StocOpcode, Vec<Value>) {
        use StocOpcode as S;
        let array = |w: &[u32]| Value::Array(w.iter().flat_map(|v| v.to_le_bytes()).collect());
        match self {
            Self::Init { words } => (S::MapInit, vec![array(words)]),
            Self::InitStart { dims, bytes } => {
                (S::MapInitStart, vec![u(dims[0]), u(dims[1]), u(*bytes)])
            }
            Self::Update { cell, radius } => {
                (S::MapUpdate, vec![u(cell[0]), u(cell[1]), u(*radius)])
            }
            Self::Draw {
                player,
                session,
                knots,
            } => (S::MinimapDraw, vec![u(*player), u(*session), array(knots)]),
            Self::Ping {
                knot,
                colour,
                extra,
            } => (S::MinimapPing, vec![u(*knot), u(*colour), u(*extra)]),
            Self::MissionBits { arrays } => (
                S::MissionBitsInit,
                arrays.iter().map(|a| array(a)).collect(),
            ),
            Self::MissionUnlock { mission, flag } => {
                (S::MissionUnlock, vec![u(*mission), u(*flag)])
            }
            Self::MarkerAdd {
                id,
                point: p,
                colour,
                flags,
                file,
                name,
            } => {
                let mut v = vec![u(*id)];
                v.extend(point_values(p));
                v.extend([u(*colour), u(*flags), u(*file), super::wire::text(&name.0)]);
                (S::MarkerAdd, v)
            }
            Self::MarkerRemove { id } => (S::MarkerRemove, vec![u(*id)]),
            Self::MarkerColour { id, colour } => (S::MarkerSetIconColor, vec![u(*id), u(*colour)]),
            Self::MarkerFile { id, file } => (S::MarkerSetIconFile, vec![u(*id), u(*file)]),
            Self::FlagHero { agent, point: p } => {
                let mut v = vec![u(*agent)];
                v.extend(point_values(p));
                (S::CommandMoveToPoint, v)
            }
            Self::FlagParty { point: p } => {
                (S::CommandMoveToPointParty, Vec::from(point_values(p)))
            }
            Self::VanquishBits { words } => (S::VanquishBitsInit, vec![array(words)]),
            Self::VanquishMission { mission, a, b } => {
                (S::VanquishMission, vec![u(*mission), u(*a), u(*b)])
            }
            Self::ChallengeCompleted { words } => (S::ChallengeCompletedBits, vec![array(words)]),
            Self::CaptureFinalize { value, boundary } => {
                (S::CaptureFinalize, vec![u(*value), u(*boundary)])
            }
            Self::AssistRequest { player, agent } => {
                (S::AssistRequest, vec![u(*player), u(*agent)])
            }
            Self::OwnTeamToken { token } => (S::TeamToken, vec![u(*token)]),
            Self::PropAnimation { tag, a, b } => (S::PropAnimation, vec![u(*tag), u(*a), u(*b)]),
            Self::PropState {
                tag,
                state,
                changed,
            } => (S::PropState, vec![u(*tag), u(*state), u(*changed)]),
            // `MapData`'s fields with the player id.
            Self::InstanceInfo {
                mission,
                map,
                district,
                language,
                observer,
                tail,
            } => {
                let mut v = vec![
                    u(0u32),
                    u(*mission),
                    u(*map),
                    u(*district),
                    u(*language),
                    u(*observer),
                ];
                v.extend(tail.map(u));
                (S::MapData, v)
            }
            Self::PartyError { code } => (S::PartyError, vec![u(*code)]),
            Self::PartyWarning { warning } => (S::PartyWarning, vec![u(*warning)]),
            // The link's forwards of `271` / `272`.
            Self::PropColor { tag, color } => (S::PropColor, vec![u(*tag), u(*color)]),
            Self::PropTeam { tag, team } => (S::PropTeam, vec![u(*tag), u(*team)]),
            // `282`'s fields, its texts empty.
            Self::Capture {
                mission,
                bytes: [b0, b1],
                value,
                name,
                tag,
                tabard: (five, emblem, dye),
            } => {
                let mut v = vec![
                    u(*mission),
                    u(*b0),
                    u(*b1),
                    u(*value),
                    super::wire::text(&name.0),
                    super::wire::text(&tag.0),
                ];
                v.extend(five.iter().map(|&b| u(b)));
                v.extend([u(*emblem), u(*dye)]);
                (S::Capture, v)
            }
        }
    }
}

#[cfg(test)]
pub(super) mod tests;
