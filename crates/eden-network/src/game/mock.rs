//! A scripted game server, sans-IO: client bytes in, server bytes out.
//!
//! **No test opens a connection to the game's servers.** The game link is
//! therefore exercised against this instead — the instance load, the agent
//! population and agents that move — and a driver that wants a socket wraps it
//! in a loopback listener. It never touches one itself.
//!
//! # What it plays
//!
//! The load order is [`super::session`]'s (OpenTyria's send order agrees),
//! with the traffic a real load carries between the markers so the client's
//! decoder is exercised beyond the eight opcodes the session acts on:
//!
//! ```text
//!   ◀ 64-byte connect header, ◀ {0x00, L+2, public}
//!   ▶ {0x00, 0x16, mask[20]}                         cleartext, then plaintext:
//!   ▶ 380, 390, 381, 409
//!   ◀ CtoS 145 ▶ (318, 353)×n, 153, 427, 408, 406×k, 407
//!   ◀ CtoS 136 ▶ 405
//!   ◀ CtoS 144 ▶ 242, 31, 89 + 32 (player), per NPC: 32, 86, 87, 155; 398
//!   tick(ms)   ▶ 30 Advance; NPC legs as 41 UpdateMovePath; every 5 s 12 + 13
//!   ◀ CtoS 9   (the client's answer to 12; recorded, like 10 and 11)
//!   ◀ CtoS 62  ▶ 41 for the player
//!   ◀ CtoS 64  (turn in place; recorded, not answered)
//!   ◀ CtoS 148 (a changed language, at any time; recorded, not answered)
//!   redirect() ▶ 421 Redirect, then closed (the next instance is a new mock)
//! ```
//!
//! Client messages are measured with the client's send formats
//! ([`super::ctos::split_ctos`]) — `CtoS` has no length prefix either.
//!
//! **Plaintext only.** After the key frame the server's bytes are handed back
//! as [`ServerOut::Plain`] and the client's are read as plaintext. The cipher
//! is the driver's on both ends ([`super::stream`]: framing sits inside RC4),
//! so a loopback test either runs this with no cipher at all — which is what
//! [`super::replay::Loopback`] does — or wraps both directions in one.
//!
//! **What passing against this does not show**: that the game's server sends
//! these opcodes, in this order, with these values. The values are invented,
//! and the traffic between the markers is only a sample.
//!
//! # Untrusted input
//!
//! The client is the peer here, and a test double still bounds what it
//! holds: the inbound buffer is drained message by message, a client message
//! the mock does not know is [`MockError::UnknownCtoS`] (every `CtoS` has its
//! own length, and there is no length prefix to skip by), and the 64-byte
//! header and the raw frame are the only other shapes it accepts.

use crate::game::build::{BUILD_38833, ProtocolBuild};
use crate::game::connect::{
    GAME_CONNECT_HEADER_LEN, GAME_CONNECT_MAGIC, RAW_FRAME_HEADER_LEN, RawFrame,
};
use crate::game::ctos::split_ctos;
use crate::game::decode::Field;
use crate::game::encode::{PROVENANCE_MASK, encode};
use crate::game::error::GameEncodeError;
use crate::game::opcode::{CtosOpcode, StocOpcode};
use crate::game::session::MapLoad;
use crate::game::typed::{
    AGENT_FLAG_0X1, AGENT_FLAG_0X8, AGENT_FLAG_PERSISTENT_ROTATION, AGENT_TYPE_LIVING, AgentCreate,
    AgentId, BASE_RUN_SPEED, COMPOSITE_PIECES, Coord, EncodedText, GameMessage, MODEL_NPC_ID_MASK,
    MODEL_TAG_NPC, MODEL_TAG_PLAYER, MonsterClass, MonsterComposite, PlayerClass, PlayerName,
    Redirect,
};

/// `13 PingResult`'s value in the mock: what OpenTyria sends.
const PING_RESULT_VALUE: u32 = 20;

/// The mock player's player-table slot (`89`'s first field), which is also the
/// id in its `32` tag `MODEL_TAG_PLAYER | slot`. Invented.
const PLAYER_MODEL_ID: u32 = 1;

/// The mock NPCs' `86` scale word (`words[2]`), invented.
const MONSTER_SCALE_UNIT: u32 = 100;

/// The default NPCs' model `.dat` files: single-file models whose skeletons
/// play idle, walk and run (the first two of `eden-client`'s
/// `agent_model::synthetic::DEFAULT_NPC_MODELS`, which this crate cannot
/// name). **Archive-specific**: baseIds, as the container keys them.
pub const MOCK_NPC_MODELS: [u32; 2] = [270_415, 270_677];

/// The default player's appearance word: profession 1 (Warrior), every other
/// slot 0 (`eden-client`'s `MockCharacter::plain` word), invented.
pub const MOCK_PLAYER_APPEARANCE: u32 = MOCK_PLAYER_PROFESSION << APPEARANCE_PROFESSION_SHIFT;

/// The Warrior profession id, the mock player's primary.
const MOCK_PLAYER_PROFESSION: u32 = 1;

/// The appearance word's profession field, bits 20..23
/// (`eden_assets::composite::AppearanceSlot`, which this crate cannot name).
const APPEARANCE_PROFESSION_SHIFT: u32 = 20;

/// The default player's name in `89`, invented UTF-16 (`"Mock"`).
const MOCK_PLAYER_NAME: [u16; 4] = [0x4D, 0x6F, 0x63, 0x6B];

/// `RawFrame::ClientPublic`'s code byte.
const CLIENT_PUBLIC_CODE: u8 = 0x00;

/// `RawFrame::ClientPublic`'s largest total: header + `L <= 0x40`
/// (the client refuses more).
const CLIENT_PUBLIC_FRAME_MAX: usize = 0x42;

/// The server's ping period, milliseconds: OpenTyria's
/// `GAME_SRV_TIME_BETWEEN_PING_MS`.
pub const PING_PERIOD_MS: u32 = 5000;

/// One NPC the mock populates the instance with.
#[derive(Clone, PartialEq, Debug)]
pub struct MockNpc {
    /// Its agent id.
    pub agent: AgentId,
    /// Its NPC model id (`86`/`87`'s id, the low 16 bits of `32`'s model).
    pub npc_id: u32,
    /// `86`'s model `.dat` file id ([`MonsterClass::model_file_id`]).
    pub model_file_id: u32,
    /// `.dat` model pieces for `87`, at most eight.
    pub pieces: Vec<u32>,
    /// Where it spawns.
    pub position: Coord,
    /// The other end of its patrol: it walks spawn → here → spawn …
    pub patrol_to: Coord,
    /// Units per second.
    pub speed: f32,
}

/// Everything the mock's instance is made of.
#[derive(Clone, PartialEq, Debug)]
pub struct MockScript {
    /// The build id the connect header must carry.
    pub build_id: u32,
    /// `409`'s map id.
    pub map_id: u16,
    /// `405`'s map file id.
    pub map_file_id: u32,
    /// `405`'s spawn point and the player's position.
    pub spawn: Coord,
    /// The player's agent id.
    pub player: AgentId,
    /// `89`'s appearance word for the player.
    pub player_appearance: u32,
    /// The NPCs.
    pub npcs: Vec<MockNpc>,
    /// `31`'s instance age.
    pub instance_age_ms: u32,
    /// How many `406` chunks the manifest has.
    pub manifest_chunks: u8,
    /// How many `(318, 353)` inventory pairs precede `153`.
    pub inventory_items: u16,
    /// The 20 masked key bytes of the key frame.
    pub key_mask: [u8; 20],
}

impl Default for MockScript {
    /// A small instance: two NPCs patrolling near the spawn.
    fn default() -> Self {
        let spawn = Coord {
            x: -8329.79,
            y: 14504.88,
        };
        let npc = |id: u32, model_file_id: u32, dx: f32| MockNpc {
            agent: AgentId(100u32.saturating_add(id)),
            npc_id: 0x100u32.saturating_add(id),
            model_file_id,
            pieces: vec![0x0001_0000u32 | id, 0x0002_0000u32 | id],
            position: Coord {
                x: spawn.x + dx,
                y: spawn.y,
            },
            patrol_to: Coord {
                x: spawn.x + dx,
                y: spawn.y + 576.0,
            },
            speed: 288.0,
        };
        Self {
            build_id: BUILD_38833,
            map_id: 449,
            map_file_id: 214_476,
            spawn,
            player: AgentId(11),
            player_appearance: MOCK_PLAYER_APPEARANCE,
            npcs: vec![
                npc(1, MOCK_NPC_MODELS[0], 300.0),
                npc(2, MOCK_NPC_MODELS[1], -300.0),
            ],
            instance_age_ms: 494_312,
            manifest_chunks: 2,
            inventory_items: 4,
            key_mask: [0x5A; 20],
        }
    }
}

/// Bytes the mock puts on the wire.
#[derive(Clone, PartialEq, Eq)]
pub enum ServerOut {
    /// Cleartext: the key frame, and nothing else.
    Clear(Vec<u8>),
    /// Plaintext game messages, for a driver to encrypt (or not).
    Plain(Vec<u8>),
}

impl core::fmt::Debug for ServerOut {
    /// Lengths only: the key frame carries key material.
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Clear(b) => write!(f, "Clear({} bytes)", b.len()),
            Self::Plain(b) => write!(f, "Plain({} bytes)", b.len()),
        }
    }
}

/// Why the mock refused the client's bytes. Numbers only.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum MockError {
    /// The connect header's magic or build id is wrong.
    #[error("connect header refused: magic {magic:#x}, build {build_id}")]
    Header {
        /// The magic read.
        magic: u32,
        /// The build id read.
        build_id: u32,
    },
    /// The client's raw frame is not `{0x00, L+2, public}` with `L <= 64`.
    #[error("client public frame refused")]
    PublicFrame,
    /// A `CtoS` opcode the mock has no length for.
    #[error("CtoS {opcode} is not one the mock knows")]
    UnknownCtoS {
        /// The opcode, provenance bit removed.
        opcode: u16,
    },
    /// A known `CtoS` in a phase that does not admit it.
    #[error("CtoS {opcode} out of order")]
    OutOfOrder {
        /// The opcode, provenance bit removed.
        opcode: u16,
    },
    /// A typed message failed to encode — a script value over its bound.
    #[error(transparent)]
    Encode(#[from] GameEncodeError),
    /// The script's build has no known numbering ([`super::build`]).
    #[error("mock script build {build_id} is not a known build")]
    UnknownBuild {
        /// The script's build id.
        build_id: u32,
    },
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum MockPhase {
    Header,
    Public,
    Items,
    Spawn,
    Players,
    InWorld,
    Closed,
}

/// One NPC's patrol state.
#[derive(Clone, Copy, Debug)]
struct Leg {
    /// Milliseconds left on the current leg.
    remaining_ms: u32,
    /// Whether the current leg heads to `patrol_to`.
    outbound: bool,
}

/// The scripted server.
#[derive(Debug)]
pub struct MockGameServer {
    script: MockScript,
    phase: MockPhase,
    inbound: Vec<u8>,
    legs: Vec<Leg>,
    since_ping_ms: u32,
    /// Every `CtoS` opcode received, in order, provenance bit removed.
    received: Vec<u16>,
    /// Every language message's fields, in order ([`Self::languages`]).
    languages: Vec<Vec<u8>>,
}

impl MockGameServer {
    /// A server waiting for the connect header.
    #[must_use]
    pub fn new(script: MockScript) -> Self {
        let legs = script
            .npcs
            .iter()
            .map(|_| Leg {
                remaining_ms: 0,
                outbound: true,
            })
            .collect();
        Self {
            script,
            phase: MockPhase::Header,
            inbound: Vec::new(),
            legs,
            since_ping_ms: 0,
            received: Vec::new(),
            languages: Vec::new(),
        }
    }

    /// The `CtoS` opcodes received so far, provenance bit removed.
    #[must_use]
    pub fn received(&self) -> &[u16] {
        &self.received
    }

    /// The fields of every `CtoS 145` (`[text, audio]`) and `148` (`[text]`)
    /// received so far, in order.
    #[must_use]
    pub fn languages(&self) -> &[Vec<u8>] {
        &self.languages
    }

    /// Whether the load is complete and ticks produce traffic.
    #[must_use]
    pub fn in_world(&self) -> bool {
        self.phase == MockPhase::InWorld
    }

    /// Consumes client bytes: cleartext until the public frame, plaintext
    /// after. Any split is legal.
    ///
    /// # Errors
    ///
    /// [`MockError`]; the mock is then closed.
    pub fn receive(&mut self, bytes: &[u8]) -> Result<Vec<ServerOut>, MockError> {
        self.inbound.extend_from_slice(bytes);
        let mut out = Vec::new();
        let result = self.drain(&mut out);
        if result.is_err() {
            self.phase = MockPhase::Closed;
        }
        result.map(|()| out)
    }

    fn drain(&mut self, out: &mut Vec<ServerOut>) -> Result<(), MockError> {
        loop {
            match self.phase {
                MockPhase::Header => {
                    let Some(header) = self.inbound.get(..GAME_CONNECT_HEADER_LEN) else {
                        return Ok(());
                    };
                    let magic = le32(header, 0);
                    let build_id = le32(header, 4);
                    if magic != GAME_CONNECT_MAGIC || build_id != self.script.build_id {
                        return Err(MockError::Header { magic, build_id });
                    }
                    self.inbound.drain(..GAME_CONNECT_HEADER_LEN);
                    self.phase = MockPhase::Public;
                }
                MockPhase::Public => {
                    let (Some(&code), Some(&total)) = (self.inbound.first(), self.inbound.get(1))
                    else {
                        return Ok(());
                    };
                    let total = usize::from(total);
                    let bounds = RAW_FRAME_HEADER_LEN..=CLIENT_PUBLIC_FRAME_MAX;
                    if code != CLIENT_PUBLIC_CODE || !bounds.contains(&total) {
                        return Err(MockError::PublicFrame);
                    }
                    if self.inbound.len() < total {
                        return Ok(());
                    }
                    self.inbound.drain(..total);
                    let key = RawFrame::ServerKey(self.script.key_mask)
                        .to_bytes()
                        .map_err(|_| MockError::PublicFrame)?;
                    out.push(ServerOut::Clear(key));
                    out.push(ServerOut::Plain(self.opening_set()?));
                    self.phase = MockPhase::Items;
                }
                MockPhase::Closed => return Ok(()),
                MockPhase::Items | MockPhase::Spawn | MockPhase::Players | MockPhase::InWorld => {
                    // `CtoS` carries no length either: measure with the
                    // client's send format, or refuse.
                    let (opcode, total) = match split_ctos(&self.inbound) {
                        Ok(Some(found)) => found,
                        Ok(None) => return Ok(()),
                        Err(_) => {
                            let lo = self.inbound.first().copied().unwrap_or(0);
                            let hi = self.inbound.get(1).copied().unwrap_or(0);
                            let opcode = u16::from_le_bytes([lo, hi]) & !PROVENANCE_MASK;
                            return Err(MockError::UnknownCtoS { opcode });
                        }
                    };
                    let body = self.inbound.get(2..total).unwrap_or_default().to_vec();
                    self.inbound.drain(..total);
                    self.received.push(opcode);
                    if let Some(bytes) = self.answer(opcode, &body)? {
                        out.push(ServerOut::Plain(bytes));
                    }
                }
            }
        }
    }

    /// The reply to one client message, if it has one.
    fn answer(&mut self, opcode: u16, body: &[u8]) -> Result<Option<Vec<u8>>, MockError> {
        use CtosOpcode as C;
        let Some(named) = C::from_code(opcode) else {
            return Err(MockError::OutOfOrder { opcode });
        };
        let bytes = match (named, self.phase) {
            (C::RequestLanguage, MockPhase::Items) => {
                self.phase = MockPhase::Spawn;
                self.languages.push(body.to_vec());
                self.item_stream()?
            }
            // A changed language, while the map loads too: never answered.
            (C::SetLanguage, _) => {
                self.languages.push(body.to_vec());
                return Ok(None);
            }
            (C::AckAggregate, MockPhase::Spawn) => {
                self.phase = MockPhase::Players;
                self.wire(&[GameMessage::LoadMap(self.map_load())])?
            }
            (C::ReadyToPlay, MockPhase::Players) => {
                self.phase = MockPhase::InWorld;
                self.population()?
            }
            // The ping reply, the reports and (in the world) the view
            // tracker's stall notices, chat lines and a hall travel:
            // recorded, never answered (the mock has no chat to echo; a
            // test says the travel's `473` + `421` itself).
            (C::PingReply | C::HardwareReport | C::PlatformReport, _)
            | (
                C::ViewStalled
                | C::ViewResumed
                | C::OrderRotate
                | C::SendText
                | C::Signal
                | C::Leave
                | C::OrderSkill
                | C::OrderAttackSkill
                | C::TravelGuildHall,
                MockPhase::InWorld,
            ) => {
                return Ok(None);
            }
            // A move or a stop: the player walked to the point. A directional
            // move walks to `point + delta`, straight (the mock has no map).
            (C::OrderMovePos | C::OrderStop | C::OrderMoveDir, MockPhase::InWorld) => {
                let mut x = f32::from_bits(le32(body, 0));
                let mut y = f32::from_bits(le32(body, 4));
                let plane = u16::try_from(le32(body, 8)).unwrap_or(0);
                if named == C::OrderMoveDir {
                    x += f32::from_bits(le32(body, 12));
                    y += f32::from_bits(le32(body, 16));
                }
                self.wire(&[GameMessage::AgentMovePath {
                    agent: self.script.player,
                    destination: Coord { x, y },
                    plane,
                    current_plane: plane,
                }])?
            }
            (C::GameLeave, _) => {
                self.phase = MockPhase::Closed;
                return Ok(None);
            }
            _ => return Err(MockError::OutOfOrder { opcode }),
        };
        Ok(Some(bytes))
    }

    /// Advances the instance clock by `ms`: one `30 Advance`, a new leg for
    /// every NPC whose leg ended, and a server ping every
    /// [`PING_PERIOD_MS`]. Empty before the load completes.
    ///
    /// # Errors
    ///
    /// [`MockError::Encode`], unreachable for the default script.
    pub fn tick(&mut self, ms: u32) -> Result<Vec<u8>, MockError> {
        if self.phase != MockPhase::InWorld {
            return Ok(Vec::new());
        }
        let mut messages = vec![GameMessage::ClockAdvance { delta_ms: ms }];
        for (npc, leg) in self.script.npcs.iter().zip(self.legs.iter_mut()) {
            if leg.remaining_ms > ms {
                leg.remaining_ms = leg.remaining_ms.saturating_sub(ms);
                continue;
            }
            let (from, to) = if leg.outbound {
                (npc.position, npc.patrol_to)
            } else {
                (npc.patrol_to, npc.position)
            };
            leg.outbound = !leg.outbound;
            leg.remaining_ms = leg_ms(from, to, npc.speed);
            messages.push(GameMessage::AgentMovePath {
                agent: npc.agent,
                destination: to,
                plane: 0,
                current_plane: 0,
            });
        }
        self.since_ping_ms = self.since_ping_ms.saturating_add(ms);
        if self.since_ping_ms >= PING_PERIOD_MS {
            self.since_ping_ms = 0;
            messages.push(GameMessage::PingRequest);
            messages.push(GameMessage::PingResult {
                value: PING_RESULT_VALUE,
            });
        }
        self.wire(&messages)
    }

    /// Hands the client to another instance: `421 Redirect` to `to`, and the
    /// mock is closed — this connection is over. A driver serves the next
    /// instance with a fresh [`MockGameServer`] on `to`'s address
    /// (every in-game map change is a redirect).
    /// Empty before the load completes, like [`Self::tick`].
    ///
    /// # Errors
    ///
    /// [`MockError::Encode`], unreachable.
    pub fn redirect(&mut self, to: &Redirect) -> Result<Vec<u8>, MockError> {
        if self.phase != MockPhase::InWorld {
            return Ok(Vec::new());
        }
        let bytes = self.wire(&[GameMessage::Redirect(*to)])?;
        self.phase = MockPhase::Closed;
        Ok(bytes)
    }

    fn map_load(&self) -> MapLoad {
        MapLoad {
            map_file_id: self.script.map_file_id,
            spawn_x_bits: self.script.spawn.x.to_bits(),
            spawn_y_bits: self.script.spawn.y.to_bits(),
            plane: 0,
            unknown0: 0,
            unknown1: 0,
            trailer: [0; 8],
        }
    }

    /// `380, 390, 381, 409`.
    fn opening_set(&self) -> Result<Vec<u8>, MockError> {
        let mut out = self.wire(&[
            GameMessage::ChapterMask([1, 1, 1, 1]),
            GameMessage::ConfigEnd,
        ])?;
        // 381 `{u32; wchar_t[20]}` carries the logged-in
        // character's name, so the typed layer leaves it `Other`; the mock
        // writes it through the raw table with an invented name.
        let name: Vec<u8> = "Mock Player"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        self.raw(
            &mut out,
            StocOpcode::Character.code(),
            &[Field::Text(&name)],
        )?;
        out.extend(self.wire(&[GameMessage::MapData {
            agent: self.script.player,
            map_id: self.script.map_id,
            bytes: [0; 3],
            word_10: 0,
            // 38967's added seventh field (`super::build`).
            tail: (self.build()? == ProtocolBuild::B38967).then_some(0),
        }])?);
        // `34 Reporter {player, 3}`: the controlled character, sent at load.
        // Assumed place in the stream: after 409.
        out.extend(self.wire(&[GameMessage::Reporter {
            agent: self.script.player,
            flags: 3,
        }])?);
        Ok(out)
    }

    /// The `CtoS 145` reply: inventory, `153`, `427`, the manifest.
    fn item_stream(&self) -> Result<Vec<u8>, MockError> {
        let mut out = Vec::new();
        for slot in 0..self.script.inventory_items {
            let item = u32::from(slot).saturating_add(1);
            // 318 `InventoryAdd {u16, u32, u16, u8}` and 353
            // `ReportDetailAll` with an empty string and an empty
            // repeat group: untyped traffic the decoder must still walk.
            self.raw(
                &mut out,
                StocOpcode::InventoryAdd.code(),
                &[
                    Field::Int(1),
                    Field::Int(item),
                    Field::Int(u32::from(slot)),
                    Field::Int(0),
                ],
            )?;
            let mut detail = vec![Field::Int(item)];
            detail.extend([Field::Int(0); 10]);
            detail.extend([Field::Text(&[]), Field::RepeatCount(0)]);
            self.raw(&mut out, StocOpcode::ReportDetailAll.code(), &detail)?;
        }
        out.extend(self.wire(&[
            GameMessage::MissionUnlock {
                map_id: self.script.map_id,
                flag: 1,
            },
            GameMessage::StartLocation { value: 3 },
        ])?);
        self.raw(&mut out, StocOpcode::ManifestPhase.code(), &[Field::Int(1)])?;
        for chunk in 0..self.script.manifest_chunks {
            let payload = [chunk; 64];
            self.raw(
                &mut out,
                StocOpcode::ManifestChunk.code(),
                &[Field::Array {
                    elements: &payload,
                    element_bytes: 1,
                    reserve: 1024,
                }],
            )?;
        }
        self.raw(
            &mut out,
            StocOpcode::ManifestComplete.code(),
            &[Field::Int(1), Field::Int(0), Field::Int(64)],
        )?;
        Ok(out)
    }

    /// The `CtoS 144` reply: the team token, the clock, every agent, `398`.
    fn population(&self) -> Result<Vec<u8>, MockError> {
        let s = &self.script;
        let mut messages = vec![
            GameMessage::TeamToken { token: 1 },
            GameMessage::InstanceClock {
                age_ms: s.instance_age_ms,
            },
            // The player's row in the player table, which its `32` tag
            // (`MODEL_TAG_PLAYER | slot`) resolves to.
            GameMessage::PlayerClass(PlayerClass {
                player: PLAYER_MODEL_ID,
                agent: s.player,
                appearance: s.player_appearance,
                byte_10: 0,
                words_14: [0, 0],
                name: PlayerName(MOCK_PLAYER_NAME.to_vec()),
            }),
            GameMessage::AgentCreate(agent_create(
                s.player,
                MODEL_TAG_PLAYER | PLAYER_MODEL_ID,
                AGENT_FLAG_0X1 | AGENT_FLAG_PERSISTENT_ROTATION,
                s.spawn,
                BASE_RUN_SPEED,
            )),
        ];
        for npc in &s.npcs {
            let mut file_ids = [0u32; COMPOSITE_PIECES];
            for (slot, id) in file_ids.iter_mut().zip(&npc.pieces) {
                *slot = *id;
            }
            messages.extend([
                GameMessage::AgentCreate(agent_create(
                    npc.agent,
                    MODEL_TAG_NPC | (npc.npc_id & MODEL_NPC_ID_MASK),
                    AGENT_FLAG_0X1 | AGENT_FLAG_0X8,
                    npc.position,
                    npc.speed,
                )),
                GameMessage::MonsterClass(MonsterClass {
                    npc_id: npc.npc_id,
                    words: [npc.model_file_id, 0, MONSTER_SCALE_UNIT, 0, 0],
                    bytes: [1, 3],
                    name: EncodedText(vec![0x8101, 0x0100]),
                }),
                GameMessage::MonsterComposite(MonsterComposite {
                    npc_id: npc.npc_id,
                    len: u8::try_from(npc.pieces.len().min(COMPOSITE_PIECES)).unwrap_or(u8::MAX),
                    file_ids,
                }),
                GameMessage::MonsterName {
                    agent: npc.agent,
                    name: EncodedText(vec![0x8102, 0x0200]),
                },
            ]);
        }
        messages.push(GameMessage::EnterWorld);
        self.wire(&messages)
    }
}

/// A living agent at `position`, facing +y, at rest.
fn agent_create(agent: AgentId, model: u32, flags: u8, position: Coord, speed: f32) -> AgentCreate {
    let none = Coord {
        x: f32::INFINITY,
        y: f32::INFINITY,
    };
    AgentCreate {
        agent,
        model,
        agent_type: AGENT_TYPE_LIVING,
        flags,
        position,
        plane: 0,
        direction: Coord { x: 0.0, y: 1.0 },
        facing: 1,
        max_speed: speed,
        move_speed: 1.0,
        radius: 12.0,
        team_token: 0,
        team_radius: 0.0,
        stop_movement: 0,
        stop_rotation: 0,
        time: 0,
        path_around_count: 0,
        velocity: Coord::default(),
        target: none,
        target_plane: 0,
        move_target: 0,
        segment: none,
        segment_plane: 0,
    }
}

/// Milliseconds to walk `from` → `to` at `speed` units per second, at least 1.
fn leg_ms(from: Coord, to: Coord, speed: f32) -> u32 {
    let (dx, dy) = (to.x - from.x, to.y - from.y);
    let seconds = (dx * dx + dy * dy).sqrt() / speed.max(1.0);
    // Saturating float → int: NaN is 0, and the patrol lengths are small.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let ms = (seconds * 1000.0) as u32;
    ms.max(1)
}

impl MockGameServer {
    /// The script's build, or the refusal ([`super::build`]).
    fn build(&self) -> Result<ProtocolBuild, MockError> {
        ProtocolBuild::from_build_id(self.script.build_id).map_err(|_| MockError::UnknownBuild {
            build_id: self.script.build_id,
        })
    }

    /// Typed messages, concatenated, in the script build's wire numbering.
    fn wire(&self, messages: &[GameMessage]) -> Result<Vec<u8>, MockError> {
        let build = self.build()?;
        let mut out = Vec::new();
        for message in messages {
            out.extend(message.to_wire_for(build)?);
        }
        Ok(out)
    }

    /// One message through its raw row, `opcode` canonical, in the script
    /// build's wire numbering.
    fn raw(&self, out: &mut Vec<u8>, opcode: u16, values: &[Field<'_>]) -> Result<(), MockError> {
        let build = self.build()?;
        let fields = build.format(opcode).map_or(&[][..], |f| f.fields());
        let wire = build.wire(opcode).unwrap_or(opcode);
        encode(out, wire, fields, values, false)?;
        Ok(())
    }
}

/// Little-endian `u32` at `at`, zero where the slice is short.
fn le32(bytes: &[u8], at: usize) -> u32 {
    bytes
        .get(at..at.saturating_add(4))
        .and_then(|s| <[u8; 4]>::try_from(s).ok())
        .map_or(0, u32::from_le_bytes)
}
