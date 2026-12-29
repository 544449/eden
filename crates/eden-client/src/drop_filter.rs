//! GWToolbox's "Block the following item drops" (`ItemDrops`): ground
//! items hidden by rarity, apart for the drops you may pick up and those
//! reserved for a party member. A hidden drop is not in the drawn set (no
//! model, no name tag, no target), as GWToolbox blocks its `AgentAdd`.
//!
//! | GWToolbox (`Modules/ItemDrops.cpp`, `origin/dev` `090f4ef59`) | Here |
//! |---|---|
//! | `OnAgentAdd` (`:368-397`): `can_pick_up = owner == 0 \|\| owner == me`, the owner from `StoC 309` (the item owner update) | [`hidden`] |
//! | `WantToHide` (`:232-296`): never a bundle, a quest item or a minipet; never a key or trophy of value 0; yours: `dont_hide_for_player`, then `hide_player_<rarity>`; else `dont_hide_for_party`, then `hide_party_<rarity>` | [`hidden`] |
//! | `WantToHide` (`:286-345`): `always_hide_for_player` before `dont_hide_for_player`, `always_hide_for_party` before `dont_hide_for_party` | [`hidden`]'s [`DropLists`] |
//! | `default_dont_hide_for_player` / `_for_party` (`:102-208`), by model id | [`KEEP_YOURS`], [`KEEP_PARTY`] (ids from GWCA `ItemIDs.h`, names `MAP_ENTRY`'s) |
//! | The four lists' editors (`DrawSettingsInternal` 706–827: "Don't hide items for you / for party members", "Always hide items for you / for party members" with model ids; "Restore defaults", "Clear all") | `qol::lists::ListId::{DropsKeepYours, DropsKeepParty, DropsHideYours, DropsHideParty}` |
//! | `GetRarity` (`Utils/ToolboxUtils.cpp:571-579`): flags `0x10` green, `0x40_0000` purple, `0x2_0000` gold, the composed name's `0xA3F` blue, else white | [`Rarity::of`] |
//! | Settings (`DrawSettingsInternal`, `:572-584`), all default off (`ItemDrops.h:21-30`) | [`DropRules`] |
//!
//! # Where Eden differs
//!
//! - **Blue is the composer's blue bit, not the name's first unit.** The
//!   `0xA3F` GWToolbox reads is the `0x93f` `ItemEnhance` template
//!   the coded name wraps a name in when the composer set that bit
//!   (`inventory::naming`); [`DropDetail::blue`] is
//!   `inventory::naming::enhanced` over the high detail's codes (as
//!   `qol::drops::Rarity::of`). Before the high detail an item
//!   has no composed name, so it is white, as in GWToolbox.
//! - **Decided once, at the first sighting** (as GWToolbox's
//!   `OnAgentAdd`, which blocks the packet): the session world
//!   (`eden-cli` `session_world.rs` `drop_filtered`) keeps each drawn drop
//!   agent's decision while it stays, so a setting changed later, or an
//!   owner (`309`) that arrives after the agent, moves no drop already seen.
//!   The Options Drops page's "Spawn all blocked items (n)" draws every
//!   blocked drop again (`SpawnSuppressedItems`); a map load forgets them
//!   (`OnMapLoad`). The first sighting is the first frame the agent is drawn
//!   with its item data (GWToolbox reads the item at `AgentAdd`); an agent
//!   without it is drawn until it has it.
//! - The four model-id lists are Options list tables (Name, Model ID), in
//!   the order added (GWToolbox's `std::map` shows them by id and refuses
//!   an id already listed; a repeated row here changes nothing). "Clear
//!   all" is the always lists' "Reset to defaults" (their default is
//!   empty).
//!
//! Source: rules and lists transcribed from GWToolbox++ (MIT); model ids
//! from GWCA `Include/GWCA/Constants/ItemIDs.h`.

use crate::inventory::ItemData;

/// `ItemType::Bundle` (`Flag_RepairKit`).
pub const TYPE_BUNDLE: u8 = 6;
/// `ItemType::Key`.
pub const TYPE_KEY: u8 = 18;
/// `ItemType::Quest_Item`.
pub const TYPE_QUEST_ITEM: u8 = 21;
/// `ItemType::Trophy`.
pub const TYPE_TROPHY: u8 = 30;
/// `ItemType::Minipet`.
pub const TYPE_MINIPET: u8 = 34;

/// GWToolbox `GetRarity`'s flag bits.
pub mod flag {
    /// Green.
    pub const GREEN: u32 = 0x10;
    /// Purple.
    pub const PURPLE: u32 = 0x40_0000;
    /// Gold.
    pub const GOLD: u32 = 0x2_0000;
}

/// `default_dont_hide_for_player`, `(name, model id)` in its order
/// (weapons, rare items, crafting materials, consumables, rock candy, the
/// conset, lunar tokens, alcohol, summons, kits, lockpicks, scrolls, gold
/// coins; its second `LunarMonkey` is the map's one entry).
pub const KEEP_YOURS: &[(&str, u32)] = &[
    ("DSR", 32823),
    ("EternalBlade", 1045),
    ("VoltaicSpear", 2071),
    ("CrystallineSword", 399),
    ("ObsidianEdge", 1900),
    ("MiniDhuum", 32822),
    ("ArmbraceOfTruth", 21127),
    ("MargoniteGem", 21128),
    ("StygianGem", 21129),
    ("TitanGem", 21130),
    ("TormentGem", 21131),
    ("Diamond", 935),
    ("Ruby", 937),
    ("Sapphire", 938),
    ("GlobofEctoplasm", 930),
    ("ObsidianShard", 945),
    ("Cupcakes", 22269),
    ("Apples", 28431),
    ("Corns", 28432),
    ("Pies", 28436),
    ("Eggs", 22752),
    ("Warsupplies", 35121),
    ("SkalefinSoup", 17061),
    ("PahnaiSalad", 17062),
    ("Kabobs", 17060),
    ("PumpkinCookie", 28433),
    ("GRC", 31152),
    ("BRC", 31151),
    ("RRC", 31153),
    ("ConsEssence", 24859),
    ("ConsArmor", 24860),
    ("ConsGrail", 24861),
    ("LunarDragon", 29429),
    ("LunarHorse", 29431),
    ("LunarMonkey", 29433),
    ("LunarOx", 29426),
    ("LunarRabbit", 29428),
    ("LunarRat", 29425),
    ("LunarRooster", 29434),
    ("LunarSheep", 29432),
    ("LunarSnake", 29430),
    ("LunarTiger", 29427),
    ("LunarDog", 29435),
    ("LunarPig", 29424),
    ("Absinthe", 6367),
    ("AgedDwarvenAle", 24593),
    ("AgedHuntersAle", 31145),
    ("BottleOfJuniberryGin", 19172),
    ("BottleOfVabbianWine", 19173),
    ("Cider", 28435),
    ("DwarvenAle", 5585),
    ("Eggnog", 6375),
    ("FlaskOfFirewater", 2513),
    ("Grog", 30855),
    ("HuntersAle", 910),
    ("Keg", 31146),
    ("KrytanBrandy", 35124),
    ("Ricewine", 15477),
    ("ShamrockAle", 22190),
    ("SpikedEggnog", 6366),
    ("WitchsBrew", 6049),
    ("GhastlyStone", 32557),
    ("GakiSummon", 30960),
    ("TurtleSummon", 30966),
    ("TenguSummon", 30209),
    ("ImperialGuardSummon", 30210),
    ("WarhornSummon", 35126),
    ("IdentificationKit", 2989),
    ("IdentificationKit_Superior", 5899),
    ("SalvageKit", 2992),
    ("SalvageKit_Expert", 2991),
    ("SalvageKit_Superior", 5900),
    ("Lockpick", 22751),
    ("ResScrolls", 26501),
    ("GoldCoin", 2510),
];

/// `default_dont_hide_for_party`, `(name, model id)`.
pub const KEEP_PARTY: &[(&str, u32)] = &[
    ("EternalBlade", 1045),
    ("VoltaicSpear", 2071),
    ("MiniDhuum", 32822),
    ("CrystallineSword", 399),
    ("DSR", 32823),
    ("ObsidianEdge", 1900),
];

/// The model id column of the four lists (`qol::lists`: Name, Model ID).
const MODEL_COLUMN: usize = 1;

/// The four model-id lists `WantToHide` reads, from their Options tables.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DropLists {
    /// `dont_hide_for_player`.
    pub keep_yours: Vec<u32>,
    /// `dont_hide_for_party`.
    pub keep_party: Vec<u32>,
    /// `always_hide_for_player`.
    pub hide_yours: Vec<u32>,
    /// `always_hide_for_party`.
    pub hide_party: Vec<u32>,
}

impl Default for DropLists {
    /// GWToolbox's defaults (the always lists empty).
    fn default() -> Self {
        let ids = |list: &[(&str, u32)]| list.iter().map(|&(_, id)| id).collect();
        Self {
            keep_yours: ids(KEEP_YOURS),
            keep_party: ids(KEEP_PARTY),
            hide_yours: Vec::new(),
            hide_party: Vec::new(),
        }
    }
}

impl DropLists {
    /// The model ids of `lists`' four tables (a row of model 0 matches
    /// nothing: GWToolbox adds none).
    #[must_use]
    pub fn of(lists: &crate::qol::lists::Lists) -> Self {
        use crate::qol::lists::ListId;
        let ids = |id| {
            lists
                .get(id)
                .iter()
                .filter_map(|r| u32::try_from(crate::qol::lists::number_at(r, MODEL_COLUMN)).ok())
                .filter(|&m| m != 0)
                .collect()
        };
        Self {
            keep_yours: ids(ListId::DropsKeepYours),
            keep_party: ids(ListId::DropsKeepParty),
            hide_yours: ids(ListId::DropsHideYours),
            hide_party: ids(ListId::DropsHideParty),
        }
    }

    /// Whether an always list holds a model (then a drop may hide with
    /// every switch off).
    #[must_use]
    pub fn hides_any(&self) -> bool {
        !self.hide_yours.is_empty() || !self.hide_party.is_empty()
    }
}

/// An item's rarity as `GetRarity` reads it (module docs).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rarity {
    /// White.
    White,
    /// Blue (`ItemEnhance`).
    Blue,
    /// Purple.
    Purple,
    /// Gold.
    Gold,
    /// Green.
    Green,
}

impl Rarity {
    /// `GetRarity`'s order: green, purple, gold by `flags`, then blue when
    /// the composed name is (`blue`), else white.
    #[must_use]
    pub const fn of(flags: u32, blue: bool) -> Self {
        if flags & flag::GREEN != 0 {
            Self::Green
        } else if flags & flag::PURPLE != 0 {
            Self::Purple
        } else if flags & flag::GOLD != 0 {
            Self::Gold
        } else if blue {
            Self::Blue
        } else {
            Self::White
        }
    }
}

/// What an item's high detail (`353`/`354`) adds to the rules.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DropDetail {
    /// The model id, for the default lists.
    pub model: u32,
    /// Whether its composed name is blue (`inventory::naming::enhanced`).
    pub blue: bool,
}

impl DropDetail {
    /// The detail of an item of `data` with high-detail `model` and `codes`.
    #[must_use]
    pub fn of(data: &ItemData, model: u32, codes: &[u32]) -> Self {
        Self {
            model,
            blue: crate::inventory::naming::enhanced(data.item_type, data.flags, codes),
        }
    }
}

/// The settings: per rarity, yours and the party's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "GWToolbox's own independent switches"
)]
pub struct DropRules {
    /// `hide_player_purple`.
    pub purple: bool,
    /// `hide_player_gold`.
    pub gold: bool,
    /// `hide_player_green`.
    pub green: bool,
    /// `hide_party_purple`.
    pub party_purple: bool,
    /// `hide_party_gold`.
    pub party_gold: bool,
    /// `hide_party_green`.
    pub party_green: bool,
    /// `hide_player_white`.
    pub white: bool,
    /// `hide_player_blue`.
    pub blue: bool,
    /// `hide_party_white`.
    pub party_white: bool,
    /// `hide_party_blue`.
    pub party_blue: bool,
}

impl DropRules {
    /// Whether any switch is on (off: nothing is looked at).
    #[must_use]
    pub const fn any(&self) -> bool {
        self.purple
            || self.gold
            || self.green
            || self.party_purple
            || self.party_gold
            || self.party_green
            || self.white
            || self.blue
            || self.party_white
            || self.party_blue
    }
}

/// `WantToHide(item, can_pick_up)` with `OnAgentAdd`'s `can_pick_up`:
/// `owner` the `309` reservation (`None` or `0`: none), `me` the controlled
/// agent, `detail` the item's high detail (`None` before it: no model id,
/// and white unless its flags say otherwise), `lists` the model-id lists.
#[must_use]
pub fn hidden(
    rules: &DropRules,
    lists: &DropLists,
    data: &ItemData,
    detail: Option<DropDetail>,
    owner: Option<u32>,
    me: Option<u32>,
) -> bool {
    match data.item_type {
        TYPE_BUNDLE | TYPE_QUEST_ITEM | TYPE_MINIPET => return false,
        TYPE_KEY | TYPE_TROPHY if data.value == 0 => return false,
        _ => {}
    }
    let owner = owner.filter(|&o| o != 0);
    let yours = owner.is_none() || owner == me;
    let listed = |list: &[u32]| detail.is_some_and(|d| list.contains(&d.model));
    let rarity = Rarity::of(data.flags, detail.is_some_and(|d| d.blue));
    if yours {
        if listed(&lists.hide_yours) {
            return true;
        }
        if listed(&lists.keep_yours) {
            return false;
        }
        return match rarity {
            Rarity::White => rules.white,
            Rarity::Blue => rules.blue,
            Rarity::Purple => rules.purple,
            Rarity::Gold => rules.gold,
            Rarity::Green => rules.green,
        };
    }
    if listed(&lists.hide_party) {
        return true;
    }
    if listed(&lists.keep_party) {
        return false;
    }
    match rarity {
        Rarity::White => rules.party_white,
        Rarity::Blue => rules.party_blue,
        Rarity::Purple => rules.party_purple,
        Rarity::Gold => rules.party_gold,
        Rarity::Green => rules.party_green,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(item_type: u8, value: u32, flags: u32) -> ItemData {
        ItemData {
            item_type,
            value,
            flags,
            ..ItemData::default()
        }
    }

    const AXE: u8 = 2;

    /// GWToolbox's default lists.
    fn lists() -> DropLists {
        DropLists::default()
    }

    /// The four lists come from their Options
    /// tables (GWToolbox's defaults there); an always list hides a model
    /// with every switch off and wins over a keep list, yours and the
    /// party's apart. **Fails if** a list is read from the wrong table, or
    /// the always lists are checked after the keep lists.
    #[test]
    fn the_model_lists_keep_and_always_hide() {
        use crate::qol::lists::{ListId, Lists};
        let mut tables = Lists::default();
        assert_eq!(DropLists::of(&tables), lists(), "the defaults agree");
        assert_eq!(lists().keep_yours.len(), 75);
        assert!(!lists().hides_any());
        let row = |name: &str, model: u32| vec![name.to_owned(), model.to_string()];
        tables.set(
            ListId::DropsHideYours,
            vec![row("Ecto", 930), row("none", 0)],
        );
        tables.set(ListId::DropsHideParty, vec![row("Bone", 921)]);
        tables.set(
            ListId::DropsKeepParty,
            vec![row("Bone", 921), row("Axe", 5)],
        );
        let edited = DropLists::of(&tables);
        assert_eq!(edited.hide_yours, [930], "model 0 dropped");
        assert_eq!(edited.hide_party, [921]);
        assert_eq!(edited.keep_party, [921, 5]);
        assert!(edited.hides_any());
        let off = DropRules::default();
        let me = Some(7);
        let plain = item(AXE, 100, 0);
        let ecto = Some(DropDetail::of(&plain, 930, &[]));
        let bone = Some(DropDetail::of(&plain, 921, &[]));
        let axe = Some(DropDetail::of(&plain, 5, &[]));
        assert!(
            hidden(&off, &edited, &plain, ecto, None, me),
            "always, on your keep list too"
        );
        assert!(
            !hidden(&off, &edited, &plain, ecto, Some(9), me),
            "yours only"
        );
        assert!(
            hidden(&off, &edited, &plain, bone, Some(9), me),
            "always beats keep"
        );
        assert!(
            !hidden(&off, &edited, &plain, bone, None, me),
            "the party's only"
        );
        let whites = DropRules {
            party_white: true,
            ..off
        };
        assert!(!hidden(&whites, &edited, &plain, axe, Some(9), me), "kept");
        assert!(
            hidden(&whites, &lists(), &plain, axe, Some(9), me),
            "not kept by default"
        );
        assert!(
            !hidden(&off, &edited, &plain, None, None, me),
            "no detail: no model"
        );
    }

    /// `WantToHide`: by rarity for your drops and for the party's, each with
    /// its own switch; off (GWToolbox's default) nothing is hidden. **Fails
    /// if** the yours/party split or a rarity bit is lost.
    #[test]
    fn drops_hide_by_rarity_yours_and_the_partys() {
        let gold = item(AXE, 100, flag::GOLD);
        let purple = item(AXE, 100, flag::PURPLE);
        let green = item(AXE, 100, flag::GREEN);
        let plain = item(AXE, 100, 0);
        let me = Some(7);
        let off = DropRules::default();
        assert!(!off.any());
        for d in [&gold, &purple, &green, &plain] {
            assert!(!hidden(&off, &lists(), d, None, None, me));
            assert!(!hidden(&off, &lists(), d, None, Some(9), me));
        }
        let yours = DropRules { gold: true, ..off };
        assert!(
            hidden(&yours, &lists(), &gold, None, None, me),
            "unreserved: yours"
        );
        assert!(
            hidden(&yours, &lists(), &gold, None, Some(7), me),
            "reserved for you"
        );
        assert!(
            !hidden(&yours, &lists(), &gold, None, Some(9), me),
            "a party member's"
        );
        assert!(!hidden(&yours, &lists(), &purple, None, None, me));
        assert!(
            !hidden(&yours, &lists(), &plain, None, None, me),
            "white: its own switch"
        );
        let party = DropRules {
            party_purple: true,
            party_green: true,
            ..off
        };
        assert!(hidden(&party, &lists(), &purple, None, Some(9), me));
        assert!(hidden(&party, &lists(), &green, None, Some(9), me));
        assert!(!hidden(&party, &lists(), &purple, None, None, me), "yours");
        // Green outranks the others (`GetRarity`'s order).
        let both = item(AXE, 100, flag::GREEN | flag::GOLD);
        assert_eq!(Rarity::of(both.flags, true), Rarity::Green);
        assert_eq!(Rarity::of(flag::PURPLE | flag::GOLD, true), Rarity::Purple);
        assert_eq!(Rarity::of(flag::GOLD, true), Rarity::Gold);
    }

    /// A model `m`'s detail, not blue.
    #[allow(
        clippy::unnecessary_wraps,
        reason = "the fixture's detail is an Option"
    )]
    fn listed(model: u32) -> Option<DropDetail> {
        Some(DropDetail { model, blue: false })
    }

    /// White and blue, yours and the party's, each under its
    /// own switch; blue is the composer's bit over the high detail
    /// (`naming::enhanced`: the name pre-process's flag `0x80_0000` writes a colour-2
    /// statement), and an item without its high detail is white, as
    /// GWToolbox's null name is. **Fails if** blue is not told from white, or
    /// a white or blue switch is lost.
    #[test]
    fn white_and_blue_drops_hide_by_the_composed_name() {
        const ENHANCED: u32 = 0x80_0000;
        let plain = item(AXE, 100, 0);
        let enhanced = item(AXE, 100, ENHANCED);
        let white = Some(DropDetail::of(&plain, 1, &[]));
        let blue = Some(DropDetail::of(&enhanced, 1, &[]));
        assert_eq!(blue.map(|d| d.blue), Some(true));
        assert_eq!(white.map(|d| d.blue), Some(false));
        let me = Some(7);
        let off = DropRules::default();
        let whites = DropRules { white: true, ..off };
        assert!(whites.any());
        assert!(hidden(&whites, &lists(), &plain, white, None, me));
        assert!(
            !hidden(&whites, &lists(), &enhanced, blue, None, me),
            "blue"
        );
        assert!(
            hidden(&whites, &lists(), &enhanced, None, None, me),
            "no high detail: white"
        );
        assert!(
            !hidden(&whites, &lists(), &plain, white, Some(9), me),
            "the party's"
        );
        let blues = DropRules { blue: true, ..off };
        assert!(hidden(&blues, &lists(), &enhanced, blue, None, me));
        assert!(!hidden(&blues, &lists(), &plain, white, None, me));
        let party = DropRules {
            party_white: true,
            party_blue: true,
            ..off
        };
        assert!(party.any());
        assert!(hidden(&party, &lists(), &plain, white, Some(9), me));
        assert!(hidden(&party, &lists(), &enhanced, blue, Some(9), me));
        assert!(
            !hidden(&party, &lists(), &enhanced, blue, None, me),
            "yours"
        );
    }

    /// Never a bundle, quest item or minipet; never a key or trophy of value
    /// 0; never a listed model. **Fails if** an exemption is lost.
    #[test]
    fn exempt_drops_are_never_hidden() {
        let all = DropRules {
            purple: true,
            gold: true,
            green: true,
            party_purple: true,
            party_gold: true,
            party_green: true,
            white: true,
            blue: true,
            party_white: true,
            party_blue: true,
        };
        let me = Some(7);
        for t in [TYPE_BUNDLE, TYPE_QUEST_ITEM, TYPE_MINIPET] {
            assert!(
                !hidden(&all, &lists(), &item(t, 100, flag::GOLD), None, None, me),
                "type {t}"
            );
        }
        for t in [TYPE_KEY, TYPE_TROPHY] {
            assert!(
                !hidden(&all, &lists(), &item(t, 0, flag::GOLD), None, None, me),
                "type {t}"
            );
            assert!(
                hidden(&all, &lists(), &item(t, 5, flag::GOLD), None, None, me),
                "type {t} valued"
            );
        }
        let dsr = item(AXE, 100, flag::GOLD);
        assert!(
            !hidden(&all, &lists(), &dsr, listed(32823), None, me),
            "yours: listed"
        );
        assert!(
            !hidden(&all, &lists(), &dsr, listed(32823), Some(9), me),
            "party: listed"
        );
        // An ecto is on your list only.
        let ecto = item(AXE, 100, flag::GOLD);
        assert!(!hidden(&all, &lists(), &ecto, listed(930), None, me));
        assert!(hidden(&all, &lists(), &ecto, listed(930), Some(9), me));
    }
}
