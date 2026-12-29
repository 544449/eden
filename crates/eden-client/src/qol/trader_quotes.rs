//! GWToolbox's Price Checker — the trader quotes
//! GWToolbox fetches from its own server, cached, and the prices read out of
//! them (`Modules/PriceCheckerModule.{h,cpp}`, `Modules/ItemTooltipModule.cpp`
//! 97–131 and 153–157, `Utils/ToolboxUtils.cpp` 678–721).
//!
//! | GWToolbox | Eden |
//! |---|---|
//! | `ItemTooltipSettings::show_trader_value_for_mats` (`ItemTooltipModule.cpp:50`, off) | [`PriceSwitches::trader_value_for_mats`] |
//! | `show_merchant_price_for_melandrus_accord_instead` (`PriceCheckerModule.h:26`, on) | [`PriceSwitches::merchant_price_in_accord`] |
//! | `FetchPrices` 359–373: a request when the last is older than `request_interval` (39, 5 min); a failure rewinds the clock by one interval | [`TraderQuotes`]'s clock, [`TraderQuotes::take_request`], [`TraderQuotes::failed`] |
//! | `ParsePriceJson` 307–317 (glaze, unknown keys ignored) | [`parse_quotes`], [`TraderQuotes::received`] |
//! | `price_info_by_unique_mod_struct` 53–284 | [`PRICE_INFO`] |
//! | `GetMaterialInfo`'s model ids (`ToolboxUtils.cpp` 678–721, GWCA `ItemIDs.h`) | [`material_model`] |
//! | `GetTraderSellPrice(MaterialSlot)` 380–388, `GetPriceByItem` 426–448 | [`TraderQuotes::trader_sell_price`], [`TraderQuotes::price_by_item`] |
//! | `GetMerchantSellPrice` 390–424 | [`merchant_sell_price`] |
//! | `GetPriceByItem` for Loot Beacons' gold-value rule (`LootBeaconsModule.cpp` `Classify`) | [`quote_key`], [`TraderQuotes::loot_value`] |
//! | `EncodedCurrencyString(price, true, …)` 97–131, the `" ("…`")"` of 156 | [`abbreviated`], [`trader_value_suffix`], [`is_high_price`] |
//!
//! **The request is the composition root's**: this module holds no socket. A
//! lookup that finds the cache stale raises a request the root takes with
//! [`TraderQuotes::take_request`], fetches (`eden_link::trader_quotes`), and
//! answers with [`TraderQuotes::received`] or [`TraderQuotes::failed`].
//!
//! Eden differs: a lookup with its switch off answers `None` and raises **no**
//! request; GWToolbox fetches once at `Initialize` (334) whatever its switches
//! say. The salvage materials' values ([`TraderQuotes::trader_sell_price`]) sit
//! behind [`PriceSwitches::trader_value_for_mats`] (off); the tooltip's rune /
//! insignia / mod prices ([`TraderQuotes::price_by_item`]) behind
//! [`PriceSwitches::trader_prices`] (`show_trader_prices`, on); the Loot
//! Beacons' drop values ([`TraderQuotes::loot_value`]) behind
//! [`PriceSwitches::loot_values`] (the module, off, and a value tier). A fetch
//! is allowed while any is on ([`PriceSwitches::fetches`]). GWToolbox's 0 ("no
//! price") is `None` here.
//!
//! # The quote body (untrusted input)
//!
//! A JSON object whose `sell` member maps an id to an object whose `p` is a
//! price in gold (`pricechecker_api::PricesResponse`, 21–29); every other
//! member, at any depth, is skipped as glaze's `error_on_unknown_keys =
//! false` does.
//! - **Minimum input**: `{}` (2 bytes), which parses to no prices. Empty or
//!   whitespace-only input is [`QuoteParseError::Truncated`].
//! - **Maximum allocation**: the keys of `sell` and one `u32` each — bounded
//!   by the input's length (an entry is at least `"":{}`); nothing is sized
//!   from a value in the body. The fetcher caps the body itself.
//! - **Nesting**: [`MAX_DEPTH`] levels, deeper is [`QuoteParseError::TooDeep`]
//!   (no recursion on unbounded input).
//! - **Malformed**: any grammar error, a `sell` / entry that is not an
//!   object, or a `p` that is not a number refuses the **whole** body and the
//!   cache keeps its prices (glaze's `read` error path, 310). A well-formed
//!   body without `sell` empties the cache, as GWToolbox's `clear` does.
//!
//! Source: behaviour transcribed from GWToolbox++ (`origin/dev`
//! `090f4ef59`) and GWCA's `Constants.h` / `ItemIDs.h`.

use std::collections::BTreeMap;

use crate::inventory::Item;
use crate::options::{EdenPref, OptionsPrefs, PrefId};
use crate::vendor::craft::FormulaDef;

/// `request_interval` (`PriceCheckerModule.cpp:38`): five minutes, in ms.
pub const REQUEST_INTERVAL_MS: u64 = 1000 * 60 * 5;
/// `ItemTooltipSettings::high_price_threshold`'s default
/// (`ItemTooltipModule.cpp:56`).
pub const HIGH_PRICE_THRESHOLD: u32 = 1000;
/// Its slider's range (`ItemTooltipModule.cpp` 534,
/// `SliderInt(…, 100, 50000)`).
pub const HIGH_PRICE_RANGE: [u32; 2] = [100, 50_000];
/// The JSON nesting [`parse_quotes`] follows.
pub const MAX_DEPTH: usize = 64;
/// Item type 11, the client's "Crafting material" (`client_ids`).
const TYPE_MATERIALS: u8 = 11;
/// `GetItemMaterialSlot`'s modifier (`0x2508`, 295).
const MOD_MATERIAL_SLOT: u32 = 0x2508;
/// `GetItemMaterialSlot`'s answer without the modifier (294–296).
const NO_SLOT: u8 = 0xff;
/// `GetModifier`'s identifier (`mod >> 16`) and `arg1` (`mod >> 8 & 0xff`).
const MOD_IDENTIFIER_SHIFT: u32 = 16;
const MOD_ARG1_SHIFT: u32 = 8;
const BYTE: u32 = 0xff;
/// `GetPriceByItem`'s material key keeps the model id's low 16 bits (429).
const MODEL_MASK: u32 = 0xffff;
/// `FormatFloat(price / 1000.f, 3)` (`ItemTooltipModule.cpp:103`).
const ABBREVIATED_DECIMALS: usize = 3;
/// Above this the abbreviation is in thousands (102).
const ABBREVIATE_ABOVE: u32 = 999;
/// One thousand gold, the `k`.
const THOUSAND: f32 = 1000.0;

/// GWCA `Constants::MaterialSlot`, the slots [`merchant_sell_price`] names.
pub mod slot {
    /// `Bone`.
    pub const BONE: u8 = 0;
    /// `IronIngot`.
    pub const IRON_INGOT: u8 = 1;
    /// `WoodPlank`.
    pub const WOOD_PLANK: u8 = 6;
    /// `Feather`, the last common material.
    pub const FEATHER: u8 = 11;
    /// `FurSquare`.
    pub const FUR_SQUARE: u8 = 12;
    /// `BoltofLinen`.
    pub const BOLT_OF_LINEN: u8 = 13;
    /// `BoltofDamask`.
    pub const BOLT_OF_DAMASK: u8 = 14;
    /// `BoltofSilk`.
    pub const BOLT_OF_SILK: u8 = 15;
    /// `GlobofEctoplasm`.
    pub const GLOB_OF_ECTOPLASM: u8 = 16;
    /// `MonstrousClaw`.
    pub const MONSTROUS_CLAW: u8 = 19;
    /// `MonstrousEye`.
    pub const MONSTROUS_EYE: u8 = 20;
    /// `MonstrousFang`.
    pub const MONSTROUS_FANG: u8 = 21;
    /// `Ruby`.
    pub const RUBY: u8 = 22;
    /// `Sapphire`.
    pub const SAPPHIRE: u8 = 23;
    /// `Diamond`.
    pub const DIAMOND: u8 = 24;
    /// `OnyxGemstone`.
    pub const ONYX_GEMSTONE: u8 = 25;
    /// `ObsidianShard`.
    pub const OBSIDIAN_SHARD: u8 = 27;
    /// `TemperedGlassVial`.
    pub const TEMPERED_GLASS_VIAL: u8 = 29;
    /// `VialofInk`.
    pub const VIAL_OF_INK: u8 = 32;
    /// `RollofParchment`.
    pub const ROLL_OF_PARCHMENT: u8 = 33;
    /// `RollofVellum`.
    pub const ROLL_OF_VELLUM: u8 = 34;
    /// `SpiritwoodPlank`.
    pub const SPIRITWOOD_PLANK: u8 = 35;
    /// `AmberChunk`.
    pub const AMBER_CHUNK: u8 = 36;
    /// `JadeiteShard`, the last material.
    pub const JADEITE_SHARD: u8 = 37;
}

/// GWToolbox's `GetMaterialInfo` model ids by `MaterialSlot` (GWCA
/// `ItemIDs.h`); 0 = no material in that slot (7 and 28 are unused).
const MATERIAL_MODELS: [u16; 38] = [
    921, 948, 940, 953, 954, 925, 946, 0, 955, 929, 934, 933, // Bone … Feather
    941, 926, 927, 928, 930, 949, 950, 923, 931, 932, 937, 938, // FurSquare … Sapphire
    935, 936, 922, 945, 0, 939, 942, 943, 944, 951, 952, 956, // Diamond … SpiritwoodPlank
    6532, 6533, // AmberChunk, JadeiteShard
];

/// The materials' names in the game's strings, by slot as
/// [`MATERIAL_MODELS`].
const MATERIAL_STRINGS: [u32; 38] = [
    2527, 2554, 2546, 2559, 2560, 2531, 2551, 0, 2561, 2535, 2540, 2539, // Bone … Feather
    2547, 2532, 2533, 2534, 2536, 2555, 2556, 2529, 2537, 2538, 2543, 2544, // … Sapphire
    2541, 2542, 2528, 2553, 0, 2545, 2548, 2549, 2550, 2557, 2558,
    2562, // … SpiritwoodPlank
    27624, 27625, // AmberChunk, JadeiteShard
];

/// One `price_info_by_unique_mod_struct` row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PriceInfo {
    /// The mod struct (a material's `type << 16 | model id`).
    pub modifier: u32,
    /// GWToolbox's English name.
    pub name: &'static str,
    /// The quote server's id (a `sell` key).
    pub id: &'static str,
}

const fn row(modifier: u32, name: &'static str, id: &'static str) -> PriceInfo {
    PriceInfo { modifier, name, id }
}

/// `price_info_by_unique_mod_struct` (`PriceCheckerModule.cpp` 53–284), in
/// GWToolbox's order.
#[rustfmt::skip]
pub const PRICE_INFO: [PriceInfo; 230] = [
    row(0x2530_0423, "Rune of Attunement", "08038225300423"),
    row(0x2530_0425, "Rune of Vitae", "08038225300425"),
    row(0x27e8_02c2, "Rune of Minor Vigor", "08038227e802c2"),
    row(0x21e8_0001, "Mesmer Rune of Minor Fast Casting", "08038321e80001"),
    row(0x21e8_0101, "Mesmer Rune of Minor Illusion Magic", "08038321e80101"),
    row(0x21e8_0201, "Mesmer Rune of Minor Domination Magic", "08038321e80201"),
    row(0x21e8_0301, "Mesmer Rune of Minor Inspiration Magic", "08038321e80301"),
    row(0x21e8_0401, "Necromancer Rune of Minor Blood Magic", "08038421e80401"),
    row(0x21e8_0501, "Necromancer Rune of Minor Death Magic", "08038421e80501"),
    row(0x21e8_0601, "Necromancer Rune of Minor Soul Reaping", "08038421e80601"),
    row(0x21e8_0701, "Necromancer Rune of Minor Curses", "08038421e80701"),
    row(0x21e8_0801, "Elementalist Rune of Minor Air Magic", "08038521e80801"),
    row(0x21e8_0901, "Elementalist Rune of Minor Earth Magic", "08038521e80901"),
    row(0x21e8_0a01, "Elementalist Rune of Minor Fire Magic", "08038521e80a01"),
    row(0x21e8_0b01, "Elementalist Rune of Minor Water Magic", "08038521e80b01"),
    row(0x21e8_0c01, "Elementalist Rune of Minor Energy Storage", "08038521e80c01"),
    row(0x21e8_0d01, "Monk Rune of Minor Healing Prayers", "08038621e80d01"),
    row(0x21e8_0e01, "Monk Rune of Minor Smiting Prayers", "08038621e80e01"),
    row(0x21e8_0f01, "Monk Rune of Minor Protection Prayers", "08038621e80f01"),
    row(0x21e8_1001, "Monk Rune of Minor Divine Favor", "08038621e81001"),
    row(0x21e8_1101, "Warrior Rune of Minor Strength", "08038721e81101"),
    row(0x21e8_1201, "Warrior Rune of Minor Axe Mastery", "08038721e81201"),
    row(0x21e8_1301, "Warrior Rune of Minor Hammer Mastery", "08038721e81301"),
    row(0x21e8_1401, "Warrior Rune of Minor Swordsmanship", "08038721e81401"),
    row(0x21e8_1501, "Warrior Rune of Minor Tactics", "08038721e81501"),
    row(0x27e8_02ea, "Warrior Rune of Minor Absorption", "08038727e802ea"),
    row(0x21e8_1601, "Ranger Rune of Minor Beast Mastery", "08038821e81601"),
    row(0x21e8_1701, "Ranger Rune of Minor Expertise", "08038821e81701"),
    row(0x21e8_1801, "Ranger Rune of Minor Wilderness Survival", "08038821e81801"),
    row(0x21e8_1901, "Ranger Rune of Minor Marksmanship", "08038821e81901"),
    row(0x21e8_0002, "Mesmer Rune of Major Fast Casting", "080e1c21e80002"),
    row(0x21e8_0102, "Mesmer Rune of Major Illusion Magic", "080e1c21e80102"),
    row(0x21e8_0202, "Mesmer Rune of Major Domination Magic", "080e1c21e80202"),
    row(0x21e8_0302, "Mesmer Rune of Major Inspiration Magic", "080e1c21e80302"),
    row(0x21e8_0003, "Mesmer Rune of Superior Fast Casting", "0815ad21e80003"),
    row(0x21e8_0103, "Mesmer Rune of Superior Illusion Magic", "0815ad21e80103"),
    row(0x21e8_0203, "Mesmer Rune of Superior Domination Magic", "0815ad21e80203"),
    row(0x21e8_0303, "Mesmer Rune of Superior Inspiration Magic", "0815ad21e80303"),
    row(0x2530_0427, "Rune of Recovery", "0815ae25300427"),
    row(0x2530_0429, "Rune of Restoration", "0815ae25300429"),
    row(0x2530_042b, "Rune of Clarity", "0815ae2530042b"),
    row(0x2530_042d, "Rune of Purity", "0815ae2530042d"),
    row(0x27e9_02c2, "Rune of Major Vigor", "0815ae27e902c2"),
    row(0x27ea_02c2, "Rune of Superior Vigor", "0815af27ea02c2"),
    row(0x21e8_0402, "Necromancer Rune of Major Blood Magic", "0815b021e80402"),
    row(0x21e8_0502, "Necromancer Rune of Major Death Magic", "0815b021e80502"),
    row(0x21e8_0602, "Necromancer Rune of Major Soul Reaping", "0815b021e80602"),
    row(0x21e8_0702, "Necromancer Rune of Major Curses", "0815b021e80702"),
    row(0x21e8_0403, "Necromancer Rune of Superior Blood Magic", "0815b121e80403"),
    row(0x21e8_0503, "Necromancer Rune of Superior Death Magic", "0815b121e80503"),
    row(0x21e8_0603, "Necromancer Rune of Superior Soul Reaping", "0815b121e80603"),
    row(0x21e8_0703, "Necromancer Rune of Superior Curses", "0815b121e80703"),
    row(0x21e8_0802, "Elementalist Rune of Major Air Magic", "0815b221e80802"),
    row(0x21e8_0902, "Elementalist Rune of Major Earth Magic", "0815b221e80902"),
    row(0x21e8_0a02, "Elementalist Rune of Major Fire Magic", "0815b221e80a02"),
    row(0x21e8_0b02, "Elementalist Rune of Major Water Magic", "0815b221e80b02"),
    row(0x21e8_0c02, "Elementalist Rune of Major Energy Storage", "0815b221e80c02"),
    row(0x21e8_0803, "Elementalist Rune of Superior Air Magic", "0815b321e80803"),
    row(0x21e8_0903, "Elementalist Rune of Superior Earth Magic", "0815b321e80903"),
    row(0x21e8_0a03, "Elementalist Rune of Superior Fire Magic", "0815b321e80a03"),
    row(0x21e8_0b03, "Elementalist Rune of Superior Water Magic", "0815b321e80b03"),
    row(0x21e8_0c03, "Elementalist Rune of Superior Energy Storage", "0815b321e80c03"),
    row(0x21e8_0d02, "Monk Rune of Major Healing Prayers", "0815b421e80d02"),
    row(0x21e8_0e02, "Monk Rune of Major Smiting Prayers", "0815b421e80e02"),
    row(0x21e8_0f02, "Monk Rune of Major Protection Prayers", "0815b421e80f02"),
    row(0x21e8_1002, "Monk Rune of Major Divine Favor", "0815b421e81002"),
    row(0x21e8_0d03, "Monk Rune of Superior Healing Prayers", "0815b521e80d03"),
    row(0x21e8_0e03, "Monk Rune of Superior Smiting Prayers", "0815b521e80e03"),
    row(0x21e8_0f03, "Monk Rune of Superior Protection Prayers", "0815b521e80f03"),
    row(0x21e8_1003, "Monk Rune of Superior Divine Favor", "0815b521e81003"),
    row(0x21e8_1102, "Warrior Rune of Major Strength", "0815b621e81102"),
    row(0x21e8_1202, "Warrior Rune of Major Axe Mastery", "0815b621e81202"),
    row(0x21e8_1302, "Warrior Rune of Major Hammer Mastery", "0815b621e81302"),
    row(0x21e8_1402, "Warrior Rune of Major Swordsmanship", "0815b621e81402"),
    row(0x21e8_1502, "Warrior Rune of Major Tactics", "0815b621e81502"),
    row(0x27e9_02ea, "Warrior Rune of Major Absorption", "0815b627e902ea"),
    row(0x21e8_1103, "Warrior Rune of Superior Strength", "0815b721e81103"),
    row(0x21e8_1203, "Warrior Rune of Superior Axe Mastery", "0815b721e81203"),
    row(0x21e8_1303, "Warrior Rune of Superior Hammer Mastery", "0815b721e81303"),
    row(0x21e8_1403, "Warrior Rune of Superior Swordsmanship", "0815b721e81403"),
    row(0x21e8_1503, "Warrior Rune of Superior Tactics", "0815b721e81503"),
    row(0x27ea_02ea, "Warrior Rune of Superior Absorption", "0815b727ea02ea"),
    row(0x21e8_1602, "Ranger Rune of Major Beast Mastery", "0815b821e81602"),
    row(0x21e8_1702, "Ranger Rune of Major Expertise", "0815b821e81702"),
    row(0x21e8_1802, "Ranger Rune of Major Wilderness Survival", "0815b821e81802"),
    row(0x21e8_1902, "Ranger Rune of Major Marksmanship", "0815b821e81902"),
    row(0x21e8_1603, "Ranger Rune of Superior Beast Mastery", "0815b921e81603"),
    row(0x21e8_1703, "Ranger Rune of Superior Expertise", "0815b921e81703"),
    row(0x21e8_1803, "Ranger Rune of Superior Wilderness Survival", "0815b921e81803"),
    row(0x21e8_1903, "Ranger Rune of Superior Marksmanship", "0815b921e81903"),
    row(0x21e8_1d01, "Assassin Rune of Minor Dagger Mastery", "0818b421e81d01"),
    row(0x21e8_1e01, "Assassin Rune of Minor Deadly Arts", "0818b421e81e01"),
    row(0x21e8_1f01, "Assassin Rune of Minor Shadow Arts", "0818b421e81f01"),
    row(0x21e8_2301, "Assassin Rune of Minor Critical Strikes", "0818b421e82301"),
    row(0x21e8_1d02, "Assassin Rune of Major Dagger Mastery", "0818b521e81d02"),
    row(0x21e8_1e02, "Assassin Rune of Major Deadly Arts", "0818b521e81e02"),
    row(0x21e8_1f02, "Assassin Rune of Major Shadow Arts", "0818b521e81f02"),
    row(0x21e8_2302, "Assassin Rune of Major Critical Strikes", "0818b521e82302"),
    row(0x21e8_1d03, "Assassin Rune of Superior Dagger Mastery", "0818b621e81d03"),
    row(0x21e8_1e03, "Assassin Rune of Superior Deadly Arts", "0818b621e81e03"),
    row(0x21e8_1f03, "Assassin Rune of Superior Shadow Arts", "0818b621e81f03"),
    row(0x21e8_2303, "Assassin Rune of Superior Critical Strikes", "0818b621e82303"),
    row(0x21e8_2001, "Ritualist Rune of Minor Communing", "0818b721e82001"),
    row(0x21e8_2101, "Ritualist Rune of Minor Restoration Magic", "0818b721e82101"),
    row(0x21e8_2201, "Ritualist Rune of Minor Channeling Magic", "0818b721e82201"),
    row(0x21e8_2401, "Ritualist Rune of Minor Spawning Power", "0818b721e82401"),
    row(0x21e8_2002, "Ritualist Rune of Major Communing", "0818b821e82002"),
    row(0x21e8_2102, "Ritualist Rune of Major Restoration Magic", "0818b821e82102"),
    row(0x21e8_2202, "Ritualist Rune of Major Channeling Magic", "0818b821e82202"),
    row(0x21e8_2402, "Ritualist Rune of Major Spawning Power", "0818b821e82402"),
    row(0x21e8_2003, "Ritualist Rune of Superior Communing", "0818b921e82003"),
    row(0x21e8_2103, "Ritualist Rune of Superior Restoration Magic", "0818b921e82103"),
    row(0x21e8_2203, "Ritualist Rune of Superior Channeling Magic", "0818b921e82203"),
    row(0x21e8_2403, "Ritualist Rune of Superior Spawning Power", "0818b921e82403"),
    row(0x21e8_2901, "Dervish Rune of Minor Scythe Mastery", "083cb921e82901"),
    row(0x21e8_2a01, "Dervish Rune of Minor Wind Prayers", "083cb921e82a01"),
    row(0x21e8_2b01, "Dervish Rune of Minor Earth Prayers", "083cb921e82b01"),
    row(0x21e8_2c01, "Dervish Rune of Minor Mysticism", "083cb921e82c01"),
    row(0x21e8_2902, "Dervish Rune of Major Scythe Mastery", "083cba21e82902"),
    row(0x21e8_2a02, "Dervish Rune of Major Wind Prayers", "083cba21e82a02"),
    row(0x21e8_2b02, "Dervish Rune of Major Earth Prayers", "083cba21e82b02"),
    row(0x21e8_2c02, "Dervish Rune of Major Mysticism", "083cba21e82c02"),
    row(0x21e8_2903, "Dervish Rune of Superior Scythe Mastery", "083cbb21e82903"),
    row(0x21e8_2a03, "Dervish Rune of Superior Wind Prayers", "083cbb21e82a03"),
    row(0x21e8_2b03, "Dervish Rune of Superior Earth Prayers", "083cbb21e82b03"),
    row(0x21e8_2c03, "Dervish Rune of Superior Mysticism", "083cbb21e82c03"),
    row(0x21e8_2501, "Paragon Rune of Minor Spear Mastery", "083cbc21e82501"),
    row(0x21e8_2601, "Paragon Rune of Minor Command", "083cbc21e82601"),
    row(0x21e8_2701, "Paragon Rune of Minor Motivation", "083cbc21e82701"),
    row(0x21e8_2801, "Paragon Rune of Minor Leadership", "083cbc21e82801"),
    row(0x21e8_2502, "Paragon Rune of Major Spear Mastery", "083cbd21e82502"),
    row(0x21e8_2602, "Paragon Rune of Major Command", "083cbd21e82602"),
    row(0x21e8_2702, "Paragon Rune of Major Motivation", "083cbd21e82702"),
    row(0x21e8_2802, "Paragon Rune of Major Leadership", "083cbd21e82802"),
    row(0x21e8_2503, "Paragon Rune of Superior Spear Mastery", "083cbe21e82503"),
    row(0x21e8_2603, "Paragon Rune of Superior Command", "083cbe21e82603"),
    row(0x21e8_2703, "Paragon Rune of Superior Motivation", "083cbe21e82703"),
    row(0x21e8_2803, "Paragon Rune of Superior Leadership", "083cbe21e82803"),
    row(0xa530_03bc, "Vanguard's Insignia [Assassin]", "084ab4a53003bc"),
    row(0xa530_03be, "Infiltrator's Insignia [Assassin]", "084ab5a53003be"),
    row(0xa530_03c0, "Saboteur's Insignia [Assassin]", "084ab6a53003c0"),
    row(0xa530_03c2, "Nightstalker's Insignia [Assassin]", "084ab7a53003c2"),
    row(0xa530_03c4, "Artificer's Insignia [Mesmer]", "084ab8a53003c4"),
    row(0xa530_03c6, "Prodigy's Insignia [Mesmer]", "084ab9a53003c6"),
    row(0xa530_03c8, "Virtuoso's Insignia [Mesmer]", "084abaa53003c8"),
    row(0x2530_03ca, "Radiant Insignia", "084abb253003ca"),
    row(0x2530_03cc, "Survivor Insignia", "084abc253003cc"),
    row(0xa530_03ce, "Stalwart Insignia", "084abda53003ce"),
    row(0xa530_03d0, "Brawler's Insignia", "084abea53003d0"),
    row(0xa530_03d2, "Blessed Insignia", "084abfa53003d2"),
    row(0xa530_03d4, "Herald's Insignia", "084ac0a53003d4"),
    row(0xa530_03d6, "Sentry's Insignia", "084ac1a53003d6"),
    row(0x27e8_02a9, "Bloodstained Insignia [Necromancer]", "084ac227e802a9"),
    row(0x2530_03d8, "Tormentor's Insignia [Necromancer]", "084ac3253003d8"),
    row(0xa530_03da, "Undertaker's Insignia [Necromancer]", "084ac4a53003da"),
    row(0xa530_03dc, "Bonelace Insignia [Necromancer]", "084ac5a53003dc"),
    row(0xa530_03de, "Minion Master's Insignia [Necromancer]", "084ac6a53003de"),
    row(0xa530_03e0, "Blighter's Insignia [Necromancer]", "084ac7a53003e0"),
    row(0xa530_03e2, "Prismatic Insignia [Elementalist]", "084ac8a53003e2"),
    row(0xa530_03e4, "Hydromancer Insignia [Elementalist]", "084ac9a53003e4"),
    row(0xa530_03e6, "Geomancer Insignia [Elementalist]", "084acaa53003e6"),
    row(0xa530_03e8, "Pyromancer Insignia [Elementalist]", "084acba53003e8"),
    row(0xa530_03ea, "Aeromancer Insignia [Elementalist]", "084acca53003ea"),
    row(0xa530_03ec, "Wanderer's Insignia [Monk]", "084acda53003ec"),
    row(0xa530_03ee, "Disciple's Insignia [Monk]", "084acea53003ee"),
    row(0xa530_03f0, "Anchorite's Insignia [Monk]", "084acfa53003f0"),
    row(0xa530_03f2, "Knight's Insignia [Warrior]", "084ad0a53003f2"),
    row(0x27e8_02b6, "Lieutenant's Insignia [Warrior]", "084ad127e802b6"),
    row(0x27e8_02b7, "Stonefist Insignia [Warrior]", "084ad227e802b7"),
    row(0xa530_03f4, "Dreadnought Insignia [Warrior]", "084ad3a53003f4"),
    row(0xa530_03f6, "Sentinel's Insignia [Warrior]", "084ad4a53003f6"),
    row(0xa530_03f8, "Frostbound Insignia [Ranger]", "084ad5a53003f8"),
    row(0xa530_03fa, "Earthbound Insignia [Ranger]", "084ad6a53003fa"),
    row(0xa530_03fc, "Pyrebound Insignia [Ranger]", "084ad7a53003fc"),
    row(0xa530_03fe, "Stormbound Insignia [Ranger]", "084ad8a53003fe"),
    row(0xa530_0400, "Beastmaster's Insignia [Ranger]", "084ad9a5300400"),
    row(0xa530_0402, "Scout's Insignia [Ranger]", "084adaa5300402"),
    row(0xa530_0404, "Windwalker Insignia [Dervish]", "084adba5300404"),
    row(0xa530_0406, "Forsaken Insignia [Dervish]", "084adca5300406"),
    row(0xa530_0408, "Shaman's Insignia [Ritualist]", "084adda5300408"),
    row(0xa530_040a, "Ghost Forge Insignia [Ritualist]", "084adea530040a"),
    row(0xa530_040c, "Mystic's Insignia [Ritualist]", "084adfa530040c"),
    row(0xa530_040e, "Centurion's Insignia [Paragon]", "084ae0a530040e"),
    row(0x24d0_0201, "Vial of Dye [Blue]", "0a009224d00201"),
    row(0x24d0_0301, "Vial of Dye [Green]", "0a009224d00301"),
    row(0x24d0_0401, "Vial of Dye [Purple]", "0a009224d00401"),
    row(0x24d0_0501, "Vial of Dye [Red]", "0a009224d00501"),
    row(0x24d0_0601, "Vial of Dye [Yellow]", "0a009224d00601"),
    row(0x24d0_0701, "Vial of Dye [Brown]", "0a009224d00701"),
    row(0x24d0_0801, "Vial of Dye [Orange]", "0a009224d00801"),
    row(0x24d0_0901, "Vial of Dye [Silver]", "0a009224d00901"),
    row(0x24d0_0a01, "Vial of Dye [Black]", "0a009224d00a01"),
    row(0x24d0_0c01, "Vial of Dye [White]", "0a009224d00c01"),
    row(0x24d0_0d01, "Vial of Dye [Pink]", "0a009224d00d01"),
    row(0x000b_0399, "Bone", "0b0399"),
    row(0x000b_039a, "Lump of Charcoal", "0b039a"),
    row(0x000b_039b, "Monstrous Claw", "0b039b"),
    row(0x000b_039d, "Bolt of Cloth", "0b039d"),
    row(0x000b_039e, "Bolt of Linen", "0b039e"),
    row(0x000b_039f, "Bolt of Damask", "0b039f"),
    row(0x000b_03a0, "Bolt of Silk", "0b03a0"),
    row(0x000b_03a1, "Pile of Glittering Dust", "0b03a1"),
    row(0x000b_03a2, "Glob of Ectoplasm", "0b03a2"),
    row(0x000b_03a3, "Monstrous Eye", "0b03a3"),
    row(0x000b_03a4, "Monstrous Fang", "0b03a4"),
    row(0x000b_03a5, "Feather", "0b03a5"),
    row(0x000b_03a6, "Plant Fiber", "0b03a6"),
    row(0x000b_03a7, "Diamond", "0b03a7"),
    row(0x000b_03a8, "Onyx Gemstone", "0b03a8"),
    row(0x000b_03a9, "Ruby", "0b03a9"),
    row(0x000b_03aa, "Sapphire", "0b03aa"),
    row(0x000b_03ab, "Tempered Glass Vial", "0b03ab"),
    row(0x000b_03ac, "Tanned Hide Square", "0b03ac"),
    row(0x000b_03ad, "Fur Square", "0b03ad"),
    row(0x000b_03ae, "Leather Square", "0b03ae"),
    row(0x000b_03af, "Elonian Leather Square", "0b03af"),
    row(0x000b_03b0, "Vial of Ink", "0b03b0"),
    row(0x000b_03b1, "Obsidian Shard", "0b03b1"),
    row(0x000b_03b2, "Wood Plank", "0b03b2"),
    row(0x000b_03b4, "Iron Ingot", "0b03b4"),
    row(0x000b_03b5, "Steel Ingot", "0b03b5"),
    row(0x000b_03b6, "Deldrimor Steel Ingot", "0b03b6"),
    row(0x000b_03b7, "Roll of Parchment", "0b03b7"),
    row(0x000b_03b8, "Roll of Vellum", "0b03b8"),
    row(0x000b_03b9, "Scale", "0b03b9"),
    row(0x000b_03ba, "Chitin Fragment", "0b03ba"),
    row(0x000b_03bb, "Granite Slab", "0b03bb"),
    row(0x000b_03bc, "Spiritwood Plank", "0b03bc"),
    row(0x000b_1984, "Amber Chunk", "0b1984"),
    row(0x000b_1985, "Jadeite Shard", "0b1985"),
];

/// The [`PRICE_INFO`] row of `modifier`.
#[must_use]
pub fn price_info(modifier: u32) -> Option<&'static PriceInfo> {
    PRICE_INFO.iter().find(|info| info.modifier == modifier)
}

/// `MaterialSlotToModelID` (286–290): the material's model id, `None` for an
/// unused or out-of-range slot.
#[must_use]
pub fn material_model(slot: u8) -> Option<u16> {
    MATERIAL_MODELS
        .get(usize::from(slot))
        .copied()
        .filter(|&model| model != 0)
}

/// Material `slot`'s name in the game's strings (GWToolbox's window shows
/// the client's decoded `material_names`); `None` as [`material_model`].
#[must_use]
pub fn material_string(slot: u8) -> Option<u32> {
    MATERIAL_STRINGS
        .get(usize::from(slot))
        .copied()
        .filter(|&id| id != 0)
}

/// Material `slot`'s English name (its [`PRICE_INFO`] row: GWToolbox's
/// names).
#[must_use]
pub fn material_name(slot: u8) -> Option<&'static str> {
    let model = material_model(slot)?;
    price_info(material_key(u32::from(model))).map(|info| info.name)
}

/// A material's [`PRICE_INFO`] key: `Materials_Zcoins << 16 | model id`
/// (429).
const fn material_key(model_id: u32) -> u32 {
    (TYPE_MATERIALS as u32) << MOD_IDENTIFIER_SHIFT | model_id & MODEL_MASK
}

/// The [`PRICE_INFO`] row an item is quoted under, as
/// [`TraderQuotes::price_by_item`] keys it: a material by its model id, any
/// other item by its first mod [`PRICE_INFO`] knows.
#[must_use]
pub fn price_info_of(item: &Item) -> Option<&'static PriceInfo> {
    let high = item.high.as_ref()?;
    if item.data.item_type == TYPE_MATERIALS {
        return price_info(material_key(high.model_id));
    }
    high.codes.iter().find_map(|&code| price_info(code))
}

/// What [`TraderQuotes::loot_value`] prices an item by: the
/// [`price_info_of`] row, and a material's slot for the merchant price in
/// Melandru's Accord. `Copy`, so a ground item carries it to the frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QuoteKey {
    /// The row quoted.
    pub info: &'static PriceInfo,
    /// A material's slot (`GetItemMaterialSlot`), else `None`.
    pub material: Option<u8>,
}

/// The [`QuoteKey`] of `item`: `None` without a high detail or a known row.
#[must_use]
pub fn quote_key(item: &Item) -> Option<QuoteKey> {
    let high = item.high.as_ref()?;
    quote_key_of(item.data.item_type, high.model_id, &high.codes)
}

/// [`quote_key`] from an item's type and its high detail's model id and mod
/// `codes` (a ground item's, without building an [`Item`]).
#[must_use]
pub fn quote_key_of(item_type: u8, model_id: u32, codes: &[u32]) -> Option<QuoteKey> {
    if item_type == TYPE_MATERIALS {
        let info = price_info(material_key(model_id))?;
        return Some(QuoteKey {
            info,
            material: Some(material_slot(codes)),
        });
    }
    let info = codes.iter().find_map(|&code| price_info(code))?;
    Some(QuoteKey {
        info,
        material: None,
    })
}

/// `GetMerchantSellPrice` (390–424): the fixed price a merchant pays for one
/// unit of the material in `slot`.
#[must_use]
pub const fn merchant_sell_price(material: u8) -> u32 {
    use slot::{
        AMBER_CHUNK, BOLT_OF_DAMASK, BOLT_OF_LINEN, BOLT_OF_SILK, DIAMOND, FEATHER, FUR_SQUARE,
        GLOB_OF_ECTOPLASM, IRON_INGOT, JADEITE_SHARD, MONSTROUS_CLAW, MONSTROUS_EYE,
        MONSTROUS_FANG, OBSIDIAN_SHARD, ONYX_GEMSTONE, ROLL_OF_PARCHMENT, ROLL_OF_VELLUM, RUBY,
        SAPPHIRE, SPIRITWOOD_PLANK, TEMPERED_GLASS_VIAL, VIAL_OF_INK, WOOD_PLANK,
    };
    match material {
        IRON_INGOT => 5,
        WOOD_PLANK => 4,
        m if m <= FEATHER => 3,
        SAPPHIRE | RUBY | DIAMOND | ONYX_GEMSTONE => 250,
        AMBER_CHUNK | JADEITE_SHARD | GLOB_OF_ECTOPLASM | MONSTROUS_EYE | MONSTROUS_CLAW
        | MONSTROUS_FANG | OBSIDIAN_SHARD => 100,
        ROLL_OF_PARCHMENT | ROLL_OF_VELLUM | TEMPERED_GLASS_VIAL | VIAL_OF_INK
        | SPIRITWOOD_PLANK => 20,
        BOLT_OF_DAMASK | BOLT_OF_LINEN | BOLT_OF_SILK => 15,
        FUR_SQUARE => 10,
        _ => 30,
    }
}

/// `GetItemMaterialSlot` (292–298): modifier `0x2508`'s `arg1`, `0xff`
/// without it (no Z-coin check, unlike GWCA's `GetMaterialSlot`).
fn item_material_slot(item: &Item) -> u8 {
    item.high
        .as_ref()
        .map_or(NO_SLOT, |high| material_slot(&high.codes))
}

/// [`item_material_slot`] over the mod `codes`.
fn material_slot(codes: &[u32]) -> u8 {
    codes
        .iter()
        .find(|&&code| code >> MOD_IDENTIFIER_SHIFT == MOD_MATERIAL_SLOT)
        .and_then(|&code| u8::try_from(code >> MOD_ARG1_SHIFT & BYTE).ok())
        .unwrap_or(NO_SLOT)
}

/// The switches a lookup reads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent switches, not a mode"
)]
pub struct PriceSwitches {
    /// `show_trader_value_for_mats` (off): every lookup and every request.
    pub trader_value_for_mats: bool,
    /// `show_merchant_price_for_melandrus_accord_instead` (on).
    pub merchant_price_in_accord: bool,
    /// `ItemTooltipSettings::show_trader_prices` (on): the tooltip's prices
    /// ([`TraderQuotes::price_by_item`]).
    pub trader_prices: bool,
    /// `GW::PlayerMgr::IsMelandrusAccord` for the played character
    /// (`ToolboxUtils.cpp` 543–547: the player's
    /// `reforged_or_dhuums_flags & 0x2`): the
    /// [`super::beta_modes::BetaModes::melandrus_accord`] of the own row.
    pub melandrus_accord: bool,
    /// Loot Beacons' "Beacon by gold value" (the module on and a tier on):
    /// [`TraderQuotes::loot_value`].
    pub loot_values: bool,
}

impl PriceSwitches {
    /// The switches from Eden's prefs (`EdenTraderValueForMats`,
    /// `EdenMerchantPriceInAccord`, `EdenTraderPrices`, the Loot Beacons'
    /// value tiers), for the character `melandrus_accord` says.
    #[must_use]
    pub fn from_prefs(prefs: &OptionsPrefs, melandrus_accord: bool) -> Self {
        let on = |pref| prefs.get(PrefId::Eden(pref)) != 0;
        // The Price Checker module off: no quotes, so no price anywhere.
        if !on(EdenPref::PriceCheckerModule) {
            return Self {
                melandrus_accord,
                ..Self::default()
            };
        }
        // The tooltip's two price lines are the Item Tooltip module's.
        let tooltip = on(EdenPref::ItemTooltipModule);
        Self {
            trader_value_for_mats: tooltip && on(EdenPref::TraderValueForMats),
            merchant_price_in_accord: on(EdenPref::MerchantPriceInAccord),
            trader_prices: tooltip && on(EdenPref::TraderPrices),
            melandrus_accord,
            loot_values: prefs.loot_beacons().prices_wanted(),
        }
    }

    /// Whether any lookup may ask for the quotes: any switch on.
    #[must_use]
    pub const fn fetches(self) -> bool {
        self.trader_value_for_mats || self.trader_prices || self.loot_values
    }

    /// Both `IsMelandrusAccord && show_merchant_price_…` tests (382, 432).
    const fn merchant_instead(self) -> bool {
        self.melandrus_accord && self.merchant_price_in_accord
    }
}

/// A price [`TraderQuotes::price_by_item`] found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ItemPrice {
    /// Gold.
    pub price: u32,
    /// The mod's English name (`item_name_out`, 442); `None` for a material.
    pub name: Option<&'static str>,
}

/// The cached quotes and `FetchPrices`' clock.
#[derive(Clone, Debug, Default)]
pub struct TraderQuotes {
    /// `prices_by_identifier`.
    prices: BTreeMap<String, u32>,
    /// `last_request_time`, in the caller's ms; `None` = never (or rewound
    /// before the epoch).
    last_request: Option<u64>,
    /// A request raised and not yet taken.
    due: bool,
    /// Bumped when [`Self::received`] replaces the prices (GWToolbox's
    /// `SignalItemDescriptionUpdated`, 319–326: the shown tooltip rebuilds).
    generation: u32,
}

impl TraderQuotes {
    /// No prices, a request due at the first lookup.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// `FetchPrices` (359–373): the cache, raising a request when the last
    /// one is more than [`REQUEST_INTERVAL_MS`] old.
    fn fetch_prices(&mut self, now_ms: u64) -> &BTreeMap<String, u32> {
        let stale = self
            .last_request
            .is_none_or(|at| now_ms.saturating_sub(at) > REQUEST_INTERVAL_MS);
        if stale {
            self.last_request = Some(now_ms);
            self.due = true;
        }
        &self.prices
    }

    /// `GetPriceById` (300–305), 0 = `None`.
    fn price_by_id(&mut self, id: &str, now_ms: u64) -> Option<u32> {
        self.fetch_prices(now_ms)
            .get(id)
            .copied()
            .filter(|&p| p != 0)
    }

    /// `GetTraderSellPrice(MaterialSlot)` (380–388): what a trader pays for
    /// one unit of the material in `material` (a salvage formula's
    /// material), or the merchant's fixed price in Melandru's Accord.
    /// `None` with the switch off, for an unknown slot, or without a quote;
    /// a stale cache raises a request.
    pub fn trader_sell_price(
        &mut self,
        material: u8,
        switches: PriceSwitches,
        now_ms: u64,
    ) -> Option<u32> {
        if !switches.trader_value_for_mats {
            return None;
        }
        if switches.merchant_instead() {
            return Some(merchant_sell_price(material));
        }
        let model = material_model(material).map_or(0, u32::from);
        let info = price_info(material_key(model))?;
        self.price_by_id(info.id, now_ms)
    }

    /// `GetPriceByItem` (426–448): a material's price by its model id, any
    /// other item's by the `index`-th of its mods [`PRICE_INFO`] knows.
    pub fn price_by_item(
        &mut self,
        item: &Item,
        index: usize,
        switches: PriceSwitches,
        now_ms: u64,
    ) -> Option<ItemPrice> {
        if !switches.trader_prices {
            return None;
        }
        let high = item.high.as_ref()?;
        if item.data.item_type == TYPE_MATERIALS {
            let info = price_info(material_key(high.model_id))?;
            let price = if switches.merchant_instead() {
                merchant_sell_price(item_material_slot(item))
            } else {
                self.price_by_id(info.id, now_ms)?
            };
            return Some(ItemPrice { price, name: None });
        }
        let info = high
            .codes
            .iter()
            .filter_map(|&code| price_info(code))
            .nth(index)?;
        let price = self.price_by_id(info.id, now_ms)?;
        Some(ItemPrice {
            price,
            name: Some(info.name),
        })
    }

    /// `GetPriceByItem(item)` for Loot Beacons' gold-value rule: the price
    /// of the item `key` was taken from (a material's merchant price in
    /// Melandru's Accord, as [`Self::price_by_item`]). `None` with
    /// [`PriceSwitches::loot_values`] off or without a quote; a stale cache
    /// raises a request.
    pub fn loot_value(
        &mut self,
        key: QuoteKey,
        switches: PriceSwitches,
        now_ms: u64,
    ) -> Option<u32> {
        if !switches.loot_values {
            return None;
        }
        if let Some(slot) = key.material
            && switches.merchant_instead()
        {
            return Some(merchant_sell_price(slot));
        }
        self.price_by_id(key.info.id, now_ms)
    }

    /// The request a stale lookup raised, once: `true` = fetch the quotes
    /// now. One request at a time — a lookup in flight finds the clock fresh.
    pub fn take_request(&mut self) -> bool {
        core::mem::take(&mut self.due)
    }

    /// The fetched body (`ParsePriceJson`, 307–317, then
    /// `SignalItemDescriptionUpdated`). A refused body keeps the old prices.
    ///
    /// # Errors
    ///
    /// [`QuoteParseError`] for a body [`parse_quotes`] refuses.
    pub fn received(&mut self, body: &[u8]) -> Result<usize, QuoteParseError> {
        let prices = parse_quotes(body)?;
        self.prices = prices;
        self.generation = self.generation.wrapping_add(1);
        Ok(self.prices.len())
    }

    /// The fetch failed: the clock goes back one interval (365), so the next
    /// lookup asks again.
    pub fn failed(&mut self) {
        self.last_request = self
            .last_request
            .and_then(|at| at.checked_sub(REQUEST_INTERVAL_MS));
    }

    /// How many prices are cached.
    #[must_use]
    pub fn len(&self) -> usize {
        self.prices.len()
    }

    /// No price cached.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.prices.is_empty()
    }

    /// Bumped by every accepted body, for a tooltip to rebuild on.
    #[must_use]
    pub const fn generation(&self) -> u32 {
        self.generation
    }
}

/// `TextUtils::FormatFloat` (`TextUtils.cpp` 521–527): `max_decimals`
/// places, trailing zeros and a trailing point dropped.
fn format_float(value: f32, max_decimals: usize) -> String {
    let mut text = format!("{value:.max_decimals$}");
    if text.contains('.') {
        let kept = text.trim_end_matches('0').trim_end_matches('.').len();
        text.truncate(kept);
    }
    text
}

/// `EncodedCurrencyString(price, abbreviated = true, …)`'s text (100–108):
/// `"1.2k"` above 999, else `"999g"`.
#[must_use]
pub fn abbreviated(price: u32) -> String {
    if price > ABBREVIATE_ABOVE {
        #[allow(
            clippy::cast_precision_loss,
            reason = "GWToolbox's own `(float)(price / 1000.f)`"
        )]
        let thousands = price as f32 / THOUSAND;
        format!("{}k", format_float(thousands, ABBREVIATED_DECIMALS))
    } else {
        format!("{price}g")
    }
}

/// `PrintPrice`'s subject without a mod name (`ItemTooltipModule.cpp`
/// 252, an `EncodedLiteral`: English in every language, as GWToolbox's).
pub const TRADER_VALUE: &str = "Trader Value";
/// `PrintPrice`'s separator (253, `EncodedLiteral(L": ")`).
pub const PRICE_SEPARATOR: &str = ": ";

/// The client's money strings `EncodedCurrencyString(price, false, …)` builds
/// (97–131): the words `0xAC2` "%1 gold", `0xAC3` "%1 platinum", `0xAC4` "%1
/// platinum %2 gold" (string ids `word − 0x100`, which `encode_u32` writes
/// back as the word); `0x101` / `0x102` open the first and second numeric
/// argument.
const MONEY_GOLD: u32 = 0xac2 - 0x100;
const MONEY_PLATINUM: u32 = 0xac3 - 0x100;
const MONEY_BOTH: u32 = 0xac4 - 0x100;
const ARG1: u16 = 0x101;
const ARG2: u16 = 0x102;

/// `EncodedCurrencyString(price, false, …)`'s coded string
/// (97–131): platinum and gold (`price / 1000`, `price % 1000`) through the
/// client's money strings, each number string-encoded and the string
/// terminated as Eden's wires are (`inventory::naming`'s `encode`). Eden
/// differs: a price of 0 is "0 gold" (GWToolbox writes `0xAC2 0x100`, which no
/// caller reaches: `AppendPriceInfo` shows only prices above 0). `None` when
/// the result does not validate.
#[must_use]
pub fn currency_wire(price: u32) -> Option<crate::ui_strings::WireText> {
    let mut units = currency_units(price);
    units.push(eden_text::TERM_FINAL);
    crate::chat::line::valid(&units).then(|| crate::ui_strings::WireText::from_wire(units))
}

/// `EncodedCurrencyString(price, false, high_threshold, ColorItemRare)`'s
/// units, unterminated: [`currency_units`], wrapped above `high_threshold`
/// ([`is_high_price`], 127-129) in the client's `<c=@ItemRare>%str1%</c>`
/// (string `0x940`, the colour `ColorItemRare` names).
pub(crate) fn currency_units_high(price: u32, high_threshold: u32) -> Vec<u16> {
    let units = currency_units(price);
    if !is_high_price(price, high_threshold) {
        return units;
    }
    let mut out = eden_text::encode_u32(crate::inventory::naming::colour::ITEM_RARE);
    out.push(eden_text::PARAM_SEGMENT_FIRST);
    out.extend(units);
    out.push(eden_text::TERM_INTERMEDIATE);
    out
}

/// [`currency_wire`]'s units, unterminated (a piece of a longer coded
/// text, `crate::qol::item_tag`).
pub(crate) fn currency_units(price: u32) -> Vec<u16> {
    use eden_text::encode_u32;
    let (plat, gold) = (
        price.checked_div(THOUSAND_GOLD).unwrap_or(0),
        price.checked_rem(THOUSAND_GOLD).unwrap_or(0),
    );
    let (template, args): (u32, &[(u16, u32)]) = if plat > 0 && gold > 0 {
        (MONEY_BOTH, &[(ARG1, plat), (ARG2, gold)])
    } else if plat > 0 {
        (MONEY_PLATINUM, &[(ARG1, plat)])
    } else {
        (MONEY_GOLD, &[(ARG1, gold)])
    };
    let mut units = encode_u32(template);
    for &(kind, n) in args {
        units.push(kind);
        units.extend(encode_u32(n));
    }
    units
}

/// Gold in a platinum.
const THOUSAND_GOLD: u32 = 1000;

/// The salvage line's suffix after a material's name (156): `" (1.2k)"`.
#[must_use]
pub fn trader_value_suffix(price: u32) -> String {
    format!(" ({})", abbreviated(price))
}

/// `price > high_threshold` (127): GWToolbox draws it in `ColorItemRare`.
#[must_use]
pub const fn is_high_price(price: u32, threshold: u32) -> bool {
    price > threshold
}

/// `AppendSalvageInfo`'s trader values (153–157)
/// for the formula `def`: per material that `crate::qol::salvage_info`
/// lists (one with a name, `name`), in its two lists' order (common, rare),
/// `price(material)` — GWToolbox's `GetTraderSellPrice(material_id)`, asked
/// once per listed material.
pub fn salvage_values(
    def: &FormulaDef,
    name: impl Fn(u32) -> Option<u32>,
    mut price: impl FnMut(u8) -> Option<u32>,
) -> [Vec<Option<u32>>; 2] {
    let mut out: [Vec<Option<u32>>; 2] = Default::default();
    for m in &def.materials {
        if name(m.element).is_none() {
            continue;
        }
        let value = u8::try_from(m.element).ok().and_then(&mut price);
        let list = usize::from(crate::qol::salvage_info::is_rare(m.element));
        if let Some(l) = out.get_mut(list) {
            l.push(value);
        }
    }
    out
}

/// Why [`parse_quotes`] refused a body.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuoteParseError {
    /// The body ended inside a value (or was empty).
    Truncated,
    /// A byte JSON does not admit there, or trailing bytes.
    Unexpected,
    /// Nested deeper than [`MAX_DEPTH`].
    TooDeep,
    /// `sell` or an entry not an object, or `p` not a number.
    WrongType,
}

/// `ParsePriceJson`'s read: the `sell` map's `p`s, truncated to whole gold
/// as `static_cast<uint32_t>` (negative and NaN → 0, saturating above).
/// See the module docs for the bounds.
///
/// # Errors
///
/// [`QuoteParseError`] for anything but one well-formed JSON value of the
/// expected shape.
pub fn parse_quotes(body: &[u8]) -> Result<BTreeMap<String, u32>, QuoteParseError> {
    let mut reader = Reader { bytes: body, at: 0 };
    let mut prices = BTreeMap::new();
    reader.object(1, |reader, key, depth| {
        if key == "sell" {
            reader.sell(depth, &mut prices)
        } else {
            reader.skip_value(depth)
        }
    })?;
    reader.whitespace();
    if reader.peek().is_some() {
        return Err(QuoteParseError::Unexpected);
    }
    Ok(prices)
}

/// A bounds-checked cursor over the body.
struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.at).copied()
    }

    fn bump(&mut self) {
        self.at = self.at.saturating_add(1);
    }

    fn next(&mut self) -> Result<u8, QuoteParseError> {
        let byte = self.peek().ok_or(QuoteParseError::Truncated)?;
        self.bump();
        Ok(byte)
    }

    fn whitespace(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.bump();
        }
    }

    fn expect(&mut self, want: u8) -> Result<(), QuoteParseError> {
        self.whitespace();
        if self.next()? == want {
            Ok(())
        } else {
            Err(QuoteParseError::Unexpected)
        }
    }

    fn literal(&mut self, word: &[u8]) -> Result<(), QuoteParseError> {
        for &want in word {
            if self.next()? != want {
                return Err(QuoteParseError::Unexpected);
            }
        }
        Ok(())
    }

    /// An object at `depth`, each member's value handed to `member`.
    fn object<F>(&mut self, depth: usize, mut member: F) -> Result<(), QuoteParseError>
    where
        F: FnMut(&mut Self, String, usize) -> Result<(), QuoteParseError>,
    {
        if depth > MAX_DEPTH {
            return Err(QuoteParseError::TooDeep);
        }
        self.expect(b'{')?;
        self.whitespace();
        if self.peek() == Some(b'}') {
            self.bump();
            return Ok(());
        }
        loop {
            self.expect(b'"')?;
            let key = self.string_body()?;
            self.expect(b':')?;
            member(self, key, depth.saturating_add(1))?;
            self.whitespace();
            match self.next()? {
                b',' => {}
                b'}' => return Ok(()),
                _ => return Err(QuoteParseError::Unexpected),
            }
        }
    }

    /// `sell`: id → entry.
    fn sell(
        &mut self,
        depth: usize,
        prices: &mut BTreeMap<String, u32>,
    ) -> Result<(), QuoteParseError> {
        self.whitespace();
        if self.peek() != Some(b'{') {
            return self.wrong_type(depth);
        }
        self.object(depth, |reader, id, depth| {
            let price = reader.entry(depth)?;
            prices.insert(id, price);
            Ok(())
        })
    }

    /// One `SellEntry`: its `p` (0 without one).
    fn entry(&mut self, depth: usize) -> Result<u32, QuoteParseError> {
        self.whitespace();
        if self.peek() != Some(b'{') {
            return self.wrong_type(depth).map(|()| 0);
        }
        let mut price = 0.0_f64;
        self.object(depth, |reader, key, depth| {
            if key == "p" {
                reader.whitespace();
                if !matches!(reader.peek(), Some(b'-' | b'0'..=b'9')) {
                    return reader.wrong_type(depth);
                }
                price = reader.number()?;
                Ok(())
            } else {
                reader.skip_value(depth)
            }
        })?;
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "`static_cast<uint32_t>(entry.p)`; Rust's cast saturates where C++'s is undefined"
        )]
        Ok(price as u32)
    }

    /// A value of the wrong type: still checked for well-formedness first,
    /// so a grammar error outranks the type error.
    fn wrong_type(&mut self, depth: usize) -> Result<(), QuoteParseError> {
        self.skip_value(depth)?;
        Err(QuoteParseError::WrongType)
    }

    /// Any JSON value at `depth`, read and dropped.
    fn skip_value(&mut self, depth: usize) -> Result<(), QuoteParseError> {
        if depth > MAX_DEPTH {
            return Err(QuoteParseError::TooDeep);
        }
        self.whitespace();
        match self.peek().ok_or(QuoteParseError::Truncated)? {
            b'{' => self.object(depth, |reader, _, depth| reader.skip_value(depth)),
            b'[' => self.array(depth),
            b'"' => {
                self.bump();
                self.string_body().map(drop)
            }
            b't' => self.literal(b"true"),
            b'f' => self.literal(b"false"),
            b'n' => self.literal(b"null"),
            b'-' | b'0'..=b'9' => self.number().map(drop),
            _ => Err(QuoteParseError::Unexpected),
        }
    }

    fn array(&mut self, depth: usize) -> Result<(), QuoteParseError> {
        self.expect(b'[')?;
        self.whitespace();
        if self.peek() == Some(b']') {
            self.bump();
            return Ok(());
        }
        loop {
            self.skip_value(depth.saturating_add(1))?;
            self.whitespace();
            match self.next()? {
                b',' => {}
                b']' => return Ok(()),
                _ => return Err(QuoteParseError::Unexpected),
            }
        }
    }

    /// A string after its opening quote, escapes decoded.
    fn string_body(&mut self) -> Result<String, QuoteParseError> {
        let mut out = Vec::new();
        loop {
            match self.next()? {
                b'"' => break,
                b'\\' => {
                    let decoded = match self.next()? {
                        b'"' => '"',
                        b'\\' => '\\',
                        b'/' => '/',
                        b'b' => '\u{8}',
                        b'f' => '\u{c}',
                        b'n' => '\n',
                        b'r' => '\r',
                        b't' => '\t',
                        b'u' => self.unicode_escape()?,
                        _ => return Err(QuoteParseError::Unexpected),
                    };
                    let mut utf8 = [0; 4];
                    out.extend_from_slice(decoded.encode_utf8(&mut utf8).as_bytes());
                }
                byte if byte < 0x20 => return Err(QuoteParseError::Unexpected),
                byte => out.push(byte),
            }
        }
        String::from_utf8(out).map_err(|_| QuoteParseError::Unexpected)
    }

    /// `\uXXXX`, a surrogate pair joined.
    fn unicode_escape(&mut self) -> Result<char, QuoteParseError> {
        const HIGH: core::ops::RangeInclusive<u32> = 0xd800..=0xdbff;
        const LOW: core::ops::RangeInclusive<u32> = 0xdc00..=0xdfff;
        let first = self.hex4()?;
        let code = if HIGH.contains(&first) {
            self.literal(b"\\u")?;
            let second = self.hex4()?;
            if !LOW.contains(&second) {
                return Err(QuoteParseError::Unexpected);
            }
            // A surrogate pair (both ranges checked above).
            0x1_0000_u32.saturating_add(
                (first.saturating_sub(0xd800) << 10) | second.saturating_sub(0xdc00),
            )
        } else {
            first
        };
        char::from_u32(code).ok_or(QuoteParseError::Unexpected)
    }

    fn hex4(&mut self) -> Result<u32, QuoteParseError> {
        let mut value = 0_u32;
        for _ in 0..4 {
            let digit = char::from(self.next()?)
                .to_digit(16)
                .ok_or(QuoteParseError::Unexpected)?;
            value = value << 4 | digit;
        }
        Ok(value)
    }

    /// RFC 8259's number grammar, then `f64`.
    fn number(&mut self) -> Result<f64, QuoteParseError> {
        let start = self.at;
        if self.peek() == Some(b'-') {
            self.bump();
        }
        match self.next()? {
            b'0' => {}
            b'1'..=b'9' => self.digits(),
            _ => return Err(QuoteParseError::Unexpected),
        }
        if self.peek() == Some(b'.') {
            self.bump();
            self.one_or_more_digits()?;
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.bump();
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.bump();
            }
            self.one_or_more_digits()?;
        }
        let text = self
            .bytes
            .get(start..self.at)
            .and_then(|span| core::str::from_utf8(span).ok())
            .ok_or(QuoteParseError::Unexpected)?;
        text.parse().map_err(|_| QuoteParseError::Unexpected)
    }

    fn digits(&mut self) {
        while matches!(self.peek(), Some(b'0'..=b'9')) {
            self.bump();
        }
    }

    fn one_or_more_digits(&mut self) -> Result<(), QuoteParseError> {
        if !matches!(self.peek(), Some(b'0'..=b'9')) {
            return Err(if self.peek().is_none() {
                QuoteParseError::Truncated
            } else {
                QuoteParseError::Unexpected
            });
        }
        self.digits();
        Ok(())
    }
}

#[cfg(test)]
mod tests;
