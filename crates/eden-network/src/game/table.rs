//! The registered `StoC` receive table: 482 opcodes, indexed by opcode, with
//! each row's name, `fmtCount` and descriptor list. A test in
//! [`super::descriptor`] checks every descriptor list against its count.
//!
//! Descriptor lists come from two places and every row says which
//! ([`Format::source`]): the client's own ([`FieldSource::Client`]),
//! or taken from Headquarter's `code/client/packets.c`
//! ([`FieldSource::Headquarter`]).
//!
//! Source: the `FieldSource::Headquarter` descriptor lists are
//! transcribed from Headquarter `code/client/packets.c`
//! `GAME_SERVER_FORMATS` (commit 5f21236, MIT, credited in `NOTICE`).
//!
//! Eight rows are qualified by their block (`PartyError` beside `Error`).
//! Seventeen community (GWCA lineage) labels are wrong; their rows carry the
//! wrong label in [`Format::contradicted_name`] so that a reader arriving with
//! a GWCA label finds the row and the correction together.

use super::descriptor::Descriptor;

/// The message group that registers a block of opcodes.
///
/// Twelve groups register the protocol, contiguous and covering 0..=486
/// completely.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[non_exhaustive]
pub enum Block {
    /// Trade — opcodes 0..=9.
    Trade,
    /// Game commands — opcodes 10..=14.
    GameCmd,
    /// Accounts — opcodes 15..=29.
    Account,
    /// Agents — opcodes 30..=47.
    Agent,
    /// Characters — opcodes 48..=253.
    Character,
    /// Cinematics — opcodes 254..=261.
    Cinematic,
    /// Communication — opcodes 262..=262.
    Comm,
    /// Gadgets — opcodes 263..=277.
    Gadget,
    /// Guilds — opcodes 278..=308.
    Guild,
    /// Items — opcodes 309..=365.
    Item,
    /// Missions — opcodes 366..=433.
    Mission,
    /// Parties — opcodes 434..=486.
    Party,
}

/// Where a row's descriptor list came from — the grade of every decode it
/// drives.
///
/// A consumer that must not act on a list from a reference project can
/// ask.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[non_exhaustive]
pub enum FieldSource {
    /// The client's own.
    Client,
    /// A count of 1: no fields.
    CountOnly,
    /// Taken from Headquarter's `packets.c` table dump. Assumed correct.
    /// The raw dword carries shift 0 where the client's may not (the walker
    /// ignores it on those types).
    Headquarter,
    /// Not known. Decoding the opcode is [`super::GameDecodeError::UnknownFormat`].
    Unknown,
}

/// One row of the receive table.
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub struct Format {
    /// The 16-bit wire opcode. Equals this row's index in the table.
    pub opcode: u16,
    name: &'static str,
    contradicted: &'static str,
    block: Block,
    fmt_count: u8,
    source: FieldSource,
    fields: &'static [u32],
}

impl Format {
    /// The message's name.
    ///
    /// Empty for the five unregistered opcodes; use [`Self::is_registered`].
    #[must_use]
    pub const fn name(&self) -> &'static str {
        self.name
    }

    /// The block that registers this opcode.
    #[must_use]
    pub const fn block(&self) -> Block {
        self.block
    }

    /// The descriptor count **including** the leading opcode dword.
    ///
    /// Zero means the opcode is not registered.
    #[must_use]
    pub const fn fmt_count(&self) -> u8 {
        self.fmt_count
    }

    /// Whether any block registers this opcode.
    #[must_use]
    pub const fn is_registered(&self) -> bool {
        self.fmt_count != 0
    }

    /// Whether this row's field list is known well enough to decode.
    ///
    /// True for every [`FieldSource`] but [`FieldSource::Unknown`]; ask
    /// [`Self::source`] for the grade. A `fmtCount == 1` row has no fields at
    /// all and the whole message is its two opcode bytes.
    ///
    /// **[`Block::GameCmd`] (10..=14) never takes that rule**: its five rows
    /// are [`FieldSource::Client`]; only their *names* are
    /// Eden's own.
    ///
    /// A registered opcode that is not decodable cannot be **skipped**
    /// either — there is no length prefix, so it desynchronises the stream
    /// permanently. See [`super::GameDecodeError::UnknownFormat`].
    #[must_use]
    pub const fn is_decodable(&self) -> bool {
        !matches!(self.source, FieldSource::Unknown)
    }

    /// Where this row's descriptor list came from.
    #[must_use]
    pub const fn source(&self) -> FieldSource {
        self.source
    }

    /// The field descriptors, **excluding** `fields[0]` (the opcode), which
    /// is not decoded as a field.
    #[must_use]
    pub const fn fields(&self) -> &'static [u32] {
        self.fields
    }

    /// A row whose name and descriptor list are the client's own: most of
    /// [`RECV_TABLE`], and what one protocol build has beside it ([`super::build`]).
    pub(crate) const fn client(
        opcode: u16,
        name: &'static str,
        block: Block,
        fmt_count: u8,
        fields: &'static [u32],
    ) -> Self {
        Self {
            opcode,
            name,
            contradicted: "",
            block,
            fmt_count,
            source: FieldSource::Client,
            fields,
        }
    }

    /// The `i`th field descriptor, typed.
    #[must_use]
    pub fn descriptor(&self, index: usize) -> Option<Descriptor> {
        self.fields.get(index).copied().map(Descriptor::new)
    }

    /// The community (GWCA lineage) label the client contradicts, or `""`
    /// where there is none.
    ///
    /// Seventeen rows carry one. They are here rather than in a comment
    /// because a reader arriving with a GWCA label needs to *find* the row:
    /// `318 ITEM_MOVED_TO_LOCATION` is an **add** to the inventory, and
    /// implementing it as a move corrupts inventory state on every login.
    #[must_use]
    pub const fn contradicted_name(&self) -> &'static str {
        self.contradicted
    }
}

/// The five numbers in `0..=486` that no block registers.
///
/// 482 registered opcodes with exactly these
/// holes. They are invalid on the wire, as is any opcode past the end of the
/// table.
pub const UNREGISTERED: [u16; 5] = [79, 85, 127, 330, 474];

/// The highest registered opcode.
pub const MAX_OPCODE: u16 = 486;

/// The flat, opcode-indexed receive table.
///
/// Indexed by opcode, so the protocol's "opcode ranges" are index ranges in one
/// table, not ranges in a sorted list.
#[rustfmt::skip]
pub static RECV_TABLE: [Format; 487] = [
    Format::client(0, "Request", Block::Trade, 2, &[0x404]),
    Format::client(1, "Ack", Block::Trade, 2, &[0x104]),
    Format::client(2, "Status", Block::Trade, 3, &[0x104, 0x404]),
    Format::client(3, "FinalizeReview", Block::Trade, 2, &[0x404]),
    Format::client(4, "ItemReview", Block::Trade, 3, &[0x404, 0x104]),
    Format::client(5, "PartnerAccepted", Block::Trade, 2, &[0x404]),
    Format { opcode: 6, name: "PartnerConfirmed", contradicted: "", block: Block::Trade, fmt_count: 1, source: FieldSource::CountOnly, fields: &[] },
    Format { opcode: 7, name: "PartnerRevokedConfirm", contradicted: "", block: Block::Trade, fmt_count: 1, source: FieldSource::CountOnly, fields: &[] },
    Format { opcode: 8, name: "PartnerRevokedSubmit", contradicted: "", block: Block::Trade, fmt_count: 1, source: FieldSource::CountOnly, fields: &[] },
    Format { opcode: 9, name: "Execute", contradicted: "", block: Block::Trade, fmt_count: 1, source: FieldSource::CountOnly, fields: &[] },
    Format::client(10, "ErrorResponse", Block::GameCmd, 3, &[0x404, 0x404]),
    Format::client(11, "GameCmdDisconnect", Block::GameCmd, 2, &[0x404]),
    Format::client(12, "PingRequest", Block::GameCmd, 1, &[]),
    Format::client(13, "PingResult", Block::GameCmd, 2, &[0x404]),
    Format::client(14, "SendText", Block::GameCmd, 5, &[0x404, 0x404, 0x10017, 0x10017]),
    Format::client(15, "Feature", Block::Account, 4, &[0x204, 0x204, 0x204]),
    Format::client(16, "LockedHero", Block::Account, 2, &[0x104]),
    Format::client(17, "LockedItem", Block::Account, 2, &[0x204]),
    Format::client(18, "LockedSkill", Block::Account, 2, &[0x204]),
    Format::client(19, "PromotionEnd", Block::Account, 2, &[0x104]),
    Format::client(20, "PromotionInit", Block::Account, 4, &[0x104, 0x404, 0x404]),
    Format::client(21, "AccountPromotionUpdate", Block::Account, 3, &[0x104, 0x404]),
    Format::client(22, "PromotionWarning", Block::Account, 2, &[0x7a17]),
    Format::client(23, "UnlockedHero", Block::Account, 6, &[0x104, 0x104, 0x404, 0x404, 0x104]),
    Format::client(24, "UnlockedHeroInit", Block::Account, 3, &[0x82b, 0x6]),
    Format::client(25, "UnlockedItem", Block::Account, 5, &[0x204, 0x104, 0x400c, 0x404]),
    Format::client(26, "UnlockedItemInit", Block::Account, 4, &[0x204, 0x400c, 0x404]),
    Format::client(27, "UnlockedItemInitFinalize", Block::Account, 1, &[]),
    Format::client(28, "UnlockedSkill", Block::Account, 3, &[0x204, 0x104]),
    Format::client(29, "UnlockedSkillInit", Block::Account, 3, &[0x802b, 0x6]),
    Format::client(30, "Advance", Block::Agent, 2, &[0x404]),
    Format { opcode: 31, name: "Connect", contradicted: "AGENT_INSTANCE_TIMER", block: Block::Agent, fmt_count: 2, source: FieldSource::Client, fields: &[0x404] },
    Format::client(32, "Create", Block::Agent, 24, &[0x404, 0x404, 0x104, 0x104, 0x12, 0x204, 0x2, 0x104, 0x21, 0x1, 0x404, 0x404, 0x404, 0x404, 0x404, 0x404, 0x404, 0x2, 0x12, 0x204, 0x404, 0x12, 0x204]),
    Format::client(33, "Destroy", Block::Agent, 2, &[0x404]),
    Format { opcode: 34, name: "Reporter", contradicted: "AGENT_SET_PLAYER", block: Block::Agent, fmt_count: 3, source: FieldSource::Client, fields: &[0x404, 0x404] },
    Format::client(35, "SyncCheck", Block::Agent, 3, &[0x404, 0x404]),
    Format::client(36, "UpdateClass", Block::Agent, 3, &[0x404, 0x404]),
    Format::client(37, "UpdateDirection", Block::Agent, 4, &[0x404, 0x2, 0x104]),
    Format::client(38, "UpdateFlags", Block::Agent, 3, &[0x404, 0x104]),
    Format::client(39, "UpdateMaxSpeed", Block::Agent, 3, &[0x404, 0x21]),
    Format::client(40, "UpdateMoveAbort", Block::Agent, 2, &[0x404]),
    Format::client(41, "UpdateMovePath", Block::Agent, 5, &[0x404, 0x12, 0x204, 0x204]),
    Format::client(42, "UpdateMoveTarget", Block::Agent, 6, &[0x404, 0x12, 0x204, 0x204, 0x404]),
    Format { opcode: 43, name: "UpdateMoveType", contradicted: "AGENT_UPDATE_SPEED", block: Block::Agent, fmt_count: 4, source: FieldSource::Client, fields: &[0x404, 0x1, 0x104] },
    Format::client(44, "UpdatePoint", Block::Agent, 4, &[0x404, 0x12, 0x204]),
    Format::client(45, "UpdateRotateAbort", Block::Agent, 2, &[0x404]),
    Format::client(46, "UpdateRotation", Block::Agent, 4, &[0x404, 0x404, 0x404]),
    Format::client(47, "UpdateTeamToken", Block::Agent, 3, &[0x404, 0x404]),
    Format {
        opcode: 48,
        name: "AcctNameData",
        contradicted: "PLAYER_HERO_NAME_AND_INFO",
        block: Block::Character,
        fmt_count: 8,
        source: FieldSource::Client,
        fields: &[0x2017, 0x404, 0x404, 0x404, 0x404, 0x404, 0x404],
    },
    Format::client(49, "AcctNameDataUpdateName", Block::Character, 2, &[0x2017]),
    Format::client(50, "AcctNameDataUpdateStats", Block::Character, 7, &[0x404, 0x404, 0x404, 0x404, 0x404, 0x404]),
    Format::client(51, "Announcement", Block::Character, 2, &[0x4017]),
    Format::client(52, "AssistRequest", Block::Character, 3, &[0x204, 0x10]),
    Format::client(53, "AttackInterval", Block::Character, 4, &[0x10, 0x404, 0x404]),
    Format::client(54, "AttribAck", Block::Character, 3, &[0x10, 0x404]),
    Format::client(55, "AttribInit", Block::Character, 4, &[0x10, 0x104, 0x104]),
    Format::client(56, "AttribPointsAvail", Block::Character, 3, &[0x10, 0x104]),
    Format::client(57, "AttribPointsTotal", Block::Character, 3, &[0x10, 0x104]),
    Format::client(58, "Attribs", Block::Character, 4, &[0x10, 0x302b, 0x6]),
    Format::client(59, "AttribUpdate", Block::Character, 5, &[0x10, 0x104, 0x104, 0x104]),
    Format::client(60, "BadgeUpdate", Block::Character, 4, &[0x204, 0x404, 0x404]),
    Format::client(61, "Banner", Block::Character, 5, &[0x817, 0x8017, 0x104, 0x404]),
    Format { opcode: 62, name: "BlankAgent", contradicted: "AGENT_ALLY_DESTROY", block: Block::Character, fmt_count: 2, source: FieldSource::Client, fields: &[0x10] },
    Format::client(63, "BuffSourceAdd", Block::Character, 6, &[0x10, 0x10, 0x204, 0x404, 0x404]),
    Format::client(64, "BuffSourceRemove", Block::Character, 3, &[0x10, 0x404]),
    Format::client(65, "BuffTargetAdd", Block::Character, 6, &[0x10, 0x10, 0x204, 0x404, 0x404]),
    Format::client(66, "BuffTargetAddTimed", Block::Character, 6, &[0x10, 0x204, 0x404, 0x404, 0x404]),
    Format::client(67, "BuffTargetExtendTimed", Block::Character, 5, &[0x10, 0x404, 0x404, 0x404]),
    Format::client(68, "BuffTargetRemove", Block::Character, 3, &[0x10, 0x404]),
    Format::client(69, "CameraShake", Block::Character, 3, &[0x404, 0x404]),
    Format::client(70, "CameraShakeAgent", Block::Character, 4, &[0x404, 0x404, 0x10]),
    Format::client(71, "CameraShakePoint", Block::Character, 5, &[0x404, 0x404, 0x12, 0x204]),
    Format::client(72, "CapeVisUpdate", Block::Character, 3, &[0x10, 0x104]),
    Format::client(73, "ChallengeAdd", Block::Character, 10, &[0x404, 0x12, 0x204, 0x204, 0x404, 0x817, 0x817, 0x817, 0x204]),
    Format::client(74, "ChallengeComplete", Block::Character, 2, &[0x404]),
    Format::client(75, "ChallengeCompletedBits", Block::Character, 3, &[0x402b, 0x6]),
    Format::client(76, "ChallengeDesc", Block::Character, 4, &[0x404, 0x8017, 0x8017]),
    Format::client(77, "ChallengeEarned", Block::Character, 5, &[0x404, 0x12, 0x204, 0x204]),
    Format::client(78, "ChallengeMissionReward", Block::Character, 4, &[0x404, 0x404, 0x404]),
    hole(79),
 // no block registers 79
    Format::client(80, "ChallengeListData", Block::Character, 7, &[0x404, 0x404, 0x817, 0x817, 0x817, 0x204]),
    Format::client(81, "ChallengePoint", Block::Character, 5, &[0x404, 0x12, 0x204, 0x204]),
    Format::client(82, "ChallengeRemove", Block::Character, 2, &[0x404]),
    Format {
        opcode: 83,
        name: "ChallengeSelect",
        contradicted: "QUEST_ADD_MARKER",
        block: Block::Character,
        fmt_count: 5,
        source: FieldSource::Client,
        fields: &[0x404, 0x12, 0x204, 0x204],
    },
    Format::client(84, "ChallengeStatus", Block::Character, 3, &[0x404, 0x8017]),
    hole(85),
 // no block registers 85
    Format::client(86, "ClassMonster", Block::Character, 10, &[0x404, 0x404, 0x404, 0x404, 0x404, 0x404, 0x104, 0x104, 0x817]),
    Format::client(87, "ClassMonsterComposite", Block::Character, 4, &[0x404, 0x82b, 0x6]),
    Format::client(88, "ClassObserver", Block::Character, 3, &[0x404, 0x2017]),
    Format::client(89, "ClassPlayer", Block::Character, 8, &[0x404, 0x10, 0x404, 0x104, 0x404, 0x404, 0x2017]),
    Format { opcode: 90, name: "ClassPlayerBlank", contradicted: "AGENT_DESTROY_PLAYER", block: Block::Character, fmt_count: 2, source: FieldSource::Client, fields: &[0x404] },
    Format::client(91, "ClientFlags", Block::Character, 2, &[0x404]),
    Format::client(92, "ComboState", Block::Character, 4, &[0x10, 0x10, 0x404]),
    Format::client(93, "CommData", Block::Character, 2, &[0x7a17]),
    Format::client(94, "CommFinalize", Block::Character, 3, &[0x204, 0x104]),
    Format::client(95, "CommFinalizeChatAgent", Block::Character, 4, &[0x10, 0x104, 0x817]),
    Format::client(96, "CommFinalizeChatExternal", Block::Character, 4, &[0x104, 0x2017, 0x617]),
    Format::client(97, "CommFinalizeChatPlayer", Block::Character, 3, &[0x204, 0x104]),
    Format::client(98, "CommandAiMode", Block::Character, 3, &[0x10, 0x404]),
    Format::client(99, "CommandAiPriorityTarget", Block::Character, 3, &[0x10, 0x10]),
    Format::client(100, "CommandHotKeyDisableAi", Block::Character, 4, &[0x10, 0x104, 0x104]),
    Format::client(101, "CommandHotKeyDisableAiBits", Block::Character, 3, &[0x10, 0x104]),
    Format::client(102, "CommandMoveToPoint", Block::Character, 4, &[0x10, 0x12, 0x204]),
    Format::client(103, "CommandMoveToPointParty", Block::Character, 3, &[0x12, 0x204]),
    Format::client(104, "CommandSkillPrioritize", Block::Character, 4, &[0x10, 0x204, 0x404]),
    Format::client(105, "CommandSkillUnprioritize", Block::Character, 2, &[0x10]),
    Format::client(106, "DownloadFile", Block::Character, 2, &[0x404]),
    Format { opcode: 107, name: "DrinkingIntoxication", contradicted: "POST_PROCESS", block: Block::Character, fmt_count: 3, source: FieldSource::Client, fields: &[0x104, 0x404] },
    Format::client(108, "DungeonReward", Block::Character, 4, &[0x404, 0x404, 0x404]),
    Format::client(109, "EquipInitMonster", Block::Character, 4, &[0x10, 0x404, 0x404]),
    Format::client(110, "EquipInitPlayer", Block::Character, 11, &[0x10, 0x404, 0x404, 0x404, 0x404, 0x404, 0x404, 0x404, 0x404, 0x404]),
    Format::client(111, "EquipUpdate", Block::Character, 4, &[0x10, 0x404, 0x404]),
    Format::client(112, "HardModeIsAllowed", Block::Character, 2, &[0x104]),
    Format::client(113, "HenchmanAgent", Block::Character, 2, &[0x10]),
    Format::client(114, "HeroActivate", Block::Character, 5, &[0x204, 0x10, 0x404, 0x404]),
    Format::client(115, "HeroDataAdd", Block::Character, 11, &[0x204, 0x104, 0x104, 0x104, 0x404, 0x404, 0x82b, 0x6, 0x104, 0x104]),
    Format::client(116, "HeroDataAddMercenary", Block::Character, 21, &[0x204, 0x104, 0x104, 0x104, 0x404, 0x404, 0x104, 0x104, 0x404, 0x404, 0x404, 0x404, 0x404, 0x404, 0x404, 0x404, 0x404, 0x404, 0x404, 0x2017]),
    Format::client(117, "HeroDeactivate", Block::Character, 2, &[0x10]),
    Format::client(118, "HeroDisable", Block::Character, 2, &[0x204]),
    Format::client(119, "HeroEnable", Block::Character, 2, &[0x204]),
    Format::client(120, "HeroList", Block::Character, 8, &[0x104, 0x200c, 0x204, 0x104, 0x404, 0x404, 0x104]),
    Format::client(121, "HeroModelUpdate", Block::Character, 3, &[0x204, 0x404]),
    Format::client(122, "Hint", Block::Character, 10, &[0x404, 0x817, 0x817, 0x817, 0x404, 0x404, 0x404, 0x404, 0x404]),
    Format::client(123, "HintCancel", Block::Character, 2, &[0x404]),
    Format::client(124, "HomeChapter", Block::Character, 2, &[0x404]),
    Format::client(125, "InventoryId", Block::Character, 2, &[0x404]),
    Format::client(126, "InteractButton", Block::Character, 5, &[0x104, 0x8017, 0x404, 0x404]),
    hole(127),
 // no block registers 127
    Format::client(128, "InteractData", Block::Character, 2, &[0x7a17]),
    Format { opcode: 129, name: "InteractFinalize", contradicted: "DIALOG_SENDER", block: Block::Character, fmt_count: 2, source: FieldSource::Client, fields: &[0x10] },
    Format::client(130, "InteractPlaceSkill", Block::Character, 3, &[0x10, 0x204]),
    Format::client(131, "InteractUi", Block::Character, 4, &[0x10, 0x104, 0x404]),
    Format::client(132, "ItemList", Block::Character, 3, &[0x102b, 0x6]),
    Format::client(133, "ItemListFinalize", Block::Character, 2, &[0x104]),
    Format::client(134, "ItemValueListFinalize", Block::Character, 2, &[0x104]),
    Format::client(135, "MannequinCreate", Block::Character, 19, &[0x104, 0x404, 0x404, 0x404, 0x404, 0x404, 0x404, 0x404, 0x204, 0x204, 0x204, 0x204, 0x204, 0x104, 0x104, 0x104, 0x104, 0x104]),
    Format::client(136, "MannequinReset", Block::Character, 2, &[0x104]),
    Format::client(137, "MannequinSetPosition", Block::Character, 4, &[0x104, 0x3, 0x12]),
    Format::client(138, "MapInit", Block::Character, 3, &[0x402b, 0x6]),
    Format::client(139, "MapInitStart", Block::Character, 4, &[0x404, 0x404, 0x404]),
    Format { opcode: 140, name: "MapUpdate", contradicted: "", block: Block::Character, fmt_count: 4, source: FieldSource::Headquarter, fields: &[0x404, 0x404, 0x104] },
    Format::client(141, "MarkerAdd", Block::Character, 8, &[0x404, 0x12, 0x204, 0x104, 0x404, 0x404, 0x817]),
    Format::client(142, "MarkerRemove", Block::Character, 2, &[0x404]),
    Format::client(143, "MarkerSetIconColor", Block::Character, 3, &[0x404, 0x104]),
    Format::client(144, "MarkerSetIconFile", Block::Character, 3, &[0x404, 0x404]),
    Format::client(145, "MinimapDraw", Block::Character, 5, &[0x204, 0x404, 0x102b, 0x6]),
    Format { opcode: 146, name: "MinimapPing", contradicted: "", block: Block::Character, fmt_count: 4, source: FieldSource::Headquarter, fields: &[0x404, 0x404, 0x204] },
    Format::client(147, "MinionCount", Block::Character, 3, &[0x10, 0x404]),
    Format::client(148, "MissionBitsInit", Block::Character, 11, &[0x202b, 0x6, 0x202b, 0x6, 0x202b, 0x6, 0x202b, 0x6, 0x202b, 0x6]),
    Format::client(149, "MissionComplete", Block::Character, 3, &[0x204, 0x404]),
    Format::client(150, "MissionReward", Block::Character, 6, &[0x404, 0x404, 0x404, 0x404, 0x404]),
    Format::client(151, "MissionRewardMedalFinalize", Block::Character, 3, &[0x104, 0x8017]),
    Format::client(152, "MissionRewardMedalList", Block::Character, 5, &[0x104, 0x404, 0x404, 0x404]),
    Format { opcode: 153, name: "MissionUnlock", contradicted: "UPDATE_CURRENT_MAP", block: Block::Character, fmt_count: 3, source: FieldSource::Client, fields: &[0x204, 0x104] },
    Format::client(154, "MonsterUniqueAdj", Block::Character, 3, &[0x10, 0x404]),
    Format::client(155, "MonsterUniqueName", Block::Character, 3, &[0x10, 0x2017]),
    Format::client(156, "MoralePercent", Block::Character, 3, &[0x10, 0x404]),
    Format::client(157, "NotifyCapEnergy", Block::Character, 4, &[0x10, 0x404, 0x404]),
    Format::client(158, "NotifyDialogue", Block::Character, 5, &[0x10, 0x2017, 0x104, 0x7a17]),
    Format::client(159, "NotifyDword", Block::Character, 4, &[0x404, 0x10, 0x404]),
    Format::client(160, "NotifyDwordSrc", Block::Character, 5, &[0x404, 0x10, 0x10, 0x404]),
    Format::client(161, "NotifyEffectPoint", Block::Character, 7, &[0x12, 0x204, 0x10, 0x204, 0x104, 0x104]),
    Format::client(162, "NotifyFloat", Block::Character, 4, &[0x404, 0x10, 0x404]),
    Format::client(163, "NotifyFloatSrc", Block::Character, 5, &[0x404, 0x10, 0x10, 0x404]),
    Format::client(164, "NotifyLaunchPoint", Block::Character, 8, &[0x10, 0x12, 0x204, 0x404, 0x404, 0x404, 0x104]),
    Format::client(165, "NotifyMonolog", Block::Character, 3, &[0x10, 0x7a17]),
    Format::client(166, "NotifyProfessions", Block::Character, 4, &[0x10, 0x104, 0x104]),
    Format::client(167, "NotifyProjectileLand", Block::Character, 4, &[0x10, 0x404, 0x404]),
    Format::client(168, "NotifySoundPoint", Block::Character, 4, &[0x12, 0x204, 0x404]),
    Format::client(169, "NotifySoundVocal", Block::Character, 3, &[0x10, 0x404]),
    Format::client(170, "NotifyTeamDisplay", Block::Character, 4, &[0x10, 0x404, 0x404]),
    Format { opcode: 171, name: "ObserverInitialize", contradicted: "", block: Block::Character, fmt_count: 1, source: FieldSource::CountOnly, fields: &[] },
    Format::client(172, "ObserverViewpointAgent", Block::Character, 3, &[0x10, 0x104]),
    Format::client(173, "ObserverViewpointMarker", Block::Character, 3, &[0x404, 0x104]),
    Format::client(174, "OverrideClass", Block::Character, 3, &[0x10, 0x404]),
    Format::client(175, "OverrideName", Block::Character, 2, &[0x2017]),
    Format { opcode: 176, name: "PartyInfo", contradicted: "UPDATE_AGENT_PARTYSIZE", block: Block::Character, fmt_count: 3, source: FieldSource::Client, fields: &[0x204, 0x104] },
    Format::client(177, "PlayerParty", Block::Character, 3, &[0x204, 0x204]),
    Format::client(178, "PetAdd", Block::Character, 7, &[0x10, 0x10, 0x2017, 0x404, 0x404, 0x404]),
    Format::client(179, "PetRemove", Block::Character, 2, &[0x10]),
    Format::client(180, "PetRename", Block::Character, 3, &[0x10, 0x2017]),
    Format::client(181, "Prefs", Block::Character, 3, &[0x1000b, 0x6]),
    Format::client(182, "ProfessionSecondaryBits", Block::Character, 3, &[0x10, 0x404]),
    Format::client(183, "Professions", Block::Character, 5, &[0x10, 0x104, 0x104, 0x104]),
    Format { opcode: 184, name: "PromotionUpdate", contradicted: "", block: Block::Character, fmt_count: 1, source: FieldSource::CountOnly, fields: &[] },
    Format::client(185, "QuestBlurb", Block::Character, 3, &[0x8017, 0x404]),
    Format { opcode: 186, name: "QuestBlurbsClear", contradicted: "", block: Block::Character, fmt_count: 1, source: FieldSource::CountOnly, fields: &[] },
    Format::client(187, "QuestGoalAdd", Block::Character, 4, &[0x404, 0x404, 0x8017]),
    Format::client(188, "QuestGoalComplete", Block::Character, 2, &[0x404]),
    Format::client(189, "QuestGoalUpdate", Block::Character, 3, &[0x404, 0x8017]),
    Format::client(190, "ReloadPlayerComposite", Block::Character, 2, &[0x10]),
    Format::client(191, "ScoreData", Block::Character, 3, &[0x402b, 0x6]),
    Format::client(192, "ScoreSummary", Block::Character, 6, &[0x404, 0x404, 0x404, 0x8017, 0x8017]),
    Format::client(193, "ScoreTeamInit", Block::Character, 3, &[0x404, 0x404]),
    Format::client(194, "ScoreTeamUpdate", Block::Character, 3, &[0x404, 0x404]),
    Format::client(195, "ServiceBasic", Block::Character, 3, &[0x104, 0x404]),
    Format::client(196, "ServiceBegin", Block::Character, 2, &[0x10]),
    Format::client(197, "ServiceCollect", Block::Character, 3, &[0x104, 0x7a17]),
    Format::client(198, "ServiceError", Block::Character, 3, &[0x104, 0x404]),
    Format::client(199, "ServiceFee", Block::Character, 5, &[0x104, 0x404, 0x102b, 0x6]),
    Format::client(200, "ServiceGuildAddService", Block::Character, 4, &[0x104, 0x404, 0x404]),
    Format::client(201, "ServiceGuildAdjustFaction", Block::Character, 3, &[0x104, 0x104]),
    Format::client(202, "ServiceInventory", Block::Character, 3, &[0x104, 0x404]),
    Format::client(203, "ServiceLearnSkill", Block::Character, 2, &[0x104]),
    Format::client(204, "ServiceSuccess", Block::Character, 2, &[0x104]),
    Format::client(205, "ServiceTrade", Block::Character, 5, &[0x104, 0x404, 0x104, 0x104]),
    Format::client(206, "ServiceUnlockUpdate", Block::Character, 3, &[0x404, 0x404]),
    Format::client(207, "SkillAdrenalineBoost", Block::Character, 3, &[0x10, 0x404]),
    Format::client(208, "SkillAdrenalineClear", Block::Character, 2, &[0x10]),
    Format::client(209, "SkillAdrenalineSet", Block::Character, 5, &[0x10, 0x204, 0x404, 0x404]),
    Format::client(210, "SkillAdrenalineSpend", Block::Character, 4, &[0x10, 0x204, 0x404]),
    Format::client(211, "SkillAllAvailableBits", Block::Character, 3, &[0x802b, 0x6]),
    Format { opcode: 212, name: "SkillCaptureBegin", contradicted: "", block: Block::Character, fmt_count: 1, source: FieldSource::CountOnly, fields: &[] },
    Format { opcode: 213, name: "SkillCaptureCancel", contradicted: "", block: Block::Character, fmt_count: 1, source: FieldSource::CountOnly, fields: &[] },
    Format::client(214, "SkillCaptureComplete", Block::Character, 4, &[0x204, 0x204, 0x404]),
    Format::client(215, "SkillCaptureSkillList", Block::Character, 3, &[0x82b, 0x6]),
    Format::client(216, "SkillCaptureBossList", Block::Character, 3, &[0x42b, 0x6]),
    Format::client(217, "SkillHotKey", Block::Character, 5, &[0x10, 0x104, 0x204, 0x404]),
    Format::client(218, "SkillHotKeys", Block::Character, 7, &[0x10, 0x82b, 0x6, 0x82b, 0x6, 0x104]),
    Format::client(219, "SkillInventory", Block::Character, 3, &[0x802b, 0x6]),
    Format::client(220, "SkillInventoryAdd", Block::Character, 3, &[0x204, 0x404]),
    Format::client(221, "SkillInventoryCount", Block::Character, 3, &[0x204, 0x404]),
    Format::client(222, "SkillInventoryRemove", Block::Character, 2, &[0x204]),
    Format::client(223, "SkillInventorySetSeal", Block::Character, 3, &[0x10, 0x404]),
    Format::client(224, "SkillList", Block::Character, 4, &[0x104, 0x102b, 0x6]),
    Format::client(225, "SkillListFinalize", Block::Character, 2, &[0x104]),
    Format::client(226, "SkillOrderCancel", Block::Character, 4, &[0x10, 0x204, 0x404]),
    Format::client(227, "SkillOrderComplete", Block::Character, 4, &[0x10, 0x204, 0x404]),
    Format::client(228, "SkillOrderIssue", Block::Character, 4, &[0x10, 0x204, 0x404]),
    Format::client(229, "SkillRecharge", Block::Character, 5, &[0x10, 0x204, 0x404, 0x404]),
    Format::client(230, "SkillRechargeComplete", Block::Character, 4, &[0x10, 0x204, 0x404]),
    Format::client(231, "SkillRechargePerm", Block::Character, 4, &[0x10, 0x204, 0x404]),
    Format::client(232, "SkillRechargeSet", Block::Character, 6, &[0x10, 0x204, 0x404, 0x404, 0x404]),
    Format {
        opcode: 233,
        name: "StatInit",
        contradicted: "PLAYER_UPDATE_FACTIONS",
        block: Block::Character,
        fmt_count: 16,
        source: FieldSource::Client,
        fields: &[
            0x404, 0x404, 0x404, 0x404, 0x404, 0x404, 0x404, 0x404, 0x404, 0x404, 0x404, 0x404,
            0x404, 0x404, 0x404,
        ],
    },
    Format::client(234, "StatGothPointsAvailMax", Block::Character, 2, &[0x404]),
    Format::client(235, "StatNomadPointsAvailMax", Block::Character, 2, &[0x404]),
    Format::client(236, "StatRewardPointsAvailMax", Block::Character, 2, &[0x404]),
    Format::client(237, "StatImperialPointsAvailMax", Block::Character, 2, &[0x404]),
    Format::client(238, "StatUpdate", Block::Character, 3, &[0x404, 0x404]),
    Format::client(239, "StatVisUpdate", Block::Character, 3, &[0x404, 0x404]),
    Format::client(240, "StatusInit", Block::Character, 3, &[0x10, 0x404]),
    Format::client(241, "StatusUpdate", Block::Character, 3, &[0x10, 0x404]),
    Format { opcode: 242, name: "TeamToken", contradicted: "INSTANCE_LOADED", block: Block::Character, fmt_count: 2, source: FieldSource::Client, fields: &[0x404] },
    Format::client(243, "TitleTier", Block::Character, 5, &[0x404, 0x404, 0x404, 0x817]),
    Format::client(244, "TitleTierSelected", Block::Character, 3, &[0x204, 0x404]),
    Format::client(245, "TitleUpdateFast", Block::Character, 3, &[0x404, 0x404]),
    Format::client(246, "TitleUpdateFull", Block::Character, 13, &[0x404, 0x404, 0x404, 0x404, 0x404, 0x404, 0x404, 0x404, 0x404, 0x404, 0x817, 0x817]),
    Format::client(247, "TradeQuote", Block::Character, 3, &[0x404, 0x404]),
    Format::client(248, "UnreportAgent", Block::Character, 2, &[0x10]),
    Format::client(249, "ValueList", Block::Character, 3, &[0x102b, 0x6]),
    Format::client(250, "VanquishBitsInit", Block::Character, 3, &[0x202b, 0x6]),
    Format::client(251, "VanquishMission", Block::Character, 4, &[0x204, 0x404, 0x404]),
    Format::client(252, "VanquishStatus", Block::Character, 3, &[0x404, 0x404]),
    Format::client(253, "VoteBegin", Block::Character, 3, &[0x2017, 0x104]),
    Format { opcode: 254, name: "Abort", contradicted: "", block: Block::Cinematic, fmt_count: 1, source: FieldSource::CountOnly, fields: &[] },
    Format::client(255, "AbortStatus", Block::Cinematic, 3, &[0x104, 0x104]),
    Format::client(256, "ActivateChain", Block::Cinematic, 2, &[0x104]),
    Format::client(257, "AlreadyPlaying", Block::Cinematic, 2, &[0x104]),
    Format::client(258, "LabelCharacter", Block::Cinematic, 4, &[0x404, 0x204, 0x5017]),
    Format { opcode: 259, name: "Play", contradicted: "", block: Block::Cinematic, fmt_count: 1, source: FieldSource::CountOnly, fields: &[] },
    Format { opcode: 260, name: "Script", contradicted: "", block: Block::Cinematic, fmt_count: 3, source: FieldSource::Headquarter, fields: &[0x4000b, 0x6] },
    Format { opcode: 261, name: "Terminate", contradicted: "", block: Block::Cinematic, fmt_count: 1, source: FieldSource::CountOnly, fields: &[] },
    Format::client(262, "Undelivered", Block::Comm, 2, &[0x404]),
    Format::client(263, "Class", Block::Gadget, 6, &[0x10, 0x404, 0x404, 0x104, 0x2017]),
    Format::client(264, "ClassInvisible", Block::Gadget, 2, &[0x10]),
    Format::client(265, "ConfirmQuery", Block::Gadget, 3, &[0x404, 0x7a17]),
    Format::client(266, "InfoButton", Block::Gadget, 5, &[0x104, 0x7a17, 0x404, 0x204]),
    Format::client(267, "InfoData", Block::Gadget, 2, &[0x7a17]),
    Format::client(268, "InfoFinalize", Block::Gadget, 2, &[0x404]),
    Format::client(269, "LaunchBegin", Block::Gadget, 2, &[0x404]),
    Format::client(270, "PropAnimation", Block::Gadget, 4, &[0x204, 0x104, 0x404]),
    Format::client(271, "PropColor", Block::Gadget, 3, &[0x204, 0x104]),
    Format::client(272, "PropTeam", Block::Gadget, 3, &[0x204, 0x404]),
    Format::client(273, "PropState", Block::Gadget, 4, &[0x204, 0x404, 0x404]),
    Format::client(274, "SetColor", Block::Gadget, 3, &[0x404, 0x104]),
    Format::client(275, "SetName", Block::Gadget, 3, &[0x404, 0x2017]),
    Format::client(276, "SetTeam", Block::Gadget, 3, &[0x404, 0x404]),
    Format::client(277, "State", Block::Gadget, 3, &[0x404, 0x404]),
    Format::client(278, "AllianceMemberAdd", Block::Guild, 5, &[0x204, 0x1005, 0x104, 0x404]),
    Format::client(279, "AllianceMemberRemove", Block::Guild, 2, &[0x1005]),
    Format::client(280, "GuildAssign", Block::Guild, 4, &[0x204, 0x1005, 0x104]),
    Format { opcode: 281, name: "GuildAssignNone", contradicted: "", block: Block::Guild, fmt_count: 1, source: FieldSource::CountOnly, fields: &[] },
    Format::client(282, "Capture", Block::Guild, 14, &[0x204, 0x104, 0x104, 0x404, 0x2017, 0x617, 0x104, 0x104, 0x104, 0x104, 0x104, 0x204, 0x104]),
    Format::client(283, "CaptureFinalize", Block::Guild, 3, &[0x404, 0x104]),
    Format { opcode: 284, name: "DataReady", contradicted: "", block: Block::Guild, fmt_count: 1, source: FieldSource::CountOnly, fields: &[] },
    Format::client(285, "ClientRankUpdate", Block::Guild, 2, &[0x104]),
    Format::client(286, "EntryPoints", Block::Guild, 3, &[0x204, 0x404]),
    Format::client(287, "EventAdd", Block::Guild, 3, &[0x404, 0x4017]),
    Format::client(288, "GuildDataAlly", Block::Guild, 16, &[0x204, 0x1005, 0x2017, 0x617, 0x104, 0x104, 0x104, 0x104, 0x104, 0x104, 0x204, 0x104, 0x104, 0x404, 0x104]),
    Format::client(289, "GuildDataFull", Block::Guild, 20, &[0x204, 0x1005, 0x2017, 0x617, 0x104, 0x104, 0x104, 0x104, 0x104, 0x104, 0x104, 0x204, 0x104, 0x104, 0x404, 0x404, 0x404, 0x404, 0x104]),
    Format::client(290, "GuildFaction", Block::Guild, 4, &[0x204, 0x104, 0x404]),
    Format::client(291, "InviteAdd", Block::Guild, 8, &[0x1005, 0x2017, 0x617, 0x1417, 0x404, 0x404, 0x104]),
    Format::client(292, "InviteRemove", Block::Guild, 3, &[0x1005, 0x104]),
    Format::client(293, "GuildLadderRank", Block::Guild, 3, &[0x204, 0x404]),
    Format::client(294, "GuildLevel", Block::Guild, 3, &[0x204, 0x104]),
    Format::client(295, "GuildMemberAdd", Block::Guild, 10, &[0x1417, 0x1417, 0x1417, 0x4017, 0x404, 0x404, 0x404, 0x404, 0x104]),
    Format::client(296, "GuildMemberRemove", Block::Guild, 2, &[0x1417]),
    Format::client(297, "MemberUpdateCharName", Block::Guild, 2, &[0x1417]),
    Format::client(298, "MemberUpdateFinalize", Block::Guild, 2, &[0x1417]),
    Format::client(299, "MemberUpdateLastActivity", Block::Guild, 3, &[0x404, 0x4017]),
    Format::client(300, "MemberUpdateLastLogged", Block::Guild, 3, &[0x404, 0x404]),
    Format::client(301, "MemberUpdateRank", Block::Guild, 2, &[0x104]),
    Format::client(302, "GuildMission", Block::Guild, 2, &[0x204]),
    Format::client(303, "Motd", Block::Guild, 3, &[0x10017, 0x1417]),
    Format::client(304, "GuildRating", Block::Guild, 3, &[0x204, 0x404]),
    Format { opcode: 305, name: "GuildReset", contradicted: "", block: Block::Guild, fmt_count: 1, source: FieldSource::CountOnly, fields: &[] },
    Format::client(306, "Response", Block::Guild, 3, &[0x404, 0x104]),
    Format::client(307, "Sequence", Block::Guild, 2, &[0x404]),
    Format { opcode: 308, name: "GuildUpdate", contradicted: "", block: Block::Guild, fmt_count: 1, source: FieldSource::CountOnly, fields: &[] },
    Format::client(309, "Assign", Block::Item, 4, &[0x404, 0x204, 0x404]),
    Format::client(310, "BookEnterMission", Block::Item, 2, &[0x404]),
    Format::client(311, "BookOpen", Block::Item, 3, &[0x404, 0x404]),
    Format::client(312, "BookPage", Block::Item, 7, &[0x404, 0x104, 0x817, 0x817, 0x817, 0x817]),
    Format::client(313, "Count", Block::Item, 3, &[0x404, 0x404]),
    Format::client(314, "Customize", Block::Item, 3, &[0x404, 0x2017]),
    Format::client(315, "DownloadIcon", Block::Item, 3, &[0x404, 0x404]),
    Format::client(316, "Error", Block::Item, 3, &[0x104, 0x404]),
    Format::client(317, "Formula", Block::Item, 4, &[0x404, 0x204, 0x104]),
    Format {
        opcode: 318,
        name: "InventoryAdd",
        contradicted: "ITEM_MOVED_TO_LOCATION",
        block: Block::Item,
        fmt_count: 5,
        source: FieldSource::Client,
        fields: &[0x204, 0x404, 0x204, 0x104],
    },
    Format::client(319, "InventoryAddBag", Block::Item, 7, &[0x204, 0x104, 0x104, 0x204, 0x104, 0x404]),
    Format::client(320, "InventoryAddGold", Block::Item, 3, &[0x204, 0x404]),
    Format::client(321, "InventoryAddGoldAccount", Block::Item, 3, &[0x204, 0x404]),
    Format::client(322, "InventoryClean", Block::Item, 2, &[0x204]),
    Format::client(323, "InventoryCompact", Block::Item, 3, &[0x204, 0x204]),
    Format::client(324, "InventoryCreate", Block::Item, 3, &[0x204, 0x104]),
    Format::client(325, "InventoryDestroy", Block::Item, 2, &[0x204]),
    Format::client(326, "InventoryEquipBag", Block::Item, 6, &[0x204, 0x104, 0x204, 0x104, 0x404]),
    Format::client(327, "InventoryEquipSet", Block::Item, 5, &[0x204, 0x104, 0x404, 0x404]),
    Format::client(328, "InventoryEquipSetActivate", Block::Item, 3, &[0x204, 0x104]),
    Format::client(329, "InventoryGrowBag", Block::Item, 4, &[0x204, 0x204, 0x104]),
    hole(330),
 // no block registers 330
    Format::client(331, "InventoryMove", Block::Item, 5, &[0x204, 0x404, 0x204, 0x104]),
    Format::client(332, "InventoryMoveBag", Block::Item, 4, &[0x204, 0x104, 0x104]),
    Format::client(333, "InventoryRemove", Block::Item, 3, &[0x204, 0x404]),
    Format::client(334, "InventoryRemoveBag", Block::Item, 3, &[0x204, 0x204]),
    Format::client(335, "InventoryRemoveGold", Block::Item, 3, &[0x204, 0x404]),
    Format::client(336, "InventoryRemoveGoldAccount", Block::Item, 3, &[0x204, 0x404]),
    Format::client(337, "InventorySetBundleItem", Block::Item, 3, &[0x204, 0x404]),
    Format::client(338, "InventorySwap", Block::Item, 4, &[0x204, 0x404, 0x404]),
    Format::client(339, "InventoryUnequipBag", Block::Item, 5, &[0x204, 0x404, 0x204, 0x104]),
    Format::client(340, "LearnSkill", Block::Item, 4, &[0x404, 0x104, 0x104]),
    Format::client(341, "MarketData", Block::Item, 3, &[0x404, 0x404]),
    Format::client(342, "MarketDataRemove", Block::Item, 2, &[0x404]),
    Format::client(343, "MarketItem", Block::Item, 5, &[0x404, 0x404, 0x404, 0x404]),
    Format::client(344, "MarketFinalize", Block::Item, 3, &[0x104, 0x104]),
    Format::client(345, "Pickup", Block::Item, 3, &[0x404, 0x204]),
    Format::client(346, "Profession", Block::Item, 3, &[0x404, 0x104]),
    Format::client(347, "PvmItemReady", Block::Item, 3, &[0x404, 0x404]),
    Format::client(348, "PvpEquipSpec", Block::Item, 10, &[0x204, 0x70c, 0x104, 0x204, 0x104, 0x204, 0x204, 0x204, 0x204]),
    Format::client(349, "PvpItemReady", Block::Item, 3, &[0x404, 0x404]),
    Format::client(350, "ReportDetailLow", Block::Item, 10, &[0x404, 0x404, 0x104, 0x104, 0x204, 0x204, 0x104, 0x404, 0x404]),
    Format::client(351, "ReportDetailLowReset", Block::Item, 10, &[0x404, 0x404, 0x104, 0x104, 0x204, 0x204, 0x104, 0x404, 0x404]),
    Format::client(352, "ReportDetailHigh", Block::Item, 7, &[0x404, 0x404, 0x404, 0x4017, 0x400c, 0x404]),
    Format::client(353, "ReportDetailAll", Block::Item, 15, &[0x404, 0x404, 0x104, 0x104, 0x204, 0x204, 0x104, 0x404, 0x404, 0x404, 0x404, 0x4017, 0x400c, 0x404]),
    Format::client(354, "ReportDetailAllReset", Block::Item, 15, &[0x404, 0x404, 0x104, 0x104, 0x204, 0x204, 0x104, 0x404, 0x404, 0x404, 0x404, 0x4017, 0x400c, 0x404]),
    Format::client(355, "SalvageBegin", Block::Item, 5, &[0x204, 0x404, 0x32b, 0x6]),
    Format { opcode: 356, name: "SalvageCancel", contradicted: "", block: Block::Item, fmt_count: 1, source: FieldSource::CountOnly, fields: &[] },
    Format { opcode: 357, name: "SalvageEnd", contradicted: "", block: Block::Item, fmt_count: 1, source: FieldSource::CountOnly, fields: &[] },
    Format { opcode: 358, name: "SalvageMaterial", contradicted: "", block: Block::Item, fmt_count: 1, source: FieldSource::CountOnly, fields: &[] },
    Format::client(359, "SalvageRemove", Block::Item, 2, &[0x104]),
    Format::client(360, "TriggerAgent", Block::Item, 3, &[0x204, 0x204]),
    Format::client(361, "UpgradeAdd", Block::Item, 3, &[0x104, 0x404]),
    Format::client(362, "UpgradeBegin", Block::Item, 5, &[0x204, 0x404, 0x32b, 0x6]),
    Format { opcode: 363, name: "UpgradeCancel", contradicted: "", block: Block::Item, fmt_count: 1, source: FieldSource::CountOnly, fields: &[] },
    Format { opcode: 364, name: "UpgradeEnd", contradicted: "", block: Block::Item, fmt_count: 1, source: FieldSource::CountOnly, fields: &[] },
    Format::client(365, "UpgradeRemove", Block::Item, 2, &[0x104]),
    Format::client(366, "AccessRights", Block::Mission, 2, &[0x104]),
    Format::client(367, "AutoTournCatalogBatchBegin", Block::Mission, 1, &[]),
    Format::client(368, "AutoTournCatalogBatchEnd", Block::Mission, 1, &[]),
    Format::client(369, "AutoTournCatalogEntryAdd", Block::Mission, 24, &[0x404, 0x104, 0x404, 0x404, 0x404, 0x404, 0x404, 0x404, 0x104, 0x104, 0x104, 0x104, 0x104, 0x204, 0x204, 0x204, 0x204, 0x204, 0x404, 0x104, 0x104, 0x404, 0x104]),
    Format::client(370, "AutoTournCatalogEntryRemove", Block::Mission, 2, &[0x404]),
    Format::client(371, "AutoTournCatalogEntryReset", Block::Mission, 2, &[0x404]),
    Format::client(372, "AutoTournCatalogEntryUpdate", Block::Mission, 24, &[0x404, 0x104, 0x404, 0x404, 0x404, 0x404, 0x404, 0x404, 0x104, 0x104, 0x104, 0x104, 0x104, 0x204, 0x204, 0x204, 0x204, 0x204, 0x404, 0x104, 0x104, 0x404, 0x104]),
    Format::client(373, "AutoTournParticipateStart", Block::Mission, 5, &[0x404, 0x204, 0x104, 0x4017]),
    Format::client(374, "AutoTournParticipateStop", Block::Mission, 3, &[0x404, 0x204]),
    Format::client(375, "AutoTournParticipateUpdate", Block::Mission, 5, &[0x404, 0x204, 0x104, 0x4017]),
    Format::client(376, "AutoTournPartyAdd", Block::Mission, 21, &[0x204, 0x4017, 0x617, 0x204, 0x104, 0x104, 0x104, 0x104, 0x204, 0x204, 0x104, 0x104, 0x104, 0x104, 0x204, 0x204, 0x404, 0x404, 0x404, 0x104]),
    Format::client(377, "AutoTournPartyFinalize", Block::Mission, 4, &[0x404, 0x204, 0x104]),
    Format::client(378, "BannerFinalize", Block::Mission, 2, &[0x104]),
    Format::client(379, "BlurbFinalize", Block::Mission, 1, &[]),
    Format {
        opcode: 380,
        name: "ChapterMask",
        contradicted: "INSTANCE_LOAD_HEAD",
        block: Block::Mission,
        fmt_count: 5,
        source: FieldSource::Client,
        fields: &[0x104, 0x104, 0x104, 0x104],
    },
    Format::client(381, "Character", Block::Mission, 2, &[0x1417]),
    Format::client(382, "ClockClear", Block::Mission, 1, &[]),
    Format::client(383, "ClockRefresh", Block::Mission, 2, &[0x404]),
    Format::client(384, "ClockStart", Block::Mission, 5, &[0x7a17, 0x104, 0x404, 0x404]),
    Format::client(385, "ClockStop", Block::Mission, 2, &[0x404]),
    Format::client(386, "ClockUpdateText", Block::Mission, 3, &[0x7a17, 0x104]),
    Format::client(387, "ConfigFloat", Block::Mission, 3, &[0x8017, 0x404]),
    Format::client(388, "ConfigString", Block::Mission, 3, &[0x8017, 0x10017]),
    Format::client(389, "ConfigUnsigned", Block::Mission, 3, &[0x8017, 0x404]),
    Format::client(390, "ConfigEnd", Block::Mission, 1, &[]),
    Format::client(391, "ConsecutiveWins", Block::Mission, 2, &[0x404]),
    Format::client(392, "CreationComplete", Block::Mission, 6, &[0x1005, 0x1417, 0x204, 0x4000b, 0x6]),
    Format::client(393, "CreationDataBegin", Block::Mission, 1, &[]),
    Format::client(394, "CreationDataEnd", Block::Mission, 1, &[]),
    Format::client(395, "CreationError", Block::Mission, 2, &[0x404]),
    Format::client(396, "Credits", Block::Mission, 2, &[0x104]),
    Format::client(397, "Disconnect", Block::Mission, 2, &[0x204]),
    Format::client(398, "EnterWorld", Block::Mission, 1, &[]),
    Format::client(399, "EnvironmentFade", Block::Mission, 4, &[0x204, 0x204, 0x404]),
    Format::client(400, "Event", Block::Mission, 3, &[0x104, 0x404]),
    Format::client(401, "ErrorRedirect", Block::Mission, 2, &[0x204]),
    Format::client(402, "FeatEntry", Block::Mission, 9, &[0x204, 0x104, 0x104, 0x104, 0x404, 0x4017, 0x80c, 0x1417]),
    Format::client(403, "FeatFinalize", Block::Mission, 3, &[0x204, 0x104]),
    Format::client(404, "LaunchError", Block::Mission, 2, &[0x104]),
    Format {
        opcode: 405,
        name: "LoadMap",
        contradicted: "INSTANCE_LOAD_SPAWN_POINT",
        block: Block::Mission,
        fmt_count: 7,
        source: FieldSource::Client,
        fields: &[0x404, 0x12, 0x204, 0x104, 0x104, 0x805],
    },
    Format::client(406, "ManifestChunk", Block::Mission, 3, &[0x4000b, 0x6]),
    Format::client(407, "ManifestComplete", Block::Mission, 4, &[0x104, 0x204, 0x404]),
    Format::client(408, "ManifestPhase", Block::Mission, 2, &[0x104]),
    Format::client(409, "MapData", Block::Mission, 7, &[0x50, 0x204, 0x104, 0x404, 0x104, 0x104]),
    Format::client(410, "Metrics", Block::Mission, 3, &[0x404, 0x404]),
    Format::client(411, "MusicCue", Block::Mission, 2, &[0x204]),
    Format::client(412, "NotifyDialog", Block::Mission, 2, &[0x7a17]),
    Format::client(413, "ObserveGameListEntry", Block::Mission, 18, &[0x404, 0x204, 0x204, 0x104, 0x104, 0x104, 0x20c, 0x104, 0x104, 0x104, 0x104, 0x104, 0x104, 0x104, 0x204, 0x104, 0x3017]),
    Format::client(414, "ObserveGameListFinalize", Block::Mission, 1, &[]),
    Format::client(415, "PrefetchBatch", Block::Mission, 4, &[0x100c, 0x204, 0x404]),
    Format::client(416, "ProgressBarCreate", Block::Mission, 9, &[0x104, 0x7a17, 0x7a17, 0x104, 0x404, 0x404, 0x404, 0x404]),
    Format::client(417, "ProgressBarDestroy", Block::Mission, 2, &[0x104]),
    Format::client(418, "ProgressBarUpdate", Block::Mission, 7, &[0x104, 0x104, 0x404, 0x404, 0x404, 0x404]),
    Format::client(419, "ProgressBarUpdateText", Block::Mission, 4, &[0x104, 0x7a17, 0x7a17]),
    Format::client(420, "Reconnect", Block::Mission, 14, &[0x50, 0x204, 0x104, 0x404, 0x104, 0x104, 0x404, 0x12, 0x204, 0x104, 0x104, 0x1417, 0x805]),
    Format::client(421, "Redirect", Block::Mission, 8, &[0x1805, 0x404, 0x104, 0x204, 0x104, 0x404, 0x104]),
    Format::client(422, "ScoreBoxCreate", Block::Mission, 10, &[0x104, 0x104, 0x404, 0x7a17, 0x404, 0x7a17, 0x404, 0x104, 0x104]),
    Format::client(423, "ScoreBoxDestroy", Block::Mission, 2, &[0x104]),
    Format::client(424, "ScoreBoxClockStart", Block::Mission, 3, &[0x104, 0x404]),
    Format::client(425, "ScoreBoxClockStop", Block::Mission, 3, &[0x104, 0x404]),
    Format::client(426, "SpecialEvent", Block::Mission, 2, &[0x104]),
    Format { opcode: 427, name: "StartLocation", contradicted: "READY_FOR_MAP_SPAWN", block: Block::Mission, fmt_count: 2, source: FieldSource::Client, fields: &[0x404] },
    Format::client(428, "TeamPartyAccount", Block::Mission, 5, &[0x204, 0x404, 0x404, 0x1417]),
    Format::client(429, "TeamPartyBase", Block::Mission, 7, &[0x204, 0x404, 0x104, 0x104, 0x104, 0x1417]),
    Format::client(430, "TeamPartyGuild", Block::Mission, 13, &[0x204, 0x104, 0x104, 0x104, 0x104, 0x104, 0x204, 0x104, 0x404, 0x404, 0x2017, 0x617]),
    Format::client(431, "TextData", Block::Mission, 2, &[0x7a17]),
    Format::client(432, "UpdateInstance", Block::Mission, 2, &[0x404]),
    Format::client(433, "UpdateSummary", Block::Mission, 4, &[0x204, 0x104, 0x404]),
    Format::client(434, "PartyAssign", Block::Party, 3, &[0x204, 0x104]),
    Format::client(435, "BattleListAdd", Block::Party, 7, &[0x104, 0x104, 0x2017, 0x404, 0x104, 0x404]),
    Format { opcode: 436, name: "BattleListClear", contradicted: "", block: Block::Party, fmt_count: 1, source: FieldSource::CountOnly, fields: &[] },
    Format::client(437, "BattleListEntry", Block::Party, 7, &[0x104, 0x104, 0x2017, 0x404, 0x104, 0x404]),
    Format { opcode: 438, name: "BattleListFinalize", contradicted: "", block: Block::Party, fmt_count: 1, source: FieldSource::CountOnly, fields: &[] },
    Format::client(439, "BattleListRemove", Block::Party, 2, &[0x104]),
    Format::client(440, "BattleRegisterError", Block::Party, 2, &[0x104]),
    Format { opcode: 441, name: "BattleRegistered", contradicted: "", block: Block::Party, fmt_count: 1, source: FieldSource::CountOnly, fields: &[] },
    Format { opcode: 442, name: "BattleUnregistered", contradicted: "", block: Block::Party, fmt_count: 1, source: FieldSource::CountOnly, fields: &[] },
    Format::client(443, "EnterCountdown", Block::Party, 4, &[0x204, 0x104, 0x7a17]),
    Format::client(444, "PartyError", Block::Party, 2, &[0x104]),
    Format::client(445, "GlobalStateFlags", Block::Party, 2, &[0x404]),
    Format::client(446, "HardMode", Block::Party, 2, &[0x104]),
    Format::client(447, "HenchmanAdd", Block::Party, 6, &[0x204, 0x204, 0x1417, 0x104, 0x104]),
    Format::client(448, "HenchmanRemove", Block::Party, 3, &[0x204, 0x204]),
    Format::client(449, "HenchmanRemoveAll", Block::Party, 2, &[0x204]),
    Format::client(450, "HeroAdd", Block::Party, 6, &[0x204, 0x204, 0x204, 0x104, 0x104]),
    Format::client(451, "HeroRemove", Block::Party, 4, &[0x204, 0x204, 0x204]),
    Format::client(452, "InvitationSent", Block::Party, 2, &[0x204]),
    Format::client(453, "InvitationReceived", Block::Party, 2, &[0x204]),
    Format::client(454, "InvitationCancelSent", Block::Party, 2, &[0x204]),
    Format::client(455, "InvitationCancelReceived", Block::Party, 2, &[0x204]),
    Format::client(456, "InvitationDeclineSent", Block::Party, 2, &[0x204]),
    Format::client(457, "InvitationDeclineReceived", Block::Party, 2, &[0x204]),
    Format::client(458, "Leadership", Block::Party, 2, &[0x104]),
    Format::client(459, "MemberAdd", Block::Party, 4, &[0x204, 0x204, 0x104]),
    Format::client(460, "MemberConnectSoft", Block::Party, 3, &[0x204, 0x204]),
    Format::client(461, "MemberDisconnectSoft", Block::Party, 3, &[0x204, 0x204]),
    Format::client(462, "MemberEnterWorld", Block::Party, 3, &[0x204, 0x204]),
    Format::client(463, "MemberLeaveWorld", Block::Party, 3, &[0x204, 0x204]),
    Format::client(464, "MemberRemove", Block::Party, 3, &[0x204, 0x204]),
    Format::client(465, "MemberSignal", Block::Party, 4, &[0x204, 0x204, 0x104]),
    Format::client(466, "MembershipBegin", Block::Party, 2, &[0x204]),
    Format::client(467, "MembershipEnd", Block::Party, 2, &[0x204]),
    Format::client(468, "PartyNotifyDialog", Block::Party, 2, &[0x7a17]),
    Format { opcode: 469, name: "PartiesComplete", contradicted: "", block: Block::Party, fmt_count: 1, source: FieldSource::CountOnly, fields: &[] },
    Format::client(470, "RedirectCancelError", Block::Party, 2, &[0x104]),
    Format::client(471, "RedirectList", Block::Party, 7, &[0x101b, 0x6, 0x100c, 0x404, 0x404, 0x404]),
    Format { opcode: 472, name: "RedirectOffer", contradicted: "", block: Block::Party, fmt_count: 1, source: FieldSource::CountOnly, fields: &[] },
    Format::client(473, "RedirectState", Block::Party, 4, &[0x104, 0x104, 0x7a17]),
    hole(474),
 // no block registers 474
    Format::client(475, "ReservationUpdate", Block::Party, 3, &[0x204, 0x104]),
    Format::client(476, "SearchInvitationAdd", Block::Party, 3, &[0x204, 0x204]),
    Format::client(477, "SearchInvitationRemove", Block::Party, 3, &[0x204, 0x204]),
    Format::client(478, "SearchPartyAdd", Block::Party, 14, &[0x204, 0x204, 0x104, 0x104, 0x104, 0x104, 0x104, 0x2017, 0x1417, 0x104, 0x104, 0x104, 0x404]),
    Format::client(479, "SearchPartyClient", Block::Party, 2, &[0x204]),
    Format::client(480, "SearchPartyRemove", Block::Party, 2, &[0x204]),
    Format::client(481, "SearchPartyUpdateCount", Block::Party, 4, &[0x204, 0x104, 0x104]),
    Format::client(482, "SearchPartyUpdateMode", Block::Party, 4, &[0x204, 0x104, 0x104]),
    Format::client(483, "SelectError", Block::Party, 2, &[0x104]),
    Format::client(484, "SelectMessage", Block::Party, 2, &[0x7a17]),
    Format::client(485, "SelectWarning", Block::Party, 2, &[0x104]),
    Format::client(486, "PartyWarning", Block::Party, 2, &[0x104]),
];

/// One unregistered slot.
const fn hole(opcode: u16) -> Format {
    Format {
        opcode,
        name: "",
        contradicted: "",
        block: Block::Character,
        fmt_count: 0,
        source: FieldSource::Unknown,
        fields: &[],
    }
}

/// A registered row whose descriptor list is not known.
///
/// No row of [`RECV_TABLE`] has this shape today, so the path that refuses
/// one ([`super::GameDecodeError::UnknownFormat`]) is exercised through
/// this constructor rather than through the table.
#[cfg(test)]
pub(crate) const fn unlisted(opcode: u16, fmt_count: u8) -> Format {
    Format {
        opcode,
        name: "",
        contradicted: "",
        block: Block::Character,
        fmt_count,
        source: FieldSource::Unknown,
        fields: &[],
    }
}

/// Looks an opcode up: only a registered opcode's row is found.
///
/// **No masking of any kind is applied to the received id**: an inbound id
/// with bit 15 set is `>= 0x8000`, far past this table, so it fails here.
#[must_use]
pub fn find_recv(opcode: u16) -> Option<&'static Format> {
    RECV_TABLE
        .get(usize::from(opcode))
        .filter(|format| format.is_registered())
}
