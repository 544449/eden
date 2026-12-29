//! Wire tests for the encoders: every [`GameOrder`] and
//! [`TransactOrder`] variant walked back against its `send_table.rs` row,
//! hand-laid bytes for the sends Eden makes, and the "Encoder only, never sent"
//! tag set of `opcode.rs`.

use super::{
    ATTRIB_SET_ALL, DYE_ITEMS, GUID_LEN, GameOrder, GuidBytes, ItemOrder, SELECT_MISSION_ASK,
    SELECT_MISSION_COMMIT, STORE_PREFS_BYTES, TRANSACT_ITEMS, TransactOrder, TransactSide,
    WireText, encode_cinematic_abort, encode_game_order, encode_item_order, encode_select_mission,
    encode_transact_order, encode_words, send_format,
};
use crate::game::decode::{Field, walk};
use crate::game::descriptor::{Descriptor, FieldKind, wire_span};
use crate::game::encode::PROVENANCE_MASK;
use crate::game::error::GameEncodeError;
use crate::game::opcode::CtosOpcode;
use eden_core::Cursor;

/// One walked field as the descriptor shapes it: kind, wire width, value.
#[derive(Clone, PartialEq, Eq, Debug)]
enum W {
    /// Type 0, a dword.
    D(u32),
    /// `0x104`, one byte.
    B(u8),
    /// `0x204`, two bytes.
    H(u16),
    /// `0x404`, four bytes.
    I(u32),
    /// `0x12`, a `vec2`'s two slots.
    V2(u32, u32),
    /// A dword array's used elements.
    A4(Vec<u32>),
    /// A byte array's used elements.
    A1(Vec<u8>),
    /// A `u16` array's used elements.
    A2(Vec<u16>),
    /// A blob's bytes.
    X(Vec<u8>),
    /// A `wstr`'s units.
    T(Vec<u16>),
}

fn le32(bytes: &[u8]) -> u32 {
    u32::from_le_bytes(bytes.try_into().expect("four bytes"))
}

fn shape(descriptor: Descriptor, field: Field<'_>) -> W {
    match (field, descriptor.param()) {
        (Field::Dword(v), _) => W::D(v),
        (Field::Int(v), 1) => W::B(u8::try_from(v).expect("one byte")),
        (Field::Int(v), 2) => W::H(u16::try_from(v).expect("two bytes")),
        (Field::Int(v), 4) => W::I(v),
        (Field::Vector(v), _) if v.len() == 8 => {
            let (x, y) = v.split_at(4);
            W::V2(le32(x), le32(y))
        }
        (
            Field::Array {
                elements,
                element_bytes: 4,
                ..
            },
            _,
        ) => W::A4(
            elements
                .as_chunks::<4>()
                .0
                .iter()
                .map(|c| le32(c))
                .collect(),
        ),
        (
            Field::Array {
                elements,
                element_bytes: 1,
                ..
            },
            _,
        ) => W::A1(elements.to_vec()),
        (
            Field::Array {
                elements,
                element_bytes: 2,
                ..
            },
            _,
        ) => W::A2(
            elements
                .as_chunks::<2>()
                .0
                .iter()
                .map(|u| u16::from_le_bytes(*u))
                .collect(),
        ),
        (Field::Blob(bytes), _) => W::X(bytes.to_vec()),
        (Field::Text(bytes), _) => W::T(
            bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|u| u16::from_le_bytes(*u))
                .collect(),
        ),
        (other, _) => panic!("{other:?} under {descriptor:?}"),
    }
}

/// Checks one message against its row: (a) the opcode word with and without
/// the provenance bit, same body; (b) the receive walker consumes the whole
/// body and yields `want` in descriptor order and width; (c) the length is
/// `wire_span`'s for a fixed format, inside it otherwise.
fn check(op: CtosOpcode, plain: &[u8], marked: &[u8], want: &[W]) {
    let code = op.code();
    assert_eq!(plain.get(..2), Some(&code.to_le_bytes()[..]), "CtoS {code}");
    assert_eq!(
        marked.get(..2),
        Some(&(code | PROVENANCE_MASK).to_le_bytes()[..]),
        "CtoS {code} with provenance"
    );
    assert_eq!(plain.get(2..), marked.get(2..), "CtoS {code}: the body");

    let format = send_format(code).expect("registered");
    let mut cursor = Cursor::new(&plain[2..]);
    let fields = walk(&mut cursor, format).unwrap_or_else(|e| panic!("CtoS {code}: {e}"));
    assert!(
        cursor.is_empty(),
        "CtoS {code}: {} bytes past the format",
        cursor.remaining()
    );
    // An array's header and data descriptors walk as one field.
    let mut descriptors = format
        .iter()
        .map(|&d| Descriptor::new(d))
        .filter(|d| d.kind() != Some(FieldKind::ArrayData));
    let got: Vec<W> = fields
        .into_iter()
        .map(|f| shape(descriptors.next().expect("a descriptor per field"), f))
        .collect();
    assert_eq!(got, want, "CtoS {code}");

    let span = wire_span(format).expect("sized");
    let (min, max) = (
        usize::try_from(span.min).expect("fits"),
        usize::try_from(span.max).expect("fits"),
    );
    if min == max {
        assert_eq!(plain.len(), min, "CtoS {code}: the fixed length");
    } else {
        assert!((min..=max).contains(&plain.len()), "CtoS {code}");
    }
}

/// Unused knots and items: a value no sample sends.
const UNUSED: u32 = 0xEEEE_EEEE;

/// The next [`GameOrder`] sample after `prev` (`None` starts). **The match
/// is exhaustive**: a new variant does not compile until it gets an arm here,
/// which is where its sample goes. Values are distinct within a sample and
/// fill every byte of their width.
#[allow(clippy::too_many_lines)]
fn game_sample_after(prev: Option<&GameOrder>) -> Option<GameOrder> {
    use GameOrder as G;
    let mut knots = [UNUSED; 16];
    knots[0] = 0x0005_FFFD;
    knots[1] = 0x8001_7FFF;
    knots[2] = 0x1234_5678;
    Some(match prev {
        None => G::AttribDec {
            agent: 0x0A0B_0C01,
            id: 0x1A1B_1C02,
            attribute: 0x2A2B_2C03,
        },
        Some(G::AttribDec { .. }) => G::AttribInc {
            agent: 0x0A0B_0C04,
            id: 0x1A1B_1C05,
            attribute: 0x2A2B_2C06,
        },
        Some(G::AttribInc { .. }) => G::CommandAiMode {
            agent: 0x0A0B_0C07,
            mode: 0x1A1B_1C08,
        },
        Some(G::CommandAiMode { .. }) => G::CommandAiPriorityTarget {
            agent: 0x0A0B_0C09,
            target: 0x1A1B_1C0A,
        },
        Some(G::CommandAiPriorityTarget { .. }) => G::HeroDisableAi {
            agent: 0x0A0B_0C0B,
            slot: 0x1A1B_1C0C,
        },
        Some(G::HeroDisableAi { .. }) => G::MoveToPoint {
            agent: 0x0A0B_0C0D,
            x_bits: 0x3FC0_0001,
            y_bits: 0xC000_0002,
            plane: 0x1A1B_1C0E,
        },
        Some(G::MoveToPoint { .. }) => G::MoveToPointParty {
            x_bits: 0x3FC0_0003,
            y_bits: 0xC000_0004,
            plane: 0x1A1B_1C0F,
        },
        Some(G::MoveToPointParty { .. }) => G::HeroPrioritize {
            agent: 0x0A0B_0C10,
            skill: 0x1A1B_1C11,
            copy: 0x2A2B_2C12,
            target: 0x3A3B_3C13,
        },
        Some(G::HeroPrioritize { .. }) => G::HeroUnprioritize {
            agent: 0x0A0B_0C14,
            skill: 0x1A1B_1C15,
            copy: 0x2A2B_2C16,
        },
        Some(G::HeroUnprioritize { .. }) => G::AlertBuffSource {
            agent: 0x0A0B_0C17,
            buff: 0x1A1B_1C18,
        },
        Some(G::AlertBuffSource { .. }) => G::AlertSimple {
            alert: 0xA1,
            agent: 0x0A0B_0C19,
        },
        Some(G::AlertSimple { .. }) => G::AlertWielding {
            agent: 0x0A0B_0C1A,
            first: 0x1A1B_1C1B,
            second: 0x2A2B_2C1C,
        },
        Some(G::AlertWielding { .. }) => G::Attack {
            agent: 0x0A0B_0C1D,
            call: 0xA2,
        },
        Some(G::Attack { .. }) => G::DrawMinimap {
            session: 0x0A0B_0C1E,
            count: 3,
            knots,
        },
        Some(G::DrawMinimap { .. }) => G::DropBundleItem,
        Some(G::DropBundleItem) => G::SetProfessionSecondary {
            agent: 0x0A0B_0C1F,
            profession: 0xA3,
        },
        Some(G::SetProfessionSecondary { .. }) => G::SetViewpointPlayer {
            player: 0x0A0B_0C20,
        },
        Some(G::SetViewpointPlayer { .. }) => G::Use {
            agent: 0x0A0B_0C21,
            call: 0xA4,
        },
        Some(G::Use { .. }) => G::SetTitle { title: 0x0A0B_0C22 },
        Some(G::SetTitle { .. }) => G::SkillSetHotKey {
            agent: 0x0A0B_0C23,
            hot_key: 0xA5,
            skill: 0x1A1B_1C24,
            copy: 0x2A2B_2C25,
        },
        Some(G::SkillSetHotKey { .. }) => G::SkillSetHotKeys {
            agent: 0x0A0B_0C2E,
            count: 3,
            skills: [
                0x1A1B_1C2F,
                0x2A2B_2C30,
                0x3A3B_3C31,
                UNUSED,
                UNUSED,
                UNUSED,
                UNUSED,
                UNUSED,
            ],
        },
        Some(G::SkillSetHotKeys { .. }) => G::SkillSwapHotKeys {
            agent: 0x0A0B_0C26,
            skill_a: 0x1A1B_1C27,
            copy_a: 0x2A2B_2C28,
            skill_b: 0x3A3B_3C29,
            copy_b: 0x4A4B_4C2A,
        },
        Some(G::SkillSwapHotKeys { .. }) => G::SkillSwapHotKeysBlank {
            agent: 0x0A0B_0C2B,
            skill: 0x1A1B_1C2C,
            copy: 0x2A2B_2C2D,
            empty_hot_key: 0xA6,
        },
        Some(G::SkillSwapHotKeysBlank { .. }) => G::MoveAll { bag: 0xB1B2 },
        Some(G::MoveAll { .. }) => G::TravelMission {
            mission: 0xB3B4,
            territory: 0xA7,
            district: 0xB5B6,
            language: 0xA8,
            flag: 0xA9,
        },
        Some(G::TravelMission { .. }) => G::AgentSelection {
            active: 0x0A0B_0C2E,
            secondary: 0x1A1B_1C2F,
        },
        Some(G::AgentSelection { .. }) => G::OrderCancel,
        Some(G::OrderCancel) => G::Follow { agent: 0x0A0B_0C30 },
        Some(G::Follow { .. }) => G::Interact {
            agent: 0x0A0B_0C31,
            call: 0xAA,
        },
        Some(G::Interact { .. }) => G::InteractResponse {
            option: 0x0A0B_0C32,
        },
        Some(G::InteractResponse { .. }) => G::InteractSetHotKey { value: 0x0A0B_0C33 },
        Some(G::InteractSetHotKey { .. }) => G::Pickup {
            agent: 0x0A0B_0C34,
            call: 0xAB,
        },
        Some(G::Pickup { .. }) => G::UseResponse {
            option: 0x0A0B_0C35,
        },
        Some(G::UseResponse { .. }) => G::HeroActivate { hero: 0xB7B8 },
        Some(G::HeroActivate { .. }) => G::HeroDeactivate { hero: 0xB9BA },
        Some(G::HeroDeactivate { .. }) => G::Unequip {
            equip_slot: 0xAC,
            bag_id: 0xBBBC,
            slot: 0xAD,
        },
        Some(G::Unequip { .. }) => G::UnequipHero {
            agent: 0x0A0B_0C36,
            equip_slot: 0xAE,
            bag_id: 0xBDBE,
            slot: 0xAF,
        },
        Some(G::UnequipHero { .. }) => G::UseItem {
            agent: 0x0A0B_0C37,
            item: 0x1A1B_1C38,
        },
        Some(G::UseItem { .. }) => G::FailedToLoad,
        Some(G::FailedToLoad) => G::FeatRequest {
            feat: 0xBFC0,
            cycle: 0xB0,
        },
        Some(G::FeatRequest { .. }) => G::ObserveGame { game: 0x0A0B_0C39 },
        Some(G::ObserveGame { .. }) => G::ObserveGetList,
        Some(G::ObserveGetList) => G::SetLanguage { language: 0xB1 },
        Some(G::SetLanguage { .. }) => G::SetAudioLanguage { language: 0xB2 },
        Some(G::SetAudioLanguage { .. }) => G::InviteAccept { party: 0xC1C2 },
        Some(G::InviteAccept { .. }) => G::InviteCancel { party: 0xC3C4 },
        Some(G::InviteCancel { .. }) => G::InviteDecline { party: 0xC5C6 },
        Some(G::InviteDecline { .. }) => G::InviteHenchman { agent: 0xC7C8 },
        Some(G::InviteHenchman { .. }) => G::InviteMember { player: 0xC9CA },
        Some(G::InviteMember { .. }) => G::RemoveHenchman { agent: 0xCBCC },
        Some(G::RemoveHenchman { .. }) => G::BattleUnregister,
        Some(G::BattleUnregister) => G::GetRedirectList,
        Some(G::GetRedirectList) => G::RedirectCancel,
        Some(G::RedirectCancel) => G::SelectBattle {
            value: 0xD1,
            name: WireText::new(&[0xD101, 0xD102, 0xD103]).expect("fits"),
        },
        Some(G::SelectBattle { .. }) => G::SelectMissionRequestMission {
            mission: 0xD1D2,
            value: 0x0D0D_0C01,
            flag: 0xD2,
        },
        Some(G::SelectMissionRequestMission { .. }) => G::SelectOffer,
        Some(G::SelectOffer) => G::SearchBegin {
            mode: 0xD3,
            text: WireText::new(&[0xD104, 0xD105]).expect("fits"),
            value: 0xD3D4,
        },
        Some(G::SearchBegin { .. }) => G::SearchEnd,
        Some(G::SearchEnd) => G::SearchInviteAdd { party: 0xD5D6 },
        Some(G::SearchInviteAdd { .. }) => G::SearchInviteRemove { party: 0xD7D8 },
        Some(G::SearchInviteRemove { .. }) => G::SearchUpdateMode { mode: 0xD4 },
        Some(G::SearchUpdateMode { .. }) => G::TravelGuildHall {
            guild: GuidBytes([
                0xE0, 0xE1, 0xE2, 0xE3, 0xE4, 0xE5, 0xE6, 0xE7, 0xE8, 0xE9, 0xEA, 0xEB, 0xEC, 0xED,
                0xEE, 0xEF,
            ]),
            flag: 0xD5,
        },
        Some(G::TravelGuildHall { .. }) => G::TravelMissionLogin { flag: 0xD6 },
        Some(G::TravelMissionLogin { .. }) => {
            let mut attributes = [UNUSED; ATTRIB_SET_ALL];
            let mut values = [UNUSED; ATTRIB_SET_ALL];
            attributes[..2].copy_from_slice(&[0x0D0D_0C02, 0x0D0D_0C03]);
            values[..2].copy_from_slice(&[0x0D0D_0C04, 0x0D0D_0C05]);
            G::AttribSetAll {
                agent: 0x0D0D_0C06,
                count: 2,
                attributes,
                ranks: values,
            }
        }
        Some(G::AttribSetAll { .. }) => G::AlertBuffTarget {
            agent: 0x0D0D_0C07,
            skill: 0x0D0D_0C08,
        },
        Some(G::AlertBuffTarget { .. }) => G::AlertSkillUsage {
            agent: 0x0D0D_0C09,
            skill: 0x0D0D_0C0A,
        },
        Some(G::AlertSkillUsage { .. }) => G::SetTitleNone,
        Some(G::SetTitleNone) => G::SkillCaptureCancel,
        Some(G::SkillCaptureCancel) => G::SkillCaptureComplete { skill: 0x0D0D_0C0B },
        Some(G::SkillCaptureComplete { .. }) => G::CommandDropBundle { agent: 0x0D0D_0C0C },
        Some(G::CommandDropBundle { .. }) => G::SetViewpointAgent { agent: 0x0D0D_0C0D },
        Some(G::SetViewpointAgent { .. }) => G::SetViewpointMarker { marker: 0xD7 },
        Some(G::SetViewpointMarker { .. }) => {
            let mut bytes = [0xEE; STORE_PREFS_BYTES];
            bytes[..3].copy_from_slice(&[0xD8, 0xD9, 0xDA]);
            G::StorePrefs { len: 3, bytes }
        }
        Some(G::StorePrefs { .. }) => G::Teleport {
            x_bits: 0x3FC0_0005,
            y_bits: 0xC000_0006,
            plane: 0x0D0D_0C0E,
        },
        Some(G::Teleport { .. }) => G::SetAppearance {
            appearance: 0x0D0D_0C0F,
        },
        Some(G::SetAppearance { .. }) => G::SetMercenaryHero {
            hero: 0xD9DA,
            value: 0x0D0D_0C10,
        },
        Some(G::SetMercenaryHero { .. }) => G::BookPageRemove {
            a: 0x0D0D_0C11,
            b: 0xDB,
            c: 0xDBDC,
            d: 0xDC,
        },
        Some(G::BookPageRemove { .. }) => {
            let mut dyes = [UNUSED; DYE_ITEMS];
            dyes[..2].copy_from_slice(&[0x0D0D_0C12, 0x0D0D_0C13]);
            G::Dye {
                item: 0x0D0D_0C14,
                count: 2,
                dyes,
            }
        }
        Some(G::Dye { .. }) => G::LearnSkill {
            item: 0x0D0D_0C15,
            skill: 0x0D0D_0C16,
        },
        Some(G::LearnSkill { .. }) => G::MarketRemove { item: 0x0D0D_0C17 },
        Some(G::MarketRemove { .. }) => G::MoveBag {
            from: 0xDD,
            to: 0xDE,
        },
        Some(G::MoveBag { .. }) => G::SalvageRemove { slot: 0xDF },
        Some(G::SalvageRemove { .. }) => G::UnequipBag {
            item: 0x0D0D_0C18,
            bag_id: 0xDDDE,
            slot: 0xE0,
        },
        Some(G::UnequipBag { .. }) => G::UpgradeAdd {
            slot: 0xE1,
            component: 0x0D0D_0C19,
        },
        Some(G::UpgradeAdd { .. }) => G::UpgradeBegin {
            inventory: 0xDFE0,
            item: 0x0D0D_0C1A,
        },
        Some(G::UpgradeBegin { .. }) => G::UpgradeCancel,
        Some(G::UpgradeCancel) => G::UpgradeEnd,
        Some(G::UpgradeEnd) => G::PvpEquipSpecRequest { inventory: 0xE1E2 },
        Some(G::PvpEquipSpecRequest { .. }) => G::PvpItemCreate {
            inventory: 0xE3E4,
            item: 0xE5E6,
            count: 2,
            unlocks: [0xE7E8, 0xE9EA, 0xEEEE, 0xEEEE],
            color: 0xE2,
            slot: 0xE3,
            flag: 0xE4,
        },
        Some(G::PvpItemCreate { .. }) => G::ObserverAutoViewpoint { flag: 0xE5 },
        Some(G::ObserverAutoViewpoint { .. }) => G::GuildAddService {
            cost: 0x0E0E_0D01,
            service: 0xE6,
            count: 2,
            words: [0x0E0E_0D02, 0x0E0E_0D03, UNUSED, UNUSED],
        },
        Some(G::GuildAddService { .. }) => G::GuildAdjustFaction {
            value: 0x0E0E_0D04,
            faction: 0xE7,
            amount: 0x0E0E_0D05,
        },
        Some(G::GuildAdjustFaction { .. }) => G::GuildCreate {
            price: 0x0E0E_0D06,
            name: WireText {
                units: units(&[0x0047, 0x00E9, 0x4E2D]),
                len: 3,
            },
            tag: WireText {
                units: units(&[0x0054, 0x0041]),
                len: 2,
            },
        },
        Some(G::GuildCreate { .. }) => G::GuildSetTabard {
            price: 0x0E0E_0D07,
            bytes: [0xE8, 0xE9, 0xEA, 0xEB, 0xEC],
            word: 0xEDEE,
            byte: 0xEF,
        },
        Some(G::GuildSetTabard { .. }) => G::BookEnterMission { value: 0x0E0E_0D08 },
        Some(G::BookEnterMission { .. }) => G::BookPageAdd {
            values: [0x0E0E_0D09, 0x0E0E_0D0A],
            page: 0xF0,
        },
        Some(G::BookPageAdd { .. }) => G::TournamentRequestParties {
            tournament: 0x0E0E_0D0B,
            a: 0xF1F2,
            b: 0xF3,
        },
        Some(G::TournamentRequestParties { .. }) => G::BattleRegister,
        Some(G::BattleRegister) => G::GuildDemote {
            value: 0x0E0E_0D0C,
            name: WireText {
                units: units(&[0x0061, 0x0062]),
                len: 2,
            },
        },
        Some(G::GuildDemote { .. }) => G::GuildDesignateLeader {
            value: 0x0E0E_0D0D,
            name: WireText {
                units: units(&[0x0063, 0x0064]),
                len: 2,
            },
        },
        Some(G::GuildDesignateLeader { .. }) => G::GuildInvite {
            value: 0x0E0E_0D0E,
            name: WireText {
                units: units(&[0x0065, 0x0066]),
                len: 2,
            },
            kind: 0xF4,
        },
        Some(G::GuildInvite { .. }) => G::GuildInviteAccept {
            value: 0x0E0E_0D0F,
            guild: GuidBytes([0xA1; GUID_LEN]),
            kind: 0xF5,
        },
        Some(G::GuildInviteAccept { .. }) => G::GuildInviteDecline {
            value: 0x0E0E_0D10,
            guild: GuidBytes([0xA2; GUID_LEN]),
            kind: 0xF6,
        },
        Some(G::GuildInviteDecline { .. }) => G::GuildKickGuest {
            value: 0x0E0E_0D11,
            name: WireText {
                units: units(&[0x0067, 0x0068]),
                len: 2,
            },
        },
        Some(G::GuildKickGuest { .. }) => G::GuildKickGuild {
            value: 0x0E0E_0D12,
            guild: 0xF7F8,
        },
        Some(G::GuildKickGuild { .. }) => G::GuildKickMember {
            value: 0x0E0E_0D13,
            name: WireText {
                units: units(&[0x0069, 0x006A]),
                len: 2,
            },
        },
        Some(G::GuildKickMember { .. }) => G::GuildLeave { value: 0x0E0E_0D14 },
        Some(G::GuildLeave { .. }) => G::GuildLeaveAlliance { value: 0x0E0E_0D15 },
        Some(G::GuildLeaveAlliance { .. }) => G::GuildPromote {
            value: 0x0E0E_0D16,
            name: WireText {
                units: units(&[0x006B, 0x006C]),
                len: 2,
            },
        },
        Some(G::GuildPromote { .. }) => G::GuildSetMotd {
            value: 0x0E0E_0D17,
            text: WireText {
                units: units(&[0x006D, 0x006E, 0x4E2D]),
                len: 3,
            },
        },
        Some(G::GuildSetMotd { .. }) => G::GuildUninvite {
            value: 0x0E0E_0D18,
            kind: 0xF9,
            name: WireText {
                units: units(&[0x006F, 0x0070]),
                len: 2,
            },
        },
        Some(G::GuildUninvite { .. }) => G::VoteCast {
            name: WireText {
                units: units(&[0x0071, 0x0072]),
                len: 2,
            },
            vote: 0xFA,
        },
        Some(G::VoteCast { .. }) => return None,
    })
}

/// A fixed `wstr` buffer: `used`, then filler no sample sends.
fn units<const N: usize>(used: &[u16]) -> [u16; N] {
    let mut out = [0x2E2E; N];
    out[..used.len()].copy_from_slice(used);
    out
}

/// What a [`GameOrder`] must walk back to: its opcode and its fields in
/// `send_table.rs`'s order and widths. Written
/// from the table, not from `encode_game_order`.
#[allow(clippy::too_many_lines)]
fn game_expect(order: &GameOrder) -> (CtosOpcode, Vec<W>) {
    use CtosOpcode as C;
    use GameOrder as G;
    use W::{A1, A2, A4, B, D, H, I, T, V2, X};
    match *order {
        G::AttribDec {
            agent,
            id,
            attribute,
        } => (C::AttribDec, vec![D(agent), I(id), I(attribute)]),
        G::AttribInc {
            agent,
            id,
            attribute,
        } => (C::AttribInc, vec![D(agent), I(id), I(attribute)]),
        G::CommandAiMode { agent, mode } => (C::CommandAiMode, vec![D(agent), I(mode)]),
        G::CommandAiPriorityTarget { agent, target } => {
            (C::CommandAiPriorityTarget, vec![D(agent), D(target)])
        }
        G::HeroDisableAi { agent, slot } => (C::CommandHotKeyDisableAi, vec![D(agent), I(slot)]),
        G::MoveToPoint {
            agent,
            x_bits,
            y_bits,
            plane,
        } => (
            C::CommandMoveToPoint,
            vec![D(agent), V2(x_bits, y_bits), I(plane)],
        ),
        G::MoveToPointParty {
            x_bits,
            y_bits,
            plane,
        } => (
            C::CommandMoveToPointParty,
            vec![V2(x_bits, y_bits), I(plane)],
        ),
        G::HeroPrioritize {
            agent,
            skill,
            copy,
            target,
        } => (
            C::CommandSkillPrioritizeCli,
            vec![D(agent), I(skill), I(copy), D(target)],
        ),
        G::HeroUnprioritize { agent, skill, copy } => (
            C::CommandSkillUnprioritizeCli,
            vec![D(agent), I(skill), I(copy)],
        ),
        G::AlertBuffSource { agent, buff } => (C::OrderAlertBuffSource, vec![D(agent), I(buff)]),
        G::AlertSimple { alert, agent } => (C::OrderAlertSimple, vec![B(alert), D(agent)]),
        G::AlertWielding {
            agent,
            first,
            second,
        } => (C::OrderAlertWielding, vec![D(agent), I(first), I(second)]),
        G::Attack { agent, call } => (C::OrderAttack, vec![D(agent), B(call)]),
        G::DrawMinimap {
            session,
            count,
            knots,
        } => {
            let used = knots.get(..usize::from(count)).expect("count <= 16");
            (C::OrderDrawMinimap, vec![I(session), A4(used.to_vec())])
        }
        G::DropBundleItem => (C::OrderDropBundleItem, vec![]),
        G::SetProfessionSecondary { agent, profession } => (
            C::OrderSetProfessionSecondary,
            vec![D(agent), B(profession)],
        ),
        G::SetViewpointPlayer { player } => (C::OrderSetViewpointPlayer, vec![I(player)]),
        G::Use { agent, call } => (C::OrderUse, vec![D(agent), B(call)]),
        G::SetTitle { title } => (C::SetTitle, vec![I(title)]),
        G::SkillSetHotKey {
            agent,
            hot_key,
            skill,
            copy,
        } => (
            C::SkillSetHotKey,
            vec![D(agent), I(u32::from(hot_key)), I(skill), I(copy)],
        ),
        G::SkillSetHotKeys {
            agent,
            count,
            skills,
        } => (
            C::SkillSetHotKeys,
            vec![D(agent), A4(skills[..usize::from(count)].to_vec())],
        ),
        G::SkillSwapHotKeys {
            agent,
            skill_a,
            copy_a,
            skill_b,
            copy_b,
        } => (
            C::SkillSwapHotKeys,
            vec![D(agent), I(skill_a), I(copy_a), I(skill_b), I(copy_b)],
        ),
        G::SkillSwapHotKeysBlank {
            agent,
            skill,
            copy,
            empty_hot_key,
        } => (
            C::SkillSwapHotKeysBlank,
            vec![D(agent), I(skill), I(copy), I(u32::from(empty_hot_key))],
        ),
        G::MoveAll { bag } => (C::OrderMoveAll, vec![H(bag)]),
        G::TravelMission {
            mission,
            territory,
            district,
            language,
            flag,
        } => (
            C::TravelMission,
            vec![H(mission), B(territory), H(district), B(language), B(flag)],
        ),
        G::AgentSelection { active, secondary } => {
            (C::AgentSelection, vec![D(active), D(secondary)])
        }
        G::OrderCancel => (C::OrderCancel, vec![]),
        G::Follow { agent } => (C::OrderFollow, vec![D(agent)]),
        G::Interact { agent, call } => (C::OrderInteract, vec![D(agent), B(call)]),
        G::InteractResponse { option } => (C::OrderInteractResponse, vec![I(option)]),
        G::InteractSetHotKey { value } => (C::OrderInteractSetHotKey, vec![I(value)]),
        G::Pickup { agent, call } => (C::OrderPickup, vec![D(agent), B(call)]),
        G::UseResponse { option } => (C::OrderUseResponse, vec![I(option)]),
        G::HeroActivate { hero } => (C::HeroActivate, vec![H(hero)]),
        G::HeroDeactivate { hero } => (C::HeroDeactivate, vec![H(hero)]),
        G::Unequip {
            equip_slot: a,
            bag_id: b,
            slot: c,
        } => (C::OrderUnequip, vec![B(a), H(b), B(c)]),
        G::UnequipHero {
            agent,
            equip_slot: a,
            bag_id: b,
            slot: c,
        } => (C::OrderUnequipHero, vec![D(agent), B(a), H(b), B(c)]),
        G::UseItem { agent, item } => (C::OrderUseItem, vec![D(agent), I(item)]),
        G::FailedToLoad => (C::FailedToLoad, vec![]),
        G::FeatRequest { feat, cycle } => (C::FeatRequest, vec![H(feat), B(cycle)]),
        G::ObserveGame { game } => (C::ObserveGame, vec![I(game)]),
        G::ObserveGetList => (C::ObserveGetList, vec![]),
        G::SetLanguage { language } => (C::SetLanguage, vec![B(language)]),
        G::SetAudioLanguage { language } => (C::SetAudioLanguage, vec![B(language)]),
        G::InviteAccept { party } => (C::InviteAccept, vec![H(party)]),
        G::InviteCancel { party } => (C::InviteCancel, vec![H(party)]),
        G::InviteDecline { party } => (C::InviteDecline, vec![H(party)]),
        G::InviteHenchman { agent } => (C::InviteHenchman, vec![H(agent)]),
        G::InviteMember { player } => (C::InviteMember, vec![H(player)]),
        G::RemoveHenchman { agent } => (C::RemoveHenchman, vec![H(agent)]),
        G::BattleUnregister => (C::BattleUnregisterRequest, vec![]),
        G::GetRedirectList => (C::GetRedirectList, vec![]),
        G::RedirectCancel => (C::RedirectCancelRequest, vec![]),
        G::SelectBattle { value, name } => (
            C::SelectBattleRequest,
            vec![B(value), T(name.used().to_vec())],
        ),
        G::SelectMissionRequestMission {
            mission,
            value,
            flag,
        } => (
            C::SelectMissionRequestMission,
            vec![H(mission), I(value), B(flag)],
        ),
        G::SelectOffer => (C::SelectOfferRequest, vec![]),
        G::SearchBegin { mode, text, value } => (
            C::SearchBeginRequest,
            vec![B(mode), T(text.used().to_vec()), H(value)],
        ),
        G::SearchEnd => (C::SearchEndRequest, vec![]),
        G::SearchInviteAdd { party } => (C::SearchInviteAddRequest, vec![H(party)]),
        G::SearchInviteRemove { party } => (C::SearchInviteRemoveRequest, vec![H(party)]),
        G::SearchUpdateMode { mode } => (C::SearchUpdateMode, vec![B(mode)]),
        G::TravelGuildHall {
            guild: GuidBytes(guild),
            flag,
        } => (C::TravelGuildHall, vec![X(guild.to_vec()), B(flag)]),
        G::TravelMissionLogin { flag } => (C::TravelMissionLogin, vec![B(flag)]),
        G::AttribSetAll {
            agent,
            count,
            attributes,
            ranks: values,
        } => {
            let n = usize::from(count);
            (
                C::AttribSetAll,
                vec![
                    D(agent),
                    A4(attributes[..n].to_vec()),
                    A4(values[..n].to_vec()),
                ],
            )
        }
        G::AlertBuffTarget { agent, skill } => (C::OrderAlertBuffTarget, vec![D(agent), I(skill)]),
        G::AlertSkillUsage { agent, skill } => (C::OrderAlertSkillUsage, vec![D(agent), I(skill)]),
        G::SetTitleNone => (C::SetTitleNone, vec![]),
        G::SkillCaptureCancel => (C::SkillCaptureCancel, vec![]),
        G::SkillCaptureComplete { skill } => (C::SkillCaptureComplete, vec![I(skill)]),
        G::CommandDropBundle { agent } => (C::CommandDropBundle, vec![D(agent)]),
        G::SetViewpointAgent { agent } => (C::OrderSetViewpointAgent, vec![D(agent)]),
        G::SetViewpointMarker { marker } => (C::OrderSetViewpointMarker, vec![B(marker)]),
        G::StorePrefs { len, bytes } => (
            C::OrderStorePrefs,
            vec![A1(bytes[..usize::from(len)].to_vec())],
        ),
        G::Teleport {
            x_bits,
            y_bits,
            plane,
        } => (C::OrderTeleport, vec![V2(x_bits, y_bits), I(plane)]),
        G::SetAppearance { appearance } => (C::SetAppearance, vec![I(appearance)]),
        G::SetMercenaryHero { hero, value } => (C::SetMercenaryHero, vec![H(hero), I(value)]),
        G::BookPageRemove { a, b, c, d } => (C::OrderBookPageRemove, vec![I(a), B(b), H(c), B(d)]),
        G::Dye { item, count, dyes } => (
            C::OrderDye,
            vec![I(item), A4(dyes[..usize::from(count)].to_vec())],
        ),
        G::LearnSkill { item: a, skill: b } => (C::OrderLearnSkill, vec![I(a), I(b)]),
        G::MarketRemove { item } => (C::OrderMarketRemove, vec![I(item)]),
        G::MoveBag { from, to } => (C::OrderMoveBag, vec![B(from), B(to)]),
        G::SalvageRemove { slot } => (C::OrderSalvageRemove, vec![B(slot)]),
        G::UnequipBag { item, bag_id, slot } => {
            (C::OrderUnequipBag, vec![I(item), H(bag_id), B(slot)])
        }
        G::UpgradeAdd {
            slot,
            component: item,
        } => (C::OrderUpgradeAdd, vec![B(slot), I(item)]),
        G::UpgradeBegin {
            inventory: a,
            item: b,
        } => (C::OrderUpgradeBegin, vec![H(a), I(b)]),
        G::UpgradeCancel => (C::OrderUpgradeCancel, vec![]),
        G::UpgradeEnd => (C::OrderUpgradeEnd, vec![]),
        G::PvpEquipSpecRequest { inventory } => (C::PvpEquipSpecRequest, vec![H(inventory)]),
        G::PvpItemCreate {
            inventory: a,
            item: b,
            count,
            unlocks: parts,
            color,
            slot,
            flag,
        } => (
            C::PvpItemCreate,
            vec![
                H(a),
                H(b),
                A2(parts[..usize::from(count)].to_vec()),
                B(color),
                B(slot),
                B(flag),
            ],
        ),
        G::ObserverAutoViewpoint { flag } => (C::ObserverAutoViewpoint, vec![B(flag)]),
        G::GuildAddService {
            cost,
            service,
            count,
            words,
        } => (
            C::OrderGuildAddService,
            vec![
                I(cost),
                B(service),
                A4(words[..usize::from(count)].to_vec()),
            ],
        ),
        G::GuildAdjustFaction {
            value,
            faction,
            amount,
        } => (
            C::OrderGuildAdjustFaction,
            vec![I(value), B(faction), I(amount)],
        ),
        G::GuildCreate {
            price: value,
            name:
                WireText {
                    units: name,
                    len: name_len,
                },
            tag: WireText {
                units: tag,
                len: tag_len,
            },
        } => (
            C::OrderGuildCreate,
            vec![
                I(value),
                T(name[..usize::from(name_len)].to_vec()),
                T(tag[..usize::from(tag_len)].to_vec()),
            ],
        ),
        G::GuildSetTabard {
            price: value,
            bytes: [b0, b1, b2, b3, b4],
            word,
            byte,
        } => (
            C::OrderGuildSetTabard,
            vec![
                I(value),
                B(b0),
                B(b1),
                B(b2),
                B(b3),
                B(b4),
                H(word),
                B(byte),
            ],
        ),
        G::BookEnterMission { value } => (C::OrderBookEnterMission, vec![I(value)]),
        G::BookPageAdd {
            values: [a, b],
            page,
        } => (C::OrderBookPageAdd, vec![I(a), I(b), B(page)]),
        G::TournamentRequestParties { tournament, a, b } => {
            (C::TournamentRequestParties, vec![I(tournament), H(a), B(b)])
        }
        G::BattleRegister => (C::BattleRegisterRequest, vec![]),
        G::GuildDemote {
            value,
            name: WireText { units: name, len },
        } => (
            C::RequestDemote,
            vec![I(value), T(name[..usize::from(len)].to_vec())],
        ),
        G::GuildDesignateLeader {
            value,
            name: WireText { units: name, len },
        } => (
            C::RequestDesignateLeader,
            vec![I(value), T(name[..usize::from(len)].to_vec())],
        ),
        G::GuildInvite {
            value,
            name: WireText { units: name, len },
            kind,
        } => (
            C::RequestInvite,
            vec![I(value), T(name[..usize::from(len)].to_vec()), B(kind)],
        ),
        G::GuildInviteAccept {
            value,
            guild: GuidBytes(guild),
            kind,
        } => (
            C::RequestInviteAccept,
            vec![I(value), X(guild.to_vec()), B(kind)],
        ),
        G::GuildInviteDecline {
            value,
            guild: GuidBytes(guild),
            kind,
        } => (
            C::RequestInviteDecline,
            vec![I(value), X(guild.to_vec()), B(kind)],
        ),
        G::GuildKickGuest {
            value,
            name: WireText { units: name, len },
        } => (
            C::RequestKickGuest,
            vec![I(value), T(name[..usize::from(len)].to_vec())],
        ),
        G::GuildKickGuild { value, guild } => (C::RequestKickGuild, vec![I(value), H(guild)]),
        G::GuildKickMember {
            value,
            name: WireText { units: name, len },
        } => (
            C::RequestKickMember,
            vec![I(value), T(name[..usize::from(len)].to_vec())],
        ),
        G::GuildLeave { value } => (C::RequestLeaveGuild, vec![I(value)]),
        G::GuildLeaveAlliance { value } => (C::RequestLeaveAlliance, vec![I(value)]),
        G::GuildPromote {
            value,
            name: WireText { units: name, len },
        } => (
            C::RequestPromote,
            vec![I(value), T(name[..usize::from(len)].to_vec())],
        ),
        G::GuildSetMotd {
            value,
            text: WireText { units: text, len },
        } => (
            C::RequestSetMotd,
            vec![I(value), T(text[..usize::from(len)].to_vec())],
        ),
        G::GuildUninvite {
            value,
            kind,
            name: WireText { units: name, len },
        } => (
            C::RequestUninvite,
            vec![I(value), B(kind), T(name[..usize::from(len)].to_vec())],
        ),
        G::VoteCast {
            name: WireText { units: name, len },
            vote,
        } => (
            C::VoteCast,
            vec![T(name[..usize::from(len)].to_vec()), B(vote)],
        ),
    }
}

/// Every [`GameOrder`] variant encodes to its row: opcode ± provenance, the
/// walker reads back exactly the sample's values in descriptor order and
/// width with nothing left over, and a fixed row's length is its
/// `wire_span`. Catches a transposed pair, a wrong width, a wrong opcode and
/// `encode_words`' `zip` dropping a value. `ItemOrder::Game` is the same
/// bytes. Spec: `send_table.rs`.
#[test]
fn every_game_order_walks_back_to_its_send_table_row() {
    let mut seen: Vec<CtosOpcode> = Vec::new();
    let mut prev = None;
    while let Some(order) = game_sample_after(prev.as_ref()) {
        let (op, want) = game_expect(&order);
        let plain = encode_game_order(order, false).unwrap_or_else(|e| panic!("{order:?}: {e}"));
        let marked = encode_game_order(order, true).expect("encodes");
        check(op, &plain, &marked, &want);
        assert_eq!(
            encode_item_order(ItemOrder::Game(order), true).as_deref(),
            Ok(&marked[..]),
            "{order:?} on the item path"
        );
        assert!(!seen.contains(&op), "two samples for CtoS {}", op.code());
        seen.push(op);
        prev = Some(order);
    }
    assert_eq!(seen.len(), 112, "one sample per GameOrder variant");
}

/// A transaction side: `count` used items, the rest [`UNUSED`].
fn side(gold: u32, items: &[u32], quantities: &[u8]) -> TransactSide {
    let mut out = TransactSide {
        gold,
        count: u8::try_from(items.len()).expect("small"),
        items: [UNUSED; TRANSACT_ITEMS],
        quantities: [0xEE; TRANSACT_ITEMS],
    };
    out.items[..items.len()].copy_from_slice(items);
    out.quantities[..quantities.len()].copy_from_slice(quantities);
    out
}

/// The next [`TransactOrder`] sample; exhaustive, as [`game_sample_after`].
fn transact_sample_after(prev: Option<&TransactOrder>) -> Option<TransactOrder> {
    use TransactOrder as T;
    let give = side(0x0102_0304, &[0x1112_1314, 0x2122_2324], &[0xD1, 0xD2]);
    let recv = side(
        0x0506_0708,
        &[0x3132_3334, 0x4142_4344, 0x5152_5354],
        &[0xD3, 0xD4, 0xD5],
    );
    let mut text = [0x2E2E_u16; 121];
    text[..3].copy_from_slice(&[0x0041, 0x00E9, 0x4E2D]);
    Some(match prev {
        None => T::Transact {
            transaction: 0xF1,
            give,
            recv,
        },
        Some(T::Transact { .. }) => T::Cancel { transaction: 0xF2 },
        Some(T::Cancel { .. }) => T::Propose {
            transaction: 0xF3,
            flag: 0xF4,
            give,
            recv,
        },
        Some(T::Propose { .. }) => T::Quantity {
            transaction: 0xF5,
            give,
            recv,
        },
        Some(T::Quantity { .. }) => T::String {
            transaction: 0xF6,
            text: WireText {
                units: text,
                len: 3,
            },
        },
        Some(T::String { .. }) => return None,
    })
}

/// What a [`TransactOrder`] must walk back to (`send_table.rs` 74–78).
fn transact_expect(order: &TransactOrder) -> (CtosOpcode, Vec<W>) {
    use CtosOpcode as C;
    use TransactOrder as T;
    use W::{A1, A4, B, I};
    let items = |s: &TransactSide| A4(s.items[..usize::from(s.count)].to_vec());
    let qty = |s: &TransactSide| A1(s.quantities[..usize::from(s.count)].to_vec());
    match *order {
        T::Transact {
            transaction,
            give,
            recv,
        } => (
            C::OrderTransact,
            vec![
                B(transaction),
                I(give.gold),
                items(&give),
                I(recv.gold),
                items(&recv),
            ],
        ),
        T::Cancel { transaction } => (C::OrderTransactCancel, vec![B(transaction)]),
        T::Propose {
            transaction,
            flag,
            give,
            recv,
        } => (
            C::OrderTransactPropose,
            vec![
                B(transaction),
                B(flag),
                I(give.gold),
                items(&give),
                I(recv.gold),
                items(&recv),
            ],
        ),
        T::Quantity {
            transaction,
            give,
            recv,
        } => (
            C::OrderTransactQuantity,
            vec![
                B(transaction),
                I(give.gold),
                items(&give),
                qty(&give),
                I(recv.gold),
                items(&recv),
                qty(&recv),
            ],
        ),
        T::String { transaction, text } => (
            C::OrderTransactString,
            vec![B(transaction), W::T(text.used().to_vec())],
        ),
    }
}

/// Every [`TransactOrder`] variant walks back to its row: 76's flag after
/// the transaction, 77's items then quantities on each side, only `count`
/// items and `len` units on the wire. Spec: `send_table.rs` 74–78.

#[test]
fn every_transact_order_walks_back_to_its_send_table_row() {
    let mut seen: Vec<CtosOpcode> = Vec::new();
    let mut prev = None;
    while let Some(order) = transact_sample_after(prev.as_ref()) {
        let (op, want) = transact_expect(&order);
        let plain =
            encode_transact_order(order, false).unwrap_or_else(|e| panic!("{order:?}: {e}"));
        let marked = encode_transact_order(order, true).expect("encodes");
        check(op, &plain, &marked, &want);
        assert!(!seen.contains(&op));
        seen.push(op);
        prev = Some(order);
    }
    assert_eq!(seen.len(), 5, "one sample per TransactOrder variant");
}

/// `77` by hand: `{u8 t, gold, u16 n, n items, u16 n, n u8 qty}` per side
/// (`send_table.rs` 77: `0x102b 0x6` then `0x100b 0x6`); 78 takes 121 units,
/// the most below `wstr[122]`.
#[test]
fn the_transact_quantity_and_string_bytes() {
    let order = TransactOrder::Quantity {
        transaction: 0x0C,
        give: side(5, &[0x0000_0102], &[3]),
        recv: side(0, &[], &[]),
    };
    let wire = encode_transact_order(order, true).expect("encodes");
    assert_eq!(
        wire,
        [
            0x4D, 0x80, 0x0C, 5, 0, 0, 0, 1, 0, 0x02, 0x01, 0, 0, 1, 0, 3, 0, 0, 0, 0, 0, 0, 0, 0
        ]
    );
    let full = encode_transact_order(
        TransactOrder::String {
            transaction: 1,
            text: WireText::new(&[0x0041; 121]).expect("fits"),
        },
        false,
    )
    .expect("121 units are below the bound");
    assert_eq!(full.len(), 247, "2 + 1 + 2 + 2 * 121");
}

/// No order's `Debug` prints a name or a text the player typed. (Prints of
/// the three orders that once held bare units.)
#[test]
fn the_debug_of_an_order_prints_no_text() {
    let name = TransactOrder::String {
        transaction: 1,
        text: WireText::new(&[0x0041; 121]).expect("fits"),
    };
    let battle = GameOrder::SelectBattle {
        value: 0,
        name: WireText::new(&[0x0041; 3]).expect("fits"),
    };
    let seek = GameOrder::SearchBegin {
        mode: 0,
        text: WireText::new(&[0x0041; 2]).expect("fits"),
        value: 0,
    };
    for shown in [
        format!("{name:?}"),
        format!("{battle:?}"),
        format!("{seek:?}"),
    ] {
        assert!(!shown.contains("65, 65"), "{shown}");
    }
}

/// The encode of `order` with provenance (the retail steady state).
#[allow(
    clippy::large_types_passed_by_value,
    reason = "test helper; `encode_game_order` takes the order by value"
)]
fn wire(order: GameOrder) -> Vec<u8> {
    encode_game_order(order, true).unwrap_or_else(|e| panic!("{order:?}: {e}"))
}

/// The hero commands by hand: `25 {hero, u32 slot}` 10 B, `28 {hero, skill,
/// copy, target}` 18 B, `29 {hero, skill, copy}` 14 B. Spec: `send_table.rs`.
#[test]
fn the_hero_command_bytes() {
    assert_eq!(
        wire(GameOrder::HeroDisableAi {
            agent: 0x2F,
            slot: 3
        }),
        [0x19, 0x80, 0x2F, 0, 0, 0, 3, 0, 0, 0]
    );
    assert_eq!(
        wire(GameOrder::HeroPrioritize {
            agent: 0x2F,
            skill: 1749,
            copy: 0,
            target: 0x1C,
        }),
        [
            0x1C, 0x80, 0x2F, 0, 0, 0, 0xD5, 0x06, 0, 0, 0, 0, 0, 0, 0x1C, 0, 0, 0
        ]
    );
    assert_eq!(
        wire(GameOrder::HeroUnprioritize {
            agent: 0x2F,
            skill: 1749,
            copy: 1
        }),
        [0x1D, 0x80, 0x2F, 0, 0, 0, 0xD5, 0x06, 0, 0, 1, 0, 0, 0]
    );
}

/// The flags: `26 {hero, x, y, plane}` = 18 B and `27 {x, y, plane}` = 14 B,
/// the clear as `x = y = +Inf` (`0x7f800000`).
#[test]
fn the_flag_bytes() {
    let inf = f32::INFINITY.to_bits();
    assert_eq!(
        wire(GameOrder::MoveToPoint {
            agent: 0x2F,
            x_bits: inf,
            y_bits: inf,
            plane: 0,
        }),
        [
            0x1A, 0x80, 0x2F, 0, 0, 0, 0, 0, 0x80, 0x7F, 0, 0, 0x80, 0x7F, 0, 0, 0, 0
        ]
    );
    assert_eq!(
        wire(GameOrder::MoveToPointParty {
            x_bits: 1.5f32.to_bits(),
            y_bits: (-2.0f32).to_bits(),
            plane: 2,
        }),
        [0x1B, 0x80, 0, 0, 0xC0, 0x3F, 0, 0, 0, 0xC0, 2, 0, 0, 0]
    );
}

/// The calls and the bar edits: `35 {u8 alert, agent}` 7 B (alert FIRST), `38
/// {target, u8 1}` 7 B, `92 {agent, hotKey, 0, 0}` 18 B (the drag off the bar),
/// `94` 22 B, `95` 18 B. Spec: `send_table.rs`.
#[test]
fn the_alert_and_bar_edit_bytes() {
    assert_eq!(
        wire(GameOrder::AlertSimple {
            alert: 5,
            agent: 0x1C
        }),
        [0x23, 0x80, 5, 0x1C, 0, 0, 0]
    );
    assert_eq!(
        wire(GameOrder::Attack {
            agent: 0x0102,
            call: 1
        }),
        [0x26, 0x80, 0x02, 0x01, 0, 0, 1]
    );
    assert_eq!(
        wire(GameOrder::SkillSetHotKey {
            agent: 0x1C,
            hot_key: 4,
            skill: 0,
            copy: 0,
        }),
        [
            0x5C, 0x80, 0x1C, 0, 0, 0, 4, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0
        ]
    );
    assert_eq!(
        wire(GameOrder::SkillSwapHotKeys {
            agent: 0x1C,
            skill_a: 0x0102,
            copy_a: 1,
            skill_b: 0x0304,
            copy_b: 2,
        }),
        [
            0x5E, 0x80, 0x1C, 0, 0, 0, 0x02, 0x01, 0, 0, 1, 0, 0, 0, 0x04, 0x03, 0, 0, 2, 0, 0, 0
        ]
    );
    assert_eq!(
        wire(GameOrder::SkillSwapHotKeysBlank {
            agent: 0x1C,
            skill: 0x0102,
            copy: 1,
            empty_hot_key: 7,
        }),
        [
            0x5F, 0x80, 0x1C, 0, 0, 0, 0x02, 0x01, 0, 0, 1, 0, 0, 0, 7, 0, 0, 0
        ]
    );
}

/// `43 {u32 session, u16 n, n × (s16 x, s16 y)}`: only the used knots go;
/// a ping is one knot; 16 knots fill the reserve (`0x102b`).
#[test]
fn the_compass_stroke_bytes() {
    let mut knots = [UNUSED; 16];
    knots[0] = 0x0005_FFFD; // x = -3, y = 5
    knots[1] = 0xFFFF_0010; // x = 16, y = -1
    assert_eq!(
        wire(GameOrder::DrawMinimap {
            session: 7,
            count: 2,
            knots,
        }),
        [
            0x2B, 0x80, 7, 0, 0, 0, 2, 0, 0xFD, 0xFF, 0x05, 0, 0x10, 0, 0xFF, 0xFF
        ]
    );
    assert_eq!(
        wire(GameOrder::DrawMinimap {
            session: 6,
            count: 1,
            knots,
        }),
        [0x2B, 0x80, 6, 0, 0, 0, 1, 0, 0xFD, 0xFF, 0x05, 0]
    );
    let full = wire(GameOrder::DrawMinimap {
        session: 0,
        count: 16,
        knots: [0x0001_0002; 16],
    });
    assert_eq!(full.len(), 72, "2 + 4 + 2 + 16 * 4");
    assert_eq!(full[6..8], [16, 0]);
}

/// The single-value sends: `68 {1}`, `88 SetTitle {u32}`, `59 {0x01}` (the
/// travel option), `83 {0x80}` (a gadget dialog's cancel): 6 B each, a
/// `0x404`.
#[test]
fn the_single_value_bytes() {
    assert_eq!(
        wire(GameOrder::SetViewpointPlayer { player: 1 }),
        [0x44, 0x80, 1, 0, 0, 0]
    );
    assert_eq!(
        wire(GameOrder::SetTitle { title: 0x0102_0304 }),
        [0x58, 0x80, 4, 3, 2, 1]
    );
    assert_eq!(
        wire(GameOrder::InteractResponse { option: 0x01 }),
        [0x3B, 0x80, 1, 0, 0, 0]
    );
    assert_eq!(
        wire(GameOrder::UseResponse { option: 0x80 }),
        [0x53, 0x80, 0x80, 0, 0, 0]
    );
}

/// The world actions: `57 {npc, 0}`, `63 {item, 0}`, `81 {gadget, 1}` /
/// `{chest, 0}`: 7 B (`0x10, 0x104`); `51 {agent}` 6 B (`0x10`).
#[test]
fn the_world_action_bytes() {
    assert_eq!(
        wire(GameOrder::Interact {
            agent: 0x0203,
            call: 0
        }),
        [0x39, 0x80, 0x03, 0x02, 0, 0, 0]
    );
    assert_eq!(
        wire(GameOrder::Pickup {
            agent: 0x0405,
            call: 0
        }),
        [0x3F, 0x80, 0x05, 0x04, 0, 0, 0]
    );
    assert_eq!(
        wire(GameOrder::Use {
            agent: 0x0607,
            call: 1
        }),
        [0x51, 0x80, 0x07, 0x06, 0, 0, 1]
    );
    assert_eq!(
        wire(GameOrder::Use {
            agent: 0x0607,
            call: 0
        }),
        [0x51, 0x80, 0x07, 0x06, 0, 0, 0]
    );
    assert_eq!(
        wire(GameOrder::Follow { agent: 0x0809 }),
        [0x33, 0x80, 0x09, 0x08, 0, 0]
    );
}

/// `177 {u16 map, u8 territory, u16 district, u8 language, u8 1}` = 9 B; the
/// international district is territory `-2` (`0xfe`), language 0, the last
/// field 1. `193 {active, secondary}` = 10 B. Spec: `send_table.rs`.
#[test]
fn the_travel_and_selection_bytes() {
    assert_eq!(
        wire(GameOrder::TravelMission {
            mission: 0x0102,
            territory: 0xFE,
            district: 1,
            language: 0,
            flag: 1,
        }),
        [0xB1, 0x80, 0x02, 0x01, 0xFE, 1, 0, 0, 1]
    );
    assert_eq!(
        wire(GameOrder::AgentSelection {
            active: 0x0102,
            secondary: 0x0304
        }),
        [0xC1, 0x80, 0x02, 0x01, 0, 0, 0x04, 0x03, 0, 0]
    );
}

/// `99 AbortRequest` is the opcode alone; `165 {u8}` is `{1}` from the
/// button (ask) and `{0}` from the warning's Yes (commit), 3 B.
#[test]
fn the_cinematic_abort_and_select_mission_bytes() {
    assert_eq!(encode_cinematic_abort(false), [0x63, 0x00]);
    assert_eq!(encode_cinematic_abort(true), [0x63, 0x80]);
    assert_eq!((SELECT_MISSION_ASK, SELECT_MISSION_COMMIT), (1, 0));
    assert_eq!(
        encode_select_mission(SELECT_MISSION_ASK, true).as_deref(),
        Ok(&[0xA5, 0x80, 1][..])
    );
    assert_eq!(
        encode_select_mission(SELECT_MISSION_COMMIT, false).as_deref(),
        Ok(&[0xA5, 0x00, 0][..])
    );
}

/// `encode_words` must refuse a value list longer than the row, as `encode`
/// refuses a short one (the client's definition error, `GameEncodeError::FieldMismatch`).
/// (`zip` once dropped it and sent `88 {1}`.)
#[test]
fn encode_words_refuses_an_extra_value() {
    assert!(matches!(
        encode_words(CtosOpcode::SetTitle.code(), &[1, 2], false),
        Err(GameEncodeError::FieldMismatch { .. })
    ));
}

/// `encode_game_order`'s doc: `ArrayOverReserve` for more than 16 knots.
/// (`count = 17` once clamped to the 16 stored knots.)
#[test]
fn draw_minimap_over_sixteen_knots_is_an_error() {
    let order = GameOrder::DrawMinimap {
        session: 1,
        count: 17,
        knots: [0x0001_0002; 16],
    };
    assert!(matches!(
        encode_game_order(order, true),
        Err(GameEncodeError::ArrayOverReserve { .. })
    ));
}

/// `encode_transact_order`'s doc: an error for a count past
/// [`TRANSACT_ITEMS`] (`.take(count)` once clamped).
#[test]
fn transact_count_past_sixteen_is_an_error() {
    let mut give = side(1, &[2], &[3]);
    give.count = 17;
    let order = TransactOrder::Transact {
        transaction: 0x0C,
        give,
        recv: side(0, &[], &[]),
    };
    assert!(matches!(
        encode_transact_order(order, true),
        Err(GameEncodeError::ArrayOverReserve { .. })
    ));
}

/// `encode_transact_order`'s doc: an error for a string past its bound
/// (`wstr[122]`; `len = 200` once sent the 121 stored units).
#[test]
fn transact_string_past_its_bound_is_an_error() {
    let order = TransactOrder::String {
        transaction: 1,
        text: WireText {
            units: [0x0041; 121],
            len: 200,
        },
    };
    assert!(matches!(
        encode_transact_order(order, true),
        Err(GameEncodeError::StringOverBound { .. })
    ));
}
