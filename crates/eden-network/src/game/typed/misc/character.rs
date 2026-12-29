//! Character-block messages no Eden consumer reads yet: their
//! fields, traced as [`super::MiscMessage::Character`].
//!
//! Field names say what a field is where that is known (transaction, attribute,
//! hero, map point, …); the rest are named by position. Floats the server sends
//! in `0x404` slots (`AttackInterval`, `CameraShake*`, `ServiceInventory`) are
//! kept as bits.
//!
//! | Opcode | Message (parameters) |
//! |---|---|
//! | 48 / 49 / 50 | the account name data `(wchar_t*, u32 ×6)` / its name update / its stats update `(u32 ×6)` |
//! | 51 | `Announcement(wchar_t*)` |
//! | 53–59 | `AttackInterval(agent, float, float)`, `AttribAck(agent, u32)`, `AttribInit(agent, u32, u32)`, `AttribPoints{Avail,Total}(agent, u32)`, `Attribs(agent, n, ids*, a*, b*)` (the array cut in three runs of `n = count / 3`), `AttribUpdate(agent, attribute, int, int)` |
//! | 60 / 61 | `BadgeUpdate(u32, u32, u32)` / `Banner(wchar_t*, wchar_t*, int, colour)` |
//! | 69–72 | `CameraShake(float, float)`, `…Agent(float, float, agent)`, `…Point(float, float, MapPoint)`, `CapeVisUpdate(agent, int)` |
//! | 106–108, 113 | `DownloadFile(u32)`, `DrinkingIntoxication(u32, drink)`, `DungeonReward(u32 ×3)`, `HenchmanAgent(agent)` |
//! | 120–125 | `HeroList(transaction, n, hero record*)`, `HeroModelUpdate(hero, u32)`, `Hint(u32, wchar_t* ×3, u32 ×4, hint point)`, `HintCancel(u32)`, `HomeChapter(u32)`, `InventoryId(u32)` |
//! | 132–137 | `ItemList`, `Item{,Value}ListFinalize`, `MannequinCreate`, |
//! | | `MannequinReset(u32)`, `MannequinSetPosition(u32, [f32; 3], [f32; 2])` |
//! | 169–184 | `NotifySoundVocal(agent, u32)`, `NotifyTeamDisplay(agent, u32, u32)`, `ObserverInitialize()`, `ObserverViewpoint{Agent(agent, int),Marker(u32, int)}`, `OverrideClass(agent, u32)`, `OverrideName(wchar_t*)`, `PartyInfo(u32, u32)`, `PlayerParty(u32, u32)`, `PetAdd(pet, owner, wchar_t*, u32, u32, behaviour)`, `PetRemove(agent)`, `PetRename(agent, wchar_t*)`, `Prefs(n, u8*)`, `ProfessionSecondaryBits(agent, u32)`, `Professions(agent, profession ×2, int)`, `PromotionUpdate()` |
//! | 191–206 | `ScoreData(n, u32*)`, `ScoreSummary(u32, wchar_t*, u32, wchar_t*, u32)`, `ScoreTeam{Init,Update}(u32, u32)`, `Service{Basic(transaction, u32), Begin(agent), Collect(.., wchar_t*), Error(.., transaction error), Fee(.., u32, n, u32*), GuildAddService(.., u32, u32), GuildAdjustFaction(.., faction), Inventory(.., float), LearnSkill(..), Success(..), Trade(.., trade catalog, u32, int), UnlockUpdate(u32, u32)}` |
//! | 211–216 | `SkillAllAvailableBits(n, u8*)`, `SkillCapture{Begin(),Cancel(),Complete(u32, u32, int),SkillList(n, u32*),BossList(n, u32*)}` |
//! | 247–249, 253 | `TradeQuote(u32, u32)`, `UnreportAgent(agent)`, `ValueList(n, u32*)`, `VoteBegin(wchar_t*, int)` |
//!
//! `183 Professions` is not here: it is
//! `super::super::GameMessage::CharProfessions` (not `166`'s record).

use super::super::wire::{Value, text, u};
use super::super::{EncodedText, Reader, TypedError};
use super::{ints, words32};
use crate::game::decode::Field;
use crate::game::opcode::StocOpcode;

/// `120`'s bound: the `0x200c` repeat (32 heroes).
pub const HERO_LIST_MAX: usize = 32;
/// `58`'s bound: `0x302b` (48 `u32`s, three runs).
pub const ATTRIB_WORDS: usize = 48;
/// `181`'s bound: `0x1000b` (256 bytes).
pub const PREFS_BYTES: usize = 256;
/// `199`'s bound: `0x102b` (16 `u32`s).
pub const SERVICE_FEE_WORDS: usize = 16;

/// The `u32`-array messages, each `(n, u32*)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum WordList {
    /// `132 ItemList` (`0x102b`, 16).
    ItemList,
    /// `191 ScoreData` (`0x402b`, 64).
    ScoreData,
    /// `211 SkillAllAvailableBits` (`0x802b`, 128).
    SkillAllAvailableBits,
    /// `215 SkillCaptureSkillList` (`0x82b`, 8).
    SkillCaptureSkillList,
    /// `216 SkillCaptureBossList` (`0x42b`, 4).
    SkillCaptureBossList,
    /// `249 ValueList` (`0x102b`, 16).
    ValueList,
}

impl WordList {
    const fn opcode(self) -> StocOpcode {
        use StocOpcode as S;
        match self {
            Self::ItemList => S::ItemList,
            Self::ScoreData => S::ScoreData,
            Self::SkillAllAvailableBits => S::SkillAllAvailableBits,
            Self::SkillCaptureSkillList => S::SkillCaptureSkillList,
            Self::SkillCaptureBossList => S::SkillCaptureBossList,
            Self::ValueList => S::ValueList,
        }
    }

    /// The array's bound.
    #[must_use]
    pub const fn max(self) -> usize {
        match self {
            Self::ItemList | Self::ValueList => 16,
            Self::ScoreData => 64,
            Self::SkillAllAvailableBits => 128,
            Self::SkillCaptureSkillList => 8,
            Self::SkillCaptureBossList => 4,
        }
    }
}

/// The messages that carry only a transaction id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum TransactionEvent {
    /// `133 ItemListFinalize`.
    ItemListFinalize,
    /// `134 ItemValueListFinalize`.
    ItemValueListFinalize,
    /// `203 ServiceLearnSkill`.
    ServiceLearnSkill,
    /// `204 ServiceSuccess`.
    ServiceSuccess,
}

impl TransactionEvent {
    const fn opcode(self) -> StocOpcode {
        use StocOpcode as S;
        match self {
            Self::ItemListFinalize => S::ItemListFinalize,
            Self::ItemValueListFinalize => S::ItemValueListFinalize,
            Self::ServiceLearnSkill => S::ServiceLearnSkill,
            Self::ServiceSuccess => S::ServiceSuccess,
        }
    }
}

/// The messages with no fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum CharacterSignal {
    /// `171 ObserverInitialize`.
    ObserverInitialize,
    /// `184 PromotionUpdate`.
    PromotionUpdate,
    /// `212 SkillCaptureBegin`.
    SkillCaptureBegin,
    /// `213 SkillCaptureCancel`.
    SkillCaptureCancel,
}

impl CharacterSignal {
    const fn opcode(self) -> StocOpcode {
        use StocOpcode as S;
        match self {
            Self::ObserverInitialize => S::ObserverInitialize,
            Self::PromotionUpdate => S::PromotionUpdate,
            Self::SkillCaptureBegin => S::SkillCaptureBegin,
            Self::SkillCaptureCancel => S::SkillCaptureCancel,
        }
    }
}

/// One `120 HeroList` record (`{u16, u8, u32, u32, u8}`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeroListEntry {
    /// The hero id.
    pub hero: u16,
    /// Meaning not known.
    pub a: u8,
    /// The first word.
    pub b: u32,
    /// The second word.
    pub c: u32,
    /// Non-zero: the hero's flag is set.
    pub flag: u8,
}

/// One character-block message without a consumer.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum CharacterMisc {
    /// `48 AcctNameData`.
    AcctNameData {
        /// The coded account name (`wstr[32]`).
        name: EncodedText,
        /// The six values (meanings not known).
        stats: [u32; 6],
    },
    /// `49 AcctNameDataUpdateName`.
    AcctName {
        /// The coded account name (`wstr[32]`).
        name: EncodedText,
    },
    /// `50 AcctNameDataUpdateStats`.
    AcctStats {
        /// `48`'s six values.
        stats: [u32; 6],
    },
    /// `51 Announcement`.
    Announcement {
        /// The coded text (`wstr[64]`).
        text: EncodedText,
    },
    /// `53 AttackInterval(agent, float, float)`.
    AttackInterval {
        /// The agent.
        agent: u32,
        /// The two floats' bits.
        bits: [u32; 2],
    },
    /// `54 AttribAck` `(agent, sequence)`: the agent's oldest pending attribute change,
    /// the one `CtoS 14`/`15` sent with `sequence`, is retired and its
    /// sequence freed for reuse.
    AttribAck {
        /// The agent.
        agent: u32,
        /// The acknowledged change's sequence.
        sequence: u32,
    },
    /// `55 AttribInit(agent, u32, u32)`.
    AttribInit {
        /// The agent.
        agent: u32,
        /// The two values.
        values: [u8; 2],
    },
    /// `56 AttribPointsAvail` / `57 AttribPointsTotal`.
    AttribPoints {
        /// The agent.
        agent: u32,
        /// The points.
        points: u8,
        /// `57`, else `56`.
        total: bool,
    },
    /// `58 Attribs`: three runs of `len / 3` (ids, then two value arrays).
    Attribs {
        /// The agent.
        agent: u32,
        /// At most [`ATTRIB_WORDS`].
        words: Vec<u32>,
    },
    /// `59 AttribUpdate(agent, attribute, int, int)`.
    AttribUpdate {
        /// The agent.
        agent: u32,
        /// The attribute id.
        attribute: u8,
        /// The two values.
        values: [u8; 2],
    },
    /// `60 BadgeUpdate(u32, u32, u32)`: a player's beta-mode badges (they
    /// become `(old & !clear) | set`).
    BadgeUpdate {
        /// The player slot.
        a: u16,
        /// `[set, clear]`: the bits set, the bits cleared first.
        values: [u32; 2],
    },
    /// `61 Banner(wchar_t*, wchar_t*, int, colour)`.
    Banner {
        /// The coded title (`wstr[8]`).
        title: EncodedText,
        /// The coded text (`wstr[128]`).
        text: EncodedText,
        /// The `int`.
        flag: u8,
        /// The colour.
        color: u32,
    },
    /// `69 CameraShake` / `70 …Agent` / `71 …Point`.
    CameraShake {
        /// The two floats' bits.
        bits: [u32; 2],
        /// Where: `70`'s agent or `71`'s point.
        at: ShakeAt,
    },
    /// `72 CapeVisUpdate(agent, int)`.
    CapeVisible {
        /// The agent.
        agent: u32,
        /// Non-zero: shown.
        visible: u8,
    },
    /// `106 DownloadFile`.
    DownloadFile {
        /// The file id.
        file: u32,
    },
    /// `107 DrinkingIntoxication(u32, drink)`.
    Intoxication {
        /// The level.
        level: u8,
        /// The drink id.
        drink: u32,
    },
    /// `108 DungeonReward(u32 ×3)`.
    DungeonReward {
        /// The three values.
        values: [u32; 3],
    },
    /// `113 HenchmanAgent`.
    HenchmanAgent {
        /// The agent.
        agent: u32,
    },
    /// `120 HeroList(transaction, n, hero record*)`.
    HeroList {
        /// The transaction id.
        transaction: u8,
        /// At most [`HERO_LIST_MAX`].
        heroes: Vec<HeroListEntry>,
    },
    /// `121 HeroModelUpdate(hero, u32)`.
    HeroModel {
        /// The hero id.
        hero: u16,
        /// The model value.
        model: u32,
    },
    /// `122 Hint(u32, wchar_t* ×3, u32 ×4, hint point)`.
    Hint {
        /// The hint id.
        id: u32,
        /// The three coded texts (`wstr[8]` each).
        texts: [EncodedText; 3],
        /// The four values.
        values: [u32; 4],
        /// The hint's anchor point.
        point: u32,
    },
    /// `123 HintCancel`.
    HintCancel {
        /// The hint id.
        id: u32,
    },
    /// `124 HomeChapter`.
    HomeChapter {
        /// The chapter.
        chapter: u32,
    },
    /// `125 InventoryId`.
    InventoryId {
        /// The id.
        id: u32,
    },
    /// A `(n, u32*)` list: `132`, `191`, `211`, `215`, `216`, `249`.
    Words {
        /// Which message.
        list: WordList,
        /// At most [`WordList::max`].
        words: Vec<u32>,
    },
    /// `133`, `134`, `203`, `204`: a transaction id alone.
    Transaction {
        /// Which message.
        event: TransactionEvent,
        /// The transaction id.
        transaction: u8,
    },
    /// `135 MannequinCreate(u32 ×3, u32[5], u32[5], u32[5])`.
    MannequinCreate {
        /// The mannequin.
        id: u8,
        /// The next two values.
        values: [u32; 2],
        /// The three arrays of five (`u32`, `u16`, `u8` on the wire).
        a: [u32; 5],
        /// The second.
        b: [u16; 5],
        /// The third.
        c: [u8; 5],
    },
    /// `136 MannequinReset`.
    MannequinReset {
        /// The mannequin.
        id: u8,
    },
    /// `137 MannequinSetPosition(u32, [f32; 3], [f32; 2])`.
    MannequinPosition {
        /// The mannequin.
        id: u8,
        /// Three floats, as bits.
        position: [u32; 3],
        /// Two floats, as bits.
        facing: [u32; 2],
    },
    /// `169 NotifySoundVocal`.
    SoundVocal {
        /// The agent.
        agent: u32,
        /// The sound.
        sound: u32,
    },
    /// `170 NotifyTeamDisplay(agent, u32, u32)`.
    TeamDisplay {
        /// The agent.
        agent: u32,
        /// The two values.
        values: [u32; 2],
    },
    /// `172 ObserverViewpointAgent(agent, int)`.
    ViewpointAgent {
        /// The agent.
        agent: u32,
        /// The `int`.
        flag: u8,
    },
    /// `173 ObserverViewpointMarker(u32, int)`.
    ViewpointMarker {
        /// The marker.
        marker: u32,
        /// The `int`.
        flag: u8,
    },
    /// `174 OverrideClass(agent, u32)`.
    OverrideClass {
        /// The agent.
        agent: u32,
        /// The class.
        class: u32,
    },
    /// `175 OverrideName`.
    OverrideName {
        /// The coded name (`wstr[32]`).
        name: EncodedText,
    },
    /// `176 PartyInfo(u32, u32)`.
    PartyInfo {
        /// The party.
        party: u16,
        /// The value.
        value: u8,
    },
    /// `177 PlayerParty(u32, u32)`.
    PlayerParty {
        /// The two values.
        values: [u16; 2],
    },
    /// `178 PetAdd(pet, owner, wchar_t*, u32, u32, behaviour)`: the pet
    /// first (the agent its commands name).
    PetAdd {
        /// The pet agent.
        pet: u32,
        /// The owner agent.
        owner: u32,
        /// The coded name (`wstr[32]`).
        name: EncodedText,
        /// The two values.
        values: [u32; 2],
        /// The behaviour mode.
        mode: u32,
    },
    /// `179 PetRemove`.
    PetRemove {
        /// The pet agent.
        agent: u32,
    },
    /// `180 PetRename`.
    PetRename {
        /// The pet agent.
        agent: u32,
        /// The coded name (`wstr[32]`).
        name: EncodedText,
    },
    /// `181 Prefs(n, u8*)`.
    Prefs {
        /// At most [`PREFS_BYTES`].
        bytes: Vec<u8>,
    },
    /// `182 ProfessionSecondaryBits(agent, u32)`.
    SecondaryBits {
        /// The agent.
        agent: u32,
        /// The bits.
        bits: u32,
    },
    /// `171`, `184`, `212`, `213`: no fields.
    Signal(CharacterSignal),
    /// `192 ScoreSummary(u32, wchar_t*, u32, wchar_t*, u32)`.
    ScoreSummary {
        /// The three values, in wire order.
        values: [u32; 3],
        /// The two coded texts (`wstr[128]` each).
        texts: [EncodedText; 2],
    },
    /// `193 ScoreTeamInit` / `194 ScoreTeamUpdate`.
    ScoreTeam {
        /// The two values.
        values: [u32; 2],
        /// `194`, else `193`.
        update: bool,
    },
    /// `195 ServiceBasic(transaction, u32)`.
    ServiceBasic {
        /// The transaction id.
        transaction: u8,
        /// The value.
        value: u32,
    },
    /// `196 ServiceBegin`.
    ServiceBegin {
        /// The agent.
        agent: u32,
    },
    /// `197 ServiceCollect(transaction, wchar_t*)`.
    ServiceCollect {
        /// The transaction id.
        transaction: u8,
        /// The coded text (`wstr[122]`).
        text: EncodedText,
    },
    /// `198 ServiceError(transaction, transaction error)`.
    ServiceError {
        /// The transaction id.
        transaction: u8,
        /// The transaction error.
        error: u32,
    },
    /// `199 ServiceFee(transaction, u32, n, u32*)`.
    ServiceFee {
        /// The transaction id.
        transaction: u8,
        /// The fee.
        fee: u32,
        /// At most [`SERVICE_FEE_WORDS`].
        words: Vec<u32>,
    },
    /// `200 ServiceGuildAddService(transaction, u32, u32)`.
    ServiceGuildAdd {
        /// The transaction id.
        transaction: u8,
        /// The two values.
        values: [u32; 2],
    },
    /// `201 ServiceGuildAdjustFaction(transaction, faction)`.
    ServiceGuildFaction {
        /// The transaction id.
        transaction: u8,
        /// The faction id.
        faction: u8,
    },
    /// `202 ServiceInventory(transaction, float)`.
    ServiceInventory {
        /// The transaction id.
        transaction: u8,
        /// The float's bits.
        bits: u32,
    },
    /// `205 ServiceTrade(transaction, trade catalog, u32, int)`.
    ServiceTrade {
        /// The transaction id.
        transaction: u8,
        /// The trade catalog id.
        catalog: u32,
        /// The `u32` and the `int`.
        values: [u8; 2],
    },
    /// `206 ServiceUnlockUpdate(u32, u32)`.
    ServiceUnlock {
        /// The two values.
        values: [u32; 2],
    },
    /// `214 SkillCaptureComplete(u32, u32, int)`.
    SkillCaptureComplete {
        /// The two words.
        values: [u16; 2],
        /// The `int`.
        flag: u32,
    },
    /// `247 TradeQuote(u32, u32)`.
    TradeQuote {
        /// The two values.
        values: [u32; 2],
    },
    /// `248 UnreportAgent`.
    UnreportAgent {
        /// The agent.
        agent: u32,
    },
    /// `253 VoteBegin(wchar_t*, int)`: opens the report window.
    VoteBegin {
        /// The player's name (`wstr[32]`), plain units.
        text: EncodedText,
        /// Not 0: Leeching can be picked.
        flag: u8,
    },
}

/// Where a camera shake is centred.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShakeAt {
    /// `69 CameraShake`: the camera.
    Camera,
    /// `70 CameraShakeAgent`: an agent.
    Agent(u32),
    /// `71 CameraShakePoint`: a map point (`x`, `y` bits, plane).
    Point([u32; 2], u16),
}

impl CharacterMisc {
    /// An NPC service message: the stock and
    /// value lists (`132`, `249`), their finalizes and the service replies
    /// (`133`, `134`, `203`, `204`), `195`–`206`, `247 TradeQuote`, and
    /// `120 HeroList` (the Priest's hero page).
    #[must_use]
    pub const fn is_service(&self) -> bool {
        matches!(
            self,
            Self::HeroList { .. }
                | Self::Words {
                    list: WordList::ItemList | WordList::ValueList,
                    ..
                }
                | Self::Transaction { .. }
                | Self::ServiceBasic { .. }
                | Self::ServiceBegin { .. }
                | Self::ServiceCollect { .. }
                | Self::ServiceError { .. }
                | Self::ServiceFee { .. }
                | Self::ServiceGuildAdd { .. }
                | Self::ServiceGuildFaction { .. }
                | Self::ServiceInventory { .. }
                | Self::ServiceTrade { .. }
                | Self::ServiceUnlock { .. }
                | Self::TradeQuote { .. }
        )
    }

    /// The score history's messages (`191 ScoreData`, `193` / `194
    /// ScoreTeam*`): the Score Chart's feed (the score keeper).
    #[must_use]
    pub const fn is_score(&self) -> bool {
        matches!(
            self,
            Self::Words {
                list: WordList::ScoreData,
                ..
            } | Self::ScoreTeam { .. }
        )
    }

    /// The message `named` is, if it is one of these.
    #[allow(clippy::too_many_lines, reason = "one arm per opcode")]
    pub(super) fn read(
        named: StocOpcode,
        r: &mut Reader<'_, '_>,
    ) -> Result<Option<Self>, TypedError> {
        use StocOpcode as S;
        let words = |r: &mut Reader<'_, '_>, list: WordList| {
            Ok::<_, TypedError>(Self::Words {
                list,
                words: words32(r, list.max())?,
            })
        };
        let tx = |r: &mut Reader<'_, '_>, event: TransactionEvent| {
            Ok::<_, TypedError>(Self::Transaction {
                event,
                transaction: r.u8()?,
            })
        };
        Ok(Some(match named {
            S::AcctNameData => Self::AcctNameData {
                name: EncodedText(r.units()?),
                stats: ints(r)?,
            },
            S::AcctNameDataUpdateName => Self::AcctName {
                name: EncodedText(r.units()?),
            },
            S::AcctNameDataUpdateStats => Self::AcctStats { stats: ints(r)? },
            S::Announcement => Self::Announcement {
                text: EncodedText(r.units()?),
            },
            S::AttackInterval => Self::AttackInterval {
                agent: r.u32()?,
                bits: ints(r)?,
            },
            S::AttribAck => Self::AttribAck {
                agent: r.u32()?,
                sequence: r.u32()?,
            },
            S::AttribInit => Self::AttribInit {
                agent: r.u32()?,
                values: [r.u8()?, r.u8()?],
            },
            S::AttribPointsAvail | S::AttribPointsTotal => Self::AttribPoints {
                agent: r.u32()?,
                points: r.u8()?,
                total: named == S::AttribPointsTotal,
            },
            S::Attribs => Self::Attribs {
                agent: r.u32()?,
                words: words32(r, ATTRIB_WORDS)?,
            },
            S::AttribUpdate => Self::AttribUpdate {
                agent: r.u32()?,
                attribute: r.u8()?,
                values: [r.u8()?, r.u8()?],
            },
            S::BadgeUpdate => Self::BadgeUpdate {
                a: r.u16()?,
                values: ints(r)?,
            },
            S::Banner => Self::Banner {
                title: EncodedText(r.units()?),
                text: EncodedText(r.units()?),
                flag: r.u8()?,
                color: r.u32()?,
            },
            S::CameraShake => Self::CameraShake {
                bits: ints(r)?,
                at: ShakeAt::Camera,
            },
            S::CameraShakeAgent => Self::CameraShake {
                bits: ints(r)?,
                at: ShakeAt::Agent(r.u32()?),
            },
            S::CameraShakePoint => {
                let bits = ints(r)?;
                let xy = r.slot(8)?;
                Self::CameraShake {
                    bits,
                    at: ShakeAt::Point(dwords_at(xy), r.u16()?),
                }
            }
            S::CapeVisUpdate => Self::CapeVisible {
                agent: r.u32()?,
                visible: r.u8()?,
            },
            S::DownloadFile => Self::DownloadFile { file: r.u32()? },
            S::DrinkingIntoxication => Self::Intoxication {
                level: r.u8()?,
                drink: r.u32()?,
            },
            S::DungeonReward => Self::DungeonReward { values: ints(r)? },
            S::HenchmanAgent => Self::HenchmanAgent { agent: r.u32()? },
            S::HeroList => {
                let transaction = r.u8()?;
                let n = r.repeat()?;
                let heroes = (0..n)
                    .map(|_| {
                        Ok(HeroListEntry {
                            hero: r.u16()?,
                            a: r.u8()?,
                            b: r.u32()?,
                            c: r.u32()?,
                            flag: r.u8()?,
                        })
                    })
                    .collect::<Result<_, TypedError>>()?;
                Self::HeroList {
                    transaction,
                    heroes,
                }
            }
            S::HeroModelUpdate => Self::HeroModel {
                hero: r.u16()?,
                model: r.u32()?,
            },
            S::Hint => Self::Hint {
                id: r.u32()?,
                texts: [
                    EncodedText(r.units()?),
                    EncodedText(r.units()?),
                    EncodedText(r.units()?),
                ],
                values: ints(r)?,
                point: r.u32()?,
            },
            S::HintCancel => Self::HintCancel { id: r.u32()? },
            S::HomeChapter => Self::HomeChapter { chapter: r.u32()? },
            S::InventoryId => Self::InventoryId { id: r.u32()? },
            S::ItemList => words(r, WordList::ItemList)?,
            S::ScoreData => words(r, WordList::ScoreData)?,
            S::SkillAllAvailableBits => words(r, WordList::SkillAllAvailableBits)?,
            S::SkillCaptureSkillList => words(r, WordList::SkillCaptureSkillList)?,
            S::SkillCaptureBossList => words(r, WordList::SkillCaptureBossList)?,
            S::ValueList => words(r, WordList::ValueList)?,
            S::ItemListFinalize => tx(r, TransactionEvent::ItemListFinalize)?,
            S::ItemValueListFinalize => tx(r, TransactionEvent::ItemValueListFinalize)?,
            S::ServiceLearnSkill => tx(r, TransactionEvent::ServiceLearnSkill)?,
            S::ServiceSuccess => tx(r, TransactionEvent::ServiceSuccess)?,
            S::MannequinCreate => Self::MannequinCreate {
                id: r.u8()?,
                values: ints(r)?,
                a: ints(r)?,
                b: [r.u16()?, r.u16()?, r.u16()?, r.u16()?, r.u16()?],
                c: [r.u8()?, r.u8()?, r.u8()?, r.u8()?, r.u8()?],
            },
            S::MannequinReset => Self::MannequinReset { id: r.u8()? },
            S::MannequinSetPosition => {
                let id = r.u8()?;
                let position = dwords_at(r.slot(12)?);
                Self::MannequinPosition {
                    id,
                    position,
                    facing: dwords_at(r.slot(8)?),
                }
            }
            S::NotifySoundVocal => Self::SoundVocal {
                agent: r.u32()?,
                sound: r.u32()?,
            },
            S::NotifyTeamDisplay => Self::TeamDisplay {
                agent: r.u32()?,
                values: ints(r)?,
            },
            S::ObserverInitialize => Self::Signal(CharacterSignal::ObserverInitialize),
            S::PromotionUpdate => Self::Signal(CharacterSignal::PromotionUpdate),
            S::SkillCaptureBegin => Self::Signal(CharacterSignal::SkillCaptureBegin),
            S::SkillCaptureCancel => Self::Signal(CharacterSignal::SkillCaptureCancel),
            S::ObserverViewpointAgent => Self::ViewpointAgent {
                agent: r.u32()?,
                flag: r.u8()?,
            },
            S::ObserverViewpointMarker => Self::ViewpointMarker {
                marker: r.u32()?,
                flag: r.u8()?,
            },
            S::OverrideClass => Self::OverrideClass {
                agent: r.u32()?,
                class: r.u32()?,
            },
            S::OverrideName => Self::OverrideName {
                name: EncodedText(r.units()?),
            },
            S::PartyInfo => Self::PartyInfo {
                party: r.u16()?,
                value: r.u8()?,
            },
            S::PlayerParty => Self::PlayerParty {
                values: [r.u16()?, r.u16()?],
            },
            S::PetAdd => Self::PetAdd {
                pet: r.u32()?,
                owner: r.u32()?,
                name: EncodedText(r.units()?),
                values: ints(r)?,
                mode: r.u32()?,
            },
            S::PetRemove => Self::PetRemove { agent: r.u32()? },
            S::PetRename => Self::PetRename {
                agent: r.u32()?,
                name: EncodedText(r.units()?),
            },
            S::Prefs => Self::Prefs {
                bytes: bytes8(r, PREFS_BYTES)?,
            },
            S::ProfessionSecondaryBits => Self::SecondaryBits {
                agent: r.u32()?,
                bits: r.u32()?,
            },
            S::ScoreSummary => Self::ScoreSummary {
                values: ints(r)?,
                texts: [EncodedText(r.units()?), EncodedText(r.units()?)],
            },
            S::ScoreTeamInit | S::ScoreTeamUpdate => Self::ScoreTeam {
                values: ints(r)?,
                update: named == S::ScoreTeamUpdate,
            },
            S::ServiceBasic => Self::ServiceBasic {
                transaction: r.u8()?,
                value: r.u32()?,
            },
            S::ServiceBegin => Self::ServiceBegin { agent: r.u32()? },
            S::ServiceCollect => Self::ServiceCollect {
                transaction: r.u8()?,
                text: EncodedText(r.units()?),
            },
            S::ServiceError => Self::ServiceError {
                transaction: r.u8()?,
                error: r.u32()?,
            },
            S::ServiceFee => Self::ServiceFee {
                transaction: r.u8()?,
                fee: r.u32()?,
                words: words32(r, SERVICE_FEE_WORDS)?,
            },
            S::ServiceGuildAddService => Self::ServiceGuildAdd {
                transaction: r.u8()?,
                values: ints(r)?,
            },
            S::ServiceGuildAdjustFaction => Self::ServiceGuildFaction {
                transaction: r.u8()?,
                faction: r.u8()?,
            },
            S::ServiceInventory => Self::ServiceInventory {
                transaction: r.u8()?,
                bits: r.u32()?,
            },
            S::ServiceTrade => Self::ServiceTrade {
                transaction: r.u8()?,
                catalog: r.u32()?,
                values: [r.u8()?, r.u8()?],
            },
            S::ServiceUnlockUpdate => Self::ServiceUnlock { values: ints(r)? },
            S::SkillCaptureComplete => Self::SkillCaptureComplete {
                values: [r.u16()?, r.u16()?],
                flag: r.u32()?,
            },
            S::TradeQuote => Self::TradeQuote { values: ints(r)? },
            S::UnreportAgent => Self::UnreportAgent { agent: r.u32()? },
            S::VoteBegin => Self::VoteBegin {
                text: EncodedText(r.units()?),
                flag: r.u8()?,
            },
            _ => return Ok(None),
        }))
    }

    /// The opcode and the values in descriptor order.
    #[allow(clippy::too_many_lines, reason = "one arm per opcode")]
    pub(super) fn values(&self) -> (StocOpcode, Vec<Value>) {
        use StocOpcode as S;
        let us = |w: &[u32]| w.iter().map(|&v| u(v)).collect::<Vec<_>>();
        let arr = |w: &[u32]| Value::Array(w.iter().flat_map(|v| v.to_le_bytes()).collect());
        match self {
            Self::AcctNameData { name, stats } => {
                let mut v = vec![text(&name.0)];
                v.extend(us(stats));
                (S::AcctNameData, v)
            }
            Self::AcctName { name } => (S::AcctNameDataUpdateName, vec![text(&name.0)]),
            Self::AcctStats { stats } => (S::AcctNameDataUpdateStats, us(stats)),
            Self::Announcement { text: t } => (S::Announcement, vec![text(&t.0)]),
            Self::AttackInterval { agent, bits } => {
                let mut v = vec![u(*agent)];
                v.extend(us(bits));
                (S::AttackInterval, v)
            }
            Self::AttribAck { agent, sequence } => (S::AttribAck, vec![u(*agent), u(*sequence)]),
            Self::AttribInit {
                agent,
                values: [a, b],
            } => (S::AttribInit, vec![u(*agent), u(*a), u(*b)]),
            Self::AttribPoints {
                agent,
                points,
                total,
            } => (
                if *total {
                    S::AttribPointsTotal
                } else {
                    S::AttribPointsAvail
                },
                vec![u(*agent), u(*points)],
            ),
            Self::Attribs { agent, words } => (S::Attribs, vec![u(*agent), arr(words)]),
            Self::AttribUpdate {
                agent,
                attribute,
                values: [a, b],
            } => (
                S::AttribUpdate,
                vec![u(*agent), u(*attribute), u(*a), u(*b)],
            ),
            Self::BadgeUpdate { a, values } => {
                let mut v = vec![u(*a)];
                v.extend(us(values));
                (S::BadgeUpdate, v)
            }
            Self::Banner {
                title,
                text: t,
                flag,
                color,
            } => (
                S::Banner,
                vec![text(&title.0), text(&t.0), u(*flag), u(*color)],
            ),
            Self::CameraShake { bits, at } => {
                let mut v = us(bits);
                let op = match at {
                    ShakeAt::Camera => S::CameraShake,
                    ShakeAt::Agent(agent) => {
                        v.push(u(*agent));
                        S::CameraShakeAgent
                    }
                    ShakeAt::Point(xy, plane) => {
                        v.push(Value::C(le_bytes(*xy)));
                        v.push(u(*plane));
                        S::CameraShakePoint
                    }
                };
                (op, v)
            }
            Self::CapeVisible { agent, visible } => {
                (S::CapeVisUpdate, vec![u(*agent), u(*visible)])
            }
            Self::DownloadFile { file } => (S::DownloadFile, vec![u(*file)]),
            Self::Intoxication { level, drink } => {
                (S::DrinkingIntoxication, vec![u(*level), u(*drink)])
            }
            Self::DungeonReward { values } => (S::DungeonReward, us(values)),
            Self::HenchmanAgent { agent } => (S::HenchmanAgent, vec![u(*agent)]),
            Self::HeroList {
                transaction,
                heroes,
            } => {
                let heroes = heroes.get(..usize::from(u8::MAX)).unwrap_or(heroes);
                let mut v = vec![
                    u(*transaction),
                    Value::Repeat(u8::try_from(heroes.len()).unwrap_or(u8::MAX)),
                ];
                for h in heroes {
                    v.extend([u(h.hero), u(h.a), u(h.b), u(h.c), u(h.flag)]);
                }
                (S::HeroList, v)
            }
            Self::HeroModel { hero, model } => (S::HeroModelUpdate, vec![u(*hero), u(*model)]),
            Self::Hint {
                id,
                texts,
                values,
                point,
            } => {
                let mut v = vec![u(*id)];
                v.extend(texts.iter().map(|t| text(&t.0)));
                v.extend(us(values));
                v.push(u(*point));
                (S::Hint, v)
            }
            Self::HintCancel { id } => (S::HintCancel, vec![u(*id)]),
            Self::HomeChapter { chapter } => (S::HomeChapter, vec![u(*chapter)]),
            Self::InventoryId { id } => (S::InventoryId, vec![u(*id)]),
            Self::Words { list, words } => (list.opcode(), vec![arr(words)]),
            Self::Transaction { event, transaction } => (event.opcode(), vec![u(*transaction)]),
            Self::MannequinCreate {
                id,
                values,
                a,
                b,
                c,
            } => {
                let mut v = vec![u(*id)];
                v.extend(us(values));
                v.extend(us(a));
                v.extend(b.iter().map(|&x| u(x)));
                v.extend(c.iter().map(|&x| u(x)));
                (S::MannequinCreate, v)
            }
            Self::MannequinReset { id } => (S::MannequinReset, vec![u(*id)]),
            Self::MannequinPosition {
                id,
                position,
                facing,
            } => (
                S::MannequinSetPosition,
                vec![
                    u(*id),
                    Value::P(le_bytes(*position)),
                    Value::C(le_bytes(*facing)),
                ],
            ),
            Self::SoundVocal { agent, sound } => (S::NotifySoundVocal, vec![u(*agent), u(*sound)]),
            Self::TeamDisplay { agent, values } => {
                let mut v = vec![u(*agent)];
                v.extend(us(values));
                (S::NotifyTeamDisplay, v)
            }
            Self::Signal(signal) => (signal.opcode(), vec![]),
            Self::ViewpointAgent { agent, flag } => {
                (S::ObserverViewpointAgent, vec![u(*agent), u(*flag)])
            }
            Self::ViewpointMarker { marker, flag } => {
                (S::ObserverViewpointMarker, vec![u(*marker), u(*flag)])
            }
            Self::OverrideClass { agent, class } => (S::OverrideClass, vec![u(*agent), u(*class)]),
            Self::OverrideName { name } => (S::OverrideName, vec![text(&name.0)]),
            Self::PartyInfo { party, value } => (S::PartyInfo, vec![u(*party), u(*value)]),
            Self::PlayerParty { values: [a, b] } => (S::PlayerParty, vec![u(*a), u(*b)]),
            Self::PetAdd {
                pet,
                owner,
                name,
                values,
                mode,
            } => {
                let mut v = vec![u(*pet), u(*owner), text(&name.0)];
                v.extend(us(values));
                v.push(u(*mode));
                (S::PetAdd, v)
            }
            Self::PetRemove { agent } => (S::PetRemove, vec![u(*agent)]),
            Self::PetRename { agent, name } => (S::PetRename, vec![u(*agent), text(&name.0)]),
            Self::Prefs { bytes } => (S::Prefs, vec![Value::Array(bytes.clone())]),
            Self::SecondaryBits { agent, bits } => {
                (S::ProfessionSecondaryBits, vec![u(*agent), u(*bits)])
            }
            Self::ScoreSummary { values, texts } => {
                let mut v = us(values);
                v.extend(texts.iter().map(|t| text(&t.0)));
                (S::ScoreSummary, v)
            }
            Self::ScoreTeam { values, update } => (
                if *update {
                    S::ScoreTeamUpdate
                } else {
                    S::ScoreTeamInit
                },
                us(values),
            ),
            Self::ServiceBasic { transaction, value } => {
                (S::ServiceBasic, vec![u(*transaction), u(*value)])
            }
            Self::ServiceBegin { agent } => (S::ServiceBegin, vec![u(*agent)]),
            Self::ServiceCollect {
                transaction,
                text: t,
            } => (S::ServiceCollect, vec![u(*transaction), text(&t.0)]),
            Self::ServiceError { transaction, error } => {
                (S::ServiceError, vec![u(*transaction), u(*error)])
            }
            Self::ServiceFee {
                transaction,
                fee,
                words,
            } => (S::ServiceFee, vec![u(*transaction), u(*fee), arr(words)]),
            Self::ServiceGuildAdd {
                transaction,
                values,
            } => {
                let mut v = vec![u(*transaction)];
                v.extend(us(values));
                (S::ServiceGuildAddService, v)
            }
            Self::ServiceGuildFaction {
                transaction,
                faction,
            } => (
                S::ServiceGuildAdjustFaction,
                vec![u(*transaction), u(*faction)],
            ),
            Self::ServiceInventory { transaction, bits } => {
                (S::ServiceInventory, vec![u(*transaction), u(*bits)])
            }
            Self::ServiceTrade {
                transaction,
                catalog,
                values: [a, b],
            } => (
                S::ServiceTrade,
                vec![u(*transaction), u(*catalog), u(*a), u(*b)],
            ),
            Self::ServiceUnlock { values } => (S::ServiceUnlockUpdate, us(values)),
            Self::SkillCaptureComplete {
                values: [a, b],
                flag,
            } => (S::SkillCaptureComplete, vec![u(*a), u(*b), u(*flag)]),
            Self::TradeQuote { values } => (S::TradeQuote, us(values)),
            Self::UnreportAgent { agent } => (S::UnreportAgent, vec![u(*agent)]),
            Self::VoteBegin { text: t, flag } => (S::VoteBegin, vec![text(&t.0), u(*flag)]),
        }
    }
}

/// A vector slot's little-endian dwords.
fn dwords_at<const N: usize>(bytes: &[u8]) -> [u32; N] {
    let mut out = [0; N];
    for (v, c) in out.iter_mut().zip(bytes.as_chunks::<4>().0.iter()) {
        *v = u32::from_le_bytes(*c);
    }
    out
}

/// `N` dwords as little-endian bytes (`M = 4 · N`).
fn le_bytes<const N: usize, const M: usize>(words: [u32; N]) -> [u8; M] {
    let mut out = [0; M];
    for (slot, byte) in out
        .iter_mut()
        .zip(words.iter().flat_map(|w| w.to_le_bytes()))
    {
        *slot = byte;
    }
    out
}

/// An array of bytes of at most `max` elements.
fn bytes8(r: &mut Reader<'_, '_>, max: usize) -> Result<Vec<u8>, TypedError> {
    match r.next()? {
        Field::Array {
            elements,
            element_bytes: 1,
            ..
        } if elements.len() <= max => Ok(elements.to_vec()),
        _ => Err(r.shape()),
    }
}
