//! The rotation tables of GWToolbox's Daily Quests window, transcribed
//! from `Windows/DailyQuestsWindow.cpp` (`origin/dev` `090f4ef59`), in
//! its order. Map ids are GWCA `Constants/Maps.h` `MapID` numbers (the
//! enum counted; each row's comment is its `MapID` name); the coded names
//! are GWToolbox `Constants/EncStrings.h`'s, in [`enc`].
//!
//! Source: transcribed from GWToolbox++ (MIT). Map ids match the client's
//! mission table (`client_ids`); GWCA names are labels only.

use super::{Nicholas, Quest};

/// GWToolbox `Constants/EncStrings.h`'s coded strings the tables name
/// (without the final terminator), by its names.
pub mod enc {
    /// `AbnormalSeeds`.
    pub const ABNORMAL_SEEDS: &[u16] = &[0x2917];
    /// `AllianceBattleBonus`.
    pub const ALLIANCE_BATTLE_BONUS: &[u16] = &[0x8103, 0x0adb];
    /// `AllianceBattles`.
    pub const ALLIANCE_BATTLES: &[u16] = &[
        0x0108, 0x0107, 0x0041, 0x006c, 0x006c, 0x0069, 0x0061, 0x006e, 0x0063, 0x0065, 0x0020,
        0x0042, 0x0061, 0x0074, 0x0074, 0x006c, 0x0065, 0x0073, 0x0001,
    ];
    /// `AlpineSeeds`.
    pub const ALPINE_SEEDS: &[u16] = &[0x294e];
    /// `AmberChunks`.
    pub const AMBER_CHUNKS: &[u16] = &[0x55d0, 0xf8b7, 0xb108, 0x6018];
    /// `AmphibianTongues`.
    pub const AMPHIBIAN_TONGUES: &[u16] = &[0x8102, 0x26d9, 0xabe9, 0x9082, 0x4999];
    /// `AncientEyes`.
    pub const ANCIENT_EYES: &[u16] = &[0x292d];
    /// `AncientKappaShells`.
    pub const ANCIENT_KAPPA_SHELLS: &[u16] = &[0x570b, 0xfe7b, 0xbd8a, 0x7cf4];
    /// `AzureCrest`.
    pub const AZURE_CREST: &[u16] = &[0x56fe, 0xf2b0, 0x8b62, 0x116a];
    /// `AzureRemains`.
    pub const AZURE_REMAINS: &[u16] = &[0x294d];
    /// `BakedHusks`.
    pub const BAKED_HUSKS: &[u16] = &[0x290c];
    /// `BehemothHides`.
    pub const BEHEMOTH_HIDES: &[u16] = &[0x8101, 0x5207, 0xebd7, 0xb733, 0x2e27];
    /// `BehemothJaw`.
    pub const BEHEMOTH_JAW: &[u16] = &[0x292e];
    /// `BerserkerHorns`.
    pub const BERSERKER_HORNS: &[u16] = &[0x8102, 0x26e3, 0xb76f, 0xe56c, 0x01a2];
    /// `BlackPearls`.
    pub const BLACK_PEARLS: &[u16] = &[0x56fb, 0xa16b, 0x9dad, 0x62b6];
    /// `BogSkaleFins`.
    pub const BOG_SKALE_FINS: &[u16] = &[0x2918];
    /// `BoltsofLinen`.
    pub const BOLTSOF_LINEN: &[u16] = &[0x22d5, 0x8371, 0x8ed5, 0x56b4];
    /// `BoneCharms`.
    pub const BONE_CHARMS: &[u16] = &[0x56dd, 0xc82c, 0xb7e0, 0x3eb9];
    /// `BottleofVabbianWine`.
    pub const BOTTLEOF_VABBIAN_WINE: &[u16] = &[0x8101, 0x52ea];
    /// `BowlofSkalefinSoup`.
    pub const BOWLOF_SKALEFIN_SOUP: &[u16] = &[0x8101, 0x42d2, 0xe08b, 0xb81a, 0x0604];
    /// `BranchesofJuniBerries`.
    pub const BRANCHESOF_JUNI_BERRIES: &[u16] = &[0x8101, 0x5721];
    /// `CelestialEssences`.
    pub const CELESTIAL_ESSENCES: &[u16] = &[0x570a, 0x9453, 0x84a6, 0x64d4];
    /// `CharrCarvings`.
    pub const CHARR_CARVINGS: &[u16] = &[0x28ee];
    /// `CharrHide`.
    pub const CHARR_HIDE: &[u16] = &[0x2882];
    /// `ChromaticScale`.
    pub const CHROMATIC_SCALE: &[u16] = &[0x8102, 0x26fa, 0x8e00, 0xea86, 0x3a1d];
    /// `CobaltTalons`.
    pub const COBALT_TALONS: &[u16] = &[0x8101, 0x43ec, 0x8335, 0xbaa8, 0x153c];
    /// `CodexArenaBonus`.
    pub const CODEX_ARENA_BONUS: &[u16] = &[0x8103, 0x0ae3];
    /// `CompetitiveMissionBonus`.
    pub const COMPETITIVE_MISSION_BONUS: &[u16] = &[0x8103, 0x0ae1];
    /// `CopperCrimsonSkullCoins`.
    pub const COPPER_CRIMSON_SKULL_COINS: &[u16] = &[0x56d4, 0x8663, 0xa244, 0x50f5];
    /// `CopperShillings`.
    pub const COPPER_SHILLINGS: &[u16] = &[0x8101, 0x43e4, 0x8d6e, 0x83e5, 0x4c07];
    /// `DecayedOrrEmblems`.
    pub const DECAYED_ORR_EMBLEMS: &[u16] = &[0x2957];
    /// `DemonicRelic`.
    pub const DEMONIC_RELIC: &[u16] = &[0x8101, 0x43e7, 0xd854, 0xc981, 0x54dd];
    /// `DessicatedHydraClaws`.
    pub const DESSICATED_HYDRA_CLAWS: &[u16] = &[0x2923];
    /// `DiamondDjinnEssence`.
    pub const DIAMOND_DJINN_ESSENCE: &[u16] = &[0x8101, 0x43ea, 0xe72e, 0xaa23, 0x3c54];
    /// `DragonRoot`.
    pub const DRAGON_ROOT: &[u16] = &[0x56e5, 0x922d, 0xcf17, 0x7258];
    /// `DrakeKabob`.
    pub const DRAKE_KABOB: &[u16] = &[0x8101, 0x42d1, 0xfb15, 0xd39e, 0x5a26];
    /// `DredgeIncisors`.
    pub const DREDGE_INCISORS: &[u16] = &[0x56e4, 0xdf8c, 0xad76, 0x3958];
    /// `DullCarapaces`.
    pub const DULL_CARAPACES: &[u16] = &[0x28f0];
    /// `DwarvenAles`.
    pub const DWARVEN_ALES: &[u16] = &[0x22c1];
    /// `ElonianLeatherSquares`.
    pub const ELONIAN_LEATHER_SQUARES: &[u16] = &[0x22e6, 0xe8f4, 0xa898, 0x75cb];
    /// `ElonianSupportBonus`.
    pub const ELONIAN_SUPPORT_BONUS: &[u16] = &[0x8103, 0x0aeb];
    /// `EnchantedLodestones`.
    pub const ENCHANTED_LODESTONES: &[u16] = &[0x2908];
    /// `EnslavementStones`.
    pub const ENSLAVEMENT_STONES: &[u16] = &[0x2954];
    /// `ExtraLuckBonus`.
    pub const EXTRA_LUCK_BONUS: &[u16] = &[0x8103, 0x0ae9];
    /// `FactionSupportBonus`.
    pub const FACTION_SUPPORT_BONUS: &[u16] = &[0x8103, 0x0ae5];
    /// `FactionsEliteBonus`.
    pub const FACTIONS_ELITE_BONUS: &[u16] = &[0x8103, 0x0aef];
    /// `FeatheredAvicaraScalps`.
    pub const FEATHERED_AVICARA_SCALPS: &[u16] = &[0x294f];
    /// `FeatheredCaromiScalps`.
    pub const FEATHERED_CAROMI_SCALPS: &[u16] = &[0x2919];
    /// `FeatheredScalps`.
    pub const FEATHERED_SCALPS: &[u16] = &[0x56f6, 0xb464, 0x9a9e, 0x11ef];
    /// `FetidCarapaces`.
    pub const FETID_CARAPACES: &[u16] = &[0x293c];
    /// `FibrousMandragorRoots`.
    pub const FIBROUS_MANDRAGOR_ROOTS: &[u16] = &[0x8102, 0x26e8, 0xc0db, 0xd26e, 0x4711];
    /// `ForestMinotaurHorns`.
    pub const FOREST_MINOTAUR_HORNS: &[u16] = &[0x2915];
    /// `ForgottenSeals`.
    pub const FORGOTTEN_SEALS: &[u16] = &[0x2928];
    /// `ForgottenTrinketBoxes`.
    pub const FORGOTTEN_TRINKET_BOXES: &[u16] = &[0x56eb, 0xb8b7, 0xf734, 0x2985];
    /// `FrigidHearts`.
    pub const FRIGID_HEARTS: &[u16] = &[0x294b];
    /// `FrigidMandragorHusks`.
    pub const FRIGID_MANDRAGOR_HUSKS: &[u16] = &[0x8102, 0x26df, 0xf8e8, 0x8acb, 0x58b4];
    /// `FrostedGriffonWings`.
    pub const FROSTED_GRIFFON_WINGS: &[u16] = &[0x294a];
    /// `FrostfireFangs`.
    pub const FROSTFIRE_FANGS: &[u16] = &[0x2946];
    /// `GargoyleSkulls`.
    pub const GARGOYLE_SKULLS: &[u16] = &[0x28f8];
    /// `Geode`.
    pub const GEODE: &[u16] = &[0x8101, 0x5206, 0x8286, 0xfefa, 0x191c];
    /// `GloomSeed`.
    pub const GLOOM_SEED: &[u16] = &[0x296a];
    /// `GlowingHearts`.
    pub const GLOWING_HEARTS: &[u16] = &[0x2914];
    /// `GoldCrimsonSkullCoin`.
    pub const GOLD_CRIMSON_SKULL_COIN: &[u16] = &[0x56d5, 0x8b0f, 0xab5b, 0x08a6];
    /// `GoldDoubloon`.
    pub const GOLD_DOUBLOON: &[u16] = &[0x8101, 0x43e5, 0xa891, 0xa83a, 0x426d];
    /// `GrawlNecklaces`.
    pub const GRAWL_NECKLACES: &[u16] = &[0x290a];
    /// `GruesomeRibcages`.
    pub const GRUESOME_RIBCAGES: &[u16] = &[0x293f];
    /// `GuardianMoss`.
    pub const GUARDIAN_MOSS: &[u16] = &[0x5703, 0xe1cc, 0xfe29, 0x4525];
    /// `GuildVersusGuild`.
    pub const GUILD_VERSUS_GUILD: &[u16] = &[0x8102, 0x58b6, 0xfe7c, 0xb94e, 0x2209];
    /// `GuildVersusGuildBonus`.
    pub const GUILD_VERSUS_GUILD_BONUS: &[u16] = &[0x8103, 0x0ad9];
    /// `HardenedHumps`.
    pub const HARDENED_HUMPS: &[u16] = &[0x2910];
    /// `HeketTongues`.
    pub const HEKET_TONGUES: &[u16] = &[0x8101, 0x583e, 0xe3f5, 0x87a2, 0x194f];
    /// `HeroesAscentBonus`.
    pub const HEROES_ASCENT_BONUS: &[u16] = &[0x8103, 0x0adf];
    /// `Herring`.
    pub const HERRING: &[u16] = &[0x8102, 0x26d1];
    /// `IcyHumps`.
    pub const ICY_HUMPS: &[u16] = &[0x2947];
    /// `IcyLodestones`.
    pub const ICY_LODESTONES: &[u16] = &[0x28ef];
    /// `InscribedShards`.
    pub const INSCRIBED_SHARDS: &[u16] = &[0x8101, 0x43d0, 0x843d, 0x98d1, 0x775c];
    /// `InsectCarapaces`.
    pub const INSECT_CARAPACES: &[u16] = &[0x8101, 0x43f7, 0xfd85, 0x9d52, 0x6dfa];
    /// `IntricateGrawlNecklaces`.
    pub const INTRICATE_GRAWL_NECKLACES: &[u16] = &[0x2950];
    /// `JadeBracelets`.
    pub const JADE_BRACELETS: &[u16] = &[0x56d7, 0xdd87, 0x8a67, 0x167d];
    /// `JadeMandibles`.
    pub const JADE_MANDIBLES: &[u16] = &[0x2926];
    /// `JadeiteShards`.
    pub const JADEITE_SHARDS: &[u16] = &[0x55d1, 0xd189, 0x845a, 0x7164];
    /// `JotunPelt`.
    pub const JOTUN_PELT: &[u16] = &[0x8102, 0x26e2, 0xc8e7, 0x8b1f, 0x716a];
    /// `JungleTrollTusks`.
    pub const JUNGLE_TROLL_TUSKS: &[u16] = &[0x2934];
    /// `KeenOniTalon`.
    pub const KEEN_ONI_TALON: &[u16] = &[0x5701, 0xd258, 0xc958, 0x506f];
    /// `KournanPendants`.
    pub const KOURNAN_PENDANTS: &[u16] = &[0x8101, 0x43e9, 0xdbd0, 0xa0c6, 0x4af1];
    /// `KraitSkins`.
    pub const KRAIT_SKINS: &[u16] = &[0x8102, 0x26f4, 0xe764, 0xc908, 0x52e2];
    /// `KrakenEyes`.
    pub const KRAKEN_EYES: &[u16] = &[0x56fd, 0xc65f, 0xf6f1, 0x26b4];
    /// `LeatheryClaws`.
    pub const LEATHERY_CLAWS: &[u16] = &[0x2941];
    /// `LuminousStone`.
    pub const LUMINOUS_STONE: &[u16] = &[0x8101, 0x4e35, 0xd63f, 0xcab4, 0x0dd1];
    /// `MaguumaManes`.
    pub const MAGUUMA_MANES: &[u16] = &[0x292f];
    /// `MaguumaSpiderWeb`.
    pub const MAGUUMA_SPIDER_WEB: &[u16] = &[0x288c];
    /// `MahgoClaw`.
    pub const MAHGO_CLAW: &[u16] = &[0x2960];
    /// `MandragorRootCake`.
    pub const MANDRAGOR_ROOT_CAKE: &[u16] = &[0x8101, 0x52e9, 0xa18f, 0x8fe1, 0x3ee9];
    /// `MandragorSwamproots`.
    pub const MANDRAGOR_SWAMPROOTS: &[u16] = &[0x8101, 0x5840, 0xb4f5, 0xb2a7, 0x5e0f];
    /// `MantidPincers`.
    pub const MANTID_PINCERS: &[u16] = &[0x56ef, 0xd1d8, 0xc773, 0x2c26];
    /// `MargoniteMasks`.
    pub const MARGONITE_MASKS: &[u16] = &[0x8101, 0x43e8, 0xbebd, 0xf09a, 0x4455];
    /// `MassiveJawbone`.
    pub const MASSIVE_JAWBONE: &[u16] = &[0x2921];
    /// `MergoyleSkulls`.
    pub const MERGOYLE_SKULLS: &[u16] = &[0x2911];
    /// `MinotaurHorns`.
    pub const MINOTAUR_HORNS: &[u16] = &[0x2924];
    /// `ModniirManes`.
    pub const MODNIIR_MANES: &[u16] = &[0x8102, 0x26e0, 0xa884, 0xe2d3, 0x7e01];
    /// `MoonShells`.
    pub const MOON_SHELLS: &[u16] = &[0x6ccd, 0xc6fd, 0xa37b, 0x3529];
    /// `MossyMandibles`.
    pub const MOSSY_MANDIBLES: &[u16] = &[0x2932];
    /// `MountainTrollTusks`.
    pub const MOUNTAIN_TROLL_TUSKS: &[u16] = &[0x2951];
    /// `MummyWrappings`.
    pub const MUMMY_WRAPPINGS: &[u16] = &[0x8101, 0x43eb, 0xf92d, 0xd469, 0x73a8];
    /// `MursaatTokens`.
    pub const MURSAAT_TOKENS: &[u16] = &[0x292b];
    /// `NagaHides`.
    pub const NAGA_HIDES: &[u16] = &[0x56f2, 0x876e, 0xeacb, 0x0730];
    /// `NagaSkins`.
    pub const NAGA_SKINS: &[u16] = &[0x5702, 0xa954, 0x959d, 0x51b8];
    /// `NicholasTheTraveller`.
    pub const NICHOLAS_THE_TRAVELLER: &[u16] = &[0x8102, 0x5362, 0xb438, 0x9c87, 0x4547];
    /// `NorthernSupportBonus`.
    pub const NORTHERN_SUPPORT_BONUS: &[u16] = &[0x8103, 0x0af1];
    /// `PahnaiSalad`.
    pub const PAHNAI_SALAD: &[u16] = &[0x8101, 0x42d3, 0xd9e7, 0xd4e3, 0x259e];
    /// `PantheonBonus`.
    pub const PANTHEON_BONUS: &[u16] = &[0x8103, 0x0af5];
    /// `PhantomResidue`.
    pub const PHANTOM_RESIDUE: &[u16] = &[0x2937];
    /// `PilesofElementalDust`.
    pub const PILESOF_ELEMENTAL_DUST: &[u16] = &[0x8102, 0x26e7, 0xc330, 0xc111, 0x4058];
    /// `PillagedGoods`.
    pub const PILLAGED_GOODS: &[u16] = &[0x8101, 0x52ee, 0xbf76, 0xe319, 0x2b39];
    /// `PlagueIdols`.
    pub const PLAGUE_IDOLS: &[u16] = &[0x56d3, 0xa490, 0xe607, 0x11b6];
    /// `PutridCysts`.
    pub const PUTRID_CYSTS: &[u16] = &[0x56ed, 0xe607, 0x9b27, 0x7299];
    /// `QuetzalCrests`.
    pub const QUETZAL_CRESTS: &[u16] = &[0x8102, 0x26dc, 0xadf9, 0x8d4b, 0x6575];
    /// `RandomArenasBonus`.
    pub const RANDOM_ARENAS_BONUS: &[u16] = &[0x8103, 0x0add];
    /// `RedIrisFlowers`.
    pub const RED_IRIS_FLOWERS: &[u16] = &[0x271e, 0xdbdf, 0xbbd8, 0x34cb];
    /// `RoaringEtherClaws`.
    pub const ROARING_ETHER_CLAWS: &[u16] = &[0x8101, 0x5208, 0xa22c, 0xc074, 0x2373];
    /// `RoaringEtherHeart`.
    pub const ROARING_ETHER_HEART: &[u16] = &[0x8101, 0x52ed, 0x86e9, 0xcef3, 0x69d3];
    /// `RollsofParchment`.
    pub const ROLLSOF_PARCHMENT: &[u16] = &[0x22ee, 0xf65a, 0x86e6, 0x1c6c];
    /// `RotWallowTusks`.
    pub const ROT_WALLOW_TUSKS: &[u16] = &[0x56fc, 0xd503, 0x9d77, 0x730c];
    /// `RubyDjinnEssence`.
    pub const RUBY_DJINN_ESSENCE: &[u16] = &[0x8101, 0x43f3, 0xf5f8, 0xc245, 0x41f2];
    /// `SandblastedLodestone`.
    pub const SANDBLASTED_LODESTONE: &[u16] = &[0x8101, 0x43d2, 0x8cb3, 0xfc99, 0x602f];
    /// `SapphireDjinnEssence`.
    pub const SAPPHIRE_DJINN_ESSENCE: &[u16] = &[0x8101, 0x57dd, 0xf97d, 0xb5ad, 0x21ff];
    /// `SaurianBones`.
    pub const SAURIAN_BONES: &[u16] = &[0x8102, 0x26d8, 0xb5b9, 0x9af6, 0x42d6];
    /// `ScorchedLodestones`.
    pub const SCORCHED_LODESTONES: &[u16] = &[0x2943];
    /// `SentientLodestone`.
    pub const SENTIENT_LODESTONE: &[u16] = &[0x8101, 0x43fa, 0xa429, 0xc255, 0x23c4];
    /// `SentientSeeds`.
    pub const SENTIENT_SEEDS: &[u16] = &[0x8101, 0x43de, 0xd124, 0xa4d9, 0x7d4a];
    /// `SentientSpores`.
    pub const SENTIENT_SPORES: &[u16] = &[0x8101, 0x583d, 0xb904, 0xf476, 0x59a7];
    /// `ShadowyRemnants`.
    pub const SHADOWY_REMNANTS: &[u16] = &[0x2916];
    /// `ShiverpeakManes`.
    pub const SHIVERPEAK_MANES: &[u16] = &[0x2945];
    /// `ShriveledEyes`.
    pub const SHRIVELED_EYES: &[u16] = &[0x291b];
    /// `SilverBullionCoins`.
    pub const SILVER_BULLION_COINS: &[u16] = &[0x8101, 0x43e6, 0xbe4c, 0xe956, 0x0780];
    /// `SingedGargoyleSkulls`.
    pub const SINGED_GARGOYLE_SKULLS: &[u16] = &[0x293d];
    /// `SkaleFinPreSearing`.
    pub const SKALE_FIN_PRE_SEARING: &[u16] = &[0x2906];
    /// `SkeletalLimbs`.
    pub const SKELETAL_LIMBS: &[u16] = &[0x2907];
    /// `SkelkClaws`.
    pub const SKELK_CLAWS: &[u16] = &[0x8102, 0x26dd, 0x85c5, 0xd98f, 0x5ccb];
    /// `SkreeWings`.
    pub const SKREE_WINGS: &[u16] = &[0x8101, 0x43f0, 0xff3b, 0x8e3e, 0x20b1];
    /// `SkullJuju`.
    pub const SKULL_JUJU: &[u16] = &[0x56e0, 0xfbeb, 0xa429, 0x07b5];
    /// `SoulStones`.
    pub const SOUL_STONES: &[u16] = &[0x5706, 0xc61f, 0xf23d, 0x03c4];
    /// `SpiderLegs`.
    pub const SPIDER_LEGS: &[u16] = &[0x28ea];
    /// `SpikedCrest`.
    pub const SPIKED_CREST: &[u16] = &[0x290f];
    /// `SpiritwoodPlanks`.
    pub const SPIRITWOOD_PLANKS: &[u16] = &[0x22f3, 0xa11c, 0xc924, 0x5e15];
    /// `StolenSupplies`.
    pub const STOLEN_SUPPLIES: &[u16] = &[0x56fa, 0xe3ab, 0xa19e, 0x5d6a];
    /// `StoneCarving`.
    pub const STONE_CARVING: &[u16] = &[0x56e6, 0xb928, 0x9fa2, 0x43e1];
    /// `StoneGrawlNecklaces`.
    pub const STONE_GRAWL_NECKLACES: &[u16] = &[0x8102, 0x26ea, 0x8a6f, 0xd31c, 0x31dd];
    /// `StoneSummitBadges`.
    pub const STONE_SUMMIT_BADGES: &[u16] = &[0x2955];
    /// `StormyEye`.
    pub const STORMY_EYE: &[u16] = &[0x293a];
    /// `SuperbCharrCarvings`.
    pub const SUPERB_CHARR_CARVINGS: &[u16] = &[0x8102, 0x26e9, 0x96d3, 0x8e81, 0x64d1];
    /// `TangledSeeds`.
    pub const TANGLED_SEEDS: &[u16] = &[0x2931];
    /// `TemperedGlassVials`.
    pub const TEMPERED_GLASS_VIALS: &[u16] = &[0x22e2, 0xce9b, 0x8771, 0x7dc7];
    /// `ThornyCarapaces`.
    pub const THORNY_CARAPACES: &[u16] = &[0x2930];
    /// `TopazCrest`.
    pub const TOPAZ_CREST: &[u16] = &[0x291f];
    /// `Truffle`.
    pub const TRUFFLE: &[u16] = &[0x56df, 0xfee4, 0xca2d, 0x027a];
    /// `UnnaturalSeeds`.
    pub const UNNATURAL_SEEDS: &[u16] = &[0x2903];
    /// `VerminHides`.
    pub const VERMIN_HIDES: &[u16] = &[0x5707, 0xf70e, 0xcaa2, 0x5cc5];
    /// `VialsofInk`.
    pub const VIALSOF_INK: &[u16] = &[0x22e7, 0xc1da, 0xf2c1, 0x452a];
    /// `WantedByTheShiningBlade`.
    pub const WANTED_BY_THE_SHINING_BLADE: &[u16] = &[0x8102, 0x63d6, 0xa268, 0xede8, 0x5d6d];
    /// `WaterDjinnEssence`.
    pub const WATER_DJINN_ESSENCE: &[u16] = &[0x8101, 0x583c, 0xd7b3, 0xdd92, 0x598f];
    /// `WeaverLegs`.
    pub const WEAVER_LEGS: &[u16] = &[0x8102, 0x26da, 0x950e, 0x82f1, 0x0a3d];
    /// `WornBelts`.
    pub const WORN_BELTS: &[u16] = &[0x28fe];
    /// `ZaishenBounty`.
    pub const ZAISHEN_BOUNTY: &[u16] = &[0x8102, 0x545b, 0xd046, 0xbf3f, 0x615f];
    /// `ZaishenBountyBonus`.
    pub const ZAISHEN_BOUNTY_BONUS: &[u16] = &[0x8103, 0x0aed];
    /// `ZaishenCombat`.
    pub const ZAISHEN_COMBAT: &[u16] = &[0x8102, 0x545d, 0xbaed, 0xd4b5, 0x2c72];
    /// `ZaishenMission`.
    pub const ZAISHEN_MISSION: &[u16] = &[0x8102, 0x5457, 0xdef1, 0xeacd, 0x5edb];
    /// `ZaishenMissionBonus`.
    pub const ZAISHEN_MISSION_BONUS: &[u16] = &[0x8103, 0x0af3];
    /// `ZaishenQuest_GOLEM`.
    pub const ZAISHEN_QUEST_GOLEM: &[u16] = &[0x8102, 0x56cd, 0xb82d, 0x940d, 0x5815];
    /// `ZaishenVanquish`.
    pub const ZAISHEN_VANQUISH: &[u16] = &[0x8102, 0x5459, 0x9068, 0xc6dd, 0x0679];
    /// `ZaishenVanquish_Fahranur_the_First_City`.
    pub const ZAISHEN_VANQUISH_FAHRANUR_THE_FIRST_CITY: &[u16] =
        &[0x8102, 0x5817, 0xe668, 0x9a08, 0x716f];
    /// `ZaishenVanquishingBonus`.
    pub const ZAISHEN_VANQUISHING_BONUS: &[u16] = &[0x8103, 0x0ae7];
}

/// `zaishen_mission_cycles` (`DailyQuestsWindow.cpp` 498–568).
pub const ZAISHEN_MISSION: [Quest; 69] = [
    Quest::map(119),                             // Augury_Rock_mission
    Quest::map(435),                             // Grand_Court_of_Sebelkeh
    Quest::map(22),                              // Ice_Caves_of_Sorrow
    Quest::map(225),                             // Raisu_Palace_outpost_mission
    Quest::map(478),                             // Gate_of_Desolation
    Quest::map(117),                             // Thirsty_River
    Quest::map(492),                             // Blacktide_Den
    Quest::map(761),                             // Against_the_Charr_mission
    Quest::map(123),                             // Abaddons_Mouth
    Quest::map(477),                             // Nundu_Bay
    Quest::map(16),                              // Divinity_Coast
    Quest::map(213),                             // Zen_Daijun_outpost_mission
    Quest::map(426),                             // Pogahn_Passage
    Quest::map(217),                             // Tahnnakai_Temple_outpost_mission
    Quest::map(28),                              // The_Great_Northern_Wall
    Quest::map(434),                             // Dasha_Vestibule
    Quest::map(11),                              // The_Wilds
    Quest::map(204),                             // Unwaking_Waters_mission
    Quest::map(544),                             // Chahbek_Village
    Quest::map(12),                              // Aurora_Glade
    Quest::map(765),                             // A_Time_for_Heroes_mission
    Quest::map(493),                             // Consulate_Docks
    Quest::map(122),                             // Ring_of_Fire
    Quest::map(216),                             // Nahpui_Quarter_outpost_mission
    Quest::map(120),                             // The_Dragons_Lair
    Quest::map(433),                             // Dzagonur_Bastion
    Quest::map(15),                              // DAlessio_Seaboard
    Quest::map(763),                             // Assault_on_the_Stronghold_mission
    Quest::map(222),                             // The_Eternal_Grove_outpost_mission
    Quest::map(19),                              // Sanctum_Cay
    Quest::map(425),                             // Rilohn_Refuge
    Quest::map(762),                             // Warband_of_brothers_mission
    Quest::map(25),                              // Borlis_Pass
    Quest::map(226),                             // Imperial_Sanctum_outpost_mission
    Quest::map(427),                             // Moddok_Crevice
    Quest::map(32),                              // Nolani_Academy
    Quest::map(764),                             // Destructions_Depths_mission
    Quest::map(421),                             // Venta_Cemetery
    Quest::map(29),                              // Fort_Ranik
    Quest::map(768),                             // A_Gate_Too_Far_mission
    Quest::map(214),                             // Minister_Chos_Estate_outpost_mission
    Quest::map(23),                              // Thunderhead_Keep
    Quest::map(428),                             // Tihark_Orchard
    Quest::map(759),                             // Finding_the_Bloodstone_mission
    Quest::map(116),                             // Dunes_of_Despair
    Quest::map(215),                             // Vizunah_Square_mission
    Quest::map(491),                             // Jokanur_Diggings
    Quest::map(24),                              // Iron_Mines_of_Moladune
    Quest::map(424),                             // Kodonur_Crossroads
    Quest::coded(760, enc::ZAISHEN_QUEST_GOLEM), // Genius_Operated_Living_Enchanted_Manifestation_mission
    Quest::map(218),                             // Arborstone_outpost_mission
    Quest::map(14),                              // Gates_of_Kryta
    Quest::map(495),                             // Gate_of_Madness
    Quest::map(769),                             // The_Elusive_Golemancer_mission
    Quest::map(73),                              // Riverside_Province
    Quest::map(219),                             // Boreas_Seabed_outpost_mission
    Quest::map(480),                             // Ruins_of_Morah
    Quest::map(124),                             // Hells_Precipice
    Quest::map(30),                              // Ruins_of_Surmia
    Quest::map(766),                             // Curse_of_the_Nornbear_mission
    Quest::map(220),                             // Sunjiang_District_outpost_mission
    Quest::map(118),                             // Elona_Reach
    Quest::map(494),                             // Gate_of_Pain
    Quest::map(767),                             // Blood_Washes_Blood_mission
    Quest::map(10),                              // Bloodstone_Fen
    Quest::map(476),                             // Jennurs_Horde
    Quest::map(224),                             // Gyala_Hatchery_outpost_mission
    Quest::map(496),                             // Abaddons_Gate
    Quest::map(21),                              // The_Frost_Gate
];

/// `zaishen_bounty_cycles` (`DailyQuestsWindow.cpp` 111–178).
pub const ZAISHEN_BOUNTY: [Quest; 66] = [
    Quest::literal(443, "Droajam, Mage of the Sands"), // Poisoned_Outcrops
    Quest::literal(265, "Royen Beastkeeper"),          // Nahpui_Quarter_explorable
    Quest::literal(612, "Eldritch Ettin"),             // Bloodstone_Caves_Level_1
    Quest::literal(72, "Vengeful Aatxe"),              // The_Underworld
    Quest::literal(704, "Fronis Irontoe"),             // Fronis_Irontoes_Lair_mission
    Quest::literal(266, "Urgoz"),                      // Urgozs_Warren
    Quest::literal(548, "Fenrir"),                     // Norrhart_Domains
    Quest::literal(577, "Selvetarm"),                  // Slavers_Exile_Level_1
    Quest::literal(144, "Mohby Windbeak"),             // Gyala_Hatchery
    Quest::literal(72, "Charged Blackness"),           // The_Underworld
    Quest::literal(60, "Rotscale"),                    // Majestys_Rest
    Quest::literal(604, "Zoldark the Unholy"),         // Vloxen_Excavations_Level_1
    Quest::literal(399, "Korshek the Immolated"),      // Forum_Highlands
    Quest::literal(513, "Myish, Lady of the Lake"),    // Drakkar_Lake
    Quest::literal(630, "Frostmaw the Kinslayer"),     // Frostmaws_Burrows_Level_1
    Quest::literal(227, "Kunvie Firewing"),            // Unwaking_Waters
    Quest::literal(615, "Z'him Monns"),                // Bogroot_Growths_Level_1
    Quest::literal(474, "The Greater Darkness"),       // Domain_of_Anguish
    Quest::literal(578, "TPS Regulator Golem"),        // Oolas_Lab_Level_1
    Quest::literal(617, "Plague of Destruction"),      // Ravens_Point_Level_1
    Quest::literal(82, "The Darknesses"),              // Tomb_of_the_Primeval_Kings
    Quest::literal(369, "Admiral Kantoh"),             // Jahai_Bluffs
    Quest::literal(651, "Borrguus Blisterbark"),       // Sacnoth_Valley
    Quest::literal(577, "Forgewight"),                 // Slavers_Exile_Level_1
    Quest::literal(241, "Baubao Wavewrath"),           // The_Undercity
    Quest::literal(501, "Joffs the Mitigator"),        // Riven_Earth
    Quest::literal(573, "Rragar Maneater"),            // Rragars_Menagerie_Level_1
    Quest::literal(241, "Chung, the Attuned"),         // The_Undercity
    Quest::literal(474, "Lord Jadoth"),                // Domain_of_Anguish
    Quest::literal(513, "Nulfastu, Earthbound"),       // Drakkar_Lake
    Quest::literal(190, "The Iron Forgeman"),          // Sorrows_Furnace
    Quest::literal(607, "Magmus"),                     // Heart_of_the_Shiverpeaks_Level_1
    Quest::literal(558, "Mobrin, Lord of the Marsh"),  // Sparkfly_Swamp
    Quest::literal(406, "Jarimiya the Unmerciful"),    // Vehtendi_Valley
    Quest::literal(577, "Duncan the Black"),           // Slavers_Exile_Level_1
    Quest::literal(269, "Quansong Spiritspeak"),       // Tahnnakai_Temple_explorable
    Quest::literal(474, "The Stygian Underlords"),     // Domain_of_Anguish
    Quest::literal(651, "Fozzy Yeoryios"),             // Sacnoth_Valley
    Quest::literal(474, "The Black Beast of Arrgh"),   // Domain_of_Anguish
    Quest::literal(584, "Arachni"),                    // Arachnis_Haunt_Level_1
    Quest::literal(72, "The Four Horsemen"),           // The_Underworld
    Quest::literal(628, "Remnant of Antiquities"),     // Sepulchre_of_Dragrimmar_Level_1
    Quest::literal(205, "Arbor Earthcall"),            // Morostav_Trail
    Quest::literal(475, "Prismatic Ooze"),             // Ooze_Pit_mission
    Quest::literal(34, "Lord Khobay"),                 // The_Fissure_of_Woe
    Quest::literal(448, "Jedeh the Mighty"),           // Crystal_Overlook
    Quest::literal(198, "Ssuns, Blessed of Dwayna"),   // Archipelagos
    Quest::literal(577, "Justiciar Thommis"),          // Slavers_Exile_Level_1
    Quest::literal(121, "Harn and Maxine Coldstone"),  // Perdition_Rock
    Quest::literal(572, "Pywatt the Swift"),           // Alcazia_Tangle
    Quest::literal(581, "Fendi Nin"),                  // Shards_of_Orr_Level_1
    Quest::literal(210, "Mungri Magicbox"),            // Ferndale
    Quest::literal(34, "Priest of Menzies"),           // The_Fissure_of_Woe
    Quest::literal(570, "Ilsundur, Lord of Fire"),     // Catacombs_of_Kathandrax_Level_1
    Quest::literal(113, "Kepkhet Marrowfeast"),        // Prophets_Path
    Quest::literal(375, "Commander Wahli"),            // Barbarous_Shore
    Quest::literal(307, "Kanaxai"),                    // The_Deep
    Quest::literal(615, "Khabuus"),                    // Bogroot_Growths_Level_1
    Quest::literal(647, "Molotov Rocktail"),           // Dalada_Uplands
    Quest::literal(474, "The Stygian Lords"),          // Domain_of_Anguish
    Quest::literal(34, "Dragon Lich"),                 // The_Fissure_of_Woe
    Quest::literal(635, "Havok Soulwail"),             // Darkrime_Delves_Level_1
    Quest::literal(31, "Ghial the Bone Dancer"),       // Xaquang_Skyway
    Quest::literal(560, "Murakai, Lady of the Night"), // Cathedral_of_Flames_Level_1
    Quest::literal(577, "Rand Stormweaver"),           // Slavers_Exile_Level_1
    Quest::literal(64, "Verata"),                      // Kessex_Peak
];

/// `zaishen_combat_cycles` (`DailyQuestsWindow.cpp` 326–355).
pub const ZAISHEN_COMBAT: [Quest; 28] = [
    Quest::map(223),                           // The_Jade_Quarry_mission
    Quest::map(796),                           // Codex_Arena_outpost
    Quest::map(330),                           // Heroes_Ascent_outpost
    Quest::coded(71, enc::GUILD_VERSUS_GUILD), // Isle_of_the_Dead_guild_hall
    Quest::coded(71, enc::ALLIANCE_BATTLES),   // Isle_of_the_Dead_guild_hall
    Quest::map(330),                           // Heroes_Ascent_outpost
    Quest::coded(71, enc::GUILD_VERSUS_GUILD), // Isle_of_the_Dead_guild_hall
    Quest::map(796),                           // Codex_Arena_outpost
    Quest::map(221),                           // Fort_Aspenwood_mission
    Quest::map(223),                           // The_Jade_Quarry_mission
    Quest::map(188),                           // Random_Arenas_outpost
    Quest::map(796),                           // Codex_Arena_outpost
    Quest::coded(71, enc::GUILD_VERSUS_GUILD), // Isle_of_the_Dead_guild_hall
    Quest::map(223),                           // The_Jade_Quarry_mission
    Quest::coded(71, enc::ALLIANCE_BATTLES),   // Isle_of_the_Dead_guild_hall
    Quest::map(330),                           // Heroes_Ascent_outpost
    Quest::map(188),                           // Random_Arenas_outpost
    Quest::map(221),                           // Fort_Aspenwood_mission
    Quest::map(223),                           // The_Jade_Quarry_mission
    Quest::map(188),                           // Random_Arenas_outpost
    Quest::map(221),                           // Fort_Aspenwood_mission
    Quest::map(330),                           // Heroes_Ascent_outpost
    Quest::coded(71, enc::ALLIANCE_BATTLES),   // Isle_of_the_Dead_guild_hall
    Quest::coded(71, enc::GUILD_VERSUS_GUILD), // Isle_of_the_Dead_guild_hall
    Quest::map(796),                           // Codex_Arena_outpost
    Quest::map(188),                           // Random_Arenas_outpost
    Quest::map(221),                           // Fort_Aspenwood_mission
    Quest::coded(71, enc::ALLIANCE_BATTLES),   // Isle_of_the_Dead_guild_hall
];

/// `zaishen_vanquish_cycles` (`DailyQuestsWindow.cpp` 358–495).
pub const ZAISHEN_VANQUISH: [Quest; 136] = [
    Quest::map(196),                                                  // Jaya_Bluffs
    Quest::map(395),                                                  // Holdings_of_Chokhin
    Quest::map(499),                                                  // Ice_Cliff_Chasms
    Quest::map(27),                                                   // Griffons_Mouth
    Quest::map(236),                                                  // Kinya_Province
    Quest::map(486),                                                  // Issnur_Isles
    Quest::map(546),                                                  // Jaga_Moraine
    Quest::map(94),                                                   // Ice_Floe
    Quest::map(199),                                                  // Maishang_Hills
    Quest::map(369),                                                  // Jahai_Bluffs
    Quest::map(501),                                                  // Riven_Earth
    Quest::map(87),                                                   // Icedome
    Quest::map(245), // Minister_Chos_Estate_explorable
    Quest::map(488), // Mehtani_Keys
    Quest::map(651), // Sacnoth_Valley
    Quest::map(88),  // Iron_Horse_Mine
    Quest::map(205), // Morostav_Trail
    Quest::map(430), // Plains_of_Jarin
    Quest::map(558), // Sparkfly_Swamp
    Quest::map(64),  // Kessex_Peak
    Quest::map(209), // Mourning_Veil_Falls
    Quest::map(446), // The_Alkali_Pan
    Quest::map(553), // Varajar_Fells
    Quest::map(90),  // Lornars_Pass
    Quest::map(211), // Pongmei_Valley
    Quest::map(384), // The_Floodplain_of_Mahnkelon
    Quest::map(566), // Verdant_Cascades
    Quest::map(60),  // Majestys_Rest
    Quest::map(233), // Raisu_Palace
    Quest::map(413), // The_Hidden_City_of_Ahdashim
    Quest::map(202), // Rheas_Crater
    Quest::map(42),  // Mamnoon_Lagoon
    Quest::map(232), // Shadows_Passage
    Quest::map(419), // The_Mirror_of_Lyss
    Quest::map(313), // Saoshang_Trail
    Quest::map(59),  // Nebo_Terrace
    Quest::map(197), // Shenzun_Tunnels
    Quest::map(439), // The_Ruptured_Heart
    Quest::map(114), // Salt_Flats
    Quest::map(58),  // North_Kryta_Province
    Quest::map(203), // Silent_Surf
    Quest::map(441), // The_Shattered_Ravines
    Quest::map(54),  // Scoundrels_Rise
    Quest::map(33),  // Old_Ascalon
    Quest::map(256), // Sunjiang_District_explorable
    Quest::map(444), // The_Sulfurous_Wastes
    Quest::map(569), // Magus_Stones
    Quest::map(121), // Perdition_Rock
    Quest::map(238), // Sunqua_Vale
    Quest::map(386), // Turais_Procession
    Quest::map(548), // Norrhart_Domains
    Quest::map(104), // Pockmark_Flats
    Quest::map(269), // Tahnnakai_Temple_explorable
    Quest::map(397), // Vehjin_Mines
    Quest::map(443), // Poisoned_Outcrops
    Quest::map(113), // Prophets_Path
    Quest::map(128), // The_Eternal_Grove
    Quest::map(92),  // Tascas_Demise
    Quest::map(402), // Resplendent_Makuun
    Quest::map(45),  // Reed_Bog
    Quest::map(227), // Unwaking_Waters
    Quest::map(63),  // Stingray_Strand
    Quest::map(373), // Sunward_Marches
    Quest::map(101), // Regent_Valley
    Quest::map(239), // Wajjun_Bazaar
    Quest::map(392), // Yatendi_Canyons
    Quest::map(61),  // Twin_Serpent_Lakes
    Quest::map(41),  // Sage_Lands
    Quest::map(31),  // Xaquang_Skyway
    Quest::map(483), // Zehlon_Reach
    Quest::map(48),  // Tangle_Root
    Quest::map(43),  // Silverwood
    Quest::map(246), // Zen_Daijun_explorable
    Quest::map(112), // The_Arid_Sea
    Quest::map(265), // Nahpui_Quarter_explorable
    Quest::map(115), // Skyward_Reach
    Quest::map(108), // The_Scar
    Quest::map(18),  // The_Black_Curtain
    Quest::map(235), // Panjiang_Peninsula
    Quest::map(91),  // Snake_Dance
    Quest::map(99),  // Travelers_Vale
    Quest::map(102), // The_Breach
    Quest::map(484), // Lahtenda_Bog
    Quest::map(93),  // Spearhead_Peak
    Quest::map(200), // Mount_Qinkai
    Quest::map(371), // Marga_Coast
    Quest::map(201), // Melandrus_Hope
    Quest::map(46),  // The_Falls
    Quest::map(437), // Jokos_Domain
    Quest::map(111), // Vulture_Drifts
    Quest::map(404), // Wilderness_of_Bahdza
    Quest::map(17),  // Talmark_Wilderness
    Quest::map(406), // Vehtendi_Valley
    Quest::map(26),  // Talus_Chute
    Quest::map(96),  // Mineral_Springs
    Quest::map(89),  // Anvil_Rock
    Quest::map(244), // Arborstone_explorable
    Quest::map(95),  // Witmans_Folly
    Quest::map(380), // Arkjok_Ward
    Quest::map(103), // Ascalon_Foothills
    Quest::map(377), // Bahdok_Caverns
    Quest::map(56),  // Cursed_Lands
    Quest::map(572), // Alcazia_Tangle
    Quest::map(198), // Archipelagos
    Quest::map(107), // Eastern_Frontier
    Quest::map(379), // Dejarin_Estate
    Quest::map(62),  // Watchtower_Coast
    Quest::map(485), // Arbor_Bay
    Quest::map(375), // Barbarous_Shore
    Quest::map(100), // Deldrimor_Bowl
    Quest::map(247), // Boreas_Seabed_explorable
    Quest::map(432), // Cliffs_of_Dohjok
    Quest::map(13),  // Diessa_Lowlands
    Quest::map(240), // Bukdek_Byway
    Quest::map(482), // Bjora_Marches
    Quest::map(448), // Crystal_Overlook
    Quest::map(110), // Diviners_Ascent
    Quest::map(647), // Dalada_Uplands
    Quest::map(195), // Drazach_Thicket
    Quest::coded(481, enc::ZAISHEN_VANQUISH_FAHRANUR_THE_FIRST_CITY), // Fahranur_The_First_City
    Quest::map(105), // Dragons_Gullet
    Quest::map(210), // Ferndale
    Quest::map(399), // Forum_Highlands
    Quest::map(97),  // Dreadnoughts_Drift
    Quest::map(513), // Drakkar_Lake
    Quest::map(47),  // Dry_Top
    Quest::map(53),  // Tears_of_the_Fallen
    Quest::map(144), // Gyala_Hatchery
    Quest::map(44),  // Ettins_Back
    Quest::map(382), // Gandara_the_Moon_Fortress
    Quest::map(649), // Grothmar_Wardowns
    Quest::map(106), // Flame_Temple_Corridor
    Quest::map(237), // Haiju_Lagoon
    Quest::map(98),  // Frozen_Forest
    Quest::map(394), // Garden_of_Seborhin
    Quest::map(191), // Grenths_Footprint
];

/// `nicholas_sandford_cycles` (`DailyQuestsWindow.cpp` 89–103).
pub const NICHOLAS_SANDFORD: [Quest; 52] = [
    Quest::coded(0, enc::GRAWL_NECKLACES),
    Quest::coded(0, enc::BAKED_HUSKS),
    Quest::coded(0, enc::SKELETAL_LIMBS),
    Quest::coded(0, enc::UNNATURAL_SEEDS),
    Quest::coded(0, enc::ENCHANTED_LODESTONES),
    Quest::coded(0, enc::SKALE_FIN_PRE_SEARING),
    Quest::coded(0, enc::ICY_LODESTONES),
    Quest::coded(0, enc::GARGOYLE_SKULLS),
    Quest::coded(0, enc::DULL_CARAPACES),
    Quest::coded(0, enc::BAKED_HUSKS),
    Quest::coded(0, enc::RED_IRIS_FLOWERS),
    Quest::coded(0, enc::SPIDER_LEGS),
    Quest::coded(0, enc::SKELETAL_LIMBS),
    Quest::coded(0, enc::CHARR_CARVINGS),
    Quest::coded(0, enc::ENCHANTED_LODESTONES),
    Quest::coded(0, enc::GRAWL_NECKLACES),
    Quest::coded(0, enc::ICY_LODESTONES),
    Quest::coded(0, enc::WORN_BELTS),
    Quest::coded(0, enc::GARGOYLE_SKULLS),
    Quest::coded(0, enc::UNNATURAL_SEEDS),
    Quest::coded(0, enc::SKALE_FIN_PRE_SEARING),
    Quest::coded(0, enc::RED_IRIS_FLOWERS),
    Quest::coded(0, enc::ENCHANTED_LODESTONES),
    Quest::coded(0, enc::SKELETAL_LIMBS),
    Quest::coded(0, enc::CHARR_CARVINGS),
    Quest::coded(0, enc::SPIDER_LEGS),
    Quest::coded(0, enc::BAKED_HUSKS),
    Quest::coded(0, enc::GARGOYLE_SKULLS),
    Quest::coded(0, enc::UNNATURAL_SEEDS),
    Quest::coded(0, enc::ICY_LODESTONES),
    Quest::coded(0, enc::GRAWL_NECKLACES),
    Quest::coded(0, enc::ENCHANTED_LODESTONES),
    Quest::coded(0, enc::WORN_BELTS),
    Quest::coded(0, enc::DULL_CARAPACES),
    Quest::coded(0, enc::SPIDER_LEGS),
    Quest::coded(0, enc::GARGOYLE_SKULLS),
    Quest::coded(0, enc::ICY_LODESTONES),
    Quest::coded(0, enc::UNNATURAL_SEEDS),
    Quest::coded(0, enc::WORN_BELTS),
    Quest::coded(0, enc::GRAWL_NECKLACES),
    Quest::coded(0, enc::BAKED_HUSKS),
    Quest::coded(0, enc::SKELETAL_LIMBS),
    Quest::coded(0, enc::RED_IRIS_FLOWERS),
    Quest::coded(0, enc::CHARR_CARVINGS),
    Quest::coded(0, enc::SKALE_FIN_PRE_SEARING),
    Quest::coded(0, enc::DULL_CARAPACES),
    Quest::coded(0, enc::ENCHANTED_LODESTONES),
    Quest::coded(0, enc::CHARR_CARVINGS),
    Quest::coded(0, enc::SPIDER_LEGS),
    Quest::coded(0, enc::RED_IRIS_FLOWERS),
    Quest::coded(0, enc::WORN_BELTS),
    Quest::coded(0, enc::DULL_CARAPACES),
];

/// `pve_weekly_bonus_cycles` (`DailyQuestsWindow.cpp` 571–573).
pub const WEEKLY_BONUS_PVE: [Quest; 9] = [
    Quest::coded(0, enc::EXTRA_LUCK_BONUS),
    Quest::coded(0, enc::ELONIAN_SUPPORT_BONUS),
    Quest::coded(0, enc::ZAISHEN_BOUNTY_BONUS),
    Quest::coded(0, enc::FACTIONS_ELITE_BONUS),
    Quest::coded(0, enc::NORTHERN_SUPPORT_BONUS),
    Quest::coded(0, enc::ZAISHEN_MISSION_BONUS),
    Quest::coded(0, enc::PANTHEON_BONUS),
    Quest::coded(0, enc::FACTION_SUPPORT_BONUS),
    Quest::coded(0, enc::ZAISHEN_VANQUISHING_BONUS),
];

/// `pvp_weekly_bonus_cycles` (`DailyQuestsWindow.cpp` 576–577).
pub const WEEKLY_BONUS_PVP: [Quest; 6] = [
    Quest::coded(0, enc::RANDOM_ARENAS_BONUS),
    Quest::coded(0, enc::GUILD_VERSUS_GUILD_BONUS),
    Quest::coded(0, enc::COMPETITIVE_MISSION_BONUS),
    Quest::coded(0, enc::HEROES_ASCENT_BONUS),
    Quest::coded(0, enc::CODEX_ARENA_BONUS),
    Quest::coded(0, enc::ALLIANCE_BATTLE_BONUS),
];

/// `nicholas_cycles` (`DailyQuestsWindow.cpp` 185–323): the item, how many
/// make one gift, and where it drops.
pub const NICHOLAS: [Nicholas; 137] = [
    Nicholas::new(enc::RED_IRIS_FLOWERS, 3, 101), // Regent_Valley
    Nicholas::new(enc::FEATHERED_AVICARA_SCALPS, 3, 96), // Mineral_Springs
    Nicholas::new(enc::MARGONITE_MASKS, 2, 443),  // Poisoned_Outcrops
    Nicholas::new(enc::QUETZAL_CRESTS, 2, 572),   // Alcazia_Tangle
    Nicholas::new(enc::PLAGUE_IDOLS, 3, 239),     // Wajjun_Bazaar
    Nicholas::new(enc::AZURE_REMAINS, 2, 97),     // Dreadnoughts_Drift
    Nicholas::new(enc::MANDRAGOR_ROOT_CAKE, 1, 380), // Arkjok_Ward
    Nicholas::new(enc::MAHGO_CLAW, 1, 121),       // Perdition_Rock
    Nicholas::new(enc::MANTID_PINCERS, 5, 313),   // Saoshang_Trail
    Nicholas::new(enc::SENTIENT_SEEDS, 3, 481),   // Fahranur_The_First_City
    Nicholas::new(enc::STONE_GRAWL_NECKLACES, 2, 651), // Sacnoth_Valley
    Nicholas::new(enc::HERRING, 1, 61),           // Twin_Serpent_Lakes
    Nicholas::new(enc::NAGA_SKINS, 3, 200),       // Mount_Qinkai
    Nicholas::new(enc::GLOOM_SEED, 1, 46),        // The_Falls
    Nicholas::new(enc::CHARR_HIDE, 1, 102),       // The_Breach
    Nicholas::new(enc::RUBY_DJINN_ESSENCE, 1, 446), // The_Alkali_Pan
    Nicholas::new(enc::THORNY_CARAPACES, 2, 60),  // Majestys_Rest
    Nicholas::new(enc::BONE_CHARMS, 3, 202),      // Rheas_Crater
    Nicholas::new(enc::MODNIIR_MANES, 3, 553),    // Varajar_Fells
    Nicholas::new(enc::SUPERB_CHARR_CARVINGS, 3, 647), // Dalada_Uplands
    Nicholas::new(enc::ROLLSOF_PARCHMENT, 5, 246), // Zen_Daijun_explorable
    Nicholas::new(enc::ROARING_ETHER_CLAWS, 2, 394), // Garden_of_Seborhin
    Nicholas::new(enc::BRANCHESOF_JUNI_BERRIES, 3, 240), // Bukdek_Byway
    Nicholas::new(enc::SHIVERPEAK_MANES, 3, 100), // Deldrimor_Bowl
    Nicholas::new(enc::FETID_CARAPACES, 3, 107),  // Eastern_Frontier
    Nicholas::new(enc::MOON_SHELLS, 2, 144),      // Gyala_Hatchery
    Nicholas::new(enc::MASSIVE_JAWBONE, 1, 112),  // The_Arid_Sea
    Nicholas::new(enc::CHROMATIC_SCALE, 1, 499),  // Ice_Cliff_Chasms
    Nicholas::new(enc::MURSAAT_TOKENS, 3, 94),    // Ice_Floe
    Nicholas::new(enc::SENTIENT_LODESTONE, 1, 377), // Bahdok_Caverns
    Nicholas::new(enc::JUNGLE_TROLL_TUSKS, 3, 48), // Tangle_Root
    Nicholas::new(enc::SAPPHIRE_DJINN_ESSENCE, 1, 402), // Resplendent_Makuun
    Nicholas::new(enc::STONE_CARVING, 1, 244),    // Arborstone_explorable
    Nicholas::new(enc::FEATHERED_CAROMI_SCALPS, 3, 58), // North_Kryta_Province
    Nicholas::new(enc::PILLAGED_GOODS, 1, 395),   // Holdings_of_Chokhin
    Nicholas::new(enc::GOLD_CRIMSON_SKULL_COIN, 1, 237), // Haiju_Lagoon
    Nicholas::new(enc::JADE_BRACELETS, 3, 269),   // Tahnnakai_Temple_explorable
    Nicholas::new(enc::MINOTAUR_HORNS, 2, 113),   // Prophets_Path
    Nicholas::new(enc::FROSTED_GRIFFON_WINGS, 2, 91), // Snake_Dance
    Nicholas::new(enc::SILVER_BULLION_COINS, 2, 488), // Mehtani_Keys
    Nicholas::new(enc::TRUFFLE, 1, 205),          // Morostav_Trail
    Nicholas::new(enc::SKELK_CLAWS, 3, 566),      // Verdant_Cascades
    Nicholas::new(enc::DESSICATED_HYDRA_CLAWS, 2, 108), // The_Scar
    Nicholas::new(enc::FRIGID_HEARTS, 3, 93),     // Spearhead_Peak
    Nicholas::new(enc::CELESTIAL_ESSENCES, 3, 265), // Nahpui_Quarter_explorable
    Nicholas::new(enc::PHANTOM_RESIDUE, 1, 90),   // Lornars_Pass
    Nicholas::new(enc::DRAKE_KABOB, 1, 486),      // Issnur_Isles
    Nicholas::new(enc::AMBER_CHUNKS, 3, 210),     // Ferndale
    Nicholas::new(enc::GLOWING_HEARTS, 2, 63),    // Stingray_Strand
    Nicholas::new(enc::SAURIAN_BONES, 5, 501),    // Riven_Earth
    Nicholas::new(enc::BEHEMOTH_HIDES, 2, 404),   // Wilderness_of_Bahdza
    Nicholas::new(enc::LUMINOUS_STONE, 1, 448),   // Crystal_Overlook
    Nicholas::new(enc::INTRICATE_GRAWL_NECKLACES, 3, 95), // Witmans_Folly
    Nicholas::new(enc::JADEITE_SHARDS, 3, 232),   // Shadows_Passage
    Nicholas::new(enc::GOLD_DOUBLOON, 1, 375),    // Barbarous_Shore
    Nicholas::new(enc::SHRIVELED_EYES, 2, 115),   // Skyward_Reach
    Nicholas::new(enc::ICY_LODESTONES, 2, 87),    // Icedome
    Nicholas::new(enc::KEEN_ONI_TALON, 1, 203),   // Silent_Surf
    Nicholas::new(enc::HARDENED_HUMPS, 2, 59),    // Nebo_Terrace
    Nicholas::new(enc::PILESOF_ELEMENTAL_DUST, 2, 513), // Drakkar_Lake
    Nicholas::new(enc::NAGA_HIDES, 3, 235),       // Panjiang_Peninsula
    Nicholas::new(enc::SPIRITWOOD_PLANKS, 3, 27), // Griffons_Mouth
    Nicholas::new(enc::STORMY_EYE, 1, 104),       // Pockmark_Flats
    Nicholas::new(enc::SKREE_WINGS, 3, 399),      // Forum_Highlands
    Nicholas::new(enc::SOUL_STONES, 3, 233),      // Raisu_Palace
    Nicholas::new(enc::SPIKED_CREST, 1, 53),      // Tears_of_the_Fallen
    Nicholas::new(enc::DRAGON_ROOT, 1, 195),      // Drazach_Thicket
    Nicholas::new(enc::BERSERKER_HORNS, 3, 546),  // Jaga_Moraine
    Nicholas::new(enc::BEHEMOTH_JAW, 1, 42),      // Mamnoon_Lagoon
    Nicholas::new(enc::BOWLOF_SKALEFIN_SOUP, 1, 483), // Zehlon_Reach
    Nicholas::new(enc::FOREST_MINOTAUR_HORNS, 2, 64), // Kessex_Peak
    Nicholas::new(enc::PUTRID_CYSTS, 3, 256),     // Sunjiang_District_explorable
    Nicholas::new(enc::JADE_MANDIBLES, 2, 114),   // Salt_Flats
    Nicholas::new(enc::MAGUUMA_MANES, 2, 43),     // Silverwood
    Nicholas::new(enc::SKULL_JUJU, 1, 128),       // The_Eternal_Grove
    Nicholas::new(enc::MANDRAGOR_SWAMPROOTS, 3, 484), // Lahtenda_Bog
    Nicholas::new(enc::BOTTLEOF_VABBIAN_WINE, 1, 406), // Vehtendi_Valley
    Nicholas::new(enc::WEAVER_LEGS, 2, 569),      // Magus_Stones
    Nicholas::new(enc::TOPAZ_CREST, 1, 110),      // Diviners_Ascent
    Nicholas::new(enc::ROT_WALLOW_TUSKS, 2, 211), // Pongmei_Valley
    Nicholas::new(enc::FROSTFIRE_FANGS, 2, 89),   // Anvil_Rock
    Nicholas::new(enc::DEMONIC_RELIC, 1, 439),    // The_Ruptured_Heart
    Nicholas::new(enc::ABNORMAL_SEEDS, 2, 17),    // Talmark_Wilderness
    Nicholas::new(enc::DIAMOND_DJINN_ESSENCE, 1, 413), // The_Hidden_City_of_Ahdashim
    Nicholas::new(enc::FORGOTTEN_SEALS, 2, 111),  // Vulture_Drifts
    Nicholas::new(enc::COPPER_CRIMSON_SKULL_COINS, 5, 236), // Kinya_Province
    Nicholas::new(enc::MOSSY_MANDIBLES, 3, 44),   // Ettins_Back
    Nicholas::new(enc::ENSLAVEMENT_STONES, 2, 191), // Grenths_Footprint
    Nicholas::new(enc::ELONIAN_LEATHER_SQUARES, 5, 369), // Jahai_Bluffs
    Nicholas::new(enc::COBALT_TALONS, 2, 397),    // Vehjin_Mines
    Nicholas::new(enc::MAGUUMA_SPIDER_WEB, 1, 45), // Reed_Bog
    Nicholas::new(enc::FORGOTTEN_TRINKET_BOXES, 5, 245), // Minister_Chos_Estate_explorable
    Nicholas::new(enc::ICY_HUMPS, 3, 88),         // Iron_Horse_Mine
    Nicholas::new(enc::SANDBLASTED_LODESTONE, 1, 441), // The_Shattered_Ravines
    Nicholas::new(enc::BLACK_PEARLS, 3, 198),     // Archipelagos
    Nicholas::new(enc::INSECT_CARAPACES, 3, 371), // Marga_Coast
    Nicholas::new(enc::MERGOYLE_SKULLS, 3, 62),   // Watchtower_Coast
    Nicholas::new(enc::DECAYED_ORR_EMBLEMS, 3, 56), // Cursed_Lands
    Nicholas::new(enc::TEMPERED_GLASS_VIALS, 5, 209), // Mourning_Veil_Falls
    Nicholas::new(enc::SCORCHED_LODESTONES, 3, 33), // Old_Ascalon
    Nicholas::new(enc::WATER_DJINN_ESSENCE, 1, 386), // Turais_Procession
    Nicholas::new(enc::GUARDIAN_MOSS, 1, 199),    // Maishang_Hills
    Nicholas::new(enc::DWARVEN_ALES, 6, 384),     // The_Floodplain_of_Mahnkelon
    Nicholas::new(enc::AMPHIBIAN_TONGUES, 2, 558), // Sparkfly_Swamp
    Nicholas::new(enc::ALPINE_SEEDS, 2, 98),      // Frozen_Forest
    Nicholas::new(enc::TANGLED_SEEDS, 2, 47),     // Dry_Top
    Nicholas::new(enc::STOLEN_SUPPLIES, 3, 196),  // Jaya_Bluffs
    Nicholas::new(enc::PAHNAI_SALAD, 1, 430),     // Plains_of_Jarin
    Nicholas::new(enc::VERMIN_HIDES, 3, 31),      // Xaquang_Skyway
    Nicholas::new(enc::ROARING_ETHER_HEART, 1, 419), // The_Mirror_of_Lyss
    Nicholas::new(enc::LEATHERY_CLAWS, 3, 103),   // Ascalon_Foothills
    Nicholas::new(enc::AZURE_CREST, 1, 227),      // Unwaking_Waters
    Nicholas::new(enc::JOTUN_PELT, 1, 482),       // Bjora_Marches
    Nicholas::new(enc::HEKET_TONGUES, 2, 379),    // Dejarin_Estate
    Nicholas::new(enc::MOUNTAIN_TROLL_TUSKS, 5, 26), // Talus_Chute
    Nicholas::new(enc::VIALSOF_INK, 3, 197),      // Shenzun_Tunnels
    Nicholas::new(enc::KOURNAN_PENDANTS, 3, 382), // Gandara_the_Moon_Fortress
    Nicholas::new(enc::SINGED_GARGOYLE_SKULLS, 3, 13), // Diessa_Lowlands
    Nicholas::new(enc::DREDGE_INCISORS, 3, 201),  // Melandrus_Hope
    Nicholas::new(enc::STONE_SUMMIT_BADGES, 3, 92), // Tascas_Demise
    Nicholas::new(enc::KRAIT_SKINS, 3, 485),      // Arbor_Bay
    Nicholas::new(enc::INSCRIBED_SHARDS, 2, 437), // Jokos_Domain
    Nicholas::new(enc::FEATHERED_SCALPS, 3, 238), // Sunqua_Vale
    Nicholas::new(enc::MUMMY_WRAPPINGS, 3, 444),  // The_Sulfurous_Wastes
    Nicholas::new(enc::SHADOWY_REMNANTS, 2, 18),  // The_Black_Curtain
    Nicholas::new(enc::ANCIENT_KAPPA_SHELLS, 3, 241), // The_Undercity
    Nicholas::new(enc::GEODE, 1, 392),            // Yatendi_Canyons
    Nicholas::new(enc::FIBROUS_MANDRAGOR_ROOTS, 2, 649), // Grothmar_Wardowns
    Nicholas::new(enc::GRUESOME_RIBCAGES, 3, 105), // Dragons_Gullet
    Nicholas::new(enc::KRAKEN_EYES, 2, 247),      // Boreas_Seabed_explorable
    Nicholas::new(enc::BOG_SKALE_FINS, 3, 54),    // Scoundrels_Rise
    Nicholas::new(enc::SENTIENT_SPORES, 2, 373),  // Sunward_Marches
    Nicholas::new(enc::ANCIENT_EYES, 2, 41),      // Sage_Lands
    Nicholas::new(enc::COPPER_SHILLINGS, 3, 432), // Cliffs_of_Dohjok
    Nicholas::new(enc::FRIGID_MANDRAGOR_HUSKS, 3, 548), // Norrhart_Domains
    Nicholas::new(enc::BOLTSOF_LINEN, 3, 99),     // Travelers_Vale
    Nicholas::new(enc::CHARR_CARVINGS, 3, 106),   // Flame_Temple_Corridor
];

/// `hard_coded_wanted_by_shining_blade_names` (`DailyQuestsWindow.cpp`
/// 67–69), each a literal without a map (`Initialize` 1629–1635).
pub const WANTED: [Quest; 21] = [
    Quest::literal(0, "Justiciar Kimii"),
    Quest::literal(0, "Zaln the Jaded"),
    Quest::literal(0, "Justiciar Sevaan"),
    Quest::literal(0, "Insatiable Vakar"),
    Quest::literal(0, "Amalek the Unmerciful"),
    Quest::literal(0, "Carnak the Hungry"),
    Quest::literal(0, "Valis the Rampant"),
    Quest::literal(0, "Cerris"),
    Quest::literal(0, "Sarnia the Red-Handed"),
    Quest::literal(0, "Destor the Truth Seeker"),
    Quest::literal(0, "Selenas the Blunt"),
    Quest::literal(0, "Justiciar Amilyn"),
    Quest::literal(0, "Maximilian the Meticulous"),
    Quest::literal(0, "Joh the Hostile"),
    Quest::literal(0, "Barthimus the Provident"),
    Quest::literal(0, "Calamitous"),
    Quest::literal(0, "Greves the Overbearing"),
    Quest::literal(0, "Lev the Condemned"),
    Quest::literal(0, "Justiciar Marron"),
    Quest::literal(0, "Justiciar Kasandra"),
    Quest::literal(0, "Vess the Disputant"),
];

/// `hard_coded_vanguard_names` (`DailyQuestsWindow.cpp` 73–83), literals
/// without a map (`Initialize` 1637–1643).
pub const VANGUARD: [Quest; 9] = [
    Quest::literal(0, "Bandits"),
    Quest::literal(0, "Utini Wupwup"),
    Quest::literal(0, "Ascalonian Noble"),
    Quest::literal(0, "Undead"),
    Quest::literal(0, "Blazefiend Griefblade"),
    Quest::literal(0, "Farmer Hamnet"),
    Quest::literal(0, "Charr"),
    Quest::literal(0, "Countess Nadya"),
    Quest::literal(0, "Footman Tate"),
];
