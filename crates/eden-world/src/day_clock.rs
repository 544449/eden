//! The map view's Day and Night: the settings in force, the session's map
//! and how far the clouds have moved. [`DayClock`] lives on `MapClock`;
//! [`DayClock::state`] is the day of one frame, `None` while there is none:
//! the switch is off, no map, or a loading screen.
//!
//! The world UI hands over its inputs before each aimed frame
//! (`map_view::camera`). A changed clock row sets the clock as GWToolbox's
//! window does ([`DayClock::set`]), and the rows that follow from it go back
//! to the options.
//!
//! The headless shots have no world UI; [`DAY_ENV`] gives them an hour and a
//! map.
//!
//! Source: GWToolbox++ `Windows/GwForeverWindow.cpp` (MIT): what each change
//! of the clock does.

use std::time::{Duration, Instant};

use eden_client::day_night::climate::day_profile;
use eden_client::day_night::clock::{CloudTravel, Moment, current_hour, set_clock};
use eden_client::day_night::cloud_terms::CloudTerms;
use eden_client::day_night::light::{DayLight, haze, light, sprite_level, sun_goes_on};
use eden_client::day_night::lights::{self, LightSettings};
use eden_client::day_night::rows::{self, clock_rows};
use eden_client::day_night::settings::{
    AuroraMode, ClockMode, CloudFamilies, CloudKind, DaySettings,
};
use eden_client::day_night::shadow_terms::ShadowSettings;
use eden_client::day_night::sky::{DaySky, PaintedSky, Rim, own_time};
use eden_client::day_night::star_terms::StarTerms;
use eden_client::day_night::state::{CloudMass, CloudWeather, DayState, evaluate};
use eden_client::day_night::textures::{Image, SkyTexture};
use eden_client::day_night::water::{WaterMotion, WaterTerms};
use eden_client::options::{EdenPref, OptionsPrefs};
use eden_client::weather::{WeatherFrame, overcast};
use eden_render::ComingDay;
use eden_render::day_clouds::DayClouds;
use eden_render::day_finish::DayFinish;
use eden_render::day_sky::{DAY_IMAGES, DayImage, DaySkyTerms};
use eden_render::day_stars::DayStars;
use eden_render::day_water::DayWater;
use eden_render::shadow::settings::ShadowMode;
use eden_render::sky::SkyTint;

pub use eden_mapdraw::day_inputs::DayInputs;
#[cfg(test)]
use eden_mapdraw::day_inputs::finishes;

pub use eden_mapdraw::day_inputs::moment;

use crate::day_shadows::{DayShadows, ShadowKind};
use eden_base::sky_textures::SkyTextures;
pub use eden_mapdraw::day_inputs::paints;

/// `EDEN_DAY_NIGHT=<hour>:<map id>[:<part>=<0|1>,..]` (a dev switch), read by
/// the headless shots only (`EDEN_SHOT`, `EDEN_UI_INGAME_SHOT`): the shot has
/// that hour on that map, with GWToolbox's defaults, or those of the tier
/// `EDEN_HW_TIER` names, but for the parts named (`change_time`, `sky`
/// (replaced; off), `clouds`,
/// `sun_and_moon`, `map_clouds`, `map_canopy`, `stars`, `milky_way`,
/// `moonlight`, `haze`, `rays`, `water`, `sharpen`, `grade`, `glow`; the light
/// of fires `fires`, of spells `spells`, of what glows `glowing`, and the
/// `highlights`; the light of what glows on the screen, `screen_light`, and the
/// shadows in the light of fires `fire_shadows`, which are off). `effects=0` is
/// Day and Night switched off: of all these the screen's light is left. Its
/// clock stands still,
/// so clouds and northern lights repeat; with `cycle=<1..1440>` it runs on
/// from the hour, a day in that many minutes, by a 60th of a second a frame.
/// The map is a map id, not `EDEN_MAP`'s file id. The first frame waits for
/// the sky's images; with `wait=0` they come in while the frames run, as in
/// the window. `cloud_kind=<0..7>` is the setting "Cloud type"; `aurora=1` has
/// northern lights every night, `aurora=0` never.
/// Its shadows have the parts `shadows`, `replace_shadows`, `character_shadows`
/// and `high_res_shadows`; `soft_shadows=0` has them as hard as Eden's own,
/// `shadow_distance=<1200..4800>` is the setting "Distance".
pub const DAY_ENV: &str = "EDEN_DAY_NIGHT";

/// The heights the wet surfaces' mirrored sky is asked for, degrees
/// (`eden_render::shadow::surface::SurfaceTerms::sky`).
const MIRRORED: [f32; 3] = [22.5, 45.0, 90.0];
/// The paint that leaves every colour as it is: for the light of what glows
/// where no hour paints. It goes over the scene's surfaces as the paint does.
const UNPAINTED: [[f32; 4]; 3] = [[1.0; 4], [1.0, 0.0, 0.0, 0.0], [1.0; 4]];
/// Less than this between two tints of the fog is no new colour.
const SAME_COLOUR: f32 = 1.0 / 512.0;

/// What is drawn from the sky's images comes in over this many seconds once
/// they are there.
const IMAGES_FADE: f32 = 2.0;
/// How much cloud cover the weather draws, for each part of its overcast: light
/// rain and snow, overcast by .4, close most of the sky, a blizzard all of it.
const CLOSED_BY_OVERCAST: f32 = 1.8;

/// The second every shot's clock stands at.
const SHOT_SECONDS: f64 = 900_000.0;

/// What a frame takes on a shot's clock that runs: always the same, so that two
/// runs draw the same frames, however fast.
const SHOT_FRAME_SECONDS: f64 = 1.0 / 60.0;

/// The day's settings, map and moving clouds.
#[derive(Debug, Default)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent switches and latches, not a mode"
)]
pub struct DayClock {
    /// `None` until the first are handed over.
    settings: Option<DaySettings>,
    /// The effects are on.
    on: bool,
    /// The session's map; 0: none, or a loading screen.
    map: u32,
    /// Kept across maps.
    travel: CloudTravel,
    /// A shot's time.
    held: Option<Moment>,
    /// The seconds it runs on with each frame; 0: it stands.
    frame_seconds: f64,
    /// Where the map's own sun shines, along the light, Z down; `None`: not
    /// known.
    map_sun: Option<[f32; 3]>,
    /// The map has branches across its sky.
    pub canopy: bool,
    /// This frame's day, before the weather closes its clouds.
    now: Option<DayState>,
    /// The same at the map's own time, for the clouds; as [`Self::now`] under a
    /// replaced sky.
    own: Option<DayState>,
    /// The light last handed to the passes; `None`: the map's own.
    light: Option<DayLight>,
    /// Where the shadows' light travels now; `None`: as the map's own.
    sun: Option<[f32; 3]>,
    /// This frame's haze and rays; `None`: neither.
    air: Option<eden_client::day_night::air::DayAir>,
    /// Its shadows (`crate::day_shadows`).
    pub shadows: DayShadows,
    /// What this frame does with the map's sky; `None`: nothing.
    sky: Option<DaySky>,
    /// The map has none, or none is drawn.
    no_sky: bool,
    /// The images they are drawn from, once a day has wanted them.
    textures: Option<SkyTextures>,
    /// They were asked for.
    asked: bool,
    /// How many of them the renderer has.
    given: usize,
    /// When it had all.
    images_since: Option<Instant>,
    /// The images are waited for, and nothing fades.
    waits: bool,
    /// Its horizon as last handed to the passes' fog.
    rim: Option<Rim>,
    /// The share of their colour smoke and dust lose in it
    /// ([`Self::dim_sprites`]).
    dim: f32,
    /// How far its water has moved. Kept across maps.
    water: WaterMotion,
}

impl DayClock {
    /// This frame's inputs. When a clock row changed since the last call, the
    /// clock is set from it, on or off, and the rows that change with it are
    /// returned. A clock that is set already stays: the window's
    /// ([`DayInputs::set`]), and one with a new cycle offset (settings
    /// imported or put back).
    ///
    /// `paused`: how long the world has been frozen.
    pub fn set(&mut self, inputs: DayInputs, paused: Duration) -> Option<[(EdenPref, u32); 2]> {
        self.on = inputs.on;
        self.map = inputs.map;
        let was = self.settings.replace(inputs.settings)?;
        let now = self.settings.as_mut()?;
        let same = |a: f32, b: f32| (a - b).abs() < 1e-4;
        if inputs.set || !same(was.cycle_offset_hours, now.cycle_offset_hours) {
            return None;
        }
        let hour =
            if was.clock_mode != now.clock_mode || !same(was.cycle_minutes, now.cycle_minutes) {
                // The hour that shows stays.
                current_hour(
                    &was,
                    moment(was.clock_mode, self.held, self.map_sun, paused),
                )
            } else if same(was.fixed_hour, now.fixed_hour) {
                return None;
            } else {
                now.fixed_hour
            };
        let at = moment(now.clock_mode, self.held, self.map_sun, paused);
        set_clock(now, now.clock_mode, hour, at.utc_seconds);
        Some(clock_rows(now))
    }

    /// The settings as the options stored them after [`Self::set`]'s rows,
    /// so their rounding is no change of its own.
    pub const fn adopt(&mut self, settings: DaySettings) {
        self.settings = Some(settings);
    }

    /// Whether what glows in the picture lights the world, on any map and also
    /// with the effects off.
    pub fn screen_light(&self) -> bool {
        (self.settings.as_ref()).is_some_and(|settings| settings.image.screen_light)
    }

    /// How bright that light is on this map: as that of fires at this hour, and
    /// without a day at the map's own; 0: none.
    fn screen_level(&self) -> f32 {
        if self.map == 0 || !self.screen_light() {
            return 0.0;
        }
        self.now.as_ref().map_or_else(
            || {
                let settings = DaySettings {
                    clock_mode: ClockMode::Map,
                    clouds: false,
                    ..DaySettings::default()
                };
                let any = Moment {
                    utc_seconds: 0.0,
                    local_hours: 0.0,
                    map_sun: None,
                };
                let at = moment(ClockMode::Map, Some(any), self.map_sun, Duration::ZERO);
                let travel = &mut CloudTravel::default();
                lights::level(&evaluate(&settings, self.map, at, travel, None))
            },
            lights::level,
        )
    }

    /// The settings while there is a day: switched on, and on a map.
    fn in_force(&self) -> Option<&DaySettings> {
        self.settings.as_ref().filter(|_| self.on && self.map != 0)
    }

    /// The map's own sun travels along `sun` from now on; before
    /// [`Self::moved`].
    pub const fn shine(&mut self, sun: Option<[f32; 3]>) {
        self.map_sun = sun;
    }

    /// As last told ([`Self::shine`]).
    pub const fn map_sun(&self) -> Option<[f32; 3]> {
        self.map_sun
    }

    /// Whether anything is made from the sky's images: the clouds, or the
    /// night.
    fn wants_images(&self) -> bool {
        self.in_force().is_some_and(|settings| {
            let night =
                settings.stars || settings.milky_way || settings.aurora_mode != AuroraMode::Never;
            settings.has_effect()
                && day_profile(self.map, settings.region).has_day()
                && (settings.clouds || night)
        })
    }

    /// Has the sky's images made once they are wanted, and hands `renderer`
    /// one a frame; a new renderer gets them again.
    pub fn load_images(&mut self, renderer: &mut impl eden_mapdraw::map_surface::MapSurface) {
        if !self.wants_images() {
            return;
        }
        self.renew(renderer.day_images());
        let textures = if let Some(textures) = self.textures.as_mut() {
            textures
        } else {
            if self.asked {
                return;
            }
            // Once: a thread that does not start is not asked for again.
            self.asked = true;
            let cache = eden_base::profile::get()
                .map(|profile| eden_client::setup::cache::cache_dir(profile.root()));
            let Some(textures) = SkyTextures::start(cache) else {
                return;
            };
            self.textures.insert(textures)
        };
        if self.waits {
            while let Some((texture, image)) = textures.wait() {
                hand_over(renderer, texture, &image);
            }
        } else if let Some((texture, image)) = textures.poll() {
            hand_over(renderer, texture, &image);
        }
        self.given = renderer.day_images();
        if self.images_since.is_none() && self.given == DAY_IMAGES {
            self.images_since = Some(Instant::now());
        }
    }

    /// The images are asked for again when the renderer that was given them
    /// is gone (`held`: how many this one has).
    fn renew(&mut self, held: usize) {
        if held < self.given {
            self.textures = None;
            self.asked = false;
            self.images_since = None;
            self.given = 0;
        }
    }

    /// How far the clouds, the stars and the northern lights have come in,
    /// 0 to 1.
    fn fade(&self) -> f32 {
        match self.images_since {
            Some(_) if self.waits => 1.0,
            Some(since) => (since.elapsed().as_secs_f32() / IMAGES_FADE).min(1.0),
            None => 0.0,
        }
    }

    /// The shadow map to draw, where the player's own is `own` (theirs again
    /// without a day); `baked_only` as in [`DayShadows::map`]. Behind a loading
    /// screen the next map is taken to have a day: its shadow map is made
    /// there, not on its first picture.
    pub fn shadow_map(&self, own: ShadowKind, baked_only: bool) -> ShadowKind {
        self.shadows.map(self.cycles(), own, baked_only)
    }

    /// Whether this map has a day that shows, or the next one may.
    fn cycles(&self) -> bool {
        self.on
            && self.settings.is_some_and(|settings| {
                let map = self.map != 0 && day_profile(self.map, settings.region).has_day();
                settings.has_effect() && (map || self.shadows.loading())
            })
    }

    /// Whether the effects are on for this map, or behind a loading screen for
    /// the next one: [`Self::state`] has a day in its frames.
    pub fn ahead(&self) -> bool {
        self.on && self.settings.is_some() && self.comes()
    }

    /// Whether there is a map, or one behind a loading screen.
    fn comes(&self) -> bool {
        self.map != 0 || self.shadows.loading()
    }

    /// What a map that loads now will be drawn with, but for the light of
    /// fires (`crate::day_lights::ahead`), where the shadow map drawn is of the
    /// mode `drawn`.
    pub fn coming(&self, drawn: ShadowMode) -> ComingDay {
        let phone = eden_feeds::options::baked_shadows_only();
        let (mode, _) = self.shadow_map((drawn, 0), phone);
        let shadows = &self.shadows.settings;
        ComingDay {
            fires: false,
            soft: self.cycles()
                && mode == ShadowMode::Dynamic
                && shadows.enabled
                && shadows.contact_hardening > 0.0,
            paints: (self.comes() && self.screen_light())
                || (self.ahead()
                    && self
                        .settings
                        .is_some_and(|settings| paints(&settings, phone))),
        }
    }

    /// This frame's day, its light, shadows and sky, and whether the passes must
    /// be handed the light and the fog's colour. `turns` as in [`DayLight::new`],
    /// and as `dynamic` in [`DayShadows::moved`]; `sky`: one is drawn;
    /// `paused` as in [`Self::set`].
    pub fn moved(&mut self, turns: bool, sky: bool, paused: Duration) -> bool {
        self.no_sky = !sky;
        self.now = self.state(paused);
        self.own = self.state_with(paused, own_time);
        if let Some(held) = &mut self.held {
            held.utc_seconds += self.frame_seconds;
        }
        let now = self.now.zip(self.settings.as_ref());
        let light = now.and_then(|(state, settings)| DayLight::new(settings, &state, turns));
        self.air = now.and_then(|(state, settings)| {
            eden_client::day_night::air::DayAir::new(settings, &state)
        });
        self.sky = now
            .zip(self.own)
            .filter(|_| sky)
            .and_then(|((state, settings), own)| DaySky::new(settings, &state, &own));
        let rim = self.sky.map(|sky| sky.rim());
        let light_moved = match (&self.light, &light) {
            (None, None) => false,
            (Some(held), Some(now)) => held.moved(now),
            _ => true,
        };
        let rim_moved = match (self.rim, rim) {
            (None, None) => false,
            (Some(held), Some(now)) => held.moved(now, SAME_COLOUR),
            _ => true,
        };
        let shadows_moved = self
            .shadows
            .moved(now.as_ref().map(|(state, _)| state), turns);
        self.sun = match (self.sun, light.as_ref().and_then(DayLight::direction)) {
            (Some(held), Some(now)) if !sun_goes_on(held, now) => Some(held),
            (_, now) => now,
        };
        if light_moved {
            self.light = light;
        }
        if rim_moved {
            self.rim = rim;
        }
        light_moved || rim_moved || shadows_moved
    }

    /// What the distance fades to, where the map's own is `colour`: the
    /// horizon of this hour's sky, else that colour at this hour.
    pub fn haze(&self, colour: [f32; 3]) -> [f32; 3] {
        match self.rim {
            Some(rim) => rim.over(colour),
            None => haze(self.light.as_ref(), colour),
        }
    }

    /// What the haze close by is, where the map's own is `colour`: that colour
    /// at this hour. [`Self::haze`] is where it goes over to with distance.
    pub fn near_haze(&self, colour: [f32; 3]) -> [f32; 3] {
        haze(self.light.as_ref(), colour)
    }

    /// The passes' fog under `weather`, colour and operands, where the map's
    /// own is `own`: close by [`Self::near_haze`], and far away
    /// [`Self::haze`], the colour of the sky's horizon.
    pub fn fog(
        &self,
        weather: &WeatherFrame,
        (colour, params): overcast::Haze,
    ) -> ([f32; 4], [f32; 4]) {
        let (far, _) = overcast::haze(weather, (self.haze(colour), params));
        let (near, params) = overcast::haze(weather, (self.near_haze(colour), params));
        // One colour where the hour changes neither.
        let horizon = if near.map(f32::to_bits) == far.map(f32::to_bits) {
            0.0
        } else {
            eden_render::light::horizon_word(far)
        };
        let [r, g, b] = near;
        ([r, g, b, horizon], params)
    }

    /// `day` as its sky is drawn: `weather` brings its kind of cloud, unless
    /// the player chose one, and closes them.
    fn closed(&self, day: DayState, weather: &WeatherFrame) -> DayState {
        let chosen = self.settings.is_some_and(|s| s.cloud_kind.is_some());
        let day = if chosen {
            day
        } else {
            day.with_kinds(&weather.clouds)
        };
        day.closed(CLOSED_BY_OVERCAST * weather.closing)
    }

    /// `weather` drives the clouds from now on; before [`Self::moved`].
    pub const fn drive_clouds(&mut self, weather: &WeatherFrame) {
        self.travel.weather = CloudWeather {
            kinds: weather.clouds,
            wind: weather.wind.strength,
        };
    }

    /// What is made of the map's sky under `weather`, which closes its
    /// clouds, where the sky's haze is `rim`; `None`: nothing, the map's own.
    pub fn sky(&self, weather: &WeatherFrame, rim: [f32; 3]) -> Option<DaySkyTerms> {
        let sky = self.sky.as_ref()?;
        let (now, settings) = self.now.zip(self.settings.as_ref())?;
        let (now, own) = (self.closed(now, weather), self.closed(self.own?, weather));
        let plain = !now.cycle && sky.map_clouds && sky.map_canopy;
        if plain {
            return None;
        }
        let [r, g, b] = rim;
        let over = overcast::sky(weather);
        let painted = sky.painted.as_ref().map(PaintedSky::constants);
        // Nothing of the map's sky is behind a painted one.
        let own_shows = painted.is_none();
        Some(DaySkyTerms {
            painted,
            tint: SkyTint {
                bands: sky.tint(),
                map_clouds: own_shows && sky.map_clouds && !sky.clouds,
                map_canopy: own_shows && sky.map_canopy,
                closed: (over.flatten / overcast::SKY_FLATTEN).min(1.0),
            },
            light: sky.light,
            phase: sky.phase,
            cloud_light: sky.cloud_light,
            cloud_phase: sky.cloud_phase,
            source: sky.source,
            horizon: sky.horizon,
            map_sun: sky.map_sun,
            rim: [r, g, b, over.flatten],
            dust: over.dust,
            grey: over.grey,
            fade: self.fade(),
            clouds: (sky.clouds).then(|| clouds(&CloudTerms::new(settings, &own))),
            stars: stars(&StarTerms::new(settings, &now)),
        })
    }

    /// The sky as wet surfaces mirror it at [`MIRRORED`], at this hour, where
    /// the map's own is `rows` there. `weather` greys a painted one.
    pub fn mirrored_sky(&self, weather: &WeatherFrame, rows: [[f32; 3]; 3]) -> [[f32; 3]; 3] {
        let Some(sky) = self.sky.as_ref() else {
            return rows;
        };
        let mut mirrored = rows;
        for (row, degrees) in mirrored.iter_mut().zip(MIRRORED) {
            *row = sky.mirrored(degrees.to_radians(), *row);
            if sky.painted.is_some() {
                *row = overcast::haze_colour(weather, *row);
            }
        }
        mirrored
    }

    /// This frame's water under `weather`; `None`: the client's.
    ///
    /// `map_sun`, `seconds` and `walks` as in [`WaterMotion::advance`]. The
    /// weather dims the glitter as it does the sun, and greys the sky in the
    /// water as it does the haze. Clouds are in it only where the sky has
    /// them, and come in with those.
    pub fn water(
        &mut self,
        weather: &WeatherFrame,
        map_sun: [f32; 3],
        seconds: f64,
        walks: Option<[f32; 3]>,
    ) -> Option<DayWater> {
        let state = self.closed(self.now?, weather);
        let settings = self.settings.as_ref()?;
        let clouds = self.sky.is_some_and(|sky| sky.clouds);
        let mut terms = self
            .water
            .advance(&settings.water, &state, map_sun, seconds, walks)?;
        let sun = overcast::sun_scale(weather);
        for [r, g, b, _] in [&mut terms.glint, &mut terms.incident] {
            for v in [r, g, b] {
                *v *= sun;
            }
        }
        for [r, g, b, _] in [&mut terms.sky, &mut terms.cloud_colour] {
            [*r, *g, *b] = overcast::haze_colour(weather, [*r, *g, *b]);
        }
        let [_, _, opacity, _] = &mut terms.cloud_shape;
        *opacity *= if clouds { self.fade() } else { 0.0 };
        Some(water(&terms))
    }

    /// The light last handed over.
    pub const fn light(&self) -> Option<&DayLight> {
        self.light.as_ref()
    }

    /// Where the shadows' light travels, in steps too small to see; `None`: as
    /// the map's own. A turn of it alone does not make [`Self::moved`] true.
    pub const fn sun(&self) -> Option<[f32; 3]> {
        self.sun
    }

    /// The passes hold the map's own light again (a load).
    pub const fn forget_light(&mut self) {
        self.now = None;
        self.own = None;
        self.map_sun = None;
        self.light = None;
        self.air = None;
        self.sun = None;
        self.shadows.forget();
        self.sky = None;
        self.rim = None;
        self.dim = 0.0;
    }

    /// Smoke and dust under the light held, on a map lit by `map`.
    pub fn dim_sprites(&mut self, map: Option<eden_client::map_content::sky::MapTerrainLight>) {
        self.dim = match (self.light.as_ref(), map) {
            (Some(day), Some(map)) => 1.0 - sprite_level(&map, &light(Some(day), map)),
            _ => 0.0,
        };
    }

    /// The share of their colour smoke and dust lose; 0 without a day.
    pub const fn dim(&self) -> f32 {
        self.dim
    }

    /// The share the light held leaves of the map's own (red, green, blue);
    /// `None` without a day, or where none is painted.
    pub fn left(&self) -> Option<[f32; 3]> {
        let [[r, g, b, _], ..] = self.paint()?;
        Some([r, g, b])
    }

    /// What the finish paints of the light held ([`paints`]).
    fn paint(&self) -> Option<[[f32; 4]; 3]> {
        let phone = eden_feeds::options::baked_shadows_only();
        self.settings.filter(|settings| paints(settings, phone))?;
        self.light.as_ref().map(DayLight::paint)
    }

    /// The day now; `paused` as in [`Self::set`].
    pub fn state(&mut self, paused: Duration) -> Option<DayState> {
        self.state_with(paused, |settings| *settings)
    }

    /// The day now with the settings `change` makes of these.
    fn state_with(
        &mut self,
        paused: Duration,
        change: fn(&DaySettings) -> DaySettings,
    ) -> Option<DayState> {
        let mut settings = change(self.in_force()?);
        // Without a sky no cloud dims the light, and nothing shines out of it.
        if self.no_sky {
            settings.clouds = false;
            settings.sun_rays = 0.0;
            settings.moon_rays = 0.0;
        }
        let at = moment(settings.clock_mode, self.held, self.map_sun, paused);
        let fade = self.fade();
        let mass = self.textures.as_ref().and_then(SkyTextures::cloud_mass);
        // They dim the light as they come in.
        let sample = mass.map(|mass| {
            move |families: &CloudFamilies, u: f32, v: f32| fade * mass.sample(families, u, v)
        });
        let sample = sample.as_ref().map(|sample| -> CloudMass<'_> { sample });
        Some(evaluate(&settings, self.map, at, &mut self.travel, sample))
    }

    /// How the picture is finished under `weather`; `None` with nothing to do:
    /// no day ([`Self::state`]) and no light of what glows. Its paint is of the
    /// light last handed over and its air this frame's ([`Self::moved`]), so
    /// ask after that.
    pub fn finish(&self, weather: &WeatherFrame) -> Option<DayFinish> {
        let light = self.screen_level();
        let unpainted = (light > 0.0).then_some(UNPAINTED);
        let Some(settings) = self.in_force() else {
            return unpainted.map(|paint| DayFinish {
                sharpen: 0.0,
                grade: None,
                paint: Some(paint),
                air: None,
                glow: 0.0,
                light,
            });
        };
        let terms = settings.image.terms();
        let paint = self.paint().or(unpainted);
        let sun = overcast::sun_scale(weather);
        (terms.is_some() || paint.is_some()).then(|| DayFinish {
            sharpen: terms.map_or(0.0, |terms| terms.sharpen),
            grade: terms.and_then(|terms| terms.grade),
            paint,
            air: self.air.map(|air| air.constants(sun)),
            glow: terms.map_or(0.0, |terms| terms.glow),
            light,
        })
    }
}

/// `terms` for the shader.
const fn clouds(terms: &CloudTerms) -> DayClouds {
    let CloudTerms {
        drift,
        frame,
        families,
        variants,
        shape,
        amounts,
        base,
        dusk,
        rim,
        source,
    } = *terms;
    DayClouds {
        drift,
        frame,
        families,
        variants,
        shape,
        amounts,
        base,
        dusk,
        rim,
        source,
    }
}

/// `terms` for the shader.
const fn water(terms: &WaterTerms) -> DayWater {
    let WaterTerms {
        drift,
        control,
        light,
        glint,
        incident,
        sky,
        cloud_colour,
        cloud_drift,
        cloud_frame,
        cloud_shape,
        steps,
    } = *terms;
    DayWater {
        drift,
        control,
        light,
        glint,
        incident,
        sky,
        cloud_colour,
        cloud_drift,
        cloud_frame,
        cloud_shape,
        steps,
    }
}

/// `terms` for the shader.
const fn stars(terms: &StarTerms) -> DayStars {
    let StarTerms {
        stars,
        sky,
        moon,
        aurora,
    } = *terms;
    DayStars {
        stars,
        sky,
        moon,
        aurora,
    }
}

/// `image` to `renderer`.
fn hand_over(
    renderer: &mut impl eden_mapdraw::map_surface::MapSurface,
    texture: SkyTexture,
    image: &Image,
) {
    let slot = match texture {
        SkyTexture::Clouds => DayImage::Clouds,
        SkyTexture::CloudVariants => DayImage::CloudVariants,
        SkyTexture::Stars => DayImage::Stars,
        SkyTexture::Aurora => DayImage::Aurora,
    };
    let [width, height] =
        [image.width, image.height].map(|texels| u32::try_from(texels).unwrap_or(0));
    if let Err(error) = renderer.set_day_image(slot, (width, height), &image.rgba) {
        tracing::warn!(%error, ?texture, "day sky: texture not uploaded");
    }
}

/// [`DAY_ENV`]'s day and its lights, when it is set and reads.
pub fn shot_day() -> Option<(DayClock, LightSettings)> {
    let text = std::env::var(DAY_ENV).ok()?;
    let (mut day, lights) = match parse_shot_on(&text, &eden_feeds::options::tier_defaults()) {
        Ok(day) => day,
        Err(error) => {
            eden_base::report(&format_args!(
                "{DAY_ENV}={text}: {error}; no day in this shot"
            ));
            return None;
        }
    };
    if let Some(state) = day.state(Duration::ZERO) {
        eden_base::report(&format_args!(
            "{DAY_ENV}={text}: hour {:.2}, {:?}, light from {:?}, night {:.2}, clouds {:.2}",
            state.hour, state.profile, state.light_direction, state.night, state.cloud_cover
        ));
    }
    Some((day, lights))
}

/// [`parse_shot_on`] on no tier, without the lights.
#[cfg(test)]
pub fn parse_shot(text: &str) -> Result<DayClock, String> {
    parse_shot_on(text, &OptionsPrefs::new()).map(|(day, _)| day)
}

/// [`DAY_ENV`]'s value: the day `prefs` has, but for the parts it names, and
/// its lights.
#[allow(clippy::too_many_lines, reason = "the parts, one after another")]
fn parse_shot_on(text: &str, prefs: &OptionsPrefs) -> Result<(DayClock, LightSettings), String> {
    let mut fields = text.trim().splitn(3, ':');
    let hour = fields
        .next()
        .and_then(|t| t.trim().parse::<f32>().ok())
        .filter(|h| (0.0..24.0).contains(h))
        .ok_or("the hour is not 0 to 24")?;
    let map = fields
        .next()
        .and_then(|t| t.trim().parse::<u32>().ok())
        .filter(|&map| map != 0)
        .ok_or("no map id after the hour")?;
    let (usual, usual_shadows) = (DaySettings::default(), ShadowSettings::default());
    let mut settings = rows::settings(prefs);
    let mut lights = rows::light_settings(prefs);
    let mut shadows = DayShadows::default();
    shadows.set(rows::shadow_settings(prefs), false);
    // A strength switched on is the default where `prefs` has none.
    let strength = |now: &mut f32, usual: f32, on: bool| {
        *now = match on {
            true if *now > 0.0 => *now,
            true => usual,
            false => 0.0,
        };
    };
    let (mut waits, mut effects) = (true, true);
    let (mut mode, mut frame_seconds) = (ClockMode::Fixed, 0.0);
    for part in fields.next().into_iter().flat_map(|t| t.split(',')) {
        if let Some(kind) = part.trim().strip_prefix("cloud_kind=") {
            settings.cloud_kind = parse_cloud_kind(kind)?;
            continue;
        }
        if let Some(distance) = part.trim().strip_prefix("shadow_distance=") {
            shadows.settings.distance = parse_shadow_distance(distance)?;
            continue;
        }
        if let Some(minutes) = part.trim().strip_prefix("cycle=") {
            settings.cycle_minutes = parse_cycle(minutes)?;
            (mode, frame_seconds) = (ClockMode::Cycle, SHOT_FRAME_SECONDS);
            continue;
        }
        let (name, on) = match part.trim().split_once('=') {
            Some((name, "0")) => (name, false),
            Some((name, "1")) => (name, true),
            _ => return Err(format!("'{part}' is not <part>=<0|1>")),
        };
        if name == "aurora" {
            settings.aurora_mode = if on {
                AuroraMode::Always
            } else {
                AuroraMode::Never
            };
            continue;
        }
        match name {
            "glow" => strength(&mut settings.image.glow, usual.image.glow, on),
            "rays" => {
                strength(&mut settings.sun_rays, usual.sun_rays, on);
                strength(&mut settings.moon_rays, usual.moon_rays, on);
            }
            "highlights" => {
                let usual = LightSettings::default().highlights;
                strength(&mut lights.highlights, usual, on);
            }
            "soft_shadows" => {
                let soft = &mut shadows.settings.contact_hardening;
                strength(soft, usual_shadows.contact_hardening, on);
            }
            "fires" => lights.enabled = on,
            "spells" => lights.effects = on,
            "glowing" => lights.glowing = on,
            "fire_shadows" => lights.shadows = on,
            "screen_light" => settings.image.screen_light = on,
            "change_time" => settings.change_time = on,
            "sky" => settings.replace_sky = on,
            "sun_and_moon" => settings.sun_and_moon = on,
            "map_clouds" => settings.map_clouds = on,
            "map_canopy" => settings.map_canopy = on,
            "clouds" => settings.clouds = on,
            "stars" => settings.stars = on,
            "milky_way" => settings.milky_way = on,
            "moonlight" => settings.moonlight = on,
            "haze" => settings.haze = on,
            "water" => settings.water.enabled = on,
            "sharpen" => settings.image.sharpen = on,
            "grade" => settings.image.grade = on,
            "shadows" => shadows.settings.enabled = on,
            "replace_shadows" => shadows.settings.replace_game = on,
            "character_shadows" => shadows.settings.characters = on,
            "high_res_shadows" => shadows.settings.high_resolution = on,
            "wait" => waits = on,
            "effects" => effects = on,
            _ => return Err(format!("no part '{name}'")),
        }
    }
    if !lights.enabled {
        // As the window has it: a part of the light of fires.
        settings.image.glow = 0.0;
    }
    set_clock(&mut settings, mode, hour, SHOT_SECONDS);
    let day = DayClock {
        settings: Some(settings),
        on: effects,
        map,
        shadows,
        waits,
        held: Some(Moment {
            utc_seconds: SHOT_SECONDS,
            local_hours: f64::from(hour),
            map_sun: None,
        }),
        frame_seconds,
        ..DayClock::default()
    };
    Ok((day, lights))
}

/// The minutes a shot's day takes.
fn parse_cycle(text: &str) -> Result<f32, &'static str> {
    text.parse()
        .ok()
        .filter(|minutes| (1.0..=1440.0).contains(minutes))
        .ok_or("the day's length is not 1 to 1440 minutes")
}

/// How far the shadows reach, as far as the setting goes.
fn parse_shadow_distance(text: &str) -> Result<f32, &'static str> {
    text.parse()
        .ok()
        .filter(|distance| (1200.0..=4800.0).contains(distance))
        .ok_or("the shadows' distance is not 1200 to 4800")
}

/// A cloud type by its place in the setting's list, where 0 is "Automatic".
fn parse_cloud_kind(text: &str) -> Result<Option<CloudKind>, String> {
    let place = text
        .parse::<usize>()
        .ok()
        .filter(|&place| place <= CloudKind::ALL.len())
        .ok_or("the cloud type is not 0 to 7")?;
    Ok(place
        .checked_sub(1)
        .and_then(|index| CloudKind::ALL.get(index).copied()))
}

#[cfg(test)]
mod rows_tests;

#[cfg(test)]
mod tests {
    use eden_client::day_night::climate::Region;
    use eden_client::day_night::textures::FAMILY_CHANNELS;
    use eden_client::options::HwTier;
    use eden_render::WorldFrame;
    use eden_render::offscreen_map::OffscreenMap;

    use super::*;

    const GADDS: u32 = 638;
    /// 37 degrees up in the north, where the northern lights are.
    const NORTH: [f32; 3] = [0.0, 0.8, -0.6];
    const CLEAR: WeatherFrame = WeatherFrame::CLEAR;
    /// A map's haze.
    const HAZE: [f32; 3] = [0.5, 0.6, 0.7];
    /// The one colour of [`sky_map`]'s sky, all of it haze.
    const HAZY: [f32; 3] = [0.3; 3];

    fn at(utc_seconds: f64) -> DayClock {
        DayClock {
            held: Some(Moment {
                utc_seconds,
                local_hours: 4.5,
                map_sun: None,
            }),
            ..DayClock::default()
        }
    }

    fn hour(day: &mut DayClock) -> f32 {
        day.state(Duration::ZERO).map_or(-1.0, |s| s.hour)
    }

    /// Hands over `settings` on `map`, the effects on or off.
    fn hand(
        day: &mut DayClock,
        settings: DaySettings,
        on: bool,
        map: u32,
    ) -> Option<[(EdenPref, u32); 2]> {
        let inputs = DayInputs {
            settings,
            set: false,
            on,
            map,
        };
        day.set(inputs, Duration::ZERO)
    }

    /// A shot's clock stands, and with a `cycle` runs on from the shot's hour
    /// by a 60th of a second a frame.
    ///
    /// Fails when `moved` leaves `held` as it is, or `parse_shot_on` leaves the
    /// mode at `Fixed`: the hour stands.
    #[test]
    fn a_shots_day_runs_when_it_is_told_to() {
        let hours = |text| {
            let mut day = parse_shot(text).expect("a day");
            // The first frame has the hour itself: a second later is the 61st.
            [1, 60].map(|frames| {
                for _ in 0..frames {
                    day.moved(true, true, Duration::ZERO);
                }
                day.now.expect("on").hour
            })
        };
        for (text, second) in [
            ("16:638", 0.0),
            ("16:638:cycle=24", 24.0 / 1440.0),
            ("16:638:cycle=180", 24.0 / 10_800.0),
        ] {
            let [first, later] = hours(text);
            assert!((first - 16.0).abs() < 1e-4, "{text}: {first}");
            assert!((later - first - second).abs() < 1e-4, "{text}: {later}");
        }
        for wrong in ["16:638:cycle=0", "16:638:cycle=1441", "16:638:cycle=x"] {
            assert!(parse_shot(wrong).is_err(), "{wrong}");
        }
    }

    /// Fails when `in_force` ignores the map or the switch.
    #[test]
    fn off_has_no_state() {
        let mut day = DayClock::default();
        assert_eq!(day.state(Duration::ZERO), None, "a new view");
        assert_eq!(day.finish(&CLEAR), None, "a new view");
        let settings = DaySettings::default();
        assert_eq!(hand(&mut day, settings, false, GADDS), None);
        assert_eq!(day.state(Duration::ZERO), None, "switched off");
        assert_eq!(hand(&mut day, settings, true, 0), None);
        assert_eq!(day.state(Duration::ZERO), None, "no map");
        assert_eq!(day.finish(&CLEAR), None, "no map");
        hand(&mut day, settings, true, GADDS);
        assert!(day.state(Duration::ZERO).is_some_and(|s| s.cycle));
        assert!(day.finish(&CLEAR).is_some());
        hand(&mut day, settings, false, GADDS);
        assert_eq!(day.state(Duration::ZERO), None, "switched off again");
        assert_eq!(day.finish(&CLEAR), None, "switched off again");
    }

    /// A region chosen by hand gives a map without a day its images and its
    /// moving shadows too, an interior neither.
    ///
    /// Fails when `wants_images` or `cycles` ignores the chosen region.
    #[test]
    fn a_chosen_region_counts_for_images_and_shadows() {
        // The Hall of Heroes is not listed, 27 is an interior.
        for (map, region, runs) in [
            (75, Region::Automatic, false),
            (75, Region::Elona, true),
            (27, Region::Elona, false),
        ] {
            let mut day = DayClock::default();
            let settings = DaySettings {
                region,
                ..DaySettings::default()
            };
            hand(&mut day, settings, true, map);
            assert_eq!(day.wants_images(), runs, "{map}, {region:?}");
            assert_eq!(day.cycles(), runs, "{map}, {region:?}");
        }
    }

    /// The effects may be off: the hour set is there when they come on.
    ///
    /// Fails when a mode change hands `set_clock` the fixed hour.
    #[test]
    fn a_changed_clock_row_sets_the_clock() {
        for on in [true, false] {
            // 180 minutes a day: 02:00 at 900 seconds.
            let mut day = at(900.0);
            let cycle = DaySettings::default();
            assert_eq!(hand(&mut day, cycle, on, GADDS), None, "first");
            assert_eq!(hand(&mut day, cycle, on, GADDS), None, "same");
            let shown = |day: &mut DayClock| {
                day.on = true;
                hour(day)
            };
            assert!((shown(&mut day) - 2.0).abs() < 0.01);

            // Another mode or length keeps the hour that shows.
            let fixed = DaySettings {
                clock_mode: ClockMode::Fixed,
                ..cycle
            };
            let rows = hand(&mut day, fixed, on, GADDS).expect("the mode changed");
            assert_eq!(rows.first(), Some(&(EdenPref::DayNightFixedHour, 200)));
            assert!((shown(&mut day) - 2.0).abs() < 0.01);
            day.adopt(cycle);
            let slow = DaySettings {
                cycle_minutes: 360.0,
                ..cycle
            };
            assert!(hand(&mut day, slow, on, GADDS).is_some());
            assert!((shown(&mut day) - 2.0).abs() < 0.01);

            // Another hour is that hour, and the cycle runs on from it.
            day.adopt(cycle);
            let late = DaySettings {
                fixed_hour: 22.5,
                ..cycle
            };
            assert!(hand(&mut day, late, on, GADDS).is_some());
            assert!((shown(&mut day) - 22.5).abs() < 0.01);
        }
    }

    /// Settings put back with the cycle's old offset run it from there, not
    /// from the fixed hour that came with them.
    ///
    /// Fails when `set` does not test the offset.
    #[test]
    fn a_clock_that_is_set_already_stays() {
        let mut day = at(900.0);
        let mut moved = DaySettings::default();
        set_clock(&mut moved, ClockMode::Cycle, 22.5, 900.0);
        hand(&mut day, moved, true, GADDS);
        assert!((hour(&mut day) - 22.5).abs() < 0.01);
        let before = DaySettings::default();
        assert_eq!(hand(&mut day, before, true, GADDS), None);
        assert!((hour(&mut day) - 2.0).abs() < 0.01);
    }

    /// The passes are handed a light when the day comes, when the hour moves
    /// and when the day goes, and not in between.
    ///
    /// Fails when it is handed over every frame.
    #[test]
    fn a_light_is_handed_over_only_when_it_changes() {
        let mut day = at(900.0);
        assert!(!day.moved(true, true, Duration::ZERO), "no day");
        hand(&mut day, DaySettings::default(), true, GADDS);
        assert!(day.moved(true, true, Duration::ZERO), "the day is on");
        assert!(!day.moved(true, true, Duration::ZERO), "the same moment");
        assert!(
            day.moved(false, true, Duration::ZERO),
            "the map's own direction"
        );
        day.dim_sprites(Some(eden_client::map_content::sky::MapTerrainLight {
            sun_bgr: [200; 3],
            sun_intensity: 1.0,
            ambient_bgr: [100; 3],
            ambient_intensity: 1.0,
            sun_direction: [0.6, 0.0, 0.8],
        }));
        assert!(day.dim() > 0.3, "02:00: {}", day.dim());
        // A load puts the map's light back: it is handed over again.
        day.forget_light();
        assert!(day.dim() <= 0.0 && day.light().is_none());
        assert!(day.moved(false, true, Duration::ZERO));
        hand(&mut day, DaySettings::default(), false, GADDS);
        assert!(day.moved(false, true, Duration::ZERO), "the day is off");
        assert!(day.light().is_none());
    }

    /// The shadows glide: at 20 frames a second of a 180 minute day they go on
    /// by a step too small to see, several times a second at the most, and all
    /// else is handed over far less often. A new colour does not move them, and
    /// a load forgets where they were.
    ///
    /// Fails when `sun` is set without `sun_goes_on` or only where the light
    /// moved, `moved` is always true, or `forget_light` keeps the sun.
    #[test]
    fn the_shadows_glide() {
        const FRAMES: u16 = 20;
        let mut day = parse_shot("6.5:638:clouds=0").expect("a day");
        assert!(day.moved(true, true, Duration::ZERO) && day.sun().is_some());
        let (mut held, mut steps, mut handed, mut most) = (day.sun(), 0_u32, 0_u32, 0_u32);
        let mut colours = 0_u32;
        for second in 0..5400_u16 {
            let mut now_steps = 0;
            for frame in 0..FRAMES {
                let at = f32::from(second) + f32::from(frame) / f32::from(FRAMES);
                let hour = 6.5 + at / 450.0;
                let settings = day.settings.as_mut().expect("on");
                set_clock(settings, ClockMode::Fixed, hour, SHOT_SECONDS);
                let moved = day.moved(true, true, Duration::ZERO);
                handed += u32::from(moved);
                let (Some(was), Some(now)) = (held, day.sun()) else {
                    panic!("{hour}: no sun")
                };
                if was.map(f32::to_bits) == now.map(f32::to_bits) {
                    colours += u32::from(moved);
                    continue;
                }
                let step: f32 = was.iter().zip(now).map(|(a, b)| (a - b) * (a - b)).sum();
                assert!(step.sqrt() < 0.0005, "{hour}: {}", step.sqrt());
                now_steps += 1;
                held = Some(now);
            }
            steps += now_steps;
            most = most.max(now_steps);
        }
        assert!((2..10).contains(&most), "{most} steps in a second");
        assert!(
            steps > 5 * handed && colours > 20,
            "{steps} {handed} {colours}"
        );
        day.forget_light();
        assert_eq!(day.sun(), None);
    }

    /// The fog on the ground ends in the map's haze under the sky's tint, and
    /// in that haze at this hour on a map without a sky. At the map's own time
    /// it is the map's own.
    ///
    /// Fails when `rim` stays as it is without a sky, or `haze` leaves it out.
    #[test]
    fn the_fog_ends_in_the_skys_colour() {
        let mut day = parse_shot("21:638").expect("a day");
        assert_eq!(day.haze(HAZE), HAZE, "nothing handed over yet");
        assert_eq!(day.near_haze(HAZE), HAZE, "and one colour near and far");
        assert!(day.moved(true, true, Duration::ZERO));
        let clear = day.sky(&CLEAR, HAZE).expect("a sky");
        let [horizon, ..] = clear.tint.bands;
        let far = day.haze(HAZE);
        for ((far, own), tint) in far.into_iter().zip(HAZE).zip(horizon) {
            assert!(
                (far - own * tint).abs() < 1e-6 && tint < 0.5,
                "{far} {tint}"
            );
        }
        assert_eq!(clear.rim, [0.5, 0.6, 0.7, 0.0]);
        assert!(clear.grey <= 0.0 && clear.tint.closed <= 0.0);
        assert_eq!(day.near_haze(HAZE), haze(day.light(), HAZE));
        assert_ne!(day.near_haze(HAZE), far);
        // A map without a sky of its own.
        assert!(day.moved(true, false, Duration::ZERO));
        assert!(day.sky(&CLEAR, HAZE).is_none());
        assert_eq!(day.haze(HAZE), haze(day.light(), HAZE));
        assert_eq!(day.near_haze(HAZE), day.haze(HAZE), "one colour");
        let mut day = parse_shot("21:638:change_time=0").expect("a day");
        assert!(day.moved(true, true, Duration::ZERO));
        assert_eq!(day.haze(HAZE), HAZE, "the map's own time");
    }

    /// With the time not changed the map's sky keeps its colours, and the
    /// clouds, the sun and the moon are drawn on it, the light from where the
    /// map's own shines; without them nothing is made of the sky, but for what
    /// is hidden of it.
    ///
    /// Fails when `sky` does not test for a plain sky, `mirrored_sky` drops its
    /// rows, or `moment` ignores the map's sun.
    #[test]
    fn the_maps_own_time_keeps_its_sky() {
        let shot = |parts: &str| {
            let mut day = parse_shot(&format!("23:638:change_time=0,{parts}")).expect("a day");
            day.shine(Some([0.6, 0.0, 0.8]));
            day.moved(true, true, Duration::ZERO);
            day
        };
        let own = shot("cloud_kind=1");
        let terms = own.sky(&CLEAR, HAZE).expect("clouds and a sun");
        assert!(
            terms
                .tint
                .bands
                .as_flattened()
                .iter()
                .all(|v| (v - 1.0).abs() < 1e-6)
        );
        assert!(terms.clouds.is_some() && !terms.tint.map_clouds && terms.tint.map_canopy);
        let ([x, _, up, shown], [.., suns]) = (terms.light, terms.horizon);
        assert!(
            (x + 0.6).abs() < 1e-6 && (up - 0.8).abs() < 1e-6,
            "{terms:?}"
        );
        assert!(shown > 0.0 && suns > 0.0);
        let rows = [[0.2; 3], [0.4; 3], [0.6; 3]];
        let mirrored = own.mirrored_sky(&CLEAR, rows);
        let pairs = mirrored.as_flattened().iter().zip(rows.as_flattened());
        assert!(pairs.map(|(a, b)| (a - b).abs()).all(|off| off < 1e-6));
        let clouds = shot("sun_and_moon=0").sky(&CLEAR, HAZE).expect("clouds");
        assert!(clouds.horizon[3] <= 0.0 && clouds.clouds.is_some());
        let none = "clouds=0,sun_and_moon=0";
        assert!(shot(none).sky(&CLEAR, HAZE).is_none());
        assert_eq!(shot(none).mirrored_sky(&CLEAR, rows), rows);
        let hidden = shot("clouds=0,sun_and_moon=0,map_clouds=0");
        let hidden = hidden.sky(&CLEAR, HAZE).expect("the clouds hidden");
        assert!(!hidden.tint.map_clouds && hidden.tint.map_canopy && hidden.clouds.is_none());
        let hidden = shot("clouds=0,sun_and_moon=0,map_canopy=0");
        let hidden = hidden.sky(&CLEAR, HAZE).expect("the canopy hidden");
        assert!(hidden.tint.map_clouds && !hidden.tint.map_canopy);
        // A replaced sky is there also with nothing else on it.
        let bare = shot(&format!("sky=1,{none}"));
        let terms = bare.sky(&CLEAR, HAZE).expect("a painted sky");
        assert!(terms.painted.is_some() && terms.clouds.is_none());
        assert!(!terms.tint.map_clouds && !terms.tint.map_canopy);
    }

    /// Under a replaced sky the fog ends in its colour whatever the map's haze
    /// is, and the clouds are lit by the hour, not at the map's own time.
    ///
    /// Fails with `Rim::Tint` for both skies, or when `own_time` does not test
    /// `replace_sky`.
    #[test]
    fn a_replaced_sky_leaves_nothing_of_the_maps() {
        let with = |sky: u8| {
            let mut day = parse_shot(&format!("21:638:sky={sky}")).expect("a day");
            assert!(day.moved(true, true, Duration::ZERO));
            day
        };
        let (tinted, painted) = (with(0), with(1));
        let other = [0.1, 0.9, 0.2];
        assert_eq!(painted.haze(HAZE), painted.haze(other));
        assert_ne!(tinted.haze(HAZE), tinted.haze(other));
        let mirrored = |day: &DayClock, own| day.mirrored_sky(&CLEAR, [own; 3]);
        assert_eq!(mirrored(&painted, HAZE), mirrored(&painted, other));
        assert_ne!(mirrored(&tinted, HAZE), mirrored(&tinted, other));
        let of = |day: &DayClock| day.sky(&CLEAR, HAZE).expect("a sky");
        let (tinted, painted) = (of(&tinted), of(&painted));
        assert_eq!(painted.cloud_phase, painted.phase);
        assert_eq!(painted.cloud_light, painted.light);
        assert_ne!(tinted.cloud_phase, tinted.phase);
        let region = |terms: &DaySkyTerms| terms.clouds.expect("clouds").amounts[1];
        assert!(region(&painted) > 0.0 && region(&tinted) <= 0.0);
    }

    /// Where no sky is drawn the finish lays no rays and no glow of the sun or
    /// the moon over the picture, and its haze stays.
    ///
    /// Clouds nobody sees do not dim the light.
    ///
    /// Fails when `state` ignores `no_sky`, leaves its clouds on, or stops only
    /// one of the two rays.
    #[test]
    fn without_a_sky_there_are_no_rays() {
        for hour in ["13", "0.23"] {
            let mut day = parse_shot(&format!("{hour}:638")).expect("a day");
            for sky in [true, false, true] {
                day.moved(true, sky, Duration::ZERO);
                let air = day.air.expect("haze").constants(1.0);
                let [_, _, _, gain] = air[4];
                assert_eq!(gain > 0.0, sky, "{hour}: {gain}");
                assert!(air[1][3] > 0.0, "the haze");
            }
            let mut gain = |sky| {
                day.moved(true, sky, Duration::ZERO);
                let now = day.now.expect("a day");
                now.sun_gain + now.moon_gain
            };
            assert!(gain(false) > gain(true), "{hour}: the clouds");
        }
    }

    /// The water of a shot of `day`; `sky`: its map has one, `clouds`: their
    /// images are there.
    fn sea(day: &str, sky: bool, clouds: bool, weather: &WeatherFrame) -> Option<DayWater> {
        let mut day = parse_shot(day).expect("a day");
        day.images_since = clouds.then(Instant::now);
        day.moved(true, sky, Duration::ZERO);
        day.water(weather, [0.6, 0.0, 0.8], 0.0, None)
    }

    /// Kamadan, a coast: the clouds are in the water when they are in the
    /// sky. A volcano keeps the client's water.
    ///
    /// Fails when `water` drops the clouds' fade or the test of the sky.
    #[test]
    fn the_water_has_the_skys_clouds() {
        let clear = WeatherFrame::CLEAR;
        let opacity = |day, sky, clouds| {
            let water = sea(day, sky, clouds, &clear).expect("water");
            let [_, _, opacity, _] = water.cloud_shape;
            opacity
        };
        assert!(opacity("13:449", true, true) > 0.1);
        assert!(opacity("13:449", true, false) <= 0.0, "not made yet");
        assert!(opacity("13:449", false, true) <= 0.0, "a map without a sky");
        assert!(opacity("13:449:clouds=0", true, true) <= 0.0, "no clouds");
        assert_eq!(sea("13:449:water=0", true, true, &clear), None);
        assert_eq!(sea("13:35", true, true, &clear), None, "a volcano");
    }

    /// The weather dims the glitter, greys the sky in the water and closes its
    /// clouds, as it does the sky's.
    ///
    /// Fails when `water` drops the sun's scale, the haze's colour or `closed`.
    #[test]
    fn the_weather_is_on_the_water() {
        let storm = WeatherFrame {
            overcast: 1.0,
            closing: 1.0,
            ..WeatherFrame::CLEAR
        };
        let dry = sea("13:449", true, true, &WeatherFrame::CLEAR).expect("water");
        let wet = sea("13:449", true, true, &storm).expect("water");
        let near = |got: [f32; 4], want: [f32; 4]| {
            for (g, w) in got.iter().zip(want) {
                assert!((g - w).abs() < 1e-5, "{got:?}, not {want:?}");
            }
        };
        let dimmed = |[r, g, b, w]: [f32; 4]| {
            let sun = 1.0 - overcast::SUN_DIM;
            [r * sun, g * sun, b * sun, w]
        };
        near(wet.glint, dimmed(dry.glint));
        near(wet.incident, dimmed(dry.incident));
        let greyed = |[r, g, b, w]: [f32; 4]| {
            let [r, g, b] = overcast::haze_colour(&storm, [r, g, b]);
            [r, g, b, w]
        };
        assert_ne!(wet.sky, dry.sky);
        near(wet.sky, greyed(dry.sky));
        near(wet.cloud_colour, greyed(dry.cloud_colour));
        let ([open, _, thin, _], [shut, _, thick, _]) = (dry.cloud_shape, wet.cloud_shape);
        assert!(shut < open && thick > thin, "{shut} {open}, {thick} {thin}");
    }

    /// The effects off, or no map: the client's water.
    ///
    /// Fails when `moved` keeps the last day when there is none.
    #[test]
    fn off_has_no_water() {
        let mut day = parse_shot("13:449").expect("a day");
        let water = |day: &mut DayClock| {
            day.moved(true, true, Duration::ZERO);
            let clear = WeatherFrame::CLEAR;
            day.water(&clear, [0.0, 0.0, 1.0], 0.0, None).is_some()
        };
        assert!(water(&mut day));
        let settings = DaySettings::default();
        hand(&mut day, settings, false, 449);
        assert!(!water(&mut day), "switched off");
        hand(&mut day, settings, true, 0);
        assert!(!water(&mut day), "no map");
        hand(&mut day, settings, true, 449);
        assert!(water(&mut day), "on again");
    }

    /// A renderer whose map has a sky; `None` without a device.
    fn sky_map() -> Option<OffscreenMap> {
        use eden_assets::map::sky_shell::{ShellKind, SkyShell};
        // Odd, so one pixel looks straight ahead.
        const SIDE: u32 = 33;
        let mut map = eden_mapdraw::gpu_test::or_skip("the day's sky", || {
            OffscreenMap::headless(
                [SIDE; 2],
                eden_mapdraw::map_controls::map_scene_camera(),
                eden_render::light::rig_uniform(),
            )
        })?;
        let shell = SkyShell::build(33_941.0, ShellKind::Full);
        let (vertices, indices) = (shell.vertex_bytes(), shell.index_bytes());
        WorldFrame::load_sky(&mut map, shell.mesh_desc(), &vertices, &indices)
            .expect("a map with a sky");
        Some(map)
    }

    /// The colour of `terms`' sky in the direction `look`.
    fn ahead(map: &mut OffscreenMap, look: [f32; 3], terms: &DaySkyTerms) -> [f32; 3] {
        ahead_in(map, look, terms, HAZY)
    }

    /// [`ahead`] where all the map's sky is `haze`.
    fn ahead_in(
        map: &mut OffscreenMap,
        look: [f32; 3],
        terms: &DaySkyTerms,
        haze: [f32; 3],
    ) -> [f32; 3] {
        let texels = drawn_in(map, look, terms, haze);
        #[allow(clippy::integer_division, reason = "the middle one of an odd number")]
        let [r, g, b, _] = texels[texels.len() / 2];
        [r, g, b].map(|v| f32::from(v) / 255.0)
    }

    /// The picture whose middle [`ahead_in`] is.
    fn drawn_in(
        map: &mut OffscreenMap,
        look: [f32; 3],
        terms: &DaySkyTerms,
        haze: [f32; 3],
    ) -> Vec<[u8; 4]> {
        let up = [0.0, 0.0, -1.0];
        let view = eden_render::camera::camera([0.0; 3], look, up, 0.6, 1.0, 48.0, 90_000.0)
            .expect("a camera");
        WorldFrame::set_sky_view(
            map,
            eden_render::sky::SkyFrame {
                view_proj: view.view_projection().cols,
                camera_z: -100.0,
                haze_color: haze,
                haze_scale: [0.0, 0.0],
                cloud_scroll: 0.0,
                cloud_scroll_2: 0.0,
                cloud_shell_scale: 1.0,
                sky_weight: 1.0,
            },
        );
        WorldFrame::set_day_sky(map, Some(*terms)).expect("the day's sky");
        let pixels = map.render([1.0, 0.0, 1.0, 1.0]).expect("a frame");
        pixels.as_chunks::<4>().0.to_vec()
    }

    /// A square image whose texels are all `texel`.
    fn plain(texel: [u8; 4]) -> Image {
        const SIDE: usize = 256;
        Image {
            width: SIDE,
            height: SIDE,
            rgba: texel.repeat(SIDE * SIDE),
        }
    }

    /// A sky of one cloud type is drawn from that type's channel, and from
    /// no other's.
    ///
    /// Fails when two channels are swapped in `FAMILY_CHANNELS` or in the
    /// shader, or two of `clouds`' rows.
    #[test]
    fn the_cloud_family_channels_match() {
        let Some(mut map) = sky_map() else {
            return;
        };
        for (kind, (sheet, channel)) in CloudKind::ALL.into_iter().zip(FAMILY_CHANNELS) {
            let mut day = parse_shot("13:638").expect("a day");
            day.settings.as_mut().expect("on").cloud_kind = Some(kind);
            day.images_since = Some(Instant::now());
            assert!(day.moved(true, true, Duration::ZERO));
            let terms = day.sky(&CLEAR, HAZE).expect("a sky");
            let mut drawn = |own: u8, others: u8| {
                let mut texels = [[others; 4], [others; 4], [0; 4], [0; 4]];
                // No type's: the thin high clouds'.
                texels[0][3] = 0;
                texels[sheet][channel] = own;
                for (texture, texel) in SkyTexture::ALL.into_iter().zip(texels) {
                    hand_over(&mut map, texture, &plain(texel));
                }
                // Up, away from the sun.
                ahead(&mut map, [0.5, -0.1, -0.5], &terms)
            };
            let clear = drawn(0, 0);
            let apart = |a: [f32; 3]| {
                let pairs = a.into_iter().zip(clear);
                pairs.map(|(a, b)| (a - b).abs()).fold(0.0, f32::max)
            };
            assert!(apart(drawn(255, 0)) > 0.05, "{kind:?}: no cloud");
            assert!(apart(drawn(0, 255)) < 0.01, "{kind:?}: another's cloud");
        }
    }

    /// The stars and the northern lights are each drawn from their own image,
    /// by night only.
    ///
    /// Fails when `Stars` and `Aurora` are swapped in `hand_over` or in the
    /// shader's bindings.
    #[test]
    fn the_night_is_drawn_from_its_images() {
        let Some(mut map) = sky_map() else {
            return;
        };
        for (lit, others_off) in [
            (SkyTexture::Stars, "aurora=0"),
            (SkyTexture::Aurora, "aurora=1,stars=0,milky_way=0"),
        ] {
            for (hour, shows) in [("1", true), ("13", false)] {
                let text = format!("{hour}:638:clouds=0,{others_off}");
                let mut day = parse_shot(&text).expect("a day");
                day.images_since = Some(Instant::now());
                assert!(day.moved(true, true, Duration::ZERO));
                let terms = day.sky(&CLEAR, HAZE).expect("a sky");
                let mut drawn = |own: u8| {
                    for texture in SkyTexture::ALL {
                        let texel = if texture == lit { own } else { 0 };
                        hand_over(&mut map, texture, &plain([texel; 4]));
                    }
                    let [_, green, _] = ahead(&mut map, NORTH, &terms);
                    green
                };
                let (dark, bright) = (drawn(0), drawn(255));
                assert_eq!(bright > dark + 0.1, shows, "{text}: {dark} {bright}");
            }
        }
    }

    /// The moon's disc has a face, the sun's is even.
    ///
    /// Fails when the sky's shader leaves `day_moon_face` out.
    #[test]
    fn the_moon_has_a_face() {
        let Some(mut map) = sky_map() else {
            return;
        };
        let mut reds = |hour: &str| {
            // Clear of the stars.
            let mut day =
                parse_shot(&format!("{hour}:638:clouds=0,stars=0,milky_way=0")).expect("a day");
            let [x, y, up] = day.state(Duration::ZERO).expect("a day").light_direction;
            assert!(day.moved(true, true, Duration::ZERO));
            let terms = day.sky(&CLEAR, HAZE).expect("a sky");
            // From the middle nearly to the edge, radians.
            [0.0, 0.003, 0.006, 0.009, 0.012].map(|angle| {
                let aside = angle / x.hypot(y);
                let look = [x - y * aside, y + x * aside, -up];
                // A dark sky: the discs are added to it.
                let [red, _, _] = ahead_in(&mut map, look, &terms, [0.02; 3]);
                red
            })
        };
        let spread = |reds: [f32; 5]| {
            reds.into_iter().fold(0.0, f32::max) - reds.into_iter().fold(1.0, f32::min)
        };
        let (moon, sun) = (reds("1"), reds("13"));
        assert!(spread(moon) > 0.04, "the moon: {moon:?}");
        assert!(spread(sun) < 0.02, "the sun: {sun:?}");
    }

    /// Everything drawn from the images comes in by the same fade, the thin
    /// high clouds too: half of it is half of the change.
    ///
    /// Fails when the clouds' opacity is faded instead of the result.
    #[test]
    fn what_the_images_draw_fades_in() {
        let Some(mut map) = sky_map() else {
            return;
        };
        for (day, lit, texel) in [
            // The thin high clouds alone.
            ("13:638:cloud_kind=1", SkyTexture::Clouds, [0, 0, 255, 255]),
            ("13:638:cloud_kind=1", SkyTexture::Clouds, [255, 0, 0, 0]),
            ("1:638:clouds=0", SkyTexture::Stars, [100; 4]),
            ("1:638:clouds=0,aurora=1", SkyTexture::Aurora, [100; 4]),
        ] {
            let what = format!("{day} {texel:?}");
            let mut day = parse_shot(day).expect("a day");
            assert!(day.moved(true, true, Duration::ZERO));
            let terms = day.sky(&CLEAR, HAZE).expect("a sky");
            assert!(terms.fade <= 0.0, "no image yet");
            for texture in SkyTexture::ALL {
                let texel = if texture == lit { texel } else { [0; 4] };
                hand_over(&mut map, texture, &plain(texel));
            }
            let [none, half, full] =
                [0.0, 0.5, 1.0].map(|fade| ahead(&mut map, NORTH, &DaySkyTerms { fade, ..terms }));
            let mut most = 0.0_f32;
            for ((none, half), full) in none.into_iter().zip(half).zip(full) {
                most = most.max((full - none).abs());
                let off = half - f32::midpoint(none, full);
                assert!(off.abs() < 3.0 / 255.0, "{what}: {none} {half} {full}");
            }
            assert!(most > 0.05, "{what}: nothing drawn, {most}");
        }
    }

    /// Under an overcast weather clouds are drawn where the clear sky had
    /// none, and the stars go.
    ///
    /// Fails when `sky` does not close the clouds or the stars, or drops
    /// `CLOSED_BY_OVERCAST`.
    #[test]
    fn the_weather_closes_the_drawn_clouds() {
        let Some(mut map) = sky_map() else {
            return;
        };
        let overcast = |overcast| WeatherFrame {
            overcast,
            closing: overcast,
            ..WeatherFrame::CLEAR
        };
        // A cloud density between the two cutoffs; then stars alone.
        for (day, lit, texel) in [
            ("13:638:cloud_kind=1", SkyTexture::Clouds, [108; 4]),
            ("1:638:clouds=0", SkyTexture::Stars, [160; 4]),
        ] {
            let mut clock = parse_shot(day).expect("a day");
            clock.images_since = Some(Instant::now());
            assert!(clock.moved(true, true, Duration::ZERO));
            for texture in SkyTexture::ALL {
                let texel = if texture == lit { texel } else { [0; 4] };
                hand_over(&mut map, texture, &plain(texel));
            }
            let clear = clock.sky(&CLEAR, HAZE).expect("a sky");
            let [light_rain, ..] = clock.sky(&overcast(0.4), HAZE).expect("a sky").stars.sky;
            assert!((light_rain - 0.72).abs() < 1e-6, "{light_rain}");
            let closed = clock.sky(&overcast(1.0), HAZE).expect("a sky");
            // Without what else the weather does to the sky.
            let closed = DaySkyTerms {
                clouds: closed.clouds,
                stars: closed.stars,
                ..clear
            };
            let none = DaySkyTerms { fade: 0.0, ..clear };
            let [empty, open, shut] =
                [none, clear, closed].map(|terms| ahead(&mut map, NORTH, &terms));
            let drawn = |colour: [f32; 3]| {
                let pairs = colour.into_iter().zip(empty);
                pairs.map(|(a, b)| (a - b).abs()).fold(0.0, f32::max)
            };
            let (open, shut) = (drawn(open), drawn(shut));
            if lit == SkyTexture::Clouds {
                assert!(open < 0.01 && shut > 0.05, "clouds: {open} {shut}");
            } else {
                assert!(open > 0.05 && shut < 0.3 * open, "stars: {open} {shut}");
            }
        }
    }

    /// The weather's kind of cloud is drawn, one the player chose stays, and
    /// the weather's wind drives both.
    ///
    /// Fails when `closed` drops `with_kinds` or uses it for a chosen kind, or
    /// `drive_clouds` is empty.
    #[test]
    fn the_weathers_clouds_are_drawn_unless_one_kind_is_chosen() {
        use eden_client::day_night::settings::CloudKind;
        let mut storm = WeatherFrame::CLEAR;
        storm.clouds = CloudKind::ALL.map(|k| if k == CloudKind::Stratus { 1.0 } else { 0.0 });
        storm.wind.strength = 0.5;
        for (day, changes) in [("13:638", true), ("13:638:cloud_kind=1", false)] {
            let mut clock = parse_shot(day).expect("a day");
            clock.drive_clouds(&storm);
            assert!(clock.travel.weather.wind > 0.4);
            clock.moved(true, true, Duration::ZERO);
            let now = clock.now.expect("a day");
            let families = |weather| clock.closed(now, weather).cloud_families;
            let pairs = families(&WeatherFrame::CLEAR)
                .into_iter()
                .zip(families(&storm));
            let moved = pairs.map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
            assert_eq!(moved > 0.5, changes, "{day}: {moved}");
        }
    }

    /// One image a frame; with all there the sky fills, and the clouds dim
    /// the sun. A new renderer has the images made again, also when the last
    /// one had only some.
    ///
    /// Fails when `fade` is 1 at once, `evaluate` drops its sample, or `renew`
    /// drops its test or renews only once all were given.
    #[test]
    fn the_sky_fills_with_its_images_and_the_clouds_dim_the_sun() {
        let Some(mut map) = sky_map() else {
            return;
        };
        let mut day = parse_shot("13:638:wait=0").expect("a day");
        day.textures = Some(SkyTextures::made_by(|_| plain([255; 4])));
        let fade = |day: &mut DayClock| {
            day.moved(true, true, Duration::ZERO);
            day.sky(&CLEAR, HAZE).expect("a sky").fade
        };
        let sun = |day: &mut DayClock| day.state(Duration::ZERO).expect("a day").sun_gain;
        for images in 0..DAY_IMAGES {
            assert!(day.images_since.is_none() && day.given == images);
            assert!(fade(&mut day) <= 0.0, "{images} images");
            day.load_images(&mut map);
        }
        assert_eq!(WorldFrame::day_images(&map), DAY_IMAGES, "one a frame");
        assert!(day.images_since.is_some() && fade(&mut day) < 0.5);
        // The averages for the light come after the images.
        day.load_images(&mut map);
        let bright = {
            day.images_since = Some(Instant::now());
            sun(&mut day)
        };
        day.images_since = Instant::now().checked_sub(Duration::from_secs(3));
        assert!(day.images_since.is_some() && fade(&mut day) >= 1.0);
        let dimmed = sun(&mut day);
        assert!(dimmed < 0.5 * bright, "{dimmed} of {bright}");

        day.renew(DAY_IMAGES);
        assert!(day.textures.is_some() && day.images_since.is_some());
        day.renew(0);
        assert!(day.textures.is_none() && !day.asked && day.images_since.is_none());
        day.textures = Some(SkyTextures::made_by(|_| plain([255; 4])));
        day.given = 1;
        day.renew(0);
        assert!(
            day.textures.is_none() && day.given == 0,
            "lost after the first"
        );
    }

    /// No image is asked for while nothing is drawn from them. The clouds are
    /// also drawn at the map's own time.
    ///
    /// Fails when any condition in `wants_images`, or the test in
    /// `load_images`, is dropped.
    #[test]
    fn off_makes_no_image() {
        let day = |parts: &str| parse_shot(&format!("1:638:{parts}")).expect("a day");
        for parts in [
            "change_time=0",
            "sun_and_moon=0,map_clouds=0",
            "clouds=0,milky_way=0,aurora=0",
            "clouds=0,stars=0,aurora=0",
            "clouds=0,stars=0,milky_way=0",
        ] {
            assert!(day(parts).wants_images(), "{parts}");
        }
        let with = |change: fn(&mut DayClock)| {
            let mut day = day("wait=0");
            change(&mut day);
            day
        };
        let off = [
            ("the effects", with(|day| day.on = false)),
            ("no map", with(|day| day.map = 0)),
            ("a map without a day", with(|day| day.map = 27)),
            (
                "nothing drawn at the map's own time",
                day("wait=0,change_time=0,clouds=0,sun_and_moon=0"),
            ),
            (
                "the clouds and the night",
                day("wait=0,clouds=0,stars=0,milky_way=0,aurora=0"),
            ),
        ];
        let mut map = sky_map();
        for (what, mut day) in off {
            assert!(!day.wants_images(), "{what}");
            if let Some(map) = map.as_mut() {
                day.load_images(map);
                assert!(!day.asked && day.textures.is_none(), "{what}");
            }
        }
    }

    /// Fails when the switch's `aurora=0` reads as "on some nights".
    #[test]
    fn the_aurora_follows_the_mode() {
        // The far north has them on some nights, 638 never by itself.
        let shown = |day: &str| {
            let mut day = parse_shot(day).expect("a day");
            day.state(Duration::ZERO).expect("a day").aurora_gain > 0.0
        };
        assert!(shown("23:638:aurora=1") && !shown("23:638"));
        assert!(!shown("13:638:aurora=1"), "by day");
        let night = |hours: f64, mode: &str| {
            let mut day = parse_shot(&format!("23:650:{mode}")).expect("a day");
            day.held = Some(at(hours * 3600.0).held.expect("a moment"));
            day.state(Duration::ZERO).expect("a day").aurora_gain > 0.0
        };
        let nights = |mode| {
            (0..400)
                .filter(|&n| night(f64::from(n) * 24.0, mode))
                .count()
        };
        assert!((80..180).contains(&nights("stars=1")), "32 in 100");
        assert_eq!(nights("aurora=0"), 0);
    }

    /// The colours computed here are the ones the shader draws: at the
    /// horizon, where the fog meets the sky, in every weather, and higher up
    /// for the wet surfaces.
    ///
    /// Fails when the sky's shader leaves a band or the weather out.
    #[test]
    fn the_cpu_horizon_is_the_shaders() {
        let Some(mut map) = sky_map() else {
            return;
        };
        let near = |drawn: [f32; 3], here: [f32; 3], what: &str| {
            let far = drawn
                .iter()
                .zip(here)
                .any(|(a, b)| (a - b).abs() > 2.0 / 255.0);
            assert!(!far, "{what}: drawn {drawn:?}, computed {here:?}");
        };
        let storm = WeatherFrame {
            overcast: 1.0,
            ..CLEAR
        };
        for hour in ["6", "7", "13", "19", "20.5", "23"] {
            let mut day =
                parse_shot(&format!("{hour}:638:clouds=0,stars=0,sun_and_moon=0")).expect("a day");
            assert!(day.moved(true, true, Duration::ZERO));
            for weather in [CLEAR, storm] {
                // As a frame hands it over (`map_view::upload::aim_map`).
                let fog = overcast::haze_colour(&weather, day.haze(HAZY));
                let terms = day.sky(&weather, fog).expect("a sky");
                let drawn = ahead_in(&mut map, [0.0, 1.0, -0.02], &terms, fog);
                near(drawn, fog, &format!("{hour}: the horizon"));
                if weather == storm {
                    continue;
                }
                let [low, middle, _] = day.mirrored_sky(&CLEAR, [HAZY; 3]);
                for (degrees, here) in [(22.5_f32, low), (45.0, middle)] {
                    let look = [0.0, 1.0, -degrees.to_radians().tan()];
                    let drawn = ahead_in(&mut map, look, &terms, fog);
                    near(drawn, here, &format!("{hour}: {degrees} degrees up"));
                }
            }
        }
    }

    /// As [`the_cpu_horizon_is_the_shaders`], for a replaced sky.
    ///
    /// Fails when the shader leaves the dusk's air or `weathered` out.
    #[test]
    fn the_painted_horizon_is_the_shaders() {
        let Some(mut map) = sky_map() else {
            return;
        };
        let mut ahead = |look: [f32; 3], terms| ahead(&mut map, look, &terms);
        let near = |drawn: [f32; 3], here: [f32; 3], what: &str| {
            let far = drawn
                .iter()
                .zip(here)
                .any(|(a, b)| (a - b).abs() > 2.0 / 255.0);
            assert!(!far, "{what}: drawn {drawn:?}, computed {here:?}");
        };
        let dusty = WeatherFrame {
            overcast: 0.8,
            light_tint: Some(eden_client::weather::LightTint {
                rgb: [0.9, 0.6, 0.3],
                amount: 1.0,
            }),
            ..WeatherFrame::CLEAR
        };
        for hour in ["6", "7", "13", "19", "20.5", "23"] {
            let mut day = parse_shot(&format!("{hour}:638:sky=1")).expect("a day");
            assert!(day.moved(true, true, Duration::ZERO));
            let state = day.state(Duration::ZERO).expect("a day");
            let [x, y, _] = state.light_direction;
            for weather in [WeatherFrame::CLEAR, dusty] {
                let fog = overcast::haze_colour(&weather, day.haze(HAZE));
                let terms = day.sky(&weather, fog).expect("a sky");
                near(
                    ahead([-y, x, 0.0], terms),
                    fog,
                    &format!("{hour}: the horizon"),
                );
            }
            let clear = WeatherFrame::CLEAR;
            let terms = day.sky(&clear, day.haze(HAZE)).expect("a sky");
            let [low, middle, _] = day.mirrored_sky(&clear, [HAZE; 3]);
            for (degrees, here) in [(22.5_f32, low), (45.0, middle)] {
                let drop = -x.hypot(y) * degrees.to_radians().tan();
                let drawn = ahead([-x, -y, drop], terms);
                near(drawn, here, &format!("{hour}: {degrees} degrees up"));
            }
        }
    }

    /// A grey wall 2000 units off, from the eye's height down, both of its
    /// sides.
    fn load_wall(map: &mut OffscreenMap) {
        use eden_render::{PartAppearance, PartGeometry, Subject, Transform};
        let mut vertices = Vec::new();
        for [y, z] in [
            [-3000.0, -100.0],
            [3000.0, -100.0],
            [3000.0, 3000.0],
            [-3000.0, 3000.0],
        ] {
            for v in [2000.0, y, z, -1.0, 0.0, 0.0] {
                vertices.extend_from_slice(&f32::to_le_bytes(v));
            }
        }
        let indices: Vec<u8> = [0_u16, 1, 2, 0, 2, 3, 2, 1, 0, 3, 2, 0]
            .into_iter()
            .flat_map(u16::to_le_bytes)
            .collect();
        let wall = PartGeometry {
            desc: eden_assets::model::MeshDesc {
                vertex_count: 4,
                stride: std::num::NonZeroU16::new(24).expect("24"),
                position_offset: 0,
                group_offset: None,
                normal_offset: std::num::NonZeroU16::new(12),
                texcoord0_offset: None,
                texcoord1_offset: None,
                texcoord2_offset: None,
                texcoord3_offset: None,
                texcoord4_offset: None,
                texcoord5_offset: None,
                tangent_offset: None,
                bitangent_offset: None,
                index_count: 12,
                index_width: 2,
            },
            vertices: &vertices,
            indices: &indices,
            min: [1999.0, -3000.0, -100.0],
            max: [2001.0, 3000.0, 3000.0],
        };
        let grey = PartAppearance {
            base_colour: [0.5; 3],
            atlas: None,
            blend: None,
            alpha_test: None,
        };
        map.scene()
            .load(Subject::Props, wall, Transform::IDENTITY, grey)
            .expect("the wall");
    }

    /// A wall lost in the fog has the colour of the sky at the horizon over it
    /// in the finished picture, by day, at dusk and at night: the hour is in
    /// both once.
    ///
    /// Fails when `haze` puts the light's share on the tint, or `day_finish`
    /// paints the fog in front of a surface.
    #[test]
    fn far_ground_ends_in_the_horizon() {
        use eden_render::ScenePose;
        const EYE: [f32; 3] = [0.0, 0.0, -100.0];
        let Some(mut map) = sky_map() else {
            return;
        };
        load_wall(&mut map);
        let scene = map.scene();
        scene.set_fov_y_radians(0.6);
        scene.set_pose(Some(ScenePose {
            eye: EYE,
            target: [1000.0, 0.0, -100.0],
        }));
        let mut nights = Vec::new();
        for hour in ["13", "19.2", "23"] {
            let text = format!("{hour}:638:clouds=0,stars=0,milky_way=0,sun_and_moon=0,rays=0");
            let mut day = parse_shot(&text).expect("a day");
            assert!(day.moved(true, true, Duration::ZERO));
            // No distance is clear.
            let (colour, params) = day.fog(&CLEAR, (HAZE, [0.0; 4]));
            map.scene().set_fog(params, colour).expect("the fog");
            // The finish knows the fog from the ground's light.
            WorldFrame::set_terrain_environment(
                &mut map,
                eden_render::light::TerrainEnv {
                    fog_params: params,
                    fog_colour: colour,
                    ..eden_render::light::TerrainEnv::unfogged(eden_render::light::terrain_light(
                        [128; 3],
                        1.0,
                        [64; 3],
                        1.0,
                        [0.0, 0.0, 1.0],
                    ))
                },
            );
            WorldFrame::set_day_finish(&mut map, day.finish(&CLEAR));
            let view = eden_render::camera::camera(
                [0.0; 3],
                [1.0, 0.0, 0.0],
                [0.0, 0.0, -1.0],
                0.6,
                1.0,
                48.0,
                90_000.0,
            )
            .expect("a camera");
            WorldFrame::set_terrain_view(
                &mut map,
                eden_render::terrain::pass::CameraRelative::new(view.view_projection().cols, EYE),
                [1.0, 1.0, 0.0, 0.0],
            );
            let rim = day.haze(HAZE);
            let terms = day.sky(&CLEAR, rim).expect("a sky");
            let pixels = drawn_in(&mut map, [1.0, 0.0, 0.0], &terms, rim);
            // Two rows over the middle one, and four under it.
            let [sky, ground] = [14, 20].map(|row: usize| {
                let [r, g, b, _] = pixels[row * 33 + 16];
                [r, g, b]
            });
            for (sky, ground) in sky.into_iter().zip(ground) {
                assert!(sky.abs_diff(ground) <= 4, "{hour}: {sky} {ground}");
            }
            nights.push(ground);
        }
        let [noon, dusk, night] = nights.try_into().expect("three hours");
        let light = |c: [u8; 3]| c.into_iter().map(u32::from).sum::<u32>();
        assert!(light(noon) > light(dusk) && light(dusk) > 2 * light(night));
    }

    /// The finish paints the light handed over, also with the sharpening and
    /// the grading off, and nothing indoors or with the effects off.
    ///
    /// Fails when the image's settings are asked first (`?`).
    #[test]
    fn the_finish_paints_the_light_handed_over() {
        let mut plain = DaySettings::default();
        plain.image.sharpen = false;
        plain.image.grade = false;
        plain.image.glow = 0.0;
        let mut day = at(900.0);
        hand(&mut day, plain, true, GADDS);
        assert_eq!(day.finish(&CLEAR), None, "no light yet");
        assert!(day.moved(true, true, Duration::ZERO));
        let finish = day.finish(&CLEAR).expect("the light alone");
        assert!(finish.paint.is_some() && finish.grade.is_none());
        // The lights are told the same.
        let [left, ..] = finish.paint.expect("a paint");
        assert_eq!(day.left().as_ref().map(<[f32; 3]>::as_slice), left.get(..3));
        let indoors = 27;
        hand(&mut day, DaySettings::default(), true, indoors);
        day.moved(true, true, Duration::ZERO);
        let finish = day.finish(&CLEAR).expect("sharpened");
        assert!(finish.paint.is_none() && finish.air.is_none());
        hand(&mut day, plain, false, GADDS);
        day.moved(true, true, Duration::ZERO);
        assert_eq!(day.finish(&CLEAR), None, "off");
    }

    /// What glows lights the world with the effects off and on a map without a
    /// day, in the map's own colours and as bright as at its own hour: nothing
    /// else is done to the picture. On no map, or with its setting off, nothing
    /// is.
    ///
    /// Fails when `screen_light` asks for the effects, `finish` drops
    /// `UNPAINTED`, or every map gets the level of 13:00.
    #[test]
    fn what_glows_lights_a_map_without_a_day() {
        let mut lit = DaySettings::default();
        lit.image.screen_light = true;
        let mut day = at(900.0);
        let mut finish = |settings, on, map, sun| {
            hand(&mut day, settings, on, map);
            day.shine(sun);
            day.moved(true, true, Duration::ZERO);
            day.finish(&CLEAR)
        };
        let high = Some([0.6, 0.0, 0.8]);
        let noon = finish(lit, false, GADDS, high).expect("the light alone");
        let alone = DayFinish {
            sharpen: 0.0,
            grade: None,
            paint: Some(UNPAINTED),
            air: None,
            glow: 0.0,
            light: noon.light,
        };
        assert!(noon == alone && noon.light > 0.0, "{noon:?}");
        let low = finish(lit, false, GADDS, Some([0.995, 0.0, 0.1])).expect("at dusk");
        assert!(low.light > noon.light, "{} at dusk", low.light);

        let indoors = 27;
        let kept = finish(lit, false, indoors, high).expect("indoors");
        assert_eq!(kept.paint, Some(UNPAINTED));
        let day_on = finish(lit, true, indoors, high).expect("the effects on");
        assert_eq!((day_on.paint, day_on.light), (kept.paint, kept.light));
        assert!(day_on.sharpen > 0.0);

        assert_eq!(finish(lit, false, 0, high), None, "no map");
        assert_eq!(finish(DaySettings::default(), false, GADDS, high), None);
    }

    /// The rays follow the sun in every frame, also while its light is not
    /// handed over anew, and the weather's clouds take their share of them.
    ///
    /// Fails when `air` is set only when the light moved, or leaves the weather
    /// out.
    #[test]
    fn the_rays_are_this_frames() {
        let mut day = parse_shot("16:638").expect("a day");
        assert!(day.moved(true, true, Duration::ZERO));
        let air = |day: &DayClock, weather: &WeatherFrame| {
            let finish = day.finish(weather).expect("a finish");
            let [light, _, _, _, [_, _, _, gain]] = finish.air.expect("an air");
            (light, gain)
        };
        let (light, gain) = air(&day, &CLEAR);
        assert!(gain > 0.0, "no rays");
        let settings = day.settings.as_mut().expect("on");
        settings.fixed_hour += 0.0002;
        assert!(!day.moved(true, true, Duration::ZERO), "under a second");
        assert_ne!(air(&day, &CLEAR).0, light, "where the sun is now");

        let overcast = WeatherFrame {
            overcast: 1.0,
            ..CLEAR
        };
        let (_, dim) = air(&day, &overcast);
        assert!((dim - 0.3 * gain).abs() < 0.001, "{dim} of {gain}");
    }

    /// A phone draws no depth for the painted light alone, but paints with any
    /// row on that needs it; elsewhere it is always painted.
    ///
    /// Fails when `paints` drops the glow.
    #[test]
    fn a_phone_paints_only_with_the_depth_there() {
        let mut prefs = OptionsPrefs::new();
        prefs.set_tier(Some(HwTier::Mobile));
        let phone = rows::settings(&prefs);
        assert!(!paints(&phone, true) && paints(&phone, false));
        assert!(finishes(&phone), "its grading and sharpening stay on");
        let rows: [fn(&mut DaySettings); 5] = [
            |s| s.image.screen_light = true,
            |s| s.haze = true,
            |s| s.sun_rays = 0.1,
            |s| s.moon_rays = 0.1,
            |s| s.image.glow = 0.1,
        ];
        for (at, turn_on) in rows.into_iter().enumerate() {
            let mut settings = phone;
            turn_on(&mut settings);
            assert!(paints(&settings, true), "row {at}");
        }
    }

    /// Fails when the map is read before the hour, or the parts go on the
    /// reference's defaults on every tier.
    #[test]
    fn the_shot_switch_names_an_hour_and_a_map() {
        let mut day = parse_shot("22:638").expect("hour and map");
        let state = day.state(Duration::ZERO).expect("a day");
        assert_eq!(state.map_id, GADDS);
        assert!((state.hour - 22.0).abs() < 1e-3);
        assert!(state.night > 0.5, "{}", state.night);

        let day = parse_shot("6.5:449:clouds=0,haze=1").expect("with parts");
        let settings = day.settings.expect("on");
        assert!(!settings.clouds && settings.haze && settings.sun_and_moon);
        assert!(day.finish(&CLEAR).is_some_and(|f| f.sharpen > 0.0));
        let day = parse_shot("22:638:sharpen=0").expect("graded only");
        let finish = day.finish(&CLEAR).expect("graded");
        assert!(finish.sharpen <= 0.0 && finish.grade.is_some());
        let day = parse_shot("22:638:sharpen=0,grade=0,glow=0").expect("none");
        assert_eq!(day.finish(&CLEAR), None);
        let day = parse_shot("22:638:sharpen=0,grade=0").expect("the glow alone");
        let finish = day.finish(&CLEAR).expect("a finish of its own");
        assert!((finish.glow - 0.8).abs() < 1e-6 && finish.grade.is_none());

        // What glows lights nothing until it is asked to, and then more by
        // night than by day, as fires do; also without theirs.
        let light = |text| {
            let mut day = parse_shot(text).expect("a day");
            day.moved(true, true, Duration::ZERO);
            day.finish(&CLEAR).expect("a finish").light
        };
        assert!(light("23:638") <= 0.0, "off");
        let [noon, night] = ["13:638:screen_light=1", "23:638:screen_light=1"].map(light);
        assert!(noon > 0.0 && night > 2.0 * noon, "{noon}, {night}");
        assert!((light("23:638:screen_light=1,fires=0") - night).abs() < 1e-6);

        let day = parse_shot("13:638:change_time=0,sun_and_moon=0,map_clouds=0,map_canopy=0");
        let settings = day.expect("the sky's parts").settings.expect("on");
        assert!(!settings.change_time && !settings.sun_and_moon);
        assert!(!settings.map_clouds && !settings.map_canopy);
        let day = parse_shot("13:638:cloud_kind=1,stars=0").expect("a cloud type");
        let settings = day.settings.expect("on");
        assert_eq!(settings.cloud_kind, Some(CloudKind::Cumulus));
        assert!(!settings.stars);

        let day = parse_shot("13:638:replace_shadows=0,shadows=1").expect("its shadows");
        assert!(day.shadows.settings.enabled && !day.shadows.settings.replace_game);
        let day = parse_shot("13:638:character_shadows=0,high_res_shadows=0").expect("both");
        assert!(!day.shadows.settings.characters && !day.shadows.settings.high_resolution);
        let day = parse_shot("13:638:shadow_distance=4800").expect("far ones");
        assert!(day.shadows.settings.distance > 4799.0);
        assert!(parse_shot("13:638:shadow_distance=4801").is_err());
        let day = parse_shot("13:638:soft_shadows=0").expect("hard ones");
        assert!(day.shadows.settings.enabled && day.shadows.settings.contact_hardening <= 0.0);

        let on = |text, tier| {
            let mut prefs = OptionsPrefs::new();
            prefs.set_tier(tier);
            let (day, lights) = parse_shot_on(text, &prefs).expect("a day");
            (day.settings.expect("on"), lights, day.shadows.settings)
        };
        let (_, lights, _) = on("23:638:spells=0,glowing=0,highlights=0", None);
        assert!(lights.enabled && !lights.effects && !lights.glowing);
        assert!(lights.highlights <= 0.0);
        let (day, lights, _) = on("23:638:fires=0,rays=0", None);
        assert!(!lights.enabled && day.image.glow <= 0.0 && day.haze);
        assert!(day.sun_rays <= 0.0 && day.moon_rays <= 0.0);
        // A tier's own, and all of it again.
        let phone = Some(HwTier::Mobile);
        let (day, lights, _) = on("23:638", phone);
        assert!(!lights.enabled && !day.haze && !day.water.enabled && day.clouds);
        let all = "23:638:fires=1,glow=1,rays=1,haze=1,water=1,soft_shadows=1";
        let ((day, lights, shadows), usual) = (on(all, phone), on("23:638", None));
        assert_eq!(
            (day.image, lights, shadows),
            (usual.0.image, usual.1, usual.2)
        );
        assert!(day.haze && day.water.enabled && day.sun_rays > 0.7);

        let wrong = ["", "22", "24:638", "22:0", "22:638:moon=1", "22:638:sky"];
        for wrong in wrong.into_iter().chain(["22:638:cloud_kind=8"]) {
            assert!(parse_shot(wrong).is_err(), "{wrong:?}");
        }
    }
}
