use super::{
    AutoTournEntry, BattleEntry, CharacterMisc as C, FactionPoints as F, GuildMisc as G,
    HeroListEntry, MiscMessage as M, ObserveGameEntry, ObserveTeam, PvpSpecEntry, SearchParty,
};
use crate::game::typed::GameMessage;
use crate::game::typed::tests::marked as t;

/// `base`, `base + 1`, …: distinct values that fit every integer width.
fn seq<const N: usize>(base: u32) -> [u32; N] {
    let mut out = [0; N];
    for (v, next) in out.iter_mut().zip(base..) {
        *v = next;
    }
    out
}

/// One sample per no-consumer opcode, fields distinct and every text marked.
#[allow(clippy::too_many_lines, reason = "one sample per opcode")]
pub(in crate::game::typed) fn samples() -> Vec<GameMessage> {
    [
        M::PartyError { code: 0x21 },
        M::PartyGlobalStateFlags { flags: 0x1601_0001 },
        M::NotifyDialog {
            text: t(0x1601),
            party: true,
        },
        M::NotifyDialog {
            text: t(0x160a),
            party: false,
        },
        M::ConsecutiveWins { wins: 0x1601_001e },
        M::Credits { value: 7 },
        M::ServerMetrics {
            cpu_bits: 0.25f32.to_bits(),
            value: 0x1601_001f,
        },
        M::ObserveGameEntry(ObserveGameEntry {
            game: 0x1601_0020,
            words: [0x160b, 0x160c],
            bytes: [1, 2, 3],
            teams: vec![
                ObserveTeam {
                    bytes: [4, 5, 6, 7, 8, 9, 10],
                    word: 0x160d,
                    byte: 11,
                    name: t(0x160e),
                },
                ObserveTeam {
                    bytes: [12, 13, 14, 15, 16, 17, 18],
                    word: 0x160f,
                    byte: 19,
                    name: t(0x1610),
                },
            ],
        }),
        M::ObserveGameListFinalize,
        M::PrefetchBatch {
            entries: vec![(0x1611, 0x1601_0021), (0x1612, 0x1601_0022)],
        },
        M::SpecialEvent { event: 2 },
        M::BookEnterMission { value: 0x1601_0023 },
        M::BookOpen {
            values: [0x1601_0024, 0x1601_0025],
        },
        M::BookPage {
            book: 0x1601_0026,
            page: 3,
            texts: [t(0x1613), t(0x1614), t(0x1615), t(0x1616)],
        },
        M::ItemCustomize {
            item: 0x1601_0027,
            name: t(0x1617),
        },
        M::DownloadIcon {
            value: 0x1601_0028,
            file: 0x1601_0029,
        },
        M::Formula {
            value: 0x1601_002a,
            word: 0x1618,
            byte: 4,
        },
        M::LearnSkill {
            value: 0x1601_002b,
            bytes: [5, 6],
        },
        M::MarketCost {
            item: 0x1601_002c,
            cost: Some(0x1601_002d),
        },
        M::MarketCost {
            item: 0x1601_002e,
            cost: None,
        },
        M::MarketItem {
            values: [0x1601_002f, 0x1601_0030, 0x1601_0031, 0x1601_0032],
        },
        M::MarketFinalize {
            category: 7,
            flag: 1,
        },
        M::ItemProfession {
            item: 0x1601_0033,
            profession: 8,
        },
        M::PvmItemReady {
            values: [0x1601_0034, 0x1601_0035],
        },
        M::PvpEquipSpec {
            inventory: 0x1619,
            entries: vec![
                PvpSpecEntry {
                    a: 9,
                    b: 0x161a,
                    c: 10,
                    words: [0x161b, 0x161c, 0x161d, 0x161e],
                },
                PvpSpecEntry {
                    a: 11,
                    b: 0x161f,
                    c: 12,
                    words: [0x1620, 0x1621, 0x1622, 0x1623],
                },
            ],
        },
        M::PvpItemReady {
            item: 0x1601_0036,
            old: 0x1601_0037,
        },
        M::SalvageRemove { slot: 2 },
        M::TriggerAgent {
            values: [0x1624, 0x1625],
        },
        M::GuildCapture {
            mission: 0x1626,
            bytes: [13, 14],
            value: 0x1601_0038,
            name: t(0x1627),
            tag: t(0x1628),
            tail: ([15, 16, 17, 18, 19], 0x1629, 20),
        },
        M::GuildDataReady,
        M::ClassObserver {
            value: 0x1601_0039,
            name: t(0x162a),
        },
        M::PartiesComplete,
        M::RedirectCancelError { code: 0x22 },
        M::RedirectList {
            missions: vec![0x1602, 0x1603, 0x1604],
            options: vec![
                [0x1601_0002, 0x1601_0003, 0x1601_0004],
                [0x1601_0005, 0x1601_0006, 0x1601_0007],
            ],
        },
        M::RedirectOffer,
        M::BundleItem {
            inventory: 0x1605,
            item: 0x1601_0008,
        },
        M::GameError {
            value: 0x1601_0009,
            error: 0x1601_000a,
        },
        M::GameDisconnect {
            reason: 0x1601_000b,
        },
        M::SkillUnlocked {
            skill: 0x1606,
            silent: 1,
        },
        M::ChallengeMissionReward {
            values: [0x1601_000c, 0x1601_000d, 0x1601_000e],
        },
        M::FactionMax {
            faction: F::Goth,
            max: 0x1601_000f,
        },
        M::FactionMax {
            faction: F::Nomad,
            max: 0x1601_0010,
        },
        M::FactionMax {
            faction: F::Reward,
            max: 0x1601_0011,
        },
        M::FactionMax {
            faction: F::Imperial,
            max: 0x1601_0012,
        },
        M::VanquishStatus {
            killed: 0x1601_0013,
            active: 0x1601_0014,
        },
        M::GadgetClassInvisible { class: 0x1601_0015 },
        M::GadgetConfirmQuery {
            agent: 0x1601_0016,
            text: t(0x1607),
        },
        M::GadgetLaunchBegin { agent: 0x1601_0017 },
        M::PropColor {
            tag: 0x1608,
            color: 5,
        },
        M::PropTeam {
            tag: 0x1609,
            team: 0x1601_0018,
        },
        M::GadgetColor {
            agent: 0x1601_0019,
            color: 6,
        },
        M::GadgetTeam {
            agent: 0x1601_001a,
            team: 0x1601_001b,
        },
        M::GadgetState {
            agent: 0x1601_001c,
            state: 0x1601_001d,
        },
        M::PartyAssign {
            party: 0x1701,
            flag: 1,
        },
        M::BattleListEntry {
            entry: BattleEntry {
                id: 3,
                kind: 6,
                name: t(0x1702),
                values: (0x1701_0001, 7, 0x1701_0002),
            },
            add: true,
        },
        M::BattleListEntry {
            entry: BattleEntry {
                id: 4,
                kind: 2,
                name: t(0x1703),
                values: (0x1701_0003, 8, 0x1701_0004),
            },
            add: false,
        },
        M::BattleListClear,
        M::BattleListFinalize,
        M::BattleListRemove { id: 5 },
        M::BattleRegisterError { code: 0x22 },
        M::BattleRegistered,
        M::BattleUnregistered,
        M::ReservationUpdate {
            party: 0x1704,
            value: 9,
        },
        M::SearchInvitation {
            from: 0x1705,
            to: 0x1706,
            added: true,
        },
        M::SearchInvitation {
            from: 0x1707,
            to: 0x1708,
            added: false,
        },
        M::SearchParty(SearchParty {
            id: 0x1709,
            district: 0x170a,
            language: 1,
            party_size: 2,
            hero_count: 3,
            mode: 4,
            hard_mode: 5,
            message: t(0x170b),
            leader: t(0x170c),
            professions: [6, 7],
            level: 20,
            timestamp: 0x1701_0005,
        }),
        M::SearchPartyClient { id: 0x170d },
        M::SearchPartyRemove { id: 0x170e },
        M::SearchPartyCount {
            id: 0x170f,
            party_size: 8,
            hero_count: 9,
        },
        M::SearchPartyMode {
            id: 0x1710,
            mode: 10,
            hard_mode: 11,
        },
        M::SelectError { code: 0x23 },
        M::SelectMessage { text: t(0x1711) },
        M::PartyWarning { warning: 12 },
        M::AccessRights { rights: 5 },
        M::AutoTournCatalogBatch { end: false },
        M::AutoTournCatalogBatch { end: true },
        M::AutoTournEntry {
            entry: AutoTournEntry {
                id: 0x1701_0006,
                values: seq(20),
            },
            update: false,
        },
        M::AutoTournEntry {
            entry: AutoTournEntry {
                id: 0x1701_0007,
                values: seq(50),
            },
            update: true,
        },
        M::AutoTournEntryRemove { id: 0x1701_0008 },
        M::AutoTournEntryReset { id: 0x1701_0009 },
        M::AutoTournParticipate {
            id: 0x1701_000a,
            sub: 0x1712,
            state: 2,
            name: t(0x1713),
            update: false,
        },
        M::AutoTournParticipate {
            id: 0x1701_000b,
            sub: 0x1714,
            state: 3,
            name: t(0x1715),
            update: true,
        },
        M::AutoTournParticipateStop {
            id: 0x1701_000c,
            sub: 0x1716,
        },
        M::AutoTournParty {
            party: 0x1717,
            name: t(0x1718),
            tag: t(0x1719),
            values: seq(80),
        },
        M::AutoTournPartyFinalize {
            id: 0x1701_000d,
            group: 0x171a,
            value: 13,
        },
        M::MissionBanner { style: 1 },
        M::MissionBlurb,
        M::MissionTextData { text: t(0x171b) },
        M::TeamPartyAccount {
            a: 0x171c,
            values: [0x1701_000e, 0x1701_000f],
            name: t(0x171d),
        },
        M::TeamPartyBase {
            a: 0x171e,
            b: 0x1701_0010,
            c: 14,
            color: 15,
            territory: 16,
            name: t(0x171f),
        },
        M::TeamPartyGuild {
            a: 0x1720,
            tabard: ([17, 18, 19, 20, 21], 0x1721, 22),
            values: [0x1701_0011, 0x1701_0012],
            name: t(0x1722),
            tag: t(0x1723),
        },
        M::UpdateInstance {
            instance: 0x1701_0013,
        },
        M::UpdateSummary {
            a: 0x1724,
            b: 23,
            c: 0x1701_0014,
        },
        M::AccountFeature {
            feature: 0x1725,
            values: [0x1726, 0x1727],
        },
        M::HeroLocked { hero: 24 },
        M::ItemLocked { item: 0x1728 },
        M::SkillLocked { skill: 0x1729 },
        M::PromotionEnd { promotion: 25 },
        M::PromotionInit {
            promotion: 26,
            values: [0x1701_0015, 0x1701_0016],
        },
        M::PromotionUpdate {
            promotion: 27,
            value: 0x1701_0017,
        },
        M::PromotionWarning { text: t(0x172a) },
        M::HeroUnlocked {
            hero: 28,
            profession: 3,
            values: [0x1701_0018, 0x1701_0019],
            flag: 1,
        },
        M::HeroUnlockInit {
            words: vec![0x1701_001a, 0x1701_001b, 0x1701_001c],
        },
        M::ItemUnlocked {
            item: 0x172b,
            flag: Some(0),
            words: vec![0x1701_001d, 0x1701_001e],
        },
        M::ItemUnlocked {
            item: 0x172c,
            flag: None,
            words: vec![0x1701_001f],
        },
        M::ItemUnlockInitFinalize,
        M::UpgradeAdd {
            a: 29,
            b: 0x1701_0020,
        },
        M::UpgradeBegin {
            a: 0x172d,
            b: 0x1701_0021,
            words: vec![0x1701_0022, 0x1701_0023, 0x1701_0024],
        },
        M::UpgradeCancel,
        M::UpgradeEnd,
        M::UpgradeRemove { value: 30 },
    ]
    .into_iter()
    .chain(character().into_iter().map(M::Character))
    .chain(guild().into_iter().map(M::Guild))
    .map(GameMessage::Misc)
    .collect()
}

/// One sample per typed guild-block opcode.
fn guild() -> Vec<G> {
    use super::{GuildData, GuildKey, GuildStat as St, MemberUpdate as Mu};
    let key = |b: u8| GuildKey::new([b; 16]);
    let stat = |guild: u16, stat: St| G::Stat { guild, stat };
    vec![
        G::AllianceMemberAdd {
            guild: 0x1750,
            key: key(1),
            rank: 2,
            value: 0x1701_00c0,
        },
        G::AllianceMemberRemove { key: key(2) },
        G::Assign {
            guild: 0x1751,
            key: key(3),
            rank: 3,
        },
        G::AssignNone,
        G::ClientRank { rank: 4 },
        stat(0x1752, St::EntryPoints(0x1701_00c1)),
        stat(0x1753, St::Faction(1, 0x1701_00c2)),
        stat(0x1754, St::LadderRank(0x1701_00c3)),
        stat(0x1755, St::Level(5)),
        stat(0x1756, St::Rating(0x1701_00c4)),
        G::EventAdd {
            value: 0x1701_00c5,
            text: t(0x1757),
        },
        G::Data {
            data: GuildData {
                guild: 0x1758,
                key: key(4),
                name: t(0x1759),
                tag: t(0x175a),
                head: vec![6],
                cape: ([7, 8, 9, 10, 11], 0x175b, 12),
                tail: vec![13, 0x1701_00c6, 14],
            },
            full: false,
        },
        G::Data {
            data: GuildData {
                guild: 0x175c,
                key: key(5),
                name: t(0x175d),
                tag: t(0x175e),
                head: vec![15, 16],
                cape: ([17, 18, 19, 20, 21], 0x175f, 22),
                tail: vec![23, 0x1701_00c7, 0x1701_00c8, 0x1701_00c9, 0x1701_00ca, 24],
            },
            full: true,
        },
        G::InviteAdd {
            key: key(6),
            name: t(0x1760),
            tag: t(0x1761),
            inviter: t(0x1762),
            values: [0x1701_00cb, 0x1701_00cc],
            id: 25,
        },
        G::InviteRemove {
            key: key(7),
            id: 26,
        },
        G::MemberAdd {
            names: [t(0x1763), t(0x1764), t(0x1765)],
            note: t(0x1766),
            values: seq(0x1701_00cd),
            byte: 27,
        },
        G::MemberRemove { name: t(0x1767) },
        G::MemberUpdate(Mu::CharName(t(0x1768))),
        G::MemberUpdate(Mu::LastActivity(0x1701_00d1, t(0x1769))),
        G::MemberUpdate(Mu::LastLogged([0x1701_00d2, 0x1701_00d3])),
        G::MemberUpdate(Mu::Rank(28)),
        G::MemberUpdateFinalize { name: t(0x176a) },
        G::Mission { mission: 0x0382 },
        G::Motd {
            text: t(0x176b),
            author: t(0x176c),
        },
        G::Reset,
        G::Response {
            value: 0x1701_00d4,
            code: 29,
        },
        G::Sequence {
            sequence: 0x1701_00d5,
        },
        G::Update,
    ]
}

/// One sample per typed character-block opcode (two for the shared
/// variants).
#[allow(clippy::too_many_lines, reason = "one sample per opcode")]
fn character() -> Vec<C> {
    use super::{CharacterSignal as Sig, ShakeAt, TransactionEvent as Tx, WordList as W};
    let words = |list: W, base: u32| C::Words {
        list,
        words: vec![base, base.wrapping_add(1)],
    };
    let tx = |event: Tx, transaction: u8| C::Transaction { event, transaction };
    vec![
        C::AcctNameData {
            name: t(0x1730),
            stats: seq(0x1701_0030),
        },
        C::AcctName { name: t(0x1731) },
        C::AcctStats {
            stats: seq(0x1701_0040),
        },
        C::Announcement { text: t(0x1732) },
        C::AttackInterval {
            agent: 0x1701_0050,
            bits: [1.5f32.to_bits(), 0.25f32.to_bits()],
        },
        C::AttribAck {
            agent: 0x1701_0051,
            sequence: 0x1701_0052,
        },
        C::AttribInit {
            agent: 0x1701_0053,
            values: [31, 32],
        },
        C::AttribPoints {
            agent: 0x1701_0054,
            points: 33,
            total: false,
        },
        C::AttribPoints {
            agent: 0x1701_0055,
            points: 34,
            total: true,
        },
        C::Attribs {
            agent: 0x1701_0056,
            words: vec![1, 2, 3, 10, 11, 12],
        },
        C::AttribUpdate {
            agent: 0x1701_0057,
            attribute: 35,
            values: [36, 37],
        },
        C::BadgeUpdate {
            a: 0x1733,
            values: [0x1701_0058, 0x1701_0059],
        },
        C::Banner {
            title: t(0x1734),
            text: t(0x1735),
            flag: 1,
            color: 0xff10_2030,
        },
        C::CameraShake {
            bits: [0x1701_005a, 0x1701_005b],
            at: ShakeAt::Camera,
        },
        C::CameraShake {
            bits: [0x1701_005c, 0x1701_005d],
            at: ShakeAt::Agent(0x1701_005e),
        },
        C::CameraShake {
            bits: [0x1701_005f, 0x1701_0060],
            at: ShakeAt::Point([2.0f32.to_bits(), (-3.5f32).to_bits()], 0x1736),
        },
        C::CapeVisible {
            agent: 0x1701_0061,
            visible: 1,
        },
        C::DownloadFile { file: 0x1701_0062 },
        C::Intoxication {
            level: 38,
            drink: 0x1701_0063,
        },
        C::DungeonReward {
            values: seq(0x1701_0064),
        },
        C::HenchmanAgent { agent: 0x1701_0067 },
        C::HeroList {
            transaction: 39,
            heroes: vec![
                HeroListEntry {
                    hero: 0x1737,
                    a: 40,
                    b: 0x1701_0068,
                    c: 0x1701_0069,
                    flag: 1,
                },
                HeroListEntry {
                    hero: 0x1738,
                    a: 41,
                    b: 0x1701_006a,
                    c: 0x1701_006b,
                    flag: 0,
                },
            ],
        },
        C::HeroModel {
            hero: 0x1739,
            model: 0x1701_006c,
        },
        C::Hint {
            id: 0x1701_006d,
            texts: [t(0x173a), t(0x173b), t(0x173c)],
            values: seq(0x1701_006e),
            point: 0x1701_0072,
        },
        C::HintCancel { id: 0x1701_0073 },
        C::HomeChapter {
            chapter: 0x1701_0074,
        },
        C::InventoryId { id: 0x1701_0075 },
        words(W::ItemList, 0x1701_0076),
        words(W::ScoreData, 0x1701_0078),
        words(W::SkillAllAvailableBits, 0x1701_007a),
        words(W::SkillCaptureSkillList, 0x1701_007c),
        words(W::SkillCaptureBossList, 0x1701_007e),
        words(W::ValueList, 0x1701_0080),
        tx(Tx::ItemListFinalize, 42),
        tx(Tx::ItemValueListFinalize, 43),
        tx(Tx::ServiceLearnSkill, 44),
        tx(Tx::ServiceSuccess, 45),
        C::MannequinCreate {
            id: 46,
            values: [0x1701_0082, 0x1701_0083],
            a: seq(0x1701_0084),
            b: [0x173d, 0x173e, 0x173f, 0x1740, 0x1741],
            c: [47, 48, 49, 50, 51],
        },
        C::MannequinReset { id: 52 },
        C::MannequinPosition {
            id: 53,
            position: [1.0f32.to_bits(), 2.0f32.to_bits(), 3.0f32.to_bits()],
            facing: [0.5f32.to_bits(), (-0.5f32).to_bits()],
        },
        C::SoundVocal {
            agent: 0x1701_008b,
            sound: 0x1701_008c,
        },
        C::TeamDisplay {
            agent: 0x1701_008d,
            values: [0x1701_008e, 0x1701_008f],
        },
        C::Signal(Sig::ObserverInitialize),
        C::Signal(Sig::PromotionUpdate),
        C::Signal(Sig::SkillCaptureBegin),
        C::Signal(Sig::SkillCaptureCancel),
        C::ViewpointAgent {
            agent: 0x1701_0090,
            flag: 1,
        },
        C::ViewpointMarker {
            marker: 0x1701_0091,
            flag: 0,
        },
        C::OverrideClass {
            agent: 0x1701_0092,
            class: 0x1701_0093,
        },
        C::OverrideName { name: t(0x1742) },
        C::PartyInfo {
            party: 0x1743,
            value: 54,
        },
        C::PlayerParty {
            values: [0x1744, 0x1745],
        },
        C::PetAdd {
            owner: 0x1701_0094,
            pet: 0x1701_0095,
            name: t(0x1746),
            values: [0x1701_0096, 0x1701_0097],
            mode: 0x1701_0098,
        },
        C::PetRemove { agent: 0x1701_0099 },
        C::PetRename {
            agent: 0x1701_009a,
            name: t(0x1747),
        },
        C::Prefs {
            bytes: vec![55, 56, 57],
        },
        C::SecondaryBits {
            agent: 0x1701_009b,
            bits: 0x1701_009c,
        },
        C::ScoreSummary {
            values: seq(0x1701_009e),
            texts: [t(0x1748), t(0x1749)],
        },
        C::ScoreTeam {
            values: [0x1701_00a1, 0x1701_00a2],
            update: false,
        },
        C::ScoreTeam {
            values: [0x1701_00a3, 0x1701_00a4],
            update: true,
        },
        C::ServiceBasic {
            transaction: 58,
            value: 0x1701_00a5,
        },
        C::ServiceBegin { agent: 0x1701_00a6 },
        C::ServiceCollect {
            transaction: 59,
            text: t(0x174a),
        },
        C::ServiceError {
            transaction: 60,
            error: 0x1701_00a7,
        },
        C::ServiceFee {
            transaction: 61,
            fee: 0x1701_00a8,
            words: vec![0x1701_00a9, 0x1701_00aa],
        },
        C::ServiceGuildAdd {
            transaction: 62,
            values: [0x1701_00ab, 0x1701_00ac],
        },
        C::ServiceGuildFaction {
            transaction: 63,
            faction: 2,
        },
        C::ServiceInventory {
            transaction: 64,
            bits: 0.75f32.to_bits(),
        },
        C::ServiceTrade {
            transaction: 65,
            catalog: 0x1701_00ad,
            values: [66, 1],
        },
        C::ServiceUnlock {
            values: [0x1701_00ae, 0x1701_00af],
        },
        C::SkillCaptureComplete {
            values: [0x174b, 0x174c],
            flag: 1,
        },
        C::TradeQuote {
            values: [0x1701_00b0, 0x1701_00b1],
        },
        C::UnreportAgent { agent: 0x1701_00b2 },
        C::VoteBegin {
            text: t(0x174d),
            flag: 1,
        },
    ]
}

/// `CharacterMisc::is_service`: the merchant feed's messages, and nothing
/// else of the client's.
#[test]
fn service_messages_are_the_merchant_feed() {
    use super::{TransactionEvent, WordList};
    let service = [
        C::ServiceBegin { agent: 7 },
        C::ServiceInventory {
            transaction: 1,
            bits: 1.0f32.to_bits(),
        },
        C::ServiceError {
            transaction: 1,
            error: 3,
        },
        C::Words {
            list: WordList::ItemList,
            words: vec![1, 2],
        },
        C::Transaction {
            event: TransactionEvent::ServiceSuccess,
            transaction: 11,
        },
        C::TradeQuote { values: [1, 2] },
    ];
    assert!(service.iter().all(C::is_service));
    let other = [
        C::Prefs { bytes: vec![0; 4] },
        C::Words {
            list: WordList::ScoreData,
            words: vec![1],
        },
    ];
    assert!(!other.iter().any(C::is_service));
}

/// `178 PetAdd`'s first agent is the pet, the second its owner (the pet
/// manager keys its record by the first and compares the second with the
/// controlled agent). **Fails if** the two are read the other way round.
#[test]
fn pet_add_carries_the_pet_first_then_its_owner() {
    use crate::game::typed::wire::Value;
    let pet_add = C::PetAdd {
        pet: 7,
        owner: 9,
        name: t(0x1746),
        values: [1, 2],
        mode: 0,
    };
    let (_, values) = pet_add.values();
    assert!(matches!(values.as_slice(), [Value::U(7), Value::U(9), ..]));
}
