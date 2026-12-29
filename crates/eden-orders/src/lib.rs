//! The orders the client sends and the trade messages it receives, shared
//! by `eden-client` and `eden-network`.
//!
//! `eden-network`'s `game::ctos` re-exports the order enums and encodes them
//! (`eden_network::game::ctos::encode_*`); `game::typed::trade` decodes into
//! [`TradeMessage`]. `eden-client` builds [`GameOrder`], [`ItemOrder`] and
//! [`TradeOrder`] and reads [`TradeMessage`], [`TradeItem`] and [`BagId`].
//! Names, texts and `Guid`s travel as [`WireText`] / [`GuidBytes`] so the
//! derived `Debug` prints none of them. This crate holds the data only: no
//! wire bytes, no sockets, no client state (crate layer L1).
//!
//! Variant and field lists: the client's send formats, as listed in `eden-network`'s
//! `game::ctos`.

/// The slots of one skill bar (the client's skill-set send always carries 8).
/// `eden-network`'s `game::typed::HOT_KEYS` and `eden-client`'s
/// `skillbar::HOT_KEYS` re-export it.
pub const HOT_KEYS: usize = 8;

/// One player-trade order: `CtoS
/// 73` asks a player, trade-block orders 0–7 run the session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TradeOrder {
    /// `73 {agent}`: ask the player `agent` to trade.
    Request {
        /// The player's agent.
        agent: u32,
    },
    /// `0 {player}`: take a request (the client sends it at
    /// once).
    Accept {
        /// The partner's player number.
        player: u32,
    },
    /// `1`: leave the session.
    Abort,
    /// `2 {item, u8 quantity}`.
    OfferItem {
        /// The item.
        item: u32,
        /// How many (one byte on the wire).
        quantity: u8,
    },
    /// `3 {gold}`: submit the offer with this gold.
    Submit {
        /// The gold offered.
        gold: u32,
    },
    /// `4`.
    RevokeConfirm,
    /// `5 {item, u8 quantity}`.
    RevokeItem {
        /// The item.
        item: u32,
        /// How many.
        quantity: u8,
    },
    /// `6`: change the offer.
    RevokeSubmit,
    /// `7`: accept the trade.
    Confirm,
}

/// A server-assigned bag id (0 = no bag).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BagId(pub u16);

/// One item order: what the
/// client's item-order layer sends once its local checks pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(
    clippy::large_enum_variant,
    reason = "`GameOrder` is `Copy`; boxing would drop `Copy` from both"
)]
pub enum ItemOrder {
    /// A trade order (`eden_network::game::ctos::encode_trade_order`), sent on the item path because
    /// the trade window offers inventory items.
    Trade(TradeOrder),
    /// A merchant / trader order (`encode_transact_order`), on the item
    /// path for the same reason: the merchant window buys into and sells
    /// from the inventory.
    Transact(TransactOrder),
    /// `105 {item}`.
    Destroy {
        /// The item.
        item: u32,
    },
    /// `108 {tool, item}`: the tool (a kit) on the item.
    Interact {
        /// The tool.
        tool: u32,
        /// The item.
        item: u32,
    },
    /// `114 {item, u16 bag id, u8 slot}`.
    Move {
        /// The item.
        item: u32,
        /// The destination bag id.
        bag: BagId,
        /// The slot.
        slot: u8,
    },
    /// `117 {item, count, u16 bag id, u8 slot}`.
    MoveQuantity {
        /// The item.
        item: u32,
        /// How many.
        quantity: u32,
        /// The destination bag id.
        bag: BagId,
        /// The slot.
        slot: u8,
    },
    /// `124 {character gold, storage gold}`: the totals after a deposit or a
    /// withdrawal.
    TransferGold {
        /// The character's gold after.
        character: u32,
        /// The storage gold after.
        storage: u32,
    },
    /// `44 {item, u8 quantity}` (`GAME_CMSG_DROP_ITEM`): an item to the
    /// ground.
    Drop {
        /// The item.
        item: u32,
        /// How many, `1..=250`.
        quantity: u8,
    },
    /// `47 {amount}` (`GAME_CMSG_DROP_GOLD`): gold to the ground.
    DropGold {
        /// The amount.
        amount: u32,
    },
    /// `41 {u32 buffId}` (`GAME_CMSG_DROP_BUFF`): the upkeep
    /// monitor's double click, a character-block order on this path as `87` is.
    CancelBuff {
        /// The buff id.
        buff_id: u32,
    },
    /// `50 {u8 set}` (`GAME_CMSG_ACTIVATE_WEAPON_SET`): the weapon bar's set
    /// request, a character-block order on this path as `87` is.
    EquipSet {
        /// The set, `0..=3`.
        set: u8,
    },
    /// `17 {quest}` (`GAME_CMSG_QUEST_ABANDON`): the quest log's confirmed
    /// abandon. A character-block order on this path, as `87` is.
    QuestAbort {
        /// The quest.
        quest: u32,
    },
    /// `18 {quest}` (`GAME_CMSG_QUEST_REQUEST_INFOS`): the description pull.
    QuestDesc {
        /// The quest.
        quest: u32,
    },
    /// `19 {}` (`CtosOpcode::ChallengeDeselect`): the mission row chosen.
    QuestDeselect,
    /// `20 {quest, u8 needMarker}` (`GAME_CMSG_QUEST_SET_ACTIVE_CONFIRMED`).
    QuestSelect {
        /// The quest.
        quest: u32,
        /// 1 when the record's marker is `(+INF, +INF)`.
        need_marker: u8,
    },
    /// `87 {value, mask}` (`GAME_CMSG_EQUIP_VISIBILITY`): the equipment
    /// visibility bits under `mask`.
    SetStatVis {
        /// The new bits.
        value: u32,
        /// Which bits change.
        mask: u32,
    },
    /// `126 {item}`.
    Use {
        /// The item.
        item: u32,
    },
    /// `119 {u16 inventory, kit, item}`: `inventory` is the item's own
    /// inventory id.
    SalvageBegin {
        /// The item's inventory.
        inventory: u16,
        /// The salvage kit.
        kit: u32,
        /// The item.
        item: u32,
    },
    /// `120`.
    SalvageCancel,
    /// `121`.
    SalvageEnd,
    /// `122`: the materials.
    SalvageMaterial,
    /// `48 {item}`: equip on the controlled character.
    Equip {
        /// The item.
        item: u32,
    },
    /// `49 {agent, item}`: equip on a hero (`CtosOpcode::OrderEquipHero`).
    EquipHero {
        /// The hero's agent.
        agent: u32,
        /// The item.
        item: u32,
    },
    /// `107 {item, u8 wire slot}`: equip a bag; `wire_slot` is
    /// bag slot's `+ 1`, 0 for the first free basic slot.
    EquipBag {
        /// The bag item.
        item: u32,
        /// The wire slot.
        wire_slot: u8,
    },
    /// A UI order that is neither an item order nor a cast
    /// (`eden_network::game::ctos::encode_game_order`).
    Game(GameOrder),
}

/// The UI's character- and party-block orders that are neither item orders nor
/// casts, carried on the item path as [`ItemOrder::Game`] (real sends).
/// Floats travel as
/// their bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(
    clippy::large_enum_variant,
    reason = "fixed string buffers keep it Copy; `GuildSetMotd` (wstr[256]) is encoder-only"
)]
pub enum GameOrder {
    /// `14 {agent, mod id, attribute}`.
    AttribDec {
        /// The agent.
        agent: u32,
        /// The pending mod's id.
        id: u32,
        /// character attrib.
        attribute: u32,
    },
    /// `15 {agent, mod id, attribute}`.
    AttribInc {
        /// The agent.
        agent: u32,
        /// The pending mod's id.
        id: u32,
        /// character attrib.
        attribute: u32,
    },
    /// `21 {hero, mode}`.
    CommandAiMode {
        /// The hero.
        agent: u32,
        /// hero behaviour.
        mode: u32,
    },
    /// `22 {hero, target}`.
    CommandAiPriorityTarget {
        /// The hero.
        agent: u32,
        /// The target, 0 none.
        target: u32,
    },
    /// `25 {hero, slot}`.
    HeroDisableAi {
        /// The hero.
        agent: u32,
        /// The slot.
        slot: u32,
    },
    /// `26 {hero, vec2, plane}`: a hero's flag, `(+∞, +∞)` removes it.
    MoveToPoint {
        /// The hero.
        agent: u32,
        /// `x` bits.
        x_bits: u32,
        /// `y` bits.
        y_bits: u32,
        /// The plane.
        plane: u32,
    },
    /// `27 {vec2, plane}`: the party flag.
    MoveToPointParty {
        /// `x` bits.
        x_bits: u32,
        /// `y` bits.
        y_bits: u32,
        /// The plane.
        plane: u32,
    },
    /// `28 {hero, skill, copy, target}`.
    HeroPrioritize {
        /// The hero.
        agent: u32,
        /// The skill.
        skill: u32,
        /// Its copy.
        copy: u32,
        /// The target.
        target: u32,
    },
    /// `29 {hero, skill, copy}`.
    HeroUnprioritize {
        /// The hero.
        agent: u32,
        /// The skill.
        skill: u32,
        /// Its copy.
        copy: u32,
    },
    /// `33 {agent, buff}`.
    AlertBuffSource {
        /// The agent.
        agent: u32,
        /// The buff id.
        buff: u32,
    },
    /// `35 {u8 alert, agent}`.
    AlertSimple {
        /// simple alert.
        alert: u8,
        /// The agent.
        agent: u32,
    },
    /// `37 {agent, item, item}`.
    AlertWielding {
        /// The agent.
        agent: u32,
        /// The set's first item.
        first: u32,
        /// The second.
        second: u32,
    },
    /// `38 {agent, u8 call}`.
    Attack {
        /// The agent.
        agent: u32,
        /// 1: a call.
        call: u8,
    },
    /// `43 {session, n knots}`, `n ≤ 16`.
    DrawMinimap {
        /// The session id.
        session: u32,
        /// How many of `knots` go.
        count: u8,
        /// `(u16)x | y << 16` each.
        knots: [u32; 16],
    },
    /// `46 {}`.
    DropBundleItem,
    /// `65 {agent, u8 profession}`.
    SetProfessionSecondary {
        /// The agent.
        agent: u32,
        /// The profession.
        profession: u8,
    },
    /// `68 {player}`.
    SetViewpointPlayer {
        /// The player number.
        player: u32,
    },
    /// `81 {gadget, u8 call}`.
    Use {
        /// The gadget agent.
        agent: u32,
        /// 1: a call.
        call: u8,
    },
    /// `88 {title}`.
    SetTitle {
        /// The title.
        title: u32,
    },
    /// `92 {agent, hotKey, skill, copy}`.
    SkillSetHotKey {
        /// The agent.
        agent: u32,
        /// The slot.
        hot_key: u8,
        /// The skill, 0 clears.
        skill: u32,
        /// Its copy.
        copy: u32,
    },
    /// `93 {agent, n skills}` `GAME_CMSG_SKILLBAR_LOAD` (a template's
    /// Load: always 8): `encode_skill_set_hot_keys`.
    SkillSetHotKeys {
        /// The agent.
        agent: u32,
        /// How many of `skills` go (`<= 8`).
        count: u8,
        /// The bar.
        skills: [u32; HOT_KEYS],
    },
    /// `94 {agent, skill, copy, skill, copy}`.
    SkillSwapHotKeys {
        /// The agent.
        agent: u32,
        /// The first slot's skill.
        skill_a: u32,
        /// Its copy.
        copy_a: u32,
        /// The second slot's skill.
        skill_b: u32,
        /// Its copy.
        copy_b: u32,
    },
    /// `95 {agent, skill, copy, emptyHotKey}`.
    SkillSwapHotKeysBlank {
        /// The agent.
        agent: u32,
        /// The skill.
        skill: u32,
        /// Its copy.
        copy: u32,
        /// The empty slot.
        empty_hot_key: u8,
    },
    /// `115 {u16 bag}`.
    MoveAll {
        /// The bag id.
        bag: u16,
    },
    /// `177 {u16 map, u8 territory, u16 district, u8 language, u8 flag}`.
    TravelMission {
        /// The mission.
        mission: u16,
        /// The territory.
        territory: u8,
        /// The district.
        district: u16,
        /// The language.
        language: u8,
        /// The last `int` (1).
        flag: u8,
    },
    /// `193 {active, secondary}`.
    AgentSelection {
        /// The active (manual) selection.
        active: u32,
        /// The secondary (auto) selection.
        secondary: u32,
    },
    // --- World actions and the dialog ----------------------------------
    /// `40 {}`: cancel the current order, from the Escape key
    /// ("Cancel Action").
    OrderCancel,
    /// `51 {agent}`: follow a living ally.
    Follow {
        /// The agent.
        agent: u32,
    },
    /// `57 {agent, u8 call}`: talk to an NPC.
    Interact {
        /// The agent.
        agent: u32,
        /// 1: a call.
        call: u8,
    },
    /// `59 {option}`: an NPC dialog's option (mode 1).
    InteractResponse {
        /// The option id.
        option: u32,
    },
    /// `60 {u32}`. **Encoder only, never sent.**
    InteractSetHotKey {
        /// The value (meaning not known).
        value: u32,
    },
    /// `63 {item agent, u8 call}`: pick up a ground item.
    Pickup {
        /// The item's agent.
        agent: u32,
        /// 1: a call.
        call: u8,
    },
    /// `83 {option}`: a gadget dialog's option (mode 0).
    UseResponse {
        /// The option id.
        option: u32,
    },
    // --- Encoders only, never sent (no Eden control yet) ---------------
    /// `30 {u16 hero}` `GAME_CMSG_HERO_ADD`: add a hero. **Encoder only, never
    /// sent.**
    HeroActivate {
        /// The hero.
        hero: u16,
    },
    /// `31 {u16 hero}` `GAME_CMSG_HERO_KICK`: kick a hero. Sent: the party
    /// window's Kick on one's own hero.
    HeroDeactivate {
        /// The hero.
        hero: u16,
    },
    /// `79 {u8, u16, u8}` `GAME_CMSG_UNEQUIP_ITEM`:
    /// sent by the Inventory's drag out of an equip slot; the fields are
    /// `(equip slot, bag id, slot)`.
    Unequip {
        /// The equip slot.
        equip_slot: u8,
        /// The target bag's id.
        bag_id: u16,
        /// The target bag slot.
        slot: u8,
    },
    /// `80 {agent, u8, u16, u8}` `CtosOpcode::OrderUnequipHero`
    /// (sent for a hero's pane).
    UnequipHero {
        /// The hero.
        agent: u32,
        /// As [`GameOrder::Unequip`]'s three.
        equip_slot: u8,
        /// The target bag's id.
        bag_id: u16,
        /// The target bag slot.
        slot: u8,
    },
    /// `82 {agent, u32}` `CtosOpcode::OrderUseItem`. **Encoder only, never sent.**
    UseItem {
        /// The agent.
        agent: u32,
        /// The item.
        item: u32,
    },
    /// `140 {}` `CtosOpcode::FailedToLoad`. **Encoder only, never
    /// sent.**
    FailedToLoad,
    /// `141 {u16 feat, u8 cycle}` `CtosOpcode::FeatRequest`: the Feat board's
    /// request for a cycle's scores.
    FeatRequest {
        /// The feat.
        feat: u16,
        /// feat cycle.
        cycle: u8,
    },
    /// `142 {u32}` `CtosOpcode::ObserveGame`: the observer window's Observe.
    ObserveGame {
        /// The game.
        game: u32,
    },
    /// `143 {}` `CtosOpcode::ObserveGetList`: the observer window's open and its
    /// 15 s timer.
    ObserveGetList,
    /// `148 {u8 language}` `CtosOpcode::SetLanguage`: the text language, sent on a change.
    SetLanguage {
        /// The language.
        language: u8,
    },
    /// `149 {u8 language}` `CtosOpcode::SetAudioLanguage`. **Encoder only, never
    /// sent.**
    SetAudioLanguage {
        /// The language.
        language: u8,
    },
    /// `156 {u16 party}` `GAME_CMSG_PARTY_ACCEPT_INVITE`, from accepting an invitation
    /// (the leader only, a party on the received list). Sent: the party window's Accept on
    /// a received invitation (`PartyCommand::InviteAccept`).
    InviteAccept {
        /// The inviting party.
        party: u16,
    },
    /// `157 {u16}` `GAME_CMSG_PARTY_ACCEPT_CANCEL`, from cancelling a sent invitation.
    /// Sent: Kick on a sent invitation (`PartyCommand::InviteCancel`).
    InviteCancel {
        /// The invited party (assumed, as `156`).
        party: u16,
    },
    /// `158 {u16}` `GAME_CMSG_PARTY_ACCEPT_REFUSE`. Sent: the
    /// party window's Decline (`PartyCommand::InviteDecline`).
    InviteDecline {
        /// The inviting party (assumed, as `156`).
        party: u16,
    },
    /// `159 {u16}` `GAME_CMSG_PARTY_INVITE_NPC`. Sent: the party window's `+` with
    /// nothing typed and an agent target (`PartyCommand::InviteHenchman`).
    InviteHenchman {
        /// The henchman (assumed: its agent).
        agent: u16,
    },
    /// `160 {u16}` `GAME_CMSG_PARTY_INVITE_PLAYER`. Sent: the same with a player target
    /// (`PartyCommand::InviteMember`).
    InviteMember {
        /// The player.
        player: u16,
    },
    /// `168 {u16}` `GAME_CMSG_PARTY_KICK_NPC`. Sent: the party window's Kick on
    /// a henchman.
    RemoveHenchman {
        /// The henchman (assumed: its agent).
        agent: u16,
    },
    // --- Encoders only, never sent (no Eden control yet). Fields are named by type (`send_table.rs`); a further role is assumed where marked, else unknown. ----------------------------------------------
    /// `153 {}` `CtosOpcode::BattleUnregisterRequest`.
    BattleUnregister,
    /// `154 {}` `CtosOpcode::GetRedirectList`.
    GetRedirectList,
    /// `163 {}` `GAME_CMSG_PARTY_CANCEL_ENTER_CHALLENGE`.
    RedirectCancel,
    /// `164 {u8, wstr[64]}` `CtosOpcode::SelectBattleRequest`.
    SelectBattle {
        /// The `unsigned int` (one byte).
        value: u8,
        /// The name.
        name: WireText<SELECT_BATTLE_UNITS>,
    },
    /// `166 {u16 EMission, u32, u8}` `CtosOpcode::SelectMissionRequestMission` (the send table's descriptive row).
    SelectMissionRequestMission {
        /// The mission.
        mission: u16,
        /// The `unsigned int`.
        value: u32,
        /// The `int` (one byte).
        flag: u8,
    },
    /// `167 {}` `CtosOpcode::SelectOfferRequest`.
    SelectOffer,
    /// `170 {u8 party search mode, wstr[32], u16}` `GAME_CMSG_PARTY_SEARCH_SEEK`.
    SearchBegin {
        /// party search mode.
        mode: u8,
        /// The typed text.
        text: WireText<SEARCH_TEXT_UNITS>,
        /// The `unsigned int` (two bytes).
        value: u16,
    },
    /// `171 {}` `GAME_CMSG_PARTY_SEARCH_CANCEL`.
    SearchEnd,
    /// `172 {u16}` `GAME_CMSG_PARTY_SEARCH_REQUEST_JOIN`.
    SearchInviteAdd {
        /// The `unsigned int` (assumed: a party id).
        party: u16,
    },
    /// `173 {u16}` `CtosOpcode::SearchInviteRemoveRequest`.
    SearchInviteRemove {
        /// The `unsigned int` (assumed: a party id).
        party: u16,
    },
    /// `174 {u8}` `GAME_CMSG_PARTY_SEARCH_TYPE`.
    SearchUpdateMode {
        /// party search mode.
        mode: u8,
    },
    /// `176 {Guid, u8}` `GAME_CMSG_PARTY_ENTER_GUILD_HALL`: the
    /// world map's guild-hall travel, `{the guild's GUID, 1}`.
    TravelGuildHall {
        /// The guild's `Guid` (its `Debug` redacts).
        guild: GuidBytes,
        /// The `int` (one byte).
        flag: u8,
    },
    /// `178 {u8}` `CtosOpcode::TravelMissionLogin`.
    TravelMissionLogin {
        /// The `int` (one byte).
        flag: u8,
    },
    /// `16 {agent, n attributes, n values}` `GAME_CMSG_ATTRIBUTE_LOAD`.
    AttribSetAll {
        /// The agent.
        agent: u32,
        /// How many of each array go (`<= 16`).
        count: u8,
        /// character attribs.
        attributes: [u32; ATTRIB_SET_ALL],
        /// Their ranks.
        ranks: [u32; ATTRIB_SET_ALL],
    },
    /// `34 {agent, skill}` `CtosOpcode::OrderAlertBuffTarget`.
    AlertBuffTarget {
        /// The agent.
        agent: u32,
        /// The skill.
        skill: u32,
    },
    /// `36 {agent, skill}` `CtosOpcode::OrderAlertSkillUsage`.
    AlertSkillUsage {
        /// The agent.
        agent: u32,
        /// The skill.
        skill: u32,
    },
    /// `89 {}` `GAME_CMSG_TITLE_HIDE`.
    SetTitleNone,
    /// `90 {}` `CtosOpcode::SkillCaptureCancel`.
    SkillCaptureCancel,
    /// `91 {u32}` `CtosOpcode::SkillCaptureComplete`.
    SkillCaptureComplete {
        /// The `unsigned int` (assumed: the skill).
        skill: u32,
    },
    /// `23 {agent}` `CtosOpcode::CommandDropBundle`.
    CommandDropBundle {
        /// The agent (assumed: a hero).
        agent: u32,
    },
    /// `66 {agent}` `CtosOpcode::OrderSetViewpointAgent`.
    SetViewpointAgent {
        /// The agent.
        agent: u32,
    },
    /// `67 {u8}` `CtosOpcode::OrderSetViewpointMarker`.
    SetViewpointMarker {
        /// The marker.
        marker: u8,
    },
    /// `69 {n bytes}` `CtosOpcode::OrderStorePrefs`.
    StorePrefs {
        /// How many of `bytes` go (`<= 256`).
        len: u16,
        /// The bytes.
        bytes: [u8; STORE_PREFS_BYTES],
    },
    /// `72 {vec2, plane}` `CtosOpcode::OrderTeleport`.
    Teleport {
        /// `x` bits.
        x_bits: u32,
        /// `y` bits.
        y_bits: u32,
        /// The plane.
        plane: u32,
    },
    /// `85 {u32}` `CtosOpcode::SetAppearance`.
    SetAppearance {
        /// The appearance word.
        appearance: u32,
    },
    /// `86 {u16 hero, u32}` `CtosOpcode::SetMercenaryHero`.
    SetMercenaryHero {
        /// The hero.
        hero: u16,
        /// The `unsigned int`.
        value: u32,
    },
    /// `103 {u32, u8, u16, u8}` `CtosOpcode::OrderBookPageRemove` (four
    /// `unsigned int`s).
    BookPageRemove {
        /// The first.
        a: u32,
        /// The second (one byte).
        b: u8,
        /// The third (two bytes).
        c: u16,
        /// The fourth (one byte).
        d: u8,
    },
    /// `106 {item, n dyes}` `CtosOpcode::OrderDye`.
    Dye {
        /// The item.
        item: u32,
        /// How many of `dyes` go (`<= 4`).
        count: u8,
        /// The dye items.
        dyes: [u32; DYE_ITEMS],
    },
    /// `109 {u32, u32}` `GAME_CMSG_TOME_UNLOCK_SKILL`.
    LearnSkill {
        /// The item.
        item: u32,
        /// The skill.
        skill: u32,
    },
    /// `112 {item}` `CtosOpcode::OrderMarketRemove`.
    MarketRemove {
        /// The item.
        item: u32,
    },
    /// `116 {u8, u8}` `CtosOpcode::OrderMoveBag` (the
    /// request `StoC 332` answers, assumed).
    MoveBag {
        /// bag slot.
        from: u8,
        /// bag slot.
        to: u8,
    },
    /// `123 {u8}` `GAME_CMSG_ITEM_SALVAGE_UPGRADE` (`StoC 359`
    /// answers).
    SalvageRemove {
        /// item upgrade slot.
        slot: u8,
    },
    /// `125 {u32, u16, u8}` `CtosOpcode::OrderUnequipBag` (three `unsigned int`s;
    /// assumed: bag item, target bag id, slot — `StoC 339`'s fields).
    UnequipBag {
        /// The bag's item.
        item: u32,
        /// The target bag id.
        bag_id: u16,
        /// The slot.
        slot: u8,
    },
    /// `127 {u8, u32}` `CtosOpcode::OrderUpgradeAdd`.
    UpgradeAdd {
        /// item upgrade slot.
        slot: u8,
        /// The `unsigned int` (assumed: the upgrade component).
        component: u32,
    },
    /// `128 {u16, u32}` `CtosOpcode::OrderUpgradeBegin`.
    UpgradeBegin {
        /// The item's inventory (two bytes).
        inventory: u16,
        /// The item.
        item: u32,
    },
    /// `129 {}` `CtosOpcode::OrderUpgradeCancel`.
    UpgradeCancel,
    /// `130 {}` `CtosOpcode::OrderUpgradeEnd`.
    UpgradeEnd,
    /// `133 {u16}` `GAME_CMSG_PVP_EQUIP_SPEC_REQUEST`.
    PvpEquipSpecRequest {
        /// The `unsigned int` (two bytes; assumed: the inventory, `StoC 348`).
        inventory: u16,
    },
    /// `134 {u16, u16, n u16, u8 dye colour, u8 equip slot, u8}`
    /// `CtosOpcode::PvpItemCreate`.
    PvpItemCreate {
        /// The inventory (two bytes).
        inventory: u16,
        /// The item (two bytes).
        item: u16,
        /// How many of `unlocks` go (`<= 4`).
        count: u8,
        /// The unlocks (two bytes each on the wire).
        unlocks: [u16; PVP_ITEM_PARTS],
        /// dye colour.
        color: u8,
        /// equip slot.
        slot: u8,
        /// The last `unsigned int` (one byte).
        flag: u8,
    },
    // --- Encoders only, never sent (no Eden control). Fields are named by type; a leading `u32` on the wire whose role is
    // unknown is `value`. -------------------------------------------------
    /// `32 {u8}` `CtosOpcode::ObserverAutoViewpoint` (sent: the observer's
    /// `ObserveAuto` box).
    ObserverAutoViewpoint {
        /// The `int` (one byte).
        flag: u8,
    },
    /// `52 {u32 cost, u8 guild service, arr32(4)}` `CtosOpcode::OrderGuildAddService`: the
    /// wire's `u32` is the cost.
    GuildAddService {
        /// The gold cost (the `unsigned int`).
        cost: u32,
        /// guild service (one byte).
        service: u8,
        /// How many of `words` go (`<= 4`).
        count: u8,
        /// The array.
        words: [u32; GUILD_SERVICE_WORDS],
    },
    /// `53 {u32, u8 faction, u32}` `GAME_CMSG_DEPOSIT_FACTION`.
    GuildAdjustFaction {
        /// The first `unsigned int`.
        value: u32,
        /// faction.
        faction: u8,
        /// The last `unsigned int`.
        amount: u32,
    },
    /// `54 {u32, wstr[32], wstr[6]}` `CtosOpcode::OrderGuildCreate`.
    GuildCreate {
        /// The price (`195`'s value).
        price: u32,
        /// The name (`< 32` units).
        name: WireText<GUILD_NAME_UNITS>,
        /// The tag (`< 6` units).
        tag: WireText<GUILD_TAG_UNITS>,
    },
    /// `56 {u32, u8 ×5, u16, u8}` `CtosOpcode::OrderGuildSetTabard`.
    GuildSetTabard {
        /// The price.
        price: u32,
        /// The tabard: five bytes, a word, a byte.
        bytes: [u8; 5],
        /// Its word.
        word: u16,
        /// Its last byte.
        byte: u8,
    },
    /// `101 {u32}` `CtosOpcode::OrderBookEnterMission`.
    BookEnterMission {
        /// The `unsigned int`.
        value: u32,
    },
    /// `102 {u32, u32, u8}` `CtosOpcode::OrderBookPageAdd`.
    BookPageAdd {
        /// The first two `unsigned int`s.
        values: [u32; 2],
        /// The third (one byte).
        page: u8,
    },
    /// `150 {u32, u16, u8}` `CtosOpcode::TournamentRequestParties`.
    TournamentRequestParties {
        /// The first `unsigned int` (assumed: the tournament, `StoC 369`).
        tournament: u32,
        /// The second (two bytes).
        a: u16,
        /// The third (one byte).
        b: u8,
    },
    /// `152 {}` `CtosOpcode::BattleRegisterRequest`.
    BattleRegister,
    /// `179 {u32, wstr[20]}` `CtosOpcode::RequestDemote`.
    GuildDemote {
        /// The `unsigned int`.
        value: u32,
        /// The member (`< 20` units).
        name: WireText<GUILD_MEMBER_UNITS>,
    },
    /// `180 {u32, wstr[20]}` `…RequestDesignateLeader`.
    GuildDesignateLeader {
        /// The `unsigned int`.
        value: u32,
        /// The member (`< 20` units).
        name: WireText<GUILD_MEMBER_UNITS>,
    },
    /// `181 {u32, wstr[32], u8 guild invite type}` `…RequestInvite`.
    GuildInvite {
        /// The `unsigned int`.
        value: u32,
        /// The invitee (`< 32` units).
        name: WireText<GUILD_NAME_UNITS>,
        /// guild invite type.
        kind: u8,
    },
    /// `182 {u32, Guid, u8 guild invite type}` `…RequestInviteAccept`.
    GuildInviteAccept {
        /// The `unsigned int`.
        value: u32,
        /// The guild's `Guid` (its `Debug` redacts).
        guild: GuidBytes,
        /// guild invite type.
        kind: u8,
    },
    /// `183 {u32, Guid, u8 guild invite type}` `…RequestInviteDecline`.
    GuildInviteDecline {
        /// The `unsigned int`.
        value: u32,
        /// The guild's `Guid` (its `Debug` redacts).
        guild: GuidBytes,
        /// guild invite type.
        kind: u8,
    },
    /// `184 {u32, wstr[20]}` `…RequestKickGuest`.
    GuildKickGuest {
        /// The `unsigned int`.
        value: u32,
        /// The guest (`< 20` units).
        name: WireText<GUILD_MEMBER_UNITS>,
    },
    /// `185 {u32, u16}` `…RequestKickGuild`.
    GuildKickGuild {
        /// The first `unsigned int`.
        value: u32,
        /// The second (two bytes; assumed: a guild index, `StoC 278`).
        guild: u16,
    },
    /// `186 {u32, wstr[20]}` `…RequestKickMember`.
    GuildKickMember {
        /// The `unsigned int`.
        value: u32,
        /// The member (`< 20` units).
        name: WireText<GUILD_MEMBER_UNITS>,
    },
    /// `187 {u32}` `…RequestLeaveGuild`.
    GuildLeave {
        /// The `unsigned int`.
        value: u32,
    },
    /// `188 {u32}` `…RequestLeaveAlliance`.
    GuildLeaveAlliance {
        /// The `unsigned int`.
        value: u32,
    },
    /// `189 {u32, wstr[20]}` `…RequestPromote`.
    GuildPromote {
        /// The `unsigned int`.
        value: u32,
        /// The member (`< 20` units).
        name: WireText<GUILD_MEMBER_UNITS>,
    },
    /// `190 {u32, wstr[256]}` `…RequestSetMotd`.
    GuildSetMotd {
        /// The `unsigned int`.
        value: u32,
        /// The message (`< 256` units).
        text: WireText<GUILD_MOTD_UNITS>,
    },
    /// `191 {u32, u8 guild invite type, wstr[32]}` `…RequestUninvite`.
    GuildUninvite {
        /// The `unsigned int`.
        value: u32,
        /// guild invite type.
        kind: u8,
        /// The invitee (`< 32` units).
        name: WireText<GUILD_NAME_UNITS>,
    },
    /// `192 {wstr[32], u8 character vote}` `CtosOpcode::VoteCast`.
    VoteCast {
        /// The reported player (`< 32` units).
        name: WireText<GUILD_NAME_UNITS>,
        /// The reason, 0..=5.
        vote: u8,
    },
}

impl GameOrder {
    /// A flag order (`26` / `27`) at `(x, y)`, plane 0.
    #[must_use]
    pub fn flag(hero: Option<u32>, x: f32, y: f32) -> Self {
        let (x_bits, y_bits) = (x.to_bits(), y.to_bits());
        match hero {
            Some(agent) => Self::MoveToPoint {
                agent,
                x_bits,
                y_bits,
                plane: 0,
            },
            None => Self::MoveToPointParty {
                x_bits,
                y_bits,
                plane: 0,
            },
        }
    }

    /// The same travel (`176`, `177`, `178`) with its last `int` replaced,
    /// `None` for any other order: the client's map select sends the stored
    /// request again with another flag (kind 0 → `176`, 1 → `177`, 2 → `178`,
    /// each with `flag`).
    #[must_use]
    pub const fn with_travel_flag(self, flag: u8) -> Option<Self> {
        Some(match self {
            Self::TravelMission {
                mission,
                territory,
                district,
                language,
                ..
            } => Self::TravelMission {
                mission,
                territory,
                district,
                language,
                flag,
            },
            Self::TravelGuildHall { guild, .. } => Self::TravelGuildHall { guild, flag },
            Self::TravelMissionLogin { .. } => Self::TravelMissionLogin { flag },
            _ => return None,
        })
    }
}

/// `52`'s `arr32(4)`.
pub const GUILD_SERVICE_WORDS: usize = 4;
/// `54`/`181`/`191`/`192`'s `wstr[32]`: at most 31 units.
pub const GUILD_NAME_UNITS: usize = 31;
/// `54`'s `wstr[6]`: at most 5 units.
pub const GUILD_TAG_UNITS: usize = 5;
/// `179`/`180`/`184`/`186`/`189`'s `wstr[20]`: at most 19 units.
pub const GUILD_MEMBER_UNITS: usize = 19;
/// `190`'s `wstr[256]`: at most 255 units.
pub const GUILD_MOTD_UNITS: usize = 255;

/// `164`'s `wstr[64]`: at most 63 units.
pub const SELECT_BATTLE_UNITS: usize = 63;
/// `170`'s `wstr[32]`: at most 31 units.
pub const SEARCH_TEXT_UNITS: usize = 31;
/// `176`'s `blob(16)`, a `Guid`.
pub const GUID_LEN: usize = 16;

/// A guild's `Guid` as it goes on the wire (`176`, `182`, `183`). `Debug`
/// redacts it: stored and sent, never logged.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct GuidBytes(pub [u8; GUID_LEN]);

impl core::fmt::Debug for GuidBytes {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("[redacted guid]")
    }
}

/// A typed text in its wire buffer: the units and how many of them go
/// (`54`'s name and tag, `179`–`191`'s names and message; moved from
/// `eden-client`'s `vendor::guild_register`).
/// `Debug` prints the length only (the player's text stays out of logs).
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct WireText<const N: usize> {
    /// The units, zero past `len`.
    pub units: [u16; N],
    /// How many go.
    pub len: u8,
}

impl<const N: usize> WireText<N> {
    /// `units` in the buffer; `None` when they do not fit.
    #[must_use]
    pub fn new(units: &[u16]) -> Option<Self> {
        let len = u8::try_from(units.len()).ok()?;
        let mut out = [0_u16; N];
        out.get_mut(..units.len())?.copy_from_slice(units);
        Some(Self { units: out, len })
    }

    /// The used units.
    #[must_use]
    pub fn used(&self) -> &[u16] {
        self.units.get(..usize::from(self.len)).unwrap_or(&[])
    }
}

impl<const N: usize> core::fmt::Debug for WireText<N> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("WireText")
            .field("len", &self.len)
            .finish_non_exhaustive()
    }
}
/// `16`'s two `arr32(16)`.
pub const ATTRIB_SET_ALL: usize = 16;
/// `69`'s `arr8(256)`.
pub const STORE_PREFS_BYTES: usize = 256;
/// `106`'s `arr32(4)`.
pub const DYE_ITEMS: usize = 4;
/// `134`'s `arr16(4)`.
pub const PVP_ITEM_PARTS: usize = 4;

/// `74`/`76`/`77`'s item arrays (`arr32(16)`; the client caps the count at 16).
pub const TRANSACT_ITEMS: usize = 16;

/// One side of a merchant / trader transaction: gold and up to
/// [`TRANSACT_ITEMS`] items (with quantities on `77`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct TransactSide {
    /// The gold.
    pub gold: u32,
    /// How many of `items` go.
    pub count: u8,
    /// The items.
    pub items: [u32; TRANSACT_ITEMS],
    /// Their quantities (`77` only; one byte each on the wire).
    pub quantities: [u8; TRANSACT_ITEMS],
}

/// The merchant / trader orders, sent
/// as [`ItemOrder::Transact`] by the merchant window (`77`; the others are
/// not sent yet).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransactOrder {
    /// `74 {u8 transaction, give, recv}` (no quantities).
    Transact {
        /// transaction kind.
        transaction: u8,
        /// What the player gives.
        give: TransactSide,
        /// What the player receives.
        recv: TransactSide,
    },
    /// `75 {u8 transaction}`.
    Cancel {
        /// transaction kind.
        transaction: u8,
    },
    /// `76 {u8 transaction, u8 flag, give, recv}`: the quote request.
    Propose {
        /// transaction kind.
        transaction: u8,
        /// The `int` (one byte).
        flag: u8,
        /// Give.
        give: TransactSide,
        /// Receive.
        recv: TransactSide,
    },
    /// `77 {u8 transaction, give + quantities, recv + quantities}`.
    Quantity {
        /// transaction kind.
        transaction: u8,
        /// Give.
        give: TransactSide,
        /// Receive.
        recv: TransactSide,
    },
    /// `78 {u8 transaction, wstr[122]}`: a name for a tournament NPC.
    String {
        /// transaction kind.
        transaction: u8,
        /// The name.
        text: WireText<121>,
    },
}

/// One offered item (moved from `eden-client`'s `inventory::trade`):
/// the client's offer and pending order carry it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TradeItem {
    /// The item.
    pub item: u32,
    /// How many (one byte on the wire).
    pub quantity: u8,
}

/// The player-trade messages (`StoC` 0–9, trade block), moved from `eden-network`'s
/// `game::typed::trade`, which reads them off the wire.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TradeMessage {
    /// `0 Request`: `player` asks to trade.
    Request {
        /// The partner's player number.
        player: u32,
    },
    /// `1 Ack`: 0 accepted, 1 refused, 2 session over, 3 complete.
    Ack {
        /// The code.
        code: u8,
    },
    /// `2 Status`: the partner's item count (0 is the only code).
    Status {
        /// The status code.
        code: u8,
        /// The count.
        value: u32,
    },
    /// `3 FinalizeReview`: the partner submitted; their gold.
    FinalizeReview {
        /// The partner's gold.
        gold: u32,
    },
    /// `4 ItemReview`: one of the partner's items.
    ItemReview {
        /// The item.
        item: u32,
        /// How many.
        quantity: u8,
    },
    /// `5 PartnerAccepted`: the partner took my request.
    PartnerAccepted {
        /// The partner's player number.
        player: u32,
    },
    /// `6 PartnerConfirmed`.
    PartnerConfirmed,
    /// `7 PartnerRevokedConfirm`.
    PartnerRevokedConfirm,
    /// `8 PartnerRevokedSubmit`.
    PartnerRevokedSubmit,
    /// `9 Execute`: the trade went through.
    Execute,
}

#[cfg(test)]
mod travel_flag_tests {
    use super::GameOrder;

    /// A travel keeps its fields and takes the new flag; any other order
    /// is not a travel.
    #[test]
    fn a_travel_is_resent_with_the_new_flag() {
        let sent = GameOrder::TravelMission {
            mission: 0x51,
            territory: 0xfe,
            district: 3,
            language: 4,
            flag: 1,
        };
        assert_eq!(
            sent.with_travel_flag(0),
            Some(GameOrder::TravelMission {
                mission: 0x51,
                territory: 0xfe,
                district: 3,
                language: 4,
                flag: 0,
            })
        );
        assert_eq!(
            GameOrder::TravelMissionLogin { flag: 1 }.with_travel_flag(0),
            Some(GameOrder::TravelMissionLogin { flag: 0 })
        );
        assert_eq!(GameOrder::MoveAll { bag: 1 }.with_travel_flag(0), None);
    }
}
