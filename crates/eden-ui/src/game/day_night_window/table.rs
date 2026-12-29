//! What the Day and Night window shows: its pages, their rows and the
//! performance profiles.
//!
//! A row says what must be there for it to do anything ([`Row::needs`]), and
//! whether it needs shadows drawn anew each frame ([`Row::needs_shadows`]).
//! `shadows` below: whether the device draws them.
//!
//! Source: GWToolbox++ `Windows/GwForeverWindow.cpp` (MIT): `DrawNormalPage`,
//! the seven advanced pages and `kProfiles`.

use eden_client::day_night::rows::{ELEVATION_BIAS, GALAXY_BIAS};
use eden_client::eden_text::EdenText as T;
use eden_client::options::{EdenPref as P, OptionsPrefs, PrefId};

use crate::game::options::values::ValueUnit as U;
use crate::game::widgets::reset_slider::Curve;

/// A row's control.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    /// A check box with the label.
    Check,
    /// The slider with its reset button.
    Slider(U, Curve),
    /// A drop list; the stored value is the item's place.
    Pick(&'static [T]),
}

/// When a row shows at all.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum When {
    /// Always.
    Always,
    /// The clock runs the accelerated cycle.
    Cycle,
    /// The clock is neither the system's nor the map's own time.
    OwnClock,
    /// The sun is placed by hand.
    PlacedSun,
}

impl When {
    pub(super) fn holds(self, prefs: &OptionsPrefs) -> bool {
        let mode = stored(prefs, P::DayNightClockMode);
        match self {
            Self::Always => true,
            Self::Cycle => mode == 1,
            Self::OwnClock => matches!(mode, 1 | 2),
            Self::PlacedSun => stored(prefs, P::DayNightPlaceSun) != 0,
        }
    }
}

/// What must be there for a row to do anything; it is greyed without.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Needs {
    /// Nothing.
    Nothing,
    /// A map that has a day.
    Sky,
    /// And something of the day that shows: another hour, or what is drawn on
    /// the sky.
    Day,
    /// And "Change the time of day": the map's own time has no moon.
    Time,
}

/// One setting's row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Row {
    pub(super) pref: P,
    pub(super) label: T,
    pub(super) kind: Kind,
    /// Its help (`ShowHelp`).
    pub(super) help: Option<T>,
    /// Greyed out while one of these is off.
    pub(super) under: &'static [P],
    pub(super) when: When,
    pub(super) needs: Needs,
    /// It needs shadows drawn anew each frame. A device that draws the map's
    /// baked shade only has no row for it.
    pub(super) needs_shadows: bool,
}

impl Row {
    /// Whether a device with `shadows` or without has the row.
    pub(super) const fn has(&self, shadows: bool) -> bool {
        shadows || !self.needs_shadows
    }

    const fn help(self, help: T) -> Self {
        Self {
            help: Some(help),
            ..self
        }
    }

    const fn under(self, switches: &'static [P]) -> Self {
        Self {
            under: switches,
            ..self
        }
    }

    const fn when(self, when: When) -> Self {
        Self { when, ..self }
    }

    const fn needs(self, needs: Needs) -> Self {
        Self { needs, ..self }
    }

    const fn by_day(self) -> Self {
        self.needs(Needs::Day)
    }

    const fn dynamic(self) -> Self {
        Self {
            needs_shadows: true,
            ..self
        }
    }
}

/// What stands on a page, top to bottom.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Item {
    /// A heading, shown when a row under it is.
    Heading(T),
    /// The hour's card with the 3-hour box.
    Card,
    /// A row.
    One(Row),
    /// Two check boxes side by side.
    Two(Row, Row),
    /// A check box and the slider it switches, in one row.
    Switched(Row, Row),
    /// The performance profiles.
    Performance,
    /// Where the sun stands.
    SunLine,
}

impl Item {
    /// The rows it holds.
    pub(super) fn rows(&self) -> impl Iterator<Item = &Row> {
        let (a, b) = match self {
            Self::One(a) => (Some(a), None),
            Self::Two(a, b) | Self::Switched(a, b) => (Some(a), Some(b)),
            _ => (None, None),
        };
        a.into_iter().chain(b)
    }

    /// Whether it shows with `shadows` or without; never for a heading.
    pub(super) fn has(&self, shadows: bool) -> bool {
        match self {
            Self::Heading(_) => false,
            Self::Card | Self::SunLine => true,
            Self::Performance => shadows,
            Self::One(_) | Self::Two(..) | Self::Switched(..) => {
                self.rows().any(|r| r.has(shadows))
            }
        }
    }
}

const fn row(pref: P, label: T, kind: Kind) -> Row {
    Row {
        pref,
        label,
        kind,
        help: None,
        under: &[],
        when: When::Always,
        needs: Needs::Nothing,
        needs_shadows: false,
    }
}

const fn check(pref: P, label: T) -> Row {
    row(pref, label, Kind::Check)
}

const fn slider(pref: P, label: T, unit: U) -> Row {
    row(pref, label, Kind::Slider(unit, Curve::Linear))
}

const fn percent(pref: P, label: T) -> Row {
    slider(pref, label, U::Percent)
}

const AMBIENCE: Row = percent(P::DayNightAmbience, T::DayNightAmbience).by_day();
const NIGHT_LIGHT: Row = percent(P::DayNightNightLight, T::DayNightNightLight).by_day();
const CLOUDS: Row = check(P::DayNightClouds, T::DayNightClouds)
    .needs(Needs::Sky)
    .help(T::DayNightWindowHelpClouds);
const SUN_AND_MOON: Row = check(P::DayNightSunAndMoon, T::DayNightSunAndMoon)
    .needs(Needs::Sky)
    .help(T::DayNightWindowHelpSunAndMoon);
const WATER: Row = check(P::DayNightWater, T::DayNightWater);
const FIRES: Row = check(P::DayNightFireLights, T::DayNightFireLights);
const SHADOWS: Row = check(P::DayNightShadows, T::DayNightShadows)
    .by_day()
    .dynamic();
const SHARPEN: Item = Item::Switched(
    check(P::DayNightSharpen, T::DayNightSharpen),
    percent(P::DayNightSharpenStrength, T::DayNightSharpenStrength),
);

/// The page without "Advanced".
pub(super) const NORMAL: &[Item] = &[
    Item::Card,
    Item::Heading(T::DayNightWindowHeadSky),
    Item::Two(CLOUDS, SUN_AND_MOON),
    Item::Heading(T::DayNightWindowHeadAtmosphere),
    Item::One(AMBIENCE),
    Item::One(NIGHT_LIGHT),
    Item::One(WATER),
    Item::One(FIRES),
    Item::One(SHADOWS),
    Item::Heading(T::DayNightWindowHeadImage),
    Item::Performance,
    SHARPEN,
];

/// One of the advanced pages.
#[derive(Debug)]
pub(super) struct Page {
    pub(super) tab: T,
    pub(super) items: &'static [Item],
}

impl Page {
    /// Whether something on it shows with `shadows` or without.
    pub(super) fn has(&self, shadows: bool) -> bool {
        self.items.iter().any(|i| i.has(shadows))
    }
}

/// The advanced pages, in the tabs' order.
pub(super) const PAGES: [Page; 7] = [
    Page {
        tab: T::DayNightWindowTabTime,
        items: TIME,
    },
    Page {
        tab: T::DayNightWindowTabSky,
        items: SKY_PAGE,
    },
    Page {
        tab: T::DayNightWindowTabAtmosphere,
        items: ATMOSPHERE,
    },
    Page {
        tab: T::DayNightWindowTabWater,
        items: WATER_PAGE,
    },
    Page {
        tab: T::DayNightWindowTabLights,
        items: LIGHTS,
    },
    Page {
        tab: T::DayNightWindowTabShadows,
        items: SHADOWS_PAGE,
    },
    Page {
        tab: T::DayNightWindowTabImage,
        items: IMAGE,
    },
];

const TIME: &[Item] = &[
    Item::One(check(P::DayNightChangeTime, T::DayNightChangeTime).help(T::DayNightHintChangeTime)),
    Item::One(
        row(
            P::DayNightClockMode,
            T::DayNightClock,
            Kind::Pick(&[
                T::DayNightClockSystem,
                T::DayNightClockCycle,
                T::DayNightClockFixed,
                T::DayNightClockMap,
            ]),
        )
        .needs(Needs::Time),
    ),
    Item::One(
        row(
            P::DayNightCycleMinutes,
            T::DayNightCycleMinutes,
            Kind::Slider(U::Minutes, Curve::Log),
        )
        .when(When::Cycle)
        .needs(Needs::Time),
    ),
    Item::One(
        slider(P::DayNightFixedHour, T::DayNightFixedHour, U::CentiHours)
            .when(When::OwnClock)
            .needs(Needs::Time),
    ),
    Item::Heading(T::DayNightWindowHeadSun),
    Item::One(check(P::DayNightPlaceSun, T::DayNightPlaceSun).help(T::DayNightHintPlaceSun)),
    Item::One(
        slider(P::DayNightSunAzimuth, T::DayNightSunAzimuth, U::Degrees)
            .when(When::PlacedSun)
            .by_day(),
    ),
    Item::One(
        slider(
            P::DayNightSunElevation,
            T::DayNightSunElevation,
            U::BiasedDegrees(ELEVATION_BIAS),
        )
        .when(When::PlacedSun),
    ),
    Item::SunLine,
    Item::One(percent(P::DayNightSunRays, T::DayNightSunRays).by_day()),
    Item::One(percent(P::DayNightSunGlow, T::DayNightSunGlow).by_day()),
    Item::Heading(T::DayNightWindowHeadMoon),
    Item::One(check(P::DayNightMoonlight, T::DayNightMoonlight).needs(Needs::Time)),
    Item::One(percent(P::DayNightMoonStrength, T::DayNightMoonStrength).needs(Needs::Time)),
    Item::One(percent(P::DayNightMoonRays, T::DayNightMoonRays).needs(Needs::Time)),
    Item::One(NIGHT_LIGHT),
];

const SKY_PAGE: &[Item] = &[
    Item::One(
        check(P::DayNightReplaceSky, T::DayNightReplaceSky)
            .needs(Needs::Sky)
            .help(T::DayNightWindowHelpReplaceSky),
    ),
    Item::One(
        percent(P::DayNightSkyStyle, T::DayNightSkyStyle)
            .by_day()
            .under(&[P::DayNightReplaceSky]),
    ),
    Item::One(SUN_AND_MOON),
    Item::Two(
        check(P::DayNightMapCanopy, T::DayNightMapCanopy)
            .needs(Needs::Sky)
            .help(T::DayNightWindowHelpMapCanopy),
        check(P::DayNightMapClouds, T::DayNightMapClouds)
            .needs(Needs::Sky)
            .help(T::DayNightWindowHelpMapClouds),
    ),
    Item::Heading(T::DayNightWindowHeadClouds),
    Item::One(CLOUDS),
    Item::One(
        row(
            P::DayNightCloudKind,
            T::DayNightCloudKind,
            Kind::Pick(&[
                T::DayNightAutomatic,
                T::DayNightCloudCumulus,
                T::DayNightCloudCirrus,
                T::DayNightCloudStratus,
                T::DayNightCloudAltocumulus,
                T::DayNightCloudLenticular,
                T::DayNightCloudCumulonimbus,
                T::DayNightCloudAltostratus,
            ]),
        )
        .by_day(),
    ),
    Item::One(percent(P::DayNightCloudSpeed, T::DayNightCloudSpeed).by_day()),
    Item::Heading(T::DayNightWindowHeadNightSky),
    Item::Two(
        check(P::DayNightStars, T::DayNightStars).by_day(),
        check(P::DayNightMilkyWay, T::DayNightMilkyWay).by_day(),
    ),
    Item::One(percent(P::DayNightGalaxyStrength, T::DayNightGalaxyStrength).by_day()),
    Item::One(
        slider(
            P::DayNightGalaxyAngle,
            T::DayNightGalaxyAngle,
            U::BiasedDegrees(GALAXY_BIAS),
        )
        .by_day(),
    ),
    Item::One(
        row(
            P::DayNightAuroraMode,
            T::DayNightAurora,
            Kind::Pick(&[
                T::DayNightAuroraAutomatic,
                T::DayNightAuroraAlways,
                T::DayNightAuroraNever,
            ]),
        )
        .needs(Needs::Time),
    ),
    Item::One(percent(P::DayNightAuroraStrength, T::DayNightAuroraStrength).needs(Needs::Time)),
];

const ATMOSPHERE: &[Item] = &[
    Item::One(
        row(
            P::DayNightRegion,
            T::DayNightRegion,
            Kind::Pick(&[
                T::DayNightAutomatic,
                T::DayNightRegionAscalon,
                T::DayNightRegionKryta,
                T::DayNightRegionShiverpeaks,
                T::DayNightRegionCrystalDesert,
                T::DayNightRegionCantha,
                T::DayNightRegionRuinedAscalon,
                T::DayNightRegionElona,
                T::DayNightRegionMaguuma,
                T::DayNightRegionRingOfFire,
            ]),
        )
        .help(T::DayNightWindowHelpClimate),
    ),
    Item::One(check(P::DayNightHaze, T::DayNightHaze).by_day()),
    Item::One(AMBIENCE),
    Item::One(percent(P::DayNightStyleStrength, T::DayNightStyleStrength).by_day()),
];

const fn water(pref: P, label: T) -> Item {
    Item::One(percent(pref, label).under(&[P::DayNightWater]))
}

const WATER_PAGE: &[Item] = &[
    Item::One(WATER),
    water(P::DayNightWaterStrength, T::DayNightWaterStrength),
    water(P::DayNightWaterRipples, T::DayNightWaterRipples),
    water(P::DayNightWaterSpeed, T::DayNightWaterSpeed),
    water(P::DayNightWaterSparkle, T::DayNightWaterSparkle),
    water(P::DayNightWaterTint, T::DayNightWaterTint),
];

const fn light(row: Row) -> Item {
    Item::One(row.under(&[P::DayNightFireLights]))
}

const LIGHTS: &[Item] = &[
    Item::One(FIRES),
    light(percent(P::DayNightFireStrength, T::DayNightFireStrength)),
    light(slider(
        P::DayNightFireRadius,
        T::DayNightFireRadius,
        U::Plain,
    )),
    light(check(P::DayNightFireFlicker, T::DayNightFireFlicker)),
    light(slider(P::DayNightFireCount, T::DayNightFireCount, U::Plain)),
    light(
        check(P::DayNightFireShadows, T::DayNightFireShadows)
            .dynamic()
            .help(T::DayNightWindowHelpFireShadows),
    ),
    light(check(P::DayNightSpellLights, T::DayNightSpellLights)),
    light(check(P::DayNightGlowLights, T::DayNightGlowLights)),
    light(percent(P::DayNightLightGlow, T::DayNightLightGlow).help(T::DayNightWindowHelpGlow)),
    light(
        percent(P::DayNightHighlights, T::DayNightHighlights).help(T::DayNightWindowHelpHighlights),
    ),
];

const fn shadow(row: Row) -> Item {
    Item::One(row.under(&[P::DayNightShadows]).by_day().dynamic())
}

const SHADOWS_PAGE: &[Item] = &[
    Item::One(SHADOWS),
    shadow(percent(
        P::DayNightShadowStrength,
        T::DayNightShadowStrength,
    )),
    shadow(
        percent(P::DayNightShadowHardening, T::DayNightShadowHardening)
            .help(T::DayNightWindowHelpHardening),
    ),
    shadow(
        percent(P::DayNightShadowTint, T::DayNightShadowTint).help(T::DayNightWindowHelpShadeTint),
    ),
    shadow(slider(
        P::DayNightShadowDistance,
        T::DayNightShadowDistance,
        U::Plain,
    )),
    shadow(check(
        P::DayNightCharacterShadows,
        T::DayNightCharacterShadows,
    )),
    Item::One(
        slider(
            P::DayNightCharacterShadowDistance,
            T::DayNightCharacterShadowDistance,
            U::Plain,
        )
        .by_day()
        .dynamic()
        .under(&[P::DayNightShadows, P::DayNightCharacterShadows])
        .help(T::DayNightWindowHelpCharacterDistance),
    ),
    shadow(check(P::DayNightReplaceShadows, T::DayNightReplaceShadows)),
    shadow(check(P::DayNightHighResShadows, T::DayNightHighResShadows)),
];

const fn grade(pref: P, label: T) -> Item {
    Item::One(slider(pref, label, U::Hundredths).under(&[P::DayNightGrade]))
}

const IMAGE: &[Item] = &[
    SHARPEN,
    Item::Heading(T::DayNightWindowHeadColour),
    Item::One(check(P::DayNightGrade, T::DayNightGrade)),
    grade(P::DayNightExposure, T::DayNightExposure),
    grade(P::DayNightContrast, T::DayNightContrast),
    grade(P::DayNightVibrance, T::DayNightVibrance),
    grade(P::DayNightWarmth, T::DayNightWarmth),
];

/// The rows of the advanced pages.
pub(super) fn rows(shadows: bool) -> impl Iterator<Item = &'static Row> {
    PAGES
        .iter()
        .flat_map(|page| page.items.iter().flat_map(Item::rows))
        .filter(move |row| row.has(shadows))
}

/// The settings that have a row on an advanced page.
pub fn shown(shadows: bool) -> impl Iterator<Item = P> {
    rows(shadows).map(|row| row.pref)
}

/// A performance profile: the four settings it sets. **OURS**: not whether
/// lights cast shadows, which GWToolbox's set as well.
#[derive(Debug)]
pub struct Profile {
    /// Its name.
    pub name: T,
    /// What it sets, in words.
    pub summary: T,
    values: [(P, u32); 4],
}

impl Profile {
    /// What it sets on a device with `shadows` or without.
    pub fn settings(&self, shadows: bool) -> impl Iterator<Item = (P, u32)> {
        self.values
            .into_iter()
            .filter(move |&(pref, _)| shown(shadows).any(|p| p == pref))
    }
}

const fn profile(name: T, summary: T, [high, distance, own, count]: [u32; 4]) -> Profile {
    Profile {
        name,
        summary,
        values: [
            (P::DayNightHighResShadows, high),
            (P::DayNightShadowDistance, distance),
            (P::DayNightCharacterShadows, own),
            (P::DayNightFireCount, count),
        ],
    }
}

/// The profiles, best picture first.
pub const PROFILES: [Profile; 4] = [
    profile(
        T::DayNightWindowProfileQuality,
        T::DayNightWindowTipQuality,
        [1, 2400, 1, 16],
    ),
    profile(
        T::DayNightWindowProfileBalanced,
        T::DayNightWindowTipBalanced,
        [0, 2400, 1, 12],
    ),
    profile(
        T::DayNightWindowProfileSmooth,
        T::DayNightWindowTipSmooth,
        [0, 1800, 1, 8],
    ),
    profile(
        T::DayNightWindowProfileSpeed,
        T::DayNightWindowTipSpeed,
        [0, 1400, 0, 4],
    ),
];

/// The profile whose settings `prefs` hold; `None`: "Custom".
#[must_use]
pub fn profile_of(prefs: &OptionsPrefs, shadows: bool) -> Option<usize> {
    PROFILES.iter().position(|p| {
        p.settings(shadows)
            .all(|(pref, v)| stored(prefs, pref) == v)
    })
}

/// Every setting's default on the device class of `prefs`, but the two switches
/// at the window's top, which "Reset" leaves as they are.
#[must_use]
pub fn defaults(prefs: &OptionsPrefs) -> Vec<(P, u32)> {
    P::ALL
        .iter()
        .copied()
        .filter(|&p| p.is_day_night() && !matches!(p, P::DayNight | P::DayNightAdvanced))
        .filter_map(|p| Some((p, prefs.default_of(PrefId::Eden(p))?)))
        .collect()
}

pub(super) fn stored(prefs: &OptionsPrefs, pref: P) -> u32 {
    prefs.get(PrefId::Eden(pref))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(prefs: &mut OptionsPrefs, values: &[(P, u32)]) {
        for &(pref, value) in values {
            prefs.set(PrefId::Eden(pref), value);
            assert_eq!(stored(prefs, pref), value, "{pref:?} takes {value}");
        }
    }

    /// Each profile's values are in range and name it again; one of them
    /// changed is "Custom"; the defaults are "Quality".
    ///
    /// Fails when `profile_of` leaves out the lights' count.
    #[test]
    fn a_profile_is_known_by_its_values() {
        let mut prefs = OptionsPrefs::new();
        assert_eq!(profile_of(&prefs, true), Some(0));
        for (at, profile) in PROFILES.iter().enumerate() {
            let values: Vec<_> = profile.settings(true).collect();
            assert_eq!(values.len(), 4);
            set(&mut prefs, &values);
            assert_eq!(profile_of(&prefs, true), Some(at));
            set(&mut prefs, &[(P::DayNightFireCount, 5)]);
            assert_eq!(profile_of(&prefs, true), None);
        }
    }

    /// Without shadows of its own a device has no rows for them, and a profile
    /// sets the lights' count alone.
    ///
    /// Fails when `Row::has` is always true.
    #[test]
    fn what_a_device_cannot_draw_has_no_row() {
        let baked: Vec<P> = shown(false).collect();
        assert!(baked.contains(&P::DayNightFireCount));
        assert!(!baked.contains(&P::DayNightFireShadows));
        assert!(!baked.contains(&P::DayNightShadows));
        assert!(!baked.contains(&P::DayNightShadowHardening));
        assert!(!Item::Performance.has(false));
        for profile in &PROFILES {
            let sets: Vec<P> = profile.settings(false).map(|(pref, _)| pref).collect();
            assert_eq!(sets, [P::DayNightFireCount]);
        }
    }

    /// "Reset" names every setting once but the two switches, as the device
    /// class has it.
    ///
    /// Fails when `DayNightAdvanced` stays in the list, or every device gets
    /// the specs' defaults.
    #[test]
    fn the_reset_leaves_the_two_switches() {
        let mut phone = OptionsPrefs::new();
        phone.set_tier(Some(eden_client::options::HwTier::Mobile));
        set(&mut phone, &[(P::DayNightHaze, 1), (P::DayNightWater, 1)]);
        let reset = defaults(&phone);
        assert!(reset.contains(&(P::DayNightHaze, 0)) && reset.contains(&(P::DayNightWater, 0)));
        let reset = defaults(&OptionsPrefs::new());
        assert!(reset.contains(&(P::DayNightHaze, 1)));
        assert!(reset.len() > 50, "{}", reset.len());
        for kept in [P::DayNight, P::DayNightAdvanced] {
            assert!(!reset.iter().any(|&(p, _)| p == kept), "{kept:?}");
        }
        assert!(reset.contains(&(P::DayNightFixedHour, 1300)));
        assert!(reset.contains(&(P::DayNightCycleOffset, 0)));
    }

    /// Every setting has a row on an advanced page: all but the two
    /// switches and the offset, which is written with the hour.
    ///
    /// Fails when a row is left out of a page.
    #[test]
    fn every_setting_has_an_advanced_row() {
        let rows: Vec<P> = PAGES
            .iter()
            .flat_map(|p| p.items.iter().flat_map(Item::rows))
            .map(|r| r.pref)
            .collect();
        for (pref, _) in defaults(&OptionsPrefs::new()) {
            let shown = rows.contains(&pref);
            assert_eq!(shown, pref != P::DayNightCycleOffset, "{pref:?}");
        }
        for page in &PAGES {
            assert!(page.has(true), "{:?}", page.tab);
        }
    }

    /// A list has an item for every value its setting takes.
    ///
    /// Fails when a region is left out.
    #[test]
    fn a_list_names_every_value() {
        use eden_client::options::{Domain, spec};
        for row in PAGES
            .iter()
            .flat_map(|p| p.items.iter().flat_map(Item::rows))
        {
            if let Kind::Pick(items) = row.kind {
                let domain = spec(PrefId::Eden(row.pref)).map(|s| s.domain);
                let last = u32::try_from(items.len()).unwrap_or(0).saturating_sub(1);
                assert_eq!(domain, Some(Domain::Range(0, last)), "{:?}", row.pref);
            }
        }
    }
}
