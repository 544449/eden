//! Typed `StoC` messages that no Eden consumer reads yet: each is
//! decoded to its fields and traced by `eden-link`, nothing more.
//! A message moves into its family's enum once a window or model reads it.
//!
//! | Opcode | What it is |
//! |---|---|
//! | 444 | a party error; its text goes to chat (channel 10) |
//! | 445 | the party's global state flags |
//! | 468 | a text-only dialog |
//! | 469 | the observer is ready |
//! | 470 | a redirect could not be cancelled; the error text goes to chat as `444`'s |
//! | 471 | the missions and options a redirect offers |
//! | 472 | a redirect is offered |
//! | 10 | a game error |
//! | 11 | a disconnect reason; the first one counts |
//! | 28 | a skill unlocked; `flag == 0` shows the notice |
//! | 78 | a challenge mission reward |
//! | 234–237 | a faction's cap |
//! | 252 | foes killed and left |
//! | 264 | a gadget class is invisible |
//! | 265 | a gadget's confirmation question |
//! | 269 | a gadget's launch begins |
//! | 271 | a prop's colour set or reverted |
//! | 272 | a prop's tabard set `(prop, team, ..)` |
//! | 274, 276, 277 | a gadget agent's colour / team / state |
//! | 391 | the mission's consecutive win count |
//! | 396 | credits |
//! | 410 | the server's CPU usage `(float, u32)` |
//! | 412 | as 468 |
//! | 413 / 414 | an observable game listed / the list complete |
//! | 415 | a prefetch batch |
//! | 426 | fireworks start (0, 1) / stop (2) |
//! | 310 / 311 | a book's mission entry / a book opens |
//! | 312 | a book page `(book, page, 4 texts)` |
//! | 314 | an item's custom name |
//! | 315 | a file to download |
//! | 317 | nothing |
//! | 340 | learn skill |
//! | 341 / 342 | an item's market cost set / removed |
//! | 343 / 344 | a market item `(4 words)` / the market list complete `(category, int)` |
//! | 346 | an item's profession |
//! | 347 | a `PvE` item is ready |
//! | 348 | the `PvP` equipment spec is ready |
//! | 349 | see [`MiscMessage::PvpItemReady`] |
//! | 359 | a salvaged upgrade removed |
//! | 360 | an item agent's trigger `(u16, u16)` |
//! | 282 | a guild capture entry `(mission, u32, name, tag, faction, u32, tabard)` |
//! | 284 | the guild data is ready |
//! | 88 | the observer's class `(u32, wchar_t*)` |
//! | 337 | the inventory's bundle item |
//!
//! | Opcode | What it is |
//! |---|---|
//! | 434 | the local player's party (0: the one already held) and whether they lead it |
//! | 435 / 437 | a battle-list entry `{id, type, name[32], a, b, c}` at index `id` (20 at most) |
//! | 436 / 438 | the battle list emptied / complete |
//! | 439 | battle entry `id` removed |
//! | 440 | a battle registration failed; the error text goes to chat as `444`'s |
//! | 441 / 442 | registered for battle / unregistered (the list is emptied) |
//! | 475 | a party's (0: the local one) reservation value |
//! | 476 / 477 | a party-search invitation added / removed between two entries |
//! | 478 | a party-search entry at index `id` (field map on [`SearchParty`]) |
//! | 479 | the local search id |
//! | 480 | a party-search entry removed |
//! | 481 | an entry's `SearchParty::party_size`, `hero_count` |
//! | 482 | an entry's `mode`, `hard_mode` |
//! | 483 / 484 | the mission-entry dialog's error / server text |
//! | 486 | a party warning |
//! | 366 | the mission's access bits |
//! | 367 / 368 | the tournament catalogue batch begins / ends; no fields |
//! | 369 / 372 | a tournament added / updated (23 fields) |
//! | 370 / 371 | a tournament dropped / its party groups emptied |
//! | 373 / 375 | a participation `{id, sub, state, name[32]}` added / updated |
//! | 374 | the participation `(id, sub)` removed (`sub` 0 matches any) |
//! | 376 | a tournament party: a word, name (32 kept), tag (5 kept), 17 integers |
//! | 377 | the pending parties become a group of tournament `id` |
//! | 378 / 379 / 431 | `431` appends mission text; `378` shows it as a banner, `379` as a blurb |
//! | 428 / 429 / 430 | the team-party table |
//! | 432 | the mission's instance |
//! | 433 | an update summary `{a, b, c}` |
//! | 15 | an account feature `{feature, a, b}` |
//! | 16 / 17 / 18 | an unlock removed |
//! | 19 / 20 / 21 | promotions |
//! | 22 | a promotion warning |
//! | 23 | a hero unlocked |
//! | 24 | the hero unlock bits |
//! | 25 | an item unlock `{item, offset, count}`; flag 0 shows the notice |
//! | 361–365 | upgrade add / begin / cancel / end / remove |
//! | 48–253 (76 character-block rows) | [`MiscMessage::Character`]; see [`CharacterMisc`]'s table |
//! | 278–281, 285–308 | [`MiscMessage::Guild`]; see [`GuildMisc`]'s table |
//! | 26 / 27 | an item unlock of the initial list / the end of that list |
//!
//! Not known: the party-error texts (Eden has no error-text table), what the
//! global state flags and the redirect option words mean.
//!
//! Source: GWCA names, as labels only.

use super::wire::{Value, text, u};
use super::{EncodedText, Reader, TypedError};
use crate::game::decode::Field;
use crate::game::opcode::StocOpcode;

/// `471`'s bounds: `0x101b` (16 `u16` missions) and the `0x100c` repeat (16
/// options).
pub const REDIRECT_LIST_MAX: usize = 16;

/// One message without a consumer.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum MiscMessage {
    /// `444 Error` (party block): a party error.
    PartyError {
        /// The party-error code.
        code: u8,
    },
    /// `445 GlobalStateFlags`: the party's global state flags.
    PartyGlobalStateFlags {
        /// The word, as sent.
        flags: u32,
    },
    /// `468 NotifyDialog` (party block) / `412 NotifyDialog` (mission block): a
    /// text-only notify dialog; both bodies are the same two lines.
    NotifyDialog {
        /// The coded text (`wstr[122]`).
        text: EncodedText,
        /// `468`, else `412`.
        party: bool,
    },
    /// `469 PartiesComplete`: the observer is ready.
    PartiesComplete,
    /// `470 RedirectCancelError`: a redirect could not be cancelled.
    RedirectCancelError {
        /// The party-error code.
        code: u8,
    },
    /// `471 RedirectList`: the missions and options a redirect offers.
    RedirectList {
        /// Mission ids (at most [`REDIRECT_LIST_MAX`]).
        missions: Vec<u16>,
        /// The redirect options, three words each (meanings not
        /// read; at most [`REDIRECT_LIST_MAX`]).
        options: Vec<[u32; 3]>,
    },
    /// `472 RedirectOffer`: a redirect is offered.
    RedirectOffer,
    /// `434 Assign` (party block): the local player's party.
    PartyAssign {
        /// The party (0: the one already held).
        party: u16,
        /// Non-zero: the player leads it.
        flag: u8,
    },
    /// `435 BattleListAdd` / `437 BattleListEntry`: one battle-list entry.
    BattleListEntry {
        /// The entry.
        entry: BattleEntry,
        /// `435`, else `437`.
        add: bool,
    },
    /// `436 BattleListClear`: the battle list emptied.
    BattleListClear,
    /// `438 BattleListFinalize`: the battle list complete.
    BattleListFinalize,
    /// `439 BattleListRemove`: entry `id` freed.
    BattleListRemove {
        /// The entry.
        id: u8,
    },
    /// `440 BattleRegisterError`: a battle registration failed.
    BattleRegisterError {
        /// The party-error code.
        code: u8,
    },
    /// `441 BattleRegistered`.
    BattleRegistered,
    /// `442 BattleUnregistered`: the list is emptied.
    BattleUnregistered,
    /// `475 ReservationUpdate`: a party's reservation word.
    ReservationUpdate {
        /// The party (0: the local one).
        party: u16,
        /// The value (meaning not known).
        value: u8,
    },
    /// `476 SearchInvitationAdd` / `477 SearchInvitationRemove`: a party
    /// search invitation between two search entries, one of them the local
    /// client's.
    SearchInvitation {
        /// The first id. Assumed: the inviting entry.
        from: u16,
        /// The second id. Assumed: the invited entry.
        to: u16,
        /// `476`, else `477`.
        added: bool,
    },
    /// `478 SearchPartyAdd`: one party-search listing.
    SearchParty(SearchParty),
    /// `479 SearchPartyClient`: the local client's search id.
    SearchPartyClient {
        /// The id.
        id: u16,
    },
    /// `480 SearchPartyRemove`: a listing removed.
    SearchPartyRemove {
        /// The id.
        id: u16,
    },
    /// `481 SearchPartyUpdateCount`: a listing's two counts.
    SearchPartyCount {
        /// The id.
        id: u16,
        /// [`SearchParty::party_size`].
        party_size: u8,
        /// [`SearchParty::hero_count`].
        hero_count: u8,
    },
    /// `482 SearchPartyUpdateMode`: a listing's mode words.
    SearchPartyMode {
        /// The id.
        id: u16,
        /// The search mode.
        mode: u8,
        /// [`SearchParty::hard_mode`].
        hard_mode: u8,
    },
    /// `483 SelectError`: the mission-entry dialog's error.
    SelectError {
        /// The party-error code.
        code: u8,
    },
    /// `484 SelectMessage`: the mission-entry dialog's server text.
    SelectMessage {
        /// The coded text (`wstr[122]`).
        text: EncodedText,
    },
    /// `486 Warning` (party block): a party warning text.
    PartyWarning {
        /// The party-warning id (an index of the `485` table).
        warning: u8,
    },
    /// `366 AccessRights`: the mission's access bits.
    AccessRights {
        /// Bits `1`, `2`, `4` (meanings not known).
        rights: u8,
    },
    /// `367 AutoTournCatalogBatchBegin` / `368 …End`.
    AutoTournCatalogBatch {
        /// `368`, else `367`.
        end: bool,
    },
    /// `369 AutoTournCatalogEntryAdd` / `372 …Update`: one tournament.
    AutoTournEntry {
        /// The tournament.
        entry: AutoTournEntry,
        /// `372`, else `369`.
        update: bool,
    },
    /// `370 AutoTournCatalogEntryRemove`: a tournament dropped.
    AutoTournEntryRemove {
        /// The tournament id.
        id: u32,
    },
    /// `371 AutoTournCatalogEntryReset`: a tournament's party groups freed.
    AutoTournEntryReset {
        /// The tournament id.
        id: u32,
    },
    /// `373 AutoTournParticipateStart` / `375 …Update`: a participation.
    AutoTournParticipate {
        /// The tournament id.
        id: u32,
        /// The second key (`374` matches on it).
        sub: u16,
        /// The state byte (Assumed: the countdown reads it as a state).
        state: u8,
        /// The coded name (`wstr[64]`; 32 units are kept).
        name: EncodedText,
        /// `375`, else `373`.
        update: bool,
    },
    /// `374 AutoTournParticipateStop`.
    AutoTournParticipateStop {
        /// The tournament id.
        id: u32,
        /// The second key (0: any).
        sub: u16,
    },
    /// `376 AutoTournPartyAdd`: one tournament party.
    AutoTournParty {
        /// The first word.
        party: u16,
        /// The coded name (`wstr[64]`; 32 kept).
        name: EncodedText,
        /// The coded tag (`wstr[6]`; 5 kept).
        tag: EncodedText,
        /// The 17 integers, in descriptor order (meanings not known).
        values: [u32; AUTO_TOURN_PARTY_VALUES],
    },
    /// `377 AutoTournPartyFinalize`: the pending parties become a group.
    AutoTournPartyFinalize {
        /// The tournament id.
        id: u32,
        /// The group index.
        group: u16,
        /// The byte stored with it (meaning not known).
        value: u8,
    },
    /// `378 BannerFinalize`: the mission text buffer shown as a banner.
    MissionBanner {
        /// Selects the banner style word.
        style: u8,
    },
    /// `379 BlurbFinalize`: the mission text buffer shown as a blurb.
    MissionBlurb,
    /// `431 TextData`: text appended to the mission text buffer.
    MissionTextData {
        /// The coded text (`wstr[122]`).
        text: EncodedText,
    },
    /// `428 TeamPartyAccount`: the account row's `(a, b, c, name)`.
    TeamPartyAccount {
        /// The first word.
        a: u16,
        /// `b`, `c` (meanings not known).
        values: [u32; 2],
        /// The coded name (`wstr[20]`).
        name: EncodedText,
    },
    /// `429 TeamPartyBase`: the party's `(a, b, c, colour, territory, name)`.
    TeamPartyBase {
        /// The first word.
        a: u16,
        /// `b`.
        b: u32,
        /// `c`.
        c: u8,
        /// The colour id.
        color: u8,
        /// The territory id.
        territory: u8,
        /// The coded name (`wstr[20]`).
        name: EncodedText,
    },
    /// `430 TeamPartyGuild`: the guild row's `(a, b, c, tabard, name, tag)`.
    TeamPartyGuild {
        /// The first word.
        a: u16,
        /// The guild cape (five bytes, a word, a byte; as `282`'s).
        tabard: ([u8; 5], u16, u8),
        /// `b`, `c`.
        values: [u32; 2],
        /// The coded guild name (`wstr[32]`).
        name: EncodedText,
        /// The coded tag (`wstr[6]`).
        tag: EncodedText,
    },
    /// `432 UpdateInstance`: the mission context's instance.
    UpdateInstance {
        /// The value.
        instance: u32,
    },
    /// `15 Feature`: an account feature `(feature, a, b)`.
    AccountFeature {
        /// The account-feature id.
        feature: u16,
        /// `a`, `b`: the feature's remaining count is
        /// `a − b` (0 when `b > a`). Assumed: the total and the used.
        values: [u16; 2],
    },
    /// `16 LockedHero`: a hero's unlock bit cleared.
    HeroLocked {
        /// The hero id.
        hero: u8,
    },
    /// `17 LockedItem`: an item unlock cleared.
    ItemLocked {
        /// The unlock item id.
        item: u16,
    },
    /// `18 LockedSkill`: a skill's unlock bit cleared.
    SkillLocked {
        /// The skill.
        skill: u16,
    },
    /// `19 PromotionEnd`: the promotion ends.
    PromotionEnd {
        /// The promotion id.
        promotion: u8,
    },
    /// `20 PromotionInit`: the promotion starts `(promotion, a, b)`.
    PromotionInit {
        /// The promotion id.
        promotion: u8,
        /// `a`, `b` (meanings not known).
        values: [u32; 2],
    },
    /// `21 PromotionUpdate`: the promotion updates `(promotion, v)`.
    PromotionUpdate {
        /// The promotion id.
        promotion: u8,
        /// The value.
        value: u32,
    },
    /// `22 PromotionWarning`.
    PromotionWarning {
        /// The coded text (`wstr[122]`).
        text: EncodedText,
    },
    /// `23 UnlockedHero`: the hero unlock's `(hero, profession, a, b, flag)`.
    HeroUnlocked {
        /// The hero id.
        hero: u8,
        /// The profession id.
        profession: u8,
        /// `a`, `b` (meanings not known).
        values: [u32; 2],
        /// The trailing `int` (Assumed: a no-notice flag, as `28`'s).
        flag: u8,
    },
    /// `24 UnlockedHeroInit`: the account's hero unlock bit words.
    HeroUnlockInit {
        /// At most [`HERO_UNLOCK_WORDS`].
        words: Vec<u32>,
    },
    /// `25 UnlockedItem` / `26 UnlockedItemInit`: an item unlock's words.
    ItemUnlocked {
        /// The unlock item id.
        item: u16,
        /// `25`'s flag (0: the unlock notice is shown); `None` for `26`.
        flag: Option<u8>,
        /// At most [`ITEM_UNLOCK_WORDS`].
        words: Vec<u32>,
    },
    /// `27 UnlockedItemInitFinalize`.
    ItemUnlockInitFinalize,
    /// A character-block message (`48`–`253`; [`CharacterMisc`]).
    Character(CharacterMisc),
    /// A guild-block message (`278`–`308`; [`GuildMisc`]).
    Guild(GuildMisc),
    /// `361 UpgradeAdd`.
    UpgradeAdd {
        /// `a` (meaning not known).
        a: u8,
        /// `b` (meaning not known).
        b: u32,
    },
    /// `362 UpgradeBegin`.
    UpgradeBegin {
        /// `a` (meaning not known).
        a: u16,
        /// `b` (meaning not known).
        b: u32,
        /// At most [`UPGRADE_WORDS`].
        words: Vec<u32>,
    },
    /// `363 UpgradeCancel`.
    UpgradeCancel,
    /// `364 UpgradeEnd`.
    UpgradeEnd,
    /// `365 UpgradeRemove`.
    UpgradeRemove {
        /// The value (meaning not known).
        value: u8,
    },
    /// `433 UpdateSummary`.
    UpdateSummary {
        /// `a`.
        a: u16,
        /// `b`.
        b: u8,
        /// `c`.
        c: u32,
    },
    /// `337 InventorySetBundleItem`: the inventory's held bundle
    /// (Eden's bundle button follows the agent record).
    BundleItem {
        /// The inventory.
        inventory: u16,
        /// The bundle item (0: none).
        item: u32,
    },
    /// `10 ErrorResponse` (game-command block): a game error.
    GameError {
        /// The first `u32` (meaning not known).
        value: u32,
        /// The net-error code.
        error: u32,
    },
    /// `11 Disconnect` (game-command block): a game-server disconnect reason; the
    /// first one counts.
    GameDisconnect {
        /// The reason.
        reason: u32,
    },
    /// `28 UnlockedSkill` `(skill, flag)`: the account unlocks `skill`;
    /// `flag == 0` shows the notice, non-zero is silent. `29` is the whole set.
    SkillUnlocked {
        /// The skill.
        skill: u16,
        /// Non-zero: no notice.
        silent: u8,
    },
    /// `78 ChallengeMissionReward`: the reward screen's record, as `108`'s.
    ChallengeMissionReward {
        /// `a`, `b`, `c`.
        values: [u32; 3],
    },
    /// `234`–`237 Stat*PointsAvailMax`: a faction's cap.
    FactionMax {
        /// Which faction.
        faction: FactionPoints,
        /// The cap.
        max: u32,
    },
    /// `252 VanquishStatus`: foes killed and foes active (the hard-mode counter).
    VanquishStatus {
        /// Foes killed.
        killed: u32,
        /// Foes left.
        active: u32,
    },
    /// `264 ClassInvisible`: the gadget class is marked invisible.
    GadgetClassInvisible {
        /// The class id (`263`'s).
        class: u32,
    },
    /// `265 ConfirmQuery`: a gadget agent asks a question.
    GadgetConfirmQuery {
        /// The gadget agent.
        agent: u32,
        /// The coded question (`wstr[122]`).
        text: EncodedText,
    },
    /// `269 LaunchBegin` `(agent)`: a gadget agent
    /// (notify type 2) begins its launch.
    GadgetLaunchBegin {
        /// The gadget agent.
        agent: u32,
    },
    /// `271 PropColor`: non-zero tints the prop with the colour's hue shift; zero
    /// reverts the prop's textures 1 and 2.
    PropColor {
        /// The map prop (`273`'s tag).
        tag: u16,
        /// The colour id (0: revert).
        color: u8,
    },
    /// `272 PropTeam`: the prop shows the team's cape; zero clears it.
    PropTeam {
        /// The map prop.
        tag: u16,
        /// The team (0: none).
        team: u32,
    },
    /// `274 SetColor` `(agent, color)`: a gadget's
    /// colour is set.
    GadgetColor {
        /// The gadget agent.
        agent: u32,
        /// The colour id.
        color: u8,
    },
    /// `276 SetTeam` `(agent, team)`: a gadget's team is set.
    GadgetTeam {
        /// The gadget agent.
        agent: u32,
        /// The team.
        team: u32,
    },
    /// `277 State` `(agent, state)`: a gadget's state is set.
    GadgetState {
        /// The gadget agent.
        agent: u32,
        /// The state.
        state: u32,
    },
    /// `391 ConsecutiveWins`: the mission's win count.
    ConsecutiveWins {
        /// The count.
        wins: u32,
    },
    /// `396 Credits`.
    Credits {
        /// The byte.
        value: u8,
    },
    /// `410 Metrics`: the server's CPU usage.
    ServerMetrics {
        /// The server's CPU usage, an `f32`'s bits.
        cpu_bits: u32,
        /// The `u32`.
        value: u32,
    },
    /// `413 ObserveGameListEntry`: one observable game
    /// (its fields were not named).
    ObserveGameEntry(ObserveGameEntry),
    /// `414 ObserveGameListFinalize`: the observable game list is complete.
    ObserveGameListFinalize,
    /// `415 PrefetchBatch`: `{mission, version}` pairs to prefetch.
    PrefetchBatch {
        /// `(mission id, u32 version)`, at most 16.
        entries: Vec<(u16, u32)>,
    },
    /// `426 SpecialEvent`: 0 / 1 start the fireworks `(.., 0 / 1)`, 2
    /// stops them, others nothing.
    SpecialEvent {
        /// The event.
        event: u8,
    },
    /// `310 BookEnterMission`.
    BookEnterMission {
        /// The `u32`.
        value: u32,
    },
    /// `311 BookOpen`.
    BookOpen {
        /// Two words.
        values: [u32; 2],
    },
    /// `312 BookPage`: a book page added `(book, page, 4 × wchar_t*)`.
    BookPage {
        /// The book id.
        book: u32,
        /// The page.
        page: u8,
        /// The four `wstr[8]` texts.
        texts: [EncodedText; 4],
    },
    /// `314 Customize`: the item's customised name (`wstr[32]`).
    ItemCustomize {
        /// The item.
        item: u32,
        /// The name.
        name: EncodedText,
    },
    /// `315 DownloadIcon`: a file to download.
    DownloadIcon {
        /// The first `u32` (meaning not known).
        value: u32,
        /// The file id.
        file: u32,
    },
    /// `317 Formula`: does nothing.
    Formula {
        /// The `u32`.
        value: u32,
        /// The `u16`.
        word: u16,
        /// The byte.
        byte: u8,
    },
    /// `340 LearnSkill`.
    LearnSkill {
        /// The `u32`.
        value: u32,
        /// The two bytes.
        bytes: [u8; 2],
    },
    /// `341 MarketData` / `342 MarketDataRemove`: the item's market cost
    /// `(item, cost)` (`342`: no cost).
    MarketCost {
        /// The item.
        item: u32,
        /// The cost; `None` for `342`.
        cost: Option<u32>,
    },
    /// `343 MarketItem`: a market item `(a, b, c, d)`.
    MarketItem {
        /// The four words.
        values: [u32; 4],
    },
    /// `344 MarketFinalize`: the market list is complete `(category,
    /// int)`.
    MarketFinalize {
        /// The market category.
        category: u8,
        /// The flag.
        flag: u8,
    },
    /// `346 Profession`: the item's profession byte.
    ItemProfession {
        /// The item (it must exist).
        item: u32,
        /// The profession id.
        profession: u8,
    },
    /// `347 PvmItemReady`.
    PvmItemReady {
        /// The two words.
        values: [u32; 2],
    },
    /// `348 PvpEquipSpec`: the equipment spec is ready on the inventory;
    /// the entries' meanings not known.
    PvpEquipSpec {
        /// The inventory.
        inventory: u16,
        /// The repeat group (at most 7): `{u8, u16, u8, u16 ×4}`.
        entries: Vec<PvpSpecEntry>,
    },
    /// `349 PvpItemReady (new, old)`: equal and non-zero means the item changed
    /// in place; else `old` is removed from its inventory and a non-zero `new`
    /// takes its place.
    PvpItemReady {
        /// The new item.
        item: u32,
        /// The item it replaces.
        old: u32,
    },
    /// `359 SalvageRemove` (the answer to `CtoS 123`).
    SalvageRemove {
        /// The upgrade-slot id.
        slot: u8,
    },
    /// `360 TriggerAgent`: an item agent's trigger.
    TriggerAgent {
        /// The two `u16`s.
        values: [u16; 2],
    },
    /// `282 Capture`: a guild capture entry; what the fields past the
    /// mission and the texts mean is not known.
    GuildCapture {
        /// The mission id.
        mission: u16,
        /// The two bytes after it.
        bytes: [u8; 2],
        /// The `u32`.
        value: u32,
        /// The guild name (`wstr[32]`).
        name: EncodedText,
        /// The guild tag (`wstr[6]`).
        tag: EncodedText,
        /// The five bytes, the `u16` and the byte after the texts.
        tail: ([u8; 5], u16, u8),
    },
    /// `284 DataReady`: the guild data is ready.
    GuildDataReady,
    /// `88 ClassObserver`.
    ClassObserver {
        /// The `u32`.
        value: u32,
        /// The `wstr[32]` (Assumed: the observer's name).
        name: EncodedText,
    },
}

/// One `348` entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PvpSpecEntry {
    /// The first byte.
    pub a: u8,
    /// The first `u16`.
    pub b: u16,
    /// The second byte.
    pub c: u8,
    /// The four `u16`s.
    pub words: [u16; 4],
}

/// `413`'s per-team bytes before the `u16`.
pub const OBSERVE_TEAM_BYTES: usize = 7;

/// `413`'s fixed head and its repeat group (`0x20c`: at most two teams).
///
/// The observer window reads: `words[0]` the mission, `words[1]` the list's
/// sort key, `bytes[0]` the observe category, `bytes[1]` the event; `bytes[2]`
/// is not known.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ObserveGameEntry {
    /// The observable game's id (`CtoS 142`'s).
    pub game: u32,
    /// The mission id, then the sort key.
    pub words: [u16; 2],
    /// The observe category, the event, and an unknown byte.
    pub bytes: [u8; 3],
    /// The teams.
    pub teams: Vec<ObserveTeam>,
}

impl ObserveGameEntry {
    /// An entry from its fields (the offline flow's invented list).
    #[must_use]
    pub const fn new(game: u32, words: [u16; 2], bytes: [u8; 3], teams: Vec<ObserveTeam>) -> Self {
        Self {
            game,
            words,
            bytes,
            teams,
        }
    }
}

/// One `413` team. The window reads the name only (a coded string).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ObserveTeam {
    /// The seven bytes.
    pub bytes: [u8; OBSERVE_TEAM_BYTES],
    /// The `u16`.
    pub word: u16,
    /// The byte.
    pub byte: u8,
    /// The `wstr[48]`: the team's name, a coded string
    /// (encoded as template `0x343` with `10 name, ..`).
    pub name: EncodedText,
}

impl ObserveTeam {
    /// A team from its fields (the offline flow's invented list).
    #[must_use]
    pub const fn new(
        bytes: [u8; OBSERVE_TEAM_BYTES],
        word: u16,
        byte: u8,
        name: EncodedText,
    ) -> Self {
        Self {
            bytes,
            word,
            byte,
            name,
        }
    }
}

/// `362`'s bound: `0x32b` (3 `u32`s).
pub const UPGRADE_WORDS: usize = 3;
/// `24`'s bound: `0x82b` (8 `u32`s).
pub const HERO_UNLOCK_WORDS: usize = 8;
/// `25`/`26`'s bound: the `0x400c` repeat (64 `u32`s).
pub const ITEM_UNLOCK_WORDS: usize = 64;

/// `369`/`372`'s integers after the id.
pub const AUTO_TOURN_ENTRY_VALUES: usize = 22;
/// `376`'s integers after the tag.
pub const AUTO_TOURN_PARTY_VALUES: usize = 17;

/// One `369`/`372` tournament: its 23 fields (the 4th value counts back from
/// now).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AutoTournEntry {
    /// The tournament id.
    pub id: u32,
    /// The other 22, in descriptor order (`u8`/`u16`/`u32`; meanings not
    /// read).
    pub values: [u32; AUTO_TOURN_ENTRY_VALUES],
}

/// One `435`/`437` battle-list entry (20 at most).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BattleEntry {
    /// The index.
    pub id: u8,
    /// The battle type.
    pub kind: u8,
    /// The coded name (`wstr[32]`).
    pub name: EncodedText,
    /// The three trailing values: a `u32` whose meaning is not known, the
    /// other party's size, the tournament's id (0: none).
    pub values: (u32, u8, u32),
}

/// One `478` party-search listing. Assumed: the names marked GWCA are its
/// `GW::PartySearch` labels.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchParty {
    /// The index.
    pub id: u16,
    /// GWCA `district`.
    pub district: u16,
    /// The language id.
    pub language: u8,
    /// GWCA `party_size`; `481` updates it.
    pub party_size: u8,
    /// GWCA `hero_count`; `481` updates it.
    pub hero_count: u8,
    /// The search mode (`482` updates it).
    pub mode: u8,
    /// GWCA `hardmode`; `482` updates it.
    pub hard_mode: u8,
    /// The coded message (`wstr[32]`).
    pub message: EncodedText,
    /// The coded leader name (`wstr[20]`).
    pub leader: EncodedText,
    /// The primary and secondary profession ids.
    pub professions: [u8; 2],
    /// GWCA `level`.
    pub level: u8,
    /// GWCA `timestamp`.
    pub timestamp: u32,
}

/// The four faction-cap messages. Assumed: the factions in brackets, from
/// GWCA's labels (`PLAYER_FACTION_MAX_*`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum FactionPoints {
    /// `234 StatGothPointsAvailMax` (Kurzick).
    Goth,
    /// `235 StatNomadPointsAvailMax` (Luxon).
    Nomad,
    /// `236 StatRewardPointsAvailMax` (Balthazar).
    Reward,
    /// `237 StatImperialPointsAvailMax`.
    Imperial,
}

impl FactionPoints {
    /// Its faction id (Kurzick 0, Luxon 1, Balthazar 2, Imperial 3:
    /// the faction window's rows).
    #[must_use]
    pub const fn char_faction(self) -> usize {
        match self {
            Self::Goth => 0,
            Self::Nomad => 1,
            Self::Reward => 2,
            Self::Imperial => 3,
        }
    }

    const fn opcode(self) -> StocOpcode {
        use StocOpcode as S;
        match self {
            Self::Goth => S::StatGothPointsAvailMax,
            Self::Nomad => S::StatNomadPointsAvailMax,
            Self::Reward => S::StatRewardPointsAvailMax,
            Self::Imperial => S::StatImperialPointsAvailMax,
        }
    }
}

impl MiscMessage {
    /// The message `named` is, if it is one of these.
    #[allow(clippy::too_many_lines, reason = "one arm per opcode")]
    pub(super) fn read(
        named: StocOpcode,
        r: &mut Reader<'_, '_>,
    ) -> Result<Option<Self>, TypedError> {
        use StocOpcode as S;
        Ok(Some(match named {
            S::PartyError => Self::PartyError { code: r.u8()? },
            S::GlobalStateFlags => Self::PartyGlobalStateFlags { flags: r.u32()? },
            S::PartyNotifyDialog | S::NotifyDialog => Self::NotifyDialog {
                text: EncodedText(r.units()?),
                party: named == S::PartyNotifyDialog,
            },
            S::ConsecutiveWins => Self::ConsecutiveWins { wins: r.u32()? },
            S::Credits => Self::Credits { value: r.u8()? },
            S::Metrics => Self::ServerMetrics {
                cpu_bits: r.u32()?,
                value: r.u32()?,
            },
            S::ObserveGameListEntry => {
                let game = r.u32()?;
                let words = [r.u16()?, r.u16()?];
                let bytes = [r.u8()?, r.u8()?, r.u8()?];
                let n = r.repeat()?;
                let teams = (0..n)
                    .map(|_| {
                        let mut bytes = [0u8; OBSERVE_TEAM_BYTES];
                        for b in &mut bytes {
                            *b = r.u8()?;
                        }
                        Ok(ObserveTeam {
                            bytes,
                            word: r.u16()?,
                            byte: r.u8()?,
                            name: EncodedText(r.units()?),
                        })
                    })
                    .collect::<Result<_, TypedError>>()?;
                Self::ObserveGameEntry(ObserveGameEntry {
                    game,
                    words,
                    bytes,
                    teams,
                })
            }
            S::ObserveGameListFinalize => Self::ObserveGameListFinalize,
            S::PrefetchBatch => {
                let n = r.repeat()?;
                let entries = (0..n)
                    .map(|_| Ok((r.u16()?, r.u32()?)))
                    .collect::<Result<_, TypedError>>()?;
                Self::PrefetchBatch { entries }
            }
            S::SpecialEvent => Self::SpecialEvent { event: r.u8()? },
            S::BookEnterMission => Self::BookEnterMission { value: r.u32()? },
            S::BookOpen => Self::BookOpen {
                values: [r.u32()?, r.u32()?],
            },
            S::BookPage => {
                let book = r.u32()?;
                let page = r.u8()?;
                let mut t = || r.units().map(EncodedText);
                Self::BookPage {
                    book,
                    page,
                    texts: [t()?, t()?, t()?, t()?],
                }
            }
            S::Customize => Self::ItemCustomize {
                item: r.u32()?,
                name: EncodedText(r.units()?),
            },
            S::DownloadIcon => Self::DownloadIcon {
                value: r.u32()?,
                file: r.u32()?,
            },
            S::Formula => Self::Formula {
                value: r.u32()?,
                word: r.u16()?,
                byte: r.u8()?,
            },
            S::LearnSkill => Self::LearnSkill {
                value: r.u32()?,
                bytes: [r.u8()?, r.u8()?],
            },
            S::MarketData => Self::MarketCost {
                item: r.u32()?,
                cost: Some(r.u32()?),
            },
            S::MarketDataRemove => Self::MarketCost {
                item: r.u32()?,
                cost: None,
            },
            S::MarketItem => Self::MarketItem {
                values: [r.u32()?, r.u32()?, r.u32()?, r.u32()?],
            },
            S::MarketFinalize => Self::MarketFinalize {
                category: r.u8()?,
                flag: r.u8()?,
            },
            S::Profession => Self::ItemProfession {
                item: r.u32()?,
                profession: r.u8()?,
            },
            S::PvmItemReady => Self::PvmItemReady {
                values: [r.u32()?, r.u32()?],
            },
            S::PvpEquipSpec => {
                let inventory = r.u16()?;
                let n = r.repeat()?;
                let entries = (0..n)
                    .map(|_| {
                        Ok(PvpSpecEntry {
                            a: r.u8()?,
                            b: r.u16()?,
                            c: r.u8()?,
                            words: [r.u16()?, r.u16()?, r.u16()?, r.u16()?],
                        })
                    })
                    .collect::<Result<_, TypedError>>()?;
                Self::PvpEquipSpec { inventory, entries }
            }
            S::PvpItemReady => Self::PvpItemReady {
                item: r.u32()?,
                old: r.u32()?,
            },
            S::SalvageRemove => Self::SalvageRemove { slot: r.u8()? },
            S::TriggerAgent => Self::TriggerAgent {
                values: [r.u16()?, r.u16()?],
            },
            S::Capture => {
                let mission = r.u16()?;
                let bytes = [r.u8()?, r.u8()?];
                let value = r.u32()?;
                let name = EncodedText(r.units()?);
                let tag = EncodedText(r.units()?);
                let five = [r.u8()?, r.u8()?, r.u8()?, r.u8()?, r.u8()?];
                Self::GuildCapture {
                    mission,
                    bytes,
                    value,
                    name,
                    tag,
                    tail: (five, r.u16()?, r.u8()?),
                }
            }
            S::DataReady => Self::GuildDataReady,
            S::ClassObserver => Self::ClassObserver {
                value: r.u32()?,
                name: EncodedText(r.units()?),
            },
            S::PartiesComplete => Self::PartiesComplete,
            S::RedirectCancelError => Self::RedirectCancelError { code: r.u8()? },
            S::RedirectList => {
                let missions = words16(r, REDIRECT_LIST_MAX)?;
                let n = r.repeat()?;
                let options = (0..n)
                    .map(|_| Ok([r.u32()?, r.u32()?, r.u32()?]))
                    .collect::<Result<_, TypedError>>()?;
                Self::RedirectList { missions, options }
            }
            S::RedirectOffer => Self::RedirectOffer,
            S::PartyAssign => Self::PartyAssign {
                party: r.u16()?,
                flag: r.u8()?,
            },
            S::BattleListAdd | S::BattleListEntry => Self::BattleListEntry {
                entry: BattleEntry {
                    id: r.u8()?,
                    kind: r.u8()?,
                    name: EncodedText(r.units()?),
                    values: (r.u32()?, r.u8()?, r.u32()?),
                },
                add: named == S::BattleListAdd,
            },
            S::BattleListClear => Self::BattleListClear,
            S::BattleListFinalize => Self::BattleListFinalize,
            S::BattleListRemove => Self::BattleListRemove { id: r.u8()? },
            S::BattleRegisterError => Self::BattleRegisterError { code: r.u8()? },
            S::BattleRegistered => Self::BattleRegistered,
            S::BattleUnregistered => Self::BattleUnregistered,
            S::ReservationUpdate => Self::ReservationUpdate {
                party: r.u16()?,
                value: r.u8()?,
            },
            S::SearchInvitationAdd | S::SearchInvitationRemove => Self::SearchInvitation {
                from: r.u16()?,
                to: r.u16()?,
                added: named == S::SearchInvitationAdd,
            },
            S::SearchPartyAdd => Self::SearchParty(SearchParty {
                id: r.u16()?,
                district: r.u16()?,
                language: r.u8()?,
                party_size: r.u8()?,
                hero_count: r.u8()?,
                mode: r.u8()?,
                hard_mode: r.u8()?,
                message: EncodedText(r.units()?),
                leader: EncodedText(r.units()?),
                professions: [r.u8()?, r.u8()?],
                level: r.u8()?,
                timestamp: r.u32()?,
            }),
            S::SearchPartyClient => Self::SearchPartyClient { id: r.u16()? },
            S::SearchPartyRemove => Self::SearchPartyRemove { id: r.u16()? },
            S::SearchPartyUpdateCount => Self::SearchPartyCount {
                id: r.u16()?,
                party_size: r.u8()?,
                hero_count: r.u8()?,
            },
            S::SearchPartyUpdateMode => Self::SearchPartyMode {
                id: r.u16()?,
                mode: r.u8()?,
                hard_mode: r.u8()?,
            },
            S::SelectError => Self::SelectError { code: r.u8()? },
            S::SelectMessage => Self::SelectMessage {
                text: EncodedText(r.units()?),
            },
            S::PartyWarning => Self::PartyWarning { warning: r.u8()? },
            S::AccessRights => Self::AccessRights { rights: r.u8()? },
            S::AutoTournCatalogBatchBegin | S::AutoTournCatalogBatchEnd => {
                Self::AutoTournCatalogBatch {
                    end: named == S::AutoTournCatalogBatchEnd,
                }
            }
            S::AutoTournCatalogEntryAdd | S::AutoTournCatalogEntryUpdate => Self::AutoTournEntry {
                entry: AutoTournEntry {
                    id: r.u32()?,
                    values: ints(r)?,
                },
                update: named == S::AutoTournCatalogEntryUpdate,
            },
            S::AutoTournCatalogEntryRemove => Self::AutoTournEntryRemove { id: r.u32()? },
            S::AutoTournCatalogEntryReset => Self::AutoTournEntryReset { id: r.u32()? },
            S::AutoTournParticipateStart | S::AutoTournParticipateUpdate => {
                Self::AutoTournParticipate {
                    id: r.u32()?,
                    sub: r.u16()?,
                    state: r.u8()?,
                    name: EncodedText(r.units()?),
                    update: named == S::AutoTournParticipateUpdate,
                }
            }
            S::AutoTournParticipateStop => Self::AutoTournParticipateStop {
                id: r.u32()?,
                sub: r.u16()?,
            },
            S::AutoTournPartyAdd => Self::AutoTournParty {
                party: r.u16()?,
                name: EncodedText(r.units()?),
                tag: EncodedText(r.units()?),
                values: ints(r)?,
            },
            S::AutoTournPartyFinalize => Self::AutoTournPartyFinalize {
                id: r.u32()?,
                group: r.u16()?,
                value: r.u8()?,
            },
            S::BannerFinalize => Self::MissionBanner { style: r.u8()? },
            S::BlurbFinalize => Self::MissionBlurb,
            S::TextData => Self::MissionTextData {
                text: EncodedText(r.units()?),
            },
            S::TeamPartyAccount => Self::TeamPartyAccount {
                a: r.u16()?,
                values: ints(r)?,
                name: EncodedText(r.units()?),
            },
            S::TeamPartyBase => Self::TeamPartyBase {
                a: r.u16()?,
                b: r.u32()?,
                c: r.u8()?,
                color: r.u8()?,
                territory: r.u8()?,
                name: EncodedText(r.units()?),
            },
            S::TeamPartyGuild => Self::TeamPartyGuild {
                a: r.u16()?,
                tabard: (
                    [r.u8()?, r.u8()?, r.u8()?, r.u8()?, r.u8()?],
                    r.u16()?,
                    r.u8()?,
                ),
                values: ints(r)?,
                name: EncodedText(r.units()?),
                tag: EncodedText(r.units()?),
            },
            S::Feature => Self::AccountFeature {
                feature: r.u16()?,
                values: [r.u16()?, r.u16()?],
            },
            S::LockedHero => Self::HeroLocked { hero: r.u8()? },
            S::LockedItem => Self::ItemLocked { item: r.u16()? },
            S::LockedSkill => Self::SkillLocked { skill: r.u16()? },
            S::PromotionEnd => Self::PromotionEnd { promotion: r.u8()? },
            S::PromotionInit => Self::PromotionInit {
                promotion: r.u8()?,
                values: ints(r)?,
            },
            S::AccountPromotionUpdate => Self::PromotionUpdate {
                promotion: r.u8()?,
                value: r.u32()?,
            },
            S::PromotionWarning => Self::PromotionWarning {
                text: EncodedText(r.units()?),
            },
            S::UnlockedHero => Self::HeroUnlocked {
                hero: r.u8()?,
                profession: r.u8()?,
                values: ints(r)?,
                flag: r.u8()?,
            },
            S::UnlockedHeroInit => Self::HeroUnlockInit {
                words: words32(r, HERO_UNLOCK_WORDS)?,
            },
            S::UnlockedItem | S::UnlockedItemInit => {
                let item = r.u16()?;
                let flag = if named == S::UnlockedItem {
                    Some(r.u8()?)
                } else {
                    None
                };
                let n = r.repeat()?;
                let words = (0..n).map(|_| r.u32()).collect::<Result<_, _>>()?;
                Self::ItemUnlocked { item, flag, words }
            }
            S::UnlockedItemInitFinalize => Self::ItemUnlockInitFinalize,
            S::UpgradeAdd => Self::UpgradeAdd {
                a: r.u8()?,
                b: r.u32()?,
            },
            S::UpgradeBegin => Self::UpgradeBegin {
                a: r.u16()?,
                b: r.u32()?,
                words: words32(r, UPGRADE_WORDS)?,
            },
            S::UpgradeCancel => Self::UpgradeCancel,
            S::UpgradeEnd => Self::UpgradeEnd,
            S::UpgradeRemove => Self::UpgradeRemove { value: r.u8()? },
            S::UpdateInstance => Self::UpdateInstance { instance: r.u32()? },
            S::UpdateSummary => Self::UpdateSummary {
                a: r.u16()?,
                b: r.u8()?,
                c: r.u32()?,
            },
            S::InventorySetBundleItem => Self::BundleItem {
                inventory: r.u16()?,
                item: r.u32()?,
            },
            S::ErrorResponse => Self::GameError {
                value: r.u32()?,
                error: r.u32()?,
            },
            S::GameCmdDisconnect => Self::GameDisconnect { reason: r.u32()? },
            S::UnlockedSkill => Self::SkillUnlocked {
                skill: r.u16()?,
                silent: r.u8()?,
            },
            S::ChallengeMissionReward => Self::ChallengeMissionReward {
                values: [r.u32()?, r.u32()?, r.u32()?],
            },
            S::StatGothPointsAvailMax => faction(r, FactionPoints::Goth)?,
            S::StatNomadPointsAvailMax => faction(r, FactionPoints::Nomad)?,
            S::StatRewardPointsAvailMax => faction(r, FactionPoints::Reward)?,
            S::StatImperialPointsAvailMax => faction(r, FactionPoints::Imperial)?,
            S::VanquishStatus => Self::VanquishStatus {
                killed: r.u32()?,
                active: r.u32()?,
            },
            S::ClassInvisible => Self::GadgetClassInvisible { class: r.u32()? },
            S::ConfirmQuery => Self::GadgetConfirmQuery {
                agent: r.u32()?,
                text: EncodedText(r.units()?),
            },
            S::LaunchBegin => Self::GadgetLaunchBegin { agent: r.u32()? },
            S::PropColor => Self::PropColor {
                tag: r.u16()?,
                color: r.u8()?,
            },
            S::PropTeam => Self::PropTeam {
                tag: r.u16()?,
                team: r.u32()?,
            },
            S::SetColor => Self::GadgetColor {
                agent: r.u32()?,
                color: r.u8()?,
            },
            S::SetTeam => Self::GadgetTeam {
                agent: r.u32()?,
                team: r.u32()?,
            },
            S::State => Self::GadgetState {
                agent: r.u32()?,
                state: r.u32()?,
            },
            _ => {
                return Ok(match CharacterMisc::read(named, r)? {
                    Some(c) => Some(Self::Character(c)),
                    None => GuildMisc::read(named, r)?.map(Self::Guild),
                });
            }
        }))
    }

    /// The opcode and the values in descriptor order
    /// ([`super::GameMessage::to_wire`]).
    #[allow(clippy::too_many_lines, reason = "one arm per opcode")]
    pub(super) fn values(&self) -> (StocOpcode, Vec<Value>) {
        use StocOpcode as S;
        match self {
            Self::PartyError { code } => (S::PartyError, vec![u(*code)]),
            Self::PartyGlobalStateFlags { flags } => (S::GlobalStateFlags, vec![u(*flags)]),
            Self::NotifyDialog { text: t, party } => (
                if *party {
                    S::PartyNotifyDialog
                } else {
                    S::NotifyDialog
                },
                vec![text(&t.0)],
            ),
            Self::ConsecutiveWins { wins } => (S::ConsecutiveWins, vec![u(*wins)]),
            Self::Credits { value } => (S::Credits, vec![u(*value)]),
            Self::ServerMetrics { cpu_bits, value } => (S::Metrics, vec![u(*cpu_bits), u(*value)]),
            Self::ObserveGameEntry(e) => {
                let teams = e.teams.get(..usize::from(u8::MAX)).unwrap_or(&e.teams);
                let [w0, w1] = e.words;
                let [b0, b1, b2] = e.bytes;
                let mut v = vec![
                    u(e.game),
                    u(w0),
                    u(w1),
                    u(b0),
                    u(b1),
                    u(b2),
                    Value::Repeat(u8::try_from(teams.len()).unwrap_or(u8::MAX)),
                ];
                for t in teams {
                    v.extend(t.bytes.iter().map(|&b| u(b)));
                    v.extend([u(t.word), u(t.byte), text(&t.name.0)]);
                }
                (S::ObserveGameListEntry, v)
            }
            Self::ObserveGameListFinalize => (S::ObserveGameListFinalize, vec![]),
            Self::PrefetchBatch { entries } => {
                let entries = entries.get(..usize::from(u8::MAX)).unwrap_or(entries);
                let mut v = vec![Value::Repeat(
                    u8::try_from(entries.len()).unwrap_or(u8::MAX),
                )];
                for &(mission, version) in entries {
                    v.extend([u(mission), u(version)]);
                }
                (S::PrefetchBatch, v)
            }
            Self::SpecialEvent { event } => (S::SpecialEvent, vec![u(*event)]),
            Self::BookEnterMission { value } => (S::BookEnterMission, vec![u(*value)]),
            Self::BookOpen { values: [a, b] } => (S::BookOpen, vec![u(*a), u(*b)]),
            Self::BookPage { book, page, texts } => {
                let mut v = vec![u(*book), u(*page)];
                v.extend(texts.iter().map(|t| text(&t.0)));
                (S::BookPage, v)
            }
            Self::ItemCustomize { item, name } => (S::Customize, vec![u(*item), text(&name.0)]),
            Self::DownloadIcon { value, file } => (S::DownloadIcon, vec![u(*value), u(*file)]),
            Self::Formula { value, word, byte } => {
                (S::Formula, vec![u(*value), u(*word), u(*byte)])
            }
            Self::LearnSkill {
                value,
                bytes: [a, b],
            } => (S::LearnSkill, vec![u(*value), u(*a), u(*b)]),
            Self::MarketCost { item, cost } => match cost {
                Some(c) => (S::MarketData, vec![u(*item), u(*c)]),
                None => (S::MarketDataRemove, vec![u(*item)]),
            },
            Self::MarketItem { values } => (S::MarketItem, values.iter().map(|&w| u(w)).collect()),
            Self::MarketFinalize { category, flag } => {
                (S::MarketFinalize, vec![u(*category), u(*flag)])
            }
            Self::ItemProfession { item, profession } => {
                (S::Profession, vec![u(*item), u(*profession)])
            }
            Self::PvmItemReady { values: [a, b] } => (S::PvmItemReady, vec![u(*a), u(*b)]),
            Self::PvpEquipSpec { inventory, entries } => {
                let entries = entries.get(..usize::from(u8::MAX)).unwrap_or(entries);
                let mut v = vec![
                    u(*inventory),
                    Value::Repeat(u8::try_from(entries.len()).unwrap_or(u8::MAX)),
                ];
                for e in entries {
                    v.extend([u(e.a), u(e.b), u(e.c)]);
                    v.extend(e.words.iter().map(|&w| u(w)));
                }
                (S::PvpEquipSpec, v)
            }
            Self::PvpItemReady { item, old } => (S::PvpItemReady, vec![u(*item), u(*old)]),
            Self::SalvageRemove { slot } => (S::SalvageRemove, vec![u(*slot)]),
            Self::TriggerAgent { values: [a, b] } => (S::TriggerAgent, vec![u(*a), u(*b)]),
            Self::GuildCapture {
                mission,
                bytes: [b0, b1],
                value,
                name,
                tag,
                tail: (five, word, byte),
            } => {
                let mut v = vec![
                    u(*mission),
                    u(*b0),
                    u(*b1),
                    u(*value),
                    text(&name.0),
                    text(&tag.0),
                ];
                v.extend(five.iter().map(|&b| u(b)));
                v.extend([u(*word), u(*byte)]);
                (S::Capture, v)
            }
            Self::GuildDataReady => (S::DataReady, vec![]),
            Self::ClassObserver { value, name } => {
                (S::ClassObserver, vec![u(*value), text(&name.0)])
            }
            Self::PartiesComplete => (S::PartiesComplete, vec![]),
            Self::RedirectCancelError { code } => (S::RedirectCancelError, vec![u(*code)]),
            Self::RedirectList { missions, options } => {
                let options = options.get(..usize::from(u8::MAX)).unwrap_or(options);
                let mut v = vec![
                    Value::Array(missions.iter().flat_map(|m| m.to_le_bytes()).collect()),
                    Value::Repeat(u8::try_from(options.len()).unwrap_or(u8::MAX)),
                ];
                v.extend(options.iter().flatten().map(|&w| u(w)));
                (S::RedirectList, v)
            }
            Self::RedirectOffer => (S::RedirectOffer, vec![]),
            Self::PartyAssign { party, flag } => (S::PartyAssign, vec![u(*party), u(*flag)]),
            Self::BattleListEntry { entry: e, add } => (
                if *add {
                    S::BattleListAdd
                } else {
                    S::BattleListEntry
                },
                vec![
                    u(e.id),
                    u(e.kind),
                    text(&e.name.0),
                    u(e.values.0),
                    u(e.values.1),
                    u(e.values.2),
                ],
            ),
            Self::BattleListClear => (S::BattleListClear, vec![]),
            Self::BattleListFinalize => (S::BattleListFinalize, vec![]),
            Self::BattleListRemove { id } => (S::BattleListRemove, vec![u(*id)]),
            Self::BattleRegisterError { code } => (S::BattleRegisterError, vec![u(*code)]),
            Self::BattleRegistered => (S::BattleRegistered, vec![]),
            Self::BattleUnregistered => (S::BattleUnregistered, vec![]),
            Self::ReservationUpdate { party, value } => {
                (S::ReservationUpdate, vec![u(*party), u(*value)])
            }
            Self::SearchInvitation { from, to, added } => (
                if *added {
                    S::SearchInvitationAdd
                } else {
                    S::SearchInvitationRemove
                },
                vec![u(*from), u(*to)],
            ),
            Self::SearchParty(p) => (
                S::SearchPartyAdd,
                vec![
                    u(p.id),
                    u(p.district),
                    u(p.language),
                    u(p.party_size),
                    u(p.hero_count),
                    u(p.mode),
                    u(p.hard_mode),
                    text(&p.message.0),
                    text(&p.leader.0),
                    u(p.professions[0]),
                    u(p.professions[1]),
                    u(p.level),
                    u(p.timestamp),
                ],
            ),
            Self::SearchPartyClient { id } => (S::SearchPartyClient, vec![u(*id)]),
            Self::SearchPartyRemove { id } => (S::SearchPartyRemove, vec![u(*id)]),
            Self::SearchPartyCount {
                id,
                party_size,
                hero_count,
            } => (
                S::SearchPartyUpdateCount,
                vec![u(*id), u(*party_size), u(*hero_count)],
            ),
            Self::SearchPartyMode {
                id,
                mode,
                hard_mode,
            } => (
                S::SearchPartyUpdateMode,
                vec![u(*id), u(*mode), u(*hard_mode)],
            ),
            Self::SelectError { code } => (S::SelectError, vec![u(*code)]),
            Self::SelectMessage { text: t } => (S::SelectMessage, vec![text(&t.0)]),
            Self::PartyWarning { warning } => (S::PartyWarning, vec![u(*warning)]),
            Self::AccessRights { rights } => (S::AccessRights, vec![u(*rights)]),
            Self::AutoTournCatalogBatch { end } => (
                if *end {
                    S::AutoTournCatalogBatchEnd
                } else {
                    S::AutoTournCatalogBatchBegin
                },
                vec![],
            ),
            Self::AutoTournEntry { entry, update } => {
                let mut v = vec![u(entry.id)];
                v.extend(entry.values.iter().map(|&w| u(w)));
                (
                    if *update {
                        S::AutoTournCatalogEntryUpdate
                    } else {
                        S::AutoTournCatalogEntryAdd
                    },
                    v,
                )
            }
            Self::AutoTournEntryRemove { id } => (S::AutoTournCatalogEntryRemove, vec![u(*id)]),
            Self::AutoTournEntryReset { id } => (S::AutoTournCatalogEntryReset, vec![u(*id)]),
            Self::AutoTournParticipate {
                id,
                sub,
                state,
                name,
                update,
            } => (
                if *update {
                    S::AutoTournParticipateUpdate
                } else {
                    S::AutoTournParticipateStart
                },
                vec![u(*id), u(*sub), u(*state), text(&name.0)],
            ),
            Self::AutoTournParticipateStop { id, sub } => {
                (S::AutoTournParticipateStop, vec![u(*id), u(*sub)])
            }
            Self::AutoTournParty {
                party,
                name,
                tag,
                values,
            } => {
                let mut v = vec![u(*party), text(&name.0), text(&tag.0)];
                v.extend(values.iter().map(|&w| u(w)));
                (S::AutoTournPartyAdd, v)
            }
            Self::AutoTournPartyFinalize { id, group, value } => (
                S::AutoTournPartyFinalize,
                vec![u(*id), u(*group), u(*value)],
            ),
            Self::MissionBanner { style } => (S::BannerFinalize, vec![u(*style)]),
            Self::MissionBlurb => (S::BlurbFinalize, vec![]),
            Self::MissionTextData { text: t } => (S::TextData, vec![text(&t.0)]),
            Self::TeamPartyAccount {
                a,
                values: [b, c],
                name,
            } => (
                S::TeamPartyAccount,
                vec![u(*a), u(*b), u(*c), text(&name.0)],
            ),
            Self::TeamPartyBase {
                a,
                b,
                c,
                color,
                territory,
                name,
            } => (
                S::TeamPartyBase,
                vec![u(*a), u(*b), u(*c), u(*color), u(*territory), text(&name.0)],
            ),
            Self::TeamPartyGuild {
                a,
                tabard: (five, word, byte),
                values: [b, c],
                name,
                tag,
            } => {
                let mut v = vec![u(*a)];
                v.extend(five.iter().map(|&x| u(x)));
                v.extend([
                    u(*word),
                    u(*byte),
                    u(*b),
                    u(*c),
                    text(&name.0),
                    text(&tag.0),
                ]);
                (S::TeamPartyGuild, v)
            }
            Self::AccountFeature {
                feature,
                values: [a, b],
            } => (S::Feature, vec![u(*feature), u(*a), u(*b)]),
            Self::HeroLocked { hero } => (S::LockedHero, vec![u(*hero)]),
            Self::ItemLocked { item } => (S::LockedItem, vec![u(*item)]),
            Self::SkillLocked { skill } => (S::LockedSkill, vec![u(*skill)]),
            Self::PromotionEnd { promotion } => (S::PromotionEnd, vec![u(*promotion)]),
            Self::PromotionInit {
                promotion,
                values: [a, b],
            } => (S::PromotionInit, vec![u(*promotion), u(*a), u(*b)]),
            Self::PromotionUpdate { promotion, value } => {
                (S::AccountPromotionUpdate, vec![u(*promotion), u(*value)])
            }
            Self::PromotionWarning { text: t } => (S::PromotionWarning, vec![text(&t.0)]),
            Self::HeroUnlocked {
                hero,
                profession,
                values: [a, b],
                flag,
            } => (
                S::UnlockedHero,
                vec![u(*hero), u(*profession), u(*a), u(*b), u(*flag)],
            ),
            Self::HeroUnlockInit { words } => (
                S::UnlockedHeroInit,
                vec![Value::Array(
                    words.iter().flat_map(|w| w.to_le_bytes()).collect(),
                )],
            ),
            Self::ItemUnlocked { item, flag, words } => {
                let words = words.get(..usize::from(u8::MAX)).unwrap_or(words);
                let mut v = vec![u(*item)];
                v.extend(flag.map(u));
                v.push(Value::Repeat(u8::try_from(words.len()).unwrap_or(u8::MAX)));
                v.extend(words.iter().map(|&w| u(w)));
                (
                    if flag.is_some() {
                        S::UnlockedItem
                    } else {
                        S::UnlockedItemInit
                    },
                    v,
                )
            }
            Self::ItemUnlockInitFinalize => (S::UnlockedItemInitFinalize, vec![]),
            Self::Character(c) => c.values(),
            Self::Guild(g) => g.values(),
            Self::UpgradeAdd { a, b } => (S::UpgradeAdd, vec![u(*a), u(*b)]),
            Self::UpgradeBegin { a, b, words } => (
                S::UpgradeBegin,
                vec![
                    u(*a),
                    u(*b),
                    Value::Array(words.iter().flat_map(|w| w.to_le_bytes()).collect()),
                ],
            ),
            Self::UpgradeCancel => (S::UpgradeCancel, vec![]),
            Self::UpgradeEnd => (S::UpgradeEnd, vec![]),
            Self::UpgradeRemove { value } => (S::UpgradeRemove, vec![u(*value)]),
            Self::UpdateInstance { instance } => (S::UpdateInstance, vec![u(*instance)]),
            Self::UpdateSummary { a, b, c } => (S::UpdateSummary, vec![u(*a), u(*b), u(*c)]),
            Self::BundleItem { inventory, item } => {
                (S::InventorySetBundleItem, vec![u(*inventory), u(*item)])
            }
            Self::GameError { value, error } => (S::ErrorResponse, vec![u(*value), u(*error)]),
            Self::GameDisconnect { reason } => (S::GameCmdDisconnect, vec![u(*reason)]),
            Self::SkillUnlocked { skill, silent } => {
                (S::UnlockedSkill, vec![u(*skill), u(*silent)])
            }
            Self::ChallengeMissionReward { values } => (
                S::ChallengeMissionReward,
                values.iter().map(|&v| u(v)).collect(),
            ),
            Self::FactionMax { faction, max } => (faction.opcode(), vec![u(*max)]),
            Self::VanquishStatus { killed, active } => {
                (S::VanquishStatus, vec![u(*killed), u(*active)])
            }
            Self::GadgetClassInvisible { class } => (S::ClassInvisible, vec![u(*class)]),
            Self::GadgetConfirmQuery { agent, text: t } => {
                (S::ConfirmQuery, vec![u(*agent), text(&t.0)])
            }
            Self::GadgetLaunchBegin { agent } => (S::LaunchBegin, vec![u(*agent)]),
            Self::PropColor { tag, color } => (S::PropColor, vec![u(*tag), u(*color)]),
            Self::PropTeam { tag, team } => (S::PropTeam, vec![u(*tag), u(*team)]),
            Self::GadgetColor { agent, color } => (S::SetColor, vec![u(*agent), u(*color)]),
            Self::GadgetTeam { agent, team } => (S::SetTeam, vec![u(*agent), u(*team)]),
            Self::GadgetState { agent, state } => (S::State, vec![u(*agent), u(*state)]),
        }
    }

    /// An error or disconnect report (`444`, `470`, `440`, `483`, `10`, `11`), which
    /// `eden-link` logs as a warning.
    #[must_use]
    pub const fn is_error(&self) -> bool {
        matches!(
            self,
            Self::PartyError { .. }
                | Self::RedirectCancelError { .. }
                | Self::BattleRegisterError { .. }
                | Self::SelectError { .. }
                | Self::GameError { .. }
                | Self::GameDisconnect { .. }
        )
    }
}

/// One `{u32 max}` faction-cap message.
fn faction(r: &mut Reader<'_, '_>, faction: FactionPoints) -> Result<MiscMessage, TypedError> {
    Ok(MiscMessage::FactionMax {
        faction,
        max: r.u32()?,
    })
}

/// `N` integer fields in a row, each widened to `u32`.
fn ints<const N: usize>(r: &mut Reader<'_, '_>) -> Result<[u32; N], TypedError> {
    let mut out = [0; N];
    for v in &mut out {
        *v = r.u32()?;
    }
    Ok(out)
}

/// An array of `u32`s of at most `max` elements.
fn words32(r: &mut Reader<'_, '_>, max: usize) -> Result<Vec<u32>, TypedError> {
    match r.next()? {
        Field::Array {
            elements,
            element_bytes: 4,
            ..
        } if elements.len() <= max.saturating_mul(4) => Ok(elements
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| u32::from_le_bytes(*c))
            .collect()),
        _ => Err(r.shape()),
    }
}

/// An array of `u16`s (`shift` 1) of at most `max` elements.
fn words16(r: &mut Reader<'_, '_>, max: usize) -> Result<Vec<u16>, TypedError> {
    match r.next()? {
        Field::Array {
            elements,
            element_bytes: 2,
            ..
        } if elements.len() <= max.saturating_mul(2) => Ok(elements
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .collect()),
        _ => Err(r.shape()),
    }
}

mod character;
mod guild;

pub use character::{
    ATTRIB_WORDS, CharacterMisc, CharacterSignal, HERO_LIST_MAX, HeroListEntry, PREFS_BYTES,
    SERVICE_FEE_WORDS, ShakeAt, TransactionEvent, WordList,
};
pub use guild::{GuildCape, GuildData, GuildKey, GuildMisc, GuildStat, MemberUpdate};

#[cfg(test)]
pub(super) mod tests;
