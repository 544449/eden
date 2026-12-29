//! Which maps have a day, and the climate, sky colours and air of each.
//!
//! The table is by map id, not by the map's file. A map that is not listed is
//! [`Biome::Native`]: it keeps the client's own sky and hour, as an indoor
//! map does, until a region is chosen for it ([`day_profile`]). This table is
//! not the weather's (`weather::climate`), which sorts maps by their region.
//!
//! Source: GWToolbox++ `Windows/GwForever/Climate.{h,cpp}` (MIT), whole.
//!
//! **OURS**: the guild halls, arenas, alliance battles, festival towns and the
//! Battle Isles have a day too, by the land the client counts them to, and
//! the remaining dungeons are listed as interiors. Not listed are maps with a
//! sky no land has (the Hall of Heroes and the way there, the Underworld, the
//! Fissure of Woe, the Realm of Torment), and test maps, cutscenes and
//! challenges nobody has sorted.

/// Where a map is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Region {
    /// As a setting: the map's own region. Of a map: not listed.
    #[default]
    Automatic,
    /// Ascalon before the Searing.
    Ascalon,
    /// Kryta.
    Kryta,
    /// The Shiverpeaks.
    Shiverpeaks,
    /// The Crystal Desert.
    CrystalDesert,
    /// Cantha.
    Cantha,
    /// Ascalon after the Searing.
    RuinedAscalon,
    /// Elona.
    Elona,
    /// Maguuma.
    Maguuma,
    /// The Ring of Fire.
    RingOfFire,
    /// Interiors; not a choice of the setting.
    Indoors,
}

impl Region {
    /// What the climate setting offers, in its order.
    pub const CHOICES: [Self; 10] = [
        Self::Automatic,
        Self::Ascalon,
        Self::Kryta,
        Self::Shiverpeaks,
        Self::CrystalDesert,
        Self::Cantha,
        Self::RuinedAscalon,
        Self::Elona,
        Self::Maguuma,
        Self::RingOfFire,
    ];

    /// The name the setting shows.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Automatic => "Automatic",
            Self::Ascalon => "Ascalon (pre-Searing)",
            Self::Kryta => "Kryta",
            Self::Shiverpeaks => "Shiverpeaks",
            Self::CrystalDesert => "Crystal Desert",
            Self::Cantha => "Cantha",
            Self::RuinedAscalon => "Ascalon (post-Searing)",
            Self::Elona => "Elona",
            Self::Maguuma => "Maguuma",
            Self::RingOfFire => "Ring of Fire",
            Self::Indoors => "Indoors",
        }
    }

    /// The biome a map gets when the setting forces this region on it.
    #[must_use]
    pub const fn default_biome(self) -> Biome {
        match self {
            Self::Automatic => Biome::Native,
            Self::Ascalon => Biome::Meadow,
            Self::Kryta => Biome::Coast,
            Self::Shiverpeaks => Biome::Snow,
            Self::CrystalDesert => Biome::Desert,
            Self::Cantha => Biome::Urban,
            Self::RuinedAscalon => Biome::Ash,
            Self::Elona => Biome::Steppe,
            Self::Maguuma => Biome::Jungle,
            Self::RingOfFire => Biome::Volcanic,
            Self::Indoors => Biome::Indoor,
        }
    }
}

/// What kind of land a map is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Biome {
    /// Not listed: the client's own sky and hour.
    #[default]
    Native,
    /// Meadows.
    Meadow,
    /// Coasts.
    Coast,
    /// Snow.
    Snow,
    /// Deserts.
    Desert,
    /// Forests.
    Forest,
    /// Jungles.
    Jungle,
    /// Burnt land.
    Ash,
    /// Volcanic islands.
    Volcanic,
    /// Steppes.
    Steppe,
    /// Cities.
    Urban,
    /// Interiors: no day.
    Indoor,
}

/// A map's region and biome.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct MapProfile {
    /// Where it is.
    pub region: Region,
    /// What land it is.
    pub biome: Biome,
}

impl MapProfile {
    /// Whether the hour, the sky and the haze of this map change.
    #[must_use]
    pub const fn has_day(self) -> bool {
        !matches!(self.biome, Biome::Native | Biome::Indoor)
    }
}

/// The weather habits of a climate; the factors are relative to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Climate {
    /// Whose [`AirPalette`] it has.
    pub air: Region,
    /// The region number that goes into the cloud forecast.
    pub weather_front: Region,
    /// Cloud cover.
    pub cloud_coverage: f32,
    /// Cloud size.
    pub cloud_scale: f32,
    /// Wind.
    pub wind: f32,
    /// Humidity.
    pub mist: f32,
    /// Strength of the light shafts.
    pub rays: f32,
    /// The zenith's colour by day, RGB.
    pub zenith: [f32; 3],
}

/// The colours (`0xRRGGBB`) and the cloud frame of a sky.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SkyPalette {
    /// The horizon by day.
    pub daylight: u32,
    /// The horizon at dawn and dusk.
    pub sunset: u32,
    /// The zenith at night.
    pub nocturne: u32,
    /// The horizon at night.
    pub night_rim: u32,
    /// The underside of the clouds.
    pub cloud_base: u32,
    /// How far the cloud pattern is turned, radians.
    pub azimuth: f32,
    /// How far it is stretched.
    pub stretch: f32,
    /// Strength of the high clouds.
    pub cirrus: f32,
    /// Strength of the stars.
    pub stars: f32,
    /// Strength of the glow low over the horizon.
    pub low_glow: f32,
}

/// The colour of distant air.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AirPalette {
    /// By day, RGB.
    pub day: [f32; 3],
    /// At night, RGB.
    pub night: [f32; 3],
    /// Strength of the haze.
    pub haze: f32,
    /// Strength of the light shafts.
    pub shafts: f32,
}

/// `0xRRGGBB` as RGB 0..=1.
#[must_use]
pub fn rgb(colour: u32) -> [f32; 3] {
    let [_, r, g, b] = colour.to_be_bytes();
    [r, g, b].map(|c| f32::from(c) / 255.0)
}

/// The region and biome of `map_id`; the default when it is not listed.
#[must_use]
pub fn map_profile(map_id: u32) -> MapProfile {
    PROFILES
        .iter()
        .find(|(_, _, ids)| contains(ids, map_id))
        .map_or_else(MapProfile::default, |&(region, biome, _)| MapProfile {
            region,
            biome,
        })
}

/// The profile the day of `map_id` goes by where the setting says `chosen`: a
/// chosen region counts on every map but an interior.
///
/// **OURS** for a map that is not listed, which the source leaves alone.
#[must_use]
pub fn day_profile(map_id: u32, chosen: Region) -> MapProfile {
    let own = map_profile(map_id);
    let kept = matches!(chosen, Region::Automatic | Region::Indoors);
    if kept || own.biome == Biome::Indoor || map_id == 0 {
        return own;
    }
    MapProfile {
        region: chosen,
        biome: chosen.default_biome(),
    }
}

/// The climate of a map.
#[must_use]
pub fn climate(profile: MapProfile, map_id: u32) -> Climate {
    match (profile.region, profile.biome) {
        (Region::Cantha, Biome::Forest) => ECHOVALD_CLIMATE,
        (Region::Cantha, Biome::Coast) if contains(JADE_SEA, map_id) => JADE_SEA_CLIMATE,
        (Region::Cantha, Biome::Meadow | Biome::Coast) => SHING_JEA_CLIMATE,
        (Region::Elona, Biome::Coast) => ISTAN_CLIMATE,
        (Region::Elona, Biome::Desert) => DESOLATION_CLIMATE,
        (_, biome) => biome_climate(biome),
    }
}

/// The sky colours of a map.
#[must_use]
pub fn sky_palette(profile: MapProfile, map_id: u32) -> SkyPalette {
    match (profile.region, profile.biome) {
        (_, Biome::Snow) if aurora_chance(map_id) > 0 => FAR_NORTH_SKY,
        (Region::Cantha, Biome::Forest) => ECHOVALD_SKY,
        (Region::Cantha, Biome::Coast) if contains(JADE_SEA, map_id) => JADE_SEA_SKY,
        (Region::Cantha, Biome::Meadow | Biome::Coast) => SHING_JEA_SKY,
        (Region::Elona, Biome::Coast) => ISTAN_SKY,
        (Region::Elona, Biome::Desert) => DESOLATION_SKY,
        (_, biome) => biome_sky(biome),
    }
}

/// The air of a region ([`Climate::air`]).
#[must_use]
pub const fn air_palette(region: Region) -> AirPalette {
    match region {
        Region::Automatic => air([0.73, 0.84, 0.97], [0.078, 0.215, 0.410], 0.84, 1.00),
        Region::Ascalon => air([0.84, 0.88, 0.83], [0.100, 0.215, 0.390], 0.77, 1.03),
        Region::Kryta => air([0.66, 0.88, 0.92], [0.058, 0.251, 0.395], 1.06, 1.14),
        Region::Shiverpeaks => air([0.78, 0.88, 1.0], [0.125, 0.262, 0.464], 0.82, 0.91),
        Region::CrystalDesert => air([1.0, 0.82, 0.62], [0.185, 0.171, 0.355], 0.39, 0.66),
        Region::Cantha => air([0.68, 0.84, 0.85], [0.057, 0.235, 0.352], 1.03, 1.11),
        Region::RuinedAscalon => air([0.94, 0.74, 0.60], [0.154, 0.145, 0.264], 0.51, 0.74),
        Region::Elona => air([1.0, 0.86, 0.69], [0.156, 0.196, 0.377], 0.57, 0.78),
        Region::Maguuma => air([0.56, 0.825, 0.738], [0.037, 0.225, 0.305], 1.29, 1.28),
        Region::RingOfFire => air([0.90, 0.63, 0.50], [0.223, 0.139, 0.242], 0.48, 0.61),
        Region::Indoors => air([0.0; 3], [0.0; 3], 0.0, 0.0),
    }
}

/// The chance of northern lights on a night over `map_id`, percent.
#[must_use]
pub fn aurora_chance(map_id: u32) -> u32 {
    if contains(FAR_NORTH, map_id) {
        32
    } else if contains(NORTHERN_SHIVERPEAKS, map_id) {
        12
    } else {
        0
    }
}

/// Whether the sorted list `ids` has `map_id`.
fn contains(ids: &[u16], map_id: u32) -> bool {
    u16::try_from(map_id).is_ok_and(|id| ids.binary_search(&id).is_ok())
}

/// One [`AirPalette`].
const fn air(day: [f32; 3], night: [f32; 3], haze: f32, shafts: f32) -> AirPalette {
    AirPalette {
        day,
        night,
        haze,
        shafts,
    }
}

/// One [`Climate`]; `factors` are cloud coverage, cloud scale, wind, mist
/// and rays.
const fn habits(
    air: Region,
    weather_front: Region,
    factors: [f32; 5],
    zenith: [f32; 3],
) -> Climate {
    let [cloud_coverage, cloud_scale, wind, mist, rays] = factors;
    Climate {
        air,
        weather_front,
        cloud_coverage,
        cloud_scale,
        wind,
        mist,
        rays,
        zenith,
    }
}

/// One [`SkyPalette`]; `colours` are daylight, sunset, nocturne, night rim
/// and cloud base, `shape` is azimuth, stretch, cirrus, stars and low glow.
const fn sky(colours: [u32; 5], shape: [f32; 5]) -> SkyPalette {
    let [daylight, sunset, nocturne, night_rim, cloud_base] = colours;
    let [azimuth, stretch, cirrus, stars, low_glow] = shape;
    SkyPalette {
        daylight,
        sunset,
        nocturne,
        night_rim,
        cloud_base,
        azimuth,
        stretch,
        cirrus,
        stars,
        low_glow,
    }
}

/// The climate of a biome where the region has none of its own.
const fn biome_climate(biome: Biome) -> Climate {
    match biome {
        Biome::Native => habits(
            Region::Automatic,
            Region::Indoors,
            [1.0, 1.0, 1.0, 0.0, 0.0],
            [0.21, 0.46, 0.74],
        ),
        Biome::Meadow => habits(
            Region::Ascalon,
            Region::Ascalon,
            [1.0, 1.0, 0.91, 0.65, 1.0],
            [0.21, 0.49, 0.78],
        ),
        Biome::Coast => habits(
            Region::Kryta,
            Region::Kryta,
            [1.02, 0.90, 1.25, 1.0, 1.08],
            [0.105, 0.49, 0.78],
        ),
        Biome::Snow => habits(
            Region::Shiverpeaks,
            Region::Shiverpeaks,
            [1.13, 1.17, 1.14, 0.73, 0.92],
            [0.235, 0.455, 0.745],
        ),
        Biome::Desert => habits(
            Region::CrystalDesert,
            Region::CrystalDesert,
            [0.65, 0.80, 1.08, 0.11, 0.74],
            [0.155, 0.415, 0.67],
        ),
        Biome::Forest => habits(
            Region::Maguuma,
            Region::Cantha,
            [1.03, 1.11, 0.62, 1.20, 1.36],
            [0.15, 0.405, 0.585],
        ),
        Biome::Jungle => habits(
            Region::Maguuma,
            Region::Maguuma,
            [1.14, 1.24, 0.75, 1.32, 1.21],
            [0.135, 0.425, 0.62],
        ),
        Biome::Ash => habits(
            Region::RuinedAscalon,
            Region::RuinedAscalon,
            [0.86, 1.07, 1.15, 0.22, 0.82],
            [0.375, 0.406, 0.515],
        ),
        Biome::Volcanic => habits(
            Region::RingOfFire,
            Region::RingOfFire,
            [1.16, 1.31, 1.06, 0.23, 0.89],
            [0.315, 0.305, 0.426],
        ),
        Biome::Steppe => habits(
            Region::Elona,
            Region::Elona,
            [0.80, 0.92, 1.2, 0.25, 0.89],
            [0.20, 0.455, 0.68],
        ),
        Biome::Urban => habits(
            Region::Cantha,
            Region::Kryta,
            [0.97, 0.92, 0.75, 0.91, 1.07],
            [0.222, 0.438, 0.645],
        ),
        Biome::Indoor => habits(
            Region::Indoors,
            Region::Indoors,
            [1.0, 1.0, 1.0, 0.0, 0.0],
            [0.21, 0.46, 0.74],
        ),
    }
}

const ECHOVALD_CLIMATE: Climate = habits(
    Region::Maguuma,
    Region::Cantha,
    [1.10, 1.23, 0.58, 1.34, 1.48],
    [0.119, 0.332, 0.438],
);
const JADE_SEA_CLIMATE: Climate = habits(
    Region::Kryta,
    Region::Kryta,
    [0.81, 0.81, 1.12, 0.72, 1.02],
    [0.068, 0.532, 0.628],
);
const SHING_JEA_CLIMATE: Climate = habits(
    Region::Cantha,
    Region::Ascalon,
    [0.89, 0.98, 0.79, 0.91, 1.12],
    [0.166, 0.519, 0.758],
);
const ISTAN_CLIMATE: Climate = habits(
    Region::Elona,
    Region::Kryta,
    [0.76, 0.89, 1.19, 0.78, 1.0],
    [0.084, 0.51, 0.713],
);
const DESOLATION_CLIMATE: Climate = habits(
    Region::RingOfFire,
    Region::CrystalDesert,
    [0.72, 0.91, 1.25, 0.19, 0.63],
    [0.427, 0.426, 0.348],
);

/// The sky of a biome where the region has none of its own.
const fn biome_sky(biome: Biome) -> SkyPalette {
    match biome {
        Biome::Native | Biome::Indoor => sky(
            [0xC3_D9EB, 0xFF_AC79, 0x02_040C, 0x10_1F38, 0x74_8EB6],
            [0.0, 1.0, 1.0, 1.0, 0.0],
        ),
        Biome::Meadow => sky(
            [0xFF_EBCC, 0xFF_9274, 0x0B_102B, 0x2D_4376, 0x8E_92C0],
            [0.14, 1.08, 0.9, 1.05, 0.09],
        ),
        Biome::Coast => sky(
            [0xA2_F4F8, 0xFF_967D, 0x03_132B, 0x17_5581, 0x66_98C2],
            [-0.44, 0.83, 1.22, 1.12, 0.09],
        ),
        Biome::Snow => sky(
            [0xD4_EAFF, 0xFF_BB9A, 0x05_0B28, 0x28_4278, 0x70_87B1],
            [0.77, 0.79, 1.8, 1.24, 0.07],
        ),
        Biome::Desert => sky(
            [0xFF_DC9E, 0xFF_7025, 0x10_082D, 0x63_3750, 0xAA_7C83],
            [-0.25, 0.40, 2.4, 1.63, 0.19],
        ),
        Biome::Forest => sky(
            [0xBF_EAE0, 0xF2_959E, 0x03_1728, 0x10_4660, 0x63_8D9A],
            [0.45, 1.28, 0.68, 0.84, 0.06],
        ),
        Biome::Jungle => sky(
            [0x9F_E0D4, 0xFF_9276, 0x05_171E, 0x12_5049, 0x52_7383],
            [-0.81, 1.53, 0.65, 0.73, 0.12],
        ),
        Biome::Ash => sky(
            [0xF2_BC8E, 0xE8_5232, 0x1B_0C1E, 0x67_3438, 0x7D_5964],
            [0.30, 0.58, 1.55, 0.71, 0.34],
        ),
        Biome::Volcanic => sky(
            [0xFF_9063, 0xFF_431D, 0x19_061B, 0xA5_261B, 0x59_3849],
            [-0.61, 0.72, 1.28, 0.42, 0.66],
        ),
        Biome::Steppe => sky(
            [0xF7_DFB0, 0xFF_8741, 0x12_0E2D, 0x57_3357, 0x9D_8187],
            [0.32, 0.69, 1.4, 1.33, 0.15],
        ),
        Biome::Urban => sky(
            [0xBE_D0E5, 0xE0_8C7A, 0x0C_1027, 0x6E_4845, 0x77_7794],
            [-0.12, 0.66, 1.72, 0.42, 0.45],
        ),
    }
}

const FAR_NORTH_SKY: SkyPalette = sky(
    [0xC5_EFFF, 0xF7_A2A3, 0x03_0B21, 0x18_567C, 0x69_85AB],
    [0.52, 0.78, 1.65, 1.42, 0.09],
);
const JADE_SEA_SKY: SkyPalette = sky(
    [0x91_F5DA, 0xFF_ABA0, 0x01_1A28, 0x10_726E, 0x55_8D97],
    [-0.63, 0.60, 1.41, 1.14, 0.22],
);
const ECHOVALD_SKY: SkyPalette = sky(
    [0xA9_D2CD, 0xD7_8EB7, 0x06_1124, 0x16_4653, 0x51_637E],
    [1.23, 1.19, 0.81, 0.73, 0.12],
);
const SHING_JEA_SKY: SkyPalette = sky(
    [0xDD_EEE2, 0xFF_9897, 0x0E_1233, 0x38_3E77, 0x8E_92BE],
    [-0.45, 0.79, 1.65, 1.18, 0.15],
);
const ISTAN_SKY: SkyPalette = sky(
    [0xB4_F4ED, 0xFF_9958, 0x03_1332, 0x25_5184, 0x71_83B1],
    [0.38, 0.76, 1.18, 1.29, 0.10],
);
const DESOLATION_SKY: SkyPalette = sky(
    [0xE7_D881, 0xE5_7D29, 0x1B_1514, 0x82_712C, 0x85_7051],
    [0.08, 0.52, 1.82, 0.47, 0.31],
);

/// Every listed map: its region, its biome and the sorted map ids.
const PROFILES: &[(Region, Biome, &[u16])] = &[
    (Region::Indoors, Biome::Indoor, INDOORS),
    (Region::Ascalon, Biome::Meadow, ASCALON_MEADOW),
    (Region::Ascalon, Biome::Forest, ASCALON_FOREST),
    (Region::RuinedAscalon, Biome::Ash, RUINED_ASCALON_ASH),
    (Region::Ascalon, Biome::Steppe, ASCALON_STEPPE),
    (Region::Kryta, Biome::Coast, KRYTA_COAST),
    (Region::Kryta, Biome::Forest, KRYTA_FOREST),
    (Region::Kryta, Biome::Meadow, KRYTA_MEADOW),
    (Region::Shiverpeaks, Biome::Snow, SHIVERPEAKS_SNOW),
    (Region::CrystalDesert, Biome::Desert, CRYSTAL_DESERT),
    (Region::Maguuma, Biome::Jungle, MAGUUMA_JUNGLE),
    (Region::Maguuma, Biome::Coast, MAGUUMA_COAST),
    (Region::Maguuma, Biome::Forest, MAGUUMA_FOREST),
    (Region::RingOfFire, Biome::Volcanic, RING_OF_FIRE),
    (Region::Cantha, Biome::Forest, CANTHA_FOREST),
    (Region::Cantha, Biome::Urban, CANTHA_URBAN),
    (Region::Cantha, Biome::Meadow, CANTHA_MEADOW),
    (Region::Cantha, Biome::Coast, CANTHA_COAST),
    (Region::Elona, Biome::Coast, ELONA_COAST),
    (Region::Elona, Biome::Steppe, ELONA_STEPPE),
    (Region::Elona, Biome::Jungle, ELONA_JUNGLE),
    (Region::Elona, Biome::Desert, ELONA_DESERT),
];

const INDOORS: &[u16] = &[
    27, 37, 120, 132, 145, 190, 197, 226, 232, 241, 266, 271, 274, 307, 327, 377, 387, 393, 413,
    434, 436, 475, 520, 560, 567, 568, 570, 571, 573, 574, 575, 576, 577, 578, 579, 580, 581, 582,
    583, 584, 585, 586, 587, 588, 589, 590, 591, 601, 602, 603, 604, 605, 606, 607, 608, 609, 610,
    611, 612, 613, 614, 615, 616, 617, 618, 619, 620, 621, 622, 623, 625, 626, 627, 628, 629, 630,
    631, 632, 633, 634, 635, 636, 637, 642, 646, 652, 655, 656, 657, 658, 659, 660, 661, 662, 663,
    666, 667, 668, 670, 671, 672, 673, 676, 677, 682, 683, 684, 685, 689, 691, 692, 693, 701, 704,
    717, 724, 726, 730, 753, 754, 755, 780, 781, 782, 791, 797, 798, 799, 800, 801, 802, 803, 804,
    805, 821, 845, 860, 869, 876, 877, 878, 879, 880, 881, 882, 884, 885, 886, 887, 888, 889, 890,
    891, 892, 893, 894, 895, 896, 897,
];
const ASCALON_MEADOW: &[u16] = &[146, 147, 148, 160, 161, 163, 164, 165, 166, 779, 859, 875];
const ASCALON_FOREST: &[u16] = &[162, 858];
const RUINED_ASCALON_ASH: &[u16] = &[
    13, 28, 29, 30, 32, 33, 36, 39, 40, 81, 85, 101, 102, 103, 104, 105, 106, 107, 131, 135, 208,
    308, 321, 342, 727, 728, 729, 811, 828, 835,
];
const ASCALON_STEPPE: &[u16] = &[647, 648, 649, 650, 651, 665, 669, 722];
const KRYTA_COAST: &[u16] = &[
    4, 6, 7, 9, 14, 15, 16, 19, 53, 55, 62, 63, 65, 137, 171, 173, 318, 339, 385, 415, 418, 808,
    809, 810, 823, 839, 840, 841, 842, 844, 849, 853,
];
const KRYTA_FOREST: &[u16] = &[5, 8, 17, 18, 56, 60, 61, 64, 138, 172, 788, 837, 848, 852];
const KRYTA_MEADOW: &[u16] = &[54, 57, 58, 59, 73, 136, 547, 713, 843, 846, 850];
const SHIVERPEAKS_SNOW: &[u16] = &[
    20, 21, 22, 23, 24, 25, 26, 68, 87, 88, 89, 90, 91, 92, 93, 94, 95, 96, 97, 98, 99, 100, 133,
    134, 155, 156, 157, 158, 159, 170, 176, 181, 183, 191, 206, 314, 322, 343, 482, 499, 513, 546,
    548, 553, 643, 644, 645, 654, 675, 678, 707, 708, 723, 783, 793, 812, 813, 830, 836, 854, 855,
    856,
];
const CRYSTAL_DESERT: &[u16] = &[
    38, 69, 108, 109, 110, 111, 112, 113, 114, 115, 116, 117, 118, 119, 152, 153, 154, 174, 177,
    182, 319, 340, 824,
];
const MAGUUMA_JUNGLE: &[u16] = &[
    10, 11, 12, 41, 42, 43, 44, 45, 46, 47, 48, 49, 70, 139, 140, 141, 142, 168, 178, 180, 320,
    341, 471, 485, 501, 558, 569, 572, 638, 640, 664, 711, 826, 847, 851,
];
const MAGUUMA_COAST: &[u16] = &[624, 641];
const MAGUUMA_FOREST: &[u16] = &[566, 639];
const RING_OF_FIRE: &[u16] = &[35, 52, 67, 71, 121, 122, 123, 124, 167, 175, 179, 184, 832];
const CANTHA_FOREST: &[u16] = &[
    77, 128, 129, 130, 195, 201, 205, 209, 210, 211, 218, 221, 222, 228, 229, 230, 244, 262, 267,
    272, 275, 283, 286, 287, 294, 323, 324, 331, 332, 333, 334, 348, 349, 353, 355, 361, 388, 390,
    827, 870,
];
const CANTHA_URBAN: &[u16] = &[
    31, 51, 194, 215, 216, 217, 220, 225, 233, 239, 240, 256, 260, 261, 264, 265, 269, 270, 284,
    290, 291, 292, 301, 302, 303, 304, 305, 352, 357, 359, 363, 368, 400, 417, 786, 789, 817, 831,
    861, 862, 863, 866, 867, 872, 873,
];
const CANTHA_MEADOW: &[u16] = &[
    212, 213, 214, 236, 238, 242, 243, 245, 246, 249, 251, 252, 257, 258, 285, 313, 366, 416, 505,
    509, 511, 512, 815, 816, 834, 864, 871,
];
const CANTHA_COAST: &[u16] = &[
    144, 188, 189, 193, 196, 198, 199, 200, 202, 203, 204, 219, 223, 224, 227, 231, 234, 235, 237,
    247, 248, 250, 259, 263, 268, 273, 276, 277, 278, 279, 280, 281, 282, 288, 289, 293, 295, 296,
    297, 298, 299, 300, 306, 328, 329, 330, 335, 336, 337, 338, 350, 354, 356, 358, 360, 362, 364,
    389, 391, 467, 506, 507, 508, 510, 549, 721, 784, 785, 794, 795, 796, 829, 857, 865,
];
const ELONA_COAST: &[u16] = &[
    370, 371, 375, 382, 405, 422, 426, 429, 432, 447, 449, 456, 457, 460, 477, 483, 486, 487, 488,
    489, 490, 493, 497, 504, 514, 517, 523, 529, 531, 533, 536, 538, 540, 542, 543, 544, 550, 554,
    556, 712, 818, 819, 820, 825, 833,
];
const ELONA_STEPPE: &[u16] = &[
    369, 372, 373, 376, 378, 379, 380, 381, 384, 386, 392, 394, 395, 396, 397, 398, 399, 401, 402,
    403, 404, 406, 407, 414, 419, 421, 424, 425, 427, 428, 430, 431, 433, 435, 458, 459, 476, 479,
    481, 491, 500, 502, 515, 518, 519, 521, 522, 535, 551, 709, 790,
];
const ELONA_JUNGLE: &[u16] = &[484, 492, 516];
const ELONA_DESERT: &[u16] = &[
    437, 438, 439, 440, 441, 442, 443, 444, 446, 448, 478, 480, 524, 525, 530, 532, 534, 537, 539,
    541, 545, 552, 714,
];

/// The coasts of the Jade Sea, all of them also in [`CANTHA_COAST`].
const JADE_SEA: &[u16] = &[
    193, 198, 199, 200, 202, 203, 204, 219, 223, 224, 227, 231, 234, 247, 259, 263, 268, 273, 276,
    277, 278, 279, 288, 289, 293, 295, 296, 297, 298, 299, 300, 306, 328, 329, 335, 336, 337, 338,
    350, 354, 356, 362, 389, 391, 467, 785, 829,
];
/// Where northern lights are common.
const FAR_NORTH: &[u16] = &[
    482, 499, 513, 546, 548, 553, 643, 644, 645, 650, 654, 675, 678, 707, 708, 723, 793, 854,
];
/// Where they are rare.
const NORTHERN_SHIVERPEAKS: &[u16] = &[21, 25, 88, 89, 99, 100, 133, 134];

#[cfg(test)]
mod tests {
    use super::*;

    /// No map is in two lists, the lists are sorted (the search needs it),
    /// and known maps have their profile.
    ///
    /// Fails without 449 in `ELONA_COAST`.
    #[test]
    fn every_listed_map_has_one_profile() {
        let mut all: Vec<u16> = Vec::new();
        for (_, _, ids) in PROFILES {
            assert!(ids.is_sorted_by(|a, b| a < b), "{ids:?}");
            all.extend(*ids);
        }
        for ids in [JADE_SEA, FAR_NORTH, NORTHERN_SHIVERPEAKS] {
            assert!(ids.is_sorted_by(|a, b| a < b), "{ids:?}");
        }
        let listed = all.len();
        all.sort_unstable();
        all.dedup();
        assert_eq!(all.len(), listed, "a map is listed twice");

        for (map_id, region, biome) in [
            (638, Region::Maguuma, Biome::Jungle),
            (449, Region::Elona, Biome::Coast),
            (55, Region::Kryta, Biome::Coast),
            (280, Region::Cantha, Biome::Coast),
            (784, Region::Cantha, Biome::Coast),
            (27, Region::Indoors, Biome::Indoor),
            (0, Region::Automatic, Biome::Native),
            // Warrior's Isle, the Isle of Jade, and a dungeon of late.
            (4, Region::Kryta, Biome::Coast),
            (276, Region::Cantha, Biome::Coast),
            (877, Region::Indoors, Biome::Indoor),
            // The Hall of Heroes.
            (75, Region::Automatic, Biome::Native),
            (65_536 + 638, Region::Automatic, Biome::Native),
        ] {
            assert_eq!(map_profile(map_id), MapProfile { region, biome });
        }
        for id in JADE_SEA {
            assert!(CANTHA_COAST.contains(id), "{id}");
        }
    }

    /// All three maps of a guild hall (the hall, its battle and the way into
    /// it alone) have one land.
    ///
    /// Fails without 171 in `KRYTA_COAST`.
    #[test]
    fn a_guild_hall_has_a_day_in_all_its_maps() {
        for maps in [
            [4, 7, 171],
            [5, 8, 172],
            [6, 9, 173],
            [52, 67, 167],
            [176, 68, 170],
            [177, 69, 174],
            [178, 70, 168],
            [179, 71, 175],
            [275, 361, 355],
            [276, 362, 356],
            [359, 363, 357],
            [360, 364, 358],
            [529, 531, 533],
            [530, 532, 534],
            [537, 539, 541],
            [538, 540, 542],
        ] {
            let [hall, others @ ..] = maps.map(map_profile);
            assert!(hall.has_day(), "{maps:?}");
            assert_eq!(others, [hall; 2], "{maps:?}");
        }
    }

    /// A chosen region counts on a listed and on an unlisted map, never
    /// indoors or without a map.
    ///
    /// Fails when `day_profile` has no test for `Indoor`, or has one for
    /// `Native`.
    #[test]
    fn a_chosen_region_gives_every_open_map_a_day() {
        let snow = MapProfile {
            region: Region::Shiverpeaks,
            biome: Biome::Snow,
        };
        for map_id in [55, 75, 60_000] {
            assert_eq!(day_profile(map_id, Region::Shiverpeaks), snow, "{map_id}");
        }
        for map_id in [0, 27, 877] {
            let own = day_profile(map_id, Region::Shiverpeaks);
            assert_eq!(own, map_profile(map_id), "{map_id}");
            assert!(!own.has_day(), "{map_id}");
        }
        for chosen in [Region::Automatic, Region::Indoors] {
            assert_eq!(day_profile(75, chosen), MapProfile::default());
            assert_eq!(day_profile(55, chosen), map_profile(55));
        }
    }
}
