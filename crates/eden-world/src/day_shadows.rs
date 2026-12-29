//! The shadows of the day's sun and moon in the map view: their settings,
//! what the passes were last handed, and the shadow map they are drawn in.
//!
//! [`DayShadows`] is part of [`DayClock`], which tells it the day of each
//! frame. Without a day, or with its shadows off, Eden's own shadows stay as
//! they are and the player's own shadow map comes back; the options are never
//! written.
//!
//! Source: GWToolbox++ `Windows/GwForever/SunShadows.cpp` (MIT): that the
//! characters' distance is counted from what the camera looks at.

use eden_client::day_night::shadow_terms::{ShadowSettings, ShadowTerms};
use eden_client::day_night::state::DayState;
use eden_client::lerp::lerp;
use eden_client::weather::{WeatherFrame, overcast};
use eden_render::offscreen_map::OffscreenMap;
use eden_render::shadow::settings::ShadowMode;
use eden_render::shadow::{ShadowReach, ShadowWeather};
use eden_render::{RenderError, WorldFrame};

use crate::day_clock::DayClock;

/// A shadow map: its mode and its side in texels.
pub type ShadowKind = (ShadowMode, u32);

/// The settings of the day's shadows and their last terms.
#[derive(Debug, Default)]
pub struct DayShadows {
    /// The options' settings; a shot has the defaults but for what it names.
    pub settings: ShadowSettings,
    /// A loading screen shows.
    loading: bool,
    /// As the passes have them; `None`: Eden's own shadows.
    terms: Option<ShadowTerms>,
}

impl DayShadows {
    /// The options' settings, each frame.
    pub const fn set(&mut self, settings: ShadowSettings, loading: bool) {
        self.settings = settings;
        self.loading = loading;
    }

    /// Whether a loading screen shows.
    pub const fn loading(&self) -> bool {
        self.loading
    }

    /// This frame's shadows, and whether the passes must be handed them.
    /// `dynamic`: they are drawn anew each frame, not the map's baked shade.
    pub fn moved(&mut self, state: Option<&DayState>, dynamic: bool) -> bool {
        let now = state.and_then(|state| ShadowTerms::new(&self.settings, state, dynamic));
        let (terms, moved) = match (self.terms, now) {
            (Some(held), Some(now)) => {
                let (terms, moved) = held.follow(now);
                (Some(terms), moved)
            }
            (held, now) => (now, held.is_some() != now.is_some()),
        };
        self.terms = terms;
        moved
    }

    /// The passes hold Eden's own shadows again (a load).
    pub const fn forget(&mut self) {
        self.terms = None;
    }

    /// The strength and the softness of the sun's shadows under `weather`,
    /// and the colour of the shade, as faint as they are. With neither a day
    /// nor weather exactly 1, 1 and none.
    pub fn under(&self, weather: &WeatherFrame) -> (ShadowWeather, Option<[f32; 3]>) {
        let left = overcast::shadow_scale(weather);
        let shadows = ShadowWeather {
            strength_scale: left * self.terms.map_or(1.0, |terms| terms.strength_scale),
            pcf_spacing: overcast::pcf_spacing(weather),
        };
        let tint = self
            .terms
            .map(|terms| terms.ambient.map(|v| lerp(1.0, v, left)));
        (shadows, tint)
    }

    /// How far they go for a camera that looks at `focus`; `None`: as far as
    /// Eden's own.
    pub fn reach(&self, focus: [f32; 3]) -> Option<ShadowReach> {
        self.terms.map(|terms| ShadowReach {
            distance: terms.reach,
            last_distance: terms.last_reach,
            focus,
            agents: terms.character_reach,
        })
    }

    /// Their soft edge (`WorldFrame::set_soft_shadows`); `None`: Eden's own.
    pub fn soft(&self) -> Option<[f32; 2]> {
        self.terms.map(|terms| terms.penumbra)
    }

    /// The shadow map to draw on a map with a day (`day`), where the player's
    /// own is `own`. `baked_only`: this device draws the baked shade only.
    pub fn map(&self, day: bool, own: ShadowKind, baked_only: bool) -> ShadowKind {
        let (mode, side) = own;
        let settings = &self.settings;
        if settings.dynamic(day, mode == ShadowMode::Dynamic, baked_only) {
            (ShadowMode::Dynamic, settings.map_side(day, side))
        } else {
            own
        }
    }
}

/// Whether the shadow map `wanted` is to be built in place of the `drawn` one
/// (`None`: there is no map yet). One that would not build (`refused`) is not
/// tried again each frame, but is once nothing was owed in between.
pub fn owes(
    refused: &mut Option<ShadowKind>,
    drawn: Option<ShadowKind>,
    wanted: ShadowKind,
) -> bool {
    if drawn.is_none_or(|drawn| drawn == wanted) {
        *refused = None;
        return false;
    }
    *refused != Some(wanted)
}

/// Gives a headless shot the shadow map its `day` wants, before its map is
/// uploaded.
pub fn fit_shot(shot: &mut OffscreenMap, day: &DayClock) -> Result<(), RenderError> {
    let Some(own) = WorldFrame::shadow_map(shot) else {
        return Ok(());
    };
    let wanted = day.shadow_map(own, eden_feeds::options::baked_shadows_only());
    if wanted == own {
        return Ok(());
    }
    let (mode, side) = wanted;
    shot.set_shadow_map(mode, side)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use eden_client::day_night::settings::DaySettings;
    use eden_render::ComingDay;

    use super::*;
    use crate::day_clock::parse_shot;

    use eden_mapdraw::day_inputs::DayInputs;

    const GADDS: u32 = 638;
    /// A map without a day.
    const INDOORS: u32 = 27;
    const FINE: ShadowKind = (ShadowMode::Dynamic, 4096);
    const OWN: [ShadowKind; 4] = [
        (ShadowMode::Baked, 4096),
        (ShadowMode::Off, 4096),
        (ShadowMode::Dynamic, 4096),
        (ShadowMode::Dynamic, 2048),
    ];

    /// The day's clock on `map`, the effects on or off.
    fn on(map: u32, effects: bool) -> DayClock {
        let mut day = DayClock::default();
        let inputs = DayInputs {
            settings: DaySettings::default(),
            set: false,
            on: effects,
            map,
        };
        day.set(inputs, Duration::ZERO);
        day
    }

    /// A map's load is told of soft edges and of the paint where its frames
    /// will have them, and of nothing with the effects off.
    ///
    /// The light of what glows needs the paint's pass with them on or off.
    ///
    /// Fails with `DayClock::coming` without the sun's course, without the
    /// shadows' switch, without the effects' or without that light.
    #[test]
    fn a_load_is_told_what_its_day_draws() {
        let none = ComingDay::default();
        let paints = ComingDay {
            paints: true,
            ..none
        };
        let soft = ComingDay {
            soft: true,
            ..paints
        };
        let coming = |day: &DayClock| day.coming(ShadowMode::Dynamic);
        assert_eq!(coming(&on(GADDS, true)), soft);
        assert_eq!(coming(&on(INDOORS, true)), paints, "indoors");
        assert_eq!(coming(&on(GADDS, false)), none, "the effects off");
        assert_eq!(coming(&on(0, true)), none, "no map");
        assert_eq!(coming(&DayClock::default()), none, "nothing set");
        for (effects, want) in [(true, soft), (false, none)] {
            let mut day = on(0, effects);
            day.shadows.set(ShadowSettings::default(), true);
            assert_eq!(coming(&day), want, "behind a loading screen");
        }
        let mut day = on(GADDS, true);
        day.shadows.settings.enabled = false;
        assert_eq!(coming(&day), paints, "the day's shadows off");
        let mut settings = DaySettings::default();
        settings.image.screen_light = true;
        for (map, want) in [(GADDS, paints), (INDOORS, paints), (0, none)] {
            let mut day = DayClock::default();
            let inputs = DayInputs {
                settings,
                set: false,
                on: false,
                map,
            };
            day.set(inputs, Duration::ZERO);
            assert_eq!(coming(&day), want, "what glows on {map}");
        }
    }

    /// The day draws its shadows anew each frame; the player's own map comes
    /// back with each switch, on a map without a day, and stays on a device
    /// that draws the baked shade only.
    ///
    /// Fails with `DayClock::shadow_map` without the effects' switch, without
    /// the map's day, or without the loading screen.
    #[test]
    fn the_players_own_shadow_map_comes_back() {
        for own in OWN {
            let (_, side) = own;
            let wanted = |day: &DayClock| day.shadow_map(own, false);
            let mut day = on(GADDS, true);
            assert_eq!(wanted(&day), (ShadowMode::Dynamic, side), "a day");
            assert_eq!(day.shadow_map(own, true), own, "the baked shade only");
            assert_eq!(wanted(&on(GADDS, false)), own, "the effects off");
            assert_eq!(wanted(&on(INDOORS, true)), own, "indoors");
            assert_eq!(wanted(&on(0, true)), own, "no map");
            assert_eq!(wanted(&DayClock::default()), own, "nothing set");

            let usual = ShadowSettings::default();
            for settings in [
                ShadowSettings {
                    enabled: false,
                    ..usual
                },
                ShadowSettings {
                    replace_game: false,
                    ..usual
                },
            ] {
                day.shadows.set(settings, false);
                assert_eq!(wanted(&day), own, "{settings:?}");
            }

            // The next map's is made behind its loading screen.
            let mut loading = on(0, true);
            loading.shadows.set(usual, true);
            assert_eq!(wanted(&loading), (ShadowMode::Dynamic, side), "loading");
            let mut loading = on(0, false);
            loading.shadows.set(usual, true);
            assert_eq!(wanted(&loading), own, "loading, the effects off");
        }
        let mut day = on(GADDS, true);
        day.shadows.settings.high_resolution = false;
        let coarse = day.shadow_map((ShadowMode::Baked, 4096), false);
        assert_eq!(coarse, (ShadowMode::Dynamic, 2048));
    }

    /// A map that would not build is tried once, and again after the player's
    /// own was the one to draw.
    ///
    /// Fails when `refused` is kept while nothing is owed.
    #[test]
    fn a_refused_map_gets_another_try() {
        let own = (ShadowMode::Baked, 4096);
        let mut refused = None;
        assert!(owes(&mut refused, Some(own), FINE));
        refused = Some(FINE);
        assert!(!owes(&mut refused, Some(own), FINE), "not each frame");
        assert!(owes(&mut refused, Some(own), (ShadowMode::Dynamic, 2048)));
        assert!(!owes(&mut refused, Some(own), own), "the row off");
        assert!(owes(&mut refused, Some(own), FINE), "and on again");
        refused = Some(FINE);
        assert!(!owes(&mut refused, None, FINE), "no map yet");
        assert_eq!(refused, None);
    }

    /// The passes are handed the shadows when they come, change and go; they
    /// are weaker and paler under clouds, and exactly Eden's own without a
    /// day.
    ///
    /// Fails when `moved` is false as they come or go, or `under` leaves out
    /// the weather's share.
    #[test]
    fn the_shadows_are_the_days_times_the_weathers() {
        let clear = WeatherFrame::CLEAR;
        let grey = WeatherFrame {
            overcast: 1.0,
            ..clear
        };
        // The sun stands eight degrees up.
        let mut day = parse_shot("19.4:638:clouds=0").expect("a day");
        let state = day.state(Duration::ZERO).expect("a day");
        let mut shadows = DayShadows::default();
        assert_eq!(shadows.under(&clear), (ShadowWeather::NONE, None));
        assert_eq!(shadows.reach([1.0; 3]), None);
        assert_eq!(shadows.soft(), None);
        assert!(!shadows.moved(None, true) && !shadows.moved(Some(&state), false));
        assert!(shadows.moved(Some(&state), true), "they come");
        assert_eq!(shadows.soft(), Some([0.3, 0.01]));
        assert!(!shadows.moved(Some(&state), true), "the same moment");

        let (low, tint) = shadows.under(&clear);
        let [r, g, b] = tint.expect("a coloured shade");
        assert!(low.strength_scale > 0.1 && low.strength_scale < 1.0);
        assert!(r < g && g < 1.0 && b >= 1.0, "{r} {g} {b}");
        let (under, tint) = shadows.under(&grey);
        let [pale, ..] = tint.expect("a coloured shade");
        assert!(under.strength_scale < low.strength_scale);
        assert!(under.pcf_spacing > low.pcf_spacing);
        assert!(pale > r && pale < 1.0, "{pale} of {r}");

        assert!(shadows.moved(Some(&state), false), "they go");
        assert_eq!(shadows.under(&clear), (ShadowWeather::NONE, None));
        assert!(shadows.moved(Some(&state), true));
        shadows.forget();
        assert_eq!(shadows.under(&clear), (ShadowWeather::NONE, None), "a load");
    }

    /// Fails with 0 for the characters' switch off.
    #[test]
    fn the_characters_are_counted_from_the_focus() {
        let mut day = parse_shot("13:638").expect("a day");
        let state = day.state(Duration::ZERO).expect("a day");
        let mut shadows = DayShadows::default();
        shadows.moved(Some(&state), true);
        let focus = [3.0, 4.0, -5.0];
        let usual = ShadowReach {
            distance: 6000.0,
            last_distance: 10_000.0,
            focus,
            agents: Some(900.0),
        };
        assert_eq!(shadows.reach(focus), Some(usual));
        // Read each frame, handed over or not.
        shadows.settings.characters = false;
        assert!(!shadows.moved(Some(&state), true));
        let without = ShadowReach {
            agents: None,
            ..usual
        };
        assert_eq!(shadows.reach(focus), Some(without));
    }

    /// A shot draws the map its day wants, and its own without one.
    ///
    /// Fails when `fit_shot` returns at once.
    #[test]
    fn a_shot_draws_its_days_shadow_map() {
        let shot = eden_mapdraw::gpu_test::or_skip("a shot's shadow map", || {
            OffscreenMap::headless(
                [16; 2],
                eden_mapdraw::map_controls::map_scene_camera(),
                eden_render::light::rig_uniform(),
            )
        });
        let Some(mut shot) = shot else {
            return;
        };
        let baked = (ShadowMode::Baked, 4096);
        shot.set_shadow_map(baked.0, baked.1).expect("a map");
        let mut fitted = |day: &DayClock| {
            fit_shot(&mut shot, day).expect("a map");
            WorldFrame::shadow_map(&shot)
        };
        assert_eq!(fitted(&DayClock::default()), Some(baked));
        let kept = parse_shot("13:638:replace_shadows=0").expect("a day");
        assert_eq!(fitted(&kept), Some(baked));
        assert_eq!(fitted(&parse_shot("13:638").expect("a day")), Some(FINE));
    }
}
