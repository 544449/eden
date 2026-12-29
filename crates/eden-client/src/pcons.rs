//! GWToolbox's Pcons window (`Pcons.cpp`, `PconsWindow.cpp`): the
//! consumables it watches, their counts, and the rules by which it uses one
//! by itself. **OURS** in Eden, and a **guarded automatic send**: a decision
//! here becomes `CtoS 126 UseItem` only with the master switch on (off at
//! every start, as GWToolbox's), the pcon enabled, and never in an outpost.
//!
//! | Here | GWToolbox (`origin/dev` `090f4ef59`) |
//! |---|---|
//! | [`Pcon`], [`Pcon::kind`], [`Pcon::threshold`], `Pcon::effect` | `PconsWindow::PconsWindow` `PconsWindow.cpp:286`–`:363` (the refillers: [`Refiller`]) |
//! | [`Pcon::points_per_use`] | `PconGeneric::PointsPerUse` `Pcons.cpp:648`, `PconCity` `:786`, `PconAlcohol` `:810` (`ToolboxUtils.cpp` `GetAlcoholPointsPerUse`, `gwdevhub_GWTB` `1969f73fb`), `PconLunar` `:837`, `PconScroll` `:890` |
//! | [`count`] | `Pcon::CheckInventory` `:534` (bags Backpack..Bag 2: `points × GetUses`) |
//! | [`PconsState::decide`] | `Pcon::Update` `:182`–`:235` and `AfterUsed` `:267`–`:298` |
//! | [`can_use_by_instance`] | `Pcon::CanUseByInstanceType` `:574` (explorable), `PconCity` `:748` (outpost) |
//! | [`can_use_by_effect`] | `PconGeneric` `:688` (the effect missing or under 1 s), `PconCons` `:708` (and the party loaded, every player alive), `PconCity` `:753`, `PconAlcohol` `:805` (drunk level ≤ 1), `PconLunar` `:858`, `PconScroll` `:863` |
//! | [`DEFAULT_DELAY_MS`], [`DEFAULT_LUNAR_DELAY_MS`] | `Pcon::pcons_delay = 5000`, `lunar_delay = 500` `:35`; sliders 100–5000 / 100–500 `PconsWindow.cpp:876`–`:880` |
//!
//! Against `upstream/dev` `e49e6ad6f`:
//!
//! | Here | GWToolbox |
//! |---|---|
//! | [`Pcon::Trifecta`], [`Pcon::Feast`] first in [`Pcon::ALL`] | `PconsWindow::PconsWindow`: a `PconCons` over Armor/Grail/Essence, a `PconGeneric` over the six festive effects (`9a8858c20`, `a7fb38426`, then `e9b099f5d` / `3aab63494`) |
//! | [`Pcon::Stalker`], [`Pcon::BirdsEye`], [`ItemMatch::File`] | `PconGeneric(…, ModelFileId{0x5EFED / 0x2595C}, {Seek_and_Destroy / Birds_Eye_View}, 5)`: one pcon for the plain and the Infinite item (`48c1790eb`, `9a26f4473`, `f314e65e3`, `e96b4d72c`) |
//! | the lowest-use item first; [`INFINITE_USES`] not counted down | `Pcon::CheckInventory` (`1d379ecc9`, `da7236545`) |
//! | [`can_use_by_effect`]: any effect not running; untimed runs | `PconGeneric::CanUseByEffect` (`48c1790eb`, `d54749f80`) |
//! | the pending effects ([`PENDING_MS`]) | `RecordEffectTrigger` / `IsEffectTriggerPending` / `RemoveAppliedEffectTriggers` (`11594c7d6` … `446124631`) |
//! | [`PconWorld::cinematic`], [`Completion::Cinematic`] | `Pcon::Update`'s `!GetIsInCinematic` (`47edca567`); `OnCinematic` + `disable_cons_on_cinematic` (default off, `f45b4ccf0`) |
//!
//! Eden's guards on top: **nothing in an outpost** — so the
//! City speedboost, whose GWToolbox rule is outpost-only, is counted and
//! shown but never used; the master switch is not saved; every use is one
//! decision with its reason ([`PconUse::reason`]).
//!
//! The item model ids and effect skill ids are GWCA's (`Constants/ItemIDs.h`,
//! `Skills.h`). The refill-only items are [`Refiller`] (one window cell each,
//! [`PconSlot`]). Not ported: the refillers' per-character enables, `/pcons`,
//! the drunk post effect (Eden draws none). The text and emote suppressions
//! ([`suppress`]). The Shift+click categories ([`category`]), the final
//! objectives' and final rooms' auto-disable ([`EliteArea`]), the lunar skills
//! kept off the effect monitor ([`effect::LUNAR_SKILLS`]). The outpost's "Low on
//! …" / "No more … items found" lines ([`PconsState::low_warnings`]). The
//! thresholds and the window's order are the Options list's
//! ([`order_from_rows`]); the uses are still decided in [`Pcon::ALL`]'s order
//! (GWToolbox updates its pcons in the window's order; Assumed: nothing turns on
//! it, each pcon keeping its own delay).
//!
//! Source: transcribed from GWToolbox++ `Pcons.{h,cpp}`,
//! `PconsWindow.{h,cpp}` (`origin/dev` `090f4ef59`; `upstream/dev`
//! `e49e6ad6f`) and GWCA's constants. The spirit radius is the client's.

// "Toggle Pcons per character".
pub mod by_character;
// The text and emote suppressions.
#[cfg(test)]
mod retail;
pub mod suppress;
// The refill-only items (`PconRefiller`).
pub mod refiller;
// Their names as the client writes them, from the items seen.
pub mod live_names;
#[cfg(test)]
mod tests;

pub use refiller::Refiller;

use crate::eden_text::EdenText;

/// `Pcon::pcons_delay`'s default, ms.
pub const DEFAULT_DELAY_MS: u32 = 5000;
/// `Pcon::lunar_delay`'s default, ms.
pub const DEFAULT_LUNAR_DELAY_MS: u32 = 500;
/// The delay sliders' minimum (`SliderInt(…, 100, …)`).
pub const DELAY_MIN_MS: u32 = 100;
/// The lunar delay slider's maximum.
pub const LUNAR_DELAY_MAX_MS: u32 = 500;
/// `Settings::items_per_row` (`PconsWindow.h` 25: 3;
/// `PconsWindow.cpp` 884 `SliderInt(…, 1, 18)`): default, min, max.
pub const ITEMS_PER_ROW: [u32; 3] = [3, 1, 18];
/// `Pcon::size`, px (`Pcons.cpp` 34: 46; `PconsWindow.cpp` 885
/// `DragFloat(…, 1.0, 10.0, 0.0)`, no maximum; **OURS**: 200).
pub const CELL_SIZE_PX: [u32; 3] = [46, 10, 200];
/// An effect with less than this left counts as gone (`GetTimeRemaining <
/// 1000`).
pub const EXPIRING_MS: u32 = 1000;
/// The highest drunk level at which alcohol is used (`GetAlcoholLevel <= 1`).
pub const ALCOHOL_REUSE_LEVEL: u8 = 1;

/// The item model ids the pcons match, labelled with GWCA's `ItemID` names.
pub mod item {
    /// `ConsEssence`.
    pub const ESSENCE: u32 = 24859;
    /// `ConsArmor`.
    pub const ARMOR: u32 = 24860;
    /// `ConsGrail`.
    pub const GRAIL: u32 = 24861;
    /// `RRC`.
    pub const RED_ROCK: u32 = 31153;
    /// `BRC`.
    pub const BLUE_ROCK: u32 = 31151;
    /// `GRC`.
    pub const GREEN_ROCK: u32 = 31152;
    /// `Eggs`.
    pub const GOLDEN_EGG: u32 = 22752;
    /// `Apples`.
    pub const CANDY_APPLE: u32 = 28431;
    /// `Corns`.
    pub const CANDY_CORN: u32 = 28432;
    /// `Cupcakes`.
    pub const CUPCAKE: u32 = 22269;
    /// `Pies`.
    pub const PUMPKIN_PIE: u32 = 28436;
    /// `Warsupplies`.
    pub const WAR_SUPPLIES: u32 = 35121;
    /// `Kabobs`.
    pub const KABOB: u32 = 17060;
    /// `SkalefinSoup`.
    pub const SKALEFIN_SOUP: u32 = 17061;
    /// `PahnaiSalad`.
    pub const PAHNAI_SALAD: u32 = 17062;
    /// `PconCity::PointsPerUse`'s eight.
    pub const CITY: [u32; 8] = [15528, 22644, 21492, 21812, 15479, 31150, 35125, 19170];
    /// `PconLunar::PointsPerUse`'s twelve (`LunarPig` … `LunarDog`).
    pub const LUNARS: [u32; 12] = [
        29424, 29425, 29426, 29427, 29428, 29429, 29430, 29431, 29432, 29433, 29434, 29435,
    ];
    /// `PconScroll::PointsPerUse`'s seven.
    pub const SCROLLS: [u32; 7] = [5853, 5595, 5594, 5976, 5975, 5611, 21233];
    /// `GetAlcoholPointsPerUse`'s one-point drinks (`Eggnog`, `DwarvenAle`,
    /// `HuntersAle`, `Absinthe`, `WitchsBrew`, `Ricewine`, `ShamrockAle`,
    /// `Cider`, `BottleOfJuniberryGin`, `BottleOfVabbianWine`, `ZehtukasJug`;
    /// `BattleIsleIcedTea` 36682, `a30a44e11`).
    pub const ALCOHOL_1: [u32; 12] = [
        6375, 5585, 910, 6367, 6049, 15477, 22190, 28435, 19172, 19173, 19171, 36682,
    ];
    /// …its five-point drinks (`Grog`, `SpikedEggnog`, `AgedDwarvenAle`,
    /// `AgedHuntersAle`, `FlaskOfFirewater`, `KrytanBrandy`, `Keg`).
    pub const ALCOHOL_5: [u32; 7] = [30855, 6366, 24593, 31145, 2513, 35124, 31146];
    /// `ConsTrifecta` (`9a8858c20`).
    pub const TRIFECTA: u32 = 38619;
    /// `ConsEmpoweringFeast` (`9a8858c20`).
    pub const EMPOWERING_FEAST: u32 = 38618;
}

/// The model file ids (the item's `model_file_id`, Eden's
/// `ItemData::file_id`) GWToolbox matches Stalker's Ration and Bird's Eye
/// Compass by, so one pcon takes the plain and the Infinite item
/// (`PconsWindow.cpp` `stalkers_ration_model_file_id`,
/// `birds_eye_compass_model_file_id`, `e96b4d72c` / `1d379ecc9`; GWCA's
/// `ItemID`s 38613 / 38615 and 38614 / 38616 are no longer read).
pub mod file {
    /// Stalker's Ration and Infinite Stalker's Ration.
    pub const STALKERS_RATION: u32 = 0x5EFED;
    /// Bird's Eye Compass and Infinite Bird's Eye Compass.
    pub const BIRDS_EYE_COMPASS: u32 = 0x2595C;
}

/// An item's uses per piece that GWToolbox reads as never used up
/// (`CheckInventory`: `remaining_uses(item) == 0xff` leaves the count).
pub const INFINITE_USES: u32 = 0xff;
/// How long a use's effects count as on their way (`Pcon::
/// IsEffectTriggerPending`: `TIMER_DIFF < 1000`), ms.
pub const PENDING_MS: u64 = 1000;

/// GWCA `SkillID`s of the pcons' effects (`Constants/Skills.h`).
pub mod effect {
    /// `Essence_of_Celerity_item_effect`.
    pub const ESSENCE: u32 = 2522;
    /// `Grail_of_Might_item_effect`.
    pub const GRAIL: u32 = 2521;
    /// `Armor_of_Salvation_item_effect`.
    pub const ARMOR: u32 = 2520;
    /// `Red_Rock_Candy_Rush`.
    pub const RED_ROCK: u32 = 2973;
    /// `Blue_Rock_Candy_Rush`.
    pub const BLUE_ROCK: u32 = 2971;
    /// `Green_Rock_Candy_Rush`.
    pub const GREEN_ROCK: u32 = 2972;
    /// `Golden_Egg_skill`.
    pub const GOLDEN_EGG: u32 = 1934;
    /// `Candy_Apple_skill`.
    pub const CANDY_APPLE: u32 = 2605;
    /// `Candy_Corn_skill`.
    pub const CANDY_CORN: u32 = 2604;
    /// `Birthday_Cupcake_skill`.
    pub const CUPCAKE: u32 = 1945;
    /// `Pie_Induced_Ecstasy`.
    pub const PUMPKIN_PIE: u32 = 2649;
    /// `Well_Supplied`.
    pub const WAR_SUPPLIES: u32 = 3174;
    /// `Drake_Skin`.
    pub const KABOB: u32 = 1680;
    /// `Skale_Vigor`.
    pub const SKALEFIN_SOUP: u32 = 1681;
    /// `Pahnai_Salad_item_effect`.
    pub const PAHNAI_SALAD: u32 = 1682;
    /// `Lunar_Blessing`.
    pub const LUNAR_BLESSING: u32 = 1926;
    /// `Lucky_Aura` (Assumed: GWCA's `SkillID` enum counts on from
    /// `Lunar_Blessing`).
    pub const LUCKY_AURA: u32 = 1927;
    /// `Spiritual_Possession` (as [`LUCKY_AURA`]).
    pub const SPIRITUAL_POSSESSION: u32 = 1928;
    /// The lunars' skills "Hide Spiritual Possession and
    /// Lucky Aura" keeps off the effect monitor (`suppress_lunar_skills`,
    /// `PconsWindow.cpp` `OnUIMessage` `kEffectAdd`, `OnAddExternalBond`).
    pub const LUNAR_SKILLS: [u32; 2] = [SPIRITUAL_POSSESSION, LUCKY_AURA];
    /// `Sugar_Rush_short`, `_medium`, `_long`, `Sugar_Jolt_short`, `_long`.
    pub const SUGAR: [u32; 5] = [1860, 1323, 1612, 1916, 1933];
    /// The insights `PconScroll::CanUseByEffect` waits on (Adventurer's,
    /// Berserker's, Hero's, Hunter's, Lightbringer's, Rampager's, Slayer's).
    pub const INSIGHTS: [u32; 7] = [857, 767, 765, 895, 1887, 894, 768];
    /// `Seek_and_Destroy` (Stalker's Ration, `48c1790eb`).
    pub const SEEK_AND_DESTROY: u32 = 3438;
    /// `Birds_Eye_View` (Bird's Eye Compass, `48c1790eb`).
    pub const BIRDS_EYE_VIEW: u32 = 3439;
    /// Heroes' Trifecta's effects (`PconsWindow.cpp`: Armor, Grail,
    /// Essence).
    pub const TRIFECTA: [u32; 3] = [ARMOR, GRAIL, ESSENCE];
    /// Empowering Feast's effects (War Supplies, Candy Apple, Candy
    /// Corn, Pumpkin Pie, Golden Egg, Birthday Cupcake).
    pub const FEAST: [u32; 6] = [
        WAR_SUPPLIES,
        CANDY_APPLE,
        CANDY_CORN,
        PUMPKIN_PIE,
        GOLDEN_EGG,
        CUPCAKE,
    ];
}

/// How a generic pcon knows its item (`PconGeneric::PointsPerUse`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemMatch {
    /// By `model_id`.
    Model(u32),
    /// By `model_file_id` (GWToolbox's `ModelFileId` pcons).
    File(u32),
}

/// A pcon's class (`Pcons.h`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// `PconGeneric`: one item, one effect.
    Generic,
    /// `PconCons`: generic, and the whole party alive.
    Cons,
    /// `PconAlcohol`.
    Alcohol,
    /// `PconLunar`: the lunar delay.
    Lunar,
    /// `PconCity`: outpost only (so never, in Eden).
    City,
    /// `PconScroll`.
    Scroll,
}

/// One pcon, in GWToolbox's order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum Pcon {
    /// "Essence of Celerity".
    Essence,
    /// "Grail of Might".
    Grail,
    /// "Armor of Salvation".
    Armor,
    /// "Red Rock Candy".
    RedRock,
    /// "Blue Rock Candy".
    BlueRock,
    /// "Green Rock Candy".
    GreenRock,
    /// "Golden Egg".
    Egg,
    /// "Candy Apple".
    Apple,
    /// "Candy Corn".
    Corn,
    /// "Birthday Cupcake".
    Cupcake,
    /// "Slice of Pumpkin Pie".
    Pie,
    /// "War Supplies".
    WarSupply,
    /// "Alcohol".
    Alcohol,
    /// "Lunar Fortunes".
    Lunars,
    /// "City speedboost".
    City,
    /// "Drake Kabob".
    Kabob,
    /// "Bowl of Skalefin Soup".
    Soup,
    /// "Pahnai Salad".
    Salad,
    /// "XP scroll".
    Scroll,
    // GWToolbox's later pcons, after the older ones so the saved
    // enable mask's bits keep their meaning; [`Pcon::ALL`] has GWToolbox's
    // order.
    /// "Heroes' Trifecta" (`9a8858c20`, a cons since `e9b099f5d`).
    Trifecta,
    /// "Empowering Feast" (`9a8858c20`, a generic since `3aab63494`).
    Feast,
    /// "Stalker's Ration", the Infinite one too (`48c1790eb`, `f314e65e3`,
    /// `e96b4d72c`).
    Stalker,
    /// "Bird's Eye Compass", the Infinite one too (`48c1790eb`,
    /// `9a26f4473`, `e96b4d72c`).
    BirdsEye,
}

/// How many pcons there are.
pub const COUNT: usize = 23;
/// Every pcon's [`Pcon::bit`].
pub const ALL_BITS: u32 = (1 << COUNT) - 1;

impl Pcon {
    /// Every one, in the window's order (`PconsWindow::PconsWindow`,
    /// `upstream/dev` `e49e6ad6f`).
    pub const ALL: [Self; COUNT] = [
        Self::Trifecta,
        Self::Feast,
        Self::Essence,
        Self::Grail,
        Self::Armor,
        Self::RedRock,
        Self::BlueRock,
        Self::GreenRock,
        Self::Egg,
        Self::Apple,
        Self::Corn,
        Self::Cupcake,
        Self::Pie,
        Self::WarSupply,
        Self::Alcohol,
        Self::Lunars,
        Self::City,
        Self::Kabob,
        Self::Soup,
        Self::Salad,
        Self::Stalker,
        Self::BirdsEye,
        Self::Scroll,
    ];

    /// Its bit in the saved enable mask.
    #[must_use]
    pub const fn bit(self) -> u32 {
        1 << (self as u32)
    }

    /// Its slot in the per-pcon arrays (its bit's position; not its place
    /// in [`Self::ALL`]).
    #[must_use]
    pub const fn index(self) -> usize {
        self as usize
    }

    /// GWToolbox's `ini` name (the log's).
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Essence => "essence",
            Self::Grail => "grail",
            Self::Armor => "armor",
            Self::RedRock => "redrock",
            Self::BlueRock => "bluerock",
            Self::GreenRock => "greenrock",
            Self::Egg => "egg",
            Self::Apple => "apple",
            Self::Corn => "corn",
            Self::Cupcake => "cupcake",
            Self::Pie => "pie",
            Self::WarSupply => "warsupply",
            Self::Alcohol => "alcohol",
            Self::Lunars => "lunars",
            Self::City => "city",
            Self::Kabob => "kabob",
            Self::Soup => "soup",
            Self::Salad => "salad",
            Self::Scroll => "scroll",
            Self::Trifecta => "trifecta",
            Self::Feast => "feast",
            Self::Stalker => "stalker",
            Self::BirdsEye => "birdseye",
        }
    }

    /// Its GWToolbox `chatname` (`PconsWindow.cpp`
    /// 286–363), the name the "Low on …" lines carry (English, as
    /// GWToolbox's).
    #[must_use]
    pub const fn chat_name(self) -> &'static str {
        match self {
            Self::Essence => "Essence of Celerity",
            Self::Grail => "Grail of Might",
            Self::Armor => "Armor of Salvation",
            Self::RedRock => "Red Rock Candy",
            Self::BlueRock => "Blue Rock Candy",
            Self::GreenRock => "Green Rock Candy",
            Self::Egg => "Golden Egg",
            Self::Apple => "Candy Apple",
            Self::Corn => "Candy Corn",
            Self::Cupcake => "Birthday Cupcake",
            Self::Pie => "Slice of Pumpkin Pie",
            Self::WarSupply => "War Supplies",
            Self::Alcohol => "Alcohol",
            Self::Lunars => "Lunar Fortunes",
            Self::City => "City speedboost",
            Self::Kabob => "Drake Kabob",
            Self::Soup => "Bowl of Skalefin Soup",
            Self::Salad => "Pahnai Salad",
            Self::Scroll => "XP scroll",
            Self::Trifecta => "Heroes' Trifecta",
            Self::Feast => "Empowering Feast",
            Self::Stalker => "Stalker's Ration",
            Self::BirdsEye => "Bird's Eye Compass",
        }
    }

    /// The item model file whose image is the pcon's
    /// icon (`Pcon::model_file_id`, drawn by `Pcon::GetTexture` as
    /// `Resources::GetItemImage(model_file_id)`; `PconsWindow.cpp` 298-374,
    /// `upstream/dev` `d67747b9b`).
    #[must_use]
    pub const fn model_file_id(self) -> u32 {
        match self {
            Self::Trifecta => 0x5EFEF,
            Self::Feast => 0x5EFEE,
            Self::Essence => 0x458A7,
            Self::Grail => 0x24BB,
            Self::Armor => 0x458A4,
            Self::RedRock => 0x45999,
            Self::BlueRock => 0x45998,
            Self::GreenRock => 0x499ED,
            Self::Egg => 0x458D4,
            Self::Apple => 0x52193,
            Self::Corn => 0x52196,
            Self::Cupcake => 0x47C34,
            Self::Pie => 0x521AE,
            Self::WarSupply => 0x5788F,
            Self::Alcohol => 0x252BD,
            Self::Lunars => 0x44C96,
            Self::City => 0x44CA0,
            Self::Kabob => 0x38467,
            Self::Soup => 0x3846A,
            Self::Salad => 0x3846D,
            Self::Stalker => file::STALKERS_RATION,
            Self::BirdsEye => file::BIRDS_EYE_COMPASS,
            Self::Scroll => 0x25970,
        }
    }

    /// The pcon whose [`Self::key`] is `key`.
    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.key() == key)
    }
}

/// The Options pcons list's rows (key, threshold) as the
/// window's order and each pcon's threshold (`PconsWindow.cpp` 894–946,
/// `settings.order` 811–837). The list holds each pcon once
/// (`crate::qol::lists::normalise`); a pcon it lacks follows in
/// [`Pcon::ALL`]'s order at its default.
#[must_use]
pub fn order_from_rows(rows: &[crate::qol::lists::Row]) -> Vec<(Pcon, u32)> {
    let mut out: Vec<(Pcon, u32)> = rows
        .iter()
        .filter_map(|r| {
            let pcon = Pcon::from_key(crate::qol::lists::text_at(r, 0))?;
            let threshold = u32::try_from(crate::qol::lists::number_at(r, 1)).unwrap_or(0);
            Some((pcon, threshold))
        })
        .collect();
    for p in Pcon::ALL {
        if !out.iter().any(|&(q, _)| q == p) {
            out.push((p, p.threshold()));
        }
    }
    out
}

/// One cell of the Pcons window: a pcon, or a refill-only item
/// ([`Refiller`]); GWToolbox keeps both in one list (`PconsWindow::pcons`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PconSlot {
    /// A pcon.
    Pcon(Pcon),
    /// A refiller.
    Refiller(Refiller),
}

impl From<Pcon> for PconSlot {
    fn from(p: Pcon) -> Self {
        Self::Pcon(p)
    }
}

impl From<Refiller> for PconSlot {
    fn from(r: Refiller) -> Self {
        Self::Refiller(r)
    }
}

impl PconSlot {
    /// Every slot: the pcons then the refillers (GWToolbox's list).
    pub fn all() -> impl Iterator<Item = Self> {
        Pcon::ALL
            .into_iter()
            .map(Self::Pcon)
            .chain(Refiller::ALL.into_iter().map(Self::Refiller))
    }

    /// Its `ini` key (the Options list's).
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Pcon(p) => p.key(),
            Self::Refiller(r) => r.key(),
        }
    }

    /// The slot whose key is `key`.
    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        Pcon::from_key(key)
            .map(Self::Pcon)
            .or_else(|| Refiller::from_key(key).map(Self::Refiller))
    }

    /// Its `chat` name.
    #[must_use]
    pub const fn chat_name(self) -> &'static str {
        match self {
            Self::Pcon(p) => p.chat_name(),
            Self::Refiller(r) => r.chat_name(),
        }
    }

    /// Its label.
    #[must_use]
    pub const fn label(self) -> EdenText {
        match self {
            Self::Pcon(p) => p.label(),
            Self::Refiller(r) => r.label(),
        }
    }

    /// Its Options pcons list label: a pcon's abbreviation, a refiller's
    /// full name.
    #[must_use]
    pub const fn list_label(self) -> EdenText {
        match self {
            Self::Pcon(p) => p.label(),
            Self::Refiller(r) => r.name(),
        }
    }

    /// Its default threshold.
    #[must_use]
    pub const fn threshold(self) -> u32 {
        match self {
            Self::Pcon(p) => p.threshold(),
            Self::Refiller(r) => r.threshold(),
        }
    }

    /// Its icon's item model file (`None`: none named).
    #[must_use]
    pub const fn model_file_id(self) -> Option<u32> {
        match self {
            Self::Pcon(p) => Some(p.model_file_id()),
            Self::Refiller(r) => r.model_file_id(),
        }
    }

    /// Its default visible box (`visible = true`; a refiller's `false`).
    #[must_use]
    pub const fn visible_default(self) -> bool {
        matches!(self, Self::Pcon(_))
    }

    /// `PointsPerUse`.
    #[must_use]
    pub fn points_per_use(self, it: &PconItem) -> u32 {
        match self {
            Self::Pcon(p) => p.points_per_use(it),
            Self::Refiller(r) => r.points_per_use(it),
        }
    }

    /// The pcon, if it is one.
    #[must_use]
    pub const fn pcon(self) -> Option<Pcon> {
        match self {
            Self::Pcon(p) => Some(p),
            Self::Refiller(_) => None,
        }
    }
}

/// The window's cells from the Options pcons list's rows, each with its
/// threshold and visible box, in the rows' order; a slot the rows lack
/// follows at its defaults (as [`order_from_rows`]).
#[must_use]
pub fn slots_from_rows(rows: &[crate::qol::lists::Row]) -> Vec<(PconSlot, u32, bool)> {
    use crate::qol::lists::{number_at, on_at, text_at};
    let mut out: Vec<(PconSlot, u32, bool)> = Vec::new();
    for r in rows {
        let Some(slot) = PconSlot::from_key(text_at(r, 0)) else {
            continue;
        };
        if out.iter().any(|&(s, _, _)| s == slot) {
            continue;
        }
        let threshold = u32::try_from(number_at(r, 1)).unwrap_or(0);
        let visible = if r.len() > 2 {
            on_at(r, 2)
        } else {
            slot.visible_default()
        };
        out.push((slot, threshold, visible));
    }
    for s in PconSlot::all() {
        if !out.iter().any(|&(q, _, _)| q == s) {
            out.push((s, s.threshold(), s.visible_default()));
        }
    }
    out
}

/// The pcons whose Options row has its visible box off (`Pcon::visible`,
/// `PconsWindow.cpp` 928), as [`Pcon::bit`]s: not drawn in the window
/// (`PconsWindow::Draw` 650) and not refilled (`UpdateRefill`'s
/// `!IsVisible()`); still used.
#[must_use]
pub fn hidden_mask(rows: &[crate::qol::lists::Row]) -> u32 {
    rows.iter()
        .filter(|r| r.len() > 2 && !crate::qol::lists::on_at(r, 2))
        .filter_map(|r| Pcon::from_key(crate::qol::lists::text_at(r, 0)))
        .fold(0, |m, p| m | p.bit())
}

impl Pcon {
    /// Its GWToolbox abbreviation (the slot's label while no item gives the
    /// icon).
    #[must_use]
    pub const fn label(self) -> EdenText {
        match self {
            Self::Essence => EdenText::PconEssence,
            Self::Grail => EdenText::PconGrail,
            Self::Armor => EdenText::PconArmor,
            Self::RedRock => EdenText::PconRedRock,
            Self::BlueRock => EdenText::PconBlueRock,
            Self::GreenRock => EdenText::PconGreenRock,
            Self::Egg => EdenText::PconEgg,
            Self::Apple => EdenText::PconApple,
            Self::Corn => EdenText::PconCorn,
            Self::Cupcake => EdenText::PconCupcake,
            Self::Pie => EdenText::PconPie,
            Self::WarSupply => EdenText::PconWarSupply,
            Self::Alcohol => EdenText::PconAlcohol,
            Self::Lunars => EdenText::PconLunars,
            Self::City => EdenText::PconCity,
            Self::Kabob => EdenText::PconKabob,
            Self::Soup => EdenText::PconSoup,
            Self::Salad => EdenText::PconSalad,
            Self::Scroll => EdenText::PconScroll,
            Self::Trifecta => EdenText::PconTrifecta,
            Self::Feast => EdenText::PconFeast,
            Self::Stalker => EdenText::PconStalker,
            Self::BirdsEye => EdenText::PconBirdsEye,
        }
    }

    /// Its class.
    #[must_use]
    pub const fn kind(self) -> Kind {
        match self {
            Self::Essence | Self::Grail | Self::Armor | Self::Trifecta => Kind::Cons,
            Self::Alcohol => Kind::Alcohol,
            Self::Lunars => Kind::Lunar,
            Self::City => Kind::City,
            Self::Scroll => Kind::Scroll,
            _ => Kind::Generic,
        }
    }

    /// The count under which the window's number turns yellow.
    #[must_use]
    pub const fn threshold(self) -> u32 {
        match self {
            Self::Essence
            | Self::Grail
            | Self::Armor
            | Self::RedRock
            | Self::Trifecta
            | Self::Feast
            | Self::Stalker
            | Self::BirdsEye => 5,
            Self::GreenRock => 15,
            Self::Egg | Self::WarSupply | Self::City | Self::Scroll => 20,
            _ => 10,
        }
    }

    /// A generic pcon's item and its effects (`PconGeneric`'s `itemID` or
    /// `model_file_id`, and `effectIDs`, a list since `d54749f80`).
    #[must_use]
    pub const fn generic(self) -> Option<(ItemMatch, &'static [u32])> {
        use ItemMatch::{File, Model};
        Some(match self {
            Self::Trifecta => (Model(item::TRIFECTA), &effect::TRIFECTA),
            Self::Feast => (Model(item::EMPOWERING_FEAST), &effect::FEAST),
            Self::Essence => (Model(item::ESSENCE), &[effect::ESSENCE]),
            Self::Grail => (Model(item::GRAIL), &[effect::GRAIL]),
            Self::Armor => (Model(item::ARMOR), &[effect::ARMOR]),
            Self::RedRock => (Model(item::RED_ROCK), &[effect::RED_ROCK]),
            Self::BlueRock => (Model(item::BLUE_ROCK), &[effect::BLUE_ROCK]),
            Self::GreenRock => (Model(item::GREEN_ROCK), &[effect::GREEN_ROCK]),
            Self::Egg => (Model(item::GOLDEN_EGG), &[effect::GOLDEN_EGG]),
            Self::Apple => (Model(item::CANDY_APPLE), &[effect::CANDY_APPLE]),
            Self::Corn => (Model(item::CANDY_CORN), &[effect::CANDY_CORN]),
            Self::Cupcake => (Model(item::CUPCAKE), &[effect::CUPCAKE]),
            Self::Pie => (Model(item::PUMPKIN_PIE), &[effect::PUMPKIN_PIE]),
            Self::WarSupply => (Model(item::WAR_SUPPLIES), &[effect::WAR_SUPPLIES]),
            Self::Kabob => (Model(item::KABOB), &[effect::KABOB]),
            Self::Soup => (Model(item::SKALEFIN_SOUP), &[effect::SKALEFIN_SOUP]),
            Self::Salad => (Model(item::PAHNAI_SALAD), &[effect::PAHNAI_SALAD]),
            Self::Stalker => (File(file::STALKERS_RATION), &[effect::SEEK_AND_DESTROY]),
            Self::BirdsEye => (File(file::BIRDS_EYE_COMPASS), &[effect::BIRDS_EYE_VIEW]),
            Self::Alcohol | Self::Lunars | Self::City | Self::Scroll => return None,
        })
    }

    /// Whether it knows its item by the model file id (GWToolbox's
    /// `model_file_id` pcons, which use their lowest-use item first).
    #[must_use]
    pub const fn by_file(self) -> bool {
        matches!(self.generic(), Some((ItemMatch::File(_), _)))
    }

    /// `PointsPerUse(item)`: what one use of `it` is worth to this pcon (0:
    /// not this pcon's).
    #[must_use]
    pub fn points_per_use(self, it: &PconItem) -> u32 {
        let model = it.model;
        let one = |set: &[u32]| u32::from(set.contains(&model));
        match self.kind() {
            Kind::Generic | Kind::Cons => self.generic().map_or(0, |(m, _)| {
                u32::from(match m {
                    ItemMatch::Model(id) => id == model,
                    ItemMatch::File(id) => id == it.file,
                })
            }),
            Kind::City => one(&item::CITY),
            Kind::Lunar => one(&item::LUNARS),
            Kind::Scroll => one(&item::SCROLLS),
            Kind::Alcohol => {
                const FIVE: u32 = 5;
                if item::ALCOHOL_1.contains(&model) {
                    1
                } else if item::ALCOHOL_5.contains(&model) {
                    FIVE
                } else {
                    0
                }
            }
        }
    }
}

/// The instance type (`GW::Constants::InstanceType`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Instance {
    /// An outpost.
    Outpost,
    /// An explorable area.
    Explorable,
    /// Loading.
    Loading,
}

/// One carried item, bag then slot order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PconItem {
    /// The item id.
    pub item: u32,
    /// GWCA's `model_id`.
    pub model: u32,
    /// GWCA's `model_file_id` (Eden's `ItemData::file_id`).
    pub file: u32,
    /// The stack's `quantity`.
    pub quantity: u32,
    /// `GetUses` (the uses per piece × `quantity`).
    pub uses: u32,
}

impl PconItem {
    /// `remaining_uses` (`Pcons.cpp` `CheckInventory`): the uses per piece,
    /// 0 for an empty stack.
    #[must_use]
    pub const fn uses_per_piece(&self) -> u32 {
        match self.uses.checked_div(self.quantity) {
            Some(per) => per,
            None => 0,
        }
    }
}

/// The controlled character.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Player {
    /// `GetIsDead`.
    pub dead: bool,
    /// `move_x` or `move_y` non-zero (the City rule).
    pub moving: bool,
}

/// What a decision reads of the world this frame.
#[derive(Clone, Copy, Debug)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "the world's independent facts"
)]
pub struct PconWorld<'a> {
    /// `GW::Map::GetMapID`.
    pub map: Option<u32>,
    /// The instance type.
    pub instance: Instance,
    /// `GW::Map::GetIsObserving`.
    pub observing: bool,
    /// `GW::Map::GetIsInCinematic`: no use while one plays (`47edca567`).
    pub cinematic: bool,
    /// The controlled character, if there is one.
    pub player: Option<Player>,
    /// The player's effects: skill and ms left (`None`: untimed, read as
    /// GWToolbox's `GetTimeRemaining` of a zero duration, under 1 s).
    pub effects: &'a [(u32, Option<u32>)],
    /// `GW::PartyMgr::GetIsPartyLoaded`.
    pub party_loaded: bool,
    /// Every player in the instance has an agent and none is dead
    /// (`PconCons::CanUseByEffect`'s loop).
    pub players_alive: bool,
    /// `AlcoholWidget::GetAlcoholLevel` (`crate::alcohol`).
    pub alcohol_level: u8,
    /// The carried items (bags Backpack..Bag 2), bag then slot order.
    pub items: &'a [PconItem],
}

/// `CheckInventory`'s count: the points of every matching item.
#[must_use]
pub fn count(pcon: impl Into<PconSlot>, items: &[PconItem]) -> u32 {
    let pcon = pcon.into();
    items.iter().fold(0u32, |n, i| {
        n.saturating_add(pcon.points_per_use(i).saturating_mul(i.uses))
    })
}

/// `Pcon::UpdateRefill`'s choice (`Pcons.cpp` 456–548,
/// `refill_if_below_threshold`): with `carried` worth fewer points than
/// `threshold`, the storage stack to bring into the bags and how many of
/// it — the points still needed over the stack's points per piece, rounded
/// up, at most the stack — preferring a model already carried
/// (`GetPrioritizedModelIdsFromInventory`), else the first in storage
/// order; `None` when nothing is needed or stored.
#[must_use]
pub fn refill_take(
    pcon: impl Into<PconSlot>,
    threshold: u32,
    carried: &[PconItem],
    storage: &[PconItem],
) -> Option<(u32, u32)> {
    let pcon = pcon.into();
    let needed = threshold
        .checked_sub(count(pcon, carried))
        .filter(|&n| n > 0)?;
    let per_piece = |s: &PconItem| pcon.points_per_use(s).saturating_mul(s.uses_per_piece());
    let mut models: Vec<u32> = Vec::new();
    for c in carried.iter().filter(|c| pcon.points_per_use(c) > 0) {
        if !models.contains(&c.model) {
            models.push(c.model);
        }
    }
    let take = |s: &PconItem| {
        let per = per_piece(s);
        (per > 0 && s.quantity > 0).then(|| (s.item, needed.div_ceil(per).min(s.quantity)))
    };
    models
        .iter()
        .find_map(|&m| storage.iter().filter(|s| s.model == m).find_map(take))
        .or_else(|| storage.iter().find_map(take))
}

/// `CanUseByInstanceType`.
#[must_use]
pub fn can_use_by_instance(pcon: Pcon, instance: Instance) -> bool {
    match pcon.kind() {
        Kind::City => instance == Instance::Outpost,
        _ => instance == Instance::Explorable,
    }
}

/// An effect's ms left, an untimed one as 0.
fn left(e: Option<u32>) -> u32 {
    e.unwrap_or(0)
}

/// `CanUseByEffect`.
#[must_use]
pub fn can_use_by_effect(pcon: Pcon, w: &PconWorld<'_>) -> bool {
    let Some(player) = w.player else {
        return false;
    };
    let running = |skills: &[u32]| {
        w.effects
            .iter()
            .any(|&(s, ms)| skills.contains(&s) && left(ms) >= EXPIRING_MS)
    };
    match pcon.kind() {
        Kind::Generic | Kind::Cons => {
            let Some((_, effects)) = pcon.generic() else {
                return false;
            };
            // (`48c1790eb`, `d54749f80`): usable while any of its
            // effects is not running; an untimed one (`duration == 0`) runs.
            let on = |skill: u32| {
                w.effects
                    .iter()
                    .any(|&(s, ms)| s == skill && ms.is_none_or(|ms| ms >= EXPIRING_MS))
            };
            let generic = effects.iter().any(|&s| !on(s));
            generic && (pcon.kind() == Kind::Generic || (w.party_loaded && w.players_alive))
        }
        Kind::Alcohol => w.alcohol_level <= ALCOHOL_REUSE_LEVEL,
        Kind::Lunar => !w.effects.iter().any(|&(s, _)| s == effect::LUNAR_BLESSING),
        Kind::City => player.moving && !running(&effect::SUGAR),
        Kind::Scroll => !running(&effect::INSIGHTS),
    }
}

/// One use decided: send `CtoS 126 UseItem(item)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PconUse {
    /// The pcon.
    pub pcon: Pcon,
    /// The item to use.
    pub item: u32,
    /// Why, for the log.
    pub reason: &'static str,
}

/// What [`PconsState::decide`] did for one pcon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PconEvent {
    /// Use an item.
    Use(PconUse),
    /// That was the last one (`"Just used the last %s"`); disabled when
    /// `disable_when_not_found`.
    Last(Pcon),
    /// It should have been used and none was found (`"Cannot find %s"`, once
    /// per map); disabled when `disable_when_not_found`.
    Missing(Pcon),
}

/// The settings a decision reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PconSettings {
    /// `Pcon::pcons_delay`, ms.
    pub delay_ms: u32,
    /// `Pcon::lunar_delay`, ms.
    pub lunar_delay_ms: u32,
    /// `Pcon::disable_when_not_found` (default on).
    pub disable_when_not_found: bool,
}

impl Default for PconSettings {
    fn default() -> Self {
        Self {
            delay_ms: DEFAULT_DELAY_MS,
            lunar_delay_ms: DEFAULT_LUNAR_DELAY_MS,
            disable_when_not_found: true,
        }
    }
}

/// A completion that turns the pcons off (GWToolbox's `UIMessage`s).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Completion {
    /// GWCA's `kVanquishComplete`: `StoC 251 VanquishMission`.
    Vanquish,
    /// GWCA's `kDungeonComplete`: `StoC 108 DungeonReward`.
    Dungeon,
    /// GWCA's `kMissionComplete`: `StoC 151
    /// MissionRewardMedalFinalize`.
    Mission,
    /// (`f45b4ccf0`, `PconsWindow::OnCinematic`): GWCA's
    /// `CinematicPlay` with `play` non-zero, Eden's `256 ActivateChain` with
    /// a non-zero chain (GWToolbox's auto skip
    /// reads the same message, `crate::qol::auto_sends::skips_cinematic`).
    Cinematic,
}

/// `PconsWindow::Settings::disable_cons_on_{vanquish,dungeon,mission}_completion`
/// (`PconsWindow.h:33`–`:35`, each default on).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools, reason = "the completion switches")]
pub struct CompletionSettings {
    /// On a vanquish.
    pub vanquish: bool,
    /// On a dungeon.
    pub dungeon: bool,
    /// On a mission.
    pub mission: bool,
    /// On a cinematic's start (`disable_cons_on_cinematic`, default
    /// **off**, `PconsWindow.h`).
    pub cinematic: bool,
}

impl Default for CompletionSettings {
    fn default() -> Self {
        Self {
            vanquish: true,
            dungeon: true,
            mission: true,
            cinematic: false,
        }
    }
}

/// The window's state: the master switch, the enables, each pcon's timer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PconsState {
    /// `PconsWindow`'s `enabled`: off at every start (not saved).
    master: bool,
    /// The enable mask ([`Pcon::bit`]).
    enabled: u32,
    /// `Pcon::timer`: the last use, ms (construction time at first).
    last_use: [u64; COUNT],
    /// The map a "Cannot find" was last reported on, per pcon.
    missing_on: [Option<(Option<u32>, Instance)>; COUNT],
    /// `pcon_quantity_checked`, as the map and count
    /// it was checked at.
    checked: [Option<(Option<u32>, u32)>; COUNT],
    /// `Pcon::effect_triggered_at` (shared by every pcon): each effect
    /// a use asked for, and when.
    pending: Vec<(u32, u64)>,
}

/// An outpost's count warning (`Pcon::Update`
/// 201–213).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LowWarning {
    /// `Log::Error("No more %s items found")`.
    NoMore(Pcon),
    /// `Log::Warning("Low on %s")`.
    Low(Pcon),
}

impl PconsState {
    /// The state at `now_ms` (`Pcon::timer = TIMER_INIT`): nothing is used
    /// before a delay has passed.
    #[must_use]
    pub const fn new(now_ms: u64, enabled: u32) -> Self {
        Self {
            master: false,
            enabled,
            last_use: [now_ms; COUNT],
            missing_on: [None; COUNT],
            checked: [None; COUNT],
            pending: Vec::new(),
        }
    }

    /// `IsEffectTriggerPending(skill)`: a use asked for it under
    /// [`PENDING_MS`] ago.
    fn pending(&self, skill: u32, now_ms: u64) -> bool {
        self.pending
            .iter()
            .any(|&(s, at)| s == skill && now_ms.saturating_sub(at) < PENDING_MS)
    }

    /// `RemoveAppliedEffectTriggers` (on `kEffectAdd` / `kEffectRenew`):
    /// an effect that has arrived is no longer on its way. Eden polls the
    /// effects, so "arrived" is "running" — untimed or 1 s and more left
    /// (Assumed equivalent: an added or renewed effect has its full time); an
    /// expired request goes too.
    fn clear_arrived(&mut self, now_ms: u64, effects: &[(u32, Option<u32>)]) {
        self.pending.retain(|&(skill, at)| {
            let arrived = effects
                .iter()
                .any(|&(s, ms)| s == skill && ms.is_none_or(|ms| ms >= EXPIRING_MS));
            !arrived && now_ms.saturating_sub(at) < PENDING_MS
        });
    }

    /// `Pcon::Update`'s count check (194–214), in
    /// `order` (the window's, each with its threshold): in an outpost, not
    /// observing, each pcon is checked once per map — again when its count
    /// changes (GWToolbox's `ItemUpdated` resets the check) — and an enabled
    /// one under the master switch warns at 0 ("No more …") or under its
    /// threshold ("Low on …"). Eden has no refill, so `!refilling` holds.
    pub fn low_warnings(&mut self, w: &PconWorld<'_>, order: &[(Pcon, u32)]) -> Vec<LowWarning> {
        let mut out = Vec::new();
        if w.instance != Instance::Outpost || w.observing {
            return out;
        }
        for &(pcon, threshold) in order {
            let quantity = count(pcon, w.items);
            let at = Some((w.map, quantity));
            let Some(checked) = self.checked.get_mut(pcon.index()) else {
                continue;
            };
            if *checked == at {
                continue;
            }
            *checked = at;
            if !(self.master && self.enabled(pcon)) {
                continue;
            }
            if quantity == 0 {
                out.push(LowWarning::NoMore(pcon));
            } else if quantity < threshold {
                out.push(LowWarning::Low(pcon));
            }
        }
        out
    }

    /// The master switch.
    #[must_use]
    pub const fn master(&self) -> bool {
        self.master
    }

    /// `PconsWindow::SetEnabled`.
    pub const fn set_master(&mut self, on: bool) {
        self.master = on;
    }

    /// A completion (`PconsWindow.cpp` `OnUIMessage` `:221`–`:232`): with the
    /// master switch on and that completion's setting on, the master switch
    /// goes off. `true` when it did. It only ever stops sends.
    pub const fn complete(&mut self, what: Completion, s: &CompletionSettings) -> bool {
        let on = match what {
            Completion::Vanquish => s.vanquish,
            Completion::Dungeon => s.dungeon,
            Completion::Mission => s.mission,
            Completion::Cinematic => s.cinematic,
        };
        let off = self.master && on;
        if off {
            self.master = false;
        }
        off
    }

    /// The enable mask (what is saved).
    #[must_use]
    pub const fn enabled_mask(&self) -> u32 {
        self.enabled
    }

    /// Replaces the mask (the saved one, at a load).
    pub const fn set_enabled_mask(&mut self, mask: u32) {
        self.enabled = mask;
    }

    /// `pcon`'s own enable.
    #[must_use]
    pub const fn enabled(&self, pcon: Pcon) -> bool {
        self.enabled & pcon.bit() != 0
    }

    /// `Pcon::SetEnabled`.
    pub const fn set_enabled(&mut self, pcon: Pcon, on: bool) {
        if on {
            self.enabled |= pcon.bit();
        } else {
            self.enabled &= !pcon.bit();
        }
    }

    /// Every pcon's `Pcon::Update` at `now_ms`: at most one use each, with
    /// its reason. Nothing without the master switch, in an outpost, while
    /// loading or observing, or while a cinematic plays.
    pub fn decide(&mut self, now_ms: u64, w: &PconWorld<'_>, s: &PconSettings) -> Vec<PconEvent> {
        let mut out = Vec::new();
        self.clear_arrived(now_ms, w.effects);
        if !self.master || w.observing || w.instance != Instance::Explorable || w.cinematic {
            // `maptype == Loading || GetIsObserving` returns (:194); the
            // outpost is Eden's guard; the use needs
            // `!GW::Map::GetIsInCinematic` (`47edca567`).
            return out;
        }
        for pcon in Pcon::ALL {
            if !self.enabled(pcon) {
                continue;
            }
            let delay = if pcon.kind() == Kind::Lunar {
                s.lunar_delay_ms
            } else {
                s.delay_ms
            };
            let i = pcon.index();
            let last = self.last_use.get(i).copied().unwrap_or(0);
            // `TIMER_DIFF(timer) > delay`.
            if now_ms.saturating_sub(last) <= u64::from(delay) {
                continue;
            }
            let alive = w.player.is_some_and(|p| !p.dead);
            // `PconGeneric::CanUseByEffect` first asks whether one of
            // its effects is still on its way from a use (any pcon's).
            let effects = pcon.generic().map_or(&[][..], |(_, fx)| fx);
            let on_its_way = effects.iter().any(|&f| self.pending(f, now_ms));
            if !(alive
                && can_use_by_instance(pcon, w.instance)
                && !on_its_way
                && can_use_by_effect(pcon, w))
            {
                continue;
            }
            // `CheckInventory(&used)`: the first matching item is used; GWToolbox
            // (`1d379ecc9`): a model-file pcon's lowest-use item first (a
            // stable sort, so bag order breaks ties).
            let mut found: Vec<&PconItem> = w
                .items
                .iter()
                .filter(|it| pcon.points_per_use(it) > 0)
                .collect();
            if pcon.by_file() {
                found.sort_by_key(|it| it.uses_per_piece());
            }
            if let Some(&it) = found.first() {
                if let Some(t) = self.last_use.get_mut(i) {
                    *t = now_ms;
                }
                // `RecordExpectedEffects`.
                for &f in effects {
                    self.pending.retain(|&(s, _)| s != f);
                    self.pending.push((f, now_ms));
                }
                out.push(PconEvent::Use(PconUse {
                    pcon,
                    item: it.item,
                    reason: reason(pcon),
                }));
                // (`1d379ecc9`): an item of 255 uses a piece is not used
                // up.
                let used = if it.uses_per_piece() == INFINITE_USES {
                    0
                } else {
                    pcon.points_per_use(it)
                };
                if count(pcon, w.items).saturating_sub(used) == 0 {
                    out.push(PconEvent::Last(pcon));
                    if s.disable_when_not_found {
                        self.set_enabled(pcon, false);
                    }
                }
            } else {
                if s.disable_when_not_found {
                    self.set_enabled(pcon, false);
                }
                let here = Some((w.map, w.instance));
                if let Some(m) = self.missing_on.get_mut(i)
                    && *m != here
                {
                    *m = here;
                    out.push(PconEvent::Missing(pcon));
                }
            }
        }
        out
    }
}

/// "Shift + Click toggles category"
/// (`shift_click_toggles_category`, `PconGeneric::OnButtonClick`): the pcons
/// that share `pcon`'s category, itself included, or `None` for a pcon in
/// none. GWToolbox lists the categories by model file id; its help names
/// them "Conset, Rock Candies, Kabob+Soup+Salad", taken here as Eden's
/// pcons (Assumed: its three id triples are these nine).
#[must_use]
pub fn category(pcon: Pcon) -> Option<&'static [Pcon]> {
    /// The three categories.
    const CATEGORIES: [&[Pcon]; 3] = [
        &[Pcon::Essence, Pcon::Grail, Pcon::Armor],
        &[Pcon::RedRock, Pcon::BlueRock, Pcon::GreenRock],
        &[Pcon::Kabob, Pcon::Soup, Pcon::Salad],
    ];
    CATEGORIES.into_iter().find(|c| c.contains(&pcon))
}

/// The spirit radius, the final room's reach: the client's. GWToolbox/GWCA
/// use 2512 (`Range::Spirit`).
pub const SPIRIT_RANGE: f32 = 2500.0;
/// How often the final room is checked
/// (`elite_area_check_timer`, 1000 ms).
pub const FINAL_ROOM_CHECK_MS: u64 = 1000;

/// `objectives_to_complete_by_map_id`: the objectives
/// (`188 QuestGoalComplete` ids) whose completion, all of them, turns the
/// pcons off in that map.
#[must_use]
pub fn final_objectives(map: Option<u32>) -> &'static [u32] {
    use crate::timers::objectives::elite::map as m;
    match map {
        // "Can be done in any order - check them all."
        Some(m::THE_FISSURE_OF_WOE) => &[309, 310, 311, 312, 313, 314, 315, 316, 317, 318, 319],
        Some(m::THE_DEEP) => &[421],
        Some(m::URGOZS_WARREN) => &[357],
        // "Only need to check for Nightman Cometh for Underworld."
        Some(m::THE_UNDERWORLD) => &[157],
        _ => &[],
    }
}

/// `final_room_location_by_map_id`: Kanaxai's rough place
/// in the Deep, the front of Urgoz's room in Urgoz's Warren.
#[must_use]
pub fn final_room(map: Option<u32>) -> Option<[f32; 2]> {
    use crate::timers::objectives::elite::map as m;
    match map {
        Some(m::THE_DEEP) => Some([30428.0, -5842.0]),
        Some(m::URGOZS_WARREN) => Some([-2800.0, 14316.0]),
        _ => None,
    }
}

/// The elite areas' auto-disable (`PconsWindow.cpp`
/// `CheckObjectivesCompleteAutoDisable`, `CheckBossRangeAutoDisable`,
/// `MapChanged`): at most once per map, the master switch goes off when the
/// map's final objectives are all done, or the player comes within
/// [`SPIRIT_RANGE`] of its final room. Only ever stops sends.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EliteArea {
    /// The map entered.
    map: Option<u32>,
    /// `objectives_complete`.
    done: Vec<u32>,
    /// `elite_area_disable_triggered`.
    triggered: bool,
    /// `elite_area_check_timer`.
    checked_at: Option<u64>,
}

impl EliteArea {
    /// `MapChanged`: a new map; the trigger is armed again and, for a map
    /// with final objectives, the done list starts over.
    pub fn enter(&mut self, map: Option<u32>) {
        self.map = map;
        self.triggered = false;
        self.checked_at = None;
        if !final_objectives(map).is_empty() {
            self.done.clear();
        }
    }

    /// Whether the window's "Off @ end" box applies here
    /// (`!current_objectives_to_check.empty`).
    #[must_use]
    pub fn has_objectives(&self) -> bool {
        !final_objectives(self.map).is_empty()
    }

    /// Whether its "Off @ boss" box applies here.
    #[must_use]
    pub fn has_final_room(&self) -> bool {
        final_room(self.map).is_some()
    }

    /// The guard both checks share: the master switch on, not yet triggered
    /// in this map, an explorable area.
    fn armed(&self, state: &PconsState, instance: Instance) -> bool {
        state.master() && !self.triggered && instance == Instance::Explorable
    }

    /// `kObjectiveComplete`: `id` done; with `on`
    /// (`disable_cons_on_objective_completion`) and every final objective of
    /// the map done, the master switch off. `true` when it did.
    pub fn objective_done(
        &mut self,
        id: u32,
        state: &mut PconsState,
        instance: Instance,
        on: bool,
    ) -> bool {
        self.done.push(id);
        let wanted = final_objectives(self.map);
        if !on || !self.armed(state, instance) || wanted.is_empty() {
            return false;
        }
        if !wanted.iter().all(|w| self.done.contains(w)) {
            return false;
        }
        self.triggered = true;
        state.set_master(false);
        true
    }

    /// `CheckBossRangeAutoDisable` at `now_ms` (once a second): with `on`
    /// (`disable_cons_in_final_room`) and the player at `at` within
    /// [`SPIRIT_RANGE`] of the map's final room (and not on it exactly:
    /// GWToolbox's `d > 0`), the master switch off. `true` when it did.
    pub fn check_final_room(
        &mut self,
        now_ms: u64,
        at: Option<[f32; 2]>,
        state: &mut PconsState,
        instance: Instance,
        on: bool,
    ) -> bool {
        if !self.armed(state, instance) {
            return false;
        }
        let (Some(room), Some(at)) = (final_room(self.map), at) else {
            return false;
        };
        if !on
            || self
                .checked_at
                .is_some_and(|t| now_ms.saturating_sub(t) < FINAL_ROOM_CHECK_MS)
        {
            return false;
        }
        self.checked_at = Some(now_ms);
        let d = (at[0] - room[0]).hypot(at[1] - room[1]);
        if d > 0.0 && d <= SPIRIT_RANGE {
            self.triggered = true;
            state.set_master(false);
            return true;
        }
        false
    }
}

/// The log's reason for a use: the rule that allowed it.
const fn reason(pcon: Pcon) -> &'static str {
    match pcon.kind() {
        Kind::Generic => "effect missing or under 1 s",
        Kind::Cons => "effect missing or under 1 s; party loaded and alive",
        Kind::Alcohol => "drunk level 1 or less",
        Kind::Lunar => "no Lunar Blessing",
        Kind::City => "moving without a sugar rush",
        Kind::Scroll => "no insight running",
    }
}
