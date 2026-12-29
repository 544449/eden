//! The inverse of [`GameMessage::from_message`]: a typed message back to the
//! bytes a server would send.
//!
//! Exists for [`crate::game::mock`] and for round-trip tests, and is
//! table-driven for the same reason the decoder is: every value is written by
//! [`encode`] against the opcode's own row ([`crate::game::build`]), so a typed field in
//! the wrong place is a [`GameEncodeError`] rather than a plausible stream.

use crate::game::build::ProtocolBuild;
use crate::game::decode::Field;
use crate::game::descriptor::{Descriptor, FieldKind};
use crate::game::encode::encode;
use crate::game::error::GameEncodeError;
use crate::game::opcode::StocOpcode;

use super::{AgentCreate, AgentId, Coord, GameMessage};

/// One value before it is matched to its descriptor.
pub(super) enum Value {
    /// An unsigned integer: written as whichever of `Int`/`Dword` the
    /// descriptor is.
    U(u32),
    /// A float's little-endian bytes: a one-component vector, or the bits of a
    /// `0x404` slot.
    F([u8; 4]),
    /// A coordinate pair's little-endian bytes: a two-component vector.
    C([u8; 8]),
    /// A three-component vector's little-endian bytes.
    P([u8; 12]),
    /// A fixed blob.
    Blob(Vec<u8>),
    /// UTF-16LE units.
    Text(Vec<u8>),
    /// An array's live elements, little-endian bytes.
    Array(Vec<u8>),
    /// A repeat group's count: the values after it fill the group's
    /// descriptors, once per copy.
    Repeat(u8),
}

pub(super) fn u(v: impl Into<u32>) -> Value {
    Value::U(v.into())
}

pub(super) fn id(agent: AgentId) -> Value {
    Value::U(agent.0)
}

fn fl(v: f32) -> Value {
    Value::F(v.to_bits().to_le_bytes())
}

pub(super) fn co(point: Coord) -> Value {
    let mut bytes = [0u8; 8];
    for (slot, byte) in bytes.iter_mut().zip(
        point
            .x
            .to_bits()
            .to_le_bytes()
            .into_iter()
            .chain(point.y.to_bits().to_le_bytes()),
    ) {
        *slot = byte;
    }
    Value::C(bytes)
}

pub(super) fn text(units: &[u16]) -> Value {
    Value::Text(units.iter().flat_map(|u| u.to_le_bytes()).collect())
}

impl GameMessage {
    /// Encodes the message as a server sends it: bare opcode, no provenance
    /// bit.
    ///
    /// # Errors
    ///
    /// [`GameEncodeError`] if a value does not fit its descriptor — a string
    /// over its bound, more than eight model pieces — and
    /// [`GameEncodeError::FieldMismatch`] for [`GameMessage::Other`] of an
    /// opcode that has fields (it carries none to write).
    pub fn to_wire(&self) -> Result<Vec<u8>, GameEncodeError> {
        self.to_wire_for(ProtocolBuild::B38833)
    }

    /// [`Self::to_wire`] in `build`'s wire numbering and descriptor lists
    /// ([`crate::game::build`]).
    ///
    /// # Errors
    ///
    /// As [`Self::to_wire`], and [`GameEncodeError::FieldMismatch`] for a
    /// message `build` does not have or whose fields differ there (a 38967
    /// `MapData` needs its `tail`).
    pub fn to_wire_for(&self, build: ProtocolBuild) -> Result<Vec<u8>, GameEncodeError> {
        let (opcode, values) = self.values();
        let mismatch = GameEncodeError::FieldMismatch {
            index: 0,
            descriptor: 0,
        };
        let format = build
            .format(opcode)
            .filter(|f| f.is_decodable())
            .ok_or(mismatch)?;
        let wire = build.wire(opcode).ok_or(mismatch)?;
        let fields = bind(format.fields(), &values)?;
        let mut out = Vec::new();
        encode(&mut out, wire, format.fields(), &fields, false)?;
        Ok(out)
    }

    /// The opcode and the values in descriptor order.
    #[allow(clippy::too_many_lines)]
    fn values(&self) -> (u16, Vec<Value>) {
        use StocOpcode as S;
        let (named, values) = match self {
            Self::PingRequest => (S::PingRequest, vec![]),
            Self::PingResult { value } => (S::PingResult, vec![u(*value)]),
            Self::SystemText(t) => (
                S::SendText,
                vec![u(t.reason), u(t.value), text(&t.str1.0), text(&t.str2.0)],
            ),
            Self::ChatChunk(t) => (S::CommData, vec![text(&t.0)]),
            Self::ChatFinalize { player, channel } => {
                (S::CommFinalize, vec![u(*player), u(channel.0)])
            }
            Self::ChatFinalizeAgent {
                agent,
                channel,
                name,
            } => (
                S::CommFinalizeChatAgent,
                vec![id(*agent), u(channel.0), text(&name.0)],
            ),
            Self::ChatFinalizeExternal {
                channel,
                name,
                guild_tag,
            } => (
                S::CommFinalizeChatExternal,
                vec![u(channel.0), text(&name.0), text(&guild_tag.0)],
            ),
            Self::ChatFinalizePlayer { player, channel } => {
                (S::CommFinalizeChatPlayer, vec![u(*player), u(channel.0)])
            }
            Self::Undelivered { ring_index } => (S::Undelivered, vec![u(*ring_index)]),
            Self::Disconnect { code } => (S::Disconnect, vec![u(*code)]),
            Self::Redirect(r) => {
                let mut v = vec![Value::Blob(r.address.to_vec())];
                v.extend(r.words.iter().map(|&w| u(w)));
                (S::Redirect, v)
            }
            Self::ChapterMask(bytes) => (S::ChapterMask, bytes.iter().map(|&b| u(b)).collect()),
            Self::ConfigEnd => (S::ConfigEnd, vec![]),
            Self::Config { key, value } => match value {
                super::ConfigValue::Float(v) => {
                    (S::ConfigFloat, vec![text(&key.0), u(v.to_bits())])
                }
                super::ConfigValue::String(s) => (S::ConfigString, vec![text(&key.0), text(&s.0)]),
                super::ConfigValue::Unsigned(v) => (S::ConfigUnsigned, vec![text(&key.0), u(*v)]),
            },
            Self::Reporter { agent, flags } => (S::Reporter, vec![id(*agent), u(*flags)]),
            Self::MapData {
                agent,
                map_id,
                bytes: [b0, b1, b2],
                word_10,
                tail,
            } => {
                let mut v = vec![id(*agent), u(*map_id), u(*b0), u(*word_10), u(*b1), u(*b2)];
                v.extend(tail.map(u));
                (S::MapData, v)
            }
            Self::StartLocation { value } => (S::StartLocation, vec![u(*value)]),
            Self::MusicCue { cue } => (S::MusicCue, vec![u(*cue)]),
            Self::Reconnect {
                agent,
                map_id,
                bytes: [b0, b1, b2],
                word_10,
                load,
                name,
            } => (
                S::Reconnect,
                vec![
                    id(*agent),
                    u(*map_id),
                    u(*b0),
                    u(*word_10),
                    u(*b1),
                    u(*b2),
                    u(load.map_file_id),
                    co(Coord {
                        x: f32::from_bits(load.spawn_x_bits),
                        y: f32::from_bits(load.spawn_y_bits),
                    }),
                    u(load.plane),
                    u(load.unknown0),
                    u(load.unknown1),
                    text(&name.0),
                    Value::Blob(load.trailer.to_vec()),
                ],
            ),
            Self::LoadMap(load) => (
                S::LoadMap,
                vec![
                    u(load.map_file_id),
                    co(Coord {
                        x: f32::from_bits(load.spawn_x_bits),
                        y: f32::from_bits(load.spawn_y_bits),
                    }),
                    u(load.plane),
                    u(load.unknown0),
                    u(load.unknown1),
                    Value::Blob(load.trailer.to_vec()),
                ],
            ),
            Self::EnterWorld => (S::EnterWorld, vec![]),
            Self::TeamToken { token } => (S::TeamToken, vec![u(*token)]),
            Self::MissionUnlock { map_id, flag } => (S::MissionUnlock, vec![u(*map_id), u(*flag)]),
            Self::InstanceClock { age_ms } => (S::Connect, vec![u(*age_ms)]),
            Self::ClockAdvance { delta_ms } => (S::Advance, vec![u(*delta_ms)]),
            Self::AgentCreate(create) => (S::Create, create_values(create)),
            Self::AgentDestroy { agent } => (S::Destroy, vec![id(*agent)]),
            Self::AgentBlank { agent } => (S::BlankAgent, vec![id(*agent)]),
            Self::AgentTeamToken { agent, token } => {
                (S::UpdateTeamToken, vec![id(*agent), u(*token)])
            }
            Self::AgentFlags { agent, flags } => (S::UpdateFlags, vec![id(*agent), u(*flags)]),
            Self::AgentSyncCheck { agent, value } => (S::SyncCheck, vec![id(*agent), u(*value)]),
            Self::AgentClass { agent, class } => (S::UpdateClass, vec![id(*agent), u(*class)]),
            Self::AgentPoint {
                agent,
                point,
                plane,
            } => (S::UpdatePoint, vec![id(*agent), co(*point), u(*plane)]),
            Self::AgentMovePath {
                agent,
                destination,
                plane,
                current_plane,
            } => (
                S::UpdateMovePath,
                vec![id(*agent), co(*destination), u(*plane), u(*current_plane)],
            ),
            Self::AgentMoveTarget {
                agent,
                target,
                plane,
                current_plane,
                move_target,
            } => (
                S::UpdateMoveTarget,
                vec![
                    id(*agent),
                    co(*target),
                    u(*plane),
                    u(*current_plane),
                    u(*move_target),
                ],
            ),
            Self::AgentMoveAbort { agent } => (S::UpdateMoveAbort, vec![id(*agent)]),
            Self::AgentMaxSpeed { agent, max_speed } => {
                (S::UpdateMaxSpeed, vec![id(*agent), fl(*max_speed)])
            }
            Self::AgentMoveType {
                agent,
                move_speed,
                facing,
            } => (
                S::UpdateMoveType,
                vec![id(*agent), fl(*move_speed), u(*facing)],
            ),
            Self::AgentDirection {
                agent,
                direction,
                facing,
            } => (
                S::UpdateDirection,
                vec![id(*agent), co(*direction), u(*facing)],
            ),
            Self::AgentRotation { agent, angle, rate } => {
                (S::UpdateRotation, vec![id(*agent), fl(*angle), fl(*rate)])
            }
            Self::AgentRotateAbort { agent } => (S::UpdateRotateAbort, vec![id(*agent)]),
            Self::MonsterClass(m) => {
                let mut v = vec![u(m.npc_id)];
                v.extend(m.words.iter().map(|&w| u(w)));
                v.extend(m.bytes.iter().map(|&b| u(b)));
                v.push(text(&m.name.0));
                (S::ClassMonster, v)
            }
            Self::MonsterComposite(c) => (
                S::ClassMonsterComposite,
                vec![
                    u(c.npc_id),
                    Value::Array(c.pieces().iter().flat_map(|w| w.to_le_bytes()).collect()),
                ],
            ),
            Self::PlayerClass(p) => {
                let [w14, w18] = p.words_14;
                (
                    S::ClassPlayer,
                    vec![
                        u(p.player),
                        id(p.agent),
                        u(p.appearance),
                        u(p.byte_10),
                        u(w14),
                        u(w18),
                        text(&p.name.0),
                    ],
                )
            }
            Self::PlayerBlank { player_number } => (S::ClassPlayerBlank, vec![u(*player_number)]),
            Self::EquipInitMonster {
                agent,
                words: [a, b],
            } => (S::EquipInitMonster, vec![id(*agent), u(*a), u(*b)]),
            Self::EquipInitPlayer { agent, slots } => {
                let mut v = vec![id(*agent)];
                v.extend(slots.iter().map(|&s| u(s)));
                (S::EquipInitPlayer, v)
            }
            Self::EquipUpdate {
                agent,
                words: [a, b],
            } => (S::EquipUpdate, vec![id(*agent), u(*a), u(*b)]),
            Self::MonsterScale { agent, scale } => {
                (S::MonsterUniqueAdj, vec![id(*agent), u(*scale)])
            }
            Self::MonsterName { agent, name } => {
                (S::MonsterUniqueName, vec![id(*agent), text(&name.0)])
            }
            Self::GadgetClass {
                class,
                words: [a, b],
                byte,
                name,
            } => (
                S::Class,
                vec![u(*class), u(*a), u(*b), u(*byte), text(&name.0)],
            ),
            Self::GadgetName { agent, name } => (S::SetName, vec![id(*agent), text(&name.0)]),
            Self::Professions {
                agent,
                primary,
                secondary,
            } => (
                S::NotifyProfessions,
                vec![id(*agent), u(*primary), u(*secondary)],
            ),
            Self::CharProfessions {
                agent,
                primary,
                secondary,
                flags,
            } => (
                S::Professions,
                vec![id(*agent), u(*primary), u(*secondary), u(*flags)],
            ),
            Self::ReloadPlayerComposite { agent } => (S::ReloadPlayerComposite, vec![id(*agent)]),
            Self::Skill(skill) => skill.values(),
            Self::Party(party) => party.values(),
            Self::Buff(buff) => buff.values(),
            Self::Item(item) => item.values(),
            Self::Map(map) => map.values(),
            Self::Cinematic(cinematic) => cinematic.values(),
            Self::Notify(notify) => notify.values(),
            Self::Misc(misc) => misc.values(),
            // No `StocOpcode`: 38967's own row (`super::super::build`).
            Self::MissionFlags { flags } => {
                return (crate::game::build::MISSION_FLAGS, vec![u(*flags)]);
            }
            Self::Other { opcode } => return (*opcode, vec![]),
        };
        (named.code(), values)
    }
}

fn create_values(c: &AgentCreate) -> Vec<Value> {
    let mut v = vec![
        id(c.agent),
        u(c.model),
        u(c.agent_type),
        u(c.flags),
        co(c.position),
        u(c.plane),
        co(c.direction),
        u(c.facing),
        fl(c.max_speed),
        fl(c.move_speed),
        fl(c.radius),
    ];
    v.extend([
        u(c.team_token),
        fl(c.team_radius),
        u(c.stop_movement),
        u(c.stop_rotation),
        u(c.time),
        u(c.path_around_count),
        co(c.velocity),
        co(c.target),
        u(c.target_plane),
        u(c.move_target),
        co(c.segment),
        u(c.segment_plane),
    ]);
    v
}

/// Matches values to descriptors, choosing each value's [`Field`] variant by
/// the descriptor it lands on. Fields borrow the values' bytes.
fn bind<'v>(descriptors: &[u32], values: &'v [Value]) -> Result<Vec<Field<'v>>, GameEncodeError> {
    let mut out = Vec::with_capacity(values.len());
    let mut index = 0usize;
    // After a repeat count, the descriptors from here to the end are the
    // group: a value past the last one starts the next copy.
    let mut group: Option<usize> = None;
    for value in values {
        if let Some(start) = group
            && index >= descriptors.len()
        {
            index = start;
        }
        let raw = descriptors.get(index).copied().unwrap_or(0);
        let descriptor = Descriptor::new(raw);
        let mismatch = GameEncodeError::FieldMismatch {
            index: u32::try_from(index).unwrap_or(u32::MAX),
            descriptor: raw,
        };
        let kind = descriptor.kind().ok_or(mismatch)?;
        let field = match (kind, value) {
            (FieldKind::Dword, Value::U(v)) => Field::Dword(*v),
            (FieldKind::Int, Value::U(v)) => Field::Int(*v),
            (FieldKind::Int, Value::F(bytes)) => Field::Int(u32::from_le_bytes(*bytes)),
            (FieldKind::Vec1, Value::F(bytes)) => Field::Vector(bytes),
            (FieldKind::Vec2, Value::C(bytes)) => Field::Vector(bytes),
            (FieldKind::Vec3, Value::P(bytes)) => Field::Vector(bytes),
            (FieldKind::Blob, Value::Blob(b)) => Field::Blob(b),
            (FieldKind::WStr, Value::Text(t)) => Field::Text(t),
            (FieldKind::ArrayHeader, Value::Array(a)) => Field::Array {
                elements: a,
                element_bytes: descriptor.element_bytes(),
                reserve: descriptor.param(),
            },
            (FieldKind::Repeat, Value::Repeat(n)) => {
                group = Some(index.saturating_add(1));
                Field::RepeatCount(*n)
            }
            _ => return Err(mismatch),
        };
        out.push(field);
        let step = if kind == FieldKind::ArrayHeader { 2 } else { 1 };
        index = index.saturating_add(step);
    }
    Ok(out)
}
