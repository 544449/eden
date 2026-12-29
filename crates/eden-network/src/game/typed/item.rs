//! The inventory messages (`StoC` 313–354, item block): what the client's item context
//! keeps — the item table, the inventories, their bags and gold. Numbers
//! only; the item's name and code stream are carried as the wire has them.
//!
//! Field order: a new bag is inventory, bag type, bag index, bag id, slots, the
//! bag's item; an item's details are item, file id, type, material, a word,
//! formula + 1, salvageable, **flags, value**, then for the high detail two
//! words, the name, the code count and the codes. The code stream is the row's
//! repeat group (`0x400c`: a count, then one `u32` per code).

use super::wire::{Value, u};
use super::{Reader, TypedError};
use crate::game::opcode::StocOpcode;

/// `233 StatInit`'s stat count (character stat 0..=14).
pub const PLAYER_STATS: usize = 15;

/// `ReportDetailLow`'s fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ItemDetailLow {
    /// The item id (a dense index).
    pub item: u32,
    /// The model/icon file id (stored `& 0x7fff_ffff`).
    pub file_id: u32,
    /// The client's item-type id.
    pub item_type: u8,
    /// The item material.
    pub material: u8,
    /// A word (meaning not known).
    pub field_22: u16,
    /// The formula plus one; 0 = none.
    pub formula: u16,
    /// Material-salvageable (written only with a formula).
    pub salvageable: u8,
    /// `ItemData.flags`.
    pub flags: u32,
    /// The value.
    pub value: u32,
}

/// `ReportDetailAll`'s high half. `Debug` prints the name's length only.
#[derive(Clone, PartialEq, Eq)]
pub struct ItemDetailHigh {
    /// The first word (meaning not known).
    pub field_28: u32,
    /// The second word (meaning not known).
    pub field_2c: u32,
    /// The inline `wchar_t[64]`, raw units (an encoded string; may be empty).
    pub name: Vec<u16>,
    /// The mod code stream.
    pub codes: Vec<u32>,
}

impl core::fmt::Debug for ItemDetailHigh {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("ItemDetailHigh")
            .field("field_28", &self.field_28)
            .field("field_2c", &self.field_2c)
            .field("name", &format_args!("[{} units]", self.name.len()))
            .field("codes", &self.codes)
            .finish()
    }
}

/// `115`'s skill array bound (`arr32(8)`, `0x82b`).
pub const HERO_DATA_SKILLS: usize = 8;

/// `116`'s two five-word arrays.
pub const HERO_MERCENARY_WORDS: usize = 5;

/// `115 HeroDataAdd` / `116 HeroDataAddMercenary`: one hero data row, kept
/// sorted by hero. The meanings of the unnamed words are unknown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeroData {
    /// The hero id.
    pub hero: u16,
    /// The level.
    pub level: u8,
    /// The profession id.
    pub primary: u8,
    /// The secondary.
    pub secondary: u8,
    /// A `u32`.
    pub word_14: u32,
    /// A second `u32`.
    pub word_18: u32,
    /// The skills; `116` has none.
    pub skills: Vec<u32>,
    /// A byte.
    pub byte_1c: u8,
    /// Non-zero sets a bit of the hero row.
    pub flag: u8,
    /// `116` only.
    pub mercenary: Option<HeroMercenary>,
}

/// `116`'s mercenary half.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct HeroMercenary {
    /// The mercenary id; non-zero copies the name.
    pub id: u32,
    /// Five words.
    pub a: [u32; HERO_MERCENARY_WORDS],
    /// Five more words.
    pub b: [u32; HERO_MERCENARY_WORDS],
    /// The `wstr[32]`, of which the client keeps a 20-unit copy — a player's
    /// character name (a mercenary is one of the account's characters):
    /// personal data, redacted in `Debug`.
    pub name: super::PlayerName,
}

/// One inventory message.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ItemMessage {
    /// `StoC 0–9`, the trade session (trade block): carried with the inventory
    /// feed because the trade window offers and receives its items.
    Trade(super::trade::TradeMessage),
    /// The mission HUD's messages (goals, blurbs, clocks, progress, score,
    /// countdowns): carried with this feed as `239` is.
    Mission(super::mission::MissionMessage),
    /// The quest log's messages (`73`–`84`).
    Quest(super::quest::QuestMessage),
    /// The titles (`243`–`246`): the Hero window's Titles page.
    Title(super::title::TitleMessage),
    /// The interaction dialog's (`126`–`130`, `266`–`268`).
    Interact(super::interact::InteractMessage),
    /// `316 Error`: code 3 is the weapon set refusal.
    Error {
        /// The code.
        code: u8,
        /// Its value.
        value: u32,
    },
    /// `112 HardModeIsAllowed`: the party
    /// window's hard mode control exists only while this is non-zero.
    /// Carried with this feed as `316` is.
    HardModeAllowed {
        /// The wire byte (non-zero: allowed).
        allowed: u8,
    },
    /// `327 InventoryEquipSet`: a set's pair.
    EquipSet {
        /// The inventory (the player's).
        inventory: u16,
        /// The set, `0..=3`.
        set: u8,
        /// The lead item (0 none).
        lead: u32,
        /// The off-hand item (0 none).
        off: u32,
    },
    /// `328 InventoryEquipSetActivate`: the active set.
    EquipSetActivate {
        /// The inventory.
        inventory: u16,
        /// The set.
        set: u8,
    },
    /// `309 Assign`: the item is reserved for `owner`
    /// for `seconds` — a client timer ends it.
    Assign {
        /// The item.
        item: u32,
        /// The owner agent (`u16` on the wire).
        owner: u16,
        /// The reservation's length, an `f32`'s bits.
        seconds_bits: u32,
    },
    /// `313 Count`: an item's stack count.
    Count {
        /// The item.
        item: u32,
        /// The new count.
        quantity: u32,
    },
    /// `318 InventoryAdd` / `331 InventoryMove`: `item` is at `slot` of the
    /// bag `bag_id` in `inventory`.
    Place {
        /// Add (318) or move (331).
        moved: bool,
        /// The inventory.
        inventory: u16,
        /// The item.
        item: u32,
        /// The bag id.
        bag_id: u16,
        /// The slot in that bag.
        slot: u8,
    },
    /// `319 InventoryAddBag`.
    AddBag {
        /// The inventory.
        inventory: u16,
        /// The client's bag-type id.
        bag_type: u8,
        /// The wire's bag index (the bag-slot id for types 1 and 4).
        index: u8,
        /// The bag id.
        bag_id: u16,
        /// Its capacity.
        slots: u8,
        /// The item that is the bag (0: none).
        item: u32,
    },
    /// `320`/`321`/`335`/`336`: gold added (`delta > 0`) or removed.
    Gold {
        /// The inventory.
        inventory: u16,
        /// Storage gold (`321`, `336`), not the character's.
        account: bool,
        /// Added (`320`, `321`) or removed (`335`, `336`).
        add: bool,
        /// The amount.
        amount: u32,
    },
    /// `324 InventoryCreate`: kind 0 is the player's inventory.
    Create {
        /// The inventory.
        inventory: u16,
        /// The kind.
        kind: u8,
    },
    /// `325 InventoryDestroy`.
    Destroy {
        /// The inventory.
        inventory: u16,
    },
    /// `329 InventoryGrowBag`.
    GrowBag {
        /// The inventory.
        inventory: u16,
        /// The bag id.
        bag_id: u16,
        /// The new capacity.
        slots: u8,
    },
    /// `333 InventoryRemove`.
    Remove {
        /// The inventory.
        inventory: u16,
        /// The item.
        item: u32,
    },
    /// `334 InventoryRemoveBag`.
    RemoveBag {
        /// The inventory.
        inventory: u16,
        /// The bag id.
        bag_id: u16,
    },
    /// `338 InventorySwap`.
    Swap {
        /// The inventory.
        inventory: u16,
        /// One item.
        a: u32,
        /// The other.
        b: u32,
    },
    /// `350 ReportDetailLow`: low detail (revokes high detail).
    DetailLow(ItemDetailLow),
    /// `351 ReportDetailLowReset`: `350`'s fields; a known item is first
    /// freed (from the item and market tables).
    DetailLowReset(ItemDetailLow),
    /// `353 ReportDetailAll`: low then high detail for one item.
    DetailAll(ItemDetailLow, ItemDetailHigh),
    /// `354 ReportDetailAllReset`: `353`'s fields, after the same free.
    DetailAllReset(ItemDetailLow, ItemDetailHigh),
    /// `352 ReportDetailHigh`:
    /// the high detail add `(item, its three words, name, code count,
    /// codes)` — the high half alone, for an item already known.
    DetailHigh {
        /// The item.
        item: u32,
        /// The high half.
        high: ItemDetailHigh,
    },
    /// `355 SalvageBegin`: the session opened.
    SalvageBegin {
        /// The `u16` (meaning not known; the order's inventory width).
        session: u16,
        /// The `u32` (the salvaged item, by GWToolbox's
        /// `SalvageSessionInfo::item_id` check).
        item: u32,
        /// The array (up to 3 words; meaning not known).
        options: Vec<u32>,
    },
    /// `114 HeroActivate` (character block, carried with the inventory feed: it
    /// names the hero's inventory).
    HeroActivate {
        /// The hero id.
        hero: u16,
        /// The hero's agent.
        agent: u32,
        /// The hero's inventory (an inventory key).
        inventory: u32,
        /// The hero's behaviour mode.
        mode: u32,
    },
    /// `117 HeroDeactivate`: the hero's agent left.
    HeroDeactivate {
        /// The agent.
        agent: u32,
    },
    /// `98 CommandAiMode` `(agent, AI mode)`: the server's echo of `CtoS 21`.
    HeroAiMode {
        /// The hero's agent.
        agent: u32,
        /// The behaviour mode.
        mode: u32,
    },
    /// `99 CommandAiPriorityTarget` `(agent, target)`: the hero's target; an
    /// unknown agent is ignored. The echo of `CtoS 22`.
    HeroPriorityTarget {
        /// The hero's agent.
        agent: u32,
        /// The target (0: none).
        target: u32,
    },
    /// `115` / `116` (character block, carried with the inventory feed as `114`
    /// is): a hero's data row.
    HeroData(HeroData),
    /// `118 HeroDisable` / `119 HeroEnable` `(hero)`: the hero manager's
    /// disabled flag.
    HeroEnabled {
        /// The hero id.
        hero: u16,
        /// `119`.
        enabled: bool,
    },
    /// `131 InteractUi` (character block, carried with the inventory feed because
    /// its kind 0 opens the storage window): kind 0 carries `{agent, flags & 1,
    /// flags & 2}`; kinds 1–5 are other features.
    InteractUi {
        /// The agent (0 for the storage chest).
        agent: u32,
        /// The feature.
        kind: u8,
        /// Its flags.
        flags: u32,
    },
    /// `239 StatVisUpdate` (character block, carried with the inventory feed for
    /// the Inventory dialog's visibility buttons): `bits = bits & !mask |
    /// value`.
    StatVis {
        /// The new bits.
        value: u32,
        /// Which bits change.
        mask: u32,
    },
    /// `159`/`160`/`162`/`163` (character block, carried with this feed for the
    /// party bars' health): one agent value, `value` the dword or the
    /// float's bits.
    AgentNotify {
        /// The character notify kind.
        id: u32,
        /// The agent.
        agent: u32,
        /// The source agent (0 on `159`/`162`).
        src: u32,
        /// The value: a dword, or an `f32`'s bits when `float`.
        value: u32,
        /// `162`/`163`.
        float: bool,
    },
    /// `240`/`241`: an agent's status word (`init` on `240`).
    AgentStatus {
        /// The agent.
        agent: u32,
        /// The word.
        status: u32,
        /// `240 StatusInit`.
        init: bool,
    },
    /// `233 StatInit` (character block, carried with this feed for the XP bar): the
    /// player's 15 character stat values, absolute.
    PlayerStatInit {
        /// Stats 0..=14 (0 experience, 9 level).
        values: [u32; PLAYER_STATS],
    },
    /// `238 StatUpdate`: `pending[stat] += delta` (a **delta**).
    PlayerStatUpdate {
        /// The character stat; at most 14.
        stat: u32,
        /// The change, `i32`.
        delta: i32,
    },
    /// `322 InventoryClean`:
    /// the inventory freed — as `325`, but a missing inventory is not an error.
    Clean {
        /// The inventory.
        inventory: u16,
    },
    /// `323 InventoryCompact`: a bag's items packed to its front in order.
    Compact {
        /// The inventory.
        inventory: u16,
        /// The bag id.
        bag_id: u16,
    },
    /// `326 InventoryEquipBag`: the item leaves its place, a bag already
    /// holding the id is freed, then the item is equipped as a bag in `slot`.
    EquipBag {
        /// The inventory.
        inventory: u16,
        /// The bag-slot id.
        slot: u8,
        /// The bag id.
        bag_id: u16,
        /// Its capacity.
        slots: u8,
        /// The item that becomes the bag.
        item: u32,
    },
    /// `332 InventoryMoveBag` `(slot1,
    /// slot2)`: both below 5; swaps the two slots' bags. Assumed: the wire's
    /// first byte is `slot1`.
    MoveBag {
        /// The inventory.
        inventory: u16,
        /// `slot1`, holding a bag.
        from: u8,
        /// `slot2`.
        to: u8,
    },
    /// `339 InventoryUnequipBag`:
    /// the bag is unequipped, then its item goes to a slot of another bag.
    UnequipBag {
        /// The inventory.
        inventory: u16,
        /// The bag's item.
        item: u32,
        /// The bag it lands in.
        bag_id: u16,
        /// The slot there.
        slot: u8,
    },
    /// `345 Pickup`: the ground item is removed on pickup
    /// and its assignment destroyed — the ground item's reservation
    /// (`309`) ends.
    Pickup {
        /// The item.
        item: u32,
        /// The agent that picked it up (`u16` on the wire).
        agent: u16,
    },
    /// `356 SalvageCancel`.
    SalvageCancel,
    /// `357 SalvageEnd`.
    SalvageEnd,
    /// `358 SalvageMaterial`.
    SalvageMaterial,
    /// `359 SalvageRemove`, decoded as
    /// [`super::misc::MiscMessage::SalvageRemove`] and carried here by the
    /// link: the game view answers with `CtoS 121`.
    SalvageRemove {
        /// The upgrade-slot id.
        slot: u8,
    },
    /// `361 UpgradeAdd`, decoded as [`super::misc::MiscMessage::UpgradeAdd`]
    /// and carried here by the link: the game view opens the upgrade window.
    UpgradeAdd {
        /// `a` (meaning not known).
        a: u8,
        /// `b` (meaning not known).
        b: u32,
    },
    /// `362 UpgradeBegin`, as [`super::misc::MiscMessage::UpgradeBegin`]: the
    /// game view keeps `b` and sends `CtoS 127`.
    UpgradeBegin {
        /// `a` (meaning not known).
        a: u16,
        /// The item the window shows.
        b: u32,
        /// The words (the game view does not read them).
        words: Vec<u32>,
    },
    /// `363 UpgradeCancel`, as [`super::misc::MiscMessage::UpgradeCancel`]:
    /// the window goes.
    UpgradeCancel,
    /// `348 PvpEquipSpec`, decoded as [`super::misc::MiscMessage::PvpEquipSpec`]
    /// and carried here by the link for the template dialogs.
    PvpEquipSpec {
        /// The inventory.
        inventory: u16,
        /// The equipment, one entry per item.
        entries: Vec<super::misc::PvpSpecEntry>,
    },
    /// `349 PvpItemReady {new, old}`, as [`super::misc::MiscMessage::PvpItemReady`]:
    /// a different non-zero `old` is removed from its inventory and freed.
    PvpItemReady {
        /// The new item.
        item: u32,
        /// The item it replaces.
        old: u32,
    },
    /// `346 Profession`, decoded as
    /// [`super::misc::MiscMessage::ItemProfession`] and carried here by the
    /// link for the item store.
    Profession {
        /// The item.
        item: u32,
        /// The profession id.
        profession: u8,
    },
    /// `53 AttackInterval(agent, interval, modifier)`, decoded as
    /// [`super::misc::CharacterMisc::AttackInterval`] and carried here by the
    /// link for the agent view's attacks (the character's attack interval).
    AttackInterval {
        /// The agent.
        agent: u32,
        /// The interval's and the modifier's float bits.
        bits: [u32; 2],
    },
    /// `56`–`59`, decoded as [`super::misc::CharacterMisc`]'s
    /// `AttribPoints` / `Attribs` / `AttribUpdate` and carried here by the
    /// link for the Skills and Attributes window (the attribute manager).
    Attrib(super::misc::CharacterMisc),
    /// `164 NotifyLaunchPoint`, decoded as
    /// [`super::notify::NotifyMessage::LaunchPoint`] and carried here by the
    /// link for the agent view's projectiles.
    LaunchPoint {
        /// The launcher.
        agent: u32,
        /// The target point's `x`, `y` and the flight time's float bits.
        bits: [u32; 3],
        /// The target point's plane.
        plane: u16,
        /// The effect that flies.
        effect: u32,
        /// A word.
        word: u32,
        /// A byte on the wire.
        flag: u8,
    },
    /// `161 NotifyEffectPoint`, decoded as
    /// [`super::notify::NotifyMessage::EffectPoint`] and carried here by the
    /// link for the agent view's world effects.
    EffectPoint {
        /// The point's `x`, `y` float bits.
        bits: [u32; 2],
        /// The point's plane.
        plane: u16,
        /// The agent.
        agent: u32,
        /// The effect.
        effect: u16,
        /// The ghost's duration, whole seconds (`0`: its sequence).
        byte_18: u8,
        /// A byte.
        byte_1c: u8,
    },
    /// `167 NotifyProjectileLand`, decoded as
    /// [`super::notify::NotifyMessage::ProjectileLand`] and carried here by
    /// the link for the agent view's hits.
    ProjectileLand {
        /// The agent.
        agent: u32,
        /// A word.
        word: u32,
        /// The damage type.
        damage: u32,
    },
    /// `413 ObserveGameListEntry`, decoded as
    /// [`super::misc::MiscMessage::ObserveGameEntry`] and carried here by the
    /// link for the observer window.
    ObserveGameEntry(super::misc::ObserveGameEntry),
    /// `414 ObserveGameListFinalize`, as
    /// [`super::misc::MiscMessage::ObserveGameListFinalize`]: the list is
    /// whole.
    ObserveGameListFinalize,
    /// `428` / `429` / `430`, the team-party table:
    /// one of [`super::misc::MiscMessage::TeamPartyAccount`], `TeamPartyBase`
    /// or `TeamPartyGuild`, carried here by the link for the observed parties'
    /// HUD.
    TeamParty(super::misc::MiscMessage),
    /// `15 Feature` / `28 UnlockedSkill`, the account's feature rows and
    /// skill unlocks: [`super::misc::MiscMessage::AccountFeature`] or
    /// `SkillUnlocked`, carried here by the link for the Priest of
    /// Balthazar's skill page.
    Account(super::misc::MiscMessage),
    /// `367`–`372`, `376`, `377`, the auto-tournament
    /// catalog and a viewed tournament's parties
    /// ([`super::misc::MiscMessage::AutoTournCatalogBatch`],
    /// `AutoTournEntry`, `AutoTournEntryRemove`, `AutoTournEntryReset`,
    /// `AutoTournParty`, `AutoTournPartyFinalize`), carried here by the link
    /// for the Tournament Information window.
    AutoTourn(super::misc::MiscMessage),
    /// `476`–`482`, the district's party
    /// search table: [`super::misc::MiscMessage::SearchParty`],
    /// `SearchPartyRemove`, `SearchPartyCount`, `SearchPartyMode`,
    /// `SearchPartyClient` or `SearchInvitation`, carried
    /// here by the link for the Party Search windows.
    PartySearch(super::misc::MiscMessage),
    /// `158 NotifyDialogue`, as
    /// [`super::notify::NotifyMessage::Dialogue`], carried here by the link
    /// for the Objective Timer (GWToolbox's `DisplayDialogue` event).
    Dialogue {
        /// The speaker.
        agent: u32,
        /// The `wstr[32]`.
        name: super::EncodedText,
        /// The byte.
        flag: u8,
        /// The `wstr[122]`, the line.
        line: super::EncodedText,
    },
    /// `165 NotifyMonolog`, as
    /// [`super::notify::NotifyMessage::Monolog`], carried here by the link
    /// for GWToolbox's "Show NPC speech bubbles in emote channel".
    Monolog {
        /// The agent.
        agent: u32,
        /// The coded text.
        text: super::EncodedText,
    },
    /// `431 TextData`, as
    /// [`super::misc::MiscMessage::MissionTextData`], carried here by the
    /// link for the Objective Timer (GWToolbox's `DoACompleteZone` event);
    /// `378` and `379`, the Game view's banner and text line; and `78`, the
    /// reward screen of a challenge mission.
    MissionText(super::misc::MiscMessage),
    /// `435`–`442`, the battle list and the registration, `483` and `484`,
    /// the answers to a pick ([`super::misc::MiscMessage::BattleListEntry`],
    /// `BattleListClear`, `BattleListFinalize`, `BattleListRemove`,
    /// `BattleRegisterError`, `BattleRegistered`, `BattleUnregistered`,
    /// `SelectError`, `SelectMessage`), carried here by the link for the
    /// guild battle guide.
    PartyBattle(super::misc::MiscMessage),
    /// `23 UnlockedHero`, as [`super::misc::MiscMessage::
    /// HeroUnlocked`], carried here by the link for the unlock blurb.
    Unlock(super::misc::MiscMessage),
    /// `310 BookEnterMission`, `311 BookOpen` and `312 BookPage`, as
    /// [`super::misc::MiscMessage`]'s, carried here by the link for the book
    /// window (the open book is an item).
    Book(super::misc::MiscMessage),
    /// `33 Destroy`, as [`super::GameMessage::AgentDestroy`], carried here by
    /// the link so the health record takes it in wire order with the notifies.
    AgentDestroyed {
        /// The agent.
        agent: u32,
    },
    /// `62 BlankAgent`, as
    /// [`super::GameMessage::AgentBlank`], carried here by the link so the
    /// party's team agents take it in wire order with `170`.
    BlankAgent {
        /// The agent.
        agent: u32,
    },
    /// `90 ClassPlayerBlank`, as
    /// [`super::GameMessage::PlayerBlank`], carried here by the link for the
    /// same reason (the client blanks the player's agent).
    ClassPlayerBlank {
        /// The player slot.
        player: u32,
    },
    /// `234`–`237 Stat*PointsAvailMax`, as
    /// [`super::misc::MiscMessage::FactionMax`]: carried here by the link for
    /// the Hero window's Factions page (its faction bars' maxima).
    FactionMax {
        /// Which faction.
        faction: super::misc::FactionPoints,
        /// The cap.
        max: u32,
    },
    /// `380 ChapterMask` (the first two values are `PvM`'s and `PvP`'s),
    /// carried by the link for the `PvP` equipment window.
    ChapterMask([u8; 4]),
    /// `25 UnlockedItem` / `26 UnlockedItemInit`, as
    /// [`super::misc::MiscMessage::ItemUnlocked`]: the account's unlock
    /// `item`, for the same window.
    ItemUnlocked {
        /// The unlock index.
        item: u16,
        /// `25`'s flag; `None` for `26`.
        flag: Option<u8>,
        /// Its words.
        words: Vec<u32>,
    },
    /// `17 LockedItem`, as [`super::misc::MiscMessage::ItemLocked`].
    ItemLocked {
        /// The unlock index.
        item: u16,
    },
    /// `27 UnlockedItemInitFinalize`: the staged `26` set is committed.
    ItemUnlockInitFinalize,
    /// `314 Customize`, as
    /// [`super::misc::MiscMessage::ItemCustomize`]: the item's custom name,
    /// for the merchant filters.
    ItemCustomize {
        /// The item.
        item: u32,
        /// The name (sealed: a character name).
        name: super::EncodedText,
    },
    /// An NPC service message (`132`–`134`, `195`–`206`, `247`, `249`), as
    /// [`super::misc::MiscMessage::Character`]: carried here by the link for
    /// the merchant window, which offers and
    /// receives inventory items.
    Service(super::misc::CharacterMisc),
    /// `14 SendText`, as
    /// [`super::GameMessage::SystemText`]: the game server's system text,
    /// carried by the link for the chat (the same event as `AtoC 13`).
    SystemText(super::SystemText),
    /// `472 RedirectOffer`, as
    /// [`super::misc::MiscMessage::RedirectOffer`]: carried by the link for
    /// GWToolbox's return on defeat (its `kPartyDefeated`).
    RedirectOffer,
    /// `471 RedirectList`, as [`super::misc::MiscMessage::RedirectList`]:
    /// carried by the link for the Select Mission dialog.
    RedirectList {
        /// The missions offered.
        missions: Vec<u16>,
        /// The options, `{value, name text, description text}` each.
        options: Vec<[u32; 3]>,
    },
}

impl ItemMessage {
    /// The message `named` is, if it is one of these.
    #[allow(clippy::too_many_lines, reason = "one arm per opcode")]
    pub(super) fn read(
        named: StocOpcode,
        r: &mut Reader<'_, '_>,
    ) -> Result<Option<Self>, TypedError> {
        use StocOpcode as S;
        if let Some(trade) = super::trade::read(named, r)? {
            return Ok(Some(Self::Trade(trade)));
        }
        if let Some(mission) = super::mission::MissionMessage::read(named, r)? {
            return Ok(Some(Self::Mission(mission)));
        }
        if let Some(quest) = super::quest::QuestMessage::read(named, r)? {
            return Ok(Some(Self::Quest(quest)));
        }
        if let Some(title) = super::title::TitleMessage::read(named, r)? {
            return Ok(Some(Self::Title(title)));
        }
        if let Some(interact) = super::interact::InteractMessage::read(named, r)? {
            return Ok(Some(Self::Interact(interact)));
        }
        let gold = |r: &mut Reader<'_, '_>, account, add| {
            Ok::<_, TypedError>(Self::Gold {
                inventory: r.u16()?,
                account,
                add,
                amount: r.u32()?,
            })
        };
        let place = |r: &mut Reader<'_, '_>, moved| {
            Ok::<_, TypedError>(Self::Place {
                moved,
                inventory: r.u16()?,
                item: r.u32()?,
                bag_id: r.u16()?,
                slot: r.u8()?,
            })
        };
        Ok(Some(match named {
            S::Assign => Self::Assign {
                item: r.u32()?,
                owner: r.u16()?,
                seconds_bits: r.u32()?,
            },
            S::Count => Self::Count {
                item: r.u32()?,
                quantity: r.u32()?,
            },
            S::InventoryAdd => place(r, false)?,
            S::InventoryMove => place(r, true)?,
            S::InventoryAddBag => Self::AddBag {
                inventory: r.u16()?,
                bag_type: r.u8()?,
                index: r.u8()?,
                bag_id: r.u16()?,
                slots: r.u8()?,
                item: r.u32()?,
            },
            S::InventoryAddGold => gold(r, false, true)?,
            S::InventoryAddGoldAccount => gold(r, true, true)?,
            S::InventoryRemoveGold => gold(r, false, false)?,
            S::InventoryRemoveGoldAccount => gold(r, true, false)?,
            S::InventoryCreate => Self::Create {
                inventory: r.u16()?,
                kind: r.u8()?,
            },
            S::InventoryDestroy => Self::Destroy {
                inventory: r.u16()?,
            },
            S::InventoryGrowBag => Self::GrowBag {
                inventory: r.u16()?,
                bag_id: r.u16()?,
                slots: r.u8()?,
            },
            S::InventoryRemove => Self::Remove {
                inventory: r.u16()?,
                item: r.u32()?,
            },
            S::InventoryRemoveBag => Self::RemoveBag {
                inventory: r.u16()?,
                bag_id: r.u16()?,
            },
            S::InventorySwap => Self::Swap {
                inventory: r.u16()?,
                a: r.u32()?,
                b: r.u32()?,
            },
            S::ReportDetailLow => Self::DetailLow(low(r)?),
            S::ReportDetailLowReset => Self::DetailLowReset(low(r)?),
            S::ReportDetailAll => {
                let lo = low(r)?;
                Self::DetailAll(lo, high(r)?)
            }
            S::ReportDetailAllReset => {
                let lo = low(r)?;
                Self::DetailAllReset(lo, high(r)?)
            }
            S::ReportDetailHigh => {
                let item = r.u32()?;
                Self::DetailHigh {
                    item,
                    high: high(r)?,
                }
            }
            S::SalvageBegin => {
                let session = r.u16()?;
                let item = r.u32()?;
                let (count, words) = r.dwords::<SALVAGE_OPTIONS>()?;
                Self::SalvageBegin {
                    session,
                    item,
                    options: words.iter().take(usize::from(count)).copied().collect(),
                }
            }
            S::HeroActivate => Self::HeroActivate {
                hero: r.u16()?,
                agent: r.u32()?,
                inventory: r.u32()?,
                mode: r.u32()?,
            },
            S::HeroDeactivate => Self::HeroDeactivate { agent: r.u32()? },
            S::HeroDataAdd => {
                let (hero, level, primary, secondary) = (r.u16()?, r.u8()?, r.u8()?, r.u8()?);
                let (word_14, word_18) = (r.u32()?, r.u32()?);
                let (count, words) = r.dwords::<HERO_DATA_SKILLS>()?;
                Self::HeroData(HeroData {
                    hero,
                    level,
                    primary,
                    secondary,
                    word_14,
                    word_18,
                    skills: words.iter().take(usize::from(count)).copied().collect(),
                    byte_1c: r.u8()?,
                    flag: r.u8()?,
                    mercenary: None,
                })
            }
            S::HeroDataAddMercenary => {
                let (hero, level, primary, secondary) = (r.u16()?, r.u8()?, r.u8()?, r.u8()?);
                let (word_14, word_18) = (r.u32()?, r.u32()?);
                let (byte_1c, flag, id) = (r.u8()?, r.u8()?, r.u32()?);
                let mut a = [0; HERO_MERCENARY_WORDS];
                for w in &mut a {
                    *w = r.u32()?;
                }
                let mut b = [0; HERO_MERCENARY_WORDS];
                for w in &mut b {
                    *w = r.u32()?;
                }
                let name = super::PlayerName(r.units()?);
                Self::HeroData(HeroData {
                    hero,
                    level,
                    primary,
                    secondary,
                    word_14,
                    word_18,
                    skills: Vec::new(),
                    byte_1c,
                    flag,
                    mercenary: Some(HeroMercenary { id, a, b, name }),
                })
            }
            S::CommandAiMode => Self::HeroAiMode {
                agent: r.u32()?,
                mode: r.u32()?,
            },
            S::CommandAiPriorityTarget => Self::HeroPriorityTarget {
                agent: r.u32()?,
                target: r.u32()?,
            },
            S::HeroDisable | S::HeroEnable => Self::HeroEnabled {
                hero: r.u16()?,
                enabled: named == S::HeroEnable,
            },
            S::InteractUi => Self::InteractUi {
                agent: r.u32()?,
                kind: r.u8()?,
                flags: r.u32()?,
            },
            S::StatVisUpdate => Self::StatVis {
                value: r.u32()?,
                mask: r.u32()?,
            },
            S::NotifyDword | S::NotifyFloat => Self::AgentNotify {
                id: r.u32()?,
                agent: r.u32()?,
                src: 0,
                value: r.u32()?,
                float: named == S::NotifyFloat,
            },
            S::NotifyDwordSrc | S::NotifyFloatSrc => Self::AgentNotify {
                id: r.u32()?,
                agent: r.u32()?,
                src: r.u32()?,
                value: r.u32()?,
                float: named == S::NotifyFloatSrc,
            },
            S::StatusInit | S::StatusUpdate => Self::AgentStatus {
                agent: r.u32()?,
                status: r.u32()?,
                init: named == S::StatusInit,
            },
            S::Error => Self::Error {
                code: r.u8()?,
                value: r.u32()?,
            },
            S::HardModeIsAllowed => Self::HardModeAllowed { allowed: r.u8()? },
            S::InventoryEquipSet => Self::EquipSet {
                inventory: r.u16()?,
                set: r.u8()?,
                lead: r.u32()?,
                off: r.u32()?,
            },
            S::InventoryEquipSetActivate => Self::EquipSetActivate {
                inventory: r.u16()?,
                set: r.u8()?,
            },
            S::StatInit => {
                let mut values = [0; PLAYER_STATS];
                for v in &mut values {
                    *v = r.u32()?;
                }
                Self::PlayerStatInit { values }
            }
            S::StatUpdate => Self::PlayerStatUpdate {
                stat: r.u32()?,
                delta: r.u32()?.cast_signed(),
            },
            S::SalvageCancel => Self::SalvageCancel,
            S::SalvageEnd => Self::SalvageEnd,
            S::SalvageMaterial => Self::SalvageMaterial,
            S::Pickup => Self::Pickup {
                item: r.u32()?,
                agent: r.u16()?,
            },
            S::InventoryClean => Self::Clean {
                inventory: r.u16()?,
            },
            S::InventoryCompact => Self::Compact {
                inventory: r.u16()?,
                bag_id: r.u16()?,
            },
            S::InventoryEquipBag => Self::EquipBag {
                inventory: r.u16()?,
                slot: r.u8()?,
                bag_id: r.u16()?,
                slots: r.u8()?,
                item: r.u32()?,
            },
            S::InventoryMoveBag => Self::MoveBag {
                inventory: r.u16()?,
                from: r.u8()?,
                to: r.u8()?,
            },
            S::InventoryUnequipBag => Self::UnequipBag {
                inventory: r.u16()?,
                item: r.u32()?,
                bag_id: r.u16()?,
                slot: r.u8()?,
            },
            _ => return Ok(None),
        }))
    }

    /// The opcode and the values in descriptor order, for
    /// [`super::GameMessage::to_wire`]. A code stream past 255 codes is cut
    /// at the repeat count's width.
    #[allow(clippy::too_many_lines, reason = "one arm per opcode")]
    pub(super) fn values(&self) -> (StocOpcode, Vec<Value>) {
        use StocOpcode as S;
        match self {
            Self::Trade(trade) => super::trade::values(trade),
            Self::Mission(mission) => mission.values(),
            Self::Quest(quest) => quest.values(),
            Self::Title(title) => title.values(),
            Self::Interact(interact) => interact.values(),
            Self::Error { code, value } => (S::Error, vec![u(*code), u(*value)]),
            Self::HardModeAllowed { allowed } => (S::HardModeIsAllowed, vec![u(*allowed)]),
            Self::EquipSet {
                inventory,
                set,
                lead,
                off,
            } => (
                S::InventoryEquipSet,
                vec![u(*inventory), u(*set), u(*lead), u(*off)],
            ),
            Self::EquipSetActivate { inventory, set } => {
                (S::InventoryEquipSetActivate, vec![u(*inventory), u(*set)])
            }
            Self::Assign {
                item,
                owner,
                seconds_bits,
            } => (S::Assign, vec![u(*item), u(*owner), u(*seconds_bits)]),
            Self::Count { item, quantity } => (S::Count, vec![u(*item), u(*quantity)]),
            Self::Place {
                moved,
                inventory,
                item,
                bag_id,
                slot,
            } => (
                if *moved {
                    S::InventoryMove
                } else {
                    S::InventoryAdd
                },
                vec![u(*inventory), u(*item), u(*bag_id), u(*slot)],
            ),
            Self::AddBag {
                inventory,
                bag_type,
                index,
                bag_id,
                slots,
                item,
            } => (
                S::InventoryAddBag,
                vec![
                    u(*inventory),
                    u(*bag_type),
                    u(*index),
                    u(*bag_id),
                    u(*slots),
                    u(*item),
                ],
            ),
            Self::Gold {
                inventory,
                account,
                add,
                amount,
            } => (
                match (account, add) {
                    (false, true) => S::InventoryAddGold,
                    (true, true) => S::InventoryAddGoldAccount,
                    (false, false) => S::InventoryRemoveGold,
                    (true, false) => S::InventoryRemoveGoldAccount,
                },
                vec![u(*inventory), u(*amount)],
            ),
            Self::Create { inventory, kind } => (S::InventoryCreate, vec![u(*inventory), u(*kind)]),
            Self::Destroy { inventory } => (S::InventoryDestroy, vec![u(*inventory)]),
            Self::GrowBag {
                inventory,
                bag_id,
                slots,
            } => (
                S::InventoryGrowBag,
                vec![u(*inventory), u(*bag_id), u(*slots)],
            ),
            Self::Remove { inventory, item } => (S::InventoryRemove, vec![u(*inventory), u(*item)]),
            Self::RemoveBag { inventory, bag_id } => {
                (S::InventoryRemoveBag, vec![u(*inventory), u(*bag_id)])
            }
            Self::Swap { inventory, a, b } => (S::InventorySwap, vec![u(*inventory), u(*a), u(*b)]),
            Self::DetailLow(lo) => (S::ReportDetailLow, low_values(lo)),
            Self::DetailLowReset(lo) => (S::ReportDetailLowReset, low_values(lo)),
            Self::DetailAll(lo, hi) => (S::ReportDetailAll, all_values(lo, hi)),
            Self::DetailAllReset(lo, hi) => (S::ReportDetailAllReset, all_values(lo, hi)),
            Self::DetailHigh { item, high: hi } => {
                let codes = hi.codes.get(..usize::from(u8::MAX)).unwrap_or(&hi.codes);
                let mut v = vec![
                    u(*item),
                    u(hi.field_28),
                    u(hi.field_2c),
                    super::wire::text(&hi.name),
                    Value::Repeat(u8::try_from(codes.len()).unwrap_or(u8::MAX)),
                ];
                v.extend(codes.iter().map(|&c| u(c)));
                (S::ReportDetailHigh, v)
            }
            Self::SalvageBegin {
                session,
                item,
                options,
            } => {
                let words = options.get(..SALVAGE_OPTIONS).unwrap_or(options);
                (
                    S::SalvageBegin,
                    vec![
                        u(*session),
                        u(*item),
                        Value::Array(words.iter().flat_map(|w| w.to_le_bytes()).collect()),
                    ],
                )
            }
            Self::HeroActivate {
                hero,
                agent,
                inventory,
                mode,
            } => (
                S::HeroActivate,
                vec![u(*hero), u(*agent), u(*inventory), u(*mode)],
            ),
            Self::HeroDeactivate { agent } => (S::HeroDeactivate, vec![u(*agent)]),
            Self::HeroData(d) => {
                let mut v = vec![
                    u(d.hero),
                    u(d.level),
                    u(d.primary),
                    u(d.secondary),
                    u(d.word_14),
                    u(d.word_18),
                ];
                match &d.mercenary {
                    None => {
                        let skills = d.skills.get(..HERO_DATA_SKILLS).unwrap_or(&d.skills);
                        v.push(Value::Array(
                            skills.iter().flat_map(|w| w.to_le_bytes()).collect(),
                        ));
                        v.extend([u(d.byte_1c), u(d.flag)]);
                        (S::HeroDataAdd, v)
                    }
                    Some(m) => {
                        v.extend([u(d.byte_1c), u(d.flag), u(m.id)]);
                        v.extend(m.a.iter().chain(&m.b).map(|&w| u(w)));
                        v.push(super::wire::text(&m.name.0));
                        (S::HeroDataAddMercenary, v)
                    }
                }
            }
            Self::HeroAiMode { agent, mode } => (S::CommandAiMode, vec![u(*agent), u(*mode)]),
            Self::HeroPriorityTarget { agent, target } => {
                (S::CommandAiPriorityTarget, vec![u(*agent), u(*target)])
            }
            Self::HeroEnabled { hero, enabled } => (
                if *enabled {
                    S::HeroEnable
                } else {
                    S::HeroDisable
                },
                vec![u(*hero)],
            ),
            Self::InteractUi { agent, kind, flags } => {
                (S::InteractUi, vec![u(*agent), u(*kind), u(*flags)])
            }
            Self::StatVis { value, mask } => (S::StatVisUpdate, vec![u(*value), u(*mask)]),
            Self::AgentNotify {
                id,
                agent,
                src,
                value,
                float,
            } => match (*float, *src) {
                (false, 0) => (S::NotifyDword, vec![u(*id), u(*agent), u(*value)]),
                (true, 0) => (S::NotifyFloat, vec![u(*id), u(*agent), u(*value)]),
                (false, _) => (
                    S::NotifyDwordSrc,
                    vec![u(*id), u(*agent), u(*src), u(*value)],
                ),
                (true, _) => (
                    S::NotifyFloatSrc,
                    vec![u(*id), u(*agent), u(*src), u(*value)],
                ),
            },
            Self::AgentStatus {
                agent,
                status,
                init,
            } => (
                if *init {
                    S::StatusInit
                } else {
                    S::StatusUpdate
                },
                vec![u(*agent), u(*status)],
            ),
            Self::PlayerStatInit { values } => {
                (S::StatInit, values.iter().map(|v| u(*v)).collect())
            }
            Self::PlayerStatUpdate { stat, delta } => {
                (S::StatUpdate, vec![u(*stat), u(delta.cast_unsigned())])
            }
            Self::SalvageCancel => (S::SalvageCancel, vec![]),
            Self::SalvageEnd => (S::SalvageEnd, vec![]),
            Self::SalvageMaterial => (S::SalvageMaterial, vec![]),
            Self::Pickup { item, agent } => (S::Pickup, vec![u(*item), u(*agent)]),
            Self::Clean { inventory } => (S::InventoryClean, vec![u(*inventory)]),
            Self::Compact { inventory, bag_id } => {
                (S::InventoryCompact, vec![u(*inventory), u(*bag_id)])
            }
            Self::EquipBag {
                inventory,
                slot,
                bag_id,
                slots,
                item,
            } => (
                S::InventoryEquipBag,
                vec![u(*inventory), u(*slot), u(*bag_id), u(*slots), u(*item)],
            ),
            Self::MoveBag {
                inventory,
                from,
                to,
            } => (S::InventoryMoveBag, vec![u(*inventory), u(*from), u(*to)]),
            Self::UnequipBag {
                inventory,
                item,
                bag_id,
                slot,
            } => (
                S::InventoryUnequipBag,
                vec![u(*inventory), u(*item), u(*bag_id), u(*slot)],
            ),
            // The misc decoder's own shapes.
            Self::PvpEquipSpec { inventory, entries } => super::misc::MiscMessage::PvpEquipSpec {
                inventory: *inventory,
                entries: entries.clone(),
            }
            .values(),
            Self::PvpItemReady { item, old } => (S::PvpItemReady, vec![u(*item), u(*old)]),
            Self::Profession { item, profession } => super::misc::MiscMessage::ItemProfession {
                item: *item,
                profession: *profession,
            }
            .values(),
            Self::AttackInterval { agent, bits } => {
                super::misc::MiscMessage::Character(super::misc::CharacterMisc::AttackInterval {
                    agent: *agent,
                    bits: *bits,
                })
                .values()
            }
            Self::Attrib(attrib) => super::misc::MiscMessage::Character(attrib.clone()).values(),
            Self::LaunchPoint {
                agent,
                bits: [x, y, flight],
                plane,
                effect,
                word,
                flag,
            } => super::notify::NotifyMessage::LaunchPoint {
                agent: *agent,
                at: super::notify::MapPoint {
                    point: super::Coord {
                        x: f32::from_bits(*x),
                        y: f32::from_bits(*y),
                    },
                    plane: *plane,
                },
                flight: f32::from_bits(*flight),
                effect: *effect,
                word: *word,
                flag: *flag,
            }
            .values(),
            Self::EffectPoint {
                bits: [x, y],
                plane,
                agent,
                effect,
                byte_18,
                byte_1c,
            } => super::notify::NotifyMessage::EffectPoint {
                at: super::notify::MapPoint {
                    point: super::Coord {
                        x: f32::from_bits(*x),
                        y: f32::from_bits(*y),
                    },
                    plane: *plane,
                },
                agent: *agent,
                effect: *effect,
                byte_18: *byte_18,
                byte_1c: *byte_1c,
            }
            .values(),
            Self::ProjectileLand {
                agent,
                word,
                damage,
            } => super::notify::NotifyMessage::ProjectileLand {
                agent: *agent,
                word: *word,
                damage: *damage,
            }
            .values(),
            Self::SalvageRemove { slot } => (S::SalvageRemove, vec![u(*slot)]),
            Self::UpgradeAdd { a, b } => {
                super::misc::MiscMessage::UpgradeAdd { a: *a, b: *b }.values()
            }
            Self::UpgradeBegin { a, b, words } => super::misc::MiscMessage::UpgradeBegin {
                a: *a,
                b: *b,
                words: words.clone(),
            }
            .values(),
            Self::UpgradeCancel => super::misc::MiscMessage::UpgradeCancel.values(),
            Self::ObserveGameEntry(e) => {
                super::misc::MiscMessage::ObserveGameEntry(e.clone()).values()
            }
            Self::ObserveGameListFinalize => (S::ObserveGameListFinalize, vec![]),
            Self::TeamParty(m)
            | Self::Account(m)
            | Self::AutoTourn(m)
            | Self::PartySearch(m)
            | Self::MissionText(m)
            | Self::PartyBattle(m)
            | Self::Unlock(m)
            | Self::Book(m) => m.values(),
            Self::Dialogue {
                agent,
                name,
                flag,
                line,
            } => super::notify::NotifyMessage::Dialogue {
                agent: *agent,
                name: name.clone(),
                flag: *flag,
                line: line.clone(),
            }
            .values(),
            Self::Monolog { agent, text } => super::notify::NotifyMessage::Monolog {
                agent: *agent,
                text: text.clone(),
            }
            .values(),
            Self::FactionMax { faction, max } => super::misc::MiscMessage::FactionMax {
                faction: *faction,
                max: *max,
            }
            .values(),
            Self::ChapterMask(bytes) => (S::ChapterMask, bytes.iter().map(|&b| u(b)).collect()),
            Self::ItemUnlocked { item, flag, words } => super::misc::MiscMessage::ItemUnlocked {
                item: *item,
                flag: *flag,
                words: words.clone(),
            }
            .values(),
            Self::ItemLocked { item } => {
                super::misc::MiscMessage::ItemLocked { item: *item }.values()
            }
            Self::ItemUnlockInitFinalize => (S::UnlockedItemInitFinalize, vec![]),
            Self::ItemCustomize { item, name } => super::misc::MiscMessage::ItemCustomize {
                item: *item,
                name: name.clone(),
            }
            .values(),
            Self::Service(c) => super::misc::MiscMessage::Character(c.clone()).values(),
            Self::AgentDestroyed { agent } => (S::Destroy, vec![u(*agent)]),
            Self::BlankAgent { agent } => (S::BlankAgent, vec![u(*agent)]),
            Self::ClassPlayerBlank { player } => (S::ClassPlayerBlank, vec![u(*player)]),
            Self::SystemText(t) => (
                S::SendText,
                vec![
                    u(t.reason),
                    u(t.value),
                    super::wire::text(&t.str1.0),
                    super::wire::text(&t.str2.0),
                ],
            ),
            Self::RedirectOffer => (S::RedirectOffer, vec![]),
            Self::RedirectList { missions, options } => super::misc::MiscMessage::RedirectList {
                missions: missions.clone(),
                options: options.clone(),
            }
            .values(),
        }
    }
}

/// `355`'s array bound (`0x32b`: three `u32`s).
const SALVAGE_OPTIONS: usize = 3;

/// The nine low-detail fields.
fn low(r: &mut Reader<'_, '_>) -> Result<ItemDetailLow, TypedError> {
    Ok(ItemDetailLow {
        item: r.u32()?,
        file_id: r.u32()?,
        item_type: r.u8()?,
        material: r.u8()?,
        field_22: r.u16()?,
        formula: r.u16()?,
        salvageable: r.u8()?,
        flags: r.u32()?,
        value: r.u32()?,
    })
}

/// The high detail's fields, in wire order (`352`'s tail, `353`'s after the low
/// half).
fn high(r: &mut Reader<'_, '_>) -> Result<ItemDetailHigh, TypedError> {
    Ok(ItemDetailHigh {
        field_28: r.u32()?,
        field_2c: r.u32()?,
        name: r.units()?,
        codes: {
            let count = r.repeat()?;
            (0..count).map(|_| r.u32()).collect::<Result<_, _>>()?
        },
    })
}

/// `353`/`354`'s values: the low half, then the high half.
fn all_values(lo: &ItemDetailLow, hi: &ItemDetailHigh) -> Vec<Value> {
    let codes = hi.codes.get(..usize::from(u8::MAX)).unwrap_or(&hi.codes);
    let mut v = low_values(lo);
    v.extend([
        u(hi.field_28),
        u(hi.field_2c),
        super::wire::text(&hi.name),
        Value::Repeat(u8::try_from(codes.len()).unwrap_or(u8::MAX)),
    ]);
    v.extend(codes.iter().map(|&c| u(c)));
    v
}

fn low_values(lo: &ItemDetailLow) -> Vec<Value> {
    vec![
        u(lo.item),
        u(lo.file_id),
        u(lo.item_type),
        u(lo.material),
        u(lo.field_22),
        u(lo.formula),
        u(lo.salvageable),
        u(lo.flags),
        u(lo.value),
    ]
}

#[cfg(test)]
pub(super) mod tests;
