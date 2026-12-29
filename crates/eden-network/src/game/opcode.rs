//! Named opcodes: every game-link opcode Eden sequences on, types, sends or
//! mocks, one enum per direction — **the one place those numbers are
//! written**. The `STOC_*`/`CTOS_*` constants in `session`, `creation` and
//! `ctos` are defined from these; the typed layer, its encoder, the mock and
//! `eden-link`'s agent feed match on them. Every other opcode stays a row of
//! [`RECV_TABLE`].
//!
//! `StocOpcode`'s variant is the message name, the `name` column of
//! [`RECV_TABLE`] (a test requires `name()` of every variant to equal its
//! row's name), and each variant's doc says what the message carries.
//!
//! [`RECV_TABLE`]: super::table::RECV_TABLE

/// A `u16` that no variant of the enum names. Carries the number only.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[error("opcode {0} is not named")]
pub struct UnknownOpcode(pub u16);

/// Declares a `#[repr(u16)]` opcode enum with `code`, `from_code`, `name`,
/// `ALL` and `TryFrom<u16>`.
macro_rules! opcodes {
    ($(#[$meta:meta])* $name:ident { $($(#[$vmeta:meta])* $variant:ident = $code:literal,)+ }) => {
        $(#[$meta])*
        #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
        #[repr(u16)]
        pub enum $name {
            $($(#[$vmeta])* $variant = $code,)+
        }

        impl $name {
            /// Every variant, in ascending opcode order.
            pub const ALL: &'static [Self] = &[$(Self::$variant,)+];

            /// The wire opcode (provenance bit clear).
            #[must_use]
            pub const fn code(self) -> u16 {
                self as u16
            }

            /// The variant for a wire opcode, or `None` for one not named here.
            #[must_use]
            pub const fn from_code(code: u16) -> Option<Self> {
                match code {
                    $($code => Some(Self::$variant),)+
                    _ => None,
                }
            }

            /// The message name: the variant's.
            #[must_use]
            pub const fn name(self) -> &'static str {
                match self {
                    $(Self::$variant => stringify!($variant),)+
                }
            }
        }

        impl TryFrom<u16> for $name {
            type Error = UnknownOpcode;

            fn try_from(code: u16) -> Result<Self, UnknownOpcode> {
                Self::from_code(code).ok_or(UnknownOpcode(code))
            }
        }

        impl From<$name> for u16 {
            fn from(op: $name) -> Self {
                op.code()
            }
        }
    };
}

opcodes! {
    /// A server-to-client opcode Eden acts on or types. Variant = message
    /// name (`RECV_TABLE`'s `name`).
    StocOpcode {
        /// A partner asks to trade.
        Request = 0,
        /// The `Ack` message.
        Ack = 1,
        /// The partner's item count.
        Status = 2,
        /// The partner's gold.
        FinalizeReview = 3,
        /// One of the partner's items.
        ItemReview = 4,
        /// The `PartnerAccepted` message.
        PartnerAccepted = 5,
        /// The `PartnerConfirmed` message.
        PartnerConfirmed = 6,
        /// The `PartnerRevokedConfirm` message.
        PartnerRevokedConfirm = 7,
        /// The `PartnerRevokedSubmit` message.
        PartnerRevokedSubmit = 8,
        /// The `Execute` message.
        Execute = 9,
        /// The `ErrorResponse` message.
        ErrorResponse = 10,
        /// The first reason sticks (`397 Disconnect` is the other message the
        /// game names so).
        GameCmdDisconnect = 11,
        /// Answered with `CtoS 9`.
        PingRequest = 12,
        /// The `PingResult` message.
        PingResult = 13,
        /// The `SendText` message.
        SendText = 14,
        /// The `Feature` message.
        Feature = 15,
        /// The `LockedHero` message.
        LockedHero = 16,
        /// The `LockedItem` message.
        LockedItem = 17,
        /// The `LockedSkill` message.
        LockedSkill = 18,
        /// The `PromotionEnd` message.
        PromotionEnd = 19,
        /// The `PromotionInit` message.
        PromotionInit = 20,
        /// `184` is the other `PromotionUpdate`.
        AccountPromotionUpdate = 21,
        /// The `PromotionWarning` message.
        PromotionWarning = 22,
        /// The `UnlockedHero` message.
        UnlockedHero = 23,
        /// The `UnlockedHeroInit` message.
        UnlockedHeroInit = 24,
        /// The `UnlockedItem` message.
        UnlockedItem = 25,
        /// The `UnlockedItemInit` message.
        UnlockedItemInit = 26,
        /// The `UnlockedItemInitFinalize` message.
        UnlockedItemInitFinalize = 27,
        /// The `UnlockedSkill` message.
        UnlockedSkill = 28,
        /// The **account's** unlocked skills (not 219).
        UnlockedSkillInit = 29,
        /// The instance clock advances.
        Advance = 30,
        /// The instance clock is seeded.
        Connect = 31,
        /// The `Create` message.
        Create = 32,
        /// The `Destroy` message.
        Destroy = 33,
        /// `{agent, flags}` — the player's controlled agent (the view's viewpoint
        /// agent).
        Reporter = 34,
        /// A position-sync check (logs only).
        SyncCheck = 35,
        /// The `UpdateClass` message.
        UpdateClass = 36,
        /// The `UpdateDirection` message.
        UpdateDirection = 37,
        /// The `UpdateFlags` message.
        UpdateFlags = 38,
        /// The `UpdateMaxSpeed` message.
        UpdateMaxSpeed = 39,
        /// The `UpdateMoveAbort` message.
        UpdateMoveAbort = 40,
        /// The `UpdateMovePath` message.
        UpdateMovePath = 41,
        /// The `UpdateMoveTarget` message.
        UpdateMoveTarget = 42,
        /// The `UpdateMoveType` message.
        UpdateMoveType = 43,
        /// The `UpdatePoint` message.
        UpdatePoint = 44,
        /// The `UpdateRotateAbort` message.
        UpdateRotateAbort = 45,
        /// The `UpdateRotation` message.
        UpdateRotation = 46,
        /// The `UpdateTeamToken` message.
        UpdateTeamToken = 47,
        /// The `AcctNameData` message.
        AcctNameData = 48,
        /// The `AcctNameDataUpdateName` message.
        AcctNameDataUpdateName = 49,
        /// The `AcctNameDataUpdateStats` message.
        AcctNameDataUpdateStats = 50,
        /// The `Announcement` message.
        Announcement = 51,
        /// `{u16 player, agent}`, a call's ring on the compass.
        AssistRequest = 52,
        /// The `AttackInterval` message.
        AttackInterval = 53,
        /// The `AttribAck` message.
        AttribAck = 54,
        /// The `AttribInit` message.
        AttribInit = 55,
        /// The `AttribPointsAvail` message.
        AttribPointsAvail = 56,
        /// The `AttribPointsTotal` message.
        AttribPointsTotal = 57,
        /// The `Attribs` message.
        Attribs = 58,
        /// The `AttribUpdate` message.
        AttribUpdate = 59,
        /// The `BadgeUpdate` message.
        BadgeUpdate = 60,
        /// The `Banner` message.
        Banner = 61,
        /// The `BlankAgent` message.
        BlankAgent = 62,
        /// The `BuffSourceAdd` message.
        BuffSourceAdd = 63,
        /// The `BuffSourceRemove` message.
        BuffSourceRemove = 64,
        /// The `BuffTargetAdd` message.
        BuffTargetAdd = 65,
        /// The `BuffTargetAddTimed` message.
        BuffTargetAddTimed = 66,
        /// The `BuffTargetExtendTimed` message.
        BuffTargetExtendTimed = 67,
        /// The `BuffTargetRemove` message.
        BuffTargetRemove = 68,
        /// The `CameraShake` message.
        CameraShake = 69,
        /// The `CameraShakeAgent` message.
        CameraShakeAgent = 70,
        /// The `CameraShakePoint` message.
        CameraShakePoint = 71,
        /// The `CapeVisUpdate` message.
        CapeVisUpdate = 72,
        /// The `ChallengeAdd` message.
        ChallengeAdd = 73,
        /// Completed, then removed.
        ChallengeComplete = 74,
        /// The completed-challenge bits.
        ChallengeCompletedBits = 75,
        /// The description.
        ChallengeDesc = 76,
        /// The `ChallengeEarned` message.
        ChallengeEarned = 77,
        /// The `ChallengeMissionReward` message.
        ChallengeMissionReward = 78,
        /// The login / zone list.
        ChallengeListData = 80,
        /// The `ChallengePoint` message.
        ChallengePoint = 81,
        /// The `ChallengeRemove` message.
        ChallengeRemove = 82,
        /// The `ChallengeSelect` message.
        ChallengeSelect = 83,
        /// The `ChallengeStatus` message.
        ChallengeStatus = 84,
        /// The `ClassMonster` message.
        ClassMonster = 86,
        /// The `ClassMonsterComposite` message.
        ClassMonsterComposite = 87,
        /// The `ClassObserver` message.
        ClassObserver = 88,
        /// The `ClassPlayer` message.
        ClassPlayer = 89,
        /// The `ClassPlayerBlank` message.
        ClassPlayerBlank = 90,
        /// The character's flag word (bit `2` opens bar edits outside an outpost).
        ClientFlags = 91,
        /// The `ComboState` message.
        ComboState = 92,
        /// A chat text chunk.
        CommData = 93,
        /// Finalize, player slot (0 = system).
        CommFinalize = 94,
        /// Finalize, agent + name.
        CommFinalizeChatAgent = 95,
        /// Finalize, name + guild tag.
        CommFinalizeChatExternal = 96,
        /// Finalize, player slot.
        CommFinalizeChatPlayer = 97,
        /// A hero's AI mode (the echo of `CtoS 21`).
        CommandAiMode = 98,
        /// The echo of `CtoS 22`.
        CommandAiPriorityTarget = 99,
        /// A hero slot's AI bit.
        CommandHotKeyDisableAi = 100,
        /// All eight.
        CommandHotKeyDisableAiBits = 101,
        /// A hero's flag point.
        CommandMoveToPoint = 102,
        /// The all-party flag point.
        CommandMoveToPointParty = 103,
        /// By skill, not slot.
        CommandSkillPrioritize = 104,
        /// The `CommandSkillUnprioritize` message.
        CommandSkillUnprioritize = 105,
        /// The `DownloadFile` message.
        DownloadFile = 106,
        /// The `DrinkingIntoxication` message.
        DrinkingIntoxication = 107,
        /// The `DungeonReward` message.
        DungeonReward = 108,
        /// The `EquipInitMonster` message.
        EquipInitMonster = 109,
        /// The `EquipInitPlayer` message.
        EquipInitPlayer = 110,
        /// The `EquipUpdate` message.
        EquipUpdate = 111,
        /// Whether the character may play hard mode at all.
        HardModeIsAllowed = 112,
        /// The `HenchmanAgent` message.
        HenchmanAgent = 113,
        /// `{hero, agent, inventory, ai mode}`; the inventory is the hero's.
        HeroActivate = 114,
        /// The `HeroDataAdd` message.
        HeroDataAdd = 115,
        /// The same row, with the mercenary half.
        HeroDataAddMercenary = 116,
        /// The `HeroDeactivate` message.
        HeroDeactivate = 117,
        /// The `HeroDisable` message.
        HeroDisable = 118,
        /// The `HeroEnable` message.
        HeroEnable = 119,
        /// The `HeroList` message.
        HeroList = 120,
        /// The `HeroModelUpdate` message.
        HeroModelUpdate = 121,
        /// The `Hint` message.
        Hint = 122,
        /// The `HintCancel` message.
        HintCancel = 123,
        /// The `HomeChapter` message.
        HomeChapter = 124,
        /// The `InventoryId` message.
        InventoryId = 125,
        /// One NPC dialog option.
        InteractButton = 126,
        /// A body chunk, appended.
        InteractData = 128,
        /// The dialog opens (mode 1).
        InteractFinalize = 129,
        /// The `InteractPlaceSkill` message.
        InteractPlaceSkill = 130,
        /// A client feature to open (kind 0: Xunlai storage).
        InteractUi = 131,
        /// Shared with `215`.
        ItemList = 132,
        /// The `ItemListFinalize` message.
        ItemListFinalize = 133,
        /// The `ItemValueListFinalize` message.
        ItemValueListFinalize = 134,
        /// The `MannequinCreate` message.
        MannequinCreate = 135,
        /// The `MannequinReset` message.
        MannequinReset = 136,
        /// The `MannequinSetPosition` message.
        MannequinSetPosition = 137,
        /// A chunk of the compressed exploration bits.
        MapInit = 138,
        /// The grid's cells and the compressed size.
        MapInitStart = 139,
        /// One cell explored, with a radius (three fields).
        MapUpdate = 140,
        /// A `CharMarker`.
        MarkerAdd = 141,
        /// The `MarkerRemove` message.
        MarkerRemove = 142,
        /// The `MarkerSetIconColor` message.
        MarkerSetIconColor = 143,
        /// The `MarkerSetIconFile` message.
        MarkerSetIconFile = 144,
        /// A compass stroke fragment relayed.
        MinimapDraw = 145,
        /// A server ping.
        MinimapPing = 146,
        /// The `MinionCount` message.
        MinionCount = 147,
        /// Five mission bit arrays (primary, secondary, HM primary, HM secondary, unlocked).
        MissionBitsInit = 148,
        /// The `MissionComplete` message.
        MissionComplete = 149,
        /// The `MissionReward` message.
        MissionReward = 150,
        /// The `MissionRewardMedalFinalize` message.
        MissionRewardMedalFinalize = 151,
        /// The `MissionRewardMedalList` message.
        MissionRewardMedalList = 152,
        /// The `MissionUnlock` message.
        MissionUnlock = 153,
        /// The `MonsterUniqueAdj` message.
        MonsterUniqueAdj = 154,
        /// The `MonsterUniqueName` message.
        MonsterUniqueName = 155,
        /// `{agent, u32 percent}`, per party member.
        MoralePercent = 156,
        /// The `NotifyCapEnergy` message.
        NotifyCapEnergy = 157,
        /// A speech bubble.
        NotifyDialogue = 158,
        /// `{notify id, agent, value}`.
        NotifyDword = 159,
        /// `{notify id, agent, src, value}`.
        NotifyDwordSrc = 160,
        /// The `NotifyEffectPoint` message.
        NotifyEffectPoint = 161,
        /// The `NotifyFloat` message.
        NotifyFloat = 162,
        /// The `NotifyFloatSrc` message.
        NotifyFloatSrc = 163,
        /// The `NotifyLaunchPoint` message.
        NotifyLaunchPoint = 164,
        /// The `NotifyMonolog` message.
        NotifyMonolog = 165,
        /// The `NotifyProfessions` message.
        NotifyProfessions = 166,
        /// The `NotifyProjectileLand` message.
        NotifyProjectileLand = 167,
        /// The `NotifySoundPoint` message.
        NotifySoundPoint = 168,
        /// The `NotifySoundVocal` message.
        NotifySoundVocal = 169,
        /// The `NotifyTeamDisplay` message.
        NotifyTeamDisplay = 170,
        /// The `ObserverInitialize` message.
        ObserverInitialize = 171,
        /// The `ObserverViewpointAgent` message.
        ObserverViewpointAgent = 172,
        /// The `ObserverViewpointMarker` message.
        ObserverViewpointMarker = 173,
        /// The `OverrideClass` message.
        OverrideClass = 174,
        /// The `OverrideName` message.
        OverrideName = 175,
        /// The `PartyInfo` message.
        PartyInfo = 176,
        /// The `PlayerParty` message.
        PlayerParty = 177,
        /// The `PetAdd` message.
        PetAdd = 178,
        /// The `PetRemove` message.
        PetRemove = 179,
        /// The `PetRename` message.
        PetRename = 180,
        /// The `Prefs` message.
        Prefs = 181,
        /// The `ProfessionSecondaryBits` message.
        ProfessionSecondaryBits = 182,
        /// The `Professions` message.
        Professions = 183,
        /// The name `21` has too.
        PromotionUpdate = 184,
        /// A Mission Goals blurb.
        QuestBlurb = 185,
        /// The blurbs cleared.
        QuestBlurbsClear = 186,
        /// A Mission Goals goal added.
        QuestGoalAdd = 187,
        /// A Mission Goals goal completed.
        QuestGoalComplete = 188,
        /// A Mission Goals goal updated.
        QuestGoalUpdate = 189,
        /// The `ReloadPlayerComposite` message.
        ReloadPlayerComposite = 190,
        /// The `ScoreData` message.
        ScoreData = 191,
        /// The `ScoreSummary` message.
        ScoreSummary = 192,
        /// The `ScoreTeamInit` message.
        ScoreTeamInit = 193,
        /// The `ScoreTeamUpdate` message.
        ScoreTeamUpdate = 194,
        /// The `ServiceBasic` message.
        ServiceBasic = 195,
        /// The `ServiceBegin` message.
        ServiceBegin = 196,
        /// The `ServiceCollect` message.
        ServiceCollect = 197,
        /// The `ServiceError` message.
        ServiceError = 198,
        /// The `ServiceFee` message.
        ServiceFee = 199,
        /// The `ServiceGuildAddService` message.
        ServiceGuildAddService = 200,
        /// The `ServiceGuildAdjustFaction` message.
        ServiceGuildAdjustFaction = 201,
        /// The `ServiceInventory` message.
        ServiceInventory = 202,
        /// The `ServiceLearnSkill` message.
        ServiceLearnSkill = 203,
        /// The `ServiceSuccess` message.
        ServiceSuccess = 204,
        /// The `ServiceTrade` message.
        ServiceTrade = 205,
        /// The `ServiceUnlockUpdate` message.
        ServiceUnlockUpdate = 206,
        /// The `SkillAdrenalineBoost` message.
        SkillAdrenalineBoost = 207,
        /// The `SkillAdrenalineClear` message.
        SkillAdrenalineClear = 208,
        /// The `SkillAdrenalineSet` message.
        SkillAdrenalineSet = 209,
        /// The `SkillAdrenalineSpend` message.
        SkillAdrenalineSpend = 210,
        /// The `SkillAllAvailableBits` message.
        SkillAllAvailableBits = 211,
        /// The `SkillCaptureBegin` message.
        SkillCaptureBegin = 212,
        /// The `SkillCaptureCancel` message.
        SkillCaptureCancel = 213,
        /// The `SkillCaptureComplete` message.
        SkillCaptureComplete = 214,
        /// The `SkillCaptureSkillList` message.
        SkillCaptureSkillList = 215,
        /// Shared with `249`.
        SkillCaptureBossList = 216,
        /// One bar slot.
        SkillHotKey = 217,
        /// A whole bar.
        SkillHotKeys = 218,
        /// The **character's** learned skills (not 29).
        SkillInventory = 219,
        /// A skill learned.
        SkillInventoryAdd = 220,
        /// The `SkillInventoryCount` message.
        SkillInventoryCount = 221,
        /// The `SkillInventoryRemove` message.
        SkillInventoryRemove = 222,
        /// The `SkillInventorySetSeal` message.
        SkillInventorySetSeal = 223,
        /// A trainer's list.
        SkillList = 224,
        /// The `SkillListFinalize` message.
        SkillListFinalize = 225,
        /// The `SkillOrderCancel` message.
        SkillOrderCancel = 226,
        /// The `SkillOrderComplete` message.
        SkillOrderComplete = 227,
        /// The `SkillOrderIssue` message.
        SkillOrderIssue = 228,
        /// The `SkillRecharge` message.
        SkillRecharge = 229,
        /// The `SkillRechargeComplete` message.
        SkillRechargeComplete = 230,
        /// The `SkillRechargePerm` message.
        SkillRechargePerm = 231,
        /// The `SkillRechargeSet` message.
        SkillRechargeSet = 232,
        /// The player's 15 stat values, absolute.
        StatInit = 233,
        /// The `StatGothPointsAvailMax` message.
        StatGothPointsAvailMax = 234,
        /// The `StatNomadPointsAvailMax` message.
        StatNomadPointsAvailMax = 235,
        /// The `StatRewardPointsAvailMax` message.
        StatRewardPointsAvailMax = 236,
        /// The `StatImperialPointsAvailMax` message.
        StatImperialPointsAvailMax = 237,
        /// `{stat, delta}`, a **delta**.
        StatUpdate = 238,
        /// `{value, mask}` into the player's equipment visibility bits.
        StatVisUpdate = 239,
        /// An agent's status word.
        StatusInit = 240,
        /// The `StatusUpdate` message.
        StatusUpdate = 241,
        /// — **not** the load-complete edge.
        TeamToken = 242,
        /// The `TitleTier` message.
        TitleTier = 243,
        /// A player's displayed tier.
        TitleTierSelected = 244,
        /// The `TitleUpdateFast` message.
        TitleUpdateFast = 245,
        /// The `TitleUpdateFull` message.
        TitleUpdateFull = 246,
        /// The `TradeQuote` message.
        TradeQuote = 247,
        /// The `UnreportAgent` message.
        UnreportAgent = 248,
        /// The `ValueList` message.
        ValueList = 249,
        /// The vanquished-area bits.
        VanquishBitsInit = 250,
        /// The `VanquishMission` message.
        VanquishMission = 251,
        /// The `VanquishStatus` message.
        VanquishStatus = 252,
        /// The `VoteBegin` message.
        VoteBegin = 253,
        /// The script ends at once.
        Abort = 254,
        /// `{u8, u8}`, the skip count once the script started.
        AbortStatus = 255,
        /// `{u8 chain}`.
        ActivateChain = 256,
        /// An empty script for a client arriving mid-cinematic.
        AlreadyPlaying = 257,
        /// A character token's agent and display name.
        LabelCharacter = 258,
        /// Playback starts.
        Play = 259,
        /// A script chunk; a zero count builds the script.
        Script = 260,
        /// End once the generic events have played out.
        Terminate = 261,
        /// A sent chat message the game server could not deliver (ring index).
        Undelivered = 262,
        /// A gadget class's row and its encoded name.
        Class = 263,
        /// The class is invisible.
        ClassInvisible = 264,
        /// The `ConfirmQuery` message.
        ConfirmQuery = 265,
        /// A gadget dialog option (the NPC `126`'s twin).
        InfoButton = 266,
        /// A gadget dialog body chunk.
        InfoData = 267,
        /// The dialog opens (mode 0).
        InfoFinalize = 268,
        /// The `LaunchBegin` message.
        LaunchBegin = 269,
        /// `{u16 tag, u8, u32}` — a prop's animation
        /// (a door: `{tag, 0x10, 2}`).
        PropAnimation = 270,
        /// The `PropColor` message.
        PropColor = 271,
        /// The `PropTeam` message.
        PropTeam = 272,
        /// `{u16 tag, state, changedMask}`: a prop's state.
        PropState = 273,
        /// The `SetColor` message.
        SetColor = 274,
        /// A gadget agent's own encoded name, which wins over its class's.
        SetName = 275,
        /// The `SetTeam` message.
        SetTeam = 276,
        /// The `State` message.
        State = 277,
        /// The `AllianceMemberAdd` message.
        AllianceMemberAdd = 278,
        /// The `AllianceMemberRemove` message.
        AllianceMemberRemove = 279,
        /// The `GuildAssign` message.
        GuildAssign = 280,
        /// The `GuildAssignNone` message.
        GuildAssignNone = 281,
        /// The `Capture` message.
        Capture = 282,
        /// `{u32:4, u32:1}`; the second is the capture boundary.
        CaptureFinalize = 283,
        /// The `DataReady` message.
        DataReady = 284,
        /// The `ClientRankUpdate` message.
        ClientRankUpdate = 285,
        /// The `EntryPoints` message.
        EntryPoints = 286,
        /// The `EventAdd` message.
        EventAdd = 287,
        /// The `GuildDataAlly` message.
        GuildDataAlly = 288,
        /// The `GuildDataFull` message.
        GuildDataFull = 289,
        /// The `GuildFaction` message.
        GuildFaction = 290,
        /// The `InviteAdd` message.
        InviteAdd = 291,
        /// The `InviteRemove` message.
        InviteRemove = 292,
        /// The `GuildLadderRank` message.
        GuildLadderRank = 293,
        /// The `GuildLevel` message.
        GuildLevel = 294,
        /// `459` is the other `MemberAdd`.
        GuildMemberAdd = 295,
        /// `464` is the other `MemberRemove`.
        GuildMemberRemove = 296,
        /// The `MemberUpdateCharName` message.
        MemberUpdateCharName = 297,
        /// The `MemberUpdateFinalize` message.
        MemberUpdateFinalize = 298,
        /// The `MemberUpdateLastActivity` message.
        MemberUpdateLastActivity = 299,
        /// The `MemberUpdateLastLogged` message.
        MemberUpdateLastLogged = 300,
        /// The `MemberUpdateRank` message.
        MemberUpdateRank = 301,
        /// The `GuildMission` message.
        GuildMission = 302,
        /// The `Motd` message.
        Motd = 303,
        /// The `GuildRating` message.
        GuildRating = 304,
        /// The `GuildReset` message.
        GuildReset = 305,
        /// The `Response` message.
        Response = 306,
        /// The `Sequence` message.
        Sequence = 307,
        /// The `GuildUpdate` message.
        GuildUpdate = 308,
        /// A ground item's loot reservation `{item, owner u16, seconds f32}`.
        Assign = 309,
        /// The `BookEnterMission` message.
        BookEnterMission = 310,
        /// The `BookOpen` message.
        BookOpen = 311,
        /// The `BookPage` message.
        BookPage = 312,
        /// An item's stack count.
        Count = 313,
        /// An item's custom name.
        Customize = 314,
        /// The `DownloadIcon` message.
        DownloadIcon = 315,
        /// `{code, value}`; code 3 is the weapon set refusal.
        Error = 316,
        /// A no-op in the client.
        Formula = 317,
        /// The mock's inventory filler.
        InventoryAdd = 318,
        /// The `InventoryAddBag` message.
        InventoryAddBag = 319,
        /// The `InventoryAddGold` message.
        InventoryAddGold = 320,
        /// The `InventoryAddGoldAccount` message.
        InventoryAddGoldAccount = 321,
        /// The `InventoryClean` message.
        InventoryClean = 322,
        /// The `InventoryCompact` message.
        InventoryCompact = 323,
        /// The `InventoryCreate` message.
        InventoryCreate = 324,
        /// The `InventoryDestroy` message.
        InventoryDestroy = 325,
        /// The `InventoryEquipBag` message.
        InventoryEquipBag = 326,
        /// A set's lead and off items.
        InventoryEquipSet = 327,
        /// The active set.
        InventoryEquipSetActivate = 328,
        /// The `InventoryGrowBag` message.
        InventoryGrowBag = 329,
        /// The `InventoryMove` message.
        InventoryMove = 331,
        /// The `InventoryMoveBag` message.
        InventoryMoveBag = 332,
        /// The `InventoryRemove` message.
        InventoryRemove = 333,
        /// The `InventoryRemoveBag` message.
        InventoryRemoveBag = 334,
        /// The `InventoryRemoveGold` message.
        InventoryRemoveGold = 335,
        /// The `InventoryRemoveGoldAccount` message.
        InventoryRemoveGoldAccount = 336,
        /// The `InventorySetBundleItem` message.
        InventorySetBundleItem = 337,
        /// The `InventorySwap` message.
        InventorySwap = 338,
        /// The `InventoryUnequipBag` message.
        InventoryUnequipBag = 339,
        /// The `LearnSkill` message.
        LearnSkill = 340,
        /// The `MarketData` message.
        MarketData = 341,
        /// The `MarketDataRemove` message.
        MarketDataRemove = 342,
        /// The `MarketItem` message.
        MarketItem = 343,
        /// The `MarketFinalize` message.
        MarketFinalize = 344,
        /// The ground item is removed on pickup and its assignment destroyed.
        Pickup = 345,
        /// The item's profession.
        Profession = 346,
        /// The `PvmItemReady` message.
        PvmItemReady = 347,
        /// The `PvpEquipSpec` message.
        PvpEquipSpec = 348,
        /// The `PvpItemReady` message.
        PvpItemReady = 349,
        /// The `ReportDetailLow` message.
        ReportDetailLow = 350,
        /// The `ReportDetailLowReset` message.
        ReportDetailLowReset = 351,
        /// The `ReportDetailHigh` message.
        ReportDetailHigh = 352,
        /// The mock's inventory filler.
        ReportDetailAll = 353,
        /// The `ReportDetailAllReset` message.
        ReportDetailAllReset = 354,
        /// The salvage session opened.
        SalvageBegin = 355,
        /// The `SalvageCancel` message.
        SalvageCancel = 356,
        /// The `SalvageEnd` message.
        SalvageEnd = 357,
        /// The `SalvageMaterial` message.
        SalvageMaterial = 358,
        /// The `SalvageRemove` message.
        SalvageRemove = 359,
        /// The `TriggerAgent` message.
        TriggerAgent = 360,
        /// The `UpgradeAdd` message.
        UpgradeAdd = 361,
        /// The `UpgradeBegin` message.
        UpgradeBegin = 362,
        /// The `UpgradeCancel` message.
        UpgradeCancel = 363,
        /// The `UpgradeEnd` message.
        UpgradeEnd = 364,
        /// The `UpgradeRemove` message.
        UpgradeRemove = 365,
        /// The `AccessRights` message.
        AccessRights = 366,
        /// The `AutoTournCatalogBatchBegin` message.
        AutoTournCatalogBatchBegin = 367,
        /// The `AutoTournCatalogBatchEnd` message.
        AutoTournCatalogBatchEnd = 368,
        /// The `AutoTournCatalogEntryAdd` message.
        AutoTournCatalogEntryAdd = 369,
        /// The `AutoTournCatalogEntryRemove` message.
        AutoTournCatalogEntryRemove = 370,
        /// The `AutoTournCatalogEntryReset` message.
        AutoTournCatalogEntryReset = 371,
        /// The `AutoTournCatalogEntryUpdate` message.
        AutoTournCatalogEntryUpdate = 372,
        /// The `AutoTournParticipateStart` message.
        AutoTournParticipateStart = 373,
        /// The `AutoTournParticipateStop` message.
        AutoTournParticipateStop = 374,
        /// The `AutoTournParticipateUpdate` message.
        AutoTournParticipateUpdate = 375,
        /// The `AutoTournPartyAdd` message.
        AutoTournPartyAdd = 376,
        /// The `AutoTournPartyFinalize` message.
        AutoTournPartyFinalize = 377,
        /// The `BannerFinalize` message.
        BannerFinalize = 378,
        /// The `BlurbFinalize` message.
        BlurbFinalize = 379,
        /// The `ChapterMask` message.
        ChapterMask = 380,
        /// The `Character` message.
        Character = 381,
        /// The objective clock is cleared.
        ClockClear = 382,
        /// The `ClockRefresh` message.
        ClockRefresh = 383,
        /// The `ClockStart` message.
        ClockStart = 384,
        /// The `ClockStop` message.
        ClockStop = 385,
        /// The `ClockUpdateText` message.
        ClockUpdateText = 386,
        /// The `ConfigFloat` message.
        ConfigFloat = 387,
        /// The `ConfigString` message.
        ConfigString = 388,
        /// The `ConfigUnsigned` message.
        ConfigUnsigned = 389,
        /// The `ConfigEnd` message.
        ConfigEnd = 390,
        /// The `ConsecutiveWins` message.
        ConsecutiveWins = 391,
        /// The `CreationComplete` message.
        CreationComplete = 392,
        /// The `CreationDataBegin` message.
        CreationDataBegin = 393,
        /// The `CreationDataEnd` message.
        CreationDataEnd = 394,
        /// The `CreationError` message.
        CreationError = 395,
        /// The `Credits` message.
        Credits = 396,
        /// Not the game command channel's disconnect, which is `StoC 11`.
        Disconnect = 397,
        /// The `EnterWorld` message.
        EnterWorld = 398,
        /// The `EnvironmentFade` message.
        EnvironmentFade = 399,
        /// The `Event` message.
        Event = 400,
        /// The `ErrorRedirect` message.
        ErrorRedirect = 401,
        /// The `FeatEntry` message.
        FeatEntry = 402,
        /// The `FeatFinalize` message.
        FeatFinalize = 403,
        /// The `LaunchError` message.
        LaunchError = 404,
        /// The `LoadMap` message.
        LoadMap = 405,
        /// The `ManifestChunk` message.
        ManifestChunk = 406,
        /// The `ManifestComplete` message.
        ManifestComplete = 407,
        /// The `ManifestPhase` message.
        ManifestPhase = 408,
        /// The `MapData` message.
        MapData = 409,
        /// The `Metrics` message.
        Metrics = 410,
        /// A music cue.
        MusicCue = 411,
        /// A notify dialog (as `468`).
        NotifyDialog = 412,
        /// The `ObserveGameListEntry` message.
        ObserveGameListEntry = 413,
        /// The `ObserveGameListFinalize` message.
        ObserveGameListFinalize = 414,
        /// The `PrefetchBatch` message.
        PrefetchBatch = 415,
        /// The `ProgressBarCreate` message.
        ProgressBarCreate = 416,
        /// The `ProgressBarDestroy` message.
        ProgressBarDestroy = 417,
        /// The `ProgressBarUpdate` message.
        ProgressBarUpdate = 418,
        /// The `ProgressBarUpdateText` message.
        ProgressBarUpdateText = 419,
        /// `409` + `381` + `405` in one, the first message of a reconnect.
        Reconnect = 420,
        /// The `Redirect` message.
        Redirect = 421,
        /// The `ScoreBoxCreate` message.
        ScoreBoxCreate = 422,
        /// The `ScoreBoxDestroy` message.
        ScoreBoxDestroy = 423,
        /// The `ScoreBoxClockStart` message.
        ScoreBoxClockStart = 424,
        /// The `ScoreBoxClockStop` message.
        ScoreBoxClockStop = 425,
        /// Fireworks.
        SpecialEvent = 426,
        /// The `StartLocation` message.
        StartLocation = 427,
        /// The `TeamPartyAccount` message.
        TeamPartyAccount = 428,
        /// The `TeamPartyBase` message.
        TeamPartyBase = 429,
        /// The `TeamPartyGuild` message.
        TeamPartyGuild = 430,
        /// The `TextData` message.
        TextData = 431,
        /// The `UpdateInstance` message.
        UpdateInstance = 432,
        /// The `UpdateSummary` message.
        UpdateSummary = 433,
        /// `309` is the other `Assign`.
        PartyAssign = 434,
        /// The `BattleListAdd` message.
        BattleListAdd = 435,
        /// The `BattleListClear` message.
        BattleListClear = 436,
        /// The `BattleListEntry` message.
        BattleListEntry = 437,
        /// The `BattleListFinalize` message.
        BattleListFinalize = 438,
        /// The `BattleListRemove` message.
        BattleListRemove = 439,
        /// The `BattleRegisterError` message.
        BattleRegisterError = 440,
        /// The `BattleRegistered` message.
        BattleRegistered = 441,
        /// The `BattleUnregistered` message.
        BattleUnregistered = 442,
        /// The redirect countdown.
        EnterCountdown = 443,
        /// `316` is the other `Error`.
        PartyError = 444,
        /// The party's global state flags.
        GlobalStateFlags = 445,
        /// The `HardMode` message.
        HardMode = 446,
        /// The `HenchmanAdd` message.
        HenchmanAdd = 447,
        /// The `HenchmanRemove` message.
        HenchmanRemove = 448,
        /// The `HenchmanRemoveAll` message.
        HenchmanRemoveAll = 449,
        /// The `HeroAdd` message.
        HeroAdd = 450,
        /// The `HeroRemove` message.
        HeroRemove = 451,
        /// The `InvitationSent` message.
        InvitationSent = 452,
        /// The `InvitationReceived` message.
        InvitationReceived = 453,
        /// The `InvitationCancelSent` message.
        InvitationCancelSent = 454,
        /// The `InvitationCancelReceived` message.
        InvitationCancelReceived = 455,
        /// The `InvitationDeclineSent` message.
        InvitationDeclineSent = 456,
        /// The `InvitationDeclineReceived` message.
        InvitationDeclineReceived = 457,
        /// The `Leadership` message.
        Leadership = 458,
        /// The `MemberAdd` message.
        MemberAdd = 459,
        /// Clears player flag `0x4`.
        MemberConnectSoft = 460,
        /// Sets player flag `0x4`.
        MemberDisconnectSoft = 461,
        /// Sets player flag `0x1`.
        MemberEnterWorld = 462,
        /// Clears player flag `0x1`.
        MemberLeaveWorld = 463,
        /// The `MemberRemove` message.
        MemberRemove = 464,
        /// The `MemberSignal` message.
        MemberSignal = 465,
        /// The `MembershipBegin` message.
        MembershipBegin = 466,
        /// The `MembershipEnd` message.
        MembershipEnd = 467,
        /// A notify dialog (`412` is the other `NotifyDialog`).
        PartyNotifyDialog = 468,
        /// The `PartiesComplete` message.
        PartiesComplete = 469,
        /// The `RedirectCancelError` message.
        RedirectCancelError = 470,
        /// The `RedirectList` message.
        RedirectList = 471,
        /// The `RedirectOffer` message.
        RedirectOffer = 472,
        /// The `RedirectState` message.
        RedirectState = 473,
        /// The `ReservationUpdate` message.
        ReservationUpdate = 475,
        /// The `SearchInvitationAdd` message.
        SearchInvitationAdd = 476,
        /// The `SearchInvitationRemove` message.
        SearchInvitationRemove = 477,
        /// The `SearchPartyAdd` message.
        SearchPartyAdd = 478,
        /// The `SearchPartyClient` message.
        SearchPartyClient = 479,
        /// The `SearchPartyRemove` message.
        SearchPartyRemove = 480,
        /// The `SearchPartyUpdateCount` message.
        SearchPartyUpdateCount = 481,
        /// The `SearchPartyUpdateMode` message.
        SearchPartyUpdateMode = 482,
        /// The `SelectError` message.
        SelectError = 483,
        /// The `SelectMessage` message.
        SelectMessage = 484,
        /// The mission entry warning.
        SelectWarning = 485,
        /// The `PartyWarning` message.
        PartyWarning = 486,
    }
}

opcodes! {
    /// A client-to-server opcode Eden sends, formats or its mock measures.
    /// Every variant has the client's send format, its descriptor list
    /// (`super::ctos::send_format`).
    CtosOpcode {
        /// The partner's player number.
        Accept = 0,
        /// The `Abort` message.
        Abort = 1,
        /// Item, `u8` quantity.
        OfferItem = 2,
        /// Gold.
        Submit = 3,
        /// The `RevokeConfirm` message.
        RevokeConfirm = 4,
        /// The `RevokeItem` message.
        RevokeItem = 5,
        /// The `RevokeSubmit` message.
        RevokeSubmit = 6,
        /// The `Confirm` message.
        Confirm = 7,
        /// Leave the game server: the opcode alone.
        GameLeave = 8,
        /// On the game connection, unconditionally.
        PingReply = 9,
        /// The hardware report; only the Windows client sends it.
        HardwareReport = 10,
        /// The platform report: The `PlatformReport` message.
        PlatformReport = 11,
        /// When the view stalls.
        ViewStalled = 12,
        /// Sent by the same tracker when the view recovers.
        ViewResumed = 13,
        /// `{agent, mod id, attribute}`.
        AttribDec = 14,
        /// The middle field is the pending mod's id (a free list, else a counter).
        AttribInc = 15,
        /// **Encoder only, never sent.**
        AttribSetAll = 16,
        /// The quest log's confirmed abandon.
        ChallengeAbort = 17,
        /// The description pull.
        ChallengeDesc = 18,
        /// The mission row chosen.
        ChallengeDeselect = 19,
        /// `{quest, needMarker}`.
        ChallengeSelect = 20,
        /// `{agent, mode}`.
        CommandAiMode = 21,
        /// `{agent, target}`.
        CommandAiPriorityTarget = 22,
        /// **Encoder only, never sent.**
        CommandDropBundle = 23,
        /// `{hero, slot}`. **Encoder only, never sent** (no hero bar press builds it).
        CommandHotKeyDisableAi = 25,
        /// A hero's flag, 18 wire bytes.
        CommandMoveToPoint = 26,
        /// The party flag, 14 wire bytes.
        CommandMoveToPointParty = 27,
        /// `{hero, skill, copy, target}` (the hero bar's prioritize passes the slot's skill and
        /// copy). **Encoder only, never sent** (no hero bar press builds it).
        CommandSkillPrioritizeCli = 28,
        /// `{hero, skill, copy}`. **Encoder only, never sent** (no hero bar press builds it).
        CommandSkillUnprioritizeCli = 29,
        /// Add a hero. **Encoder only, never sent.**
        HeroActivate = 30,
        /// Kick a hero. Sent: the party window's Kick on one's own hero.
        HeroDeactivate = 31,
        /// **Encoder only, never sent.**
        ObserverAutoViewpoint = 32,
        /// The upkeep monitor's alert.
        OrderAlertBuffSource = 33,
        /// **Encoder only, never sent.**
        OrderAlertBuffTarget = 34,
        /// The Ctrl-press ping, a bar call.
        OrderAlertSimple = 35,
        /// **Encoder only, never sent.**
        OrderAlertSkillUsage = 36,
        /// The weapon-set call.
        OrderAlertWielding = 37,
        /// `{agent, u8 call}`.
        OrderAttack = 38,
        /// A cast of an attack skill (skill type `0x0E`), sent by
        /// `GameSession::order_skill`.
        OrderAttackSkill = 39,
        /// No fields. Sent by Escape / "Cancel Action".
        OrderCancel = 40,
        /// From the upkeep icon's double click.

        OrderCancelBuff = 41,
        /// A compass stroke fragment.
        OrderDrawMinimap = 43,
        /// `{item, u8 quantity}`.
        OrderDrop = 44,
        /// No fields.
        OrderDropBundleItem = 46,
        /// `{amount}`.
        OrderDropGold = 47,
        /// Equip an item.
        OrderEquip = 48,
        /// `{agent, item}`, when the agent is a hero.
        OrderEquipHero = 49,
        /// The weapon bar's set request.
        OrderEquipSet = 50,
        /// Follow a living ally.
        OrderFollow = 51,
        /// **Encoder only, never sent.**
        OrderGuildAddService = 52,
        /// Sent by the faction donation page's Sign (`eden-client` `vendor::guild_faction`).
        OrderGuildAdjustFaction = 53,
        /// Sent by the Guild Registrar's Accept (`eden-client` `vendor::guild_register`).
        OrderGuildCreate = 54,
        /// **Encoder only, never sent.**
        OrderGuildSetTabard = 56,
        /// Interact: `{agent, u8 call}`.
        OrderInteract = 57,
        /// An NPC dialog's option id (mode 1).
        OrderInteractResponse = 59,
        /// **Encoder only, never sent.**
        OrderInteractSetHotKey = 60,
        /// A directional move.
        OrderMoveDir = 61,
        /// Move to a point.
        OrderMovePos = 62,
        /// Pick up: `{item agent, u8 call}`.
        OrderPickup = 63,
        /// Turning in place (two `0x404` slots carrying the floats' bits).
        OrderRotate = 64,
        /// `{agent, profession}`.
        OrderSetProfessionSecondary = 65,
        /// **Encoder only, never sent.**
        OrderSetViewpointAgent = 66,
        /// **Encoder only, never sent.**
        OrderSetViewpointMarker = 67,
        /// From the agent select.
        OrderSetViewpointPlayer = 68,
        /// **Encoder only, never sent.**
        OrderStorePrefs = 69,
        /// A skill cast, sent by `GameSession::order_skill`.
        OrderSkill = 70,
        /// The stop order.
        OrderStop = 71,
        /// **Encoder only, never sent.**
        OrderTeleport = 72,
        /// Ask a player to trade.
        OrderTrade = 73,
        /// Buy / sell, no quantities. **Encoder only, never sent.**
        OrderTransact = 74,
        /// **Encoder only, never sent.**
        OrderTransactCancel = 75,
        /// The quote / stock request. **Encoder only, never sent.**
        OrderTransactPropose = 76,
        /// With quantities. **Encoder only, never sent.**
        OrderTransactQuantity = 77,
        /// **Encoder only, never sent.**
        OrderTransactString = 78,
        /// **Encoder only, never sent.**
        OrderUnequip = 79,
        /// **Encoder only, never sent.**
        OrderUnequipHero = 80,
        /// `{gadget, u8 call}`.
        OrderUse = 81,
        /// **Encoder only, never sent.**
        OrderUseItem = 82,
        /// A gadget (or item-use) dialog's option id (mode 0).
        OrderUseResponse = 83,
        /// **Encoder only, never sent.**
        SetAppearance = 85,
        /// **Encoder only, never sent.**
        SetMercenaryHero = 86,
        /// `{value, mask}`.
        SetStatVis = 87,
        /// The `SetTitle` message.
        SetTitle = 88,
        /// **Encoder only, never sent.**
        SetTitleNone = 89,
        /// Sent by the Signet of Capture dialog's Cancel and close box (`eden-client`
        /// `skills_window::capture`).
        SkillCaptureCancel = 90,
        /// Sent by the Signet of Capture dialog's Capture.
        SkillCaptureComplete = 91,
        /// One bar slot.
        SkillSetHotKey = 92,
        /// A whole bar. **Encoder only, never sent.**
        SkillSetHotKeys = 93,
        /// Two filled slots swap.
        SkillSwapHotKeys = 94,
        /// A filled slot moves to an empty one.
        SkillSwapHotKeysBlank = 95,
        /// The `SynthSetProfession` message.
        SynthSetProfession = 96,
        /// The cinematic abort: the skip button. No fields.
        AbortRequest = 99,
        /// A chat line (`GameSession::send_chat`).
        SendText = 100,
        /// **Encoder only, never sent.**
        OrderBookEnterMission = 101,
        /// **Encoder only, never sent.**
        OrderBookPageAdd = 102,
        /// **Encoder only, never sent.**
        OrderBookPageRemove = 103,
        /// Destroy an item.
        OrderDestroy = 105,
        /// **Encoder only, never sent.**
        OrderDye = 106,
        /// `{item, u8 bagSlot + 1}`, 0 = the first free.
        OrderEquipBag = 107,
        /// A tool on an item (an identification kit: GWCA's `ITEM_IDENTIFY`).
        ItemOrderInteract = 108,
        /// Sent by the skill tome window's Learn (`eden-client` `skills_window::tome`).
        OrderLearnSkill = 109,
        /// **Encoder only, never sent.**
        OrderMarketRemove = 112,
        /// Item, bag id, slot.

        OrderMove = 114,
        /// `{u16 bag}`, the unclaimed items' accept-all. **Encoder only, never sent** (no
        /// unclaimed-items UI).
        OrderMoveAll = 115,
        /// **Encoder only, never sent.**
        OrderMoveBag = 116,
        /// Item, count, bag id, slot — the stack split.
        OrderMoveQuantity = 117,
        /// `{u16 inventory, kit, item}`.
        OrderSalvageBegin = 119,
        /// The `OrderSalvageCancel` message.
        OrderSalvageCancel = 120,
        /// The `OrderSalvageEnd` message.
        OrderSalvageEnd = 121,
        /// Take the materials.
        OrderSalvageMaterial = 122,
        /// **Encoder only, never sent.**
        OrderSalvageRemove = 123,
        /// The new character and storage gold.
        OrderTransferGold = 124,
        /// **Encoder only, never sent.**
        OrderUnequipBag = 125,
        /// Use an item.
        ItemOrderUse = 126,
        /// **Encoder only, never sent.**
        OrderUpgradeAdd = 127,
        /// **Encoder only, never sent.**
        OrderUpgradeBegin = 128,
        /// **Encoder only, never sent.**
        OrderUpgradeCancel = 129,
        /// **Encoder only, never sent.**
        OrderUpgradeEnd = 130,
        /// The `PvmItemSetColor` message.
        PvmItemSetColor = 132,
        /// **Encoder only, never sent.**
        PvpEquipSpecRequest = 133,
        /// **Encoder only, never sent.**
        PvpItemCreate = 134,
        /// Answered with `405 LoadMap`. Headquarter's `REQUEST_SPAWN` names the reply.
        AckAggregate = 136,
        /// The `AckCreationDataBegin` message.
        AckCreationDataBegin = 137,
        /// The `AckCreationDataEnd` message.
        AckCreationDataEnd = 138,
        /// The `CreateCharacter` message.
        CreateCharacter = 139,
        /// **Encoder only, never sent.**
        FailedToLoad = 140,
        /// **Encoder only, never sent.**
        FeatRequest = 141,
        /// **Encoder only, never sent.**
        ObserveGame = 142,
        /// **Encoder only, never sent.**
        ObserveGetList = 143,
        /// Answered with `242`, the agents and `398`. Headquarter: `REQUEST_PLAYERS`.
        ReadyToPlay = 144,
        /// `{text, audio}` languages. Answered with the item stream. Headquarter: `REQUEST_ITEMS`.
        RequestLanguage = 145,
        /// **Format only, per build**: its mask bound grew between builds
        /// (`super::build::SendBuild`); Eden does not send it.
        RequestPrefetchBatch = 146,
        /// The `RequestPrefetchManifest` message.
        RequestPrefetchManifest = 147,
        /// The text language, on a change in the game.
        SetLanguage = 148,
        /// **Encoder only, never sent.**
        SetAudioLanguage = 149,
        /// **Encoder only, never sent.**
        TournamentRequestParties = 150,
        /// **Encoder only, never sent.**
        BattleRegisterRequest = 152,
        /// **Encoder only, never sent.**
        BattleUnregisterRequest = 153,
        /// (assumed: `StoC 471` answers). **Encoder only, never sent.**
        GetRedirectList = 154,
        /// The party window's hard mode toggle (`{1}` is answered with `446
        /// HardMode {1}`).
        HardModeSet = 155,
        /// The party window's Accept.
        InviteAccept = 156,
        /// Kick on a sent invitation.
        InviteCancel = 157,
        /// The party window's Decline.
        InviteDecline = 158,
        /// Sent: the party window's `+` with nothing typed and an agent target.
        InviteHenchman = 159,
        /// Sent: the same with a player target.
        InviteMember = 160,
        /// `{wstr[20] name}`.
        InviteMemberByName = 161,
        /// The `Leave` message.
        Leave = 162,
        /// **Encoder only, never sent.**
        RedirectCancelRequest = 163,
        /// **Encoder only, never sent.**
        SelectBattleRequest = 164,
        /// Enter the outpost's mission — `{1}` from the button, `{0}` from the warning dialog.
        SelectMissionRequest = 165,
        /// **Encoder only, never sent.**
        SelectMissionRequestMission = 166,
        /// The defeat dialog's return (`AutoReturnOnDefeat` behind its switch, off).
        SelectOfferRequest = 167,
        /// Sent: the party window's Kick on a henchman.
        RemoveHenchman = 168,
        /// Kick a member.
        RemoveMember = 169,
        /// **Encoder only, never sent.**
        SearchBeginRequest = 170,
        /// **Encoder only, never sent.**
        SearchEndRequest = 171,
        /// **Encoder only, never sent.**
        SearchInviteAddRequest = 172,
        /// **Encoder only, never sent.**
        SearchInviteRemoveRequest = 173,
        /// **Encoder only, never sent.**
        SearchUpdateMode = 174,
        /// The ready menu.
        Signal = 175,
        /// The world map's guild-hall travel and `/tp gh`.
        TravelGuildHall = 176,
        /// `{u16 map, u8 territory, u16 district, u8 language, u8 1}`.
        TravelMission = 177,
        /// The world map's Leave Guild Hall and `/tp gh` in the hall.
        TravelMissionLogin = 178,
        /// **Encoder only, never sent.**
        RequestDemote = 179,
        /// **Encoder only, never sent.**
        RequestDesignateLeader = 180,
        /// **Encoder only, never sent.**
        RequestInvite = 181,
        /// **Encoder only, never sent.**
        RequestInviteAccept = 182,
        /// **Encoder only, never sent.**
        RequestInviteDecline = 183,
        /// **Encoder only, never sent.**
        RequestKickGuest = 184,
        /// **Encoder only, never sent.**
        RequestKickGuild = 185,
        /// **Encoder only, never sent.**
        RequestKickMember = 186,
        /// **Encoder only, never sent.**
        RequestLeaveGuild = 187,
        /// **Encoder only, never sent.**
        RequestLeaveAlliance = 188,
        /// **Encoder only, never sent.**
        RequestPromote = 189,
        /// **Encoder only, never sent.**
        RequestSetMotd = 190,
        /// **Encoder only, never sent.**
        RequestUninvite = 191,
        /// The report window's "Report".
        VoteCast = 192,
        /// `{active, secondary}` on a selection change.
        AgentSelection = 193,
    }
}

#[cfg(test)]
mod tests {
    use super::{CtosOpcode, StocOpcode, UnknownOpcode};
    use crate::game::ctos::send_format;
    use crate::game::send_table::{SendSource, find_send};
    use crate::game::table::RECV_TABLE;

    /// Every `StoC` variant is its row's own name, registered and
    /// decodable; `code`/`TryFrom` round-trip; `ALL` ascends without repeats.
    #[test]
    fn every_stoc_name_is_its_rows_name() {
        for &op in StocOpcode::ALL {
            let row = RECV_TABLE.get(usize::from(op.code())).expect("in table");
            assert_eq!(op.name(), row.name(), "StoC {}", op.code());
            assert_eq!(row.opcode, op.code());
            assert!(row.is_decodable(), "StoC {}", op.code());
            assert_eq!(StocOpcode::try_from(u16::from(op)), Ok(op));
        }
        assert!(StocOpcode::ALL.windows(2).all(|w| w[0] < w[1]));
    }

    /// Every `CtoS` variant has a send format, `send_format` knows no opcode
    /// the enum does not name, and `TryFrom` round-trips.
    #[test]
    fn every_ctos_opcode_has_a_send_format_and_nothing_else_does() {
        for &op in CtosOpcode::ALL {
            assert!(send_format(op.code()).is_some(), "CtoS {}", op.code());
            assert_eq!(CtosOpcode::try_from(u16::from(op)), Ok(op));
        }
        assert!(CtosOpcode::ALL.windows(2).all(|w| w[0] < w[1]));
        for code in 0..=u16::MAX {
            if send_format(code).is_some() {
                assert!(CtosOpcode::from_code(code).is_some(), "CtoS {code}");
            }
        }
    }

    /// Every `CtoS` variant is its `SEND_TABLE` row's name (the sender's),
    /// `send_format` is that row's list, and no variant is a
    /// row with no sender (Eden must not send those).
    #[test]
    fn every_ctos_name_is_its_send_table_row() {
        for &op in CtosOpcode::ALL {
            let row = find_send(op.code()).expect("registered");
            assert_eq!(format!("{op:?}"), row.name(), "CtoS {}", op.code());
            assert_eq!(send_format(op.code()), Some(row.fields()));
            assert_ne!(row.source(), SendSource::NoSender, "CtoS {}", op.code());
        }
    }

    /// An unnamed `u16` is an error carrying the number, in both directions,
    /// across the whole range — no panic, no default variant.
    #[test]
    fn an_unnamed_opcode_is_an_error() {
        let mut named = 0usize;
        for code in 0..=u16::MAX {
            match StocOpcode::try_from(code) {
                Ok(op) => {
                    assert_eq!(op.code(), code);
                    named += 1;
                }
                Err(e) => assert_eq!(e, UnknownOpcode(code)),
            }
            if let Err(e) = CtosOpcode::try_from(code) {
                assert_eq!(e, UnknownOpcode(code));
            }
        }
        assert_eq!(named, StocOpcode::ALL.len());
        // 79 has no registered row.
        assert_eq!(StocOpcode::try_from(79), Err(UnknownOpcode(79)));
        assert_eq!(CtosOpcode::try_from(0xFFFF), Err(UnknownOpcode(0xFFFF)));
    }
}
