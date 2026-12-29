//! GWToolbox's climates: the climate of a map (`ClimateForMap`,
//! `WeatherModule.cpp` 267–310), the climate → weather table
//! (`DefaultClimateProfiles` 214–225) and the weighted roll
//! (`RerollAutoWeather` 495–519).

use super::condition::Condition;
use super::rng::WeatherRng;

/// A broad climate (`enum class Climate`, 92–100). GWToolbox's `None` is
/// `Option::None` here: no weather.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Climate {
    /// The default.
    Temperate,
    /// Kourna, Vaabi and a few Kryta / Maguuma maps.
    Arid,
    /// Maguuma, the Kurzick forest, the Tarnished Coast.
    Tropical,
    /// The Shiverpeaks.
    Mountainous,
    /// The Fissure of Woe.
    Volcanic,
    /// The Crystal Desert, the Desolation, Istan.
    Desertous,
}

/// The climates in the picker's order (`kClimates`, 244–249).
pub const CLIMATES: [Climate; 6] = [
    Climate::Temperate,
    Climate::Arid,
    Climate::Desertous,
    Climate::Tropical,
    Climate::Mountainous,
    Climate::Volcanic,
];

impl Climate {
    /// The display name (`ClimateName`, 251–256); plain text, not a game
    /// string (GWToolbox's own concept).
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Temperate => "Temperate",
            Self::Arid => "Arid",
            Self::Tropical => "Tropical",
            Self::Mountainous => "Mountainous",
            Self::Volcanic => "Volcanic",
            Self::Desertous => "Desertous",
        }
    }

    /// `ClimateByName` (259–265): ASCII case-insensitive.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        CLIMATES
            .into_iter()
            .find(|c| c.name().eq_ignore_ascii_case(name))
    }
}

/// One entry of a climate's table (`ClimateWeather`, 102–105).
#[derive(Clone, Debug, PartialEq)]
pub struct ClimateEntry {
    /// The condition's name.
    pub condition: String,
    /// The chance (0..=1) it is picked on each roll.
    pub weight: f32,
}

/// A climate's table (`ClimateProfile`, 106–109).
#[derive(Clone, Debug, PartialEq)]
pub struct ClimateProfile {
    /// The climate.
    pub climate: Climate,
    /// Its conditions and their chances; what is left over is clear weather.
    pub entries: Vec<ClimateEntry>,
}

/// `DefaultClimateProfiles` (214–225).
#[must_use]
pub fn default_profiles() -> Vec<ClimateProfile> {
    let p = |climate, entries: &[(&str, f32)]| ClimateProfile {
        climate,
        entries: entries
            .iter()
            .map(|&(condition, weight)| ClimateEntry {
                condition: condition.to_owned(),
                weight,
            })
            .collect(),
    };
    vec![
        p(
            Climate::Temperate,
            &[("Light Rain", 0.01), ("Heavy Rain", 0.005), ("Fog", 0.002)],
        ),
        p(
            Climate::Tropical,
            &[("Heavy Rain", 0.02), ("Light Rain", 0.01), ("Fog", 0.005)],
        ),
        p(Climate::Arid, &[("Light Rain", 0.01)]),
        p(
            Climate::Desertous,
            &[("Light Rain", 0.005), ("Sandstorm", 0.015)],
        ),
        p(Climate::Mountainous, &[("Snow", 0.04), ("Blizzard", 0.015)]),
        p(Climate::Volcanic, &[("Ashfall", 0.04), ("Fog", 0.005)]),
    ]
}

/// `RerollAutoWeather` (495–519): the condition picked for `climate`, as an
/// index into `conditions`; `None` = clear. The draw is `[0, max(Σw, 1))`,
/// so each weight is a chance per roll and the rest is clear weather. An
/// entry that names a missing or disabled condition rolls clear. With no
/// table for the climate nothing is drawn.
pub fn roll(
    profiles: &[ClimateProfile],
    conditions: &[Condition],
    climate: Option<Climate>,
    rng: &mut impl WeatherRng,
) -> Option<usize> {
    let profile = profiles.iter().find(|p| Some(p.climate) == climate)?;
    let sum: f32 = profile.entries.iter().map(|e| e.weight.max(0.0)).sum();
    let mut r = rng.range(0.0, sum.max(1.0));
    for entry in &profile.entries {
        let w = entry.weight.max(0.0);
        if w <= 0.0 {
            continue;
        }
        if r < w {
            return conditions
                .iter()
                .position(|c| c.name == entry.condition && c.enabled);
        }
        r -= w;
    }
    None
}

/// GWCA `Region` values (`Map.h`, `AreaInfo`) the climate table names.
pub mod region {
    /// `Region_Maguuma`.
    pub const MAGUUMA: u32 = 1;
    /// `Region_NorthernShiverpeaks`.
    pub const NORTHERN_SHIVERPEAKS: u32 = 3;
    /// `Region_CrystalDesert`.
    pub const CRYSTAL_DESERT: u32 = 5;
    /// `Region_FissureOfWoe`.
    pub const FISSURE_OF_WOE: u32 = 6;
    /// `Region_Kurzick`.
    pub const KURZICK: u32 = 9;
    /// `Region_Kourna`.
    pub const KOURNA: u32 = 12;
    /// `Region_Vaabi`.
    pub const VAABI: u32 = 13;
    /// `Region_Desolation`.
    pub const DESOLATION: u32 = 14;
    /// `Region_Istan`.
    pub const ISTAN: u32 = 15;
    /// `Region_DomainOfAnguish`.
    pub const DOMAIN_OF_ANGUISH: u32 = 16;
    /// `Region_TarnishedCoast`.
    pub const TARNISHED_COAST: u32 = 17;
    /// `Region_DepthsOfTyria`: the `EotN` underground, no sky.
    pub const DEPTHS_OF_TYRIA: u32 = 18;
    /// `Region_FarShiverpeaks`.
    pub const FAR_SHIVERPEAKS: u32 = 19;
}

/// GWCA `RegionType::Dungeon`: an interior with no sky.
pub const KIND_DUNGEON: u32 = 18;
/// `AreaInfo::GetIsOnWorldMap` (`Map.h` 129): this flag bit **clear**.
pub const FLAG_NOT_ON_WORLD_MAP: u32 = 0x20;

/// GWCA `MapID`s `ClimateForMap` overrides (270–278).
pub mod map {
    /// `Sage_Lands`.
    pub const SAGE_LANDS: u32 = 41;
    /// `Ettins_Back`.
    pub const ETTINS_BACK: u32 = 44;
    /// `Dry_Top`.
    pub const DRY_TOP: u32 = 47;
    /// `Ventaris_Refuge_outpost`.
    pub const VENTARIS_REFUGE: u32 = 139;
    /// `Druids_Overlook_outpost`.
    pub const DRUIDS_OVERLOOK: u32 = 140;
    /// `Urgozs_Warren`.
    pub const URGOZS_WARREN: u32 = 266;
    /// `The_Deep`.
    pub const THE_DEEP: u32 = 307;
}

/// The `AreaInfo` columns `ClimateForMap` reads (the mission data table, one
/// row per map), filled by the caller.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MapArea {
    /// The region.
    pub region: u32,
    /// The region type.
    pub kind: u32,
    /// The flags.
    pub flags: u32,
    /// The thumbnail id.
    pub thumbnail: u32,
    /// The name id.
    pub name_id: u32,
    /// The icon's x on the world map.
    pub x: u32,
    /// The icon's y.
    pub y: u32,
}

impl MapArea {
    /// GWToolbox's `HasMapDisplayInfo` (`Utils/ToolboxUtils.cpp` 88–91).
    #[must_use]
    pub const fn has_display_info(&self) -> bool {
        self.thumbnail != 0 && self.name_id != 0 && (self.x != 0 || self.y != 0)
    }

    /// `GetIsOnWorldMap` (`Map.h` 129).
    #[must_use]
    pub const fn on_world_map(&self) -> bool {
        self.flags & FLAG_NOT_ON_WORLD_MAP == 0
    }
}

/// (OURS): whether `map_id` is one of the
/// maps GWToolbox's `ClimateForMap` turns off **for want of a sky**: The Deep
/// and Urgoz's Warren (its overrides), a `Dungeon` region type ("interiors
/// (dungeons) have no sky", 283) and the Depths of Tyria ("`EotN` underground,
/// no sky", 291). Eden keeps **every** weather off there, the manual
/// condition included; GWToolbox applies a manual `/weather` anywhere. Not
/// the Domain of Anguish (no climate, but a sky) nor a map with no display
/// info (not a sky question). `area` `None`: not known to be sheltered.
#[must_use]
pub fn sheltered(map_id: u32, area: Option<&MapArea>) -> bool {
    matches!(map_id, map::THE_DEEP | map::URGOZS_WARREN)
        || area.is_some_and(|a| a.kind == KIND_DUNGEON || a.region == region::DEPTHS_OF_TYRIA)
}

/// `ClimateForMap` (267–310): the override table, then no weather for a map
/// with no display info that is not on the world map, for a dungeon, and for
/// the regions without a sky; else the region's climate, Temperate by
/// default. `area` is `None` when the map has no row; that is no weather
/// (GWToolbox dereferences the null row there).
#[must_use]
pub fn climate_for_map(map_id: u32, area: Option<&MapArea>) -> Option<Climate> {
    match map_id {
        map::DRY_TOP
        | map::ETTINS_BACK
        | map::VENTARIS_REFUGE
        | map::DRUIDS_OVERLOOK
        | map::SAGE_LANDS => return Some(Climate::Arid),
        map::THE_DEEP | map::URGOZS_WARREN => return None,
        _ => {}
    }
    let area = area?;
    if !area.has_display_info() && !area.on_world_map() {
        return None;
    }
    if area.kind == KIND_DUNGEON {
        return None;
    }
    match area.region {
        region::NORTHERN_SHIVERPEAKS | region::FAR_SHIVERPEAKS => Some(Climate::Mountainous),
        region::DEPTHS_OF_TYRIA | region::DOMAIN_OF_ANGUISH => None,
        region::CRYSTAL_DESERT | region::DESOLATION | region::ISTAN => Some(Climate::Desertous),
        region::KOURNA | region::VAABI => Some(Climate::Arid),
        region::FISSURE_OF_WOE => Some(Climate::Volcanic),
        region::MAGUUMA | region::KURZICK | region::TARNISHED_COAST => Some(Climate::Tropical),
        _ => Some(Climate::Temperate),
    }
}
