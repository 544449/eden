//! GWToolbox's Completion window's fixed lists (`CompletionWindow.cpp`,
//! `origin/dev` `090f4ef59`): the elite and `PvE` skills, the heroes, the Eye
//! of the North missions and the dungeons per campaign, and the map ids its
//! area rule names. The values are GWCA's `SkillID` / `HeroID` / `MapID`
//! (`Constants/Skills.h`, `Constants.h`, `Maps.h`) for GWToolbox's names;
//! the retail test (`retail.rs`) reads every name back out of the game executable.
//!
//! Source: transcribed from GWToolbox++ and GWCA. Map ids match the client's
//! mission table (`client_ids`, `completion::retail`). The region and flag
//! values are GWCA's. The `RegionType` and `Campaign` values are checked
//! against the client.

/// GWCA `Campaign` values.
pub mod campaign {
    /// `Core`.
    pub const CORE: u32 = 0;
    /// `Prophecies`.
    pub const PROPHECIES: u32 = 1;
    /// `Factions`.
    pub const FACTIONS: u32 = 2;
    /// `Nightfall`.
    pub const NIGHTFALL: u32 = 3;
    /// `EyeOfTheNorth`.
    pub const EYE_OF_THE_NORTH: u32 = 4;
    /// `BonusMissionPack` (the window's dungeons).
    pub const BONUS_MISSION_PACK: u32 = 5;

    /// GWToolbox's `EncStrings::Campaign` (`Constants/EncStrings.h` 35-37):
    /// the client string of each campaign's name, by campaign.
    pub const NAME_IDS: [u32; 6] = [0xa374, 0xa375, 0xa376, 0xa377, 0xe228, 0x1_1b81];

    /// `Resources::GetCampaignName`: `c`'s name string; `None` (an empty
    /// name) past the table.
    #[must_use]
    pub fn name_id(c: u32) -> Option<u32> {
        NAME_IDS.get(usize::try_from(c).ok()?).copied()
    }
}

/// GWCA `RegionType` values.
pub mod region_type {
    /// `Arena`.
    pub const ARENA: u32 = 1;
    /// `ExplorableZone`.
    pub const EXPLORABLE_ZONE: u32 = 2;
    /// `MissionOutpost`.
    pub const MISSION_OUTPOST: u32 = 5;
    /// `CooperativeMission`: on the client's data only the faction challenge
    /// missions.
    pub const COOPERATIVE_MISSION: u32 = 6;
    /// The client's mission areas (GWCA `MissionArea`): the ordinary
    /// missions' playable maps.
    pub const MISSION_AREA: u32 = 14;
    /// `CompetitiveMission`.
    pub const COMPETITIVE_MISSION: u32 = 7;
    /// `EliteMission`.
    pub const ELITE_MISSION: u32 = 8;
    /// `Challenge`.
    pub const CHALLENGE: u32 = 9;
    /// `Outpost`.
    pub const OUTPOST: u32 = 10;
    /// `City`.
    pub const CITY: u32 = 13;
}

/// GWCA `Region::Region_Presearing`.
pub const REGION_PRESEARING: u32 = 7;
/// `AreaInfo::GetIsOnWorldMap`: the flag that hides a map from it.
pub const FLAG_NOT_ON_WORLD_MAP: u32 = 0x20;
/// `AreaInfo::GetIsVanquishableArea`.
pub const FLAG_VANQUISHABLE: u32 = 0x1000_0000;

/// `MapID::Titans_Tears`: skipped by the area rule.
pub const TITANS_TEARS: u32 = 125;
/// GWCA `MapID::Domain_of_Anguish` (the client names map 474 "Gate of Anguish"
/// (`client_ids`)): the one elite mission listed as an outpost.
pub const DOMAIN_OF_ANGUISH: u32 = 474;
/// `MapID::War_in_Kryta_Talmark_Wilderness`: skipped as a vanquish.
pub const TALMARK_WILDERNESS_WAR: u32 = 837;
/// `Augury_Rock_outpost`, `Fort_Aspenwood_mission`, `The_Jade_Quarry_mission`:
/// not outposts to unlock.
pub const NOT_OUTPOSTS: [u32; 3] = [38, 221, 223];
/// `ToolboxUtils.cpp` `IsFestivalOutpost` (214–236).
pub const FESTIVAL_OUTPOSTS: [u32; 14] = [
    818, 819, 820, 808, 809, 810, 811, 812, 813, 814, 815, 816, 817, 821,
];
/// `IsPreSearing`'s dungeon ids (195–205): `Forsaken_Tunnels_Presearing_Level1..3`.
pub const PRESEARING_DUNGEONS: [u32; 3] = [780, 877, 878];

/// `Initialize_EotN` (1976–1991): the Eye of the North missions, after the
/// area rule's.
pub const EOTN_MISSIONS: [u32; 11] = [759, 769, 760, 761, 762, 763, 766, 768, 767, 764, 765];
/// `Initialize_Dungeons` (2061–2105): the dungeons' first levels.
pub const DUNGEONS: [u32; 18] = [
    570, 573, 560, 475, 635, 630, 628, 617, 604, 615, 612, 581, 578, 584, 577, 704, 701, 607,
];

/// The elite skills by campaign (`Initialize` 1527–1577, `Initialize_*`).
pub const ELITE_SKILLS: [(u32, &[u32]); 4] = [
    (campaign::PROPHECIES, &ELITE_PROPHECIES),
    (campaign::FACTIONS, &ELITE_FACTIONS),
    (campaign::NIGHTFALL, &ELITE_NIGHTFALL),
    (campaign::CORE, &ELITE_CORE),
];

/// The `PvE` skills by campaign (`Initialize` 1579–1589, `Initialize_*`).
pub const PVE_SKILLS: [(u32, &[u32]); 4] = [
    (campaign::FACTIONS, &PVE_FACTIONS),
    (campaign::NIGHTFALL, &PVE_NIGHTFALL),
    (campaign::EYE_OF_THE_NORTH, &PVE_EOTN),
    (campaign::CORE, &PVE_CORE),
];

/// The heroes by campaign (1675–1677, 1812–1814, 1955–1971, 2047–2058).
pub const HEROES: [(u32, &[u32]); 4] = [
    (campaign::PROPHECIES, &[38, 39]),
    (campaign::FACTIONS, &[36, 37]),
    (
        campaign::NIGHTFALL,
        &[5, 8, 7, 11, 2, 6, 12, 4, 9, 16, 1, 14, 15, 3, 13, 10],
    ),
    (
        campaign::EYE_OF_THE_NORTH,
        &[20, 24, 22, 18, 23, 17, 21, 27, 19, 26, 25],
    ),
];

/// 1529–1577.
const ELITE_CORE: [u32; 40] = [
    364, 317, 335, 355, 381, 3426, 3427, 395, 448, 442, 397, 461, 119, 86, 142, 132, 3423, 113,
    3425, 298, 261, 294, 273, 282, 54, 74, 79, 39, 13, 3422, 164, 205, 185, 209, 218, 3424, 3428,
    3429, 3430, 3431,
];
/// 1580–1589.
const PVE_CORE: [u32; 10] = [3426, 3427, 3423, 3425, 3422, 3424, 3428, 3429, 3430, 3431];
/// 1609–1673.
const ELITE_PROPHECIES: [u32; 60] = [
    365, 358, 379, 318, 375, 354, 338, 389, 372, 329, 374, 393, 465, 428, 430, 429, 451, 405, 404,
    449, 409, 114, 151, 126, 146, 148, 128, 121, 107, 91, 125, 265, 260, 285, 270, 269, 266, 276,
    259, 262, 268, 55, 33, 47, 63, 82, 53, 52, 5, 58, 178, 181, 227, 199, 203, 226, 236, 228, 239,
    237,
];
/// 1683–1711.
const PVE_FACTIONS: [u32; 20] = [
    2097, 1954, 2098, 1955, 2094, 1951, 2092, 1949, 2095, 1952, 2091, 1948, 2093, 1950, 2099, 1957,
    2100, 2051, 2096, 1953,
];
/// 1714–1810.
const ELITE_FACTIONS: [u32; 90] = [
    869, 1142, 907, 993, 889, 831, 892, 1146, 992, 888, 1200, 1198, 1202, 1212, 997, 1199, 1195,
    961, 853, 946, 832, 806, 817, 821, 863, 901, 1066, 819, 764, 822, 1115, 941, 847, 1126, 1118,
    867, 1123, 830, 942, 1129, 804, 954, 813, 803, 1053, 1057, 1055, 900, 933, 880, 1091, 837, 843,
    1098, 836, 1088, 809, 937, 1095, 1083, 1035, 771, 799, 1029, 1042, 1030, 781, 1045, 1034, 826,
    928, 801, 827, 988, 987, 1220, 1215, 914, 812, 789, 1250, 1217, 1239, 1240, 1231, 1257, 913,
    790, 1255, 1268,
];
/// 1820–1832.
const PVE_NIGHTFALL: [u32; 13] = [
    2112, 1815, 1814, 2101, 2102, 2109, 2104, 2103, 2108, 2105, 1816, 2110, 2107,
];
/// 1835–1953.
const ELITE_NIGHTFALL: [u32; 110] = [
    1412, 1405, 1415, 1696, 1406, 1694, 1697, 1408, 1698, 1701, 1466, 1724, 1730, 1726, 1465, 1473,
    1721, 1471, 1729, 1468, 1356, 1362, 820, 1355, 1352, 1359, 862, 808, 1364, 1659, 1395, 1688,
    1692, 1686, 1393, 1394, 1397, 1684, 1690, 1687, 1656, 1345, 1333, 1348, 953, 1346, 1350, 1339,
    1342, 878, 1367, 1377, 939, 1664, 1378, 1662, 1372, 1380, 884, 1373, 1643, 1640, 1635, 1642,
    570, 1654, 1652, 1634, 1644, 1649, 1744, 1732, 1479, 1482, 1742, 1736, 1749, 1752, 1737, 1750,
    1502, 1518, 1519, 1520, 1521, 1522, 1760, 1756, 1754, 1499, 1767, 1517, 1759, 1536, 1761, 1596,
    1599, 1782, 1587, 1553, 1568, 1588, 1554, 1548, 1555, 1769, 1773, 1570, 1771, 1602,
];
/// 1993–2045.
const PVE_EOTN: [u32; 50] = [
    2416, 2415, 2417, 2411, 2418, 2414, 2412, 2226, 2224, 2227, 2225, 2413, 2217, 2216, 2211, 2223,
    2215, 2221, 2218, 2423, 2213, 2220, 2219, 2212, 2214, 2222, 2228, 2231, 2233, 2232, 2420, 2235,
    2234, 2229, 2116, 2230, 2421, 2422, 2354, 2353, 2356, 2355, 2359, 2358, 2357, 2361, 2360, 2384,
    2374, 2379,
];
