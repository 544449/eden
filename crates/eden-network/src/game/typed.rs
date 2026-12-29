//! Typed `StoC` messages: the instance-load, agent, movement, appearance and
//! ping opcodes, reduced from [`Message`]'s descriptor-order [`Field`]s to
//! plain data a world model can consume.
//!
//! [`mod@super::decode`] says what the bytes **are**; this module says what the
//! fields **mean**, for the ~40 opcodes a map with moving agents needs. Every
//! other opcode is [`GameMessage::Other`] — decoded, counted, and not
//! interpreted.
//!
//! # Plain data, on purpose
//!
//! Nothing here borrows the wire buffer, names a renderer or storage type, or
//! holds a handle. Every payload is numbers, fixed arrays and short owned
//! `u16` vectors, because `eden-client` has no `eden-network` edge:
//! the world model on the other side of that boundary mirrors
//! these types field for field, and the composition root copies one into the
//! other. A type that borrowed [`Message`]'s buffer could not cross it.
//!
//! # Float reading
//!
//! Descriptor types 1/2 are carried by the codec as raw 4-byte slots
//! ([`Field::Vector`]); the *float* reading
//! is Headquarter's. This module applies `f32::from_bits` to exactly the fields that are
//! floats (positions, facings, speeds). A `0x404` integer slot is reinterpreted as a
//! float only where the client reads one (`46`'s angle and rate, `32`'s radius); those
//! are marked on the field.
//!
//! # Agent ids
//!
//! Every agent id here is the `u32` in the client's agent table. In the
//! `Client`-grade rows it is either a `0x404` integer or a type-0
//! dword (`0x010`/`0x050`); both are four wire bytes and both
//! read as [`AgentId`].
//!
//! # Personal data
//!
//! `89 ClassPlayer`'s `wchar_t[32]` (a player's character name) is held in
//! [`PlayerName`], whose `Debug` prints a length and nothing else
//! (`crates/eden-account/src/lib.rs`'s redaction table governs). The
//! chat opcodes are typed too (`14`, `93`–`97`, `262`): their
//! bodies, sender names and guild tags are [`ChatText`], [`SenderName`] and
//! [`GuildTag`], redacted the same way. `381
//! Character` and `48 AcctNameData` are **not** typed and stay
//! [`GameMessage::Other`]. `421 Redirect`'s 24-byte `NetAddress` and its two
//! tokens are kept out of `Debug` the same way.
//!
//! # Untrusted input
//!
//! A [`Message`] has already been bounds-checked by the walker against its
//! descriptor list, so the only failure left is a field of the wrong kind
//! where the table says otherwise: [`TypedError`], unreachable while the table
//! and this module agree (a test decodes every typed opcode from synthesised
//! bytes). Allocation is a few owned buffers per message, each bounded by its
//! descriptor's `param`: for example two strings of under 256 units (`14`,
//! `388`), a script chunk of at most [`SCRIPT_CHUNK_MAX`] bytes, or one
//! [`SkillBits`] of at most [`SKILL_BITS_WORDS`] words.
//!
//! # Skills
//!
//! The skill opcodes are [`GameMessage::Skill`], typed in `typed::skill`
//! ([`SkillMessage`]); **`29` and `219` are two different sets** there — the
//! account's unlocks and the character's learned skills.
//!
//! # Sources
//!
//! Source: the descriptor lists behind the character-message rows other than the eleven appearance rows,
//! and behind `12`/`13`, are Headquarter's ([`super::table::FieldSource::Headquarter`]).

use crate::game::decode::{Field, Message};
use crate::game::opcode::StocOpcode;
use crate::game::session::MapLoad;

/// `421`'s `NetAddress`: `blob(24)`, `sockaddr_in`-shaped.
pub const NET_ADDRESS_LEN: usize = 24;

/// `87`'s `arr32(8)` reserve: the most `.dat` model pieces one message names.
pub const COMPOSITE_PIECES: usize = 8;

/// `110`'s equipment slots, `0x404` ×9.
pub const EQUIP_PLAYER_SLOTS: usize = 9;

/// `32`'s `model` tag for an NPC: `MODEL_TAG_NPC | npc_model_id`.
pub const MODEL_TAG_NPC: u32 = 0x2000_0000;

/// `32`'s `model` tag for a player: `MODEL_TAG_PLAYER | id`.
pub const MODEL_TAG_PLAYER: u32 = 0x3000_0000;

/// The NPC model id inside an NPC `model`: `86`'s id is its low 16 bits.
pub const MODEL_NPC_ID_MASK: u32 = 0xFFFF;

/// `32`'s `agent_type` for a living agent (`2`, `3` gadgets, `4` an item).
pub const AGENT_TYPE_LIVING: u8 = 1;

/// `32`'s initial flags bit `0x4`: persistent rotation.
pub const AGENT_FLAG_PERSISTENT_ROTATION: u8 = 0x4;

/// `32`'s flags bit `0x1`, meaning unknown.
pub const AGENT_FLAG_0X1: u8 = 0x1;

/// `32`'s flags bit `0x8`, meaning unknown.
pub const AGENT_FLAG_0X8: u8 = 0x8;

/// `32`'s maximum-speed base value, units per second.
pub const BASE_RUN_SPEED: f32 = 288.0;

/// An agent's id in the instance's agent table.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct AgentId(pub u32);

/// A world-plane coordinate pair, in game units.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Coord {
    /// World x.
    pub x: f32,
    /// World y.
    pub y: f32,
}

/// `32 GAME_SMSG_AGENT_SPAWNED` — an agent enters the instance.
///
/// `fN` is the field's index in [`Message::fields`].
#[derive(Clone, Copy, PartialEq, Debug)]
#[non_exhaustive]
pub struct AgentCreate {
    /// f0.
    pub agent: AgentId,
    /// f1, type-tagged: `0x2000_0000 | npc_model_id` for NPCs, `0x3000_0000 |
    /// id` for players, a bare id for items and gadgets.
    pub model: u32,
    /// f2, the agent def: `1` living, `2` and `3` gadgets, `4` an item.
    pub agent_type: u8,
    /// f3: the initial flags (bit `0x4` = persistent rotation).
    pub flags: u8,
    /// f4. Inside the map box.
    pub position: Coord,
    /// f5, the plane.
    pub plane: u16,
    /// f6: the facing direction, a unit vector.
    pub direction: Coord,
    /// f7: the facing mode, how a new leg turns the agent (`1` = along it).
    pub facing: u8,
    /// f8: the maximum speed, units per second (288 = base run speed).
    pub max_speed: f32,
    /// f9: the speed, a dimensionless multiplier.
    pub move_speed: f32,
    /// f10, a `0x404` slot read as `f32`: the bounding radius.
    pub radius: f32,
    /// f11: the team token (`0` = none), a four-character tag. `StoC` 47
    /// changes it.
    pub team_token: u32,
    /// f12, a `0x404` slot read as `f32`: the team radius, set only at
    /// creation.
    pub team_radius: f32,
    /// f13: the time movement stops, server clock; `0` = standing.
    pub stop_movement: u32,
    /// f14: the time rotation stops, server clock; `0` = not turning.
    pub stop_rotation: u32,
    /// f15: the server ms [`Self::position`] is valid at (an instance age).
    pub time: u32,
    /// f16: the path-around count, the sidesteps of the leg sent; the client
    /// reads it only for a moving agent.
    pub path_around_count: u32,
    /// f17: the velocity, units per second; `(0, 0)` at rest.
    pub velocity: Coord,
    /// f18: the target point, `(+inf, +inf)` — the "no point" sentinel — when
    /// not moving. Test with `is_finite`.
    pub target: Coord,
    /// f19: the target's plane.
    pub target_plane: u16,
    /// f20: the move-target agent.
    pub move_target: u32,
    /// f21: the segment point, where the current leg ends.
    pub segment: Coord,
    /// f22: the segment point's plane.
    pub segment_plane: u16,
}

/// `86 GAME_SMSG_NPC_UPDATE_PROPERTIES` — an NPC class record.
#[derive(Clone, PartialEq, Debug)]
#[non_exhaustive]
pub struct MonsterClass {
    /// The NPC model id, the low 16 bits of `32`'s `model`.
    pub npc_id: u32,
    /// Five dwords. `words[2]` is the scale word; the others are uninterpreted.
    pub words: [u32; 5],
    /// One wire byte each, small enums.
    pub bytes: [u8; 2],
    /// An encoded string, not text.
    pub name: EncodedText,
}

impl MonsterClass {
    /// The NPC's model `.dat` file id: `words[0]`.
    ///
    /// An agent tagged `MODEL_TAG_NPC | npc_id` resolves to it. The name
    /// `model_file_id` is GWCA's `NPC` struct's.
    #[must_use]
    pub const fn model_file_id(&self) -> u32 {
        let [file_id, _, _, _, _] = self.words;
        file_id
    }

    /// The class flags: `words[4]`.
    ///
    /// In the client's agent relation, `& 0x30` is ally, `& 0x200` NPC, `&
    /// 0x100` minion.
    #[must_use]
    pub const fn class_flags(&self) -> u32 {
        let [_, _, _, _, flags] = self.words;
        flags
    }
}

/// Encoded-string units from the wire — an NPC's name
/// or another server-supplied string. `Debug` prints the length only: the
/// rule is that no runtime text reaches a log, and a
/// type that printed its units would be one `{:?}` away from breaking it.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct EncodedText(pub Vec<u16>);

impl core::fmt::Debug for EncodedText {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "EncodedText([{} units])", self.0.len())
    }
}

/// `87 GAME_SMSG_NPC_UPDATE_MODEL` — an NPC's `.dat` model pieces.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[non_exhaustive]
pub struct MonsterComposite {
    /// The NPC id `86` names.
    pub npc_id: u32,
    /// How many of [`Self::file_ids`] are live (`<=` [`COMPOSITE_PIECES`]).
    pub len: u8,
    /// `.dat` file ids; entries past `len` are zero.
    pub file_ids: [u32; COMPOSITE_PIECES],
}

impl MonsterComposite {
    /// The live file ids.
    #[must_use]
    pub fn pieces(&self) -> &[u32] {
        self.file_ids.get(..usize::from(self.len)).unwrap_or(&[])
    }
}

/// A player's character name, UTF-16 units. **Personal data**: `Debug`
/// prints the length only.
#[derive(Clone, PartialEq, Eq)]
pub struct PlayerName(pub Vec<u16>);

impl core::fmt::Debug for PlayerName {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "PlayerName([redacted; {} units])", self.0.len())
    }
}

/// `89 GAME_SMSG_UPDATE_PLAYER_INFO` — a player's class record.
#[derive(Clone, PartialEq, Debug)]
#[non_exhaustive]
pub struct PlayerClass {
    /// The player slot, the one `94`/`97` name.
    pub player: u32,
    /// A type-0 dword: the agent id.
    pub agent: AgentId,
    /// The appearance word.
    pub appearance: u32,
    /// One wire byte.
    pub byte_10: u8,
    /// Two words.
    pub words_14: [u32; 2],
    /// `wchar_t[32]`.
    pub name: PlayerName,
}

/// The opcodes this module types. Everything else is [`GameMessage::Other`].
#[derive(Clone, PartialEq, Debug)]
#[non_exhaustive]
pub enum GameMessage {
    // --- the connection ----------------------------------------------------
    /// `12 PingRequest` (pairing assumed, fields Headquarter's).
    PingRequest,
    /// `13 PingResult {u32}`.
    PingResult {
        /// The one field. OpenTyria sends `20`.
        value: u32,
    },
    /// `397` (`Disconnect`).
    Disconnect {
        /// The one `u16`.
        code: u16,
    },
    /// `421` (`Redirect`) — the server handing the connection to
    /// another instance.
    Redirect(Redirect),

    // --- instance load -----------------------------------------------------
    /// `380` (`ChapterMask`), four bytes.
    ChapterMask([u8; 4]),
    /// `390` (`ConfigEnd`).
    ConfigEnd,
    /// `387`–`389` (`Config`) →
    /// the client's config-data options, a key → value store. On `390` the
    /// client reads `SentryEnabled` (default 1) and
    /// `SentryLogForward_{Debug,Perf,Error,Fatal}` (0, 0, 0, 1) out of it for
    /// its crash reporter — telemetry Eden has none of. Key and string are
    /// server text, kept out of `Debug` ([`EncodedText`]).
    Config {
        /// The `wstr[128]` key.
        key: EncodedText,
        /// The value.
        value: ConfigValue,
    },
    /// `34 Reporter {agent, flags}`:
    /// `agent` becomes the player's controlled character and the viewpoint;
    /// flag 2 resets the player's state first. During a cinematic it names a
    /// cinematic actor, and the player again after.
    Reporter {
        /// The agent.
        agent: AgentId,
        /// The flag bits (1: set, 2: reset first).
        flags: u32,
    },
    /// `409` (`MapData`).
    MapData {
        /// A type-0 dword. **The player id, not an agent id**: the client turns
        /// it into the controlled agent through the player table (`89`'s row).
        /// The field keeps its old name.
        agent: AgentId,
        /// The map the redirect named. Assumed: a map id.
        map_id: u16,
        /// Three wire bytes. Meanings unknown.
        bytes: [u8; 3],
        /// Meaning unknown.
        word_10: u32,
        /// The seventh field a later protocol build added, one wire byte
        /// (`0x104`, [`super::build`]); `None` in the canonical numbering.
        /// Non-zero sets a mission flag the client never clears: the player's
        /// bar may hold several elites
        /// (`eden_client::skills_window::bar_shares_elites`); the client's
        /// attribute rows branch on it too — not done. Name unknown.
        tail: Option<u8>,
    },
    /// A later protocol build's new wire-404 message
    /// ([`super::build::MISSION_FLAGS`]; the canonical build predates it). A flag
    /// word, which the client passes on with the bits set and cleared. Name and bit
    /// meanings unknown; no Eden consumer.
    MissionFlags {
        /// The new word.
        flags: u32,
    },
    /// `427` (`StartLocation`).
    StartLocation {
        /// The one `u32`.
        value: u32,
    },
    /// `411 MusicCue`: the music cue. Receive-only.
    MusicCue {
        /// The music cue, as sent; the client takes it below 23 (signed).
        cue: u32,
    },
    /// `405` (`LoadMap`) — the map and the spawn point.
    LoadMap(MapLoad),
    /// `420` (`Reconnect`): a reconnect's opening —
    /// `409`'s fields, then `405`'s (with the server time last), and `381`'s
    /// character name between them.
    Reconnect {
        /// `409`'s first field ([`Self::MapData`]'s `agent`).
        agent: AgentId,
        /// `409`'s map id.
        map_id: u16,
        /// `409`'s three bytes.
        bytes: [u8; 3],
        /// `409`'s `word_10`.
        word_10: u32,
        /// `405`'s payload.
        load: MapLoad,
        /// `381`'s character name.
        name: PlayerName,
    },
    /// `398` (`EnterWorld`) — the simulation may start.
    EnterWorld,
    /// `242` (`TeamToken`). **Not** the load-complete edge.
    TeamToken {
        /// The token.
        token: u32,
    },
    /// `153` (`MissionUnlock`).
    MissionUnlock {
        /// `u16`, Assumed: a map id.
        map_id: u16,
        /// One byte.
        flag: u8,
    },

    // --- the instance clock --------------------------------
    /// `31` (`InstanceClock`): the instance's age in ms, absolute.
    /// Seeds the clock.
    InstanceClock {
        /// Milliseconds.
        age_ms: u32,
    },
    /// `30 GAME_SMSG_AGENT_MOVEMENT_TICK`: advance the clock by `delta_ms`.
    ClockAdvance {
        /// Milliseconds.
        delta_ms: u32,
    },

    // --- agents -------------------------------------------------------------
    /// `32 GAME_SMSG_AGENT_SPAWNED`.
    AgentCreate(AgentCreate),
    /// `33 GAME_SMSG_AGENT_DESPAWNED`.
    AgentDestroy {
        /// The agent leaving.
        agent: AgentId,
    },
    /// `62` (`AgentBlank`) — blanks an agent (not an ally destroy).
    AgentBlank {
        /// The agent.
        agent: AgentId,
    },
    /// `47 GAME_SMSG_AGENT_UPDATE_ALLEGIANCE`.
    AgentTeamToken {
        /// The agent.
        agent: AgentId,
        /// Its team token.
        token: u32,
    },
    /// `35 SyncCheck`: the client
    /// compares the agent's sync value with `value` and only logs a mismatch —
    /// a diagnostic, no state.
    AgentSyncCheck {
        /// The agent.
        agent: AgentId,
        /// The server's sync value.
        value: u32,
    },
    /// `36 UpdateClass`:
    /// the agent's class / model word changes. Eden's agents keep their `32`
    /// model.
    AgentClass {
        /// The agent.
        agent: AgentId,
        /// The new class word.
        class: u32,
    },
    /// `38 GAME_SMSG_AGENT_UPDATE_FLAGS`.
    AgentFlags {
        /// The agent.
        agent: AgentId,
        /// One wire byte.
        flags: u8,
    },

    // --- movement ---------
    /// `44 GAME_SMSG_AGENT_UPDATE_POSITION` — **a hard snap**: the client
    /// overwrites the position with no interpolation.
    AgentPoint {
        /// The agent.
        agent: AgentId,
        /// The new position.
        point: Coord,
        /// The plane.
        plane: u16,
    },
    /// `41 GAME_SMSG_AGENT_MOVE_TO_POINT` — a waypoint the client moves the
    /// agent toward.
    AgentMovePath {
        /// The agent.
        agent: AgentId,
        /// f1: the destination.
        destination: Coord,
        /// f2: the destination's plane.
        plane: u16,
        /// f3: the plane the agent is on now.
        current_plane: u16,
    },
    /// `42 GAME_SMSG_AGENT_UPDATE_DESTINATION` — as `41`, toward an agent.
    AgentMoveTarget {
        /// The agent.
        agent: AgentId,
        /// f1: the target point.
        target: Coord,
        /// f2: the target's plane.
        plane: u16,
        /// f3: the plane the agent is on now.
        current_plane: u16,
        /// f4: the move-target agent; `0` = none.
        move_target: u32,
    },
    /// `40 GAME_SMSG_AGENT_STOP_MOVING` — stop moving.
    AgentMoveAbort {
        /// The agent.
        agent: AgentId,
    },
    /// `39 GAME_SMSG_AGENT_UPDATE_SPEED_BASE` — units per second.
    AgentMaxSpeed {
        /// The agent.
        agent: AgentId,
        /// Units per second.
        max_speed: f32,
    },
    /// `43` (`AgentMoveType`) — the dimensionless speed
    /// multiplier the client clamps to `[0.01, 1.0]`. **Not** the speed
    /// message (that is `39`).
    AgentMoveType {
        /// The agent.
        agent: AgentId,
        /// The multiplier.
        move_speed: f32,
        /// f2, one wire byte: the facing mode for the next leg, below 16.
        facing: u8,
    },
    /// `37 GAME_SMSG_AGENT_UPDATE_DIRECTION` — a unit facing vector.
    AgentDirection {
        /// The agent.
        agent: AgentId,
        /// A unit vector.
        direction: Coord,
        /// f2, one wire byte: the facing mode (`1` = along `direction`).
        facing: u8,
    },
    /// `46 GAME_SMSG_AGENT_UPDATE_ROTATION` — two `0x404` slots read as floats.
    AgentRotation {
        /// The agent.
        agent: AgentId,
        /// Target angle in radians; `+inf` means "no target angle".
        angle: f32,
        /// Radians per second.
        rate: f32,
    },
    /// `45 GAME_SMSG_AGENT_STOP_ROTATING`.
    AgentRotateAbort {
        /// The agent.
        agent: AgentId,
    },

    // --- appearance ---------------------------------------------------
    /// `86 GAME_SMSG_NPC_UPDATE_PROPERTIES`.
    MonsterClass(MonsterClass),
    /// `87 GAME_SMSG_NPC_UPDATE_MODEL`.
    MonsterComposite(MonsterComposite),
    /// `89 GAME_SMSG_UPDATE_PLAYER_INFO`.
    PlayerClass(PlayerClass),
    /// `90` (`PlayerBlank`) — a player slot, not an agent id.
    PlayerBlank {
        /// The player slot.
        player_number: u32,
    },
    /// `109 GAME_SMSG_NPC_UPDATE_WEAPONS`.
    EquipInitMonster {
        /// The agent.
        agent: AgentId,
        /// Two equipment words.
        words: [u32; 2],
    },
    /// `110 GAME_SMSG_UPDATE_AGENT_VISUAL_EQUIPMENT`.
    EquipInitPlayer {
        /// The agent.
        agent: AgentId,
        /// Nine equipment slots.
        slots: [u32; EQUIP_PLAYER_SLOTS],
    },
    /// `111` (`EquipUpdate`).
    EquipUpdate {
        /// The agent.
        agent: AgentId,
        /// Two words.
        words: [u32; 2],
    },
    /// `154 GAME_SMSG_AGENT_UPDATE_SCALE` — the scale word.
    MonsterScale {
        /// The agent.
        agent: AgentId,
        /// The scale word, uninterpreted.
        scale: u32,
    },
    /// `155 GAME_SMSG_AGENT_UPDATE_NPC_NAME` — an encoded string, not text.
    MonsterName {
        /// The agent.
        agent: AgentId,
        /// Encoded-string units.
        name: EncodedText,
    },
    /// `263`: a gadget class's row, its three
    /// fields (meanings not known) and its encoded name.
    GadgetClass {
        /// The class id (the table index).
        class: u32,
        /// `GadgetClass`'s two words.
        words: [u32; 2],
        /// Its byte.
        byte: u8,
        /// Encoded-string units.
        name: EncodedText,
    },
    /// `275`: a gadget agent's own name.
    GadgetName {
        /// The agent.
        agent: AgentId,
        /// Encoded-string units.
        name: EncodedText,
    },
    /// `166 GAME_SMSG_AGENT_UPDATE_PROFESSION`.
    Professions {
        /// The agent.
        agent: AgentId,
        /// Primary profession.
        primary: u8,
        /// Secondary profession.
        secondary: u8,
    },
    /// `183 Professions`: the character-side professions record (skills,
    /// templates), not the agent view's `166` writes.
    CharProfessions {
        /// The agent.
        agent: AgentId,
        /// Primary profession.
        primary: u8,
        /// Secondary profession.
        secondary: u8,
        /// The `int`, read as `!= 0`.
        flags: u8,
    },
    /// `190` (`ReloadPlayerComposite`).
    ReloadPlayerComposite {
        /// The agent.
        agent: AgentId,
    },

    // --- chat and system text (`typed::chat`; content, redacted) ------------
    /// `14` (`SystemText`): server system text.
    SystemText(SystemText),
    /// `93 GAME_SMSG_CHAT_MESSAGE_CORE`: one chunk of a chat message's coded text
    /// (`wstr[122]`); chunks accumulate until a finalize (`game::chat`).
    ChatChunk(ChatText),
    /// `94 GAME_SMSG_CHAT_MESSAGE_SERVER`: the sender is a player-table slot
    /// ([`PlayerClass::player`]), or [`SYSTEM_SENDER_SLOT`].
    ChatFinalize {
        /// `u16` slot.
        player: u16,
        /// The channel.
        channel: CommChannel,
    },
    /// `95 GAME_SMSG_CHAT_MESSAGE_NPC`: an agent and its name.
    ChatFinalizeAgent {
        /// The sending agent.
        agent: AgentId,
        /// The channel.
        channel: CommChannel,
        /// `wstr[8]`.
        name: SenderName,
    },
    /// `96 GAME_SMSG_CHAT_MESSAGE_GLOBAL`: a sender outside the instance,
    /// named, with a guild tag.
    ChatFinalizeExternal {
        /// The channel.
        channel: CommChannel,
        /// `wstr[32]`.
        name: SenderName,
        /// `wstr[6]`.
        guild_tag: GuildTag,
    },
    /// `97 GAME_SMSG_CHAT_MESSAGE_LOCAL`: a player-table slot.
    ChatFinalizePlayer {
        /// `u16` slot.
        player: u16,
        /// The channel.
        channel: CommChannel,
    },
    /// `262` (`Undelivered`): a sent chat the game server did not deliver;
    /// retail re-sends ring slot `ring_index` over the auth link (`CtoA 17`)
    /// when `< UNDELIVERED_RING_SLOTS`, as Eden's flow does (`eden-client`).
    Undelivered {
        /// The sent-message ring index.
        ring_index: u32,
    },

    // --- skills (`typed::skill`) -------------------------------------------
    /// `29`, `91`, `92`, `100`, `101`, `104`, `105`, `207`–`210`,
    /// `217`–`219`, `226`–`232`: the skill bitmaps, the bar, its per-slot
    /// events and the hero-slot commands ([`SkillMessage`]).
    Skill(SkillMessage),

    // --- the party (`typed::party`) ----------------------------------------
    /// `450`, `451`, `459`, `464`–`467`: membership and the ready signal
    /// ([`PartyMessage`]; numbers only).
    Party(PartyMessage),

    // --- buffs (`typed::buff`) ---------------------------------------------
    /// `63`–`68`, `147`, `156`: the buffs on and maintained by agents, their
    /// minion counts and morale ([`BuffMessage`]).
    Buff(BuffMessage),
    /// `138`–`140`, `145`, `146`: exploration bits and others' compass
    /// strokes and pings ([`MapMessage`]).
    Map(MapMessage),
    /// `254`–`261`: the cinematic ([`CinematicMessage`]).
    Cinematic(CinematicMessage),

    // --- the inventory (`typed::item`) -------------------------------------
    /// `313`–`354`: items, inventories, bags and gold ([`ItemMessage`]).
    Item(ItemMessage),

    /// `157`, `158`, `161`, `164`, `165`, `167`, `168`: effects,
    /// projectiles, speech and sounds at agents and points
    /// ([`NotifyMessage`]; no consumer in Eden yet).
    Notify(NotifyMessage),

    /// The messages no Eden consumer reads yet: decoded and traced
    /// ([`MiscMessage`]).
    Misc(MiscMessage),

    /// Any other registered opcode: decoded and not interpreted here.
    Other {
        /// The opcode.
        opcode: u16,
    },
}

/// A mission config option's value (`387`–`389`).
#[derive(Clone, PartialEq, Debug)]
#[non_exhaustive]
pub enum ConfigValue {
    /// `387`: a `0x404` slot read as `f32` (a config float).
    Float(f32),
    /// `388`: a `wstr[256]`.
    String(EncodedText),
    /// `389`.
    Unsigned(u32),
}

/// `421`, raw. The address and the two tokens
/// ([`Redirect::TOKEN_WORDS`]) are kept out of `Debug`.
#[derive(Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct Redirect {
    /// A 24-byte `NetAddress` (`sockaddr_in`-shaped).
    pub address: [u8; NET_ADDRESS_LEN],
    /// The six fields after it, widened: `{u32, u8, u16, u8, u32, u8}`.
    /// `words[0]` and `words[4]` are the next connection's world and player
    /// tokens (Headquarter's `world_id`/`player_id`; assumed: the `AtoC 9` pair
    /// that fills `GameConnectHeader`'s `world_id` and `player_hash`) —
    /// credentials for one connect, never printed.
    pub words: [u32; 6],
}

impl Redirect {
    /// The indices in [`Self::words`] that hold a token.
    pub const TOKEN_WORDS: [usize; 2] = [0, 4];

    /// `sa_family` for IPv4 in the address's first two bytes (little-endian),
    /// as in `AtoC 9`'s `NetAddress` (`eden_account::msg::NetAddress`).
    pub const AF_INET: u16 = 2;

    /// A redirect to `to` carrying the two tokens, the other four fields zero
    /// — what a mock server sends (`crate::game::mock`).
    #[must_use]
    pub fn to_v4(to: std::net::SocketAddrV4, world_token: u32, player_token: u32) -> Self {
        let mut address = [0u8; NET_ADDRESS_LEN];
        for (slot, byte) in address.iter_mut().zip(
            Self::AF_INET
                .to_le_bytes()
                .into_iter()
                .chain(to.port().to_be_bytes())
                .chain(to.ip().octets()),
        ) {
            *slot = byte;
        }
        let [world, player] = Self::TOKEN_WORDS;
        let mut words = [0u32; 6];
        if let Some(w) = words.get_mut(world) {
            *w = world_token;
        }
        if let Some(w) = words.get_mut(player) {
            *w = player_token;
        }
        Self { address, words }
    }

    /// The address as IPv4, or `None` if its family is not
    /// [`Self::AF_INET`]. Assumed: the layout is `AtoC 9`'s `NetAddress` —
    /// `u16` family (LE), `u16` port (big-endian), four address bytes, sixteen
    /// zero — the same 24-byte `blob` on both links.
    #[must_use]
    pub fn socket_v4(&self) -> Option<std::net::SocketAddrV4> {
        let [f0, f1, p0, p1, a, b, c, d, ..] = self.address;
        (u16::from_le_bytes([f0, f1]) == Self::AF_INET).then(|| {
            std::net::SocketAddrV4::new(
                std::net::Ipv4Addr::new(a, b, c, d),
                u16::from_be_bytes([p0, p1]),
            )
        })
    }

    /// The next connection's world token (`words[0]`, assumed; see
    /// [`Self::words`]). A credential — never log it.
    #[must_use]
    pub const fn world_token(&self) -> u32 {
        let [world, _, _, _, _, _] = self.words;
        world
    }

    /// The next connection's player token (`words[4]`, assumed). A credential —
    /// never log it.
    #[must_use]
    pub const fn player_token(&self) -> u32 {
        let [_, _, _, _, player, _] = self.words;
        player
    }
}

impl core::fmt::Debug for Redirect {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let [_, w1, w2, w3, _, w5] = self.words;
        f.debug_struct("Redirect")
            .field("address", &"[redacted]")
            .field(
                "words",
                &format_args!("[[redacted], {w1}, {w2}, {w3}, [redacted], {w5}]"),
            )
            .finish()
    }
}

/// A typed opcode's fields were not the shape [`super::table`] declares.
///
/// Unreachable while the table and this module agree; a `Result` rather than
/// an `expect()` on a library path. Numbers only.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[error("StoC {opcode} does not have the field shape the typed layer expects")]
pub struct TypedError {
    /// The opcode.
    pub opcode: u16,
}

impl GameMessage {
    /// Types one decoded message.
    ///
    /// # Errors
    ///
    /// [`TypedError`] if a typed opcode's fields do not match its table row.
    pub fn from_message(message: &Message<'_>) -> Result<Self, TypedError> {
        use StocOpcode as S;
        let opcode = message.opcode();
        if opcode == crate::game::build::MISSION_FLAGS {
            let mut r = Reader {
                fields: &message.fields,
                opcode,
            };
            let flags = r.u32()?;
            r.finish()?;
            return Ok(Self::MissionFlags { flags });
        }
        let Some(named) = S::from_code(opcode) else {
            return Ok(Self::Other { opcode });
        };
        let mut r = Reader {
            fields: &message.fields,
            opcode,
        };
        if let Some(skill) = SkillMessage::read(named, &mut r)? {
            r.finish()?;
            return Ok(Self::Skill(skill));
        }
        if let Some(party) = PartyMessage::read(named, &mut r)? {
            r.finish()?;
            return Ok(Self::Party(party));
        }
        if let Some(buff) = BuffMessage::read(named, &mut r)? {
            r.finish()?;
            return Ok(Self::Buff(buff));
        }
        if let Some(item) = ItemMessage::read(named, &mut r)? {
            r.finish()?;
            return Ok(Self::Item(item));
        }
        if let Some(map) = MapMessage::read(named, &mut r)? {
            r.finish()?;
            return Ok(Self::Map(map));
        }
        if let Some(cinematic) = CinematicMessage::read(named, &mut r)? {
            r.finish()?;
            return Ok(Self::Cinematic(cinematic));
        }
        if let Some(notify) = NotifyMessage::read(named, &mut r)? {
            r.finish()?;
            return Ok(Self::Notify(notify));
        }
        if let Some(misc) = MiscMessage::read(named, &mut r)? {
            r.finish()?;
            return Ok(Self::Misc(misc));
        }
        if let Some(session) = Self::read_session(named, &mut r)? {
            r.finish()?;
            return Ok(session);
        }
        if let Some(instance) = Self::read_instance(named, &mut r)? {
            r.finish()?;
            return Ok(instance);
        }
        if let Some(agent) = Self::read_agent(named, &mut r)? {
            r.finish()?;
            return Ok(agent);
        }
        if let Some(class) = Self::read_class(named, &mut r)? {
            r.finish()?;
            return Ok(class);
        }
        Self::untyped(named, opcode, &r)
    }

    /// The chat, configuration, ping and redirect messages.
    fn read_session(named: StocOpcode, r: &mut Reader<'_, '_>) -> Result<Option<Self>, TypedError> {
        use StocOpcode as S;
        Ok(Some(match named {
            S::PingRequest => Self::PingRequest,
            S::PingResult => Self::PingResult { value: r.u32()? },
            S::SendText => Self::SystemText(SystemText {
                reason: r.u32()?,
                value: r.u32()?,
                str1: ChatText(r.units()?),
                str2: ChatText(r.units()?),
            }),
            S::CommData => Self::ChatChunk(ChatText(r.units()?)),
            S::CommFinalize => Self::ChatFinalize {
                player: r.u16()?,
                channel: CommChannel(r.u8()?),
            },
            S::CommFinalizeChatAgent => Self::ChatFinalizeAgent {
                agent: r.agent()?,
                channel: CommChannel(r.u8()?),
                name: SenderName(r.units()?),
            },
            S::CommFinalizeChatExternal => Self::ChatFinalizeExternal {
                channel: CommChannel(r.u8()?),
                name: SenderName(r.units()?),
                guild_tag: GuildTag(r.units()?),
            },
            S::CommFinalizeChatPlayer => Self::ChatFinalizePlayer {
                player: r.u16()?,
                channel: CommChannel(r.u8()?),
            },
            S::Undelivered => Self::Undelivered {
                ring_index: r.u32()?,
            },
            S::Disconnect => Self::Disconnect { code: r.u16()? },
            S::Redirect => Self::Redirect(Redirect {
                address: r.blob::<NET_ADDRESS_LEN>()?,
                words: [r.u32()?, r.u32()?, r.u32()?, r.u32()?, r.u32()?, r.u32()?],
            }),
            S::ChapterMask => Self::ChapterMask([r.u8()?, r.u8()?, r.u8()?, r.u8()?]),
            S::ConfigEnd => Self::ConfigEnd,
            S::ConfigFloat => Self::Config {
                key: EncodedText(r.units()?),
                value: ConfigValue::Float(f32::from_bits(r.u32()?)),
            },
            S::ConfigString => Self::Config {
                key: EncodedText(r.units()?),
                value: ConfigValue::String(EncodedText(r.units()?)),
            },
            S::ConfigUnsigned => Self::Config {
                key: EncodedText(r.units()?),
                value: ConfigValue::Unsigned(r.u32()?),
            },
            _ => return Ok(None),
        }))
    }

    /// The instance's reporter, map data, load and clock messages.
    fn read_instance(
        named: StocOpcode,
        r: &mut Reader<'_, '_>,
    ) -> Result<Option<Self>, TypedError> {
        use StocOpcode as S;
        Ok(Some(match named {
            S::Reporter => Self::Reporter {
                agent: r.agent()?,
                flags: r.u32()?,
            },
            S::MapData => {
                let agent = r.agent()?;
                let map_id = r.u16()?;
                let b0 = r.u8()?;
                let word_10 = r.u32()?;
                let bytes = [b0, r.u8()?, r.u8()?];
                let tail = if r.fields.is_empty() {
                    None
                } else {
                    Some(r.u8()?)
                };
                Self::MapData {
                    agent,
                    map_id,
                    bytes,
                    word_10,
                    tail,
                }
            }
            S::StartLocation => Self::StartLocation { value: r.u32()? },
            S::MusicCue => Self::MusicCue { cue: r.u32()? },
            S::LoadMap => {
                let load = MapLoad::from_fields(r.fields).ok_or(r.shape())?;
                // `from_fields` matches the whole list, so nothing is left.
                r.fields = &[];
                Self::LoadMap(load)
            }
            S::Reconnect => {
                let agent = r.agent()?;
                let map_id = r.u16()?;
                let b0 = r.u8()?;
                let word_10 = r.u32()?;
                let bytes = [b0, r.u8()?, r.u8()?];
                let head = [r.next()?, r.next()?, r.next()?, r.next()?, r.next()?];
                let name = PlayerName(r.units()?);
                let [f0, f1, f2, f3, f4] = head;
                let load =
                    MapLoad::from_fields(&[f0, f1, f2, f3, f4, r.next()?]).ok_or(r.shape())?;
                Self::Reconnect {
                    agent,
                    map_id,
                    bytes,
                    word_10,
                    load,
                    name,
                }
            }
            S::EnterWorld => Self::EnterWorld,
            S::TeamToken => Self::TeamToken { token: r.u32()? },
            S::MissionUnlock => Self::MissionUnlock {
                map_id: r.u16()?,
                flag: r.u8()?,
            },
            S::Connect => Self::InstanceClock { age_ms: r.u32()? },
            S::Advance => Self::ClockAdvance { delta_ms: r.u32()? },
            _ => return Ok(None),
        }))
    }

    /// The per-agent create, destroy and movement messages.
    fn read_agent(named: StocOpcode, r: &mut Reader<'_, '_>) -> Result<Option<Self>, TypedError> {
        use StocOpcode as S;
        Ok(Some(match named {
            S::Create => Self::AgentCreate(r.agent_create()?),
            S::Destroy => Self::AgentDestroy { agent: r.agent()? },
            S::BlankAgent => Self::AgentBlank { agent: r.agent()? },
            S::UpdateTeamToken => Self::AgentTeamToken {
                agent: r.agent()?,
                token: r.u32()?,
            },
            S::SyncCheck => Self::AgentSyncCheck {
                agent: r.agent()?,
                value: r.u32()?,
            },
            S::UpdateClass => Self::AgentClass {
                agent: r.agent()?,
                class: r.u32()?,
            },
            S::UpdateFlags => Self::AgentFlags {
                agent: r.agent()?,
                flags: r.u8()?,
            },
            S::UpdatePoint => Self::AgentPoint {
                agent: r.agent()?,
                point: r.coord()?,
                plane: r.u16()?,
            },
            S::UpdateMovePath => Self::AgentMovePath {
                agent: r.agent()?,
                destination: r.coord()?,
                plane: r.u16()?,
                current_plane: r.u16()?,
            },
            S::UpdateMoveTarget => Self::AgentMoveTarget {
                agent: r.agent()?,
                target: r.coord()?,
                plane: r.u16()?,
                current_plane: r.u16()?,
                move_target: r.u32()?,
            },
            S::UpdateMoveAbort => Self::AgentMoveAbort { agent: r.agent()? },
            S::UpdateMaxSpeed => Self::AgentMaxSpeed {
                agent: r.agent()?,
                max_speed: r.f32()?,
            },
            S::UpdateMoveType => Self::AgentMoveType {
                agent: r.agent()?,
                move_speed: r.f32()?,
                facing: r.u8()?,
            },
            S::UpdateDirection => Self::AgentDirection {
                agent: r.agent()?,
                direction: r.coord()?,
                facing: r.u8()?,
            },
            S::UpdateRotation => Self::AgentRotation {
                agent: r.agent()?,
                angle: f32::from_bits(r.u32()?),
                rate: f32::from_bits(r.u32()?),
            },
            S::UpdateRotateAbort => Self::AgentRotateAbort { agent: r.agent()? },
            _ => return Ok(None),
        }))
    }

    /// The class, equipment, name and profession messages.
    fn read_class(named: StocOpcode, r: &mut Reader<'_, '_>) -> Result<Option<Self>, TypedError> {
        use StocOpcode as S;
        Ok(Some(match named {
            S::ClassMonster => Self::MonsterClass(MonsterClass {
                npc_id: r.u32()?,
                words: [r.u32()?, r.u32()?, r.u32()?, r.u32()?, r.u32()?],
                bytes: [r.u8()?, r.u8()?],
                name: EncodedText(r.units()?),
            }),
            S::ClassMonsterComposite => {
                let npc_id = r.u32()?;
                let (len, file_ids) = r.dwords::<COMPOSITE_PIECES>()?;
                Self::MonsterComposite(MonsterComposite {
                    npc_id,
                    len,
                    file_ids,
                })
            }
            S::ClassPlayer => Self::PlayerClass(PlayerClass {
                player: r.u32()?,
                agent: r.agent()?,
                appearance: r.u32()?,
                byte_10: r.u8()?,
                words_14: [r.u32()?, r.u32()?],
                name: PlayerName(r.units()?),
            }),
            S::ClassPlayerBlank => Self::PlayerBlank {
                player_number: r.u32()?,
            },
            S::EquipInitMonster => Self::EquipInitMonster {
                agent: r.agent()?,
                words: [r.u32()?, r.u32()?],
            },
            S::EquipInitPlayer => {
                let agent = r.agent()?;
                let mut slots = [0u32; EQUIP_PLAYER_SLOTS];
                for slot in &mut slots {
                    *slot = r.u32()?;
                }
                Self::EquipInitPlayer { agent, slots }
            }
            S::EquipUpdate => Self::EquipUpdate {
                agent: r.agent()?,
                words: [r.u32()?, r.u32()?],
            },
            S::MonsterUniqueAdj => Self::MonsterScale {
                agent: r.agent()?,
                scale: r.u32()?,
            },
            S::MonsterUniqueName => Self::MonsterName {
                agent: r.agent()?,
                name: EncodedText(r.units()?),
            },
            S::Class => Self::GadgetClass {
                class: r.u32()?,
                words: [r.u32()?, r.u32()?],
                byte: r.u8()?,
                name: EncodedText(r.units()?),
            },
            S::SetName => Self::GadgetName {
                agent: r.agent()?,
                name: EncodedText(r.units()?),
            },
            S::NotifyProfessions => Self::Professions {
                agent: r.agent()?,
                primary: r.u8()?,
                secondary: r.u8()?,
            },
            S::Professions => Self::CharProfessions {
                agent: r.agent()?,
                primary: r.u8()?,
                secondary: r.u8()?,
                flags: r.u8()?,
            },
            S::ReloadPlayerComposite => Self::ReloadPlayerComposite { agent: r.agent()? },
            _ => return Ok(None),
        }))
    }

    /// The opcodes no read above took: a family's (unreachable while the
    /// table and the reads agree), or one named for the session, creation
    /// or the mock. Exhaustive, so a new opcode has to be placed.
    #[allow(clippy::too_many_lines)] // one arm per typed opcode, flat on purpose
    fn untyped(named: StocOpcode, opcode: u16, r: &Reader<'_, '_>) -> Result<Self, TypedError> {
        use StocOpcode as S;
        match named {
            // `Self::read_session`, `read_instance`, `read_agent` and `read_class` took these.
            S::PingRequest
            | S::PingResult
            | S::SendText
            | S::CommData
            | S::CommFinalize
            | S::CommFinalizeChatAgent
            | S::CommFinalizeChatExternal
            | S::CommFinalizeChatPlayer
            | S::Undelivered
            | S::Disconnect
            | S::Redirect
            | S::ChapterMask
            | S::ConfigEnd
            | S::ConfigFloat
            | S::ConfigString
            | S::ConfigUnsigned
            | S::Reporter
            | S::MapData
            | S::StartLocation
            | S::MusicCue
            | S::LoadMap
            | S::Reconnect
            | S::EnterWorld
            | S::TeamToken
            | S::MissionUnlock
            | S::Connect
            | S::Advance
            | S::Create
            | S::Destroy
            | S::BlankAgent
            | S::UpdateTeamToken
            | S::SyncCheck
            | S::UpdateClass
            | S::UpdateFlags
            | S::UpdatePoint
            | S::UpdateMovePath
            | S::UpdateMoveTarget
            | S::UpdateMoveAbort
            | S::UpdateMaxSpeed
            | S::UpdateMoveType
            | S::UpdateDirection
            | S::UpdateRotation
            | S::UpdateRotateAbort
            | S::ClassMonster
            | S::ClassMonsterComposite
            | S::ClassPlayer
            | S::ClassPlayerBlank
            | S::EquipInitMonster
            | S::EquipInitPlayer
            | S::EquipUpdate
            | S::MonsterUniqueAdj
            | S::MonsterUniqueName
            | S::Class
            | S::SetName
            | S::NotifyProfessions
            | S::Professions
            | S::ReloadPlayerComposite
            // Typed by `SkillMessage::read` above.
            | S::UnlockedSkillInit
            | S::SkillAdrenalineBoost
            | S::SkillAdrenalineClear
            | S::SkillAdrenalineSet
            | S::SkillAdrenalineSpend
            | S::SkillHotKey
            | S::SkillHotKeys
            | S::SkillInventory
            | S::SkillInventoryAdd
            | S::SkillInventoryCount
            | S::SkillInventoryRemove
            | S::SkillInventorySetSeal
            | S::SkillList
            | S::SkillListFinalize
            | S::SkillOrderCancel
            | S::SkillOrderComplete
            | S::SkillOrderIssue
            | S::SkillRecharge
            | S::SkillRechargeComplete
            | S::SkillRechargePerm
            | S::SkillRechargeSet
            | S::ClientFlags
            | S::ComboState
            | S::CommandHotKeyDisableAi
            | S::CommandHotKeyDisableAiBits
            | S::CommandSkillPrioritize
            | S::CommandSkillUnprioritize
            // `PartyMessage::read` took these.
            | S::HeroAdd
            | S::HeroRemove
            | S::MemberAdd
            | S::MemberRemove
            | S::MemberSignal
            | S::MembershipBegin
            | S::MembershipEnd
            | S::HardMode
            | S::HenchmanAdd
            | S::HenchmanRemove
            | S::HenchmanRemoveAll
            | S::InvitationSent
            | S::InvitationReceived
            | S::InvitationCancelSent
            | S::InvitationCancelReceived
            | S::InvitationDeclineSent
            | S::InvitationDeclineReceived
            | S::Leadership
            // `BuffMessage::read` took these.
            | S::BuffSourceAdd
            | S::BuffSourceRemove
            | S::BuffTargetAdd
            | S::BuffTargetAddTimed
            | S::BuffTargetExtendTimed
            | S::BuffTargetRemove
            | S::MinionCount
            | S::MoralePercent
            // `ItemMessage::read` took these.
            | S::Assign
            | S::Count
            | S::InventoryAdd
            | S::InventoryAddBag
            | S::InventoryAddGold
            | S::InventoryAddGoldAccount
            | S::InventoryCreate
            | S::InventoryDestroy
            | S::InventoryGrowBag
            | S::InventoryMove
            | S::InventoryRemove
            | S::InventoryRemoveBag
            | S::InventoryRemoveGold
            | S::InventoryRemoveGoldAccount
            | S::InventorySwap
            | S::ReportDetailLow
            | S::ReportDetailLowReset
            | S::ReportDetailHigh
            | S::ReportDetailAll
            | S::ReportDetailAllReset
            | S::SalvageBegin
            | S::SalvageCancel
            | S::SalvageEnd
            | S::SalvageMaterial
            | S::InteractUi
            | S::Request
            | S::Ack
            | S::Status
            | S::FinalizeReview
            | S::ItemReview
            | S::PartnerAccepted
            | S::PartnerConfirmed
            | S::PartnerRevokedConfirm
            | S::PartnerRevokedSubmit
            | S::Execute
            | S::StatVisUpdate
            | S::StatInit
            | S::StatUpdate
            | S::QuestBlurb
            | S::QuestBlurbsClear
            | S::QuestGoalAdd
            | S::QuestGoalComplete
            | S::QuestGoalUpdate
            | S::ClockClear
            | S::ClockRefresh
            | S::ClockStart
            | S::ClockStop
            | S::ClockUpdateText
            | S::ProgressBarCreate
            | S::ProgressBarDestroy
            | S::ProgressBarUpdate
            | S::ProgressBarUpdateText
            | S::ScoreBoxCreate
            | S::ScoreBoxDestroy
            | S::ScoreBoxClockStart
            | S::ScoreBoxClockStop
            | S::EnterCountdown
            | S::RedirectState
            | S::SelectWarning
            | S::MissionComplete
            | S::MissionReward
            | S::MissionRewardMedalFinalize
            | S::MissionRewardMedalList
            | S::EnvironmentFade
            | S::Event
            | S::ErrorRedirect
            | S::FeatEntry
            | S::FeatFinalize
            | S::LaunchError
            | S::ChallengeAdd
            | S::ChallengeComplete
            | S::ChallengeDesc
            | S::ChallengeEarned
            | S::ChallengeListData
            | S::ChallengePoint
            | S::ChallengeRemove
            | S::ChallengeSelect
            | S::ChallengeStatus
            | S::TitleTier
            | S::TitleTierSelected
            | S::TitleUpdateFast
            | S::TitleUpdateFull
            | S::Error
            | S::HardModeIsAllowed
            | S::InventoryEquipSet
            | S::InventoryEquipSetActivate
            | S::NotifyDword
            | S::NotifyDwordSrc
            | S::NotifyFloat
            | S::NotifyFloatSrc
            | S::StatusInit
            | S::StatusUpdate
            | S::HeroActivate
            | S::HeroDeactivate
            | S::HeroDataAdd
            | S::HeroDataAddMercenary
            | S::HeroDisable
            | S::HeroEnable
            | S::CommandAiMode
            | S::CommandAiPriorityTarget
            | S::InteractButton
            | S::InteractData
            | S::InteractFinalize
            | S::InteractPlaceSkill
            | S::InfoButton
            | S::InfoData
            | S::InfoFinalize
            // `NotifyMessage::read` took these.
            | S::NotifyCapEnergy
            | S::NotifyDialogue
            | S::NotifyEffectPoint
            | S::NotifyLaunchPoint
            | S::NotifyMonolog
            | S::NotifyProjectileLand
            | S::NotifySoundPoint
            | S::MapInit
            | S::MapInitStart
            | S::MapUpdate
            | S::MinimapDraw
            | S::MinimapPing
            | S::MissionBitsInit
            | S::MarkerAdd
            | S::MarkerRemove
            | S::MarkerSetIconColor
            | S::MarkerSetIconFile
            | S::CommandMoveToPoint
            | S::CommandMoveToPointParty
            | S::VanquishBitsInit
            | S::ChallengeCompletedBits
            | S::CaptureFinalize
            | S::PropAnimation
            | S::PropState
            | S::AssistRequest
            | S::Abort
            | S::AbortStatus
            | S::ActivateChain
            | S::AlreadyPlaying
            | S::LabelCharacter
            | S::Play
            | S::Script
            | S::Terminate
            // `PartyMessage::read` and `MiscMessage::read`.
            | S::MemberConnectSoft
            | S::MemberDisconnectSoft
            | S::MemberEnterWorld
            | S::MemberLeaveWorld
            | S::PartyError
            | S::GlobalStateFlags
            | S::PartyNotifyDialog
            | S::PartiesComplete
            | S::RedirectCancelError
            | S::RedirectList
            | S::RedirectOffer
            | S::InventoryClean
            | S::InventoryCompact
            | S::InventoryEquipBag
            | S::InventoryMoveBag
            | S::InventorySetBundleItem
            | S::InventoryUnequipBag
            | S::ErrorResponse
            | S::GameCmdDisconnect
            | S::UnlockedSkill
            | S::ChallengeMissionReward
            | S::StatGothPointsAvailMax
            | S::StatNomadPointsAvailMax
            | S::StatRewardPointsAvailMax
            | S::StatImperialPointsAvailMax
            | S::VanquishMission
            | S::VanquishStatus
            | S::ClassInvisible
            | S::ConfirmQuery
            | S::LaunchBegin
            | S::PropColor
            | S::PropTeam
            | S::SetColor
            | S::SetTeam
            | S::State
            | S::ConsecutiveWins
            | S::Credits
            | S::Metrics
            | S::NotifyDialog
            | S::ObserveGameListEntry
            | S::ObserveGameListFinalize
            | S::PrefetchBatch
            | S::SpecialEvent
            | S::BookEnterMission
            | S::BookOpen
            | S::BookPage
            | S::Customize
            | S::DownloadIcon
            | S::Formula
            | S::LearnSkill
            | S::MarketData
            | S::MarketDataRemove
            | S::MarketItem
            | S::MarketFinalize
            | S::Pickup
            | S::Profession
            | S::PvmItemReady
            | S::PvpEquipSpec
            | S::PvpItemReady
            | S::SalvageRemove
            | S::TriggerAgent
            | S::Capture
            | S::DataReady
            | S::ClassObserver
            // `MiscMessage::read`.
            | S::PartyAssign
            | S::BattleListAdd
            | S::BattleListClear
            | S::BattleListEntry
            | S::BattleListFinalize
            | S::BattleListRemove
            | S::BattleRegisterError
            | S::BattleRegistered
            | S::BattleUnregistered
            | S::ReservationUpdate
            | S::SearchInvitationAdd
            | S::SearchInvitationRemove
            | S::SearchPartyAdd
            | S::SearchPartyClient
            | S::SearchPartyRemove
            | S::SearchPartyUpdateCount
            | S::SearchPartyUpdateMode
            | S::SelectError
            | S::SelectMessage
            | S::PartyWarning
            | S::AccessRights
            | S::AutoTournCatalogBatchBegin
            | S::AutoTournCatalogBatchEnd
            | S::AutoTournCatalogEntryAdd
            | S::AutoTournCatalogEntryRemove
            | S::AutoTournCatalogEntryReset
            | S::AutoTournCatalogEntryUpdate
            | S::AutoTournParticipateStart
            | S::AutoTournParticipateStop
            | S::AutoTournParticipateUpdate
            | S::AutoTournPartyAdd
            | S::AutoTournPartyFinalize
            | S::BannerFinalize
            | S::BlurbFinalize
            | S::TeamPartyAccount
            | S::TeamPartyBase
            | S::TeamPartyGuild
            | S::TextData
            | S::UpdateInstance
            | S::UpdateSummary
            | S::Feature
            | S::LockedHero
            | S::LockedItem
            | S::LockedSkill
            | S::PromotionEnd
            | S::PromotionInit
            | S::AccountPromotionUpdate
            | S::PromotionWarning
            | S::UnlockedHero
            | S::UnlockedHeroInit
            | S::UnlockedItem
            | S::UnlockedItemInit
            | S::UnlockedItemInitFinalize
            | S::UpgradeAdd
            | S::UpgradeBegin
            | S::UpgradeCancel
            | S::UpgradeEnd
            | S::UpgradeRemove
            | S::AcctNameData
            | S::AcctNameDataUpdateName
            | S::AcctNameDataUpdateStats
            | S::Announcement
            | S::AttackInterval
            | S::AttribAck
            | S::AttribInit
            | S::AttribPointsAvail
            | S::AttribPointsTotal
            | S::Attribs
            | S::AttribUpdate
            | S::BadgeUpdate
            | S::Banner
            | S::CameraShake
            | S::CameraShakeAgent
            | S::CameraShakePoint
            | S::CapeVisUpdate
            | S::DownloadFile
            | S::DrinkingIntoxication
            | S::DungeonReward
            | S::HenchmanAgent
            | S::HeroList
            | S::HeroModelUpdate
            | S::Hint
            | S::HintCancel
            | S::HomeChapter
            | S::InventoryId
            | S::ItemList
            | S::ItemListFinalize
            | S::ItemValueListFinalize
            | S::MannequinCreate
            | S::MannequinReset
            | S::MannequinSetPosition
            | S::NotifySoundVocal
            | S::NotifyTeamDisplay
            | S::ObserverInitialize
            | S::ObserverViewpointAgent
            | S::ObserverViewpointMarker
            | S::OverrideClass
            | S::OverrideName
            | S::PartyInfo
            | S::PlayerParty
            | S::PetAdd
            | S::PetRemove
            | S::PetRename
            | S::Prefs
            | S::ProfessionSecondaryBits
            | S::PromotionUpdate
            | S::ScoreData
            | S::ScoreSummary
            | S::ScoreTeamInit
            | S::ScoreTeamUpdate
            | S::ServiceBasic
            | S::ServiceBegin
            | S::ServiceCollect
            | S::ServiceError
            | S::ServiceFee
            | S::ServiceGuildAddService
            | S::ServiceGuildAdjustFaction
            | S::ServiceInventory
            | S::ServiceLearnSkill
            | S::ServiceSuccess
            | S::ServiceTrade
            | S::ServiceUnlockUpdate
            | S::SkillAllAvailableBits
            | S::SkillCaptureBegin
            | S::SkillCaptureCancel
            | S::SkillCaptureComplete
            | S::SkillCaptureSkillList
            | S::SkillCaptureBossList
            | S::TradeQuote
            | S::UnreportAgent
            | S::ValueList
            | S::VoteBegin
            | S::AllianceMemberAdd
            | S::AllianceMemberRemove
            | S::GuildAssign
            | S::GuildAssignNone
            | S::ClientRankUpdate
            | S::EntryPoints
            | S::EventAdd
            | S::GuildDataAlly
            | S::GuildDataFull
            | S::GuildFaction
            | S::InviteAdd
            | S::InviteRemove
            | S::GuildLadderRank
            | S::GuildLevel
            | S::GuildMemberAdd
            | S::GuildMemberRemove
            | S::MemberUpdateCharName
            | S::MemberUpdateFinalize
            | S::MemberUpdateLastActivity
            | S::MemberUpdateLastLogged
            | S::MemberUpdateRank
            | S::GuildMission
            | S::Motd
            | S::GuildRating
            | S::GuildReset
            | S::Response
            | S::Sequence
            | S::GuildUpdate => Err(r.shape()),
            // Named for the session, creation or the map join, not typed here.
            S::Character
            | S::CreationComplete
            | S::CreationDataBegin
            | S::CreationDataEnd
            | S::CreationError
            | S::ManifestChunk
            | S::ManifestComplete
            | S::ManifestPhase => Ok(Self::Other { opcode }),
        }
    }

    /// The agent a per-agent message is about, if it is one.
    #[must_use]
    pub const fn agent(&self) -> Option<AgentId> {
        match self {
            Self::AgentCreate(AgentCreate { agent, .. })
            | Self::PlayerClass(PlayerClass { agent, .. })
            | Self::AgentDestroy { agent }
            | Self::AgentBlank { agent }
            | Self::AgentTeamToken { agent, .. }
            | Self::AgentFlags { agent, .. }
            | Self::AgentSyncCheck { agent, .. }
            | Self::AgentClass { agent, .. }
            | Self::AgentPoint { agent, .. }
            | Self::AgentMovePath { agent, .. }
            | Self::AgentMoveTarget { agent, .. }
            | Self::AgentMoveAbort { agent }
            | Self::AgentMaxSpeed { agent, .. }
            | Self::AgentMoveType { agent, .. }
            | Self::AgentDirection { agent, .. }
            | Self::AgentRotation { agent, .. }
            | Self::AgentRotateAbort { agent }
            | Self::EquipInitMonster { agent, .. }
            | Self::EquipInitPlayer { agent, .. }
            | Self::EquipUpdate { agent, .. }
            | Self::MonsterScale { agent, .. }
            | Self::MonsterName { agent, .. }
            | Self::GadgetName { agent, .. }
            | Self::Professions { agent, .. }
            | Self::CharProfessions { agent, .. }
            | Self::ReloadPlayerComposite { agent } => Some(*agent),
            _ => None,
        }
    }
}

/// A cursor over a message's decoded fields.
struct Reader<'m, 'a> {
    fields: &'m [Field<'a>],
    opcode: u16,
}

impl<'a> Reader<'_, 'a> {
    const fn shape(&self) -> TypedError {
        TypedError {
            opcode: self.opcode,
        }
    }

    fn next(&mut self) -> Result<Field<'a>, TypedError> {
        let (first, rest) = self.fields.split_first().ok_or(self.shape())?;
        self.fields = rest;
        Ok(*first)
    }

    /// A 4-byte integer or a type-0 dword.
    fn u32(&mut self) -> Result<u32, TypedError> {
        match self.next()? {
            Field::Int(v) | Field::Dword(v) => Ok(v),
            _ => Err(self.shape()),
        }
    }

    fn u16(&mut self) -> Result<u16, TypedError> {
        let shape = self.shape();
        u16::try_from(self.u32()?).map_err(|_| shape)
    }

    fn u8(&mut self) -> Result<u8, TypedError> {
        let shape = self.shape();
        u8::try_from(self.u32()?).map_err(|_| shape)
    }

    fn agent(&mut self) -> Result<AgentId, TypedError> {
        self.u32().map(AgentId)
    }

    fn slot(&mut self, width: usize) -> Result<&'a [u8], TypedError> {
        match self.next()? {
            Field::Vector(bytes) if bytes.len() == width => Ok(bytes),
            _ => Err(self.shape()),
        }
    }

    /// A one-component vector read as `f32`.
    fn f32(&mut self) -> Result<f32, TypedError> {
        let bytes = self.slot(4)?;
        Ok(f32_at(bytes, 0))
    }

    /// A two-component vector read as a coordinate pair.
    fn coord(&mut self) -> Result<Coord, TypedError> {
        let bytes = self.slot(8)?;
        Ok(Coord {
            x: f32_at(bytes, 0),
            y: f32_at(bytes, 4),
        })
    }

    fn blob<const N: usize>(&mut self) -> Result<[u8; N], TypedError> {
        match self.next()? {
            Field::Blob(bytes) => <[u8; N]>::try_from(bytes).map_err(|_| self.shape()),
            _ => Err(self.shape()),
        }
    }

    /// A `wstr` as UTF-16 units.
    fn units(&mut self) -> Result<Vec<u16>, TypedError> {
        let field = self.next()?;
        field
            .text()
            .map(Iterator::collect::<Vec<u16>>)
            .ok_or(self.shape())
    }

    /// A `wstr` bounded by its descriptor below `N` units, as a fixed array
    /// and its length (a `Copy` payload).
    fn units_fixed<const N: usize>(&mut self) -> Result<([u16; N], u8), TypedError> {
        let shape = self.shape();
        let mut out = [0u16; N];
        let mut len = 0usize;
        for unit in self.units()? {
            *out.get_mut(len).ok_or(shape)? = unit;
            len = len.saturating_add(1);
        }
        Ok((out, u8::try_from(len).map_err(|_| shape)?))
    }

    /// A repeat group's count (type `0xc`); the group's fields follow,
    /// flattened, `count` times.
    fn repeat(&mut self) -> Result<u8, TypedError> {
        match self.next()? {
            Field::RepeatCount(n) => Ok(n),
            _ => Err(self.shape()),
        }
    }

    /// An `arr32(N)`: the live count and the elements, zero-padded.
    fn dwords<const N: usize>(&mut self) -> Result<(u8, [u32; N]), TypedError> {
        match self.next()? {
            Field::Array {
                elements,
                element_bytes: 4,
                ..
            } if elements.len() <= N.saturating_mul(size_of::<u32>()) => {
                let mut out = [0u32; N];
                for (slot, chunk) in out.iter_mut().zip(elements.as_chunks::<4>().0.iter()) {
                    *slot = u32::from_le_bytes(*chunk);
                }
                let count = elements.len().checked_div(4).unwrap_or(0);
                let len = u8::try_from(count).map_err(|_| self.shape())?;
                Ok((len, out))
            }
            _ => Err(self.shape()),
        }
    }

    fn agent_create(&mut self) -> Result<AgentCreate, TypedError> {
        Ok(AgentCreate {
            agent: self.agent()?,
            model: self.u32()?,
            agent_type: self.u8()?,
            flags: self.u8()?,
            position: self.coord()?,
            plane: self.u16()?,
            direction: self.coord()?,
            facing: self.u8()?,
            max_speed: self.f32()?,
            move_speed: self.f32()?,
            radius: f32::from_bits(self.u32()?),
            team_token: self.u32()?,
            team_radius: f32::from_bits(self.u32()?),
            stop_movement: self.u32()?,
            stop_rotation: self.u32()?,
            time: self.u32()?,
            path_around_count: self.u32()?,
            velocity: self.coord()?,
            target: self.coord()?,
            target_plane: self.u16()?,
            move_target: self.u32()?,
            segment: self.coord()?,
            segment_plane: self.u16()?,
        })
    }

    /// Every field must have been consumed: a leftover means the table grew a
    /// field this module does not know about.
    const fn finish(&self) -> Result<(), TypedError> {
        if self.fields.is_empty() {
            Ok(())
        } else {
            Err(self.shape())
        }
    }
}

/// Little-endian `f32` at `at`, from a slice whose length the caller checked.
fn f32_at(bytes: &[u8], at: usize) -> f32 {
    let word = bytes
        .get(at..at.saturating_add(4))
        .and_then(|s| <[u8; 4]>::try_from(s).ok())
        .map_or(0, u32::from_le_bytes);
    f32::from_bits(word)
}

mod buff;
mod chat;
mod cinematic;
mod interact;
mod item;
mod maps;
mod misc;
mod mission;
mod notify;
mod party;
mod quest;
mod skill;
mod title;
mod trade;
mod wire;

pub use buff::BuffMessage;
pub use cinematic::{CinematicMessage, SCRIPT_CHUNK_MAX};
pub use interact::{InteractMessage, InteractSource};
pub use item::{
    HERO_DATA_SKILLS, HERO_MERCENARY_WORDS, HeroData, HeroMercenary, ItemDetailHigh, ItemDetailLow,
    ItemMessage, PLAYER_STATS,
};
pub use maps::{
    CHALLENGE_BIT_WORDS, MAP_INIT_WORDS, MINIMAP_KNOTS, MISSION_BIT_WORDS, MapMessage, MapPointBits,
};
pub use misc::{
    ATTRIB_WORDS, AUTO_TOURN_ENTRY_VALUES, AUTO_TOURN_PARTY_VALUES, AutoTournEntry, BattleEntry,
    CharacterMisc, CharacterSignal, FactionPoints, GuildCape, GuildData, GuildKey, GuildMisc,
    GuildStat, HERO_LIST_MAX, HERO_UNLOCK_WORDS, HeroListEntry, ITEM_UNLOCK_WORDS, MemberUpdate,
    MiscMessage, OBSERVE_TEAM_BYTES, ObserveGameEntry, ObserveTeam, PREFS_BYTES, PvpSpecEntry,
    REDIRECT_LIST_MAX, SERVICE_FEE_WORDS, SearchParty, ShakeAt, TransactionEvent, UPGRADE_WORDS,
    WordList,
};
pub use mission::MissionMessage;
pub use notify::{MapPoint, NotifyMessage};
pub use party::{HENCHMAN_NAME_UNITS, HenchmanName, InvitationEvent, MemberEvent, PartyMessage};
pub use quest::{QuestMarker, QuestMessage};
pub use title::{TitleInv, TitleMessage};
pub use trade::TradeMessage;

pub use chat::{
    ChatText, CommChannel, GuildTag, SYSTEM_SENDER_SLOT, SenderName, SystemText,
    UNDELIVERED_RING_SLOTS,
};
pub use skill::{
    HOT_KEYS, HotKeyBar, SKILL_BITS_WORDS, SKILL_LIST_MAX, SkillBits, SkillId, SkillKey,
    SkillMessage,
};

#[cfg(test)]
mod tests;
